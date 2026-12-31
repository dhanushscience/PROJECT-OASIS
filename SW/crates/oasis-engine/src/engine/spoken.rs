//! A spoken phrase: typed, run, asked about on the pad, or reported; spoken alarms, timers and reminders.

use super::*;

/// A spoken command waiting for the pad: button 1 runs it, button 2 cancels.
pub(super) struct Pending {
    pub(super) action: ButtonAction,
    pub(super) steps: Vec<(String, String)>,
    pub(super) summary: String,
    pub(super) heard: String,
    pub(super) label: String,
    pub(super) until: Instant,
    /// A plugged-in microphone this question offers; approving switches to it instead of running `action`.
    pub(super) mic: Option<String>,
    /// A "not sure" question (three choices) instead of run / cancel.
    pub(super) unsure: Option<Unsure>,
    /// "Which one?": the action and name behind each button; empty for any other question.
    pub(super) options: Vec<(ButtonAction, String)>,
}

/// What a "not sure" question keeps for its answer (`docs/VOICE_INTENT.md` §4.2).
pub(super) struct Unsure {
    pub(super) heard: Heard,
    /// The window in front when the phrase was handled: "Type it" types only into this one.
    pub(super) window: Option<ForegroundInfo>,
    /// What the call was made on, for the learner.
    pub(super) evidence: Option<Evidence>,
}

impl Pending {
    /// What pad buttons 1 to 3 do in a "not sure" question; `None` for any other question.
    pub(super) fn choices(&self) -> Option<[Choice; 3]> {
        self.unsure.as_ref()?;
        // Nothing matched: Run hands it to the goal model (owner 2026-12-19: type, run or cancel).
        Some(if self.action.kind.is_empty() { [Choice::Type, Choice::Run, Choice::Cancel] } else { [Choice::Run, Choice::Type, Choice::Cancel] })
    }

    /// The words on the three buttons; empty for any other question.
    pub(super) fn choice_labels(&self) -> Vec<String> {
        if !self.options.is_empty() {
            let mut labels: Vec<String> = self.options.iter().map(|(_, name)| name.clone()).collect();
            // A button left over cancels; with none, saying nothing does.
            if labels.len() < 3 {
                labels.push("Cancel".into());
            }
            return labels;
        }
        self.choices().map_or_else(Vec::new, |c| c.iter().map(|c| c.label(&self.label)).collect())
    }
}

/// How long a new-microphone offer stays up.
pub(super) const MIC_OFFER_TIMEOUT: Duration = Duration::from_secs(12);

/// How long an unanswered question stays on the pad.
pub(super) const CONFIRM_TIMEOUT: Duration = Duration::from_secs(30);

/// How long "which one?" waits; the pill that shows it goes after 15 s (`hud.rs`).
const WHICH_TIMEOUT: Duration = Duration::from_secs(14);

/// How long the "not sure" question waits; then it cancels and the words go to the clipboard (§9 Q4).
pub(super) const NOT_SURE_TIMEOUT: Duration = Duration::from_secs(10);

/// A "not sure" question: `action` / `label` is the command that came close (default: nothing matched).
fn not_sure(action: ButtonAction, label: String, heard: Heard, window: Option<ForegroundInfo>, evidence: Option<Evidence>, now: Instant) -> Pending {
    let question = if action.kind.is_empty() { "Didn't understand that as a command.".to_string() } else { format!("Did you mean “{label}”?") };
    let mut ask = Pending { steps: steps_of(&action), action, summary: String::new(), heard: heard.text.clone(), label, until: now.plus(NOT_SURE_TIMEOUT), mic: None, unsure: None, options: Vec::new() };
    ask.unsure = Some(Unsure { heard, window, evidence });
    let keys: Vec<String> = ask.choice_labels().iter().enumerate().map(|(i, l)| format!("Button {}: {l}", i + 1)).collect();
    ask.summary = format!("{question}  {}", keys.join(" · "));
    ask
}

/// The same window: the same program and title (a window handle is not read).
fn same_window(a: &ForegroundInfo, b: &ForegroundInfo) -> bool {
    a.pid == b.pid && a.process == b.process && a.window_title == b.window_title
}

/// The "not sure" question was answered with `choice` (or ran out of time). `front`: the window in
/// front now. Nothing runs without button 1 on a command that came close.
pub(super) fn answer_unsure(ctx: &SpokenContext<'_>, ask: Pending, choice: Choice, front: &ForegroundInfo) {
    let shared = ctx.shared;
    let Some(unsure) = ask.unsure else { return };
    let share = oasis_settings::voice_commands::share_examples(ctx.settings);
    on_answer(shared, &ask.heard, (!ask.action.kind.is_empty()).then_some(ask.label.as_str()), choice, unsure.evidence.as_ref(), share);
    shared.emit(EngineEvent::ConfirmEnd { approved: !matches!(choice, Choice::Cancel | Choice::Timeout) });
    shared.emit(EngineEvent::VoiceOutcome { state: "clear".into(), label: String::new() });
    let copy = |text: &str| {
        let _ = oasis_win::clipboard::set_text(&ask.heard);
        shared.emit(EngineEvent::Note { text: text.into() });
    };
    match choice {
        Choice::Run if ask.action.kind.is_empty() => {
            if !start_goal(ctx, &ask.heard, &ask.heard) {
                tell_goals_off(ctx);
                shared.emit(EngineEvent::VoiceCommand { heard: ask.heard.clone(), label: String::new(), outcome: "no_match".into(), detail: "Goals need a bigger model: Settings › Screen control › Goals.".into() });
            }
        }
        Choice::Run => {
            let _ = shared.change(|s| {
                s.trust_voice_targets(&ask.steps);
                Ok(())
            });
            run_voice_action(shared, ctx.jobs, &ask.action, &ask.label, &ask.heard);
        }
        Choice::Type if unsure.window.as_ref().is_some_and(|w| same_window(w, front)) => {
            let style = dictation_style(&mut crate::inbox::FrontSnapshot(Some(front.clone())));
            let keep_on_clipboard = !unsure.heard.in_text_field();
            type_dictation(ctx, unsure.heard, style, keep_on_clipboard);
        }
        Choice::Type => copy("Another window is in front now, so it was not typed. It is on the clipboard: press Ctrl+V where you want it."),
        Choice::Cancel => shared.emit(EngineEvent::VoiceCommand { heard: ask.heard.clone(), label: ask.label.clone(), outcome: "cancelled".into(), detail: "Cancelled.".into() }),
        Choice::Timeout => copy("No answer, so nothing ran or was typed. What you said is on the clipboard."),
    }
}

/// What the handlers of a spoken phrase need.
pub(super) struct SpokenContext<'a> {
    pub(super) shared: &'a Arc<Shared>,
    pub(super) settings: &'a Settings,
    pub(super) verified: bool,
    pub(super) jobs: &'a Jobs,
    pub(super) watch_token: &'a str,
    /// The name of the text box that has the focus.
    pub(super) focus_name: &'a dyn Fn() -> Option<String>,
}

/// The last phrase heard, for "start the goal" said after the task.
static LAST_SAID: std::sync::Mutex<Option<(std::time::Instant, String)>> = std::sync::Mutex::new(None);

