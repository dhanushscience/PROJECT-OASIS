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

/// A control in the window in front, as screen control sees it (read by `oasis-win`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Element {
    pub name: String,
    /// The UI Automation control type without "ControlType.": `Button`, `ListItem`, `Edit`, …
    pub role: String,
    /// Screen pixels: left, top, right, bottom.
    pub rect: (i32, i32, i32, i32),
    pub focused: bool,
    pub selected: bool,
}

impl Element {
    pub fn centre(&self) -> (i32, i32) {
        ((self.rect.0 + self.rect.2) / 2, (self.rect.1 + self.rect.3) / 2)
    }
    fn visible(&self) -> bool {
        self.rect.2 > self.rect.0 && self.rect.3 > self.rect.1
    }
    fn is_field(&self) -> bool {
        matches!(self.role.as_str(), "Edit" | "Document" | "ComboBox")
    }
}

/// Roles each kind may act on.
pub fn roles_for(kind: &str) -> &'static [&'static str] {
    match kind {
        "type" => &["Edit", "Document", "ComboBox"],
        "next_item" | "previous_item" => LIST_ROLES,
        // No Document / Pane / Window: clicking a whole page picks nothing (owner test 2026-12-15).
        _ => &["Button", "ListItem", "DataItem", "TreeItem", "Hyperlink", "TabItem", "MenuItem", "Edit", "ComboBox", "CheckBox", "RadioButton", "SplitButton", "Text"],
    }
}
const VERBS: [&str; 10] = ["click", "click on", "tap", "tap on", "press", "hit", "select", "choose", "pick", "open"];
const LIST_ROLES: &[&str] = &["ListItem", "DataItem", "TreeItem"];
/// D1 did well on 6-9 options and badly on 16 (tests 2026-12-15).
pub const SHORTLIST: usize = 12;
const STOP: [&str; 14] = ["on", "the", "a", "an", "button", "to", "this", "that", "it", "please", "one", "item", "in", "of"];

fn words(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// The words that name the target: the phrase without its lead, fillers and small words.
pub fn target_words(phrase: &str) -> Vec<String> {
    let all = words(phrase);
    let start = all.iter().take_while(|w| FILLERS.contains(&w.as_str())).count();
    let rest = all[start..].join(" ");
    // Only pure verbs go: "delete", "reply", "send" also name the button to press.
    let lead = VERBS.iter().filter(|l| rest == **l || rest.starts_with(&format!("{l} "))).map(|l| l.split(' ').count()).max().unwrap_or(0);
    all[start + lead..].iter().filter(|w| !STOP.contains(&w.as_str())).cloned().collect()
}

/// Words that say the target is a text box ("the search bar").
const FIELD_HINTS: [&str; 5] = ["bar", "box", "field", "input", "textbox"];

/// Indices of the elements D1 may choose from, best first, at most [`SHORTLIST`]. Only elements
/// whose name shares a word with the phrase (a slip allowed); with no naming words ("delete that"
/// has one, "click on this" none), the focused or selected one. Empty: nothing on screen fits, so
/// nothing is clicked (owner test 2026-12-15: guesses clicked the title bar). The same control read
/// twice (WhatsApp shows its page twice) counts once.
pub fn shortlist(kind: &str, elements: &[Element], phrase: &str) -> Vec<usize> {
    let roles = roles_for(kind);
    let wanted = target_words(phrase);
    let field_hint = wanted.iter().any(|w| FIELD_HINTS.contains(&w.as_str()));
    let naming: Vec<&String> = wanted.iter().filter(|w| !FIELD_HINTS.contains(&w.as_str())).collect();
    let mut seen = std::collections::HashSet::new();
    let mut scored: Vec<(usize, usize)> = elements
        .iter()
        .enumerate()
        .filter(|(_, e)| e.visible() && roles.contains(&e.role.as_str()) && (!e.name.trim().is_empty() || e.is_field()))
        .filter(|(_, e)| seen.insert((e.role.clone(), e.name.clone(), e.rect)))
        .filter_map(|(i, e)| {
            let name = words(&e.name);
            let hits = naming.iter().filter(|w| name.iter().any(|n| near(w, n))).count();
            let score = if naming.is_empty() && !field_hint {
                usize::from(e.focused || e.selected)
            } else {
                hits * 2 + if field_hint && e.is_field() { 3 } else { 0 }
            };
            // "type …" may land in any text box; a click needs a reason.
            (score > 0 || kind == "type").then_some((i, score))
        })
        .collect();
    scored.sort_by_key(|&(i, score)| (std::cmp::Reverse(score), elements[i].rect.1, elements[i].rect.0));
    scored.into_iter().take(SHORTLIST).map(|(i, _)| i).collect()
}

/// The kind told by the first words, when they leave no doubt; `None`: ask D1 ("open …" may be an
/// app or an item on screen). Owner test 2026-12-15: D1 gave "next one" only 0.44.
pub fn rule_kind(phrase: &str) -> Option<&'static str> {
    let all = words(phrase);
    let start = all.iter().take_while(|w| FILLERS.contains(&w.as_str())).count();
    let rest = all[start..].join(" ");
    let starts = |l: &str| rest == l || rest.starts_with(&format!("{l} "));
    if ["write a message", "send a message", "message"].iter().any(|l| starts(l)) {
        Some("send_message")
    } else if starts("type") {
        Some("type")
    } else if ["next", "skip", "not this", "go to the next"].iter().any(|l| starts(l)) {
        Some("next_item")
    } else if ["previous", "go back", "back to", "go to the previous"].iter().any(|l| starts(l)) {
        Some("previous_item")
    } else if (starts("press") || starts("hit") || starts("send")) && key_for(phrase).is_some() && target_words(phrase).len() <= 2 {
        Some("press_key")
    } else if ["click", "tap", "press", "hit", "select", "choose", "pick", "delete", "remove", "reply", "forward"].iter().any(|l| starts(l)) {
        Some("click")
    } else {
        None
    }
}

