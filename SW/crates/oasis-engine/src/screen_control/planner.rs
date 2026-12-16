//! A goal run by the user's own bigger model (owner 2026-12-16, as OpenSky does): each step the
//! model gets the window's controls as a numbered list (never a picture) and answers with tool
//! calls; they run, the list is read again, and so on until it answers without a call, the user
//! says stop, or [`MAX_STEPS`] pass. Risky steps ask first. What the user says meanwhile (live mode)
//! reaches the model's next turn. Pure parts: [`oasis_core::voice::planner`].

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use oasis_core::actions::ButtonAction;
use oasis_core::voice::planner::{chord, controls, risky_chord, SYSTEM};
use oasis_core::voice::screen::{is_risky, Element};
use serde_json::{json, Value};

use super::{ask_user, lock, Asker};

/// The most model turns one goal may take.
pub const MAX_STEPS: usize = 20;
/// One request's limit: a slow provider must not hold the queue for good.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// Lists older than the newest two are replaced: their numbers no longer hold, and they cost tokens.
const KEEP_SCREENS: usize = 2;
const SCREEN_NOW: &str = "Screen now";

/// Where the goals go: the provider's address, the model, and the key (none for a server on this PC).
#[derive(Clone)]
pub struct Setup {
    pub base: String,
    pub model: String,
    pub key: Option<String>,
}

/// Runs an action through the engine's own worker (open an app or a page, press a shortcut).
pub type Act = Box<dyn Fn(ButtonAction) + Send>;
/// Tells the user something (a note on screen).
pub type Say = Box<dyn Fn(String) + Send>;

struct Run {
    stop: bool,
    notes: Vec<String>,
}
static RUN: Mutex<Option<Run>> = Mutex::new(None);

/// A goal is being worked on.
pub fn running() -> bool {
    lock(&RUN).is_some()
}

/// Something the user said while the goal runs: it reaches the model's next turn.
pub fn steer(text: &str) {
    if let Some(run) = lock(&RUN).as_mut() {
        run.notes.push(text.trim().to_string());
    }
}

