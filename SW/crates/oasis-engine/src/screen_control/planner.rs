//! A goal run by the user's own bigger model (owner 2026-12-16): each step the
//! model gets the window's controls as a numbered list (never a picture) and answers with tool
//! calls; they run, the list is read again, and so on until it answers without a call, the user
//! says stop, or [`MAX_STEPS`] pass. Risky steps ask first. What the user says meanwhile (live mode)
//! reaches the model's next turn. Pure parts: [`oasis_core::voice::planner`].

use std::io::BufRead as _;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use oasis_core::actions::ButtonAction;
use base64::Engine as _;
use oasis_core::voice::planner::{about_paying, adds_to_cart, changed, chord, controls, hands_over, is_claude, risky_chord, secret_field, Control, SYSTEM};
use oasis_core::voice::screen::{is_risky, Element};
use serde_json::{json, Value};

use super::{ask_user, lock, Asker};

/// The most model turns one goal may take.
/// Enough for an order of several items (search, add and check each, then the cart).
pub const MAX_STEPS: usize = 60;
/// How long a paused goal waits for the user (sign-in, payment).
const HAND_OVER_WAIT: Duration = Duration::from_secs(600);
/// The long edge of a sent picture.
const PICTURE_EDGE: u32 = 1280;
/// One request's limit: a slow provider must not hold the queue for good.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// Lists older than the newest two are replaced: their numbers no longer hold, and they cost tokens.
const KEEP_SCREENS: usize = 2;
const SCREEN_NOW: &str = "Screen now";
const STOPPED: &str = "Stopped.";
/// How often the screen is looked at while it settles (a 96×60 copy: about a millisecond).
const POLL: Duration = Duration::from_millis(50);
/// After a change, the screen has settled once it holds this long.
const QUIET: Duration = Duration::from_millis(300);
/// The most words said meanwhile kept for the next turn, and log lines kept for one goal.
const MAX_NOTES: usize = 20;
const MAX_LOG: usize = 400;

/// Where the goals go: the provider's address, the model, and the key (none for a server on this PC).
#[derive(Clone)]
pub struct Setup {
    pub base: String,
    pub model: String,
    pub key: Option<String>,
    /// Send a picture of the window in front when it changed.
    pub images: bool,
    /// Show the plan and wait for "continue" before the first action (Settings › Goals).
    pub ask_first: bool,
}

