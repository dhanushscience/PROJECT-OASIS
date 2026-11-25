//! Sentence → emoji from a tiny hashed bag-of-words model. No ML runtime, no allocation per call.
//!
//! The weights file is written offline (`.work/emoji-train/train.py`, GoEmotions + a small Hinglish set):
//!
//! ```text
//! "OEMO" | version u8 (1) | classes u8 | bits u8 | reserved u8 | threshold f32 | scale f32
//! | bias f32 × classes | weights i8 × (2^bits × classes), bucket-major        (all little endian)
//! ```
//!
//! Features are the lowercase ASCII `[a-z0-9']` tokens (any other byte separates) and the bigrams of
//! neighbouring tokens, each hashed with FNV-1a (bigram = `prev + " " + token`) into `2^bits` buckets.
//! Score = bias + scale × Σ weights / √(feature count); softmax; the top class wins when its
//! probability reaches the stored threshold. The last class is neutral and never gives an emoji.

const FNV_BASIS: u32 = 0x811c_9dc5;
const FNV_PRIME: u32 = 0x0100_0193;
const HEADER: usize = 16;
const MAX_CLASSES: usize = 32;
/// Class index → emoji, in the trainer's order. Neutral (last) has none.
const EMOJI: [&str; 13] = [
    "😄", "❤️", "🙏", "😂", "🎉", "😢", "😞", "😠", "😒", "😨", "😮", "👍", "🤗",
];

pub struct EmotionModel {
    classes: usize,
    mask: u32,
    threshold: f32,
    scale: f32,
    bias: Vec<f32>,
    weights: Vec<i8>,
}

impl EmotionModel {
    /// Reads a weights file; `None` when the magic, version or any length does not fit.
    pub fn from_bytes(bytes: &[u8]) -> Option<EmotionModel> {
        if bytes.len() < HEADER || &bytes[..4] != b"OEMO" || bytes[4] != 1 {
            return None;
        }
        let classes = bytes[5] as usize;
        let bits = bytes[6] as u32;
        if classes != EMOJI.len() + 1 || classes > MAX_CLASSES || !(8..=24).contains(&bits) {
            return None;
        }
        let f32_at = |o: usize| f32::from_le_bytes(bytes[o..o + 4].try_into().unwrap());
        let (threshold, scale) = (f32_at(8), f32_at(12));
        if !(threshold > 0.0 && threshold <= 1.0 && scale.is_finite() && scale > 0.0) {
            return None;
        }
        let wlen = (1usize << bits).checked_mul(classes)?;
        if bytes.len() != HEADER.checked_add(classes * 4)?.checked_add(wlen)? {
            return None;
        }
        let bias: Vec<f32> = (0..classes).map(|i| f32_at(HEADER + i * 4)).collect();
        if bias.iter().any(|b| !b.is_finite()) {
            return None;
        }
        let weights = bytes[HEADER + classes * 4..].iter().map(|&b| b as i8).collect();
        Some(EmotionModel { classes, mask: (1u32 << bits) - 1, threshold, scale, bias, weights })
    }

