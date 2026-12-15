//! Screen control (test, stage 1): D1-Omni on this computer sorts each spoken phrase into a command
//! kind, and the result is logged. Nothing is clicked yet; the phrase is handled as before.
//! Design: `docs/superpowers/specs/2026-12-15-screen-control-design.md`.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use oasis_core::voice::screen::{is_screen, KINDS};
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

/// D1 question 1: the command kind and its confidence.
fn classify(base: &str, heard: &str, window: &str) -> Result<(String, f64), String> {
    let criteria: serde_json::Map<String, serde_json::Value> = KINDS
        .iter()
        .map(|(k, d)| (k.to_string(), serde_json::json!(d)))
        .collect();
    let body = serde_json::json!({
        "state": format!("Window in front: {window}. User said: {heard}"),
        "questions": { "kind": { "type": "choice", "instructions": "What does the user want to do on the screen?", "criteria": criteria } },
    });
    let mut response = agent()
        .post(&format!("{base}/v1/systemone"))
        .config()
        .timeout_global(Some(ASK_LIMIT))
        .build()
        .content_type("application/json")
        .send(body.to_string().as_bytes())
        .map_err(|e| e.to_string())?;
    let mut raw = String::new();
    response
        .body_mut()
        .as_reader()
        .read_to_string(&mut raw)
        .map_err(|e| e.to_string())?;
    let reply: serde_json::Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let answer = reply
        .pointer("/answers/kind")
        .ok_or_else(|| format!("no answer: {raw}"))?;
    let kind = answer
        .get("choice")
        .and_then(|v| v.as_str())
        .ok_or("no choice")?
        .to_string();
    Ok((
        kind,
        answer
            .get("confidence")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0),
    ))
}

/// Sort `heard` on a background thread and log what screen control would do. Never waits.
pub fn dry_run(log: PathBuf, heard: String, window: String) {
    std::thread::spawn(move || {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let started = Instant::now();
        let mut line = serde_json::json!({ "id": now.as_millis().to_string(), "at": now.as_secs(), "heard": heard, "window": window, "verdict": null });
        match ready_base()
            .ok_or_else(|| "model not ready".to_string())
            .and_then(|base| classify(&base, &heard, &window))
        {
            Ok((kind, confidence)) => {
                line["route"] = serde_json::json!(if is_screen(&kind, confidence) {
                    "screen"
                } else {
                    "today"
                });
                line["kind"] = serde_json::json!(kind);
                line["confidence"] = serde_json::json!(confidence);
            }
            Err(e) => {
                line["route"] = serde_json::json!("today");
                line["error"] = serde_json::json!(e);
            }
        }
        line["ms"] = serde_json::json!(started.elapsed().as_millis() as u64);
        let _guard = lock(&LOG_LOCK);
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log)
        {
            let _ = writeln!(f, "{line}");
        }
    });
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
