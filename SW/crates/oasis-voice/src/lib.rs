//! # oasis-voice
//!
//! The microphone and the on-device speech-to-text engine, behind the traits the engine uses.
//! Native code is loaded at run time, so building needs no native toolchain.
//!
//! | Module | Role | C# origin |
//! |---|---|---|
//! | [`mic`] | Record from a named microphone | `Services/Voice/MicrophoneCapture.cs`, `MicrophoneDevices.cs` |
//! | [`resample`] | Mono 16 kHz audio for the model, a level meter | (inside `MicrophoneCapture.cs`) |
//! | [`loopback`] | What the speakers play, for telling the PC's sound from the user | (new) |
//! | [`vad`] | Silero voice activity detection | (new) |
//! | [`sherpa`] | sherpa-onnx transducer (Parakeet) speech-to-text | `SpeechRecognizer*.cs`, `SttModelCatalog.cs` |

pub mod cue;
pub mod hotwords;
pub mod loopback;
pub mod mic;
pub mod resample;
pub mod sherpa;
pub mod vad;

pub use mic::{device_names, Microphone};
pub use loopback::Loopback;
pub use vad::Vad;
pub use sherpa::{
    detect_model, detect_transducer, dll_search_folders, find_dll_folder, ModelLayout,
    SherpaTransducer, TransducerLayout,
};
