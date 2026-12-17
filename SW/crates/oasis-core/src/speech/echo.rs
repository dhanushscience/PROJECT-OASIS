//! Is the voice the microphone hears the PC's own sound (a video's speech from the speakers) or the
//! user? (owner 2026-12-17.) Windows gives no echo cancellation on this kind of PC, so the loudness
//! curve of the microphone is compared with that of what the speakers play (loopback): the
//! speakers' curve comes back at the microphone a little later and scaled. Pure: the callers
//! bring the curves ([`envelope_db`]).

/// One bin of an envelope is this long.
pub const BIN_MS: usize = 10;
/// The window judged: the last 0.5 s of the microphone.
pub const WINDOW_BINS: usize = 50;
/// The speakers' sound may lead the microphone's by up to 300 ms.
pub const MAX_LAG_BINS: usize = 30;
/// Silence in an envelope (dBFS).
pub const FLOOR_DB: f32 = -70.0;
/// The speakers play something when their loudest bin is above this (dBFS).
pub const PLAYING_DB: f32 = -50.0;
/// The curves are alike from this correlation (values measured on the owner's PC, see `LIVE_MULTITASK.md`).
pub const CORR_MIN: f32 = 0.55;
/// A bin is the user's, not the echo, when the microphone is this much louder than the echo level learned.
pub const LOUDER_DB: f32 = 6.0;
/// The speakers' bins this close under their loudest count as loud.
const LOUD_SPAN_DB: f32 = 20.0;
/// A correlation this strong teaches the gate how loud the echo is at the microphone.
const LEARN_CORR: f32 = 0.8;
const TRUST_AFTER: u8 = 4;

/// The loudness of `samples` in 10 ms bins, RMS in dBFS (not below [`FLOOR_DB`]).
pub fn envelope_db(samples: &[f32], rate: u32) -> Vec<f32> {
    let bin = (rate as usize * BIN_MS / 1000).max(1);
    samples
        .chunks_exact(bin)
        .map(|c| (10.0 * (c.iter().map(|s| s * s).sum::<f32>() / bin as f32).max(1e-12).log10()).max(FLOOR_DB))
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Verdict {
    /// The voice is the PC's own sound.
    pub pc_sound: bool,
    /// The speakers play something in this window.
    pub playing: bool,
    /// The best correlation found, and the lag (bins) it was found at.
    pub corr: f32,
    pub lag: usize,
}

#[derive(Debug, Default, Clone)]
pub struct EchoGate {
    /// How much louder (dB) the microphone is than the speakers' sound when it is only the echo.
    coupling_db: Option<f32>,
    /// The room's noise level at the microphone (dBFS).
    room_db: Option<f32>,
    /// How many times the echo level was learned (it is trusted from [`TRUST_AFTER`]).
    learned: u8,
}

fn pearson(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len() as f32;
    let (ma, mb) = (a.iter().sum::<f32>() / n, b.iter().sum::<f32>() / n);
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        ab += (x - ma) * (y - mb);
        aa += (x - ma) * (x - ma);
        bb += (y - mb) * (y - mb);
    }
    if aa < 1e-3 || bb < 1e-3 { 0.0 } else { ab / (aa * bb).sqrt() }
}

