//! Cheap audio rules for the microphone path: a noise gate and an energy-based silence detector.
//! Port of `NoiseGate.cs` and `EnergyVadPolicy.cs`. Core stays free of audio libraries; the
//! adapter feeds 16 kHz mono 16-bit little-endian samples and window peaks.

pub const DEFAULT_WINDOW_MS: usize = 20;
pub const DEFAULT_SPEECH_PEAK: i32 = 500;

pub const GATE_DEFAULT_THRESHOLD: i32 = 380;
pub const GATE_DEFAULT_PAD_MS: usize = 80;
pub const SAMPLE_RATE: usize = 16_000;
pub const BYTES_PER_SAMPLE: usize = 2;

/// Zero near-silent 20 ms windows except a small pad around speech. This is a noise gate, not
/// neural source separation. Audio with no speech at all is returned unchanged.
pub fn noise_gate(pcm16: &[u8], threshold: i32, pad_ms: usize) -> Vec<u8> {
    let window_bytes = SAMPLE_RATE / 50 * BYTES_PER_SAMPLE;
    if pcm16.len() < 4 || pcm16.len() < window_bytes {
        return pcm16.to_vec();
    }
    let windows = pcm16.len() / window_bytes;
    let speech: Vec<bool> =
        (0..windows).map(|i| peak(&pcm16[i * window_bytes..(i + 1) * window_bytes]) >= threshold).collect();

    let pad = pad_ms / DEFAULT_WINDOW_MS;
    let mut keep = vec![false; windows];
    for (i, _) in speech.iter().enumerate().filter(|(_, s)| **s) {
        for flag in &mut keep[i.saturating_sub(pad)..=(i + pad).min(windows - 1)] {
            *flag = true;
        }
    }
    if !keep.iter().any(|k| *k) {
        return pcm16.to_vec();
    }

    let mut output = pcm16.to_vec();
    for (i, _) in keep.iter().enumerate().filter(|(_, k)| !**k) {
        output[i * window_bytes..(i + 1) * window_bytes].fill(0);
    }
    if pcm16.len() > windows * window_bytes && !keep[windows - 1] {
        output[windows * window_bytes..].fill(0);
    }
    output
}

/// [`noise_gate`] with the default threshold and padding.
pub fn noise_gate_default(pcm16: &[u8]) -> Vec<u8> {
    noise_gate(pcm16, GATE_DEFAULT_THRESHOLD, GATE_DEFAULT_PAD_MS)
}

fn peak(buffer: &[u8]) -> i32 {
    buffer.chunks_exact(2).map(|b| i32::from(i16::from_le_bytes([b[0], b[1]])).abs()).max().unwrap_or(0)
}

/// Byte offset of the last speech end when trailing silence is long enough; otherwise `None`.
pub fn find_silence_cut_bytes(
    window_peaks: &[i32],
    window_bytes: usize,
    min_speech_bytes: usize,
    silence_windows_needed: usize,
    speech_threshold: i32,
) -> Option<usize> {
    if window_peaks.is_empty() || window_bytes == 0 || silence_windows_needed == 0 {
        return None;
    }
    let mut quiet_run = 0;
    let mut heard_speech = false;
    let mut last_speech_end = None;
    for (i, peak) in window_peaks.iter().enumerate() {
        let window_end = (i + 1) * window_bytes;
        if *peak >= speech_threshold {
            heard_speech = true;
            quiet_run = 0;
            last_speech_end = Some(window_end);
        } else if heard_speech {
            quiet_run += 1;
            if quiet_run >= silence_windows_needed {
                if let Some(end) = last_speech_end.filter(|e| *e >= min_speech_bytes) {
                    return Some(end);
                }
            }
        }
    }
    None
}