thread_local! {
    /// When the phrase being handled ended (release, Wispr Flow key-up, last live word), so its action's
    /// start is timed from it (`act` in `voice-timing.log`).
    // shortcut: a phrase that only asked leaves it set, so the Run answer is timed from that phrase; fine for a log number.
    static SAID_AT: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}
/// More words than this in a search box are typed as anywhere else.
const MAX_SEARCH_WORDS: usize = 8;
const LAST_SAID_FOR: std::time::Duration = std::time::Duration::from_secs(120);

/// Something was said. `decide` (`docs/VOICE_DECISIONS.md` V3, V4) says whether it is typed, run,
/// asked about or reported; this gathers what it needs from the PC and carries it out. Returns a
/// question for the pad when the command needs approval, or a "not sure" question when it was a
/// near miss or was not understood.
#[allow(clippy::too_many_arguments)] // each is a distinct probe or callback from the engine; a bundle struct would only rename them
pub(super) fn handle_heard(
    ctx: &SpokenContext<'_>,
    foreground: &mut dyn ForegroundProbe,
    running: &dyn Fn() -> Vec<RunningApp>,
    installed: &dyn Fn(&str) -> bool,
    on_screen: &dyn Fn() -> Vec<oasis_core::voice::command::on_screen::ScreenItem>,
    app_names: &dyn Fn() -> Vec<String>,
    mut heard: Heard,
    now: Instant,
) -> Option<Pending> {
    SAID_AT.set(heard.timing.released.or(heard.timing.handed));
    // "Don't type, …" (owner 2026-12-31): a thing to do, wherever the cursor is; never typed.
    let task = oasis_core::voice::lane::task_only(&heard.text);
    let is_task = task.is_some();
    if let Some(rest) = task {
        if rest.is_empty() {
            ctx.shared.emit(EngineEvent::Note { text: "Nothing was typed. Say what to do after “don't type”.".into() });
            return None;
        }
        (heard.text, heard.dictate, heard.focus) = (rest, false, Focus::NotEditable);
    }
    // "Start live mode" / "stop live mode" (owner 2026-12-20, L7): the switch in Settings › Screen control.
    if let Some(on) = oasis_core::voice::lane::live_switch(&heard.text) {
        switch_live(ctx, &heard.text, on);
        return None;
    }
    // "Keep scrolling until I say stop", and while it does: stop, faster, slower.
    if let Some(how) = oasis_core::voice::scroll::said(&heard.text, ctx.shared.scrolling.load(Ordering::SeqCst)) {
        steer_scroll(ctx.shared, ctx.jobs, how, &heard.text, ctx.verified);
        return None;
    }
    let in_text_field = heard.in_text_field();
    // Live mode: "type …" always types the words after it where the cursor is, whatever the focus
    // check says (it cannot see into every app's text box; owner 2026-12-16).
    if heard.live {
        if let Some(words) = oasis_core::voice::screen::typing_request(&heard.text) {
            let style = dictation_style(foreground);
            type_dictation(ctx, Heard { text: words, ..heard }, style, !in_text_field);
            return None;
        }
    }
    #[cfg(windows)]
    if let Some(c) = crate::screen_control::planner::control(&heard.text) {
        if c == oasis_core::voice::planner::Control::Stop {
            ctx.shared.emit(EngineEvent::GoalStep { text: String::new(), state: "done".into() });
        }
        return None;
    }
    // "Paste and send", in any app: Ctrl+V, then Enter.
    if oasis_core::voice::command::edit::paste_and_send(&heard.text) {
        return paste_and_send(ctx, heard.text, now);
    }
    // VS Code in front: its own commands (`voice/command/vscode/commands.txt`), before anything that
    // could take "agent mode" for a goal or look for a button called "folder".
    if foreground.current().is_ok_and(|f| oasis_core::voice::command::vscode::is_vscode(&f.process)) {
        if let Some(hit) = oasis_core::voice::command::vscode::find(&heard.text, in_text_field) {
            let connected = crate::vscode_link::connected(&ctx.shared.paths);
            // A phrase with the user's own words in it may still be done by reading the screen.
            if connected || !hit.filled {
                return vscode_command(ctx, hit, heard.text, connected, now);
            }
        } else if let Some(done) = vscode_live(ctx, &heard.text, in_text_field, foreground, app_names, now) {
            return done;
        }
    }
    // "Achieve …", "goal …", "start the goal": always a goal for the bigger model.
    if let Some(mut goal) = oasis_core::voice::planner::said_goal(&heard.text) {
        if goal.is_empty() {
            // "Create it as a goal": what was said just before.
            let Some((_, before)) = LAST_SAID.lock().ok().and_then(|mut l| l.take()).filter(|(at, _)| at.elapsed() < LAST_SAID_FOR) else {
                ctx.shared.emit(EngineEvent::VoiceCommand { heard: heard.text.clone(), label: String::new(), outcome: "no_match".into(), detail: "Say the task first, then \"start the goal\".".into() });
                return None;
            };
            goal = before;
        }
        if !start_goal(ctx, &heard.text, &goal) {
            tell_goals_off(ctx);
            ctx.shared.emit(EngineEvent::VoiceCommand { heard: heard.text.clone(), label: String::new(), outcome: "no_match".into(), detail: "Goals need a bigger model: Settings › Screen control › Goals.".into() });
        }
        return None;
    }
    if let Ok(mut last) = LAST_SAID.lock() {
        *last = Some((std::time::Instant::now(), heard.text.clone()));
    }
    // An errand on a website: one plan from a fast model, OASIS does the steps (owner 2026-12-19).
    #[cfg(windows)]
    if crate::errand::wanted(&heard.text) {
        let front_process = foreground.current().map(|f| f.process).unwrap_or_default();
        if fast_errand(ctx, &heard.text, &front_process) {
            return None;
        }
    }
    // Without a bigger model this falls through to the normal way.
    if oasis_core::voice::planner::errand(&heard.text) {
        if start_goal(ctx, &heard.text, &heard.text) {
            return None;
        }
        // Not while typing in a text box: there the words are only words. They go on as before.
        if heard.focus != Focus::Editable {
            tell_goals_off(ctx);
        }
    }
    let voice = VoiceSettings::from(ctx.settings);
    let router = voice_router_settings(ctx.settings);
    let glossary: Vec<GlossaryEntry> = voice.dictation_glossary.iter().map(|(s, c)| GlossaryEntry::new(s, c)).collect();
    let trusted = trusted_targets(ctx.settings);
    let front = foreground.current().ok();
    // YouTube in one go (owner 2026-12-19): "search X" with YouTube in front opens its results link,
    // "play X on YouTube" its top video; no typing into the page.
    let on_youtube = front.as_ref().is_some_and(|f| f.window_title.contains("YouTube"));
    if let Some((play, query)) = oasis_core::voice::command::web_search::youtube(&oasis_core::voice::command::text::normalize(&heard.text), on_youtube) {
        open_youtube(ctx, &heard.text, front.as_ref().map_or("", |f| f.process.as_str()), play, query);
        return None;
    }
    // Screen control test (stage 2): a short command-like phrase may click, type or press a key in
    // the window in front. Not a screen command (or model not ready): the normal way below.
    if crate::screen_control::enabled() && oasis_core::voice::screen::worth_asking(&heard.text) {
        let window = front.as_ref().map_or(String::new(), |f| format!("{} ({})", f.window_title, f.process));
        // "open chrome" stays an app: the words name an app exactly.
        let is_app = |words: &str| installed(words) || app_names().iter().any(|a| a.eq_ignore_ascii_case(words));
        match crate::screen_control::handle(&ctx.shared.paths.screen_control_log(), &heard.text, &window, &is_app) {
            Some(crate::screen_control::Outcome::Done(label)) => {
                ctx.shared.emit(EngineEvent::VoiceCommand { heard: heard.text.clone(), label, outcome: "ran".into(), detail: String::new() });
                return None;
            }
            Some(crate::screen_control::Outcome::Run { action, label }) => {
                run_voice_action(ctx.shared, ctx.jobs, &action, &label, &heard.text);
                return None;
            }
            Some(crate::screen_control::Outcome::Ask { action, label, summary }) => {
                ctx.shared.emit(EngineEvent::VoiceCommand { heard: heard.text.clone(), label: label.clone(), outcome: "asking".into(), detail: summary.clone() });
                // No steps: approving must not trust a screen position for later commands.
                return Some(Pending { action, steps: Vec::new(), summary, heard: heard.text.clone(), label, until: now.plus(CONFIRM_TIMEOUT), mic: None, unsure: None, options: Vec::new() });
            }
            Some(crate::screen_control::Outcome::Message { name, text, launch }) => {
                // The words to send, cleaned as dictation is (fillers, repeats, corrections, the
                // Dictionary): owner 2026-12-16, "uh" was typed into WhatsApp.
                let text = said(ctx.settings, &text, oasis_core::speech::style::Style::Message);
                if launch {
                    let open = ButtonAction { kind: "LaunchApp".into(), value: "whatsapp".into(), steps: vec![] };
                    run_voice_action(ctx.shared, ctx.jobs, &open, "WhatsApp", &heard.text);
                }
                ctx.shared.emit(EngineEvent::VoiceCommand { heard: heard.text.clone(), label: format!("Message {name}"), outcome: "ran".into(), detail: String::new() });
                // Sending asks first (owner 2026-12-16), but only once the text is typed: the task
                // tells the loop, which then shows "Send to …?"; Run presses Enter.
                let shared = Arc::clone(ctx.shared);
                let heard_text = heard.text.clone();
                // The question names the chat that opened and the text in its box, both checked.
                crate::screen_control::message_task(ctx.shared.paths.screen_control_log(), heard.text.clone(), name, text, Box::new(move |done: Result<(u64, String, String), String>| match done {
                    Ok((id, chat, typed)) if !typed.is_empty() => {
                        let _ = shared.inbox.send(crate::inbox::Input::ScreenMessageTyped { id, name: chat, text: typed });
                    }
                    Ok(_) => {}
                    Err(why) => shared.emit(EngineEvent::VoiceCommand { heard: heard_text, label: String::new(), outcome: "no_match".into(), detail: format!("Message: {why}") }),
                }));
                return None;
            }
            Some(crate::screen_control::Outcome::Reply(mut ask)) => {
                ask.text = said(ctx.settings, &ask.text, oasis_core::speech::style::Style::Message);
                let to = if ask.quote.is_empty() { "the last message".to_string() } else { format!("“{}”", ask.quote) };
                ctx.shared.emit(EngineEvent::VoiceCommand { heard: heard.text.clone(), label: format!("Reply to {to}"), outcome: "ran".into(), detail: String::new() });
                let shared = Arc::clone(ctx.shared);
                let heard_text = heard.text.clone();
                crate::screen_control::reply_task(ctx.shared.paths.screen_control_log(), heard.text.clone(), ask, Box::new(move |done: Result<(u64, String, String), String>| match done {
                    Ok((id, chat, typed)) if !typed.is_empty() => {
                        let _ = shared.inbox.send(crate::inbox::Input::ScreenMessageTyped { id, name: chat, text: typed });
                    }
                    Ok(_) => {}
                    Err(why) => shared.emit(EngineEvent::VoiceCommand { heard: heard_text, label: String::new(), outcome: "no_match".into(), detail: format!("Reply: {why}") }),
                }));
                return None;
            }
            Some(crate::screen_control::Outcome::Mail { mut parts, window }) => {
                // As for a message; the subject with no emoji or capitals added, as said.
                parts.subject = said(ctx.settings, &parts.subject, oasis_core::speech::style::Style::Exact);
                parts.body = said(ctx.settings, &parts.body, oasis_core::speech::style::Style::Mail);
                ctx.shared.emit(EngineEvent::VoiceCommand { heard: heard.text.clone(), label: format!("Email {}", parts.to), outcome: "ran".into(), detail: String::new() });
                // As for a message: "Send it?" comes only once the mail is written and checked.
                let shared = Arc::clone(ctx.shared);
                let heard_text = heard.text.clone();
                let inbox = ctx.shared.inbox.clone();
                let asker: crate::screen_control::Asker = Box::new(move |id, question| {
                    let _ = inbox.send(crate::inbox::Input::ScreenAsk { id, question });
                });
                crate::screen_control::mail_task(ctx.shared.paths.screen_control_log(), heard.text.clone(), window, parts, asker, Box::new(move |done: Result<(u64, String, String), String>| match done {
                    Ok((id, chat, typed)) if !typed.is_empty() => {
                        let _ = shared.inbox.send(crate::inbox::Input::ScreenMessageTyped { id, name: chat, text: typed });
                    }
                    Ok(_) => {}
                    Err(why) => shared.emit(EngineEvent::VoiceCommand { heard: heard_text, label: String::new(), outcome: "no_match".into(), detail: format!("Email: {why}") }),
                }));
                return None;
            }
            Some(crate::screen_control::Outcome::Search { text, window }) => {
                ctx.shared.emit(EngineEvent::VoiceCommand { heard: heard.text.clone(), label: format!("Search {text}"), outcome: "ran".into(), detail: String::new() });
                let shared = Arc::clone(ctx.shared);
                let heard_text = heard.text.clone();
                crate::screen_control::search_task(ctx.shared.paths.screen_control_log(), heard.text.clone(), window, text, Box::new(move |done: Result<(u64, String, String), String>| {
                    if let Err(why) = done {
                        shared.emit(EngineEvent::VoiceCommand { heard: heard_text, label: String::new(), outcome: "no_match".into(), detail: format!("Search: {why}") });
                    }
                }));
                return None;
            }
            Some(crate::screen_control::Outcome::Note(text)) => {
                // The rules could not do it: the bigger model tries, when one is set.
                if oasis_core::voice::planner::goal_like(&heard.text) && start_goal(ctx, &heard.text, &heard.text) {
                    return None;
                }
                ctx.shared.emit(EngineEvent::VoiceCommand { heard: heard.text.clone(), label: String::new(), outcome: "no_match".into(), detail: text });
                return None;
            }
            None => {}
        }
    }
    let context = learn::context_of(front.as_ref().map_or("", |f| f.process.as_str()), in_text_field);
    let now_ms = u64::try_from(now.0 / 1_000_000).unwrap_or(0);
    let learning = ctx.shared.learning();
    let facts = Facts {
        transcript: &heard.text,
        in_text_field,
        focus_unknown: heard.focus == Focus::Unknown,
        fragments: &voice.replacements,
        glossary: &glossary,
        allow_type_text: router.allow_type_text,
        edit_commands: router.edit_commands,
        verified: ctx.verified,
        live: ctx.shared.live.load(Ordering::SeqCst),
        hands_free: heard.live,
        trusted: &trusted,
        approval: approval_mode(ctx.settings),
        learning: Some(Learning { learned: &learning.learned, context, now_ms }),
    };
    // The Desktop and open Explorer folders, read only for an open-style phrase (a few ms).
    let lower = heard.text.trim().to_lowercase();
    let opening = ["open", "launch", "start", "run", "show", "go to", "take me", "bring up", "pull up"].iter().any(|w| lower.starts_with(w));
    let on_screen = if opening { on_screen() } else { Vec::new() };
    let app_names = if opening { app_names() } else { Vec::new() };
    // Read only once a phrase is routed: dictation typed into a field never needs the window list.
    let running_now = std::cell::OnceCell::new();
    let running = || running_now.get_or_init(running);
    let mut route_text = |text: &str| {
        let active = foreground.current_for_press().ok().and_then(|info| {
            let found = resolve_active_profile(&ctx.settings.profiles, &ForegroundContext::from(&info), ctx.watch_token)?;
            Some((found.profile, found.config?))
        });
        let lexicon = voice_lexicon(ctx.settings, active, running());
        route(
            text,
            &lexicon,
            &RouterSettings {
                now: Some(local_now()),
                spotify_running: running().iter().any(|a| a.process.eq_ignore_ascii_case("spotify")),
                running: running().clone(),
                // "cloud" means Claude only on a PC that has it.
                installed: Some(["claude", "whatsapp", "kicad"].iter().filter(|a| installed(a)).map(|a| a.to_string()).collect()),
                on_screen: on_screen.clone(),
                app_names: app_names.clone(),
                ..voice_router_settings(ctx.settings)
            },
        )
    };
    // A folder on screen exists though it is no program.
    let exists = |app: &str| launch_target_exists(app, running(), installed) || (app.ends_with('\\') && std::path::Path::new(app).is_dir());
    let decided = decide(&facts, &mut route_text, &exists, &starts_a_shell);
    drop(learning);
    let evidence = decided.evidence;
    // A "not sure" question is being asked: the rate limits count it (§3.1).
    let asking = |shared: &Shared| {
        let pattern = evidence.as_ref().and_then(|e| e.pattern.as_deref()).unwrap_or("");
        shared.learning().learned.asked(pattern, context, now_ms);
    };

    let say = |outcome: &str, label: &str, detail: &str| {
        ctx.shared.emit(EngineEvent::VoiceCommand {
            heard: heard.text.clone(),
            label: label.to_string(),
            outcome: outcome.to_string(),
            detail: detail.to_string(),
        });
    };
    let log = SecurityLog::at(ctx.shared.paths.security_log());
    for text in decided.notes {
        ctx.shared.emit(EngineEvent::Note { text });
    }
    let decision = match decided.decision {
        // A web page opens in the browser in front, not in the default one.
        Decision::Run { mut action, label } => {
            let label = launched_name(&action, label, &heard.text);
            if let Some((kind, value)) = front.as_ref().and_then(|f| oasis_core::voice::command::apps::in_front_browser(&action.kind, &action.value, &f.process)) {
                action = ButtonAction { kind, value, steps: Vec::new() };
            }
            Decision::Run { label, action }
        }
        Decision::Ask { action, label, summary, near_miss } => Decision::Ask { label: launched_name(&action, label, &heard.text), action, summary, near_miss },
        other => other,
    };
    // "play X" that nothing else took: a YouTube video (owner 2026-12-19, "play Doomsday trailer").
    let play = matches!(decision, Decision::NoMatch { .. }).then(|| oasis_core::voice::command::web_search::youtube(&oasis_core::voice::command::text::normalize(&heard.text), true)).flatten().filter(|(play, _)| *play);
    // Not a command OASIS knows: a goal for the bigger model when one is set up, else say so.
    if is_task && matches!(decision, Decision::Type | Decision::NoMatch { .. }) && play.is_none() {
        if !start_goal(ctx, &heard.text, &heard.text) {
            tell_goals_off(ctx);
            say("no_match", "", "Not typed, and I don't know how to do that.");
        }
        return None;
    }
    let typed = match decision {
        Decision::PasteFragment { shown, value } => {
            paste_typed(ctx.shared, ctx.settings, ctx.verified, ctx.jobs, &shown, value);
            false
        }
        Decision::Type => true,
        Decision::Report { outcome, label, detail, log: line } => {
            say(outcome, &label, &detail);
            if let Some(line) = line {
                log.write(&line);
            }
            false
        }
        Decision::Run { action, label } => {
            run_voice_action(ctx.shared, ctx.jobs, &action, &label, &heard.text);
            false
        }
        Decision::Ask { action, label, summary, near_miss } => {
            say("asking", &label, &summary);
            // A near miss or close call is a "not sure" question (run / type / cancel); a command that
            // needs approval (a risky or first-time one) still asks run / cancel.
            if near_miss {
                asking(ctx.shared);
                return Some(not_sure(action, label, heard, foreground.current().ok(), evidence, now));
            }
            let steps = steps_of(&action);
            return Some(Pending { action, steps, summary, heard: heard.text.clone(), label, until: now.plus(CONFIRM_TIMEOUT), mic: None, unsure: None, options: Vec::new() });
        }
        Decision::NoMatch { .. } if play.is_some() => {
            let (_, query) = play.unwrap_or_default();
            open_youtube(ctx, &heard.text, front.as_ref().map_or("", |f| f.process.as_str()), true, query);
            false
        }
        Decision::NoMatch { .. } if oasis_core::voice::planner::goal_like(&heard.text) && start_goal(ctx, &heard.text, &heard.text) => false,
        Decision::NoMatch { detail, log: line, copy_to_clipboard } => {
            say("no_match", "", &detail);
            log.write(&line);
            // Not understood: ask (type it, copy it, cancel) rather than type it blind or drop it.
            if copy_to_clipboard {
                asking(ctx.shared);
                return Some(not_sure(ButtonAction::default(), String::new(), heard, foreground.current().ok(), evidence, now));
            }
            false
        }
    };
    if typed {
        let short = heard.text.split_whitespace().count() <= MAX_SEARCH_WORDS;
        if short && (ctx.focus_name)().is_some_and(|name| oasis_core::voice::screen::is_search_box(&name)) {
            let in_vscode = front.as_ref().is_some_and(|f| oasis_core::voice::command::vscode::is_vscode(&f.process));
            type_search(ctx, &heard.text, in_vscode);
            return None;
        }
        let style = dictation_style(foreground);
        type_dictation(ctx, heard, style, !in_text_field);
    }
    None
}

