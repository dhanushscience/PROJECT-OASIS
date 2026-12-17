//! Silero voice activity detection through the speech engine's own DLL (owner 2026-12-17): is the
//! microphone hearing a person now? Better than a loudness check against room noise, a fan, or the
//! computer's own sound. Needs `silero_vad.onnx` (629 KB) and the DLL's VAD functions; with either
//! missing [`Vad::load`] returns `None` and the caller keeps its loudness check.

use std::ffi::{c_char, c_void, CString};
use std::path::Path;
use std::ptr;

use libloading::Library;

use crate::sherpa::DLL_NAME;

/// Quiet the detector needs before it calls speech over: it lags the last word by this much.
pub const MIN_SILENCE_MS: usize = 150;

#[repr(C)]
struct SileroConfig {
    model: *const c_char,
    threshold: f32,
    min_silence_duration: f32,
    min_speech_duration: f32,
    window_size: i32,
    max_speech_duration: f32,
}

#[repr(C)]
struct VadConfig {
    silero: SileroConfig,
    sample_rate: i32,
    num_threads: i32,
    provider: *const c_char,
    debug: i32,
    ten_vad: SileroConfig,
}

type Create = unsafe extern "C" fn(*const VadConfig, f32) -> *const c_void;
type Destroy = unsafe extern "C" fn(*const c_void);
type Accept = unsafe extern "C" fn(*const c_void, *const f32, i32);
type Detected = unsafe extern "C" fn(*const c_void) -> i32;
type Reset = unsafe extern "C" fn(*const c_void);

/// The samples per VAD window the model wants (32 ms at 16 kHz).
pub const WINDOW: usize = 512;

pub struct Vad {
    // Keeps the DLL loaded while the pointers below are in use.
    _library: Library,
    handle: *const c_void,
    destroy: Destroy,
    accept: Accept,
    detected: Detected,
    reset: Reset,
}

// SAFETY: the detector is used from one thread at a time (the owner holds it by `&mut`).
#[allow(unsafe_code)]
unsafe impl Send for Vad {}

#[allow(unsafe_code)]
impl Vad {
    /// The detector for 16 kHz audio, or `None` when the model file or the DLL's VAD functions are missing.
    pub fn load(dll_folder: &Path, model: &Path) -> Option<Vad> {
        if !model.is_file() {
            return None;
        }
        // SAFETY: the sherpa-onnx DLL the speech engine loads too; see `SherpaTransducer::load_with`.
        let library: Library = unsafe { libloading::os::windows::Library::load_with_flags(dll_folder.join(DLL_NAME), 0x0000_0008) }.ok()?.into();
        macro_rules! symbol {
            ($name:literal, $ty:ty) => {
                // SAFETY: the name and type are those of sherpa-onnx's c-api.h (v2.0.2).
                *unsafe { library.get::<$ty>(concat!($name, "\0").as_bytes()) }.ok()?
            };
        }
        let create: Create = symbol!("SherpaOnnxCreateVoiceActivityDetector", Create);
        let destroy: Destroy = symbol!("SherpaOnnxDestroyVoiceActivityDetector", Destroy);
        let accept: Accept = symbol!("SherpaOnnxVoiceActivityDetectorAcceptWaveform", Accept);
        let detected: Detected = symbol!("SherpaOnnxVoiceActivityDetectorDetected", Detected);
        let reset: Reset = symbol!("SherpaOnnxVoiceActivityDetectorReset", Reset);
        let model = CString::new(model.to_string_lossy().as_bytes()).ok()?;
        let provider = CString::new("cpu").ok()?;
        // The silence that closes a segment is also how long "speech now" lingers after the last
        // word, so it is short: the live pause is counted from the last speech heard.
        let silero = SileroConfig { model: model.as_ptr(), threshold: 0.5, min_silence_duration: MIN_SILENCE_MS as f32 / 1000.0, min_speech_duration: 0.1, window_size: WINDOW as i32, max_speech_duration: 30.0 };
        let off = SileroConfig { model: ptr::null(), threshold: 0.0, min_silence_duration: 0.0, min_speech_duration: 0.0, window_size: 0, max_speech_duration: 0.0 };
        let config = VadConfig { silero, sample_rate: 16_000, num_threads: 1, provider: provider.as_ptr(), debug: 0, ten_vad: off };
        // SAFETY: the config and the strings it points to outlive the call.
        let handle = unsafe { create(&config, 30.0) };
        (!handle.is_null()).then_some(Vad { _library: library, handle, destroy, accept, detected, reset })
    }

    /// Hear these 16 kHz samples; true when a person is speaking at their end. Any length works
    /// (the detector keeps the part window it cannot use yet).
    pub fn feed(&mut self, samples: &[f32]) -> bool {
        if !samples.is_empty() {
            // SAFETY: the handle is live until drop; the slice is valid for its length.
            unsafe { (self.accept)(self.handle, samples.as_ptr(), samples.len() as i32) };
        }
        // SAFETY: as above.
        unsafe { (self.detected)(self.handle) != 0 }
    }

    /// Forget what was heard (a new recording or phrase).
    pub fn reset(&mut self) {
        // SAFETY: the handle is live until drop.
        unsafe { (self.reset)(self.handle) };
    }
}

#[allow(unsafe_code)]
impl Drop for Vad {
    fn drop(&mut self) {
        // SAFETY: the handle came from create and is freed once.
        unsafe { (self.destroy)(self.handle) };
    }
}
