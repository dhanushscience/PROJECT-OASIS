//! Type it or run it: the whole decision for one spoken phrase (`docs/VOICE_DECISIONS.md` V3, V4,
//! V5). The engine gathers the facts (text field in front, settings, which apps exist, whether a
//! launch starts a shell) and carries out the [`Decision`]; every message and security-log line
//! is chosen here so the table can be tested without a PC.

use std::collections::HashSet;

use crate::actions::{ActionKind, ButtonAction};
use crate::speech::GlossaryEntry;

use super::gate;
use super::intent::{self, Features};
use super::learn::{self, Context, Label, Learned};
use super::router::{find_running, RouteResult};
use super::safety::{fast_path, steps_of, ApprovalMode, FastPath, SafetyTier};
use super::text::is_usable_command;
use super::RunningApp;

/// What is known about a phrase and the PC when it was heard.
pub struct Facts<'a> {
    pub transcript: &'a str,
    /// A text field had focus.
    pub in_text_field: bool,
    /// The focus probe could not tell (`Focus::Unknown`): plain talk that matched no command is typed
    /// whatever its length, since the caret may be in a box the probe cannot see.
    pub focus_unknown: bool,
    /// The user's fragments ("my LinkedIn" → the link).
    pub fragments: &'a [(String, String)],
    /// The user's dictionary, applied to commands as to dictation.
    pub glossary: &'a [GlossaryEntry],
    /// "Type text by voice" is on.
    pub allow_type_text: bool,
    /// "copy", "undo" said on their own press their keys.
    pub edit_commands: bool,
    /// profiles.json matched its signature.
    pub verified: bool,
    /// Actions are on (not a dry run).
    pub live: bool,
    /// Said in live mode (a locked recording that keeps listening, owner 2026-12-16): no "not sure"
    /// question (it would hold up everything said after it), and talk with no text field in front
    /// is never typed (it is the room, not the user writing).
    pub hands_free: bool,
    pub trusted: &'a HashSet<String>,
    pub approval: ApprovalMode,
    /// What the user's answers taught (`docs/VOICE_INTENT.md` §5). `None`: the hand-set rules only.
    pub learning: Option<Learning<'a>>,
}

/// The learner's state for one decision, read only.
#[derive(Clone, Copy)]
pub struct Learning<'a> {
    pub learned: &'a Learned,
    /// Where the words would land if typed (`learn::context_of`).
    pub context: Context,
    /// A steady clock in milliseconds, for the question rate limits.
    pub now_ms: u64,
}

/// What the call was made on, kept for the answer to a "not sure" question (the learner's example).
#[derive(Debug, Clone, PartialEq)]
pub struct Evidence {
    /// `learn::pattern` of the command text; `None` for long or several-sentence phrases.
    pub pattern: Option<String>,
    pub context: Context,
    pub features: Features,
    pub p_command: f64,
    /// The guess: a command (true) or text.
    pub command: bool,
    /// Asked only because the call was close (inside the ask zone); its answer moves the zone.
    pub close_call: bool,
}

/// What to do with the phrase.
#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    /// A fragment said on its own: paste `value`, show `shown`.
    PasteFragment { shown: String, value: String },
    /// Dictation: type what was said.
    Type,
    /// Nothing runs; say so (`outcome` is "ignored", "blocked" or "preview") and maybe log it.
    Report { outcome: &'static str, label: String, detail: String, log: Option<String> },
    /// Run it now.
    Run { action: ButtonAction, label: String },
    /// Put it on the pad. `near_miss`: a "not sure" question (run / type / cancel) about a command
    /// that came close or a close call; otherwise approval (button 1 runs it, button 2 cancels).
    Ask { action: ButtonAction, label: String, summary: String, near_miss: bool },
    /// Nothing matched: report it, then either type it (it reads as dictation) or put it on the
    /// clipboard in case it was meant as text.
    NoMatch { detail: String, log: String, copy_to_clipboard: bool },
}

/// A decision and the notes to show before it ("There is no app called …").
#[derive(Debug, Clone, PartialEq)]
pub struct Decided {
    pub notes: Vec<String>,
    pub decision: Decision,
    /// Set when `Facts::learning` was given and the phrase was routed.
    pub evidence: Option<Evidence>,
}

/// Whether the program a `LaunchApp` names is really there: running now, installed, or a browser
/// with a page (`chrome|youtube.com`). A spoken "open the door" names nothing.
pub fn launch_target_exists(value: &str, running: &[RunningApp], installed: &dyn Fn(&str) -> bool) -> bool {
    value.contains('|') || crate::actions::places::is_known(value) || find_running(value, running).is_some() || installed(value)
}

fn report(outcome: &'static str, label: &str, detail: &str, log: Option<String>) -> Decision {
    Decision::Report { outcome, label: label.into(), detail: detail.into(), log }
}

