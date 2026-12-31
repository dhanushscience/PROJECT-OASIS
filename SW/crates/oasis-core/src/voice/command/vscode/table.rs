//! Reads `commands.txt` and matches what was said against it. The format is in `README.md`.

use std::sync::OnceLock;

/// Words that never matter in a phrase, said or listed.
const SMALL: [&str; 5] = ["the", "a", "an", "my", "please"];
/// Words a request may start with.
const LEADS: [&str; 8] = ["please", "hey", "ok", "okay", "oasis", "um", "uh", "now"];
/// The longest name or search words taken from speech; more is a sentence.
const MAX_NAME_WORDS: usize = 5;
const MAX_WORDS: usize = 8;
/// With only one word to tell the command by ("open …"), the rest must be this short.
const MAX_LOOSE_WORDS: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Does {
    /// VS Code commands in order (id, and the input as JSON text or empty), and the keys that do the
    /// same without the extension (empty: there are none).
    Run { steps: Vec<(String, String)>, keys: Vec<String> },
    /// Type this and press Enter.
    Type(String),
    /// Nothing runs; tell the user this.
    Say(String),
}

/// What a phrase does, with the spoken parts filled in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub label: String,
    pub does: Does,
    /// Always ask first.
    pub confirm: bool,
    /// The phrase carries words of the user's ("go to line 12"), so it is not one fixed command.
    pub filled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Word(String),
    Slot(String),
}

#[derive(Debug)]
pub(super) struct Entry {
    phrases: Vec<Vec<Part>>,
    pub(super) confirm: bool,
    pub(super) not_typing: bool,
    /// A search in the file: not for words that name a website or a browser to search with.
    search: bool,
    pub(super) does: Does,
}

impl Entry {
    /// The phrases with no part to fill in.
    pub(super) fn fixed_phrases(&self) -> Vec<String> {
        let word = |p: &Part| match p {
            Part::Word(w) => Some(w.clone()),
            Part::Slot(_) => None,
        };
        self.phrases.iter().filter_map(|p| p.iter().map(word).collect::<Option<Vec<_>>>()).map(|w| w.join(" ")).collect()
    }

    /// This command under the name `phrase`.
    pub(super) fn hit(&self, phrase: &str) -> Hit {
        let label = phrase.get(..1).map_or(String::new(), str::to_uppercase) + phrase.get(1..).unwrap_or("");
        Hit { label, does: self.does.clone(), confirm: self.confirm, filled: true }
    }
}

/// Every command, read once. A line that cannot be read is left out here; a test refuses it.
pub(super) fn entries() -> &'static [Entry] {
    static ENTRIES: OnceLock<Vec<Entry>> = OnceLock::new();
    ENTRIES.get_or_init(|| lines().filter_map(|l| parse(l).ok()).collect())
}

pub(super) fn lines() -> impl Iterator<Item = &'static str> {
    include_str!("commands.txt").lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'))
}

pub(super) fn parse(line: &str) -> Result<Entry, String> {
    let (said, does) = line.split_once(" -> ").ok_or("no \" -> \"")?;
    let phrases: Vec<Vec<Part>> = said.split(" / ").map(pattern).collect();
    if phrases.iter().any(Vec::is_empty) {
        return Err("an empty phrase".into());
    }
    let mut rest = does.trim();
    let (mut confirm, mut not_typing, mut search) = (false, false, false);
    loop {
        if let Some(r) = rest.strip_prefix("[confirm]") {
            (confirm, rest) = (true, r.trim());
        } else if let Some(r) = rest.strip_prefix("[not while typing]") {
            (not_typing, rest) = (true, r.trim());
        } else if let Some(r) = rest.strip_prefix("[search]") {
            (search, rest) = (true, r.trim());
        } else {
            break;
        }
    }
    let does = if let Some(text) = rest.strip_prefix("type:") {
        Does::Type(text.trim().into())
    } else if let Some(text) = rest.strip_prefix("say:") {
        Does::Say(text.trim().into())
    } else {
        let rest = format!(" {rest}");
        let (steps, keys) = rest.split_once(" | ").unwrap_or((&rest, ""));
        let steps: Vec<(String, String)> = steps
            .split(" ; ")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.split_once(' ').map_or((s.to_string(), String::new()), |(id, input)| (id.into(), input.trim().into())))
            .collect();
        let keys: Vec<String> = keys.split(',').map(str::trim).filter(|k| !k.is_empty()).map(str::to_string).collect();
        if steps.is_empty() && keys.is_empty() {
            return Err("it does nothing".into());
        }
        Does::Run { steps, keys }
    };
    Ok(Entry { phrases, confirm, not_typing, search, does })
}

