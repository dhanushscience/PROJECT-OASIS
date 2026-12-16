//! What OASIS learns from the user's answers to "command or text?" (`docs/VOICE_INTENT.md` §5).
//!
//! Three pieces, all pure; the engine feeds them and saves [`Learned`] (oasis-platform signs it):
//!
//! 1. **Phrase memory**: an answer is kept against a pattern ("set volume to <N>") in a
//!    [`Context`]; after [`ANSWERS_TO_DECIDE`] answers the same way it is decided without asking,
//!    and an opposite answer puts it back to asking.
//! 2. **Weights**: an online logistic step on [`intent::features`](super::intent::features),
//!    `w ← w + η · strength · (label − p) · x`, plus one bias per context. Each step also pulls the
//!    weights a little back toward the hand-set ones (old habits fade), and they never leave a band
//!    around them.
//! 3. **Ask zone**: ask only when the call is close (its margin over the bar is inside the zone).
//!    It starts narrow, narrows when the guess was right, widens when it was wrong, bounded. Plus
//!    the rate limits of §3.1: one question a minute, never the same question again soon.
//!
//! Safety tiers stay outside learning (I5): the safety weight is fixed, and the phrase memory never
//! decides for a phrase that is not [`SafetyTier::Safe`]; those keep going through the pad check.

use super::intent::{Features, Weights, DEFAULT_WEIGHTS, N_FEATURES, RISKY};
use super::safety::SafetyTier;
use super::text::normalize;
use crate::speech::numbers::is_number_word;

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

/// Longest phrase kept as a pattern: short commands only, never dictated sentences.
pub const MAX_PATTERN_WORDS: usize = 8;
/// Answers the same way, in a row, before a pattern is decided without asking.
pub const ANSWERS_TO_DECIDE: u32 = 2;
/// Learning rate of the weight step.
pub const ETA: f64 = 0.1;
/// How far a learned weight may move from its hand-set value.
pub const BAND: f64 = 1.5;
/// Each step keeps this share of the distance from the hand-set weights (the rest fades).
pub const KEEP: f64 = 0.99;
/// At most one question in this many milliseconds.
pub const QUESTION_GAP_MS: u64 = 60_000;
/// The same pattern in the same context is not asked again for this long.
pub const SAME_QUESTION_GAP_MS: u64 = 30 * 60_000;

/// Where the words would land if typed. Learned separately: "next" in a chat is text, on the
/// desktop a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub enum Context {
    /// No text field has focus.
    Desktop,
    Chat,
    Mail,
    Editor,
    Browser,
    Other,
}

const CONTEXTS: usize = 6;

/// The context from the app in front (its process name, with or without `.exe`) and whether a
/// text field has focus.
pub fn context_of(process: &str, in_text_field: bool) -> Context {
    if !in_text_field {
        return Context::Desktop;
    }
    let p = process.to_lowercase();
    let p = p.strip_suffix(".exe").unwrap_or(&p);
    let any = |names: &[&str]| names.contains(&p);
    if any(&["whatsapp", "whatsapp.root", "telegram", "discord", "slack", "teams", "ms-teams", "signal", "messenger", "skype"]) {
        Context::Chat
    } else if any(&["outlook", "olk", "thunderbird", "hxoutlook", "mailbird"]) {
        Context::Mail
    } else if any(&["notepad", "notepad++", "code", "cursor", "winword", "wordpad", "sublime_text", "obsidian", "onenote", "devenv", "idea64", "notion"]) {
        Context::Editor
    } else if any(&["chrome", "msedge", "firefox", "brave", "opera", "vivaldi", "arc", "iexplore"]) {
        Context::Browser
    } else {
        Context::Other
    }
}

/// What the user meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub enum Label {
    Command,
    Text,
}

/// How an answer was given (§5.4); the label comes with it from the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    /// Picked in the three-choice question, or "Run it instead": certain.
    Choice,
    /// Typed text deleted or undone within ~5 s: probably meant a command.
    DeletedAfterTyping,
    /// A command undone at once: probably meant text.
    UndoneCommand,
    /// The same thing said again within a few seconds: the first guess was wrong.
    SaidAgain,
    /// Cancel or timeout: says nothing.
    CancelOrTimeout,
}

