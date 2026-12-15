//! Screen control (test, stage 2): D1-Omni on this computer sorts a spoken command into a kind,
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
use oasis_core::voice::screen::{is_risky, is_screen, key_for, list_items, neighbour, nth_item, position, roles_for, message_parts, name_score, rule_kind, scored_shortlist, search_text, MATCH, shortlist, target_words, typed_text, Element, KINDS};
use oasis_settings::Settings;

const SERVER_START: Duration = Duration::from_secs(60);
const ASK_LIMIT: Duration = Duration::from_secs(2);

struct Running {
    child: Child,
    base: String,
    ready: Arc<AtomicBool>,
}

static SERVER: Mutex<Option<Running>> = Mutex::new(None);
/// Whether the switch is on and the model files exist (set by [`sync`]).
static ENABLED: AtomicBool = AtomicBool::new(false);
static MISSING: AtomicBool = AtomicBool::new(false);
/// Appends from several dry-run threads must not interleave.
static LOG_LOCK: Mutex<()> = Mutex::new(());

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn files(models_dir: &Path) -> (PathBuf, PathBuf) {
    (
        models_dir.join("runtime").join("llama-vulkan"),
        models_dir
            .join("llm")
            .join("d1-omni")
            .join("d1-omni-600M-Q8_0.gguf"),
    )
}

