//! Numbered labels (owner 2026-12-18, "show numbers"): a click-through window over the screen the
//! window in front is on, with a small badge on each control the engine numbered. The engine calls
//! the sink set in [`create`]; the page is `ui/labels.html`. The window is hidden from screenshots,
//! so a goal's pictures do not show it.

use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, Runtime, WebviewUrl, WebviewWindowBuilder};

pub const LABEL: &str = "labels";

pub fn create<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("labels.html".into()))
        .title("OASIS Numbers")
        .inner_size(100.0, 100.0)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focusable(false)
        .focused(false)
        .content_protected(true)
        .visible(false)
        .build()?;
    window.set_ignore_cursor_events(true)?;
    #[cfg(windows)]
    {
        let app = app.clone();
        oasis_engine::screen_control::set_label_sink(move |badges| show(&app, badges));
    }
    Ok(())
}

/// Draw `badges` (screen pixels), or take the window down on `None`.
#[cfg(windows)]
fn show<R: Runtime>(app: &AppHandle<R>, badges: Option<Vec<oasis_engine::screen_control::Badge>>) {
    let Some(window) = app.get_webview_window(LABEL) else { return };
    let Some(badges) = badges else {
        let _ = crate::hide_window(&window);
        let _ = window.emit("labels", Vec::<()>::new());
        return;
    };
    let monitors = oasis_win::desktop::monitors();
    // The screen the labels are mostly on: where the middle of them is.
    let (mut l, mut t, mut r, mut b) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for x in &badges {
        (l, t, r, b) = (l.min(x.rect.0), t.min(x.rect.1), r.max(x.rect.2), b.max(x.rect.3));
    }
    let (mx, my) = ((l + r) / 2, (t + b) / 2);
    let Some(screen) = monitors
        .iter()
        .find(|m| mx >= m.bounds.left && mx < m.bounds.right && my >= m.bounds.top && my < m.bounds.bottom)
        .or_else(|| monitors.iter().find(|m| m.primary))
    else {
        return;
    };
    let (w, h) = (screen.bounds.right - screen.bounds.left, screen.bounds.bottom - screen.bounds.top);
    let spots: Vec<_> = badges
        .iter()
        .map(|x| ((x.rect.0, x.rect.1), x.n))
        .filter(|((x, y), _)| *x >= screen.bounds.left && *x < screen.bounds.right && *y >= screen.bounds.top && *y < screen.bounds.bottom)
        .map(|((x, y), n)| serde_json::json!({ "n": n, "x": x - screen.bounds.left, "y": y - screen.bounds.top }))
        .collect();
    // Position, size, position: a window that crosses to a screen with another scale is resized by Windows.
    let at = PhysicalPosition::new(screen.bounds.left, screen.bounds.top);
    let _ = window.set_position(at);
    let _ = window.set_size(PhysicalSize::new(w as u32, h as u32));
    let _ = window.set_position(at);
    let _ = window.emit("labels", spots);
    let _ = crate::hud::show_quiet(&window);
}
