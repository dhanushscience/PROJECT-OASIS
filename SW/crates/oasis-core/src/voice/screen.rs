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

/// How a phrase may start to be asked about at all (after "please", "ok", "now", "and").
/// Owner test 2026-12-15: long dictation went to D1 and came back "click" at 0.97-0.99.
const LEADS: [&str; 24] = [
    "click", "tap", "press", "hit", "type", "select", "choose", "pick", "open", "next", "previous", "go back",
    "go to the next", "go to the previous", "back to", "not this", "skip", "delete", "remove", "reply",
    "forward", "send", "write a message", "message",
];
const FILLERS: [&str; 5] = ["please", "ok", "okay", "now", "and"];
/// Longer phrases are dictation, not a screen command.
const MAX_WORDS: usize = 12;

/// Whether a phrase looks like a screen command and is worth asking D1 about.
pub fn worth_asking(text: &str) -> bool {
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric() && c != '\'').filter(|w| !w.is_empty()).collect();
    let start = words.iter().take_while(|w| FILLERS.contains(w)).count();
    let rest = words[start..].join(" ");
    words.len() <= MAX_WORDS && LEADS.iter().any(|l| rest == *l || rest.starts_with(&format!("{l} ")))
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
    fn only_short_command_like_phrases_are_asked() {
        // Phrases from the owner's log, 2026-12-15.
        for yes in ["Click on search.", "Please click on Danush", "Open WhatsApp.", "Type hello there", "next one", "Not this one, the next one", "go back", "write a message to Kaver saying I'll be late"] {
            assert!(worth_asking(yes), "{yes}");
        }
        for no in [
            "Screen control is not working properly. Like when I say click on this item, it is not clicking.",
            "It is not working. Like I said, click on Danush.",
            "Hello, this type test.",
            "Close this.",
            "clicking around",
            "",
        ] {
            assert!(!worth_asking(no), "{no}");
        }
    }

    #[test]
    fn kind_keys_are_unique() {
        let mut keys: Vec<_> = KINDS.iter().map(|(k, _)| *k).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), KINDS.len());
    }
}
