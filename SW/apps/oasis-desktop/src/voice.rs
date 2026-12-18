//! Voice: the kept dictations (Insights), the Groq key, and the HUD's "save this word?" answer.

use super::*;

/// The HUD's answer to a word fixed by hand: save it to the dictionary, or not.
#[tauri::command]
pub fn learn_answer(
    app: AppHandle,
    slot: State<'_, EngineSlot>,
    save: bool,
    words: Vec<(String, String)>,
) -> Result<(), String> {
    hud::end_learn(&app);
    if !save {
        return Ok(());
    }
    with_engine(&slot, |engine| {
        engine
            .change(|s| {
                words.iter().try_for_each(|(heard, written)| {
                    oasis_settings::fields::add_glossary_word(s, heard, written)
                })
            })
            .map_err(|e| e.to_string())
    })
}

/// Look for newly plugged-in microphones every 2 s (one scan costs ~12 ms of CPU: 2.5 % of a core at 500 ms) and offer each one (HUD and pad buttons).
/// shortcut: polling, not Windows device notifications; swap if a scan ever shows up in the CPU use.
pub fn watch_microphones(app: &AppHandle) {
    let app = app.clone();
    let _ = std::thread::Builder::new().name("oasis-mic-watch".into()).spawn(move || {
        let mut seen = oasis_voice::device_names();
        loop {
            std::thread::sleep(std::time::Duration::from_millis(2000));
            let now = oasis_voice::device_names();
            if let Some(engine) = app.state::<EngineSlot>().handle.lock().ok().as_ref().and_then(|h| h.as_ref()) {
                let saved = oasis_settings::voice::VoiceSettings::from(&engine.settings()).microphone.to_lowercase();
                // a mic the user already chose coming back needs no question
                if let Some(name) = now.iter().find(|n| !seen.contains(n) && (saved.is_empty() || !n.to_lowercase().starts_with(&saved))) {
                    engine.offer_microphone(name);
                }
            }
            seen = now;
        }
    });
}

/// The kept dictations, newest first, for the Insights screen.
#[tauri::command]
pub fn history_list(slot: State<'_, EngineSlot>) -> Result<Vec<oasis_engine::history::Entry>, String> {
    with_engine(&slot, |engine| Ok(oasis_engine::history::list(&engine.paths().dictation_history_folder())))
}

/// One kept recording as base64 WAV, for the page to play.
#[tauri::command]
pub fn history_audio(slot: State<'_, EngineSlot>, id: String) -> Result<String, String> {
    use base64::Engine as _;
    with_engine(&slot, |engine| {
        let wav = oasis_engine::history::audio(&engine.paths().dictation_history_folder(), &id)?;
        Ok(base64::engine::general_purpose::STANDARD.encode(wav))
    })
}

/// Forget one kept dictation (recording and text).
#[tauri::command]
pub fn history_delete(slot: State<'_, EngineSlot>, id: String) -> Result<(), String> {
    with_engine(&slot, |engine| oasis_engine::history::delete(&engine.paths().dictation_history_folder(), &id))
}

/// Forget every kept dictation (recordings and texts).
#[tauri::command]
pub fn history_delete_all(slot: State<'_, EngineSlot>) -> Result<(), String> {
    with_engine(&slot, |engine| oasis_engine::history::delete_all(&engine.paths().dictation_history_folder()))
}

/// The lifetime numbers (words and fixes per day); they outlive the deleted dictations.
#[tauri::command]
pub fn history_stats(slot: State<'_, EngineSlot>) -> Result<oasis_engine::history::Stats, String> {
    with_engine(&slot, |engine| Ok(oasis_engine::history::stats(&engine.paths().dictation_history_folder())))
}

/// What the kept dictations take on disk.
#[tauri::command]
pub fn history_usage(slot: State<'_, EngineSlot>) -> Result<oasis_engine::history::Usage, String> {
    with_engine(&slot, |engine| Ok(oasis_engine::history::usage(&engine.paths().dictation_history_folder())))
}

/// Free space: forget the dictations of a range of days (`dry_run` only counts). Returns (dictations, bytes).
#[tauri::command]
pub fn history_clear_range(slot: State<'_, EngineSlot>, from: Option<String>, to: Option<String>, audio_only: bool, dry_run: bool) -> Result<(usize, u64), String> {
    with_engine(&slot, |engine| oasis_engine::history::clear_range(&engine.paths().dictation_history_folder(), from.as_deref(), to.as_deref(), audio_only, dry_run))
}

