// The engine's status, polled once a second while the window is shown and refreshed on every engine
// event. The shell draws the pad card, the Live switch and the banners from this.
const tauri = window.__TAURI__;

/** @type {{ engine: any, error: string | null, loaded: boolean }} */
export const status = $state({ engine: null, error: null, loaded: false });

// The last reply as text: the same reply is not stored again, so nothing redraws (audit #7).
let last = '';

export async function refreshStatus() {
  if (!tauri) return;
  let engine = null, error = null;
  try {
    const reply = await tauri.core.invoke('status');
    ({ engine, error } = reply);
  } catch (e) {
    error = String(e);
  }
  const text = JSON.stringify([engine, error]);
  if (text !== last) {
    last = text;
    status.engine = engine;
    status.error = error;
  }
  status.loaded = true;
}

export function startStatus() {
  refreshStatus();
  // Hidden in the tray: nobody is looking, so no poll; it catches up the moment it is shown.
  setInterval(() => { if (!document.hidden) refreshStatus(); }, 1000);
  document.addEventListener('visibilitychange', () => { if (!document.hidden) refreshStatus(); });
  tauri?.event.listen('engine-event', () => { if (!document.hidden) refreshStatus(); });
}