/// A spoken word matches a name word: the same, its start, or one slip in five letters (speech
/// heard "Danish" for the chat "Danush", owner test 2026-12-15).
fn near(spoken: &str, name: &str) -> bool {
    spoken == name
        || (spoken.len() > 3 && name.starts_with(spoken))
        || (spoken.len() >= 5 && crate::matching::levenshtein(spoken, name) * 5 <= spoken.len())
}

/// "first", "second", … "last" in the phrase: which list item, counted from the top (last = -1).
pub fn position(phrase: &str) -> Option<i32> {
    let w = words(phrase);
    let has = |x: &str| w.iter().any(|v| v == x);
    [("first", 0), ("second", 1), ("third", 2), ("fourth", 3), ("fifth", 4), ("last", -1)].iter().find(|(k, _)| has(k)).map(|&(_, n)| n)
}

/// The list items of the window, top to bottom.
pub fn list_items(elements: &[Element]) -> Vec<usize> {
    let mut items: Vec<usize> = (0..elements.len()).filter(|&i| LIST_ROLES.contains(&elements[i].role.as_str()) && elements[i].visible() && !elements[i].name.trim().is_empty()).collect();
    items.sort_by_key(|&i| (elements[i].rect.1, elements[i].rect.0));
    items
}

/// The list item at `pos` (see [`position`]).
pub fn nth_item(elements: &[Element], pos: i32) -> Option<usize> {
    let items = list_items(elements);
    if pos < 0 { items.last().copied() } else { items.get(pos as usize).copied() }
}

/// The list item `step` places after (1) or before (-1) the one named `anchor`; with no anchor
/// found, after or before the selected item.
pub fn neighbour(elements: &[Element], anchor: Option<&str>, step: i32) -> Option<usize> {
    let items = list_items(elements);
    let at = anchor
        .and_then(|a| items.iter().position(|&i| elements[i].name == a))
        .or_else(|| items.iter().position(|&i| elements[i].selected || elements[i].focused))?;
    let to = at as i32 + step;
    (to >= 0).then(|| items.get(to as usize).copied()).flatten()
}

/// The words to type: everything after "type", as spoken (a final full stop dropped).
pub fn typed_text(phrase: &str) -> Option<String> {
    let lower = phrase.to_lowercase();
    let at = lower.find("type ")? + 5;
    let text = phrase[at..].trim().trim_end_matches('.').trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// The key a "press" phrase names, as a shortcut value.
pub fn key_for(phrase: &str) -> Option<&'static str> {
    let w = words(phrase);
    let has = |x: &str| w.iter().any(|v| v == x);
    if has("enter") || has("return") || has("send") {
        Some("Enter")
    } else if has("escape") || has("cancel") {
        Some("Escape")
    } else if has("tab") {
        Some("Tab")
    } else if has("backspace") {
        Some("Backspace")
    } else {
        None
    }
}

