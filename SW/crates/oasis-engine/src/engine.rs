//! The loop. See the crate docs.

use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant as StdInstant};

use oasis_app::{ArbiterHost, PadLink};
use oasis_core::bridge::{ConfigWhen, YouTubeWatchState};
use oasis_core::voice::command::decide::{decide, launch_target_exists, Decision, Evidence, Facts, Learning};
use oasis_core::voice::command::learn;
use oasis_core::voice::command::RouterSettings;
use oasis_core::voice::command::safety::steps_of;
use oasis_core::voice::command::{route, RunningApp};
use oasis_core::voice::lane::Lane;
use oasis_core::voice::{Focus, VoiceEvent};
use oasis_core::speech::pipeline as cleanup_pipeline;
use oasis_core::speech::style::Style;
use oasis_core::speech::{CleanupContext, CleanupRequest, GlossaryEntry};
use oasis_core::actions::{run_action, ActionBackend, ActionKind, ActionOutcome, ButtonAction};
use oasis_core::input::{ArbiterContext, ArbiterEffect, GestureClaimId, LabelPolicy, PadEvent};
use oasis_core::matching::ForegroundContext;
use oasis_core::Instant;
use oasis_platform::browser_bridge::{write_token_files, BridgeEvent, BridgeServer};
use oasis_platform::extension_install;
use oasis_platform::foreground::{ForegroundTracker, WindowSource};
use oasis_platform::pad_connector::{ConnectorEvent, PadConnector};
use oasis_platform::paths::OasisPaths;
use oasis_platform::ports::{ButtonSource, ForegroundApp, ForegroundInfo, PadTransport, PlatformResult};
use oasis_platform::profile_store::{LoadOutcome, ProfileStore, SaveError, SettingsIntegrity};
use oasis_platform::security_log::SecurityLog;
use oasis_platform::trusted_device::TrustedDevice;
use oasis_settings::arbiter_bridge::arbiter_config;
use oasis_settings::edit::EditError;
use oasis_settings::matcher::{has_panel_profiles, has_url_based_profiles, matching_profile, resolve_active_profile};
use oasis_settings::youtube::{bridge_enabled, bridge_port, extension_settings, gestures_active};
use oasis_settings::input::InputSettings;
use oasis_settings::voice::VoiceSettings;
use oasis_settings::voice_commands::{
    approval_mode, lexicon as voice_lexicon, router_settings as voice_router_settings, trusted_targets,
};
use oasis_settings::Settings;

use crate::reminders::Reminders;
use crate::use_counts::UseCounts;
use oasis_core::voice::command::reminders::{self as phrases, LocalTime};
use crate::events::{EngineEvent, EngineStatus, FrontApp, Press};
use crate::inbox::{FrontAsk, FrontSnapshot, Input};
use crate::voice::{Heard, Voice, VoiceContext, VoiceParts};

// The engine's features, one file each in `engine/`. They share this module's names (`use super::*`).
mod answer;
mod bridge;
mod dictation;
mod dispatch;
mod handle;
mod layouts;
mod media_wait;
mod parts;
mod spoken;
mod worker;

pub use handle::{start, EngineHandle, LearnedEntry};
pub use parts::{
    BackendContext, BackendFactory, BridgeConfig, ChangeError, EngineConfig, EngineError, EngineParts, ForegroundProbe,
};
pub(crate) use dictation::dictation_style;
use self::{answer::*, bridge::*, dictation::*, dispatch::*, handle::*, layouts::*, media_wait::*, spoken::*, worker::*};

/// How often the loop looks at the voice session while it records or transcribes: the loudness
/// for the pill (every 50 ms), pieces of the recording (every 250 ms) and finished text.
const VOICE_TICK: Duration = Duration::from_millis(25);
/// How often the loop looks whether the next request of a split phrase may start, and how long
/// OASIS must have been idle first (an app the last request opened comes to the front meanwhile).
const PIECE_TICK: Duration = Duration::from_millis(250);
const PIECE_GAP: Duration = Duration::from_secs(1);
/// The gap after a request that opened nothing: only enough for its keys to land (live mode felt
/// slow with a second after every request, owner 2026-12-16).
const QUICK_GAP: Duration = Duration::from_millis(250);

/// The gesture rules from the settings, with no double-click lock while live mode is on.
fn gesture_config(settings: &Settings, voice_ready: bool) -> oasis_core::input::ArbiterConfig {
    let mut config = arbiter_config(settings, voice_ready);
    config.voice_lock = !crate::screen_control::live_set(settings);
    config
}

/// Whether a request may open or bring forward a window, which the next one may act on.
fn opens_a_window(text: &str) -> bool {
    let t = text.trim().trim_start_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    ["open", "launch", "start", "switch to", "go to", "focus", "show me", "bring up"].iter().any(|v| t.starts_with(v))
}

/// How often the loop looks for an outside edit of `profiles.json`.
/// Used only when the folder watcher could not start.
const DISK_CHECK_EVERY: Duration = Duration::from_millis(1500);
/// With the watcher running, a look now and then in case Windows missed a change (a network drive).
const DISK_SAFETY_NET: Duration = Duration::from_secs(30);

// ---- the loop --------------------------------------------------------------------------------

/// The optional parts of the loop, bundled so it takes few arguments.
struct LoopExtras {
    bridge_config: Option<BridgeConfig>,
    voice_parts: Option<VoiceParts>,
    startup_setup_at: Option<StdInstant>,
    buttons: Option<Box<dyn ButtonSource>>,
}

/// A press or label peek waiting for the front thread's read of what is in front.
enum Need {
    Tap(Gesture),
    /// Show the labels for `duration`; `only_if_clear`: not if labels already show (the YouTube near-end peek).
    Peek { duration: Duration, watch_token: String, only_if_clear: bool },
    /// A finished recording: typed or run against what is in front when it was handed over.
    Heard(Heard),
}

/// A capture the gesture rules began, waiting for "typed or a command?" from the front thread. Its
/// voice requests wait with it, in order; the microphone is already open (the pre-roll).
struct HeldCapture {
    requests: Vec<VoiceEvent>,
    /// The start of the press line for the timing log; the focus time is added with the answer.
    press_line: Option<String>,
    /// When it began: the answer is not waited for past `CAPTURE_WAIT` (see the loop).
    since: StdInstant,
}

/// The longest a recording's start waits for the front thread (UI Automation can hang on a
/// misbehaving program). Then it is typed, and the release that queued behind it goes through.
const CAPTURE_WAIT: Duration = Duration::from_millis(1500);

/// Past every button: the spoken "cancel" to "which one?".
const NO_BUTTON: usize = 99;

/// How long after the talk button moved, while scrolling, a phrase still counts as said with it.
const TALK_IN_SCROLL: Duration = Duration::from_secs(5);

