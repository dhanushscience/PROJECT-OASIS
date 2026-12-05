//! Shared tokenization for cleanup. Port of `TranscriptText.cs` (the parts cleanup uses).

pub(crate) fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '\'' || c == '%'
}

/// Words only: runs of letters, digits, `'` and `%`.
pub fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in text.trim().chars() {
        if is_word_char(c) {
            cur.push(c);
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Whitespace-separated tokens with punctuation still attached ("Kee-cadd," is one token).
pub fn tokens(text: &str) -> Vec<String> {
    collapse_whitespace(text).split(' ').filter(|t| !t.is_empty()).map(str::to_string).collect()
}

/// Comparison key: the token's word characters, lower-cased. Empty for pure punctuation.
pub fn token_key(token: &str) -> String {
    key_chars(token).collect()
}

fn key_chars(token: &str) -> impl Iterator<Item = char> + '_ {
    token.chars().filter(|c| is_word_char(*c)).flat_map(char::to_lowercase)
}

/// `token_key(token) == key`, without building the key: the matching loops ask this for every word
/// against every command and filler (audit #15).
pub fn key_eq(token: &str, key: &str) -> bool {
    key_chars(token).eq(key.chars())
}

/// `token_key(a) == token_key(b)`, without building either.
pub fn same_key(a: &str, b: &str) -> bool {
    key_chars(a).eq(key_chars(b))
}

/// Punctuation after the last word character: "no," → ",", "right?" → "?".
pub fn trailing_punctuation(token: &str) -> &str {
    let end = token.char_indices().rev().find(|(_, c)| is_word_char(*c)).map_or(0, |(i, c)| i + c.len_utf8());
    &token[end..]
}

/// Replace a token's trailing punctuation, keeping its word characters as written.
pub fn with_trailing_punctuation(token: &str, punctuation: &str) -> String {
    let keep = token.len() - trailing_punctuation(token).len();
    format!("{}{}", &token[..keep], punctuation)
}

/// True when the token closes a sentence: "done.", "right?". The full stop of an abbreviation
/// ("p.m.", "e.g.", "I.T.") belongs to the word and does not count.
pub fn ends_sentence(token: &str) -> bool {
    let trail = trailing_punctuation(token);
    if trail.contains(['!', '?']) {
        return true;
    }
    if !trail.contains('.') {
        return false;
    }
    let word = &token[..token.len() - trail.len()];
    !word.contains('.') || word.chars().any(|c| c.is_ascii_digit())
}

/// Trim, join runs of whitespace to one space, and drop a space before closing punctuation.
pub fn collapse_whitespace(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pending = false;
    let mut started = false;
    for c in text.trim().chars() {
        if c.is_whitespace() {
            pending = started;
            continue;
        }
        if pending && !is_punctuation_attach(c) {
            out.push(' ');
        }
        pending = false;
        started = true;
        out.push(c);
    }
    out
}

/// Lower-case for matching. Falls back to ASCII-only folding when full lower-casing would change
/// the byte length, so offsets found in the folded copy stay valid in the original.
pub fn fold_case(text: &str) -> String {
    let lower = text.to_lowercase();
    if lower.len() == text.len() { lower } else { text.to_ascii_lowercase() }
}

/// [`collapse_whitespace`] per line, for text that layout already broke into lines. Blank lines
/// survive one at a time (a paragraph break).
pub fn collapse_whitespace_keep_lines(text: &str) -> String {
    if text.trim().is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(text.len());
    let mut blank = false;
    for line in text.split('\n') {
        let collapsed = collapse_whitespace(line);
        if collapsed.is_empty() {
            blank = !out.is_empty();
            continue;
        }
        if !out.is_empty() {
            out.push_str(if blank { "\n\n" } else { "\n" });
        }
        out.push_str(&collapsed);
        blank = false;
    }
    out
}

fn is_punctuation_attach(c: char) -> bool {
    matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '\'')
}

/// A token without the punctuation around it.
fn bare(token: &str) -> &str {
    token.trim_matches(|c: char| !c.is_alphanumeric())
}