fn pattern(phrase: &str) -> Vec<Part> {
    phrase
        .split_whitespace()
        .filter(|w| !SMALL.contains(w))
        .map(|w| w.strip_prefix('<').and_then(|w| w.strip_suffix('>')).map_or_else(|| Part::Word(heard(w)), |slot| Part::Slot(slot.into())))
        .collect()
}

/// A word as it is compared: letters and digits only, small, a known mishearing put right.
pub(super) fn heard(word: &str) -> String {
    let bare: String = word.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
    match bare.as_str() {
        "cloud" | "clawed" | "clod" | "claud" | "claw" => "claude",
        "clouds" => "claudes",
        "codecs" | "codec" | "kodex" => "codex",
        "maximise" => "maximize",
        "organise" => "organize",
        _ => return bare,
    }
    .into()
}

/// The command for a whole phrase. `typing`: the cursor is in a text box, so a phrase that could as
/// well be text ("find the login bug") is left alone.
pub fn find(said: &str, typing: bool) -> Option<Hit> {
    let words: Vec<&str> = said.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).collect();
    let start = words.iter().take_while(|w| LEADS.contains(&heard(w).as_str())).count();
    let words = &words[start..];
    if words.is_empty() {
        return None;
    }
    one(words, typing).or_else(|| several(words, typing)).or_else(|| {
        // "Cloud court" is "Claude Code", but only where that makes a listed phrase: never inside the
        // user's own words.
        let fixed: Vec<&str> = words.iter().enumerate().map(|(i, w)| if i > 0 && heard(words[i - 1]) == "claude" && sounds_like_code(w) { "code" } else { *w }).collect();
        one(&fixed, typing).filter(|hit| !hit.filled)
    })
}

/// How "code" is heard after "Claude".
fn sounds_like_code(word: &str) -> bool {
    matches!(heard(word).as_str(), "court" | "core" | "co" | "cord" | "coat" | "coad" | "codes" | "coded")
}

fn one(words: &[&str], typing: bool) -> Option<Hit> {
    let open = |p: &[Part]| p.iter().any(|p| matches!(p, Part::Slot(_)));
    // The one that says the most itself: a fixed phrase, else the most words outside the parts to
    // fill ("find function <symbol> in this file" before "find <words> in this file"), else the first listed.
    let mut best: Option<(usize, Hit)> = None;
    let on_the_web = super::super::web_search::try_parse(&super::super::text::normalize(&words.join(" "))).is_some_and(|w| w.named);
    for entry in entries().iter().filter(|e| !(typing && e.not_typing) && !(e.search && on_the_web)) {
        for phrase in &entry.phrases {
            let told_by = phrase.iter().filter(|p| matches!(p, Part::Word(_))).count();
            let rank = if open(phrase) { told_by } else { usize::MAX };
            let mut slots = Vec::new();
            if best.as_ref().is_none_or(|(b, _)| rank > *b) && fits(phrase, words, &mut slots) && allowed(phrase, &slots, words, typing) {
                best = Some((rank, fill(entry, phrase, &slots, open(phrase))));
            }
        }
    }
    best.map(|(_, hit)| hit)
}

/// "save everything, run the tests and show me the problems": several commands in one sentence, only
/// when every piece is one.
fn several(words: &[&str], typing: bool) -> Option<Hit> {
    let mut pieces: Vec<Vec<&str>> = vec![Vec::new()];
    for w in words {
        let bare = heard(w);
        let joins = matches!(bare.as_str(), "and" | "then") || (matches!(bare.as_str(), "after" | "that") && pieces.last().is_some_and(Vec::is_empty));
        if !joins {
            pieces.last_mut()?.push(w);
        }
        if (joins || w.ends_with([',', '.'])) && pieces.last().is_some_and(|p| !p.is_empty()) {
            pieces.push(Vec::new());
        }
    }
    pieces.retain(|p| !p.is_empty());
    if pieces.len() < 2 {
        return None;
    }
    let hits: Vec<Hit> = pieces.iter().map(|p| one(p, typing)).collect::<Option<_>>()?;
    let mut all = Vec::new();
    for hit in &hits {
        match &hit.does {
            Does::Run { steps, .. } if !steps.is_empty() => all.extend(steps.iter().cloned()),
            _ => return None,
        }
    }
    Some(Hit {
        label: hits.iter().map(|h| h.label.as_str()).collect::<Vec<_>>().join(", then "),
        does: Does::Run { steps: all, keys: Vec::new() },
        confirm: hits.iter().any(|h| h.confirm),
        filled: hits.iter().any(|h| h.filled),
    })
}

