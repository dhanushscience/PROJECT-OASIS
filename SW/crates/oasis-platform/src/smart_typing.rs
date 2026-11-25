//! Smart typing: text is pasted (clipboard + Ctrl+V), then checked in the focused field. An app
//! that ignored the paste gets the text typed key by key instead, and an app that ignores it twice
//! in a row is typed into directly from then on. Nothing to set up: what works is learned per
//! program and kept in `typing_methods.json` (program names and counts only, never any text).
//!
//! The decision is pure; the clipboard, keys and field reader sit behind [`Typist`].

use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// How long the field may take to answer before the paste; no answer means "do as before".
pub const READ_BEFORE: Duration = Duration::from_millis(150);
/// The most a paste waits to show up in the field (stops at the first change).
// 800 ms, not 400: an app that shows a paste late must not get the text twice. It only costs time when the paste was ignored.
pub const VERIFY_LIMIT: Duration = Duration::from_millis(800);
const POLL_STEP: Duration = Duration::from_millis(15);
const READ_AFTER: Duration = Duration::from_millis(100);
/// Programs remembered; the least recently used goes first.
pub const MAX_APPS: usize = 200;
/// Ignored pastes in a row before an app is typed into directly.
const FAILS_TO_SWITCH: u32 = 2;

/// How long after Ctrl+V the user's own clipboard text is put back when the paste could not be
/// seen. Apps read the clipboard when they handle the key; slow ones (Electron, remote desktops)
/// take a few hundred milliseconds.
pub const RESTORE_AFTER: Duration = Duration::from_millis(600);
/// When the clipboard held more than text (an image, files) and the paste could not be seen, it is
/// put back much later: a slow app (WhatsApp) that reads the clipboard after the restore would paste
/// the IMAGE into the chat, which is worse than a late restore. Reported 2026-11-24.
pub const RESTORE_RICH_AFTER: Duration = Duration::from_secs(5);
/// The field showed the pasted text, so the app has read the clipboard: a short grace is enough.
pub const RESTORE_SEEN_AFTER: Duration = Duration::from_millis(150);

/// How long to wait before putting back a clipboard that held `formats` (Windows format numbers).
pub fn restore_delay(formats: &[u32]) -> Duration {
    // CF_TEXT, CF_OEMTEXT, CF_UNICODETEXT, CF_LOCALE: plain text and its language tag.
    if formats.iter().all(|f| matches!(f, 1 | 7 | 13 | 16)) { RESTORE_AFTER } else { RESTORE_RICH_AFTER }
}

/// When to put the user's clipboard back: soon once the field showed the paste, else the guess.
pub fn restore_wait(seen: bool, formats: &[u32]) -> Duration {
    if seen { RESTORE_SEEN_AFTER } else { restore_delay(formats) }
}

/// What the platform does for smart typing.
pub trait Typist {
    /// The whole text of the focused field; `None` for a password box, an unreadable field or no
    /// answer within `timeout`.
    fn field_text(&mut self, timeout: Duration) -> Option<String>;
    /// Today's paste: clipboard, Ctrl+V. Returns whether it went out, and the formats of the user's
    /// clipboard now waiting for [`Typist::restore_clipboard`] (`None`: nothing to put back).
    fn paste(&mut self, text: &str) -> (bool, Option<Vec<u32>>);
    /// Puts the clipboard taken by the last paste back after `after`, without blocking, and only
    /// if nothing else was copied meanwhile.
    fn restore_clipboard(&mut self, after: Duration);
    /// Types the text key by key; the clipboard is not touched.
    fn type_keys(&mut self, text: &str) -> bool;
    fn wait(&mut self, duration: Duration);
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AppRecord {
    app: String,
    fails: u32,
    direct: bool,
}

/// Per program: how many pastes in a row it ignored, and whether it is typed into directly.
/// Most recently used last.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TypingMemory {
    apps: Vec<AppRecord>,
    changed: bool,
}

