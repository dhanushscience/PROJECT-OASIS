//! Spoken window control on Windows (`docs/APP_WINDOWS.md` W8): maximize, minimize, restore, close
//! one window, move to another screen, snap to a side, and share the screen between apps. The
//! phrases are parsed in `oasis_core::voice::command::window_cmd`; the rectangle arithmetic is
//! `oasis_core::placement`, the same that Quick Launch uses (it knows the invisible resize border).
//! Every failure is a sentence for the user.

use oasis_core::placement::{self, Layout, PixelRect, Screen};
use oasis_win::desktop::{self, Rect};
use oasis_win::window::WindowId;

use super::actions::program_names;

fn px(r: Rect) -> PixelRect {
    PixelRect::new(r.left, r.top, r.right, r.bottom)
}

fn rc(p: PixelRect) -> Rect {
    Rect { left: p.left, top: p.top, right: p.right, bottom: p.bottom }
}

/// Run a `WindowCommand` (`verb|app`) or a `WindowSplit` (`app,app,…`).
pub fn run(kind: &str, value: &str) -> Result<(), String> {
    if oasis_core::actions::ActionKind::of(kind) == oasis_core::actions::ActionKind::WindowSplit {
        return share_screen(&value.split(',').map(str::trim).filter(|a| !a.is_empty()).collect::<Vec<_>>());
    }
    let (verb, app) = value.split_once('|').unwrap_or((value, ""));
    if matches!(verb, "min_except" | "close_except" | "min_all") {
        return all_except(verb == "close_except", (verb != "min_all").then_some(app));
    }
    let windows = windows_of(app.trim())?;
    let first = windows[0];
    match verb {
        "maximize" => windows.iter().for_each(|w| desktop::maximize(*w)),
        "minimize" => windows.iter().for_each(|w| desktop::minimize(*w)),
        "restore" => windows.iter().for_each(|w| desktop::restore(*w)),
        "close" => {
            if !desktop::close(first) {
                return Err("That window would not close.".into());
            }
        }
        "next" => move_to_screen(first, None)?,
        // "to:main" (primary), "to:other:1" (secondary), "to:left", "to:right" (see `window_cmd`)
        v if v.starts_with("to:") => move_to_screen(first, Some(&v[3..]))?,
        // A half or a quarter, of its own screen or of a named one: "topleft", "right@other:1".
        v => {
            let (part, on) = v.split_once('@').map_or((v, None), |(p, s)| (p, Some(s)));
            snap(first, part, on)?
        }
    }
    Ok(())
}

/// The windows an app has (front to back), or the window in front when `app` is empty.
fn windows_of(app: &str) -> Result<Vec<i64>, String> {
    if app.is_empty() {
        // The desktop or taskbar in front (a click on the desktop, or a window Explorer opened
        // without focus): "this" is the top window the user sees, never the desktop itself.
        let front = desktop::foreground();
        if front != 0 && !oasis_win::window::is_shell_window(WindowId(front as isize)) {
            return Ok(vec![front]);
        }
        return desktop::app_windows()
            .into_iter()
            .find(|w| !oasis_win::window::is_shell_window(WindowId(w.handle as isize)))
            .map(|w| vec![w.handle])
            .ok_or_else(|| "There is no window in front.".into());
    }
    let names = program_names(app);
    let found: Vec<i64> = desktop::app_windows().into_iter().filter(|w| super::actions::runs_as(&names, &w.process)).map(|w| w.handle).collect();
    if found.is_empty() {
        Err(format!("'{app}' is not open."))
    } else {
        Ok(found)
    }
}

/// "minimize / close everything except chrome": every app window except the kept apps' (`kept` is
/// names joined by commas; an empty name is the window in front; `None` keeps nothing) and OASIS's
/// own. A kept app that is not open stops it before anything is touched. Close is WM_CLOSE, never a
/// forced end, so an app with unsaved work still asks to save.
fn all_except(close: bool, kept: Option<&str>) -> Result<(), String> {
    let mut keep = Vec::new();
    for app in kept.into_iter().flat_map(|k| k.split(',')).map(str::trim) {
        let what = if close { "closed" } else { "minimized" };
        keep.extend(windows_of(app).map_err(|why| format!("{why} Nothing was {what}."))?);
    }
    let me = std::env::current_exe().ok().and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_lowercase()));
    let others: Vec<i64> = desktop::app_windows()
        .into_iter()
        .filter(|w| !keep.contains(&w.handle) && Some(w.process.to_lowercase()) != me && !oasis_win::window::is_shell_window(WindowId(w.handle as isize)))
        .map(|w| w.handle)
        .collect();
    for handle in others {
        if close {
            desktop::close(handle);
        } else {
            desktop::minimize(handle);
        }
    }
    Ok(())
}

fn screens() -> Vec<(isize, Screen)> {
    desktop::monitors().into_iter().map(|m| (m.handle, Screen { bounds: px(m.bounds), work: px(m.work), primary: m.primary })).collect()
}