/// Forced-cut fallback for when nobody pauses long enough for [`find_silence_cut_bytes`]. Gaps
/// between words (50–150 ms) never reach the silence threshold but still show up as energy dips,
/// so cut in the quietest short span of the trailing search region. Spans are summed over a few
/// windows so a single quiet blip inside a word does not win; ties go to the later span.
/// Returns the byte offset at the middle of the quietest span (even), or `None`.
pub fn find_valley_cut_bytes(
    window_peaks: &[i32],
    window_bytes: usize,
    min_speech_bytes: usize,
    search_windows: usize,
    span_windows: usize,
) -> Option<usize> {
    if window_bytes == 0 || search_windows == 0 || span_windows == 0 || window_peaks.len() < span_windows {
        return None;
    }
    let half_span = span_windows * window_bytes / 2;
    let mut best: Option<(i64, usize)> = None;
    let mut start = window_peaks.len().saturating_sub(search_windows);
    while start + span_windows <= window_peaks.len() {
        let cut = start * window_bytes + half_span;
        if cut >= min_speech_bytes {
            let sum: i64 = window_peaks[start..start + span_windows].iter().map(|p| i64::from(*p)).sum();
            if best.is_none_or(|(s, _)| sum <= s) {
                best = Some((sum, cut));
            }
        }
        start += 1;
    }
    best.map(|(_, cut)| cut & !1)
}

/// Shortest pause that ends a segment while the talk button is held (`docs/VOICE_DECISIONS.md` V10).
/// Chosen by replaying 106 recordings (`replay_pauses` example): 850 ms/5 s keeps the wait after
/// release shortest that still reads well (last-piece decode 1.0 s average, 2.2 s p95, against
/// 1.1 s / 2.4 s at 1.2 s/8 s); the extra false breaks ("to. Use") are left to the dictation join.
pub const SEGMENT_PAUSE_MS: usize = 850;
/// Shortest segment worth decoding on its own: every decode costs about 0.3 s whatever its length,
/// so short pieces are left to grow until the next pause.
pub const MIN_SEGMENT_MS: usize = 5000;

/// Where to cut a recording still being made (16 kHz-style mono `samples` at `rate`): inside the
/// first pause of [`SEGMENT_PAUSE_MS`] after at least [`MIN_SEGMENT_MS`] of audio, a little after
/// the last word so its tail is kept. Talk with no such pause is cut by [`decode_cut`] once it is
/// past [`MAX_DECODE_MS`], so it is decoded while the person still talks, not all after release
/// (a 54 s clip waited 6.9 s, 2026-12-03). `None` while neither cut is due.
pub fn segment_cut(samples: &[f32], rate: u32) -> Option<usize> {
    cut_at_pause(samples, rate, SEGMENT_PAUSE_MS, MIN_SEGMENT_MS).or_else(|| decode_cut(samples, rate))
}

/// Pause that ends a piece of a spoken command (`docs/APP_WINDOWS.md` W11).
pub const COMMAND_PAUSE_MS: usize = 600;

/// Like [`segment_cut`] for a command: any length, a shorter pause. Commands are short, so by the
/// time the finger lifts the words are usually already decoded and nothing is left to wait for.
pub fn command_cut(samples: &[f32], rate: u32) -> Option<usize> {
    cut_at_pause(samples, rate, COMMAND_PAUSE_MS, 0)
}

/// Shared by [`segment_cut`], [`command_cut`] and the `replay_pauses` example.
pub fn cut_at_pause(samples: &[f32], rate: u32, pause_ms: usize, min_ms: usize) -> Option<usize> {
    let window = rate as usize * DEFAULT_WINDOW_MS / 1000;
    if window == 0 {
        return None;
    }
    // No hangover here: the pause itself is what is being measured.
    let peaks: Vec<i32> =
        speech_frames(samples, rate, 0).iter().map(|s| if *s { DEFAULT_SPEECH_PEAK } else { 0 }).collect();
    let pause_windows = pause_ms / DEFAULT_WINDOW_MS;
    let min = rate as usize * min_ms / 1000;
    let speech_end = find_silence_cut_bytes(&peaks, window, min, pause_windows, DEFAULT_SPEECH_PEAK)?;
    Some(speech_end + window * pause_windows / 2)
}

