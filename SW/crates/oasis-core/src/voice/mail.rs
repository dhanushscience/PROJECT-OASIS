//! Writing an email by voice in any mail app (owner 2026-12-16: Proton Mail first, Gmail and others
//! too). Pure rules: what was said, and where the mail fields are in a window's controls. The steps
//! that act are in `oasis-engine::screen_control`.
//!
//! Fields are found by what every mail app shares, not by one app's names: a text box named for its
//! field ("Subject", "Add a subject", "To recipients", "Message Body"), or the control right of a
//! "To" label, or the editor inside a document named "…composer…" (Proton's body has no name).

use super::screen::{name_score, Element, MATCH};

/// What to write: recipient as spoken (a name or an address), subject, body. Each may be empty.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MailParts {
    pub to: String,
    pub subject: String,
    pub body: String,
}

/// How an email request starts; the ones ending in a verb ("email", "mail") take the recipient
/// right after ("email Mahesh saying hi").
const LEADS: [&str; 29] = [
    "create a new email", "create a new mail", "create an email", "create a mail", "start a new email", "start a new mail",
    "new email", "new mail",
    "write a new email", "write a new mail", "send a new email", "send a new mail",
    "write an email", "write a mail", "write an e-mail", "send an email", "send a mail", "send an e-mail",
    "write the email", "write the mail", "send the email", "send the mail",
    "compose an email", "compose a mail", "draft an email", "draft a mail", "email", "e-mail", "mail",
];
/// Markers, in words. A clear subject marker may end the message; "about", "regarding" and
/// "titled" count only outside the message ("saying let's talk about it" stays the message).
const STRONG_SUBJECT: [&[&str]; 1] = [&["subject"]];
/// Words around "subject" that belong to the marker: "and keep the subject as", "with the subject
/// line", "the subject should be" (owner 2026-12-16: "keep the subject as hello world" gave the
/// subject "as hello world" and left "and keep" in the message).
const SUBJECT_BEFORE: [&str; 9] = ["and", "with", "keep", "make", "set", "put", "use", "the", "a"];
const SUBJECT_AFTER: [&str; 8] = ["line", "as", "is", "should", "be", "will", "of", "="];
const WEAK_SUBJECT: [&[&str]; 3] = [&["about"], &["regarding"], &["titled"]];
const BODY_MARK: [&[&str]; 20] = [
    &["and", "write", "that"], &["write", "that"], &["and", "write"],
    &["saying"], &["that", "says"], &["and", "say", "that"], &["and", "say"], &["say", "that"], &["telling"],
    &["and", "tell", "them"], &["and", "tell", "him"], &["and", "tell", "her"], &["tell", "him"], &["tell", "her"],
    &["with", "the", "message"], &["with", "message"], &["the", "message", "is"], &["message"], &["body"],
    // Last: the longer markers ("say that") must win over it.
    &["say"],
];
/// Spoken fillers dropped from every part ("about uh never lose").
const UMS: [&str; 6] = ["uh", "um", "uhh", "umm", "er", "hmm"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Slot {
    To,
    Subject,
    Body,
}

/// An email request in any order (owner 2026-12-16: "even if I say the subject after the message"):
/// "write an email to Mahesh about the meeting saying I will be late", "send an email saying I will
/// be late to Mahesh with subject meeting", "email Mahesh, subject meeting, message I will be late".
/// `None` when the phrase is not an email request.
pub fn mail_parts(phrase: &str) -> Option<MailParts> {
    parse(phrase, false)
}

/// [`mail_parts`], or, with no start heard at all, a phrase that still has a clear subject part
/// ("We will do Danush, keep the subject as hello world and write that …": speech-to-text heard
/// "Write a mail to" as "We will do", owner's Gmail 2026-12-16). For use only while a mail composer
/// is open; the recipient is then the name before the first part, misheard start words dropped.
pub fn mail_parts_loose(phrase: &str) -> Option<MailParts> {
    parse(phrase, false).or_else(|| parse(phrase, true))
}

/// Words a misheard start leaves before the recipient's name.
const GARBLE: [&str; 30] = [
    "we", "will", "we'll", "do", "i", "you", "can", "could", "would", "want", "wanna", "need", "to", "a", "an", "the", "new",
    "mail", "email", "e-mail", "message", "write", "send", "create", "compose", "draft", "please", "lets", "let's", "and",
];

fn parse(phrase: &str, loose: bool) -> Option<MailParts> {
    // Words, with their own spelling kept for the text and a bare lower-case form for matching;
    // spoken fillers ("mail uh to Danush") are dropped first.
    let raw: Vec<&str> = phrase.split_whitespace().filter(|w| !UMS.contains(&w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase().as_str())).collect();
    let bare: Vec<String> = raw.iter().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric() && c != '-' && c != '@').to_lowercase()).collect();
    let at = |i: usize, m: &[&str]| m.iter().enumerate().all(|(k, w)| bare.get(i + k).is_some_and(|b| b == w));
    // The lead, after fillers only.
    const FILLERS: [&str; 7] = ["please", "ok", "okay", "now", "and", "can", "you"];
    let mut start = bare.iter().take_while(|w| FILLERS.contains(&w.as_str()) || w.is_empty()).count();
    // "Open new message(s) and send the mail to …": the opening is the email task's own first step.
    for open in [&["open", "new", "message", "and"][..], &["open", "new", "messages", "and"], &["open", "a", "new", "mail", "and"], &["open", "compose", "and"], &["compose", "and"]] {
        if at(start, open) {
            start += open.len();
        }
    }
    let lead = LEADS.iter().find_map(|l| {
        let words: Vec<&str> = l.split(' ').collect();
        at(start, &words).then_some((words.len(), words.len() == 1))
    });
    let (lead_len, verb) = match lead {
        Some(found) if !loose => found,
        None if loose => (0, false),
        _ => return None,
    };
    let first = start + lead_len;
    // A plain "email" or "mail" must go on as a request: "mail to", "email Mahesh", "email saying".
    if verb && bare.get(first).is_none() {
        return None;
    }
    let mut marks: Vec<(usize, usize, Slot)> = Vec::new();
    // The message: its first marker; it runs to the end or to a clear subject marker.
    let body = (first..raw.len()).find_map(|i| BODY_MARK.iter().find(|m| at(i, m)).map(|m| (i, m.len())));
    let body_end = |from: usize| (from..raw.len()).find(|&i| STRONG_SUBJECT.iter().any(|m| at(i, m))).unwrap_or(raw.len());
    let in_body = |i: usize| body.is_some_and(|(b, n)| i >= b && i < body_end(b + n));
    if let Some((b, n)) = body {
        marks.push((b, n, Slot::Body));
    }
    // The subject: the first clear marker anywhere (with its helper words), else a weak one
    // outside the message.
    let subject = (first..raw.len())
        .filter(|&i| !in_body(i) || body.is_some_and(|(b, n)| i == body_end(b + n)))
        .find_map(|i| STRONG_SUBJECT.iter().find(|m| at(i, m)).map(|m| (i, m.len())))
        .map(|(i, n)| {
            let floor = body.map_or(first, |(b, m)| if i >= b + m { b + m } else { first });
            let mut s = i;
            while s > floor && SUBJECT_BEFORE.contains(&bare[s - 1].as_str()) {
                s -= 1;
            }
            let mut e = i + n;
            while e < raw.len() && SUBJECT_AFTER.contains(&bare[e].as_str()) {
                e += 1;
            }
            (s, e - s)
        })
        .or_else(|| (first..raw.len()).filter(|&i| !in_body(i)).find_map(|i| WEAK_SUBJECT.iter().find(|m| at(i, m)).map(|m| (i, m.len()))));
    if let Some((i, n)) = subject {
        marks.push((i, n, Slot::Subject));
    }
    let in_body = |i: usize| body.is_some_and(|(b, n)| i >= b && i < subject.map_or(raw.len(), |(s, _)| if s > b { s } else { raw.len() }).min(body_end(b + n)).max(b + n));
    // The recipient: "to" right after the lead; else the last "to" outside the message and not
    // inside the subject marker itself.
    let taken = |i: usize| marks.iter().any(|&(m, n, _)| i >= m && i < m + n);
    let to = if bare.get(first).is_some_and(|w| w == "to") {
        Some(first)
    } else {
        (first..raw.len()).rev().find(|&i| bare[i] == "to" && !in_body(i) && !taken(i))
    };
    if let Some(i) = to {
        marks.push((i, 1, Slot::To));
    }
    marks.sort_by_key(|m| m.0);
    let text = |from: usize, to: usize| raw[from.min(to)..to].join(" ");
    let clean = |s: String| {
        let kept: Vec<&str> = s.split_whitespace().filter(|w| !UMS.contains(&w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase().as_str())).collect();
        kept.join(" ").trim().trim_matches(|c: char| c == ',' || c == '.' || c == ':' || c == ';').trim().to_string()
    };
    let mut parts = MailParts::default();
    for (k, &(i, n, slot)) in marks.iter().enumerate() {
        let end = marks.get(k + 1).map_or(raw.len(), |m| m.0);
        let value = clean(text(i + n, end));
        match slot {
            Slot::To => parts.to = value,
            Slot::Subject => parts.subject = value,
            Slot::Body => parts.body = super::screen::unquote(&value).to_string(),
        }
    }
    // Words between the lead and the first marker: the recipient when none was marked ("email
    // Mahesh saying hi").
    let lead_gap = clean(text(first, marks.first().map_or(raw.len(), |m| m.0)));
    if parts.to.is_empty() && !lead_gap.is_empty() {
        parts.to = lead_gap;
    }
    // Still no recipient: "… saying I will be late to Mahesh": a "to" and at most three words
    // closing the message (or the subject) name it. A wrong reading ("go to college") finds no
    // contact later and stops there.
    if parts.to.is_empty() {
        for part in [&mut parts.body, &mut parts.subject] {
            let words: Vec<&str> = part.split_whitespace().collect();
            if let Some(i) = words.iter().rposition(|w| w.eq_ignore_ascii_case("to")) {
                if i > 0 && (1..=3).contains(&(words.len() - i - 1)) {
                    parts.to = clean(words[i + 1..].join(" "));
                    *part = clean(words[..i].join(" "));
                    break;
                }
            }
        }
    }
    if verb && parts == MailParts::default() {
        return None;
    }
    if loose {
        // No start was heard: only a phrase with a subject part, and a name left once the
        // misheard start words are dropped.
        if parts.subject.is_empty() {
            return None;
        }
        let words: Vec<&str> = parts.to.split_whitespace().collect();
        let keep = words.iter().position(|w| !GARBLE.contains(&w.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'').to_lowercase().as_str())).unwrap_or(words.len());
        parts.to = words[keep..].join(" ");
        if parts.to.is_empty() || parts.to.split_whitespace().count() > 4 {
            return None;
        }
    }
    for lead in ["my friend ", "my ", "friend "] {
        if parts.to.to_lowercase().starts_with(lead) {
            parts.to = parts.to[lead.len()..].trim().to_string();
        }
    }
    parts.to = spoken_address(&parts.to);
    Some(parts)
}

