//! The dictation history: when the user switched it on (Voice › "Keep my dictation history"), each
//! dictation is kept in `DictationHistory` as `<date>_<time>.wav` (what was recorded) beside
//! `<date>_<time>.json` (what the speech model heard and what was typed). It stays on this PC; sharing
//! the folder, to help train the speech model, is the user's own choice.

use std::fs;
use std::path::{Path, PathBuf};

use oasis_models::AudioClip;
use serde::{Deserialize, Serialize};

/// The newest entries the Insights screen lists.
const LISTED: usize = 300;

const README: &str = "Project OASIS - dictation history\r\n\r\n\
Each dictation is kept here as two files with the same name: a .wav (your voice) and a .json (what the\r\n\
speech model heard, \"raw\", and what OASIS typed, \"text\"). Nothing is sent anywhere.\r\n\r\n\
To help improve the speech model you may send this folder (or some of its files) to the developer.\r\n\
Turn the history off in OASIS, Insights, and delete files here whenever you like.\r\n";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// The file name without its extension: `2026-11-13_17-14-29`.
    pub id: String,
    /// Local time, `2026-11-13 17:14:29`.
    pub time: String,
    pub style: String,
    /// What the speech model heard, before any clean-up.
    pub raw: String,
    /// What was typed.
    pub text: String,
    pub audio_ms: u64,
    /// Whether the recording is still on disk (a user may delete it); filled in when listing.
    #[serde(default)]
    pub has_audio: bool,
}

/// `(time, id)` for a moment on the clock `offset_secs` from UTC.
fn stamp(unix: i64, offset_secs: i32) -> (String, String) {
    let local = unix + i64::from(offset_secs);
    let (days, secs) = (local.div_euclid(86_400), local.rem_euclid(86_400));
    let (y, m, d) = crate::spotify::civil_from_days(days);
    let (h, min, s) = (secs / 3600, secs % 3600 / 60, secs % 60);
    (format!("{y:04}-{m:02}-{d:02} {h:02}:{min:02}:{s:02}"), format!("{y:04}-{m:02}-{d:02}_{h:02}-{min:02}-{s:02}"))
}

/// Keep one dictation. `audio` is the whole recording, when there is one.
pub fn save(folder: &Path, unix: i64, offset_secs: i32, style: &str, raw: &str, text: &str, audio: Option<&AudioClip>) -> std::io::Result<()> {
    let (time, id) = stamp(unix, offset_secs);
    fs::create_dir_all(folder)?;
    let readme = folder.join("README.txt");
    if !readme.exists() {
        fs::write(readme, README)?;
    }
    let audio = audio.filter(|a| !a.samples.is_empty());
    let audio_ms = audio.map_or(0, |a| a.samples.len() as u64 * 1000 / u64::from(a.sample_rate.max(1)));
    if let Some(a) = audio {
        fs::write(folder.join(format!("{id}.wav")), crate::groq::wav(&a.samples, a.sample_rate))?;
    }
    let entry = Entry { id: id.clone(), time, style: style.to_string(), raw: raw.trim().to_string(), text: text.trim().to_string(), audio_ms, has_audio: false };
    fs::write(folder.join(format!("{id}.json")), serde_json::to_vec_pretty(&entry)?)?;
    add_to_stats(folder, &entry);
    Ok(())
}

/// What Insights counts, kept apart from the entries: a day's words and fixes stay when its recording and
/// text are deleted (by hand or by the automatic clean-up), so the lifetime totals and the streak never shrink.
/// `stats.json` is not an entry file, so no delete here touches it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Stats {
    /// Per day, `2026-11-13`.
    pub days: std::collections::BTreeMap<String, DayStats>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct DayStats {
    pub words: u64,
    pub fixes: u64,
}

impl Stats {
    fn add(&mut self, e: &Entry) {
        let day = self.days.entry(e.time.chars().take(10).collect()).or_default();
        day.words += e.text.split_whitespace().count() as u64;
        day.fixes += fixes(&e.raw, &e.text);
    }
}

