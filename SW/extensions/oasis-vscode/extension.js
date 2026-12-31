// Runs the VS Code commands the OASIS desktop app asks for. README.md has the protocol.
const vscode = require('vscode');
const net = require('net');
const fs = require('fs');
const os = require('os');
const path = require('path');
const crypto = require('crypto');
const { best, foldersOf, findWord, wordIn } = require('./match');

/** A command that waits for the user (a picker, a commit message) goes on by itself after this. */
const STEP_MS = 1500;
const MAX_REQUEST = 256 * 1024;
const SKIP = '**/{node_modules,target,.git,.venv,__pycache__}/**';
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

const folder = () => process.env.OASIS_VSCODE_DIR || path.join(process.env.APPDATA || path.join(os.homedir(), '.config'), 'ProjectOASIS', 'vscode');

function activate(context) {
  const token = crypto.randomBytes(24).toString('hex');
  const file = path.join(folder(), `${process.pid}-${token.slice(0, 8)}.json`);
  const server = net.createServer((socket) => answer(socket, token));
  let focusedAt = vscode.window.state.focused ? Date.now() : 1;
  const write = () => {
    const at = server.address();
    if (!at) return;
    try {
      fs.mkdirSync(folder(), { recursive: true });
      fs.writeFileSync(file, JSON.stringify({ port: at.port, token, focusedAt, pid: process.pid }), { mode: 0o600 });
    } catch (e) {
      console.error('OASIS: could not write', file, e);
    }
  };
  server.on('error', (e) => console.error('OASIS:', e));
  // This computer only, on any free port.
  server.listen(0, '127.0.0.1', () => {
    clearOld();
    write();
  });
  context.subscriptions.push(
    vscode.window.onDidChangeWindowState((s) => {
      if (s.focused) {
        focusedAt = Date.now();
        write();
      }
    }),
    { dispose: () => { server.close(); fs.rmSync(file, { force: true }); } },
  );
}

/** Files of VS Code windows that are gone. */
function clearOld() {
  for (const name of fs.existsSync(folder()) ? fs.readdirSync(folder()) : []) {
    const pid = Number(/^(\d+)-[0-9a-f]{8}\.json$/.exec(name)?.[1]);
    if (!pid) continue;
    try {
      process.kill(pid, 0); // only asks whether it runs
    } catch (e) {
      if (e.code === 'ESRCH') fs.rmSync(path.join(folder(), name), { force: true });
    }
  }
}

function answer(socket, token) {
  let text = '';
  let taken = false;
  socket.setEncoding('utf8');
  socket.setTimeout(20000, () => socket.destroy());
  socket.on('error', () => {});
  socket.on('data', async (piece) => {
    text += piece;
    if (taken || text.length > MAX_REQUEST) return taken || socket.destroy();
    const end = text.indexOf('\n');
    if (end < 0) return;
    taken = true;
    let reply;
    try {
      const request = JSON.parse(text.slice(0, end));
      const [a, b] = [Buffer.from(String(request.token)), Buffer.from(token)];
      if (a.length !== b.length || !crypto.timingSafeEqual(a, b)) return socket.destroy();
      if (request.list) reply = { ok: true, commands: await list() };
      else {
        await run(request.steps);
        reply = { ok: true };
      }
    } catch (e) {
      reply = { ok: false, error: String(e?.message || e) };
    }
    socket.end(JSON.stringify(reply) + '\n');
  });
}

/** Every command there is now, as [id, title]. VS Code's own have no title an extension can read: ''. */
async function list() {
  const titles = new Map();
  const hidden = new Set();
  const text = (t) => (typeof t === 'string' ? t : t?.value || '');
  const many = (x) => (Array.isArray(x) ? x : x ? [x] : []);
  for (const { packageJSON } of vscode.extensions.all) {
    const adds = packageJSON.contributes || {};
    for (const c of many(adds.commands)) {
      const [group, title] = [text(c.category), text(c.title)];
      titles.set(c.command, group && !title.startsWith(group) ? `${group}: ${title}` : title);
    }
    // Kept out of the Command Palette: it needs something to be clicked.
    for (const m of many(adds.menus?.commandPalette)) if (m.when === 'false') hidden.add(m.command);
  }
  const ids = new Set([...(await vscode.commands.getCommands(true)), ...titles.keys()]);
  // Not for a person: they only work with input from code.
  const inner = /^(_|vscode\.|setContext$|oasis\.|notebook\.cell\.|list\.|default:|type$|replacePreviousChar$|compositionType$)|\.(resetViewLocation|removeView)$/;
  return [...ids].filter((id) => !hidden.has(id) && !inner.test(id)).map((id) => [id, titles.get(id) || '']);
}