fn run_loop<T: PadTransport + 'static>(
    shared: &Arc<Shared>,
    connector: PadConnector<T>,
    foreground: Box<dyn ForegroundProbe>,
    jobs: &Jobs,
    inbox: Receiver<Input>,
    extras: LoopExtras,
) {
    let LoopExtras { bridge_config, mut voice_parts, mut startup_setup_at, buttons } = extras;
    let mut seen = shared.generation.load(Ordering::SeqCst);
    let mut settings = shared.settings().clone();
    let mut verified = shared.integrity_ok.load(Ordering::SeqCst);
    let start = StdInstant::now();

    // Looking for the pad holds a thread for up to 1.5 s, so the pad has a thread of its own.
    let (power, power_rx) = mpsc::channel::<crate::inbox::PadAsk>();
    let pad_thread = crate::inbox::spawn_pad(connector, start, power_rx, shared.inbox.clone());
    // Reading what is in front goes through UI Automation and can take a second: only the front
    // thread does it. The loop asks it and handles the answer (presses, peeks, spoken phrases).
    let focus_probe = voice_parts
        .as_mut()
        .map(|p| std::mem::replace(&mut p.editable_focus, Box::new(|| Focus::NotEditable)))
        .unwrap_or_else(|| Box::new(|| Focus::NotEditable));
    let (front, front_rx) = mpsc::channel::<FrontAsk>();
    let front_thread = crate::inbox::spawn_front(foreground, focus_probe, front_rx, shared.inbox.clone());

    // Which ways of pressing the buttons are on: the pad, and the keyboard.
    let mut buttons = buttons;
    if let Some(source) = buttons.as_mut() {
        let inbox = shared.inbox.clone();
        source.set_wake(Arc::new(move || {
            let _ = inbox.send(Input::Wake);
        }));
    }
    let mut input = InputSettings::from(&settings);
    let mut hardware_was_on = true;
    // The trusted pad's pairing problem last shown in the pop-up (`PadPairFailed`); cleared on connect.
    let mut pair_asked: Option<String> = None;
    let mut held = shared.keys_held.load(Ordering::SeqCst);
    apply_input(&mut buttons, &input, shared);

    // Push-to-talk needs voice switched on and a speech model present; the gesture rules only
    // arm it then.
    let mut voice = voice_parts.map(Voice::new);
    let mut voice_ready = voice.as_ref().is_some_and(|v| v.ready(&settings));
    report_voice_state(shared, voice.as_ref(), &settings);
    // Load the speech model now, not on the first recording (VOICE_DECISIONS.md V9).
    if let Some(voice) = voice.as_mut() {
        voice.warm(&settings);
    }

    let mut link = PadLink::new();
    let mut arbiter = ArbiterHost::new(gesture_config(&settings, voice_ready), true);
    let mut context = ArbiterContext::desktop();
    context.execution_allowed = verified;
    arbiter.set_context(context);
    let _ = front.send(FrontAsk::Profiles {
        url: has_url_based_profiles(&settings.profiles),
        panel: has_panel_profiles(&settings.profiles),
    });

    // When the labels now on screen go away, if any.
    let mut peek_until: Option<Instant> = None;
    // A pad button was let go during this pass (see the push-to-talk pre-roll).
    let mut pending_release = false;
    // When the talk button last went down and how long the pre-roll took to open the mic, for the
    // press line in the timing log.
    let mut talk_down: Option<(StdInstant, u64)> = None;
    // "Voice is getting ready: 48%" is on the overlay (the talk button was pressed during the download).
    let mut getting_ready_shown = false;
    // A spoken command waiting for the pad to say yes or no.
    let mut pending: Option<Pending> = None;
    // Presses and peeks asked of the front thread, oldest first; its answers come in this order.
    let mut asked: VecDeque<Need> = VecDeque::new();
    // The rest of a phrase that held several requests (screen control's rule splitter), run one at a
    // time; and when OASIS last had something going (a question, a task, a phrase in line).
    let mut pieces: VecDeque<crate::voice::Heard> = VecDeque::new();
    let mut busy_at = StdInstant::now();
    // The live-mode phase last shown.
    let mut live_phase = "off";
    // Live requests in line, and whether "wait" holds the line: shown beside the face.
    let mut live_line = (0usize, false);
    let mut line_held = false;
    // When the talk button was last used while the microphone was open only to hear "stop" (scrolling).
    let mut talk_in_scroll: Option<StdInstant> = None;
    // The gap the request now running needs before the next one starts.
    let mut gap = PIECE_GAP;
    let mut capture: Option<HeldCapture> = None;
    // Wispr Flow's talk key while the talk button holds it down (Wispr Flow mode); empty otherwise.
    let mut wispr_held: Vec<u16> = Vec::new();
    // The media sessions paused while Wispr Flow's key is held in live mode, to play again at let-go.
    let mut wispr_paused: Vec<String> = Vec::new();
    // Live mode waits while a video or a song plays (L6).
    let mut media_wait = MediaWait::default();
    // What the live block last allowed, so each change is logged once.
    let mut live_could_record = true;
    // What is in front, as the front thread last saw it (at most `FRONT_WATCH_EVERY` old): only for
    // the YouTube gestures, which must be judged the moment a button goes down.
    let mut front_now = ForegroundInfo::default();

    // The browser extension: what YouTube is doing decides which set of buttons a profile shows,
    // and whether the hidden YouTube gestures are live.
    let mut bridge: Option<(BridgeServer, u16)> = None;
    sync_bridge(shared, bridge_config.as_ref(), &settings, &mut bridge);
    crate::polish::sync(&shared.paths.models_folder(), &settings);
    crate::screen_control::sync(&shared.paths.models_folder(), &settings);
    sync_preferences(&settings);
    let mut watch = YouTubeWatchState::default();
    let mut last_near_end = String::new();

    // profiles.json is checked for outside edits (the C# app, a text editor) when Windows reports a
    // write in its folder. Without the watcher the check falls back to a couple of times a second.
    #[cfg(windows)]
    let settings_watch = {
        let inbox = shared.inbox.clone();
        let file = shared.paths.profiles();
        let started = match file.parent() {
            Some(dir) => oasis_win::watch::FolderWatch::start(dir, move || {
                let _ = inbox.send(Input::SettingsFileChanged);
            })
            .map_err(|e| e.to_string()),
            None => Err("no folder".to_string()),
        };
        started
            .map_err(|why| {
                SecurityLog::at(shared.paths.security_log())
                    .write(&format!("The settings folder cannot be watched ({why}), so profiles.json is checked every 1.5 seconds."));
            })
            .ok()
    };
    #[cfg(not(windows))]
    let settings_watch: Option<()> = None;
    let disk_every = if settings_watch.is_some() { DISK_SAFETY_NET } else { DISK_CHECK_EVERY };
    let mut next_disk_check = StdInstant::now() + disk_every;
    let mut last_tried = None;
    let mut next_reminder_check = StdInstant::now();
    let mut last_front: Option<ForegroundInfo> = None;
    let mut next_meeting_check = StdInstant::now();
    let mut next_meeting_refresh = StdInstant::now();
    // The first memory line a minute after start, when the models have loaded.
    let mut next_history_sweep = StdInstant::now() + Duration::from_secs(30);
    let mut next_memory_log = StdInstant::now() + Duration::from_secs(60);

    // A deadline as a clock time, rounded up to the whole millisecond `now` is counted in, so the
    // loop never wakes a moment early and finds nothing due.
    let at = |time: Instant| start + Duration::from_millis(u64::try_from(time.0).unwrap_or(0).div_ceil(1_000_000));
    while !shared.stop.load(Ordering::SeqCst) {
        // Sleep until something arrives or the next thing is due. The checks below run at least
        // once a second, so there is always a deadline.
        let voice_busy = voice.as_ref().is_some_and(|v| !v.is_idle());
        let due = [
            Some(next_meeting_check),
            Some(next_reminder_check),
            Some(next_disk_check),
            Some(next_history_sweep),
            Some(next_memory_log),
            startup_setup_at,
            arbiter.timers().next_deadline().map(at),
            peek_until.map(at),
            pending.as_ref().map(|ask| at(ask.until)),
            voice_busy.then(|| StdInstant::now() + VOICE_TICK),
            (!pieces.is_empty()).then(|| StdInstant::now() + PIECE_TICK),
        ]
        .into_iter()
        .flatten()
        .min()
        .unwrap_or_else(StdInstant::now);
        let mut inputs: Vec<Input> = Vec::new();
        match inbox.recv_timeout(due.saturating_duration_since(StdInstant::now())) {
            Ok(input) => inputs.push(input),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        inputs.extend(inbox.try_iter());
        if shared.stop.load(Ordering::SeqCst) {
            break;
        }

        if startup_setup_at.is_some_and(|at| StdInstant::now() >= at) {
            startup_setup_at = None;
            if verified && shared.live.load(Ordering::SeqCst) {
                if let Some(setup) = oasis_settings::quick_launch::startup_setup(&settings) {
                    let action = ButtonAction { kind: ActionKind::QuickLaunch.as_str().into(), value: setup.id, steps: vec![] };
                    let _ = jobs.send(Job { action, button: -1, what: "start-up setup".into(), allow_run_script: false, prepare: None, outcome: Outcome::None });
                }
            }
        }
        if StdInstant::now() >= next_meeting_check {
            next_meeting_check = StdInstant::now() + Duration::from_secs(2);
            if let Some(meetings) = shared.meetings.clone() {
                let now = crate::spotify::now_unix();
                if StdInstant::now() >= next_meeting_refresh {
                    next_meeting_refresh = StdInstant::now() + Duration::from_secs(60);
                    // The network can be slow: ask on a thread of its own.
                    let background = Arc::clone(&meetings);
                    thread::spawn(move || background.refresh(now));
                }
                let section = oasis_settings::meetings::MeetingSettings::from(&settings);
                if let Some(due) = meetings.due_reminder(now, section.reminders_enabled, section.reminder_minutes_before) {
                    let offset = local_now().offset_secs;
                    shared.emit(EngineEvent::MeetingReminder {
                        title: due.title.clone(),
                        when: oasis_core::meetings::range_text(&due, offset),
                        message: oasis_core::meetings::reminder_text(&due, now),
                        can_join: !due.join_url.trim().is_empty(),
                    });
                }
            }
        }
        if StdInstant::now() >= next_reminder_check {
            next_reminder_check = StdInstant::now() + Duration::from_secs(1);
            fire_due_reminders(shared, jobs);
        }
        if StdInstant::now() >= next_history_sweep {
            next_history_sweep = StdInstant::now() + Duration::from_secs(3600);
            let now = local_now();
            crate::history::sweep(&shared.paths.dictation_history_folder(), now.unix, now.offset_secs, oasis_settings::voice::VoiceSettings::from(&settings).keep_recordings_days);
        }
        if StdInstant::now() >= next_disk_check {
            next_disk_check = StdInstant::now() + disk_every;
            let changed = shared.store().changed_on_disk();
            if changed.is_some() && changed != last_tried {
                last_tried = changed;
                match shared.reload_from_disk() {
                    Ok(()) => shared.emit(EngineEvent::Note {
                        text: "profiles.json was changed by another program, so OASIS loaded it again.".into(),
                    }),
                    Err(e) => shared.emit(EngineEvent::Note {
                        text: format!("profiles.json changed but could not be read, so the old settings stay: {e}"),
                    }),
                }
            }
        }
        // New settings were saved or reloaded: take them up before the next event.
        let generation = shared.generation.load(Ordering::SeqCst);
        if generation != seen {
            seen = generation;
            settings = shared.settings().clone();
            let chosen = InputSettings::from(&settings);
            let held_now = shared.keys_held.load(Ordering::SeqCst);
            if chosen != input || held_now != held {
                input = chosen;
                held = held_now;
                apply_input(&mut buttons, &input, shared);
            }
            verified = shared.integrity_ok.load(Ordering::SeqCst);
            voice_ready = voice.as_ref().is_some_and(|v| v.ready(&settings));
            report_voice_state(shared, voice.as_ref(), &settings);
            if let Some(voice) = voice.as_mut() {
                voice.warm(&settings);
            }
            arbiter.set_config(gesture_config(&settings, voice_ready));
            context.execution_allowed = verified;
            arbiter.set_context(context);
            let _ = front.send(FrontAsk::Profiles {
                url: has_url_based_profiles(&settings.profiles),
                panel: has_panel_profiles(&settings.profiles),
            });
            // Matched again against the profiles in force, so a profile made while OASIS is in
            // front is the one for that app straight away.
            report_front(shared, &settings, last_front.as_ref());
            sync_bridge(shared, bridge_config.as_ref(), &settings, &mut bridge);
            crate::polish::sync(&shared.paths.models_folder(), &settings);
            crate::screen_control::sync(&shared.paths.models_folder(), &settings);
            sync_preferences(&settings);
        }
        // With the pad off the pad thread lets go of it and stops looking.
        if input.hardware != hardware_was_on {
            hardware_was_on = input.hardware;
            let _ = power.send(crate::inbox::PadAsk::Power(input.hardware));
            let status = if input.hardware { "Scanning" } else { "Off" };
            shared.update(|s| {
                s.pad = status.into();
                s.pad_refused = None;
            });
            shared.emit(EngineEvent::PadStatus { status: status.into() });
        }

        let now = Instant::from_millis(start.elapsed().as_millis() as i64);
        let mut connector_events = Vec::new();
        let mut answers = Vec::new();
        let mut captured = None;
        for input in inputs {
            match input {
                Input::Wake => {}
                // OASIS's own saves land here too: `changed_on_disk` knows them and says nothing.
                Input::SettingsFileChanged => next_disk_check = StdInstant::now(),
                Input::Pad(event) => connector_events.push(event),
                Input::Front(info) => {
                    // Remember the last app that was not OASIS: the window offers to make it a profile.
                    if !is_oasis(&info) && !info.process.is_empty() {
                        last_front = Some(info.clone());
                        report_front(shared, &settings, last_front.as_ref());
                    }
                    front_now = info;
                }
                Input::ForPress(info, focus) => answers.push((info, focus)),
                Input::Capture { focus, focus_ms } => captured = Some((focus, focus_ms)),
                // Not while another question is up or a recording is going: the offer is simply dropped.
                Input::MicOffer(name) if pending.is_none() && !voice_busy => {
                    context.confirmation_pending = true;
                    arbiter.set_context(context);
                    shared.emit(EngineEvent::MicOffer { name: name.clone() });
                    pending = Some(Pending {
                        action: ButtonAction::default(),
                        steps: Vec::new(),
                        summary: String::new(),
                        heard: name.clone(),
                        label: String::new(),
                        until: now.plus(MIC_OFFER_TIMEOUT),
                        mic: Some(name),
                        unsure: None,
                        options: Vec::new(),
                    });
                }
                Input::MicOffer(_) => {}
                Input::ScreenMessageTyped { id, name, text } if pending.is_none() => {
                    context.confirmation_pending = true;
                    arbiter.set_context(context);
                    // Short: the text is already in the message box for the user to read (owner 2026-12-16).
                    let summary = "Send it?".to_string();
                    shared.emit(EngineEvent::Confirm { summary: summary.clone(), close: None, choices: Vec::new() });
                    pending = Some(Pending {
                        action: ButtonAction { kind: "ScreenMessage".into(), value: id.to_string(), steps: vec![] },
                        steps: Vec::new(),
                        summary,
                        heard: text,
                        label: format!("Send to {name}"),
                        until: now.plus(spoken::CONFIRM_TIMEOUT),
                        mic: None,
                        unsure: None,
                        options: Vec::new(),
                    });
                }
                // Another question is up: the text stays typed, not sent.
                Input::ScreenMessageTyped { .. } => {}
                Input::ScreenAsk { id, question } => {
                    let action = ButtonAction { kind: "ScreenConfirm".into(), value: id.to_string(), steps: vec![] };
                    if pending.is_some() {
                        // Another question is up: the task stops rather than guess.
                        crate::screen_control::decline(&action);
                    } else {
                        context.confirmation_pending = true;
                        arbiter.set_context(context);
                        shared.emit(EngineEvent::Confirm { summary: question.clone(), close: None, choices: Vec::new() });
                        pending = Some(Pending {
                            action,
                            steps: Vec::new(),
                            summary: question.clone(),
                            heard: question,
                            label: "Confirm".into(),
                            until: now.plus(spoken::CONFIRM_TIMEOUT),
                            mic: None,
                            unsure: None,
                            options: Vec::new(),
                        });
                    }
                }
                Input::PadChoice(ask) => {
                    if matches!(ask, crate::inbox::PadAsk::Forget) {
                        shared.update(|s| {
                            s.pad_refused = None;
                            s.pad_trusted = false;
                        });
                        pair_asked = None;
                    }
                    let _ = power.send(ask);
                }
                Input::YouTube(event) => {
                    if oasis_core::bridge::youtube_watch::near_end_peek(&event, &mut last_near_end) && peek_until.is_none() && verified {
                        let _ = front.send(FrontAsk::Press { read: labels_possible(&settings) });
                        let watch_token = watch.current_when_token().to_string();
                        asked.push_back(Need::Peek { duration: Duration::from_secs(12), watch_token, only_if_clear: true });
                    }
                    if let Some(body) = oasis_core::bridge::youtube_watch::ended_notice(&event) {
                        shared.emit(EngineEvent::Notice { title: "YouTube ended".into(), body });
                    }
                    if watch.apply(&event) {
                        let (token, title) = (watch.current_when_token().to_string(), watch.title.clone());
                        shared.update(|s| {
                            s.youtube = token.clone();
                            s.youtube_title = title.clone();
                        });
                        shared.emit(EngineEvent::YouTube { token, title });
                    }
                }
            }
        }
        let watch_token = watch.current_when_token();

        let mut effects: Vec<ArbiterEffect> = Vec::new();

        if peek_until.is_some_and(|until| now >= until) {
            peek_until = None;
            context.labels_on_screen = false;
            arbiter.set_context(context);
            shared.emit(EngineEvent::HideLabels);
        }

        // What went down or up this turn, from the pad and from the keyboard, judged together.
        let mut pad_events: Vec<PadEvent> = Vec::new();
        for event in connector_events {
            match event {
                // A look that was under way when the pad was switched off must not say "Connected".
                ConnectorEvent::Status(_) | ConnectorEvent::UnavailableReason(_) | ConnectorEvent::ConnectRefused(_)
                    if !input.hardware => {}
                ConnectorEvent::Status(status) => {
                    shared.update(|s| s.pad = status.as_str().to_string());
                    shared.emit(EngineEvent::PadStatus { status: status.as_str().to_string() });
                }
                ConnectorEvent::UnavailableReason(reason) => {
                    shared.update(|s| s.last_error = Some(reason.clone()));
                    shared.emit(EngineEvent::PadUnavailable { reason });
                }
                // Only the status line: it repeats on every retry, so no event or log line.
                ConnectorEvent::ConnectRefused(reason) => shared.update(|s| s.pad_refused = Some(reason)),
                ConnectorEvent::PairFailed { .. } if !input.hardware => {}
                // The trusted pad's refusal repeats on every retry: the pop-up hears each new reason once.
                ConnectorEvent::PairFailed { id, reason, trusted } => {
                    if !trusted || pair_asked.as_ref() != Some(&reason) {
                        if trusted {
                            pair_asked = Some(reason.clone());
                        }
                        shared.emit(EngineEvent::PadPairFailed { id, reason, trusted });
                    }
                }
                ConnectorEvent::Connected { name } => {
                    pair_asked = None;
                    shared.update(|s| {
                        s.pad_name = Some(name.clone());
                        s.pad_refused = None;
                        s.pad_trusted = true;
                    });
                    shared.emit(EngineEvent::PadConnected { name });
                }
                ConnectorEvent::Rssi(_) => {}
                ConnectorEvent::DiscoveredPad { .. } if !input.hardware => {}
                ConnectorEvent::DiscoveredPad { id, name, rssi } => shared.emit(EngineEvent::PadFound { id, name, rssi }),
                ConnectorEvent::Disconnected => {
                    shared.update(|s| {
                        s.pad_name = None;
                        s.battery_percent = None;
                        s.charging = false;
                        s.latency_ms = None;
                    });
                    shared.emit(EngineEvent::PadLost);
                    shared.low_battery_warned.store(false, Ordering::SeqCst);
                    pad_events.push(link.on_disconnected());
                }
                ConnectorEvent::Notification(bytes) => {
                    let (events, telemetry_changed) = link.on_notification(&bytes, now);
                    pad_events.extend(events);
                    if telemetry_changed {
                        report_telemetry(shared, &link);
                    }
                }
            }
        }
        // The keyboard's buttons join the pad's.
        if let Some(source) = buttons.as_mut() {
            for (button, down) in source.drain() {
                let id = oasis_core::ButtonId(i32::from(button));
                pad_events.push(if down { PadEvent::Down(id, now) } else { PadEvent::Up(id, now) });
            }
        }
        // The pad and the keyboard's buttons run their actions on every window, OASIS's own included.
        for pad_event in pad_events {
            match pad_event {
                PadEvent::Down(b, _) => {
                    shared.emit(EngineEvent::PadButton {
                        button: (b.0 + 1) as u8,
                        down: true,
                    });
                    // Hold-2× and double-click volume are live only on a playing
                    // YouTube watch page in front, so look before the press is judged.
                    let active = is_youtube_gesture_button(&settings, b.0)
                        && gestures_active(&settings, &watch, &ForegroundContext::from(&front_now));
                    if context.youtube_gestures_active != active {
                        context.youtube_gestures_active = active;
                        arbiter.set_context(context);
                    }
                    // Voice is on but its model is still downloading: say so instead of nothing.
                    if !voice_ready && is_talk_button(&settings, b.0) && VoiceSettings::from(&settings).enabled {
                        if let Some(percent) = crate::model_download::progress() {
                            shared.emit(EngineEvent::Voice { phase: format!("getting_ready:{percent}") });
                            getting_ready_shown = true;
                        }
                    }
                    // Start listening before the hold is recognised, so the first
                    // words are not lost.
                    // Not in Wispr Flow mode: Wispr Flow records, and only once the hold is recognised.
                    if let (true, Some(voice)) = (voice_ready && is_talk_button(&settings, b.0) && !crate::wispr::chosen(&settings), voice.as_mut()) {
                        // Wakes an idle Bluetooth speaker during the hold, so the start cue (which has
                        // no lead-in of its own any more) is heard the moment the hold is recognised.
                        cue(&settings, VOICE_WAKE);
                        let down = StdInstant::now();
                        voice.preroll(&settings);
                        talk_down = Some((down, down.elapsed().as_millis() as u64));
                    }
                }
                PadEvent::Up(b, _) => {
                    shared.emit(EngineEvent::PadButton {
                        button: (b.0 + 1) as u8,
                        down: false,
                    });
                    if std::mem::take(&mut getting_ready_shown) {
                        shared.emit(EngineEvent::Voice { phase: "idle".into() });
                    }
                    pending_release = true;
                }
                _ => {}
            }
            arbiter.apply(pad_event, now, None, None, &mut |e| effects.push(e.clone()));
        }
        arbiter.fire_due(now, &mut |e| effects.push(e.clone()));

        // Push-to-talk: begin or end a capture as the gesture rules say. Whether this recording is
        // typed or run as a command is decided once, from the program and focus in front, on the
        // front thread; the capture waits for that answer.
        let mut voice_requests: Vec<VoiceEvent> = Vec::new();
        // Wispr Flow mode (owner 2026-12-17): a hold of the talk button, or its double-click lock, holds
        // Wispr Flow's own key instead of recording here; a click (Accept, Run) never starts a capture.
        // Its text comes back through `oasis_win::wispr`, so OASIS records nothing itself.
        let voice_events = |e: &ArbiterEffect| matches!(e, ArbiterEffect::StartVoiceCapture | ArbiterEffect::EndVoiceCapture | ArbiterEffect::CancelVoiceCapture);
        if effects.iter().any(voice_events) || !wispr_held.is_empty() {
            if crate::wispr::chosen(&settings) && !voice.as_ref().is_some_and(|v| v.is_live()) {
                let log = |line: &str| SecurityLog::at(shared.paths.voice_timing_log()).write(line);
                for effect in &effects {
                    match effect {
                        ArbiterEffect::StartVoiceCapture => {
                            // Still held from before (should not happen): let go first, or Wispr Flow sees no new press.
                            if !wispr_held.is_empty() {
                                oasis_win::wispr::hold_talk(&std::mem::take(&mut wispr_held), false);
                                log("wispr key was still held: let go first");
                            }
                            wispr_held = crate::wispr::talk_keys();
                            oasis_win::wispr::hold_talk(&wispr_held, true);
                            log(&format!("wispr key down keys={:?} question_open={}", wispr_held, context.confirmation_pending));
                            crate::screen_control::wake(); // stopped as unused: starts while the user talks
                            // Live mode is on, so media plays only while it waits (L6): pause it while Wispr
                            // Flow listens, as push-to-talk on this computer does. Added to: a key held from before kept its media paused.
                            if crate::screen_control::live_on() {
                                wispr_paused.extend(oasis_win::media::pause_playing());
                            }
                        }
                        ArbiterEffect::EndVoiceCapture | ArbiterEffect::CancelVoiceCapture => {
                            if !wispr_held.is_empty() {
                                oasis_win::wispr::hold_talk(&std::mem::take(&mut wispr_held), false);
                                log("wispr key up");
                            }
                            if !wispr_paused.is_empty() {
                                oasis_win::media::resume(std::mem::take(&mut wispr_paused));
                            }
                        }
                        _ => {}
                    }
                }
                effects.retain(|e| !voice_events(e));
            } else if !wispr_held.is_empty() {
                // Wispr Flow was switched off while its key was held: let it go.
                oasis_win::wispr::hold_talk(&std::mem::take(&mut wispr_held), false);
                if !wispr_paused.is_empty() {
                    oasis_win::media::resume(std::mem::take(&mut wispr_paused));
                }
            }
        }
        let begins = effects.iter().any(|e| matches!(e, ArbiterEffect::StartVoiceCapture));
        if let (true, Some(voice)) = (begins, voice.as_ref()) {
            // The start sound and the pill come first, so the user knows at once they can talk:
            // the focus question can take up to 250 ms and pausing media longer still.
            // "listening" and "dictating" look the same; the session's own event follows.
            if voice_ready {
                cue(&settings, VOICE_IN);
            }
            let cue_at = StdInstant::now();
            if voice_ready && voice.is_idle() {
                shared.emit(EngineEvent::Voice { phase: "listening".into() });
            }
            let shown_at = StdInstant::now();
            let _ = front.send(FrontAsk::Capture(Box::new(settings.clone())));
            let press_line = talk_down.take().map(|(down, mic_open_ms)| {
                let since = |at: StdInstant| at.saturating_duration_since(down).as_millis();
                format!("press cue_ms={} hud_ms={} mic_open_ms={mic_open_ms}", since(cue_at), since(shown_at))
            });
            // Not replaced while one still waits: that would drop its queued release.
            if capture.is_none() {
                capture = Some(HeldCapture { requests: Vec::new(), press_line, since: StdInstant::now() });
            }
        }
        // Live mode owns the microphone: the talk button starts, ends or cancels nothing meanwhile, so
        // the pad's buttons stay free for questions (owner 2026-12-16).
        if voice.as_ref().is_some_and(|v| v.is_live()) {
            // Listening only for "stop" (scrolling, live mode off): the button works as always. Letting it
            // go hands over what was said, and that may be any command.
            let for_stop = shared.scrolling.load(Ordering::SeqCst) && !crate::screen_control::live_on();
            if for_stop && effects.iter().any(|e| matches!(e, ArbiterEffect::StartVoiceCapture | ArbiterEffect::EndVoiceCapture)) {
                talk_in_scroll = Some(StdInstant::now());
            }
            effects.retain(|e| match e {
                ArbiterEffect::EndVoiceCapture => for_stop,
                ArbiterEffect::StartVoiceCapture | ArbiterEffect::CancelVoiceCapture => false,
                _ => true,
            });
        }
        // Button 2 cancelled the recording: what live mode still had in line goes too.
        if effects.iter().any(|e| matches!(e, ArbiterEffect::CancelVoiceCapture)) {
            pieces.retain(|p| !p.live);
            #[cfg(windows)]
            if crate::screen_control::planner::stop() {
                shared.emit(EngineEvent::GoalStep { text: String::new(), state: "done".into() });
            }
        }
        effects.retain(|effect| match effect {
            ArbiterEffect::StartVoiceCapture => {
                voice_requests.push(VoiceEvent::BeginRequested {
                    at: now,
                    enabled: voice_ready,
                    model_ready: voice_ready,
                    // Set when the front thread answers (see `HeldCapture`).
                    dictate: true,
                });
                false
            }
            ArbiterEffect::EndVoiceCapture => {
                voice_requests.push(VoiceEvent::EndRequested { at: now });
                false
            }
            ArbiterEffect::CancelVoiceCapture => {
                voice_requests.push(VoiceEvent::CancelRequested);
                false
            }
            _ => true,
        });
        if let Some(voice) = voice.as_mut() {
            let emit = |event: EngineEvent| shared.emit(event);
            let youtube_playing = watch_token == ConfigWhen::PLAYING;
            let ctx = VoiceContext {
                emit: &emit,
                settings: &settings,
                bridge: bridge.as_ref().map(|(server, _)| server),
                youtube_playing,
                log: &|line| SecurityLog::at(shared.paths.voice_timing_log()).write(line),
            };
            match capture.as_mut() {
                Some(waiting) => waiting.requests.append(&mut voice_requests),
                None => {
                    for request in voice_requests {
                        voice.request(request, now, &ctx);
                    }
                }
            }
            let timed_out = capture.as_ref().is_some_and(|c| c.since.elapsed() >= CAPTURE_WAIT);
            if captured.is_none() && timed_out {
                captured = Some((Focus::Editable, CAPTURE_WAIT.as_millis()));
            }
            if let Some((focus, focus_ms, waiting)) = captured.and_then(|(d, f)| Some((d, f, capture.take()?))) {
                // One line per capture start: where the time between the press and the feedback went.
                if let Some(line) = waiting.press_line {
                    SecurityLog::at(shared.paths.voice_timing_log()).write(&format!("{line} focus_ms={focus_ms} focus={focus:?}"));
                }
                voice.set_focus(focus);
                for mut request in waiting.requests {
                    if let VoiceEvent::BeginRequested { dictate: typed, .. } = &mut request {
                        *typed = focus == Focus::Editable;
                    }
                    voice.request(request, now, &ctx);
                }
                // A double-click lock: tell the pill to show the tick and cross. It stays "locked" on
                // the page until the phase goes to thinking or idle.
                if matches!(arbiter.state(), oasis_core::input::PadState::VoiceLocked) {
                    shared.emit(EngineEvent::Voice { phase: "locked".into() });
                }
            }
            // A button was let go without the hold becoming a capture: drop the pre-roll. Not while a
            // capture waits for its answer: the pre-roll is its recording.
            if capture.is_none() && std::mem::take(&mut pending_release) {
                voice.discard_preroll();
            }
            // Live mode follows its switch: on while screen control and voice are ready, off otherwise.
            // A push-to-talk recording under way finishes first. While a video or a song plays it waits,
            // and the talk button is push-to-talk (L6).
            // Scrolling until told to stop listens too, whatever plays, for "stop" (`Shared::scrolling`).
            if shared.scrolling.load(Ordering::SeqCst) && !shared.live.load(Ordering::SeqCst) {
                spoken::steer_scroll(shared, jobs, oasis_core::voice::scroll::Scroll::Stop, "", true);
            }
            let scrolling = shared.scrolling.load(Ordering::SeqCst);
            let live_wanted = voice_ready && (scrolling || crate::screen_control::live_on());
            let playing = if live_wanted && !scrolling { media_playing() } else { None };
            if crate::screen_control::take_resume() {
                media_wait.resume(now);
                (ctx.log)("live resumed by the user: listens while this media plays");
            }
            let held = !scrolling && crate::screen_control::live_held();
            let may_record = media_wait.may_record(now, playing.is_some(), !voice.is_idle() || capture.is_some() || !wispr_held.is_empty()) && !held;
            if live_wanted && may_record != live_could_record {
                (ctx.log)(&match playing {
                    _ if may_record => "live listens again".to_string(),
                    _ if held => "live waits: paused by the user".to_string(),
                    Some(source) => format!("live waits: media plays ({source})"),
                    None => "live waits: push-to-talk during the wait".to_string(),
                });
            }
            live_could_record = may_record;
            if !may_record && voice.is_live() {
                voice.cancel_live(now, &ctx);
            }
            if live_wanted && may_record && voice.is_idle() && capture.is_none() {
                voice.begin_live(now, &ctx);
            } else if !live_wanted && voice.is_live() {
                voice.end_live(now, &ctx);
            }
            crate::activity::set_voice_active(!voice.is_idle());
            for mut heard in voice.tick(now, &ctx) {
                let (timing, dictate, words) = (heard.timing, heard.dictate, heard.text.split_whitespace().count());
                let text_ms = timing.released.map(|r| r.elapsed().as_millis());
                log_voice_timing(shared, &settings, timing, dictate, words, text_ms, heard.live);
                // "Which one?" is open: "the second one" and "cancel" answer it, with the button held or not.
                if pending.as_ref().is_some_and(|ask| !ask.options.is_empty()) {
                    use oasis_core::voice::answer;
                    let no = answer::answer(&heard.text) == Some(answer::Answer::No);
                    if let Some(button) = answer::nth(&heard.text).or(no.then_some(NO_BUTTON)) {
                        effects.push(ArbiterEffect::DispatchCommand { button: oasis_core::ButtonId(button as i32), claim: GestureClaimId::Confirmation });
                        continue;
                    }
                }
                if heard.live {
                    // Noise words ("Mm-hmm.", "uh") and a self-correction ("open Chrome, wait, open
                    // WhatsApp") are cleaned off first (owner 2026-12-17).
                    let log = SecurityLog::at(shared.paths.voice_timing_log());
                    heard.text = oasis_core::voice::split::strip_noise(&heard.text);
                    if heard.text.is_empty() {
                        log.write("live noise only");
                        continue;
                    }
                    if let Some(fixed) = oasis_core::voice::split::corrected(&heard.text) {
                        log.write("live corrected");
                        heard.text = fixed;
                    }
                    if shared.scrolling.load(Ordering::SeqCst) {
                        if let Some(how) = oasis_core::voice::scroll::said(&heard.text, true) {
                            log.write(&format!("live scroll {}", how.word()));
                            spoken::steer_scroll(shared, jobs, how, &heard.text, verified);
                            continue;
                        }
                        // Live mode is off: the mic is open only to hear "stop", so the rest is dropped,
                        // unless the talk button was used for it.
                        let by_button = talk_in_scroll.take().is_some_and(|t| t.elapsed() < TALK_IN_SCROLL);
                        if !crate::screen_control::live_on() && !by_button {
                            log.write("live ignored while scrolling");
                            continue;
                        }
                    }
                    // An open question is answered by voice: in live mode the pad's buttons end or
                    // cancel the recording. "Run" / "send it" / "yes", "type it", "cancel" / "no".
                    if let (Some(ask), Some(said)) = (pending.as_ref(), oasis_core::voice::answer::answer(&heard.text)) {
                        use oasis_core::voice::answer::Answer;
                        let button = match ask.choices() {
                            Some(choices) => {
                                let want = match said { Answer::Yes => Choice::Run, Answer::Type => Choice::Type, Answer::No => Choice::Cancel };
                                choices.iter().position(|c| *c == want)
                            }
                            None => match said { Answer::Yes => Some(0), Answer::No => Some(1), Answer::Type => None },
                        };
                        if let Some(b) = button {
                            SecurityLog::at(shared.paths.voice_timing_log()).write(&format!("live answer button={b}"));
                            effects.push(ArbiterEffect::DispatchCommand { button: oasis_core::ButtonId(b as i32), claim: GestureClaimId::Confirmation });
                            continue;
                        }
                    }
                    // Lanes (owner 2026-12-17): stop, skip, wait and continue act at once; volume and
                    // media run now, also during a task (no window, no text field). The rest follows.
                    // Several interrupts in one phrase ("skip, wait, continue") act in order.
                    let seq = oasis_core::voice::lane::lanes(&heard.text);
                    let wait_ms = heard.timing.handed.map_or(0, |t| t.elapsed().as_millis());
                    let mut acted = false;
                    for lane in &seq {
                        match lane {
                        Lane::Stop | Lane::Skip => {
                            acted = true;
                            crate::screen_control::stop_task();
                            #[cfg(windows)]
                            if crate::screen_control::planner::stop() {
                                shared.emit(EngineEvent::GoalStep { text: String::new(), state: "done".into() });
                            }
                            if *lane == Lane::Stop {
                                pieces.retain(|p| !p.live);
                                line_held = false;
                            }
                            log.write(&format!("live {}", if *lane == Lane::Stop { "stop" } else { "skip" }));
                        }
                        Lane::Hold | Lane::Release => {
                            acted = true;
                            line_held = *lane == Lane::Hold;
                            #[cfg(windows)]
                            if *lane == Lane::Release {
                                crate::screen_control::planner::resume();
                            } else {
                                crate::screen_control::planner::pause();
                            }
                            log.write(if line_held { "live hold" } else { "live release" });
                        }
                        _ => {}
                        }
                    }
                    if acted {
                        continue;
                    }
                    let lane = seq.into_iter().next().unwrap_or(Lane::Line);
                    match &lane {
                        Lane::Instant => {
                            log.write(&format!("live start lane=instant wait_ms={wait_ms}"));
                            let _ = front.send(FrontAsk::Heard { again: true });
                            asked.push_back(Need::Heard(heard));
                            continue;
                        }
                        _ => {}
                    }
                    // A goal is being worked on: "stop" / "cancel" ends it; anything else steers it (it
                    // reaches the model's next turn).
                    #[cfg(windows)]
                    if crate::screen_control::planner::running() {
                        match crate::screen_control::planner::control(&heard.text) {
                            Some(oasis_core::voice::planner::Control::Stop) => shared.emit(EngineEvent::GoalStep { text: String::new(), state: "done".into() }),
                            Some(_) => {}
                            None => crate::screen_control::planner::steer(&heard.text),
                        }
                        SecurityLog::at(shared.paths.voice_timing_log()).write("live phrase to the running goal");
                        continue;
                    }
                    // Anything else waits in line, cut into its requests, and runs in the order said:
                    // one at a time, each once the one before is over.
                    // An urgent one ("first …", "before that …") goes to the head of the line, in order.
                    let (said, urgent) = match lane {
                        Lane::Urgent(rest) => (rest, true),
                        _ => (heard.text.clone(), false),
                    };
                    let whole = one_request(&said);
                    let parts = if !whole && crate::screen_control::split_on() { oasis_core::voice::split::split_requests(&said) } else { Vec::new() };
                    let parts = if parts.len() > 1 && parts.iter().all(|p| oasis_core::voice::split::command_like(p)) { parts } else { vec![said] };
                    // "open Chrome open WhatsApp": a repeated strong lead without a pause starts a new request.
                    let parts: Vec<String> = parts.iter().flat_map(|p| if whole { vec![p.clone()] } else { oasis_core::voice::split::repeated_leads(p) }).collect();
                    log.write(&format!("live queued {} urgent={urgent} (in line before: {})", parts.len(), pieces.len()));
                    let made = parts.into_iter().map(|part| crate::voice::Heard { text: part, audio: None, paragraphs: Vec::new(), focus: Focus::Unknown, ..heard.clone() });
                    if urgent {
                        for piece in made.rev() {
                            pieces.push_front(piece);
                        }
                    } else {
                        pieces.extend(made);
                    }
                    continue;
                }
                // The phrase is matched against what is in front, read fresh (a spoken command uses
                // the active profile's labels). That read can take a second, so the front thread does
                // it; the phrase waits in line with the presses, so their order is kept.
                // A new phrase replaces what was left of the last split one. Several requests in one
                // phrase ("message Kaver saying hi and email Mahesh …") are run one after the other;
                // never dictation, and only when every piece starts like a command.
                pieces.retain(|p| p.live);
                // With the cursor in a text field (`dictate`), only when every piece is a clear window,
                // message or email request: a typed sentence is never cut into commands.
                let parts = if crate::screen_control::split_on() && !one_request(&heard.text) { oasis_core::voice::split::split_requests(&heard.text) } else { Vec::new() };
                let clear = |p: &String| if heard.dictate { oasis_core::voice::split::clear_request(p) } else { oasis_core::voice::split::command_like(p) };
                if parts.len() > 1 && parts.iter().all(clear) {
                    SecurityLog::at(shared.paths.voice_timing_log()).write(&format!("split into {} requests", parts.len()));
                    for part in &parts[1..] {
                        // Said outside a text field: a command, whatever has the focus when it runs (a
                        // request before it may have left the cursor in a mail body). Said in a text
                        // field: judged as the whole phrase was, piece by piece.
                        pieces.push_back(crate::voice::Heard { text: part.clone(), audio: None, paragraphs: Vec::new(), focus: if heard.dictate { heard.focus } else { Focus::NotEditable }, ..heard.clone() });
                    }
                    heard.text = parts[0].clone();
                }
                let _ = front.send(FrontAsk::Heard { again: heard.focus == Focus::Unknown });
                asked.push_back(Need::Heard(heard));
            }
            // What live mode is doing, for its character on screen; said only when it changes.
            let phase = if !voice.is_live() {
                if live_wanted && held { "user_paused" } else if live_wanted && !may_record { "paused" } else { "off" }
            } else if pending.is_some() {
                "asking"
            } else if crate::screen_control::busy() || !asked.is_empty() || !pieces.is_empty() {
                "working"
            } else {
                voice.live_phase()
            };
            line_held &= voice.is_live();
            let line = (pieces.iter().filter(|p| p.live).count(), line_held);
            if phase != live_phase || line != live_line {
                // The user started to speak: read the window now, off this thread (E2).
                if phase == "hearing" && live_phase != "hearing" {
                    crate::screen_control::prefetch();
                }
                (live_phase, live_line) = (phase, line);
                shared.emit(EngineEvent::Live { phase: phase.into(), waiting: line.0, held: line.1 });
            }
            // The next request of a split phrase, once the last one is over: no question up, no
            // screen task typing or sending, nothing in line, and a moment for an app it opened.
            // Live mode keeps recording while its line runs, so its recording does not hold the line.
            if pending.is_some() || !asked.is_empty() || (!voice.is_idle() && !voice.is_live()) || crate::screen_control::busy() {
                busy_at = StdInstant::now();
            } else if !line_held && busy_at.elapsed() >= gap {
                if let Some(next) = pieces.pop_front() {
                    if next.live {
                        let wait_ms = next.timing.handed.map_or(0, |t| t.elapsed().as_millis());
                        SecurityLog::at(shared.paths.voice_timing_log()).write(&format!("live start lane=line wait_ms={wait_ms}"));
                    }
                    busy_at = StdInstant::now();
                    gap = if opens_a_window(&next.text) { PIECE_GAP } else { QUICK_GAP };
                    let _ = front.send(FrontAsk::Heard { again: next.focus == Focus::Unknown });
                    asked.push_back(Need::Heard(next));
                }
            }
        }
        // The polish server is stopped after 10 idle minutes (frees ~1.2 GB) and started at the next press.
        for line in crate::polish::tick(voice.as_ref().is_some_and(|v| !v.is_idle())) {
            SecurityLog::at(shared.paths.voice_timing_log()).write(&line);
        }
        // So is screen control's server (owner 2026-12-21), unless live mode or a task needs it.
        if let Some(line) = crate::screen_control::tick() {
            SecurityLog::at(shared.paths.voice_timing_log()).write(&line);
        }
        if StdInstant::now() >= next_memory_log {
            next_memory_log = StdInstant::now() + MEMORY_LOG_EVERY;
            let own = oasis_win::job::usage(std::process::id());
            let polish = crate::polish::server_pid().and_then(oasis_win::job::usage);
            SecurityLog::at(shared.paths.voice_timing_log()).write(&memory_line(own, polish));
        }

        // An unanswered question is dropped after a while, never left hanging over the pad.
        if pending.as_ref().is_some_and(|ask| now >= ask.until) {
            let timed_out = pending.take();
            context.confirmation_pending = false;
            arbiter.set_context(context);
            match timed_out {
                Some(ask) if ask.unsure.is_some() => {
                    let spoken = SpokenContext { shared, settings: &settings, verified, jobs, watch_token, focus_name: &|| None };
                    answer_unsure(&spoken, ask, Choice::Timeout, &front_now);
                }
                timed_out => {
                    if let Some(ask) = &timed_out {
                        crate::screen_control::decline(&ask.action);
                    }
                    shared.emit(EngineEvent::ConfirmEnd { approved: false });
                    if timed_out.is_some_and(|ask| ask.mic.is_none()) {
                        shared.emit(EngineEvent::Note { text: "The voice command was not confirmed in time, so it was cancelled.".into() });
                    }
                }
            }
        }

        for effect in effects {
            match effect {
                ArbiterEffect::DispatchCommand { button, claim: GestureClaimId::Confirmation } => {
                    // A "not sure" question: buttons 1 to 3 (run or type it, type or copy it, cancel).
                    let choice = pending.as_ref().and_then(Pending::choices).and_then(|c| usize::try_from(button.0).ok().and_then(|i| c.get(i).copied()));
                    if let (Some(choice), Some(ask)) = (choice, pending.take_if(|ask| ask.unsure.is_some())) {
                        context.confirmation_pending = false;
                        arbiter.set_context(context);
                        let spoken = SpokenContext { shared, settings: &settings, verified, jobs, watch_token, focus_name: &|| None };
                        answer_unsure(&spoken, ask, choice, &front_now);
                        continue;
                    }
                    // "Which one?": each button runs what it names; any other cancels.
                    if let Some(ask) = pending.take_if(|ask| !ask.options.is_empty()) {
                        context.confirmation_pending = false;
                        arbiter.set_context(context);
                        let picked = usize::try_from(button.0).ok().and_then(|i| ask.options.into_iter().nth(i));
                        shared.emit(EngineEvent::ConfirmEnd { approved: picked.is_some() });
                        shared.emit(EngineEvent::VoiceOutcome { state: "clear".into(), label: String::new() });
                        match picked {
                            Some((action, label)) => run_voice_action(shared, jobs, &action, &label, &ask.heard),
                            None => shared.emit(EngineEvent::VoiceCommand { heard: ask.heard, label: String::new(), outcome: "cancelled".into(), detail: "Cancelled.".into() }),
                        }
                        continue;
                    }
                    // Any other question: button 1 runs it, button 2 cancels, anything else is ignored.
                    if let Some(ask) = pending.take_if(|ask| ask.unsure.is_none() && matches!(button.0, 0 | 1)) {
                        let approved = button.0 == 0;
                        context.confirmation_pending = false;
                        arbiter.set_context(context);
                        shared.emit(EngineEvent::ConfirmEnd { approved });
                        if let Some(name) = ask.mic {
                            if approved {
                                let ctx = oasis_settings::fields::FieldContext { microphones: vec![name.clone()], ..Default::default() };
                                let _ = shared.change(|s| oasis_settings::fields::set_field(s, "voice.microphone", serde_json::json!(name), &ctx));
                            }
                        } else if approved {
                            let _ = shared.change(|s| {
                                s.trust_voice_targets(&ask.steps);
                                Ok(())
                            });
                            if !crate::screen_control::approve(&ask.action) {
                                run_voice_action(shared, jobs, &ask.action, &ask.label, &ask.heard);
                            }
                        } else {
                            crate::screen_control::decline(&ask.action);
                            shared.emit(EngineEvent::VoiceCommand {
                                heard: ask.heard,
                                label: ask.label,
                                outcome: "cancelled".into(),
                                detail: "Cancelled.".into(),
                            });
                        }
                    }
                }
                ArbiterEffect::DispatchCommand { button, claim } => {
                    // A tapped button's profile is the one for what is in front at the press, read
                    // fresh (the panel can change inside one window); the answer is handled below.
                    let _ = front.send(FrontAsk::Press { read: claim == GestureClaimId::BoundTap });
                    asked.push_back(Need::Tap(Gesture { button: button.0, claim, watch_token: watch_token.to_string() }));
                }
                ArbiterEffect::SendToDevice(command) => {
                    if let Some((server, _)) = &bridge {
                        server.send_command(command);
                    }
                }
                ArbiterEffect::ShowPeek(duration) => {
                    let _ = front.send(FrontAsk::Press { read: labels_possible(&settings) });
                    asked.push_back(Need::Peek { duration, watch_token: watch_token.to_string(), only_if_clear: false });
                }
                _ => {}
            }
        }

        // The front thread's reads, in the order the presses and peeks asked for them.
        for (info, focus) in answers {
            let Some(need) = asked.pop_front() else { continue };
            match need {
                Need::Tap(gesture) => {
                    // First tap reveals the labels; the second one (while they show) runs.
                    let reveal = (gesture.claim == GestureClaimId::BoundTap && peek_until.is_none() && verified)
                        .then(|| info.as_ref().and_then(|info| peek_labels(&settings, info, Some(gesture.button), &gesture.watch_token)))
                        .flatten();
                    if let Some((profile, labels)) = reveal {
                        let peek = Duration::from_secs(4);
                        peek_until = Some(now.plus(peek));
                        context.labels_on_screen = true;
                        arbiter.set_context(context);
                        shared.emit(EngineEvent::ShowLabels {
                            profile,
                            labels,
                            millis: peek.as_millis() as u64,
                        });
                        continue;
                    }
                    // Running something ends the label peek.
                    if peek_until.take().is_some() {
                        context.labels_on_screen = false;
                        arbiter.set_context(context);
                        shared.emit(EngineEvent::HideLabels);
                    }
                    dispatch(shared, &settings, verified, info.as_ref(), jobs, gesture);
                }
                Need::Peek { duration, watch_token, only_if_clear } => {
                    if only_if_clear && (peek_until.is_some() || !verified) {
                        continue;
                    }
                    if let Some((profile, labels)) = info.as_ref().and_then(|info| peek_labels(&settings, info, None, &watch_token)) {
                        peek_until = Some(now.plus(duration));
                        context.labels_on_screen = true;
                        arbiter.set_context(context);
                        shared.emit(EngineEvent::ShowLabels { profile, labels, millis: duration.as_millis() as u64 });
                    }
                }
                Need::Heard(mut heard) => {
                    let Some(voice) = voice.as_ref() else { continue };
                    // The second look at the focus (only asked when the first could not tell).
                    if let Some(again) = focus {
                        SecurityLog::at(shared.paths.voice_timing_log()).write(&format!("focus again={again:?}"));
                        if again == Focus::Editable {
                            heard.focus = again;
                        }
                    }
                    let focus_name = || voice.focus_name();
                    let spoken = SpokenContext { shared, settings: &settings, verified, jobs, watch_token, focus_name: &focus_name };
                    let installed = |name: &str| voice.app_installed(name);
                    let front = info.as_ref().map(|i| ForegroundContext::from(i).app_name).unwrap_or_default();
                    let mut snapshot = FrontSnapshot(info);
                    if let Some(ask) = handle_heard(&spoken, &mut snapshot, &|| voice.running_apps(), &installed, &|| voice.on_screen(), &|| voice.app_names(), heard, now) {
                        context.confirmation_pending = true;
                        arbiter.set_context(context);
                        let choices = ask.choice_labels();
                        if !choices.is_empty() {
                            shared.emit(EngineEvent::VoiceOutcome { state: "not_sure".into(), label: String::new() });
                        }
                        let close = if choices.is_empty() { close_target(&ask.action, &front) } else { None };
                        shared.emit(EngineEvent::Confirm { summary: ask.summary.clone(), close, choices });
                        pending = Some(ask);
                    }
                }
            }
        }
    }
    arbiter.shutdown();
    if let Some(mut voice) = voice.take() {
        voice.shutdown();
    }
    if let Some((mut server, _)) = bridge.take() {
        server.stop();
    }
    crate::polish::stop();
    crate::screen_control::stop();
    // Ends the pad and front threads (each finishes the read it is in).
    drop((power, front, inbox, settings_watch));
    let _ = pad_thread.join();
    let _ = front_thread.join();
}

/// The app in front and the profile it matches, for the status (the window's "just used").
fn report_front(shared: &Shared, settings: &Settings, front: Option<&ForegroundInfo>) {
    let Some(info) = front else { return };
    let profile = matching_profile(&settings.profiles, &ForegroundContext::from(info));
    let front = FrontApp { process: info.process.clone(), title: info.window_title.clone() };
    shared.update(|s| {
        s.front_app = Some(front);
        s.front_profile = profile;
    });
}

/// Take up the choice of input methods: the keyboard listener on or off, with its shortcuts.
fn apply_input(buttons: &mut Option<Box<dyn ButtonSource>>, input: &InputSettings, shared: &Shared) {
    // A listener that sees every key is worth a line in the security log whenever it is on or off.
    // Held back (a guide is on screen) counts as off for the listener and the log.
    let held = shared.keys_held.load(Ordering::SeqCst);
    let keyboard = input.keyboard && !held;
    if let Some(source) = buttons.as_mut() {
        let log = SecurityLog::at(shared.paths.security_log());
        log.write(if keyboard {
            "Keyboard input switched on (listening for the chosen shortcuts only)."
        } else if input.keyboard {
            "Keyboard input is held back while the guide is on screen (not listening)."
        } else {
            "Keyboard input is off."
        });
        source.configure(keyboard, input.keys.clone(), input.exclusive);
        if let Some(text) = source.problem() {
            shared.emit(EngineEvent::Note { text });
        }
    }
}

/// One line per recording in `voice-timing.log`: where the wait after letting go of the button went.
/// Durations and counts only, never what was said. `text_ms`: release until the text was ready;
/// `handed_ms`: release until it was cleaned and handed to the paste (or the command decided).
/// The paste itself (clipboard, a fixed 120 ms wait, Ctrl+V) runs after that, on the worker.
/// Wispr Flow: from its key's let-go. Live mode: from the last word, and `end_ms` until the phrase end
/// was noticed.
fn log_voice_timing(
    shared: &Shared,
    settings: &Settings,
    timing: crate::voice::Timing,
    dictate: bool,
    words: usize,
    text_ms: Option<u128>,
    live: bool,
) {
    let since = |ms: Option<u128>| ms.map_or_else(|| "-".to_string(), |m| m.to_string());
    let line =
        format!(
        "{} stt={} audio_ms={} segments={} load_ms={} stt_ms={} text_ms={} handed_ms={} words={} vad={} vad_ms={}{}",
        if dictate { "dictate" } else { "command" },
        if VoiceSettings::from(settings).use_groq { "groq" } else if !live && crate::wispr::chosen(settings) { "wispr" } else { "local" },
        timing.audio_ms,
        timing.segments,
        timing.load_ms,
        timing.stt_ms,
        since(text_ms),
        since(timing.released.map(|r| r.elapsed().as_millis())),
        words,
        if timing.vad { "on" } else { "off" },
        timing.vad_ms,
        if live { format!(" end_ms={}", timing.end_ms) } else { String::new() },
    );
    SecurityLog::at(shared.paths.voice_timing_log()).write(&line);
    if let Some(why) = crate::groq::take_fallback() {
        SecurityLog::at(shared.paths.voice_timing_log()).write(&format!("groq_fallback=local reason={why:?}"));
    }
}

/// How often a memory line goes to `voice-timing.log`, so a tester's log shows any growth.
const MEMORY_LOG_EVERY: Duration = Duration::from_secs(10 * 60);

/// The memory line: private MB and open handles of OASIS and of the polish server (`-` when it is
/// not running or could not be read).
fn memory_line(own: Option<(u64, u32)>, polish: Option<(u64, u32)>) -> String {
    let part = |u: Option<(u64, u32)>| u.map_or_else(|| "private_mb=- handles=-".to_string(), |(bytes, handles)| format!("private_mb={} handles={handles}", bytes / (1024 * 1024)));
    format!("memory oasis {} | polish-server {}", part(own), part(polish))
}

fn report_voice_state(shared: &Shared, voice: Option<&Voice>, settings: &Settings) {
    let word = voice.map_or("unavailable", |v| v.state_word(settings));
    shared.update(|s| s.voice = word.to_string());
}

/// Whether `button` is part of the push-to-talk combination.
fn is_talk_button(settings: &Settings, button: i32) -> bool {
    VoiceSettings::from(settings).push_to_talk_buttons.contains(&button)
}

fn report_telemetry(shared: &Shared, link: &PadLink) {
    let t = link.telemetry();
    shared.update(|s| {
        s.battery_percent = t.battery_percent;
        s.charging = t.is_charging;
        s.latency_ms = t.link_latency_ms;
    });
    if let Some(percent) = t.battery_percent {
        shared.emit(EngineEvent::Battery { percent, charging: t.is_charging, full: t.is_full });
        let (warn, warned) = oasis_core::battery::low_battery_check(percent, t.is_charging, shared.low_battery_warned.load(Ordering::SeqCst));
        shared.low_battery_warned.store(warned, Ordering::SeqCst);
        if warn {
            shared.emit(EngineEvent::Reminder { title: "OASIS — Low battery".into(), body: format!("Device battery is at {percent}%. Charge soon.") });
        }
    }
}

/// A phrase never cut into requests: a goal asked for by name, an errand ("order milk and bread
/// from Zepto"), or "open YouTube and play X".
fn one_request(text: &str) -> bool {
    oasis_core::voice::planner::said_goal(text).is_some() || crate::errand::wanted(text) || oasis_core::voice::command::web_search::youtube(&oasis_core::voice::command::text::normalize(text), false).is_some()
}

#[cfg(test)]
mod memory_line_tests {
    use super::memory_line;

    #[test]
    fn the_memory_line_shows_megabytes_and_handles_or_a_dash() {
        assert_eq!(
            memory_line(Some((785 * 1024 * 1024 + 5, 826)), Some((1179 * 1024 * 1024, 400))),
            "memory oasis private_mb=785 handles=826 | polish-server private_mb=1179 handles=400"
        );
        assert_eq!(memory_line(Some((2 * 1024 * 1024, 9)), None), "memory oasis private_mb=2 handles=9 | polish-server private_mb=- handles=-");
    }
}
