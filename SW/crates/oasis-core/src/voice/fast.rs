//! Fast path, shadow only (owner 2026-12-17, `docs/LIVE_MULTITASK.md` F1): whether a text, on its own,
//! is a complete and safe command. Nothing acts on it yet; the engine only logs what a fast speech
//! model's text would have allowed.

use super::command::{apps::known_site, text::normalize, window_cmd};
use super::lane::{lane, Lane};

/// `Some("kind target")` when the text alone is a whole command that needs nothing else: an interrupt
/// or an instant one, a window command, or open / close / switch to an app or site named EXACTLY
/// (`is_app`). `None` for free text (message, type, email, search), items on screen and unknown names.
pub fn closed(text: &str, is_app: &dyn Fn(&str) -> bool) -> Option<String> {
    match lane(text) {
        Lane::Line => {}
        Lane::Urgent(_) => return None,
        other => return Some(format!("lane {other:?}")),
    }
    let norm = normalize(text);
    // "close all but chrome" closes many windows: not safe to run on a fast guess.
    if let Some((kind, value, _)) = window_cmd::plan(&norm).filter(|(_, v, _)| !v.starts_with("close_except")) {
        return Some(format!("{kind} {value}"));
    }
    let words = norm.strip_prefix("please ").unwrap_or(&norm);
    let (verb, target) = [("open ", "open"), ("close ", "close"), ("switch to ", "switch")].into_iter().find_map(|(p, v)| words.strip_prefix(p).map(|t| (v, t.trim())))?;
    (!target.is_empty() && (is_app(target) || known_site(target))).then(|| format!("{verb} {target}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_app(name: &str) -> bool {
        matches!(name, "chrome" | "task manager")
    }

    #[test]
    fn whole_safe_commands_are_closed() {
        assert_eq!(closed("Stop.", &is_app).as_deref(), Some("lane Stop"));
        assert_eq!(closed("Volume up", &is_app).as_deref(), Some("lane Instant"));
        assert_eq!(closed("Open Chrome.", &is_app).as_deref(), Some("open chrome"));
        assert_eq!(closed("switch to Task Manager", &is_app).as_deref(), Some("switch task manager"));
        assert_eq!(closed("open YouTube", &is_app).as_deref(), Some("open youtube"));
        assert!(closed("snap chrome left", &is_app).is_some());
    }

    #[test]
    fn free_text_and_unknown_names_are_not() {
        for said in ["open Kaver's chat", "open chrome and search for cats", "message Kaver saying ok", "type hello", "click send", "first open chrome", "close everything except chrome", "open"] {
            assert_eq!(closed(said, &is_app), None, "{said}");
        }
    }
}