/// Runs an action through the engine's own worker (open an app or a page, press a shortcut).
pub type Act = Box<dyn Fn(ButtonAction) + Send>;
/// Tells the user something (a note on screen).
pub type Say = Box<dyn Fn(String) + Send>;
/// Shows the step on screen, with the goal's state: `working`, `yours` (the user's turn), `paused`
/// or `done`. Empty text takes it down.
pub type Show = Box<dyn Fn(String, &'static str) + Send>;

struct Run {
    stop: bool,
    notes: Vec<String>,
    /// The user's turn (sign-in, payment) until "continue".
    waiting: bool,
    /// Paused by the user until "continue".
    paused: bool,
}
static RUN: Mutex<Option<Run>> = Mutex::new(None);

/// A goal is being worked on.
pub fn running() -> bool {
    lock(&RUN).is_some()
}

/// Something the user said while the goal runs: it reaches the model's next turn.
pub fn steer(text: &str) {
    if let Some(run) = lock(&RUN).as_mut() {
        if run.notes.len() >= MAX_NOTES {
            run.notes.remove(0); // the newest words count most
        }
        run.notes.push(text.trim().to_string());
    }
}

/// The user did their part, or ends a pause: the goal goes on.
pub fn resume() {
    if let Some(run) = lock(&RUN).as_mut() {
        run.waiting = false;
        run.paused = false;
    }
}

/// Hold the goal before its next step, until [`resume`].
pub fn pause() {
    if let Some(run) = lock(&RUN).as_mut() {
        run.paused = true;
    }
}

/// A phrase said while a goal runs, by live mode or the talk button: stop, pause or continue are
/// done here (`Some`); anything else is for the caller.
pub fn control(text: &str) -> Option<Control> {
    if !running() {
        return None;
    }
    let c = oasis_core::voice::planner::control(text)?;
    match c {
        Control::Stop => {
            stop();
        }
        Control::Pause => pause(),
        Control::Resume => resume(),
    }
    Some(c)
}

/// Stop the goal before its next step; `true` when one was running.
pub fn stop() -> bool {
    match lock(&RUN).as_mut() {
        Some(run) => {
            run.stop = true;
            true
        }
        None => false,
    }
}

/// While the user paused the goal, wait; `true` once it is stopped.
fn hold(show: &Show) -> bool {
    let mut shown = false;
    loop {
        match lock(&RUN).as_ref() {
            Some(run) if run.stop => return true,
            Some(run) if run.paused => {}
            _ => {
                if shown {
                    show("Going on".into(), "working");
                }
                return false;
            }
        }
        if !shown {
            show("Paused. Say “continue”.".into(), "paused");
            shown = true;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

/// The provider and model from Settings › Screen control, with its key from the protected store
/// (`key_for(name)`). `None` when goals stay on this computer, or something needed is missing.
pub fn setup(settings: &oasis_settings::Settings, key_for: &dyn Fn(&str) -> Option<String>) -> Option<Setup> {
    use oasis_core::voice::planner::{endpoint, key_name, needs_key};
    let voice = settings.extra.get("Voice")?;
    let text = |k: &str| voice.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    if text("ScreenPlanner") != "provider" {
        return None;
    }
    let provider = Some(text("ScreenProvider")).filter(|p| !p.is_empty()).unwrap_or_else(|| "openai".into());
    let (base, model) = endpoint(&provider, &text("ScreenProviderUrl"), &text("ScreenProviderModel"))?;
    let key = key_for(&key_name(&provider));
    if needs_key(&provider) && key.is_none() {
        return None;
    }
    let images = voice.get("ScreenProviderImages").and_then(Value::as_bool).unwrap_or(true);
    let ask_first = voice.get("ScreenGoalAskFirst").and_then(Value::as_bool).unwrap_or(false);
    Some(Setup { base, model, key, images, ask_first })
}

fn agent() -> ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| ureq::Agent::config_builder().timeout_global(Some(REQUEST_TIMEOUT)).http_status_as_error(false).build().into()).clone()
}

/// The error text a provider gives, short.
fn why(status: u16, body: &str) -> String {
    let message = serde_json::from_str::<Value>(body).ok().and_then(|v| v.pointer("/error/message").and_then(Value::as_str).map(str::to_string));
    format!("the model's service answered {status}: {}", message.unwrap_or_else(|| body.chars().take(160).collect()))
}

/// The models the address offers this key, for the Settings list.
pub fn list_models(base: &str, key: Option<&str>) -> Result<Vec<String>, String> {
    let mut request = agent().get(format!("{}/models", base.trim_end_matches('/')));
    if let Some(key) = key {
        request = request.header("Authorization", format!("Bearer {key}"));
    }
    let mut response = request.call().map_err(|e| format!("could not reach {base}: {e}"))?;
    let status = response.status().as_u16();
    let body = response.body_mut().read_to_string().map_err(|e| e.to_string())?;
    if !(200..300).contains(&status) {
        return Err(why(status, &body));
    }
    let v: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let mut ids: Vec<String> = v["data"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str().map(str::to_string)).collect();
    ids.sort();
    Ok(ids)
}

/// The actions the model may call, in the OpenAI tools format (made once).
fn tools() -> &'static Value {
    static TOOLS: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    TOOLS.get_or_init(make_tools)
}

fn make_tools() -> Value {
    let f =|name: &str, about: &str, props: Value, required: &[&str]| {
        json!({"type": "function", "function": {"name": name, "description": about, "parameters": {"type": "object", "properties": props, "required": required}}})
    };
    let sensitive = json!({"type": "boolean", "description": "True when this sends, posts, buys, pays, submits or deletes."});
    json!([
        f("press", "Press (click) a control from the newest list by its number.", json!({"element": {"type": "integer"}, "sensitive": sensitive}), &["element"]),
        f("type_text", "Type text. With element, into that text box, replacing what it holds (append: add after it instead); with enter, press Enter after.", json!({"text": {"type": "string"}, "element": {"type": "integer"}, "append": {"type": "boolean"}, "enter": {"type": "boolean"}, "sensitive": sensitive}), &["text"]),
        f("key", "Press a key or a shortcut, such as Enter, Escape, Tab, Ctrl+L, Alt+Left, PageDown.", json!({"keys": {"type": "string"}, "sensitive": sensitive}), &["keys"]),
        f("scroll", "Scroll the window in front.", json!({"direction": {"type": "string", "enum": ["up", "down"]}}), &["direction"]),
        f("open", "Open an app by its name, or a web address in the browser.", json!({"target": {"type": "string"}}), &["target"]),
        f("hand_over", "Pause so the user can do a step only they may do (payment, sign-in, one-time code, CAPTCHA). They say continue when done.", json!({"reason": {"type": "string", "description": "What the user must do, in one short sentence."}}), &["reason"]),
        f("plan", "Show the user the steps you will take, before or while you act.", json!({"steps": {"type": "array", "items": {"type": "string"}, "description": "At most 8 steps, a few words each."}}), &["steps"]),
        f("wait", "Wait for something to load, up to 5 seconds.", json!({"seconds": {"type": "number"}}), &["seconds"]),
    ])
}

/// What the reader of one reply sends: each tool call as soon as it is complete, then the whole
/// reply (text and calls), or why it failed.
enum Piece {
    Call(Value),
    Reply(String, Vec<Value>),
    /// Why; `true` when the service refused the request before any answer (it may be asked again
    /// another way: without streaming, without pictures).
    Failed(String, bool),
}

/// A streamed reply (OpenAI chat format, `"stream": true`) put together piece by piece
/// does: its text, and its tool calls, each kept whole as the format writes it (extra fields too,
/// such as Gemini's thought signature, which must go back with the call).
#[derive(Default)]
struct Reply {
    content: String,
    /// Each call with the index the service gave it.
    calls: Vec<(Option<u64>, Value)>,
    /// How many calls were handed out to run.
    given: usize,
}

impl Reply {
    /// One `data:` piece; the calls it completed. A call is complete once its arguments are a whole
    /// JSON object, or the next call starts.
    fn feed(&mut self, piece: &Value) -> Vec<Value> {
        let delta = &piece["choices"][0]["delta"];
        if let Some(t) = delta["content"].as_str() {
            self.content.push_str(t);
        }
        let mut done = Vec::new();
        for part in delta["tool_calls"].as_array().into_iter().flatten() {
            let index = part["index"].as_u64();
            let at = match index {
                Some(i) => self.calls.iter().rposition(|(j, _)| *j == Some(i)),
                None => self.calls.len().checked_sub(1),
            };
            // Some services leave the index out, or number every call 0: a piece that names a call
            // without an index, or brings a new id, starts one.
            let named = part.pointer("/function/name").and_then(Value::as_str).is_some_and(|n| !n.is_empty());
            let id = part["id"].as_str().filter(|s| !s.is_empty());
            let starts = at.is_none_or(|at| {
                let had = self.calls[at].1["id"].as_str().unwrap_or("");
                (index.is_none() && named) || id.is_some_and(|id| !had.is_empty() && had != id)
            });
            let at = if starts {
                done.extend(self.complete(self.calls.len()));
                self.calls.push((index, json!({"id": "", "type": "function", "function": {"name": "", "arguments": ""}})));
                self.calls.len() - 1
            } else {
                at.unwrap_or_default()
            };
            merge(&mut self.calls[at].1, part);
            if at == self.given && self.calls[at].1["function"]["arguments"].as_str().is_some_and(|a| serde_json::from_str::<Value>(a).is_ok_and(|v| v.is_object())) {
                done.extend(self.complete(at + 1));
            }
        }
        done
    }

    /// The stream ended: the calls not handed out yet.
    fn finish(&mut self) -> Vec<Value> {
        self.complete(self.calls.len())
    }

    /// Hand out the calls before `upto`, each with an id (some services send none).
    fn complete(&mut self, upto: usize) -> Vec<Value> {
        let from = self.given;
        self.given = self.given.max(upto);
        let mut out = Vec::new();
        for (n, (_, call)) in self.calls[from..self.given].iter_mut().enumerate() {
            if call["id"].as_str().is_none_or(str::is_empty) {
                call["id"] = format!("call_{}", from + n).into();
            }
            out.push(call.clone());
        }
        out
    }
}

/// One piece of a streamed call added to the call so far: its arguments appended, the rest kept.
fn merge(call: &mut Value, part: &Value) {
    for (k, v) in part.as_object().into_iter().flatten() {
        match k.as_str() {
            "index" => {}
            "function" => {
                if let Some(n) = v["name"].as_str().filter(|_| call["function"]["name"] == "") {
                    call["function"]["name"] = n.into();
                }
                match &v["arguments"] {
                    Value::String(a) => {
                        if let Value::String(s) = &mut call["function"]["arguments"] {
                            s.push_str(a);
                        }
                    }
                    Value::Null => {}
                    other => call["function"]["arguments"] = other.to_string().into(), // an object, not text
                }
            }
            _ if call[k.as_str()].is_null() || call[k.as_str()] == "" => call[k.as_str()] = v.clone(),
            _ => {}
        }
    }
}

/// Ask the model. The reply is read on its own thread and comes in [`Piece`]s, so each call runs
/// while the rest is still being written, and a stop is heard while the model thinks.
fn ask(setup: &Setup, messages: &[Value], stream: bool) -> Result<Receiver<Piece>, String> {
    // Borrowed, not copied into a new JSON value: the messages hold the newest picture.
    #[derive(serde::Serialize)]
    struct Body<'a> {
        model: &'a str,
        messages: &'a [Value],
        tools: &'a Value,
        tool_choice: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        temperature: Option<u8>,
        stream: bool,
    }
    let body = serde_json::to_vec(&Body { model: &setup.model, messages, tools: tools(), tool_choice: "auto", temperature: (!is_claude(&setup.model)).then_some(0), stream }).map_err(|e| e.to_string())?;
    let (tx, rx) = mpsc::channel();
    let setup = setup.clone();
    std::thread::spawn(move || read_reply(&setup, body, &tx));
    Ok(rx)
}