/// An "open X" pill names what was said ("FRAME"), but the launch looks X up by fuzzy match and may
/// start another app (Brave). Name the app that will start. Other labels are left as they are.
pub(super) fn launched_name(action: &ButtonAction, label: String, heard: &str) -> String {
    #[cfg(windows)]
    {
        use oasis_core::actions::app_resolver::Resolved;
        use oasis_platform::windows::app_discovery::resolve;
        let spoken_target = heard.to_lowercase().contains(&label.to_lowercase());
        // A place (`shell:RecycleBinFolder`) keeps its own name; the lookup would guess a `.exe`.
        if action.kind() != ActionKind::LaunchApp || !action.steps.is_empty() || action.value.contains('|') || action.value.starts_with("shell:") || label.starts_with("SWITCH ") || !spoken_target {
            return label;
        }
        let lookup = oasis_core::voice::command::apps::launch_name(&action.value).unwrap_or(&action.value);
        let path = match resolve(lookup) {
            Some(Resolved::Shortcut(p) | Resolved::Exe(p)) => p,
            _ => return label, // a Store app has only an id; the spoken name stays
        };
        let stem = std::path::Path::new(&path).file_stem().map(|s| s.to_string_lossy().to_uppercase());
        stem.filter(|s| !s.is_empty()).unwrap_or(label)
    }
    #[cfg(not(windows))]
    {
        let _ = (action, heard);
        label
    }
}

