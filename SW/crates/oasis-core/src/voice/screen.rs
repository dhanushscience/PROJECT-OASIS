//! Screen control (test, `docs/superpowers/specs/2026-12-15-screen-control-design.md`): the command
//! kinds D1-Omni sorts a spoken phrase into, and which of them screen control takes.

use crate::voice::command::router::score;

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
const LEADS: [&str; 30] = [
    "click", "tap", "press", "hit", "type", "select", "choose", "pick", "open", "go to", "show me", "switch to", "search", "find", "move to", "next", "previous", "go back",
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
    // A message carries its own text, so it may run longer.
    let message = ["write a message", "send a message", "message"].iter().any(|l| rest.starts_with(&format!("{l} ")));
    words.len() <= if message { 30 } else { MAX_WORDS }
        && LEADS.iter().any(|l| rest == *l || rest.starts_with(&format!("{l} ")))
        // A command OASIS already knows ("select all", "copy that", "next tab") is never a screen
        // command (owner test 2026-12-16: "select all" clicked WhatsApp's "All" filter).
        && crate::voice::command::edit::keys(&crate::voice::command::text::normalize(text)).is_none()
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
const VERBS: [&str; 14] = ["click", "click on", "tap", "tap on", "press", "hit", "select", "choose", "pick", "open", "open up", "go to", "show me", "switch to"];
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

/// How well the spoken words match a control's name, 0 to 1: the router's own score (the one
/// behind "Did you mean …?"), on the words as spoken, run together ("paymonth" / "pay month"), and
/// by sound ("danosh signs" / "Dhanush Science"), against every run of about as many name words.
pub fn name_score(spoken: &[&str], name: &str) -> f64 {
    let name = words(name);
    let n = spoken.len();
    if n == 0 || name.is_empty() {
        return 0.0;
    }
    let said = spoken.join(" ");
    // "twenty four k gold" is the chat "24k GOLD" (owner's log 2026-12-16).
    let with_digits = crate::speech::numbers::apply(&said).to_lowercase();
    let m = with_digits.split_whitespace().count();
    let digits = with_digits.replace(' ', "");
    let mut best: f64 = 0.0;
    for len in n.min(m).saturating_sub(1).max(1)..=(n.max(m) + 1).min(name.len()) {
        for run in name.windows(len) {
            let part = run.join(" ");
            best = best
                .max(score(&said, &part))
                .max(score(&said.replace(' ', ""), &part.replace(' ', "")))
                .max(score(&sound(&said), &sound(&part)))
                .max(score(&digits, &part.replace(' ', "")));
        }
    }
    best
}

/// A rough sound key: letters that sound alike made the same, each vowel run one "a", doubles
/// dropped. "science" and "signs" come out close; "dhanush" and "danosh" the same.
pub fn sound(text: &str) -> String {
    let t = text.to_lowercase();
    let t = t.replace("ph", "f").replace("ck", "k").replace("sc", "s").replace("ce", "se").replace("ci", "si").replace("cy", "sy");
    let mut out = String::new();
    let mut prev = '\0';
    for c in t.chars() {
        let c = match c {
            'a' | 'e' | 'i' | 'o' | 'u' | 'y' => 'a',
            'c' | 'q' => 'k',
            'z' => 's',
            'h' if prev != ' ' && prev != '\0' => continue, // "dh", "sh", "th": the h is soft
            ' ' => ' ',
            c if c.is_alphanumeric() => c,
            _ => continue,
        };
        if c != prev {
            out.push(c);
        }
        prev = c;
    }
    out
}

/// Words that say what kind of thing is meant ("the chat", "the email"), not its name.
const CONTAINERS: [&str; 9] = ["chat", "chats", "conversation", "email", "mail", "message", "messages", "group", "s"];

/// A name scoring this or more is a match (the router's "Did you mean" bar).
pub const MATCH: f64 = 0.55;

/// Indices of the elements D1 may choose from, best first, at most [`SHORTLIST`], with their
/// scores. Only elements whose name matches the phrase (see [`name_score`]); with no naming words
/// ("click on this"), the focused or selected one. Empty: nothing on screen fits, so nothing is
/// clicked (owner test 2026-12-15: guesses clicked the title bar). A control inside a better one
/// (a chat's name inside its row) and the same control read twice are dropped.
pub fn shortlist(kind: &str, elements: &[Element], phrase: &str) -> Vec<usize> {
    scored_shortlist(kind, elements, phrase).into_iter().map(|(i, _)| i).collect()
}

/// [`shortlist`] with each score.
pub fn scored_shortlist(kind: &str, elements: &[Element], phrase: &str) -> Vec<(usize, f64)> {
    let roles = roles_for(kind);
    let wanted = target_words(phrase);
    let field_hint = wanted.iter().any(|w| FIELD_HINTS.contains(&w.as_str()));
    // "button" / "icon" are small words for the name, but say what kind of control.
    let button_hint = words(phrase).iter().any(|w| w == "button" || w == "icon");
    let mut naming: Vec<&str> = wanted.iter().map(String::as_str).filter(|w| !FIELD_HINTS.contains(w)).collect();
    // "open Dana's chat": "chat" says what kind of thing, not its name (when a name is left).
    if naming.iter().any(|w| !CONTAINERS.contains(w)) {
        naming.retain(|w| !CONTAINERS.contains(w));
    }
    let mut scored: Vec<(usize, f64)> = elements
        .iter()
        .enumerate()
        .filter(|(_, e)| e.visible() && roles.contains(&e.role.as_str()) && (!e.name.trim().is_empty() || e.is_field()))
        .filter_map(|(i, e)| {
            let score = if naming.is_empty() {
                if field_hint { f64::from(u8::from(e.is_field())) } else { f64::from(u8::from(e.focused || e.selected)) }
            } else {
                let s = name_score(&naming, &e.name);
                // "search": a box to type in, not the magnifier button beside it (owner, 2026-12-16).
                let searching = naming.iter().any(|w| *w == "search" || *w == "find") && !button_hint;
                let bonus = if (field_hint || searching) && e.is_field() || button_hint && e.role.contains("Button") { 0.3 } else { 0.0 };
                if s < MATCH { 0.0 } else { s + bonus }
            };
            // Something to press beats a label with the same words.
            let score = if score > 0.0 && e.role != "Text" { score + 0.05 } else { score };
            // "type …" may land in any text box; a click needs a reason.
            (score > 0.0 || kind == "type").then_some((i, score))
        })
        .collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1).then((elements[a.0].rect.1, elements[a.0].rect.0).cmp(&(elements[b.0].rect.1, elements[b.0].rect.0))));
    let mut kept: Vec<(usize, f64)> = Vec::new();
    for (i, s) in scored {
        let e = &elements[i];
        let inside = |o: &Element| o.rect.0 <= e.rect.0 && o.rect.1 <= e.rect.1 && o.rect.2 >= e.rect.2 && o.rect.3 >= e.rect.3;
        let around = |o: &Element| e.rect.0 <= o.rect.0 && e.rect.1 <= o.rect.1 && e.rect.2 >= o.rect.2 && e.rect.3 >= o.rect.3;
        // Same place, or one inside the other with as good a score: one thing on screen.
        if kept.iter().any(|&(k, ks)| (inside(&elements[k]) || around(&elements[k])) && ks >= s - 0.06 && s > 0.0) {
            continue;
        }
        kept.push((i, s));
        if kept.len() == SHORTLIST {
            break;
        }
    }
    kept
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
    } else if ["next", "skip", "not this", "go to the next", "go to next", "move to the next", "move to next"].iter().any(|l| starts(l)) {
        Some("next_item")
    } else if ["previous", "go back", "back to", "go to the previous", "go to previous", "move to the previous", "move to previous"].iter().any(|l| starts(l)) {
        Some("previous_item")
    } else if ["search", "find"].iter().any(|l| starts(l)) {
        Some("search")
    } else if ["open", "go to", "show me", "switch to", "move to"].iter().any(|l| starts(l)) {
        Some("open")
    } else if (starts("press") || starts("hit") || starts("send")) && key_for(phrase).is_some() && target_words(phrase).len() <= 2 {
        Some("press_key")
    } else if ["click", "tap", "press", "hit", "select", "choose", "pick", "delete", "remove", "reply", "forward"].iter().any(|l| starts(l)) {
        Some("click")
    } else {
        None
    }
}

