# `oasis-core/src/voice/command/vscode/` — VS Code by voice

## Overview
**What:** everything OASIS can be told to do in VS Code. The list is [`commands.txt`](commands.txt); edit that file to add or change a command.

**When:** say it with VS Code in front. With any other program in front these phrases mean what they always did.

**How:** `find` matches what was said to a line; `action` makes the action. `handle_heard` in `oasis-engine` calls them before screen control and the ordinary router, then applies the approval setting. The commands run inside VS Code through the [OASIS extension](../../../../../../extensions/oasis-vscode/README.md). Without it, only lines with keys work.

## A phrase that is not in the list
`live.rs` compares it with the commands VS Code has at that moment, new extensions included. The extension sends them; `vscode_live` in `oasis-engine` does the steps.

1. Every title, and every fixed phrase in `commands.txt`, gets a score from 0 to 1. A rare word ("prettier") counts for more than a common one ("open").
2. One that is good and well ahead of the next runs.
3. Otherwise the local model picks from the best 8, when screen control's model is running. It counts only when it is sure.
4. Otherwise OASIS asks "Which one?" with up to 3 on the buttons. "The second one" and "cancel" work too.
5. If nothing is close, the phrase goes its normal way.

A control on screen with exactly that name, and an app, come first. A command whose title says delete, discard, push and the like always asks (`RISKY`). In a text box, only a phrase that starts with a verb and has no "and" or "then" counts. Each decision is a line of `screen-control.jsonl` with its scores.

## Add a command
1. Add a line to `commands.txt`, for example `show problems / open problems -> workbench.actions.view.problems`. To find an ID: in VS Code press Ctrl+K, Ctrl+S, right-click the command, Copy Command ID.
2. Run `cargo test -p oasis-core vscode`. It reads every line and fails on a mistake in one.
3. Build the app again: the list is built into it.

## Format

`phrase / other phrase -> command.id {input} ; next.command | Ctrl+K, Ctrl+O`

| Part | Meaning |
|---|---|
| `command.id {json}` | The VS Code command and its input. `;` runs several in order |
| `oasis.…` | A command of the extension's own ("change word 2 in line 4") |
| `\| Ctrl+K, Ctrl+O` | Keys pressed when the extension is not there. With keys only, always these |
| `type: /clear` | Types it in the box that has the focus, then Enter |
| `say: text` | Only shows the text |
| `paste: <words>`, `paste+enter: <words>` | Pastes into the box the command before it opened |
| `[confirm]` | Asks "are you sure?" every time |
| `[not while typing]` | Ignored in a text box, where the words are typed |
| `[search]` | A search in the file: ignored when a website or a browser is named ("search google for …") |

| Slot | Takes |
|---|---|
| `<n>`, `<m>` | A number, in digits or words |
| `<name>`, `<file>`, `<symbol>` | A few words: a name, a file, a name in code |
| `<find>` | Up to 5 words to look for; "the word" before them is left out |
| `<words>`, `<words2>`, `<text>` | Anything |

"The", "a", "an", "my" and "please" never matter. When several lines fit, the one with the most fixed words wins. "And" or "then" joins several commands.

## Files

| File | Contents |
|---|---|
| `commands.txt` | The commands |
| `table.rs` | Reads and matches `commands.txt` |
| `live.rs` | `shortlist`, `judge`: the commands VS Code has now |
| `mod.rs` | `is_vscode`, `find`, `action` |
| `tests.rs` | Tests |

## Invariants
- Only the whole phrase counts: "open the folder and read it" stays text.
- `[confirm]` is never remembered as approved.
- Pure: nothing is pressed or sent here.

## Known limits
- VS Code's own commands are matched by the words in their ID, so a menu's wording can differ ("convert to uppercase" is `transformToUppercase`). Add a line to `commands.txt` for one you use.
- Claude Code, Codex, Code Runner and Live Server commands need those extensions.
- The keys are the Windows defaults. A shortcut you changed in VS Code does what you changed it to.

## Side Effects
- None.

## Verification
- Run: `cargo test -p oasis-core vscode` (from `SW/`)