async function run(steps) {
  if (!Array.isArray(steps)) throw new Error('no commands');
  for (const { id, args } of steps) {
    const own = id.startsWith('oasis.') ? OWN[id.slice(6)] : null;
    if (id.startsWith('oasis.') && !own) throw new Error(`the OASIS extension has no ${id}: update it`);
    const work = own ? own(args || {}) : Promise.resolve(vscode.commands.executeCommand(id, ...(args === undefined ? [] : [args])));
    // Still waiting for the user: what comes of it is VS Code's to show.
    work.catch(() => {});
    try {
      await (own ? work : Promise.race([work, sleep(STEP_MS)]));
    } catch (e) {
      const why = String(e?.message || e);
      throw new Error(/command '.*' not found/.test(why) ? `this VS Code has no ${id}; its extension may be missing` : why);
    }
  }
}

// ---- files and folders -----------------------------------------------------------------------

async function files() {
  if (!vscode.workspace.workspaceFolders?.length) throw new Error('no folder is open in VS Code');
  const uris = await vscode.workspace.findFiles('**/*', SKIP, 30000);
  return new Map(uris.map((uri) => [vscode.workspace.asRelativePath(uri, true), uri]));
}

/** `asRelativePath(…, true)` starts with the workspace folder's name; this is its uri again. */
function uriOf(relative) {
  const [root, ...rest] = relative.split('/');
  const at = vscode.workspace.workspaceFolders.find((f) => f.name === root);
  return at && vscode.Uri.joinPath(at.uri, ...rest);
}

/** The one path meant; the user picks when several fit as well. */
async function choose(said, paths, what) {
  const found = best(said, paths);
  if (!found.length) throw new Error(`there is no ${what} called "${said}" in this project`);
  if (found.length === 1) return found[0];
  const picked = vscode.window.showQuickPick(found.slice(0, 30), { placeHolder: `Which ${what}? Say "next item" and "choose this"` });
  return Promise.race([picked, sleep(12000)]);
}

async function editorOf(file) {
  if (file) {
    const all = await files();
    const chosen = await choose(file, [...all.keys()], 'file');
    if (!chosen) throw new Error('no file was chosen');
    return vscode.window.showTextDocument(all.get(chosen));
  }
  const editor = vscode.window.activeTextEditor;
  if (!editor) throw new Error('no file is open');
  return vscode.window.showTextDocument(editor.document, editor.viewColumn);
}

function lineOf(editor, line) {
  if (!(line >= 1 && line <= editor.document.lineCount)) throw new Error(`there is no line ${line}: the file has ${editor.document.lineCount}`);
  return editor.document.lineAt(line - 1);
}

function select(editor, range) {
  editor.selection = new vscode.Selection(range.start, range.end);
  editor.revealRange(range, vscode.TextEditorRevealType.InCenterIfOutsideViewport);
}

async function change(editor, range, text) {
  if (!(await editor.edit((e) => e.replace(range, text)))) throw new Error('the file could not be changed');
}

const plainName = (name) => {
  if (!/^[\p{L}\p{N}][\p{L}\p{N} ._-]*$/u.test(name) || name.includes('..')) throw new Error(`"${name}" cannot be a name`);
  return name;
};

function git() {
  const api = vscode.extensions.getExtension('vscode.git')?.exports?.getAPI(1);
  const here = vscode.window.activeTextEditor?.document.uri;
  const repo = api && ((here && api.getRepository(here)) || api.repositories[0]);
  if (!repo) throw new Error('no git repository is open');
  return repo;
}

