//! Which lane a live phrase takes (owner 2026-12-17, `docs/LIVE_MULTITASK.md`): interrupts (stop, skip,
//! hold, release) act at once, instant ones (volume, media) run during a task, urgent ones go to the
//! head of the line, the rest wait in the order said. Only the whole phrase counts, as in [`super::answer`].

use super::command::{lexicon::MEDIA_KEYS, text::normalize, volume};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lane {
    /// Stop the task and drop everything in line.
    Stop,
    /// Stop the task that runs; the line stays.
    Skip,
    /// Nothing leaves the line until Release.
    Hold,
    Release,
    /// Volume or media: touches no window and no text field, so it runs now.
    Instant,
    /// A request that goes before the line (the text after the lead words).
    Urgent(String),
    Line,
}

const STOP: [&str; 8] = ["stop", "stop it", "stop everything", "stop all", "cancel", "cancel all", "cancel everything", "abort"];
const SKIP: [&str; 4] = ["skip", "skip it", "skip this", "skip that"];
const HOLD: [&str; 4] = ["wait", "hold on", "hold", "one moment"];
const RELEASE: [&str; 4] = ["continue", "go on", "carry on", "resume"];
/// Lead words of an urgent request, longest first.
const URGENT: [&str; 5] = ["before that", "right away", "urgently", "urgent", "first"];

/// The lane for what was said.
pub fn lane(said: &str) -> Lane {
    let words: Vec<&str> = said.split_whitespace().filter(|w| !matches!(clean(w).as_str(), "" | "um" | "uh" | "please" | "oasis")).collect();
    let phrase = words.iter().map(|w| clean(w)).collect::<Vec<_>>().join(" ");
    let is = |list: &[&str]| list.contains(&phrase.as_str());
    if is(&STOP) {
        return Lane::Stop;
    } else if is(&SKIP) {
        return Lane::Skip;
    } else if is(&HOLD) {
        return Lane::Hold;
    } else if is(&RELEASE) {
        return Lane::Release;
    }
    // Only system volume and media keys: a bare "next" / "pause" may click in the window in front.
    let norm = normalize(&phrase);
    if volume::plan(&norm).is_some() || MEDIA_KEYS.iter().any(|(p, _, _)| *p == norm) {
        return Lane::Instant;
    }
    for lead in URGENT {
        let n = lead.split(' ').count();
        if words.len() > n && words[..n].iter().map(|w| clean(w)).collect::<Vec<_>>().join(" ") == lead {
            let rest = words[n..].join(" ");
            let rest = rest.trim_start_matches(|c: char| !c.is_alphanumeric()).to_string();
            if !rest.is_empty() {
                return Lane::Urgent(rest);
            }
        }
    }
    Lane::Line
}

/// "Don't type, open the terminal" (owner 2026-12-31): the rest is something to do and is never typed.
/// `Some("")`: nothing more was said.
pub fn task_only(said: &str) -> Option<String> {
    let words: Vec<&str> = said.split_whitespace().collect();
    let bare: Vec<String> = words.iter().map(|w| w.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase()).collect();
    let is = |at: usize, want: &str| bare.get(at).is_some_and(|w| w == want);
    let lead = bare.iter().take_while(|w| matches!(w.as_str(), "" | "um" | "uh" | "please" | "hey" | "ok" | "okay" | "oasis")).count();
    let after = match () {
        () if is(lead, "dont") && is(lead + 1, "type") => lead + 2,
        () if is(lead, "do") && is(lead + 1, "not") && is(lead + 2, "type") => lead + 3,
        () if is(lead, "don") && is(lead + 1, "t") && is(lead + 2, "type") => lead + 3,
        () => return None,
    };
    let filler = bare[after..].iter().take_while(|w| matches!(w.as_str(), "" | "it" | "this" | "that" | "anything" | "just" | "but" | "instead" | "please" | "and")).count();
    Some(words[after + filler..].join(" "))
}

/// Several interrupts in one phrase ("Skip, wait, continue", owner 2026-12-17), in order. Only when
/// every word belongs to an interrupt and there are two or more; otherwise the one [`lane`].
pub fn lanes(said: &str) -> Vec<Lane> {
    let words: Vec<String> = said.split_whitespace().map(clean).filter(|w| !matches!(w.as_str(), "" | "um" | "uh" | "please" | "oasis")).collect();
    let table: [(&[&str], Lane); 4] = [(&STOP, Lane::Stop), (&SKIP, Lane::Skip), (&HOLD, Lane::Hold), (&RELEASE, Lane::Release)];
    let mut found = Vec::new();
    let mut at = 0;
    while at < words.len() {
        // Longest phrase first: "hold on" before "hold".
        let hit = (1..=3).rev().find_map(|n| {
            let said = words.get(at..at + n)?.join(" ");
            table.iter().find(|(list, _)| list.contains(&said.as_str())).map(|(_, l)| (n, l.clone()))
        });
        let Some((n, l)) = hit else { return vec![lane(said)] };
        found.push(l);
        at += n;
    }
    if found.len() > 1 { found } else { vec![lane(said)] }
}