/// Longest piece the local model decodes in one go. ONNX Runtime keeps the memory of its biggest
/// decode for good: a 130 s clip took the process from 1.3 GB to 2.9 GB and ~30 s (2026-12-02).
pub const MAX_DECODE_MS: usize = 30_000;
/// How far back from [`MAX_DECODE_MS`] a long clip may be cut, looking for its quietest moment.
const DECODE_CUT_SEARCH_MS: usize = 5000;

/// Where to cut `samples` so the first piece is at most [`MAX_DECODE_MS`]: the middle of the
/// quietest 60 ms in the last [`DECODE_CUT_SEARCH_MS`] before the limit (a pause when there is one,
/// else the dip between two words). When even that dip is still speech (no gap between words in
/// those 5 s), the quietest 60 ms of its last 15 s instead, so a word is not cut through. `None`
/// when the clip is short enough already, or would leave under a second after the limit (a piece
/// may run to ~31 s rather than leave a sliver).
pub fn decode_cut(samples: &[f32], rate: u32) -> Option<usize> {
    let window = rate as usize * DEFAULT_WINDOW_MS / 1000;
    let max = rate as usize * MAX_DECODE_MS / 1000;
    if window == 0 || samples.len() < max + rate as usize {
        return None;
    }
    let rms: Vec<i32> = frame_rms(&samples[..max], rate).iter().map(|r| *r as i32).collect();
    let Some(near) = find_valley_cut_bytes(&rms, window, 0, DECODE_CUT_SEARCH_MS / DEFAULT_WINDOW_MS, 3) else { return Some(max) };
    // `near` is the middle of its 3 frames.
    let speech = speech_frames(&samples[..max], rate, 0);
    if speech[near / window - 1..=(near / window + 1).min(speech.len() - 1)].iter().any(|s| *s) {
        // Not in the first half: a quiet start would otherwise be cut off again and again in slivers.
        return find_valley_cut_bytes(&rms, window, max / 2, rms.len(), 3).or(Some(near));
    }
    Some(near)
}

/// A pause this long between two pieces of dictation starts a new paragraph.
pub const PARAGRAPH_PAUSE_MS: usize = 2000;

/// Speech needs this many loud 20 ms frames in a row; one click or pop is never speech.
pub const SPEECH_START_FRAMES: usize = 3;
/// Frames still counted as speech after the last loud one (200 ms), so a dip between words holds.
pub const SPEECH_HANGOVER_FRAMES: usize = 10;
/// A frame is loud when its RMS (16-bit scale) is at least twice the clip's quiet floor, clamped to
/// this range. Calibrated on `DictationHistory`: silent recordings sit at an RMS floor of 140-200
/// with single frames up to ~350 (clicks reach 729); real words hold 400+ for 8 or more frames.
pub const SPEECH_RMS_MIN: f32 = 300.0;
pub const SPEECH_RMS_MAX: f32 = 600.0;

fn frame_rms(samples: &[f32], rate: u32) -> Vec<f32> {
    let window = (rate as usize * DEFAULT_WINDOW_MS / 1000).max(1);
    samples.chunks_exact(window).map(|w| (w.iter().map(|s| s * s).sum::<f32>() / window as f32).sqrt() * 32768.0).collect()
}

/// One flag per 20 ms frame: speech starts after [`SPEECH_START_FRAMES`] loud frames (flagged from
/// the first of them) and lasts `hangover` frames past the last loud one.
fn speech_frames(samples: &[f32], rate: u32, hangover: usize) -> Vec<bool> {
    let rms = frame_rms(samples, rate);
    let mut sorted = rms.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let floor = sorted.get(sorted.len() / 10).copied().unwrap_or(0.0); // 10th percentile
    // A quiet microphone (the gain [`normalize`] gives) only lowers the minimum: boosting the frames
    // instead lifted room hiss past `SPEECH_RMS_MAX`, and no pause was ever found.
    let min = SPEECH_RMS_MIN / quiet_gain(samples);
    let loud: Vec<bool> = rms.iter().map(|r| *r >= (floor * 2.0).clamp(min, SPEECH_RMS_MAX)).collect();
    let mut flags = vec![false; loud.len()];
    let mut i = 0;
    while i < loud.len() {
        if !loud[i] {
            i += 1;
            continue;
        }
        let end = i + loud[i..].iter().take_while(|l| **l).count();
        if end - i >= SPEECH_START_FRAMES {
            flags[i..(end + hangover).min(loud.len())].fill(true);
        }
        i = end;
    }
    flags
}

