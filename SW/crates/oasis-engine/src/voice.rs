//! Push-to-talk dictation inside the engine. The rules (when a capture may begin, how long it may
//! run, what to show) are `oasis_core::voice`; this runs them: the microphone, the speech
//! engine on its own thread, pausing a playing YouTube video while you talk, and handing the
//! transcript back to be typed. Port of the dictation path of `Services/Voice/VoiceSessionService.cs`.
//!
//! With the local model, a recording is cut at pauses while the button is held and each piece is
//! decoded at once, so only the last piece is left when you let go (`docs/VOICE_DECISIONS.md`
//! V10). Groq gets the whole recording in one request.

use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Instant as StdInstant;

use oasis_app::VoiceSessionHost;
use oasis_core::voice::command::RunningApp;
use oasis_core::voice::{Focus, VoiceEffect, VoiceEvent, VoiceSessionConfig, VoiceState};
use oasis_settings::voice_commands::{capture_mode, is_dictate_first, CaptureMode};
use oasis_core::Instant;
use oasis_core::speech::audio::SpeechMarks;
use oasis_core::speech::echo::{envelope_db, EchoGate, MAX_LAG_BINS, WINDOW_BINS};
use oasis_core::speech::text::join_dictation_pieces;
use oasis_models::{AudioClip, SttEngine};
use oasis_platform::browser_bridge::BridgeServer;
use oasis_settings::voice::VoiceSettings;
use oasis_settings::Settings;

use crate::events::EngineEvent;

/// A microphone the engine can record from. `oasis_voice::Microphone` on Windows; a fake in tests.
pub trait VoiceMic: Send {
    fn start(&mut self) -> Result<(), String>;
    /// Stop and return what was heard (since the last `take`), as 16 kHz mono.
    fn stop(&mut self) -> AudioClip;
    /// What was heard so far, while recording goes on. A microphone that cannot do this returns
    /// nothing, and the whole recording comes from `stop`.
    fn take(&mut self) -> AudioClip {
        AudioClip { samples: Vec::new(), sample_rate: 16_000 }
    }
    /// How loud it is now, 0.0 to 1.0. A microphone without a meter says 0.
    fn level(&self) -> f32 {
        0.0
    }
    /// Why the microphone could not be opened after a `start` that did not wait for the open, once.
    fn failure(&mut self) -> Option<String> {
        None
    }
}

/// How often the loudness is sent while recording, for the pill's bars to follow the voice.
const LEVEL_EVERY: std::time::Duration = std::time::Duration::from_millis(50);

/// How often the recording is looked at for a pause while the button is held.
const TAKE_EVERY: std::time::Duration = std::time::Duration::from_millis(250);

/// Makes a microphone for the current settings.
pub type MakeMic = Box<dyn Fn(&Settings) -> Box<dyn VoiceMic> + Send>;
/// Loads the speech engine for the current settings.
pub type LoadStt = Box<dyn Fn(&Settings) -> Result<Box<dyn SttEngine>, String> + Send>;

/// The real or pretend parts of voice, passed in like the pad and the foreground probe.
pub struct VoiceParts {
    /// A microphone for these settings (the device may be named in them).
    pub make_mic: MakeMic,
    /// Whether a speech model is usable for these settings. Cheap: only looks at files.
    pub model_ready: Box<dyn Fn(&Settings) -> bool + Send>,
    /// Load the speech engine. Slow; called on the speech thread, and only when needed.
    pub load_stt: LoadStt,
    /// Whether keyboard focus is in a text field of another program (the target for dictation).
    /// Asked once when a recording starts, on the engine's front thread (the loop does not wait).
    pub editable_focus: Box<dyn Fn() -> Focus + Send>,
    /// The name of the text box that has the keyboard focus ("Find"), so words for a search box are
    /// typed bare. Asked only when words are about to be typed.
    pub focus_name: Box<dyn Fn() -> Option<String> + Send>,
    /// The programs running now, for "open <a running app>" and "switch to …".
    pub running_apps: Box<dyn Fn() -> Vec<RunningApp> + Send>,
    /// Whether a name is a program really on this PC, for a spoken "open X" (`app_discovery::is_installed`).
    pub app_installed: Box<dyn Fn(&str) -> bool + Send>,
    /// The files and folders on the Desktop and in open Explorer windows, for "open project"
    /// (`app_discovery::on_screen_items`). Read only for an open-style phrase.
    pub on_screen: Arc<dyn Fn() -> Vec<oasis_core::voice::command::on_screen::ScreenItem> + Send + Sync>,
    /// Names of the installed apps already known (never starts a scan), for "did you mean …?".
    pub app_names: Box<dyn Fn() -> Vec<String> + Send>,
    /// Pauses whatever is playing on the PC (any player, like the keyboard's Pause key) and
    /// returns what it paused.
    pub pause_media: Box<dyn Fn() -> Vec<String> + Send>,
    /// Plays again what `pause_media` paused.
    pub resume_media: Box<dyn Fn(Vec<String>) + Send>,
    /// The voice activity detector (Silero), loaded once on the first recording; `None` when its
    /// model or the DLL's functions are missing (the loudness checks stay) (owner 2026-12-17).
    pub make_vad: Box<dyn Fn() -> Option<oasis_voice::Vad> + Send>,
    /// Listens to what the speakers play, while live mode records (owner 2026-12-17); an error
    /// sentence when it cannot, and live mode goes on without telling the PC's sound from the user.
    pub make_loopback: Box<dyn Fn() -> Result<oasis_voice::Loopback, String> + Send>,
    /// Loads the fast speech model for live mode's shadow (owner 2026-12-17, F1); an error sentence
    /// when it is not installed, and the shadow stays off.
    pub make_fast: Arc<dyn Fn() -> Result<Box<dyn SttEngine>, String> + Send + Sync>,
    /// Where the shadow writes its lines (`fast-path.jsonl`): what was said, so this file only.
    pub fast_log: std::path::PathBuf,
}

/// Whether the recording about to start should be typed (true) or run as a command (false).
/// "Auto" types when the program in front is on the dictate-first list or a text field has
/// the focus. `process` is the program in front. A focus probe that cannot tell (timeout, error, a
/// page container) is `Focus::Unknown`: the recording is made as a command, but plain talk that
/// matches no command is still typed, of any length (`decide`).
pub fn wants_dictation(settings: &Settings, process: &str, editable_focus: &dyn Fn() -> Focus) -> Focus {
    match capture_mode(settings) {
        CaptureMode::Dictate => Focus::Editable,
        CaptureMode::Command => Focus::NotEditable,
        CaptureMode::Auto if is_dictate_first(settings, process) => Focus::Editable,
        CaptureMode::Auto => editable_focus(),
    }
}

/// What was said, and whether the recording was meant to be typed.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    pub text: String,
    pub dictate: bool,
    /// Where focus was when the recording started (upgraded to `Editable` at hand-over if a second
    /// look finds a text field).
    pub focus: Focus,
    pub timing: Timing,
    /// The first words after each long pause in dictation: hints for paragraph breaks, placed
    /// only after cleanup ([`oasis_core::speech::layout::place_paragraphs`]).
    pub paragraphs: Vec<String>,
    /// The whole recording, only while "Keep my dictation history" is on.
    pub audio: Option<AudioClip>,
    /// Said in live mode (a locked recording that keeps listening): queued behind what was said
    /// before it, never run ahead of it.
    pub live: bool,
}

impl Heard {
    /// A text field had the focus: the recording was made for typing, or the probe found one.
    pub fn in_text_field(&self) -> bool {
        self.dictate || self.focus == Focus::Editable
    }
}

/// Where one recording's time went, for the timing log. Durations in milliseconds; no text.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Timing {
    /// When the talk button was let go (the wait the user feels starts here).
    pub released: Option<StdInstant>,
    /// Length of the recording.
    pub audio_ms: u64,
    /// Loading the speech model, when this recording had to (0 when it was already loaded).
    pub load_ms: u64,
    /// Speech-to-text of the last piece (the part of the wait after release).
    pub stt_ms: u64,
    /// How many pieces the recording was decoded in (1 = whole).
    pub segments: u32,
    /// Live mode: when the phrase was handed over (its text was ready); the wait to the first act counts from here.
    pub handed: Option<StdInstant>,
    /// The voice activity detector took part in this recording or phrase.
    pub vad: bool,
    /// Time spent in the detector for it (CPU cost, visible in the timing log).
    pub vad_ms: u64,
    /// Live mode: from the last word (about: the detector's linger is counted as 150 ms) until the
    /// phrase end was noticed; `released` is that last word. 0 for push-to-talk.
    pub end_ms: u64,
}

struct SttJob {
    /// `None`: only load the engine for these settings, so the first recording does not wait for it.
    clip: Option<AudioClip>,
    settings: Settings,
    /// The last piece of a recording: its text completes what was heard. With no clip: free the model.
    last: bool,
    /// With no clip: also decode a moment of silence, so a model left idle is fast again.
    wake: bool,
    /// Names the model should listen for in this recording (`docs/OPEN_ANYTHING.md` stage 2).
    hotwords: Arc<Vec<String>>,
}

/// What decides which speech engine is loaded. A change in any of these needs a fresh load. Groq's
/// prompt (the Dictionary) is not one: it is set on the loaded engine with each recording, so a
/// Dictionary edit never reloads the local fallback model (audit #14).
fn engine_key(settings: &Settings) -> String {
    let v = VoiceSettings::from(settings);
    format!("{}|{}|{}|{}|{}", v.model_folder, v.use_groq, v.groq_model, v.language, v.groq_fallback_to_local)
}

