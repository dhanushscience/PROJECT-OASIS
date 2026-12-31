//! Scrolling that goes on until told to stop ("keep scrolling until I say stop"). A thread of its own
//! turns the mouse wheel a little at a time, so everything else goes on: listening, typing, the pad.
//!
//! The wheel turns what is under the pointer, so the pointer chooses the pane. It is moved into the
//! window in front only when it is outside it. While another window is in front, or the pointer is
//! elsewhere, scrolling waits, so nothing else is scrolled.

use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use oasis_core::voice::scroll::Scroll;
use oasis_win::window::{foreground_window, WindowId};
use oasis_win::{desktop, input};

const EVERY: Duration = Duration::from_millis(100);
/// Wheel units a second; 120 is one notch, about three lines. The start is a reading pace.
const START: f64 = 160.0;
const SLOWEST: f64 = 40.0;
const FASTEST: f64 = 2400.0;
const CHANGE: f64 = 1.7;
/// Programs that ignore part of a notch still see one this size build up.
const LEAST: f64 = 40.0;

struct Going {
    window: WindowId,
    up: bool,
    speed: f64,
}

static GOING: Mutex<Option<Going>> = Mutex::new(None);

fn going() -> MutexGuard<'static, Option<Going>> {
    GOING.lock().unwrap_or_else(|e| e.into_inner())
}

fn changed(speed: f64, faster: bool) -> f64 {
    (if faster { speed * CHANGE } else { speed / CHANGE }).clamp(SLOWEST, FASTEST)
}

fn inside(at: (i32, i32), r: (i32, i32, i32, i32)) -> bool {
    at.0 >= r.0 && at.0 < r.2 && at.1 >= r.1 && at.1 < r.3
}

/// Start, steer or stop. `false`: there is no window to scroll, or none is being scrolled.
pub fn run(how: Scroll) -> bool {
    let mut now = going();
    match (how, now.as_mut()) {
        (Scroll::Stop, _) => *now = None,
        (Scroll::Faster | Scroll::Slower, Some(g)) => g.speed = changed(g.speed, how == Scroll::Faster),
        (Scroll::Faster | Scroll::Slower, None) => return false,
        (Scroll::Up | Scroll::Down, Some(g)) => {
            g.up = how == Scroll::Up;
            if let Some(window) = foreground_window() {
                g.window = window;
            }
        }
        (Scroll::Up | Scroll::Down, None) => {
            let Some(window) = foreground_window() else { return false };
            if let Some(r) = desktop::window_rect(window) {
                if !input::pointer().is_some_and(|at| inside(at, r)) {
                    input::move_pointer((r.0 + r.2) / 2, (r.1 + r.3) / 2);
                }
            }
            *now = Some(Going { window, up: how == Scroll::Up, speed: START });
            if std::thread::Builder::new().name("oasis-scroll".into()).spawn(turn).is_err() {
                *now = None;
                return false;
            }
        }
    }
    true
}

fn turn() {
    let mut due = 0.0;
    loop {
        std::thread::sleep(EVERY);
        let (window, up, speed) = {
            let now = going();
            let Some(g) = now.as_ref() else { return };
            (g.window, g.up, g.speed)
        };
        let here = foreground_window() == Some(window) && desktop::window_rect(window).zip(input::pointer()).is_some_and(|(r, at)| inside(at, r));
        if !here {
            continue;
        }
        due += speed * EVERY.as_secs_f64();
        if due >= LEAST {
            let _ = input::wheel(if up { due as i32 } else { -(due as i32) });
            due = 0.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_speed_stays_within_its_limits() {
        assert!(changed(START, true) > START && changed(START, false) < START);
        assert_eq!((0..20).fold(START, |s, _| changed(s, true)), FASTEST);
        assert_eq!((0..20).fold(START, |s, _| changed(s, false)), SLOWEST);
    }

    #[test]
    fn only_a_pointer_in_the_window_counts() {
        assert!(inside((10, 10), (0, 0, 20, 20)));
        assert!(!inside((20, 10), (0, 0, 20, 20)) && !inside((-1, 10), (0, 0, 20, 20)));
    }
}
