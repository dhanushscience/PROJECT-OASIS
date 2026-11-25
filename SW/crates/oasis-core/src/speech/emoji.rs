//! Emoji for dictation: a phrase lexicon (English and common Hinglish) decides, per sentence, which
//! emoji follow it. The words said are never changed. `apply` runs last in the pipeline; `spoken`
//! turns "heart emoji" into the emoji at every level, even Off.

use std::collections::HashMap;
use std::sync::OnceLock;

use super::style::Style;
#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

/// How many emoji dictation gets. Ordered: Off < Light < ... < Maniac.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(rename_all = "lowercase"))]
pub enum EmojiLevel {
    #[default]
    Off,
    Light,
    Balanced,
    Expressive,
    Maniac,
}

/// Optional emotion classifier: a sentence in, an emoji out, for sentences the lexicon missed.
pub type EmotionFn<'a> = &'a dyn Fn(&str) -> Option<&'static str>;

/// Terminals never get emoji; mail at most a light touch.
pub fn effective_level(level: EmojiLevel, style: Style) -> EmojiLevel {
    match style {
        Style::Exact => EmojiLevel::Off,
        Style::Mail => level.min(EmojiLevel::Light),
        _ => level,
    }
}

/// The built-in classifier (0.9 MB, GoEmotions, Apache 2.0), parsed once. None if the bytes are bad.
fn bundled() -> Option<&'static super::emotion::EmotionModel> {
    static MODEL: OnceLock<Option<super::emotion::EmotionModel>> = OnceLock::new();
    MODEL.get_or_init(|| super::emotion::EmotionModel::from_bytes(include_bytes!("../../assets/emotion.bin"))).as_ref()
}

pub fn apply(text: &str, level: EmojiLevel, style: Style) -> String {
    // Only Expressive and above ask the classifier, so lower levels never load it.
    let model = if effective_level(level, style) >= EmojiLevel::Expressive { bundled() } else { None };
    match model {
        Some(m) => apply_with(text, level, style, Some(&|s| m.classify(s))),
        None => apply_with(text, level, style, None),
    }
}

pub fn apply_with(text: &str, level: EmojiLevel, style: Style, emotion: Option<EmotionFn>) -> String {
    let level = effective_level(level, style);
    if level == EmojiLevel::Off || text.chars().any(is_emoji) {
        return text.to_string();
    }
    let per_sentence = match level {
        EmojiLevel::Expressive => 2,
        EmojiLevel::Maniac => 3,
        _ => 1,
    };
    let mut left_in_message = if level == EmojiLevel::Light { 1 } else { usize::MAX };
    let mut out = String::with_capacity(text.len() + 16);
    for (i, seg) in sentences(text).into_iter().enumerate() {
        let body = seg.trim_end();
        out.push_str(body);
        if !body.is_empty() && left_in_message > 0 {
            let mut found = find(body, level == EmojiLevel::Light);
            found.truncate(per_sentence.min(left_in_message));
            if found.is_empty() && level >= EmojiLevel::Expressive {
                found.extend(emotion.and_then(|f| f(body)));
                if found.is_empty() && level == EmojiLevel::Maniac {
                    found.push(NEUTRAL[i % NEUTRAL.len()]);
                }
            }
            if let Some(first) = found.first().copied() {
                if level == EmojiLevel::Maniac {
                    found.push(first);
                }
                left_in_message = left_in_message.saturating_sub(found.len());
                out.push(' ');
                out.extend(found);
            }
        }
        out.push_str(&seg[body.len()..]);
    }
    out
}

/// "heart emoji" -> the emoji, at every level. Dictation only; the caller skips code styles.
pub fn spoken(text: &str) -> String {
    if !text.to_ascii_lowercase().contains("emoji") {
        return text.to_string();
    }
    let toks = tokens(text);
    let (mut out, mut last, mut i) = (String::new(), 0, 0);
    while i < toks.len() {
        let hit = SPOKEN.iter().find(|(p, _)| fits(&toks, i, p));
        if let Some((p, e)) = hit {
            let n = p.split(' ').count();
            out.push_str(&text[last..toks[i].0]);
            out.push_str(e);
            last = toks[i + n - 1].1;
            i += n;
        } else {
            i += 1;
        }
    }
    out.push_str(&text[last..]);
    out
}

