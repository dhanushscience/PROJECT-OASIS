//! Playing a finished WAV recording. Replaces the NAudio playback of `OfflineTtsService.cs`.
//!
//! The sound is played from memory through the system's own player (`PlaySound`), so no audio
//! library is needed and no temporary file has to be kept open while it plays.

use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_MEMORY, SND_NODEFAULT};

/// Plays `wav` (a whole WAV file) and returns when it ends or [`stop`] is called. `false` if
/// Windows could not play it.
#[allow(unsafe_code)]
pub fn play_wav_blocking(wav: &[u8]) -> bool {
    if wav.len() < 44 || &wav[..4] != b"RIFF" {
        return false;
    }
    // SAFETY: without SND_ASYNC the call returns only when the sound is done, so `wav` outlives it.
    unsafe { PlaySoundW(wav.as_ptr().cast(), std::ptr::null_mut(), SND_MEMORY | SND_NODEFAULT) != 0 }
}

/// Cuts off any sound this program is playing.
#[allow(unsafe_code)]
pub fn stop() {
    // SAFETY: a null sound name stops playback.
    unsafe { PlaySoundW(std::ptr::null(), std::ptr::null_mut(), 0) };
}

/// Sets the default speakers' volume straight to `arg`: a level (`70`) or a change (`+10`, `-10`),
/// as a percent. Reads the current level first, so a change starts from where the volume is and
/// never goes to zero on the way. A level above 0 also un-mutes. `false` if there is no output device.
#[allow(unsafe_code)]
pub fn set_volume(arg: &str) -> bool {
    use windows::Win32::Media::Audio::{eConsole, eRender, Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator, MMDeviceEnumerator};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};
    // SAFETY: plain COM calls on this thread; one that is already in another COM mode is fine as it is.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(devices) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else { return false };
        let Ok(speakers) = devices.GetDefaultAudioEndpoint(eRender, eConsole) else { return false };
        let Ok(volume) = speakers.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) else { return false };
        let current = volume.GetMasterVolumeLevelScalar().map_or(0.0, |v| v * 100.0);
        let Some(level) = target_percent(arg, current) else { return false };
        volume.SetMasterVolumeLevelScalar(level / 100.0, std::ptr::null()).is_ok() && (level == 0.0 || volume.SetMute(false, std::ptr::null()).is_ok())
    }
}

/// An app's volume before [`duck_others`] lowered it.
#[derive(Debug, Clone, PartialEq)]
pub struct Ducked {
    id: String,
    before: f32,
    set: f32,
}

/// Runs `f` for every app audio session on the default speakers (the id, the session, its volume).
#[allow(unsafe_code)]
fn each_session(mut f: impl FnMut(&str, &windows::Win32::Media::Audio::IAudioSessionControl2, &windows::Win32::Media::Audio::ISimpleAudioVolume)) {
    use windows::core::Interface;
    use windows::Win32::Media::Audio::{eConsole, eRender, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED};
    // SAFETY: plain COM calls on this thread; the id string is freed once, after it is copied.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(devices) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else { return };
        let Ok(speakers) = devices.GetDefaultAudioEndpoint(eRender, eConsole) else { return };
        let Ok(manager) = speakers.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { return };
        let Ok(list) = manager.GetSessionEnumerator() else { return };
        for i in 0..list.GetCount().unwrap_or(0) {
            let Ok(control) = list.GetSession(i) else { continue };
            let (Ok(control), Ok(volume)) = (control.cast::<IAudioSessionControl2>(), control.cast::<ISimpleAudioVolume>()) else { continue };
            let Ok(id) = control.GetSessionInstanceIdentifier() else { continue };
            let name = id.to_string().unwrap_or_default();
            CoTaskMemFree(Some(id.0.cast()));
            f(&name, &control, &volume);
        }
    }
}

/// Lowers every other app that plays sound now to `factor` (0 to 1) of its own volume, so a
/// person speaking over a video is heard (owner 2026-12-17). Not OASIS's own sounds, not the
/// system sounds, never the speakers' master volume. Returns what it lowered, for [`restore`].
#[allow(unsafe_code)]
pub fn duck_others(factor: f32) -> Vec<Ducked> {
    use windows::Win32::Foundation::S_OK;
    use windows::Win32::Media::Audio::AudioSessionStateActive;
    let mut ducked = Vec::new();
    each_session(|id, control, volume| {
        // SAFETY: COM calls on live interfaces.
        unsafe {
            let ours = control.GetProcessId().is_ok_and(|p| p == std::process::id());
            if ours || control.IsSystemSoundsSession() == S_OK || control.GetState() != Ok(AudioSessionStateActive) {
                return;
            }
            let Ok(before) = volume.GetMasterVolume() else { return };
            let set = before * factor;
            if volume.SetMasterVolume(set, std::ptr::null()).is_ok() {
                ducked.push(Ducked { id: id.to_string(), before, set });
            }
        }
    });
    ducked
}

/// Gives back the volumes [`duck_others`] lowered, except for an app whose volume was changed
/// meanwhile (by the person) or that has closed.
#[allow(unsafe_code)]
pub fn restore(ducked: &[Ducked]) {
    each_session(|id, _, volume| {
        // SAFETY: COM calls on live interfaces.
        unsafe {
            if let Some(d) = ducked.iter().find(|d| d.id == id).filter(|d| volume.GetMasterVolume().is_ok_and(|v| (v - d.set).abs() < 0.02)) {
                let _ = volume.SetMasterVolume(d.before, std::ptr::null());
            }
        }
    });
}

/// The level `arg` asks for, 0 to 100: `70` is 70; `+10` and `-10` change `current` by that much.
fn target_percent(arg: &str, current: f32) -> Option<f32> {
    let digits = arg.strip_prefix(['+', '-']).unwrap_or(arg);
    let n = f32::from(digits.parse::<u8>().ok()?);
    Some(match arg.as_bytes().first()? {
        b'+' => current + n,
        b'-' => current - n,
        _ => n,
    }
    .clamp(0.0, 100.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_is_taken_as_it_is_and_a_change_starts_from_the_current_volume() {
        assert_eq!(target_percent("70", 20.0), Some(70.0));
        assert_eq!(target_percent("+10", 20.0), Some(30.0));
        assert_eq!(target_percent("-30", 20.0), Some(0.0));
        assert_eq!(target_percent("+90", 50.0), Some(100.0));
        assert_eq!(target_percent("abc", 0.0), None);
    }

    #[test]
    fn something_that_is_not_a_wav_is_refused_without_calling_windows() {
        assert!(!play_wav_blocking(b"nope"));
        assert!(!play_wav_blocking(&[0u8; 100]));
    }
}