impl EchoGate {
    /// `mic`: the microphone's last bins (up to [`WINDOW_BINS`]); `pc`: the speakers' bins ending at
    /// the same moment (at least `mic.len() + MAX_LAG_BINS`; shorter is read as silence before).
    pub fn judge(&mut self, mic: &[f32], pc: &[f32]) -> Verdict {
        let m = mic.len();
        let user = Verdict { pc_sound: false, playing: false, corr: 0.0, lag: 0 };
        if m < 10 || pc.is_empty() {
            return user;
        }
        let at = |end: usize| -> Vec<f32> { (0..m).map(|i| (end + i).checked_sub(m).map_or(FLOOR_DB, |j| pc.get(j).copied().unwrap_or(FLOOR_DB))).collect() };
        let best = (0..=MAX_LAG_BINS.min(pc.len()))
            .map(|lag| (lag, at(pc.len() - lag)))
            .map(|(lag, seg)| (pearson(mic, &seg), lag, seg))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .expect("lag 0 exists");
        let (corr, lag, seg) = best;
        let playing = seg.iter().any(|&d| d >= PLAYING_DB);
        // How much louder the microphone is than the speakers, over their loud bins (the quiet ones
        // sit under the room noise at the microphone).
        let top = seg.iter().copied().fold(FLOOR_DB, f32::max);
        let loud: Vec<f32> = mic.iter().zip(&seg).filter(|(_, p)| **p >= (top - LOUD_SPAN_DB).max(PLAYING_DB)).map(|(a, p)| a - p).collect();
        let offset = (loud.len() >= 5).then(|| loud.iter().sum::<f32>() / loud.len() as f32);
        // The room's noise floor at the microphone: the quietest bins, never rising fast.
        let mut sorted = mic.to_vec();
        sorted.sort_by(f32::total_cmp);
        let quiet = sorted[m / 10];
        let room = *self.room_db.get_or_insert(quiet);
        self.room_db = Some(if quiet < room { quiet } else { room + 0.02 * (quiet - room) });
        // The user: enough of the last 250 ms is louder than the speakers' sound would be at the microphone.
        let recent = m.min(25);
        let too_loud = self.coupling_db.filter(|_| self.learned >= TRUST_AFTER).is_some_and(|c| {
            let over = |(a, p): (&f32, &f32)| *a > (p + c).max(room) + LOUDER_DB;
            mic[m - recent..].iter().zip(&seg[m - recent..]).filter(|x| over(*x)).count() >= recent / 3
        });
        if corr >= LEARN_CORR && playing {
            if let Some(o) = offset {
                self.coupling_db = Some(self.coupling_db.map_or(o, |c| 0.7 * c + 0.3 * o));
                self.learned = self.learned.saturating_add(1);
            }
        }
        Verdict { pc_sound: playing && corr >= CORR_MIN && !too_loud, playing, corr, lag }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A speech-like loudness curve: syllables of 20-100 ms at random levels, with gaps.
    fn curve(n: usize, mut seed: u32) -> Vec<f32> {
        let mut next = move || {
            seed = seed.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
            let x = ((seed >> ((seed >> 28) + 4)) ^ seed).wrapping_mul(277_803_737);
            ((x >> 22) ^ x) as f32 / 4_294_967_296.0
        };
        let mut out = Vec::new();
        while out.len() < n {
            let (len, level) = (2 + (next() * 8.0) as usize, if next() < 0.25 { FLOOR_DB } else { -45.0 + next() * 20.0 });
            out.extend(std::iter::repeat_n(level, len));
        }
        out.truncate(n);
        out
    }

    fn user_over(pc: &[f32], echo_db: f32, user: &[f32], lag: usize) -> Vec<f32> {
        (0..pc.len()).map(|i| {
            let echo = i.checked_sub(lag).map_or(FLOOR_DB, |j| pc[j]) + echo_db;
            let (e, u) = (10f32.powf(echo / 10.0), 10f32.powf(user[i] / 10.0));
            10.0 * (e + u).log10().max(FLOOR_DB / 10.0)
        }).collect()
    }

    #[test]
    fn the_speakers_own_curve_comes_back_as_pc_sound() {
        let (pc, mut gate) = (curve(200, 1), EchoGate::default());
        let mic = user_over(&pc, -12.0, &vec![FLOOR_DB; 200], 12);
        let v = gate.judge(&mic[150..], &pc);
        assert!(v.pc_sound && v.playing, "{v:?}");
        assert!((11..=13).contains(&v.lag), "{v:?}");
    }

    #[test]
    fn another_voice_is_the_user() {
        let (pc, mut gate) = (curve(200, 1), EchoGate::default());
        let v = gate.judge(&curve(200, 99)[150..], &pc);
        assert!(!v.pc_sound && v.playing, "{v:?}");
    }

    #[test]
    fn a_voice_much_louder_than_the_echo_is_the_user_once_the_echo_level_is_known() {
        let (pc, mut gate) = (curve(400, 1), EchoGate::default());
        let echo = user_over(&pc, -12.0, &vec![FLOOR_DB; 400], 12);
        for end in (150..=200).step_by(10) {
            assert!(gate.judge(&echo[end - 50..end], &pc[..end]).pc_sound); // learns -12 dB
        }
        let user: Vec<f32> = curve(400, 7).iter().map(|d| d + 30.0).collect();
        let both = user_over(&pc, -12.0, &user, 12);
        // The user's curve dominates, so it hardly matches the speakers: the verdict is the user.
        assert!(!gate.judge(&both[300..350], &pc[..350]).pc_sound);
    }

    #[test]
    fn silent_speakers_are_never_pc_sound() {
        let mut gate = EchoGate::default();
        let v = gate.judge(&curve(50, 3), &vec![FLOOR_DB; 80]);
        assert!(!v.pc_sound && !v.playing, "{v:?}");
    }

    #[test]
    fn the_envelope_is_in_ten_ms_bins() {
        let loud = vec![0.5f32; 16_000];
        let e = envelope_db(&loud, 16_000);
        assert_eq!(e.len(), 100);
        assert!((e[0] + 6.0).abs() < 0.1);
        assert_eq!(envelope_db(&[0.0; 160], 16_000), vec![FLOOR_DB]);
    }
}