pub(super) fn is_emoji(c: char) -> bool {
    let u = c as u32;
    u >= 0x1F000 || (0x2600..=0x27BF).contains(&u) || c == '\u{2B50}'
}

/// Sentences with their trailing whitespace; a stop counts only before whitespace or the end.
fn sentences(text: &str) -> Vec<&str> {
    let b = text.as_bytes();
    let (mut out, mut start, mut i) = (Vec::new(), 0, 0);
    while i < b.len() {
        if matches!(b[i], b'.' | b'!' | b'?') && b.get(i + 1).is_none_or(|c| c.is_ascii_whitespace()) {
            let mut j = i + 1;
            while j < b.len() && b[j].is_ascii_whitespace() {
                j += 1;
            }
            out.push(&text[start..j]);
            start = j;
            i = j;
        } else {
            i += 1;
        }
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// (start, end, lowercase) of each word.
fn tokens(s: &str) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut from: Option<usize> = None;
    for (i, c) in s.char_indices().chain(std::iter::once((s.len(), ' '))) {
        let word = c.is_alphanumeric() || c == '\'';
        match (word, from) {
            (true, None) => from = Some(i),
            (false, Some(f)) => {
                out.push((f, i, s[f..i].to_lowercase()));
                from = None;
            }
            _ => {}
        }
    }
    out
}

fn fits(toks: &[(usize, usize, String)], at: usize, phrase: &str) -> bool {
    let mut n = 0;
    for (k, w) in phrase.split(' ').enumerate() {
        if toks.get(at + k).is_none_or(|t| t.2 != w) {
            return false;
        }
        n += 1;
    }
    n > 0
}

struct Entry {
    rest: Vec<&'static str>,
    emoji: &'static str,
    strong: bool,
}

/// Lexicon keyed by the first word of each phrase, built once.
fn lexicon() -> &'static HashMap<&'static str, Vec<Entry>> {
    static LEX: OnceLock<HashMap<&'static str, Vec<Entry>>> = OnceLock::new();
    LEX.get_or_init(|| {
        let mut m: HashMap<&'static str, Vec<Entry>> = HashMap::new();
        for (list, strong) in [(STRONG, true), (WEAK, false)] {
            for (phrase, emoji) in list {
                let mut w = phrase.split(' ');
                let first = w.next().unwrap_or("");
                m.entry(first).or_default().push(Entry { rest: w.collect(), emoji, strong });
            }
        }
        m
    })
}

/// Distinct emoji for one sentence, in the order said.
fn find(sentence: &str, strong_only: bool) -> Vec<&'static str> {
    let toks = tokens(sentence);
    let lex = lexicon();
    let mut out: Vec<&'static str> = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        for e in lex.get(t.2.as_str()).into_iter().flatten() {
            let ok = (e.strong || !strong_only)
                && e.rest.iter().enumerate().all(|(k, w)| toks.get(i + 1 + k).is_some_and(|x| x.2 == *w));
            if ok && !out.contains(&e.emoji) {
                out.push(e.emoji);
            }
        }
    }
    out
}

const NEUTRAL: [&str; 4] = ["✨", "😊", "👍", "🙌"];

/// Longest phrase first: the first fit wins.
const SPOKEN: [(&str, &str); 34] = [
    ("heart eyes emoji", "😍"), ("red heart emoji", "❤️"), ("heart emoji", "❤️"), ("smiley face emoji", "🙂"),
    ("smiley emoji", "🙂"), ("smile emoji", "😊"), ("thumbs up emoji", "👍"), ("thumbs down emoji", "👎"),
    ("laughing emoji", "😂"), ("crying emoji", "😢"), ("fire emoji", "🔥"), ("clapping emoji", "👏"),
    ("praying emoji", "🙏"), ("folded hands emoji", "🙏"), ("party emoji", "🎉"), ("sad emoji", "😞"),
    ("cool emoji", "😎"), ("wink emoji", "😉"), ("kiss emoji", "😘"), ("thinking emoji", "🤔"),
    ("eyes emoji", "👀"), ("cake emoji", "🎂"), ("star emoji", "⭐"), ("angry emoji", "😠"),
    ("okay emoji", "👌"), ("sparkles emoji", "✨"), ("rocket emoji", "🚀"), ("check mark emoji", "✅"),
    ("skull emoji", "💀"), ("sun emoji", "☀️"), ("moon emoji", "🌙"), ("pizza emoji", "🍕"),
    ("coffee emoji", "☕"), ("flower emoji", "🌸"),
];

