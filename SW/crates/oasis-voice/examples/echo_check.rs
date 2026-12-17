//! Measure the PC-sound gate on this PC: play a WAV on the speakers while the microphone and the
//! loopback are read like live mode reads them, and print the verdict per 100 ms tick.
//! `cargo run -p oasis-voice --example echo_check --release -- <secs> <play.wav|-> [<user.wav> <user_dBFS>]`
//! `<user.wav>` is added to the microphone in software from second 1.0 at that RMS (dBFS of its speech).

use std::path::Path;
use std::time::{Duration, Instant};

use oasis_core::speech::echo::{envelope_db, EchoGate, MAX_LAG_BINS, WINDOW_BINS};
use oasis_voice::{Loopback, Microphone};

#[path = "common/wav.rs"]
mod wav;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let secs: f32 = args.first().and_then(|s| s.parse().ok()).ok_or("usage: echo_check <secs> <play.wav|-> [<user.wav> <dBFS>]")?;
    let play = args.get(1).filter(|p| p.as_str() != "-");
    let user = match (args.get(2), args.get(3)) {
        (Some(path), Some(db)) => {
            let mut s = wav::read_wav(Path::new(path))?.samples;
            let loud: Vec<f32> = s.iter().copied().filter(|v| v.abs() > 0.01).collect();
            let rms = (loud.iter().map(|v| v * v).sum::<f32>() / loud.len().max(1) as f32).sqrt();
            let gain = 10f32.powf(db.parse::<f32>().map_err(|e| e.to_string())? / 20.0) / rms.max(1e-6);
            s.iter_mut().for_each(|v| *v *= gain);
            s
        }
        _ => Vec::new(),
    };
    let loopback = Loopback::start()?;
    let mic = Microphone::new("");
    mic.start()?;
    let (mut gate, mut tail, mut fed) = (EchoGate::default(), Vec::<f32>::new(), 0usize);
    let (began, mut child) = (Instant::now(), None);
    let (mut playing_ticks, mut pc_ticks) = (0, 0);
    while began.elapsed().as_secs_f32() < secs {
        std::thread::sleep(Duration::from_millis(100));
        if child.is_none() && began.elapsed() > Duration::from_millis(500) {
            child = play.map(|p| std::process::Command::new("powershell").args(["-NoProfile", "-Command", &format!("(New-Object System.Media.SoundPlayer '{p}').PlaySync()")]).spawn().expect("powershell"));
        }
        let mut taken = mic.take().samples;
        if began.elapsed().as_secs_f32() > 1.0 {
            for v in taken.iter_mut() {
                *v += user.get(fed).copied().unwrap_or(0.0);
                fed += 1;
            }
        }
        tail.extend_from_slice(&taken);
        let keep = tail.len().saturating_sub(WINDOW_BINS * 160);
        tail.drain(..keep);
        let (mic_env, pc_env) = (envelope_db(&tail, 16_000), loopback.envelope(WINDOW_BINS + MAX_LAG_BINS));
        let v = gate.judge(&mic_env, &pc_env);
        let mean = |e: &[f32]| e.iter().sum::<f32>() / e.len().max(1) as f32;
        let user_now = fed > 0 && user.get(fed.saturating_sub(taken.len())).is_some_and(|_| user[fed.saturating_sub(taken.len())..fed.min(user.len())].iter().any(|s| s.abs() > 0.02));
        println!("{:5.1}s mic {:6.1} pc_max {:6.1} corr {:5.2} lag {:2} playing {} {} user_in={}", began.elapsed().as_secs_f32(), mean(&mic_env), pc_env.iter().copied().fold(-99.0, f32::max), v.corr, v.lag, v.playing as u8, if v.pc_sound { "PcSound" } else { "User" }, user_now as u8);
        playing_ticks += v.playing as u32;
        pc_ticks += (v.playing && v.pc_sound) as u32;
    }
    println!("SUMMARY ticks playing={playing_ticks} PcSound={pc_ticks}");
    if let Some(mut c) = child {
        let _ = c.kill();
    }
    Ok(())
}
