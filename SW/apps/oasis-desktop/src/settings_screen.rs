//! The Settings screen: its fields, changing one, reloading the file, and the browser extension folder.

use super::*;

/// One-click install: put a stable copy of the extension on disk and open the chosen browser on its
/// extensions page. Returns the folder, which the page copies for "Load unpacked" (browsers do not
/// allow a silent install of an unpacked extension).
#[tauri::command]
pub fn install_extension(slot: State<'_, EngineSlot>, browser: String) -> Result<String, String> {
    use oasis_platform::extension_install::{bundled_source_candidates, ensure_published};
    // The extension is a Chromium one: Firefox is not offered.
    let scheme = match browser.as_str() {
        "chrome" => "chrome",
        "msedge" => "edge",
        "brave" => "brave",
        "opera" => "opera",
        "vivaldi" => "vivaldi",
        _ => return Err("Pick Chrome, Edge, Brave, Opera or Vivaldi. The extension does not work in Firefox.".to_string()),
    };
    with_engine(&slot, |engine| {
        let exe = std::env::current_exe().unwrap_or_default();
        let cwd = std::env::current_dir().unwrap_or_default();
        let folder = ensure_published(engine.paths(), &bundled_source_candidates(&exe, &cwd))
            .ok_or("The extension files are missing. Reinstall OASIS.")?;
        #[cfg(windows)]
        {
            let program = oasis_platform::windows::actions::browser_executable(&browser).unwrap_or_default();
            oasis_win::shell::open(program, Some(&format!("{scheme}://extensions")))
                .map_err(|code| format!("Windows could not open the browser (code {code})."))?;
        }
        #[cfg(not(windows))]
        let _ = scheme;
        Ok(folder.display().to_string())
    })
}

/// Every simple setting, grouped in sections, with its current value, for the Settings tab.
#[derive(Serialize)]
pub(crate) struct FieldsReply {
    sections: Vec<oasis_settings::fields::SectionView>,
    /// Things worth knowing about the current choices (two roles on one button, …).
    warnings: Vec<String>,
}

/// Listing microphones, speakers and browsers takes a while on Windows, so a save must not redo it:
/// the list is kept, and only the pop-up opening (`max_age` of a few seconds) looks again.
pub(crate) fn field_context(max_age: std::time::Duration) -> oasis_settings::fields::FieldContext {
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;
    static KEPT: OnceLock<Mutex<Option<(Instant, oasis_settings::fields::FieldContext)>>> = OnceLock::new();
    let mut kept = KEPT.get_or_init(|| Mutex::new(None)).lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, ctx)) = kept.as_ref() {
        if at.elapsed() <= max_age {
            return ctx.clone();
        }
    }
    let ctx = oasis_settings::fields::FieldContext {
        microphones: oasis_voice::device_names(),
        speakers: oasis_voice::cue::output_names(),
        browsers: installed_browsers(),
    };
    *kept = Some((Instant::now(), ctx.clone()));
    ctx
}

/// A save uses the kept list however old it is.
const KEEP: std::time::Duration = std::time::Duration::MAX;
/// Opening Settings asks three screens for the fields at once: one look serves them all.
const FRESH: std::time::Duration = std::time::Duration::from_secs(3);

#[cfg(windows)]
pub(crate) fn installed_browsers() -> Vec<(String, String)> {
    use oasis_platform::windows::actions::{installed_browsers, BROWSERS};
    installed_browsers()
        .into_iter()
        .filter_map(|name| BROWSERS.iter().find(|(n, _)| *n == name).map(|(n, shown)| (n.to_string(), shown.to_string())))
        .collect()
}

#[cfg(not(windows))]
pub(crate) fn installed_browsers() -> Vec<(String, String)> {
    Vec::new()
}

#[tauri::command]
pub async fn settings_fields(slot: State<'_, EngineSlot>) -> Result<FieldsReply, String> {
    with_engine(&slot, |engine| {
        let settings = engine.settings();
        Ok(FieldsReply {
            sections: oasis_settings::fields::sections(&settings, &field_context(FRESH)),
            warnings: oasis_settings::fields::warnings(&settings),
        })
    })
}

/// Change one simple setting and save. The error text is meant for the person editing.
#[tauri::command]
pub async fn set_setting(
    slot: State<'_, EngineSlot>,
    id: String,
    value: serde_json::Value,
) -> Result<FieldsReply, String> {
    with_engine(&slot, |engine| {
        engine
            .change(|s| oasis_settings::fields::set_field(s, &id, value, &field_context(KEEP)))
            .map_err(|e| e.to_string())?;
        let settings = engine.settings();
        Ok(FieldsReply {
            sections: oasis_settings::fields::sections(&settings, &field_context(KEEP)),
            warnings: oasis_settings::fields::warnings(&settings),
        })
    })
}

/// Put the overlay's colours and sizes back to the defaults.
#[tauri::command]
pub async fn reset_overlay_look_setting(slot: State<'_, EngineSlot>) -> Result<FieldsReply, String> {
    with_engine(&slot, |engine| {
        engine
            .change(|s| {
                oasis_settings::fields::reset_overlay_look(s);
                Ok(())
            })
            .map_err(|e| e.to_string())?;
        let settings = engine.settings();
        Ok(FieldsReply {
            sections: oasis_settings::fields::sections(&settings, &field_context(KEEP)),
            warnings: oasis_settings::fields::warnings(&settings),
        })
    })
}

/// Read `profiles.json` again (after the C# app changed it, say).
#[tauri::command]
pub fn reload_settings(slot: State<'_, EngineSlot>) -> Result<(), String> {
    with_engine(&slot, |engine| engine.reload_settings())
}