/// Start or stop the server to match `Voice.ScreenControl`.
pub fn sync(models_dir: &Path, settings: &Settings) {
    let wanted = settings
        .extra
        .get("Voice")
        .and_then(|v| v.get("ScreenControl"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let (runtime, gguf) = files(models_dir);
    let present = runtime.join("llama-server.exe").is_file() && gguf.is_file();
    MISSING.store(wanted && !present, Ordering::SeqCst);
    ENABLED.store(wanted, Ordering::SeqCst);
    let mut server = lock(&SERVER);
    if let Some(running) = server.as_mut() {
        if wanted && matches!(running.child.try_wait(), Ok(None)) {
            return;
        }
        stop_locked(&mut server);
    }
    if wanted && present {
        start_locked(&mut server, &runtime, &gguf);
    }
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
        .args([
            "--host",
            "127.0.0.1",
            "--port",
            &port.to_string(),
            "-ngl",
            "99",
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

pub fn enabled() -> bool {
    ENABLED.load(Ordering::SeqCst)
}

/// "off", "missing" (model or runtime not on disk), "loading" or "ready".
pub fn status() -> &'static str {
    if !enabled() {
        "off"
    } else if MISSING.load(Ordering::SeqCst) {
        "missing"
    } else if ready_base().is_some() {
        "ready"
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
    Message { name: String, launch: bool },
}

/// Typed instead of a written message until a writing model comes (owner, 2026-12-15).
pub const FILLER: &str = "Test from OASIS: one two three";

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
    let (key, confidence) = ask_choice(base, &format!("Window: {window}. User said: {heard}"), "Which element on the screen does the user mean?", criteria)?;
    line["pick_confidence"] = serde_json::json!(confidence);
    let i = key.strip_prefix('e').and_then(|n| n.parse::<usize>().ok()).and_then(|n| picks.get(n).copied()).ok_or_else(|| format!("unknown pick {key}"))?;
    Ok((i, confidence))
}

/// Press `e` with no pointer move when it allows; else click it and put the pointer back. A frame
/// shows the user what was pressed. Returns how.
fn press(e: &Element) -> &'static str {
    #[cfg(windows)]
    {
        oasis_win::highlight::flash(e.rect, Duration::from_millis(900));
        let (x, y) = e.centre();
        if reader().act_at(x, y, false, Duration::from_millis(800)) == oasis_win::uia_panel::Pressed::Invoked {
            return "pressed";
        }
        if oasis_win::input::click_and_return(x, y).is_ok() { "clicked" } else { "click failed" }
    }
    #[cfg(not(windows))]
    {
        let _ = e;
        "not on this system"
    }
}

/// The user said Run to a screen-control question: press the element it was about. `false`: the
/// question was not one of ours.
pub fn approve(action: &ButtonAction) -> bool {
    if action.kind != "ScreenControl" {
        return false;
    }
    if let Some(e) = lock(&WAITING).take() {
        press(&e);
    }
    true
}

/// Decide and act for a screen command. `None`: not a screen command, or the model is not ready;
/// the phrase then goes the normal way. Each call adds one log line.
pub fn handle(log: &Path, heard: &str, window: &str, is_app: &dyn Fn(&str) -> bool) -> Option<Outcome> {
    let started = Instant::now();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let mut line = serde_json::json!({ "id": now.as_millis().to_string(), "at": now.as_secs(), "heard": heard, "window": window, "verdict": null, "route": "today" });
    let outcome = decide(heard, window, is_app, &mut line);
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
    let Some(base) = ready_base() else {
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
            ask_choice(&base, &format!("Window in front: {window}. User said: {heard}"), "What does the user want to do on the screen?", criteria)?
        }
    };
    line["kind"] = serde_json::json!(kind);
    line["confidence"] = serde_json::json!(confidence);
    // "open X": an item on screen when one matches (a chat, an email); an app, a place or nothing
    // on screen goes the normal way (owner, 2026-12-16: "open someone's chat" in WhatsApp).
    let opening = kind == "open";
    let words = target_words(heard).join(" ");
    // The Desktop and File Explorer already open their items by name ("open anything", O11).
    if opening && (words.is_empty() || is_app(&words) || window.ends_with("(oasis-desktop)") || window.ends_with("(explorer)")) {
        return Ok(None);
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
        let (name, _text) = message_parts(heard).ok_or("say who the message is for: write a message to … saying …")?;
        line["did"] = serde_json::json!(format!("message {name}"));
        return Ok(Some(Outcome::Message { name, launch: !window.to_lowercase().contains("(whatsapp") }));
    }
    // OASIS's own window is never the target (owner's log: "click on search" pressed inside OASIS).
    if window.ends_with("(oasis-desktop)") {
        return Err("switch to the app you want first; OASIS is in front.".into());
    }
    let elements = read_elements();
    line["elements"] = serde_json::json!(elements.len());
    if elements.is_empty() {
        return Err("can't read this window.".into());
    }
    if searching {
        // "search X": type X into this app's own search box, the left-most when there are two
        // (WhatsApp: the chat list's box, not the one inside a chat). None: the normal web search.
        let Some(text) = search_text(heard) else { return Ok(None) };
        let Some(e) = elements
            .iter()
            .filter(|e| roles_for("type").contains(&e.role.as_str()) && e.name.to_lowercase().contains("search"))
            .min_by_key(|e| (e.rect.0, e.rect.1))
        else {
            line["route"] = serde_json::json!("today");
            return Ok(None);
        };
        line["chosen"] = serde_json::json!(describe(e));
        line["did"] = serde_json::json!(focus(e));
        let label = format!("Search {text}");
        return Ok(Some(Outcome::Run { action: ButtonAction { kind: "PasteText".into(), value: text, steps: vec![] }, label }));
    }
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
            line["did"] = serde_json::json!(focus(e));
            return Ok(Some(Outcome::Run { action: paste, label: format!("Type into {}", e.name) }));
        }
        "next_item" | "previous_item" => {
            let anchor = lock(&LAST).as_ref().filter(|(w, _)| w == window).map(|(_, name)| name.clone());
            (neighbour(&elements, anchor.as_deref(), if kind == "next_item" { 1 } else { -1 }).ok_or("no next or previous item in a list here.")?, 1.0)
        }
        _ => match position(heard).and_then(|p| nth_item(&elements, p)) {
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
    let label = label_of(&e);
    if is_risky(&e.name) || sure < SURE {
        line["did"] = serde_json::json!("asked first");
        #[cfg(windows)]
        oasis_win::highlight::flash(e.rect, Duration::from_secs(4));
        let summary = if sure < SURE { format!("Not sure. {label}?") } else { format!("{label}?") };
        *lock(&WAITING) = Some(e);
        let action = ButtonAction { kind: "ScreenControl".into(), value: String::new(), steps: vec![] };
        return Ok(Some(Outcome::Ask { action, summary, label }));
    }
    line["did"] = serde_json::json!(press(&e));
    Ok(Some(Outcome::Done(label)))
}

/// Give a text box the keyboard focus, with no pointer move when it allows. Returns how.
fn focus(e: &Element) -> &'static str {
    #[cfg(windows)]
    {
        oasis_win::highlight::flash(e.rect, Duration::from_millis(900));
        let (x, y) = e.centre();
        if reader().act_at(x, y, true, Duration::from_millis(1200)) == oasis_win::uia_panel::Pressed::Focused {
            std::thread::sleep(Duration::from_millis(120));
            return "focused";
        }
        // The focus never arrived: a real click gives it, then the pointer goes back.
        if oasis_win::input::click_and_return(x, y).is_ok() {
            std::thread::sleep(Duration::from_millis(250));
            "clicked"
        } else {
            "click failed"
        }
    }
    #[cfg(not(windows))]
    {
        let _ = e;
        "not on this system"
    }
}

/// Stage 3 on its own thread: wait for WhatsApp, search `name`, open the top chat, check it is that
/// person's, and type [`FILLER`] into the message box. Never sends. One log line with each step.
pub fn message_task(log: PathBuf, heard: String, name: String) {
    std::thread::spawn(move || {
        let started = Instant::now();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let mut steps: Vec<String> = Vec::new();
        let result = run_message(&name, &mut steps);
        let line = serde_json::json!({
            "id": now.as_millis().to_string(), "at": now.as_secs(), "heard": heard, "window": "WhatsApp", "verdict": null,
            "route": "screen", "kind": "send_message", "kind_by": "rule", "confidence": 1.0,
            "chosen": format!("message {name}"), "did": result.as_ref().map_or_else(|e| e.clone(), |d| d.clone()),
            "error": result.err(), "steps": steps, "ms": started.elapsed().as_millis() as u64,
        });
        let _guard = lock(&LOG_LOCK);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&log) {
            let _ = writeln!(f, "{line}");
        }
    });
}

