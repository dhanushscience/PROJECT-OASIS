// Screen control: its settings (the engine's "screen" section), its state and its last runs, shared by the
// main window's section, the status beside its title and Settings › Screen control, so a switch changed in
// one shows in the others at once.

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
}

export async function refreshScreen() {
  try {
    screen.phase = await invoke('screen_control_status');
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