/// Strong: unmistakable on their own. Light level uses only these.
const STRONG: &[(&str, &str)] = &[
    ("happy birthday", "🎂"), ("birthday", "🎂"), ("bday", "🎂"), ("janamdin", "🎂"), ("congratulations", "🎉"),
    ("congrats", "🎉"), ("mubarak", "🎉"), ("badhai", "🎉"), ("well done", "👏"), ("bravo", "👏"),
    ("thank you", "🙏"), ("thanks", "🙏"), ("thankyou", "🙏"), ("shukriya", "🙏"), ("dhanyavad", "🙏"),
    ("dhanyawad", "🙏"), ("shukria", "🙏"), ("haha", "😂"), ("hahaha", "😂"), ("lol", "😂"),
    ("lmao", "😂"), ("rofl", "🤣"), ("hehe", "😄"), ("love you", "❤️"), ("i love", "❤️"),
    ("pyaar", "❤️"), ("pyar", "❤️"), ("miss you", "🥺"), ("i miss", "🥺"), ("sorry", "😔"),
    ("maaf karna", "🙏"), ("maafi", "🙏"), ("apologies", "😔"), ("good morning", "☀️"), ("suprabhat", "☀️"),
    ("good night", "🌙"), ("goodnight", "🌙"), ("shubh ratri", "🌙"), ("sweet dreams", "😴"), ("good afternoon", "🌤️"),
    ("good evening", "🌆"), ("happy diwali", "🪔"), ("diwali", "🪔"), ("happy holi", "🎨"), ("holi", "🎨"),
    ("eid mubarak", "🌙"), ("merry christmas", "🎄"), ("christmas", "🎄"), ("happy new year", "🎊"), ("new year", "🎊"),
    ("happy anniversary", "💐"), ("anniversary", "💐"), ("happy valentines", "💘"), ("valentine", "💘"), ("raksha bandhan", "🧵"),
    ("rakhi", "🧵"), ("happy easter", "🐣"), ("halloween", "🎃"), ("get well soon", "💐"), ("feel better", "💐"),
    ("take care", "🤗"), ("hugs", "🤗"), ("hug", "🤗"), ("welcome", "🤗"), ("namaste", "🙏"),
    ("namaskar", "🙏"), ("pranam", "🙏"), ("god bless", "🙏"), ("bless you", "🙏"), ("prayers", "🙏"),
    ("rest in peace", "🕊️"), ("condolences", "🕊️"), ("rip", "🕊️"), ("hello", "👋"), ("hi there", "👋"),
    ("bye", "👋"), ("goodbye", "👋"), ("see you", "👋"), ("alvida", "👋"), ("cheers", "🥂"),
    ("party", "🎉"), ("celebrate", "🎉"), ("celebration", "🎉"), ("awesome", "🔥"), ("amazing", "🤩"),
    ("fantastic", "🤩"), ("wonderful", "🌟"), ("excellent", "👌"), ("perfect", "👌"), ("superb", "👌"),
    ("zabardast", "🔥"), ("jhakaas", "🔥"), ("mast", "😎"), ("bahut accha", "👍"), ("bahut acha", "👍"),
    ("bahut badiya", "👍"), ("badhiya", "👍"), ("waah", "👏"), ("wah", "👏"), ("kya baat", "👏"),
    ("shabash", "👏"), ("sahi hai", "👍"), ("great job", "👏"), ("good job", "👏"), ("nice work", "👏"),
    ("proud of you", "🥹"), ("so proud", "🥹"), ("crying", "😢"), ("cry", "😢"), ("tears", "😢"),
    ("rona", "😢"), ("heartbroken", "💔"), ("breakup", "💔"), ("angry", "😠"), ("furious", "😡"),
    ("gussa", "😠"), ("irritated", "😤"), ("annoyed", "😒"), ("wtf", "😳"), ("omg", "😱"),
    ("oh my god", "😱"), ("oh no", "😟"), ("yikes", "😬"), ("oops", "😅"), ("whoops", "😅"),
    ("yay", "🥳"), ("hooray", "🥳"), ("woohoo", "🥳"), ("yippee", "🥳"), ("finally", "😮‍💨"),
    ("phew", "😮‍💨"), ("wow", "😮"), ("whoa", "😮"), ("unbelievable", "😲"), ("shocked", "😲"),
    ("pizza", "🍕"), ("coffee", "☕"), ("chai", "☕"), ("burger", "🍔"), ("biryani", "🍛"),
    ("ice cream", "🍦"), ("lunch", "🍽️"), ("dinner", "🍽️"), ("khana", "🍽️"), ("cake", "🍰"),
    ("beer", "🍺"), ("rocket", "🚀"), ("launch", "🚀"), ("shipped", "🚀"), ("deployed", "🚀"),
    ("bug", "🐛"), ("fixed", "✅"), ("approved", "✅"), ("sunny", "☀️"), ("rain", "🌧️"),
    ("raining", "🌧️"), ("barish", "🌧️"), ("snow", "❄️"), ("cold", "🥶"), ("hot", "🥵"),
    ("sleepy", "😴"), ("tired", "😩"), ("thak gaya", "😩"), ("neend", "😴"), ("sick", "🤒"),
    ("fever", "🤒"), ("bimar", "🤒"), ("headache", "🤕"), ("hospital", "🏥"), ("doctor", "🩺"),
    ("flight", "✈️"), ("travel", "✈️"), ("vacation", "🏖️"), ("holiday", "🏖️"), ("beach", "🏖️"),
    ("wedding", "💍"), ("shaadi", "💍"), ("engaged", "💍"), ("baby", "👶"), ("newborn", "👶"),
    ("graduation", "🎓"), ("graduated", "🎓"), ("promotion", "🎉"), ("promoted", "🎉"), ("new job", "🎉"),
];

