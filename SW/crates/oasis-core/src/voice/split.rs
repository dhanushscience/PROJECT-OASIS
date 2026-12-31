//! Several requests in one spoken phrase (owner 2026-12-16, option A of the FunctionGemma test):
//! "Send a message to Kaver saying hi and email Mahesh about the meeting saying I will be late" is
//! two requests, run one after the other. Pure rules, no model: cut where a new request starts.
//!
//! - After a full stop or "then", before a command word: always a new request.
//! - After "and" or a comma, before a command word: a new request, except inside a message ("saying I
//!   will come and open the door" stays one message). Inside a message only a whole email or message
//!   request with its recipient starts a new one ("saying hi and email Mahesh about …").
//! - "Send a mail to A. Send a new mail to B saying …": a request with nothing to say, followed by one
//!   of the same kind, is the user correcting themselves: only the second is kept.

use super::mail::mail_parts;
use super::screen::message_parts;

/// Words a request starts with. Several words are matched in a row.
const LEADS: [&[&str]; 52] = [
    &["send"], &["write"], &["email"], &["e-mail"], &["mail"], &["message"], &["compose"], &["draft"], &["reply"], &["forward"],
    &["open"], &["launch"], &["start"], &["close"], &["quit"], &["click"], &["tap"], &["press"], &["hit"], &["type"],
    &["search"], &["find"], &["go", "to"], &["go", "back"], &["switch", "to"], &["show", "me"], &["play"], &["pause"],
    &["resume"], &["stop", "the"], &["skip"], &["next"], &["previous"], &["turn"], &["mute"], &["unmute"], &["lock"],
    &["take", "a", "screenshot"], &["minimize"], &["maximize"], &["scroll"], &["copy"], &["paste"], &["undo"],
    &["move"], &["put"], &["snap"], &["make"], &["set"], &["volume"], &["focus"], &["restore"],
];
/// Words that start a message's text: inside it, "and" and commas are part of the message.
const BODY: [&str; 8] = ["saying", "says", "say", "tell", "telling", "message is", "body", "with the message"];
/// Words that only join two requests, dropped from both ends of a piece.
const JOINERS: [&str; 6] = ["and", "then", "also", "please", "after", "that"];

fn bare(w: &str) -> String {
    w.trim_matches(|c: char| !c.is_alphanumeric() && c != '-').to_lowercase()
}

/// Whether a request starts at word `i`.
fn lead_at(words: &[String], i: usize) -> bool {
    LEADS.iter().any(|lead| lead_in(lead, words, i))
}

fn lead_in(lead: &[&str], words: &[String], i: usize) -> bool {
    lead.iter().enumerate().all(|(k, w)| words.get(i + k).is_some_and(|x| x == w))
}

/// Hesitation sounds and the speech model's "Mm-hmm." on a quiet end piece (owner 2026-12-17). "yeah",
/// "yes" and "okay" are answers and stay.
const NOISE: [&str; 11] = ["mm-hmm", "mm-hm", "mhm", "mm", "hmm", "hm", "uh-huh", "uh", "um", "ah", "er"];
const NOISE_MORE: [&str; 1] = ["erm"];
/// Words that say "forget that, this instead".
const CORRECTIONS: [&str; 6] = ["stop", "wait", "cancel", "no", "sorry", "actually"];
/// A new request after a complete one with no pause or "and": only these leads are sure enough.
const STRONG: [&[&str]; 9] = [&["open"], &["close"], &["launch"], &["start"], &["switch", "to"], &["go", "to"], &["click"], &["minimize"], &["maximize"]];
/// A request that ends on one of these is not complete ("open the file named open notes").
const OPEN_ENDED: [&str; 10] = ["named", "called", "with", "the", "a", "an", "to", "of", "for", "and"];