/// Decide what one phrase does. `route` routes the (glossary-fixed) command text; it is only
/// called once the phrase is worth routing. `exists` says whether a launch target is on this PC
/// ([`launch_target_exists`]); `starts_a_shell` whether a launch really starts a shell.
pub fn decide(
    f: &Facts<'_>,
    route: &mut dyn FnMut(&str) -> RouteResult,
    exists: &dyn Fn(&str) -> bool,
    starts_a_shell: &dyn Fn(&ButtonAction) -> bool,
) -> Decided {
    let done = |decision| Decided { notes: Vec::new(), decision, evidence: None };
    let (transcript, in_text_field) = (f.transcript, f.in_text_field);
    // A fragment said on its own ("insert my LinkedIn") types its text exactly (V5), in a text
    // field or not. Without one it is typing by voice, so it follows that setting.
    if let Some(text) = crate::speech::fragments::whole_phrase(transcript, f.fragments) {
        if in_text_field || f.allow_type_text {
            let value = if text.ends_with(char::is_whitespace) { text.to_string() } else { format!("{text} ") };
            return done(Decision::PasteFragment { shown: text.to_string(), value });
        }
        return done(report("blocked", "FRAGMENT", "Typing text by voice is off in Settings.", None));
    }
    let phrase = gate::prepare(transcript);
    if !in_text_field && gate::is_prose_about_writing(&phrase) {
        return done(Decision::Type);
    }
    if !is_usable_command(transcript) || phrase.command.is_empty() {
        if in_text_field {
            return done(Decision::Type);
        }
        return done(report("ignored", "", "Heard nothing usable.", Some(format!("Voice ignored (empty/noise): \"{transcript}\""))));
    }
    // "search this" with nothing after it (or cut off): no browser, no question, not typed (W15).
    if super::web_search::is_empty_search(&phrase.command) {
        return done(report("ignored", "", "A search with nothing to search for.", Some(format!("Voice ignored (empty search): \"{transcript}\""))));
    }
    let text = crate::speech::glossary::apply(&phrase.command, f.glossary).0;
    let mut routed = route(&text);
    // Spoken numbers ("set volume to seventy five"): tried only when the words as said matched
    // nothing, so a name with a number word in it ("OneNote") is never changed (VOICE_INTENT I3).
    if !routed.success {
        let digits = with_digits(&text);
        if digits != text {
            let again = route(&digits);
            if again.success {
                routed = again;
            }
        }
    }
    // An app that is not on this PC is no command: "open the door" stays words, "open chatgpt" opens
    // the site. In "open X on … and open Y on …" the apps that are there still open.
    let (found, missing) = match routed.action.clone().filter(|_| routed.success) {
        Some(action) => without_missing_apps(intent::site_for_missing_app(action, exists), exists),
        None => (None, Vec::new()),
    };
    // With a text field in front, the transcript and its target must make a clear command; an
    // unsure phrase is typed into the field (intent::judge). Without one, the flow below decides.
    let kind = intent::found(routed.success, routed.score, found.as_ref());
    let tier = found.as_ref().map_or(SafetyTier::Safe, intent::tier);
    let weights = f.learning.map_or(intent::DEFAULT_WEIGHTS, |l| l.learned.weights_for(l.context));
    let verdict = intent::judge_with(transcript, &phrase, kind, tier, in_text_field, f.edit_commands, &weights);
    let is_site = |name: &str| crate::matching::web_catalog::try_resolve(name).is_some();
    let mut evidence = f.learning.map(|l| Evidence {
        pattern: learn::pattern(&text, exists, &is_site),
        context: l.context,
        features: intent::features(transcript, &phrase, kind, tier),
        p_command: verdict.p_command,
        command: verdict.command,
        close_call: false,
    });
    // The phrase memory (§5.1): two answers the same way decide it. Only for a safe action; a
    // risky one keeps its pad check (`Learned::remembered`).
    let is_launch = |kind: &str| ActionKind::of_ignore_case(kind) == ActionKind::LaunchApp;
    let near = routed.suggestion.clone().filter(|(a, _)| !is_launch(&a.kind) || exists(&a.value));
    let pattern = evidence.as_ref().and_then(|e| e.pattern.clone());
    let remembered = f.learning.zip(pattern.as_deref()).and_then(|(l, p)| {
        let tier = found.as_ref().or(near.as_ref().map(|(a, _)| a)).map_or(SafetyTier::Safe, intent::tier);
        l.learned.remembered(p, l.context, tier)
    });
    // A remembered "type it" never beats a command that matched while no text field is in front:
    // the words would land nowhere, and the command silently stopped working (owner's PC
    // 2026-12-16: "<APP>" learned as text on the desktop typed "Open WhatsApp." and "Open Task
    // Manager." again and again).
    if remembered == Some(Label::Text) && (in_text_field || (f.allow_type_text && found.is_none())) {
        return Decided { notes: Vec::new(), decision: Decision::Type, evidence };
    }
    let taught = remembered == Some(Label::Command);
    let chosen = match found {
        Some(action) if !in_text_field || verdict.command || taught => Some((action, routed.label.clone())),
        Some(_) => None,
        None => near.filter(|_| taught),
    };
    let Some((action, label)) = chosen else {
        return Decided { notes: Vec::new(), decision: no_command(f, &phrase, &routed, exists), evidence };
    };
    // A close call in a text field (§3.1): running it would act on the PC when text may have been
    // meant, so ask, unless asked lately; then the best guess (run) stands. Not before the first
    // answer: until then the hand-set rules decide exactly as before.
    let close_call = f.live
        && !f.hands_free
        && in_text_field
        && !taught
        && f.learning.is_some_and(|l| {
            has_learned(l.learned) && l.learned.zone.contains(verdict.margin) && l.learned.may_ask(pattern.as_deref().unwrap_or(""), l.context, l.now_ms)
        });
    let notes = missing.iter().map(|app| format!("There is no app called \"{app}\" on this PC; the rest still runs.")).collect();
    let decision = if !f.verified {
        report("blocked", &label, "Voice actions are off: profiles.json did not match its signature.", None)
    } else if starts_a_shell(&action) {
        let log = format!("Voice launch refused, it starts a shell: \"{text}\" → {}", action.value);
        report("blocked", &label, "Blocked for safety.", Some(log))
    } else {
        match fast_path(&action, f.trusted, f.approval) {
            FastPath::Refuse => {
                let log = format!("Voice fast path refused: \"{text}\" → {} / {}", action.kind, action.value);
                report("blocked", &label, "Blocked for safety.", Some(log))
            }
            FastPath::Run if close_call => {
                if let Some(e) = evidence.as_mut() {
                    e.close_call = true;
                }
                let summary = format!("Not sure: run “{label}”?");
                Decision::Ask { action, label, summary, near_miss: true }
            }
            FastPath::Run => Decision::Run { action, label },
            FastPath::Ask if !f.live => report("preview", &label, "It would ask first. Actions are off, so nothing happened.", None),
            FastPath::Ask => {
                let summary = format!("Run “{label}”?  Button 1: run · Button 2: cancel");
                Decision::Ask { action, label, summary, near_miss: false }
            }
        }
    };
    Decided { notes, decision, evidence }
}

