// The pad pop-up's rules (`components/PadPairPrompt.svelte`), kept here so they can be tested.
// Phases: `pick` (choose a pad), `pairing`, `paired`, `failed` (the picked pad did not pair),
// `refused` (the trusted pad's pairing is broken: offer "Pair again").

/** "Not now" keeps the pop-up away this long. */
export const SNOOZE_MS = 5 * 60_000;
/** The window gives up waiting on a pairing after this (the engine's own limit is about 15 s per try). */
export const PAIR_WAIT_MS = 30_000;
/** Settings > Input fires this on `window` to open the picker by hand. */
export const OPEN_EVENT = 'oasis-open-pad-picker';
/** The line under the buttons: the picker is not gone for good. */
export const REOPEN = 'You can open this again from Settings > Input.';
export const HINT ='Hold Button 1 + 3 on the pad for 4 seconds to put it in pairing mode, then press Pair.';

/** @typedef {{ id: string, name: string, rssi: number | null }} Pad */
/** @typedef {{ open: boolean, phase: 'pick' | 'pairing' | 'paired' | 'failed' | 'refused', pads: Pad[], target: string | null, reason: string, snoozedUntil: number }} PickerState */

/** @returns {PickerState} */
export const initial = () => ({ open: false, phase: 'pick', pads: [], target: null, reason: '', snoozedUntil: 0 });

// The id is the Bluetooth address in decimal: shown the way Windows shows it (AA:BB:CC:DD:EE:FF).
export const padIdText = (/** @type {string} */ id) =>
  /^\d+$/.test(id) ? BigInt(id).toString(16).padStart(12, '0').toUpperCase().match(/../g)?.join(':') ?? id : id;

/** Signal bars, 1 to 4 (0 when unknown). */
export function bars(/** @type {number | null} */ rssi) {
  if (rssi === null || rssi === undefined) return 0;
  return rssi >= -60 ? 4 : rssi >= -70 ? 3 : rssi >= -80 ? 2 : 1;
}

/** One row per pad, in the order first heard (rows do not jump when the signal changes). */
export function addPad(/** @type {Pad[]} */ pads, /** @type {Pad} */ pad) {
  const i = pads.findIndex((p) => p.id === pad.id);
  if (i < 0) return [...pads, pad];
  return pads.map((p, j) => (j === i ? { ...p, ...pad } : p));
}

/**
 * @param {PickerState} s
 * @param {any} e  an engine event (`pad_found`, `pad_pair_failed`, `pad_connected`) or a click
 *   (`pair`, `not_now`, `ignore`, `pair_again`, `open`, `timeout`, `close`); `e.now` is the time in ms.
 * @returns {PickerState}
 */
export function step(s, e) {
  const awake = !(e.now < s.snoozedUntil);
  switch (e.type) {
    case 'pad_found': {
      const pads = addPad(s.pads, { id: e.id, name: e.name, rssi: e.rssi ?? null });
      return { ...s, pads, open: s.open || (awake && s.phase !== 'paired') };
    }
    case 'pair':
      return { ...s, open: true, phase: 'pairing', target: e.id, reason: '' };
    case 'pad_pair_failed':
      if (e.trusted) return awake ? { ...s, open: true, phase: 'refused', target: e.id, reason: e.reason } : s;
      return s.phase === 'pairing' && e.id === s.target ? { ...s, phase: 'failed', reason: e.reason } : s;
    case 'timeout':
      return s.phase === 'pairing' ? { ...s, phase: 'failed', reason: 'The pad did not answer.' } : s;
    case 'pad_connected':
      return s.open && s.phase !== 'refused' ? { ...s, phase: 'paired' } : { ...s, open: false, phase: 'pick', target: null };
    // Opened by hand from Settings > Input: un-snoozes, and starts from an empty list.
    case 'open':
    case 'pair_again':
      return { ...s, open: true, phase: 'pick', pads: [], target: null, reason: '', snoozedUntil: e.type === 'open' ? 0 : s.snoozedUntil };
    case 'not_now':
      return { ...s, open: false, phase: 'pick', target: null, reason: '', snoozedUntil: e.now + SNOOZE_MS };
    case 'ignore':
      return { ...s, open: false, phase: 'pick', pads: [], target: null, reason: '' };
    case 'close':
      return { ...s, open: false, phase: 'pick', pads: [], target: null, reason: '' };
    default:
      return s;
  }
}
