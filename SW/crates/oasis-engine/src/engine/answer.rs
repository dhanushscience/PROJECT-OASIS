//! The answers to the "not sure" question (`docs/VOICE_INTENT.md` §4.2, §5.4): each one is a labelled
//! example for the learner.

use oasis_core::voice::command::decide::Evidence;
use oasis_core::voice::command::learn::{Label, Learned, Signal};
use oasis_platform::{intent_examples, intent_learning};

use super::*;

/// What the answers taught, and the signer of its file.
pub(super) struct LearnStore {
    pub(super) learned: Learned,
    integrity: Option<Box<dyn SettingsIntegrity>>,
}

impl LearnStore {
    /// Read `intent_learning.json`. A missing, changed or damaged file starts from nothing learned.
    pub(super) fn load(paths: &OasisPaths, integrity: Option<Box<dyn SettingsIntegrity>>) -> LearnStore {
        let learned = match integrity.as_deref().map(|i| intent_learning::load(paths, i)) {
            Some(Ok(learned)) => learned,
            Some(Err(why)) => {
                SecurityLog::at(paths.security_log()).write(&format!("Voice learning: {why}"));
                Learned::default()
            }
            None => Learned::default(),
        };
        LearnStore { learned, integrity }
    }

    /// Write and sign the file (nothing without a signer). A failure is logged; learning goes on in memory.
    pub(super) fn save(&self, paths: &OasisPaths) {
        let Some(integrity) = self.integrity.as_deref() else { return };
        if let Err(e) = intent_learning::save(paths, integrity, &self.learned) {
            SecurityLog::at(paths.security_log()).write(&format!("Voice learning was not saved: {e}"));
        }
    }
}

/// What the user chose in the "not sure" question, or that it ran out of time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Choice {
    Run,
    Type,
    Copy,
    Cancel,
    Timeout,
}

impl Choice {
    /// The words on the pad button (overlay label and pill). `offered`: the command that came close.
    pub(super) fn label(self, offered: &str) -> String {
        match self {
            Choice::Run => format!("Run “{offered}”"),
            Choice::Type => "Type it".into(),
            Choice::Copy => "Copy it".into(),
            Choice::Cancel | Choice::Timeout => "Cancel".into(),
        }
    }
}

/// One answer: `heard` was said, `offered` is the command that came close (`None`: nothing matched),
/// `choice` what the user picked, `evidence` what the call was made on. Teaches the learner, saves
/// it, and (only with `share` on) keeps an anonymous example. Cancel and timeout teach nothing.
pub(super) fn on_answer(shared: &Shared, heard: &str, offered: Option<&str>, choice: Choice, evidence: Option<&Evidence>, share: bool) {
    let shown = offered.map_or_else(|| "nothing".to_string(), |label| format!("\"{label}\""));
    SecurityLog::at(shared.paths.security_log()).write(&format!("Voice not-sure answer: \"{heard}\" offered {shown} → {choice:?}"));
    let label = match choice {
        Choice::Run => Label::Command,
        Choice::Type | Choice::Copy => Label::Text,
        Choice::Cancel | Choice::Timeout => return,
    };
    let Some(e) = evidence else { return };
    // "Copy it" says "text, not here": it teaches the weights but is not remembered as "type it".
    let pattern = e.pattern.as_deref().filter(|_| choice != Choice::Copy);
    {
        let mut store = shared.learning();
        store.learned.answer(pattern, e.context, &e.features, label, Signal::Choice);
        if e.close_call {
            store.learned.zone.answered(e.command == (label == Label::Command));
        }
        store.save(&shared.paths);
    }
    if let Some(pattern) = e.pattern.as_deref() {
        let example = intent_examples::Example {
            pattern,
            features: e.features,
            context: e.context,
            predicted: if e.command { Label::Command } else { Label::Text },
            confidence: e.p_command,
            chosen: label,
            signal: Signal::Choice,
        };
        if let Err(err) = intent_examples::record(&shared.paths, share, &example) {
            SecurityLog::at(shared.paths.security_log()).write(&format!("Voice example was not kept: {err}"));
        }
    }
}
