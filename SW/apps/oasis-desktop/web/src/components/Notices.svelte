<script>
  // Passing notices, reminders that stay until dismissed, and the meeting about to start (Join, Snooze,
  // Dismiss), over the bottom of the window. Fed by ../activity.svelte.js.
  import { activity, log } from '../activity.svelte.js';

  /** @param {string} action */
  const act = (action) => window.__TAURI__.core.invoke('meeting_reminder_action', { action }).catch((/** @type {any} */ err) => log(String(err), 'bad'));
</script>

{#each activity.toasts as t (t.id)}
  <div role="status" style="position:fixed;left:16px;bottom:16px;z-index:8;max-width:calc(100% - 32px);padding:10px 14px;border-radius:8px;background:var(--surface,#222);color:var(--text,#fff);border:1px solid var(--border,#555);box-shadow:0 4px 18px rgba(0,0,0,.3)">{t.text}</div>
{/each}
{#each activity.reminders as r (r.id)}
  <div role="alert" style="position:fixed;left:16px;right:16px;bottom:16px;z-index:9;padding:12px 14px;border-radius:8px;background:#2f6f8f;color:#fff;display:flex;gap:12px;align-items:center;box-shadow:0 4px 18px rgba(0,0,0,.35)">
    <div style="flex:1">{r.text}</div>
    <button class="action quiet" onclick={() => (activity.reminders = activity.reminders.filter((x) => x.id !== r.id))}>Dismiss</button>
  </div>
{/each}
{#if activity.meeting}
  <div role="alert" style="position:fixed;left:16px;right:16px;bottom:16px;z-index:10;padding:12px 14px;border-radius:8px;background:#2f6f8f;color:#fff;display:flex;gap:12px;align-items:center;flex-wrap:wrap;box-shadow:0 4px 18px rgba(0,0,0,.35)">
    <div style="flex:1 1 200px">{activity.meeting.message + '  ' + activity.meeting.when}</div>
    {#if activity.meeting.can_join}<button class="action quiet" onclick={() => act('join')}>Join</button>{/if}
    <button class="action quiet" onclick={() => act('snooze')}>Snooze 5 min</button>
    <button class="action quiet" onclick={() => act('dismiss')}>Dismiss</button>
  </div>
{/if}
