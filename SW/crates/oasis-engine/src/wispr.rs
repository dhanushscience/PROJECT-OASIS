//! Wispr Flow as the speech source (`Voice.SttProvider` 3). The text side is `oasis_win::wispr`; here,
//! which key starts Wispr Flow, so the talk button can hold it (owner 2026-12-17: on a hold or the
//! double-click lock only, never on a click).

/// Caps Lock, Wispr Flow's talk key unless the user changed it.
const CAPS_LOCK: u16 = 0x14;

/// Wispr Flow is the chosen speech source, voice is on, and the app is installed.
pub fn chosen(settings: &oasis_settings::Settings) -> bool {
    let v = oasis_settings::voice::VoiceSettings::from(settings);
    v.enabled && v.use_wispr && oasis_win::wispr::installed()
}

/// Wispr Flow's talk key, from its own settings: the keys of the shortcut marked `ptt`, in press order.
pub fn talk_keys() -> Vec<u16> {
    let path = std::env::var_os("APPDATA").map(|d| std::path::Path::new(&d).join("Wispr Flow").join("config.json"));
    path.and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| keys_from_config(&s)).unwrap_or_else(|| vec![CAPS_LOCK])
}

/// `prefs.user.shortcuts` maps a key list ("20", or "162+32+91") to what it does; the one that does `ptt`.
fn keys_from_config(json: &str) -> Option<Vec<u16>> {
    let config: serde_json::Value = serde_json::from_str(json).ok()?;
    let shortcuts = config.pointer("/prefs/user/shortcuts")?.as_object()?;
    shortcuts.iter().filter(|(_, what)| what.as_str() == Some("ptt")).find_map(|(keys, _)| parse_keys(keys))
}

fn parse_keys(keys: &str) -> Option<Vec<u16>> {
    // Only keyboard keys (1-254): Wispr Flow also saves mouse buttons as shortcuts ("4099").
    let parsed: Option<Vec<u16>> = keys.split('+').map(|k| k.parse().ok().filter(|vk| (1..=254).contains(vk))).collect();
    parsed.filter(|k| !k.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_talk_key_is_read_from_the_wispr_flow_settings() {
        let one = r#"{"prefs":{"user":{"shortcuts":{"20":"ptt","27":"dismiss","162+32+91":"popo"}}}}"#;
        assert_eq!(keys_from_config(one), Some(vec![20]));
        let chord = r#"{"prefs":{"user":{"shortcuts":{"162+32":"ptt"}}}}"#;
        assert_eq!(keys_from_config(chord), Some(vec![162, 32]));
        // A mouse button saved as a talk shortcut is skipped; the keyboard one is used.
        let mouse = r#"{"prefs":{"user":{"shortcuts":{"4099":"ptt","20":"ptt"}}}}"#;
        assert_eq!(keys_from_config(mouse), Some(vec![20]));
    }

    #[test]
    fn a_missing_or_odd_shortcut_gives_nothing_so_caps_lock_is_used() {
        assert_eq!(keys_from_config("{}"), None);
        assert_eq!(keys_from_config(r#"{"prefs":{"user":{"shortcuts":{"20":"dismiss"}}}}"#), None);
        assert_eq!(keys_from_config(r#"{"prefs":{"user":{"shortcuts":{"a+b":"ptt"}}}}"#), None);
        assert_eq!(keys_from_config("not json"), None);
    }
}
