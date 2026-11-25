//! Opt-in, anonymous "command or text?" examples (`docs/VOICE_INTENT.md` §6, Level A only), kept in
//! `intent_examples.jsonl` until the tester exports them by hand with [`export`] and sends the file.
//! Nothing here touches the network.
//!
//! A record holds the pattern (`set volume to <N>`), the evidence values, the context class, what
//! OASIS predicted and how sure, what the user chose, the signal kind, the app version and a random
//! per-install id. It has no raw words, no app or window names, no audio, no dictated text, no time.

use std::fs;
use std::io;
use std::path::Path;

use oasis_core::voice::command::intent::Features;
use oasis_core::voice::command::learn::{Context, Label, Signal, MAX_PATTERN_WORDS};
use serde_json::{json, Value};

use crate::atomic_file;
use crate::paths::OasisPaths;

/// Newest records kept.
pub const MAX_RECORDS: usize = 2000;
/// Version of the exported file's layout.
pub const FORMAT: u32 = 1;

/// One answered question, as the engine knows it.
pub struct Example<'a> {
    pub pattern: &'a str,
    pub features: Features,
    pub context: Context,
    pub predicted: Label,
    /// P(command) OASIS gave.
    pub confidence: f64,
    pub chosen: Label,
    pub signal: Signal,
}

/// Command-like: short, only pattern characters, starts with an action word (feature 2), no talk
/// words (6), one sentence (8). Dictated sentences fail this.
fn command_like(e: &Example) -> bool {
    let p = e.pattern;
    !p.is_empty()
        && p.split_whitespace().count() <= MAX_PATTERN_WORDS.min(8)
        && p.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '<' | '>' | '\'' | '-'))
        && e.features[2] > 0.5
        && e.features[6] == 0.0
        && e.features[8] == 0.0
}

/// Append one example. Does nothing (returns `Ok`) when `sharing` is off, the example is not
/// command-like, or the signal says nothing (cancel/timeout). Keeps the newest [`MAX_RECORDS`].
pub fn record(paths: &OasisPaths, sharing: bool, e: &Example) -> io::Result<()> {
    if !sharing || e.signal == Signal::CancelOrTimeout || !command_like(e) {
        return Ok(());
    }
    let line = json!({
        "pattern": e.pattern,
        "features": e.features,
        "context": format!("{:?}", e.context),
        "predicted": format!("{:?}", e.predicted),
        "confidence": e.confidence,
        "chosen": format!("{:?}", e.chosen),
        "signal": format!("{:?}", e.signal),
        "app_version": env!("CARGO_PKG_VERSION"),
        "install_id": install_id(paths)?,
    })
    .to_string();
    let old = fs::read_to_string(paths.intent_examples()).unwrap_or_default();
    let mut lines: Vec<&str> = old.lines().filter(|l| !l.trim().is_empty()).collect();
    lines.push(&line);
    let keep = &lines[lines.len().saturating_sub(MAX_RECORDS)..];
    atomic_file::write_utf8(&paths.intent_examples(), &(keep.join("\n") + "\n"))
}

/// How many examples are stored.
pub fn count(paths: &OasisPaths) -> usize {
    fs::read_to_string(paths.intent_examples()).map_or(0, |t| t.lines().filter(|l| !l.trim().is_empty()).count())
}

/// Write one JSON file (header + records) to `to`, for the tester to send. Returns the count.
pub fn export(paths: &OasisPaths, to: &Path) -> io::Result<usize> {
    let text = fs::read_to_string(paths.intent_examples()).unwrap_or_default();
    let records: Vec<Value> = text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    let file = json!({
        "format": FORMAT,
        "app_version": env!("CARGO_PKG_VERSION"),
        "count": records.len(),
        "install_id": install_id(paths)?,
        "records": records,
    });
    atomic_file::write_utf8(to, &serde_json::to_string_pretty(&file).map_err(io::Error::other)?)?;
    Ok(records.len())
}