impl Signal {
    pub fn strength(self) -> f64 {
        match self {
            Signal::Choice => 1.0,
            Signal::DeletedAfterTyping | Signal::UndoneCommand => 0.5,
            Signal::SaidAgain => 0.25,
            Signal::CancelOrTimeout => 0.0,
        }
    }
}

/// The pattern of a short command-like phrase: numbers → `<N>`, app names → `<APP>`, site names →
/// `<SITE>` (names up to four words, longest first; apps before sites). `None` for anything longer
/// than [`MAX_PATTERN_WORDS`] words, more than one sentence, or empty: those are never stored.
pub fn pattern(said: &str, is_app: &dyn Fn(&str) -> bool, is_site: &dyn Fn(&str) -> bool) -> Option<String> {
    let body = said.trim().trim_end_matches(['.', '!', '?']);
    if [". ", "? ", "! "].iter().any(|stop| body.contains(stop)) {
        return None;
    }
    let normalized = normalize(body);
    let words: Vec<&str> = normalized.split(' ').filter(|w| !w.is_empty()).collect();
    if words.is_empty() || words.len() > MAX_PATTERN_WORDS {
        return None;
    }
    let is_number = |w: &str| w.chars().any(|c| c.is_ascii_digit()) || w.split('-').all(is_number_word);
    let mut out: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let name = (1..=4.min(words.len() - i)).rev().find_map(|n| {
            let span = words[i..i + n].join(" ");
            // A command word is never part of a name: "open task manager" is "open <APP>", not
            // one "<APP>" (an app lookup finds Task Manager for the whole phrase).
            if n > 1 && super::classifier::looks_like_command(&span) {
                return None;
            }
            let tag = if is_app(&span) {
                "<APP>"
            } else if is_site(&span) {
                "<SITE>"
            } else {
                return None;
            };
            Some((n, tag))
        });
        let (n, token) = match name {
            Some(found) => found,
            None if is_number(words[i]) => (1, "<N>"),
            None => (1, words[i]),
        };
        // "seventy five" is one number; "50 percent" is the same command as "50%".
        let repeat = out.last() == Some(&"<N>") && (token == "<N>" || token == "percent");
        if !repeat {
            out.push(token);
        }
        i += n;
    }
    Some(out.join(" "))
}

/// One remembered pattern in one context.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct Entry {
    pub pattern: String,
    pub context: Context,
    /// The latest answer.
    pub label: Label,
    /// Answers in a row the same way as `label`.
    pub count: u32,
}

impl Entry {
    /// Decided without asking.
    pub fn decided(&self) -> bool {
        self.count >= ANSWERS_TO_DECIDE
    }
}

/// When to ask: the call's margin over its bar (`Verdict::margin`) is between `low` (≤ 0) and
/// `high` (≥ 0). Each side stays between [`AskZone::MIN`] and [`AskZone::MAX`] wide.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct AskZone {
    pub low: f64,
    pub high: f64,
}

impl AskZone {
    /// Narrow at the start: only truly close calls are asked.
    pub const START: f64 = 0.05;
    pub const MIN: f64 = 0.02;
    pub const MAX: f64 = 0.2;
    const NARROW: f64 = 0.005;
    const WIDEN: f64 = 0.02;

    pub fn contains(&self, margin: f64) -> bool {
        (self.low..=self.high).contains(&margin)
    }

    /// After an answer: narrower when OASIS's guess was what the user picked, wider when not.
    pub fn answered(&mut self, guess_was_right: bool) {
        let step = if guess_was_right { -Self::NARROW } else { Self::WIDEN };
        self.low = -(-self.low + step).clamp(Self::MIN, Self::MAX);
        self.high = (self.high + step).clamp(Self::MIN, Self::MAX);
    }
}

impl Default for AskZone {
    fn default() -> AskZone {
        AskZone { low: -Self::START, high: Self::START }
    }
}

/// Everything learned, as saved in `intent_learning.json`.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct Learned {
    weights: Weights,
    /// Extra log-odds per [`Context`], in declaration order.
    context_bias: [f64; CONTEXTS],
    pub zone: AskZone,
    entries: Vec<Entry>,
    /// When questions were asked: not saved, a restart may ask again.
    #[cfg_attr(feature = "serde", serde(skip))]
    asked: Vec<(String, Context, u64)>,
}

