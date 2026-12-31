const assert = require('assert');
const { best, foldersOf, findWord, wordIn } = require('../match');

const folders = foldersOf(['SW/crates/oasis-win/src/uia.rs', 'SW/crates/oasis-voice/src/mic.rs', 'SW/crates/oasis-core/src/voice/command/edit.rs', 'SW/crates/oasis-engine/examples/a.rs']);
assert(folders.includes('SW/crates/oasis-win') && folders.includes('SW'));
// As the owner's log had them on 2026-12-31.
for (const said of ['Oasis win', 'OSS Win', "OASS's win", 'or SS win', 'oasis-win']) assert.deepStrictEqual(best(said, folders), ['SW/crates/oasis-win'], said);
assert.deepStrictEqual(best('Oasis voice', folders), ['SW/crates/oasis-voice']);
assert.deepStrictEqual(best('voice', folders), ['SW/crates/oasis-core/src/voice']);
assert.deepStrictEqual(best('holiday photos', folders), []);
assert.strictEqual(best('src', folders).length, 3, 'three folders called src: ask');

assert.deepStrictEqual(findWord('let subtotal = total + Total;', 'total'), { at: 15, length: 5 });
assert.deepStrictEqual(findWord('let subtotal = total + Total;', 'total', 2), { at: 23, length: 5 });
assert.deepStrictEqual(findWord('int read_data(void)', 'read data'), { at: 4, length: 9 });
assert.strictEqual(findWord('nothing', 'total'), null);

const code = 'fn set_text(f) { write!(f, "The clipboard is in use"); if is_empty() { known = isReady; } }';
for (const [said, word] of [['write', 'write'], ['right', 'write'], ['set text', 'set_text'], ['is ready', 'isReady'], ['clip board', 'clipboard'], ['Clipboard', 'clipboard'], ['is empty', 'is_empty']]) {
  assert.strictEqual(wordIn(code, said), word, said);
}
for (const said of ['database', 'password', 'q']) assert.strictEqual(wordIn(code, said), null, said);
console.log('match: ok');