/// Show the folder of kept dictations, to share it or clear it out.
#[tauri::command]
pub fn open_history_folder(slot: State<'_, EngineSlot>) -> Result<(), String> {
    with_engine(&slot, |engine| {
        let folder = engine.paths().dictation_history_folder();
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        #[cfg(windows)]
        {
            oasis_win::shell::open(&folder.to_string_lossy(), None)
                .map_err(|code| format!("Windows could not open the folder (code {code})."))
        }
        #[cfg(not(windows))]
        {
            Err(format!("The history is in {}", folder.display()))
        }
    })
}

// ---- "What OASIS learned" (Insights): what the router learned, and the optional anonymous examples

#[tauri::command]
pub fn learned_list(slot: State<'_, EngineSlot>) -> Result<Vec<oasis_engine::LearnedEntry>, String> {
    with_engine(&slot, |engine| Ok(engine.learned_entries()))
}

#[tauri::command]
pub fn learned_forget(slot: State<'_, EngineSlot>, pattern: String, context: String) -> Result<bool, String> {
    with_engine(&slot, |engine| Ok(engine.forget_learned(&pattern, &context)))
}

#[tauri::command]
pub fn learned_reset(slot: State<'_, EngineSlot>) -> Result<(), String> {
    with_engine(&slot, |engine| {
        engine.reset_learned();
        Ok(())
    })
}

#[tauri::command]
pub fn share_examples_get(slot: State<'_, EngineSlot>) -> Result<bool, String> {
    with_engine(&slot, |engine| Ok(oasis_settings::voice_commands::share_examples(&engine.settings())))
}

#[tauri::command]
pub fn share_examples_set(slot: State<'_, EngineSlot>, on: bool) -> Result<(), String> {
    with_engine(&slot, |engine| {
        engine.change(|s| { s.set_share_examples(on); Ok(()) }).map_err(|e| e.to_string())
    })
}

// ---- Smart typing (Insights): the switch and the apps typed into directly

#[tauri::command]
pub fn smart_typing_get(slot: State<'_, EngineSlot>) -> Result<bool, String> {
    with_engine(&slot, |engine| Ok(oasis_settings::voice_commands::smart_typing(&engine.settings())))
}

#[tauri::command]
pub fn smart_typing_set(slot: State<'_, EngineSlot>, on: bool) -> Result<(), String> {
    with_engine(&slot, |engine| {
        engine.change(|s| { s.set_smart_typing(on); Ok(()) }).map_err(|e| e.to_string())
    })
}

#[tauri::command]
pub fn smart_typing_list(slot: State<'_, EngineSlot>) -> Result<Vec<(String, u32)>, String> {
    with_engine(&slot, |engine| Ok(engine.typed_directly()))
}

/// One program, or all of them when `app` is missing.
#[tauri::command]
pub fn smart_typing_forget(slot: State<'_, EngineSlot>, app: Option<String>) -> Result<(), String> {
    with_engine(&slot, |engine| engine.forget_typing(app.as_deref()).map_err(|e| e.to_string()))
}

#[tauri::command]
pub fn examples_count(slot: State<'_, EngineSlot>) -> Result<usize, String> {
    with_engine(&slot, |engine| Ok(engine.examples_count()))
}

/// Write the examples to one file in Documents and show that folder. Returns the file's path.
#[tauri::command]
pub fn examples_export(slot: State<'_, EngineSlot>) -> Result<String, String> {
    with_engine(&slot, |engine| {
        let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).ok_or("No Documents folder was found.")?;
        let folder = std::path::Path::new(&home).join("Documents");
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let file = folder.join("OASIS-command-examples.json");
        engine.export_examples(&file)?;
        #[cfg(windows)]
        let _ = oasis_win::shell::open(&folder.to_string_lossy(), None);
        Ok(file.display().to_string())
    })
}

#[tauri::command]
pub fn examples_clear(slot: State<'_, EngineSlot>) -> Result<(), String> {
    with_engine(&slot, |engine| engine.clear_examples())
}

/// The Groq API key lives in the Windows-protected secret store, never in `profiles.json`.
#[cfg(windows)]
pub(crate) fn groq_store() -> Result<oasis_platform::windows::dpapi::DpapiSecretStore, String> {
    let paths = oasis_engine::defaults::detect_paths().ok_or("No data folder was found.")?;
    Ok(oasis_platform::windows::dpapi::DpapiSecretStore::new(
        paths.secrets_folder(),
    ))
}

/// Whether a Groq key is stored. The key itself is never sent to the window.
#[tauri::command]
pub fn groq_key_status() -> bool {
    #[cfg(windows)]
    {
        groq_store()
            .ok()
            .is_some_and(|s| oasis_engine::defaults::windows::groq_key(&s).is_some())
    }
    #[cfg(not(windows))]
    false
}

