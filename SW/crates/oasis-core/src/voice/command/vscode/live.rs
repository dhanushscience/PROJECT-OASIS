//! The commands VS Code has right now, its extensions' included, told apart by what was said. No phrase
//! has to be listed for them: the title is matched ([`shortlist`]), and [`judge`] says whether one is
//! sure enough to run or the user should pick.

use std::collections::{HashMap, HashSet};

use super::table::{self, entries, Does, Hit};

/// A command as the extension lists it. `title` is empty for VS Code's own, whose titles no extension
/// can read; their id says it ("workbench.action.files.saveAll").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub id: String,
    pub title: String,
}

/// A command that may be meant, best first in a [`shortlist`].
#[derive(Debug, Clone, PartialEq)]
pub struct Match {
    /// 0 to 1.
    pub score: f64,
    /// Ready to run; its label is the title, and `confirm` is set for one that may lose something.
    pub hit: Hit,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Call {
    Run(Match),
    /// Close to each other, or none quite it: at most [`CHOICES`].
    Choose(Vec<Match>),
    Nothing,
}

/// The pad has three buttons.
pub const CHOICES: usize = 3;
/// How many the local model may pick from.
const SHORTLIST: usize = 8;
/// This good, and this far ahead of the next, runs at once.
const SURE: f64 = 0.88;
const AHEAD: f64 = 0.08;
/// Worse is not worth asking about.
const MAYBE: f64 = 0.62;
/// With the cursor in a text box the words may be text, so a question needs more.
const MAYBE_TYPING: f64 = 0.76;
/// A longer phrase is dictation.
const MAX_WORDS: usize = 10;

/// Words that ask but say nothing about the command.
const FILLER: [&str; 37] = [
    "the", "a", "an", "my", "please", "can", "could", "you", "would", "will", "i", "want", "to", "like", "need", "me", "just", "hey", "ok", "okay", "oasis", "now", "for", "of", "in", "on", "with",
    "this", "that", "it", "vs", "code", "vscode", "and", "what", "whats", "is",
];
/// How a request for the editor starts. Clicking words are not here: they name something on screen.
const VERBS: [&str; 44] = [
    "open", "show", "go", "run", "start", "stop", "close", "hide", "toggle", "switch", "change", "create", "make", "new", "add", "remove", "delete", "find", "search", "format", "sort", "fold", "unfold", "split",
    "move", "copy", "compare", "install", "enable", "disable", "restart", "reload", "clear", "commit", "push", "pull", "fetch", "sync", "build", "debug", "preview", "focus", "turn", "launch",
];
/// Words for one thing. The first stands for all.
const SAME: [&[&str]; 14] = [
    &["open", "show", "view", "display", "see", "reveal", "go", "focus", "bring"],
    &["run", "start", "launch", "execute", "begin"],
    &["stop", "end", "kill", "terminate", "halt"],
    &["close", "hide", "dismiss"],
    &["delete", "remove", "erase"],
    &["find", "search", "look"],
    &["new", "create", "make", "add"],
    &["pick", "select", "choose", "switch"],
    &["terminal", "console", "shell"],
    &["change", "diff", "difference", "modification", "modified"],
    &["setting", "preference", "option"],
    &["folder", "directory"],
    &["extension", "plugin", "addon"],
    &["restart", "reload", "refresh"],
];
/// A command with one of these in its name may lose work or reach other people: it always asks.
const RISKY: [&str; 24] = [
    "delete", "remove", "discard", "clean", "reset", "uninstall", "revert", "erase", "quit", "exit", "logout", "signout", "publish", "push", "force", "drop", "undo", "restore", "overwrite", "kill",
    "disable", "deploy", "abort", "purge",
];

/// Letters and digits in small words; "saveAll" is two.
fn split(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut before = ' ';
    for c in text.chars() {
        if c.is_alphanumeric() {
            let starts = !before.is_alphanumeric() || (c.is_uppercase() && before.is_lowercase());
            if starts {
                out.push(String::new());
            }
            if let Some(word) = out.last_mut() {
                word.extend(c.to_lowercase());
            }
        } else if matches!(c, '\'' | '’') && before.is_alphanumeric() {
            continue; // "what's" is one word
        }
        before = c;
    }
    out
}

/// A word as it is compared: a mishearing put right, no ending, one word for all that mean the same.
fn plain(word: &str) -> String {
    let w = table::heard(word);
    let known = |w: &str| SAME.iter().find(|s| s.contains(&w)).map(|s| s[0].to_string());
    if let Some(same) = known(&w) {
        return same;
    }
    let mut stem = w.as_str();
    for ending in ["ing", "ed", "es", "s"] {
        if let Some(cut) = w.strip_suffix(ending).filter(|c| c.len() >= 3 && !(ending == "s" && c.ends_with('s'))) {
            if let Some(same) = known(cut).or_else(|| known(&format!("{cut}e"))) {
                return same;
            }
            stem = cut;
            break;
        }
    }
    stem.trim_end_matches('e').to_string()
}

/// "workbench.action.files.saveAll" as words a person would say: "Files: Save All".
pub fn title_of(id: &str) -> String {
    const NOISE: [&str; 6] = ["workbench", "action", "actions", "editor", "view", "extension"];
    let mut parts: Vec<String> = id
        .split('.')
        .filter(|p| !NOISE.contains(p))
        .map(|p| split(p).iter().map(|w| w[..1].to_uppercase() + &w[1..]).collect::<Vec<_>>().join(" "))
        .filter(|p| !p.is_empty())
        .collect();
    let Some(last) = parts.pop() else { return id.to_string() };
    parts.last().map_or(last.clone(), |group| format!("{group}: {last}"))
}

/// Whether the phrase can be a request for the editor. `typing`: the cursor is in a text box, where
/// only one that starts with a verb is.
pub fn command_like(said: &str, typing: bool) -> bool {
    let words = split(said);
    let first = words.iter().find(|w| !FILLER.contains(&w.as_str()));
    // These name something on screen, or carry their own text.
    const NOT: [&str; 11] = ["click", "tap", "press", "hit", "type", "reply", "send", "message", "paste", "write", "scroll"];
    // "Run the tests and fix what fails" in a chat box is for the chat.
    let joined = typing && words.iter().any(|w| w == "and" || w == "then");
    // "Open" alone in a text box ran the command that is called just "Open" (owner's log 2026-12-31).
    words.len() <= MAX_WORDS && (!typing || words.len() > 1) && !joined && first.is_some_and(|w| !NOT.contains(&w.as_str()) && (!typing || VERBS.contains(&w.as_str()) || picks(said)))
}

fn alike(a: &str, b: &str) -> f64 {
    if a == b {
        return 1.0;
    }
    // "config" for "configuration"; a short piece ("what" of "whatsapp") says too little.
    let (short, long) = if a.len() < b.len() { (a, b) } else { (b, a) };
    if short.len() >= 4 && short.len() * 2 > long.len() && long.starts_with(short) {
        return 0.85;
    }
    if short.len() >= 4 && crate::voice::screen::sound(a) == crate::voice::screen::sound(b) { 0.8 } else { 0.0 }
}

/// The commands `said` may mean, best first. `commands.txt` counts too: its phrases are other names for
/// the same commands, and its `[confirm]` marks hold.
pub fn shortlist(said: &str, live: &[Command], typing: bool) -> Vec<Match> {
    struct Name {
        words: Vec<String>,
        /// How many of them, from the front, are only the group ("Git: …"); they need not be said.
        group: usize,
        /// From a real title or a phrase, not made from an id.
        real: bool,
    }
    struct Candidate {
        names: Vec<Name>,
        hit: Hit,
    }
    let name = |text: &str, real: bool| {
        let plain_words = |t: &str| split(t).iter().filter(|w| !FILLER.contains(&w.as_str())).map(|w| plain(w)).collect::<Vec<_>>();
        let (before, after) = text.split_once(": ").unwrap_or(("", text));
        let after = plain_words(after);
        // "Live Server: Open with Live Server" names the server itself.
        let mut words: Vec<String> = plain_words(before).into_iter().filter(|w| !after.contains(w)).collect();
        words.dedup();
        let group = words.len();
        let mut seen = HashSet::new();
        words.extend(after.into_iter().filter(|w| seen.insert(w.clone())));
        Name { words, group, real }
    };
    let mut all: Vec<Candidate> = Vec::new();
    let mut by_id: HashMap<&str, usize> = HashMap::new();
    for c in live {
        let title = if c.title.trim().is_empty() { title_of(&c.id) } else { c.title.trim().to_string() };
        let words = split(&title);
        let confirm = words.iter().any(|w| RISKY.contains(&w.as_str())) || words.windows(2).any(|w| (w[0] == "sign" || w[0] == "log") && w[1] == "out" || w[0] == "close" && w[1] == "window" || w[0] == "clear" && w[1] != "search");
        by_id.insert(&c.id, all.len());
        all.push(Candidate { names: vec![name(&title, !c.title.trim().is_empty())], hit: Hit { label: title, does: Does::Run { steps: vec![(c.id.clone(), String::new())], keys: Vec::new() }, confirm, filled: true } });
    }
    for (phrases, entry) in entries().iter().filter(|e| !(typing && e.not_typing)).map(|e| (e.fixed_phrases(), e)) {
        let Does::Run { steps, .. } = &entry.does else { continue };
        let Some((first, _)) = steps.first().filter(|_| !phrases.is_empty()) else { continue };
        let at = match by_id.get(first.as_str()).filter(|_| steps.len() == 1 && steps[0].1.is_empty()) {
            Some(&i) => i,
            // One of the extension's own, or several in a row.
            None => {
                all.push(Candidate { names: Vec::new(), hit: entry.hit(&phrases[0]) });
                all.len() - 1
            }
        };
        all[at].hit.confirm = entry.confirm;
        all[at].names.extend(phrases.iter().map(|p| name(p, true)));
    }
    let want = name(said, true).words;
    if want.is_empty() {
        return Vec::new();
    }
    // A word many commands have ("open") says little; one few have ("prettier") says a lot.
    let mut held: HashMap<&str, usize> = HashMap::new();
    for c in &all {
        let words: HashSet<&str> = c.names.iter().flat_map(|n| &n.words).map(String::as_str).collect();
        for w in words {
            *held.entry(w).or_default() += 1;
        }
    }
    let total = all.len() as f64 + 1.0;
    let weight = |w: &str| (total / (held.get(w).copied().unwrap_or(0) as f64 + 1.0)).ln() + 0.3;
    let covered = |these: &[String], group: usize, by: &[String]| {
        let (mut got, mut of) = (0.0, 0.0);
        for (i, w) in these.iter().enumerate() {
            let v = weight(w) * if i < group { 0.4 } else { 1.0 };
            of += v;
            got += v * by.iter().map(|b| alike(w, b)).fold(0.0, f64::max);
        }
        if of > 0.0 { got / of } else { 0.0 }
    };
    let mut found: Vec<Match> = all
        .iter()
        .filter_map(|c| {
            let score = c
                .names
                .iter()
                .map(|n| (0.65 * covered(&want, 0, &n.words) + 0.35 * covered(&n.words, n.group, &want)) * if n.real { 1.0 } else { 0.97 })
                .fold(0.0, f64::max);
            (score >= MAYBE * 0.8).then(|| Match { score, hit: c.hit.clone() })
        })
        .collect();
    found.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.hit.label.len().cmp(&b.hit.label.len())).then(a.hit.label.cmp(&b.hit.label)));
    // Two commands with one title cannot be told apart in a question.
    let mut seen = HashSet::new();
    found.retain(|m| seen.insert(m.hit.label.to_lowercase()));
    found.truncate(SHORTLIST);
    found
}

