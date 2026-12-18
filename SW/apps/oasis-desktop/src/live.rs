//! Live mode's character (owner 2026-12-16): a small OASIS face at the top middle of the screen the
//! pointer is on, shown while live mode is on, with an animation for each phase (listening, hearing,
//! thinking, working, asking). The page is `ui/live.html`; it draws itself from the `engine-event`
//! broadcast. It never takes focus and lets every click through. At the top, so it never covers the
//! questions and notes at the bottom middle.

use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, Runtime, WebviewUrl, WebviewWindowBuilder};

pub const LABEL: &str = "live";
/// The window in logical units: the face, the word beside it, and room for the shadow.
const SIZE: (f64, f64) = (210.0, 72.0);
/// Gap between the top of the work area and the window.
const TOP: f64 = 6.0;

/// Create the window, hidden.
pub fn create<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("live.html".into()))
        .title("OASIS Live")
        .inner_size(SIZE.0, SIZE.1)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focusable(false)
        .focused(false)
        .visible(false)
        .build()?;
    window.set_ignore_cursor_events(true)
}

/// Show it at the top middle while live mode is on, hide it when it goes off.
pub fn on_engine_event<R: Runtime>(app: &AppHandle<R>, event: &oasis_engine::EngineEvent) {
    let oasis_engine::EngineEvent::Live { phase, .. } = event else { return };
    let Some(window) = app.get_webview_window(LABEL) else { return };
    if phase == "off" {
        let _ = window.hide();
        return;
    }
    let _ = place(app, &window);
    let _ = crate::hud::show_quiet(&window);
}

fn place<R: Runtime>(app: &AppHandle<R>, window: &tauri::WebviewWindow<R>) -> tauri::Result<()> {
    #[cfg(windows)]
    {
        let monitors = oasis_win::desktop::monitors();
        let at = oasis_win::desktop::cursor_monitor();
        let Some(screen) = monitors.iter().find(|m| Some(m.handle) == at).or_else(|| monitors.iter().find(|m| m.primary)) else { return Ok(()) };
        let scale = app
            .available_monitors()?
            .iter()
            .find(|m| (m.position().x, m.position().y) == (screen.bounds.left, screen.bounds.top))
            .map_or(1.0, |m| m.scale_factor());
        let (pw, ph) = ((SIZE.0 * scale).round() as i32, (SIZE.1 * scale).round() as i32);
        let work = screen.work;
        let (x, y) = (work.left + (work.right - work.left - pw) / 2, work.top + (TOP * scale).round() as i32);
        // Position, size, position: a window that crosses to a screen with another scale is resized by Windows.
        window.set_position(PhysicalPosition::new(x, y))?;
        window.set_size(PhysicalSize::new(pw as u32, ph as u32))?;
        window.set_position(PhysicalPosition::new(x, y))?;
    }
    #[cfg(not(windows))]
    let _ = (app, window);
    Ok(())
}