/// Anything learned yet: an entry, or weights moved from the hand-set ones.
fn has_learned(l: &Learned) -> bool {
    const ALL: [Context; 6] = [Context::Desktop, Context::Chat, Context::Mail, Context::Editor, Context::Browser, Context::Other];
    !l.entries().is_empty() || ALL.iter().any(|c| l.weights_for(*c) != intent::DEFAULT_WEIGHTS)
}

/// Nothing sure to run. In a text field it was meant to be typed. With no text field a command that
/// missed is never typed (VOICE_INTENT I2: it would land in whatever window is in front), but plain
/// talk is (`is_conversation`: the field check misses many chat boxes, so a dropped sentence was the
/// bug); dictation said without a field ("I want to write an email…") is caught earlier by
/// `is_prose_about_writing`. Otherwise: if
/// one thing came close, it is safe and it exists, ask about it on the pad ("Did you mean …?");
/// never run it unasked. Else say it was not understood.
fn no_command(f: &Facts<'_>, phrase: &gate::Phrase, routed: &RouteResult, exists: &dyn Fn(&str) -> bool) -> Decision {
    if f.in_text_field && !phrase.addressed {
        return Decision::Type;
    }
    // Live mode with no text box in front: talk is the room, never typed (owner's log 2026-12-16).
    let room = f.hands_free && !f.focus_unknown;
    if !f.in_text_field && f.allow_type_text && !room && is_conversation(phrase, routed, if f.focus_unknown { 1 } else { MIN_WORDS_CONVERSATION }) {
        return Decision::Type;
    }
    let is_launch = |kind: &str| ActionKind::of_ignore_case(kind) == ActionKind::LaunchApp;
    let offer = routed
        .suggestion
        .clone()
        .filter(|(a, _)| f.verified && fast_path(a, f.trusted, f.approval) != FastPath::Refuse)
        .filter(|(a, _)| !is_launch(&a.kind) || exists(&a.value));
    if let Some((action, label)) = offer {
        // Live mode asks nothing it can do without: say it again, clearer.
        if f.hands_free {
            let detail = format!("Did you mean “{label}”? Say it again to run it.");
            return Decision::NoMatch { log: format!("Voice no_match: \"{}\" ({detail})", f.transcript), detail, copy_to_clipboard: false };
        }
        if !f.live {
            return report("preview", &label, "It would ask whether you meant this. Actions are off, so nothing happened.", None);
        }
        let summary = format!("Did you mean “{label}”?  Button 1: run · Button 2: cancel");
        return Decision::Ask { action, label, summary, near_miss: true };
    }
    // The app that is missing, also when it is one step of "open X on … and open Y on …".
    let missing = routed.action.as_ref().and_then(|a| steps_of(a).into_iter().find(|(kind, value)| is_launch(kind) && !exists(value)));
    let detail = match missing {
        Some((_, app)) => format!("There is no app called \"{app}\" on this PC."),
        None => routed.message.clone().unwrap_or_else(|| "No match.".into()),
    };
    // A command that matched nothing is never typed (VOICE_INTENT I2): with no text field in
    // front it would land in whatever window that is. It is reported, and kept on the clipboard in
    // case it was meant as text, so nothing said is lost.
    Decision::NoMatch {
        log: format!("Voice no_match: \"{}\" ({detail})", f.transcript),
        detail,
        copy_to_clipboard: f.verified && f.live && !f.hands_free,
    }
}

