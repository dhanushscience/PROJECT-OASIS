//! Editing by voice: a short phrase said on its own presses its keys ("copy" is Ctrl+C, "select
//! line" is Home then Shift+End). Only the whole phrase counts: "copy the file" is not in the table
//! and stays text. The keys are ordinary `Shortcut` steps, so the safety tiers apply unchanged.
//! The Voice setting `EditCommands` (on when absent) switches the table off.

use crate::actions::{ActionKind, ActionStep, ButtonAction};

/// Each phrase as [`super::text::normalize`] leaves it, and the keys it presses in order. "ctrl x"
/// is looked up as "control x".
const TABLE: &[(&str, &[&str])] = &[
    // Edit
    ("select all", &["Ctrl+A"]),
    ("select everything", &["Ctrl+A"]),
    ("copy", &["Ctrl+C"]),
    ("copy that", &["Ctrl+C"]),
    ("paste", &["Ctrl+V"]),
    ("paste it", &["Ctrl+V"]),
    ("paste that", &["Ctrl+V"]),
    // "here" is where the cursor is, not text to type ("paste here" used to type the word "here").
    ("paste here", &["Ctrl+V"]),
    ("paste it here", &["Ctrl+V"]),
    ("paste that here", &["Ctrl+V"]),
    ("paste this", &["Ctrl+V"]),
    ("paste this here", &["Ctrl+V"]),
    ("paste in here", &["Ctrl+V"]),
    ("cut",&["Ctrl+X"]),
    ("cut that", &["Ctrl+X"]),
    ("undo", &["Ctrl+Z"]),
    ("undo that", &["Ctrl+Z"]),
    ("redo", &["Ctrl+Y"]),
    ("paste as plain text", &["Ctrl+Shift+V"]),
    ("save", &["Ctrl+S"]),
    ("save this", &["Ctrl+S"]),
    ("save that", &["Ctrl+S"]),
    ("save it", &["Ctrl+S"]),
    ("find", &["Ctrl+F"]),
    ("bold", &["Ctrl+B"]),
    ("italic", &["Ctrl+I"]),
    ("underline", &["Ctrl+U"]),
    // Spoken chords, only these safe ones ("ctrl t" alone stays a non-command)
    ("control a", &["Ctrl+A"]),
    ("control c", &["Ctrl+C"]),
    ("control see", &["Ctrl+C"]),
    ("control v", &["Ctrl+V"]),
    ("control x", &["Ctrl+X"]),
    ("control z", &["Ctrl+Z"]),
    ("control zed", &["Ctrl+Z"]),
    ("control zee", &["Ctrl+Z"]),
    ("control y", &["Ctrl+Y"]),
    ("control s", &["Ctrl+S"]),
    ("control f", &["Ctrl+F"]),
    // Keys
    ("press enter", &["Enter"]),
    ("enter", &["Enter"]),
    ("press tab", &["Tab"]),
    ("press escape", &["Esc"]),
    ("escape", &["Esc"]),
    ("press backspace", &["Backspace"]),
    ("press space", &["Space"]),
    // Delete and clear (owner 2026-12-18). Backspace, never Delete, where both would do: in File
    // Explorer Delete removes files; a plain "delete" still presses Delete, and Delete always asks first.
    ("backspace", &["Backspace"]),
    ("delete", &["Delete"]),
    ("delete that", &["Backspace"]),
    ("delete it", &["Backspace"]),
    ("delete word", &["Ctrl+Backspace"]),
    ("delete the word", &["Ctrl+Backspace"]),
    ("delete last word", &["Ctrl+Backspace"]),
    ("delete the last word", &["Ctrl+Backspace"]),
    ("delete previous word", &["Ctrl+Backspace"]),
    ("delete the previous word", &["Ctrl+Backspace"]),
    ("delete one word", &["Ctrl+Backspace"]),
    ("delete a word", &["Ctrl+Backspace"]),
    ("remove word", &["Ctrl+Backspace"]),
    ("remove the word", &["Ctrl+Backspace"]),
    ("remove last word", &["Ctrl+Backspace"]),
    ("remove the last word", &["Ctrl+Backspace"]),
    ("erase the last word", &["Ctrl+Backspace"]),
    ("backspace word", &["Ctrl+Backspace"]),
    ("backspace a word", &["Ctrl+Backspace"]),
    ("backspace one word", &["Ctrl+Backspace"]),
    ("backspace the word", &["Ctrl+Backspace"]),
    ("backspace the last word", &["Ctrl+Backspace"]),
    ("backspace for a word", &["Ctrl+Backspace"]),
    ("backspace for one word", &["Ctrl+Backspace"]),
    ("do backspace", &["Backspace"]),
    ("do a backspace", &["Backspace"]),
    ("do backspace for a word", &["Ctrl+Backspace"]),
    ("do backspace for one word", &["Ctrl+Backspace"]),
    ("do backspace for the word", &["Ctrl+Backspace"]),
    ("do a backspace for a word", &["Ctrl+Backspace"]),
    ("do backspace of a word", &["Ctrl+Backspace"]),
    ("do backspace a word", &["Ctrl+Backspace"]),
    ("delete line", &["Home", "Shift+End", "Backspace"]),
    ("delete the line", &["Home", "Shift+End", "Backspace"]),
    ("delete this line", &["Home", "Shift+End", "Backspace"]),
    ("clear", &["Ctrl+A", "Backspace"]),
    ("clear it", &["Ctrl+A", "Backspace"]),
    ("clear all", &["Ctrl+A", "Backspace"]),
    ("clear everything", &["Ctrl+A", "Backspace"]),
    ("clear text", &["Ctrl+A", "Backspace"]),
    ("clear the text", &["Ctrl+A", "Backspace"]),
    ("clear this", &["Ctrl+A", "Backspace"]),
    // "Clear what's there on the text" (owner 2026-12-31): the box the cursor is in.
    ("clear what s there", &["Ctrl+A", "Backspace"]),
    ("clear what s there on the text", &["Ctrl+A", "Backspace"]),
    ("clear what s there in the text", &["Ctrl+A", "Backspace"]),
    ("clear what s in the text", &["Ctrl+A", "Backspace"]),
    ("clear what is there", &["Ctrl+A", "Backspace"]),
    ("clear what is there on the text", &["Ctrl+A", "Backspace"]),
    ("clear what is there in the text", &["Ctrl+A", "Backspace"]),
    ("clear whats there", &["Ctrl+A", "Backspace"]),
    ("clear whats there on the text", &["Ctrl+A", "Backspace"]),
    ("clear what i typed", &["Ctrl+A", "Backspace"]),
    ("clear what i wrote", &["Ctrl+A", "Backspace"]),
    ("clear what is typed", &["Ctrl+A", "Backspace"]),
    ("clear all the text", &["Ctrl+A", "Backspace"]),
    ("clear all text", &["Ctrl+A", "Backspace"]),
    ("clear this text", &["Ctrl+A", "Backspace"]),
    ("clear that", &["Ctrl+A", "Backspace"]),
    ("clear that text", &["Ctrl+A", "Backspace"]),
    ("clear the box", &["Ctrl+A", "Backspace"]),
    ("clear the text box", &["Ctrl+A", "Backspace"]),
    ("clear the field", &["Ctrl+A", "Backspace"]),
    ("clear the cursor", &["Ctrl+A", "Backspace"]),
    ("clear cursor", &["Ctrl+A", "Backspace"]),
    ("clear at the cursor", &["Ctrl+A", "Backspace"]),
    ("clear the text at the cursor", &["Ctrl+A", "Backspace"]),
    ("delete everything", &["Ctrl+A", "Backspace"]),
    ("delete all the text", &["Ctrl+A", "Backspace"]),
    ("remove all the text", &["Ctrl+A", "Backspace"]),
    ("erase everything", &["Ctrl+A", "Backspace"]),
    ("erase the text", &["Ctrl+A", "Backspace"]),
    ("scratch that", &["Ctrl+A", "Backspace"]),
    // Move
    ("go to top", &["Ctrl+Home"]),
    ("go to the top", &["Ctrl+Home"]),
    ("top of the page", &["Ctrl+Home"]),
    ("go to the top of the page", &["Ctrl+Home"]),
    ("scroll to top", &["Ctrl+Home"]),
    ("scroll to the top", &["Ctrl+Home"]),
    ("go to bottom", &["Ctrl+End"]),
    ("go to the bottom", &["Ctrl+End"]),
    ("bottom of the page", &["Ctrl+End"]),
    ("go to the bottom of the page", &["Ctrl+End"]),
    ("go to the end of the page", &["Ctrl+End"]),
    ("end of the page", &["Ctrl+End"]),
    ("scroll to bottom", &["Ctrl+End"]),
    ("scroll to the bottom", &["Ctrl+End"]),
    ("previous page", &["Alt+Left"]),
    ("go to the previous page", &["Alt+Left"]),
    ("next page", &["Alt+Right"]),
    ("go to the next page", &["Alt+Right"]),
    ("go to start of line", &["Home"]),
    ("go to the start of the line", &["Home"]),
    ("go to beginning of line", &["Home"]),
    ("go to the beginning of the line", &["Home"]),
    ("go to end of line", &["End"]),
    ("go to the end of the line", &["End"]),
    ("go to start of document", &["Ctrl+Home"]),
    ("go to the start of the document", &["Ctrl+Home"]),
    ("go to beginning of document", &["Ctrl+Home"]),
    ("go to the beginning of the document", &["Ctrl+Home"]),
    ("go to end of document", &["Ctrl+End"]),
    ("go to the end of the document", &["Ctrl+End"]),
    ("page up", &["PageUp"]),
    ("page down", &["PageDown"]),
    ("scroll up", &["PageUp"]),
    ("scroll down", &["PageDown"]),
    // Select. A word: to the next word's start, then back with Shift, so the cursor anywhere in the
    // word (or at its start) selects that word and the space after it, as Windows does.
    ("select line", &["Home", "Shift+End"]),
    ("select the line", &["Home", "Shift+End"]),
    ("select this line", &["Home", "Shift+End"]),
    ("select word", &["Ctrl+Right", "Ctrl+Shift+Left"]),
    ("select the word", &["Ctrl+Right", "Ctrl+Shift+Left"]),
    ("select this word", &["Ctrl+Right", "Ctrl+Shift+Left"]),
    ("select to end of line", &["Shift+End"]),
    ("select to the end of the line", &["Shift+End"]),
    ("select to start of line", &["Shift+Home"]),
    ("select to the start of the line", &["Shift+Home"]),
    ("select to beginning of line", &["Shift+Home"]),
    ("select to the beginning of the line", &["Shift+Home"]),
    // Browser
    ("refresh", &["F5"]),
    ("refresh page", &["F5"]),
    ("refresh the page", &["F5"]),
    ("reload", &["F5"]),
    ("reload page", &["F5"]),
    ("reload the page", &["F5"]),
    ("go back", &["Alt+Left"]),
    ("go forward", &["Alt+Right"]),
    ("next tab", &["Ctrl+Tab"]),
    ("previous tab", &["Ctrl+Shift+Tab"]),
    // The key marked "+" is "=" without Shift; Ctrl with it zooms in every browser.
    ("zoom in", &["Ctrl+="]),
    ("zoom out", &["Ctrl+-"]),
];

