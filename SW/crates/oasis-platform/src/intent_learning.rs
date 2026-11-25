//! Reads and writes `intent_learning.json` (what OASIS learned from "command or text?" answers,
//! `oasis_core::voice::command::learn`), signed like `profiles.json` so an outside edit cannot teach
//! OASIS to run something (`docs/VOICE_INTENT.md` §5.5).
//!
//! Stricter than the profile store: a missing, bad or unreadable signature, or a file that does not
//! parse, means starting from nothing learned. The file is never trusted and never "accepted".

use std::fs;
use std::io;

use oasis_core::voice::command::learn::Learned;

use crate::atomic_file;
use crate::paths::OasisPaths;
use crate::profile_store::SettingsIntegrity;

/// What was learned, or why the file was not used (then start from `Learned::default()`).
/// `Ok(default)` when there is no file yet. `integrity` must sign
/// [`OasisPaths::intent_learning_signature`].
pub fn load(paths: &OasisPaths, integrity: &dyn SettingsIntegrity) -> Result<Learned, String> {
    let text = match fs::read_to_string(paths.intent_learning()) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Learned::default()),
        Err(e) => return Err(format!("intent_learning.json could not be read: {e}")),
    };
    // The signer already rejects a missing signature on non-empty text; an empty file needs one too.
    if !paths.intent_learning_signature().exists() || !integrity.verify(&text) {
        return Err("intent_learning.json was changed outside OASIS; starting fresh".into());
    }
    serde_json::from_str(&text).map_err(|e| format!("intent_learning.json is damaged ({e}); starting fresh"))
}

/// Write atomically, then sign.
pub fn save(paths: &OasisPaths, integrity: &dyn SettingsIntegrity, learned: &Learned) -> io::Result<()> {
    let json = serde_json::to_string_pretty(learned).map_err(io::Error::other)?;
    atomic_file::write_utf8(&paths.intent_learning(), &json)?;
    integrity.sign(&json)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::integrity::{HmacSigner, KeyProvider};
    use oasis_core::voice::command::learn::{Context, Label, Signal};

    struct FixedKey;
    impl KeyProvider for FixedKey {
        fn key(&self) -> io::Result<Vec<u8>> {
            Ok((1..=32).collect())
        }
    }

    fn setup(name: &str) -> (OasisPaths, HmacSigner<FixedKey>) {
        let dir = std::env::temp_dir().join(format!("oasis-learning-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let paths = OasisPaths::with_roots(&dir, &dir);
        let signer = HmacSigner::new(paths.intent_learning_signature(), FixedKey);
        (paths, signer)
    }

    fn taught() -> Learned {
        let mut l = Learned::default();
        let x = [1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 3.0, 0.0];
        for _ in 0..2 {
            l.answer(Some("set volume to <N>"), Context::Chat, &x, Label::Command, Signal::Choice);
        }
        l
    }

    #[test]
    fn no_file_is_nothing_learned() {
        let (paths, signer) = setup("none");
        assert_eq!(load(&paths, &signer).unwrap(), Learned::default());
    }

    #[test]
    fn saved_learning_loads_back() {
        let (paths, signer) = setup("roundtrip");
        save(&paths, &signer, &taught()).unwrap();
        let loaded = load(&paths, &signer).unwrap();
        // shortcut: serde_json may round a float's last bit, so compare what matters.
        assert_eq!(loaded.entries(), taught().entries());
        assert_eq!(loaded.zone, taught().zone);
        let (a, b) = (loaded.weights_for(Context::Chat), taught().weights_for(Context::Chat));
        assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-12));
    }

    #[test]
    fn an_outside_edit_or_a_missing_signature_is_rejected() {
        let (paths, signer) = setup("tamper");
        save(&paths, &signer, &taught()).unwrap();
        let edited = fs::read_to_string(paths.intent_learning()).unwrap().replace("\"Command\"", "\"Text\"");
        fs::write(paths.intent_learning(), edited).unwrap();
        assert!(load(&paths, &signer).is_err());

        save(&paths, &signer, &taught()).unwrap();
        fs::remove_file(paths.intent_learning_signature()).unwrap();
        assert!(load(&paths, &signer).is_err(), "unsigned is not trusted");
    }

    #[test]
    fn a_damaged_file_is_rejected() {
        let (paths, signer) = setup("damaged");
        fs::write(paths.intent_learning(), "{ nope").unwrap();
        signer.sign("{ nope").unwrap();
        assert!(load(&paths, &signer).is_err());
    }
}
