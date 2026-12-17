//! Run the Silero VAD over WAV files and print the speech spans and the cost per 512-sample window:
//! `cargo run -p oasis-voice --example vad_check --release -- <dll-folder> <silero_vad.onnx> <wav>...`

use std::path::Path;

use oasis_voice::{vad::WINDOW, Vad};

#[path = "common/wav.rs"]
mod wav;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [dlls, model, wavs @ ..] = args.as_slice() else { return Err("usage: vad_check <dll-folder> <model> <wav>...".into()) };
    let mut vad = Vad::load(Path::new(dlls), Path::new(model)).ok_or("the VAD could not be loaded")?;
    for path in wavs {
        let clip = wav::read_wav(Path::new(path))?;
        vad.reset();
        let (mut spans, mut start, mut windows) = (Vec::new(), None::<usize>, 0u32);
        let began = std::time::Instant::now();
        // Fed in 100 ms ticks like the app does.
        for (i, tick) in clip.samples.chunks(1600).enumerate() {
            windows += (tick.len() / WINDOW) as u32;
            let now = vad.feed(tick);
            let at = i * 1600;
            match (now, start) {
                (true, None) => start = Some(at),
                (false, Some(s)) => {
                    spans.push((s, at));
                    start = None;
                }
                _ => {}
            }
        }
        if let Some(s) = start {
            spans.push((s, clip.samples.len()));
        }
        let ms = began.elapsed().as_secs_f64() * 1000.0;
        let secs: Vec<String> = spans.iter().map(|(a, b)| format!("{:.1}-{:.1}", *a as f32 / 16000.0, *b as f32 / 16000.0)).collect();
        println!("{path}: {:.1}s, speech [{}], {:.3} ms per window", clip.samples.len() as f32 / 16000.0, secs.join(" "), ms / f64::from(windows.max(1)));
    }
    Ok(())
}