/// How long the quiet at the end of `samples` lasts, in milliseconds: all of it when there is no
/// speech. Live mode ends a phrase on it.
pub fn trailing_quiet_ms(samples: &[f32], rate: u32) -> usize {
    let rate = rate.max(1);
    let window = (rate as usize * DEFAULT_WINDOW_MS / 1000).max(1);
    let flags = speech_frames(samples, rate, 0);
    let quiet = flags.iter().rev().take_while(|s| !**s).count();
    let partial = samples.len() - flags.len() * window;
    quiet * DEFAULT_WINDOW_MS + partial * 1000 / rate as usize
}

/// Whether `samples` hold anything loud enough, for long enough, to be speech.
pub fn has_speech(samples: &[f32], rate: u32) -> bool {
    speech_start(samples, rate).is_some()
}

/// Peak (16-bit scale), whole-clip RMS, frame count and speech frame count, for the log line of a
/// recording dropped as `no_speech`, so quiet speech that gets rejected can be found.
pub fn speech_stats(samples: &[f32], rate: u32) -> String {
    let peak = samples.iter().fold(0.0f32, |m, s| m.max(s.abs())) * 32768.0;
    let rms = (samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32).sqrt() * 32768.0;
    let flags = speech_frames(samples, rate, SPEECH_HANGOVER_FRAMES);
    format!("peak={peak:.0} rms={rms:.0} frames={} speech_frames={}", flags.len(), flags.iter().filter(|f| **f).count())
}

/// Sample index where the first speech frame starts, if anywhere.
pub fn speech_start(samples: &[f32], rate: u32) -> Option<usize> {
    let window = (rate as usize * DEFAULT_WINDOW_MS / 1000).max(1);
    speech_frames(samples, rate, SPEECH_HANGOVER_FRAMES).iter().position(|s| *s).map(|f| f * window)
}

/// Quiet kept on each side of the speech when [`trim_to_speech`] cuts a clip (spec 1.3).
pub const TRIM_PAD_MS: usize = 160;

/// `samples` from [`TRIM_PAD_MS`] before the first speech frame to [`TRIM_PAD_MS`] after the last
/// one (hangover included). A clip with no speech comes back whole. Trimming, not gating: the
/// kept span is untouched.
pub fn trim_to_speech(samples: &[f32], rate: u32) -> &[f32] {
    let window = (rate as usize * DEFAULT_WINDOW_MS / 1000).max(1);
    let flags = speech_frames(samples, rate, SPEECH_HANGOVER_FRAMES);
    let (Some(first), Some(last)) = (flags.iter().position(|f| *f), flags.iter().rposition(|f| *f)) else { return samples };
    let pad = rate as usize * TRIM_PAD_MS / 1000;
    &samples[(first * window).saturating_sub(pad)..((last + 1) * window + pad).min(samples.len())]
}

/// Raises a quiet recording (a laptop's own microphone) to a normal speaking level. The level is
/// the 99.5th percentile of the samples, not the peak, so one click or pop cannot hold the gain
/// down. Never lowers it and never raises it past `QUIET_MAX_GAIN` times, so near-silence is not
/// blown up into noise. Loud moments that overshoot are soft-limited, not cut flat.
pub fn normalize(samples: &mut [f32]) {
    let gain = quiet_gain(samples);
    if gain > 1.0 {
        samples.iter_mut().for_each(|s| *s = soft_limit(*s * gain));
    }
}