/// "contactdhanush at proton dot me" → "contactdhanush@proton.me"; anything else as it is.
pub fn spoken_address(to: &str) -> String {
    let lower = to.to_lowercase();
    if lower.contains('@') {
        return lower.split_whitespace().collect();
    }
    if lower.contains(" at ") && lower.contains(" dot ") {
        return lower.replace(" at ", "@").replace(" dot ", ".").split_whitespace().collect();
    }
    to.to_string()
}

fn lower(e: &Element) -> String {
    e.name.trim().to_lowercase()
}

fn sized(e: &Element) -> bool {
    e.rect.2 > e.rect.0 && e.rect.3 > e.rect.1
}

/// Whether two boxes share a row (their heights overlap).
fn same_row(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> bool {
    a.1 < b.3 && b.1 < a.3
}

/// The Subject box.
pub fn subject_field(e: &[Element]) -> Option<usize> {
    e.iter().position(|x| x.role == "Edit" && sized(x) && lower(x).contains("subject"))
}

/// The To box: a text box named for it, else the control right of a "To" label on its row (Proton
/// shows its text box only once that row has the focus).
pub fn to_field(e: &[Element]) -> Option<usize> {
    let named = |n: &str| n == "to" || n == "to:" || n.starts_with("to ") || n == "recipients";
    if let Some(i) = e.iter().position(|x| matches!(x.role.as_str(), "Edit" | "ComboBox") && sized(x) && named(&lower(x))) {
        return Some(i);
    }
    let label = e.iter().find(|x| x.role == "Text" && matches!(lower(x).as_str(), "to" | "to:"))?.rect;
    // Nameless, or Proton's folded row once a recipient is chosen: "To End-to-end encrypted <address>".
    let row_like = |x: &Element| x.name.trim().is_empty() || (lower(x).starts_with("to ") && lower(x).contains('@'));
    e.iter()
        .enumerate()
        .filter(|(_, x)| sized(x) && row_like(x) && same_row(x.rect, label) && x.rect.0 >= label.2 - 5)
        // A text box before a button before a plain group (Proton wraps its To button in a group).
        .filter_map(|(i, x)| ["Edit", "ComboBox", "Button", "Custom", "Group"].iter().position(|r| *r == x.role).map(|rank| (i, rank, x.rect.0)))
        .min_by_key(|&(_, rank, x)| (rank, x))
        .map(|(i, _, _)| i)
}

/// The message body: a box named for it, else the editor inside a "…composer…" / "…editor…"
/// document (the largest nameless group or box inside it, after it in the read).
pub fn body_field(e: &[Element]) -> Option<usize> {
    let named = |n: &str| n == "body" || n.contains("message body") || n.contains("email body") || n.contains("mail body");
    if let Some(i) = e.iter().position(|x| matches!(x.role.as_str(), "Edit" | "Document" | "Group" | "Custom") && sized(x) && named(&lower(x))) {
        return Some(i);
    }
    let (d, doc) = e.iter().enumerate().find(|(_, x)| x.role == "Document" && sized(x) && (lower(x).contains("composer") || lower(x).contains("editor")))?;
    let within = |r: (i32, i32, i32, i32)| r.0 >= doc.rect.0 && r.1 >= doc.rect.1 && r.2 <= doc.rect.2 && r.3 <= doc.rect.3;
    e.iter()
        .enumerate()
        .skip(d + 1)
        .filter(|(_, x)| matches!(x.role.as_str(), "Group" | "Edit" | "Custom") && x.name.trim().is_empty() && sized(x) && within(x.rect))
        .max_by_key(|(i, x)| ((x.rect.2 - x.rect.0) * (x.rect.3 - x.rect.1), std::cmp::Reverse(*i)))
        .map(|(i, _)| i)
}

/// The text the body holds: its own, else a document's of the same place (Proton's editor reads
/// through the page inside the composer).
pub fn body_text(e: &[Element], body: usize) -> Option<String> {
    let b = e.get(body)?;
    if let Some(v) = &b.value {
        return Some(v.clone());
    }
    // The smallest document around it: the editor's own page, not the whole browser page.
    let holds = |r: (i32, i32, i32, i32)| r.0 <= b.rect.0 && r.1 <= b.rect.1 && r.2 >= b.rect.2 && r.3 >= b.rect.3;
    e.iter()
        .filter(|x| x.role == "Document" && holds(x.rect) && x.value.is_some())
        .min_by_key(|x| i64::from(x.rect.2 - x.rect.0) * i64::from(x.rect.3 - x.rect.1))
        .and_then(|x| x.value.clone())
}

/// The button that opens a new mail.
pub fn compose_button(e: &[Element]) -> Option<usize> {
    const NAMES: [&str; 5] = ["new message", "compose", "new mail", "new email", "new e-mail"];
    e.iter().position(|x| matches!(x.role.as_str(), "Button" | "Hyperlink" | "MenuItem" | "SplitButton") && sized(x) && NAMES.iter().any(|n| lower(x).starts_with(n)))
}

/// The composer's Send button: named "Send" (Gmail adds its shortcut), not "Send later" or the
/// like; the one nearest the body when there are several.
pub fn send_button(e: &[Element], body: Option<usize>) -> Option<usize> {
    let near = body.and_then(|b| e.get(b)).map_or(0, |b| b.rect.3);
    e.iter()
        .enumerate()
        .filter(|(_, x)| matches!(x.role.as_str(), "Button" | "SplitButton") && sized(x))
        .filter(|(_, x)| {
            let n = lower(x);
            (n == "send" || n.starts_with("send ") || n.starts_with("send\u{202a}")) && !["later", "feedback", "schedule", "options"].iter().any(|w| n.contains(w))
        })
        .min_by_key(|(_, x)| (x.rect.1 - near).abs())
        .map(|(i, _)| i)
}

/// Contact suggestions listed while the To box holds text: items that show an address, below the
/// box and beside it. Not anything else with an address (Proton's account menu at the top right
/// holds the user's own address: owner's PC 2026-12-16).
fn suggestions(e: &[Element], to_box: usize) -> Vec<usize> {
    let Some(b) = e.get(to_box) else { return Vec::new() };
    e.iter()
        .enumerate()
        .filter(|(_, x)| matches!(x.role.as_str(), "ListItem" | "MenuItem" | "DataItem") && sized(x) && x.name.contains('@'))
        .filter(|(_, x)| x.rect.1 >= b.rect.1 && x.rect.1 <= b.rect.3 + 400 && x.rect.0 < b.rect.2 && x.rect.2 > b.rect.0)
        .map(|(i, _)| i)
        .collect()
}

/// Two suggestions this close are the same to the ear: ask instead of guessing.
const NEAR_TIE: f64 = 0.1;
/// Below a match, a suggestion holding a spoken word (or scoring this much) is worth asking about:
/// "Kaver" scores 0.35 against "kaverdevaiah@gmail.com" (owner's Proton 2026-12-16).
const MAYBE: f64 = 0.45;

/// The contact for what was said, among the suggestions under the To box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pick {
    /// Clearly this one.
    Sure(usize),
    /// Probably this one: ask the user first (a weak match, or the best of near ties).
    Unsure(usize),
    None,
}