fn read_reply(setup: &Setup, body: Vec<u8>, tx: &Sender<Piece>) {
    let send = |p: Piece| tx.send(p).is_ok();
    let mut request = agent().post(format!("{}/chat/completions", setup.base.trim_end_matches('/'))).header("Content-Type", "application/json");
    if let Some(key) = &setup.key {
        request = request.header("Authorization", format!("Bearer {key}"));
    }
    let mut response = match request.send(body) {
        Ok(r) => r,
        Err(e) => {
            send(Piece::Failed(format!("could not reach the model's service: {e}"), false));
            return;
        }
    };
    let status = response.status().as_u16();
    let sse = response.headers().get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|t| t.contains("event-stream"));
    if !(200..300).contains(&status) || !sse {
        // Refused, or answered in one piece (a service that does not stream).
        let whole = response.body_mut().read_to_string().map_err(|e| e.to_string()).and_then(|text| {
            if !(200..300).contains(&status) {
                return Err(why(status, &text));
            }
            let mut v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
            let message = v.pointer_mut("/choices/0/message").map(Value::take).ok_or("the model's service sent no answer")?;
            let calls = message["tool_calls"].as_array().cloned().unwrap_or_default();
            Ok((message["content"].as_str().unwrap_or("").to_string(), calls))
        });
        match whole {
            Ok((content, calls)) => {
                if calls.iter().all(|c| send(Piece::Call(c.clone()))) {
                    send(Piece::Reply(content, calls));
                }
            }
            Err(e) => {
                send(Piece::Failed(e, !(200..300).contains(&status)));
            }
        }
        return;
    }
    let mut reply = Reply::default();
    // One line at a time, never the whole body; 10 MB at most, as a whole answer.
    let reader = std::io::BufReader::new(response.body_mut().with_config().limit(10 * 1024 * 1024).reader());
    for line in reader.lines() {
        let line = match line {
            Ok(l) => l,
            Err(e) => {
                send(Piece::Failed(format!("the model's answer broke off: {e}"), false));
                return;
            }
        };
        let Some(data) = line.strip_prefix("data:").map(str::trim) else { continue };
        if data == "[DONE]" {
            break;
        }
        let Ok(v) = serde_json::from_str::<Value>(data) else { continue };
        if let Some(m) = v.pointer("/error/message").and_then(Value::as_str) {
            let code = v.pointer("/error/code").and_then(Value::as_u64).unwrap_or(500);
            send(Piece::Failed(format!("the model's service answered {code}: {m}"), reply.calls.is_empty() && reply.content.is_empty()));
            return;
        }
        for call in reply.feed(&v) {
            if !send(Piece::Call(call)) {
                return; // the goal stopped: hang up
            }
        }
    }
    for call in reply.finish() {
        if !send(Piece::Call(call)) {
            return;
        }
    }
    send(Piece::Reply(reply.content, reply.calls.into_iter().map(|(_, c)| c).collect()));
}

/// The next piece of the reply; `None` once the user stopped the goal (heard while the model thinks).
fn next(rx: &Receiver<Piece>) -> Option<Piece> {
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(p) => return Some(p),
            Err(RecvTimeoutError::Timeout) if lock(&RUN).as_ref().is_some_and(|r| r.stop) => return None,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Some(Piece::Failed("the model's service sent no answer".into(), false)),
        }
    }
}

/// The window in front, read now: its title line and the numbered list, and which element each is.
fn screen() -> (String, Vec<Element>) {
    let window = oasis_win::window::foreground_window();
    let title = window.map(oasis_win::window::window_title).unwrap_or_default();
    // A browser tab the OASIS Bridge extension reads: its page's own controls (page.rs).
    if let Some(page) = super::page::screen(&title) {
        return page;
    }
    let elements = super::read_elements();
    let (list, picked) = controls(&elements);
    let listed: Vec<Element> = picked.into_iter().map(|i| elements[i].clone()).collect();
    (format!("Window: {title}\nControls (number, kind, name):\n{}", if list.is_empty() { "(none readable)" } else { &list }), listed)
}

fn front_rect() -> Option<(i32, i32, i32, i32)> {
    oasis_win::desktop::window_rect(super::front_target()?)
}

/// A small grey copy of the window in front, to tell whether it changed.
fn thumb() -> Option<Vec<u8>> {
    oasis_win::ocr::thumb(front_rect()?)
}