/// A click on this asks first (design §7).
pub fn is_risky(name: &str) -> bool {
    let n = name.to_lowercase();
    ["delete", "remove", "send", "pay", "buy", "sign out", "log out", "close", "discard", "uninstall"].iter().any(|r| n.contains(r))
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


    fn el(name: &str, role: &str, top: i32) -> Element {
        Element { name: name.into(), role: role.into(), rect: (0, top, 100, top + 20), ..Default::default() }
    }

    fn inbox() -> Vec<Element> {
        vec![
            el("Search", "Edit", 0),
            el("Delete", "Button", 10),
            el("Reply", "Button", 10),
            el("Invoice 4821 overdue - Acme Billing", "ListItem", 100),
            el("Lunch on Friday? - Sarah Chen", "ListItem", 130),
            el("Your flight to Berlin - Lufthansa", "ListItem", 160),
            el("", "Button", 20),
            Element { name: "Hidden".into(), role: "Button".into(), ..Default::default() },
        ]
    }

    #[test]
    fn target_words_drop_the_lead_and_small_words() {
        assert_eq!(target_words("Please click on the search button."), ["search"]);
        assert_eq!(target_words("open the email from Sarah"), ["email", "from", "sarah"]);
        assert_eq!(target_words("delete that"), ["delete"]);
        assert_eq!(inbox()[shortlist("click", &inbox(), "delete that")[0]].name, "Delete");
    }

    #[test]
    fn shortlist_ranks_name_matches_first_and_skips_hidden_and_nameless() {
        let e = inbox();
        let s = shortlist("click", &e, "open the one from Sarah");
        assert_eq!(e[s[0]].name, "Lunch on Friday? - Sarah Chen");
        assert!(!s.iter().any(|&i| e[i].name.is_empty() || e[i].name == "Hidden"));
        let t = shortlist("type", &e, "type hello");
        assert_eq!(t.iter().map(|&i| e[i].name.as_str()).collect::<Vec<_>>(), ["Search"]);
        let many: Vec<Element> = (0..30).map(|i| el(&format!("Entry {i}"), "Button", i)).collect();
        assert_eq!(shortlist("click", &many, "click entry").len(), SHORTLIST);
    }

    #[test]
    fn no_match_means_no_target_and_duplicates_count_once() {
        // Owner's log 2026-12-15: "click on Plus" clicked the title bar.
        let e = vec![el("WhatsApp", "Text", 0), el("Minimize", "Button", 0), el("WhatsApp", "Document", 0), el("Search", "Button", 50), el("Search", "Button", 50)];
        assert!(shortlist("click", &e, "click on Plus").is_empty());
        assert!(shortlist("click", &e, "click on this").is_empty());
        assert_eq!(shortlist("click", &e, "click on search"), [3]);
        assert!(shortlist("click", &e, "click on whatsapp").iter().all(|&i| e[i].role != "Document"));
    }

    #[test]
    fn bar_or_box_prefers_the_text_box() {
        let e = vec![el("Search", "Button", 50), el("Search or start a new chat", "Edit", 100)];
        assert_eq!(e[shortlist("click", &e, "click on the search bar")[0]].role, "Edit");
        assert_eq!(e[shortlist("click", &e, "click on search")[0]].role, "Button");
    }

    #[test]
    fn plain_leads_decide_the_kind_without_the_model() {
        assert_eq!(rule_kind("Next one."), Some("next_item"));
        assert_eq!(rule_kind("not this one, the next one"), Some("next_item"));
        assert_eq!(rule_kind("go back to the previous one"), Some("previous_item"));
        assert_eq!(rule_kind("Type GitHub"), Some("type"));
        assert_eq!(rule_kind("press enter"), Some("press_key"));
        assert_eq!(rule_kind("send it"), Some("press_key"));
        assert_eq!(rule_kind("press the like button"), Some("click"));
        assert_eq!(rule_kind("Click on search."), Some("click"));
        assert_eq!(rule_kind("delete that"), Some("click"));
        assert_eq!(rule_kind("write a message to Kaver saying hi"), Some("send_message"));
        assert_eq!(rule_kind("open the email from Sarah"), None);
    }

    #[test]
    fn a_one_letter_slip_still_finds_the_name() {
        let e = vec![el("Danush", "ListItem", 0), el("Daniel", "ListItem", 20), el("Kaver", "ListItem", 40)];
        assert_eq!(e[shortlist("click", &e, "click on Danish")[0]].name, "Danush");
        assert!(!near("cat", "car"));
    }

    #[test]
    fn position_words_pick_list_items_top_down() {
        let e = inbox();
        assert_eq!(position("open the first one"), Some(0));
        assert_eq!(position("open the last email"), Some(-1));
        assert_eq!(position("open the invoice"), None);
        assert_eq!(e[nth_item(&e, 0).unwrap()].name, "Invoice 4821 overdue - Acme Billing");
        assert_eq!(e[nth_item(&e, -1).unwrap()].name, "Your flight to Berlin - Lufthansa");
        assert_eq!(nth_item(&e, 7), None);
    }

    #[test]
    fn next_and_previous_move_from_the_last_click_or_the_selection() {
        let mut e = inbox();
        assert_eq!(e[neighbour(&e, Some("Lunch on Friday? - Sarah Chen"), 1).unwrap()].name, "Your flight to Berlin - Lufthansa");
        assert_eq!(e[neighbour(&e, Some("Lunch on Friday? - Sarah Chen"), -1).unwrap()].name, "Invoice 4821 overdue - Acme Billing");
        assert_eq!(neighbour(&e, Some("Your flight to Berlin - Lufthansa"), 1), None);
        assert_eq!(neighbour(&e, None, 1), None);
        e[3].selected = true;
        assert_eq!(e[neighbour(&e, Some("gone"), 1).unwrap()].name, "Lunch on Friday? - Sarah Chen");
    }

    #[test]
    fn typed_text_keys_and_risky_names() {
        assert_eq!(typed_text("Type Hello there."), Some("Hello there".into()));
        assert_eq!(typed_text("type"), None);
        assert_eq!(key_for("press enter"), Some("Enter"));
        assert_eq!(key_for("send it"), Some("Enter"));
        assert_eq!(key_for("press escape"), Some("Escape"));
        assert_eq!(key_for("press the button"), None);
        assert!(is_risky("Delete"));
        assert!(is_risky("Send message"));
        assert!(!is_risky("Reply"));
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