/// The gain [`normalize`] applies: 1.0 when the clip is loud enough or only room noise.
fn quiet_gain(samples: &[f32]) -> f32 {
    let mut buckets = [0u32; 1024];
    for s in samples {
        buckets[((s.abs() * 1024.0) as usize).min(1023)] += 1;
    }
    let keep = samples.len() - samples.len() / 200; // up to the 99.5th percentile
    let (mut seen, mut level) = (0usize, 1.0f32);
    for (i, n) in buckets.iter().enumerate() {
        seen += *n as usize;
        if seen >= keep {
            level = (i + 1) as f32 / 1024.0;
            break;
        }
    }
    if samples.is_empty() || level < QUIET_MIN_LEVEL {
        return 1.0;
    }
    let gain = (QUIET_TARGET_LEVEL / level).min(QUIET_MAX_GAIN);
    if gain > 1.2 { gain } else { 1.0 }
}

fn soft_limit(s: f32) -> f32 {
    const KNEE: f32 = 0.8;
    if s.abs() <= KNEE {
        s
    } else {
        s.signum() * (KNEE + (1.0 - KNEE) * ((s.abs() - KNEE) / (1.0 - KNEE)).tanh())
    }
}
const QUIET_TARGET_LEVEL: f32 = 0.5;
const QUIET_MAX_GAIN: f32 = 8.0;
const QUIET_MIN_LEVEL: f32 = 0.01; // below this it is room noise, not a voice

/// Whether a piece that opens with `samples` follows a pause long enough for a new paragraph.
/// The piece before it ended [`SEGMENT_PAUSE_MS`]` / 2` into the pause ([`segment_cut`]).
pub fn starts_paragraph(samples: &[f32], rate: u32) -> bool {
    let quiet = speech_start(samples, rate).unwrap_or(samples.len());
    let ms = quiet * 1000 / (rate.max(1) as usize) + SEGMENT_PAUSE_MS / 2;
    ms >= PARAGRAPH_PAUSE_MS
}

/// Where a voice activity detector heard speech in one recording, in samples from its start
/// (owner 2026-12-17). Used instead of the loudness checks when the detector is there.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SpeechMarks {
    /// Spans of speech, in order, joined when they touch.
    spans: Vec<(usize, usize)>,
    /// Samples fed so far.
    total: usize,
}

impl SpeechMarks {
    /// `n` more samples were fed; `speaking`: the detector hears a person at their end.
    pub fn feed(&mut self, n: usize, speaking: bool) {
        let start = self.total;
        self.total += n;
        if !speaking || n == 0 {
            return;
        }
        match self.spans.last_mut() {
            Some(last) if last.1 == start => last.1 = self.total,
            _ => self.spans.push((start, self.total)),
        }
    }

    /// Whether speech was heard anywhere in `start..end`.
    pub fn heard(&self, start: usize, end: usize) -> bool {
        self.spans.iter().any(|&(a, b)| a < end && b > start)
    }

    /// Samples since speech was last heard (all of them when none was).
    pub fn quiet_samples(&self) -> usize {
        self.total - self.spans.last().map_or(0, |s| s.1)
    }

