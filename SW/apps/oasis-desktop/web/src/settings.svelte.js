// The Settings pop-up: open or shut, and which section shows. Anything may open it at a section
// (the pad card opens "Pad & keys", the voice-model strip opens "Voice models"), or with a search
// already typed (the search box in the top bar), or pointing at one setting by its name (`spot`):
// the pop-up scrolls to that row and blinks a box round it until it is changed or a few seconds pass.
export const settingsUi = $state({ open: false, section: 'input', query: '', spot: '' });

/** @param {string} [section] @param {string} [query] @param {string} [spot] */
export function openSettings(section, query, spot) {
  if (section) settingsUi.section = section;
  settingsUi.query = query ?? '';
  settingsUi.spot = spot ?? '';
  settingsUi.open = true;
}

export function closeSettings() {
  settingsUi.open = false;
}
