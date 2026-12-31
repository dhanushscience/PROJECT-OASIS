# `extensions/oasis-vscode/` — OASIS inside VS Code

## Overview
**What:** a small VS Code extension that runs the commands the OASIS desktop app asks for.

**Why:** most VS Code commands have no keyboard shortcut, and a folder is found by its real path here, not by looking for its name on the screen.

**What you can say** is in [`commands.txt`](../../crates/oasis-core/src/voice/command/vscode/commands.txt), not here.

## Install
From this folder:

```
npx @vscode/vsce package --allow-missing-repository --skip-license --no-rewrite-relative-links
code --install-extension oasis-vscode-0.3.0.vsix
```

Then reload each open VS Code window (`Developer: Reload Window`). Do both again after a change to this folder.

## Protocol
- Each window listens on `127.0.0.1`, on any free port, and writes `%APPDATA%\ProjectOASIS\vscode\<pid>-<8 hex>.json`: `{"port", "token", "focusedAt", "pid"}`. The file goes when the window closes.
- OASIS connects to the window that was in front last (`oasis-engine/src/vscode_link.rs`) and sends one line: `{"token": "…", "steps": [{"id": "command.id", "args": …}]}`.
- `{"token": "…", "list": true}` instead asks what there is to run: `{"ok": true, "commands": [["id", "title"], …]}`. VS Code's own commands have an empty title, because no extension can read it. Commands kept out of the Command Palette are left out.
- The answer is one line: `{"ok": true}` or `{"ok": false, "error": "why"}`. The steps run in order and stop at the first that fails.
- A built-in command that waits for the user (a picker) is left open after 1.5 s and counts as done.

## Files

| File | Contents |
|---|---|
| `extension.js` | The server, and `OWN`: the `oasis.*` commands VS Code has none for |
| `match.js` | Which file, folder or word a spoken name means ("OSS win" is `oasis-win`; "right" finds `write` in a file with no "right") |
| `test/match.test.js` | Names, without VS Code |
| `test/run.js`, `test/vscode.test.js` | The real thing, in a throwaway VS Code window with its own settings |

## `oasis.*` commands
`openFolder`, `openFile`, `newItem`, `goto`, `select`, `word`, `find`, `setLine`, `insert`, `terminal`, `rename`, `language`, `git`, `chatModel`.

## Invariants
- Only this computer can connect, and only with the token in the file. A wrong token closes the connection.
- A line or word that is not there changes nothing and says so.
- A new file or folder never replaces one that exists.

## Known limits
- A new file or folder goes in the top folder of the project.
- `node_modules`, `target`, `.git`, `.venv` and `__pycache__` are not searched. An empty folder is not found.

## Verification
- `node test/match.test.js`
- `node test/run.js` (opens a VS Code window for about 20 s)
