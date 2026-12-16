//! What wakes the engine loop, and the two threads that keep slow reads off it.
//!
//! The loop sleeps on one channel until something comes in or the next thing is due. Two kinds of
//! work used to hold it for a long time, so each now has a thread of its own:
//! - the pad thread scans for the pad (0.3 to 1.5 s a look) and reads it;
//! - the front thread reads which app, page and panel are in front (UI Automation, up to a
//!   second) and asks whether a text field has the focus (up to 250 ms).
//!
//! The loop stays the only writer of the gesture rules and the voice session: these threads only
//! post what they read.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant as StdInstant};

use oasis_core::bridge::YouTubeWatchEvent;
use oasis_core::matching::ForegroundContext;
use oasis_core::voice::Focus;
use oasis_core::Instant;
use oasis_platform::pad_connector::{ConnectorEvent, PadConnector};
use oasis_platform::ports::{ForegroundInfo, PadTransport, PlatformError, PlatformResult};
use oasis_settings::Settings;

use crate::engine::{dictation_style, ForegroundProbe};

/// Everything that wakes the loop.
pub(crate) enum Input {
    /// Look again: keyboard buttons are waiting, the settings changed, or it is time to stop.
    Wake,
    /// Something was written in the settings folder: check `profiles.json` now.
    SettingsFileChanged,
    Pad(ConnectorEvent),
    YouTube(YouTubeWatchEvent),
    /// The app in front, when it changed.
    Front(ForegroundInfo),
    /// The answer to a `FrontAsk::Press`, in the order asked. `None`: no read was asked for, or it failed.
    ForPress(Option<ForegroundInfo>, Option<Focus>),
    /// The answer to a `FrontAsk::Capture`: where focus is, and how long the focus question took.
    Capture { focus: Focus, focus_ms: u128 },
    /// A microphone was plugged in: ask on the pad whether to use it.
    MicOffer(String),
    /// Screen control typed a message (task `id`) into `name`'s chat: ask whether to send `text`.
    /// Asked only now, after the typing: a question shown earlier took the keyboard from WhatsApp
    /// (owner test 2026-12-16).
    ScreenMessageTyped { id: u64, name: String, text: String },
    /// A screen-control task asks mid-way ("To kaverdevaiah@…?") and waits for Run or Cancel.
    ScreenAsk { id: u64, question: String },
    /// The person answered "pair with this pad?": for the pad thread.
    PadChoice(PadAsk),
}

/// What the loop tells the pad thread.
pub(crate) enum PadAsk {
    /// Look for the pad (`true`) or let go of it and stop.
    Power(bool),
    /// Pair with this pad (a `DiscoveredPad` the person approved).
    Pair(String),
    /// Do not offer this pad again this session.
    Ignore(String),
    /// "Pair again": forget the trusted pad so the pads in range are offered.
    Forget,
    /// The picker was opened by hand (`true`) or closed: offer pads even with a trusted one.
    Browse(bool),
    /// "Scan again" after looking stopped (no pad nearby in three scans).
    Rescan,
}

/// What the loop asks the front thread. Answered one at a time, in order.
pub(crate) enum FrontAsk {
    /// Which profiles exist decides what is worth reading (see `ForegroundProbe`).
    Profiles { url: bool, panel: bool },
    /// A press is waiting: read what is in front now (`read`), or just answer in turn.
    Press { read: bool },
    /// A finished recording: read what is in front, and look at the focus again (`again`) when it was
    /// unknown at the press, since the app may have finished opening since.
    Heard { again: bool },
    /// A recording is starting: typed or a command?
    Capture(Box<Settings>),
}

/// How long the pad thread rests while there is no pad to read: between scans the connector
/// answers at once, and without a rest the thread would spin.
const PAD_REST: Duration = Duration::from_millis(50);