/// A live phrase without its noise words. A full stop of a dropped word moves to the word before it:
/// "Select all. Mm-hmm." gives "Select all."; "Open uh Chrome" gives "Open Chrome". Empty if only noise.
pub fn strip_noise(text: &str) -> String {
    let mut kept: Vec<String> = Vec::new();
    for w in text.split_whitespace() {
        let b = bare(w);
        if NOISE.contains(&b.as_str()) || NOISE_MORE.contains(&b.as_str()) {
            let end = w.trim_end_matches(|c: char| !c.is_alphanumeric()).len();
            if let (Some(stop), Some(prev)) = (w[end..].chars().find(|c| matches!(c, '.' | '?' | '!')), kept.last_mut()) {
                if !prev.ends_with(['.', '?', '!']) {
                    prev.push(stop);
                }
            }
        } else {
            kept.push(w.to_string());
        }
    }
    kept.join(" ")
}

/// A self-correction inside one live phrase (owner 2026-12-17): "Open Chrome, wait, open WhatsApp"
/// keeps what follows the last marker (stop, wait, cancel, no, sorry, actually, "I mean"), only when
/// a plain command stands before it and a command after it. Message and typed text is never touched.
pub fn corrected(text: &str) -> Option<String> {
    let raw: Vec<&str> = text.split_whitespace().collect();
    let words: Vec<String> = raw.iter().map(|w| bare(w)).collect();
    (1..raw.len()).rev().find_map(|i| {
        let len = if CORRECTIONS.contains(&words[i].as_str()) { 1 } else if words[i] == "i" && words.get(i + 1).is_some_and(|w| w == "mean") { 2 } else { return None };
        let rest = raw.get(i + len..)?.join(" ");
        (ends_quickly(&raw[..i].join(" ")) && command_like(&rest)).then_some(rest)
    })
}

/// Cut a live piece where a strong command lead repeats with no punctuation: "open Chrome open
/// WhatsApp" gives two. Not after a request that carries text, or one that ends open ("open the file
/// named open notes" stays one).
pub fn repeated_leads(text: &str) -> Vec<String> {
    let raw: Vec<&str> = text.split_whitespace().collect();
    let words: Vec<String> = raw.iter().map(|w| bare(w)).collect();
    let mut cuts = vec![0usize];
    for i in 1..raw.len() {
        let start = *cuts.last().unwrap_or(&0);
        let before = raw[start..i].join(" ");
        if STRONG.iter().any(|l| lead_in(l, &words, i)) && !OPEN_ENDED.contains(&words[i - 1].as_str()) && i - start > 1 && words[start] != "type" && ends_quickly(&before) {
            cuts.push(i);
        }
    }
    cuts.push(raw.len());
    cuts.windows(2).map(|w| raw[w[0]..w[1]].join(" ")).collect()
}

/// Whether `text` asks for an email or a message with a recipient.
fn addressed(text: &str) -> bool {
    mail_parts(text).is_some_and(|m| !m.to.is_empty()) || message_parts(text).is_some()
}

/// An email or message request with nothing to say (no subject, no text).
fn empty_request(text: &str) -> bool {
    if let Some(m) = mail_parts(text) {
        return m.subject.is_empty() && m.body.is_empty();
    }
    message_parts(text).is_some_and(|(_, said)| said.is_empty())
}

fn tidy(words: &[&str]) -> String {
    let mut w: Vec<&str> = words.to_vec();
    while w.first().is_some_and(|x| JOINERS.contains(&bare(x).as_str())) {
        w.remove(0);
    }
    while w.last().is_some_and(|x| JOINERS.contains(&bare(x).as_str())) {
        w.pop();
    }
    w.join(" ").trim().trim_end_matches([',', ';']).trim().to_string()
}

