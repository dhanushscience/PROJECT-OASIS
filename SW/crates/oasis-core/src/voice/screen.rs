//! Screen control (test, `docs/superpowers/specs/2026-12-15-screen-control-design.md`): the command
//! kinds D1-Omni sorts a spoken phrase into, and which of them screen control takes.

/// Kind key and the description D1 reads. No "none" kind: tests showed it pulled answers wrongly.
pub const KINDS: [(&str, &str); 8] = [
    ("click", "Click something on the screen: a button, an email, a chat, a link, a tab"),
    ("type", "Type some words into a text box"),
    ("press_key", "Press a key such as enter, escape or tab, or send it"),
    ("next_item", "Go to the next item in a list"),
    ("previous_item", "Go back to the previous item in a list"),
    ("send_message", "Write a message to a person"),
    ("open_app", "Open an app or a website"),
    ("other", "Anything else: music, volume, questions, the weather"),
];

/// Below this confidence a phrase goes the normal way (tune from the log).
pub const FLOOR: f64 = 0.5;

/// Whether screen control takes the phrase; `open_app` and `other` stay with the normal router.
pub fn is_screen(kind: &str, confidence: f64) -> bool {
    confidence >= FLOOR && KINDS.iter().take(6).any(|(k, _)| *k == kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_kinds_above_the_floor_only() {
        assert!(is_screen("click", 0.9));
        assert!(is_screen("send_message", 0.5));
        assert!(!is_screen("click", 0.4));
        assert!(!is_screen("open_app", 0.99));
        assert!(!is_screen("other", 0.99));
        assert!(!is_screen("unknown", 0.99));
    }

    #[test]
    fn kind_keys_are_unique() {
        let mut keys: Vec<_> = KINDS.iter().map(|(k, _)| *k).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), KINDS.len());
    }
}
