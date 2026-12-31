//! Screen control (test, `docs/superpowers/specs/2026-12-15-screen-control-design.md`): the command
//! kinds D1 sorts a spoken phrase into, and which of them screen control takes.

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
const LEADS: [&str; 36] = [
    "click", "tap", "press", "hit", "type", "select", "choose", "pick", "open", "go to", "show me", "switch to", "search", "find", "move to", "next", "previous", "go back",
    "go to the next", "go to the previous", "back to", "not this", "skip", "delete", "remove", "reply",
    "forward", "send", "write a message", "message",
    // Email requests (owner 2026-12-16).
    "write an email", "write a mail", "compose", "draft an email", "email", "mail",
];
/// How a message request starts. "send message to this" has no "a" (owner 2026-12-18); "send the
/// message" alone stays the Enter key.
const MESSAGE_LEADS: [&str; 6] = ["write a message", "send a message", "message", "send message to", "send the message to", "send message here"];
const FILLERS: [&str; 5] = ["please", "ok", "okay", "now", "and"];
/// Longer phrases are dictation, not a screen command.
const MAX_WORDS: usize = 12;

/// A reply names a message and carries its text.
const MAX_REPLY_WORDS: usize = 60;

/// Whether a phrase is short enough to be more than dictation when nothing else says so.
pub fn short_enough(text: &str) -> bool {
    text.split_whitespace().count() <= MAX_WORDS
}

/// Whether a phrase looks like a screen command and is worth asking D1 about.
pub fn worth_asking(text: &str) -> bool {
    // "show numbers", "click 12": the engine decides, by whether labels are shown.
    if label_command(text).is_some() {
        return true;
    }
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric() && c != '\'').filter(|w| !w.is_empty()).collect();
    let start = words.iter().take_while(|w| FILLERS.contains(w)).count();
    let rest = words[start..].join(" ");
    // So does a reply; what it answers is named too.
    if reply_request(&rest).is_some() && words.len() <= MAX_REPLY_WORDS {
        return true;
    }
    // A message carries its own text, so it may run longer.
    let message = MESSAGE_LEADS.iter().any(|l| rest.starts_with(&format!("{l} "))) || open_and_message(&rest).is_some() || crate::voice::mail::mail_parts(&rest).is_some();
    // An email whose start was misheard still has its subject part (the engine then needs a
    // composer open to take it as one).
    if words.len() <= 30 && crate::voice::mail::mail_parts_loose(&rest).is_some() {
        return crate::voice::command::edit::keys(&crate::voice::command::text::normalize(text)).is_none();
    }
    // A whole message request ("send a message to X saying …") may be long: the owner's 45-word
    // WhatsApp messages matched nothing (log 2026-12-16).
    let whole_message = message && (message_parts(&rest).is_some() || crate::voice::mail::mail_parts(&rest).is_some());
    words.len() <= if whole_message { 150 } else if message { 30 } else { MAX_WORDS }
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
    /// The text in a text box (Edit, ComboBox, Document), when it has one to read.
    pub value: Option<String>,
    /// Which read it came from and its place in it, so `oasis-win` presses this very control
    /// (not whatever is at its centre). `None`: act by its centre point.
    pub held: Option<(u64, usize)>,
}

