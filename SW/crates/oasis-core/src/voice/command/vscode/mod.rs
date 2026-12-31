//! Spoken commands for VS Code, used only while VS Code is in front. The commands are the lines of
//! `commands.txt`; [`table`] reads them; this turns a hit into the action to run.
//!
//! The commands run inside VS Code, through the OASIS extension (`SW/extensions/oasis-vscode`). Without
//! it, those with a keyboard shortcut press that instead.

pub mod live;
mod table;

use crate::actions::{ActionKind, ActionStep, ButtonAction};

pub use table::{find, Does, Hit};

/// Whether `process` (a program name, with or without `.exe`) is VS Code.
pub fn is_vscode(process: &str) -> bool {
    let name = process.trim().to_lowercase();
    matches!(name.strip_suffix(".exe").unwrap_or(&name), "code" | "code - insiders")
}

/// The action for a hit. `connected`: the extension answers. `None`: it needs the extension.
pub fn action(hit: &Hit, said: &str, connected: bool) -> Option<ButtonAction> {
    match &hit.does {
        Does::Run { steps, .. } if connected && !steps.is_empty() => {
            let mut parts: Vec<ActionStep> = Vec::new();
            let mut asked: Vec<String> = Vec::new();
            let send = |asked: &mut Vec<String>, parts: &mut Vec<ActionStep>| {
                if !asked.is_empty() {
                    parts.push(step(ActionKind::EditorCommand, &format!("[{}]", asked.join(","))));
                    asked.clear();
                }
            };
            for (id, input) in steps {
                match id.as_str() {
                    // Into the box the command before it opened, which has the focus.
                    "paste:" | "paste+enter:" => {
                        send(&mut asked, &mut parts);
                        parts.extend([step(ActionKind::Delay, "400"), step(ActionKind::PasteText, input)]);
                        if id == "paste+enter:" {
                            parts.extend([step(ActionKind::Delay, "300"), step(ActionKind::Shortcut, "Enter")]);
                        }
                    }
                    _ if input.is_empty() => asked.push(format!("{{\"id\":\"{id}\"}}")),
                    _ => asked.push(format!("{{\"id\":\"{id}\",\"args\":{input}}}")),
                }
            }
            send(&mut asked, &mut parts);
            Some(match parts.as_slice() {
                [one] => ButtonAction { kind: one.kind.clone(), value: one.value.clone(), steps: Vec::new() },
                _ => automation(parts),
            })
        }
        Does::Run { keys, .. } if !keys.is_empty() => Some(press(keys)),
        // "save", "go back", "zoom in" are spoken keys in every app.
        Does::Run { .. } => super::edit::lookup(&super::text::normalize(said)).map(|(action, _)| action),
        Does::Type(text) => Some(automation(vec![step(ActionKind::PasteText, text), step(ActionKind::Delay, "200"), step(ActionKind::Shortcut, "Enter")])),
        Does::Say(_) => None,
    }
}

fn press(keys: &[String]) -> ButtonAction {
    match keys {
        [one] => ButtonAction { kind: ActionKind::Shortcut.as_str().into(), value: one.clone(), steps: Vec::new() },
        _ => automation(keys.iter().map(|k| step(ActionKind::Shortcut, k)).collect()),
    }
}

fn step(kind: ActionKind, value: &str) -> ActionStep {
    ActionStep { kind: kind.as_str().into(), value: value.into(), ..Default::default() }
}

fn automation(steps: Vec<ActionStep>) -> ButtonAction {
    ButtonAction { kind: ActionKind::Automation.as_str().into(), value: String::new(), steps }
}

#[cfg(test)]
mod tests;