/// Whether the window in front is OASIS's own (the engine runs inside the desktop app).
/// Live mode on or off, said. On also listens while media plays (the pill's Resume).
fn switch_live(ctx: &SpokenContext<'_>, said: &str, on: bool) {
    let tell = |label: &str, outcome: &str, detail: &str| {
        ctx.shared.emit(EngineEvent::VoiceCommand { heard: said.to_string(), label: label.into(), outcome: outcome.into(), detail: detail.into() });
    };
    if on && !crate::screen_control::enabled() {
        return tell("", "no_match", "Live mode needs Screen control: Settings › Screen control.");
    }
    if crate::screen_control::live_set(ctx.settings) != on {
        if let Err(why) = ctx.shared.change(|s| oasis_settings::fields::set_field(s, "screen.live", serde_json::json!(on), &Default::default())) {
            return tell("", "no_match", &format!("Live mode: {why}"));
        }
    }
    if on {
        crate::screen_control::resume_live();
    }
    tell(if on { "Live mode on" } else { "Live mode off" }, "ran", "");
}

pub(super) fn is_oasis(info: &ForegroundInfo) -> bool {
    info.pid == Some(std::process::id())
}

/// A spoken launch whose name looks harmless but whose real target is a shell: "command" is the
/// Command Prompt shortcut, "node.js command prompt" starts `cmd.exe`. `fast_path` checks the name.
pub(super) fn starts_a_shell(action: &ButtonAction) -> bool {
    #[cfg(windows)]
    {
        steps_of(action).iter().any(|(kind, value)| {
            ActionKind::of_ignore_case(kind) == ActionKind::LaunchApp
                && oasis_platform::windows::app_discovery::launch_target(value)
                    .is_some_and(|t| oasis_core::voice::command::safety::names_a_shell(&t))
        })
    }
    #[cfg(not(windows))]
    {
        let _ = action;
        false
    }
}