/// Owns the pad connector: scans, connects, reads, and posts each event. `power` switches looking
/// for the pad on or off (it starts on) and passes on pairing answers. Ends when the loop goes away.
pub(crate) fn spawn_pad<T: PadTransport + 'static>(
    mut connector: PadConnector<T>,
    start: StdInstant,
    power: Receiver<PadAsk>,
    inbox: Sender<Input>,
) -> JoinHandle<()> {
    thread::Builder::new()
        .name("oasis-pad".into())
        .spawn(move || {
            let send = |events: Vec<ConnectorEvent>| events.into_iter().all(|e| inbox.send(Input::Pad(e)).is_ok());
            let (mut on, mut rest) = (true, Duration::ZERO);
            loop {
                // Every switch is taken before the next look. While off, or stopped with no pad nearby,
                // there is nothing to do but wait.
                let looking = on && !connector.stopped();
                let told = if looking { power.recv_timeout(rest) } else { power.recv().map_err(|_| RecvTimeoutError::Disconnected) };
                match told {
                    Ok(PadAsk::Power(wanted)) => {
                        if on && !wanted && !send(connector.pause()) {
                            return;
                        }
                        // Switched on: three fresh tries.
                        if !on && wanted && !send(connector.rescan()) {
                            return;
                        }
                        (on, rest) = (wanted, Duration::ZERO);
                        continue;
                    }
                    Ok(PadAsk::Rescan) => {
                        if on && !send(connector.rescan()) {
                            return;
                        }
                        rest = Duration::ZERO;
                        continue;
                    }
                    Ok(PadAsk::Pair(id)) => {
                        connector.pair(&id);
                        rest = Duration::ZERO;
                        continue;
                    }
                    Ok(PadAsk::Ignore(id)) => {
                        connector.ignore(&id);
                        continue;
                    }
                    Ok(PadAsk::Forget) => {
                        if !send(connector.forget()) {
                            return;
                        }
                        rest = Duration::ZERO;
                        continue;
                    }
                    Ok(PadAsk::Browse(on)) => {
                        let now = Instant::from_millis(start.elapsed().as_millis() as i64);
                        if !send(connector.browse(on, now)) {
                            return;
                        }
                        rest = Duration::ZERO;
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                    Err(RecvTimeoutError::Timeout) => {}
                }
                let polled = StdInstant::now();
                if !send(connector.poll(Instant::from_millis(start.elapsed().as_millis() as i64))) {
                    return;
                }
                rest = if !connector.is_connected() && polled.elapsed() < PAD_REST { PAD_REST } else { Duration::ZERO };
            }
        })
        .expect("a thread can be spawned")
}

/// How often the front thread looks at what is in front. Cheap while nothing changed (no UI
/// Automation then); it only keeps the YouTube gestures and the status window up to date. A press
/// never relies on it: it asks for a fresh read.
const FRONT_WATCH_EVERY: Duration = Duration::from_millis(250);

/// Owns the reads of what is in front. Posts `Front` when it changed, and answers each ask.
pub(crate) fn spawn_front(
    probe: Box<dyn ForegroundProbe>,
    editable_focus: Box<dyn Fn() -> Focus + Send>,
    asks: Receiver<FrontAsk>,
    inbox: Sender<Input>,
) -> JoinHandle<()> {
    thread::Builder::new()
        .name("oasis-front".into())
        .spawn(move || {
            let mut probe = probe;
            let mut last: Option<ForegroundInfo> = None;
            let mut next_watch = StdInstant::now();
            loop {
                let (read, answer) = match asks.recv_timeout(next_watch.saturating_duration_since(StdInstant::now())) {
                    Err(RecvTimeoutError::Disconnected) => return,
                    Err(RecvTimeoutError::Timeout) => {
                        next_watch = StdInstant::now() + FRONT_WATCH_EVERY;
                        (probe.current().ok(), None)
                    }
                    Ok(FrontAsk::Profiles { url, panel }) => {
                        probe.set_url_profiles_exist(url);
                        probe.set_panel_profiles_exist(panel);
                        (None, None)
                    }
                    Ok(FrontAsk::Press { read }) => {
                        let info = if read { probe.current_for_press().ok() } else { None };
                        (info.clone(), Some(Input::ForPress(info, None)))
                    }
                    Ok(FrontAsk::Heard { again }) => {
                        let info = probe.current_for_press().ok();
                        let focus = if again { Some(editable_focus()) } else { None };
                        (info.clone(), Some(Input::ForPress(info, focus)))
                    }
                    Ok(FrontAsk::Capture(settings)) => {
                        let info = probe.current().ok();
                        crate::polish::set_front_style(dictation_style(probe.as_mut()));
                        let process = info.as_ref().map(|i| ForegroundContext::from(i).app_name).unwrap_or_default();
                        let asked = StdInstant::now();
                        let focus = crate::voice::wants_dictation(&settings, &process, editable_focus.as_ref());
                        (info, Some(Input::Capture { focus, focus_ms: asked.elapsed().as_millis() }))
                    }
                };
                // Any read keeps the loop's idea of what is in front fresh; only a change is sent.
                if let Some(info) = read.filter(|info| last.as_ref() != Some(info)) {
                    last = Some(info.clone());
                    if inbox.send(Input::Front(info)).is_err() {
                        return;
                    }
                }
                if answer.is_some_and(|answer| inbox.send(answer).is_err()) {
                    return;
                }
            }
        })
        .expect("a thread can be spawned")
}

/// What the front thread read for a spoken phrase, handed to the phrase handling on the loop, so the
/// loop never reads (or waits on) UI Automation itself.
pub(crate) struct FrontSnapshot(pub(crate) Option<ForegroundInfo>);

impl ForegroundProbe for FrontSnapshot {
    fn set_url_profiles_exist(&mut self, _exist: bool) {}
    fn current(&mut self) -> PlatformResult<ForegroundInfo> {
        self.0.clone().ok_or_else(|| PlatformError::Unavailable("The app in front could not be read.".into()))
    }
}