/// The suggestion for `who`: the one holding the address when an address was said; else the best
/// match on its name or address, sure only when clearly ahead.
pub fn suggestion(e: &[Element], who: &str, to_box: usize) -> Pick {
    let all = suggestions(e, to_box);
    let who_lower = who.to_lowercase();
    if who_lower.contains('@') {
        return all.iter().copied().find(|&i| e[i].name.to_lowercase().contains(&who_lower)).map_or(Pick::None, Pick::Sure);
    }
    let words: Vec<String> = who_lower.split_whitespace().map(str::to_string).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let holds_word = |i: usize| words.iter().any(|w| w.chars().count() >= 3 && e[i].name.to_lowercase().contains(w));
    let mut scored: Vec<(usize, f64)> = all.iter().map(|&i| (i, name_score(&words, &e[i].name))).collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1).then(e[a.0].rect.1.cmp(&e[b.0].rect.1)));
    match scored.as_slice() {
        [] => Pick::None,
        [(i, top), rest @ ..] if *top >= MATCH => {
            if rest.first().is_none_or(|(_, next)| top - next > NEAR_TIE) { Pick::Sure(*i) } else { Pick::Unsure(*i) }
        }
        _ => scored.iter().find(|&&(i, s)| s >= MAYBE || holds_word(i)).map_or(Pick::None, |&(i, _)| Pick::Unsure(i)),
    }
}

