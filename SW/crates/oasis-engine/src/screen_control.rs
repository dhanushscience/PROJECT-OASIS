//! Screen control (test, stage 2): D1 (d1-2B) on this computer sorts a spoken command into a kind,
//! picks the element in the window in front, and OASIS clicks, types or presses a key. Every phrase
//! is logged on this computer.
//! Design: `docs/superpowers/specs/2026-12-15-screen-control-design.md`.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use oasis_core::actions::ButtonAction;
use oasis_core::voice::mail::{mail_parts, MailParts};
use oasis_core::voice::screen::{label_command, label_targets, LabelCmd, refers_to_clipboard, box_text, chat_title, exact_item, same_chat, target_app, is_risky, is_screen, key_for, list_items, neighbour, nth_item, ordinal_request, pick_ordinal, Kind as OrdKind, position, roles_for, message_parts, rule_kind, scored_shortlist, search_text, shortlist, target_words, typed_text, Element, KINDS};
use oasis_settings::Settings;

const SERVER_START: Duration = Duration::from_secs(60);
const ASK_LIMIT: Duration = Duration::from_secs(2);

struct Running {
    child: Child,
    base: String,
    ready: Arc<AtomicBool>,
}

static SERVER: Mutex<Option<Running>> = Mutex::new(None);
/// When D1 was last asked anything (or started); [`tick`] stops it after [`IDLE_STOP`] of nothing.
static LAST_USE: Mutex<Option<Instant>> = Mutex::new(None);
/// The server was stopped for idleness: [`wake`] starts it again from [`FILES`].
static IDLE_STOPPED: AtomicBool = AtomicBool::new(false);
static FILES: Mutex<Option<(PathBuf, PathBuf)>> = Mutex::new(None);
/// Unused this long (and live mode off), the server stops to give back its ~1.7-2.3 GB (owner
/// 2026-12-21: OASIS left unused must hold very little memory). Like the polish server.
const IDLE_STOP: Duration = Duration::from_secs(10 * 60);
/// Whether the switch is on and the model files exist (set by [`sync`]).
static ENABLED: AtomicBool = AtomicBool::new(false);
static MISSING: AtomicBool = AtomicBool::new(false);
/// Settings › Screen control (set by [`sync`]): the pointer character, several requests in one
/// phrase, the search in other windows, and reading the words on screen.
static POINTER: AtomicBool = AtomicBool::new(true);
static SPLIT: AtomicBool = AtomicBool::new(true);
static OTHER_WINDOWS: AtomicBool = AtomicBool::new(true);
static OCR: AtomicBool = AtomicBool::new(true);
static LIVE: AtomicBool = AtomicBool::new(false);
/// Set by [`resume_live`], taken by the engine loop.
static RESUME: AtomicBool = AtomicBool::new(false);
/// The user paused live mode by hand (the pill's pause icon); Resume or "start live mode" ends it.
static HELD: AtomicBool = AtomicBool::new(false);
/// Appends from several dry-run threads must not interleave.
static LOG_LOCK: Mutex<()> = Mutex::new(());

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The runtime and D1's model: d1-2B (23/24 product picks against D1-Omni's 16/24, 2026-12-19; needs
/// llama.cpp b13377 or newer).
pub fn files(models_dir: &Path) -> (PathBuf, PathBuf) {
    (oasis_core::voice::models::runtime_dir(models_dir), models_dir.join("llm").join("d1-2b").join("d1-2B-Q4_K_M.gguf"))
}

/// Start or stop the server to match `Voice.ScreenControl`.
pub fn sync(models_dir: &Path, settings: &Settings) {
    let flag = |key: &str, default: bool| settings.extra.get("Voice").and_then(|v| v.get(key)).and_then(|v| v.as_bool()).unwrap_or(default);
    let wanted = flag("ScreenControl", false);
    POINTER.store(flag("ScreenControlPointer", true), Ordering::SeqCst);
    SPLIT.store(flag("ScreenControlSplit", true), Ordering::SeqCst);
    OTHER_WINDOWS.store(flag("ScreenControlOtherWindows", true), Ordering::SeqCst);
    OCR.store(flag("ScreenControlOcr", true), Ordering::SeqCst);
    LIVE.store(flag("ScreenControlLive", false), Ordering::SeqCst);
    let (runtime, gguf) = files(models_dir);
    let present = runtime.join("llama-server.exe").is_file() && gguf.is_file();
    MISSING.store(wanted && !present, Ordering::SeqCst);
    ENABLED.store(wanted, Ordering::SeqCst);
    *lock(&FILES) = (wanted && present).then(|| (runtime.clone(), gguf.clone()));
    let mut server = lock(&SERVER);
    if let Some(running) = server.as_mut() {
        if wanted && matches!(running.child.try_wait(), Ok(None)) {
            return;
        }
        stop_locked(&mut server);
    }
    // Stopped for idleness: a settings save does not bring it back, the next use does; live mode
    // switched on needs it at once.
    if !wanted || (IDLE_STOPPED.load(Ordering::SeqCst) && !LIVE.load(Ordering::SeqCst)) {
        if !wanted {
            IDLE_STOPPED.store(false, Ordering::SeqCst);
        }
        return;
    }
    if present {
        IDLE_STOPPED.store(false, Ordering::SeqCst);
        start_locked(&mut server, &runtime, &gguf);
    }
}

/// Whether to stop the server: unused for [`IDLE_STOP`], live mode off, no task under way.
fn should_stop(idle: Duration, live: bool, busy: bool) -> bool {
    idle >= IDLE_STOP && !live && !busy
}

/// Engine loop, every pass: stop a server left unused. Returns a line for the timing log.
pub fn tick() -> Option<String> {
    let mut server = lock(&SERVER);
    server.as_ref()?;
    let idle = lock(&LAST_USE).map_or(Duration::ZERO, |at| at.elapsed());
    if !should_stop(idle, live_on(), busy()) {
        return None;
    }
    stop_locked(&mut server);
    IDLE_STOPPED.store(true, Ordering::SeqCst);
    Some(format!("screen control server stopped after {} s unused (frees its RAM); starts again at the next talk-button press", idle.as_secs()))
}

/// The talk button went down: a server stopped for idleness starts again (a few seconds, while the
/// user talks); a request before it is ready goes the rule way.
pub fn wake() {
    touch();
    let mut server = lock(&SERVER);
    if server.is_some() || !IDLE_STOPPED.swap(false, Ordering::SeqCst) {
        return;
    }
    if let Some((runtime, gguf)) = lock(&FILES).clone() {
        start_locked(&mut server, &runtime, &gguf);
    }
}

fn touch() {
    *lock(&LAST_USE) = Some(Instant::now());
}

fn start_locked(server: &mut Option<Running>, runtime: &Path, gguf: &Path) {
    let Ok(port) = TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
    else {
        return;
    };
    let mut command = Command::new(runtime.join("llama-server.exe"));
    command
        .arg("-m")
        .arg(gguf)
        // No -ngl: llama.cpp puts on the GPU as many layers as its free memory holds (d1-2B needs
        // about 1.3 GB). -c: the model's own 128K context reserves far more memory than a question needs.
        .args([
            "--host",
            "127.0.0.1",
            "--port",
            &port.to_string(),
            "-c",
            "8192",
            "-b",
            "4096",
            "-ub",
            "4096",
            "--cache-ram",
            "0",
            "--no-webui",
        ])
        .current_dir(runtime)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // no console window
    }
    let Ok(child) = command.spawn() else { return };
    touch();
    #[cfg(windows)]
    oasis_win::job::end_with_this_process(child.id());
    let ready = Arc::new(AtomicBool::new(false));
    let base = format!("http://127.0.0.1:{port}");
    *server = Some(Running {
        child,
        base: base.clone(),
        ready: Arc::clone(&ready),
    });
    std::thread::spawn(move || {
        let started = Instant::now();
        while started.elapsed() < SERVER_START {
            if lock(&SERVER).as_ref().is_none_or(|r| r.base != base) {
                return;
            }
            if agent()
                .get(&format!("{base}/health"))
                .call()
                .is_ok_and(|r| r.status().as_u16() == 200)
            {
                ready.store(true, Ordering::SeqCst);
                return;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    });
}

pub fn stop() {
    stop_locked(&mut lock(&SERVER));
}

fn stop_locked(server: &mut Option<Running>) {
    if let Some(mut running) = server.take() {
        let _ = running.child.kill();
        let _ = running.child.wait();
    }
}

/// Delete screen control's model (the owner's "Delete model"): stop the server first, since Windows
/// will not delete a file that is open, then remove the manifest's d1-2B files and forget them in
/// the install record. The runtime goes only when the polish model is not there to share it. Files
/// the app did not put in `llm/d1-2b/` stay, and so does their folder. The server lock is held
/// throughout, so a `sync` cannot start the model again half way. Afterwards a switched-on screen
/// control reports "missing" and stays stopped.
pub fn remove_model(models_dir: &Path) -> Result<(), String> {
    use oasis_core::voice::models::{screen_files, Group};
    let mut server = lock(&SERVER);
    stop_locked(&mut server);
    *lock(&FILES) = None; // a wake must not start a model that is gone
    let keep_runtime = models_dir.join("llm").join("s1-mini").is_dir();
    let mut gone: Vec<&str> = Vec::new();
    let mut stuck: Vec<String> = Vec::new();
    for file in screen_files().filter(|f| f.group == Group::Screen || !keep_runtime) {
        let path = models_dir.join(file.path.replace('/', std::path::MAIN_SEPARATOR_STR));
        // A file inside the runtime folder goes with the folder (an unzipped entry is a folder).
        let result = if file.unzip { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
        match result {
            Ok(()) => gone.push(file.path),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => gone.push(file.path),
            Err(e) => stuck.push(format!("{} ({e})", file.path)),
        }
    }
    crate::model_download::forget(models_dir, &gone);
    let _ = std::fs::remove_dir(models_dir.join("llm").join("d1-2b")); // fails, harmlessly, unless empty
    MISSING.store(ENABLED.load(Ordering::SeqCst), Ordering::SeqCst);
    if stuck.is_empty() {
        Ok(())
    } else {
        Err(format!("Some files could not be deleted: {}. Close whatever uses them and try again.", stuck.join(", ")))
    }
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::SeqCst)
}

/// Whether the settings ask for live mode: screen control and its "Live mode" switch both on. Read
/// from the settings themselves, for the gesture rules built from them.
pub fn live_set(settings: &Settings) -> bool {
    let flag = |key: &str| settings.extra.get("Voice").and_then(|v| v.get(key)).and_then(|v| v.as_bool()).unwrap_or(false);
    flag("ScreenControl") && flag("ScreenControlLive")
}

/// Whether live mode is wanted (Settings › Screen control).
pub fn live_on() -> bool {
    enabled() && LIVE.load(Ordering::SeqCst)
}

/// Live mode listens again while media plays (L7): the live pill's Resume, or "start live mode".
pub fn resume_live() {
    RESUME.store(true, Ordering::SeqCst);
}

/// Taken once by the engine loop. A resume also ends a pause by hand.
pub(crate) fn take_resume() -> bool {
    let resumed = RESUME.swap(false, Ordering::SeqCst);
    if resumed {
        HELD.store(false, Ordering::SeqCst);
    }
    resumed
}

/// Pause live mode by hand (`true`) until Resume, or forget such a pause (`false`, live mode stopped).
pub fn hold_live(on: bool) {
    HELD.store(on, Ordering::SeqCst);
}

/// Live mode is paused by hand.
pub(crate) fn live_held() -> bool {
    HELD.load(Ordering::SeqCst)
}

/// Whether a phrase may be cut into several requests (Settings › Screen control).
pub fn split_on() -> bool {
    enabled() && SPLIT.load(Ordering::SeqCst)
}

/// The pointer character at `rect`, unless it is switched off.
#[cfg(windows)]
fn point(rect: (i32, i32, i32, i32), time: Duration) {
    if POINTER.load(Ordering::SeqCst) {
        oasis_win::highlight::flash(rect, time);
    }
}

/// "off", "missing" (model or runtime not on disk), "loading" or "ready".
pub fn status() -> &'static str {
    if !enabled() {
        "off"
    } else if MISSING.load(Ordering::SeqCst) {
        "missing"
    } else if ready_base().is_some() || IDLE_STOPPED.load(Ordering::SeqCst) {
        "ready" // stopped as unused: it starts at the next talk-button press
    } else {
        "loading"
    }
}

fn agent() -> ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT
        .get_or_init(|| {
            ureq::Agent::config_builder()
                .http_status_as_error(false)
                .build()
                .into()
        })
        .clone()
}

/// D1's address when it is ready; a use, so the server is not stopped as unused.
fn use_base() -> Option<String> {
    touch();
    ready_base()
}

fn ready_base() -> Option<String> {
    lock(&SERVER)
        .as_ref()
        .filter(|r| r.ready.load(Ordering::SeqCst))
        .map(|r| r.base.clone())
}

/// One D1 `choice` question; the chosen key and its confidence.
fn ask_choice(base: &str, state: &str, instructions: &str, criteria: serde_json::Map<String, serde_json::Value>) -> Result<(String, f64), String> {
    let body = serde_json::json!({ "state": state, "questions": { "q": { "type": "choice", "instructions": instructions, "criteria": criteria } } });
    let mut response = agent()
        .post(&format!("{base}/v1/systemone"))
        .config()
        .timeout_global(Some(ASK_LIMIT))
        .build()
        .content_type("application/json")
        .send(body.to_string().as_bytes())
        .map_err(|e| e.to_string())?;
    let mut raw = String::new();
    response.body_mut().as_reader().read_to_string(&mut raw).map_err(|e| e.to_string())?;
    let reply: serde_json::Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let answer = reply.pointer("/answers/q").ok_or_else(|| format!("no answer: {raw}"))?;
    let key = answer.get("choice").and_then(|v| v.as_str()).ok_or("no choice")?.to_string();
    Ok((key, answer.get("confidence").and_then(|v| v.as_f64()).unwrap_or(0.0)))
}