    /// Speech is being heard now.
    pub fn speaking_now(&self) -> bool {
        self.spans.last().is_some_and(|s| s.1 == self.total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_quiet_at_the_end_is_measured() {
        let mut v = vec![0.0f32; 16_000]; // one second
        assert_eq!(trailing_quiet_ms(&v, 16_000), 1000);
        for (i, s) in v.iter_mut().enumerate().take(8_000) {
            *s = 0.3 * (i as f32 * 0.05).sin(); // speech in the first half
        }
        let q = trailing_quiet_ms(&v, 16_000);
        assert!((440..=520).contains(&q), "{q}");
    }

    #[test]
    fn normalize_raises_quiet_audio_only() {
        let level = |v: &[f32]| v.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        // Speech-like: mostly a 0.05 tone, one 0.9 click that must not hold the gain down.
        let mut quiet: Vec<f32> = (0..16_000).map(|i| 0.05 * (i as f32 * 0.3).sin()).collect();
        quiet[100] = 0.9;
        normalize(&mut quiet);
        assert!(quiet[1000..16_000].iter().fold(0.0f32, |m, s| m.max(s.abs())) > 0.3);
        assert!(level(&quiet) <= 1.0);
        let mut loud = [0.6, -0.5];
        normalize(&mut loud);
        assert_eq!(loud, [0.6, -0.5]);
        let mut hiss = [0.005, -0.004];
        normalize(&mut hiss);
        assert_eq!(hiss, [0.005, -0.004]);
    }

    /// `parts` of (milliseconds, loud) at 16 kHz.
    fn talk(parts: &[(usize, bool)]) -> Vec<f32> {
        parts.iter().flat_map(|(ms, loud)| std::iter::repeat_n(if *loud { 0.3 } else { 0.001 }, ms * 16)).collect()
    }

    #[test]
    fn a_long_clip_is_cut_in_its_last_pause_before_the_limit() {
        assert_eq!(decode_cut(&talk(&[(30_000, true)]), 16_000), None, "30 s fits in one piece");
        assert_eq!(decode_cut(&talk(&[(30_900, true)]), 16_000), None, "no sliver of a tail");
        assert!(decode_cut(&talk(&[(31_000, true)]), 16_000).is_some());
        // Pauses at 10 s and 27 s: the later one, inside the search span, wins.
        let clip = talk(&[(10_000, true), (300, false), (16_700, true), (300, false), (10_000, true)]);
        let cut = decode_cut(&clip, 16_000).unwrap();
        assert!((27_000 * 16..27_300 * 16).contains(&cut), "{cut}");
        // No pause at all: still cut, and never past the limit.
        let cut = decode_cut(&talk(&[(70_000, true)]), 16_000).unwrap();
        assert!((25_000 * 16..=30_000 * 16).contains(&cut), "{cut}");
        // No gap at all in the last 5 s: the pause at 18 s, not a cut through a word near 30 s.
        let clip = talk(&[(18_000, true), (300, false), (50_000, true)]);
        let cut = decode_cut(&clip, 16_000).unwrap();
        assert!((18_000 * 16..18_300 * 16).contains(&cut), "{cut}");
        // Cut the way `SherpaTransducer::transcribe` cuts: every sample in exactly one piece, in order.
        let clip = talk(&[(12_000, true), (200, false), (40_000, true), (150, false), (33_000, true)]);
        let (mut rest, mut joined) = (clip.as_slice(), Vec::new());
        while !rest.is_empty() {
            let cut = decode_cut(rest, 16_000).unwrap_or(rest.len());
            assert!(cut > 0 && cut <= rest.len().min(31_000 * 16), "{cut}");
            joined.extend_from_slice(&rest[..cut]);
            rest = &rest[cut..];
        }
        assert_eq!(joined, clip);
    }

    /// Regression (2026-11-23): the quiet-mic gain lifted room hiss past `SPEECH_RMS_MAX`, so a quiet
    /// microphone never showed a pause and long dictations were decoded only after release.
    #[test]
    fn a_quiet_microphone_with_room_hiss_still_finds_the_pause() {
        let mut seed = 1u32;
        let mut hiss = move || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((seed >> 8) as f32 / 8_388_608.0 - 1.0) * 0.008
        };
        let clip: Vec<f32> = [(6000, true), (1500, false), (3000, true)]
            .iter()
            .flat_map(|&(ms, talk)| (0..ms * 16).map(move |i| if talk { 0.05 * (i as f32 * 0.2).sin() } else { 0.0 }))
            .map(|s| s + hiss())
            .collect();
        assert!(quiet_gain(&clip) > 4.0, "the clip must be one the gain lifts");
        let cut = segment_cut(&clip, 16_000).expect("the 1.5 s pause is found");
        assert!((6000 * 16..7500 * 16).contains(&cut), "cut {cut} is inside the pause");
    }

    #[test]
    fn a_segment_ends_inside_the_first_long_enough_pause_after_five_seconds() {
        // A pause at 1 s is too early; the pause after 6.5 s of audio ends the segment, 420 ms in
        // (half of the 850 ms pause, rounded down to 20 ms windows).
        let audio = talk(&[(1000, true), (1000, false), (4500, true), (1000, false), (1000, true)]);
        assert_eq!(segment_cut(&audio, 16_000), Some(6500 * 16 + 420 * 16));
    }

    #[test]
    fn no_cut_without_a_long_enough_pause() {
        assert_eq!(segment_cut(&talk(&[(6000, true), (800, false), (1000, true)]), 16_000), None);
        assert_eq!(segment_cut(&talk(&[(2000, true), (1500, false)]), 16_000), None, "too short to stand alone");
        assert_eq!(segment_cut(&talk(&[(5000, false)]), 16_000), None, "no speech at all");
        assert_eq!(segment_cut(&talk(&[(30_000, true)]), 16_000), None, "30 s with no pause waits");
        let cut = segment_cut(&talk(&[(40_000, true)]), 16_000).expect("past 31 s it is cut anyway");
        assert!((25_000 * 16..=30_000 * 16).contains(&cut), "{cut}");
    }

    #[test]
    fn a_command_is_cut_at_its_first_short_pause_whatever_its_length() {
        // 1 s of words, then 700 ms quiet: cut inside the pause. Dictation would still wait.
        let audio = talk(&[(1000, true), (700, false)]);
        assert_eq!(command_cut(&audio, 16_000), Some(1000 * 16 + 300 * 16));
        assert_eq!(segment_cut(&audio, 16_000), None);
        assert_eq!(command_cut(&talk(&[(1000, true), (500, false)]), 16_000), None, "pause too short");
        assert_eq!(command_cut(&talk(&[(600, false), (500, true)]), 16_000), None, "quiet before speech is not a cut");
    }

    #[test]
    fn a_long_pause_before_a_piece_starts_a_paragraph() {
        assert!(starts_paragraph(&talk(&[(1800, false), (500, true)]), 16_000));
        assert!(!starts_paragraph(&talk(&[(600, false), (500, true)]), 16_000));
    }

    #[test]
    fn trim_keeps_the_speech_and_160_ms_of_quiet_each_side() {
        // 1 s quiet, 500 ms talk, 1 s quiet: speech 1000..1500 ms, hangover to 1700 ms, pad 160 ms.
        let audio = talk(&[(1000, false), (500, true), (1000, false)]);
        let kept = trim_to_speech(&audio, 16_000);
        assert_eq!(kept.len(), (1700 + 160 - (1000 - 160)) * 16);
        assert_eq!(kept.as_ptr(), audio[(1000 - 160) * 16..].as_ptr());
    }

    #[test]
    fn trim_leaves_silence_whole_and_stops_at_the_edges() {
        let quiet = talk(&[(800, false)]);
        assert_eq!(trim_to_speech(&quiet, 16_000).len(), quiet.len(), "no speech: nothing cut");
        let edges = talk(&[(500, true), (100, false), (500, true)]);
        assert_eq!(trim_to_speech(&edges, 16_000).len(), edges.len(), "speech touching both ends");
        assert_eq!(trim_to_speech(&[], 16_000).len(), 0);
    }

    #[test]
    fn speech_is_told_from_quiet() {
        assert!(has_speech(&talk(&[(100, false), (60, true)]), 16_000));
        assert!(!has_speech(&talk(&[(500, false)]), 16_000));
    }

    #[test]
    fn one_click_or_one_loud_frame_is_not_speech() {
        // A single 655 sample (the old threshold's trigger) and a 40 ms burst both stay below 3 frames.
        let mut click = talk(&[(500, false)]);
        click[4000] = 655.0 / 32768.0;
        assert!(!has_speech(&click, 16_000));
        assert!(!has_speech(&talk(&[(300, false), (40, true), (300, false)]), 16_000));
        assert_eq!(speech_start(&talk(&[(100, false), (60, true)]), 16_000), Some(100 * 16));
    }

    #[test]
    fn a_dip_inside_speech_is_bridged_by_the_hangover() {
        let flags = speech_frames(&talk(&[(100, true), (100, false), (100, true), (400, false)]), 16_000, SPEECH_HANGOVER_FRAMES);
        assert!(flags[..10].iter().all(|f| *f) && flags[10..15].iter().all(|f| *f), "dip held");
        assert!(!flags[flags.len() - 1], "trailing quiet is not speech");
    }

    fn pcm(windows: &[i16]) -> Vec<u8> {
        let mut out = Vec::new();
        for level in windows {
            for _ in 0..640 / 2 {
                out.extend_from_slice(&level.to_le_bytes());
            }
        }
        out
    }

    #[test]
    fn gate_silences_far_windows_and_keeps_the_pad() {
        // 10 windows; speech in window 5; pad of 80 ms = 4 windows keeps 1..=9, only window 0 is cut.
        let mut levels = vec![100i16; 10];
        levels[5] = 2000;
        let out = noise_gate(&pcm(&levels), 380, 80);
        assert!(out[..640].iter().all(|b| *b == 0));
        assert_eq!(out[640..], pcm(&levels)[640..]);
        // With no pad only the speech window survives.
        let tight = noise_gate(&pcm(&levels), 380, 0);
        assert!(tight[..5 * 640].iter().all(|b| *b == 0));
        assert_eq!(tight[5 * 640..6 * 640], pcm(&levels)[5 * 640..6 * 640]);
    }

    #[test]
    fn gate_leaves_all_quiet_audio_alone() {
        let quiet = pcm(&[10; 6]);
        assert_eq!(noise_gate_default(&quiet), quiet);
        assert_eq!(noise_gate_default(&[1, 2]), vec![1, 2]);
    }

    #[test]
    fn silence_cut_waits_for_enough_quiet() {
        let peaks = [900, 900, 100, 100, 100];
        assert_eq!(find_silence_cut_bytes(&peaks, 640, 0, 3, 500), Some(2 * 640));
        assert_eq!(find_silence_cut_bytes(&peaks, 640, 0, 4, 500), None);
        assert_eq!(find_silence_cut_bytes(&peaks, 640, 5000, 3, 500), None);
        assert_eq!(find_silence_cut_bytes(&[], 640, 0, 3, 500), None);
    }

    #[test]
    fn valley_cut_picks_the_quietest_late_span() {
        let peaks = [900, 900, 50, 40, 60, 900, 900];
        let cut = find_valley_cut_bytes(&peaks, 640, 0, 7, 3).unwrap();
        assert_eq!(cut, 2 * 640 + 960);
        assert_eq!(cut % 2, 0);
        assert_eq!(find_valley_cut_bytes(&peaks, 640, 1_000_000, 7, 3), None);
        assert_eq!(find_valley_cut_bytes(&[1], 640, 0, 7, 3), None);
    }

    #[test]
    fn speech_marks_follow_where_the_detector_heard_speech() {
        let mut m = SpeechMarks::default();
        m.feed(1600, false);
        assert!(!m.heard(0, 1600) && m.quiet_samples() == 1600 && !m.speaking_now());
        m.feed(1600, true);
        m.feed(1600, true);
        assert!(m.heard(1600, 3200) && m.heard(3000, 3300) && !m.heard(0, 1600) && !m.heard(4800, 9000));
        assert!(m.speaking_now() && m.quiet_samples() == 0);
        m.feed(800, false);
        m.feed(1600, true);
        assert_eq!(m.spans, vec![(1600, 4800), (5600, 7200)], "a gap keeps two spans");
        m.feed(1000, false);
        assert_eq!(m.quiet_samples(), 1000);
    }
}