/// The wall clock now, for "in 10 minutes" and "at 7 pm".
pub(super) fn local_now() -> LocalTime {
    let unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
    #[cfg(windows)]
    let offset_secs = oasis_win::system::utc_offset_seconds();
    #[cfg(not(windows))]
    let offset_secs = 0;
    LocalTime { unix, offset_secs }
}

/// Schedules or cancels what a spoken alarm, timer or reminder phrase asked for. `false` when the
/// action is not one of those, so the caller runs it as usual.
pub(super) fn handle_reminder_action(shared: &Shared, action: &ButtonAction) -> bool {
    let now = local_now();
    let note = |text: String| shared.emit(EngineEvent::Note { text });
    match action.kind() {
        ActionKind::Reminder => {
            let mut parts = action.value.splitn(3, '|');
            let (kind, due, label) = (parts.next().unwrap_or(""), parts.next().and_then(|d| d.parse::<i64>().ok()), parts.next().unwrap_or(""));
            match due.filter(|d| *d > 0 && matches!(kind, "alarm" | "timer" | "reminder")) {
                Some(due) if shared.reminders.lock().unwrap_or_else(|e| e.into_inner()).add(kind, due, label) => {
                    note(phrases::describe(kind, due, &phrases::flat(label), now));
                }
                Some(_) => note("Too many alarms, timers and reminders are waiting; cancel some first.".into()),
                None => note("That alarm, timer or reminder had no usable time.".into()),
            }
            true
        }
        ActionKind::CancelReminders => {
            let removed = shared.reminders.lock().unwrap_or_else(|e| e.into_inner()).cancel(&action.value);
            note(match removed {
                0 => "Nothing to cancel.".into(),
                1 => "Cancelled 1.".into(),
                n => format!("Cancelled {n}."),
            });
            true
        }
        _ => false,
    }
}

/// Everything that has come due: shown, and (when actions are on) sounded.
pub(super) fn fire_due_reminders(shared: &Shared, jobs: &Jobs) {
    let now = local_now().unix;
    let due = shared.reminders.lock().unwrap_or_else(|e| e.into_inner()).take_due(now);
    for item in due {
        let (title, body) = item.message(now);
        shared.emit(EngineEvent::Reminder { title, body });
        if shared.live.load(Ordering::SeqCst) {
            let action = ButtonAction { kind: ActionKind::Chime.as_str().into(), value: item.chimes().to_string(), steps: vec![] };
            let _ = jobs.send(Job { action, button: -1, what: "sound the reminder".into(), allow_run_script: false, prepare: None, outcome: Outcome::None });
        }
    }
}

/// Start a spoken command's action. It never runs a script, whatever the setting says.
pub(super) fn run_voice_action(
    shared: &Shared,
    jobs: &Jobs,
    action: &ButtonAction,
    label: &str,
    heard: &str,
) {
    let runs = shared.live.load(Ordering::SeqCst);
    SecurityLog::at(shared.paths.security_log())
        .write(&format!("Voice action: \"{heard}\" → {} / {label} / {}", action.kind, action.value));
    shared.emit(EngineEvent::VoiceCommand {
        heard: heard.to_string(),
        label: label.to_string(),
        outcome: if runs { "ran" } else { "preview" }.into(),
        detail: if runs { String::new() } else { "Actions are off, so nothing happened.".into() },
    });
    if runs {
        if let Some(said) = SAID_AT.take() {
            SecurityLog::at(shared.paths.voice_timing_log()).write(&format!("act kind={} act_ms={}", action.kind, said.elapsed().as_millis()));
        }
        let what = format!("{} {}", action.kind, action.value);
        shared.emit(EngineEvent::VoiceOutcome { state: "command".into(), label: label.to_string() });
        let _ = jobs.send(Job { action: action.clone(), button: -1, what, allow_run_script: false, prepare: None, outcome: Outcome::Command(label.to_string()) });
    }
}