/// Runs of changed words between what was heard and what was typed (a word-level diff).
fn fixes(raw: &str, text: &str) -> u64 {
    if raw == text {
        return 0;
    }
    let (x, y): (Vec<&str>, Vec<&str>) = (raw.split_whitespace().collect(), text.split_whitespace().collect());
    let mut l = vec![vec![0u32; y.len() + 1]; x.len() + 1];
    for i in (0..x.len()).rev() {
        for j in (0..y.len()).rev() {
            l[i][j] = if x[i] == y[j] { l[i + 1][j + 1] + 1 } else { l[i + 1][j].max(l[i][j + 1]) };
        }
    }
    let (mut i, mut j, mut runs, mut in_run) = (0, 0, 0, false);
    while i < x.len() || j < y.len() {
        if i < x.len() && j < y.len() && x[i] == y[j] {
            (i, j, in_run) = (i + 1, j + 1, false);
            continue;
        }
        if j < y.len() && (i >= x.len() || l[i][j + 1] >= l[i + 1][j]) { j += 1 } else { i += 1 }
        runs += u64::from(!in_run);
        in_run = true;
    }
    runs
}

fn stats_path(folder: &Path) -> PathBuf {
    folder.join("stats.json")
}

/// The first time, the totals are built from every entry kept so far; after that, each dictation adds to them.
fn add_to_stats(folder: &Path, entry: &Entry) {
    let path = stats_path(folder);
    let mut stats = fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Stats>(&b).ok());
    match &mut stats {
        Some(s) => s.add(entry),
        None => stats = Some(backfill(folder)), // includes `entry`, already on disk
    }
    if let Ok(bytes) = serde_json::to_vec(&stats) {
        let _ = fs::write(path, bytes);
    }
}

fn backfill(folder: &Path) -> Stats {
    let mut stats = Stats::default();
    for e in entries(folder, usize::MAX) {
        stats.add(&e);
    }
    stats
}

/// The lifetime numbers, for Insights.
pub fn stats(folder: &Path) -> Stats {
    match fs::read(stats_path(folder)).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
        Some(s) => s,
        None => {
            let s = backfill(folder);
            if !s.days.is_empty() {
                let _ = serde_json::to_vec(&s).map(|b| fs::write(stats_path(folder), b));
            }
            s
        }
    }
}

/// The newest entries, newest first. A file that cannot be read is skipped.
pub fn list(folder: &Path) -> Vec<Entry> {
    entries(folder, LISTED)
}

fn entries(folder: &Path, limit: usize) -> Vec<Entry> {
    let Ok(dir) = fs::read_dir(folder) else { return Vec::new() };
    let mut ids: Vec<String> = dir
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().to_str()?.strip_suffix(".json").map(str::to_string))
        .filter(|id| is_id(id))
        .collect();
    ids.sort_unstable_by(|a, b| b.cmp(a));
    ids.truncate(limit);
    ids.iter()
        .filter_map(|id| {
            let mut entry: Entry = serde_json::from_slice(&fs::read(folder.join(format!("{id}.json"))).ok()?).ok()?;
            entry.id.clone_from(id);
            entry.has_audio = folder.join(format!("{id}.wav")).is_file();
            Some(entry)
        })
        .collect()
}

/// The recording of one entry, as a WAV file.
pub fn audio(folder: &Path, id: &str) -> Result<Vec<u8>, String> {
    if !is_id(id) {
        return Err("That is not a recording.".into());
    }
    fs::read(folder.join(format!("{id}.wav"))).map_err(|_| "The recording is not there any more.".to_string())
}

/// Forget one dictation: its recording and its text.
pub fn delete(folder: &Path, id: &str) -> Result<(), String> {
    if !is_id(id) {
        return Err("That is not a recording.".into());
    }
    for ext in ["wav", "json"] {
        match fs::remove_file(folder.join(format!("{id}.{ext}"))) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
            _ => {}
        }
    }
    Ok(())
}