#[cfg(windows)]
fn run_message(name: &str, steps: &mut Vec<String>) -> Result<String, String> {
    use oasis_win::input::{send_key, send_text, KeyEvent};
    // WhatsApp has two top windows, its own and a web view's; either is it.
    let whatsapp_in_front = || {
        oasis_win::window::foreground_window().filter(|&w| {
            oasis_win::window::window_process_id(w)
                .and_then(oasis_win::window::process_name)
                .is_some_and(|p| p.to_lowercase().contains("whatsapp") || oasis_win::window::window_title(w) == "WhatsApp")
        })
    };
    let waited = Instant::now();
    let window = loop {
        if let Some(w) = whatsapp_in_front() {
            break w;
        }
        if waited.elapsed() > Duration::from_secs(8) {
            return Err("WhatsApp did not come to the front.".into());
        }
        std::thread::sleep(Duration::from_millis(150));
    };
    steps.push(format!("WhatsApp in front after {} ms", waited.elapsed().as_millis()));
    // Typing goes to the window in front: put WhatsApp back there first.
    let to_front = || {
        if oasis_win::window::foreground_window() != Some(window) {
            oasis_win::focus::activate(window);
            std::thread::sleep(Duration::from_millis(150));
        }
    };
    // A just-opened WhatsApp builds its page a moment after the window shows.
    let find = |test: &dyn Fn(&Element) -> bool| -> Option<Element> {
        for _ in 0..10 {
            let found = read_window(window).into_iter().filter(|e| roles_for("type").contains(&e.role.as_str()) && test(e)).min_by_key(|e| (e.rect.0, e.rect.1));
            if found.is_some() {
                return found;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        None
    };
    let wanted: Vec<String> = name.to_lowercase().split_whitespace().map(str::to_string).collect();
    let wanted: Vec<&str> = wanted.iter().map(String::as_str).collect();
    // The chat row that best matches the name by OASIS's own matching (sound, slips, digits):
    // speech heard "Mayurada" for "MAYUR ANNA CHAIR", which WhatsApp's exact search never finds.
    let best_chat = || -> Option<(Element, f64)> {
        read_window(window)
            .into_iter()
            .filter(|e| matches!(e.role.as_str(), "DataItem" | "ListItem") && !e.name.is_empty())
            .map(|e| {
                let s = name_score(&wanted, &e.name);
                (e, s)
            })
            .filter(|(_, s)| *s >= MATCH)
            .max_by(|a, b| a.1.total_cmp(&b.1))
    };
    let key = |vk: u16, release: bool| send_key(KeyEvent { vk, release, scancode_only: false, extended: false });
    let chat = match best_chat() {
        Some(found) => {
            steps.push(format!("in the chat list: {} ({:.2})", found.0.name.chars().take(40).collect::<String>(), found.1));
            found
        }
        None => {
            let search = find(&|e| e.name.to_lowercase().contains("search")).ok_or("no search box in WhatsApp.")?;
            let short: String = wanted.first().map(|w| w.chars().take(3).collect()).unwrap_or_default();
            let mut found = None;
            for query in [name.to_string(), short] {
                if query.is_empty() {
                    continue;
                }
                to_front();
                steps.push(format!("search box ({})", focus(&search)));
                // Ctrl+A, so what is in the box is replaced.
                let _ = key(0x11, false).and_then(|_| key(0x41, false)).and_then(|_| key(0x41, true)).and_then(|_| key(0x11, true));
                send_text(&query).map_err(|e| format!("could not type the name: {e:?}"))?;
                std::thread::sleep(Duration::from_millis(900));
                found = best_chat();
                steps.push(format!("searched “{query}”: {}", found.as_ref().map_or("no match".to_string(), |(e, s)| format!("{} ({s:.2})", e.name.chars().take(40).collect::<String>()))));
                if found.is_some() {
                    break;
                }
            }
            found.ok_or_else(|| format!("no chat matches {name}; nothing typed."))?
        }
    };
    to_front();
    steps.push(format!("opened the chat ({})", press(&chat.0)));
    std::thread::sleep(Duration::from_millis(700));
    // WhatsApp names its message box "Type a message to <chat>": the check that the right chat opened.
    // The chat that was open before can show for a moment: wait up to 2 s for the new one.
    let mut tries = 0;
    let (boxed, chat, score) = loop {
        let boxed = find(&|e| e.name.to_lowercase().starts_with("type a message")).ok_or("no chat opened.")?;
        let chat = boxed.name.get("Type a message to ".len()..).unwrap_or(&boxed.name).to_string();
        let score = name_score(&wanted, &chat);
        tries += 1;
        if score >= MATCH || tries == 7 {
            break (boxed, chat, score);
        }
        std::thread::sleep(Duration::from_millis(300));
    };
    steps.push(format!("chat opened: {chat} ({score:.2})"));
    if score < MATCH {
        return Err(format!("the chat that opened is {chat}, not {name}; nothing typed."));
    }
    to_front();
    steps.push(format!("message box ({})", focus(&boxed)));
    send_text(FILLER).map_err(|e| format!("could not type the message: {e:?}"))?;
    Ok(format!("typed into {chat}; say “send it” to send"))
}

#[cfg(not(windows))]
fn run_message(_name: &str, _steps: &mut Vec<String>) -> Result<String, String> {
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
        oasis_win::window::foreground_window().map(read_window).unwrap_or_default()
    }
    #[cfg(not(windows))]
    Vec::new()
}

/// The controls of one window, whatever is in front (OASIS's pop-up can take the front for a
/// moment: owner test 2026-12-16, the message steps read the pop-up and found no search box).
#[cfg(windows)]
fn read_window(window: oasis_win::window::WindowId) -> Vec<Element> {
    {
        let mut seen = std::collections::HashSet::new();
        reader()
            .screen_elements(window, Duration::from_millis(1500))
            .into_iter()
            .filter(|e| seen.insert((e.role.clone(), e.name.clone(), e.rect)))
            .map(|e| Element { name: e.name, role: e.role, rect: e.rect, focused: e.focused, selected: e.selected })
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