/// Run the best, ask which, or neither. `picked`: what the local model chose from the shortlist and how
/// sure it was (`Some((None, _))`: none of them); `None` when it was not asked.
pub fn judge(found: Vec<Match>, typing: bool, picked: Option<(Option<usize>, f64)>) -> Call {
    let least = if typing { MAYBE_TYPING } else { MAYBE };
    if surely(&found) {
        return found.into_iter().next().map_or(Call::Nothing, Call::Run);
    }
    let mut found = found;
    if let Some((pick, _)) = picked.filter(|(_, c)| *c >= MODEL_SURE) {
        match pick {
            None => return Call::Nothing,
            Some(i) if i < found.len() => {
                let best = found.remove(i);
                if best.score >= least {
                    return Call::Run(best);
                }
                // Too little of the title was said to run it on the model's word.
                found.insert(0, best);
            }
            Some(_) => {}
        }
    }
    let top = found.first().map_or(0.0, |m| m.score);
    if top < least {
        return Call::Nothing;
    }
    found.retain(|m| m.score >= (top - 0.2).max(MAYBE * 0.8));
    found.truncate(CHOICES);
    Call::Choose(found)
}

/// "Select …" and the like mostly name something on screen: only a sure command takes them.
pub fn picks(said: &str) -> bool {
    split(said).iter().find(|w| !FILLER.contains(&w.as_str())).is_some_and(|w| matches!(w.as_str(), "select" | "choose" | "pick"))
}

/// The best is good and well ahead: no need to ask anybody.
pub fn surely(found: &[Match]) -> bool {
    found.first().is_some_and(|a| a.score >= SURE && found.get(1).is_none_or(|b| a.score - b.score >= AHEAD))
}

/// The model's own certainty below which the user is asked.
const MODEL_SURE: f64 = 0.8;