/// The requests in `text`, in order; one item when it is a single request.
pub fn split_requests(text: &str) -> Vec<String> {
    // "Paste and send" is one: the Enter must follow what was pasted.
    if super::command::edit::paste_and_send(text) {
        return vec![text.to_string()];
    }
    let raw: Vec<&str> = text.split_whitespace().collect();
    let words: Vec<String> = raw.iter().map(|w| bare(w)).collect();
    let mut cuts = vec![0usize];
    for i in 1..raw.len() {
        if !lead_at(&words, i) {
            continue;
        }
        let prev = raw[i - 1];
        let strong = prev.ends_with(['.', '?', '!', ';']) || words[i - 1] == "then";
        let weak = words[i - 1] == "and" || prev.ends_with(',');
        if !(strong || weak) {
            continue;
        }
        let start = *cuts.last().unwrap_or(&0);
        // "open Notepad and type hi" is one request: the words wait for the app (owner 2026-12-18).
        if words[i] == "type" && super::screen::open_and_type(&raw[start..].join(" ")).is_some() {
            continue;
        }
        let piece = words[start..i].join(" ");
        let in_body = BODY.iter().any(|b| format!(" {piece} ").contains(&format!(" {b} ")));
        // Inside a message only a whole email or message request with its recipient starts anew.
        if strong || !in_body || addressed(&raw[i..].join(" ")) {
            cuts.push(i);
        }
    }
    cuts.push(raw.len());
    let mut pieces: Vec<String> = cuts.windows(2).map(|w| tidy(&raw[w[0]..w[1]])).filter(|p| !p.is_empty()).collect();
    // A request with nothing to say, followed by one of the same kind, was corrected by the user.
    let mut k = 0;
    while k + 1 < pieces.len() {
        if empty_request(&pieces[k]) && addressed(&pieces[k + 1]) {
            pieces.remove(k);
        } else {
            k += 1;
        }
    }
    pieces
}

/// Whether a piece is a clear request on its own: a window command, a message or an email. With
/// the cursor in a text field a phrase is split only when every piece is one, so a typed sentence
/// ("open the door and close it") is never cut into commands.
pub fn clear_request(piece: &str) -> bool {
    let normalized = super::command::text::normalize(piece);
    super::command::window_cmd::plan(&normalized).is_some() || addressed(piece)
}

/// Whether a live-mode phrase so far may end at a short pause (owner 2026-12-16: 0.7 s for a
/// command): it starts like a command and carries no text of its own. Words to type, a message or an
/// email ("type …", "send a message to Kaver saying …") and plain talk wait for a long pause, so a
/// breath in the middle does not cut them in two and add full stops.
pub fn ends_quickly(so_far: &str) -> bool {
    let lower = so_far.trim().to_lowercase();
    let carries_text = super::screen::typing_request(so_far).is_some()
        || super::screen::TYPE_LINKS.iter().any(|l| format!("{lower} ").contains(&format!("{l} ")))
        || ["send", "write", "email", "e-mail", "mail", "message", "reply", "compose", "draft"].iter().any(|l| lower.split_whitespace().next() == Some(l));
    command_like(so_far) && !carries_text
}