/// Fewest words of plain talk typed when no text field was found (the field check misses many
/// chat boxes and editors, and a dropped sentence is worse than one typed into the window in front).
const MIN_WORDS_CONVERSATION: usize = 5;

/// With no text field found: talk, not a command that missed. It is not addressed to OASIS, long
/// enough, starts with no action word, and the router found nothing, not even a near miss.
fn is_conversation(phrase: &gate::Phrase, routed: &RouteResult, min_words: usize) -> bool {
    let first = phrase.command.split(' ').next().unwrap_or("");
    !phrase.addressed
        && phrase.words >= min_words
        && routed.suggestion.is_none()
        && !gate::reads_as_command(phrase)
        && !intent::MORE_VERBS.contains(&first)
}

/// `text` with its number words as digits, for a command that did not match as said: the dictation
/// converter for larger numbers ("seventy five" → 75, "fifty percent" → 50%), and zero to ten
/// too, which in a command are always a value ("volume five").
fn with_digits(text: &str) -> String {
    const SMALL: [&str; 11] = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten"];
    crate::speech::numbers::apply(text)
        .split(' ')
        .map(|w| SMALL.iter().position(|s| *s == w).map_or_else(|| w.to_string(), |n| n.to_string()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// `action` without the apps that are not on this PC, and their names. One app: no action at all.
/// Several ("open X on … and open Y on …"): the missing app's launch and the move of its window
/// go, and what is left runs, as long as it still opens something.
fn without_missing_apps(action: ButtonAction, exists: &dyn Fn(&str) -> bool) -> (Option<ButtonAction>, Vec<String>) {
    let is_launch = |kind: &str| ActionKind::of_ignore_case(kind) == ActionKind::LaunchApp;
    if ActionKind::of_ignore_case(&action.kind) != ActionKind::Automation {
        if is_launch(&action.kind) && !exists(&action.value) {
            return (None, vec![action.value]);
        }
        return (Some(action), Vec::new());
    }
    let (mut missing, mut steps, mut skip_window) = (Vec::new(), Vec::new(), false);
    for step in action.steps {
        if is_launch(&step.kind) && !exists(&step.value) {
            missing.push(step.value);
            skip_window = true;
            continue;
        }
        if std::mem::take(&mut skip_window) && ActionKind::of_ignore_case(&step.kind) == ActionKind::WindowCommand {
            continue;
        }
        steps.push(step);
    }
    if !missing.is_empty() && !steps.iter().any(|s| is_launch(&s.kind)) {
        return (None, missing);
    }
    (Some(ButtonAction { kind: action.kind, value: action.value, steps }), missing)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::ActionStep;

    fn act(kind: &str, value: &str) -> ButtonAction {
        ButtonAction { kind: kind.into(), value: value.into(), steps: vec![] }
    }

    fn step(kind: &str, value: &str) -> ActionStep {
        ActionStep { kind: kind.into(), value: value.into(), ..Default::default() }
    }

    fn matched(action: ButtonAction, label: &str) -> RouteResult {
        RouteResult { success: true, transcript: String::new(), message: None, action: Some(action), label: label.into(), score: 1.0, suggestion: None }
    }

    fn missed() -> RouteResult {
        RouteResult { success: false, transcript: String::new(), message: None, action: None, label: String::new(), score: 0.0, suggestion: None }
    }

    /// Settings as on a fresh PC: signed profiles, actions on, nothing trusted yet.
    struct Pc {
        fragments: Vec<(String, String)>,
        trusted: HashSet<String>,
        in_text_field: bool,
        focus_unknown: bool,
        verified: bool,
        allow_type_text: bool,
        shell: bool,
        /// What was learned, and the context it is used in.
        learned: Option<(Learned, Context)>,
    }

    fn pc() -> Pc {
        Pc { fragments: vec![], trusted: HashSet::new(), in_text_field: false, focus_unknown: false, verified: true, allow_type_text: true, shell: false, learned: None }
    }

    impl Pc {
        fn hear(&self, transcript: &str, routed: RouteResult) -> Decided {
            let facts = Facts {
                transcript,
                in_text_field: self.in_text_field,
                focus_unknown: self.focus_unknown,
                fragments: &self.fragments,
                glossary: &[],
                allow_type_text: self.allow_type_text,
                edit_commands: false,
                verified: self.verified,
                live: true, hands_free: false,
                trusted: &self.trusted,
                approval: ApprovalMode::FirstUse,
                learning: self.learned.as_ref().map(|(learned, context)| Learning { learned, context: *context, now_ms: 1_000_000 }),
            };
            let mut routed = Some(routed);
            // Asked again only for the number retry; that one matches nothing.
            let mut route = |_: &str| routed.take().unwrap_or_else(missed);
            decide(&facts, &mut route, &|app: &str| app != "nowhere", &|_: &ButtonAction| self.shell)
        }
    }

    fn not_routed() -> RouteResult {
        panic!("this phrase must be decided before routing")
    }

    #[test]
    fn a_fragment_said_alone_is_pasted_or_blocked_by_the_setting() {
        let mut p = pc();
        p.fragments = vec![("my linkedin".into(), "https://in/me".into())];
        let d = p.hear("My LinkedIn.", missed());
        assert_eq!(d.decision, Decision::PasteFragment { shown: "https://in/me".into(), value: "https://in/me ".into() });
        p.allow_type_text = false;
        assert!(matches!(p.hear("my linkedin", missed()).decision, Decision::Report { outcome: "blocked", ref label, .. } if label == "FRAGMENT"));
    }

    #[test]
    fn prose_about_writing_with_no_field_is_typed_unrouted() {
        let mut route = |_: &str| not_routed();
        let p = pc();
        let facts = Facts {
            transcript: "write an email explaining the project to the team",
            in_text_field: false,
            focus_unknown: false,
            fragments: &[],
            glossary: &[],
            allow_type_text: true,
            edit_commands: false,
            verified: true,
            live: true, hands_free: false,
            trusted: &p.trusted,
            approval: ApprovalMode::FirstUse,
            learning: None,
        };
        assert_eq!(decide(&facts, &mut route, &|_: &str| true, &|_: &ButtonAction| false).decision, Decision::Type);
    }

    #[test]
    fn window_phrases_in_a_text_field_run() {
        // The owner's phrases of 2026-12-16, said with the cursor in Brave's address bar: typed then.
        let mut p = pc();
        p.in_text_field = true;
        for said in [
            "Move Brev browser to my primary screen",
            "make it right off of the screen.",
            "Make the Bre browser half of the screen.",
            "Make this window right half.",
            "Bring the brave to the left half.",
            "Bring this to left half.",
            "Put this on the right half.",
        ] {
            let (kind, value, label) = super::super::window_cmd::plan(&super::super::text::normalize(said)).unwrap_or_else(|| panic!("no window plan: {said}"));
            let d = p.hear(said, matched(act(kind, &value), &label));
            assert!(!matches!(d.decision, Decision::Type), "{said}: {:?}", d.decision);
        }
    }

    #[test]
    fn an_unsure_phrase_in_a_text_field_is_typed() {
        let mut p = pc();
        p.in_text_field = true;
        let d = p.hear("I think we should open chrome later because it was slow", matched(act("LaunchApp", "chrome"), "Chrome"));
        assert_eq!(d.decision, Decision::Type);
    }

    #[test]
    fn a_clear_trusted_command_runs_and_an_untrusted_one_asks() {
        let mut p = pc();
        let d = p.hear("open chrome", matched(act("LaunchApp", "chrome"), "Chrome"));
        assert_eq!(
            d.decision,
            Decision::Ask { action: act("LaunchApp", "chrome"), label: "Chrome".into(), summary: "Run “Chrome”?  Button 1: run · Button 2: cancel".into(), near_miss: false }
        );
        p.trusted.insert("launchapp:chrome".into());
        let d = p.hear("open chrome", matched(act("LaunchApp", "chrome"), "Chrome"));
        assert_eq!(d.decision, Decision::Run { action: act("LaunchApp", "chrome"), label: "Chrome".into() });
    }

    #[test]
    fn a_shell_or_a_bad_signature_is_blocked() {
        let mut p = pc();
        p.shell = true;
        let d = p.hear("open command", matched(act("LaunchApp", "command"), "Command"));
        assert_eq!(
            d.decision,
            report("blocked", "Command", "Blocked for safety.", Some("Voice launch refused, it starts a shell: \"open command\" → command".into()))
        );
        let mut p = pc();
        p.verified = false;
        let d = p.hear("open chrome", matched(act("LaunchApp", "chrome"), "Chrome"));
        assert_eq!(d.decision, report("blocked", "Chrome", "Voice actions are off: profiles.json did not match its signature.", None));
    }

    #[test]
    fn a_near_miss_asks_did_you_mean() {
        let routed = RouteResult { suggestion: Some((act("LaunchApp", "chrome"), "Chrome".into())), ..missed() };
        let d = pc().hear("open chrom", routed);
        assert_eq!(
            d.decision,
            Decision::Ask { action: act("LaunchApp", "chrome"), label: "Chrome".into(), summary: "Did you mean “Chrome”?  Button 1: run · Button 2: cancel".into(), near_miss: true }
        );
    }

    #[test]
    fn plain_talk_with_no_field_found_is_typed_but_a_command_that_missed_is_not() {
        // The three sentences a tester lost on 2026-11-24 (no field was found for them).
        for said in ["Is it working, have it tested?", "In Portugal, I So update time for the", "Okay, whatever the uh dashboard or the setup I can make in the app so that I can see it"] {
            assert_eq!(pc().hear(said, missed()).decision, Decision::Type, "{said:?}");
        }
        // Short, addressed, off, or a near miss: as before.
        assert!(matches!(pc().hear("is it working", missed()).decision, Decision::NoMatch { .. }));
        assert!(matches!(pc().hear("Oasis, is it working or not today", missed()).decision, Decision::NoMatch { .. }));
        let mut off = pc();
        off.allow_type_text = false;
        assert!(matches!(off.hear("is it working, have it tested?", missed()).decision, Decision::NoMatch { .. }));
        let near = RouteResult { suggestion: Some((act("LaunchApp", "chrome"), "Chrome".into())), ..missed() };
        assert!(matches!(pc().hear("is it working, have it tested?", near).decision, Decision::Ask { .. }));
    }

    #[test]
    fn when_the_focus_is_unknown_short_plain_talk_is_typed_but_commands_are_not_weakened() {
        let unknown = || Pc { focus_unknown: true, ..pc() };
        // Short plain talk: typed when the probe could not tell, kept off the keyboard when it said "not a text box".
        for said in ["is it working", "hello there"] {
            assert_eq!(unknown().hear(said, missed()).decision, Decision::Type, "{said:?}");
            assert!(matches!(pc().hear(said, missed()).decision, Decision::NoMatch { .. }), "{said:?}");
        }
        // Addressed to OASIS, or starting like a command: still reported, never typed.
        assert!(matches!(unknown().hear("Oasis, is it working or not today", missed()).decision, Decision::NoMatch { .. }));
        assert!(matches!(unknown().hear("open the big blue door right now", missed()).decision, Decision::NoMatch { .. }));
        // A phrase that matches a command is decided exactly as with the focus known (a first launch asks).
        let (a, b) = (unknown().hear("open chrome", matched(act("LaunchApp", "chrome"), "Chrome")), pc().hear("open chrome", matched(act("LaunchApp", "chrome"), "Chrome")));
        assert_eq!(a.decision, b.decision);
        assert!(matches!(a.decision, Decision::Ask { .. }), "{:?}", a.decision);
        // Typing by voice off: nothing is typed either way.
        let off = Pc { allow_type_text: false, ..unknown() };
        assert!(matches!(off.hear("is it working", missed()).decision, Decision::NoMatch { .. }));
    }

    #[test]
    fn a_miss_is_never_typed_but_kept_on_the_clipboard() {
        for said in ["open the big blue door right now", "Set to volume seventy five."] {
            let Decision::NoMatch { copy_to_clipboard, .. } = pc().hear(said, missed()).decision else {
                panic!("no match expected for {said:?}")
            };
            assert!(copy_to_clipboard, "{said:?}");
        }
        let d = pc().hear("open the dor", missed());
        assert_eq!(
            d.decision,
            Decision::NoMatch { detail: "No match.".into(), log: "Voice no_match: \"open the dor\" (No match.)".into(), copy_to_clipboard: true }
        );
    }

    #[test]
    fn spoken_numbers_are_tried_as_digits_when_the_words_match_nothing() {
        assert_eq!(with_digits("set to volume seventy five"), "set to volume 75");
        assert_eq!(with_digits("volume fifty percent"), "volume 50%");
        assert_eq!(with_digits("set volume to five"), "set volume to 5");
        // The real router, as the engine calls it: the volume phrases from 2026-11-18 now run.
        for said in ["Set to volume seventy five.", "Set Volume Seventy five.", "volume five"] {
            let facts = Facts {
                transcript: said, in_text_field: false, focus_unknown: false, fragments: &[], glossary: &[], allow_type_text: true,
                edit_commands: false, verified: true, live: true, hands_free: false, trusted: &HashSet::new(), approval: ApprovalMode::FirstUse, learning: None,
            };
            let mut route = |t: &str| super::super::route(t, &[], &super::super::RouterSettings::default());
            let d = decide(&facts, &mut route, &|_: &str| true, &|_: &ButtonAction| false);
            assert!(matches!(&d.decision, Decision::Run { label, .. } if label.starts_with("VOLUME")), "{said:?}: {:?}", d.decision);
        }
        // A name that matched as said is never rewritten: only a miss is retried.
        let mut calls = Vec::new();
        let facts = Facts {
            transcript: "open one note", in_text_field: false, focus_unknown: false, fragments: &[], glossary: &[], allow_type_text: true,
            edit_commands: false, verified: true, live: true, hands_free: false, trusted: &HashSet::new(), approval: ApprovalMode::FirstUse, learning: None,
        };
        let mut route = |t: &str| { calls.push(t.to_string()); matched(ButtonAction { kind: "LaunchApp".into(), value: "onenote".into(), steps: vec![] }, "ONENOTE") };
        let _ = decide(&facts, &mut route, &|_: &str| true, &|_: &ButtonAction| false);
        assert_eq!(calls, ["open one note"]);
    }

    #[test]
    fn a_missing_app_is_dropped_with_a_note_and_the_rest_runs() {
        let plan = ButtonAction {
            kind: "Automation".into(),
            value: String::new(),
            steps: vec![step("LaunchApp", "chrome"), step("WindowCommand", "left"), step("LaunchApp", "nowhere"), step("WindowCommand", "right")],
        };
        let mut p = pc();
        p.trusted.insert("launchapp:chrome".into());
        let d = p.hear("open chrome on the left and open nowhere on the right", matched(plan, "Two apps"));
        assert_eq!(d.notes, vec!["There is no app called \"nowhere\" on this PC; the rest still runs.".to_string()]);
        let Decision::Run { action, .. } = d.decision else { panic!("should run") };
        assert_eq!(action.steps, vec![step("LaunchApp", "chrome"), step("WindowCommand", "left")]);
    }

    #[test]
    fn noise_is_ignored_with_no_field_and_typed_in_one() {
        let mut p = pc();
        assert!(matches!(p.hear("um", missed()).decision, Decision::Report { outcome: "ignored", .. }));
        p.in_text_field = true;
        assert_eq!(p.hear("um", missed()).decision, Decision::Type);
    }

    // ---- live mode ----

    #[test]
    fn live_mode_never_types_the_room_and_never_asks() {
        let live = |field: bool, unknown: bool| Pc { in_text_field: field, focus_unknown: unknown, ..pc() };
        let hear = |p: &Pc, said: &str, routed: RouteResult| {
            let facts = Facts { transcript: said, in_text_field: p.in_text_field, focus_unknown: p.focus_unknown, fragments: &[], glossary: &[], allow_type_text: true, edit_commands: false, verified: true, live: true, hands_free: true, trusted: &p.trusted, approval: ApprovalMode::FirstUse, learning: None };
            let mut routed = Some(routed);
            decide(&facts, &mut |_: &str| routed.take().unwrap_or_else(missed), &|_: &str| true, &|_: &ButtonAction| false).decision
        };
        // Talk with no text box in front: not typed, no question.
        let room = hear(&live(false, false), "I think you can go ahead and do that close this", missed());
        assert!(matches!(room, Decision::NoMatch { copy_to_clipboard: false, .. }), "{room:?}");
        // A near miss is said, not asked.
        let near = RouteResult { suggestion: Some((act("LaunchApp", "chrome"), "Chrome".into())), ..missed() };
        assert!(matches!(hear(&live(false, false), "open chrom", near), Decision::NoMatch { copy_to_clipboard: false, .. }));
        // In a text box, talk is typed.
        assert_eq!(hear(&live(true, false), "see you at five", missed()), Decision::Type);
    }

    // ---- learning (VOICE_INTENT §5) ----

    #[test]
    fn a_learned_type_it_never_stops_a_matched_command_with_no_text_field() {
        // The owner's PC 2026-12-16: "<APP>" was learned as text on the desktop, and every "open X"
        // that matched an app was then typed instead of run.
        let whatsapp = || matched(act("LaunchApp", "whatsapp"), "WhatsApp");
        let mut p = pc();
        p.trusted.insert("launchapp:whatsapp".into());
        p.learned = Some((Learned::default(), Context::Desktop));
        let pattern = p.hear("Open WhatsApp.", whatsapp()).evidence.and_then(|e| e.pattern).expect("a pattern");
        teach(&mut p, &pattern, Label::Text, 2);
        assert_eq!(p.hear("Open WhatsApp.", whatsapp()).decision, Decision::Run { action: act("LaunchApp", "whatsapp"), label: "WhatsApp".into() });
        // In a text field what was taught still decides.
        p.in_text_field = true;
        p.learned = Some((Learned::default(), Context::Editor));
        teach(&mut p, &pattern, Label::Text, 2);
        assert_eq!(p.hear("Open WhatsApp.", whatsapp()).decision, Decision::Type);
    }

    fn teach(p: &mut Pc, pattern: &str, label: Label, times: usize) {
        let (l, ctx) = p.learned.as_mut().expect("a learner");
        for _ in 0..times {
            l.answer(Some(pattern), *ctx, &[1.0; intent::N_FEATURES], label, learn::Signal::Choice);
        }
    }

    fn near_chrome() -> RouteResult {
        RouteResult { suggestion: Some((act("LaunchApp", "chrome"), "Chrome".into())), ..missed() }
    }

    #[test]
    fn an_empty_learner_decides_exactly_as_the_hand_set_rules() {
        let chrome = || matched(act("LaunchApp", "chrome"), "Chrome");
        let cases = [
            ("open chrome", chrome()),
            ("I think we should open chrome later because it was slow", chrome()),
            ("open chrom", near_chrome()),
            ("um", missed()),
            ("open the dor", missed()),
            ("close whatsapp", matched(act("CloseApp", "WhatsApp"), "Close")),
        ];
        for field in [false, true] {
            for (said, routed) in cases.clone() {
                let mut p = pc();
                p.in_text_field = field;
                let plain = p.hear(said, routed.clone()).decision;
                p.learned = Some((Learned::default(), Context::Editor));
                assert_eq!(p.hear(said, routed).decision, plain, "{said:?} field {field}");
            }
        }
    }

    #[test]
    fn two_same_answers_decide_a_near_miss_and_an_opposite_one_asks_again() {
        let mut p = pc();
        p.trusted.insert("launchapp:chrome".into());
        p.learned = Some((Learned::default(), Context::Desktop));
        let d = p.hear("open chrom", near_chrome());
        assert!(matches!(d.decision, Decision::Ask { near_miss: true, .. }), "{:?}", d.decision);
        let pattern = d.evidence.and_then(|e| e.pattern).expect("a pattern");
        teach(&mut p, &pattern, Label::Command, 2);
        assert_eq!(p.hear("open chrom", near_chrome()).decision, Decision::Run { action: act("LaunchApp", "chrome"), label: "Chrome".into() });
        teach(&mut p, &pattern, Label::Text, 1);
        assert!(matches!(p.hear("open chrom", near_chrome()).decision, Decision::Ask { near_miss: true, .. }));
        teach(&mut p, &pattern, Label::Text, 1);
        assert_eq!(p.hear("open chrom", near_chrome()).decision, Decision::Type);
    }

    #[test]
    fn learning_never_runs_a_risky_or_blocked_action_unasked() {
        let mut p = pc();
        p.in_text_field = true;
        p.learned = Some((Learned::default(), Context::Chat));
        let close = || matched(act("CloseApp", "WhatsApp"), "Close");
        let pattern = p.hear("close whatsapp", close()).evidence.and_then(|e| e.pattern).expect("a pattern");
        teach(&mut p, &pattern, Label::Command, 50);
        assert!(matches!(p.hear("close whatsapp", close()).decision, Decision::Ask { near_miss: false, .. }));
        // A taught safe launch that really starts a shell is still blocked.
        let mut p = pc();
        p.shell = true;
        p.trusted.insert("launchapp:chrome".into());
        p.learned = Some((Learned::default(), Context::Desktop));
        let pattern = p.hear("open chrom", near_chrome()).evidence.and_then(|e| e.pattern).expect("a pattern");
        teach(&mut p, &pattern, Label::Command, 5);
        assert!(matches!(p.hear("open chrom", near_chrome()).decision, Decision::Report { outcome: "blocked", .. }));
    }

    #[test]
    fn a_close_call_in_a_text_field_asks_once_something_was_learned_and_not_again_soon() {
        let chrome = || matched(act("LaunchApp", "chrome"), "Chrome");
        let mut p = pc();
        p.in_text_field = true;
        p.trusted.insert("launchapp:chrome".into());
        let mut l = Learned::default();
        l.zone = learn::AskZone { low: -0.2, high: 0.2 };
        p.learned = Some((l, Context::Editor));
        assert!(matches!(p.hear("open chrome", chrome()).decision, Decision::Run { .. }), "nothing learned yet: as before");
        teach(&mut p, "something else", Label::Text, 1);
        let d = p.hear("open chrome", chrome());
        assert!(matches!(d.decision, Decision::Ask { near_miss: true, .. }), "{:?}", d.decision);
        assert!(d.evidence.is_some_and(|e| e.close_call));
        let (l, ctx) = p.learned.as_mut().unwrap();
        l.asked("anything", *ctx, 1_000_000);
        assert!(matches!(p.hear("open chrome", chrome()).decision, Decision::Run { .. }), "one question a minute: the best guess runs");
    }
}