impl Default for Learned {
    fn default() -> Learned {
        Learned { weights: DEFAULT_WEIGHTS, context_bias: [0.0; CONTEXTS], zone: AskZone::default(), entries: Vec::new(), asked: Vec::new() }
    }
}

fn sigmoid(logit: f64) -> f64 {
    1.0 / (1.0 + (-logit).exp())
}

impl Learned {
    /// The weights to judge with in `context` (pass to `intent::judge_with`). Always inside the
    /// band, with the safety weight fixed, whatever the file said.
    pub fn weights_for(&self, context: Context) -> Weights {
        let mut w = DEFAULT_WEIGHTS;
        for (i, w) in w.iter_mut().enumerate() {
            if i != RISKY {
                let learned = if self.weights[i].is_finite() { self.weights[i] } else { *w };
                *w = learned.clamp(*w - BAND, *w + BAND);
            }
        }
        let bias = self.context_bias[context as usize];
        w[0] += if bias.is_finite() { bias.clamp(-BAND, BAND) } else { 0.0 };
        w
    }

    /// p(command) with the learned weights, without the editing-key rule of `judge_with`.
    pub fn p_command(&self, x: &Features, context: Context) -> f64 {
        sigmoid(x.iter().zip(self.weights_for(context)).fold(0.0, |sum, (x, w)| sum + w * x))
    }

    /// What the phrase memory says for this pattern here, if decided. `None` for anything not
    /// safe: risky actions always take the normal path and its pad check.
    pub fn remembered(&self, pattern: &str, context: Context, tier: SafetyTier) -> Option<Label> {
        let entry = self.entries.iter().find(|e| e.pattern == pattern && e.context == context)?;
        (tier == SafetyTier::Safe && entry.decided()).then_some(entry.label)
    }

    /// Learn from one answer. `x` are the features the call was made on, `pattern` the phrase's
    /// [`pattern`] (`None`: only the weights learn). Only a [`Signal::Choice`] goes into the
    /// phrase memory; a zero-strength signal changes nothing.
    pub fn answer(&mut self, pattern: Option<&str>, context: Context, x: &Features, label: Label, signal: Signal) {
        let strength = signal.strength();
        if strength <= 0.0 {
            return;
        }
        let y = if label == Label::Command { 1.0 } else { 0.0 };
        let step = ETA * strength * (y - self.p_command(x, context));
        for i in (0..N_FEATURES).filter(|&i| i != RISKY) {
            let start = DEFAULT_WEIGHTS[i];
            let moved = self.weights[i] + step * x[i];
            self.weights[i] = (start + KEEP * (moved - start)).clamp(start - BAND, start + BAND);
        }
        let bias = &mut self.context_bias[context as usize];
        *bias = (KEEP * (*bias + step)).clamp(-BAND, BAND);

        let Some(pattern) = pattern.filter(|_| signal == Signal::Choice) else { return };
        match self.entries.iter_mut().find(|e| e.pattern == pattern && e.context == context) {
            Some(e) if e.label == label => e.count += 1,
            // The opposite answer: back to asking.
            Some(e) => {
                e.label = label;
                e.count = 1;
            }
            None => self.entries.push(Entry { pattern: pattern.into(), context, label, count: 1 }),
        }
    }

    /// Whether a question may be asked now (`now_ms`: any steady clock in milliseconds): none in the
    /// last minute, and not this pattern in this context recently.
    pub fn may_ask(&self, pattern: &str, context: Context, now_ms: u64) -> bool {
        self.asked.iter().all(|(p, c, at)| {
            let ago = now_ms.saturating_sub(*at);
            ago >= QUESTION_GAP_MS && (ago >= SAME_QUESTION_GAP_MS || p != pattern || *c != context)
        })
    }

    /// A question was asked.
    pub fn asked(&mut self, pattern: &str, context: Context, now_ms: u64) {
        self.asked.retain(|(_, _, at)| now_ms.saturating_sub(*at) < SAME_QUESTION_GAP_MS);
        self.asked.push((pattern.into(), context, now_ms));
    }