/// "first", "second", … "last" in the phrase: which list item, counted from the top (last = -1).
/// Only when nothing else names the item: "go to First Source via Superset" is a name, not a place
/// (owner's mail test 2026-12-16).
pub fn position(phrase: &str) -> Option<i32> {
    const PLACES: [(&str, i32); 6] = [("first", 0), ("second", 1), ("third", 2), ("fourth", 3), ("fifth", 4), ("last", -1)];
    let rest = target_words(phrase);
    let place = PLACES.iter().find(|(k, _)| rest.iter().any(|w| w == k)).map(|&(_, n)| n)?;
    rest.iter()
        .all(|w| PLACES.iter().any(|(k, _)| k == w) || CONTAINERS.contains(&w.as_str()) || ["item", "result", "row", "email", "mail", "one"].contains(&w.as_str()))
        .then_some(place)
}

/// The words to search for: what follows "search", "search for" or "find".
pub fn search_text(phrase: &str) -> Option<String> {
    let lower = phrase.to_lowercase();
    let at = ["search for ", "search ", "find "].iter().find_map(|l| lower.find(l).map(|i| i + l.len()))?;
    let text = phrase[at..].trim().trim_end_matches(['.', '?']).trim();
    (!text.is_empty()).then(|| text.to_string())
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

/// Who a message is for and what it says: "write a message to my friend Kaver saying I'll be
/// late" → ("Kaver", "I'll be late"). The text may be empty ("message Kaver").
pub fn message_parts(phrase: &str) -> Option<(String, String)> {
    let lower = phrase.to_lowercase();
    let body = ["write a message to ", "send a message to ", "message to ", "text ", "message "]
        .iter()
        .find_map(|l| lower.find(l).map(|i| i + l.len()))?;
    let (who, text) = match [" saying ", " that says ", " that ", " say "].iter().find_map(|s| lower[body..].find(s).map(|i| (body + i, body + i + s.len()))) {
        Some((end, start)) => (&phrase[body..end], phrase[start..].trim().trim_end_matches('.').trim()),
        None => (&phrase[body..], ""),
    };
    let mut who = who.trim().trim_end_matches(['.', ',']).trim();
    for lead in ["to ", "my friend ", "my ", "friend "] {
        if who.to_lowercase().starts_with(lead) {
            who = who[lead.len()..].trim();
        }
    }
    (!who.is_empty() && !who.eq_ignore_ascii_case("to")).then(|| (who.to_string(), text.to_string()))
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
        assert_eq!(target_words("go to Dana's chat"), ["dana", "s", "chat"]);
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
        // "search" itself favours the box (owner's screenshot 2026-12-16: two search controls).
        assert_eq!(e[shortlist("click", &e, "click on search")[0]].role, "Edit");
        assert_eq!(e[shortlist("click", &e, "click on the search button")[0]].role, "Button");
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
        assert_eq!(rule_kind("open the email from Sarah"), Some("open"));
        assert_eq!(rule_kind("go to Dana's chat"), Some("open"));
        assert_eq!(rule_kind("go to the next one"), Some("next_item"));
        assert_eq!(rule_kind("what is the weather"), None);
        assert_eq!(rule_kind("Go to next one."), Some("next_item"));
        assert_eq!(rule_kind("search Kaver"), Some("search"));
        assert_eq!(search_text("Search for Kaver."), Some("Kaver".into()));
        assert_eq!(search_text("find the invoice"), Some("the invoice".into()));
    }

    #[test]
    fn misheard_names_from_the_owners_log_still_match() {
        // Owner's WhatsApp, 2026-12-15: what speech heard, and the chat it meant.
        let chats = vec![
            el("DHANUSH SCIENCE (You) 8:24 pm", "DataItem", 0),
            el("CHIMPANZEE 6:29 pm Reacted to: Yup", "DataItem", 80),
            el("HIGH SCHOOL TEACHER 11:35 pm No I will not record", "DataItem", 160),
            el("VIKAS AGV 2 8:31 pm", "DataItem", 240),
            el("24k GOLD Yesterday Okay", "DataItem", 320),
        ];
        for (heard, chat) in [("click on Danosh Signs", 0), ("click on Dana Signs", 0), ("click on chimpanzees", 1), ("click on Chimpaji", 1), ("click on high school teacher", 2), ("click on Vikas A G V 2", 3), ("open twenty four K gold chat", 4), ("Open twenty-four k gold", 4)] {
            let s = shortlist("click", &chats, heard);
            assert_eq!(s.first(), Some(&chat), "{heard}: {:?}", scored_shortlist("click", &chats, heard));
        }
        // Too far to be safe: speech must get closer, or the Dictionary must hold the name.
        assert!(shortlist("click", &chats, "click on Diverse Signs").is_empty());
        assert!(shortlist("click", &chats, "click on payment").is_empty());
        assert!(shortlist("click", &chats, "click on minimize").is_empty());
        // Said without "click" (owner, 2026-12-16): "chat" is no part of the name.
        assert_eq!(shortlist("open", &chats, "open Dana Signs chat").first(), Some(&0));
        assert_eq!(shortlist("open", &chats, "go to the chimpanzee chat").first(), Some(&1));
    }

    #[test]
    fn a_chat_row_and_its_name_inside_count_once() {
        let mut row = el("CHIMPANZEE 6:29 pm Reacted to: Yup", "DataItem", 80);
        row.rect = (0, 80, 400, 150);
        let mut name = el("CHIMPANZEE 6:29 pm", "DataItem", 85);
        name.rect = (10, 85, 300, 110);
        let mut message = el("You can chip it Frequent chimpanzee?", "Text", 400);
        message.rect = (500, 400, 900, 420);
        let e = vec![name, row, message];
        let s = scored_shortlist("click", &e, "click on chimpanzee");
        assert_eq!(s.len(), 2, "{s:?}");
        assert_eq!(e[s[0].0].role, "DataItem");
        assert!(s[0].1 > s[1].1);
    }

    #[test]
    fn sound_keys() {
        assert_eq!(sound("Dhanush"), sound("danosh"));
        assert_eq!(sound("pay month"), "pa mant");
    }

    #[test]
    fn a_one_letter_slip_still_finds_the_name() {
        let e = vec![el("Danush", "ListItem", 0), el("Daniel", "ListItem", 20), el("Kaver", "ListItem", 40)];
        assert_eq!(e[shortlist("click", &e, "click on Danish")[0]].name, "Danush");

    }

    #[test]
    fn position_words_pick_list_items_top_down() {
        let e = inbox();
        assert_eq!(position("open the first one"), Some(0));
        assert_eq!(position("open the last email"), Some(-1));
        assert_eq!(position("open the invoice"), None);
        assert_eq!(position("go to First Source via Superset"), None);
        assert_eq!(position("open the first email"), Some(0));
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
    fn message_parts_split_who_and_what() {
        assert_eq!(message_parts("write a message to my friend Kaver saying I will be late."), Some(("Kaver".into(), "I will be late".into())));
        assert_eq!(message_parts("Send a message to Mahesh Sir that I am on the way"), Some(("Mahesh Sir".into(), "I am on the way".into())));
        assert_eq!(message_parts("message Danush"), Some(("Danush".into(), String::new())));
        assert_eq!(message_parts("write a message to"), None);
        assert_eq!(message_parts("click on search"), None);
    }

    #[test]
    fn known_commands_never_go_to_screen_control() {
        for known in ["Select all", "select all.", "copy that", "undo"] {
            assert!(!worth_asking(known), "{known}");
        }
        assert!(worth_asking("search Kaver"));
        assert!(!worth_asking("go back")); // the browser's back, as before
        assert!(worth_asking("write a message to my friend Kaver saying I will be late because the bus did not come on time today"));
    }

    #[test]
    fn only_short_command_like_phrases_are_asked() {
        // Phrases from the owner's log, 2026-12-15.
        for yes in ["Click on search.", "Please click on Danush", "Open WhatsApp.", "Type hello there", "next one", "Not this one, the next one", "go back to the previous one", "write a message to Kaver saying I'll be late"] {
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