/// Stop the goal before its next step.
pub fn stop() {
    if let Some(run) = lock(&RUN).as_mut() {
        run.stop = true;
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
    Some(Setup { base, model, key })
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

/// The actions the model may call, in the OpenAI tools format.
fn tools() -> Value {
    let f = |name: &str, about: &str, props: Value, required: &[&str]| {
        json!({"type": "function", "function": {"name": name, "description": about, "parameters": {"type": "object", "properties": props, "required": required}}})
    };
    let sensitive = json!({"type": "boolean", "description": "True when this sends, posts, buys, pays, submits or deletes."});
    json!([
        f("press", "Press (click) a control from the newest list by its number.", json!({"element": {"type": "integer"}, "sensitive": sensitive}), &["element"]),
        f("type_text", "Type text. With element, into that text box first; with enter, press Enter after.", json!({"text": {"type": "string"}, "element": {"type": "integer"}, "enter": {"type": "boolean"}, "sensitive": sensitive}), &["text"]),
        f("key", "Press a key or a shortcut, such as Enter, Escape, Tab, Ctrl+L, Alt+Left, PageDown.", json!({"keys": {"type": "string"}, "sensitive": sensitive}), &["keys"]),
        f("scroll", "Scroll the window in front.", json!({"direction": {"type": "string", "enum": ["up", "down"]}}), &["direction"]),
        f("open", "Open an app by its name, or a web address in the browser.", json!({"target": {"type": "string"}}), &["target"]),
        f("wait", "Wait for something to load, up to 5 seconds.", json!({"seconds": {"type": "number"}}), &["seconds"]),
    ])
}

fn chat(setup: &Setup, messages: &[Value]) -> Result<Value, String> {
    let body = json!({"model": setup.model, "messages": messages, "tools": tools(), "tool_choice": "auto", "temperature": 0});
    let mut request = agent().post(format!("{}/chat/completions", setup.base.trim_end_matches('/'))).header("Content-Type", "application/json");
    if let Some(key) = &setup.key {
        request = request.header("Authorization", format!("Bearer {key}"));
    }
    let mut response = request.send(serde_json::to_vec(&body).map_err(|e| e.to_string())?).map_err(|e| format!("could not reach the model's service: {e}"))?;
    let status = response.status().as_u16();
    let text = response.body_mut().read_to_string().map_err(|e| e.to_string())?;
    if !(200..300).contains(&status) {
        return Err(why(status, &text));
    }
    let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    v.pointer("/choices/0/message").cloned().ok_or_else(|| "the model's service sent no answer".into())
}

/// The window in front, read now: its title line and the numbered list, and which element each is.
fn screen() -> (String, Vec<Element>) {
    let window = oasis_win::window::foreground_window();
    let title = window.map(oasis_win::window::window_title).unwrap_or_default();
    let elements = super::read_elements();
    let (list, picked) = controls(&elements);
    let listed: Vec<Element> = picked.into_iter().map(|i| elements[i].clone()).collect();
    (format!("Window: {title}\nControls (number, kind, name):\n{}", if list.is_empty() { "(none readable)" } else { &list }), listed)
}

/// Replace all but the newest lists with a short note.
fn prune(messages: &mut [Value]) {
    let mut seen = 0;
    for m in messages.iter_mut().rev() {
        if m["role"] == "user" && m["content"].as_str().is_some_and(|c| c.starts_with(SCREEN_NOW)) {
            seen += 1;
            if seen > KEEP_SCREENS {
                m["content"] = json!(format!("{SCREEN_NOW}: [older list removed]"));
            }
        }
    }
}

/// Run one tool call; the text tells the model what happened.
fn call(name: &str, args: &Value, listed: &[Element], act: &Act, asker: &Asker) -> String {
    let sensitive = args["sensitive"].as_bool().unwrap_or(false);
    let element = |n: &Value| n.as_u64().and_then(|n| listed.get((n as usize).wrapping_sub(1))).cloned();
    let approved = |what: String| ask_user(asker, what);
    match name {
        "press" => {
            let Some(e) = element(&args["element"]) else { return "Error: no control with that number in the newest list.".into() };
            if (sensitive || is_risky(&e.name)) && !approved(format!("Press “{}”?", e.name)) {
                return "The user declined. Ask what they want instead.".into();
            }
            let (how, _) = super::press(&e);
            format!("Pressed \"{}\" ({how}).", e.name)
        }
        "type_text" => {
            let text = args["text"].as_str().unwrap_or("");
            if sensitive && !approved(format!("Type “{}”?", text.chars().take(60).collect::<String>())) {
                return "The user declined.".into();
            }
            if let Some(e) = element(&args["element"]) {
                super::click_into(&e);
            }
            if let Err(e) = oasis_win::input::send_text(text) {
                return format!("Error: could not type: {e:?}");
            }
            if args["enter"].as_bool().unwrap_or(false) {
                let _ = super::tap(0x0D, false);
            }
            "Typed.".into()
        }
        "key" => {
            let Some(keys) = args["keys"].as_str().and_then(chord) else { return "Error: which keys?".into() };
            if (sensitive || risky_chord(&keys)) && !approved(format!("Press {keys}?")) {
                return "The user declined.".into();
            }
            act(ButtonAction { kind: "Shortcut".into(), value: keys.clone(), steps: vec![] });
            format!("Pressed {keys}.")
        }
        "scroll" => {
            let key = if args["direction"] == "up" { "PageUp" } else { "PageDown" };
            act(ButtonAction { kind: "Shortcut".into(), value: key.into(), steps: vec![] });
            format!("Scrolled {}.", if key == "PageUp" { "up" } else { "down" })
        }
        "open" => {
            let target = args["target"].as_str().unwrap_or("").trim().to_string();
            if target.is_empty() {
                return "Error: open what?".into();
            }
            let web = target.starts_with("http://") || target.starts_with("https://") || (target.contains('.') && !target.contains(' '));
            let kind = if web { "OpenUrl" } else { "LaunchApp" };
            let value = if web && !target.starts_with("http") { format!("https://{target}") } else { target.clone() };
            act(ButtonAction { kind: kind.into(), value, steps: vec![] });
            format!("Opening {target}.")
        }
        "wait" => {
            let s = args["seconds"].as_f64().unwrap_or(1.0).clamp(0.0, 5.0);
            std::thread::sleep(Duration::from_secs_f64(s));
            format!("Waited {s:.1} s.")
        }
        other => format!("Error: there is no action called {other}."),
    }
}

/// Work on `goal` on its own thread; returns at once. One goal at a time: a second one is refused
/// while the first runs.
pub fn start(log: PathBuf, goal: String, setup: Setup, act: Act, say: Say, asker: Asker) -> bool {
    {
        let mut run = lock(&RUN);
        if run.is_some() {
            return false;
        }
        *run = Some(Run { stop: false, notes: Vec::new() });
    }
    std::thread::spawn(move || {
        let started = Instant::now();
        let mut steps: Vec<String> = Vec::new();
        let result = work(&goal, &setup, &act, &asker, &mut steps);
        *lock(&RUN) = None;
        let said = match &result {
            Ok(answer) => answer.clone(),
            Err(e) => format!("Goal stopped: {e}"),
        };
        say(said.clone());
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let line = json!({"id": now.as_millis().to_string(), "at": now.as_secs(), "heard": goal, "route": "goal", "kind": "goal",
            "model": setup.model, "did": said, "error": result.err(), "steps": steps, "ms": started.elapsed().as_millis() as u64});
        let _guard = lock(&super::LOG_LOCK);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&log) {
            use std::io::Write;
            let _ = writeln!(f, "{line}");
        }
    });
    true
}

fn work(goal: &str, setup: &Setup, act: &Act, asker: &Asker, steps: &mut Vec<String>) -> Result<String, String> {
    let (now, mut listed) = screen();
    let mut messages = vec![json!({"role": "system", "content": SYSTEM}), json!({"role": "user", "content": format!("Goal: {goal}\n\n{SCREEN_NOW}\n{now}")})];
    for step in 1..=MAX_STEPS {
        let notes = match lock(&RUN).as_mut() {
            Some(run) if run.stop => return Ok("Stopped.".into()),
            Some(run) => std::mem::take(&mut run.notes),
            None => Vec::new(),
        };
        if !notes.is_empty() {
            messages.push(json!({"role": "user", "content": format!("While you were working, the user said: {}", notes.join(" / "))}));
        }
        prune(&mut messages);
        let asked = Instant::now();
        let reply = chat(setup, &messages)?;
        let content = reply["content"].as_str().unwrap_or("").trim().to_string();
        let calls: Vec<Value> = reply["tool_calls"].as_array().cloned().unwrap_or_default();
        steps.push(format!("{step} model {} ms, {} action(s)", asked.elapsed().as_millis(), calls.len()));
        messages.push(json!({"role": "assistant", "content": if content.is_empty() && !calls.is_empty() { Value::Null } else { json!(content) }, "tool_calls": if calls.is_empty() { Value::Null } else { json!(calls) }}));
        if calls.is_empty() {
            return Ok(if content.is_empty() { "Done.".into() } else { content });
        }
        let mut opened = false;
        for c in &calls {
            let id = c["id"].as_str().unwrap_or("").to_string();
            let name = c.pointer("/function/name").and_then(Value::as_str).unwrap_or("").to_string();
            let args: Value = c.pointer("/function/arguments").and_then(Value::as_str).and_then(|a| serde_json::from_str(a).ok()).unwrap_or(json!({}));
            let stopped = lock(&RUN).as_ref().is_some_and(|r| r.stop);
            let result = if stopped { "Not run: the user stopped the goal.".to_string() } else { call(&name, &args, &listed, act, asker) };
            steps.push(format!("{step} {name} {args} → {result}"));
            opened |= name == "open";
            messages.push(json!({"role": "tool", "tool_call_id": id, "content": result}));
        }
        // A moment for the screen to answer what was done (an app or a page takes longer).
        std::thread::sleep(Duration::from_millis(if opened { 1500 } else { 500 }));
        let (now, fresh) = screen();
        listed = fresh;
        messages.push(json!({"role": "user", "content": format!("{SCREEN_NOW}\n{now}")}));
    }
    Ok(format!("I took {MAX_STEPS} steps and stopped. Say what to do next."))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Against a real server with the OpenAI chat format: `OASIS_PLANNER_TEST_URL` (and
    /// `OASIS_PLANNER_TEST_MODEL`), e.g. llama-server with a tool-calling model on this PC.
    #[test]
    #[ignore = "needs a model server"]
    fn a_real_provider_answers_with_tool_calls() {
        let base = std::env::var("OASIS_PLANNER_TEST_URL").expect("OASIS_PLANNER_TEST_URL");
        let model = std::env::var("OASIS_PLANNER_TEST_MODEL").unwrap_or_else(|_| "local".into());
        let setup = Setup { base, model, key: std::env::var("OASIS_PLANNER_TEST_KEY").ok() };
        let screen = "Window: Untitled - Notepad
Controls (number, kind, name):
#1 MenuItem \"File\"
#2 MenuItem \"Edit\"
#3 Document \"Text editor\" [focused]
#4 Button \"Close\"";
        let messages = vec![json!({"role": "system", "content": SYSTEM}), json!({"role": "user", "content": format!("Goal: write hello world in the note

{SCREEN_NOW}
{screen}")})];
        let started = Instant::now();
        let reply = chat(&setup, &messages).expect("an answer");
        let calls = reply["tool_calls"].as_array().cloned().unwrap_or_default();
        eprintln!("{} ms: {}", started.elapsed().as_millis(), serde_json::to_string(&reply).unwrap_or_default());
        assert!(!calls.is_empty(), "no tool call");
        let args = calls[0].pointer("/function/arguments").and_then(Value::as_str).expect("arguments");
        assert!(serde_json::from_str::<Value>(args).is_ok(), "arguments are JSON: {args}");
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
    fn old_lists_are_dropped_and_the_tools_are_six() {
        let mut m = vec![json!({"role": "user", "content": "Screen now a"}), json!({"role": "user", "content": "Screen now b"}), json!({"role": "user", "content": "Screen now c"})];
        prune(&mut m);
        assert_eq!(m[0]["content"], "Screen now: [older list removed]");
        assert_eq!(m[2]["content"], "Screen now c");
        assert_eq!(tools().as_array().map(Vec::len), Some(6));
    }
}