/// Which of `options` the user means, asked of the local model: its place (`None`: none of them) and how
/// sure it is. `None` when the model is not running; it is not started for this.
pub fn choose(heard: &str, window: &str, options: &[String]) -> Option<(Option<usize>, f64)> {
    let base = ready_base().filter(|_| enabled())?;
    touch();
    let mut criteria: serde_json::Map<String, serde_json::Value> = options.iter().enumerate().map(|(n, o)| (format!("e{n}"), serde_json::json!(o))).collect();
    criteria.insert("none".into(), serde_json::json!("None of these commands, or not a request for the editor"));
    let (key, sure) = ask_choice(&base, &format!("Window: {window}. User said: {heard}"), "Which editor command does the user want to run?", criteria).ok()?;
    if key == "none" {
        return Some((None, sure));
    }
    key.strip_prefix('e').and_then(|n| n.parse().ok()).filter(|n| *n < options.len()).map(|n| (Some(n), sure))
}

/// Whether the window in front shows a control named just so ("open examples": the folder in the list).
pub fn named_on_screen(heard: &str) -> bool {
    enabled() && exact_item(&first_read().0, heard).is_some()
}

/// Add one line to the screen-control log.
pub fn log_line(log: &Path, line: &serde_json::Value) {
    let _guard = lock(&LOG_LOCK);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log) {
        let _ = writeln!(f, "{line}");
    }
}

/// What screen control decided for a phrase.
pub enum Outcome {
    /// Done already (pressed, focused or clicked); the label says what.
    Done(String),
    /// Run this now (a key, or text to paste).
    Run { action: ButtonAction, label: String },
    /// A risky or unsure click: ask run / cancel first; [`approve`] does it.
    Ask { action: ButtonAction, label: String, summary: String },
    /// Nothing to do; say why.
    Note(String),
    /// Stage 3: message `name` in WhatsApp. Open WhatsApp first when `launch`, then run
    /// [`message_task`].
    Message { name: String, text: String, launch: bool },
    /// Answer a message in the chat open in WhatsApp; then [`reply_task`].
    Reply(oasis_core::voice::screen::ReplyTo),
    /// Write an email in the mail app in front (any: Proton, Gmail, …); then [`mail_task`].
    Mail { parts: MailParts, window: isize },
    /// Search `text` in the window in front: its own search box, else the browser's address bar;
    /// then [`search_task`].
    Search { text: String, window: isize },
}

/// The message task's state, for the Run / Cancel question about sending it: `id` names the task,
/// `ready` is set once the text is typed in the right chat and checked there.
struct Typed {
    id: u64,
    log: PathBuf,
    ready: Option<Ready>,
    done: bool,
}

/// Told when the message task ends: its id, the chat that opened and the text typed there (empty:
/// only opened), or why it stopped.
pub type MessageDone = Box<dyn FnOnce(Result<(u64, String, String), String>) + Send>;

/// A message typed and checked, waiting for Run: the window, the chat and the text. For an email
/// (`mail` = its recipients), `chat` is the subject and `text` the body.
#[derive(Clone)]
struct Ready {
    window: isize,
    chat: String,
    text: String,
    mail: Option<Vec<String>>,
}
static TYPED: Mutex<Option<Typed>> = Mutex::new(None);
/// A Run answer is pressing Send right now.
static SENDING: AtomicBool = AtomicBool::new(false);
/// "Stop" was said (owner 2026-12-17): the task that runs ends at its next step. A new task clears it.
static STOP: AtomicBool = AtomicBool::new(false);
const STOPPED: &str = "Stopped: you said stop. Nothing more was done.";

/// Stop the running task at its next step, and decline a question it waits on.
pub fn stop_task() {
    STOP.store(true, Ordering::SeqCst);
    if let Some(asked) = lock(&ASKED).as_mut().filter(|(_, answer)| answer.is_none()) {
        asked.1 = Some(false);
    }
    ANSWERED.notify_all();
}

/// Before each step that acts: `Err` once stop was said.
fn alive() -> Result<(), String> {
    if STOP.load(Ordering::SeqCst) { Err(STOPPED.into()) } else { Ok(()) }
}

/// Whether screen control is still doing something: a message or email task typing, a question it
/// waits on, or a Run sending. The next request of a split phrase waits for this.
pub fn busy() -> bool {
    lock(&TYPED).as_ref().is_some_and(|t| !t.done) || SENDING.load(Ordering::SeqCst) || lock(&ASKED).as_ref().is_some_and(|(_, answer)| answer.is_none()) || goal_running()
}

/// A goal is being worked on by the bigger model ([`planner`]).
pub fn goal_running() -> bool {
    #[cfg(windows)]
    return planner::running();
    #[cfg(not(windows))]
    false
}

#[cfg(windows)]
pub mod planner;
#[cfg(windows)]
pub mod page;
#[cfg(windows)]
pub mod errand;

/// The list item last clicked, per window title, for "next" / "previous".
static LAST: Mutex<Option<(String, String)>> = Mutex::new(None);
/// The element a run / cancel question is about.
static WAITING: Mutex<Option<Element>> = Mutex::new(None);
/// D1 picked with less than this: ask before clicking (owner's log: wrong clicks at 0.10-0.49).
const SURE: f64 = 0.5;
/// Name scores this close are a tie for D1 to settle.
const CLOSE: f64 = 0.1;

fn describe(e: &Element) -> String {
    if e.name.trim().is_empty() { format!("{} (no name)", e.role) } else { format!("{}: {}", e.role, e.name) }
}

fn label_of(e: &Element) -> String {
    let name: String = e.name.chars().take(40).collect();
    format!("Click {}", if name.is_empty() { e.role.as_str() } else { name.as_str() })
}

/// D1 question 2: which of `picks` the phrase means, with its confidence. One candidate needs no question.
fn pick(base: &str, elements: &[Element], picks: &[usize], heard: &str, window: &str, line: &mut serde_json::Value) -> Result<(usize, f64), String> {
    line["shortlist"] = serde_json::json!(picks.iter().map(|&i| describe(&elements[i])).collect::<Vec<_>>());
    if picks.len() == 1 {
        return Ok((picks[0], 1.0));
    }
    let criteria = picks.iter().enumerate().map(|(n, &i)| (format!("e{n}"), serde_json::json!(describe(&elements[i])))).collect();
    let asked = Instant::now();
    let answer = ask_choice(base, &format!("Window: {window}. User said: {heard}"), "Which element on the screen does the user mean?", criteria);
    line["pick_ms"] = serde_json::json!(asked.elapsed().as_millis() as u64);
    let (key, confidence) = answer?;
    line["pick_confidence"] = serde_json::json!(confidence);
    let i = key.strip_prefix('e').and_then(|n| n.parse::<usize>().ok()).and_then(|n| picks.get(n).copied()).ok_or_else(|| format!("unknown pick {key}"))?;
    Ok((i, confidence))
}

/// Press `e` with no pointer move when it allows; else click it and put the pointer back. An arrow
/// points at what was pressed. Returns what was done (`pressed`, `clicked`, `click failed`,
/// `gone`) and how (`invoke`, `select`, … or `click`), for the log.
fn press(e: &Element) -> (&'static str, String) {
    press_as(e, false)
}

