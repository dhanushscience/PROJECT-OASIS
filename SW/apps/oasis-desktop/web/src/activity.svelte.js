// What the engine just did, from its events: the Activity feed and last press (Settings › Activity), and
// the passing notices, reminders and meeting reminder shown over the window (Notices.svelte).
const tauri = window.__TAURI__;

/** @typedef {{ id: number, time: string, text: string, cls: string }} Line */
export const activity = $state({
  /** @type {Line[]} newest first, at most 40 */ feed: [],
  /** @type {any} the last press event, until the status brings its own */ pressed: null,
  /** @type {{ id: number, text: string }[]} */ toasts: [],
  /** @type {{ id: number, text: string }[]} */ reminders: [],
  /** @type {any} the meeting about to start, or null */ meeting: null,
});
let next = 0;

/** @param {string} text @param {string} [cls] */
export function log(text, cls = '') {
  activity.feed.unshift({ id: next++, time: new Date().toTimeString().slice(0, 8), text, cls });
  if (activity.feed.length > 40) activity.feed.length = 40;
}

/** @param {any} p */
export function describe(p) {
  return p.kind ? p.kind + (p.value ? ' ' + p.value : '') : 'nothing bound to this button';
}

/** A passing mention: shown for a few seconds, never takes the window forward. */
function toast(/** @type {string} */ text) {
  const id = next++;
  activity.toasts.push({ id, text });
  setTimeout(() => { activity.toasts = activity.toasts.filter((t) => t.id !== id); }, 6000);
}

export function startActivity() {
  // Windows started OASIS again after a crash: say so until dismissed (it starts in the tray, so a toast would be missed).
  tauri?.core.invoke('started_after_crash').then((/** @type {boolean} */ yes) => {
    if (yes) activity.reminders.push({ id: next++, text: 'OASIS stopped unexpectedly and started again — if this happens again, use Report a problem or tell us' });
  });
  tauri?.event.listen('engine-event', (/** @type {{ payload: any }} */ { payload: e }) => {
    switch (e.type) {
      case 'press':
        activity.pressed = e;
        log('Button ' + e.button + ' [' + e.profile + '] ' + describe(e) + (e.runs ? '' : ' (not run)'), e.runs ? '' : 'skipped');
        break;
      case 'unmapped': log('Button ' + e.button + ': ' + e.gesture + ' is not wired yet', 'skipped'); break;
      case 'action_failed': log(e.what + ' failed: ' + e.reason, 'bad'); break;
      case 'note': log(e.text, 'note'); break;
      case 'meeting_reminder': log(e.message, 'note'); activity.meeting = e; break;
      case 'meeting_reminder_end': activity.meeting = null; break;
      case 'notice': log(e.title + ': ' + e.body, 'note'); toast(e.title + ' — ' + e.body); break;
      case 'reminder':
        log(e.title + ': ' + e.body, 'note');
        // a reminder stays until dismissed, so a missed chime is not a missed alarm; low battery shows in the side navigation
        if (!e.title.includes('Low battery')) activity.reminders.push({ id: next++, text: e.title + ' — ' + e.body });
        break;
      case 'pad_connected': log('Connected to ' + e.name); break;
      case 'pad_lost': log('OASIS interface connection lost', 'note'); break;
      case 'pad_unavailable': log(e.reason, 'bad'); break;
      case 'settings_changed': log('Settings saved'); break;
      case 'voice_command': {
        const said = '“' + e.heard + '”';
        /** @type {Record<string, string>} */
        const words = {
          ran: 'Ran ' + e.label,
          preview: said + ' → ' + e.label + ' (not run: actions are off)',
          asking: said + ' → waiting for you: ' + e.detail,
          blocked: said + ' → blocked' + (e.detail ? ': ' + e.detail : ''),
          cancelled: said + ' → cancelled',
          no_match: e.detail || (said + ': no match'),
          ignored: e.detail || (said + ': nothing usable'),
        };
        const text = e.outcome === 'ran' ? said + ' → ' + words.ran : (words[e.outcome] || said);
        log(text, e.outcome === 'ran' ? '' : (e.outcome === 'blocked' ? 'bad' : 'skipped'));
        break;
      }
      case 'transcript': log('Heard: “' + e.text + '”' + (e.typed ? ' (typed)' : ' (not typed: actions are off)'), e.typed ? '' : 'skipped'); break;
      default: break;
    }
  });
}