enum SttOutcome {
    Heard {
        text: String,
        load_ms: u64,
        stt_ms: u64,
        last: bool,
    },
    Failed { why: String, last: bool },
}

/// What the loop gives the voice session when it runs it.
pub struct VoiceContext<'a> {
    pub emit: &'a dyn Fn(EngineEvent),
    pub settings: &'a Settings,
    pub bridge: Option<&'a BridgeServer>,
    /// A YouTube video is playing in the browser: it is paused while talking, and only then.
    pub youtube_playing: bool,
    /// One line into `voice-timing.log` (numbers only, never what was said).
    pub log: &'a dyn Fn(&str),
}

pub struct Voice {
    parts: VoiceParts,
    host: VoiceSessionHost,
    mic: Option<Box<dyn VoiceMic>>,
    mic_device: String,
    mic_running: bool,
    clip: Option<AudioClip>,
    paused_media: bool,
    /// The media sessions paused for this recording, to play again afterwards.
    paused_sessions: Vec<String>,
    /// The recording now being made (or just made) was meant to be typed.
    dictate_this: bool,
    /// The focus the engine found for the recording now being made (`set_focus`, then begin).
    focus_this: Focus,
    focus_next: Focus,
    /// The timing of the recording being transcribed now.
    timing: Timing,
    jobs: Option<Sender<SttJob>>,
    results: Receiver<SttOutcome>,
    worker: Option<JoinHandle<()>>,
    /// The engine the speech thread was last asked to load ahead of time.
    warmed: String,
    /// When the speech model was last given work (a load, a piece or a wake).
    last_stt: StdInstant,
    /// When the user last used voice (a talk-button press, or live mode on), for [`MODEL_IDLE`].
    used: StdInstant,
    /// The model was freed as unused: the next press or live start loads it again.
    freed: bool,
    /// Audio of this recording taken from the microphone but not yet sent as a piece.
    unsent: Vec<f32>,
    /// Samples of this recording already sent as pieces, and how many pieces.
    sent_samples: usize,
    sent_pieces: u32,
    last_take: StdInstant,
    last_level: StdInstant,
    /// For each piece sent and not yet decoded: whether it starts a paragraph (a long pause before it).
    paragraph_before: VecDeque<bool>,
    /// Text of the pieces decoded so far, and the first failure among them.
    texts: Vec<String>,
    /// The opening words of each decoded piece that followed a long pause.
    openings: Vec<String>,
    failed: Option<String>,
    /// The whole recording so far, kept only when the history is on (it is what Insights plays back).
    keep_audio: bool,
    recording: Vec<f32>,
    recording_rate: u32,
    /// What is on screen, read off the engine thread when a command press starts (`None` until read).
    screen: Arc<Mutex<Option<Vec<oasis_core::voice::command::on_screen::ScreenItem>>>>,
    /// This recording is a command (not dictation): places and on-screen names are listened for too.
    command_names: bool,
    /// Live mode: a locked command recording hands over each phrase at a long pause and keeps
    /// listening (owner 2026-12-16).
    live: bool,
    /// The sample rate of `unsent`.
    unsent_rate: u32,
    /// Live mode: the phrase being said carries text (words to type, a message, plain talk), so it
    /// waits for the long pause and is joined as dictation.
    live_long: bool,
    /// Live mode: the quiet already heard before `unsent` began (the last piece was cut half-way
    /// into a pause).
    lead_quiet_ms: usize,
    /// Live mode: the phrase has ended; hand it over once its pieces are decoded.
    flush_due: bool,
    /// Pieces of a cancelled live phrase still with the speech model: thrown away as they come back.
    stale_pieces: usize,
    /// The recording about to begin is live mode ([`Voice::begin_live`]).
    live_session: bool,
    /// The voice activity detector, once loaded (`vad_tried`: it is only tried once).
    vad: Option<oasis_voice::Vad>,
    vad_tried: bool,
    /// Where the detector heard speech in this recording; `None` when it is not used (no detector,
    /// or Groq, which gets the recording whole).
    marks: Option<SpeechMarks>,
    vad_ms: u64,
    /// Live mode: tells the PC's own sound from the user, and lowers other apps while the user speaks.
    guard: Option<PcGuard>,
    guard_tried: bool,
    /// Live mode's fast second model, measured next to the main one and never acted on (F1).
    fast: Option<Shadow>,
    fast_tried: bool,
}

/// Quiet after speech that sends the phrase so far to the fast model.
const FAST_QUIET_MS: usize = 150;
/// The most audio of a phrase the fast model gets (10 s at 16 kHz).
const FAST_MAX_SAMPLES: usize = 160_000;

struct FastJob {
    phrase: u64,
    samples: Vec<f32>,
}

enum FastMsg {
    Off(String),
    Heard { phrase: u64, text: String, decode_ms: u64, ready: StdInstant },
}

/// The fast model's thread and the phrase it is being fed (owner 2026-12-17, `docs/LIVE_MULTITASK.md` F1).
struct Shadow {
    jobs: Sender<FastJob>,
    results: Receiver<FastMsg>,
    /// The phrase's 16 kHz audio so far (the last [`FAST_MAX_SAMPLES`]).
    audio: Vec<f32>,
    /// Sample count of the recording where this phrase's audio begins.
    from: usize,
    /// The phrase number: it grows at each phrase end.
    no: u64,
    /// The sample of the last speech already sent (a new snapshot only after more speech).
    sent: usize,
    /// When the detector last heard speech in this phrase.
    end: Option<StdInstant>,
    /// The phrase that ended and waits for its hand-over: number and the end of its speech.
    ended: Option<(u64, Option<StdInstant>)>,
    /// The latest fast text per phrase: text, decode ms, when it was ready.
    got: HashMap<u64, (String, u64, StdInstant)>,
}

/// Other apps are lowered to this share of their volume while the user speaks in live mode.
const DUCK_TO: f32 = 0.25;
/// Lowered apps come back after this long without the user speaking.
const DUCK_HOLD: std::time::Duration = std::time::Duration::from_secs(3);

/// Live mode's ears on the PC's own sound (owner 2026-12-17): from the microphone and the speakers'
/// loopback it tells a video's speech from the user ([`EchoGate`]), and lowers the other apps while
/// the user speaks. They are given back at the phrase end, after [`DUCK_HOLD`], and on drop.
struct PcGuard {
    loopback: oasis_voice::Loopback,
    gate: EchoGate,
    /// The microphone's last 0.5 s.
    tail: Vec<f32>,
    ducked: Vec<oasis_win::audio::Ducked>,
    /// Lowering was tried in this phrase (nothing to lower is not asked again every tick).
    duck_tried: bool,
    last_user: StdInstant,
    /// Ticks of the phrase the gate took for the PC's own sound.
    pc_ticks: u32,
    /// Ticks of the phrase the gate took for the user.
    user_ticks: u32,
    /// User ticks in a row (a PC-sound or quiet tick resets it).
    user_run: u32,
}

/// User-speech ticks in a row (about 0.3 s) before other apps are lowered (owner 2026-12-17): one
/// stray tick of a video's speech must not pump the volume.
const DUCK_AFTER_TICKS: u32 = 3;

/// A phrase that is the PC's own sound: under [`DUCK_AFTER_TICKS`] user ticks, and no more user
/// ticks than PC-sound ticks. Without a PC-sound tick there is nothing to say it is the PC.
fn pc_sound_only(user_ticks: u32, pc_ticks: u32) -> bool {
    user_ticks < DUCK_AFTER_TICKS && pc_ticks > 0 && pc_ticks >= user_ticks
}

impl PcGuard {
    /// One tick of microphone audio and the detector's word on it; true when a person speaks (not the PC).
    fn hear(&mut self, samples: &[f32], speaking: bool, log: &dyn Fn(&str)) -> bool {
        self.tail.extend_from_slice(samples);
        let extra = self.tail.len().saturating_sub(WINDOW_BINS * 160);
        self.tail.drain(..extra);
        // Judged every tick, so the echo level is learned while the video speaks alone.
        let verdict = self.gate.judge(&envelope_db(&self.tail, 16_000), &self.loopback.envelope(WINDOW_BINS + MAX_LAG_BINS));
        if !speaking || verdict.pc_sound {
            self.pc_ticks += u32::from(speaking);
            self.user_run = 0;
            if self.last_user.elapsed() > DUCK_HOLD {
                self.release(log);
            }
            return false;
        }
        self.last_user = StdInstant::now();
        self.user_ticks += 1;
        self.user_run += 1;
        if verdict.playing && !self.duck_tried && self.user_run >= DUCK_AFTER_TICKS {
            self.duck_tried = true;
            self.ducked = oasis_win::audio::duck_others(DUCK_TO);
            if !self.ducked.is_empty() {
                log(&format!("duck on {} apps", self.ducked.len()));
            }
        }
        true
    }

    /// Give the lowered apps their volume back.
    fn release(&mut self, log: &dyn Fn(&str)) {
        self.duck_tried = false;
        if !self.ducked.is_empty() {
            oasis_win::audio::restore(&std::mem::take(&mut self.ducked));
            log("duck off");
        }
    }
}

impl Drop for PcGuard {
    fn drop(&mut self) {
        oasis_win::audio::restore(&self.ducked);
    }
}

/// The pause that ends a command in live mode (owner 2026-12-16).
pub const LIVE_PAUSE_MS: usize = 700;
/// The pause that ends words to type, a message or plain talk in live mode: a breath in the middle
/// must not cut it in two (owner 2026-12-16).
pub const LIVE_LONG_PAUSE_MS: usize = 1800;
/// In live mode a command is cut at pauses this short, so its last piece is decoded during the end
/// pause and the text is ready when the phrase ends.
const LIVE_CUT_MS: usize = 300;
/// How often live mode takes the microphone's audio (else [`TAKE_EVERY`]).
const LIVE_TAKE_EVERY: std::time::Duration = std::time::Duration::from_millis(100);

