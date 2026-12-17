//! What the PC plays on its speakers (WASAPI loopback of the default output device), kept for the
//! last ~3 s so live mode can tell the PC's own sound from the user (owner 2026-12-17,
//! [`oasis_core::speech::echo`]). cpal opens an output device as an input stream for this.
//!
//! Windows sends no packets while nothing plays, so the ring is filled with silence for the gap.
//! The stream lives on its own thread, like the microphone's.

use std::collections::VecDeque;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use oasis_core::speech::echo::{envelope_db, FLOOR_DB};

use crate::resample::to_mono;

/// How much sound is kept.
const KEEP_SECS: usize = 3;

struct Ring {
    samples: VecDeque<f32>,
    /// Where the last sample ended in time.
    end: Instant,
    rate: u32,
}

pub struct Loopback {
    ring: Arc<Mutex<Ring>>,
    stop: Sender<()>,
    thread: Option<JoinHandle<()>>,
}

impl Loopback {
    /// Start listening to the default speakers. The error is a sentence for the log.
    pub fn start() -> Result<Loopback, String> {
        let ring = Arc::new(Mutex::new(Ring { samples: VecDeque::new(), end: Instant::now(), rate: 48_000 }));
        let (stop, stopped) = mpsc::channel::<()>();
        let (ready, answer) = mpsc::channel();
        let shared = Arc::clone(&ring);
        let thread = thread::Builder::new()
            .name("oasis-loopback".into())
            .spawn(move || match open(&shared) {
                Ok(stream) => {
                    let _ = ready.send(Ok(()));
                    let _ = stopped.recv(); // the stream plays until this handle is dropped
                    drop(stream);
                }
                Err(why) => {
                    let _ = ready.send(Err(why));
                }
            })
            .map_err(|e| e.to_string())?;
        answer.recv_timeout(Duration::from_secs(5)).unwrap_or_else(|_| Err("timed out".into()))?;
        Ok(Loopback { ring, stop, thread: Some(thread) })
    }

    /// The loudness (10 ms bins, dBFS) of the last `bins` bins up to now.
    pub fn envelope(&self, bins: usize) -> Vec<f32> {
        let Ok(ring) = self.ring.lock() else { return Vec::new() };
        let want = ring.rate as usize * bins / 100;
        // Nothing has arrived since `end`: that stretch is silence.
        let silent = ((Instant::now().saturating_duration_since(ring.end).as_secs_f64() * f64::from(ring.rate)) as usize).min(want);
        if silent >= want {
            return vec![FLOOR_DB; bins]; // nothing plays: no copy of 3 s of zeros per tick
        }
        let have = (want - silent).min(ring.samples.len());
        let mut samples = vec![0.0; want - silent - have];
        samples.extend(ring.samples.iter().skip(ring.samples.len() - have));
        samples.resize(want, 0.0);
        envelope_db(&samples, ring.rate)
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn open(ring: &Arc<Mutex<Ring>>) -> Result<cpal::Stream, String> {
    let device = cpal::default_host().default_output_device().ok_or("no speakers")?;
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let (rate, channels) = (supported.sample_rate().0, usize::from(supported.channels()));
    ring.lock().map_err(|e| e.to_string())?.rate = rate;
    let sink = Arc::clone(ring);
    let push = move |frames: Vec<f32>| {
        let mono = to_mono(&frames, channels);
        let (now, len) = (Instant::now(), Duration::from_secs_f64(mono.len() as f64 / f64::from(rate)));
        if let Ok(mut r) = sink.lock() {
            let start = now.checked_sub(len).unwrap_or(now);
            if start > r.end + Duration::from_millis(30) {
                let gap = (start - r.end).as_secs_f64();
                r.samples.extend(std::iter::repeat_n(0.0, (gap * f64::from(rate)) as usize));
                r.end = start;
            }
            r.samples.extend(mono);
            r.end += len;
            let extra = r.samples.len().saturating_sub(rate as usize * KEEP_SECS);
            r.samples.drain(..extra);
        }
    };
    let config: cpal::StreamConfig = supported.clone().into();
    let failed = |e: cpal::StreamError| eprintln!("loopback error: {e}");
    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => device.build_input_stream(&config, move |d: &[f32], _| push(d.to_vec()), failed, None),
        cpal::SampleFormat::I16 => device.build_input_stream(&config, move |d: &[i16], _| push(d.iter().map(|s| f32::from(*s) / 32768.0).collect()), failed, None),
        other => return Err(format!("format {other:?} is not supported")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}