/// [`press`]; with `opening` ("open X") a tree folder that is already open is left open, since a
/// click would close it.
fn press_as(e: &Element, opening: bool) -> (&'static str, String) {
    invalidate();
    #[cfg(windows)]
    {
        point(e.rect, Duration::from_millis(900));
        match act(e, false) {
            Acted::By(via) => ("pressed", via),
            Acted::Gone => ("gone", "gone".into()),
            Acted::No => {
                let (x, y) = e.centre();
                (if oasis_win::input::click_and_return(x, y).is_ok() { "clicked" } else { "click failed" }, "click".into())
            }
            Acted::Row { expanded: true, .. } if opening => ("already open", "none".into()),
            Acted::Row { at, .. } => {
                let (x, y) = at.unwrap_or_else(|| e.centre());
                (if oasis_win::input::click_and_return(x, y).is_ok() { "clicked" } else { "click failed" }, "click row".into())
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (e, opening);
        ("not on this system", String::new())
    }
}

#[cfg(windows)]
enum Acted {
    By(String),
    Gone,
    No,
    /// A tree row only a real click opens (`oasis_win::uia_panel::Pressed::Row`).
    Row { expanded: bool, at: Option<(i32, i32)> },
}

/// Press or focus `e` through UI Automation: the very control read (owner plan E1), else the
/// control at its centre when it was not held.
#[cfg(windows)]
fn act(e: &Element, focus: bool) -> Acted {
    use oasis_win::uia_panel::Pressed;
    let done = match e.held {
        // May read the window again when the control moved: allow that read's time.
        Some((read, index)) => reader().act_held(read, index, e.centre(), focus, Duration::from_millis(3000)),
        None => {
            let (x, y) = e.centre();
            reader().act_at(x, y, focus, Duration::from_millis(1200))
        }
    };
    match done {
        Pressed::By { via, moved } => Acted::By(if moved { format!("{via} (moved)") } else { via.to_string() }),
        Pressed::Gone => Acted::Gone,
        Pressed::No => Acted::No,
        Pressed::Row { expanded, at } => Acted::Row { expanded, at },
    }
}

/// The user said Run to a screen-control question: press the element it was about. `false`: the
/// question was not one of ours.
pub fn approve(action: &ButtonAction) -> bool {
    if answer(action, true) {
        return true;
    }
    if action.kind == "ScreenMessage" {
        let id = action.value.parse::<u64>().unwrap_or(0);
        std::thread::spawn(move || send_typed(id));
        return true;
    }
    if action.kind != "ScreenControl" {
        return false;
    }
    if let Some(e) = lock(&WAITING).take() {
        let _ = press(&e);
    }
    true
}

/// Decide and act for a screen command. `None`: not a screen command, or the model is not ready;
/// the phrase then goes the normal way. Each call adds one log line.
pub fn handle(log: &Path, heard: &str, window: &str, is_app: &dyn Fn(&str) -> bool) -> Option<Outcome> {
    let label = label_command(heard);
    // A bare number is a label only while labels are shown; else it is dictation.
    if matches!(label, Some(LabelCmd::Pick { .. })) && lock(&SHOWN).is_none() {
        return None;
    }
    let started = Instant::now();
    #[cfg(windows)]
    let under = past_own_popup(window);
    #[cfg(windows)]
    let window = under.as_deref().unwrap_or(window);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let mut line = serde_json::json!({ "id": now.as_millis().to_string(), "at": now.as_secs(), "heard": heard, "window": window, "verdict": null, "route": "today" });
    let outcome = match label {
        Some(cmd) => labels_step(cmd, window, &mut line),
        None => {
            // Any other screen command ends the labels.
            hide_labels();
            decide(heard, window, is_app, &mut line)
        }
    };
    // Whatever this command does next changes the window; its read is spent.
    invalidate();
    if let Err(e) = &outcome {
        line["error"] = serde_json::json!(e);
    }
    line["ms"] = serde_json::json!(started.elapsed().as_millis() as u64);
    {
        let _guard = lock(&LOG_LOCK);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log) {
            let _ = writeln!(f, "{line}");
        }
    }
    outcome.unwrap_or_else(|e| Some(Outcome::Note(format!("Screen control: {e}"))))
}

fn decide(heard: &str, window: &str, is_app: &dyn Fn(&str) -> bool, line: &mut serde_json::Value) -> Result<Option<Outcome>, String> {
    // "open Notepad and type hi": the router opens it and types once it is ready.
    if oasis_core::voice::screen::open_and_type(heard).is_some() {
        return Ok(None);
    }
    // "Reply to the message starting with …" in WhatsApp: rules only, no model.
    if let Some(ask) = oasis_core::voice::screen::reply_request(heard) {
        if window.to_lowercase().contains("(whatsapp") {
            line["route"] = serde_json::json!("screen");
            line["kind"] = serde_json::json!("reply");
            line["did"] = serde_json::json!(format!("reply to {}", if ask.quote.is_empty() { "the last message" } else { &ask.quote }));
            return Ok(Some(Outcome::Reply(ask)));
        }
        if !oasis_core::voice::screen::short_enough(heard) {
            return Ok(None);
        }
    }
    let Some(base) = use_base() else {
        line["error"] = serde_json::json!("model not ready");
        return Ok(None);
    };
    let (kind, confidence) = match rule_kind(heard) {
        Some(kind) => {
            line["kind_by"] = serde_json::json!("rule");
            (kind.to_string(), 1.0)
        }
        None => {
            line["kind_by"] = serde_json::json!("d1");
            let criteria = KINDS.iter().map(|(k, d)| (k.to_string(), serde_json::json!(d))).collect();
            let asked = Instant::now();
            let answer = ask_choice(&base, &format!("Window in front: {window}. User said: {heard}"), "What does the user want to do on the screen?", criteria);
            line["kind_ms"] = serde_json::json!(asked.elapsed().as_millis() as u64);
            answer?
        }
    };
    line["kind"] = serde_json::json!(kind);
    line["confidence"] = serde_json::json!(confidence);
    if kind == "compose_mail" {
        let parts = match mail_parts(heard) {
            Some(parts) => parts,
            // No email start was heard, only a subject part: an email only while a mail composer is
            // open in front; else a message request stays one, and anything else goes the normal way.
            None => {
                let open = first_read().0;
                if oasis_core::voice::mail::composer(&open).is_none() && oasis_core::voice::mail::subject_field(&open).is_none() {
                    if let Some((name, text)) = message_parts(heard) {
                        let text = message_text(text)?;
                        line["did"] = serde_json::json!(format!("message {name}"));
                        return Ok(Some(Outcome::Message { name, text, launch: !window.to_lowercase().contains("(whatsapp") }));
                    }
                    return Ok(None);
                }
                line["kind_by"] = serde_json::json!("rule, start misheard, composer open");
                oasis_core::voice::mail::mail_parts_loose(heard).ok_or("say: write an email to … about … saying …")?
            }
        };
        if window.ends_with("(oasis-desktop)") {
            return Err("open your mail first; OASIS is in front.".into());
        }
        line["route"] = serde_json::json!("screen");
        line["did"] = serde_json::json!(format!("email to {}", parts.to));
        #[cfg(windows)]
        let front = oasis_win::window::foreground_window().map_or(0, |w| w.0);
        #[cfg(not(windows))]
        let front = 0;
        return Ok(Some(Outcome::Mail { parts, window: front }));
    }
    // "… in Chrome": that app's window is searched, with the words before it.
    let in_app = target_app(heard);
    let heard_owned = in_app.as_ref().map(|(words, _)| words.clone());
    let heard: &str = heard_owned.as_deref().unwrap_or(heard);
    if let Some((_, app)) = &in_app {
        line["in_app"] = serde_json::json!(app);
    }
    // "open X": an item on screen when one matches (a chat, an email); an app, a place or nothing
    // on screen goes the normal way (owner, 2026-12-16: "open someone's chat" in WhatsApp).
    let opening = kind == "open";
    let words = target_words(heard).join(" ");
    // The Desktop and File Explorer already open their items by name ("open anything", O11).
    if opening && (words.is_empty() || window.ends_with("(oasis-desktop)") || window.ends_with("(explorer)")) && ordinal_request(heard).is_none() {
        return Ok(None);
    }
    // An app or a website of that name opens as it is, unless the window in front has an item named
    // exactly that (Task Manager's "Performance" tab before the Performance Monitor app).
    let mut exact: Option<(Vec<Element>, usize)> = None;
    let mut exact_cached = false;
    if opening && (is_app(&words) || oasis_core::voice::command::apps::known_site(&words)) {
        let elements = if admin_block().is_none() {
            let (elements, cached) = first_read();
            exact_cached = cached;
            elements
        } else {
            Vec::new()
        };
        let found = match exact_item(&elements, heard) {
            Some(_) => Some(elements),
            None => other_window_with(&|e| exact_item(e, heard).is_some()),
        };
        match found.and_then(|e| exact_item(&e, heard).map(|i| (e, i))) {
            Some(found) => exact = Some(found),
            None => return Ok(None),
        }
    }
    let searching = kind == "search";
    if searching && window.ends_with("(oasis-desktop)") {
        return Ok(None);
    }
    if !opening && !searching && !is_screen(&kind, confidence) {
        return Ok(None);
    }
    line["route"] = serde_json::json!("screen");
    if kind == "press_key" {
        let key = key_for(heard).ok_or("which key? Say press enter, escape or tab.")?;
        line["did"] = serde_json::json!(format!("key {key}"));
        return Ok(Some(Outcome::Run { action: ButtonAction { kind: "Shortcut".into(), value: key.into(), steps: vec![] }, label: format!("Press {key}") }));
    }
    if kind == "send_message" {
        let (name, text) = message_parts(heard).ok_or("say who the message is for: write a message to … saying …")?;
        let text = message_text(text)?;
        line["did"] = serde_json::json!(format!("message {name}"));
        return Ok(Some(Outcome::Message { name, text, launch: !window.to_lowercase().contains("(whatsapp") }));
    }
    // OASIS's pop-ups are never the target (owner's log: "click on search" pressed inside OASIS);
    // its main window is, like any app's ("click on Voice" in Settings, owner's log 2026-12-16).
    if window.ends_with("(oasis-desktop)") && !window.starts_with("OASIS (") {
        return Err("switch to the app you want first; OASIS is in front.".into());
    }
    // An administrator window cannot be read or clicked by OASIS without the same rights.
    if let Some(why) = admin_block() {
        return Err(why);
    }
    let read = Instant::now();
    let mut read_cached = exact_cached;
    let (elements, exact) = match exact {
        Some((elements, i)) => (elements, Some(i)),
        None => match in_app.as_ref().and_then(|(_, app)| app_window(app)) {
            Some(window) => {
                #[cfg(windows)]
                if oasis_win::window::foreground_window() != Some(window) {
                    oasis_win::focus::activate(window);
                }
                (read_window(window), None)
            }
            None => {
                let (elements, cached) = first_read();
                read_cached = cached;
                (elements, None)
            }
        },
    };
    line["read_ms"] = serde_json::json!(read.elapsed().as_millis() as u64);
    line["read_cached"] = serde_json::json!(read_cached);
    line["elements"] = serde_json::json!(elements.len());
    // A window that shows no controls at all (a game, a custom-drawn app): its words, by OCR.
    let elements = if elements.is_empty() {
        let read = ocr_elements(in_app.as_ref().map(|(_, app)| *app));
        line["ocr"] = serde_json::json!(read.len());
        if read.is_empty() {
            return Err("can't read this window.".into());
        }
        read
    } else {
        elements
    };
    if searching {
        // "search X": type X into this app's own search box, the left-most when there are two
        // (WhatsApp: the chat list's box, not the one inside a chat), and press Enter. In a browser
        // the page's box comes first and the address bar only when the page has none; a page that is
        // still loading gets up to 4 s to show its box (owner test 2026-12-16: "open YouTube and
        // search …" pasted into Chrome's address bar while YouTube loaded). None: the normal web search.
        let Some(text) = search_text(heard) else { return Ok(None) };
        let boxes = search_field;
        if boxes(&elements, false).is_none() && boxes(&elements, true).is_none() {
            line["route"] = serde_json::json!("today");
            return Ok(None);
        }
        // Typed and checked on its own thread (`search_task`): a page that is loading rebuilds its
        // box, and a blind Enter then ran one of YouTube's own suggestions (owner test 2026-12-16).
        line["did"] = serde_json::json!(format!("search {text}"));
        #[cfg(windows)]
        let front = oasis_win::window::foreground_window().map_or(0, |w| w.0);
        #[cfg(not(windows))]
        let front = 0;
        return Ok(Some(Outcome::Search { text, window: front }));
    }
    // "the first link", "option 3": a place, not a name; no other window or OCR is searched for it.
    let ordinal = if exact.is_none() && matches!(kind.as_str(), "click" | "open") { ordinal_request(heard) } else { None };
    // Nothing by that name in the window in front: the other windows on screen, front to back (owner
    // 2026-12-16: Udemy was on Chrome's page beside Brave, which was in front).
    let elements = if in_app.is_none() && exact.is_none() && matches!(kind.as_str(), "click" | "open") && position(heard).is_none() && ordinal.is_none() && mail_target(heard, &elements).is_none() && scored_shortlist(&kind, &elements, heard).is_empty() {
        match other_window_with(&|e| !scored_shortlist(&kind, e, heard).is_empty()) {
            Some(found) => {
                line["other_window"] = serde_json::json!(true);
                found
            }
            None => elements,
        }
    } else {
        elements
    };
    // "the first link" with nothing like it in front (the taskbar or desktop took the focus): the
    // windows behind, front to back (owner 2026-12-18: Chrome's results were behind).
    let elements = match ordinal {
        Some((pos, what)) if pick_ordinal(&elements, pos, what).is_err() => match other_window_with(&|e| pick_ordinal(e, pos, what).is_ok()) {
            Some(found) => {
                line["other_window"] = serde_json::json!(true);
                found
            }
            None => elements,
        },
        _ => elements,
    };
    // Still nothing by that name in any control: the words on screen, by OCR of the window (the last
    // fallback; one screenshot, read on this computer).
    let elements = if exact.is_none() && matches!(kind.as_str(), "click" | "open") && position(heard).is_none() && ordinal.is_none() && mail_target(heard, &elements).is_none() && scored_shortlist(&kind, &elements, heard).is_empty() {
        let read = ocr_elements(in_app.as_ref().map(|(_, app)| *app));
        line["ocr"] = serde_json::json!(read.len());
        if scored_shortlist(&kind, &read, heard).is_empty() { elements } else { read }
    } else {
        elements
    };
    let (chosen, sure) = match kind.as_str() {
        "type" => {
            let text = typed_text(heard).ok_or("say type and then the words.")?;
            let paste = ButtonAction { kind: "PasteText".into(), value: text, steps: vec![] };
            // Already in a text box: type there.
            if elements.iter().any(|e| e.focused && roles_for("type").contains(&e.role.as_str())) {
                line["did"] = serde_json::json!("typed into the focused field");
                return Ok(Some(Outcome::Run { action: paste, label: "Type".into() }));
            }
            let picks = shortlist("type", &elements, heard);
            if picks.is_empty() {
                return Err("no text box here.".into());
            }
            let (i, _) = pick(&base, &elements, &picks, heard, window, line)?;
            let e = &elements[i];
            line["chosen"] = serde_json::json!(describe(e));
            did_focus(line, e)?;
            return Ok(Some(Outcome::Run { action: paste, label: format!("Type into {}", e.name) }));
        }
        "next_item" | "previous_item" => {
            let anchor = lock(&LAST).as_ref().filter(|(w, _)| w == window).map(|(_, name)| name.clone());
            (neighbour(&elements, anchor.as_deref(), if kind == "next_item" { 1 } else { -1 }).ok_or("no next or previous item in a list here.")?, 1.0)
        }
        _ if ordinal.is_some() => {
            let (pos, what) = ordinal.unwrap_or((0, OrdKind::Any));
            line["ordinal"] = serde_json::json!(pos);
            (pick_ordinal(&elements, pos, what)?, 1.0)
        }
        _ => match exact.or_else(|| mail_target(heard, &elements)).or_else(|| position(heard).and_then(|p| nth_item(&elements, p))) {
            Some(i) => (i, 1.0),
            None => {
                let scored = scored_shortlist(&kind, &elements, heard);
                line["scores"] = serde_json::json!(scored.iter().map(|&(i, s)| format!("{:.2} {}", s, describe(&elements[i]))).collect::<Vec<_>>());
                let Some(&(_, top)) = scored.first() else {
                    if opening {
                        line["route"] = serde_json::json!("today");
                        return Ok(None);
                    }
                    return Err(if words.is_empty() { "nothing is selected here.".into() } else { format!("nothing called “{words}” here.") });
                };
                // A clear winner by name is clicked; D1 decides only between near ties.
                let ties: Vec<usize> = scored.iter().filter(|&&(_, s)| s >= top - CLOSE).map(|&(i, _)| i).collect();
                pick(&base, &elements, &ties, heard, window, line)?
            }
        },
    };
    let e = elements[chosen].clone();
    line["chosen"] = serde_json::json!(describe(&e));
    line["rect"] = serde_json::json!([e.rect.0, e.rect.1, e.rect.2, e.rect.3]);
    if list_items(&elements).contains(&chosen) {
        *lock(&LAST) = Some((window.to_string(), e.name.clone()));
    }
    let field = mail_target(heard, &elements) == Some(chosen);
    finish(e, sure, field, heard, line)
}

/// Act on the chosen control: ask first when it is risky or unsure, focus a text box, else press it.
/// `field`: a mail field named by the user (focused, not pressed).
fn finish(e: Element, sure: f64, field: bool, heard: &str, line: &mut serde_json::Value) -> Result<Option<Outcome>, String> {
    let label = label_of(&e);
    if is_risky(&e.name) || sure < SURE {
        line["did"] = serde_json::json!("asked first");
        #[cfg(windows)]
        point(e.rect, Duration::from_secs(4));
        let summary = if sure < SURE { format!("Not sure. {label}?") } else { format!("{label}?") };
        *lock(&WAITING) = Some(e);
        let action = ButtonAction { kind: "ScreenControl".into(), value: String::new(), steps: vec![] };
        return Ok(Some(Outcome::Ask { action, summary, label }));
    }
    // A text box (or a mail's To row or body) gets the typing cursor, not a press (owner test
    // 2026-12-16: "go to the subject" pressed Proton's Subject box).
    if matches!(e.role.as_str(), "Edit" | "ComboBox" | "Document") || field {
        did_focus(line, &e)?;
        return Ok(Some(Outcome::Done(format!("Go to {}", if e.name.is_empty() { target_words(heard).join(" ") } else { e.name.clone() }))));
    }
    let acted = Instant::now();
    #[cfg(windows)]
    let dialog = oasis_win::window::foreground_window();
    let (did, via) = press_as(&e, line["kind"] == "open");
    line["act_ms"] = serde_json::json!(acted.elapsed().as_millis() as u64);
    line["did"] = serde_json::json!(did);
    line["via"] = serde_json::json!(via);
    if did == "gone" {
        return Err("the screen changed; nothing was pressed.".into());
    }
    #[cfg(windows)]
    if did == "pressed" && ends_dialog(&e) {
        if let Some(then) = click_if_still_open(&e, dialog) {
            line["dialog"] = serde_json::json!(then);
        }
    }
    Ok(Some(Outcome::Done(label)))
}

/// A button that ends a dialog ("Save", "Open", "OK").
fn ends_dialog(e: &Element) -> bool {
    e.role == "Button" && matches!(e.name.trim().trim_start_matches('&').to_lowercase().as_str(), "save" | "open" | "ok" | "yes" | "replace" | "done" | "finish")
}

/// Windows can take a UI Automation press on a dialog's button and do nothing (owner 2026-12-19:
/// Notepad's Save as stayed open after two presses). When `dialog` is still the window in front,
/// with the same title, a moment later, the button is clicked as a person would. Returns what
/// happened then, for the log; `None` when the dialog had closed.
#[cfg(windows)]
fn click_if_still_open(e: &Element, dialog: Option<oasis_win::window::WindowId>) -> Option<&'static str> {
    use oasis_win::window::{foreground_window, window_title};
    let dialog = dialog?;
    let title = window_title(dialog);
    let open = || {
        let until = Instant::now() + Duration::from_millis(1200);
        loop {
            if foreground_window() != Some(dialog) || window_title(dialog) != title {
                return false;
            }
            if Instant::now() >= until {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    if !open() {
        return None;
    }
    let (x, y) = e.centre();
    if oasis_win::input::click_and_return(x, y).is_err() {
        return Some("still open; the click failed");
    }
    Some(if open() { "still open; clicked, and it is still open" } else { "still open; clicked, then it closed" })
}

/// One numbered label for the overlay: its number (1 up) and the control's screen rectangle.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Badge {
    pub n: usize,
    pub rect: (i32, i32, i32, i32),
}

type LabelSink = Arc<dyn Fn(Option<Vec<Badge>>) + Send + Sync>;
/// Draws the labels (`Some`) or takes them down (`None`); set by the desktop app.
static LABEL_SINK: Mutex<Option<LabelSink>> = Mutex::new(None);

pub fn set_label_sink(sink: impl Fn(Option<Vec<Badge>>) + Send + Sync + 'static) {
    *lock(&LABEL_SINK) = Some(Arc::new(sink));
}

/// The labels on screen: the window they belong to, when, and the controls (label n is `items[n - 1]`).
struct Shown {
    window: isize,
    at: Instant,
    items: Vec<Element>,
}

static SHOWN: Mutex<Option<Shown>> = Mutex::new(None);
const LABELS_FOR: Duration = Duration::from_secs(30);

fn hide_labels() {
    if lock(&SHOWN).take().is_some() {
        if let Some(sink) = lock(&LABEL_SINK).clone() {
            sink(None);
        }
    }
}

fn front_id() -> isize {
    #[cfg(windows)]
    {
        front_target().map_or(0, |w| w.0)
    }
    #[cfg(not(windows))]
    0
}

/// Read the window in front and draw a number on each control. They end after 30 s, or when another
/// window is in front.
fn show_labels() -> Result<(), String> {
    if let Some(why) = admin_block() {
        return Err(why);
    }
    let window = front_id();
    let elements = read_elements();
    let items: Vec<Element> = label_targets(&elements).into_iter().map(|i| elements[i].clone()).collect();
    if items.is_empty() {
        return Err("nothing to number here.".into());
    }
    let badges = items.iter().enumerate().map(|(i, e)| Badge { n: i + 1, rect: e.rect }).collect();
    let at = Instant::now();
    *lock(&SHOWN) = Some(Shown { window, at, items });
    match lock(&LABEL_SINK).clone() {
        Some(sink) => sink(Some(badges)),
        None => {
            lock(&SHOWN).take();
            return Err("numbers are not available here.".into());
        }
    }
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(400));
        let mine = lock(&SHOWN).as_ref().is_some_and(|s| s.at == at);
        if !mine {
            return; // taken down, or replaced by a newer set
        }
        if at.elapsed() > LABELS_FOR || front_id() != window {
            hide_labels();
            return;
        }
    });
    Ok(())
}