/// Store the key (a blank one removes it). The window asks the engine to reload speech afterwards.
#[tauri::command]
pub fn set_groq_key(slot: State<'_, EngineSlot>, key: String) -> Result<(), String> {
    #[cfg(windows)]
    {
        use oasis_platform::ports::SecretStore;
        let store = groq_store()?;
        let key = key.trim();
        if key.is_empty() {
            store
                .clear(oasis_platform::secrets::GROQ_API_KEY)
                .map_err(|e| e.to_string())?;
        } else {
            store
                .set(oasis_platform::secrets::GROQ_API_KEY, key)
                .map_err(|e| e.to_string())?;
        }
        // The speech engine may have been waiting for a key: let it look again.
        with_engine(&slot, |engine| engine.reload_settings())
    }
    #[cfg(not(windows))]
    {
        let _ = (slot, key);
        Err("Groq is only wired up on Windows.".into())
    }
}

/// Try the stored key with a quarter second of silence. Returns what to tell the user.
#[tauri::command]
pub async fn test_groq_key(slot: State<'_, EngineSlot>) -> Result<String, String> {
    #[cfg(windows)]
    {
        let model = with_engine(&slot, |engine| {
            Ok(oasis_settings::voice::VoiceSettings::from(&engine.settings()).groq_model)
        })?;
        let key = oasis_engine::defaults::windows::groq_key(&groq_store()?)
            .ok_or("No Groq key is stored yet.")?;
        Ok(match oasis_engine::groq::test_key(&key, &model) {
            None => "The key works.".to_string(),
            Some(reason) => reason,
        })
    }
    #[cfg(not(windows))]
    {
        let _ = slot;
        Err("Groq is only wired up on Windows.".into())
    }
}

/// Screen control (test): the newest log lines, newest first.
#[tauri::command]
pub fn screen_control_recent(slot: State<'_, EngineSlot>) -> Result<Vec<serde_json::Value>, String> {
    with_engine(&slot, |engine| Ok(oasis_engine::screen_control::recent(&engine.paths().screen_control_log(), 10)))
}

/// Screen control (test): the owner marks a logged phrase right or wrong.
#[tauri::command]
pub fn screen_control_verdict(slot: State<'_, EngineSlot>, id: String, ok: bool) -> Result<(), String> {
    with_engine(&slot, |engine| oasis_engine::screen_control::set_verdict(&engine.paths().screen_control_log(), &id, ok))
}

/// Screen control (test): "off", "missing", "loading" or "ready".
#[tauri::command]
pub fn screen_control_status() -> &'static str {
    oasis_engine::screen_control::status()
}

/// How far the screen-control model download is, for its screen (`screen_model_status`).
#[derive(Clone, Default, serde::Serialize)]
pub struct ScreenModel {
    /// "idle", "downloading" or "failed".
    state: &'static str,
    percent: u8,
    done_mb: u64,
    total_mb: u64,
    error: Option<String>,
    /// The model file is on this computer (so "Delete model" has something to delete).
    on_disk: bool,
}

static SCREEN_DOWNLOAD: std::sync::Mutex<ScreenModel> = std::sync::Mutex::new(ScreenModel { state: "idle", percent: 0, done_mb: 0, total_mb: 0, error: None, on_disk: false });

fn screen_download() -> std::sync::MutexGuard<'static, ScreenModel> {
    SCREEN_DOWNLOAD.lock().unwrap_or_else(|e| e.into_inner())
}

#[tauri::command]
pub fn screen_model_status(slot: State<'_, EngineSlot>) -> ScreenModel {
    let mut now = screen_download().clone();
    now.on_disk = with_engine(&slot, |engine| Ok(engine.paths().models_folder().join("llm").join("d1-omni").join("d1-omni-600M-Q8_0.gguf").is_file())).unwrap_or(false);
    now
}

/// Delete the screen-control model (to download it again). Not while it downloads. The engine stops
/// the server first, then looks again, so a switched-on screen control shows "missing".
#[tauri::command]
pub fn screen_model_remove(slot: State<'_, EngineSlot>) -> Result<(), String> {
    let dir = with_engine(&slot, |engine| Ok(engine.paths().models_folder()))?;
    if screen_download().state == "downloading" {
        return Err("The model is downloading. Wait until it is done.".into());
    }
    oasis_engine::screen_control::remove_model(&dir)?;
    *screen_download() = ScreenModel { state: "idle", ..Default::default() };
    // A setting changes, so the engine looks again (a stamp, as at the end of the download).
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    with_engine(&slot, |engine| {
        engine
            .change(|s| {
                if let Some(map) = s.extra.entry("Voice").or_insert_with(|| serde_json::json!({})).as_object_mut() {
                    map.insert("ScreenModelInstalledAt".into(), serde_json::json!(stamp));
                }
                Ok(())
            })
            .map_err(|e| e.to_string())
    })
}