impl Voice {
    pub fn new(mut parts: VoiceParts) -> Voice {
        let (jobs, inbox) = mpsc::channel::<SttJob>();
        let (outcomes, results) = mpsc::channel::<SttOutcome>();
        let load_stt = std::mem::replace(&mut parts.load_stt, Box::new(|_| Err("unused".into())));
        let worker = thread::Builder::new()
            .name("oasis-speech".into())
            .spawn(move || speech_thread(&inbox, &outcomes, &load_stt))
            .ok();
        Voice {
            parts,
            host: VoiceSessionHost::new(VoiceSessionConfig::product_defaults(), true),
            mic: None,
            mic_device: String::new(),
            mic_running: false,
            clip: None,
            paused_media: false,
            paused_sessions: Vec::new(),
            dictate_this: true,
            focus_this: Focus::Editable,
            focus_next: Focus::Editable,
            timing: Timing::default(),
            jobs: Some(jobs),
            results,
            worker,
            warmed: String::new(),
            last_stt: StdInstant::now(),
            used: StdInstant::now(),
            freed: false,
            unsent: Vec::new(),
            sent_samples: 0,
            sent_pieces: 0,
            last_take: StdInstant::now(),
            last_level: StdInstant::now(),
            paragraph_before: VecDeque::new(),
            texts: Vec::new(),
            openings: Vec::new(),
            failed: None,
            keep_audio: false,
            recording: Vec::new(),
            recording_rate: 16_000,
            screen: Arc::default(),
            command_names: false,
            live: false,
            unsent_rate: 16_000,
            live_long: false,
            lead_quiet_ms: 0,
            flush_due: false,
            stale_pieces: 0,
            live_session: false,
            vad: None,
            vad_tried: false,
            marks: None,
            vad_ms: 0,
            guard: None,
            guard_tried: false,
            fast: None,
            fast_tried: false,
        }
    }

    /// Load the speech engine now, in the background, when voice is on and these settings need a
    /// different one than was last loaded. Cheap to call often: it only compares the settings.
    pub fn warm(&mut self, settings: &Settings) {
        let key = engine_key(settings);
        // Wispr Flow turns speech into text, so this computer's model is needed only for live mode
        // (owner 2026-12-19: less load on the PC); live mode loads it as it starts.
        if crate::wispr::chosen(settings) && !crate::screen_control::live_on() {
            // Switched to Wispr Flow while the model was loaded: free it.
            if let (false, Some(jobs)) = (self.warmed.is_empty(), &self.jobs) {
                if jobs.send(SttJob { clip: None, settings: settings.clone(), last: true, wake: false, hotwords: Arc::default() }).is_ok() {
                    self.warmed.clear();
                    self.freed = false;
                }
            }
            return;
        }
        if key == self.warmed || !self.ready(settings) {
            return;
        }
        if let Some(jobs) = &self.jobs {
            if jobs.send(SttJob { clip: None, settings: settings.clone(), last: false, wake: false, hotwords: Arc::default() }).is_ok() {
                self.warmed = key;
                self.last_stt = StdInstant::now();
                self.freed = false;
            }
        }
    }

    /// Unused for [`MODEL_IDLE`] with live mode off: free the speech model (600-700 MB; owner
    /// 2026-12-21: OASIS left unused must hold very little memory). [`Voice::use_model`] loads it again.
    fn free_unused(&mut self, ctx: &VoiceContext<'_>) {
        if self.live_session || crate::screen_control::live_on() {
            self.used = StdInstant::now();
        }
        if self.freed || self.warmed.is_empty() || !self.is_idle() || !model_unused(self.used.elapsed()) {
            return;
        }
        if let Some(jobs) = &self.jobs {
            if jobs.send(SttJob { clip: None, settings: ctx.settings.clone(), last: true, wake: false, hotwords: Arc::default() }).is_ok() {
                self.freed = true;
                (ctx.log)(&format!("speech model freed after {} s unused; loads again at the next talk-button press", self.used.elapsed().as_secs()));
            }
        }
    }

    /// Voice is used now (a press, live mode starting): a model freed as unused loads again, while the
    /// user talks.
    fn use_model(&mut self, settings: &Settings) {
        self.used = StdInstant::now();
        if !self.freed {
            return;
        }
        if let Some(jobs) = &self.jobs {
            if jobs.send(SttJob { clip: None, settings: settings.clone(), last: false, wake: false, hotwords: Arc::default() }).is_ok() {
                self.freed = false;
                self.last_stt = StdInstant::now();
            }
        }
    }