/// "show numbers", "hide numbers", "click 12", "type hello in 7".
fn labels_step(cmd: LabelCmd, window: &str, line: &mut serde_json::Value) -> Result<Option<Outcome>, String> {
    line["route"] = serde_json::json!("screen");
    line["kind"] = serde_json::json!("labels");
    match cmd {
        LabelCmd::Show => {
            if window.ends_with("(oasis-desktop)") && !window.starts_with("OASIS (") {
                return Err("switch to the app you want first; OASIS is in front.".into());
            }
            show_labels()?;
            line["did"] = serde_json::json!("show numbers");
            Ok(Some(Outcome::Done("Show numbers".into())))
        }
        LabelCmd::Hide => {
            hide_labels();
            line["did"] = serde_json::json!("hide numbers");
            Ok(Some(Outcome::Done("Hide numbers".into())))
        }
        LabelCmd::Pick { n, text } => {
            let (same, items) = match lock(&SHOWN).as_ref() {
                Some(s) => (s.window == front_id(), s.items.clone()),
                None => return Ok(None),
            };
            hide_labels();
            if !same {
                return Err("the window changed; say show numbers again.".into());
            }
            let e = items.get(n - 1).cloned().ok_or_else(|| format!("there is no number {n}."))?;
            line["chosen"] = serde_json::json!(describe(&e));
            line["label"] = serde_json::json!(n);
            match text {
                Some(text) => {
                    did_focus(line, &e)?;
                    let paste = ButtonAction { kind: "PasteText".into(), value: text, steps: vec![] };
                    Ok(Some(Outcome::Run { action: paste, label: format!("Type into {n}") }))
                }
                None => finish(e, 1.0, false, "", line),
            }
        }
    }
}

/// A mail field named by the user ("go to the subject", "click on the body", "the to field"), in any
/// mail app: found by label and place, as the email task does.
fn mail_target(heard: &str, elements: &[Element]) -> Option<usize> {
    use oasis_core::voice::mail::{body_field, subject_field, to_field};
    let words = target_words(heard);
    let has = |w: &str| words.iter().any(|x| x == w);
    let lower = heard.to_lowercase();
    let lower = lower.trim_end_matches(['.', '?', '!']);
    if has("subject") {
        subject_field(elements)
    } else if has("body") {
        body_field(elements)
    } else if has("recipient") || has("recipients") || [" to field", " to box", " to bar", " to line"].iter().any(|t| lower.ends_with(t)) {
        to_field(elements)
    } else {
        None
    }
}

/// The words on screen in the window in front (its open dialog first), or in `app`'s window, read
/// by OCR as texts to click (by place: an OCR word has no control behind it).
fn ocr_elements(app: Option<&str>) -> Vec<Element> {
    if !OCR.load(Ordering::SeqCst) {
        return Vec::new();
    }
    #[cfg(windows)]
    {
        let window = match app {
            Some(app) => app_window(app),
            None => oasis_win::window::foreground_window().map(|w| oasis_win::window::open_dialog(w).unwrap_or(w)),
        };
        let Some(rect) = window.and_then(|w| oasis_win::desktop::read(w.0 as i64)).map(|s| s.visible) else { return Vec::new() };
        reader()
            .ocr((rect.left, rect.top, rect.right, rect.bottom), Duration::from_secs(4))
            .into_iter()
            .map(|t| Element { name: t.text, role: "Text".into(), rect: t.rect, ..Default::default() })
            .collect()
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        Vec::new()
    }
}

/// The window of an app by its name (`chrome`, `brave`): the top one, not minimized.
#[cfg(windows)]
fn app_window(app: &str) -> Option<oasis_win::window::WindowId> {
    oasis_win::desktop::app_windows()
        .into_iter()
        .filter(|w| w.process.eq_ignore_ascii_case(app) || w.process.to_lowercase().starts_with(&app.to_lowercase()))
        .find(|w| oasis_win::desktop::read(w.handle).is_some_and(|s| !s.minimized))
        .map(|w| oasis_win::window::WindowId(w.handle as isize))
}

#[cfg(not(windows))]
fn app_window(_app: &str) -> Option<()> {
    None
}

/// The first other window on screen (front to back, at most four, never minimized, never OASIS's
/// own) whose controls pass `test`: brought to the front and read again there, so a click lands on
/// it and not on a window covering it.
fn other_window_with(test: &dyn Fn(&[Element]) -> bool) -> Option<Vec<Element>> {
    if !OTHER_WINDOWS.load(Ordering::SeqCst) {
        return None;
    }
    #[cfg(windows)]
    {
        let front = oasis_win::window::foreground_window();
        let others: Vec<oasis_win::window::WindowId> = oasis_win::desktop::app_windows()
            .into_iter()
            .filter(|w| !w.process.eq_ignore_ascii_case("oasis-desktop"))
            .filter(|w| oasis_win::desktop::read(w.handle).is_some_and(|s| !s.minimized))
            .map(|w| oasis_win::window::WindowId(w.handle as isize))
            .filter(|w| Some(*w) != front)
            .take(4)
            .collect();
        for window in others {
            if test(&read_window(window)) {
                oasis_win::focus::activate(window);
                std::thread::sleep(Duration::from_millis(250));
                return Some(read_window(window));
            }
        }
        None
    }
    #[cfg(not(windows))]
    {
        let _ = test;
        None
    }
}

/// OASIS's own pop-up (the HUD, the guide) in front: the window under it is what the user looks at,
/// so it is brought forward and named instead (owner's log 2026-12-16: "Click on Voice" failed with
/// "OASIS HUD" in front). OASIS's main window ("OASIS") counts as a window like any other.
#[cfg(windows)]
fn past_own_popup(window: &str) -> Option<String> {
    if !window.ends_with("(oasis-desktop)") || window.starts_with("OASIS (") {
        return None;
    }
    let next = oasis_win::desktop::app_windows()
        .into_iter()
        .filter(|w| !w.process.eq_ignore_ascii_case("oasis-desktop") || w.title == "OASIS")
        .find(|w| oasis_win::desktop::read(w.handle).is_some_and(|s| !s.minimized))?;
    oasis_win::focus::activate(oasis_win::window::WindowId(next.handle as isize));
    std::thread::sleep(Duration::from_millis(200));
    Some(format!("{} ({})", next.title, next.process.to_lowercase()))
}

/// Why OASIS cannot act in the window in front: its program runs as administrator and OASIS does
/// not, so Windows shows OASIS only its frame (owner's Task Manager 2026-12-16).
fn admin_block() -> Option<String> {
    #[cfg(windows)]
    {
        if oasis_win::system::is_elevated() {
            return None;
        }
        let front = oasis_win::window::foreground_window()?;
        let front = oasis_win::window::open_dialog(front).unwrap_or(front);
        let pid = oasis_win::window::window_process_id(front)?;
        oasis_win::system::process_elevated(pid).then(|| {
            let title = oasis_win::window::window_title(front);
            let name = if title.trim().is_empty() { "This window".to_string() } else { title };
            format!("{name} runs as administrator. To click it, turn on Settings › General › Run as administrator.")
        })
    }
    #[cfg(not(windows))]
    None
}

/// Whether a box is a browser's own address bar ("Address and search bar" in Chrome and Edge,
/// "Search with Google or enter address" in Firefox), not a page's search box ("Search" on
/// YouTube). Stricter than `matching::address_bar`, which counts any box with "search" in its name.
fn is_address_bar_name(name: &str) -> bool {
    let n = name.to_lowercase();
    ["address", "url", "omnibox", "location"].iter().any(|w| n.contains(w))
}

/// The left-most search box (`address`: the browser's address bar, else the page's or app's own).
/// Never a whole page: a browser's page is a `Document` named for its title ("grock - Google
/// Search", "Search icon"), and clicking it hit the page's middle (owner 2026-12-17).
fn search_field(elements: &[Element], address: bool) -> Option<Element> {
    elements
        .iter()
        .filter(|e| e.role != "Document" && roles_for("type").contains(&e.role.as_str()))
        .filter(|e| e.name.to_lowercase().contains("search") && is_address_bar_name(&e.name) == address)
        .min_by_key(|e| (e.rect.0, e.rect.1))
        .cloned()
}

/// The message to send: what was said, or the clipboard when the words only point at it ("the message
/// I copied", owner 2026-12-17). Read now, so a later copy does not change what was asked for.
fn message_text(said: String) -> Result<String, String> {
    if !refers_to_clipboard(&said) {
        return Ok(said);
    }
    #[cfg(windows)]
    let copied = oasis_win::wispr::clipboard_text_settled();
    #[cfg(not(windows))]
    let copied: Option<String> = None;
    copied.map(|t| t.trim_end().to_string()).filter(|t| !t.is_empty()).ok_or_else(|| "nothing to send: the clipboard holds no text.".into())
}

/// Focus a text box for typing and log how; an error when it left the window.
fn did_focus(line: &mut serde_json::Value, e: &Element) -> Result<(), String> {
    let acted = Instant::now();
    let via = focus(e);
    line["act_ms"] = serde_json::json!(acted.elapsed().as_millis() as u64);
    line["did"] = serde_json::json!(if via.starts_with("click") { "clicked" } else { "focused" });
    line["via"] = serde_json::json!(via);
    if via == "gone" {
        return Err("the screen changed; nothing was typed.".into());
    }
    Ok(())
}

