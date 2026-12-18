// Screen control: its settings (the engine's "screen" section), its state and its last runs, shared by the
// main window's section, the status beside its title and Settings › Screen control, so a switch changed in
// one shows in the others at once.

import { sure } from './confirm.svelte.js';

const { invoke } = window.__TAURI__?.core ?? { invoke: async () => { throw new Error('Not running inside OASIS.'); } };

/** @typedef {{ id: string, label: string, hint: string, kind: string, value: any, options?: { value: any, label: string }[] }} Field */

export const screen = $state({
  /** @type {Record<string, Field>} */
  fields: {},
  loaded: false,
  /** off · missing · loading · ready, as the engine reports it */
  phase: 'off',
  /** @type {any[]} */
  runs: [],
  problem: '',
  /** The model download: idle · downloading · failed, with how far it is. */
  model: { state: 'idle', percent: 0, done_mb: 0, total_mb: 0, error: /** @type {string | null} */ (null), on_disk: false },
});

/** @param {{ sections: { id: string, fields: Field[] }[] }} reply */
function take(reply) {
  const section = reply.sections.find((s) => s.id === 'screen');
  screen.fields = Object.fromEntries((section?.fields ?? []).map((f) => [f.id, f]));
  screen.loaded = true;
}

export const on = () => !!screen.fields['voice.screen_control']?.value;

export async function loadScreen() {
  try { take(await invoke('settings_fields')); screen.problem = ''; } catch (e) { screen.problem = String(e); }
  await refreshScreen();
}

/** Every change saves at once; the engine checks it against the same rules as everywhere else. */
export async function setScreen(/** @type {string} */ id, /** @type {any} */ value) {
  try { take(await invoke('set_setting', { id, value })); screen.problem = ''; } catch (e) { screen.problem = String(e); }
  await refreshScreen();
  // Switched on, and its model is not on this computer: offer it now, as the voice models are offered.
  if (id === 'voice.screen_control' && value === true && screen.phase === 'missing' && screen.model.state === 'idle') {
    const ok = await sure({
      title: 'Download the screen control model?',
      body: 'Screen control needs a small model (about 450 MB) that is not on this computer yet. OASIS downloads it once, from GitHub, and it then runs on this computer. Nothing about you is sent.',
      yes: 'Download',
      keep: 'Not now',
      tone: 'go',
    });
    if (ok) await downloadScreenModel();
  }
}

/** Start the model download; its progress is read by `refreshScreen`. */
export async function downloadScreenModel() {
  try { await invoke('screen_model_download'); screen.problem = ''; } catch (e) { screen.problem = String(e); }
  await refreshScreen();
}

/** Delete the model after a red pop-up; the row then offers "Download model" again. */
export async function deleteScreenModel() {
  const ok = await sure({
    title: 'Delete the screen control model?',
    body: 'This frees about 450 MB. Screen control stops working until the model is downloaded again. You can download it again at any time from this screen.',
    yes: 'Delete',
    keep: 'Keep it',
  });
  if (!ok) return;
  try { await invoke('screen_model_remove'); screen.problem = ''; } catch (e) { screen.problem = String(e); }
  await refreshScreen();
}

export async function refreshScreen() {
  try {
    screen.phase = await invoke('screen_control_status');
    screen.model = await invoke('screen_model_status');
    screen.runs = await invoke('screen_control_recent');
  } catch (e) { screen.problem = String(e); }
}

/** The owner's right / wrong on one run. */
export async function markRun(/** @type {string} */ id, /** @type {boolean} */ ok) {
  try { await invoke('screen_control_verdict', { id, ok }); await refreshScreen(); } catch (e) { screen.problem = String(e); }
}

// A change made elsewhere (the field cards, another copy of this screen) shows here at once.
window.__TAURI__?.event.listen('engine-event', (/** @type {{ payload: { type: string } }} */ e) => {
  if (e.payload.type === 'settings_changed' && screen.loaded) loadScreen();
});

/** Read again every `ms` while a copy of the screen is shown; returns the stop. */
export function watchScreen(ms = 2500) {
  if (!screen.loaded) loadScreen(); else refreshScreen();
  const t = setInterval(refreshScreen, ms);
  return () => clearInterval(t);
}