/// Delete the examples. The install id stays (it is not about the person; a new one would make one
/// install look like two).
pub fn clear(paths: &OasisPaths) -> io::Result<()> {
    match fs::remove_file(paths.intent_examples()) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Random per install, made once: 16 random bytes, nothing from the user, machine or account.
fn install_id(paths: &OasisPaths) -> io::Result<String> {
    if let Ok(id) = fs::read_to_string(paths.intent_examples_id()) {
        if id.trim().len() == 32 {
            return Ok(id.trim().to_string());
        }
    }
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(format!("No random source: {e}")))?;
    let id: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    atomic_file::write_utf8(&paths.intent_examples_id(), &id)?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(name: &str) -> OasisPaths {
        let dir = std::env::temp_dir().join(format!("oasis-examples-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        OasisPaths::with_roots(&dir, &dir)
    }

    const CMD: Features = [1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 3.0, 0.0];

    fn ex(pattern: &str) -> Example<'_> {
        Example { pattern, features: CMD, context: Context::Chat, predicted: Label::Text, confidence: 0.4, chosen: Label::Command, signal: Signal::Choice }
    }

    #[test]
    fn nothing_is_written_while_off() {
        let p = setup("off");
        record(&p, false, &ex("set volume to <N>")).unwrap();
        assert_eq!(count(&p), 0);
        assert!(!p.intent_examples().exists() && !p.intent_examples_id().exists());
    }

    #[test]
    fn long_or_sentence_like_is_refused() {
        let p = setup("refuse");
        record(&p, true, &ex("set the volume to <N> and then open the browser please")).unwrap();
        record(&p, true, &ex("set volume to <N>. thanks")).unwrap();
        let mut talk = ex("set it later");
        talk.features[6] = 1.0;
        record(&p, true, &talk).unwrap();
        let mut noverb = ex("hello there");
        noverb.features[2] = 0.0;
        record(&p, true, &noverb).unwrap();
        let mut cancelled = ex("set volume to <N>");
        cancelled.signal = Signal::CancelOrTimeout;
        record(&p, true, &cancelled).unwrap();
        assert_eq!(count(&p), 0);
        record(&p, true, &ex("set volume to <N>")).unwrap();
        assert_eq!(count(&p), 1);
    }

    #[test]
    fn record_has_no_raw_phrase_field() {
        let p = setup("keys");
        record(&p, true, &ex("open <APP>")).unwrap();
        let v: Value = serde_json::from_str(fs::read_to_string(p.intent_examples()).unwrap().lines().next().unwrap()).unwrap();
        let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["app_version", "chosen", "confidence", "context", "features", "install_id", "pattern", "predicted", "signal"]);
    }

    #[test]
    fn cap_keeps_the_newest() {
        let p = setup("cap");
        for i in 0..MAX_RECORDS + 5 {
            record(&p, true, &ex(&format!("go <N> {i}"))).unwrap();
        }
        assert_eq!(count(&p), MAX_RECORDS);
        let text = fs::read_to_string(p.intent_examples()).unwrap();
        assert!(text.lines().last().unwrap().contains(&format!("go <N> {}", MAX_RECORDS + 4)));
        assert!(!text.contains("go <N> 0\""));
    }

    #[test]
    fn export_round_trips_and_clear_removes() {
        let p = setup("export");
        record(&p, true, &ex("set volume to <N>")).unwrap();
        record(&p, true, &ex("open <APP>")).unwrap();
        let out = p.intent_examples().with_file_name("out.json");
        assert_eq!(export(&p, &out).unwrap(), 2);
        let v: Value = serde_json::from_str(&fs::read_to_string(&out).unwrap()).unwrap();
        assert_eq!((v["format"].as_u64(), v["count"].as_u64()), (Some(1), Some(2)));
        assert_eq!(v["install_id"], v["records"][0]["install_id"]);
        assert_eq!(v["records"][1]["pattern"], "open <APP>");
        clear(&p).unwrap();
        assert_eq!(count(&p), 0);
        clear(&p).unwrap();
    }

    #[test]
    fn install_id_is_stable_and_random_per_install() {
        let (a, b) = (setup("id-a"), setup("id-b"));
        let (a1, a2, b1) = (install_id(&a).unwrap(), install_id(&a).unwrap(), install_id(&b).unwrap());
        assert_eq!(a1, a2);
        assert_ne!(a1, b1);
        assert_eq!(a1.len(), 32);
    }
}