/// Wait for the screen to answer what was done: until it is still for [`QUIET`] after a change, or
/// `no_change` passes without one, at most `longest`. The last small copy taken.
fn settle(before: Option<Vec<u8>>, no_change: Duration, longest: Duration) -> Option<Vec<u8>> {
    let start = Instant::now();
    let (mut last, mut changed_at) = (before, None::<Instant>);
    while start.elapsed() < longest {
        std::thread::sleep(POLL);
        let Some(now) = thumb() else {
            std::thread::sleep(no_change);
            return None;
        };
        if last.as_ref().is_some_and(|l| changed(l, &now)) {
            changed_at = Some(Instant::now());
        }
        last = Some(now);
        match changed_at {
            Some(at) if at.elapsed() >= QUIET => break,
            None if start.elapsed() >= no_change => break,
            _ => {}
        }
    }
    last
}

/// The message that shows the model the screen: the list, and the picture when it changed since the
/// last one sent (`seen`: a small copy just taken, if any). The full picture is taken only then.
fn screen_message(head: &str, now: &str, images: bool, sent: &mut Vec<u8>, seen: Option<Vec<u8>>) -> Value {
    let list = format!("{SCREEN_NOW}\n{now}");
    let text = if head.is_empty() { list } else { format!("{head}\n\n{list}") };
    let fresh = images.then(|| seen.or_else(thumb)).flatten().filter(|t| changed(sent, t));
    let Some((thumb, jpeg)) = fresh.and_then(|t| Some((t, oasis_win::ocr::picture(front_rect()?)?.jpeg(PICTURE_EDGE)?))) else {
        return json!({"role": "user", "content": text});
    };
    *sent = thumb;
    let mut url = String::from("data:image/jpeg;base64,");
    base64::engine::general_purpose::STANDARD.encode_string(jpeg, &mut url);
    json!({"role": "user", "content": [{"type": "text", "text": text}, {"type": "image_url", "image_url": {"url": url}}]})
}

/// Keep only the newest `keep` pictures: an older one costs tokens and shows what is gone.
fn prune_pictures(messages: &mut [Value], keep: usize) {
    let mut seen = 0;
    for m in messages.iter_mut().rev() {
        if m["content"].is_array() {
            seen += 1;
            if seen > keep {
                m["content"] = m["content"][0]["text"].clone();
            }
        }
    }
}

/// Replace all but the newest lists with a short note.
fn prune(messages: &mut [Value]) {
    let mut seen = 0;
    for m in messages.iter_mut().rev() {
        if m["role"] == "user" && m["content"].as_str().or_else(|| m["content"][0]["text"].as_str()).is_some_and(|c| c.starts_with(SCREEN_NOW)) {
            seen += 1;
            if seen > KEEP_SCREENS {
                let old = json!(format!("{SCREEN_NOW}: [older list removed]"));
                if m["content"].is_array() {
                    m["content"][0]["text"] = old;
                } else {
                    m["content"] = old;
                }
            }
        }
    }
}

/// Run one tool call; the text tells the model what happened. `Err`: the user's turn, with why.
fn call(name: &str, args: &Value, listed: &[Element], act: &Act, asker: &Asker) -> Result<String, String> {
    let sensitive = args["sensitive"].as_bool().unwrap_or(false);
    let element = |n: &Value| number(n).and_then(|n| listed.get(n.wrapping_sub(1))).cloned();
    let approved = |what: String| ask_user(asker, what);
    // Enter on a page with a pay button would press it.
    let pay_on_screen = || listed.iter().find(|e| e.role == "Button" && hands_over(&e.name)).map(|e| format!("Check and press “{}” yourself.", e.name));
    Ok(match name {
        "press" => {
            let Some(e) = element(&args["element"]) else { return Ok("Error: no control with that number in the newest list. The numbers change after each step: use the newest list.".into()) };
            if hands_over(&e.name) && !crate::errand::starts_with_add(&e.name) && !matches!(e.role.as_str(), "Text" | "Document") {
                return Err(format!("Check and press “{}” yourself.", e.name));
            }
            // A product card's offer ("Buy 2 at ₹38") and a page pop-up's close are no risk (owner
            // 2026-12-19: fewer questions; only paying is the user's).
            let page_close = super::page::from_page() && ["close", "×", "✕", "x", "dismiss", "close dialog", "close modal", "close popup"].contains(&e.name.trim().to_lowercase().as_str());
            let risky = is_risky(&e.name) && !crate::errand::starts_with_add(&e.name) && !page_close;
            if (sensitive || risky) && !approved(format!("Press “{}”?", e.name)) {
                return Ok("The user declined. Ask what they want instead.".into());
            }
            // A shop's product card ("ADD ₹125 Red Bull …"): its own ADD button, as a press on the
            // card opens the product page (owner 2026-12-19).
            let n = number(&args["element"]).unwrap_or(0);
            let n = if crate::errand::add_card(&e.name) { crate::errand::target(listed, n - 1) + 1 } else { n };
            let e = listed.get(n.wrapping_sub(1)).cloned().unwrap_or(e);
            let how = match super::page::press(n) {
                Some(Ok(how)) => how,
                Some(Err(why)) => return Ok(format!("Error: {why}")),
                None => super::press(&e).0,
            };
            if adds_to_cart(&e.name) {
                return Ok(format!("Pressed \"{}\" ({how}). Check the new list: if the item now shows a quantity, or the cart count went up, it is in the cart. Do not press it again unless the user asked for more.", e.name));
            }
            format!("Pressed \"{}\" ({how}).", e.name)
        }
        "type_text" => {
            let text = args["text"].as_str().unwrap_or("");
            let target = element(&args["element"]).or_else(|| listed.iter().find(|e| e.focused).cloned());
            if target.as_ref().is_some_and(|e| secret_field(&e.name)) {
                return Err("Type your password, card or code yourself.".into());
            }
            let enter = args["enter"].as_bool().unwrap_or(false);
            if let Some(why) = pay_on_screen().filter(|_| enter) {
                return Err(why);
            }
            if sensitive && !approved(format!("Type “{}”?", text.chars().take(60).collect::<String>())) {
                return Ok("The user declined.".into());
            }
            let page_target = number(&args["element"]).or_else(|| listed.iter().position(|e| e.focused).map(|i| i + 1));
            if let Some(done) = super::page::type_text(page_target, text, args["append"].as_bool().unwrap_or(false), enter) {
                return Ok(done);
            }
            if let Some(e) = element(&args["element"]) {
                super::click_into(&e);
                // Replace what the box holds: the click above would undo a Ctrl+A said before it
                // (owner 2026-12-18: "sprite" was added after the last search, again and again).
                // Not in a document, where it would select the whole text.
                if !args["append"].as_bool().unwrap_or(false) && matches!(e.role.as_str(), "Edit" | "ComboBox") {
                    let _ = super::tap(0x41, true);
                }
            }
            if let Err(e) = oasis_win::input::send_text(text) {
                return Ok(format!("Error: could not type: {e:?}"));
            }
            if enter {
                let _ = super::tap(0x0D, false);
            }
            "Typed.".into()
        }
        "key" => {
            let Some(keys) = args["keys"].as_str().and_then(chord) else { return Ok("Error: which keys?".into()) };
            if let Some(why) = pay_on_screen().filter(|_| matches!(keys.as_str(), "Enter" | "Space" | "Ctrl+Enter")) {
                return Err(why);
            }
            if (sensitive || risky_chord(&keys)) && !approved(format!("Press {keys}?")) {
                return Ok("The user declined.".into());
            }
            act(ButtonAction { kind: "Shortcut".into(), value: keys.clone(), steps: vec![] });
            format!("Pressed {keys}.")
        }
        "scroll" => {
            let key = if args["direction"] == "up" { "PageUp" } else { "PageDown" };
            if !super::page::scroll(key == "PageUp") {
                act(ButtonAction { kind: "Shortcut".into(), value: key.into(), steps: vec![] });
            }
            format!("Scrolled {}.", if key == "PageUp" { "up" } else { "down" })
        }
        "open" => {
            let target = args["target"].as_str().unwrap_or("").trim().to_string();
            if target.is_empty() {
                return Ok("Error: open what?".into());
            }
            let web = target.starts_with("http://") || target.starts_with("https://") || (target.contains('.') && !target.contains(' '));
            let kind = if web { "OpenUrl" } else { "LaunchApp" };
            let value = if web && !target.starts_with("http") { format!("https://{target}") } else { target.clone() };
            act(ButtonAction { kind: kind.into(), value, steps: vec![] });
            format!("Opening {target}.")
        }
        "hand_over" => return Err(args["reason"].as_str().unwrap_or("Do this step yourself.").to_string()),
        "wait" => {
            let s = args["seconds"].as_f64().unwrap_or(1.0).clamp(0.0, 5.0);
            std::thread::sleep(Duration::from_secs_f64(s));
            format!("Waited {s:.1} s.")
        }
        other => format!("Error: there is no action called {other}."),
    })
}

