// The settings the engine describes itself (oasis-settings::fields): each has a kind, a limit and a
// current value, so nothing here knows about any one setting. Loaded when the Settings pop-up opens and
// redrawn from the reply to every save. `drawn` counts the draws: the cards are rebuilt on each one, so a
// refused change snaps back to the saved value.
const invoke = (/** @type {string} */ cmd, /** @type {any} */ args = undefined) => window.__TAURI__.core.invoke(cmd, args);

/** Which Settings section each group of fields goes to (Voice and Overlay have their own screens). */
export const HOSTS = /** @type {Record<string, string>} */ ({ general: 'general', pad: 'gestures', youtube: 'extension', meetings: 'connections' });
// Shown on the Voice screen instead; the browser link joins the YouTube gestures it serves.
const ON_VOICE_SCREEN = new Set(['pad.sounds', 'general.paste_dictation', 'preferences.browser']);
const TO_YOUTUBE = new Set(['general.bridge_enabled', 'general.bridge_port']);

/** @type {{ sections: any[], warnings: string[], drawn: number, msg: string, ok: boolean }} */
export const fields = $state({ sections: [], warnings: [], drawn: 0, msg: '', ok: true });

/** @param {any} reply */
function draw(reply) {
  for (const s of reply.sections) s.fields = s.fields.filter((/** @type {any} */ f) => !ON_VOICE_SCREEN.has(f.id));
  const general = reply.sections.find((/** @type {any} */ s) => s.id === 'general');
  const youtube = reply.sections.find((/** @type {any} */ s) => s.id === 'youtube');
  if (general && youtube) {
    youtube.fields.push(...general.fields.filter((/** @type {any} */ f) => TO_YOUTUBE.has(f.id)));
    general.fields = general.fields.filter((/** @type {any} */ f) => !TO_YOUTUBE.has(f.id));
  }
  fields.sections = reply.sections;
  fields.warnings = reply.warnings;
  fields.drawn++;
}

export async function loadFields() {
  try { draw(await invoke('settings_fields')); }
  catch (e) { fields.ok = false; fields.msg = String(e); }
}

/** @param {string} id @param {any} value */
export async function saveField(id, value) {
  try {
    draw(await invoke('set_setting', { id, value }));
    fields.ok = true;
    fields.msg = 'Saved.';
  } catch (e) {
    fields.ok = false;
    fields.msg = String(e);
    loadFields();
  }
}