/** The commands of `commands.txt` that VS Code has no single command for. */
const OWN = {
  async openFolder({ name }) {
    const chosen = await choose(name, foldersOf([...(await files()).keys()]), 'folder');
    if (!chosen) return;
    await vscode.commands.executeCommand('revealInExplorer', uriOf(chosen));
    await sleep(150);
    await vscode.commands.executeCommand('list.expand');
    // Expanding a folder that was open already steps into it: back to the folder itself.
    await vscode.commands.executeCommand('revealInExplorer', uriOf(chosen));
  },
  async openFile({ name }) {
    await editorOf(name);
  },
  async newItem({ kind, name }) {
    const root = vscode.workspace.workspaceFolders?.[0];
    if (!root) throw new Error('no folder is open in VS Code');
    const uri = vscode.Uri.joinPath(root.uri, plainName(name));
    if (await vscode.workspace.fs.stat(uri).then(() => true, () => false)) throw new Error(`"${name}" is there already`);
    if (kind === 'folder') {
      await vscode.workspace.fs.createDirectory(uri);
      await vscode.commands.executeCommand('revealInExplorer', uri);
    } else {
      await vscode.workspace.fs.writeFile(uri, new Uint8Array());
      await vscode.window.showTextDocument(uri);
    }
  },
  async goto({ line, file }) {
    const editor = await editorOf(file);
    const { start } = lineOf(editor, line).range;
    select(editor, new vscode.Range(start, start));
  },
  async select({ from, to }) {
    const editor = await editorOf();
    if (to < from) [from, to] = [to, from];
    select(editor, new vscode.Range(lineOf(editor, from).range.start, lineOf(editor, to).range.end));
  },
  async word({ line, word, nth = 1, file, with: text }) {
    const editor = await editorOf(file);
    const at = lineOf(editor, line);
    const hit = findWord(at.text, word, nth);
    if (!hit) throw new Error(`"${word}" is not in line ${line}`);
    const range = new vscode.Range(line - 1, hit.at, line - 1, hit.at + hit.length);
    select(editor, range);
    if (text !== undefined) await change(editor, range, text);
  },
  /** Ctrl+F with the words filled in, on the first place from the cursor on. */
  async find({ text: said }) {
    const editor = await editorOf();
    const text = editor.document.getText();
    const word = wordIn(text, said);
    if (!word) throw new Error(`"${said}" is not in this file. For the whole project say "search everywhere for ${said}"`);
    const [all, from] = [text.toLowerCase(), editor.document.offsetAt(editor.selection.start)];
    const at = all.indexOf(word.toLowerCase(), from);
    const start = at < 0 ? all.indexOf(word.toLowerCase()) : at;
    select(editor, new vscode.Range(editor.document.positionAt(start), editor.document.positionAt(start + word.length)));
    await vscode.commands.executeCommand('editor.actions.findWithArgs', { searchString: word, isRegex: false, matchWholeWord: false, isCaseSensitive: false, findInSelection: false });
  },
  async setLine({ line, text }) {
    const editor = await editorOf();
    const at = lineOf(editor, line);
    // What the line is indented by stays.
    await change(editor, new vscode.Range(line - 1, at.firstNonWhitespaceCharacterIndex, line - 1, at.text.length), text);
  },
  async insert({ line, at, text }) {
    const editor = await editorOf();
    const here = lineOf(editor, line);
    const where = at === 'end' ? here.range.end : new vscode.Position(line - 1, here.firstNonWhitespaceCharacterIndex);
    await change(editor, new vscode.Range(where, where), text);
  },
  async terminal({ text, run: enter = true }) {
    const terminal = vscode.window.activeTerminal || vscode.window.createTerminal();
    terminal.show();
    terminal.sendText(text, enter);
  },
  async rename({ name }) {
    const editor = await editorOf();
    const edit = await vscode.commands.executeCommand('vscode.executeDocumentRenameProvider', editor.document.uri, editor.selection.active, name);
    if (!edit?.size) throw new Error('nothing under the cursor can be renamed');
    await vscode.workspace.applyEdit(edit);
  },
  async language({ name }) {
    const editor = await editorOf();
    const known = { 'c plus plus': 'cpp', 'c sharp': 'csharp', 'type script': 'typescript', 'java script': 'javascript', shell: 'shellscript' };
    const [id] = best(known[name.toLowerCase()] || name, await vscode.languages.getLanguages());
    if (!id) throw new Error(`there is no language called "${name}"`);
    await vscode.languages.setTextDocumentLanguage(editor.document, id);
  },
  async git({ op, name }) {
    const repo = git();
    if (op === 'commit') {
      repo.inputBox.value = name;
      const work = vscode.commands.executeCommand('git.commit', repo.rootUri);
      await Promise.race([work, sleep(STEP_MS)]);
      return;
    }
    const wanted = name.replace(/ /g, '-');
    if (op === 'branch') return repo.createBranch(wanted, true);
    const refs = await repo.getBranches({ remote: false });
    const found = best(name, refs.map((r) => r.name));
    if (found.length !== 1) throw new Error(found.length ? `which branch: ${found.join(', ')}?` : `there is no branch called "${name}"`);
    await repo.checkout(found[0]);
  },
  async chatModel({ name, mode, query }) {
    const models = await vscode.lm.selectChatModels();
    const said = name.toLowerCase().split(/[^a-z0-9]+/).filter(Boolean);
    const has = (m) => said.every((w) => `${m.name} ${m.family} ${m.id}`.toLowerCase().includes(w));
    const fit = [...new Map(models.filter(has).map((m) => [m.name, m])).values()];
    const exact = fit.filter((m) => m.name.toLowerCase().replace(/[^a-z0-9]/g, '') === said.join(''));
    const [model] = exact.length ? exact : fit;
    if (!model) throw new Error(`VS Code's chat has no model called "${name}"`);
    if (!exact.length && fit.length > 1) throw new Error(`which model: ${fit.slice(0, 5).map((m) => m.name).join(', ')}?`);
    await Promise.race([vscode.commands.executeCommand('workbench.action.chat.open', { modelSelector: { id: model.id, vendor: model.vendor, family: model.family }, mode, query }), sleep(STEP_MS)]);
  },
};

module.exports = { activate, deactivate() {}, OWN };