/// The address in a suggestion ("Kaver Devaiahkaverdevaiah@gmail.com" → the part from the last
/// space or the run of letters before "@"); used to type it in full after the user confirms.
pub fn address_of(name: &str) -> String {
    name.split_whitespace().rev().find(|w| w.contains('@')).unwrap_or(name).trim().to_string()
}

/// The composer around the mail fields: Gmail's `Window "Compose: New Message"`, Proton's `Group
/// "Composer: New message"`. A mail list can lie behind it at the same height (owner's Gmail
/// 2026-12-16: an inbox row "return@amazon.in" was taken for a recipient), so recipients are looked
/// for inside it.
pub fn composer(e: &[Element]) -> Option<(i32, i32, i32, i32)> {
    e.iter()
        .filter(|x| matches!(x.role.as_str(), "Window" | "Group" | "Pane" | "Custom") && sized(x))
        .filter(|x| {
            let n = lower(x);
            n.starts_with("compose") || n.starts_with("new message") || n.starts_with("new mail")
        })
        .filter(|x| x.rect.2 - x.rect.0 >= 200 && x.rect.3 - x.rect.1 >= 200)
        .map(|x| x.rect)
        .next()
}

/// The addresses already chosen in the To row of `to` (the To box or the folded To row): shown
/// left of the box, or inside the folded row's own name.
pub fn chosen(e: &[Element], to: usize) -> Vec<String> {
    let Some(b) = e.get(to) else { return Vec::new() };
    // Inside the row's band: a window or page around it (Chrome's title holds the user's address)
    // is not a recipient.
    // Inside the composer: Gmail shows a chosen recipient inside its To box, Proton left of it.
    let (top, bottom) = (b.rect.1 - 12, b.rect.3 + 12);
    let area = composer(e);
    let inside = |r: (i32, i32, i32, i32)| area.is_none_or(|c| r.0 >= c.0 && r.1 >= c.1 && r.2 <= c.2 && r.3 <= c.3);
    let mut out: Vec<String> = Vec::new();
    for x in e {
        if !(sized(x) && x.name.contains('@') && x.rect.1 >= top && x.rect.3 <= bottom && inside(x.rect)) {
            continue;
        }
        for word in x.name.split_whitespace().filter(|w| w.contains('@')) {
            let a = word.trim_matches(|c: char| !c.is_alphanumeric()).to_string();
            if !a.is_empty() && !out.contains(&a) {
                out.push(a);
            }
        }
    }
    out
}