impl TypingMemory {
    /// A missing or damaged file starts empty.
    pub fn load(path: &Path) -> TypingMemory {
        let apps = std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| v.get("apps").and_then(Value::as_array).cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(|a| {
                Some(AppRecord {
                    app: a.get("app")?.as_str()?.to_string(),
                    fails: a.get("fails").and_then(Value::as_u64).unwrap_or(0).min(100) as u32,
                    direct: a.get("direct").and_then(Value::as_bool).unwrap_or(false),
                })
            })
            .filter(|a| !a.app.is_empty())
            .collect::<Vec<_>>();
        let skip = apps.len().saturating_sub(MAX_APPS);
        TypingMemory { apps: apps.into_iter().skip(skip).collect(), changed: false }
    }

    /// Writes the file if anything changed.
    pub fn save(&mut self, path: &Path) -> std::io::Result<()> {
        if !self.changed {
            return Ok(());
        }
        let apps: Vec<Value> = self.apps.iter().map(|a| json!({ "app": a.app, "fails": a.fails, "direct": a.direct })).collect();
        let text = serde_json::to_string_pretty(&json!({ "apps": apps })).expect("JSON always serialises");
        crate::atomic_file::write_utf8(path, &text)?;
        self.changed = false;
        Ok(())
    }

    /// The apps typed into directly, with how many pastes they ignored (most recent first).
    pub fn direct_apps(&self) -> Vec<(String, u32)> {
        self.apps.iter().rev().filter(|a| a.direct).map(|a| (a.app.clone(), a.fails)).collect()
    }

    /// Forgets one app (back to pasting). True if it was known.
    pub fn forget(&mut self, app: &str) -> bool {
        let Some(i) = self.find(app) else { return false };
        self.apps.remove(i);
        self.changed = true;
        true
    }

    /// Forgets every app.
    pub fn forget_all(&mut self) {
        self.changed = !self.apps.is_empty();
        self.apps.clear();
    }

    pub fn is_direct(&self, app: &str) -> bool {
        self.find(app).is_some_and(|i| self.apps[i].direct)
    }

    fn find(&self, app: &str) -> Option<usize> {
        self.apps.iter().position(|a| a.app.eq_ignore_ascii_case(app))
    }

    /// The app's record, moved to the end (most recent); created if new. `None` for no name.
    fn record(&mut self, app: &str) -> Option<&mut AppRecord> {
        if app.trim().is_empty() {
            return None;
        }
        let record = match self.find(app) {
            Some(i) => self.apps.remove(i),
            None => AppRecord { app: app.trim().to_string(), fails: 0, direct: false },
        };
        self.apps.push(record);
        if self.apps.len() > MAX_APPS {
            self.apps.remove(0);
        }
        self.changed = true;
        self.apps.last_mut()
    }

    /// A verified success of either method.
    fn succeeded(&mut self, app: &str) {
        if self.find(app).is_some_and(|i| self.apps[i].fails > 0) {
            if let Some(r) = self.record(app) {
                r.fails = 0;
            }
        }
    }

    /// The app ignored a paste. True when this switched it to direct typing.
    fn paste_ignored(&mut self, app: &str) -> bool {
        let Some(r) = self.record(app) else { return false };
        r.fails += 1;
        if r.fails >= FAILS_TO_SWITCH && !r.direct {
            r.direct = true;
            return true;
        }
        false
    }

    /// Direct typing had no effect: back to pasting for this app.
    fn direct_ignored(&mut self, app: &str) {
        if let Some(r) = self.record(app) {
            (r.direct, r.fails) = (false, 0);
        }
    }
}

/// Typed text is one line: a typed Enter would send a chat message, so every line break becomes
/// a single space.
pub fn one_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_break = false;
    for c in text.chars() {
        // "end.\n\nNext" and "end. \n Next" both become "end. Next".
        if c == '\r' || c == '\n' {
            if !out.ends_with(' ') {
                out.push(' ');
            }
            in_break = true;
        } else if !(in_break && c == ' ') {
            out.push(c);
            in_break = false;
        }
    }
    out
}

/// What the field did after the text was sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Check {
    /// Its text changed: the app took it.
    Changed,
    /// It could no longer be read. Counts as taken (typing again could put the text in twice), but
    /// nothing was seen, so the clipboard waits as long as before.
    Unreadable,
    /// No change within [`VERIFY_LIMIT`].
    Same,
}