/// Words that keep their capital in the middle of a sentence.
const CAPITAL_WORDS: [&str; 19] = [
    "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday", "january", "february", "march",
    "april", "june", "july", "august", "september", "october", "november", "december", "oasis",
];

/// The pieces of one dictation as one text. The speech model writes every piece as if it stood
/// alone, so a pause in the middle of a sentence left "…it is Pasting even…" and "…providing me. a
/// good output": after a closing mark the next piece starts with a capital; with none, its capital
/// goes. A piece after a long pause (`paragraphs`: its opening words) starts a new sentence.
/// A name keeps its capital: a word of the Dictionary (`names`, lower case), or one the speech
/// model wrote with a capital in the middle of a sentence anywhere in this dictation.
// shortcut: a name said only once, right after a pause in mid-sentence, and not in the Dictionary
// still loses its capital; add it to the Dictionary.
pub fn join_dictation_pieces(pieces: &[String], paragraphs: &[String], names: &[String]) -> String {
    let mut names: Vec<String> = names.to_vec();
    for piece in pieces {
        let tokens: Vec<&str> = piece.split_whitespace().collect();
        for pair in tokens.windows(2) {
            if !pair[0].ends_with(['.', '!', '?']) && bare(pair[1]).starts_with(char::is_uppercase) {
                names.push(bare(pair[1]).to_lowercase());
            }
        }
    }
    let mut out = String::new();
    for piece in pieces.iter().map(|p| p.trim()).filter(|p| !p.is_empty()) {
        if out.is_empty() {
            out.push_str(piece);
            continue;
        }
        let opens_paragraph = paragraphs.iter().any(|o| !o.is_empty() && piece.starts_with(o.as_str()));
        if !out.ends_with(['.', '!', '?']) && opens_paragraph {
            out.truncate(out.trim_end_matches(',').len());
            out.push('.');
        }
        let word: String = piece.chars().take_while(|c| c.is_alphanumeric() || *c == '\'').collect();
        // A full stop at a pause cut that English cannot have is the model's false stop: drop it so the
        // piece below is lowercased like any mid-sentence piece. Never after a word no sentence ends on
        // ("the.", "where."); after one few end on, before a function word ("to. Use"); before a word
        // that only continues ("so that", "than", "with"). Replayed on recordings: `replay_pauses` example.
        // shortcut: fixed word lists, no grammar; a rare real "…to. Use…" or "…. With that, …" loses its stop.
        const NEVER_LAST: [&str; 13] = ["the", "an", "and", "or", "of", "my", "your", "our", "their", "because", "than", "which", "where"];
        const RARELY_LAST: [&str; 13] = ["to", "a", "but", "so", "that", "with", "for", "in", "on", "at", "by", "if", "into"];
        const OPENERS: [&str; 12] = ["and", "so", "use", "when", "the", "but", "or", "then", "if", "because", "it", "this"];
        let next = word.to_lowercase();
        let last = out.split_whitespace().last().map(|w| bare(w).to_lowercase()).unwrap_or_default();
        let continues = ["than", "with", "into"].contains(&next.as_str())
            || (next == "so" && piece.split_whitespace().nth(1).is_some_and(|w| bare(w).eq_ignore_ascii_case("that")));
        if out.ends_with('.') && !out.ends_with("..") && !opens_paragraph
            && (NEVER_LAST.contains(&last.as_str()) || (RARELY_LAST.contains(&last.as_str()) && OPENERS.contains(&next.as_str())) || continues)
        {
            out.pop();
        }
        let keeps = word == "I" || word.starts_with("I'") || word.chars().skip(1).any(|c| c.is_uppercase() || c.is_ascii_digit()) || CAPITAL_WORDS.contains(&word.to_lowercase().as_str()) || names.contains(&word.to_lowercase());
        let mut chars = piece.chars();
        let first = chars.next().unwrap_or(' ');
        let ended = out.ends_with(['.', '!', '?']);
        out.push(' ');
        if ended {
            out.extend(first.to_uppercase());
        } else if keeps {
            out.push(first);
        } else {
            out.extend(first.to_lowercase());
        }
        out.push_str(chars.as_str());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitespace_collapses_and_punctuation_attaches() {
        assert_eq!(collapse_whitespace("  hello   world ,  ok "), "hello world, ok");
        assert_eq!(collapse_whitespace("   "), "");
    }

    #[test]
    fn token_helpers() {
        assert_eq!(tokens("Kee-cadd, right?"), vec!["Kee-cadd,", "right?"]);
        assert_eq!(token_key("Don't,"), "don't");
        assert_eq!(token_key("..."), "");
        assert_eq!(trailing_punctuation("no,"), ",");
        assert_eq!(trailing_punctuation("no"), "");
        assert_eq!(with_trailing_punctuation("no,", "."), "no.");
        assert_eq!(words("Hi, it's 50% off"), vec!["Hi", "it's", "50%", "off"]);
    }

    #[test]
    fn dictation_pieces_are_joined_with_the_casing_of_one_text() {
        let join_named = |pieces: &[&str], paragraphs: &[&str], names: &[&str]| {
            let owned = |list: &[&str]| list.iter().map(|p| p.to_string()).collect::<Vec<_>>();
            join_dictation_pieces(&owned(pieces), &owned(paragraphs), &owned(names))
        };
        let join = |pieces: &[&str], paragraphs: &[&str]| join_named(pieces, paragraphs, &[]);
        assert_eq!(join_named(&["then I asked", "Shashank about the board"], &[], &["shashank"]), "then I asked Shashank about the board", "a Dictionary name");
        assert_eq!(join(&["I met John today and", "John said", "Nothing is ready"], &[]), "I met John today and John said nothing is ready", "a name seen in mid-sentence");
        assert_eq!(join(&["S1 mini is not providing me.", "a good output."], &[]), "S1 mini is not providing me. A good output.");
        assert_eq!(join(&["like it is", "Pasting even if there is no window"], &[]), "like it is pasting even if there is no window");
        assert_eq!(join(&["when user ask to save the layout,", "It should also show"], &[]), "when user ask to save the layout, it should also show");
        assert_eq!(join(&["and then", "I'll call him on", "Monday with the", "KiCad files"], &[]), "and then I'll call him on Monday with the KiCad files");
        assert_eq!(join(&["It is showing now", "But when it was saved it was not."], &["But when it"]), "It is showing now. But when it was saved it was not.");
        assert_eq!(join(&["I know how to.", "Use this tool"], &[]), "I know how to use this tool", "false stop after a dangling word");
        assert_eq!(join(&["we need the.", "And then the board"], &[]), "we need the and then the board");
        assert_eq!(join(&["It works.", "Use this tool"], &[]), "It works. Use this tool", "a real stop stays");
        // False stops seen in the replay of recorded dictation at 850 ms / 5 s and 400 ms / 3 s.
        assert_eq!(join(&["a voice section where.", "If the user is"], &[]), "a voice section where if the user is");
        assert_eq!(join(&["put in casual mode and.", "In that, user can"], &[]), "put in casual mode and in that, user can");
        assert_eq!(join(&["deploy Sonnet agents.", "So that it completes the work"], &[]), "deploy Sonnet agents so that it completes the work");
        assert_eq!(join(&["for closing pop-up.", "With the Mr. Science"], &[]), "for closing pop-up with the Mr. Science");
        for real in [["I don't want to.", "Maybe later."], ["We have two options.", "Which one is better?"], ["It is done.", "So we ship."], ["The board works.", "The battery is new."]] {
            assert_eq!(join(&real, &[]), real.join(" "), "a real sentence end stays");
        }
        assert_eq!(join(&["we need the.", "With the board"], &["With the"]), "we need the. With the board", "a long pause is a real break");
        assert_eq!(join(&["Is it done?", "Yes."], &[]), "Is it done? Yes.");
        assert_eq!(join(&["One piece only."], &[]), "One piece only.");
        // A 30 s decode cut (`audio::decode_cut`) in mid-sentence.
        assert_eq!(join(&["then we check the.", "Board and the battery."], &[]), "then we check the board and the battery.");
    }
}