/// Give a text box the keyboard focus, with no pointer move when it allows. Returns how.
fn focus(e: &Element) -> String {
    #[cfg(windows)]
    {
        point(e.rect, Duration::from_millis(900));
        match act(e, true) {
            Acted::By(via) => {
                std::thread::sleep(Duration::from_millis(120));
                via
            }
            Acted::Gone => "gone".into(),
            // The focus never arrived: a real click gives it, then the pointer goes back.
            Acted::No | Acted::Row { .. } => click_in(e),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = e;
        "not on this system".into()
    }
}

/// A real click into a box, then the pointer goes back. For web mail: Gmail's page keeps its
/// keyboard focus where it was on a UI Automation focus, though the box then reads as focused, so
/// the typed name went elsewhere (owner's Gmail 2026-12-16).
#[cfg(windows)]
fn click_in(e: &Element) -> String {
    let (x, y) = e.centre();
    if oasis_win::input::click_and_return(x, y).is_ok() {
        std::thread::sleep(Duration::from_millis(250));
        "click".into()
    } else {
        "click failed".into()
    }
}

#[cfg(windows)]
fn click_into(e: &Element) -> String {
    point(e.rect, Duration::from_millis(900));
    click_in(e)
}

/// Stage 3 on its own thread: wait for WhatsApp, search `name`, open the top chat, check it is that
/// person's, and type `text` (the user's own words, owner 2026-12-16) into the message box. Never
/// sends: the Run answer to "Send to …?" does ([`approve`]). `done` gets the task's id (for that
/// question) once the text is typed, or why it failed. One log line with each step.
pub fn message_task(log: PathBuf, heard: String, name: String, text: String, done: MessageDone) -> u64 {
    let chosen = format!("message {name}");
    task(log, heard, "WhatsApp", "send_message", chosen, Box::new(move |steps| run_message(&name, &text, steps)), done)
}

/// Start a reply to a message in the chat open in WhatsApp, on its own thread, and type the answer when
/// there is one. Never sends: as for [`message_task`], Run does.
pub fn reply_task(log: PathBuf, heard: String, ask: oasis_core::voice::screen::ReplyTo, done: MessageDone) -> u64 {
    let chosen = format!("reply to {}", ask.quote);
    task(log, heard, "WhatsApp", "reply", chosen, Box::new(move |steps| run_reply(&ask, steps)), done)
}

/// Write the email `parts` in the mail app's `window` (the window in front when it was asked), on
/// its own thread: each field typed and checked; never sends (Run does, [`approve`]).
pub fn mail_task(log: PathBuf, heard: String, window: isize, parts: MailParts, asker: Asker, done: MessageDone) -> u64 {
    let chosen = format!("email to {}", parts.to);
    task(log, heard, "mail", "compose_mail", chosen, Box::new(move |steps| run_mail(window, &parts, steps, &asker)), done)
}

/// Search `text` in `window` on its own thread, each step checked (see `run_search`).
pub fn search_task(log: PathBuf, heard: String, window: isize, text: String, done: MessageDone) -> u64 {
    let chosen = format!("search {text}");
    task(log, heard, "search", "search", chosen, Box::new(move |steps| run_search(window, &text, steps)), done)
}

/// Shows a task's question ("To kaverdevaiah@…?") with its id; the answer comes through
/// [`approve`] (Run) or [`decline`] (Cancel, timeout, or another question already up).
pub type Asker = Box<dyn Fn(u64, String) + Send>;

/// The question a task waits on, and its answer once given.
static ASKED: Mutex<Option<(u64, Option<bool>)>> = Mutex::new(None);
static ANSWERED: std::sync::Condvar = std::sync::Condvar::new();

/// Ask the user mid-task and wait (up to 35 s) for Run or Cancel; `false` unless Run.
fn ask_user(asker: &Asker, question: String) -> bool {
    let id = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
    *lock(&ASKED) = Some((id, None));
    asker(id, question);
    let until = Instant::now() + Duration::from_secs(35);
    let mut asked = lock(&ASKED);
    loop {
        match *asked {
            Some((i, Some(yes))) if i == id => return yes,
            Some((i, None)) if i == id => {}
            _ => return false,
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        asked = ANSWERED.wait_timeout(asked, left).map_or_else(|e| e.into_inner().0, |(g, _)| g);
    }
}

/// Answer a task's question; `false` when `action` is not one.
fn answer(action: &ButtonAction, yes: bool) -> bool {
    if action.kind != "ScreenConfirm" {
        return false;
    }
    let id = action.value.parse::<u64>().unwrap_or(0);
    if let Some(asked) = lock(&ASKED).as_mut().filter(|(i, _)| *i == id) {
        asked.1 = Some(yes);
    }
    ANSWERED.notify_all();
    true
}

/// The user said Cancel to a screen-control question (or it timed out): a task waiting on it stops.
pub fn decline(action: &ButtonAction) -> bool {
    answer(action, false)
}

/// What a task does: its steps go in `steps`.
type TaskRun = Box<dyn FnOnce(&mut Vec<String>) -> Result<TaskDone, String> + Send>;

/// Run a typing task on its own thread: one log line with each step, then `done` (its id, and the
/// chat and text to ask about), and Run can send what it typed.
fn task(log: PathBuf, heard: String, window: &'static str, kind: &'static str, chosen: String, run: TaskRun, done: MessageDone) -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let id = now.as_millis() as u64;
    STOP.store(false, Ordering::SeqCst);
    *lock(&TYPED) = Some(Typed { id, log: log.clone(), ready: None, done: false });
    std::thread::spawn(move || {
        let started = Instant::now();
        let mut steps: Vec<String> = Vec::new();
        // A read cut short by stop fails with its own reason: the log says why it really ended.
        let result = run(&mut steps).map_err(|e| if alive().is_err() { STOPPED.to_string() } else { e });
        let did = match &result {
            Ok((did, _)) => did.clone(),
            Err(e) => e.clone(),
        };
        if let Some(t) = lock(&TYPED).as_mut().filter(|t| t.id == id) {
            t.ready = result.as_ref().ok().and_then(|(_, ready)| ready.clone());
            t.done = true;
        }
        done(match &result {
            Ok((_, Some(r))) => Ok((id, r.chat.clone(), if r.text.is_empty() { "mail".into() } else { r.text.clone() })),
            Ok((did, None)) => Ok((id, did.clone(), String::new())),
            Err(e) => Err(e.clone()),
        });
        let line = serde_json::json!({
            "id": id.to_string(), "at": now.as_secs(), "heard": heard, "window": window, "verdict": null,
            "route": "screen", "kind": kind, "kind_by": "rule", "confidence": 1.0,
            "chosen": chosen, "did": did,
            "error": result.err(), "steps": steps, "ms": started.elapsed().as_millis() as u64,
        });
        let _guard = lock(&LOG_LOCK);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&log) {
            let _ = writeln!(f, "{line}");
        }
    });
    id
}

/// The user said Run to "Send to …?": wait (up to 10 s) for task `id` to finish typing, put the focus
/// back in that chat's message box and press Enter. A failed or replaced task sends nothing.
fn send_typed(id: u64) {
    SENDING.store(true, Ordering::SeqCst);
    send_typed_inner(id);
    SENDING.store(false, Ordering::SeqCst);
}