/// Polls the field for a change from `before`, up to [`VERIFY_LIMIT`].
fn check_field(typist: &mut dyn Typist, before: &str) -> Check {
    let started = Instant::now();
    for _ in 0..VERIFY_LIMIT.as_millis() / POLL_STEP.as_millis() {
        typist.wait(POLL_STEP);
        match typist.field_text(READ_AFTER) {
            None => return Check::Unreadable,
            Some(now) if now != before => return Check::Changed,
            Some(_) => {}
        }
        if started.elapsed() >= VERIFY_LIMIT {
            break;
        }
    }
    Check::Same
}

/// Puts back the clipboard a paste took (`held`), soon if the field showed the paste.
fn restore(typist: &mut dyn Typist, held: Option<Vec<u32>>, seen: bool) {
    if let Some(formats) = held {
        typist.restore_clipboard(restore_wait(seen, &formats));
    }
}

/// The paste with nothing to check it by: the clipboard comes back after the usual guess.
fn unchecked_paste(typist: &mut dyn Typist, text: &str) -> bool {
    let (pasted, held) = typist.paste(text);
    restore(typist, held, false);
    pasted
}

/// Puts `text` where the cursor is in `app` (the foreground program's name). `smart` off, or a
/// field that cannot be read (a password box among them), is exactly the plain paste: nothing is
/// checked and nothing waits. `log` gets one line per fallback or switch, never the text.
pub fn enter_text(
    typist: &mut dyn Typist,
    memory: &mut TypingMemory,
    app: &str,
    text: &str,
    smart: bool,
    log: &mut dyn FnMut(&str),
) -> bool {
    if !smart {
        return unchecked_paste(typist, text);
    }
    let Some(before) = typist.field_text(READ_BEFORE) else {
        return unchecked_paste(typist, text);
    };
    let name = if app.trim().is_empty() { "this app" } else { app };
    if memory.is_direct(app) {
        let typed = typist.type_keys(&one_line(text));
        if check_field(typist, &before) != Check::Same {
            memory.succeeded(app);
            return typed;
        }
        memory.direct_ignored(app);
        log(&format!("Smart typing: {name} did not take direct typing, pasting instead (back to paste mode)"));
        return unchecked_paste(typist, text);
    }
    let (pasted, held) = typist.paste(text);
    let check = check_field(typist, &before);
    restore(typist, held, check == Check::Changed);
    if check != Check::Same {
        memory.succeeded(app);
        return pasted;
    }
    let switched = memory.paste_ignored(app);
    let note = if switched { " (2nd time: direct typing from now on)" } else { "" };
    log(&format!("Smart typing: {name} ignored the paste, typed instead{note}"));
    typist.type_keys(&one_line(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A field that holds text; `takes_paste` / `takes_keys` say what the app accepts.
    struct Fake {
        field: Option<String>,
        takes_paste: bool,
        takes_keys: bool,
        reads: usize,
        waited: Duration,
        pasted: Vec<String>,
        typed: Vec<String>,
        /// The formats on the user's clipboard (`None`: nothing to put back).
        clipboard: Option<Vec<u32>>,
        /// The waits asked for before the clipboard is put back.
        restores: Vec<Duration>,
    }

    fn fake(field: Option<&str>, takes_paste: bool, takes_keys: bool) -> Fake {
        Fake {
            field: field.map(str::to_string),
            takes_paste,
            takes_keys,
            reads: 0,
            waited: Duration::ZERO,
            pasted: vec![],
            typed: vec![],
            clipboard: Some(vec![13]),
            restores: vec![],
        }
    }

    impl Typist for Fake {
        fn field_text(&mut self, _: Duration) -> Option<String> {
            self.reads += 1;
            self.field.clone()
        }
        fn paste(&mut self, text: &str) -> (bool, Option<Vec<u32>>) {
            self.pasted.push(text.into());
            if self.takes_paste {
                if let Some(f) = &mut self.field {
                    f.push_str(text);
                }
            }
            (true, self.clipboard.clone())
        }
        fn restore_clipboard(&mut self, after: Duration) {
            self.restores.push(after);
        }
        fn type_keys(&mut self, text: &str) -> bool {
            self.typed.push(text.into());
            if self.takes_keys {
                if let Some(f) = &mut self.field {
                    f.push_str(text);
                }
            }
            true
        }
        fn wait(&mut self, d: Duration) {
            self.waited += d;
        }
    }

    fn run(t: &mut Fake, m: &mut TypingMemory, smart: bool) -> Vec<String> {
        let mut lines = vec![];
        assert!(enter_text(t, m, "Slow.exe", "hi\nthere ", smart, &mut |l| lines.push(l.to_string())));
        lines
    }

    #[test]
    fn an_unreadable_field_is_pasted_with_no_check_and_no_wait() {
        let (mut t, mut m) = (fake(None, false, true), TypingMemory::default());
        assert!(run(&mut t, &mut m, true).is_empty());
        assert_eq!((t.pasted.len(), t.typed.len(), t.reads, t.waited), (1, 0, 1, Duration::ZERO));
        assert_eq!(m, TypingMemory::default());
    }

    #[test]
    fn a_paste_that_shows_up_is_done_at_the_first_check() {
        let (mut t, mut m) = (fake(Some("a"), true, true), TypingMemory::default());
        assert!(run(&mut t, &mut m, true).is_empty());
        assert_eq!((t.pasted.len(), t.typed.len(), t.waited), (1, 0, POLL_STEP));
    }

    #[test]
    fn an_ignored_paste_is_typed_on_one_line_and_twice_switches_the_app() {
        let (mut t, mut m) = (fake(Some("a"), false, true), TypingMemory::default());
        let lines = run(&mut t, &mut m, true);
        assert_eq!(t.typed, vec!["hi there ".to_string()]);
        assert_eq!(lines, vec!["Smart typing: Slow.exe ignored the paste, typed instead".to_string()]);
        assert!(!lines[0].contains("hi"));
        assert!(!m.is_direct("slow.exe"));
        let lines = run(&mut t, &mut m, true);
        assert!(lines[0].ends_with("(2nd time: direct typing from now on)"));
        assert!(m.is_direct("slow.exe"));
        // Direct from now on: no clipboard at all.
        let pastes = t.pasted.len();
        assert!(run(&mut t, &mut m, true).is_empty());
        assert_eq!(t.pasted.len(), pastes);
    }

    #[test]
    fn a_working_paste_resets_the_count() {
        let (mut t, mut m) = (fake(Some("a"), false, true), TypingMemory::default());
        run(&mut t, &mut m, true);
        t.takes_paste = true;
        run(&mut t, &mut m, true);
        t.takes_paste = false;
        let lines = run(&mut t, &mut m, true);
        assert!(!lines[0].contains("2nd time"));
        assert!(!m.is_direct("Slow.exe"));
    }

    #[test]
    fn direct_typing_with_no_effect_goes_back_to_paste() {
        let (mut t, mut m) = (fake(Some("a"), true, false), TypingMemory::default());
        m.record("Slow.exe").unwrap().direct = true;
        let lines = run(&mut t, &mut m, true);
        assert_eq!((t.typed.len(), t.pasted.len()), (1, 1));
        assert!(lines[0].contains("back to paste mode"));
        assert!(!m.is_direct("Slow.exe"));
    }

    #[test]
    fn a_password_box_is_never_typed_into() {
        // The field reader gives no text for a password box; even an app switched to direct
        // typing only gets today's paste there.
        let (mut t, mut m) = (fake(None, false, true), TypingMemory::default());
        m.record("Slow.exe").unwrap().direct = true;
        run(&mut t, &mut m, true);
        assert!(t.typed.is_empty());
    }

    #[test]
    fn smart_typing_off_is_the_plain_paste() {
        let (mut t, mut m) = (fake(Some("a"), false, true), TypingMemory::default());
        assert!(run(&mut t, &mut m, false).is_empty());
        assert_eq!((t.pasted.len(), t.typed.len(), t.reads), (1, 0, 0));
    }

    #[test]
    fn a_paste_seen_in_the_field_gives_the_clipboard_back_after_a_short_grace() {
        let (mut t, mut m) = (fake(Some("a"), true, true), TypingMemory::default());
        t.clipboard = Some(vec![13, 8]); // an image: still soon, the app has read the clipboard
        run(&mut t, &mut m, true);
        assert_eq!(t.restores, vec![RESTORE_SEEN_AFTER]);
    }

    #[test]
    fn an_unreadable_field_or_smart_typing_off_keeps_the_usual_wait() {
        let (mut t, mut m) = (fake(None, true, true), TypingMemory::default());
        t.clipboard = Some(vec![13, 8]);
        run(&mut t, &mut m, true);
        run(&mut t, &mut m, false);
        t.clipboard = Some(vec![13]);
        run(&mut t, &mut m, true);
        assert_eq!(t.restores, vec![RESTORE_RICH_AFTER, RESTORE_RICH_AFTER, RESTORE_AFTER]);
    }

    #[test]
    fn an_ignored_paste_keeps_the_usual_wait() {
        let (mut t, mut m) = (fake(Some("a"), false, true), TypingMemory::default());
        t.clipboard = Some(vec![15]);
        run(&mut t, &mut m, true);
        assert_eq!(t.restores, vec![RESTORE_RICH_AFTER]);
    }

    #[test]
    fn direct_typing_or_an_empty_clipboard_restores_nothing() {
        let (mut t, mut m) = (fake(Some("a"), false, true), TypingMemory::default());
        m.record("Slow.exe").unwrap().direct = true;
        run(&mut t, &mut m, true);
        assert!(t.pasted.is_empty() && t.restores.is_empty());
        let (mut t, mut m) = (fake(Some("a"), true, true), TypingMemory::default());
        t.clipboard = None;
        run(&mut t, &mut m, true);
        assert!(t.restores.is_empty());
    }

    #[test]
    fn line_breaks_become_single_spaces() {
        assert_eq!(one_line("a\nb"), "a b");
        assert_eq!(one_line("a.\r\n\r\nb"), "a. b");
        assert_eq!(one_line("a. \nb"), "a. b");
        assert_eq!(one_line("a  b"), "a  b");
    }

    #[test]
    fn the_memory_round_trips_keeps_no_text_and_a_damaged_file_starts_empty() {
        let dir = std::env::temp_dir().join(format!("oasis-typing-{}", std::process::id()));
        let path = dir.join("typing_methods.json");
        let (mut t, mut m) = (fake(Some("a"), false, true), TypingMemory::default());
        run(&mut t, &mut m, true);
        run(&mut t, &mut m, true);
        m.save(&path).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(!saved.contains("hi") && saved.contains("Slow.exe"));
        assert!(TypingMemory::load(&path).is_direct("Slow.exe"));
        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(TypingMemory::load(&path), TypingMemory::default());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn direct_apps_are_listed_and_can_be_forgotten() {
        let path = std::env::temp_dir().join(format!("oasis-typing-forget-{}.json", std::process::id()));
        let mut m = TypingMemory::default();
        m.paste_ignored("a.exe");
        m.paste_ignored("b.exe");
        m.paste_ignored("b.exe");
        m.paste_ignored("c.exe");
        m.paste_ignored("c.exe");
        assert_eq!(m.direct_apps(), vec![("c.exe".to_string(), 2), ("b.exe".to_string(), 2)]);
        assert!(m.forget("C.EXE") && !m.forget("zzz.exe"));
        m.save(&path).unwrap();
        assert_eq!(TypingMemory::load(&path).direct_apps(), vec![("b.exe".to_string(), 2)]);
        let mut m = TypingMemory::load(&path);
        m.forget_all();
        m.save(&path).unwrap();
        assert!(TypingMemory::load(&path).direct_apps().is_empty());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn at_most_max_apps_are_kept() {
        let mut m = TypingMemory::default();
        for i in 0..=MAX_APPS {
            m.paste_ignored(&format!("app{i}.exe"));
        }
        assert_eq!(m.apps.len(), MAX_APPS);
        assert!(m.find("app0.exe").is_none());
    }
}