/// Whether a piece starts like a command: every piece must, for a phrase to be split at all (a
/// sentence of dictation is never cut into commands).
pub fn command_like(piece: &str) -> bool {
    let words: Vec<String> = piece.split_whitespace().map(bare).collect();
    let start = words.iter().take_while(|w| JOINERS.contains(&w.as_str())).count();
    lead_at(&words, start)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_and_type_stays_one_request() {
        assert_eq!(split_requests("Open Notepad and type hello, this is Dhanush"), ["Open Notepad and type hello, this is Dhanush"]);
        assert!(!ends_quickly("open notepad and type"));
        assert_eq!(split_requests("Open Chrome and open WhatsApp").len(), 2);
    }

    #[test]
    fn two_requests_in_one_phrase_are_cut_apart() {
        assert_eq!(
            split_requests("Send a message to Kaver saying hi and email Mahesh about the meeting saying I will be late"),
            ["Send a message to Kaver saying hi", "email Mahesh about the meeting saying I will be late"]
        );
        assert_eq!(split_requests("Turn up the volume and open Chrome"), ["Turn up the volume", "open Chrome"]);
        assert_eq!(split_requests("Message Mahesh saying I am on the way, then lock the computer"), ["Message Mahesh saying I am on the way", "lock the computer"]);
        assert_eq!(
            split_requests("Open YouTube, search for Iron Man trailer and press enter"),
            ["Open YouTube", "search for Iron Man trailer", "press enter"]
        );
        assert_eq!(split_requests("Click on new message then go to the subject"), ["Click on new message", "go to the subject"]);
        assert_eq!(split_requests("Open Chrome and move it to the left half of my second screen"), ["Open Chrome", "move it to the left half of my second screen"]);
        assert_eq!(split_requests("Set volume ten percent and minimize the chrome."), ["Set volume ten percent", "minimize the chrome."]);
        assert!(split_requests("Set volume ten percent and minimize the chrome.").iter().all(|p| command_like(p)));
    }

    #[test]
    fn a_message_keeps_its_own_and_and_commas() {
        assert_eq!(split_requests("Send a message to Kaver saying I will come and open the door"), ["Send a message to Kaver saying I will come and open the door"]);
        assert_eq!(
            split_requests("Write a mail to Kaver Devaya saying hey, it is time to resign and keep the subject as hello world."),
            ["Write a mail to Kaver Devaya saying hey, it is time to resign and keep the subject as hello world."]
        );
        assert_eq!(split_requests("write an email to Kaver saying please send the file and call me"), ["write an email to Kaver saying please send the file and call me"]);
        assert_eq!(split_requests("Search 2048 game"), ["Search 2048 game"]);
    }

    #[test]
    fn an_empty_request_corrected_by_the_next_one_is_dropped() {
        assert_eq!(
            split_requests("Send a mail to Danush Science. Send a new mail to Kavair. Saying, I guess you are doing well, subject as bamboo labs."),
            ["Send a new mail to Kavair. Saying, I guess you are doing well, subject as bamboo labs."]
        );
    }

    #[test]
    fn clear_requests_in_a_text_field() {
        let pieces = split_requests("Move Brev browser to my primary screen and make it right off of the screen.");
        assert_eq!(pieces, ["Move Brev browser to my primary screen", "make it right off of the screen."]);
        assert!(pieces.iter().all(|p| clear_request(p)), "{pieces:?}");
        assert!(!clear_request("open the door"));
        assert!(!clear_request("close it"));
    }

    #[test]
    fn only_a_plain_command_ends_quickly() {
        assert!(ends_quickly("Open Chrome"));
        assert!(ends_quickly("Minimize this."));
        assert!(!ends_quickly("Type see you at five"));
        assert!(!ends_quickly("Send a message to Kaver saying"));
        assert!(!ends_quickly("I think we should meet"));
        assert!(!ends_quickly("Write a mail to Mahesh"));
    }

    #[test]
    fn live_noise_words_go() {
        assert_eq!(strip_noise("Open notepad Mm-hmm."), "Open notepad.");
        assert_eq!(strip_noise("Select all. Mm-hmm."), "Select all.");
        assert_eq!(strip_noise("Open uh Chrome Ah wait Open uh WhatsApp Mm-hmm."), "Open Chrome wait Open WhatsApp.");
        assert_eq!(strip_noise("Mm-hmm."), "");
        assert_eq!(strip_noise("Yeah, okay"), "Yeah, okay");
    }

    #[test]
    fn a_live_correction_keeps_the_last_request() {
        assert_eq!(corrected("Open Chrome, wait, open WhatsApp").as_deref(), Some("open WhatsApp"));
        assert_eq!(corrected("Open Chrome wait Open WhatsApp.").as_deref(), Some("Open WhatsApp."));
        assert_eq!(corrected("open Word no wait open Excel").as_deref(), Some("open Excel"));
        assert_eq!(corrected("open Word I mean open Excel").as_deref(), Some("open Excel"));
        for said in ["message Kaver saying wait for me", "type stop the car", "stop", "wait", "play pause", "Close task bar", "open Chrome stop"] {
            assert_eq!(corrected(said), None, "{said}");
        }
    }

    #[test]
    fn a_repeated_lead_starts_a_new_request() {
        assert_eq!(repeated_leads("open Chrome open WhatsApp"), ["open Chrome", "open WhatsApp"]);
        assert_eq!(repeated_leads("Open Chrome Stuff, what open WhatsApp"), ["Open Chrome Stuff, what", "open WhatsApp"]);
        assert_eq!(repeated_leads("close Chrome switch to Word"), ["close Chrome", "switch to Word"]);
        for said in ["message Kaver saying open the door open it", "type open Chrome open it", "open the file named open notes", "Close task bar", "play pause", "open Chrome"] {
            assert_eq!(repeated_leads(said).len(), 1, "{said}");
        }
    }

    #[test]
    fn only_command_pieces_count() {
        assert!(command_like("open Chrome"));
        assert!(command_like("and then lock the computer"));
        assert!(!command_like("I think it went well"));
    }
}