/// The keys a phrase said on its own presses, or `None`. `normalized` is as
/// [`super::text::normalize`] leaves it.
pub fn keys(normalized: &str) -> Option<&'static [&'static str]> {
    let said = normalized.strip_prefix("ctrl ").map_or_else(|| normalized.to_string(), |rest| format!("control {rest}"));
    TABLE.iter().find(|(phrase, _)| *phrase == said).map(|(_, keys)| *keys)
}

/// "Paste and send", "paste it here and press enter": what was copied, then Enter. The whole phrase only.
/// "Send" is also heard as "sign" or "sent" ("Paste and sign." typed "and sign", owner's log 2026-12-31).
pub fn paste_and_send(said: &str) -> bool {
    const SMALL: [&str; 22] = ["please", "ok", "okay", "now", "just", "it", "that", "this", "here", "there", "the", "and", "then", "what", "i", "have", "copied", "clipboard", "text", "message", "in", "oasis"];
    let normal = super::text::normalize(said);
    let words: Vec<&str> = normal.split_whitespace().filter(|w| !SMALL.contains(w)).collect();
    matches!(words.as_slice(), ["paste" | "pasted", "send" | "sent" | "sand" | "sign" | "submit" | "enter"] | ["paste" | "pasted", "press" | "hit", "enter" | "send"])
}