/// Weak: friendly hints, used from Balanced up.
const WEAK: &[(&str, &str)] = &[
    ("love", "❤️"), ("loved", "❤️"), ("loving", "❤️"), ("dil", "❤️"), ("heart", "❤️"),
    ("dear", "💛"), ("darling", "💕"), ("sweetheart", "💕"), ("jaan", "💕"), ("miss", "🥺"),
    ("please", "🙏"), ("pls", "🙏"), ("kindly", "🙏"), ("request", "🙏"), ("thank", "🙏"),
    ("grateful", "🙏"), ("appreciate", "🙏"), ("appreciated", "🙏"), ("blessed", "🙏"), ("ji", "🙏"),
    ("funny", "😂"), ("hilarious", "😂"), ("joke", "😂"), ("mazak", "😂"), ("laugh", "😂"),
    ("laughing", "😂"), ("smile", "😊"), ("happy", "😊"), ("glad", "😊"), ("khush", "😊"),
    ("khushi", "😊"), ("pleased", "😊"), ("delighted", "😄"), ("excited", "🤩"), ("thrilled", "🤩"),
    ("great", "👍"), ("good", "👍"), ("nice", "👍"), ("cool", "😎"), ("accha", "👍"),
    ("acha", "👍"), ("theek", "👍"), ("thik", "👍"), ("sure", "👍"), ("okay", "👌"),
    ("ok", "👌"), ("done", "✅"), ("yes", "✅"), ("haan", "✅"), ("agreed", "🤝"),
    ("deal", "🤝"), ("partner", "🤝"), ("together", "🤝"), ("welcome back", "🤗"), ("hey", "👋"),
    ("hi", "👋"), ("hii", "👋"), ("hiya", "👋"), ("sad", "😞"), ("upset", "😞"),
    ("unhappy", "😞"), ("disappointed", "😞"), ("udaas", "😞"), ("dukh", "😞"), ("depressed", "😔"),
    ("lonely", "😔"), ("alone", "😔"), ("unfortunately", "😔"), ("worried", "😟"), ("worry", "😟"),
    ("tension", "😟"), ("scared", "😨"), ("afraid", "😨"), ("nervous", "😬"), ("anxious", "😰"),
    ("stress", "😓"), ("stressed", "😓"), ("busy", "😓"), ("sorry to hear", "😔"), ("bad", "👎"),
    ("terrible", "😖"), ("awful", "😖"), ("horrible", "😖"), ("worst", "👎"), ("hate", "😤"),
    ("boring", "🥱"), ("bored", "🥱"), ("confused", "😕"), ("confusing", "😕"), ("hmm", "🤔"),
    ("think", "🤔"), ("thinking", "🤔"), ("wonder", "🤔"), ("maybe", "🤔"), ("perhaps", "🤔"),
    ("idea", "💡"), ("suggestion", "💡"), ("tip", "💡"), ("remember", "📌"), ("reminder", "⏰"),
    ("urgent", "🚨"), ("important", "❗"), ("warning", "⚠️"), ("careful", "⚠️"), ("alert", "🚨"),
    ("deadline", "⏰"), ("meeting", "📅"), ("call", "📞"), ("phone", "📱"), ("message", "💬"),
    ("email", "📧"), ("mail", "📧"), ("document", "📄"), ("file", "📎"), ("attached", "📎"),
    ("report", "📊"), ("data", "📊"), ("money", "💰"), ("paisa", "💰"), ("paise", "💰"),
    ("payment", "💸"), ("paid", "💸"), ("salary", "💰"), ("price", "💲"), ("cost", "💲"),
    ("free", "🆓"), ("gift", "🎁"), ("present", "🎁"), ("surprise", "🎁"), ("tohfa", "🎁"),
    ("win", "🏆"), ("won", "🏆"), ("winner", "🏆"), ("victory", "🏆"), ("champion", "🏆"),
    ("success", "🎯"), ("successful", "🎯"), ("goal", "🎯"), ("target", "🎯"), ("score", "🏏"),
    ("cricket", "🏏"), ("football", "⚽"), ("match", "🏏"), ("game", "🎮"), ("gaming", "🎮"),
    ("movie", "🎬"), ("film", "🎬"), ("music", "🎵"), ("song", "🎶"), ("gaana", "🎶"),
    ("dance", "💃"), ("sing", "🎤"), ("book", "📖"), ("read", "📖"), ("study", "📚"),
    ("exam", "📝"), ("test", "📝"), ("school", "🏫"), ("college", "🎓"), ("class", "📚"),
    ("work", "💼"), ("office", "💼"), ("job", "💼"), ("project", "🛠️"), ("code", "💻"),
    ("laptop", "💻"), ("computer", "💻"), ("car", "🚗"), ("drive", "🚗"), ("bike", "🏍️"),
    ("train", "🚆"), ("bus", "🚌"), ("home", "🏠"), ("ghar", "🏠"), ("house", "🏠"),
    ("mom", "👩"), ("mother", "👩"), ("maa", "👩"), ("dad", "👨"), ("father", "👨"),
    ("papa", "👨"), ("bhai", "🤜"), ("bro", "🤜"), ("yaar", "🤝"), ("dost", "🤝"),
    ("friend", "🤝"), ("friends", "🤝"), ("family", "👪"), ("kids", "🧒"), ("dog", "🐶"),
    ("cat", "🐱"), ("flowers", "💐"), ("flower", "🌸"), ("garden", "🌿"), ("sun", "☀️"),
    ("moon", "🌙"), ("star", "⭐"), ("stars", "✨"), ("magic", "✨"), ("shine", "✨"),
    ("beautiful", "😍"), ("gorgeous", "😍"), ("pretty", "😍"), ("khoobsurat", "😍"), ("cute", "🥰"),
    ("adorable", "🥰"), ("sweet", "🥰"), ("kiss", "😘"), ("crazy", "🤪"), ("pagal", "🤪"),
    ("mad", "🤪"), ("silly", "🤪"), ("wild", "🤪"), ("secret", "🤫"), ("shh", "🤫"),
    ("quiet", "🤫"), ("fast", "⚡"), ("quick", "⚡"), ("power", "⚡"), ("energy", "⚡"),
    ("strong", "💪"), ("strength", "💪"), ("gym", "🏋️"), ("workout", "🏋️"), ("health", "💪"),
    ("water", "💧"), ("time", "⏳"), ("wait", "⏳"), ("waiting", "⏳"), ("late", "⏰"),
    ("sorry for", "😔"), ("no problem", "👍"), ("no worries", "😌"), ("relax", "😌"), ("peace", "☮️"),
    ("calm", "😌"), ("chill", "😎"), ("enjoy", "😄"), ("fun", "🎉"), ("masti", "🎉"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use EmojiLevel::*;

    fn run(t: &str, l: EmojiLevel) -> String {
        apply(t, l, Style::Default)
    }

    #[test]
    fn off_changes_nothing() {
        assert_eq!(run("Happy birthday!", Off), "Happy birthday!");
    }

    #[test]
    fn light_is_one_per_message_strong_only() {
        assert_eq!(run("Happy birthday! Thank you so much.", Light), "Happy birthday! 🎂 Thank you so much.");
        assert_eq!(run("I love pizza.", Light), "I love pizza. ❤️");
        assert_eq!(run("That is good.", Light), "That is good.");
    }

    #[test]
    fn balanced_is_one_per_sentence() {
        assert_eq!(run("Happy birthday! Thank you so much.", Balanced), "Happy birthday! 🎂 Thank you so much. 🙏");
        assert_eq!(run("Thanks and sorry", Balanced), "Thanks and sorry 🙏");
    }

    #[test]
    fn the_bundled_classifier_loads() {
        assert!(bundled().is_some());
        // Must not panic or slow down on plain text at the top level.
        let _ = apply("the meeting moved to three", EmojiLevel::Maniac, Style::Message);
    }

    #[test]
    fn expressive_two_and_emotion_fallback() {
        assert_eq!(run("Thanks and sorry", Expressive), "Thanks and sorry 🙏😔");
        let f = |s: &str| s.contains("rough").then_some("😞");
        assert_eq!(apply_with("It was rough.", Expressive, Style::Default, Some(&f)), "It was rough. 😞");
        assert_eq!(apply_with("It was rough.", Balanced, Style::Default, Some(&f)), "It was rough.");
    }

    #[test]
    fn maniac_repeats_and_decorates() {
        assert_eq!(run("Happy birthday!", Maniac), "Happy birthday! 🎂😊🎂");
        assert_eq!(run("The file is here.", Maniac), "The file is here. 📎📎");
        assert_eq!(run("It is what it is.", Maniac), "It is what it is. ✨✨");
    }

    #[test]
    fn style_caps() {
        assert_eq!(effective_level(Maniac, Style::Exact), Off);
        assert_eq!(effective_level(Maniac, Style::Mail), Light);
        assert_eq!(effective_level(Balanced, Style::Message), Balanced);
        assert_eq!(apply("Thank you", Balanced, Style::Exact), "Thank you");
        assert_eq!(apply("Thank you. Sorry.", Maniac, Style::Mail), "Thank you. 🙏 Sorry.");
    }

    #[test]
    fn no_double_emoji_and_whole_words_only() {
        assert_eq!(run("Thank you 🙏 and happy birthday", Maniac), "Thank you 🙏 and happy birthday");
        assert_eq!(run("The birthdays list", Balanced), "The birthdays list");
    }

    #[test]
    fn hinglish() {
        assert_eq!(run("Shukriya yaar", Balanced), "Shukriya yaar 🙏");
        assert_eq!(run("Bahut accha kaam", Balanced), "Bahut accha kaam 👍");
        assert_eq!(run("Eid mubarak!", Balanced), "Eid mubarak! 🌙");
    }

    #[test]
    fn spoken_commands() {
        assert_eq!(spoken("great work heart emoji"), "great work ❤️");
        assert_eq!(spoken("Thumbs up emoji, see you"), "👍, see you");
        assert_eq!(spoken("no commands here"), "no commands here");
    }

    #[test]
    fn pipeline_keeps_emoji_unpunctuated_and_readable() {
        use crate::speech::{pipeline, CleanupContext, CleanupRequest};
        let go = |raw: &str, style: Style, level: EmojiLevel| {
            let mut c = CleanupContext::dictate(true);
            c.style = style;
            c.emoji_level = level;
            pipeline::run(&CleanupRequest::new(raw, c)).corrected_text
        };
        for style in [Style::Default, Style::Message] {
            assert_eq!(go("great work heart emoji", style, Off), "Great work ❤️");
        }
        assert_eq!(go("happy birthday", Style::Message, Maniac), "Happy birthday 🎂😊🎂");
        assert_eq!(go("Happy birthday!", Style::Default, Maniac), "Happy birthday! 🎂😊🎂");
    }

    #[test]
    fn fast_enough() {
        let text = "Happy birthday to you my friend, I hope the day is wonderful. Thank you so much for the help yesterday. "
            .repeat(10);
        assert!(text.split_whitespace().count() >= 200);
        run(&text, Maniac); // builds the lexicon
        let t = std::time::Instant::now();
        let out = run(&text, Maniac);
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        println!("emoji apply, 200 words, Maniac: {ms:.3} ms");
        assert!(ms < 5.0 && out.contains('🎂'));
    }
}