    /// What was learned, for Insights.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Forget one entry. `false` if there was none.
    pub fn forget(&mut self, pattern: &str, context: Context) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| !(e.pattern == pattern && e.context == context));
        self.entries.len() != before
    }

    /// Forget everything: back to the hand-set weights and the narrow zone.
    pub fn reset(&mut self) {
        *self = Learned::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none(_: &str) -> bool {
        false
    }
    fn app(s: &str) -> bool {
        ["chrome", "apple music", "notepad"].contains(&s)
    }
    fn site(s: &str) -> bool {
        ["youtube", "chrome"].contains(&s)
    }

    #[test]
    fn patterns_hide_numbers_apps_and_sites() {
        let p = |s: &str| pattern(s, &app, &site);
        assert_eq!(p("Set volume to 75").as_deref(), Some("set volume to <N>"));
        assert_eq!(p("set volume to seventy five").as_deref(), Some("set volume to <N>"));
        assert_eq!(p("Volume fifty percent.").as_deref(), Some("volume <N>"));
        assert_eq!(p("volume 50%").as_deref(), Some("volume <N>"));
        assert_eq!(p("Open Apple Music.").as_deref(), Some("open <APP>"));
        assert_eq!(p("open chrome").as_deref(), Some("open <APP>"), "apps before sites");
        assert_eq!(p("Open YouTube in Chrome").as_deref(), Some("open <SITE> in <APP>"));
        assert_eq!(p("timer twenty-five minutes").as_deref(), Some("timer <N> minutes"));
        assert_eq!(p("Next.").as_deref(), Some("next"));
        // An app lookup that finds an app for the whole phrase (as the PC's does) keeps the verb.
        let fuzzy = |s: &str| s.contains("task manager") || s.contains("whatsapp");
        assert_eq!(pattern("Open Task Manager.", &fuzzy, &site).as_deref(), Some("open <APP>"));
        assert_eq!(pattern("Open WhatsApp.", &fuzzy, &site).as_deref(), Some("open <APP>"));
    }

    #[test]
    fn sentences_and_long_phrases_are_never_patterns() {
        assert_eq!(pattern("Open the pull request. Then tell me what the tests say.", &none, &none), None);
        assert_eq!(pattern("Open Chrome and check whether the login works on staging", &none, &none), None);
        assert_eq!(pattern("  ", &none, &none), None);
        assert!(pattern("one two three four five six seven eight", &none, &none).is_some());
    }

    #[test]
    fn contexts_come_from_the_app_and_the_field() {
        assert_eq!(context_of("WhatsApp.exe", false), Context::Desktop);
        assert_eq!(context_of("WhatsApp.exe", true), Context::Chat);
        assert_eq!(context_of("OUTLOOK.EXE", true), Context::Mail);
        assert_eq!(context_of("Code", true), Context::Editor);
        assert_eq!(context_of("chrome", true), Context::Browser);
        assert_eq!(context_of("kicad", true), Context::Other);
    }

    const X: Features = [1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 3.0, 0.0];

    #[test]
    fn two_answers_learn_and_an_opposite_one_asks_again() {
        let mut l = Learned::default();
        let (pat, ctx) = ("set volume to <N>", Context::Chat);
        l.answer(Some(pat), ctx, &X, Label::Command, Signal::Choice);
        assert_eq!(l.remembered(pat, ctx, SafetyTier::Safe), None, "one answer is not enough");
        l.answer(Some(pat), ctx, &X, Label::Command, Signal::Choice);
        assert_eq!(l.remembered(pat, ctx, SafetyTier::Safe), Some(Label::Command));
        assert_eq!(l.remembered(pat, Context::Mail, SafetyTier::Safe), None, "per context");
        l.answer(Some(pat), ctx, &X, Label::Text, Signal::Choice);
        assert_eq!(l.remembered(pat, ctx, SafetyTier::Safe), None, "back to asking");
        l.answer(Some(pat), ctx, &X, Label::Text, Signal::Choice);
        assert_eq!(l.remembered(pat, ctx, SafetyTier::Safe), Some(Label::Text));
    }

    #[test]
    fn weak_signals_teach_the_weights_but_not_the_memory() {
        let mut l = Learned::default();
        for _ in 0..3 {
            l.answer(Some("next"), Context::Chat, &X, Label::Text, Signal::DeletedAfterTyping);
        }
        assert!(l.entries().is_empty());
        assert!(l.p_command(&X, Context::Chat) < Learned::default().p_command(&X, Context::Chat));
        let before = l.clone();
        l.answer(Some("next"), Context::Chat, &X, Label::Command, Signal::CancelOrTimeout);
        assert_eq!(l, before, "cancel says nothing");
    }

    #[test]
    fn learning_never_decides_a_risky_action() {
        let mut l = Learned::default();
        let mut risky = X;
        risky[RISKY] = 1.0;
        for _ in 0..500 {
            l.answer(Some("close <APP>"), Context::Desktop, &risky, Label::Command, Signal::Choice);
        }
        assert_eq!(l.remembered("close <APP>", Context::Desktop, SafetyTier::Caution), None);
        assert_eq!(l.remembered("close <APP>", Context::Desktop, SafetyTier::Blocked), None);
        assert_eq!(l.weights_for(Context::Desktop)[RISKY], DEFAULT_WEIGHTS[RISKY]);
    }

    #[test]
    fn weights_stay_inside_the_band_and_default_is_the_hand_set_judge() {
        assert_eq!(Learned::default().weights_for(Context::Editor), DEFAULT_WEIGHTS);
        let mut l = Learned::default();
        let all: Features = [1.0; N_FEATURES];
        for i in 0..2000 {
            let label = if i < 1000 { Label::Command } else { Label::Text };
            l.answer(None, Context::Browser, &all, label, Signal::Choice);
            for ctx in [Context::Browser, Context::Desktop] {
                for (w, start) in l.weights_for(ctx).iter().zip(DEFAULT_WEIGHTS) {
                    assert!((start - 2.0 * BAND..=start + 2.0 * BAND).contains(w), "{w} vs {start}");
                }
            }
        }
        // A hand-edited (but somehow signed) file is still held to the band.
        l.weights = [1e9; N_FEATURES];
        l.context_bias = [f64::NAN; CONTEXTS];
        let w = l.weights_for(Context::Chat);
        assert!(w.iter().zip(DEFAULT_WEIGHTS).all(|(w, s)| *w <= s + BAND + 1e-9));
    }

    #[test]
    fn old_habits_fade_back_toward_the_start() {
        let mut l = Learned::default();
        for _ in 0..50 {
            l.answer(None, Context::Chat, &X, Label::Text, Signal::Choice);
        }
        let moved = (l.weights[9] - DEFAULT_WEIGHTS[9]).abs();
        // Answers that agree with the guess barely push; the pull home wins.
        for _ in 0..300 {
            l.answer(None, Context::Desktop, &[1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 3.0, 0.0], Label::Command, Signal::Choice);
        }
        assert!((l.weights[9] - DEFAULT_WEIGHTS[9]).abs() < moved);
    }

    #[test]
    fn the_ask_zone_starts_narrow_adapts_and_stays_bounded() {
        let mut z = AskZone::default();
        assert!(z.contains(0.0) && z.contains(-0.04) && !z.contains(0.1));
        for _ in 0..100 {
            z.answered(false);
        }
        assert_eq!((z.low, z.high), (-AskZone::MAX, AskZone::MAX));
        for _ in 0..1000 {
            z.answered(true);
        }
        assert_eq!((z.low, z.high), (-AskZone::MIN, AskZone::MIN));
    }

    #[test]
    fn one_question_a_minute_and_never_the_same_one_soon() {
        let mut l = Learned::default();
        let (a, b, ctx) = ("open <APP>", "next", Context::Chat);
        assert!(l.may_ask(a, ctx, 1_000));
        l.asked(a, ctx, 1_000);
        assert!(!l.may_ask(b, ctx, 30_000), "within a minute");
        assert!(l.may_ask(b, ctx, 61_000));
        assert!(!l.may_ask(a, ctx, 61_000), "same question too soon");
        assert!(l.may_ask(a, Context::Mail, 61_000), "another context is another question");
        assert!(l.may_ask(a, ctx, 1_000 + SAME_QUESTION_GAP_MS));
    }

    #[test]
    fn insights_can_list_forget_and_reset() {
        let mut l = Learned::default();
        l.answer(Some("next"), Context::Chat, &X, Label::Text, Signal::Choice);
        l.answer(Some("mute"), Context::Desktop, &X, Label::Command, Signal::Choice);
        assert_eq!(l.entries().len(), 2);
        assert!(l.forget("next", Context::Chat));
        assert!(!l.forget("next", Context::Chat));
        assert_eq!(l.entries().len(), 1);
        l.reset();
        assert_eq!(l, Learned::default());
    }
}
