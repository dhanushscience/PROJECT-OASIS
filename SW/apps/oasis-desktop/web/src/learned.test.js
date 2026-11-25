import test from 'node:test';
import assert from 'node:assert/strict';
import { describeLearned, describeDirect, exportLabel } from './learned.js';

test('a command entry reads in plain words', () => {
  assert.deepEqual(describeLearned({ pattern: 'set volume to <N>', context: 'Chat', label: 'Command', count: 1 }), { where: 'in chat apps', what: 'Runs it', times: '1 time' });
});
test('a text entry and an unknown context', () => {
  const d = describeLearned({ pattern: 'x', context: 'Zed', label: 'Text', count: 3 });
  assert.deepEqual(d, { where: 'Zed', what: 'Types it', times: '3 times' });
});
test('the export label carries the count', () => assert.equal(exportLabel(4), 'Export examples (4)'));
test('a directly typed app reads in plain words', () => {
  assert.deepEqual(describeDirect(['Slow.exe', 2]), { name: 'Slow', what: 'Pastes were ignored 2 times' });
  assert.equal(describeDirect(['x', 1]).what, 'Pastes were ignored 1 time');
});