impl Element {
    pub fn centre(&self) -> (i32, i32) {
        ((self.rect.0 + self.rect.2) / 2, (self.rect.1 + self.rect.3) / 2)
    }
    fn visible(&self) -> bool {
        self.rect.2 > self.rect.0 && self.rect.3 > self.rect.1
    }
    /// A small named pane: an app's own drawn button (Bambu Studio's Yes / No / Cancel are panes,
    /// owner 2026-12-16). A whole page or panel is far bigger, and never one.
    fn button_like(&self) -> bool {
        self.role == "Pane"
            && !self.name.trim().is_empty()
            && self.name.split_whitespace().count() <= 4
            && self.rect.2 - self.rect.0 <= 400
            && self.rect.3 - self.rect.1 <= 100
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
    // Zero to ten too: in a name they are a number ("disk zero" is Task Manager's "Disk 0").
    const SMALL: [&str; 11] = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten"];
    let with_digits = crate::speech::numbers::apply(&said)
        .to_lowercase()
        .split_whitespace()
        .map(|w| SMALL.iter().position(|s| *s == w).map_or_else(|| w.to_string(), |n| n.to_string()))
        .collect::<Vec<_>>()
        .join(" ");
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
            // Indian English and speech-to-text mix v and w ("Kawair" for "Kaver", owner's log 2026-12-16).
            'w' => 'v',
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
/// A chat scoring this or more is taken from the list as it is; below it the search runs too and
/// the best is kept ("Kaver" took the visible "KAVYA ATTE" at 0.68, owner's log 2026-12-16).
pub const SURE: f64 = 0.85;

/// Words that say a folder or file is meant ("open oasis win folder"): its row, never text about it.
const FILE_KINDS: [&str; 4] = ["folder", "directory", "file", "subfolder"];

/// Whether `e` can be a row of a folder list for a name of `said` words. A long one is a sentence:
/// an answer in a chat that mentions the folder (owner 2026-12-31).
fn file_row(e: &Element, said: usize) -> bool {
    LIST_ROLES.contains(&e.role.as_str()) && words(&e.name).len() <= said + 4
}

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
    // "open oasis win folder": "folder" says what it is.
    let file_kind = kind == "open" && naming.iter().any(|w| FILE_KINDS.contains(w)) && naming.iter().any(|w| !FILE_KINDS.contains(w));
    if file_kind {
        naming.retain(|w| !FILE_KINDS.contains(w));
    }
    let mut scored: Vec<(usize, f64)> = elements
        .iter()
        .enumerate()
        .filter(|(_, e)| e.visible() && (roles.contains(&e.role.as_str()) || kind != "type" && e.button_like()) && (!e.name.trim().is_empty() || e.is_field()))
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
    // A folder list on screen has it: text elsewhere that mentions the name is not what to open.
    let in_tree = kind == "open" && scored.iter().any(|&(i, s)| s > 0.0 && elements[i].role == "TreeItem");
    if file_kind {
        scored.retain(|&(i, _)| file_row(&elements[i], naming.len()));
    } else if in_tree {
        scored.retain(|&(i, _)| elements[i].role != "Text" && (elements[i].role == "TreeItem" || words(&elements[i].name).len() <= naming.len() + 4));
    }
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

/// "click on Udemy in Chrome": the words without the app, and the app's name (as windows know it).
/// Only a known app ends a phrase this way ("open the file in the folder" names no app).
pub fn target_app(phrase: &str) -> Option<(String, &'static str)> {
    let trimmed = phrase.trim().trim_end_matches(['.', '?', '!']);
    let lower = trimmed.to_lowercase();
    for joiner in [" in ", " on "] {
        let Some(at) = lower.rfind(joiner) else { continue };
        let tail = lower[at + joiner.len()..].trim();
        let tail = ["the ", "my "].iter().find_map(|a| tail.strip_prefix(a)).unwrap_or(tail);
        if tail.is_empty() || tail.split_whitespace().count() > 3 {
            continue;
        }
        if let Some(app) = crate::voice::command::apps::canonical_app(tail) {
            return Some((trimmed[..at].trim().to_string(), app));
        }
    }
    None
}

/// An item named exactly what was said ("open performance" → Task Manager's "Performance" tab): a
/// tab, button, list entry and the like whose whole name is the words, before any "tab", "page",
/// "button" or "in …" that follows them. A longer text that only holds the words (a chat message
/// that says "Open YouTube") never counts.
pub fn exact_item(elements: &[Element], phrase: &str) -> Option<usize> {
    const KIND: [&str; 8] = ["tab", "page", "button", "section", "menu", "folder", "in", "on"];
    let words: Vec<String> = target_words(phrase).into_iter().take_while(|w| !KIND.contains(&w.as_str())).collect();
    if words.is_empty() {
        return None;
    }
    let want = words.join(" ");
    let roles = roles_for("click");
    elements.iter().position(|e| {
        e.visible() && (roles.contains(&e.role.as_str()) && e.role != "Text" || e.button_like()) && words_of(&e.name) == want
    })
}

fn words_of(text: &str) -> String {
    words(text).join(" ")
}

/// The kind told by the first words, when they leave no doubt; `None`: ask D1 ("open …" may be an
/// app or an item on screen). Owner test 2026-12-15: D1 gave "next one" only 0.44.
pub fn rule_kind(phrase: &str) -> Option<&'static str> {
    let all = words(phrase);
    let start = all.iter().take_while(|w| FILLERS.contains(&w.as_str())).count();
    let rest = all[start..].join(" ");
    let starts = |l: &str| rest == l || rest.starts_with(&format!("{l} "));
    if crate::voice::mail::mail_parts_loose(&rest).is_some() {
        Some("compose_mail")
    } else if MESSAGE_LEADS.iter().any(|l| starts(l)) || open_and_message(&rest).is_some() || copied_message(&rest).is_some() {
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

/// What an ordinal request counts: "first link", "option 3", "the last button".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Link,
    Option,
    Button,
    Tab,
    Any,
}

const NUMBER_WORDS: [&str; 10] = ["one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten"];
const ORDINAL_WORDS: [&str; 10] = ["first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth"];

/// One word as a place, counted from 0 (last = -1): "third", "3rd", "3", "three", "last".
pub(crate) fn place_of(w: &str) -> Option<i32> {
    if w == "last" {
        return Some(-1);
    }
    let n = ORDINAL_WORDS.iter().position(|o| *o == w).or_else(|| NUMBER_WORDS.iter().position(|o| *o == w)).map(|i| i + 1).or_else(|| {
        let digits = w.trim_end_matches(|c: char| c.is_alphabetic());
        let tail = &w[digits.len()..];
        (["", "st", "nd", "rd", "th"].contains(&tail)).then(|| digits.parse::<usize>().ok()).flatten()
    })?;
    (1..=99).contains(&n).then(|| n as i32 - 1)
}

/// A spoken place and kind ("click on the first link", "open the third result", "select option 3",
/// "click the last button", "click link number 2"). The whole phrase must be the verb, the place and
/// the kind, so a name that holds "first" ("go to First Source") is left to the name match. A cheap
/// word check, run before the name match.
pub fn ordinal_request(phrase: &str) -> Option<(i32, Kind)> {
    let all = words(phrase);
    let start = all.iter().take_while(|w| FILLERS.contains(&w.as_str())).count();
    let rest = all[start..].join(" ");
    let lead = VERBS.iter().filter(|l| rest == **l || rest.starts_with(&format!("{l} "))).map(|l| l.split(' ').count()).max()?;
    let (mut place, mut kind, mut one, mut marked) = (None, None, false, false);
    for w in &all[start + lead..] {
        let k = match w.as_str() {
            "on" | "the" | "a" | "an" | "to" | "of" | "this" | "that" | "please" => continue,
            "number" | "no" | "num" => {
                marked = true;
                continue;
            }
            "link" | "links" | "hyperlink" | "result" | "results" => Kind::Link,
            "option" | "options" | "choice" => Kind::Option,
            "button" => Kind::Button,
            "tab" => Kind::Tab,
            "item" | "entry" | "row" => Kind::Any,
            "one" => {
                one = true;
                continue;
            }
            other => {
                if place.replace(place_of(other)?).is_some() {
                    return None;
                }
                continue;
            }
        };
        if kind.replace(k).is_some() {
            return None;
        }
        // "the first link on the home screen", "… when the search appears": the rest only says where.
        if place.is_some() {
            break;
        }
    }
    // "one" is the place only when nothing else is ("link number one"); else it is "the first one".
    if one {
        if place.is_none() && (kind.is_some() || marked) {
            place = Some(0);
        } else {
            kind.get_or_insert(Kind::Any);
        }
    }
    Some((place?, kind.unwrap_or(Kind::Any)))
}

/// A link that reads as a page's or result's title, not a menu word or a logo.
fn title_like(name: &str) -> bool {
    let n = name.trim();
    let lower = n.to_lowercase();
    // Page furniture, not content: the hidden "Skip to main content" link for keyboards (owner
    // 2026-12-18: "first link" pressed it on a Google results page), the logo, help links.
    const FURNITURE: [&str; 7] = ["go to ", "skip to ", "skip navigation", "jump to ", "accessibility", "learn more about", "send feedback"];
    n.split_whitespace().count() >= 3 && n.chars().count() >= 20 && !FURNITURE.iter().any(|f| lower.starts_with(f))
}

/// The element for an ordinal request, in reading order (top to bottom, then left to right; rows
/// within 10 px are one row). Only named, on-screen controls; links also need a real size. In a page
/// (a Document in the window) only controls inside the page count, not the toolbar above it. `Err`:
/// the words to tell the user.
pub fn pick_ordinal(elements: &[Element], pos: i32, kind: Kind) -> Result<usize, String> {
    const OPTION: &[&str] = &["ListItem", "DataItem", "TreeItem", "RadioButton", "MenuItem", "TabItem"];
    let page = elements.iter().filter(|e| e.role == "Document" && e.visible()).max_by_key(|e| (e.rect.2 - e.rect.0) * (e.rect.3 - e.rect.1)).map(|e| e.rect);
    let choose = |roles: &[&str]| -> Vec<usize> {
        let mut found: Vec<usize> = (0..elements.len())
            .filter(|&i| {
                let e = &elements[i];
                let (w, h) = (e.rect.2 - e.rect.0, e.rect.3 - e.rect.1);
                roles.contains(&e.role.as_str())
                    && e.visible()
                    && !e.name.trim().is_empty()
                    && (kind != Kind::Link || (w >= 8 && h >= 8))
                    && (kind == Kind::Tab || page.is_none_or(|p| e.rect.1 >= p.1 && e.rect.1 < p.3))
            })
            .collect();
        found.sort_by_key(|&i| (elements[i].rect.1, elements[i].rect.0));
        // Rows: each element joins the row of the first one within 10 px above it.
        let mut rows: Vec<(i32, Vec<usize>)> = Vec::new();
        for i in found {
            let top = elements[i].rect.1;
            match rows.last_mut().filter(|(t, _)| top - *t <= 10) {
                Some((_, row)) => row.push(i),
                None => rows.push((top, vec![i])),
            }
        }
        rows.into_iter().flat_map(|(_, mut row)| {
            row.sort_by_key(|&i| elements[i].rect.0);
            row
        }).collect()
    };
    let mut list = match kind {
        // A result's title before the logo and short menu links ("Go to Google Home", "Images"):
        // owner 2026-12-18, "open the first link" on a Google results page.
        Kind::Link => {
            let all = choose(&["Hyperlink"]);
            let titles: Vec<usize> = all.iter().copied().filter(|&i| title_like(&elements[i].name)).collect();
            if titles.is_empty() { all } else { titles }
        }
        Kind::Option => choose(OPTION),
        Kind::Button => choose(&["Button", "SplitButton"]),
        Kind::Tab => choose(&["TabItem"]),
        Kind::Any => choose(LIST_ROLES),
    };
    // A mail or file list has no links; a plain "one" with no list takes any control.
    if list.is_empty() && matches!(kind, Kind::Link | Kind::Any) {
        list = choose(LIST_ROLES);
        if list.is_empty() {
            list = choose(&["Hyperlink", "Button", "ListItem", "MenuItem", "TabItem", "RadioButton", "CheckBox", "SplitButton"]);
        }
    }
    let at = if pos < 0 { list.len().checked_sub(1) } else { Some(pos as usize) };
    at.and_then(|a| list.get(a).copied()).ok_or_else(|| {
        let noun = match kind {
            Kind::Link => "link",
            Kind::Option => "option",
            Kind::Button => "button",
            Kind::Tab => "tab",
            Kind::Any => "item",
        };
        match ORDINAL_WORDS.get(pos.max(0) as usize).filter(|_| pos >= 0) {
            Some(o) => format!("There is no {o} {noun} here."),
            None if pos < 0 => format!("There is no {noun} here."),
            None => format!("There is no {noun} number {} here.", pos + 1),
        }
    })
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

/// Words that join "open X" to the words to type in it.
pub const TYPE_LINKS: [&str; 3] = [" and then type", " and type", " then type"];

/// "Open Notepad and type hello, this is Dhanush": the open request and the words to type, as said
/// (owner 2026-12-18). Kept as one request, so the words wait until the app is open.
pub fn open_and_type(phrase: &str) -> Option<(String, String)> {
    // ASCII lower case keeps every byte where it was, so places in it are places in `phrase`.
    let lower = phrase.to_ascii_lowercase();
    let mut from = lower.len() - lower.trim_start().len();
    while let Some(f) = ["please ", "ok ", "okay ", "now ", "can you ", "could you "].iter().find(|f| lower[from..].starts_with(**f)) {
        from += f.len();
    }
    if !["open ", "launch ", "start "].iter().any(|v| lower[from..].starts_with(v)) {
        return None;
    }
    // The link ends a word: "type: hi", "type hi", not "typewriter".
    let ends = |i: usize, l: &str| !lower[i + l.len()..].starts_with(|c: char| c.is_alphanumeric());
    let (at, link) = TYPE_LINKS.iter().filter_map(|l| lower.find(l).filter(|&i| ends(i, l)).map(|i| (i, *l))).min_by_key(|(i, _)| *i)?;
    let open = phrase[from..at].trim().trim_end_matches(',').trim();
    let text = phrase[at + link.len()..].trim_start_matches(|c: char| c == ':' || c == ',' || c.is_whitespace()).trim();
    let text = unquote(text.strip_suffix('.').unwrap_or(text).trim());
    // "open WhatsApp and type a message to Kaver …" is a message request.
    let message = ["a message", "message", "an email", "a mail", "email"].iter().any(|m| text.to_lowercase().starts_with(m));
    (!text.is_empty() && open.split_whitespace().count() >= 2 && !message).then(|| (open.to_string(), text.to_string()))
}

/// A spoken request to type ("type see you at five", "try to type this hello", "please type: ok"):
/// the words to type, as spoken. Only at the start of the phrase, after fillers; "type of steel" is
/// no request. In live mode these words are always typed where the cursor is (owner 2026-12-16).
pub fn typing_request(phrase: &str) -> Option<String> {
    const LEADS: [&str; 12] = [
        "try to type this", "try to type", "can you type this", "can you type", "please type this", "please type",
        "type this out", "type out", "type this", "type that", "write this down", "type",
    ];
    let lower = phrase.to_lowercase();
    // The fillers and punctuation before the lead, kept in step with the original text.
    let start = lower.find(|c: char| c.is_alphanumeric())?;
    let mut at = start;
    loop {
        let rest = &lower[at..];
        let Some(word_end) = rest.find(|c: char| !c.is_alphanumeric()).map(|i| at + i).or(Some(lower.len())) else { break };
        let word = &lower[at..word_end];
        if !FILLERS.contains(&word) && !matches!(word, "uh" | "um" | "so" | "yeah") {
            break;
        }
        let Some(next) = lower[word_end..].find(|c: char| c.is_alphanumeric()) else { return None };
        at = word_end + next;
    }
    let rest = &lower[at..];
    let lead = LEADS.iter().find(|l| rest.starts_with(*l) && rest[l.len()..].starts_with(|c: char| !c.is_alphanumeric()))?;
    let text = phrase[at + lead.len()..].trim_start_matches(|c: char| c == ':' || c == ',' || c.is_whitespace()).trim();
    let text = text.strip_suffix('.').unwrap_or(text).trim();
    (!text.is_empty() && !text.to_lowercase().starts_with("of ")).then(|| text.to_string())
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

/// "Open Danush and send a message hi", "open high school teacher chat and say hi to him" → who and
/// what (owner test 2026-12-16: these went to dictation as an "open" with no match).
fn open_and_message(phrase: &str) -> Option<(String, String)> {
    let lower = phrase.to_lowercase();
    let body = ["open ", "go to ", "switch to "].iter().find_map(|l| lower.find(l).filter(|&i| lower[..i].trim_matches(|c: char| !c.is_alphanumeric()).split_whitespace().all(|w| FILLERS.contains(&w))).map(|i| i + l.len()))?;
    const LINKS: [&str; 14] = [
        " and send a message saying ", " and send a message that ", " and send a message ", " and write a message saying ",
        " and write a message ", " and message ", " and send him ", " and send her ", " and tell him ", " and tell her ",
        " and tell them ", " and say ", " and send ", " and write ",
    ];
    let (end, start) = LINKS.iter().find_map(|l| lower[body..].find(l).map(|i| (body + i, body + i + l.len())))?;
    let mut who = phrase[body..end].trim();
    // "Open WhatsApp and send a message to X": WhatsApp is the app, not the chat; the rest names it
    // (a tester 2026-12-18: WhatsApp was searched for "WhatsApp").
    if who.trim_end_matches(['.', ',']).eq_ignore_ascii_case("whatsapp") {
        // Skip " and ": the request after it ("send a message to X …") names the chat.
        return message_parts_quoted(&phrase[end + 5..]);
    }
    for tail in ["'s chat", "’s chat", " chat"] {
        if who.to_lowercase().ends_with(tail) {
            who = who[..who.len() - tail.len()].trim();
        }
    }
    let mut text = phrase[start..].trim().trim_end_matches(['.', '!']).trim();
    for tail in [" to him", " to her", " to them"] {
        if text.to_lowercase().ends_with(tail) {
            text = text[..text.len() - tail.len()].trim();
        }
    }
    (!who.is_empty()).then(|| (who.to_string(), text.to_string()))
}

/// The title of a chat-list row: its text up to the time or date (`HIGH SCHOOL TEACHER 7:55 am
/// Reacted …` → `HIGH SCHOOL TEACHER`). The rest is the last message, which can hold any name
/// (owner test 2026-12-16: "24k" matched a bank's row through its message text). WhatsApp's
/// "View status" lead is dropped.
pub fn chat_title(row: &str) -> &str {
    let row = row.trim();
    let row = row.strip_prefix("View status ").unwrap_or(row);
    const WHEN: [&str; 9] = ["yesterday", "today", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
    let is_when = |w: &str| {
        let w = w.to_lowercase();
        let digits_with = |sep: char| w.contains(sep) && w.split(sep).all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
        WHEN.contains(&w.as_str()) || digits_with(':') || digits_with('/') || digits_with('.') && w.matches('.').count() == 2
    };
    let mut end = row.len();
    let mut at = 0;
    for word in row.split(' ') {
        if !word.is_empty() && at > 0 && is_when(word) {
            end = at;
            break;
        }
        at += word.len() + 1;
    }
    let title = row[..end.min(row.len())].trim();
    // Your own chat is listed as "NAME (You)" but its message box says "Type a message to NAME".
    title.strip_suffix("(You)").map_or(title, str::trim)
}

/// The names to try for a spoken name, longest first, each with the words left over: speech heard
/// "Maheshi Haiku" for "Mahesh saying hi" (owner test 2026-12-16), so "maheshi" must be tried alone.
pub fn name_prefixes(name: &str) -> Vec<(Vec<String>, String)> {
    let words: Vec<String> = name.split_whitespace().map(str::to_lowercase).collect();
    let spoken: Vec<&str> = name.split_whitespace().collect();
    (1..=words.len()).rev().map(|n| (words[..n].to_vec(), spoken[n..].join(" "))).collect()
}

/// What to type into WhatsApp's search, in order. Its search finds only exact parts of a name, so
/// after the whole name come the first three letters of each word (a misheard "Maheshi" still
/// finds "MAHESH" by "mah"), the same with v and w swapped ("kaw" → "kav": "Kawair" is "Kaver"),
/// and last the first word's first two letters.
pub fn search_queries(name: &str) -> Vec<String> {
    let mut out = vec![name.trim().to_string()];
    let mut add = |q: String| {
        if !q.is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(&q)) {
            out.push(q);
        }
    };
    // A filler word is not a name: "the" finds "The Red Box", "and" any chat with it.
    const FILLER: [&str; 12] = ["the", "and", "for", "with", "from", "our", "his", "her", "their", "your", "that", "this"];
    let words: Vec<String> = name
        .split_whitespace()
        .map(|w| w.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase())
        .filter(|w| !FILLER.contains(&w.as_str()))
        .collect();
    for w in &words {
        if w.chars().count() >= 3 {
            add(w.chars().take(3).collect());
        }
    }
    for w in &words {
        if w.chars().count() >= 3 {
            let short: String = w.chars().take(3).collect();
            add(short.chars().map(|c| match c { 'v' => 'w', 'w' => 'v', c => c }).collect());
        }
    }
    if let Some(first) = words.first().filter(|w| w.chars().count() >= 3) {
        add(first.chars().take(2).collect());
    }
    out
}

/// Whether two chat names are the same, ignoring case, spaces, emoji and punctuation.
pub fn same_chat(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let (a, b) = (norm(a), norm(b));
    !a.is_empty() && a == b
}

/// The text in a box, for comparing what was typed with what is there: spaces collapsed.
pub fn box_text(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// WhatsApp's search box: the top-most, then left-most text box that is not a message box. Found
/// by place, not by name: its name is only the hint "Search or start a new chat", which goes away
/// once it holds text (owner test 2026-12-16: "no search box" after a search left "mah" in it).
pub fn search_box(elements: &[Element]) -> Option<usize> {
    elements
        .iter()
        .enumerate()
        .filter(|(_, e)| e.role == "Edit" && e.visible() && !e.name.to_lowercase().starts_with("type a message"))
        .min_by_key(|(_, e)| (e.rect.1, e.rect.0))
        .map(|(i, _)| i)
}

/// WhatsApp's message box of the open chat when that chat is `chat`: it is named "Type a message to
/// <chat>", the check that the right chat is open.
pub fn message_box(elements: &[Element], chat: &str) -> Option<usize> {
    const LEAD: &str = "type a message to ";
    elements.iter().position(|e| {
        let name = e.name.trim();
        roles_for("type").contains(&e.role.as_str())
            && name.to_lowercase().starts_with(LEAD)
            // A group's box says "Type a message to group NAME" (owner 2026-12-18: the group chat
            // opened, but was taken as not open, and nothing was typed).
            && name.get(LEAD.len()..).is_some_and(|open| same_chat(open, chat) || open.get(..6).is_some_and(|g| g.eq_ignore_ascii_case("group ")) && same_chat(&open[6..], chat))
    })
}

/// The name [`message_parts`] gives for "this chat": the chat open in WhatsApp, see [`open_chat`].
pub const OPEN_CHAT: &str = "this chat";

/// The chat open in WhatsApp, read from its message box ("Type a message to NAME", "… to group NAME").
pub fn open_chat(elements: &[Element]) -> Option<String> {
    const LEAD: &str = "type a message to ";
    elements.iter().filter(|e| roles_for("type").contains(&e.role.as_str())).find_map(|e| {
        let name = e.name.trim();
        let open = name.get(..LEAD.len()).filter(|p| p.eq_ignore_ascii_case(LEAD)).map(|_| name[LEAD.len()..].trim())?;
        let open = open.get(..6).filter(|g| g.eq_ignore_ascii_case("group ")).map_or(open, |_| open[6..].trim());
        (!open.is_empty()).then(|| open.to_string())
    })
}

/// The text a message box holds, empty when it only shows its hint.
pub fn draft(e: &Element) -> Option<String> {
    let v = box_text(e.value.as_deref()?);
    Some(if v.to_lowercase().starts_with("type a message") { String::new() } else { v })
}

/// The chat row for a spoken name: names tried longest first (see [`name_prefixes`]); for each,
/// the row whose title scores best, the higher row on a tie. Rows under "Groups in common" count
/// only when a group is wanted. Returns the row, its score and the words left over.
pub fn pick_chat(elements: &[Element], name: &str, wants_group: bool) -> Option<(usize, f64, String)> {
    let groups_from = elements.iter().filter(|e| e.role == "Text" && e.name.trim().eq_ignore_ascii_case("groups in common")).map(|e| e.rect.1).min();
    let rows: Vec<usize> = elements
        .iter()
        .enumerate()
        .filter(|(_, e)| matches!(e.role.as_str(), "DataItem" | "ListItem") && !e.name.is_empty() && e.visible())
        .filter(|(_, e)| wants_group || groups_from.is_none_or(|y| e.rect.1 < y))
        .map(|(i, _)| i)
        .collect();
    for (words, rest) in name_prefixes(name) {
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let best = rows
            .iter()
            .map(|&i| (i, name_score(&words, chat_title(&elements[i].name))))
            .filter(|&(_, s)| s >= MATCH)
            .max_by(|a, b| a.1.total_cmp(&b.1).then(elements[b.0].rect.1.cmp(&elements[a.0].rect.1)));
        if let Some((i, s)) = best {
            return Some((i, s, rest));
        }
    }
    None
}

/// Who a message is for and what it says: "write a message to my friend Kaver saying I'll be
/// late" → ("Kaver", "I'll be late"). The text may be empty ("message Kaver").
pub fn message_parts(phrase: &str) -> Option<(String, String)> {
    if let Some(name) = copied_message(phrase) {
        return Some((name, COPIED.to_string()));
    }
    message_parts_quoted(phrase).map(|(who, text)| (who, unquote(&text).trim_end_matches('.').trim().to_string()))
}

/// The message text that stands for "what is on the clipboard"; [`refers_to_clipboard`] is true for it.
pub const COPIED: &str = "what I copied";

/// Words of a spoken reference to the clipboard ("the message that I have copied").
const COPY_WORDS: [&str; 24] = [
    "the", "my", "this", "that", "message", "text", "what", "whatever", "thing", "i", "have", "has", "had", "ive", "just", "is", "was", "a", "it", "copied", "copy", "clipboard", "which", "one",
];

fn spoken_words(text: &str) -> Vec<String> {
    text.split_whitespace().map(|w| w.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase()).filter(|w| !w.is_empty()).collect()
}

/// Whether the whole text only points at the clipboard ("what I copied", "the copied message"): then
/// that is the message to send. A message that merely says "copied" ("I copied your homework") is not.
pub fn refers_to_clipboard(text: &str) -> bool {
    let w = spoken_words(text);
    w.iter().any(|x| x == "copied" || x == "clipboard") && w.iter().all(|x| COPY_WORDS.contains(&x.as_str()))
}

/// "Send the message that I have copied to Dhanush": who it goes to, when the words name the clipboard
/// as the message. The reference is cut out wherever it stands ("send to Dhanush what I copied").
pub fn copied_message(phrase: &str) -> Option<String> {
    // The words as spoken (kept for the name's capitals) beside their lower-case forms.
    let said: Vec<&str> = phrase.split_whitespace().map(|x| x.trim_matches(|c: char| !c.is_alphanumeric())).filter(|x| !x.is_empty()).collect();
    let w: Vec<String> = said.iter().map(|x| x.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase()).collect();
    let start = w.iter().take_while(|x| FILLERS.contains(&x.as_str())).count();
    let (w, said) = (&w[start..], &said[start..]);
    if !["send", "paste", "message", "text", "forward", "share", "write"].contains(&w.first()?.as_str()) || w.iter().any(|x| x == "saying" || x == "says") {
        return None;
    }
    let at = w.iter().position(|x| x == "copied" || x == "clipboard")?;
    let mut from = at;
    while from > 0 && COPY_WORDS.contains(&w[from - 1].as_str()) {
        from -= 1;
    }
    let mut to = at + 1;
    while to < w.len() && COPY_WORDS.contains(&w[to].as_str()) {
        to += 1;
    }
    // "to" must be outside the cut: it is what names the person. "the" before the name stays with it.
    let rest: Vec<(&str, &str)> = (0..w.len()).filter(|i| *i < from || *i >= to).map(|i| (w[i].as_str(), said[i])).collect();
    let name_at = rest.iter().position(|(l, _)| *l == "to")? + 1;
    let mut name = &rest[name_at..];
    while name.first().is_some_and(|(l, _)| ["my", "friend", "the", "a", "an", "our", "his", "her", "their", "your"].contains(l)) {
        name = &name[1..];
    }
    (!name.is_empty()).then(|| name.iter().map(|(_, o)| *o).collect::<Vec<_>>().join(" "))
}

/// Wispr Flow writes a spoken message in quotes (`saying "Hi, how are you?"`, owner test 2026-12-17);
/// the quotes are not part of what to send. One pair around the whole text goes, nothing else.
pub fn unquote(text: &str) -> &str {
    let t = text.trim().trim_start_matches(':').trim();
    [('"', '"'), ('\u{201c}', '\u{201d}')]
        .iter()
        .find_map(|&(open, close)| t.strip_prefix(open).and_then(|s| s.strip_suffix(close)).map(str::trim))
        .filter(|inner| !inner.contains(['"', '\u{201c}', '\u{201d}']))
        .unwrap_or(t)
}

fn message_parts_quoted(phrase: &str) -> Option<(String, String)> {
    // Speech-to-text puts commas around the link words: "to Danos saying, Hey, I …" (owner test
    // 2026-12-16), Wispr Flow a colon ("saying: \"hi\""). Only the comma or colon right after a link word goes.
    let mut phrase = phrase.to_string();
    for link in ["saying", "that says", "say", "message"] {
        for from in [format!(" {link}, "), format!(", {link} "), format!(" {link}: ")] {
            while let Some(i) = phrase.to_lowercase().find(&from) {
                phrase.replace_range(i..i + from.len(), &format!(" {link} "));
            }
        }
    }
    let phrase = phrase.as_str();
    if let Some(parts) = open_and_message(phrase) {
        return Some(parts);
    }
    let lower = phrase.to_lowercase();
    let body = ["write a message to ", "send a message to ", "message to ", "text ", "message "]
        .iter()
        .find_map(|l| lower.find(l).map(|i| i + l.len()))?;
    let (who, text) = match [" saying ", " that says ", " that ", " say "].iter().find_map(|s| lower[body..].find(s).map(|i| (body + i, body + i + s.len()))) {
        Some((end, start)) => (&phrase[body..end], phrase[start..].trim().trim_end_matches('.').trim()),
        None => (&phrase[body..], ""),
    };
    let mut who = who.trim().trim_end_matches(['.', ',']).trim();
    // Speech puts a small word before a name ("the high school teacher", "a friend Kaver"): it is not
    // part of it (owner 2026-12-17: "the" searched WhatsApp for "the" and opened "The Red Box").
    // One word at a time until none is left ("to my friend Kaver", "a friend Kaver"); a name never ends up empty.
    while let Some(lead) = ["to ", "my friend ", "my ", "friend ", "the ", "a ", "an ", "our ", "his ", "her ", "their ", "your "]
        .iter()
        .find(|l| who.to_lowercase().starts_with(**l) && who.len() > l.len())
    {
        who = who[lead.len()..].trim();
    }
    // "the WhatsApp group Whatif", "Kaver on WhatsApp": the app's name is not part of the chat's
    // (owner 2026-12-18: WhatsApp was searched for "WhatsApp Whatif").
    let kept: Vec<&str> = who.split_whitespace().filter(|w| !w.trim_matches(|c: char| !c.is_alphanumeric()).eq_ignore_ascii_case("whatsapp")).collect();
    let kept = match kept.as_slice() {
        [rest @ .., last] if !rest.is_empty() && matches!(last.to_lowercase().as_str(), "on" | "in" | "via") => rest.join(" "),
        all => all.join(" "),
    };
    let who = if kept.is_empty() { who.to_string() } else { kept };
    // "send a message to this chat": the chat already open, no search (owner 2026-12-18).
    const HERE: [&str; 12] = ["this", "this chat", "this person", "this group", "this one", "here", "him", "her", "them", "open chat", "current chat", "same chat"];
    let who = if HERE.contains(&who.to_lowercase().as_str()) { OPEN_CHAT.to_string() } else { who };
    (!who.is_empty() && !who.eq_ignore_ascii_case("to")).then(|| (who, text.to_string()))
}

/// A message to answer in the open chat ("reply to the message starting with 'great idea'").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyTo {
    /// Words of the message; empty: the last one.
    pub quote: String,
    /// The words are how it starts, not just somewhere in it.
    pub start: bool,
    /// What to answer; empty: only start the reply.
    pub text: String,
    /// The quote with the words of `text` still in it, for a message that itself says "with" or "saying".
    pub whole: String,
}

/// "Reply to great idea", "reply to the message that says X saying Y", "reply to the last message".
pub fn reply_request(phrase: &str) -> Option<ReplyTo> {
    let trim = |s: &str| s.trim().trim_matches(|c: char| ",.:;!?'\"\u{2018}\u{2019}\u{201c}\u{201d}".contains(c) || c.is_whitespace()).to_string();
    let mut rest = phrase.trim();
    // Cut `lead` off the front, whatever its capitals; a whole word only.
    let cut = |text: &str, leads: &[&str]| -> Option<usize> {
        leads.iter().find(|l| text.get(..l.len()).is_some_and(|t| t.eq_ignore_ascii_case(l)) && !text[l.len()..].starts_with(char::is_alphanumeric)).map(|l| l.len())
    };
    let next = |text: &str, at: usize| -> usize { at + text[at..].len() - text[at..].trim_start_matches(|c: char| c.is_whitespace() || c == ',' || c == ':').len() };
    while let Some(at) = cut(rest, &FILLERS) {
        rest = &rest[next(rest, at)..];
    }
    let at = cut(rest, &["reply to", "reply for", "respond to", "answer to", "reply on"])?;
    rest = &rest[next(rest, at)..];
    let mut start = false;
    let mut last = false;
    if let Some(at) = cut(rest, &["the last message", "last message", "the latest message", "latest message", "the last one", "the last text", "the recent message", "the most recent message"]) {
        (last, rest) = (true, &rest[next(rest, at)..]);
    } else if let Some(at) = cut(rest, &["the message", "that message", "this message", "a message", "message", "the text", "the chat message", "the particular message", "a particular message"]) {
        rest = &rest[next(rest, at)..];
        if let Some(at) = cut(rest, &["starting with", "starting from", "that starts with", "which starts with", "starts with", "beginning with", "that begins with", "which begins with"]) {
            (start, rest) = (true, &rest[next(rest, at)..]);
        } else if let Some(at) = cut(rest, &["that says", "which says", "that said", "that reads", "that is", "containing", "that contains", "saying", "with", "from", "of", "about", "called"]) {
            rest = &rest[next(rest, at)..];
        }
    }
    let lower = rest.to_ascii_lowercase();
    let link = [" saying", " and say", " and write", " and type", " with the message", " with"]
        .iter()
        .filter_map(|l| lower.match_indices(l).map(|(i, _)| (i, i + l.len())).find(|&(_, end)| !lower[end..].starts_with(char::is_alphanumeric)))
        .min();
    // After "the last message" the link word comes first.
    let bare = last.then(|| cut(rest, &["saying", "and say", "and write", "and type", "with the message", "with"])).flatten();
    let (quote, text) = match (bare, link) {
        (Some(at), _) => ("", &rest[at..]),
        (None, Some((end, from))) => (&rest[..end], &rest[from..]),
        (None, None) => (rest, ""),
    };
    let text = text.trim_start_matches([',', ':', ' ']);
    let request = ReplyTo { quote: if last { String::new() } else { trim(quote) }, start, text: unquote(text).trim_end_matches('.').trim().to_string(), whole: trim(rest) };
    (last || !request.quote.is_empty()).then_some(request)
}

/// The message in the open chat that `ask` means, and whether its own words end the request (nothing to
/// type). Only what is right of the chat list and above the message box counts: a chat's row shows its
/// last message too. Of equal ones the lowest, which is the newest.
pub fn find_message(elements: &[Element], area: (i32, i32, i32, i32), ask: &ReplyTo) -> Option<(usize, bool)> {
    let shown: Vec<usize> = elements
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            let (x, y) = e.centre();
            e.visible() && !e.is_field() && !e.button_like() && !e.role.contains("Button") && !e.name.trim().is_empty() && e.rect.0 >= area.0 && x < area.2 && y > area.1 && e.rect.3 <= area.3
        })
        .map(|(i, _)| i)
        .collect();
    if ask.quote.is_empty() {
        // The time beside a message ("10:42 am") is none.
        return shown.into_iter().filter(|&i| elements[i].role == "Text" && words(&elements[i].name).iter().any(|w| w.len() > 1 && w != "am" && w != "pm" && w.chars().all(char::is_alphabetic))).max_by_key(|&i| (elements[i].rect.3, -elements[i].rect.0)).map(|i| (i, false));
    }
    let best = |quote: &str| {
        let said = words(quote);
        let said: Vec<&str> = said.iter().map(String::as_str).collect();
        let score = |name: &str| {
            let has = words(name);
            let from = if ask.start { &has[..has.len().min(said.len() + 1)] } else { &has[..] };
            name_score(&said, &from.join(" "))
        };
        // About as good and lower: the newer message. A message's own text before the row around it.
        let order = |&(i, s): &(usize, f64)| ((s * 20.0).round() as i64, elements[i].rect.3, std::cmp::Reverse(elements[i].name.len()));
        shown.iter().map(|&i| (i, score(&elements[i].name))).filter(|&(_, s)| s >= REPLY_MATCH).max_by_key(order)
    };
    let part = best(&ask.quote);
    if ask.whole != ask.quote {
        if let Some((i, s)) = best(&ask.whole) {
            if s >= SURE && part.is_none_or(|(_, p)| s >= p) {
                return Some((i, true));
            }
        }
    }
    part.map(|(i, _)| (i, false))
}

/// A message must match its spoken words this well: a reply to the wrong one is worse than none.
const REPLY_MATCH: f64 = 0.72;

/// A spoken request about numbered labels (owner 2026-12-18): show or hide them, or act on one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LabelCmd {
    Show,
    Hide,
    /// "click 12", "12", "type hello in 7": the label, and the words to type in it.
    Pick { n: usize, text: Option<String> },
}

/// A number from words: "12", "twelve", "twenty one" (1 to 999).
fn number_of(w: &[&str]) -> Option<usize> {
    const UNITS: [&str; 19] = [
        "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen",
        "seventeen", "eighteen", "nineteen",
    ];
    const TENS: [&str; 8] = ["twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
    let one = |x: &str| UNITS.iter().position(|u| *u == x).map(|i| i + 1);
    let n = match w {
        [x] if x.chars().all(|c| c.is_ascii_digit()) && x.len() <= 3 => x.parse().ok()?,
        [x] => one(x).or_else(|| TENS.iter().position(|t| t == x).map(|i| (i + 2) * 10))?,
        [t, u] => (TENS.iter().position(|x| x == t)? + 2) * 10 + one(u).filter(|&u| u < 10)?,
        _ => return None,
    };
    (n > 0).then_some(n)
}

/// "show numbers", "hide numbers", "click 12", "12", "type hello in 7". Pure words: whether labels
/// are shown decides what a bare number means (the engine).
pub fn label_command(phrase: &str) -> Option<LabelCmd> {
    let all = words(phrase);
    let start = all.iter().take_while(|w| FILLERS.contains(&w.as_str())).count();
    let rest: Vec<&str> = all[start..].iter().map(String::as_str).filter(|w| !matches!(*w, "the" | "me" | "all")).collect();
    let joined = rest.join(" ");
    const SHOW: [&str; 14] = [
        "show numbers", "show number", "show labels", "show label", "show number labels", "numbers on", "turn on numbers", "number buttons",
        "number screen", "number links", "number controls", "number items", "number everything", "label buttons",
    ];
    const HIDE: [&str; 11] = [
        "hide numbers", "hide number", "hide labels", "hide label", "hide number labels", "remove numbers", "clear numbers", "numbers off",
        "labels off", "turn off numbers", "stop numbers",
    ];
    if SHOW.contains(&joined.as_str()) {
        return Some(LabelCmd::Show);
    }
    if HIDE.contains(&joined.as_str()) {
        return Some(LabelCmd::Hide);
    }
    // "type hello in 7": the words as spoken, and the label at the end.
    if rest.first() == Some(&"type") {
        let lower = phrase.to_lowercase();
        let at = lower.find("type ")? + 5;
        let (cut, skip) = [" into ", " in ", " on "].iter().filter_map(|l| lower.rfind(l).map(|i| (i, l.len()))).max()?;
        if cut < at {
            return None;
        }
        let tail = words(&lower[cut + skip..]);
        let tail: Vec<&str> = tail.iter().map(String::as_str).skip_while(|w| matches!(*w, "number" | "label" | "box" | "field")).collect();
        let text = phrase[at..cut].trim().trim_start_matches([':', ',']).trim();
        return (!text.is_empty()).then(|| Some(LabelCmd::Pick { n: number_of(&tail)?, text: Some(text.to_string()) }))?;
    }
    let verbs = rest.iter().take_while(|w| matches!(**w, "click" | "press" | "open" | "select" | "tap" | "hit" | "choose" | "pick" | "go" | "to" | "on" | "number" | "no" | "label")).count();
    (verbs <= 3).then(|| number_of(&rest[verbs..]).map(|n| LabelCmd::Pick { n, text: None }))?
}

/// The controls that get a numbered label, in reading order (top to bottom, rows within 10 px, then
/// left to right); at most [`LABEL_MAX`]. Named (text boxes need no name), on-screen, not a whole
/// pane or page.
pub fn label_targets(elements: &[Element]) -> Vec<usize> {
    const ROLES: &[&str] = &[
        "Button", "Hyperlink", "ListItem", "TabItem", "MenuItem", "CheckBox", "RadioButton", "Edit", "ComboBox", "SplitButton", "TreeItem", "DataItem",
    ];
    // The window's own frame, when it was read: controls outside it are scrolled away.
    let frame = elements.iter().filter(|e| e.role == "Window" && e.visible()).max_by_key(|e| (e.rect.2 - e.rect.0) * (e.rect.3 - e.rect.1)).map(|e| e.rect);
    let mut found: Vec<usize> = (0..elements.len())
        .filter(|&i| {
            let e = &elements[i];
            let (w, h) = (e.rect.2 - e.rect.0, e.rect.3 - e.rect.1);
            let (cx, cy) = e.centre();
            (ROLES.contains(&e.role.as_str()) || e.button_like())
                && e.visible()
                && (!e.name.trim().is_empty() || matches!(e.role.as_str(), "Edit" | "ComboBox"))
                && w * h <= 400_000
                && frame.is_none_or(|f| cx >= f.0 && cx < f.2 && cy >= f.1 && cy < f.3)
        })
        .collect();
    found.sort_by_key(|&i| (elements[i].rect.1, elements[i].rect.0));
    let mut rows: Vec<(i32, Vec<usize>)> = Vec::new();
    for i in found {
        let top = elements[i].rect.1;
        match rows.last_mut().filter(|(t, _)| top - *t <= 10) {
            Some((_, row)) => row.push(i),
            None => rows.push((top, vec![i])),
        }
    }
    rows.into_iter()
        .flat_map(|(_, mut row)| {
            row.sort_by_key(|&i| elements[i].rect.0);
            row
        })
        .take(LABEL_MAX)
        .collect()
}

/// The most labels drawn at once.
pub const LABEL_MAX: usize = 150;

/// A click on this asks first (design §7).
pub fn is_risky(name: &str) -> bool {
    let n = name.to_lowercase();
    ["delete", "remove", "send", "pay", "buy", "sign out", "log out", "close", "discard", "uninstall"].iter().any(|r| n.contains(r))
}

/// Whether the focused text box is one to search with, by its name: VS Code's "Find" and "Search: Type
/// Search Term …", WhatsApp's "Search or start a new chat", a browser's address bar.
pub fn is_search_box(name: &str) -> bool {
    let name = name.trim().to_lowercase();
    ["find", "search", "address and search"].iter().any(|start| {
        name.strip_prefix(start).is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
    })
}

/// Dictated words as a search wants them: "Job." finds nothing where "job" does.
pub fn as_search(text: &str) -> String {
    let text = text.trim().trim_end_matches(['.', ',', '!', '?', '…']).trim_end();
    let mut words = text.splitn(2, ' ');
    let first = words.next().unwrap_or("");
    // Only a capital the speech model put there ("Job"), not "README" or "FieldReader".
    let first = if first.chars().skip(1).all(|c| !c.is_uppercase()) { first.to_lowercase() } else { first.to_string() };
    words.next().map_or(first.clone(), |rest| format!("{first} {rest}"))
}

#[cfg(test)]
mod search_box_tests {
    use super::{as_search, is_search_box};

    #[test]
    fn a_search_box_gets_the_bare_words() {
        for name in ["Find", "Search: Type Search Term and press Enter to search", "Search files by name (append : to go to line)", "Search or start a new chat", "Address and search bar"] {
            assert!(is_search_box(name), "{name}");
        }
        for name in ["", "Findings", "Researcher", "Type a message", "The editor is not accessible at this time.", "Terminal 1, powershell"] {
            assert!(!is_search_box(name), "{name}");
        }
        for (said, text) in [("Job.", "job"), ("job", "job"), ("Set text.", "set text"), ("README.", "README"), ("main.rs.", "main.rs"), ("I ate it?", "i ate it"), ("...", "")] {
            assert_eq!(as_search(said), text, "{said}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lel(role: &str, name: &str, rect: (i32, i32, i32, i32)) -> Element {
        Element { name: name.into(), role: role.into(), rect, ..Default::default() }
    }

    #[test]
    fn label_phrases() {
        for p in ["Show numbers.", "show the numbers", "please show labels", "number the buttons", "Show me numbers"] {
            assert_eq!(label_command(p), Some(LabelCmd::Show), "{p}");
        }
        for p in ["hide numbers", "Hide the labels.", "numbers off"] {
            assert_eq!(label_command(p), Some(LabelCmd::Hide), "{p}");
        }
        let pick = |n| Some(LabelCmd::Pick { n, text: None });
        assert_eq!(label_command("click 12"), pick(12));
        assert_eq!(label_command("12"), pick(12));
        assert_eq!(label_command("12."), pick(12));
        assert_eq!(label_command("click twelve"), pick(12));
        assert_eq!(label_command("press twenty-one"), pick(21));
        assert_eq!(label_command("open number 3"), pick(3));
        assert_eq!(label_command("Click on 7."), pick(7));
        assert_eq!(
            label_command("type hello there in 7"),
            Some(LabelCmd::Pick { n: 7, text: Some("hello there".into()) })
        );
        assert_eq!(label_command("Type Hello into number three."), Some(LabelCmd::Pick { n: 3, text: Some("Hello".into()) }));
    }

    #[test]
    fn label_phrases_that_are_not() {
        for p in ["click link number 2", "click on the first link", "click save", "type hello", "type see you in five minutes", "open chrome", "0", "1000", "show me the file"] {
            assert_eq!(label_command(p), None, "{p}");
        }
    }

    #[test]
    fn label_targets_in_reading_order() {
        let list = vec![
            lel("Window", "App", (0, 0, 1000, 800)),
            lel("Button", "Right", (500, 12, 560, 40)),
            lel("Button", "Left", (10, 10, 60, 40)),
            lel("Button", "Second row", (10, 100, 60, 130)),
            lel("Button", "", (10, 200, 60, 230)),
            lel("Edit", "", (100, 300, 300, 330)),
            lel("Button", "Off screen", (10, 2000, 60, 2030)),
            lel("Pane", "Whole page", (0, 50, 1000, 800)),
            lel("Button", "Empty rect", (5, 5, 5, 5)),
            lel("Text", "Label", (10, 400, 60, 430)),
        ];
        let names: Vec<&str> = label_targets(&list).iter().map(|&i| list[i].name.as_str()).collect();
        assert_eq!(names, ["Left", "Right", "Second row", ""]);
    }

    #[test]
    fn label_targets_are_capped() {
        let list: Vec<Element> = (0..400).map(|i| lel("Button", "b", (0, i * 20, 50, i * 20 + 15))).collect();
        assert_eq!(label_targets(&list).len(), LABEL_MAX);
    }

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
    fn a_spoken_request_to_type() {
        assert_eq!(typing_request("Type see you at five.").as_deref(), Some("see you at five"));
        assert_eq!(typing_request("Uh, try to type this hello world").as_deref(), Some("hello world"));
        assert_eq!(typing_request("Please type: Kaver will come").as_deref(), Some("Kaver will come"));
        assert_eq!(typing_request("Type of steel is good"), None);
        assert_eq!(typing_request("Typewriter sounds"), None);
        assert_eq!(typing_request("Open Chrome"), None);
        assert_eq!(typing_request("type"), None);
    }

    #[test]
    fn numbers_and_misheard_names() {
        assert!(name_score(&["disk", "zero"], "Disk 0 (C: D:) SSD 3%") >= MATCH);
        assert!(name_score(&["kawair"], "Kaver Devaiah") >= SURE);
        assert!(name_score(&["kaver"], "KAVYA ATTE") < SURE, "a near name is not taken without a search");
        assert_eq!(search_queries("Kawair"), ["Kawair", "kaw", "kav", "ka"]);
        assert_eq!(search_queries("Maheshi Haiku"), ["Maheshi Haiku", "mah", "hai", "ma"]);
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

    fn at(name: &str, role: &str, l: i32, t: i32, r: i32, b: i32) -> Element {
        Element { name: name.into(), role: role.into(), rect: (l, t, r, b), ..Default::default() }
    }

    fn browser() -> Vec<Element> {
        vec![
            at("Back", "Button", 10, 10, 40, 40),
            at("Reload", "Button", 50, 10, 80, 40),
            at("Search tab", "TabItem", 100, 0, 300, 30),
            at("Address bar", "Edit", 100, 45, 700, 70),
            at("Bookmarks", "Hyperlink", 710, 45, 800, 70),
            at("Page", "Document", 0, 100, 1000, 900),
            at("", "Hyperlink", 10, 120, 100, 140),
            at("Tiny", "Hyperlink", 10, 125, 12, 127),
            at("Second result", "Hyperlink", 10, 300, 300, 330),
            at("First result", "Hyperlink", 10, 200, 300, 230),
            at("Third result", "Hyperlink", 10, 400, 300, 430),
            at("Sign in", "Button", 900, 200, 980, 230),
        ]
    }

    #[test]
    fn ordinal_phrases_as_speech_to_text_gives_them() {
        assert_eq!(ordinal_request("Click on the first link."), Some((0, Kind::Link)));
        assert_eq!(ordinal_request("Click on the first link on the home screen."), Some((0, Kind::Link)));
        assert_eq!(ordinal_request("click the first link when the Google search appears"), Some((0, Kind::Link)));
        assert_eq!(ordinal_request("click the first option"), Some((0, Kind::Option)));
        assert_eq!(ordinal_request("Click on the second result."), Some((1, Kind::Link)));
        assert_eq!(ordinal_request("Open the third link"), Some((2, Kind::Link)));
        assert_eq!(ordinal_request("click the last button"), Some((-1, Kind::Button)));
        assert_eq!(ordinal_request("click on link number 2"), Some((1, Kind::Link)));
        assert_eq!(ordinal_request("click option 3"), Some((2, Kind::Option)));
        assert_eq!(ordinal_request("select the first one"), Some((0, Kind::Any)));
        assert_eq!(ordinal_request("click the 2nd tab"), Some((1, Kind::Tab)));
        assert_eq!(ordinal_request("click link number one"), Some((0, Kind::Link)));
        assert_eq!(ordinal_request("please click on number two"), Some((1, Kind::Any)));
        assert_eq!(ordinal_request("go to First Source via Superset"), None);
        assert_eq!(ordinal_request("click on the first name"), None);
        assert_eq!(ordinal_request("click on the invoice"), None);
        assert_eq!(ordinal_request("the first link"), None);
    }

    #[test]
    fn first_link_skips_the_toolbar_and_empty_or_tiny_links() {
        let e = browser();
        assert_eq!(e[pick_ordinal(&e, 0, Kind::Link).unwrap()].name, "First result");
        // Chrome on a screen left of the main one (negative x), Google's logo link before the results.
        let at = |name: &str, role: &str, x: i32, y: i32, w: i32, h: i32| Element { name: name.into(), role: role.into(), rect: (x, y, x + w, y + h), ..Default::default() };
        let g = vec![
            at("voice agent github - Google Search", "Document", -1366, 87, 1366, 633),
            at("Skip to main content", "Hyperlink", -1355, 145, 110, 44),
            at("Go to Google Home", "Hyperlink", -1348, 124, 27, 29),
            at("GitHub", "Hyperlink", -1192, 126, 83, 20),
            at("A 100% FREE Open Source Voice Agent for Windows", "Hyperlink", -1073, 502, 485, 83),
            at("$0 Voice Agent Runs 736ms Two-Brain AI", "Hyperlink", -1073, 662, 485, 66),
        ];
        assert_eq!(g[pick_ordinal(&g, 0, Kind::Link).unwrap()].name, "A 100% FREE Open Source Voice Agent for Windows");
        assert_eq!(g[pick_ordinal(&g, 1, Kind::Link).unwrap()].name, "$0 Voice Agent Runs 736ms Two-Brain AI");
        assert_eq!(e[pick_ordinal(&e, 1, Kind::Link).unwrap()].name, "Second result");
        assert_eq!(e[pick_ordinal(&e, -1, Kind::Link).unwrap()].name, "Third result");
        assert_eq!(pick_ordinal(&e, 3, Kind::Link).unwrap_err(), "There is no fourth link here.");
        assert_eq!(e[pick_ordinal(&e, 0, Kind::Button).unwrap()].name, "Sign in");
        assert_eq!(e[pick_ordinal(&e, 0, Kind::Tab).unwrap()].name, "Search tab");
        assert_eq!(pick_ordinal(&e, 0, Kind::Option).unwrap_err(), "There is no first option here.");
    }

    #[test]
    fn rows_read_left_to_right_and_a_list_answers_to_result() {
        let e = vec![at("B", "Hyperlink", 200, 104, 300, 130), at("A", "Hyperlink", 10, 100, 100, 126), at("C", "Hyperlink", 10, 200, 100, 226)];
        assert_eq!(e[pick_ordinal(&e, 0, Kind::Link).unwrap()].name, "A");
        assert_eq!(e[pick_ordinal(&e, 1, Kind::Link).unwrap()].name, "B");
        let m = inbox();
        assert_eq!(m[pick_ordinal(&m, 1, Kind::Link).unwrap()].name, "Lunch on Friday? - Sarah Chen");
    }

    /// The owner's screen 2026-12-31: Claude Code's answers beside VS Code's Explorer named the folder too.
    #[test]
    fn a_folder_is_its_row_in_the_list_not_text_about_it() {
        let e = |role: &str, name: &str, y: i32| Element { name: name.into(), role: role.into(), rect: (66, y, 267, y + 28), ..Default::default() };
        let screen = [
            e("ListItem", "\"Open oasis win\", with that folder closed but visible in the list: it should open.", 0),
            e("ListItem", "Folders: \"open folder\", \"create a folder\", \"create a folder called components\"", 40),
            e("Text", "So when I say open Oasis win folder or open Oasis voice folder, it is not able to recognize that it is a particular folder.", 80),
            e("TreeItem", "oasis-voice", 303),
            e("TreeItem", "oasis-win", 331),
        ];
        for (said, row) in [("Open Oasis win folder.", 4), ("Open OSS Win.", 4), ("Open OSS Win Folder.", 4), ("Open OASS's win folder.", 4), ("Open or SS win.", 4), ("open Oasis voice folder", 3)] {
            assert_eq!(shortlist("open", &screen, said).first(), Some(&row), "{said}");
            assert!(shortlist("open", &screen, said).iter().all(|&i| i >= 3), "{said}");
        }
        // Not in the list: nothing, rather than the text.
        assert!(shortlist("open", &screen[..3], "open Oasis win folder").is_empty());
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
    fn misheard_names_are_tried_shorter_and_searched_by_their_start() {
        let p = name_prefixes("Maheshi Haiku");
        assert_eq!(p[0], (vec!["maheshi".to_string(), "haiku".to_string()], String::new()));
        assert_eq!(p[1], (vec!["maheshi".to_string()], "Haiku".to_string()));
        assert_eq!(search_queries("Maheshi Haiku"), ["Maheshi Haiku", "mah", "hai", "ma"]);
        assert_eq!(search_queries("24k"), ["24k", "24"]);
        assert!(same_chat("24k GOLD 🪙", "24K gold"));
        assert!(!same_chat("Mahesh", "Mahesh Sir"));
        assert_eq!(box_text("  hi 
 there "), "hi there");
    }

    #[test]
    fn the_message_box_must_belong_to_the_chat() {
        let e = vec![el("Type a message to 24k GOLD 🪙", "Edit", 690)];
        assert_eq!(message_box(&e, "24k GOLD"), Some(0));
        assert_eq!(message_box(&e, "Mahesh"), None);
        let g = [Element { name: "Type a message to group WHAT IF ?".into(), role: "Edit".into(), rect: (0, 0, 10, 10), ..Default::default() }];
        assert_eq!(message_box(&g, "WHAT IF ?"), Some(0));
        assert_eq!(open_chat(&e), Some("24k GOLD 🪙".into()));
        assert_eq!(open_chat(&g), Some("WHAT IF ?".into()));
        assert_eq!(open_chat(&[el("Search", "Edit", 50)]), None);
        let mut b = e[0].clone();
        assert_eq!(draft(&b), None);
        b.value = Some(" 
".into());
        assert_eq!(draft(&b).as_deref(), Some(""));
        b.value = Some("half written".into());
        assert_eq!(draft(&b).as_deref(), Some("half written"));
    }

    #[test]
    fn the_search_box_is_found_by_place_even_with_no_name() {
        let mut search = el("", "Edit", 113);
        search.rect = (100, 113, 400, 134);
        let mut message = el("Type a message to Mom", "Edit", 690);
        message.rect = (500, 690, 1000, 710);
        let e = vec![message, search];
        assert_eq!(search_box(&e), Some(1));
    }

    #[test]
    fn a_chat_is_picked_by_title_and_groups_only_when_asked() {
        let rows = vec![
            el("Chats", "Text", 180),
            el("24k GOLD 🪙 Yesterday Okay", "DataItem", 220),
            el("MAHESH SIR TiE MYSURU 9:40 am Oh okay", "DataItem", 260),
            el("Groups in common", "Text", 300),
            el("NEW VVCE Placement Group Friday 24k GOLD is also in this group", "DataItem", 340),
        ];
        assert_eq!(pick_chat(&rows, "24k", false).map(|p| p.0), Some(1));
        assert_eq!(pick_chat(&rows, "VVCE Placement", false), None);
        assert_eq!(pick_chat(&rows, "VVCE Placement", true).map(|p| p.0), Some(4));
        let (i, _, rest) = pick_chat(&rows, "Maheshi Haiku", false).expect("mahesh");
        assert_eq!((i, rest.as_str()), (2, "Haiku"));
    }

    #[test]
    fn a_chat_row_title_ends_at_its_time_or_date() {
        assert_eq!(chat_title("HIGH SCHOOL TEACHER 7:55 am Reacted ❤️ to: Bro"), "HIGH SCHOOL TEACHER");
        assert_eq!(chat_title("24k GOLD 🪙 Yesterday Okay"), "24k GOLD 🪙");
        assert_eq!(chat_title("Jio Financial Services 05/11/2026 Dhanteras offer on 24k gold"), "Jio Financial Services");
        assert_eq!(chat_title("NEW VVCE 2026 Placement Group Friday 24k GOLD is also in this group"), "NEW VVCE 2026 Placement Group");
        assert_eq!(chat_title("View status DHANUSH SCIENCE (You) Yesterday https://x"), "DHANUSH SCIENCE");
        assert_eq!(chat_title("Mom"), "Mom");
    }

    #[test]
    fn message_parts_split_who_and_what() {
        assert_eq!(message_parts("write a message to my friend Kaver saying I will be late."), Some(("Kaver".into(), "I will be late".into())));
        assert_eq!(message_parts("Send a message to Mahesh Sir that I am on the way"), Some(("Mahesh Sir".into(), "I am on the way".into())));
        assert_eq!(message_parts("message Danush"), Some(("Danush".into(), String::new())));
        assert_eq!(message_parts("Send a message to the WhatsApp group Whatif, saying, \"Hey guys, OASIS is ready.\""), Some(("group Whatif".into(), "Hey guys, OASIS is ready".into())));
        assert_eq!(message_parts("Send a message to Kaver on WhatsApp saying hi"), Some(("Kaver".into(), "hi".into())));
        assert_eq!(message_parts("Send a WhatsApp message to Kaver saying hi"), Some(("Kaver".into(), "hi".into())));
        assert_eq!(message_parts("write a message to"), None);
        // WhatsApp is the app to open, not the chat (tester 2026-12-18).
        assert_eq!(message_parts("Open WhatsApp and send a message to Dhanush Science saying hi"), Some(("Dhanush Science".into(), "hi".into())));
        assert_eq!(message_parts("Open WhatsApp and message Dhanush Science saying hi"), Some(("Dhanush Science".into(), "hi".into())));
        assert_eq!(rule_kind("Open WhatsApp and send a message to Dhanush Science saying hi"), Some("send_message"));
        assert_eq!(message_parts("Open Kaver's chat and send hi"), Some(("Kaver".into(), "hi".into())));
        // The chat already open.
        assert_eq!(message_parts("Send message to this saying hello"), Some((OPEN_CHAT.into(), "hello".into())));
        assert_eq!(message_parts("send a message to this chat saying I am on the way"), Some((OPEN_CHAT.into(), "I am on the way".into())));
        assert_eq!(message_parts("send a message here saying hi"), Some((OPEN_CHAT.into(), "hi".into())));
        assert_eq!(rule_kind("Send message to this saying hello"), Some("send_message"));
        assert_ne!(rule_kind("send the message"), Some("send_message"));
        assert_eq!(message_parts("Send a message to Danos saying, Hey, I guess Project OSIS is working well."), Some(("Danos".into(), "Hey, I guess Project OSIS is working well".into())));
        assert_eq!(message_parts("Send a message to Danos, saying hi"), Some(("Danos".into(), "hi".into())));
        assert_eq!(message_parts("Open Danush and send a message Hi."), Some(("Danush".into(), "Hi".into())));
        assert_eq!(message_parts("Open high school teacher chat and say hi to him."), Some(("high school teacher".into(), "hi".into())));
        assert_eq!(message_parts("open Mahesh's chat and tell him I am late"), Some(("Mahesh".into(), "I am late".into())));
        assert_eq!(rule_kind("Open Danush and send a message Hi."), Some("send_message"));
        // A small word before the name is not part of it.
        assert_eq!(message_parts("Send a message to the high school teacher"), Some(("high school teacher".into(), String::new())));
        assert_eq!(message_parts("send a message to a friend Kaver saying hi"), Some(("Kaver".into(), "hi".into())));
        // The clipboard as the message.
        let copied = |p: &str| message_parts(p).filter(|(_, t)| refers_to_clipboard(t)).map(|(n, _)| n);
        assert_eq!(copied("Send the message that I have copied to Dhanush"), Some("Dhanush".into()));
        assert_eq!(copied("send what I copied to the high school teacher."), Some("high school teacher".into()));
        assert_eq!(copied("send to my friend Kaver the copied message"), Some("Kaver".into()));
        assert_eq!(copied("Paste my clipboard to Mom"), Some("Mom".into()));
        assert_eq!(copied("message Dhanush what I copied"), None, "no 'to': the old rule reads it");
        assert_eq!(rule_kind("send the message that I have copied to Dhanush"), Some("send_message"));
        assert!(!refers_to_clipboard("I copied your homework") && !refers_to_clipboard("see you at five"));
        assert_eq!(copied("send a message to Kaver saying I copied your homework"), None);
        assert_eq!(search_queries("the high school teacher")[0], "the high school teacher");
        assert!(!search_queries("the high school teacher").iter().any(|q| q == "the"));
        // Wispr Flow's quotes around the message.
        assert_eq!(message_parts("Send a message to Kaver saying \"Hi, how are you?\""), Some(("Kaver".into(), "Hi, how are you?".into())));
        assert_eq!(message_parts("Open Danush and send a message \u{201c}See you soon.\u{201d}"), Some(("Danush".into(), "See you soon".into())));
        assert_eq!(message_parts("message Kaver saying: \"hi\"."), Some(("Kaver".into(), "hi".into())));
        // Quotes inside the message stay.
        assert_eq!(message_parts("message Kaver saying he said \"yes\""), Some(("Kaver".into(), "he said \"yes\"".into())));
        assert_eq!(message_parts("message Kaver saying \"a\" and \"b\""), Some(("Kaver".into(), "\"a\" and \"b\"".into())));
        assert_eq!(rule_kind("Write an email to Mahesh about the meeting saying I will be late"), Some("compose_mail"));
        assert_eq!(rule_kind("send an email to Kaver saying hi"), Some("compose_mail"));
        assert_eq!(rule_kind("Send an email saying I will be late to Mahesh with subject the meeting"), Some("compose_mail"));
        assert!(worth_asking("email Mahesh, subject the meeting, message I will be late"));
        // A misheard start (owner's Gmail 2026-12-16): still asked about, as an email.
        let misheard = "We will do Danush, keep the subject as hello world and write that we are doing good.";
        assert!(worth_asking(misheard));
        assert_eq!(rule_kind(misheard), Some("compose_mail"));
        assert!(!worth_asking("I think we should meet tomorrow and talk about it"));
        assert!(worth_asking("Write an email to Mahesh about the project review on Friday saying I will send the slides tonight"));
        assert_eq!(rule_kind("open the downloads and settings"), Some("open"));
        assert!(worth_asking("Open high school teacher chat and say hi to him."));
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

    #[test]
    fn a_drawn_button_pane_can_be_clicked_and_a_big_pane_cannot() {
        // Bambu Studio's Save dialog as read on the owner's PC.
        let pane = |name: &str, rect| Element { name: name.into(), role: "Pane".into(), rect, ..Default::default() };
        let e = vec![
            pane("Yes", (1058, 557, 1116, 581)),
            pane("No", (1136, 557, 1194, 581)),
            pane("Cancel", (1214, 557, 1290, 581)),
            pane("panel", (719, 483, 1302, 499)),
            Element { name: "Close".into(), role: "Button".into(), rect: (1287, 433, 1321, 463), ..Default::default() },
            pane("Inbox", (0, 0, 1366, 720)),
        ];
        assert_eq!(scored_shortlist("click", &e, "click on no").first().map(|p| p.0), Some(1));
        assert_eq!(scored_shortlist("click", &e, "click cancel").first().map(|p| p.0), Some(2));
        assert_eq!(scored_shortlist("click", &e, "click on close").first().map(|p| p.0), Some(4));
        assert!(scored_shortlist("click", &e, "click inbox").is_empty(), "a whole page is not a button");
    }


    #[test]
    fn an_item_named_exactly_what_was_said_comes_first() {
        let e = vec![
            Element { name: "Processes".into(), role: "ListItem".into(), rect: (0, 50, 200, 90), ..Default::default() },
            Element { name: "Performance".into(), role: "ListItem".into(), rect: (0, 90, 200, 130), ..Default::default() },
            Element { name: "When I said to open YouTube it opened Chrome".into(), role: "DataItem".into(), rect: (300, 50, 900, 90), ..Default::default() },
        ];
        assert_eq!(exact_item(&e, "Open performance."), Some(1));
        assert_eq!(exact_item(&e, "Open Performance Tab in Task Manager."), Some(1));
        assert_eq!(exact_item(&e, "Open YouTube"), None, "a message that only holds the words");
    }


    #[test]
    fn a_phrase_may_name_the_app_it_means() {
        assert_eq!(target_app("Click on Udemy in Chrome."), Some(("Click on Udemy".into(), "chrome")));
        assert_eq!(target_app("open youtube on the brave browser"), Some(("open youtube".into(), "brave")));
        assert_eq!(target_app("open the report in the folder"), None);
        assert_eq!(target_app("click on Udemy"), None);
    }

    /// Owner 2026-12-31: "reply to the message starting with 'great idea'" did nothing.
    #[test]
    fn a_reply_names_the_message_and_what_to_answer() {
        let ask = |p: &str| reply_request(p).map(|r| (r.quote, r.start, r.text));
        let is = |quote: &str, start: bool, text: &str| Some((quote.to_string(), start, text.to_string()));
        assert_eq!(ask("Reply to great idea."), is("great idea", false, ""));
        assert_eq!(ask("Reply to the message starting with 'great idea'."), is("great idea", true, ""));
        assert_eq!(ask("Reply to the message starting with Great idea, saying Thanks, I'll call you."), is("Great idea", true, "Thanks, I'll call you"));
        assert_eq!(ask("please reply to the message that says see you at five and say OK"), is("see you at five", false, "OK"));
        assert_eq!(ask("Reply to great idea with thank you"), is("great idea", false, "thank you"));
        assert_eq!(ask("Reply to the last message saying on my way"), is("", false, "on my way"));
        assert_eq!(ask("Reply to the last message"), is("", false, ""));
        for said in ["Reply", "Reply to", "Replying to this is hard", "I will reply to you"] {
            assert_eq!(ask(said), None, "{said}");
        }
        assert!(worth_asking("Reply to the message starting with great idea saying I will call you tomorrow morning about it"));
    }

    #[test]
    fn the_message_replied_to_is_in_the_chat_and_not_in_the_chat_list() {
        let at = |name: &str, role: &str, rect: (i32, i32, i32, i32)| Element { name: name.into(), role: role.into(), rect, ..Default::default() };
        let screen = [
            at("Sam Yesterday Great idea", "DataItem", (81, 303, 542, 399)),
            at("Great idea", "Text", (150, 350, 300, 370)),
            at("Great idea, tell me more", "Text", (645, 400, 900, 420)),
            at("That was a great idea", "Text", (645, 500, 900, 520)),
            at("10:42 am", "Text", (905, 700, 950, 712)),
            at("See you there", "Text", (645, 690, 760, 712)),
            at("Type a message to Sam", "Edit", (700, 900, 1500, 940)),
        ];
        let area = (542, 100, 1600, 900);
        let find = |p: &str| find_message(&screen, area, &reply_request(p).expect("a reply")).map(|(i, whole)| (screen[i].name.as_str(), whole));
        assert_eq!(find("reply to the message starting with great idea"), Some(("Great idea, tell me more", false)));
        assert_eq!(find("reply to great idea"), Some(("That was a great idea", false)), "the newest of equal ones");
        assert_eq!(find("reply to the last message"), Some(("See you there", false)));
        assert_eq!(find("reply to happy birthday"), None);
        // The link word is part of the message itself.
        let with = [at("Come with me", "Text", (645, 400, 900, 420))];
        assert_eq!(find_message(&with, area, &reply_request("reply to come with me").expect("a reply")), Some((0, true)));
    }
}