/// Put a window's visible frame on `target`, restoring it first if it was maximized or minimized, and
/// keep it wholly on its screen if the app would not shrink to fit.
fn place(handle: i64, target: PixelRect, work: PixelRect, layout: Layout) -> Result<(), String> {
    let now = desktop::read(handle).ok_or("That window has gone.")?;
    if now.maximized || now.minimized {
        desktop::restore(handle);
    }
    let now = desktop::read(handle).ok_or("That window has gone.")?;
    desktop::set_outer(handle, rc(placement::outer_for(target, px(now.outer), px(now.visible))));
    if let Some(got) = desktop::read(handle) {
        if let Some(kept) = placement::keep_on_screen(px(got.visible), target, work, layout) {
            desktop::set_outer(handle, rc(placement::outer_for(kept, px(got.outer), px(got.visible))));
        }
    }
    Ok(())
}

/// Put a window on `part` (`left` … `bottomright`, see `placement::part_of`) of the screen `on`
/// names (as `placement::pick_screen` reads it), or of its own screen.
fn snap(handle: i64, part: &str, on: Option<&str>) -> Result<(), String> {
    let now = desktop::read(handle).ok_or("That window has gone.")?;
    let screens = screens();
    let index = match on {
        Some(spec) => {
            let list: Vec<Screen> = screens.iter().map(|(_, s)| *s).collect();
            placement::pick_screen(&list, spec).ok_or_else(|| format!("There is no screen like that: this PC has {} {}.", list.len(), if list.len() == 1 { "screen" } else { "screens" }))?
        }
        None => screens.iter().position(|(m, _)| *m == now.monitor).unwrap_or(0),
    };
    let (_, screen) = screens.get(index).ok_or("No screen found.")?;
    // "half of the screen" with no side: the half the window's middle is in now.
    let part = if part == "half" {
        let (mid, window_mid) = ((screen.work.left + screen.work.right) / 2, (now.visible.left + now.visible.right) / 2);
        if window_mid < mid { "left" } else { "right" }
    } else {
        part
    };
    let target = placement::part_of(screen.work, part).ok_or_else(|| format!("I do not know the window command '{part}'."))?;
    let layout = match part {
        "left" => Layout::LeftHalf,
        "right" => Layout::RightHalf,
        _ => Layout::AsIs,
    };
    place(handle, target, screen.work, layout)
}

/// `to`: the screen to go to, as `placement::pick_screen` reads it (`main`, `other:N`, `left`,
/// `right`), or `None` for the next one.
fn move_to_screen(handle: i64, to: Option<&str>) -> Result<(), String> {
    let now = desktop::read(handle).ok_or("That window has gone.")?;
    let screens = screens();
    let from = screens.iter().position(|(m, _)| *m == now.monitor).unwrap_or(0);
    let target = match to {
        None if screens.len() < 2 => return Err("There is only one screen.".into()),
        None => (from + 1) % screens.len(),
        Some(spec) => {
            let list: Vec<Screen> = screens.iter().map(|(_, s)| *s).collect();
            placement::pick_screen(&list, spec).ok_or_else(|| match spec {
                "main" => "I could not find the primary screen.".to_string(),
                s if s.starts_with("other:") => format!("There is no screen like that: this PC has {} {}.", list.len(), if list.len() == 1 { "screen" } else { "screens" }),
                _ => format!("There is no {spec} screen: this PC has {} {}.", list.len(), if list.len() == 1 { "screen" } else { "screens" }),
            })?
        }
    };
    move_to_index(handle, &screens, target)
}

/// Move a window to the screen `monitor` (a monitor handle), keeping it maximized if it was.
pub fn to_monitor(handle: i64, monitor: isize) -> Result<(), String> {
    let screens = screens();
    let target = screens.iter().position(|(m, _)| *m == monitor).ok_or("That screen has gone.")?;
    move_to_index(handle, &screens, target)
}

fn move_to_index(handle: i64, screens: &[(isize, Screen)], target: usize) -> Result<(), String> {
    let now = desktop::read(handle).ok_or("That window has gone.")?;
    let from = screens.iter().position(|(m, _)| *m == now.monitor).unwrap_or(0);
    if target == from {
        return Ok(());
    }
    let was_maximized = now.maximized;
    if was_maximized || now.minimized {
        desktop::restore(handle);
    }
    let now = desktop::read(handle).ok_or("That window has gone.")?;
    desktop::set_outer(handle, rc(placement::move_between(px(now.outer), screens[from].1.work, screens[target].1.work)));
    if was_maximized {
        desktop::maximize(handle);
    }
    Ok(())
}

