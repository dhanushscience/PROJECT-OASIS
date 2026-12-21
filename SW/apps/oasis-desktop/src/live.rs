//! Live mode's character (owner 2026-12-16): a small OASIS face at the top middle of the screen the
//! pointer is on, shown while live mode is on or a goal runs, with an animation for each phase
//! (listening, hearing, thinking, working, asking). The page is `ui/live.html`; it draws itself from
//! the `engine-event` broadcast. It never takes focus. At the top, so it never covers the questions
//! and notes at the bottom middle. Owner 2026-12-18: it can be dragged anywhere (a double-click puts
//! it back in the middle), and while a goal runs it has Pause / Continue and Stop.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, Runtime, WebviewUrl, WebviewWindowBuilder};

pub const LABEL: &str = "live";
/// The window's first size in logical units; the page then fits it to the pill (`live_fit`), so the
/// clear area around the pill covers as little of the screen as can be.
const SIZE: (f64, f64) = (240.0, 72.0);
/// Gap between the top of the work area and the window.
const TOP: f64 = 6.0;

static LIVE: AtomicBool = AtomicBool::new(false);
static GOAL: AtomicBool = AtomicBool::new(false);
/// The window's size now, logical.
static FIT: Mutex<(f64, f64)> = Mutex::new(SIZE);
/// Where OASIS last put it, and where the user dragged it (kept until a double-click).
static PLACED: Mutex<Option<(i32, i32)>> = Mutex::new(None);
static DRAGGED: Mutex<Option<(i32, i32)>> = Mutex::new(None);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Create the window, hidden.
pub fn create<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("live.html".into()))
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
    Ok(())
}

/// Show it while live mode is on or a goal runs, hide it otherwise.
pub fn on_engine_event<R: Runtime>(app: &AppHandle<R>, event: &oasis_engine::EngineEvent) {
    match event {
        oasis_engine::EngineEvent::Live { phase, .. } => LIVE.store(phase != "off", Ordering::Relaxed),
        oasis_engine::EngineEvent::GoalStep { text, .. } => GOAL.store(!text.is_empty(), Ordering::Relaxed),
        _ => return,
    }
    let Some(window) = app.get_webview_window(LABEL) else { return };
    // Its changing words must not count as a screen change, nor be in the pictures a goal sends.
    let _ = window.set_content_protected(GOAL.load(Ordering::Relaxed));
    if !LIVE.load(Ordering::Relaxed) && !GOAL.load(Ordering::Relaxed) {
        let _ = crate::hide_window(&window);
        return;
    }
    if !window.is_visible().unwrap_or(false) {
        let _ = place(app, &window);
    }
    let _ = crate::hud::show_quiet(&window);
}

/// The window moved: by OASIS, or dragged by the user (then it stays there).
pub fn on_moved(at: PhysicalPosition<i32>) {
    if *lock(&PLACED) != Some((at.x, at.y)) {
        *lock(&DRAGGED) = Some((at.x, at.y));
    }
}

/// The page's pill changed size: fit the window to it (logical units). Small enough for the thin bar
/// shown while live mode waits for media.
#[tauri::command]
pub fn live_fit(app: AppHandle, width: f64, height: f64) {
    *lock(&FIT) = (width.clamp(40.0, 900.0), height.clamp(16.0, 200.0));
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = place(&app, &window);
    }
}

/// Double-click: back to the top middle.
#[tauri::command]
pub fn live_center(app: AppHandle) {
    *lock(&DRAGGED) = None;
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = place(&app, &window);
    }
}

/// The pill's buttons: `stop`, `pause` or `continue` the running goal.
#[tauri::command]
pub fn goal_control(app: AppHandle, what: String) {
    #[cfg(windows)]
    {
        use oasis_engine::screen_control::planner;
        match what.as_str() {
            "stop" => {
                planner::stop();
                let done = oasis_engine::EngineEvent::GoalStep { text: String::new(), state: "done".into() };
                on_engine_event(&app, &done);
                let _ = app.emit("engine-event", &done);
            }
            "pause" => planner::pause(),
            _ => planner::resume(),
        }
    }
    #[cfg(not(windows))]
    let _ = (app, what);
}

/// The pill's buttons while live mode waits for media (L7): `resume` listens with the media on,
/// `stop` turns live mode off (Settings › Screen control › Live mode).
#[tauri::command]
pub async fn live_control(app: AppHandle, slot: tauri::State<'_, crate::EngineSlot>, what: String) -> Result<(), String> {
    match what.as_str() {
        "resume" => {
            oasis_engine::screen_control::resume_live();
            Ok(())
        }
        "pause" => {
            oasis_engine::screen_control::hold_live(true);
            Ok(())
        }
        // Settings › Screen control, in the main window.
        "settings" => {
            crate::show_main(&app);
            app.emit_to("main", "open-settings", "screen").map_err(|e| e.to_string())
        }
        "stop" => crate::with_engine(&slot, |engine| {
            oasis_engine::screen_control::hold_live(false);
            engine
                .change(|s| oasis_settings::fields::set_field(s, "screen.live", serde_json::json!(false), &Default::default()))
                .map_err(|e| e.to_string())
        }),
        _ => Err(format!("Live mode has no \"{what}\" button.")),
    }
}

fn place<R: Runtime>(app: &AppHandle<R>, window: &tauri::WebviewWindow<R>) -> tauri::Result<()> {
    #[cfg(windows)]
    {
        let (w, h) = *lock(&FIT);
        let monitors = oasis_win::desktop::monitors();
        let dragged = *lock(&DRAGGED);
        // A dragged pill stays on its screen; otherwise the screen the pointer is on.
        let at = match dragged {
            Some((x, y)) => monitors.iter().find(|m| x >= m.bounds.left && x < m.bounds.right && y >= m.bounds.top && y < m.bounds.bottom).map(|m| m.handle),
            None => oasis_win::desktop::cursor_monitor(),
        };
        let Some(screen) = monitors.iter().find(|m| Some(m.handle) == at).or_else(|| monitors.iter().find(|m| m.primary)) else { return Ok(()) };
        let scale = app
            .available_monitors()?
            .iter()
            .find(|m| (m.position().x, m.position().y) == (screen.bounds.left, screen.bounds.top))
            .map_or(1.0, |m| m.scale_factor());
        let (pw, ph) = ((w * scale).round() as i32, (h * scale).round() as i32);
        let work = screen.work;
        let (x, y) = match dragged {
            // Kept centred on where it was dragged, as its width changes.
            Some((x, y)) => {
                let old = window.outer_size().map_or(pw, |s| s.width as i32);
                (x + (old - pw) / 2, y)
            }
            None => (work.left + (work.right - work.left - pw) / 2, work.top + (TOP * scale).round() as i32),
        };
        *lock(&PLACED) = Some((x, y));
        if dragged.is_some() {
            *lock(&DRAGGED) = Some((x, y));
        }
        // Position, size, position: a window that crosses to a screen with another scale is resized by Windows.
        window.set_position(PhysicalPosition::new(x, y))?;
        window.set_size(PhysicalSize::new(pw as u32, ph as u32))?;
        window.set_position(PhysicalPosition::new(x, y))?;
    }
    #[cfg(not(windows))]
    let _ = (app, window);
    Ok(())
}
