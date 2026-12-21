//! Live mode waits while a video or a song plays, so it never acts on their words (owner 2026-12-20,
//! L6 in docs/LIVE_MULTITASK.md). Meanwhile the talk button is push-to-talk.

use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use oasis_core::speech::echo::PLAYING_DB;
use oasis_core::Instant;

/// Live mode records again only this long after the media and push-to-talk end: the media read is up
/// to 0.5 s late, and media that push-to-talk paused plays again at let-go.
pub(super) const LIVE_MEDIA_QUIET: Duration = Duration::from_secs(2);

/// When live mode may record. `last`: when media last played, or push-to-talk ran during the wait.
/// `resumed`: the user asked to listen with the media on (L7).
#[derive(Default)]
pub(super) struct MediaWait {
    last: Option<Instant>,
    resumed: bool,
}

impl MediaWait {
    /// `media`: a video or a song plays now. `talking`: the microphone is in use (push-to-talk, or live
    /// mode itself); push-to-talk pauses the media, so during a wait it counts as media.
    pub(super) fn may_record(&mut self, now: Instant, media: bool, talking: bool) -> bool {
        if self.resumed {
            if media {
                self.last = Some(now);
            }
            // Ends once no media played for the quiet time; the next media makes live mode wait again.
            if self.last.is_some_and(|t| now.since(t) >= LIVE_MEDIA_QUIET) {
                (self.resumed, self.last) = (false, None);
            }
            return true;
        }
        if media || (talking && self.last.is_some()) {
            self.last = Some(now);
        }
        if self.last.is_some_and(|t| now.since(t) < LIVE_MEDIA_QUIET) {
            return false;
        }
        self.last = None;
        true
    }

    /// Listen while the media plays (the pill's Resume, "start live mode"). Counted from `now`: the
    /// media read can be up to 0.5 s late after push-to-talk let the media play again.
    pub(super) fn resume(&mut self, now: Instant) {
        (self.resumed, self.last) = (true, Some(now));
    }
}

/// How much of the speakers' last second ([`speakers_playing`]) has sound for it to count as media.
const SOUND_SHARE: f32 = 0.5;

/// The speakers play media: at least [`SOUND_SHARE`] of `bins` (10 ms, dBFS) is at the playing level.
fn speakers_playing(bins: &[f32]) -> bool {
    !bins.is_empty() && bins.iter().filter(|&&d| d >= PLAYING_DB).count() as f32 >= SOUND_SHARE * bins.len() as f32
}

/// What plays now, as last read: `Some("session")` when a Windows media session plays (a browser,
/// Spotify, …), `Some("speakers")` when the speakers play sound for most of the last second (any app,
/// any site), else `None`. Only real playback counts: the YouTube extension tells that a video page
/// is open, not that it plays (no pause event), so a paused video held live mode off (owner
/// 2026-12-21). A thread of its own reads it every 0.5 s while live mode is switched on, and keeps
/// the speakers' loopback open only then. The first call starts that thread.
pub(super) fn media_playing() -> Option<&'static str> {
    static PLAYING: AtomicU8 = AtomicU8::new(0);
    static WATCH: std::sync::Once = std::sync::Once::new();
    WATCH.call_once(|| {
        let _ = std::thread::Builder::new().name("oasis-media".into()).spawn(|| {
            let mut speakers: Option<oasis_voice::Loopback> = None;
            loop {
                let on = crate::screen_control::live_on();
                if !on {
                    speakers = None;
                } else if speakers.is_none() {
                    speakers = oasis_voice::Loopback::start().ok(); // shortcut: no log when it fails; the media session still counts
                }
                let now = if !on {
                    0
                } else if oasis_win::media::playing() {
                    1
                } else if speakers.as_ref().is_some_and(|s| speakers_playing(&s.envelope(100))) {
                    2
                } else {
                    0
                };
                PLAYING.store(now, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(500));
            }
        });
    });
    match PLAYING.load(Ordering::SeqCst) {
        1 => Some("session"),
        2 => Some("speakers"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oasis_core::speech::echo::FLOOR_DB;

    #[test]
    fn live_mode_waits_two_seconds_after_media_and_push_to_talk() {
        let at = Instant::from_millis;
        let mut wait = MediaWait::default();
        assert!(wait.may_record(at(0), false, false), "no media: records at once");
        assert!(wait.may_record(at(0), false, true), "the live recording itself holds nothing");
        assert!(!wait.may_record(at(100), true, true), "media plays: waits");
        assert!(!wait.may_record(at(2_000), false, false), "1.9 s after the media: still waits");
        assert!(wait.may_record(at(2_100), false, false), "2 s after: records");
        assert!(!wait.may_record(at(3_000), true, false));
        assert!(!wait.may_record(at(4_900), false, true), "push-to-talk during the wait");
        assert!(!wait.may_record(at(6_800), false, false), "push-to-talk extends the wait");
        assert!(wait.may_record(at(6_900), false, false));
    }

    /// The pill's Resume or "start live mode" (L7): live mode listens with the media on, until it stops.
    #[test]
    fn resume_listens_while_this_media_plays_and_the_next_media_waits_again() {
        let at = Instant::from_millis;
        let mut wait = MediaWait::default();
        assert!(!wait.may_record(at(0), true, false), "media: waits");
        wait.resume(at(100));
        assert!(wait.may_record(at(200), false, false), "resumed: the media read may still be late");
        assert!(wait.may_record(at(600), true, true), "listens with the media on");
        assert!(wait.may_record(at(9_000), true, true), "the same media");
        assert!(wait.may_record(at(10_900), false, true), "a gap under 2 s (the next song)");
        assert!(wait.may_record(at(11_000), false, true), "no media for 2 s: resume ends");
        assert!(!wait.may_record(at(12_000), true, true), "the next media waits again");
    }

    /// A video in any app or site counts by its sound (owner 2026-12-21: a video still reached live
    /// mode); a short sound (a ding, a click) does not.
    #[test]
    fn the_speakers_play_media_when_most_of_the_last_second_has_sound() {
        let (loud, quiet) = (-30.0, FLOOR_DB);
        assert!(!speakers_playing(&[quiet; 100]), "silence");
        let mut ding = vec![quiet; 100];
        ding[80..100].fill(loud);
        assert!(!speakers_playing(&ding), "a 0.2 s ding");
        let mut speech = vec![loud; 100];
        speech[10..40].fill(quiet);
        assert!(speakers_playing(&speech), "a video with a short gap between words");
        assert!(!speakers_playing(&[-60.0; 100]), "sound under the playing level");
    }
}

/// By hand, with sound playing (a tone, a video): `cargo test -p oasis-engine --lib speakers_hear -- --ignored --nocapture`.
#[cfg(test)]
#[test]
#[ignore]
fn speakers_hear_what_plays() {
    let speakers = oasis_voice::Loopback::start().expect("loopback");
    let mut heard = 0;
    for _ in 0..16 {
        std::thread::sleep(Duration::from_millis(500));
        let bins = speakers.envelope(100);
        let loud = bins.iter().filter(|&&d| d >= PLAYING_DB).count();
        println!("loud bins {loud}/100 playing={}", speakers_playing(&bins));
        heard += usize::from(speakers_playing(&bins));
    }
    assert!(heard > 0, "nothing heard");
}