/// The action for a phrase in the table, and its label: one `Shortcut`, or an automation of
/// `Shortcut` steps when it takes more than one press.
pub fn lookup(normalized: &str) -> Option<(ButtonAction, String)> {
    let keys = keys(normalized)?;
    let action = match keys {
        [one] => ButtonAction { kind: ActionKind::Shortcut.as_str().into(), value: (*one).into(), steps: vec![] },
        _ => ButtonAction {
            kind: ActionKind::Automation.as_str().into(),
            value: String::new(),
            steps: keys.iter().map(|k| ActionStep { kind: ActionKind::Shortcut.as_str().into(), value: (*k).into(), ..Default::default() }).collect(),
        },
    };
    Some((action, keys.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_and_send_is_one_request_however_it_is_heard() {
        for said in ["Paste and send.", "Paste, and send", "paste and send it", "Paste it here and press enter.", "Paste and sign.", "paste what I have copied and send it", "please paste that and then hit enter"] {
            assert!(paste_and_send(said), "{said}");
            assert_eq!(crate::voice::split::split_requests(said).len(), 1, "{said}");
        }
        for said in ["Paste.", "Send it.", "paste and send it to Dhanush", "send and paste", "paste the sign in the document", "I will paste and send it later"] {
            assert!(!paste_and_send(said), "{said}");
        }
    }
}