/// The user's turn: show why, and wait for "continue", "stop" or [`HAND_OVER_WAIT`].
fn hand_over(why: &str, show: &Show) -> String {
    if let Some(run) = lock(&RUN).as_mut() {
        run.waiting = true;
    }
    show(format!("{why} Then say “continue”."), "yours");
    let start = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(150));
        match lock(&RUN).as_mut() {
            Some(run) if run.stop => return "The user stopped the goal.".into(),
            Some(run) if !run.waiting => return "The user did their part and said continue. Check the screen and go on.".into(),
            Some(run) if start.elapsed() >= HAND_OVER_WAIT => {
                run.stop = true;
                return "The user did not come back.".into();
            }
            Some(_) => {}
            None => return String::new(),
        }
    }
}

/// A control's number as the model wrote it: 52, "52" or "#52" (Gemini sent "#52", and the text
/// was typed where the focus was, again and again: owner 2026-12-18).
fn number(v: &Value) -> Option<usize> {
    v.as_u64().map(|n| n as usize).or_else(|| v.as_str()?.trim().trim_start_matches('#').parse().ok())
}

/// The plan's steps, one a line, at most 8, each short.
fn plan_text(args: &Value) -> String {
    let steps = args["steps"].as_array().map(Vec::as_slice).unwrap_or_default();
    steps.iter().filter_map(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).take(8).map(|s| s.chars().take(60).collect::<String>()).collect::<Vec<_>>().join("\n")
}

/// The step, in a few words for the screen.
fn doing(name: &str, args: &Value, listed: &[Element]) -> String {
    let short = |t: &str| t.chars().take(32).collect::<String>();
    let of = |n: &Value| number(n).and_then(|n| listed.get(n.wrapping_sub(1))).map(|e| short(&e.name)).unwrap_or_default();
    match name {
        "press" => format!("Pressing {}", of(&args["element"])),
        "type_text" => format!("Typing {}", short(args["text"].as_str().unwrap_or(""))),
        "open" => format!("Opening {}", short(args["target"].as_str().unwrap_or(""))),
        "scroll" => "Scrolling".into(),
        "key" => format!("Pressing {}", args["keys"].as_str().unwrap_or("")),
        _ => "Waiting".into(),
    }
}

/// Work on `goal` on its own thread; returns at once. One goal at a time: a second one is refused
/// while the first runs.
pub fn start(log: PathBuf, goal: String, setup: Setup, act: Act, say: Say, show: Show, asker: Asker) -> bool {
    {
        let mut run = lock(&RUN);
        if run.is_some() {
            return false;
        }
        *run = Some(Run { stop: false, notes: Vec::new(), waiting: false, paused: false });
    }
    std::thread::spawn(move || {
        let started = Instant::now();
        let mut steps: Vec<String> = Vec::new();
        let result = work(&goal, &setup, &act, &show, &asker, &mut steps);
        *lock(&RUN) = None;
        let said = match &result {
            Ok(answer) => answer.clone(),
            Err(e) => format!("Goal stopped: {e}"),
        };
        // Stopped: the pill goes at once; otherwise the answer shows a moment, then goes.
        let stopped = matches!(&result, Ok(a) if a == STOPPED);
        if stopped {
            show(String::new(), "done");
        } else {
            say(said.clone());
            show(said.clone(), "done");
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let line = json!({"id": now.as_millis().to_string(), "at": now.as_secs(), "heard": goal, "route": "goal", "kind": "goal",
            "model": setup.model, "did": said, "error": result.err(), "steps": steps, "ms": started.elapsed().as_millis() as u64});
        let _guard = lock(&super::LOG_LOCK);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&log) {
            use std::io::Write;
            let _ = writeln!(f, "{line}");
        }
        drop(_guard);
        if !stopped {
            std::thread::sleep(Duration::from_secs(6));
            if !running() {
                show(String::new(), "done");
            }
        }
    });
    true
}