/// Download D1-Omni and the llama.cpp runtime (screen control's files) in the background, the way the
/// voice models are: one file at a time, resumed after a break, each checked against the built-in
/// SHA-256. Then the engine is told, so it starts the model without a restart.
#[tauri::command]
pub fn screen_model_download(app: AppHandle, slot: State<'_, EngineSlot>) -> Result<(), String> {
    let dir = with_engine(&slot, |engine| Ok(engine.paths().models_folder()))?;
    {
        let mut now = screen_download();
        if now.state == "downloading" {
            return Ok(());
        }
        *now = ScreenModel { state: "downloading", total_mb: oasis_engine::model_download::screen_bytes_missing(&dir) >> 20, ..Default::default() };
    }
    std::thread::Builder::new()
        .name("oasis-screen-model".into())
        .spawn(move || {
            let pause = std::sync::atomic::AtomicBool::new(false);
            let result = oasis_engine::model_download::download_screen(&dir, None, &pause, &mut |p| {
                let mut now = screen_download();
                now.done_mb = p.done_bytes >> 20;
                now.total_mb = p.total_bytes >> 20;
                now.percent = (p.done_bytes.saturating_mul(100) / p.total_bytes.max(1)).min(100) as u8;
            });
            match result {
                Ok(()) => {
                    // A setting changes, so the engine looks again and starts the model (a stamp, nothing else).
                    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                    let _ = with_engine(&app.state::<EngineSlot>(), |engine| {
                        engine
                            .change(|s| {
                                if let Some(map) = s.extra.entry("Voice").or_insert_with(|| serde_json::json!({})).as_object_mut() {
                                    map.insert("ScreenModelInstalledAt".into(), serde_json::json!(stamp));
                                }
                                Ok(())
                            })
                            .map_err(|e| e.to_string())
                    });
                    *screen_download() = ScreenModel { state: "idle", ..Default::default() };
                }
                Err(e) => *screen_download() = ScreenModel { state: "failed", error: Some(e.to_string()), ..Default::default() },
            }
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Whether a key for the goal provider `provider` is stored. The key itself never reaches the window.
#[tauri::command]
pub fn planner_key_status(provider: String) -> bool {
    #[cfg(windows)]
    {
        use oasis_platform::ports::SecretStore;
        groq_store().ok().and_then(|s| s.get(&oasis_core::voice::planner::key_name(&provider)).ok().flatten()).is_some_and(|k| !k.trim().is_empty())
    }
    #[cfg(not(windows))]
    {
        let _ = provider;
        false
    }
}

/// Store the goal provider's key in the protected store (a blank one removes it).
#[tauri::command]
pub fn set_planner_key(provider: String, key: String) -> Result<(), String> {
    #[cfg(windows)]
    {
        use oasis_platform::ports::SecretStore;
        let store = groq_store()?;
        let name = oasis_core::voice::planner::key_name(&provider);
        let key = key.trim();
        if key.is_empty() { store.clear(&name) } else { store.set(&name, key) }.map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = (provider, key);
        Err("Only available on Windows.".into())
    }
}

/// The models the chosen goal provider offers this key: also the test that the key and address work.
#[tauri::command]
pub async fn planner_models(slot: State<'_, EngineSlot>) -> Result<Vec<String>, String> {
    #[cfg(windows)]
    {
        use oasis_platform::ports::SecretStore;
        let settings = with_engine(&slot, |engine| Ok(engine.settings()))?;
        let voice = settings.extra.get("Voice").cloned().unwrap_or_default();
        let text = |k: &str| voice.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let provider = Some(text("ScreenProvider")).filter(|p| !p.is_empty()).unwrap_or_else(|| "openai".into());
        let (base, _) = oasis_core::voice::planner::endpoint(&provider, &text("ScreenProviderUrl"), "x").ok_or("Set the address first.")?;
        let key = groq_store()?.get(&oasis_core::voice::planner::key_name(&provider)).ok().flatten().filter(|k| !k.trim().is_empty());
        if oasis_core::voice::planner::needs_key(&provider) && key.is_none() {
            return Err("Save a key for this provider first.".into());
        }
        tauri::async_runtime::spawn_blocking(move || oasis_engine::screen_control::planner::list_models(&base, key.as_deref())).await.map_err(|e| e.to_string())?
    }
    #[cfg(not(windows))]
    {
        let _ = slot;
        Err("Only available on Windows.".into())
    }
}