/// Match the pattern on all the words; each slot takes as few words as it can.
fn fits<'a>(phrase: &[Part], words: &[&'a str], slots: &mut Vec<(String, Vec<&'a str>)>) -> bool {
    let Some(part) = phrase.first() else {
        return words.iter().all(|w| SMALL.contains(&heard(w).as_str()));
    };
    match part {
        Part::Word(want) => {
            let skip = words.iter().take_while(|w| SMALL.contains(&heard(w).as_str())).count();
            words.get(skip).is_some_and(|w| heard(w) == *want) && fits(&phrase[1..], &words[skip + 1..], slots)
        }
        Part::Slot(name) => (1..=words.len()).any(|n| {
            if value(name, &words[..n]).is_none() {
                return false;
            }
            slots.push((name.clone(), words[..n].to_vec()));
            let ok = fits(&phrase[1..], &words[n..], slots);
            if !ok {
                slots.pop();
            }
            ok
        }),
    }
}

/// Whether a phrase told by one word only ("open …", "ask …") is meant as a command.
fn allowed(phrase: &[Part], slots: &[(String, Vec<&str>)], words: &[&str], typing: bool) -> bool {
    let told_by = phrase.iter().filter(|p| matches!(p, Part::Word(_))).count();
    if told_by > 1 || slots.is_empty() {
        return true;
    }
    match slots {
        // "open main dot c": a name with a dot is a file, wherever the cursor is.
        [(slot, said)] if slot == "file" => value(slot, said).is_some_and(|v| v.contains('.') && v.split(' ').count() < MAX_LOOSE_WORDS),
        // "find …" starts many a sentence for a chat box; "search …" went to the web before, never typed.
        [(slot, said)] if slot == "find" => !typing || phrase[0] == Part::Word("search".into()) || said.len() <= 2,
        [(slot, _)] if slot == "text" => !typing,
        _ => !typing && words.len() <= MAX_LOOSE_WORDS + 1,
    }
}

/// What the words give a slot, or `None` when they cannot be one.
fn value(slot: &str, words: &[&str]) -> Option<String> {
    match slot {
        "n" | "m" => number(words).map(|n| n.to_string()),
        "text" => {
            let text = words.join(" ");
            let text = text.trim_end_matches(['.', ',']).trim();
            (!text.is_empty()).then(|| text.to_string())
        }
        "find" => find_words(words),
        "words" | "words2" => name(words, MAX_WORDS),
        // "the folder and read it" goes on after the name, so it is no name.
        _ if words.iter().any(|w| matches!(heard(w).as_str(), "and" | "then" | "it")) => None,
        "symbol" => name(words, MAX_NAME_WORDS).map(|n| n.replace(' ', "_")),
        _ => name(words, MAX_NAME_WORDS),
    }
}

/// What to look for in the file: "the word write" is "write". More than a few words is a question for
/// the web, and "find references" is a command of VS Code's own.
fn find_words(words: &[&str]) -> Option<String> {
    const LEAD: [&str; 6] = ["for", "word", "words", "text", "term", "string"];
    const OWN: [&str; 16] = [
        "all", "reference", "references", "implementation", "implementations", "definition", "usages", "symbol", "symbols", "next", "previous", "selection",
        "file", "files", "extension", "extensions",
    ];
    let small = |w: &str| SMALL.contains(&w);
    let mut words = words;
    while let [first, rest @ ..] = words {
        let w = heard(first);
        // "Search for string" looks for "string".
        if rest.is_empty() || !(small(&w) || LEAD.contains(&w.as_str())) {
            break;
        }
        words = rest;
    }
    let first = heard(words.first()?);
    let joins = words.iter().any(|w| matches!(heard(w).as_str(), "and" | "then"));
    if joins || OWN.contains(&first.as_str()) || small(&first) || ["it", "this", "that", "for"].contains(&first.as_str()) {
        return None;
    }
    name(words, MAX_NAME_WORDS)
}

