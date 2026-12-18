//! Browser-extension bridge rules. Port of `Oasis.Core/Bridge/*` and the pure part of
//! `Services/BrowserBridge/YouTubeWatchState.cs`.
//!
//! The socket server itself lives in `oasis-platform` / `oasis-app`; this module only holds
//! the decisions: who may connect, which messages are understood, what YouTube is doing, and how a
//! web page's controls read for the goal planner (`page`).

pub mod page;
pub mod policy;
pub mod youtube_watch;

pub use policy::BrowserBridgePolicy;
pub use youtube_watch::{ConfigWhen, YouTubePlaybackPhase, YouTubeWatchEvent, YouTubeWatchState};