/// Every recipient the open mail shows: chosen in its To row, or (Gmail, once the row lost the focus)
/// folded into plain text between the top of the composer and the Subject box.
pub fn recipients(e: &[Element]) -> Vec<String> {
    let mut out = to_field(e).map(|t| chosen(e, t)).unwrap_or_default();
    if let (Some(c), Some(s)) = (composer(e), subject_field(e)) {
        let above = |r: (i32, i32, i32, i32)| r.0 >= c.0 && r.1 >= c.1 && r.2 <= c.2 && r.3 <= e[s].rect.1;
        for x in e.iter().filter(|x| sized(x) && x.name.contains('@') && above(x.rect)) {
            for word in x.name.split_whitespace().filter(|w| w.contains('@')) {
                let a = word.trim_matches(|c: char| !c.is_alphanumeric()).to_string();
                if !a.is_empty() && !out.contains(&a) {
                    out.push(a);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(name: &str, role: &str, rect: (i32, i32, i32, i32)) -> Element {
        Element { name: name.into(), role: role.into(), rect, ..Default::default() }
    }

    #[test]
    fn an_email_request_splits_into_recipient_subject_and_body() {
        let p = mail_parts("Write an email to Mahesh about the meeting saying I will be late.").unwrap();
        assert_eq!((p.to.as_str(), p.subject.as_str(), p.body.as_str()), ("Mahesh", "the meeting", "I will be late"));
        let p = mail_parts("send an email to contactdhanush at proton dot me with subject test, saying hello there").unwrap();
        assert_eq!((p.to.as_str(), p.subject.as_str(), p.body.as_str()), ("contactdhanush@proton.me", "test", "hello there"));
        let p = mail_parts("please write a mail to my friend Kaver").unwrap();
        assert_eq!((p.to.as_str(), p.subject.as_str(), p.body.as_str()), ("Kaver", "", ""));
        assert_eq!(mail_parts("click on the email to Mahesh"), None);
        assert_eq!(mail_parts("send a message to Mahesh saying hi"), None);
    }

    fn parts(p: &str) -> (String, String, String) {
        let m = mail_parts(p).unwrap_or_else(|| panic!("not an email request: {p}"));
        (m.to, m.subject, m.body)
    }

    #[test]
    fn the_parts_may_come_in_any_order() {
        let want = ("Mahesh".to_string(), "the meeting".to_string(), "I will be late".to_string());
        for p in [
            "Write an email to Mahesh about the meeting saying I will be late.",
            "Write an email to Mahesh saying I will be late, with the subject the meeting.",
            "Send an email saying I will be late to Mahesh with subject the meeting",
            "Write an email with subject the meeting to Mahesh saying I will be late",
            "send an email about the meeting to Mahesh, saying I will be late",
            "email Mahesh, subject the meeting, message I will be late",
            "Write an email to Mahesh. The subject is the meeting. The message is I will be late.",
            "compose an email with the message I will be late, the subject is the meeting, to Mahesh",
        ] {
            assert_eq!(parts(p), want, "{p}");
        }
    }

    #[test]
    fn markers_inside_the_message_stay_in_it() {
        // "to" and "about" inside the message are its words, not markers.
        assert_eq!(
            parts("write an email to Kaver saying I want to talk about the trip"),
            ("Kaver".into(), String::new(), "I want to talk about the trip".into())
        );
        // A "to" inside the subject: the last one outside the message names the recipient.
        assert_eq!(
            parts("write an email with subject trip to Goa to Kaver saying see you"),
            ("Kaver".into(), "trip to Goa".into(), "see you".into())
        );
        assert_eq!(parts("email Mahesh saying hi"), ("Mahesh".into(), String::new(), "hi".into()));
        // The owner's phrases of 2026-12-16.
        assert_eq!(
            parts("Write a mail to Kaver Devaya saying hey, it is time to resign and keep the subject as hello world."),
            ("Kaver Devaya".into(), "hello world".into(), "hey, it is time to resign".into())
        );
        assert_eq!(
            parts("Write a mail to Kaver about uh never lose either I win or I learn. Say that I guess you should resign near company."),
            ("Kaver".into(), "never lose either I win or I learn".into(), "I guess you should resign near company".into())
        );
        assert_eq!(
            parts("Open new messages and send the mail to Kaver Devaya saying it is time and keep the subject as hello world."),
            ("Kaver Devaya".into(), "hello world".into(), "it is time".into())
        );
        assert_eq!(parts("write an email to Mahesh, make the subject leave, and tell him I am sick"), ("Mahesh".into(), "leave".into(), "I am sick".into()));
        // The owner's Gmail phrases of 2026-12-16.
        assert_eq!(parts("Create a new mail uh to Danush. Keep the subject as hello. Say word."), ("Danush".into(), "hello".into(), "word".into()));
        assert_eq!(mail_parts("We will do Danush, keep the subject as hello world and write that we are doing good."), None, "no start: not alone");
        let loose = mail_parts_loose("We will do Danush, keep the subject as hello world and write that we are doing good.").expect("loose");
        assert_eq!((loose.to.as_str(), loose.subject.as_str(), loose.body.as_str()), ("Danush", "hello world", "we are doing good"));
        assert_eq!(mail_parts_loose("I think we should meet tomorrow and talk"), None, "no subject part: dictation");
        assert_eq!(mail_parts("email"), None);
    }

    /// Proton Mail's composer as read on the owner's PC (2026-12-16), before the To row is focused.
    fn proton() -> Vec<Element> {
        vec![
            el("Inbox | Proton Mail", "Document", (-1366, 87, 0, 720)),
            el("New message", "Button", (-1340, 160, -1200, 200)),
            el("To", "Text", (-1285, 216, -1268, 234)),
            el("", "Group", (-1257, 209, -203, 243)),
            el("", "Button", (-1256, 216, -187, 236)),
            el("CC", "Button", (-188, 209, -159, 244)),
            el("Subject", "Edit", (-1285, 249, -86, 293)),
            el("Email composer", "Document", (-1297, 294, -62, 604)),
            el("", "Document", (-1297, 294, -62, 604)),
            el("", "Group", (-1297, 294, -77, 604)),
            el("Bold", "Button", (-1200, 615, -1170, 640)),
            el("Send", "Button", (-1300, 667, -1240, 700)),
            el("Delete draft", "Button", (-1200, 667, -1170, 700)),
        ]
    }

    #[test]
    fn proton_fields_are_found_by_label_and_place() {
        let mut e = proton();
        e[0].value = Some("the whole page: Inbox, 163 unread".into());
        assert_eq!(compose_button(&e), Some(1));
        assert_eq!(to_field(&e), Some(4));
        assert_eq!(subject_field(&e), Some(6));
        assert_eq!(body_field(&e), Some(9));
        assert_eq!(send_button(&e, body_field(&e)), Some(11));
        e[8].value = Some("\n\nHello there\nSent with Proton Mail secure email.".into());
        assert!(body_text(&e, 9).unwrap().contains("Hello there"), "the editor's page, not the whole page");
        // Once its row has the focus, the To text box is there by name.
        e.push(el("To", "Edit", (-1257, 216, -210, 236)));
        assert_eq!(to_field(&e), Some(e.len() - 1));
    }

    #[test]
    fn gmail_fields_are_found_by_name() {
        let e = vec![
            el("Compose", "Button", (10, 100, 120, 140)),
            el("To recipients", "ComboBox", (300, 200, 900, 230)),
            el("Subject", "Edit", (300, 240, 900, 270)),
            el("Message Body", "Edit", (300, 280, 900, 600)),
            el("Send \u{202a}(Ctrl-Enter)\u{202c}", "Button", (300, 620, 380, 650)),
            el("Schedule send", "Button", (380, 620, 410, 650)),
        ];
        assert_eq!(compose_button(&e), Some(0));
        assert_eq!(to_field(&e), Some(1));
        assert_eq!(subject_field(&e), Some(2));
        assert_eq!(body_field(&e), Some(3));
        assert_eq!(send_button(&e, Some(3)), Some(4));
    }

    #[test]
    fn contacts_are_picked_under_the_to_box_and_doubts_are_asked() {
        // Proton on the owner's PC: suggestions under the To box; the account menu (top right)
        // also shows an address and must never be taken.
        let e = vec![
            el("To", "Edit", (-638, 196, -210, 216)),
            el("Dhanush Sciencecontactdhanush@proton.me", "ListItem", (-211, 100, -10, 134)),
            el("dhanraj@aina.co", "ListItem", (-643, 236, -86, 272)),
            el("dhanushscience@proton.me", "ListItem", (-643, 272, -86, 308)),
            el("mahesh.sir@vvce.ac.in", "ListItem", (-643, 308, -86, 344)),
            el("kaverdevaiah@gmail.com", "ListItem", (-643, 344, -86, 380)),
            el("contactdhanush@proton.me", "Text", (-900, 198, -700, 214)),
            el("Inbox | contactdhanush@proton.me | Proton Mail - Google Chrome", "Pane", (-1366, 0, 0, 720)),
        ];
        assert_eq!(suggestion(&e, "Mahesh", 0), Pick::Sure(4));
        assert_eq!(suggestion(&e, "dhanush science", 0), Pick::Sure(3));
        assert_eq!(suggestion(&e, "dhanushscience@proton.me", 0), Pick::Sure(3));
        assert_eq!(suggestion(&e, "Kaver Devaya", 0), Pick::Sure(5));
        // "Kaver" alone is in the address but scores low: asked, not skipped.
        assert_eq!(suggestion(&e, "Kaver", 0), Pick::Unsure(5));
        assert_eq!(suggestion(&e, "contactdhanush@proton.me", 0), Pick::None, "the account menu is not a suggestion");
        assert_eq!(suggestion(&e, "Ravi", 0), Pick::None);
        assert_eq!(chosen(&e, 0), ["contactdhanush@proton.me"]);
        assert_eq!(address_of("Kaver Devaiah kaverdevaiah@gmail.com"), "kaverdevaiah@gmail.com");
    }

    #[test]
    fn gmail_recipients_are_read_inside_its_composer() {
        // The owner's Gmail (2026-12-16): the inbox lies behind the composer at the To row's height.
        let mut e = vec![
            el("unread, return@amazon.in , Your refund for Permanent Match", "DataItem", (-1110, 255, -72, 295)),
            el("Compose: New Message", "Window", (-581, 224, -71, 704)),
            el("To recipients", "ComboBox", (-542, 266, -137, 302)),
            el("Subject", "Edit", (-565, 314, -87, 334)),
            el("Message Body", "Edit", (-565, 354, -87, 578)),
            el("Send \u{202a}(Ctrl-Enter)\u{202c}", "Button", (-565, 654, -493, 691)),
        ];
        assert_eq!(composer(&e), Some((-581, 224, -71, 704)));
        assert_eq!(to_field(&e), Some(2));
        assert!(chosen(&e, 2).is_empty(), "the inbox row is not a recipient");
        // A chosen recipient shows inside Gmail's To box.
        e.push(el("Kaver Devaiah kaverdevaiah@gmail.com", "Button", (-540, 270, -380, 298)));
        assert_eq!(chosen(&e, 2), ["kaverdevaiah@gmail.com"]);
        assert_eq!(send_button(&e, body_field(&e)), Some(5));
        assert_eq!(recipients(&e), ["kaverdevaiah@gmail.com"]);
        // Once the To row lost the focus, Gmail folds it into text and its box is gone.
        let folded = vec![
            el("Compose: New Message", "Window", (-581, 224, -71, 704)),
            el("contactdhanush@proton.me", "Text", (-565, 270, -400, 290)),
            el("Subject", "Edit", (-565, 314, -87, 334)),
        ];
        assert_eq!(recipients(&folded), ["contactdhanush@proton.me"]);
    }

    #[test]
    fn a_folded_to_row_is_the_to_field_and_holds_its_recipients() {
        // Proton once a recipient is chosen and the focus is elsewhere (owner's PC 2026-12-16).
        let e = vec![
            el("To", "Text", (-666, 196, -649, 214)),
            el("To End-to-end encrypted dhanushscience@proton.me", "Button", (-637, 196, -187, 216)),
            el("To", "Button", (-123, 193, -87, 221)),
            el("", "Group", (-637, 197, -620, 214)),
        ];
        assert_eq!(to_field(&e), Some(1));
        assert_eq!(chosen(&e, 1), ["dhanushscience@proton.me"]);
    }
}
