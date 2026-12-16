//! A spoken answer to the question OASIS has open ("Send it?", "Run …?", "Did you mean …?"). In live
//! mode (owner 2026-12-16) the pad's buttons end or cancel the recording, so the answer is said. Only
//! the whole phrase counts: "run the tests" is a request, never a "run".

/// What a spoken answer says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// Go ahead: run it, send it.
    Yes,
    /// Type the words instead (a "not sure" question).
    Type,
    No,
}

const YES: [&str; 14] = ["run", "run it", "yes", "yeah", "yep", "yes please", "send", "send it", "ok", "okay", "go", "go ahead", "do it", "confirm"];
const TYPE: [&str; 3] = ["type", "type it", "type that"];
const NO: [&str; 10] = ["cancel", "no", "nope", "stop", "don't", "dont", "do not", "leave it", "never mind", "cancel it"];

/// The answer `said` gives, when the whole phrase is one.
pub fn answer(said: &str) -> Option<Answer> {
    let words: Vec<String> = said
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'').to_lowercase())
        .filter(|w| !w.is_empty() && !matches!(w.as_str(), "um" | "uh" | "please" | "oasis"))
        .collect();
    let phrase = words.join(" ");
    if YES.contains(&phrase.as_str()) {
        Some(Answer::Yes)
    } else if TYPE.contains(&phrase.as_str()) {
        Some(Answer::Type)
    } else if NO.contains(&phrase.as_str()) {
        Some(Answer::No)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_whole_answer_counts() {
        assert_eq!(answer("Run."), Some(Answer::Yes));
        assert_eq!(answer("Send it, please."), Some(Answer::Yes));
        assert_eq!(answer("Uh, yes."), Some(Answer::Yes));
        assert_eq!(answer("Cancel."), Some(Answer::No));
        assert_eq!(answer("No"), Some(Answer::No));
        assert_eq!(answer("Type it."), Some(Answer::Type));
        assert_eq!(answer("Run the tests"), None);
        assert_eq!(answer("Send a message to Kaver"), None);
        assert_eq!(answer("Open Chrome"), None);
    }
}