/// A VS Code command: run, asked about, or why not. The ones that lose work, and free text for a
/// terminal, are marked in `commands.txt` and ask every time; the rest ask only when every command must.
fn vscode_command(ctx: &SpokenContext<'_>, hit: oasis_core::voice::command::vscode::Hit, heard: String, connected: bool, now: Instant) -> Option<Pending> {
    use oasis_core::voice::command::{vscode, ApprovalMode};
    let label = hit.label.clone();
    let say = |outcome: &str, detail: &str| {
        ctx.shared.emit(EngineEvent::VoiceCommand { heard: heard.clone(), label: label.clone(), outcome: outcome.into(), detail: detail.into() });
    };
    if !ctx.verified {
        say("blocked", "Voice actions are off: profiles.json did not match its signature.");
        return None;
    }
    if let vscode::Does::Say(text) = &hit.does {
        say("no_match", text);
        return None;
    }
    let Some(action) = vscode::action(&hit, &heard, connected) else {
        say("no_match", "This needs the OASIS extension in VS Code (SW/extensions/oasis-vscode).");
        return None;
    };
    // With actions off `run_voice_action` only shows what would run, so there is nothing to approve.
    if (hit.confirm || approval_mode(ctx.settings) == ApprovalMode::Always) && ctx.shared.live.load(Ordering::SeqCst) {
        let summary = format!("Run “{label}”?  Button 1: run · Button 2: cancel");
        say("asking", &summary);
        // No steps: a yes is for this once, never remembered.
        return Some(Pending { action, steps: Vec::new(), summary, heard, label, until: now.plus(CONFIRM_TIMEOUT), mic: None, unsure: None, options: Vec::new() });
    }
    run_voice_action(ctx.shared, ctx.jobs, &action, &label, &heard);
    None
}

/// Words for a search box: no capital, full stop or space after them. `replace`: in VS Code a new word
/// takes the place of the last one, instead of making "job job".
fn type_search(ctx: &SpokenContext<'_>, heard: &str, replace: bool) {
    let text = oasis_core::voice::screen::as_search(&said(ctx.settings, heard, oasis_core::speech::style::Style::Exact));
    let verified = ctx.verified && VoiceSettings::from(ctx.settings).paste_dictation;
    if !super::dictation::show_typed(ctx.shared, ctx.settings, verified, &text) {
        return;
    }
    let step = |kind: ActionKind, value: &str| oasis_core::actions::ActionStep { kind: kind.as_str().into(), value: value.into(), ..Default::default() };
    let action = if replace {
        ButtonAction { kind: ActionKind::Automation.as_str().into(), value: String::new(), steps: vec![step(ActionKind::Shortcut, "Ctrl+A"), step(ActionKind::PasteText, &text)] }
    } else {
        ButtonAction { kind: ActionKind::PasteText.as_str().into(), value: text, steps: Vec::new() }
    };
    ctx.shared.emit(EngineEvent::VoiceOutcome { state: "typing".into(), label: String::new() });
    let _ = ctx.jobs.send(Job { action, button: -1, what: "type into the search box".into(), allow_run_script: ctx.settings.allow_run_script_actions, prepare: None, outcome: Outcome::Typing });
}

/// What was copied, pasted where the cursor is, then Enter. A picture or file opens a preview in chat
/// apps, which needs longer before the Enter.
fn paste_and_send(ctx: &SpokenContext<'_>, heard: String, now: Instant) -> Option<Pending> {
    let label = "Paste and send".to_string();
    let say = |outcome: &str, detail: &str| {
        ctx.shared.emit(EngineEvent::VoiceCommand { heard: heard.clone(), label: label.clone(), outcome: outcome.into(), detail: detail.into() });
    };
    if !ctx.verified {
        say("blocked", "Voice actions are off: profiles.json did not match its signature.");
        return None;
    }
    // An Enter alone would send whatever is in the box already.
    if oasis_win::clipboard::is_empty() {
        say("no_match", "Nothing is copied, so nothing was sent.");
        return None;
    }
    let wait = if oasis_win::clipboard::get_text().is_some() { "300" } else { "1500" };
    let step = |kind: ActionKind, value: &str| oasis_core::actions::ActionStep { kind: kind.as_str().into(), value: value.into(), ..Default::default() };
    let action = ButtonAction {
        kind: ActionKind::Automation.as_str().into(),
        value: String::new(),
        steps: vec![step(ActionKind::Shortcut, "Ctrl+V"), step(ActionKind::Delay, wait), step(ActionKind::Shortcut, "Enter")],
    };
    if approval_mode(ctx.settings) == oasis_core::voice::command::ApprovalMode::Always && ctx.shared.live.load(Ordering::SeqCst) {
        let summary = format!("Run “{label}”?  Button 1: run · Button 2: cancel");
        say("asking", &summary);
        return Some(Pending { action, steps: Vec::new(), summary, heard, label, until: now.plus(CONFIRM_TIMEOUT), mic: None, unsure: None, options: Vec::new() });
    }
    run_voice_action(ctx.shared, ctx.jobs, &action, &label, &heard);
    None
}

