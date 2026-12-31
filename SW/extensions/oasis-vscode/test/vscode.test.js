// Runs inside a throwaway VS Code window (test/run.js), against the extension as OASIS reaches it.
const assert = require('assert');
const vscode = require('vscode');
const net = require('net');
const fs = require('fs');
const path = require('path');

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

function ask(steps, change = {}) {
  const dir = process.env.OASIS_VSCODE_DIR;
  const file = fs.readdirSync(dir).find((f) => f.endsWith('.json'));
  const { port, token } = JSON.parse(fs.readFileSync(path.join(dir, file), 'utf8'));
  return new Promise((done) => {
    const socket = net.connect(port, '127.0.0.1', () => socket.write(JSON.stringify({ token, steps, ...change }) + '\n'));
    let text = '';
    socket.on('data', (d) => (text += d));
    socket.on('error', () => {});
    socket.on('close', () => done(text ? JSON.parse(text) : null));
  });
}
const does = async (id, args) => assert.deepStrictEqual(await ask([{ id, args }]), { ok: true }, `${id} ${JSON.stringify(args)}`);
const fails = async (id, args, why) => assert.match((await ask([{ id, args }])).error, why);

exports.run = async function run() {
  for (let i = 0; i < 50 && !fs.existsSync(process.env.OASIS_VSCODE_DIR); i++) await sleep(200);
  await sleep(500);
  const root = vscode.workspace.workspaceFolders[0].uri;
  const text = () => vscode.window.activeTextEditor.document.getText().replace(/\r/g, '').split('\n');

  assert.strictEqual(await ask([{ id: 'workbench.action.files.newUntitledFile' }], { token: 'wrong' }), null, 'no token, no answer');
  await fails('no.such.command', undefined, /has no no\.such\.command/);
  await fails('oasis.nope', undefined, /update it/);

  await does('oasis.openFile', { name: 'main dot c'.replace(' dot ', '.') });
  assert(vscode.window.activeTextEditor.document.fileName.endsWith('main.c'));
  await does('oasis.goto', { line: 3 });
  assert.strictEqual(vscode.window.activeTextEditor.selection.active.line, 2);
  await fails('oasis.goto', { line: 400 }, /no line 400/);
  await does('oasis.word', { line: 2, word: 'total', with: 'sum' });
  assert.strictEqual(text()[1], '  int sum = 0;');
  await fails('oasis.word', { line: 2, word: 'total', with: '' }, /not in line 2/);
  // A search from the cursor on, then around; the find box has it, so "next match" goes on.
  await does('oasis.goto', { line: 4 });
  await does('oasis.find', { text: 'Total' });
  const found = () => { const e = vscode.window.activeTextEditor; return [e.selection.start.line, e.document.getText(e.selection)]; };
  assert.deepStrictEqual(found(), [3, 'total']);
  await does('editor.action.nextMatchFindAction');
  assert.deepStrictEqual(found(), [2, 'total'], 'the next match, around the end');
  await does('oasis.find', { text: 'mane' });
  assert.deepStrictEqual(found(), [0, 'main'], 'by its sound');
  await fails('oasis.find', { text: 'database' }, /not in this file.*search everywhere/);
  await does('closeFindWidget');
  await does('oasis.setLine', { line: 2, text: 'int count = 1;' });
  assert.strictEqual(text()[1], '  int count = 1;', 'the indent stays');
  await does('oasis.insert', { line: 2, at: 'end', text: ' // here' });
  assert.strictEqual(text()[1], '  int count = 1; // here');
  const before = text().length;
  assert.deepStrictEqual(await ask([{ id: 'oasis.goto', args: { line: 3 } }, { id: 'editor.action.deleteLines' }]), { ok: true });
  assert.strictEqual(text().length, before - 1);
  await does('undo');
  assert.strictEqual(text().length, before);
  assert.deepStrictEqual(await ask([{ id: 'oasis.select', args: { from: 2, to: 3 } }, { id: 'editor.action.deleteLines' }]), { ok: true });
  assert.strictEqual(text().length, before - 2);
  assert.deepStrictEqual(await ask([{ id: 'oasis.goto', args: { line: 99 } }, { id: 'editor.action.deleteLines' }]).then((r) => r.ok), false);
  assert.strictEqual(text().length, before - 2, 'a failed step stops the rest');
  await does('cursorBottom');
  assert.strictEqual(vscode.window.activeTextEditor.selection.active.line, text().length - 1);
  await does('oasis.language', { name: 'python' });
  assert.strictEqual(vscode.window.activeTextEditor.document.languageId, 'python');

  // What the owner said on 2026-12-31. The Explorer's own selection is read back by copying its path.
  const clipboard = await vscode.env.clipboard.readText();
  const opened = [];
  for (const [name, folder] of [['Oasis win', 'oasis-win'], ['OSS Win', 'oasis-win'], ['Oasis voice', 'oasis-voice']]) {
    await does('oasis.openFolder', { name });
    await sleep(300);
    await vscode.commands.executeCommand('copyFilePath');
    opened.push([name, folder, path.relative(root.fsPath, await vscode.env.clipboard.readText())]);
  }
  await vscode.env.clipboard.writeText(clipboard);
  for (const [name, folder, got] of opened) assert.strictEqual(path.basename(got), folder, JSON.stringify(opened));
  await fails('oasis.openFolder', { name: 'holiday photos' }, /no folder called/);

  await does('oasis.newItem', { kind: 'folder', name: 'components' });
  assert(fs.statSync(path.join(root.fsPath, 'components')).isDirectory());
  await does('oasis.newItem', { kind: 'file', name: 'app.py' });
  await fails('oasis.newItem', { kind: 'file', name: 'app.py' }, /there already/);
  await fails('oasis.newItem', { kind: 'file', name: '../out.py' }, /cannot be a name/);
  await fails('oasis.chatModel', { name: 'nothing like it' }, /no model called/);

  await does('oasis.terminal', { text: 'echo oasis > said.txt' });
  for (let i = 0; i < 40 && !fs.existsSync(path.join(root.fsPath, 'said.txt')); i++) await sleep(250);
  assert(fs.existsSync(path.join(root.fsPath, 'said.txt')), 'the terminal ran it');

  // What there is to run, with titles: an extension's as written, VS Code's own without.
  const { commands } = await ask(undefined, { list: true });
  const title = new Map(commands);
  assert.strictEqual(title.get('git.push'), 'Git: Push');
  assert.strictEqual(title.get('workbench.action.files.saveAll'), '');
  assert(![...title.keys()].some((id) => id.startsWith('_') || id.startsWith('oasis.')));
  if (process.env.OASIS_LIST) fs.writeFileSync(process.env.OASIS_LIST, JSON.stringify(commands));

  // Every VS Code command the list names is one this VS Code has.
  // One that an extension adds is registered only when first used, so what they declare counts too.
  const declared = vscode.extensions.all.flatMap((e) => (e.packageJSON.contributes?.commands || []).map((c) => c.command));
  const known = new Set([...(await vscode.commands.getCommands(true)), ...declared]);
  const list = fs.readFileSync(process.env.OASIS_COMMANDS, 'utf8').split('\n').filter((l) => !l.startsWith('#') && l.includes(' -> '));
  const ids = new Set(list.flatMap((l) => l.split(' -> ')[1].split(' | ')[0].replace(/\[[^\]]*\]/g, '').split(' ; ').map((s) => s.trim().split(' ')[0])).filter((i) => i && i !== '|' && !i.endsWith(':')));
  const { OWN } = require('../extension');
  const missing = [...ids].filter((id) => (id.startsWith('oasis.') ? !OWN[id.slice(6)] : !known.has(id)));
  fs.writeFileSync(process.env.OASIS_RESULT, JSON.stringify({ checked: ids.size, missing }));
};