/// Forget everything: every recording and text, and the exported training set. Other files are left alone.
pub fn delete_all(folder: &Path) -> Result<(), String> {
    let Ok(dir) = fs::read_dir(folder) else { return Ok(()) };
    for file in dir.filter_map(Result::ok).map(|e| e.path()) {
        let kept_id = file.file_stem().and_then(|s| s.to_str()).is_some_and(is_id)
            && matches!(file.extension().and_then(|e| e.to_str()), Some("wav" | "json"));
        if kept_id {
            fs::remove_file(&file).map_err(|e| e.to_string())?;
        }
    }
    match fs::remove_dir_all(folder.join("dataset")) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// What the history takes on disk: dictations kept, recordings among them, and all the bytes
/// (recordings, texts and any old `dataset` folder).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Usage {
    pub entries: usize,
    pub recordings: usize,
    pub bytes: u64,
}

fn dir_bytes(dir: &Path) -> u64 {
    fs::read_dir(dir).map_or(0, |d| d.filter_map(Result::ok).filter_map(|e| e.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum())
}

pub fn usage(folder: &Path) -> Usage {
    let mut u = Usage { bytes: dir_bytes(&folder.join("dataset")), ..Usage::default() };
    for (_, path, ext) in history_files(folder) {
        u.bytes += fs::metadata(&path).map_or(0, |m| m.len());
        if ext == "wav" { u.recordings += 1 } else { u.entries += 1 }
    }
    u
}

/// Every `<id>.wav` / `<id>.json` of the history as `(id, path, extension)`.
fn history_files(folder: &Path) -> impl Iterator<Item = (String, PathBuf, &'static str)> {
    fs::read_dir(folder).into_iter().flatten().filter_map(Result::ok).filter_map(|e| {
        let path = e.path();
        let id = path.file_stem()?.to_str()?.to_string();
        let ext = match path.extension()?.to_str()? { "wav" => "wav", "json" => "json", _ => return None };
        is_id(&id).then_some((id, path, ext))
    })
}

/// The automatic clean-up: forget the recordings of dictations `days` days old or older (the texts
/// stay); `0` keeps them for ever. Cheap enough to run every hour.
pub fn sweep(folder: &Path, unix: i64, offset_secs: i32, days: u32) {
    if days == 0 {
        return;
    }
    let (time, _) = stamp(unix - i64::from(days) * 86_400, offset_secs);
    let _ = clear_range(folder, None, Some(&time[..10]), true, false);
}

fn is_day(d: &str) -> bool {
    d.len() == 10 && d.chars().all(|c| c.is_ascii_digit() || c == '-')
}

/// Free space: forget the dictations of the days `from..=to` (`YYYY-MM-DD`, either end open), their
/// recordings only (`audio_only`: the texts stay) or recordings and texts. With neither end set, an old
/// `dataset` folder goes too. `dry_run` only counts. Returns `(dictations, bytes freed)`.
pub fn clear_range(folder: &Path, from: Option<&str>, to: Option<&str>, audio_only: bool, dry_run: bool) -> Result<(usize, u64), String> {
    if from.into_iter().chain(to).any(|d| !is_day(d)) {
        return Err("That is not a date.".into());
    }
    let (mut n, mut bytes) = (0, 0);
    for (id, path, ext) in history_files(folder) {
        let day = &id[..id.len().min(10)];
        if from.is_some_and(|f| day < f) || to.is_some_and(|t| day > t) || (audio_only && ext == "json") {
            continue;
        }
        bytes += fs::metadata(&path).map_or(0, |m| m.len());
        if ext == (if audio_only { "wav" } else { "json" }) {
            n += 1;
        }
        if !dry_run {
            fs::remove_file(&path).map_err(|e| e.to_string())?;
        }
    }
    let dataset = folder.join("dataset");
    if from.is_none() && to.is_none() && dataset.is_dir() {
        bytes += dir_bytes(&dataset);
        if !dry_run {
            fs::remove_dir_all(&dataset).map_err(|e| e.to_string())?;
        }
    }
    Ok((n, bytes))
}

/// An id is only digits, `-` and `_`: the page cannot name a path outside the folder.
fn is_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 32 && id.chars().all(|c| c.is_ascii_digit() || matches!(c, '-' | '_'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_dictation_is_listed_newest_first_and_its_recording_can_be_read() {
        let folder = std::env::temp_dir().join(format!("oasis-history-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let clip = AudioClip { samples: vec![0.1; 1600], sample_rate: 16_000 };
        save(&folder, 1_700_000_000, 0, "Default", " raw words ", "Typed words.", Some(&clip)).unwrap();
        save(&folder, 1_700_000_100, 0, "Exact", "no audio", "No audio", None).unwrap();

        let all = list(&folder);
        assert_eq!(all.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["2023-11-14_22-15-00", "2023-11-14_22-13-20"]);
        assert_eq!((all[1].raw.as_str(), all[1].text.as_str(), all[1].audio_ms, all[1].has_audio), ("raw words", "Typed words.", 100, true));
        assert!(!all[0].has_audio);
        assert_eq!(&audio(&folder, "2023-11-14_22-13-20").unwrap()[..4], b"RIFF");
        assert!(audio(&folder, "2023-11-14_22-15-00").is_err(), "no recording was kept");
        assert!(folder.join("README.txt").is_file());

        let u = usage(&folder);
        assert_eq!((u.entries, u.recordings), (2, 1));
        assert!(u.bytes > 3200, "the recording counts");

        delete(&folder, "2023-11-14_22-13-20").unwrap();
        assert_eq!(list(&folder).len(), 1);
        assert!(audio(&folder, "2023-11-14_22-13-20").is_err());
        assert!(delete(&folder, "../x").is_err());
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn clearing_a_range_counts_first_and_can_keep_the_texts() {
        let folder = std::env::temp_dir().join(format!("oasis-history-range-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let clip = AudioClip { samples: vec![0.1; 1600], sample_rate: 16_000 };
        for day in 0..3 {
            save(&folder, 1_700_000_000 + day * 86_400, 0, "Default", "r", "t", Some(&clip)).unwrap(); // 11-14, 11-15, 11-16
        }
        assert_eq!(stats(&folder).days.len(), 3);
        let before = usage(&folder);
        let (n, bytes) = clear_range(&folder, None, Some("2023-11-15"), true, true).unwrap();
        assert_eq!((n, usage(&folder)), (2, before), "a dry run changes nothing");
        assert!(bytes > 6400);

        assert_eq!(clear_range(&folder, None, Some("2023-11-15"), true, false).unwrap().0, 2);
        let list = list(&folder);
        assert_eq!((list.len(), list.iter().filter(|e| e.has_audio).count()), (3, 1), "texts stay, two recordings gone");

        let day = |n: i64| 1_700_000_000 + n * 86_400; // the 14th + n
        sweep(&folder, day(9), 0, 0);
        sweep(&folder, day(2), 0, 1);
        assert_eq!(usage(&folder).recordings, 1, "never, and the 16th is still within a day");
        sweep(&folder, day(3), 0, 1);
        assert_eq!(usage(&folder).recordings, 0, "the 16th is a day old on the 17th");

        assert_eq!(clear_range(&folder, Some("2023-11-15"), None, false, false).unwrap().0, 2);
        assert_eq!(usage(&folder).entries, 1, "texts of the 15th and 16th are gone");
        let kept = stats(&folder);
        assert_eq!((kept.days.len(), kept.days.values().map(|d| d.words).sum::<u64>(), kept.days.values().map(|d| d.fixes).sum::<u64>()), (3, 3, 3), "the totals outlive the texts");
        delete_all(&folder).unwrap();
        assert_eq!(stats(&folder).days.len(), 3, "even after everything is deleted");
        assert!(clear_range(&folder, Some("../x"), None, false, true).is_err());
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_fix_is_a_run_of_changed_words() {
        assert_eq!(fixes("same words", "same words"), 0);
        assert_eq!(fixes("so um I think", "So I think"), 1);
        assert_eq!(fixes("one two three four five", "one 2 three 4 five"), 2);
    }

    #[test]
    fn the_page_cannot_name_a_path_outside_the_folder() {
        for id in ["", "..", "../secrets", "a\\b", "2023-11-14_22-13-20.wav", &"1".repeat(40)] {
            assert!(audio(Path::new("."), id).is_err(), "{id}");
        }
    }
}