/// The same button a 4th time in a row (owner 2026-12-18: items were added over and over). A "+" is
/// meant to be pressed again and again.
fn repeats(last: &mut (String, u8), name: &str) -> bool {
    if last.0 == name {
        last.1 = last.1.saturating_add(1);
    } else {
        *last = (name.to_string(), 1);
    }
    let plus = name.trim() == "+" || name.to_lowercase().contains("increase");
    !name.is_empty() && !plus && last.1 > 3
}

fn work(goal: &str, setup: &Setup, act: &Act, show: &Show, asker: &Asker, steps: &mut Vec<String>) -> Result<String, String> {
    let (mut images, mut streams, mut sent) = (setup.images, true, Vec::new());
    // The cart is checked against the order once, before the user is asked to pay.
    let mut cart_checked = false;
    let mut planned = false;
    // The last button pressed and how often in a row.
    let mut pressed = (String::new(), 0);
    show(goal.to_string(), "working");
    let (now, mut listed) = screen();
    let mut messages = vec![json!({"role": "system", "content": SYSTEM}), screen_message(&format!("Goal: {goal}"), &now, images, &mut sent, None)];
    for step in 1..=MAX_STEPS {
        let notes = match lock(&RUN).as_mut() {
            Some(run) if run.stop => return Ok(STOPPED.into()),
            Some(run) => std::mem::take(&mut run.notes),
            None => Vec::new(),
        };
        if hold(show) {
            return Ok(STOPPED.into());
        }
        if !notes.is_empty() {
            messages.push(json!({"role": "user", "content": format!("While you were working, the user said: {}", notes.join(" / "))}));
        }
        prune(&mut messages);
        prune_pictures(&mut messages, 1);
        let asked = Instant::now();
        let at = steps.len();
        let (mut opened, mut loads, mut handed, mut carted, mut first) = (false, false, false, false, None);
        let mut before = None;
        let mut results: Vec<(String, String)> = Vec::new();
        // Each call runs as soon as the model has written it, while it writes the rest.
        let (content, calls) = 'ask: loop {
            let rx = ask(setup, &messages, streams)?;
            loop {
                match next(&rx) {
                    None => return Ok(STOPPED.into()),
                    Some(Piece::Call(c)) => {
                        if results.is_empty() {
                            first = Some(asked.elapsed().as_millis());
                            before = thumb();
                        }
                        let id = c["id"].as_str().unwrap_or("").to_string();
                        let name = c.pointer("/function/name").and_then(Value::as_str).unwrap_or("").to_string();
                        let args: Value = c.pointer("/function/arguments").and_then(Value::as_str).and_then(|a| serde_json::from_str(a).ok()).unwrap_or(json!({}));
                        let stopped = hold(show) || lock(&RUN).as_ref().is_some_and(|r| r.stop);
                        let result = if stopped {
                            "Not run: the user stopped the goal.".to_string()
                        } else if handed {
                            "Not run: the screen changed while the user did their part.".to_string()
                        } else if carted {
                            "Not run: check the new list after adding to the cart first.".to_string()
                        } else if name == "plan" {
                            // The plan goes under the pill; with "Ask before a goal acts" on, the goal
                            // waits for "continue" before its first action (owner 2026-12-18).
                            let list = plan_text(&args);
                            if !list.is_empty() {
                                show(list, "plan");
                            }
                            if setup.ask_first && !planned {
                                pause();
                            }
                            planned = true;
                            "Plan shown to the user.".to_string()
                        } else if name == "press" && repeats(&mut pressed, number(&args["element"]).and_then(|n| listed.get(n.wrapping_sub(1))).map_or("", |e| &e.name)) {
                            "Not run: that button was pressed 3 times in a row. Read the new list and try another way, or say what is in the way.".to_string()
                        } else {
                            show(doing(&name, &args, &listed), "working");
                            match call(&name, &args, &listed, act, asker) {
                                Ok(done) => done,
                                // Owner 2026-12-18: items were missing at checkout.
                                Err(why) if !cart_checked && about_paying(&why) => {
                                    cart_checked = true;
                                    format!("Not yet: before the user pays, open the cart and check it against the order: “{goal}”. Each item must be there with the quantity said (1 if none). Add what is missing and raise a quantity that is too low. Do not remove or lower anything: items that were in the cart before stay; name them to the user. Then call hand_over and name what is in the cart.")
                                }
                                Err(why) => {
                                    handed = true;
                                    hand_over(&why, show)
                                }
                            }
                        };
                        log_step(steps, format!("{step} {name} {args} → {result}"));
                        opened |= name == "open";
                        carted |= name == "press" && result.starts_with("Pressed") && number(&args["element"]).and_then(|n| listed.get(n.wrapping_sub(1))).is_some_and(|e| adds_to_cart(&e.name));
                        loads |= matches!(name.as_str(), "press" | "key") || args["enter"] == true;
                        results.push((id, result));
                    }
                    Some(Piece::Reply(content, calls)) => break 'ask (content.trim().to_string(), calls),
                    // A model that cannot see refuses the picture: go on with the list alone.
                    Some(Piece::Failed(e, true)) if images && e.contains("answered 400") => {
                        images = false;
                        prune_pictures(&mut messages, 0);
                        continue 'ask;
                    }
                    // A service that will not stream: ask it for the whole reply.
                    Some(Piece::Failed(_, true)) if streams => {
                        streams = false;
                        continue 'ask;
                    }
                    Some(Piece::Failed(e, _)) => return Err(e),
                }
            }
        };
        if steps.len() < MAX_LOG {
            let first = first.map(|ms| format!(", first action at {ms} ms")).unwrap_or_default();
            steps.insert(at, format!("{step} model {} ms{first}, {} action(s)", asked.elapsed().as_millis(), calls.len()));
        }
        messages.push(json!({"role": "assistant", "content": if content.is_empty() && !calls.is_empty() { Value::Null } else { json!(content) }, "tool_calls": if calls.is_empty() { Value::Null } else { Value::Array(calls) }}));
        if results.is_empty() {
            return Ok(if content.is_empty() { "Done.".into() } else { content });
        }
        for (id, result) in results {
            messages.push(json!({"role": "tool", "tool_call_id": id, "content": result}));
        }
        if lock(&RUN).as_ref().is_some_and(|r| r.stop) {
            return Ok(STOPPED.into()); // no wait for the screen
        }
        // A moment for the screen to answer what was done: an app takes longer, a click or a key may
        // load a page; typing or scrolling answers at once.
        // A cart takes a moment to show the item: reading it too early made the model add it again.
        let (no_change, longest) = if opened { (2500, 6000) } else if carted { (1200, 3000) } else if loads { (500, 3000) } else { (250, 3000) };
        let settling = Instant::now();
        let seen = settle(before, Duration::from_millis(no_change), Duration::from_millis(longest));
        let reading = Instant::now();
        let (now, fresh) = screen();
        listed = fresh;
        messages.push(screen_message("", &now, images, &mut sent, seen));
        log_step(steps, format!("{step} settle {} ms, read {} ms", reading.duration_since(settling).as_millis(), reading.elapsed().as_millis()));
    }
    Ok(format!("I took {MAX_STEPS} steps and stopped. Say what to do next."))
}

