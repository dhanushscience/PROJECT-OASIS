//! Voice session rules. Port of `Oasis.Core/Voice/*`.
//!
//! [`reducer`] is the push-to-talk lifecycle (idle → capturing → busy → idle) as a pure state
//! machine. [`media_duck`] decides whether opening the mic may pause YouTube.
//! [`action_policy`] holds the voice safety invariants.

pub mod action_policy;
pub mod answer;
pub mod command;
pub mod fast;
pub mod lane;
pub mod mail;
pub mod media_duck;
pub mod models;
pub mod placement;
pub mod planner;
pub mod reducer;
pub mod screen;
pub mod scroll;
pub mod self_check;
pub mod split;

/// Where keyboard focus was when a recording started. `Unknown`: the probe timed out, failed, or
/// saw only a window or page container (a browser or Electron page before its accessibility tree
/// is up), so the caret may well be in a text box. `NotEditable`: plainly something else (a button, a menu).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Focus {
    #[default]
    Editable,
    NotEditable,
    Unknown,
}

pub use action_policy::VoiceActionPolicy;
pub use media_duck::{MediaDuckPolicy, MediaPlayback};
pub use reducer::{
    reduce, VoiceEffect, VoiceEvent, VoiceSessionConfig, VoiceState, VoiceTransition,
    MAX_CAPTURE_TIMER, MAX_UTTERANCE,
};