const LIVE_ON: [&str; 8] = [
    "start live mode", "resume live mode", "turn on live mode", "switch on live mode", "enable live mode",
    "turn live mode on", "switch live mode on", "live mode on",
];
const LIVE_OFF: [&str; 9] = [
    "stop live mode", "end live mode", "exit live mode", "turn off live mode", "switch off live mode",
    "disable live mode", "turn live mode off", "switch live mode off", "live mode off",
];

/// "Start live mode" (`Some(true)`) or "stop live mode" (`Some(false)`), said as the whole phrase
/// (owner 2026-12-20, L7).
pub fn live_switch(said: &str) -> Option<bool> {
    let words: Vec<String> = said.split_whitespace().map(clean).filter(|w| !matches!(w.as_str(), "" | "um" | "uh" | "please" | "oasis" | "the")).collect();
    let phrase = words.join(" ");
    if LIVE_ON.contains(&phrase.as_str()) {
        Some(true)
    } else if LIVE_OFF.contains(&phrase.as_str()) {
        Some(false)
    } else {
        None
    }
}

fn clean(word: &str) -> String {
    word.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'').to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupts_are_whole_phrases() {
        assert_eq!(lane("Stop."), Lane::Stop);
        assert_eq!(lane("uh, cancel everything please"), Lane::Stop);
        assert_eq!(lane("Cancel"), Lane::Stop);
        assert_eq!(lane("Skip it"), Lane::Skip);
        assert_eq!(lane("Hold on."), Lane::Hold);
        assert_eq!(lane("Go on"), Lane::Release);
        assert_eq!(lane("stop the music in chrome"), Lane::Line);
        assert_eq!(lane("wait for it to load"), Lane::Line);
    }

    #[test]
    fn several_interrupts_in_order() {
        assert_eq!(lanes("Skip, wait Continue"), [Lane::Skip, Lane::Hold, Lane::Release]);
        assert_eq!(lanes("stop, hold on"), [Lane::Stop, Lane::Hold]);
        assert_eq!(lanes("stop"), [Lane::Stop]);
        assert_eq!(lanes("wait"), [Lane::Hold]);
        assert_eq!(lanes("wait for it to load"), [Lane::Line]);
        assert_eq!(lanes("stop the music, wait"), [Lane::Line]);
    }

    #[test]
    fn volume_and_media_are_instant() {
        for said in ["Volume up.", "set volume to 30", "mute", "next track", "play pause", "Previous track"] {
            assert_eq!(lane(said), Lane::Instant, "{said}");
        }
        for said in ["open chrome", "click send", "type hello", "play some jazz", "snap window left", "next", "pause"] {
            assert_eq!(lane(said), Lane::Line, "{said}");
        }
    }

    #[test]
    fn live_mode_is_switched_by_its_whole_phrase() {
        assert_eq!(live_switch("Start live mode."), Some(true));
        assert_eq!(live_switch("please resume the live mode"), Some(true));
        assert_eq!(live_switch("Live mode on"), Some(true));
        assert_eq!(live_switch("Turn off live mode"), Some(false));
        assert_eq!(live_switch("stop the live mode"), Some(false));
        assert_eq!(live_switch("what is live mode"), None);
        assert_eq!(live_switch("start"), None);
        assert_eq!(live_switch("stop"), None);
    }

    #[test]
    fn urgent_goes_first() {
        assert_eq!(lane("First, open Chrome"), Lane::Urgent("open Chrome".into()));
        assert_eq!(lane("Before that, email Mahesh saying hi"), Lane::Urgent("email Mahesh saying hi".into()));
        assert_eq!(lane("right away message Kaver saying ok"), Lane::Urgent("message Kaver saying ok".into()));
        assert_eq!(lane("first"), Lane::Line);
        assert_eq!(lane("urgent"), Lane::Line);
        assert_eq!(lane("firstly open chrome"), Lane::Line);
    }

    #[test]
    fn dont_type_leaves_only_the_thing_to_do() {
        for (said, rest) in [
            ("Don't type, open the terminal.", "open the terminal."),
            ("Don\u{2019}t type. Go to Claude Code.", "Go to Claude Code."),
            ("Do not type go to claude code", "go to claude code"),
            ("dont type this, just save the file", "save the file"),
            ("Okay, don't type anything, search for job.", "search for job."),
            ("Don't type.", ""),
        ] {
            assert_eq!(super::task_only(said).as_deref(), Some(rest), "{said}");
        }
        for said in ["type don't", "I don't type fast", "don't open it", "type hello", ""] {
            assert_eq!(super::task_only(said), None, "{said}");
        }
    }
}
