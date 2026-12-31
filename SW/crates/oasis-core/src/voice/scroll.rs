//! Scrolling that goes on until the user says stop ("keep scrolling until I tell you to stop").
//! Only whole phrases count, so a sentence about scrolling stays text.

use super::command::text::normalize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scroll {
    Up,
    Down,
    Faster,
    Slower,
    Stop,
}

impl Scroll {
    /// The value of a `Scroll` action.
    pub fn word(self) -> &'static str {
        match self {
            Scroll::Up => "up",
            Scroll::Down => "down",
            Scroll::Faster => "faster",
            Scroll::Slower => "slower",
            Scroll::Stop => "stop",
        }
    }

    pub fn parse(word: &str) -> Option<Scroll> {
        [Scroll::Up, Scroll::Down, Scroll::Faster, Scroll::Slower, Scroll::Stop].into_iter().find(|s| s.word() == word)
    }
}

const START: [&str; 14] = [
    "keep scrolling", "keep on scrolling", "keep the screen scrolling", "keep my screen scrolling", "keep scrolling the screen", "keep scrolling my screen",
    "keep scrolling the page", "start scrolling", "continue scrolling", "scroll continuously", "auto scroll", "autoscroll", "scroll", "go on scrolling",
];
const UNTIL: [&str; 10] = [
    "until i tell you to stop", "until i say stop", "until i ask you to stop", "until i stop you", "until i say to stop", "till i tell you to stop",
    "till i say stop", "till i ask you to stop", "unless i tell you to stop", "until told to stop",
];

/// What was said about scrolling. `running`: it scrolls now, so "stop", "enough" or "faster" mean that.
pub fn said(text: &str, running: bool) -> Option<Scroll> {
    let phrase = normalize(text);
    if running {
        let words: Vec<&str> = phrase.split(' ').collect();
        let has = |w: &str| words.contains(&w);
        if words.len() <= 5 && (has("stop") || has("stopped") || has("enough") || has("cancel") || has("pause")) && !has("dont") && !has("don") {
            return Some(Scroll::Stop);
        }
        if words.len() <= 3 && (has("faster") || has("quicker")) {
            return Some(Scroll::Faster);
        }
        if words.len() <= 3 && (has("slower") || has("slowly")) {
            return Some(Scroll::Slower);
        }
    }
    let until = UNTIL.iter().find_map(|u| phrase.strip_suffix(u)).map(str::trim);
    let lead = until.unwrap_or(&phrase);
    let (lead, up) = match (lead.strip_suffix(" up"), lead.strip_suffix(" down")) {
        (Some(l), _) => (l, true),
        (_, Some(l)) => (l, false),
        _ => (lead, false),
    };
    // "scroll down" alone is one page; with "until I say stop" it goes on.
    (START.contains(&lead) && (lead != "scroll" || until.is_some())).then_some(if up { Scroll::Up } else { Scroll::Down })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_starts_only_when_asked_to_go_on() {
        for text in ["Keep scrolling until I tell you to stop.", "keep scrolling", "Scroll down until I say stop", "Please keep my screen scrolling", "start scrolling down"] {
            assert_eq!(said(text, false), Some(Scroll::Down), "{text}");
        }
        assert_eq!(said("keep scrolling up", false), Some(Scroll::Up));
        for text in ["scroll down", "scroll up", "scroll", "stop", "faster", "if I want my screen to keep scrolling it should", "keep scrolling and read it"] {
            assert_eq!(said(text, false), None, "{text}");
        }
    }

    #[test]
    fn while_it_runs_stop_and_speed_are_heard() {
        for text in ["Stop.", "stop scrolling", "okay stop now", "stop stop stop", "That's enough", "please stop it"] {
            assert_eq!(said(text, true), Some(Scroll::Stop), "{text}");
        }
        assert_eq!(said("a bit faster", true), Some(Scroll::Faster));
        assert_eq!(said("slower please", true), Some(Scroll::Slower));
        assert_eq!(said("don't stop", true), None);
        assert_eq!(said("we should stop at the shop on the way home", true), None);
        assert_eq!(said("keep scrolling up", true), Some(Scroll::Up));
    }

    #[test]
    fn a_word_reads_back() {
        for s in [Scroll::Up, Scroll::Down, Scroll::Faster, Scroll::Slower, Scroll::Stop] {
            assert_eq!(Scroll::parse(s.word()), Some(s));
        }
        assert_eq!(Scroll::parse("sideways"), None);
    }
}
