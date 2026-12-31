// Opens a VS Code window of its own (own settings, none of your extensions) on a small project, runs
// vscode.test.js in it and closes it. `node test/run.js [path to Code.exe]`
const { spawnSync } = require('child_process');
const fs = require('fs');
const os = require('os');
const path = require('path');

const here = path.join(__dirname, '..');
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'oasis-vscode-'));
const project = path.join(tmp, 'project');
for (const f of ['crates/oasis-win/src/uia.rs', 'crates/oasis-win/Cargo.toml', 'crates/oasis-voice/src/mic.rs', 'crates/oasis-voice/Cargo.toml', 'crates/oasis-core/src/lib.rs']) {
  fs.mkdirSync(path.join(project, path.dirname(f)), { recursive: true });
  fs.writeFileSync(path.join(project, f), '');
}
fs.writeFileSync(path.join(project, 'main.c'), 'int main(void) {\n  int total = 0;\n  total += 1;\n  return total;\n}\n');
fs.mkdirSync(path.join(tmp, 'user', 'User'), { recursive: true });
fs.writeFileSync(path.join(tmp, 'user', 'User', 'settings.json'), JSON.stringify({ 'security.workspace.trust.enabled': false, 'workbench.startupEditor': 'none', 'telemetry.telemetryLevel': 'off', 'update.mode': 'none' }));
const env = { ...process.env, OASIS_VSCODE_DIR: path.join(tmp, 'link'), OASIS_RESULT: path.join(tmp, 'result.json'), OASIS_COMMANDS: path.join(here, '../../crates/oasis-core/src/voice/command/vscode/commands.txt') };
// Set when this runs from a VS Code terminal or extension; Code.exe would then start as plain Node.
for (const k of Object.keys(env)) if (/^(ELECTRON_|VSCODE_)/.test(k)) delete env[k];
const code = process.argv[2] || path.join(process.env.LOCALAPPDATA || '', 'Programs/Microsoft VS Code/Code.exe');
const args = [project, `--extensionDevelopmentPath=${here}`, `--extensionTestsPath=${path.join(__dirname, 'vscode.test.js')}`, `--user-data-dir=${path.join(tmp, 'user')}`, `--extensions-dir=${path.join(tmp, 'ext')}`, '--skip-welcome', '--skip-release-notes', '--disable-updates'];
const done = spawnSync(code, args, { env, encoding: 'utf8', timeout: 90000 });
const log = `${done.stdout}\n${done.stderr}`.split('\n').filter((l) => /assert|Error|expected|actual|^\s*[+-] |at .*test/i.test(l)).slice(0, 30).join('\n');
if (fs.existsSync(env.OASIS_RESULT)) {
  const { checked, missing } = JSON.parse(fs.readFileSync(env.OASIS_RESULT, 'utf8'));
  console.log(`vscode: ok. ${checked} commands checked; not in a VS Code without other extensions: ${missing.join(', ') || 'none'}`);
} else {
  console.log(`vscode: FAILED (exit ${done.status})\n${log}`);
}
try { fs.rmSync(tmp, { recursive: true, force: true }); } catch { console.log('left behind:', tmp); }
process.exit(done.status ?? 1);