    /// Plugged in and idle: the local speech model decodes a moment of silence every few minutes,
    /// so Windows does not move it out of memory. One recording after two idle hours took 22 s to
    /// decode (the timing log, 2026-11-13). On battery the wake at button-down is the only one.
    fn keep_warm(&mut self, settings: &Settings) {
        if self.last_stt.elapsed() < KEEP_WARM_EVERY || !self.is_idle() || self.warmed.is_empty() || self.freed {
            return;
        }
        self.last_stt = StdInstant::now();
        if VoiceSettings::from(settings).use_groq || oasis_win::power::status().on_battery {
            return;
        }
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(SttJob { clip: None, settings: settings.clone(), last: false, wake: true, hotwords: Arc::default() });
        }
    }

    /// The talk button went down. A local model left idle decodes its first piece up to a second
    /// slower (the timing log, 2026-11-13), so it is given a moment of silence to decode now, while
    /// the user is still talking. The same for the polish model.
    fn wake(&mut self, settings: &Settings) {
        if self.dictate_this {
            crate::polish::wake();
        }
        if VoiceSettings::from(settings).use_groq {
            return;
        }
        // A command needs the names' beam recognizer, built in seconds the first time (and after it
        // was freed for idling): build it now, while the person talks, not after release (the first
        // command after start took 6.3 s, 2026-12-03).
        let names = if self.command_names { self.hotwords(settings) } else { Arc::default() };
        if self.last_stt.elapsed() < STT_IDLE && names.is_empty() {
            return;
        }
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(SttJob { clip: None, settings: settings.clone(), last: false, wake: true, hotwords: names });
            self.last_stt = StdInstant::now();
        }
    }

    /// Push-to-talk is switched on and a speech model is there to use.
    pub fn ready(&self, settings: &Settings) -> bool {
        VoiceSettings::from(settings).enabled && (self.parts.model_ready)(settings)
    }

    /// For the status line: `off`, `no_model` or `ready`.
    pub fn state_word(&self, settings: &Settings) -> &'static str {
        if !VoiceSettings::from(settings).enabled {
            "off"
        } else if !(self.parts.model_ready)(settings) {
            "no_model"
        } else {
            "ready"
        }
    }

    pub fn is_idle(&self) -> bool {
        self.host.state() == VoiceState::Idle
    }

    /// Start live mode: one recording that stays open, each phrase handed over at its pause (switched
    /// on in Settings, owner 2026-12-16; not a double-click any more, which locked the pad's buttons).
    /// Local speech only: Groq hears a recording as one request.
    pub fn begin_live(&mut self, now: Instant, ctx: &VoiceContext<'_>) {
        if !self.is_idle() || VoiceSettings::from(ctx.settings).use_groq {
            return;
        }
        self.live_session = true;
        self.use_model(ctx.settings);
        self.warm(ctx.settings);
        // shortcut: always on in live mode when the 110M model is installed (+~0.23 GB RAM); make it a setting before release.
        // The model is loaded for each live session and freed with it (`stop_mic`); a failed load is not retried.
        if self.fast.is_none() && !self.fast_tried {
            let make = Arc::clone(&self.parts.make_fast);
            let (jobs, inbox) = mpsc::channel();
            let (out, results) = mpsc::channel();
            if thread::Builder::new().name("oasis-fast".into()).spawn(move || fast_thread(&*make, &inbox, &out)).is_ok() {
                self.fast = Some(Shadow { jobs, results, audio: Vec::new(), from: 0, no: 0, sent: usize::MAX, end: None, ended: None, got: HashMap::new() });
            }
        }
        if let Some(s) = self.fast.as_mut() {
            (s.from, s.sent, s.end) = (0, usize::MAX, None);
            s.audio.clear();
        }
        self.focus_next = Focus::Unknown;
        self.request(VoiceEvent::BeginRequested { at: now, enabled: true, model_ready: true, dictate: false }, now, ctx);
        self.live_session = false;
    }

    /// Stop live mode: what was said last is still handed over.
    pub fn end_live(&mut self, now: Instant, ctx: &VoiceContext<'_>) {
        if self.is_live() {
            self.request(VoiceEvent::EndRequested { at: now }, now, ctx);
        }
    }

    /// Stop live mode at once and drop the phrase being said (media started: most likely its words).
    /// Not while a live recording that ended by itself is still decoded: its last piece ends it.
    pub fn cancel_live(&mut self, now: Instant, ctx: &VoiceContext<'_>) {
        if !self.live || !matches!(self.host.state(), VoiceState::Capturing { .. }) {
            return;
        }
        (ctx.log)(&format!("live cancelled pieces_in_flight={}", self.paragraph_before.len()));
        // Each piece sent and not decoded has one entry here and comes back once.
        self.stale_pieces += self.paragraph_before.len();
        self.paragraph_before.clear();
        self.texts.clear();
        self.openings.clear();
        self.failed = None;
        (self.flush_due, self.live_long) = (false, false);
        self.timing = Timing::default();
        self.request(VoiceEvent::CancelRequested, now, ctx);
        self.live = false;
    }

    /// What live mode is doing on its own side: `hearing` while the user talks, `thinking` while a
    /// phrase that ended is turned into text, else `listening`.
    pub fn live_phase(&self) -> &'static str {
        use oasis_core::speech::audio::{has_speech, trailing_quiet_ms};
        if self.flush_due {
            "thinking"
        } else if let Some(m) = &self.marks {
            if m.heard(self.sent_samples, usize::MAX) && m.quiet_samples() < 400 * 16 { "hearing" } else { "listening" }
        } else if has_speech(&self.unsent, self.unsent_rate) && trailing_quiet_ms(&self.unsent, self.unsent_rate) < 400 {
            "hearing"
        } else {
            "listening"
        }
    }

    /// Live mode is on: the recording goes on while what was said runs.
    pub fn is_live(&self) -> bool {
        self.live && !self.is_idle()
    }

    /// The first button of the push-to-talk combination went down: start listening already, so the
    /// first words are not lost while the hold is still being recognised.
    pub fn preroll(&mut self, settings: &Settings) {
        if self.is_idle() && !self.mic_running {
            let _ = self.start_mic(settings);
        }
    }

    /// The hold did not become a capture (it was a tap): throw the pre-roll away.
    pub fn discard_preroll(&mut self) {
        if self.is_idle() && self.mic_running {
            self.stop_mic();
            self.clip = None;
        }
    }

    /// What the focus probe found for the recording about to begin; taken by the next begin.
    pub fn set_focus(&mut self, focus: Focus) {
        self.focus_next = focus;
    }

    pub fn request(&mut self, event: VoiceEvent, now: Instant, ctx: &VoiceContext<'_>) {
        match event {
            VoiceEvent::BeginRequested { dictate, enabled, .. } if self.is_idle() => {
                self.timing = Timing::default();
                self.live = self.live_session;
                self.live_long = false;
                self.lead_quiet_ms = 0;
                self.flush_due = false;
                self.dictate_this = dictate;
                self.focus_this = self.focus_next;
                self.command_names = !dictate;
                *self.screen.lock().unwrap_or_else(|e| e.into_inner()) = None;
                if enabled && !dictate {
                    // Read on a thread of its own (30-65 ms of Windows calls): the press never waits.
                    let (read, slot) = (Arc::clone(&self.parts.on_screen), Arc::clone(&self.screen));
                    thread::spawn(move || {
                        let items = read();
                        *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(items);
                    });
                }
                if enabled {
                    self.use_model(ctx.settings);
                    if !dictate {
                        crate::screen_control::wake();
                    }
                    self.wake(ctx.settings);
                }
            }
            VoiceEvent::EndRequested { .. } if !self.is_idle() => {
                self.timing.released = Some(StdInstant::now())
            }
            _ => {}
        }
        self.run(VecDeque::from([event]), now, ctx, false);
    }

    /// The names the speech model listens for in this recording: the Dictionary always, and for a
    /// command the Windows places and what is on screen.
    fn hotwords(&self, settings: &Settings) -> Arc<Vec<String>> {
        // Dictation decodes greedily (faster); only a command listens for names.
        if !self.command_names {
            return Arc::default();
        }
        let dictionary: Vec<String> = VoiceSettings::from(settings).dictation_glossary.into_iter().map(|(_, written)| written).collect();
        // Each place once by its own name ("recycle bin", not all its spoken forms): on the owner's 60
        // clips a long list diluted every name and left fragments ("tra" from "trash").
        let (places, screen): (Vec<String>, Vec<String>) = if self.command_names {
            let mut seen = std::collections::HashSet::new();
            let places = oasis_core::actions::places::names().map(|(_, name, _)| name.to_lowercase()).filter(|n| seen.insert(n.clone())).collect();
            let screen = self.screen.lock().unwrap_or_else(|e| e.into_inner());
            (places, screen.iter().flatten().map(|i| i.stem().to_string()).collect())
        } else {
            (Vec::new(), Vec::new())
        };
        let places: Vec<&str> = places.iter().map(String::as_str).collect();
        Arc::new(oasis_core::speech::hotwords::phrases(&dictionary, &places, &screen))
    }

    /// The programs running now.
    pub fn running_apps(&self) -> Vec<RunningApp> {
        (self.parts.running_apps)()
    }

    /// The files and folders the user can see: as read when this command's press started, else now.
    pub fn on_screen(&self) -> Vec<oasis_core::voice::command::on_screen::ScreenItem> {
        let read = self.screen.lock().unwrap_or_else(|e| e.into_inner()).clone();
        read.unwrap_or_else(|| (self.parts.on_screen)())
    }

    /// The name of the text box that has the focus.
    pub fn focus_name(&self) -> Option<String> {
        (self.parts.focus_name)()
    }

    /// Installed app names already known, for "did you mean …?".
    pub fn app_names(&self) -> Vec<String> {
        (self.parts.app_names)()
    }

    /// Whether `name` is a program installed on this PC.
    pub fn app_installed(&self, name: &str) -> bool {
        (self.parts.app_installed)(name)
    }

    /// Timers and finished transcriptions. Returns what was heard.
    pub fn tick(&mut self, now: Instant, ctx: &VoiceContext<'_>) -> Vec<Heard> {
        // The microphone opens on its own thread; one that could not open ends the recording. A pre-roll
        // that failed (no recording yet) stops quietly: the recording's own start tries again and says why.
        if let Some(why) = self.mic.as_mut().filter(|_| self.mic_running).and_then(|m| m.failure()) {
            self.stop_mic();
            self.clip = None;
            if !self.is_idle() {
                (ctx.emit)(EngineEvent::VoiceDropped { reason: "no_microphone".into() });
                (ctx.emit)(EngineEvent::Note { text: why });
                self.run(VecDeque::from([VoiceEvent::CancelRequested]), now, ctx, false);
            }
        }
        let wispr = { let v = VoiceSettings::from(ctx.settings); v.enabled && v.use_wispr };
        oasis_win::wispr::listen_always(wispr);
        self.keep_warm(ctx.settings);
        self.free_unused(ctx);
        self.fast_drain(ctx);
        self.send_finished_pieces(ctx);
        if !self.is_idle() && !self.live && self.mic_running && self.last_level.elapsed() >= LEVEL_EVERY {
            self.last_level = StdInstant::now();
            if let Some(mic) = self.mic.as_ref() {
                (ctx.emit)(EngineEvent::VoiceLevel { level: (mic.level().clamp(0.0, 1.0) * 100.0).round() as u8 });
            }
        }
        let mut typed = Vec::new();
        let mut events = VecDeque::new();
        while let Ok(outcome) = self.results.try_recv() {
            if self.stale_pieces > 0 {
                self.stale_pieces -= 1;
                continue;
            }
            let paragraph = self.paragraph_before.pop_front().unwrap_or(false);
            if self.live {
                self.timing.segments += 1; // a live phrase's pieces, as push-to-talk counts a recording's
            }
            let last = match outcome {
                SttOutcome::Heard { text, load_ms, stt_ms, last } => {
                    let text = text.trim();
                    if !text.is_empty() {
                        // Dictation only: a command is one line whatever the pauses.
                        if paragraph && self.dictate_this && !self.texts.is_empty() {
                            self.openings.push(text.split_whitespace().take(3).collect::<Vec<_>>().join(" "));
                        }
                        self.texts.push(text.to_string());
                        if self.live && !last {
                            self.live_long = !oasis_core::voice::split::ends_quickly(&join_command_pieces(&self.texts));
                        }
                        // Sentences already finished are polished while the user keeps talking (V17).
                        if !last && self.dictate_this {
                            // Joined as the final text will be, so the cached sentences match it after release.
                            let so_far = join_dictation_pieces(&self.texts, &self.openings, &dictionary_names(ctx.settings));
                            crate::polish::prewarm(&so_far, ctx.settings, &self.openings);
                        }
                    }
                    // Live mode: the piece decoded last is the one the phrase waits for.
                    if last || self.live {
                        self.timing = Timing { load_ms, stt_ms, ..self.timing };
                    }
                    last
                }
                SttOutcome::Failed { why, last } => {
                    self.failed.get_or_insert(why);
                    last
                }
            };
            if !last {
                continue;
            }
            let pieces = std::mem::take(&mut self.texts);
            // A command cut at its pauses is still one phrase: "Search for. Best laptops." would read
            // as two sentences, and in a text field only a one-sentence command may run.
            let paragraphs = std::mem::take(&mut self.openings);
            let text = if self.dictate_this {
                join_dictation_pieces(&pieces, &paragraphs, &dictionary_names(ctx.settings))
            } else {
                join_command_pieces(&pieces)
            };
            // A piece that failed would leave a hole in the middle: report it and type nothing.
            if let Some(why) = self.failed.take() {
                if let Some(code) = oasis_voice::sherpa::blocked_code(&why) {
                    let smart_app_control = oasis_win::hardware::smart_app_control().is_some_and(|s| s != 0);
                    (ctx.emit)(EngineEvent::SpeechBlocked { code, smart_app_control });
                }
                (ctx.emit)(EngineEvent::Note { text: format!("Voice: {why}") });
            } else if !text.is_empty() {
                let audio = (!self.recording.is_empty()).then(|| AudioClip { samples: std::mem::take(&mut self.recording), sample_rate: self.recording_rate });
                typed.push(Heard { text, dictate: self.dictate_this, focus: if self.live { Focus::Unknown } else { self.focus_this }, timing: self.timing, paragraphs, audio, live: self.live });
            }
            self.live = false;
            events.push_back(VoiceEvent::ProcessingFinished);
        }
        // Live mode: the phrase ended (`send_finished_pieces`) and every piece of it is decoded: it
        // is handed over now; the microphone keeps listening for the next one.
        if self.live && self.flush_due && self.paragraph_before.is_empty() {
            self.flush_due = false;
            let timing = std::mem::take(&mut self.timing); // the next phrase starts its own
            let long = std::mem::replace(&mut self.live_long, false);
            let pieces = std::mem::take(&mut self.texts);
            self.openings.clear();
            if let Some(why) = self.failed.take() {
                (ctx.emit)(EngineEvent::Note { text: format!("Voice: {why}") });
            } else {
                // Words to type are joined as dictation: no full stop at each breath.
                let text = if long { join_dictation_pieces(&pieces, &[], &dictionary_names(ctx.settings)) } else { join_command_pieces(&pieces) };
                if !text.is_empty() {
                    let (vad, vad_ms) = (self.marks.is_some(), std::mem::take(&mut self.vad_ms));
                    let (pc_ticks, user_ticks) = self.guard.as_mut().map_or((0, 0), |g| (std::mem::take(&mut g.pc_ticks), std::mem::take(&mut g.user_ticks)));
                    let words = text.split_whitespace().count();
                    if pc_sound_only(user_ticks, pc_ticks) {
                        (ctx.log)(&format!("live pc sound only words={words} pc_sound_ticks={pc_ticks} user_ticks={user_ticks}"));
                    } else {
                        (ctx.log)(&format!("live phrase words={words} vad={} vad_ms={vad_ms} pc_sound_ticks={pc_ticks} user_ticks={user_ticks}", if vad { "on" } else { "off" }));
                        self.fast_line(&text);
                        // The focus is looked at again when it runs: earlier requests may have moved it.
                        typed.push(Heard { text, dictate: false, focus: Focus::Unknown, timing: Timing { handed: Some(StdInstant::now()), vad, vad_ms, ..timing }, paragraphs: Vec::new(), audio: None, live: true });
                    }
                }
            }
        }
        self.run(events, now, ctx, true);
        // Said with Wispr Flow's own key (the talk button stays on this computer's model): handled like a recording, the focus looked
        // at when it runs (a text field types it, elsewhere it is a command).
        if wispr && self.is_idle() {
            while let Some(text) = oasis_win::wispr::take_text() {
                let text = text.trim().to_string();
                if text.is_empty() {
                    continue;
                }
                let focus = wants_dictation(ctx.settings, "", &|| Focus::Unknown);
                typed.push(Heard { text, dictate: focus == Focus::Editable, focus, timing: Timing { released: oasis_win::wispr::take_released(), handed: Some(StdInstant::now()), ..Timing::default() }, paragraphs: Vec::new(), audio: None, live: false });
            }
        }
        #[cfg(feature = "dev-say")]
        if self.is_idle() {
            for text in crate::dev_say::take() {
                typed.push(Heard { text, dictate: false, focus: Focus::NotEditable, timing: Timing { handed: Some(StdInstant::now()), ..Timing::default() }, paragraphs: Vec::new(), audio: None, live: false });
            }
        }
        typed
    }

    /// While the button is held, send each piece of the recording that ended at a pause to be
    /// decoded now. Local model only: Groq is one request per recording.
    fn send_finished_pieces(&mut self, ctx: &VoiceContext<'_>) {
        let settings = ctx.settings;
        let every = if self.live { LIVE_TAKE_EVERY } else { TAKE_EVERY };
        if self.is_idle() || !self.mic_running || self.last_take.elapsed() < every || VoiceSettings::from(settings).use_groq {
            return;
        }
        self.last_take = StdInstant::now();
        let (Some(mic), Some(jobs)) = (self.mic.as_mut(), &self.jobs) else { return };
        let taken = mic.take();
        if self.live && self.marks.is_some() && self.guard.is_none() && !self.guard_tried {
            self.guard_tried = true;
            match (self.parts.make_loopback)() {
                Ok(loopback) => self.guard = Some(PcGuard { loopback, gate: EchoGate::default(), tail: Vec::new(), ducked: Vec::new(), duck_tried: false, last_user: StdInstant::now(), pc_ticks: 0, user_ticks: 0, user_run: 0 }),
                Err(why) => (ctx.log)(&format!("loopback unavailable: {why}")),
            }
        }
        self.unsent.extend_from_slice(&taken.samples);
        self.unsent_rate = taken.sample_rate;
        if let (Some(vad), Some(marks)) = (self.vad.as_mut(), self.marks.as_mut()) {
            let began = StdInstant::now();
            let speaking = vad.feed(&taken.samples);
            self.vad_ms += ms_since(began);
            // The video's speech is not a person: it neither feeds pieces nor holds the phrase open.
            marks.feed(taken.samples.len(), self.guard.as_mut().map_or(speaking, |g| g.hear(&taken.samples, speaking, ctx.log)));
        }
        if self.live {
            Self::fast_watch(self.fast.as_mut(), self.marks.as_ref(), self.sent_samples + self.unsent.len(), &taken.samples);
        }
        if self.keep_audio {
            self.recording.extend_from_slice(&taken.samples);
            self.recording_rate = taken.sample_rate;
        }
        use oasis_core::speech::audio::{cut_at_pause, has_speech, trailing_quiet_ms, COMMAND_PAUSE_MS, SEGMENT_PAUSE_MS};
        let live_command = self.live && !self.live_long;
        let pause_ms = if live_command { LIVE_CUT_MS } else if self.dictate_this || self.live_long { SEGMENT_PAUSE_MS } else { COMMAND_PAUSE_MS };
        let cut_for = |samples: &[f32], rate: u32| {
            if live_command {
                cut_at_pause(samples, rate, LIVE_CUT_MS, 0)
            } else if self.dictate_this || self.live_long {
                oasis_core::speech::audio::segment_cut(samples, rate)
            } else {
                oasis_core::speech::audio::command_cut(samples, rate)
            }
        };
        while let Some(cut) = cut_for(&self.unsent, taken.sample_rate) {
            self.lead_quiet_ms = pause_ms / 2;
            let rest = self.unsent.split_off(cut.min(self.unsent.len()));
            let piece = AudioClip { samples: std::mem::replace(&mut self.unsent, rest), sample_rate: taken.sample_rate };
            let start = self.sent_samples;
            self.sent_samples += piece.samples.len();
            // A piece with no speech is not decoded: beam search answers silence with "Yeah." or
            // "Mm-hmm." (sherpa-onnx 2.0.2, length reward 0.5), as the last piece already is not.
            if !self.heard_speech(start, &piece.samples, piece.sample_rate, ctx.log) {
                continue;
            }
            self.paragraph_before.push_back(self.sent_pieces > 0 && oasis_core::speech::audio::starts_paragraph(&piece.samples, piece.sample_rate));
            self.sent_pieces += 1;
            let _ = jobs.send(SttJob { clip: Some(piece), hotwords: self.hotwords(settings), settings: settings.clone(), last: false, wake: false });
            self.last_stt = StdInstant::now();
        }
        // Live mode: has the phrase ended? A command after LIVE_PAUSE_MS of quiet, words to type after
        // LIVE_LONG_PAUSE_MS. Speech still unsent is sent now as the phrase's last piece.
        if self.live && !self.flush_due {
            let rate = taken.sample_rate.max(1);
            // The detector's last speech, when it runs; else the loudness of the audio.
            let (speech, quiet) = match &self.marks {
                Some(m) => (m.heard(self.sent_samples, self.sent_samples + self.unsent.len()), m.quiet_samples() * 1000 / rate as usize),
                None => {
                    let speech = has_speech(&self.unsent, rate);
                    (speech, trailing_quiet_ms(&self.unsent, rate) + if speech { 0 } else { self.lead_quiet_ms })
                }
            };
            // The detector's quiet starts its linger after the last word: that part is not waited twice.
            let end = if self.live_long { LIVE_LONG_PAUSE_MS } else { LIVE_PAUSE_MS };
            let end = if self.marks.is_some() { end - oasis_voice::vad::MIN_SILENCE_MS } else { end };
            let said = speech || !self.texts.is_empty() || !self.paragraph_before.is_empty();
            if said && quiet >= end {
                if speech {
                    let piece = AudioClip { samples: std::mem::take(&mut self.unsent), sample_rate: rate };
                    self.sent_samples += piece.samples.len();
                    self.paragraph_before.push_back(false);
                    self.sent_pieces += 1;
                    let _ = jobs.send(SttJob { clip: Some(piece), hotwords: self.hotwords(settings), settings: settings.clone(), last: false, wake: false });
                    self.last_stt = StdInstant::now();
                }
                self.lead_quiet_ms = quiet;
                self.flush_due = true;
                // The wait the user feels starts at the last word; the detector's quiet starts after its linger.
                let since_word = quiet + if self.marks.is_some() { oasis_voice::vad::MIN_SILENCE_MS } else { 0 };
                self.timing.end_ms = since_word as u64;
                self.timing.released = StdInstant::now().checked_sub(std::time::Duration::from_millis(since_word as u64));
                if let Some(s) = self.fast.as_mut() {
                    s.ended = Some((s.no, s.end.take()));
                    (s.no, s.from, s.sent) = (s.no + 1, self.sent_samples + self.unsent.len(), usize::MAX);
                    s.audio.clear();
                }
                if let Some(guard) = self.guard.as_mut() {
                    guard.release(ctx.log);
                }
                if let Some(vad) = self.vad.as_mut() {
                    vad.reset();
                }
            }
        }
    }

    /// Live mode, F1: keep this phrase's audio, and when the detector has been quiet for
    /// [`FAST_QUIET_MS`] after speech, send what was said so far to the fast model. A later
    /// snapshot of the same phrase replaces the earlier one's text.
    fn fast_watch(fast: Option<&mut Shadow>, marks: Option<&SpeechMarks>, total: usize, samples: &[f32]) {
        let (Some(s), Some(marks)) = (fast, marks) else { return };
        s.audio.extend_from_slice(samples);
        let extra = s.audio.len().saturating_sub(FAST_MAX_SAMPLES);
        s.audio.drain(..extra);
        if !marks.heard(s.from, total) {
            return;
        }
        let quiet = marks.quiet_samples();
        s.end = StdInstant::now().checked_sub(std::time::Duration::from_millis((quiet / 16) as u64));
        if quiet >= FAST_QUIET_MS * 16 && s.sent != total - quiet {
            s.sent = total - quiet;
            let _ = s.jobs.send(FastJob { phrase: s.no, samples: s.audio.clone() });
        }
    }

    /// Collect what the fast model has finished; if it could not load, say so once and stop.
    fn fast_drain(&mut self, ctx: &VoiceContext<'_>) {
        let Some(s) = self.fast.as_mut() else { return };
        while let Ok(msg) = s.results.try_recv() {
            match msg {
                FastMsg::Heard { phrase, text, decode_ms, ready } => {
                    s.got.insert(phrase, (text, decode_ms, ready));
                }
                FastMsg::Off(why) => {
                    (ctx.log)(&format!("fast shadow off: {why}"));
                    self.fast = None;
                    self.fast_tried = true;
                    return;
                }
            }
        }
    }

    /// At hand-over: one line in `fast-path.jsonl` with the fast text next to the main text. A fast
    /// text still missing now is logged as null. Times count from the detector's last speech.
    fn fast_line(&mut self, main_text: &str) {
        let Some(s) = self.fast.as_mut() else { return };
        let Some((no, end)) = s.ended.take() else { return };
        let got = s.got.remove(&no);
        s.got.retain(|k, _| *k > no);
        let since_end = |t: StdInstant| end.map(|e| t.saturating_duration_since(e).as_millis() as u64);
        let is_app = |n: &str| (self.parts.app_installed)(n) || (self.parts.app_names)().iter().any(|a| a.eq_ignore_ascii_case(n));
        let fast_text = got.as_ref().map(|g| g.0.trim().to_string());
        let fast_closed = fast_text.as_deref().and_then(|t| oasis_core::voice::fast::closed(t, &is_app));
        let main_closed = oasis_core::voice::fast::closed(main_text, &is_app);
        let (fast_ms, main_ms) = (got.as_ref().and_then(|g| since_end(g.2)), since_end(StdInstant::now()));
        let saved = match (&fast_closed, fast_ms, main_ms) {
            (Some(_), Some(f), Some(m)) => Some(m as i64 - f as i64),
            _ => None,
        };
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
        let line = serde_json::json!({
            "at": at, "fast_text": fast_text, "main_text": main_text, "fast_closed": fast_closed, "main_closed": main_closed,
            "same_action": fast_closed.is_some() && fast_closed == main_closed, "would_act": fast_closed.is_some(),
            "fast_ready_ms": fast_ms, "main_ready_ms": main_ms, "fast_decode_ms": got.as_ref().map(|g| g.1), "saved_ms": saved,
        });
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&self.parts.fast_log) {
            use std::io::Write;
            let _ = writeln!(f, "{line}");
        }
    }

    /// Whether a piece (starting `start` samples into the recording) holds speech: the detector's
    /// word when it runs, else the loudness check. Logs a piece only the detector threw out.
    fn heard_speech(&self, start: usize, samples: &[f32], rate: u32, log: &dyn Fn(&str)) -> bool {
        let loud = || oasis_core::speech::audio::has_speech(samples, rate);
        let Some(marks) = &self.marks else { return loud() };
        let heard = marks.heard(start, start + samples.len());
        if !heard && loud() {
            log("vad dropped piece");
        }
        heard
    }

    fn run(&mut self, mut queue: VecDeque<VoiceEvent>, now: Instant, ctx: &VoiceContext<'_>, due: bool) {
        let mut effects: Vec<VoiceEffect> = Vec::new();
        if due {
            self.host.fire_due(now, &mut |e| effects.push(*e));
        }
        loop {
            for effect in std::mem::take(&mut effects) {
                self.effect(effect, now, ctx, &mut queue);
            }
            let Some(event) = queue.pop_front() else { break };
            self.host.apply(event, now, &mut |e| effects.push(*e));
        }
    }

    fn effect(&mut self, effect: VoiceEffect, _now: Instant, ctx: &VoiceContext<'_>, queue: &mut VecDeque<VoiceEvent>) {
        match effect {
            VoiceEffect::StartMic => {
                if let Err(why) = self.start_mic(ctx.settings) {
                    (ctx.emit)(EngineEvent::VoiceDropped { reason: "no_microphone".into() });
                    (ctx.emit)(EngineEvent::Note { text: why });
                    queue.push_back(VoiceEvent::CancelRequested);
                }
            }
            VoiceEffect::StopMic => {
                if self.mic_running {
                    self.stop_mic();
                }
            }
            // Live mode stays on for long: music and videos keep playing.
            VoiceEffect::DuckMedia | VoiceEffect::RestoreMedia if self.live => {}
            VoiceEffect::DuckMedia => {
                // Only what is really playing is paused, so it is not resumed when you had paused
                // it yourself (the bug the C# ducker was rewritten for). Windows' own media
                // sessions cover Spotify, Apple Music and browsers; the extension is the fallback
                // for a YouTube tab that does not report one.
                self.paused_sessions = (self.parts.pause_media)();
                if self.paused_sessions.is_empty() {
                    if let (true, Some(bridge)) = (ctx.youtube_playing, ctx.bridge) {
                        bridge.send_command("playback.pause");
                        self.paused_media = true;
                    }
                }
            }
            VoiceEffect::RestoreMedia => {
                let sessions = std::mem::take(&mut self.paused_sessions);
                if !sessions.is_empty() {
                    (self.parts.resume_media)(sessions);
                }
                if std::mem::take(&mut self.paused_media) {
                    if let Some(bridge) = ctx.bridge {
                        bridge.send_command("playback.resume");
                    }
                }
            }
            // Live mode has its own character at the top; the listening pill stays away.
            VoiceEffect::ShowListening | VoiceEffect::ShowDictating if self.live => {}
            VoiceEffect::ShowListening => {
                (ctx.emit)(EngineEvent::Voice { phase: "listening".into() });
            }
            VoiceEffect::ShowDictating => (ctx.emit)(EngineEvent::Voice { phase: "dictating".into() }),
            VoiceEffect::ShowThinking | VoiceEffect::ShowUnderstanding => {
                (ctx.emit)(EngineEvent::Voice { phase: "thinking".into() });
            }
            VoiceEffect::HideOverlay | VoiceEffect::ScheduleHideOverlay(_) => {
                (ctx.emit)(EngineEvent::Voice { phase: "idle".into() });
            }
            VoiceEffect::BeginProcessing { .. } => {
                if self.mic_running {
                    self.stop_mic();
                }
                let tail = self.clip.take().unwrap_or(AudioClip { samples: Vec::new(), sample_rate: 16_000 });
                if let (Some(vad), Some(marks)) = (self.vad.as_mut(), self.marks.as_mut()) {
                    let began = StdInstant::now();
                    marks.feed(tail.samples.len(), vad.feed(&tail.samples));
                    self.vad_ms += ms_since(began);
                }
                let start = self.sent_samples;
                let mut samples = std::mem::take(&mut self.unsent);
                samples.extend_from_slice(&tail.samples);
                let rate = tail.sample_rate.max(1);
                if self.keep_audio {
                    self.recording.extend_from_slice(&tail.samples);
                    self.recording_rate = rate;
                }
                let pieces = std::mem::take(&mut self.sent_pieces);
                let voice = VoiceSettings::from(ctx.settings);
                let heard_ms = (std::mem::take(&mut self.sent_samples) + samples.len()) as u64 * 1000 / u64::from(rate);
                self.timing.audio_ms = heard_ms;
                self.timing.segments = pieces + 1;
                self.timing.vad = self.marks.is_some();
                self.timing.vad_ms = std::mem::take(&mut self.vad_ms);
                let speech = self.heard_speech(start, &samples, rate, ctx.log);
                // After earlier pieces, a last piece with no speech in it is not decoded.
                if pieces > 0 && !speech {
                    samples.clear();
                    self.timing.segments = pieces;
                }
                let paragraph = pieces > 0 && oasis_core::speech::audio::starts_paragraph(&samples, rate);
                let clip = AudioClip { samples, sample_rate: rate };
                // Too short, or only quiet: the model invents words ("Thank you.") from silence.
                if pieces == 0 && (heard_ms < voice.min_utterance_ms || !speech) {
                    let reason = if heard_ms < voice.min_utterance_ms { "too_short" } else { "no_speech" };
                    (ctx.log)(&format!("dropped {reason} {}", oasis_core::speech::audio::speech_stats(&clip.samples, rate)));
                    (ctx.emit)(EngineEvent::VoiceDropped { reason: reason.into() });
                    (ctx.emit)(EngineEvent::Voice { phase: "idle".into() });
                    queue.push_back(VoiceEvent::ProcessingFinished);
                } else if let Some(jobs) = &self.jobs {
                    self.paragraph_before.push_back(paragraph);
                    self.last_stt = StdInstant::now();
                    if jobs.send(SttJob { clip: Some(clip), hotwords: self.hotwords(ctx.settings), settings: ctx.settings.clone(), last: true, wake: false }).is_err() {
                        self.texts.clear();
                        self.openings.clear();
                        self.paragraph_before.clear();
                        self.failed = None;
                        queue.push_back(VoiceEvent::ProcessingFinished);
                    }
                }
            }
            VoiceEffect::ClearStuckBusy | VoiceEffect::SetTimer { .. } | VoiceEffect::CancelTimer(_) => {}
        }
    }

    fn start_mic(&mut self, settings: &Settings) -> Result<(), String> {
        let device = VoiceSettings::from(settings).microphone;
        if self.mic.is_none() || self.mic_device != device {
            self.mic = Some((self.parts.make_mic)(settings));
            self.mic_device = device;
        }
        if self.mic_running {
            return Ok(());
        }
        let mic = self.mic.as_mut().expect("just created");
        mic.start()?;
        self.mic_running = true;
        self.unsent.clear();
        self.recording.clear();
        self.keep_audio = VoiceSettings::from(settings).keep_history;
        self.sent_samples = 0;
        self.sent_pieces = 0;
        self.last_take = StdInstant::now();
        if !self.vad_tried {
            self.vad_tried = true;
            self.vad = (self.parts.make_vad)();
        }
        // Groq gets the recording whole, so the detector would not be fed.
        self.marks = None;
        self.vad_ms = 0;
        if let Some(vad) = self.vad.as_mut().filter(|_| !VoiceSettings::from(settings).use_groq) {
            vad.reset();
            self.marks = Some(SpeechMarks::default());
        }
        Ok(())
    }

    fn stop_mic(&mut self) {
        if let Some(mic) = self.mic.as_mut() {
            self.clip = Some(mic.stop());
        }
        self.mic_running = false;
        self.guard = None; // gives lowered apps back and stops the loopback
        self.fast = None; // ends the fast thread and frees its model (~0.23 GB)
        self.guard_tried = false;
    }

    /// Stop everything: the recording, and the speech thread.
    pub fn shutdown(&mut self) {
        oasis_win::wispr::listen_always(false); // nobody would take Wispr Flow's text: let it paste again
        if self.mic_running {
            self.stop_mic();
        }
        self.jobs = None; // ends the speech thread
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Cut leading/trailing quiet before STT (spec 1.3). Off: on the 4 real DictationHistory clips
/// (2026-11-17, `trim_ab` example) the frame detector missed quiet speech and the trim dropped
/// real words on all 4 ("and continue with the work"); synthetic clips were unchanged.
const TRIM_BEFORE_STT: bool = false;

/// The fast model (owner 2026-12-17, F1): decodes the latest snapshot only, 2 threads, beside the
/// main speech thread and never waited for.
fn fast_thread(make: &dyn Fn() -> Result<Box<dyn SttEngine>, String>, inbox: &Receiver<FastJob>, out: &Sender<FastMsg>) {
    let mut stt = match make() {
        Ok(stt) => stt,
        Err(why) => {
            let _ = out.send(FastMsg::Off(why));
            return;
        }
    };
    while let Ok(mut job) = inbox.recv() {
        while let Ok(newer) = inbox.try_recv() {
            job = newer;
        }
        let began = StdInstant::now();
        let mut clip = AudioClip { samples: job.samples, sample_rate: 16_000 };
        oasis_core::speech::audio::normalize(&mut clip.samples);
        if let Ok(text) = stt.transcribe(&clip) {
            let _ = out.send(FastMsg::Heard { phrase: job.phrase, text, decode_ms: ms_since(began), ready: StdInstant::now() });
        }
    }
}

/// Loads the speech model on the first recording (it takes seconds) and keeps it.
fn speech_thread(inbox: &Receiver<SttJob>, outcomes: &Sender<SttOutcome>, load: &LoadStt) {
    let mut engine: Option<(String, Box<dyn SttEngine>)> = None;
    let mut last_hotwords: Vec<String> = Vec::new();
    // When a recording last listened for names (a command), so the beam recognizer can be freed.
    let mut named_at: Option<StdInstant> = None;
    loop {
        let next = inbox.recv_timeout(IDLE_CHECK_EVERY);
        // Checked on every job and on the timeout, so it also happens on battery and with Groq,
        // where no keep-warm job comes.
        if named_at.is_some_and(|at| at.elapsed() >= HOTWORDS_IDLE) {
            if let Some((_, stt)) = engine.as_mut() {
                stt.release_idle();
            }
            last_hotwords.clear();
            named_at = None;
        }
        let job = match next {
            Ok(job) => job,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        if job.clip.is_none() && job.last {
            engine = None;
            last_hotwords.clear();
            named_at = None;
            continue;
        }
        let wanted = engine_key(&job.settings);
        let started = StdInstant::now();
        if engine.as_ref().is_none_or(|(have, _)| *have != wanted) {
            engine = None; // free the old model before loading the next one
            last_hotwords.clear(); // a new engine has none
            match load(&job.settings) {
                Ok(loaded) => engine = Some((wanted, loaded)),
                // A failed preload is reported by the first recording that needs the engine.
                Err(why) if job.clip.is_some() => {
                    let _ = outcomes.send(SttOutcome::Failed { why, last: job.last });
                    continue;
                }
                Err(_) => continue,
            }
        }
        let (Some((_, stt)), Some(job_clip)) = (engine.as_mut(), job.clip) else {
            if let (true, Some((_, stt))) = (job.wake, engine.as_mut()) {
                // A command press: its names (and the beam recognizer they need) are set up now.
                if !job.hotwords.is_empty() {
                    if *job.hotwords != last_hotwords {
                        stt.set_hotwords(&job.hotwords);
                        last_hotwords = job.hotwords.to_vec();
                    }
                    named_at = Some(StdInstant::now());
                }
                let _ = stt.transcribe(&AudioClip { samples: vec![0.0; 8_000], sample_rate: 16_000 });
            }
            continue;
        };
        let load_ms = ms_since(started);
        if job_clip.samples.is_empty() {
            let _ = outcomes.send(SttOutcome::Heard { text: String::new(), load_ms, stt_ms: 0, last: job.last });
            continue;
        }
        // The recording goes to the speech model as it was heard (V44: audio cleaning cost accuracy).
        let job_clip = if TRIM_BEFORE_STT {
            AudioClip { samples: oasis_core::speech::audio::trim_to_speech(&job_clip.samples, job_clip.sample_rate).to_vec(), ..job_clip }
        } else {
            job_clip
        };
        let mut job_clip = job_clip;
        oasis_core::speech::audio::normalize(&mut job_clip.samples); // a quiet built-in mic decodes worse
        let voice = VoiceSettings::from(&job.settings);
        if voice.use_groq {
            stt.set_prompt(&crate::groq::prompt_for(&voice.dictation_glossary));
        }
        if *job.hotwords != last_hotwords {
            stt.set_hotwords(&job.hotwords);
            last_hotwords = job.hotwords.to_vec();
        }
        if !last_hotwords.is_empty() {
            named_at = Some(StdInstant::now());
        }
        let decoding = StdInstant::now();
        let outcome = match stt.transcribe(&job_clip) {
            Ok(text) => SttOutcome::Heard {
                text,
                load_ms,
                stt_ms: ms_since(decoding),
                last: job.last,
            },
            Err(e) => SttOutcome::Failed { why: e.to_string(), last: job.last },
        };
        let _ = outcomes.send(outcome);
    }
}

/// No command for this long frees the beam recognizer the names need (+750 MB to 1 GB, the timing
/// log 2026-12-02); like the polish server, which stops after 600 s idle. The next command makes it
/// again (about 8 s).
const HOTWORDS_IDLE: std::time::Duration = std::time::Duration::from_secs(600);
/// How often the speech thread, waiting for work, checks [`HOTWORDS_IDLE`].
const IDLE_CHECK_EVERY: std::time::Duration = std::time::Duration::from_secs(60);

/// Voice unused this long (live mode off): the speech model is freed ([`Voice::free_unused`]).
const MODEL_IDLE: std::time::Duration = std::time::Duration::from_secs(10 * 60);

fn model_unused(since_use: std::time::Duration) -> bool {
    since_use >= MODEL_IDLE
}

/// A speech model not used for this long is woken when the talk button goes down.
const STT_IDLE: std::time::Duration = std::time::Duration::from_secs(20);
/// How often an idle speech model is kept in memory while the PC is plugged in.
const KEEP_WARM_EVERY: std::time::Duration = std::time::Duration::from_secs(240);

/// The capitalised words of the user's Dictionary, lower case: names, for [`join_dictation_pieces`].
fn dictionary_names(settings: &Settings) -> Vec<String> {
    VoiceSettings::from(settings)
        .dictation_glossary
        .iter()
        .flat_map(|(_, written)| written.split_whitespace())
        .filter(|w| w.starts_with(char::is_uppercase))
        .map(|w| w.to_lowercase())
        .collect()
}

/// The pieces of one command, without the full stops the speech model put where the user paused.
fn join_command_pieces(pieces: &[String]) -> String {
    let last = pieces.len().saturating_sub(1);
    pieces
        .iter()
        .enumerate()
        .map(|(i, p)| if i < last { p.trim_end_matches(['.', ',', '!', '?', ' ']) } else { p.as_str() })
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn ms_since(start: StdInstant) -> u64 {
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Owner 2026-12-21: the speech model is freed after 10 minutes unused.
    #[test]
    fn the_speech_model_is_freed_after_ten_minutes_unused() {
        assert!(!model_unused(std::time::Duration::from_secs(9 * 60 + 59)));
        assert!(model_unused(std::time::Duration::from_secs(10 * 60)));
    }

    fn settings(voice: serde_json::Value) -> Settings {
        serde_json::from_value(serde_json::json!({ "Profiles": [], "Voice": voice })).expect("settings")
    }

    #[test]
    fn a_clipless_last_job_frees_the_model_so_the_next_preload_loads_it_again() {
        struct Quiet;
        impl SttEngine for Quiet {
            fn transcribe(&mut self, _: &AudioClip) -> Result<String, oasis_models::ModelError> {
                Ok(String::new())
            }
        }
        let loads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = Arc::clone(&loads);
        let load: LoadStt = Box::new(move |_| {
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(Box::new(Quiet))
        });
        let (jobs, inbox) = mpsc::channel();
        let (out, _results) = mpsc::channel();
        let worker = thread::spawn(move || speech_thread(&inbox, &out, &load));
        let job = |last| SttJob { clip: None, settings: settings(serde_json::json!({ "Enabled": true })), last, wake: false, hotwords: Arc::default() };
        for last in [false, false, true, false] {
            jobs.send(job(last)).unwrap();
        }
        drop(jobs);
        worker.join().unwrap();
        assert_eq!(loads.load(std::sync::atomic::Ordering::SeqCst), 2, "kept once loaded, loaded again after the free");
    }

    #[test]
    fn pc_sound_only_phrases_are_dropped() {
        assert!(pc_sound_only(0, 12) && pc_sound_only(1, 1) && pc_sound_only(2, 5));
        assert!(!pc_sound_only(1, 0) && !pc_sound_only(0, 0), "no PC-sound tick, no proof");
        assert!(!pc_sound_only(3, 20) && !pc_sound_only(2, 1), "the user was heard");
    }

    #[test]
    fn dictionary_names_are_the_capitalised_written_words() {
        let words = settings(serde_json::json!({ "Enabled": true, "DictationGlossary": [{ "Spoken": "kay cad", "Canonical": "KiCad" }, { "Spoken": "dc", "Canonical": "pc" }, { "Spoken": "Sheshank", "Canonical": "Shashank" }] }));
        assert_eq!(dictionary_names(&words), ["kicad", "shashank"]);
    }

    /// Gives the next prepared phrase, else 100 ms of quiet, as a real microphone would.
    struct Mic(Arc<Mutex<VecDeque<Vec<f32>>>>);
    impl VoiceMic for Mic {
        fn start(&mut self) -> Result<(), String> {
            Ok(())
        }
        fn stop(&mut self) -> AudioClip {
            AudioClip { samples: Vec::new(), sample_rate: 16_000 }
        }
        fn take(&mut self) -> AudioClip {
            AudioClip { samples: self.0.lock().unwrap().pop_front().unwrap_or_else(|| vec![0.0; 1_600]), sample_rate: 16_000 }
        }
    }

    /// A voice for live mode tests (no detector, no PC-sound gate) with the speech model `stt`; the
    /// queue gives the microphone its phrases.
    fn live_voice(stt: impl Fn() -> Box<dyn SttEngine> + Send + 'static) -> (Voice, Arc<Mutex<VecDeque<Vec<f32>>>>) {
        let phrases: Arc<Mutex<VecDeque<Vec<f32>>>> = Arc::default();
        let feed = Arc::clone(&phrases);
        let voice = Voice::new(VoiceParts {
            make_mic: Box::new(move |_| Box::new(Mic(Arc::clone(&feed)))),
            model_ready: Box::new(|_| true),
            load_stt: Box::new(move |_| Ok(stt())),
            editable_focus: Box::new(|| Focus::NotEditable),
            focus_name: Box::new(|| None),
            running_apps: Box::new(Vec::new),
            app_installed: Box::new(|_| true),
            on_screen: Arc::new(Vec::new),
            app_names: Box::new(Vec::new),
            pause_media: Box::new(Vec::new),
            resume_media: Box::new(|_| {}),
            make_vad: Box::new(|| None),
            make_loopback: Box::new(|| Err("test".into())),
            make_fast: Arc::new(|| Err("test".into())),
            fast_log: std::path::PathBuf::new(),
        });
        (voice, phrases)
    }

    /// Ticks as the engine does (every 110 ms) until `want` phrases are heard, at most 5 s.
    fn tick_until(voice: &mut Voice, ctx: &VoiceContext<'_>, heard: &mut Vec<Heard>, want: usize) {
        let started = StdInstant::now();
        while heard.len() < want && started.elapsed() < std::time::Duration::from_secs(5) {
            thread::sleep(std::time::Duration::from_millis(110));
            heard.extend(voice.tick(Instant::from_millis(0), ctx));
        }
    }

    /// The timing log's numbers for live mode: each phrase from its own last word, its own pieces.
    #[test]
    fn a_live_phrase_is_timed_from_its_last_word() {
        struct Said;
        impl SttEngine for Said {
            fn transcribe(&mut self, _: &AudioClip) -> Result<String, oasis_models::ModelError> {
                Ok("Open Chrome.".into())
            }
        }
        let (mut voice, phrases) = live_voice(|| Box::new(Said));
        let on = settings(serde_json::json!({ "Enabled": true }));
        let ctx = VoiceContext { emit: &|_| {}, settings: &on, bridge: None, youtube_playing: false, log: &|_| {} };
        voice.begin_live(Instant::from_millis(0), &ctx);
        let mut heard = Vec::new();
        for phrase in 1..=2 {
            // Half a second of speech, then a second of quiet: past the live end.
            phrases.lock().unwrap().push_back([vec![0.1; 8_000], vec![0.0; 16_000]].concat());
            tick_until(&mut voice, &ctx, &mut heard, phrase);
        }
        assert_eq!(heard.len(), 2, "two phrases heard");
        for h in &heard {
            assert_eq!(h.timing.segments, 1, "pieces of this phrase only");
            assert!(h.timing.end_ms >= LIVE_PAUSE_MS as u64, "ended after the live pause: {}", h.timing.end_ms);
            let since = h.timing.released.map(|r| r.elapsed().as_millis() as u64);
            assert!(since.is_some_and(|ms| ms >= h.timing.end_ms), "timed from the last word: {since:?}");
        }
    }

    /// Media started (L6): the phrase being said goes, also its piece the speech model is still decoding.
    #[test]
    fn a_cancelled_live_phrase_is_dropped_even_when_its_piece_comes_back_late() {
        /// Decodes slowly, as the real model does: a short piece is "Open Chrome.", a long one "Play music.".
        struct Slow;
        impl SttEngine for Slow {
            fn transcribe(&mut self, clip: &AudioClip) -> Result<String, oasis_models::ModelError> {
                thread::sleep(std::time::Duration::from_millis(300));
                Ok(if clip.samples.len() < 30_000 { "Open Chrome." } else { "Play music." }.into())
            }
        }
        let (mut voice, phrases) = live_voice(|| Box::new(Slow));
        let on = settings(serde_json::json!({ "Enabled": true }));
        let ctx = VoiceContext { emit: &|_| {}, settings: &on, bridge: None, youtube_playing: false, log: &|_| {} };
        let now = Instant::from_millis(0);
        voice.begin_live(now, &ctx);
        phrases.lock().unwrap().push_back([vec![0.1; 8_000], vec![0.0; 16_000]].concat());
        thread::sleep(std::time::Duration::from_millis(110));
        let mut heard = voice.tick(now, &ctx); // its piece goes to the speech model, back in 300 ms
        voice.cancel_live(now, &ctx);
        assert!(voice.is_idle(), "the live recording stopped");
        voice.begin_live(now, &ctx);
        phrases.lock().unwrap().push_back([vec![0.1; 48_000], vec![0.0; 16_000]].concat());
        tick_until(&mut voice, &ctx, &mut heard, 1);
        let texts: Vec<&str> = heard.iter().map(|h| h.text.as_str()).collect();
        assert_eq!(texts, ["Play music."], "the cancelled phrase never comes back, alone or joined");
    }

    #[test]
    fn a_command_said_with_pauses_is_joined_as_one_phrase() {
        let pieces = ["Search for.".to_string(), "Ha.".to_string(), "Best laptops.".to_string()];
        assert_eq!(join_command_pieces(&pieces), "Search for Ha Best laptops.");
        assert_eq!(join_command_pieces(&["Open Spotify.".to_string()]), "Open Spotify.");
    }

    #[test]
    fn any_change_to_which_engine_runs_needs_a_fresh_load() {
        let local = settings(serde_json::json!({ "Enabled": true }));
        assert_eq!(engine_key(&local), engine_key(&settings(serde_json::json!({ "Enabled": true, "MinUtteranceMs": 500 }))), "unrelated settings keep the loaded engine");
        for other in [
            serde_json::json!({ "Enabled": true, "SttProvider": 1 }),
            serde_json::json!({ "Enabled": true, "ModelFileName": "other-model" }),
            serde_json::json!({ "Enabled": true, "SttProvider": 1, "GroqFallbackToLocal": false }),
            serde_json::json!({ "Enabled": true, "Language": "de" }),
        ] {
            assert_ne!(engine_key(&local), engine_key(&settings(other.clone())), "{other}");
        }
        // A Dictionary change reloads nothing: Groq's prompt is set on the loaded engine (audit #14).
        let words = serde_json::json!([{ "Spoken": "kay cad", "Canonical": "KiCad" }]);
        let local_words = settings(serde_json::json!({ "Enabled": true, "DictationGlossary": words }));
        assert_eq!(engine_key(&local), engine_key(&local_words));
        let groq = settings(serde_json::json!({ "Enabled": true, "SttProvider": 1 }));
        let groq_words = settings(serde_json::json!({ "Enabled": true, "SttProvider": 1, "DictationGlossary": words }));
        assert_eq!(engine_key(&groq), engine_key(&groq_words));
    }
}