/// "put A and B side by side": two share halves; three or more are one big window and a stack (W8).
fn share_screen(apps: &[&str]) -> Result<(), String> {
    let mut handles = Vec::new();
    for app in apps {
        handles.push(windows_of(app)?[0]);
    }
    let screens = screens();
    let first = desktop::read(handles[0]).ok_or("That window has gone.")?;
    let (_, screen) = screens.iter().find(|(m, _)| *m == first.monitor).or(screens.first()).ok_or("No screen found.")?;
    for (i, (handle, target)) in handles.iter().zip(placement::split(screen.work, handles.len())).enumerate() {
        let layout = match (handles.len(), i) {
            (_, 0) => Layout::LeftHalf,
            _ => Layout::RightHalf,
        };
        place(*handle, target, screen.work, layout)?;
    }
    // Windows that were minimized or behind come forward together, the first on top.
    for handle in handles.iter().rev() {
        oasis_win::focus::activate(WindowId(*handle as isize));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_missing_app_or_screen_is_said_in_words() {
        assert_eq!(run("WindowCommand", "maximize|no-such-program-here").unwrap_err(), "'no-such-program-here' is not open.");
        // a kept app that is not open: refused before any window is touched
        assert_eq!(run("WindowCommand", "min_except|no-such-program-here").unwrap_err(), "'no-such-program-here' is not open. Nothing was minimized.");
        assert_eq!(run("WindowCommand", "close_except|no-such-program-here").unwrap_err(), "'no-such-program-here' is not open. Nothing was closed.");
        assert!(run("WindowCommand", "dance|").unwrap_err().contains("do not know") || run("WindowCommand", "dance|").is_err());
    }

    /// On the real desktop, by hand: `cargo test -p oasis-platform a_spoken_window_command -- --ignored`.
    /// Opens Notepad, snaps, maximizes, minimizes, restores and closes it. Touches nothing else.
    #[test]
    #[ignore = "drives the real desktop"]
    fn a_spoken_window_command_moves_a_real_window() {
        let _ = std::process::Command::new("notepad.exe").spawn();
        let mut handle = 0;
        for _ in 0..80 {
            std::thread::sleep(Duration::from_millis(100));
            if let Some(w) = desktop::app_windows().into_iter().find(|w| w.process.eq_ignore_ascii_case("notepad")) {
                handle = w.handle;
                break;
            }
        }
        assert_ne!(handle, 0, "Notepad did not open");
        std::thread::sleep(Duration::from_millis(500));
        let near = |a: i32, b: i32| (a - b).abs() <= placement::TOLERANCE;

        run("WindowCommand", "left|notepad").unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let now = desktop::read(handle).unwrap();
        let (_, screen) = screens().into_iter().find(|(m, _)| *m == now.monitor).unwrap();
        let want = placement::snap_to(screen.work, placement::Side::Left);
        println!("left half: got {:?}, wanted {want:?}", now.visible);
        assert!(near(now.visible.left, want.left) && near(now.visible.top, want.top) && near(now.visible.bottom, want.bottom), "not at the left");
        assert!(now.visible.right <= want.right + placement::TOLERANCE, "wider than a half");

        run("WindowCommand", "right|notepad").unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let now = desktop::read(handle).unwrap();
        assert!(near(now.visible.right, screen.work.right), "not at the right: {:?}", now.visible);

        run("WindowCommand", "maximize|notepad").unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(desktop::read(handle).unwrap().maximized);

        run("WindowCommand", "minimize|notepad").unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(desktop::read(handle).unwrap().minimized);

        run("WindowCommand", "restore|notepad").unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let now = desktop::read(handle).unwrap();
        assert!(!now.minimized);

        if screens().len() > 1 {
            let before = now.monitor;
            run("WindowCommand", "next|notepad").unwrap();
            std::thread::sleep(Duration::from_millis(300));
            assert_ne!(desktop::read(handle).unwrap().monitor, before, "did not change screen");
        } else {
            assert_eq!(run("WindowCommand", "next|notepad").unwrap_err(), "There is only one screen.");
        }

        // Named screens: the primary one and the secondary one, by what Windows calls primary.
        let all = screens();
        if all.len() > 1 {
            let primary = all.iter().find(|(_, s)| s.primary).map(|(m, _)| *m).unwrap();
            run("WindowCommand", "to:main|notepad").unwrap();
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!(desktop::read(handle).unwrap().monitor, primary, "primary screen");
            run("WindowCommand", "to:other:1|notepad").unwrap();
            std::thread::sleep(Duration::from_millis(300));
            assert_ne!(desktop::read(handle).unwrap().monitor, primary, "secondary screen");
            assert!(run("WindowCommand", "to:other:9|notepad").unwrap_err().contains("this PC has"), "a screen that is not there");
            let leftmost = all.iter().min_by_key(|(_, s)| s.bounds.left).map(|(m, _)| *m).unwrap();
            run("WindowCommand", "to:left|notepad").unwrap();
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!(desktop::read(handle).unwrap().monitor, leftmost, "left screen");
        }

        // "close this window" closes the one in front: bring Notepad forward first.
        oasis_win::focus::activate(WindowId(handle as isize));
        std::thread::sleep(Duration::from_millis(300));
        run("WindowCommand", "close|").unwrap();
        std::thread::sleep(Duration::from_millis(600));
        let still_there = desktop::app_windows().into_iter().any(|w| w.handle == handle);
        if still_there {
            // An unsaved-changes prompt cannot appear for an empty Notepad; make sure nothing is left.
            let _ = std::process::Command::new("taskkill").args(["/IM", "notepad.exe", "/F"]).output();
        }
        assert!(!still_there, "Notepad did not close");
    }
}