/// One line of the goal's log, short (typed text can be long), at most [`MAX_LOG`] lines.
fn log_step(steps: &mut Vec<String>, line: String) {
    if steps.len() < MAX_LOG {
        steps.push(if line.chars().count() > 300 { line.chars().take(300).collect::<String>() + "…" } else { line });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_fourth_press_of_the_same_button_is_refused() {
        let mut last = (String::new(), 0);
        let four = |last: &mut (String, u8), name| (0..4).map(|_| super::repeats(last, name)).collect::<Vec<_>>();
        assert_eq!(four(&mut last, "Add"), [false, false, false, true]);
        assert_eq!(four(&mut last, "+"), [false; 4]);
        assert!(!super::repeats(&mut last, "Add"));
    }

    use super::*;

    /// Against a real server with the OpenAI chat format: `OASIS_PLANNER_TEST_URL` (and
    /// `OASIS_PLANNER_TEST_MODEL`), e.g. llama-server with a tool-calling model on this PC.
    #[test]
    #[ignore = "needs a model server"]
    fn a_real_provider_answers_with_tool_calls() {
        let base = std::env::var("OASIS_PLANNER_TEST_URL").expect("OASIS_PLANNER_TEST_URL");
        let model = std::env::var("OASIS_PLANNER_TEST_MODEL").unwrap_or_else(|_| "local".into());
        let setup = Setup { base, model, key: std::env::var("OASIS_PLANNER_TEST_KEY").ok(), images: false, ask_first: false };
        let screen = "Window: Untitled - Notepad
Controls (number, kind, name):
#1 MenuItem \"File\"
#2 MenuItem \"Edit\"
#3 Document \"Text editor\" [focused]
#4 Button \"Close\"";
        let messages = vec![json!({"role": "system", "content": SYSTEM}), json!({"role": "user", "content": format!("Goal: write hello world in the note

{SCREEN_NOW}
{screen}")})];
        for stream in [true, false] {
            let started = Instant::now();
            let rx = ask(&setup, &messages, stream).expect("asked");
            let mut first = None;
            let calls = loop {
                match rx.recv().expect("a piece") {
                    Piece::Call(_) => first = first.or(Some(started.elapsed().as_millis())),
                    Piece::Reply(_, calls) => break calls,
                    Piece::Failed(e, _) => panic!("{e}"),
                }
            };
            eprintln!("stream {stream}: first call at {first:?} ms, all {} ms: {}", started.elapsed().as_millis(), Value::Array(calls.clone()));
            assert!(!calls.is_empty(), "no tool call");
            let args = calls[0].pointer("/function/arguments").and_then(Value::as_str).expect("arguments");
            assert!(serde_json::from_str::<Value>(args).is_ok(), "arguments are JSON: {args}");
        }
    }

    /// A one-request server on this PC that answers with `parts`, each after its pause (ms).
    fn serve(parts: Vec<(String, u64)>) -> Setup {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let base = format!("http://{}", listener.local_addr().expect("an address"));
        std::thread::spawn(move || {
            let (mut s, _) = listener.accept().expect("a request");
            let (mut got, mut buf) = (Vec::new(), [0u8; 8192]);
            // The whole request is read first: closing on unread bytes resets the connection.
            loop {
                let n = s.read(&mut buf).unwrap_or(0);
                got.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&got);
                if let Some(end) = text.find("\r\n\r\n") {
                    let len = text.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())).unwrap_or(0);
                    if got.len() >= end + 4 + len {
                        break;
                    }
                }
                if n == 0 {
                    break;
                }
            }
            for (part, pause) in parts {
                std::thread::sleep(Duration::from_millis(pause));
                let _ = s.write_all(part.as_bytes());
                let _ = s.flush();
            }
        });
        Setup { base, model: "m".into(), key: None, images: false, ask_first: false }
    }

    #[test]
    fn a_streamed_reply_runs_its_first_call_before_the_rest_is_written() {
        let call = |i: u32, name: &str, args: &str| format!("data: {}\n\n", json!({"choices": [{"delta": {"tool_calls": [{"index": i, "id": format!("c{i}"), "function": {"name": name, "arguments": args}}]}}]}));
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n".to_string();
        let setup = serve(vec![(head, 0), (call(0, "press", "{\"element\": 2}"), 0), (call(1, "key", "{\"keys\": \"Enter\"}"), 400), ("data: [DONE]\n\n".into(), 0)]);
        let rx = ask(&setup, &[json!({"role": "user", "content": "hi"})], true).expect("asked");
        let mut at = Vec::new();
        let start = Instant::now();
        let calls = loop {
            match rx.recv_timeout(Duration::from_secs(10)).expect("a piece") {
                Piece::Call(c) => at.push((c["id"].clone(), start.elapsed())),
                Piece::Reply(_, calls) => break calls,
                Piece::Failed(e, _) => panic!("{e}"),
            }
        };
        assert_eq!(calls.len(), 2);
        assert_eq!((at[0].0.as_str(), at[1].0.as_str()), (Some("c0"), Some("c1")));
        assert!(at[1].1 - at[0].1 >= Duration::from_millis(300), "the first call came only with the last: {at:?}");
    }

    #[test]
    fn a_refusal_or_a_whole_reply_without_streaming() {
        let body = r#"{"error": {"message": "streaming is not supported"}}"#;
        let setup = serve(vec![(format!("HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()), 0)]);
        let rx = ask(&setup, &[], true).expect("asked");
        assert!(matches!(rx.recv().expect("a piece"), Piece::Failed(e, true) if e.contains("answered 400") && e.contains("streaming")));
        let body = json!({"choices": [{"message": {"content": null, "tool_calls": [{"id": "w", "type": "function", "function": {"name": "wait", "arguments": "{}"}}]}}]}).to_string();
        let setup = serve(vec![(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()), 0)]);
        let rx = ask(&setup, &[], false).expect("asked");
        assert!(matches!(rx.recv().expect("a piece"), Piece::Call(c) if c["id"] == "w"));
        assert!(matches!(rx.recv().expect("a piece"), Piece::Reply(content, calls) if content.is_empty() && calls.len() == 1));
    }

    fn piece(calls: Value) -> Value {
        json!({"choices": [{"delta": {"tool_calls": calls}}]})
    }

    #[test]
    fn a_streamed_call_runs_once_its_arguments_are_whole() {
        let mut r = Reply::default();
        assert!(r.feed(&json!({"choices": [{"delta": {"content": "On it"}}]})).is_empty());
        assert!(r.feed(&piece(json!([{"index": 0, "id": "a", "type": "function", "function": {"name": "press", "arguments": ""}}]))).is_empty());
        assert!(r.feed(&piece(json!([{"index": 0, "function": {"arguments": "{\"elem"}}]))).is_empty());
        let done = r.feed(&piece(json!([{"index": 0, "function": {"arguments": "ent\": 3}"}}])));
        assert_eq!(done, [json!({"id": "a", "type": "function", "function": {"name": "press", "arguments": "{\"element\": 3}"}})]);
        // The second call, in pieces; Gemini's extra field is kept with it.
        assert!(r.feed(&piece(json!([{"index": 1, "id": "b", "function": {"name": "key", "arguments": "{\"keys\""}, "extra_content": {"google": {"thought_signature": "s"}}}]))).is_empty());
        let done = r.feed(&piece(json!([{"index": 1, "function": {"arguments": ": \"Enter\"}"}}])));
        assert_eq!(done[0]["function"]["arguments"], "{\"keys\": \"Enter\"}");
        assert_eq!(done[0]["extra_content"]["google"]["thought_signature"], "s");
        assert!(r.finish().is_empty());
        assert_eq!((r.content.as_str(), r.calls.len()), ("On it", 2));
    }

    #[test]
    fn a_streamed_call_is_complete_when_the_next_starts_or_the_stream_ends() {
        // Arguments that never close: given when call 1 starts; call 1 when the stream ends.
        let mut r = Reply::default();
        assert!(r.feed(&piece(json!([{"index": 0, "id": "a", "function": {"name": "wait", "arguments": "{\"seconds\": 1"}}]))).is_empty());
        let done = r.feed(&piece(json!([{"index": 1, "id": "b", "function": {"name": "scroll", "arguments": "{\"direction\": \"do"}}])));
        assert_eq!(done.len(), 1);
        assert_eq!(done[0]["id"], "a");
        assert!(r.feed(&piece(json!([{"index": 1, "function": {"arguments": "wn\""}}]))).is_empty());
        let done = r.finish();
        assert_eq!(done[0]["function"]["arguments"], "{\"direction\": \"down\"");
        // A service that numbers nothing and sends each call whole: each gets its own id.
        let mut r = Reply::default();
        let a = r.feed(&piece(json!([{"function": {"name": "press", "arguments": "{\"element\": 1}"}}])));
        let b = r.feed(&piece(json!([{"function": {"name": "press", "arguments": "{\"element\": 2}"}}])));
        assert_eq!((a[0]["id"].as_str(), b[0]["id"].as_str()), (Some("call_0"), Some("call_1")));
        // A service that numbers every call 0, each with its own id.
        let mut r = Reply::default();
        r.feed(&piece(json!([{"index": 0, "id": "x", "function": {"name": "press", "arguments": "{\"element\""}}])));
        let done = r.feed(&piece(json!([{"index": 0, "id": "y", "function": {"name": "key", "arguments": "{\"keys\": \"Tab\"}"}}])));
        assert_eq!(done.len(), 2);
        assert_eq!(done[1]["function"]["name"], "key");
        assert_eq!(r.calls.len(), 2);
    }

    #[test]
    fn every_provider_that_needs_a_key_can_keep_one() {
        use oasis_core::voice::planner::{key_name, needs_key, PRESETS};
        use oasis_platform::ports::SecretStore;
        let dir = std::env::temp_dir().join(format!("oasis-planner-keys-{}", std::process::id()));
        let store = oasis_platform::windows::dpapi::DpapiSecretStore::new(dir.clone());
        for id in PRESETS.iter().map(|(id, _, _)| *id).filter(|id| needs_key(id)).chain(["custom"]) {
            store.set(&key_name(id), " k-123 ").unwrap_or_else(|e| panic!("{id}: {e}"));
            assert_eq!(store.get(&key_name(id)).unwrap().as_deref(), Some("k-123"), "{id}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_control_number_in_any_form() {
        assert_eq!(number(&json!(52)), Some(52));
        assert_eq!(number(&json!("#52")), Some(52));
        assert_eq!(number(&json!(" 7 ")), Some(7));
        assert_eq!(number(&json!("send")), None);
    }

    #[test]
    fn old_lists_and_pictures_are_dropped() {
        let mut m = vec![json!({"role": "user", "content": "Screen now a"}), json!({"role": "user", "content": "Screen now b"}), json!({"role": "user", "content": "Screen now c"})];
        prune(&mut m);
        assert_eq!(m[0]["content"], "Screen now: [older list removed]");
        assert_eq!(m[2]["content"], "Screen now c");
        assert_eq!(tools().as_array().map(Vec::len), Some(8));
        assert_eq!(plan_text(&json!({"steps": ["Open Zepto", " ", "Search milk"]})), "Open Zepto\nSearch milk");
        let shot = json!({"role": "user", "content": [{"type": "text", "text": "Screen now p"}, {"type": "image_url", "image_url": {"url": "x"}}]});
        let mut m = vec![shot.clone(), shot];
        prune_pictures(&mut m, 1);
        assert_eq!(m[0]["content"], "Screen now p");
        assert!(m[1]["content"].is_array());
    }
}
