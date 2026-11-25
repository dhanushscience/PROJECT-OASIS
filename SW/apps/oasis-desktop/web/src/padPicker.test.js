import test from 'node:test';
import assert from 'node:assert/strict';
import { initial, step, addPad, bars, padIdText, SNOOZE_MS } from './padPicker.js';

const found = (id, rssi = -60, now = 0) => ({ type: 'pad_found', id, name: 'OASIS_INTERFACE', rssi, now });
const run = (events, s = initial()) => events.reduce(step, s);

test('the id shows as the Bluetooth address', () => {
  assert.equal(padIdText('189285357480946'), 'AC:27:6E:7E:6B:F2');
  assert.equal(padIdText('255'), '00:00:00:00:00:FF');
  assert.equal(padIdText('not-a-number'), 'not-a-number');
});

test('signal bars from dBm', () => {
  assert.deepEqual([-50, -65, -75, -90, null].map(bars), [4, 3, 2, 1, 0]);
});

test('one row per pad, in the order first heard, signal kept fresh', () => {
  let pads = addPad([], { id: 'a', name: 'A', rssi: -80 });
  pads = addPad(pads, { id: 'b', name: 'B', rssi: -50 });
  pads = addPad(pads, { id: 'a', name: 'A', rssi: -40 });
  assert.deepEqual(pads.map((p) => [p.id, p.rssi]), [['a', -40], ['b', -50]]);
});

test('a pad in range opens the picker; several are listed together', () => {
  const s = run([found('1'), found('2')]);
  assert.equal(s.open, true);
  assert.equal(s.phase, 'pick');
  assert.deepEqual(s.pads.map((p) => p.id), ['1', '2']);
});

test('pair, fail with the reason, retry, then paired', () => {
  let s = run([found('1'), { type: 'pair', id: '1' }]);
  assert.equal(s.phase, 'pairing');
  s = step(s, { type: 'pad_pair_failed', id: '2', reason: 'x', trusted: false, now: 0 });
  assert.equal(s.phase, 'pairing', 'another pad failing is not this pairing');
  s = step(s, { type: 'pad_pair_failed', id: '1', reason: 'refused to pair', trusted: false, now: 0 });
  assert.deepEqual([s.phase, s.reason, s.open], ['failed', 'refused to pair', true]);
  assert.deepEqual(s.pads.map((p) => p.id), ['1'], 'the list stays for a retry');
  s = step(s, { type: 'pair', id: '1' });
  assert.equal(s.phase, 'pairing');
  s = step(s, { type: 'pad_connected' });
  assert.equal(s.phase, 'paired');
  s = step(s, { type: 'close' });
  assert.equal(s.open, false);
});

test('a pairing with no answer times out into a failure; a late timeout changes nothing', () => {
  let s = run([found('1'), { type: 'pair', id: '1' }, { type: 'timeout' }]);
  assert.equal(s.phase, 'failed');
  s = run([found('1'), { type: 'pair', id: '1' }, { type: 'pad_connected' }, { type: 'timeout' }]);
  assert.equal(s.phase, 'paired');
});

test('Not now keeps it away for a while, then a pad opens it again', () => {
  let s = run([found('1', -60, 0), { type: 'not_now', now: 0 }, found('1', -60, 1000)]);
  assert.equal(s.open, false);
  s = step(s, found('1', -60, SNOOZE_MS + 1));
  assert.equal(s.open, true);
});

test('opening by hand shows an empty picker, even while snoozed or after Ignore', () => {
  let s = step(initial(), { type: 'open', now: 0 });
  assert.deepEqual([s.open, s.phase, s.pads.length, s.snoozedUntil], [true, 'pick', 0, 0]);
  s = run([found('1'), { type: 'not_now', now: 0 }, { type: 'open', now: 1000 }]);
  assert.deepEqual([s.open, s.snoozedUntil], [true, 0], 'Not now no longer holds it back');
  s = run([found('1'), { type: 'ignore', now: 0 }, { type: 'open', now: 5 }]);
  assert.equal(s.open, true);
  s = step(s, found('1'));
  assert.deepEqual(s.pads.map((p) => p.id), ['1'], 'the pad is listed again');
});

test('opening by hand over a failed or refused picker starts over', () => {
  let s = step(initial(), { type: 'pad_pair_failed', id: '9', reason: 'r', trusted: true, now: 0 });
  s = step(s, { type: 'open', now: 1 });
  assert.deepEqual([s.phase, s.reason, s.target], ['pick', '', null]);
});

test('the trusted pad refusing offers Pair again, which starts an empty picker', () => {
  let s = step(initial(), { type: 'pad_pair_failed', id: '9', reason: 'refused to pair', trusted: true, now: 0 });
  assert.deepEqual([s.open, s.phase], [true, 'refused']);
  s = step(s, { type: 'pair_again' });
  assert.deepEqual([s.open, s.phase, s.pads.length], [true, 'pick', 0]);
  s = step(s, found('9'));
  assert.deepEqual(s.pads.map((p) => p.id), ['9']);
});

test('the trusted pad connecting closes a Pair again question; Not now silences it', () => {
  let s = step(initial(), { type: 'pad_pair_failed', id: '9', reason: 'r', trusted: true, now: 0 });
  assert.equal(step(s, { type: 'pad_connected' }).open, false);
  s = step(s, { type: 'not_now', now: 0 });
  s = step(s, { type: 'pad_pair_failed', id: '9', reason: 'r2', trusted: true, now: 1000 });
  assert.equal(s.open, false);
});

test('a connect with the pop-up closed keeps it closed', () => {
  assert.equal(step(initial(), { type: 'pad_connected' }).open, false);
});