/// A name as said: "app dot py" is `app.py`. Letters, digits, spaces and `. _ -` only, so no path, no
/// quote and nothing a shell would act on gets through.
fn name(words: &[&str], most: usize) -> Option<String> {
    let start = usize::from(words.len() > 1 && matches!(heard(words[0]).as_str(), "the" | "a" | "an"));
    let words = &words[start..];
    if words.is_empty() || words.len() > most + 2 {
        return None;
    }
    let joined = words.join(" ");
    let joined = joined.trim_matches(|c: char| ".,!?\"'“”‘’".contains(c));
    let mut out = String::new();
    let mut last_one = false;
    for w in joined.split_whitespace() {
        let sign = match w.to_lowercase().as_str() {
            "dot" => '.',
            "underscore" => '_',
            "dash" | "hyphen" => '-',
            _ => {
                // "Job dot r s" is job.rs: letters said one by one after a dot are one ending.
                let one = |w: &str| w.chars().count() == 1 && w.chars().all(char::is_alphabetic);
                let spelled = one(w) && out.rsplit_once('.').is_some_and(|(_, end)| !end.is_empty() && end.len() < 5 && !end.contains(' ')) && last_one;
                last_one = one(w);
                if spelled {
                    out.push_str(w);
                    continue;
                }
                if !out.is_empty() && !out.ends_with(['.', '_', '-']) {
                    out.push(' ');
                }
                out.push_str(w);
                continue;
            }
        };
        out.push(sign);
    }
    let plain = out.chars().all(|c| c.is_alphanumeric() || " ._-".contains(c));
    let real = out.chars().any(char::is_alphanumeric) && !out.contains("..") && !out.ends_with('.') && !out.starts_with('-');
    (plain && real && out.split(' ').count() <= most).then_some(out)
}

/// "42", "forty two", "one hundred and five". Up to 999,999.
fn number(words: &[&str]) -> Option<u32> {
    const ONES: [&str; 20] = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen",
        "sixteen", "seventeen", "eighteen", "nineteen",
    ];
    const TENS: [&str; 8] = ["twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
    if words.len() > 7 {
        return None;
    }
    if let [w] = words {
        let digits = w.trim_matches(|c: char| ".,!?".contains(c)).replace(',', "");
        if !digits.is_empty() && digits.len() <= 6 && digits.bytes().all(|b| b.is_ascii_digit()) {
            return digits.parse().ok().filter(|n| *n > 0);
        }
        // How "two" and "four" are heard.
        match heard(w).as_str() {
            "to" | "too" => return Some(2),
            "for" => return Some(4),
            _ => {}
        }
    }
    let (mut total, mut part, mut last) = (0u32, 0u32, 0u32);
    let spoken = words.join(" ").replace('-', " ");
    for w in spoken.split_whitespace().map(heard) {
        let small = ONES.iter().position(|o| *o == w).map(|i| i as u32);
        let tens = TENS.iter().position(|t| *t == w).map(|i| i as u32 * 10 + 20);
        match (small, tens, w.as_str()) {
            // "forty two", not "two two".
            (Some(n), ..) if last == 0 || (last >= 20 && n < 10) => (part, last) = (part + n, n.max(1)),
            (_, Some(n), _) if last == 0 => (part, last) = (part + n, n),
            (.., "hundred") if (1..=9).contains(&part) => (part, last) = (part * 100, 0),
            (.., "thousand") if part > 0 && total == 0 => (total, part, last) = (part * 1000, 0, 0),
            (.., "and") if last == 0 && (part > 0 || total > 0) => {}
            _ => return None,
        }
    }
    Some(total + part).filter(|n| *n > 0)
}

fn fill(entry: &Entry, phrase: &[Part], slots: &[(String, Vec<&str>)], filled: bool) -> Hit {
    let of = |slot: &str| slots.iter().find(|(s, _)| s == slot).and_then(|(s, w)| value(s, w)).unwrap_or_default();
    let mut label = phrase.iter().map(|p| match p { Part::Word(w) => w.clone(), Part::Slot(s) => of(s) }).collect::<Vec<_>>().join(" ");
    if let Some(first) = label.get(..1).map(str::to_uppercase) {
        label.replace_range(..1, &first);
    }
    let does = match &entry.does {
        Does::Run { steps, keys } => Does::Run {
            steps: steps
                .iter()
                .map(|(id, input)| {
                    let input = slots.iter().fold(input.clone(), |i, (s, _)| i.replace(&format!("<{s}>"), &json_text(&of(s))));
                    (id.clone(), input)
                })
                .collect(),
            keys: keys.clone(),
        },
        other => other.clone(),
    };
    Hit { label, does, confirm: entry.confirm, filled }
}

/// `text` as it stands inside JSON quotes.
pub(super) fn json_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push(' '),
            c => out.push(c),
        }
    }
    out
}