    /// The emoji for the sentence's top emotion, or `None` when neutral or not confident enough.
    pub fn classify(&self, sentence: &str) -> Option<&'static str> {
        let (class, conf) = self.top(sentence)?;
        (conf >= self.threshold && class < EMOJI.len()).then(|| EMOJI[class])
    }

    /// Top class index and its probability; `None` for text with no tokens.
    fn top(&self, sentence: &str) -> Option<(usize, f32)> {
        let c = self.classes;
        let mut acc = [0i32; MAX_CLASSES];
        let (mut feats, mut tokens) = (0u32, 0u32);
        let (mut uni, mut big, mut prev, mut in_tok) = (FNV_BASIS, 0u32, 0u32, false);
        let mut add = |h: u32, acc: &mut [i32; MAX_CLASSES]| {
            let row = &self.weights[(h & self.mask) as usize * c..][..c];
            for (a, &w) in acc.iter_mut().zip(row) {
                *a += w as i32;
            }
            feats += 1;
        };
        // One extra pass over a virtual separator flushes the last token.
        for b in sentence.bytes().map(Some).chain(std::iter::once(None)) {
            let ch = match b {
                Some(x @ b'A'..=b'Z') => Some(x + 32),
                Some(x) if x.is_ascii_lowercase() || x.is_ascii_digit() || x == b'\'' => Some(x),
                _ => None,
            };
            match ch {
                Some(x) => {
                    if !in_tok {
                        in_tok = true;
                        uni = FNV_BASIS;
                        big = if tokens > 0 { (prev ^ 32).wrapping_mul(FNV_PRIME) } else { 0 };
                    }
                    uni = (uni ^ x as u32).wrapping_mul(FNV_PRIME);
                    big = (big ^ x as u32).wrapping_mul(FNV_PRIME);
                }
                None if in_tok => {
                    in_tok = false;
                    add(uni, &mut acc);
                    if tokens > 0 {
                        add(big, &mut acc);
                    }
                    prev = uni;
                    tokens += 1;
                }
                None => {}
            }
        }
        if feats == 0 {
            return None;
        }
        let k = self.scale / (feats as f32).sqrt();
        let mut z = [0f32; MAX_CLASSES];
        let mut best = 0;
        for i in 0..c {
            z[i] = self.bias[i] + acc[i] as f32 * k;
            if z[i] > z[best] {
                best = i;
            }
        }
        let sum: f32 = z[..c].iter().map(|v| (v - z[best]).exp()).sum();
        Some((best, 1.0 / sum))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny(threshold: f32) -> Vec<u8> {
        let mut v = b"OEMO".to_vec();
        v.extend([1, 14, 8, 0]);
        v.extend(threshold.to_le_bytes());
        v.extend(0.1f32.to_le_bytes());
        v.extend(std::iter::repeat(0f32.to_le_bytes()).take(14).flatten());
        v.extend(std::iter::repeat(0u8).take(256 * 14));
        v
    }

    #[test]
    fn rejects_corruption_without_panicking() {
        let ok = tiny(0.5);
        assert!(EmotionModel::from_bytes(&ok).is_some());
        for n in 0..ok.len().min(64) {
            assert!(EmotionModel::from_bytes(&ok[..n]).is_none());
        }
        assert!(EmotionModel::from_bytes(&ok[..ok.len() - 1]).is_none());
        let mut bad = ok.clone();
        bad[4] = 2;
        assert!(EmotionModel::from_bytes(&bad).is_none());
        let mut bad = ok.clone();
        bad[6] = 40;
        assert!(EmotionModel::from_bytes(&bad).is_none());
        let mut bad = ok;
        bad[8..12].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(EmotionModel::from_bytes(&bad).is_none());
    }

    #[test]
    fn uniform_model_is_never_confident() {
        let m = EmotionModel::from_bytes(&tiny(0.5)).unwrap();
        assert_eq!(m.classify("I love you"), None);
        assert_eq!(m.classify(""), None);
    }

    /// The shipped weights against the trainer's reference vectors (`assets/emotion.vectors.txt`).
    #[test]
    fn matches_trainer_vectors_and_times_it() {
        let m = EmotionModel::from_bytes(include_bytes!("../../assets/emotion.bin")).expect("shipped file loads");
        let vec = include_str!("../../assets/emotion.vectors.txt");
        let mut texts = Vec::new();
        for line in vec.lines() {
            let p: Vec<&str> = line.split('\t').collect();
            let (class, conf): (usize, f32) = (p[1].parse().unwrap(), p[2].parse().unwrap());
            match m.top(p[0]) {
                Some((c, q)) => {
                    assert_eq!(c, class, "{}", p[0]);
                    assert!((q - conf).abs() < 2e-3, "{}: {q} vs {conf}", p[0]);
                }
                None => assert!(p[3].is_empty(), "{}", p[0]),
            }
            texts.push(p[0]);
        }
        let t = std::time::Instant::now();
        let mut hits = 0;
        for i in 0..20_000 {
            hits += m.classify(texts[i % texts.len()]).is_some() as usize;
        }
        let us = t.elapsed().as_secs_f64() * 1e6 / 20_000.0;
        eprintln!("emotion classify: {us:.2} us per sentence ({hits} hits)");
    }
}