fn send_typed_inner(id: u64) {
    let started = Instant::now();
    let (log, ready) = loop {
        match lock(&TYPED).as_ref() {
            Some(t) if t.id == id && t.done => break (t.log.clone(), t.ready.clone()),
            Some(t) if t.id == id && started.elapsed() < Duration::from_secs(10) => {}
            _ => return,
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let did = match ready {
        _ if alive().is_err() => "not sent: you said stop".to_string(),
        None => "not sent: nothing was typed".to_string(),
        #[cfg(windows)]
        Some(r) if r.mail.is_some() => send_mail_checked(&r),
        #[cfg(windows)]
        Some(r) => send_checked(&r),
        #[cfg(not(windows))]
        Some(_) => "not on this system".to_string(),
    };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let line = serde_json::json!({ "id": format!("{id}-run"), "at": now.as_secs(), "heard": "Run", "window": "WhatsApp", "verdict": null,
        "route": "screen", "kind": "send_message", "did": did, "ms": started.elapsed().as_millis() as u64 });
    let _guard = lock(&LOG_LOCK);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&log) {
        let _ = writeln!(f, "{line}");
    }
}

/// What the task did, and the typed message when there is one to send.
type TaskDone = (String, Option<Ready>);

/// WhatsApp's main window (the Store app's process is WhatsApp.Root), when it is running.
#[cfg(windows)]
fn whatsapp_main() -> Option<oasis_win::window::WindowId> {
    oasis_win::focus::main_windows_of("WhatsApp.Root").into_iter().chain(oasis_win::focus::main_windows_of("WhatsApp")).next()
}

/// Run: the same chat must still be open with the same text in its box; then Enter, and the box
/// must empty. Returns what happened, for the log.
#[cfg(windows)]
fn send_checked(r: &Ready) -> String {
    use oasis_core::voice::screen::{draft, message_box};
    use oasis_win::input::{send_key, KeyEvent};
    let window = oasis_win::window::WindowId(r.window);
    if oasis_win::window::foreground_window() != Some(window) {
        oasis_win::focus::activate(window);
    }
    let now = read_window(window);
    let Some(i) = message_box(&now, &r.chat) else { return format!("not sent: the chat {} is no longer open", r.chat) };
    if let Some(there) = draft(&now[i]) {
        if there != box_text(&r.text) {
            return format!("not sent: the box now holds “{there}”");
        }
    }
    let how = focus(&now[i]);
    if how == "gone" || how.starts_with("click failed") {
        return "not sent: could not reach the message box".into();
    }
    let enter = |release| send_key(KeyEvent { vk: 0x0D, release, scancode_only: false, extended: false });
    if enter(false).and_then(|_| enter(true)).is_err() {
        return "not sent: Windows refused the Enter key".into();
    }
    let started = Instant::now();
    loop {
        let now = read_window(window);
        match message_box(&now, &r.chat).map(|i| draft(&now[i])) {
            Some(Some(left)) if left.is_empty() => return format!("sent to {} (box by {how})", r.chat),
            Some(None) => return format!("Enter pressed in {}'s box (box text unreadable: not checked)", r.chat),
            _ if started.elapsed() > Duration::from_secs(2) => return "Enter pressed, but the text is still in the box: maybe not sent".into(),
            _ => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}

/// A fresh read of `window` until `test` holds on it, looking every 0.25 s up to `limit`.
#[cfg(windows)]
fn read_until(window: oasis_win::window::WindowId, limit: Duration, test: &dyn Fn(&[Element]) -> bool) -> Option<Vec<Element>> {
    let started = Instant::now();
    loop {
        let now = read_window(window);
        if test(&now) {
            return Some(now);
        }
        if started.elapsed() >= limit || alive().is_err() {
            return None;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Press and release `vk`, with Ctrl held when `ctrl`.
#[cfg(windows)]
fn tap(vk: u16, ctrl: bool) -> Result<(), String> {
    use oasis_win::input::{send_key, KeyEvent};
    alive()?;
    let k = |vk, release| send_key(KeyEvent { vk, release, scancode_only: false, extended: false });
    let ctrl_key = |release| if ctrl { k(0x11, release) } else { Ok(()) };
    ctrl_key(false).and_then(|_| k(vk, false)).and_then(|_| k(vk, true)).and_then(|_| ctrl_key(true)).map_err(|e| format!("Windows refused the keys: {e:?}"))
}

/// The search steps, each checked: the page's own search box (the address bar only when the page
/// has none), once it stays the same across two reads (a loading page rebuilds it); the words typed
/// over what was there and read back; Enter; and the window's title must then name the search.
#[cfg(windows)]
fn run_search(window: isize, text: &str, steps: &mut Vec<String>) -> Result<TaskDone, String> {
    use oasis_win::input::send_text;
    let window = oasis_win::window::WindowId(window);
    let front = || {
        if oasis_win::window::foreground_window() != Some(window) {
            oasis_win::focus::activate(window);
        }
    };
    let find = search_field;
    // 1. The box, steady: the page's own, else (after 5 s) the address bar.
    let started = Instant::now();
    let mut last: Option<Element> = None;
    let target = loop {
        alive()?;
        let now = read_window(window);
        let page = find(&now, false);
        if let (Some(p), Some(l)) = (&page, &last) {
            if p.rect == l.rect && p.name == l.name {
                break p.clone();
            }
        }
        if page.is_none() && started.elapsed() > Duration::from_secs(5) {
            break find(&now, true).ok_or("no search box here.")?;
        }
        last = page;
        std::thread::sleep(Duration::from_millis(300));
    };
    steps.push(format!("1 box {} after {} ms", describe(&target), started.elapsed().as_millis()));
    // 2. Typed over what was there, and the box must read the words; again on a fresh box when not.
    let want = box_text(text).to_lowercase();
    let holds = |e: &[Element]| find(e, false).or_else(|| find(e, true)).and_then(|b| b.value).map(|v| box_text(&v).to_lowercase());
    let mut typed = false;
    for attempt in 1..=2 {
        let now = read_window(window);
        let Some(b) = find(&now, is_address_bar_name(&target.name)) else { break };
        alive()?;
        front();
        let how = focus(&b);
        tap(0x41, true)?;
        send_text(text).map_err(|e| format!("could not type the search: {e:?}"))?;
        let got = read_until(window, Duration::from_millis(1500), &|e| holds(e).is_some_and(|v| v == want));
        let shown = holds(&read_window(window)).unwrap_or_default();
        steps.push(format!("2 typed ({how}), try {attempt}: box shows “{shown}”"));
        if got.is_some() {
            typed = true;
            break;
        }
    }
    if !typed {
        return Err(format!("the search box did not take “{text}”; nothing searched."));
    }
    // In an app (WhatsApp, File Explorer) the list filters as the words go in, and Enter would open
    // the first item: done here. In a web browser the search runs on Enter.
    const BROWSERS: [&str; 7] = ["chrome", "msedge", "brave", "firefox", "opera", "vivaldi", "arc"];
    let browser = oasis_win::window::window_process_id(window)
        .and_then(oasis_win::window::process_name)
        .is_some_and(|p| BROWSERS.iter().any(|b| p.to_lowercase().starts_with(b)));
    if !browser {
        return Ok((format!("typed the search {text}"), None));
    }
    // 3. Enter, and the window's title must name the search.
    alive()?;
    front();
    tap(0x0D, false)?;
    let words: Vec<String> = want.split_whitespace().filter(|w| w.chars().count() >= 3).map(str::to_string).collect();
    let named = |t: &str| {
        let t = t.to_lowercase();
        !words.is_empty() && words.iter().any(|w| t.contains(w.as_str()))
    };
    let waited = Instant::now();
    while waited.elapsed() < Duration::from_secs(5) {
        let title = oasis_win::window::window_title(window);
        if named(&title) {
            steps.push(format!("3 searched: “{title}”"));
            return Ok((format!("searched {text}"), None));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let title = oasis_win::window::window_title(window);
    Err(format!("pressed Enter, but the page is “{title}”, not the search for “{text}”."))
}

#[cfg(not(windows))]
fn run_search(_window: isize, _text: &str, _steps: &mut Vec<String>) -> Result<TaskDone, String> {
    Err("not on this system".into())
}

/// The email steps, each checked on a fresh read before the next (owner 2026-12-16: "deterministic,
/// like WhatsApp", for Proton Mail and any other mail app). A step that cannot be confirmed stops
/// the task with its reason; a mail that already has a subject or a recipient is left alone.
#[cfg(windows)]
fn run_mail(window: isize, p: &MailParts, steps: &mut Vec<String>, asker: &Asker) -> Result<TaskDone, String> {
    use oasis_core::voice::mail::{address_of, body_field, body_text, chosen, compose_button, subject_field, suggestion, to_field, Pick};
    use oasis_core::voice::screen::search_queries;
    use oasis_win::input::send_text;
    let window = oasis_win::window::WindowId(window);
    let front = || {
        if oasis_win::window::foreground_window() != Some(window) {
            oasis_win::focus::activate(window);
        }
    };
    let to_box = |e: &[Element]| to_field(e).filter(|&i| matches!(e[i].role.as_str(), "Edit" | "ComboBox"));
    // 1. A new mail open: its Subject box is there; else the new-message button opens one.
    alive()?;
    front();
    let now = read_window(window);
    if subject_field(&now).is_none() {
        let b = compose_button(&now).ok_or("no new-mail button here: open your mail first.")?;
        steps.push(format!("1 new mail ({})", press(&now[b]).1));
        read_until(window, Duration::from_secs(4), &|e| subject_field(e).is_some()).ok_or("the new mail did not open.")?;
    } else {
        steps.push("1 a new mail is open".into());
    }
    let now = read_until(window, Duration::from_secs(2), &|e| subject_field(e).is_some() && body_field(e).is_some()).ok_or("can't find this mail's subject and body.")?;
    let s = subject_field(&now).ok_or("no subject box")?;
    if let Some(v) = now[s].value.as_deref().map(box_text).filter(|v| !v.is_empty()) {
        return Err(format!("this mail already has the subject “{v}”; nothing typed."));
    }
    if let Some(c) = oasis_core::voice::mail::recipients(&now).first() {
        return Err(format!("this mail already goes to {c}; nothing typed."));
    }
    // 2. The recipient: the To box takes the name or address; the contact it suggests is clicked
    // (never Enter: that takes whichever one the app marked; owner's Proton 2026-12-16 took another
    // "Dhanush"); a doubtful one is asked about first; the To row must then show it as chosen.
    let mut to = Vec::new();
    if !p.to.is_empty() {
        let focus_to_box = |steps: &mut Vec<String>| -> Result<(), String> {
            let now = read_window(window);
            let t = to_field(&now).ok_or("no To box in this mail.")?;
            alive()?;
            front();
            let how = click_into(&now[t]);
            read_until(window, Duration::from_millis(1500), &|e| to_box(e).is_some_and(|i| e[i].focused)).ok_or("could not reach the To box; nothing typed.")?;
            steps.push(format!("2 To box ({how})"));
            Ok(())
        };
        let clear_box = || {
            let _ = tap(0x41, true).and_then(|_| tap(0x08, false));
        };
        focus_to_box(steps)?;
        // The suggestions under the To box, for what was said. Mail apps match the typed text
        // inside names and addresses ("dhanush science" finds nothing in "dhanushscience@…"), so
        // the whole name is tried, then each word's first letters, as for WhatsApp's search.
        let pick_for = |e: &[Element], who: &str| to_box(e).map_or(Pick::None, |t| suggestion(e, who, t));
        let address = p.to.contains('@');
        let queries = if address { vec![p.to.clone()] } else { search_queries(&p.to) };
        let mut found: Option<(Element, bool)> = None;
        for query in &queries {
            alive()?;
            front();
            clear_box();
            send_text(query).map_err(|e| format!("could not type the recipient: {e:?}"))?;
            // A sure match may come at once; a doubtful one is judged on the list once it is in.
            let now = read_until(window, Duration::from_secs(3), &|e| matches!(pick_for(e, &p.to), Pick::Sure(_))).unwrap_or_else(|| read_window(window));
            found = match pick_for(&now, &p.to) {
                Pick::Sure(i) => Some((now[i].clone(), true)),
                Pick::Unsure(i) => Some((now[i].clone(), false)),
                Pick::None => None,
            };
            steps.push(format!("2 typed “{query}”: {}", found.as_ref().map_or("no match".to_string(), |(e, sure)| format!("{} ({})", e.name, if *sure { "sure" } else { "not sure" }))));
            if found.is_some() {
                break;
            }
        }
        let item = match found {
            Some((item, true)) => item,
            Some((item, false)) => {
                // Asked first (owner 2026-12-16: "Kaver" listed "kaverdevaiah@…" but was skipped).
                // The box is emptied before the question: the question takes the focus, and a mail
                // app turns typed text left in a box it leaves into a recipient of its own.
                let full = address_of(&item.name);
                clear_box();
                if !ask_user(asker, format!("To {full}?")) {
                    return Err(format!("{full} was not confirmed; nothing typed."));
                }
                steps.push(format!("2 confirmed {full}"));
                focus_to_box(steps)?;
                clear_box();
                send_text(&full).map_err(|e| format!("could not type the recipient: {e:?}"))?;
                let now = read_until(window, Duration::from_secs(3), &|e| matches!(pick_for(e, &full), Pick::Sure(_))).ok_or_else(|| format!("{full} is no longer suggested; nothing typed."))?;
                let Pick::Sure(i) = pick_for(&now, &full) else { return Err(format!("{full} is no longer suggested; nothing typed.")) };
                now[i].clone()
            }
            None if address => {
                tap(0x0D, false)?;
                steps.push("2 address typed, no contact listed (Enter)".into());
                Element { name: p.to.clone(), ..Default::default() }
            }
            None => {
                clear_box();
                return Err(format!("no contact matches {}; nothing typed.", p.to));
            }
        };
        if !item.role.is_empty() {
            alive()?;
            front();
            let how = press(&item).1;
            steps.push(format!("2 contact {} ({how})", item.name));
        }
        let want = address_of(&item.name).to_lowercase();
        let took = |c: &String| c.to_lowercase() == want || item.name.to_lowercase().contains(&c.to_lowercase());
        let now = read_until(window, Duration::from_millis(2500), &|e| to_box(e).is_some_and(|i| chosen(e, i).iter().any(took))).ok_or_else(|| format!("{} was not taken as the recipient; nothing else typed.", p.to))?;
        to = to_box(&now).map(|i| chosen(&now, i)).unwrap_or_default();
        steps.push(format!("2 To = {} (checked)", to.join(", ")));
    }
    // 3. The subject: typed, and the box must read it.
    if !p.subject.is_empty() {
        let now = read_window(window);
        let s = subject_field(&now).ok_or("no subject box")?;
        alive()?;
        front();
        let how = click_into(&now[s]);
        send_text(&p.subject).map_err(|e| format!("could not type the subject: {e:?}"))?;
        read_until(window, Duration::from_millis(1500), &|e| subject_field(e).is_some_and(|i| e[i].value.as_deref().map(box_text) == Some(box_text(&p.subject))))
            .ok_or("the subject did not take; not sent.")?;
        steps.push(format!("3 Subject ({how}) = “{}” (checked)", p.subject));
    }
    // 4. The body: at its start (above a signature), typed, and the body must hold it.
    if !p.body.is_empty() {
        let now = read_window(window);
        let b = body_field(&now).ok_or("no message body in this mail.")?;
        alive()?;
        front();
        let how = click_into(&now[b]);
        tap(0x24, true)?; // Ctrl+Home: before any signature
        send_text(&p.body).map_err(|e| format!("could not type the message: {e:?}"))?;
        let want = box_text(&p.body);
        let holds = |e: &[Element]| body_field(e).and_then(|b| body_text(e, b)).is_some_and(|t| box_text(&t).contains(&want));
        if read_until(window, Duration::from_millis(1500), &holds).is_some() {
            steps.push(format!("4 body ({how}) typed (checked)"));
        } else {
            let e = read_window(window);
            if body_field(&e).and_then(|b| body_text(&e, b)).is_some() {
                return Err("the message did not show in the body; not sent.".into());
            }
            steps.push(format!("4 body ({how}) typed (body text unreadable: not checked)"));
        }
    }
    if p.to.is_empty() {
        return Ok(("mail written; no recipient said, so nothing to send".into(), None));
    }
    Ok((format!("mail to {} ready; waiting for Run to send", to.join(", ")), Some(Ready { window: window.0, chat: p.subject.clone(), text: p.body.clone(), mail: Some(to) })))
}

#[cfg(not(windows))]
fn run_mail(_window: isize, _p: &MailParts, _steps: &mut Vec<String>, _asker: &Asker) -> Result<TaskDone, String> {
    Err("not on this system".into())
}

/// Run for an email: the same mail must still be open with the same recipients and subject; then
/// its Send button, and the mail must close.
#[cfg(windows)]
fn send_mail_checked(r: &Ready) -> String {
    use oasis_core::voice::mail::{body_field, send_button, subject_field};
    let window = oasis_win::window::WindowId(r.window);
    if oasis_win::window::foreground_window() != Some(window) {
        oasis_win::focus::activate(window);
    }
    let now = read_window(window);
    let Some(s) = subject_field(&now) else { return "not sent: the mail is no longer open".into() };
    if now[s].value.as_deref().map(box_text) != Some(box_text(&r.chat)) {
        return "not sent: the subject changed".into();
    }
    let to = oasis_core::voice::mail::recipients(&now);
    if r.mail.as_ref().is_some_and(|want| want.iter().any(|w| !to.contains(w))) {
        return "not sent: the recipients changed".into();
    }
    let Some(b) = send_button(&now, body_field(&now)) else { return "not sent: no Send button".into() };
    let how = press(&now[b]).1;
    match read_until(window, Duration::from_secs(6), &|e| subject_field(e).is_none()) {
        Some(_) => format!("sent ({how}): the mail closed"),
        None => "Send pressed, but the mail is still open: the mail app may be asking something".into(),
    }
}

#[cfg(not(windows))]
fn send_mail_checked(_r: &Ready) -> String {
    "not on this system".into()
}

/// Spotify by its window (Spotify Free cannot play through the Web API, owner 2026-12-18): a song
/// name opens Spotify's search page for it and plays the top result; a pick value
/// (`oasis_core::voice::command::spotify::PICK`, "play the first song") plays that row of the list
/// on screen. The flow was read from Spotify's window on 2026-12-18.
pub fn spotify_play(value: &str) -> Result<String, String> {
    #[cfg(windows)]
    return run_spotify_play(value);
    #[cfg(not(windows))]
    {
        let _ = value;
        Err("not on this system".into())
    }
}

#[cfg(windows)]
fn run_spotify_play(value: &str) -> Result<String, String> {
    use oasis_core::voice::command::spotify::{parse_pick, pick_play, play_buttons};
    let pick = parse_pick(value);
    let compact = |t: &str| t.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let want = compact(value);
    // The search box's text ("seven+nation+army"; the page title is the song playing, not the search).
    let searched = |e: &[Element]| e.iter().find(|x| x.role == "ComboBox").and_then(|x| x.value.as_deref()).is_some_and(|v| compact(v) == want);
    let rows = |e: &[Element]| play_buttons(e).iter().map(|(i, _)| e[*i].name.clone()).collect::<Vec<_>>();
    let playing = |e: &[Element]| e.iter().find_map(|x| x.name.strip_prefix("Now playing: ").map(str::to_string));
    // What was on screen before: rows of an older search are not this search's.
    let before = oasis_win::focus::main_windows_of("Spotify").into_iter().next().map(read_window).unwrap_or_default();
    let (was_searched, old_rows) = (searched(&before), rows(&before));
    if pick.is_none() {
        // The same page as clicking the search box and typing, without the clicks.
        oasis_win::shell::open(&format!("spotify:search:{}", crate::spotify::percent_encode(value)), None).map_err(|e| format!("could not open Spotify: {e:?}"))?;
    }
    // Spotify may be starting: up to 15 s for its window and, for a search, its box holding the
    // words and new rows (the same rows only when that search was already shown).
    let started = Instant::now();
    let (window, elements) = loop {
        if let Some(w) = oasis_win::focus::main_windows_of("Spotify").into_iter().next() {
            let e = read_window(w);
            let page = pick.is_some() || (searched(&e) && (was_searched || rows(&e) != old_rows));
            if page && !play_buttons(&e).is_empty() {
                // Rows can still be drawing: one more read a moment later.
                std::thread::sleep(Duration::from_millis(300));
                break (w, read_window(w));
            }
        }
        if started.elapsed() > Duration::from_secs(15) {
            return Err(if pick.is_some() { "Spotify shows no list to play from." } else { "Spotify's search showed no results." }.into());
        }
        std::thread::sleep(Duration::from_millis(300));
    };
    let (place, kind) = pick.unwrap_or((0, None));
    let i = pick_play(&play_buttons(&elements), place, kind).ok_or_else(|| format!("Spotify's list has no row {} {}.", place + 1, kind.unwrap_or("")).trim_end().to_string() + ".")?;
    alive()?;
    oasis_win::focus::activate(window);
    let was_playing = playing(&elements);
    // That row is the one playing: pressing it would pause it.
    if elements[i].name.starts_with("Pause") {
        return Ok(format!("{} is already playing.", was_playing.unwrap_or_else(|| elements[i].name["Pause".len()..].trim().to_string())));
    }
    let title = elements[i].name.strip_prefix("Play ").map(str::to_lowercase);
    let (did, _) = press(&elements[i]);
    if did != "pressed" && did != "clicked" {
        return Err(format!("could not press Play in Spotify ({did})."));
    }
    // Playing: the player bar names another song ("Now playing: Back In Black by AC/DC"), or the
    // row's own title, and shows Pause.
    let waited = Instant::now();
    while waited.elapsed() < Duration::from_secs(4) {
        let now = read_window(window);
        let song = playing(&now);
        let new = song != was_playing || title.as_ref().is_some_and(|t| song.as_ref().is_some_and(|s| s.to_lowercase().starts_with(t.as_str())));
        if new && now.iter().any(|e| e.role == "Button" && e.name == "Pause") {
            let row = elements[i].name.strip_prefix("Play ").map(str::to_string);
            return Ok(format!("Playing {} on Spotify.", song.or(row).unwrap_or_else(|| "it".into())));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Ok("Pressed Play in Spotify; it did not show that it plays.".into())
}

/// The message steps, each checked on a fresh read of WhatsApp before the next one (owner 2026-12-16:
/// "make it deterministic"). Any step that cannot be confirmed stops the task with its reason;
/// nothing is typed into a chat that is not confirmed open, and a draft already there is left alone.
#[cfg(windows)]
fn run_message(name: &str, text: &str, steps: &mut Vec<String>) -> Result<TaskDone, String> {
    use oasis_core::voice::screen::{draft, message_box, open_chat, pick_chat, search_box, search_queries};
    use oasis_win::input::{send_key, send_text, KeyEvent};
    // 1. WhatsApp's main window in front: that window only. Its page window (msedgewebview2) can be
    // in front too, but keys sent then reach nothing (measured 2026-12-16: Ctrl+A, Backspace "Ok",
    // the search box unchanged). Starting WhatsApp may take a moment, so wait up to 8 s.
    let waited = Instant::now();
    let mut last_try: Option<Instant> = None;
    let window = loop {
        alive()?;
        if let Some(main) = whatsapp_main() {
            if oasis_win::window::foreground_window() == Some(main) {
                break main;
            }
            // Starting it again does not always bring it forward (owner test 2026-12-16, Orca stayed
            // in front): bring it forward, once a second.
            if last_try.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
                last_try = Some(Instant::now());
                oasis_win::focus::activate(main);
            }
        }
        if waited.elapsed() > Duration::from_secs(8) {
            return Err("WhatsApp did not come to the front.".into());
        }
        std::thread::sleep(Duration::from_millis(150));
    };
    steps.push(format!("1 WhatsApp in front after {} ms", waited.elapsed().as_millis()));
    // Keys go to the window in front: put WhatsApp's main window back there before each step.
    let to_front = || {
        if oasis_win::window::foreground_window() != Some(window) {
            oasis_win::focus::activate(window);
        }
    };
    let key = |vk: u16| send_key(KeyEvent { vk, release: false, scancode_only: false, extended: false }).and_then(|_| send_key(KeyEvent { vk, release: true, scancode_only: false, extended: false }));
    let select_all = || {
        let ctrl = |release| send_key(KeyEvent { vk: 0x11, release, scancode_only: false, extended: false });
        let _ = ctrl(false).and_then(|_| key(0x41)).and_then(|_| ctrl(true));
    };
    // A fresh read until `test` holds on it, looking every 0.25 s up to `limit`.
    let until = |limit: Duration, test: &dyn Fn(&[Element]) -> bool| -> Option<Vec<Element>> {
        let started = Instant::now();
        loop {
            let now = read_window(window);
            if test(&now) {
                return Some(now);
            }
            if started.elapsed() >= limit || alive().is_err() {
                return None;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    };
    // A read once the chat list stopped changing: two reads 0.25 s apart list the same rows (up to
    // 2 s). WhatsApp redraws its list for a moment after the search changes (measured 2026-12-16: a
    // row picked on one read was another row on the next).
    let stable = || -> Vec<Element> {
        let rows = |e: &[Element]| e.iter().filter(|e| matches!(e.role.as_str(), "DataItem" | "ListItem")).map(|e| (e.name.clone(), e.rect)).collect::<Vec<_>>();
        let started = Instant::now();
        let mut last = read_window(window);
        loop {
            std::thread::sleep(Duration::from_millis(250));
            let now = read_window(window);
            if rows(&now) == rows(&last) || started.elapsed() > Duration::from_secs(2) {
                return now;
            }
            last = now;
        }
    };
    let search_value = |e: &[Element]| search_box(e).and_then(|i| e[i].value.as_deref().map(box_text));
    // Put `query` in the search box (empty: clear it) and check the box reads it back; two tries.
    let set_search = |query: &str, steps: &mut Vec<String>| -> Result<(), String> {
        for _ in 0..2 {
            let now = until(Duration::from_secs(3), &|e| search_box(e).is_some()).ok_or("WhatsApp's search box is not on screen.")?;
            let i = search_box(&now).ok_or("WhatsApp's search box is not on screen.")?;
            alive()?;
            to_front();
            let how = focus(&now[i]);
            select_all();
            // Backspace, not Delete: Delete needs the extended-key flag, else it is the number pad's.
            let typed = if query.is_empty() { key(0x08) } else { send_text(query) };
            typed.map_err(|e| format!("Windows refused the keys: {e:?}"))?;
            match until(Duration::from_millis(1500), &|e| search_value(e).is_none_or(|v| v == box_text(query))) {
                Some(after) => {
                    let checked = if search_value(&after).is_some() { "checked" } else { "not checked: unreadable" };
                    steps.push(format!("search box ({how}) = “{query}” ({checked})"));
                    return Ok(());
                }
                None => {
                    let shown = read_window(window);
                    let boxes: Vec<String> = shown.iter().filter(|e| e.role == "Edit").map(|e| format!("{:?}@{},{} {:?}", e.name, e.rect.0, e.rect.1, e.value)).collect();
                    steps.push(format!("search box ({how}) did not take “{query}”; text boxes now: {}", boxes.join(" | ")));
                }
            }
        }
        Err(format!("the search box did not take “{query}”; nothing typed."))
    };
    // "this chat": the chat already open, named by its message box; no search.
    let (chat, rest) = if name == oasis_core::voice::screen::OPEN_CHAT {
        let now = until(Duration::from_secs(2), &|e| open_chat(e).is_some()).ok_or("no chat is open in WhatsApp; say who the message is for.")?;
        let chat = open_chat(&now).ok_or("no chat is open in WhatsApp")?;
        steps.push(format!("4 the open chat: {chat}"));
        (chat, String::new())
    } else {
        // 2-3. The search box is there, and empty: text left from before filters the chat list.
        let first = until(Duration::from_secs(3), &|e| search_box(e).is_some()).ok_or("WhatsApp's search box is not on screen.")?;
        if let Some(old) = search_value(&first).filter(|v| !v.is_empty()) {
            steps.push(format!("2 old search “{old}” in the box: clear it"));
            set_search("", steps)?;
        }
        // "… to the VVCE group": a group is wanted, and "group" is not part of its name to match.
        let wants_group = name.split_whitespace().any(|w| w.eq_ignore_ascii_case("group"));
        let match_name = if wants_group && name.split_whitespace().count() > 1 {
            name.split_whitespace().filter(|w| !w.eq_ignore_ascii_case("group")).collect::<Vec<_>>().join(" ")
        } else {
            name.to_string()
        };
        // 4-5. The chat: in the list as it is when it is a sure match; else by search too (whole name,
        // each word's start, sound-alikes), keeping the best (owner's log 2026-12-16: "Kaver" took the
        // visible "KAVYA ATTE" at 0.68 and never searched).
        use oasis_core::voice::screen::SURE;
        let mut searched: Option<String> = None;
        let list = stable();
        let mut chosen = pick_chat(&list, &match_name, wants_group).map(|p| (list, p, None::<String>));
        if let Some((now, (i, s, _), _)) = &chosen {
            steps.push(format!("4 in the chat list: {} ({s:.2})", chat_title(&now[*i].name)));
        }
        if !chosen.as_ref().is_some_and(|(_, (_, s, _), _)| *s >= SURE) {
            for query in search_queries(&match_name) {
                set_search(&query, steps)?;
                searched = Some(query.clone());
                // Results come a moment later: look for a match up to 3 s, then choose on a stable read.
                let found = until(Duration::from_secs(3), &|e| pick_chat(e, &match_name, wants_group).is_some())
                    .map(|_| stable())
                    .and_then(|now| pick_chat(&now, &match_name, wants_group).map(|p| (now, p)));
                match found {
                    Some((now, p)) => {
                        steps.push(format!("5 searched “{query}”: {} ({:.2})", chat_title(&now[p.0].name), p.1));
                        let sure = p.1 >= SURE;
                        if chosen.as_ref().is_none_or(|(_, (_, best, _), _)| p.1 > *best) {
                            chosen = Some((now, p, Some(query.clone())));
                        }
                        if sure {
                            break;
                        }
                    }
                    None => steps.push(format!("5 searched “{query}”: no chat matches")),
                }
            }
            // The best came from another search, or from the plain list: show that list again.
            if let Some((_, _, from)) = &chosen {
                if searched.is_some() && *from != searched {
                    set_search(from.as_deref().unwrap_or(""), steps)?;
                }
            }
        }
        let searched = searched.is_some();
        let Some((rows, (row, _, rest), _)) = chosen else {
            if searched {
                let _ = set_search("", steps);
            }
            return Err(format!("no chat matches {name}; nothing typed."));
        };
        let chat = chat_title(&rows[row].name).to_string();
        // 6. Open it: click the row (found again by its title on a fresh read), then the message box
        // must be the one of this chat. One more click when not.
        let mut opened = None;
        for attempt in 1..=2 {
            let now = read_window(window);
            let target = now
                .iter()
                .find(|e| matches!(e.role.as_str(), "DataItem" | "ListItem") && same_chat(chat_title(&e.name), &chat))
                .cloned()
                .unwrap_or_else(|| rows[row].clone());
            alive()?;
            to_front();
            let how = press(&target).1;
            opened = until(Duration::from_millis(2500), &|e| message_box(e, &chat).is_some());
            steps.push(format!("6 click {chat} ({how}), try {attempt}: {}", if opened.is_some() { "open" } else { "not open" }));
            if opened.is_some() {
                break;
            }
        }
        if opened.is_none() {
            return Err(format!("clicked {chat} but its chat did not open; nothing typed."));
        }
        // 7. Leave the search empty, so the next message starts from the plain chat list.
        if searched {
            set_search("", steps)?;
        }
        (chat, rest)
    };
    // 8. The message box: reached, and holding no draft of the user's.
    let now = until(Duration::from_secs(2), &|e| message_box(e, &chat).is_some()).ok_or_else(|| format!("{chat}'s message box went away; nothing typed."))?;
    let boxed = now[message_box(&now, &chat).ok_or("no message box")?].clone();
    if let Some(there) = draft(&boxed).filter(|t| !t.is_empty()) {
        return Err(format!("{chat}'s message box already holds “{there}”; nothing typed."));
    }
    alive()?;
    to_front();
    let how = focus(&boxed);
    steps.push(format!("8 message box ({how}), empty: {}", if boxed.value.is_some() { "checked" } else { "not checked: unreadable" }));
    if how == "gone" || how.starts_with("click failed") {
        return Err(format!("could not reach {chat}'s message box; nothing typed."));
    }
    // A misheard name with no "saying" part: the words after the name are the message.
    let text = if text.is_empty() && !rest.is_empty() {
        steps.push(format!("the words after the name are the message: “{rest}”"));
        rest
    } else {
        text.to_string()
    };
    if text.is_empty() {
        return Ok((format!("opened {chat}"), None));
    }
    // 9. Type, and the box must read the words.
    alive()?;
    to_front();
    // The clipboard still holds it (a copied message): paste, which is instant and keeps its line
    // breaks. Typing a line break would press Enter and send half of it, so it never types one.
    if oasis_win::clipboard::get_text().is_some_and(|c| c.trim_end() == text) {
        tap(0x56, true)?;
        steps.push("9 pasted from the clipboard".into());
    } else if text.lines().count() > 1 {
        return Err("the clipboard changed before it could be pasted; nothing typed.".into());
    } else {
        send_text(&text).map_err(|e| format!("could not type the message: {e:?}"))?;
    }
    let want = box_text(&text);
    let after = until(Duration::from_millis(1500), &|e| message_box(e, &chat).is_some_and(|i| draft(&e[i]).is_none_or(|t| t == want)));
    match after.as_ref().and_then(|e| message_box(e, &chat).and_then(|i| draft(&e[i]))) {
        Some(_) => steps.push("9 typed, box text checked".into()),
        None if after.is_some() => steps.push("9 typed (box text unreadable: not checked)".into()),
        None => {
            let shown = read_window(window);
            let there = message_box(&shown, &chat).and_then(|i| draft(&shown[i])).unwrap_or_default();
            return Err(format!("typed into {chat}, but the box shows “{there}”; not sent."));
        }
    }
    Ok((format!("typed into {chat}; waiting for Run to send"), Some(Ready { window: window.0, chat, text, mail: None })))
}

/// The reply steps: find the message on screen (its controls, else its words by OCR), open its menu with
/// a right click, press Reply there, then type into the open chat as a message is ([`run_message`]).
#[cfg(windows)]
fn run_reply(ask: &oasis_core::voice::screen::ReplyTo, steps: &mut Vec<String>) -> Result<TaskDone, String> {
    use oasis_core::voice::screen::{find_message, message_box, open_chat, search_box, OPEN_CHAT};
    let window = whatsapp_main().ok_or("WhatsApp is not open.")?;
    if oasis_win::window::foreground_window() != Some(window) {
        oasis_win::focus::activate(window);
    }
    let now = read_until(window, Duration::from_secs(2), &|e| open_chat(e).is_some()).ok_or("no chat is open in WhatsApp.")?;
    let chat = open_chat(&now).ok_or("no chat is open in WhatsApp.")?;
    let typing = now[message_box(&now, &chat).ok_or("the chat's message box is not on screen.")?].rect;
    // Right of the chat list, whose rows show messages too, and between the chat's header and its box.
    let list = search_box(&now).map(|i| now[i].rect);
    let right = now.iter().map(|e| e.rect.2).max().unwrap_or(typing.2);
    let area = (list.map_or(0, |l| l.2), list.map_or(0, |l| l.1), right, typing.1);
    let (found, from) = match find_message(&now, area, ask) {
        Some((i, whole)) => (Some((now[i].clone(), whole)), "controls"),
        None => {
            let read = ocr_elements(None);
            (find_message(&read, area, ask).map(|(i, whole)| (read[i].clone(), whole)), "OCR")
        }
    };
    let Some((message, whole)) = found else {
        return Err(format!("no message on screen like “{}”; scroll to it first.", ask.quote));
    };
    steps.push(format!("1 message by {from}: {}", message.name.chars().take(60).collect::<String>()));
    let is_reply = |e: &Element| e.name.trim().eq_ignore_ascii_case("reply");
    // A "Reply" there before the menu opens is another control's.
    let before: Vec<_> = now.iter().filter(|e| is_reply(e)).map(|e| e.rect).collect();
    let fresh = |e: &[Element]| e.iter().position(|e| is_reply(e) && !before.contains(&e.rect));
    alive()?;
    invalidate();
    let (x, y) = message.centre();
    point(message.rect, Duration::from_millis(900));
    oasis_win::input::right_click_and_return(x, y).map_err(|e| format!("Windows refused the click: {e:?}"))?;
    let menu = match read_until(window, Duration::from_millis(2000), &|e| fresh(e).is_some()) {
        Some(menu) => menu,
        // The menu is drawn but not listed: its words, by OCR.
        None => ocr_elements(None),
    };
    let Some(item) = fresh(&menu) else {
        let _ = tap(0x1B, false);
        return Err("the message's menu showed no Reply; nothing typed.".into());
    };
    alive()?;
    let how = press(&menu[item]).1;
    steps.push(format!("2 Reply ({how})"));
    if how == "gone" || how.starts_with("click failed") {
        return Err("could not press Reply; nothing typed.".into());
    }
    if read_until(window, Duration::from_millis(1500), &|e| fresh(e).is_none()).is_none() {
        return Err("the message's menu stayed open; nothing typed.".into());
    }
    let text = if whole { "" } else { ask.text.as_str() };
    if text.is_empty() {
        return Ok((format!("replying to “{}”", message.name.chars().take(40).collect::<String>()), None));
    }
    run_message(OPEN_CHAT, &message_text(text.to_string())?, steps)
}

#[cfg(not(windows))]
fn run_reply(_ask: &oasis_core::voice::screen::ReplyTo, _steps: &mut Vec<String>) -> Result<TaskDone, String> {
    Err("not on this system".into())
}

#[cfg(not(windows))]
fn run_message(_name: &str, _text: &str, _steps: &mut Vec<String>) -> Result<TaskDone, String> {
    Err("not on this system".into())
}


#[cfg(windows)]
fn reader() -> &'static oasis_win::uia::FieldReader {
    static READER: std::sync::OnceLock<oasis_win::uia::FieldReader> = std::sync::OnceLock::new();
    READER.get_or_init(oasis_win::uia::FieldReader::new)
}

/// The controls of the window in front (empty off Windows or when it cannot be read). The same
/// control read twice (WhatsApp shows its page twice) is kept once.
fn read_elements() -> Vec<Element> {
    #[cfg(windows)]
    {
        front_target().map(read_window).unwrap_or_default()
    }
    #[cfg(not(windows))]
    Vec::new()
}

/// The window whose controls count as "in front".
#[cfg(windows)]
fn front_target() -> Option<oasis_win::window::WindowId> {
    // A dialog the window in front has open is what the user looks at (and the window behind
    // it is disabled while it is up).
    // The taskbar or an empty shell window in front (after "minimize all"): the desktop's icons
    // are what is on screen ("click on this pc", owner's log 2026-12-16: "nothing called pc").
    oasis_win::window::foreground_window()
        .map(|w| oasis_win::window::open_dialog(w).unwrap_or(w))
        .map(|w| if oasis_win::window::is_shell_window(w) { oasis_win::window::desktop_window().unwrap_or(w) } else { w })
}

/// A read made while the user was still speaking: (window, when, controls).
static PRE_READ: Mutex<Option<(isize, Instant, Vec<Element>)>> = Mutex::new(None);
static PRE_READING: AtomicBool = AtomicBool::new(false);
/// Bumped by every action, so a read that started before it is dropped.
static ACTED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
const PRE_READ_USE: Duration = Duration::from_millis(1500);
const PRE_READ_EVERY: Duration = PRE_READ_USE; // a read still usable is not made again

/// Whether a read of `held` that is `age` old still stands for the window in `front`.
fn pre_read_fresh(held: isize, front: isize, age: Duration) -> bool {
    held == front && age < PRE_READ_USE
}

/// OASIS acted (a press, typing, a key, a window change, an app launch): the next command reads again.
pub fn invalidate() {
    ACTED.fetch_add(1, Ordering::SeqCst);
    *lock(&PRE_READ) = None;
}

/// Live mode heard the user start to speak: read the window in front in the background, so the
/// command said next finds it read (E2). One read at a time, none while a read is still usable.
pub fn prefetch() {
    #[cfg(windows)]
    {
        if !enabled() || busy() || admin_block().is_some() || lock(&PRE_READ).as_ref().is_some_and(|(_, at, _)| at.elapsed() < PRE_READ_EVERY) {
            return;
        }
        if PRE_READING.swap(true, Ordering::SeqCst) {
            return;
        }
        std::thread::spawn(|| {
            let acted = ACTED.load(Ordering::SeqCst);
            if let Some(window) = front_target() {
                let elements = read_window(window);
                if ACTED.load(Ordering::SeqCst) == acted {
                    *lock(&PRE_READ) = Some((window.0, Instant::now(), elements));
                }
            }
            PRE_READING.store(false, Ordering::SeqCst);
        });
    }
}

/// The first read of a command: the one made while the user spoke when it still stands, else a fresh
/// one. `true`: it came from the cache. Never used by anything that acts or follows a task.
fn first_read() -> (Vec<Element>, bool) {
    #[cfg(windows)]
    if let (Some(front), Some((held, at, elements))) = (front_target(), lock(&PRE_READ).clone()) {
        if pre_read_fresh(held, front.0, at.elapsed()) {
            return (elements, true);
        }
    }
    (read_elements(), false)
}

/// The controls of one window, whatever is in front (OASIS's pop-up can take the front for a
/// moment: owner test 2026-12-16, the message steps read the pop-up and found no search box).
#[cfg(windows)]
fn read_window(window: oasis_win::window::WindowId) -> Vec<Element> {
    {
        let mut seen = std::collections::HashSet::new();
        let (read, found) = reader().screen_elements(window, Duration::from_millis(1500));
        found
            .into_iter()
            .filter(|e| seen.insert((e.role.clone(), e.name.clone(), e.rect)))
            .map(|e| Element { name: e.name, role: e.role, rect: e.rect, focused: e.focused, selected: e.selected, value: e.value, held: Some((read, e.index)) })
            .collect()
    }
}

/// The newest `n` log lines, newest first; unreadable lines are skipped.
pub fn recent(log: &Path, n: usize) -> Vec<serde_json::Value> {
    let text = std::fs::read_to_string(log).unwrap_or_default();
    text.lines()
        .rev()
        .filter_map(|l| serde_json::from_str(l).ok())
        .take(n)
        .collect()
}

/// Record the owner's right / wrong on the line with this id.
pub fn set_verdict(log: &Path, id: &str, ok: bool) -> Result<(), String> {
    let _guard = lock(&LOG_LOCK);
    let text = std::fs::read_to_string(log).map_err(|e| e.to_string())?;
    let mut found = false;
    let out: Vec<String> = text
        .lines()
        .map(|l| match serde_json::from_str::<serde_json::Value>(l) {
            Ok(mut v) if v.get("id").and_then(|i| i.as_str()) == Some(id) => {
                found = true;
                v["verdict"] = serde_json::json!(if ok { "right" } else { "wrong" });
                v.to_string()
            }
            _ => l.to_string(),
        })
        .collect();
    if !found {
        return Err("That entry is no longer in the log.".into());
    }
    std::fs::write(log, out.join("\n") + "\n").map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Owner 2026-12-21: left unused 10 minutes, the server stops; never in live mode or during a task.
    #[test]
    fn the_server_stops_after_ten_minutes_unused_unless_live_or_busy() {
        let min = |m: u64| Duration::from_secs(m * 60);
        assert!(!should_stop(min(9), false, false), "9 minutes: kept");
        assert!(should_stop(min(10), false, false), "10 minutes: stopped");
        assert!(!should_stop(min(60), true, false), "live mode keeps it");
        assert!(!should_stop(min(60), false, true), "a task under way keeps it");
    }

    #[test]
    fn a_dialogs_closing_button_is_checked() {
        let b = |name: &str, role: &str| Element { name: name.into(), role: role.into(), ..Default::default() };
        assert!(ends_dialog(&b("Save", "Button")) && ends_dialog(&b("&Open", "Button")) && ends_dialog(&b("OK", "Button")));
        assert!(!ends_dialog(&b("Save as type:", "ComboBox")) && !ends_dialog(&b("Save", "MenuItem")) && !ends_dialog(&b("Cancel", "Button")));
    }

    #[test]
    fn a_read_made_while_speaking_stands_only_for_the_same_window_and_a_short_time() {
        assert!(pre_read_fresh(7, 7, Duration::from_millis(1400)));
        assert!(!pre_read_fresh(7, 8, Duration::from_millis(100)));
        assert!(!pre_read_fresh(7, 7, Duration::from_millis(1500)));
    }

    fn temp_log(text: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "oasis-sc-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("log.jsonl");
        std::fs::write(&p, text).unwrap();
        p
    }

    /// A models folder of this test only: d1-2B, the runtime, a record, and a note of the owner's.
    fn models_dir_with_d1(name: &str, polish: bool) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("oasis-sc-remove-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir); // only this test's own folder, named with its process id
        std::fs::create_dir_all(dir.join("llm/d1-2b")).unwrap();
        std::fs::create_dir_all(oasis_core::voice::models::runtime_dir(&dir)).unwrap();
        for file in ["llm/d1-2b/d1-2B-Q4_K_M.gguf", "llm/d1-2b/LICENSE", "llm/d1-2b/NOTICE", "llm/d1-2b/my-own-note.txt"] {
            std::fs::write(dir.join(file), "x").unwrap();
        }
        std::fs::write(files(&dir).0.join("llama-server.exe"), "x").unwrap();
        if polish {
            std::fs::create_dir_all(dir.join("llm/s1-mini")).unwrap();
        }
        let record = oasis_core::voice::models::screen_files().map(|f| format!(r#"{{"path":"{}","sha256":"{}","unzip":{}}}"#, f.path, f.sha256, f.unzip)).collect::<Vec<_>>();
        std::fs::write(dir.join("installed.json"), format!("[{}]", record.join(","))).unwrap();
        dir
    }

    #[test]
    fn deleting_the_model_keeps_the_runtime_only_for_the_polish_model_and_the_owners_own_files() {
        let with_polish = models_dir_with_d1("polish", true);
        assert!(files(&with_polish).1.is_file(), "the model");
        remove_model(&with_polish).unwrap();
        assert!(!with_polish.join("llm/d1-2b/d1-2B-Q4_K_M.gguf").exists());
        assert!(!with_polish.join("llm/d1-2b/LICENSE").exists());
        assert!(with_polish.join("llm/d1-2b/my-own-note.txt").is_file(), "not the app's file: stays, and so does its folder");
        assert!(files(&with_polish).0.join("llama-server.exe").is_file(), "the polish model shares the runtime");
        assert!(!std::fs::read_to_string(with_polish.join("installed.json")).unwrap().contains("d1-2b"), "forgotten in the record");
        remove_model(&with_polish).unwrap(); // nothing left to delete is not an error
        let _ = std::fs::remove_dir_all(&with_polish);

        let alone = models_dir_with_d1("alone", false);
        std::fs::remove_file(alone.join("llm/d1-2b/my-own-note.txt")).unwrap();
        remove_model(&alone).unwrap();
        assert!(!alone.join("llm/d1-2b").exists(), "an empty folder goes");
        assert!(!files(&alone).0.exists(), "nothing else uses the runtime");
        assert_eq!(std::fs::read_to_string(alone.join("installed.json")).unwrap().trim_matches(['[', ']', '\n', ' ']), "");
        let _ = std::fs::remove_dir_all(&alone);
    }

    #[test]
    fn a_search_box_is_never_the_whole_page() {
        let el = |name: &str, role: &str, x: i32| Element { name: name.into(), role: role.into(), rect: (x, 0, x + 100, 20), ..Default::default() };
        let google = [el("grock - Google Search", "Document", 0), el("Search", "ComboBox", 150), el("Address and search bar", "Edit", 50)];
        assert_eq!(search_field(&google, false).map(|e| e.role), Some("ComboBox".into()));
        assert_eq!(search_field(&google, true).map(|e| e.role), Some("Edit".into()));
        // A new tab whose only "search" is the page itself: no page box, so the address bar is used.
        let new_tab = [el("Search icon", "Document", 0), el("Address and search bar", "Edit", 50)];
        assert!(search_field(&new_tab, false).is_none());
    }

    #[test]
    fn a_page_search_box_is_not_the_address_bar() {
        assert!(is_address_bar_name("Address and search bar"));
        assert!(is_address_bar_name("Search with Google or enter address"));
        assert!(!is_address_bar_name("Search"));
        assert!(!is_address_bar_name("Search or start a new chat"));
    }

    #[test]
    fn recent_is_newest_first_capped_and_skips_bad_lines() {
        let log = temp_log("{\"id\":\"1\"}\nnot json\n{\"id\":\"2\"}\n{\"id\":\"3\"}\n");
        let ids: Vec<_> = recent(&log, 2)
            .iter()
            .map(|v| v["id"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(ids, ["3", "2"]);
    }

    #[test]
    fn verdict_changes_only_the_matching_line() {
        let log = temp_log("{\"id\":\"1\",\"verdict\":null}\n{\"id\":\"2\",\"verdict\":null}\n");
        set_verdict(&log, "2", false).unwrap();
        let all = recent(&log, 10);
        assert_eq!(all[0]["verdict"], "wrong");
        assert!(all[1]["verdict"].is_null());
        assert!(set_verdict(&log, "9", true).is_err());
    }
}