/// A phrase `commands.txt` does not have, against the commands VS Code has right now: run the one that
/// is meant, or ask which. `None`: none is, and the phrase goes on its normal way. What is on screen
/// under that very name, and an app, come first.
fn vscode_live(ctx: &SpokenContext<'_>, heard: &str, typing: bool, foreground: &mut dyn ForegroundProbe, app_names: &dyn Fn() -> Vec<String>, now: Instant) -> Option<Option<Pending>> {
    use oasis_core::voice::command::vscode::{self, live};
    if !live::command_like(heard, typing) || oasis_core::voice::planner::said_goal(heard).is_some() {
        return None;
    }
    let commands = crate::vscode_link::list(&ctx.shared.paths).ok()?;
    let found = live::shortlist(heard, &commands, typing);
    let started = std::time::Instant::now();
    if matches!(live::judge(found.clone(), typing, None), live::Call::Nothing) || (live::picks(heard) && !live::surely(&found)) {
        return None;
    }
    // "Open WhatsApp" is the app: by its exact name, since the lookup of apps also takes near ones.
    let named = oasis_core::voice::screen::target_words(heard).join(" ");
    let lower = heard.trim().to_lowercase();
    let opens = ["open", "launch", "start", "go to", "switch to"].iter().any(|v| lower.starts_with(v));
    let is_app = || oasis_core::voice::command::apps::canonical_app(&named).is_some() || app_names().iter().any(|a| a.eq_ignore_ascii_case(&named));
    if (opens && is_app()) || crate::screen_control::named_on_screen(heard) {
        return None;
    }
    let titles: Vec<String> = found.iter().map(|m| m.hit.label.clone()).collect();
    let picked = if live::surely(&found) {
        None
    } else {
        let window = foreground.current().map(|f| f.window_title).unwrap_or_default();
        crate::screen_control::choose(heard, &window, &titles)
    };
    let call = live::judge(found.clone(), typing, picked);
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    crate::screen_control::log_line(&ctx.shared.paths.screen_control_log(), &serde_json::json!({
        "id": at.as_millis().to_string(), "at": at.as_secs(), "heard": heard, "window": "VS Code", "verdict": null, "route": "screen", "kind": "editor_command",
        "shortlist": found.iter().map(|m| format!("{:.2} {}", m.score, m.hit.label)).collect::<Vec<_>>(),
        "pick": picked.map(|(i, _)| i.map_or("none".to_string(), |i| titles[i].clone())), "pick_confidence": picked.map(|(_, c)| c),
        "did": match &call { live::Call::Run(m) => format!("run {}", m.hit.label), live::Call::Choose(_) => "asked which".into(), live::Call::Nothing => "none".into() },
        "ms": started.elapsed().as_millis() as u64,
    }));
    match call {
        live::Call::Nothing => None,
        live::Call::Run(m) => Some(vscode_command(ctx, m.hit, heard.to_string(), true, now)),
        live::Call::Choose(some) => {
            let say = |outcome: &str, detail: &str| {
                ctx.shared.emit(EngineEvent::VoiceCommand { heard: heard.to_string(), label: String::new(), outcome: outcome.into(), detail: detail.into() });
            };
            if !ctx.verified {
                say("blocked", "Voice actions are off: profiles.json did not match its signature.");
                return Some(None);
            }
            let options: Vec<(ButtonAction, String)> = some.into_iter().filter_map(|m| Some((vscode::action(&m.hit, heard, true)?, m.hit.label))).collect();
            let mut ask = Pending { action: ButtonAction::default(), steps: Vec::new(), summary: String::new(), heard: heard.to_string(), label: String::new(), until: now.plus(WHICH_TIMEOUT), mic: None, unsure: None, options };
            let keys: Vec<String> = ask.choice_labels().iter().enumerate().map(|(i, l)| format!("Button {}: {l}", i + 1)).collect();
            ask.summary = format!("Which one?  {}", keys.join(" · "));
            say("asking", &ask.summary);
            Some(Some(ask))
        }
    }
}

/// Start, steer or stop the scrolling that goes on by itself. While it does, the loop keeps the mic
/// open for "stop".
pub(super) fn steer_scroll(shared: &Shared, jobs: &Jobs, how: oasis_core::voice::scroll::Scroll, heard: &str, verified: bool) {
    use oasis_core::voice::scroll::Scroll;
    let label = match how {
        Scroll::Up => "Keep scrolling up: say “stop” to end",
        Scroll::Down => "Keep scrolling: say “stop” to end",
        Scroll::Faster => "Scroll faster",
        Scroll::Slower => "Scroll slower",
        Scroll::Stop => "Stop scrolling",
    };
    if !verified {
        shared.emit(EngineEvent::VoiceCommand { heard: heard.into(), label: label.into(), outcome: "blocked".into(), detail: "Voice actions are off: profiles.json did not match its signature.".into() });
        return;
    }
    match how {
        Scroll::Up | Scroll::Down => shared.scrolling.store(shared.live.load(Ordering::SeqCst), Ordering::SeqCst),
        Scroll::Stop => shared.scrolling.store(false, Ordering::SeqCst),
        _ => {}
    }
    let action = ButtonAction { kind: ActionKind::Scroll.as_str().into(), value: how.word().into(), steps: vec![] };
    run_voice_action(shared, jobs, &action, label, heard);
}

/// What a close command would shut: the named app, or the window in front (`front`) when none is named.
pub(super) fn close_target(action: &ButtonAction, front: &str) -> Option<String> {
    let named = if ActionKind::of_ignore_case(&action.kind) == ActionKind::CloseApp {
        action.value.trim()
    } else if ActionKind::of_ignore_case(&action.kind) == ActionKind::WindowCommand {
        action.value.to_lowercase().strip_prefix("close|").map(|_| action.value[6..].trim())?
    } else {
        return None;
    };
    Some(if !named.is_empty() { named } else if !front.is_empty() { front } else { "this window" }.to_string())
}

/// YouTube's results for `query` in the browser in front, or with `play` its top video: the results
/// page is read here, only up to its first video (about a second), and that video opens.
fn open_youtube(ctx: &SpokenContext<'_>, heard: &str, front_process: &str, play: bool, query: String) {
    let results = oasis_core::voice::command::web_search::youtube_results(&query);
    let front_process = front_process.to_string();
    let open = move |url: String| {
        let (kind, value) = oasis_core::voice::command::apps::in_front_browser("OpenUrl", &url, &front_process).unwrap_or(("OpenUrl".into(), url));
        ButtonAction { kind, value, steps: Vec::new() }
    };
    if !play {
        run_voice_action(ctx.shared, ctx.jobs, &open(results), &format!("YouTube: {query}"), heard);
        return;
    }
    let (shared, jobs, heard) = (Arc::clone(ctx.shared), ctx.jobs.clone(), heard.to_string());
    std::thread::spawn(move || {
        let url = top_video(&results).map_or(results, |id| format!("https://www.youtube.com/watch?v={id}"));
        run_voice_action(&shared, &jobs, &open(url), &format!("Play {query}"), &heard);
    });
}

/// The first video's id on a YouTube results page; `None` when it cannot be read in 4 s.
fn top_video(results: &str) -> Option<String> {
    use std::io::Read;
    const KEY: &[u8] = b"\"videoRenderer\":{\"videoId\":\"";
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(4))).build().into();
    let mut response = agent.get(results).header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36").header("Accept-Language", "en").call().ok()?;
    let mut reader = response.body_mut().as_reader();
    let (mut seen, mut buf) = (Vec::new(), vec![0u8; 64 * 1024]);
    while seen.len() < 8_000_000 {
        let n = reader.read(&mut buf).ok().filter(|n| *n > 0)?;
        let from = seen.len().saturating_sub(KEY.len() + 11);
        seen.extend_from_slice(&buf[..n]);
        if let Some(i) = seen[from..].windows(KEY.len()).position(|w| w == KEY) {
            let id = seen.get(from + i + KEY.len()..from + i + KEY.len() + 11)?;
            return id.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'-' || *c == b'_').then(|| String::from_utf8_lossy(id).into_owned());
        }
    }
    None
}

/// The "Goals are off" pop-up: only when no bigger model is set up, not when a goal already runs.
fn tell_goals_off(ctx: &SpokenContext<'_>) {
    #[cfg(windows)]
    {
        use oasis_platform::ports::SecretStore;
        let store = oasis_platform::windows::dpapi::DpapiSecretStore::new(ctx.shared.paths.secrets_folder());
        let key_for = |name: &str| store.get(name).ok().flatten().map(|k| k.trim().to_string()).filter(|k| !k.is_empty());
        if crate::screen_control::planner::setup(ctx.settings, &key_for).is_none() {
            ctx.shared.emit(EngineEvent::GoalsOff);
        }
    }
    #[cfg(not(windows))]
    let _ = ctx;
}

/// Hand `goal` to the bigger model (Settings › Screen control › Goals), when one is set and no goal
/// runs already; `false` otherwise. Its actions go through the engine's own worker; its questions
/// are asked like a screen task's; its last answer is shown as a note.
fn start_goal(ctx: &SpokenContext<'_>, heard: &str, goal: &str) -> bool {
    goal_starter(ctx, heard).is_some_and(|start| start(goal.to_string()))
}

/// What starts a goal later, also from another thread (the Zepto task's fallback): `None` when no
/// bigger model is set up. The goal it gets is refused while another one runs.
fn goal_starter(ctx: &SpokenContext<'_>, heard: &str) -> Option<Box<dyn FnOnce(String) -> bool + Send>> {
    #[cfg(windows)]
    {
        use oasis_platform::ports::SecretStore;
        let store = oasis_platform::windows::dpapi::DpapiSecretStore::new(ctx.shared.paths.secrets_folder());
        let key_for = |name: &str| store.get(name).ok().flatten().map(|k| k.trim().to_string()).filter(|k| !k.is_empty());
        let setup = crate::screen_control::planner::setup(ctx.settings, &key_for)?;
        let lane = ctx.jobs.ordered.clone();
        let act: crate::screen_control::planner::Act = Box::new(move |action: ButtonAction| {
            let what = format!("{} {}", action.kind, action.value);
            let _ = lane.send(Job { action, button: -1, what, allow_run_script: false, prepare: None, outcome: Outcome::Command("Goal".into()) });
        });
        let shared = Arc::clone(ctx.shared);
        let say: crate::screen_control::planner::Say = Box::new(move |text: String| shared.emit(EngineEvent::Note { text }));
        let inbox = ctx.shared.inbox.clone();
        let asker: crate::screen_control::Asker = Box::new(move |id, question| {
            let _ = inbox.send(crate::inbox::Input::ScreenAsk { id, question });
        });
        let shared = Arc::clone(ctx.shared);
        let show: crate::screen_control::planner::Show = Box::new(move |text: String, state: &'static str| shared.emit(EngineEvent::GoalStep { text, state: state.into() }));
        let (shared, log, heard) = (Arc::clone(ctx.shared), ctx.shared.paths.screen_control_log(), heard.to_string());
        Some(Box::new(move |goal: String| {
            if crate::screen_control::planner::running() {
                return false;
            }
            let model = setup.model.clone();
            if !crate::screen_control::planner::start(log, goal, setup, act, say, show, asker) {
                return false;
            }
            shared.emit(EngineEvent::VoiceCommand { heard, label: format!("Goal · {model}"), outcome: "ran".into(), detail: String::new() });
            true
        }))
    }
    #[cfg(not(windows))]
    {
        let _ = (ctx, heard);
        None
    }
}

/// An errand on a website: a fast model gives the plan and makes the choices, OASIS does the steps
/// (`screen_control::errand`): Groq's small fast model with a Groq key (the goals' or the speech
/// one), else the goal model. `false` (nothing done) when goals stay on this computer: then the
/// phrase goes the normal way.
#[cfg(windows)]
fn fast_errand(ctx: &SpokenContext<'_>, heard: &str, front_process: &str) -> bool {
    use crate::screen_control::errand::Chooser;
    use oasis_platform::ports::SecretStore;
    let store = oasis_platform::windows::dpapi::DpapiSecretStore::new(ctx.shared.paths.secrets_folder());
    let key_for = |name: &str| store.get(name).ok().flatten().map(|k| k.trim().to_string()).filter(|k| !k.is_empty());
    let Some(setup) = crate::screen_control::planner::setup(ctx.settings, &key_for) else { return false };
    let Some(fallback) = goal_starter(ctx, heard) else { return false };
    let chooser = match key_for(&oasis_core::voice::planner::key_name("groq")).or_else(|| key_for(oasis_platform::secrets::GROQ_API_KEY)) {
        Some(key) => Chooser::groq(key, Chooser { base: setup.base, model: setup.model, key: setup.key, quick: false, backup: None }),
        None => Chooser { base: setup.base, model: setup.model, key: setup.key, quick: false, backup: None },
    };
    ctx.shared.emit(EngineEvent::VoiceCommand { heard: heard.to_string(), label: "Errand".into(), outcome: "ran".into(), detail: String::new() });
    let (shared, jobs, said, front_process) = (Arc::clone(ctx.shared), ctx.jobs.clone(), heard.to_string(), front_process.to_string());
    let open: crate::screen_control::errand::Open = Box::new(move |url: String| {
        let (kind, value) = oasis_core::voice::command::apps::in_front_browser("OpenUrl", &url, &front_process).unwrap_or(("OpenUrl".into(), url));
        run_voice_action(&shared, &jobs, &ButtonAction { kind, value, steps: Vec::new() }, "Errand", &said);
    });
    let (shared, said) = (Arc::clone(ctx.shared), heard.to_string());
    crate::screen_control::errand::errand(ctx.shared.paths.screen_control_log(), heard.to_string(), chooser, open, fallback, Box::new(move |done: Result<(u64, String, String), String>| match done {
        Ok((_, did, _)) => shared.emit(EngineEvent::Note { text: did }),
        Err(why) => shared.emit(EngineEvent::VoiceCommand { heard: said, label: String::new(), outcome: "no_match".into(), detail: format!("Errand: {why}") }),
    }));
    true
}

/// Spoken text for a message or mail, cleaned as dictation in `style` is; empty stays empty.
fn said(settings: &Settings, raw: &str, style: oasis_core::speech::style::Style) -> String {
    if raw.trim().is_empty() {
        return String::new();
    }
    super::dictation::clean_dictation(settings, raw, style, &[], &mut Vec::new())
}

#[cfg(test)]
mod close_target_tests {
    use super::{close_target, said, ButtonAction, Settings};

    fn act(kind: &str, value: &str) -> ButtonAction {
        ButtonAction { kind: kind.into(), value: value.into(), steps: vec![] }
    }

    #[test]
    fn a_close_names_its_app_else_the_window_in_front_else_this_window() {
        assert_eq!(close_target(&act("CloseApp", "WhatsApp"), "x").as_deref(), Some("WhatsApp"));
        assert_eq!(close_target(&act("WindowCommand", "close|chrome"), "x").as_deref(), Some("chrome"));
        assert_eq!(close_target(&act("WindowCommand", "close|"), "Notepad").as_deref(), Some("Notepad"));
        assert_eq!(close_target(&act("WindowCommand", "close|"), "").as_deref(), Some("this window"));
        assert_eq!(close_target(&act("WindowCommand", "maximize|chrome"), "x"), None);
        assert_eq!(close_target(&act("LaunchApp", "chrome"), "x"), None);
    }

    #[test]
    fn said_text_is_cleaned_as_dictation() {
        use oasis_core::speech::style::Style;
        let settings = Settings::default();
        let msg = said(&settings, "uh when should I send you, let me know.", Style::Message);
        assert!(!msg.to_lowercase().contains("uh "), "{msg}");
        let msg = said(&settings, "I I will come by um five", Style::Message);
        assert!(!msg.contains("I I") && !msg.contains("um"), "{msg}");
        assert_eq!(said(&settings, "uh hello world", Style::Exact), "hello world");
        assert_eq!(said(&settings, "  ", Style::Mail), "");
    }
}
