<script>
  import Switch from './Switch.svelte';
  import { describeDirect } from '../learned.js';

  const { invoke } = window.__TAURI__?.core ?? { invoke: async () => { throw new Error('Not running inside OASIS.'); } };

  let { active = false } = $props();
  let on = $state(true);
  let apps = $state(/** @type {[string, number][]} */ ([]));
  let sure = $state(false); // "Forget all" waits for a second click, inside the page
  let problem = $state('');

  async function load() {
    try {
      on = await invoke('smart_typing_get');
      apps = await invoke('smart_typing_list');
      problem = '';
    } catch (e) { problem = String(e); }
  }
  $effect(() => { if (active) load(); });

  /** Run one call, then read everything again. */
  async function act(/** @type {() => Promise<any>} */ fn) {
    try { await fn(); problem = ''; } catch (e) { problem = String(e); }
    sure = false;
    await load();
  }
  const setOn = (/** @type {boolean} */ v) => act(() => invoke('smart_typing_set', { on: v }));
  const forget = (/** @type {string} */ app) => act(() => invoke('smart_typing_forget', { app }));
  const forgetAll = () => (sure ? act(() => invoke('smart_typing_forget', {})) : (sure = true));
</script>

<section class="card" aria-label="Smart typing">
  <h2 class="lab">Smart typing</h2>
  <div class="share">
    <div class="rtext">
      <div class="rname">Check that text really arrived, and type it directly if an app ignores the paste</div>
      <div class="hint">OASIS learns this for each app on this PC and keeps no text, only program names and counts.</div>
    </div>
    <Switch checked={on} label="Smart typing" onchange={setOn} />
  </div>

  <h2 class="lab sub">Apps typed directly</h2>
  {#if apps.length}
    <ul>
      {#each apps as a (a[0])}
        {@const d = describeDirect(a)}
        <li>
          <span class="pat">{d.name}</span>
          <span class="meta">{d.what}</span>
          <button type="button" class="quiet" aria-label="Forget {d.name}" onclick={() => forget(a[0])}>Forget</button>
        </li>
      {/each}
    </ul>
    <div class="row">
      <button type="button" class="quiet" class:bad={sure} onclick={forgetAll}>{sure ? 'Click again to forget all' : 'Forget all'}</button>
      {#if sure}<button type="button" class="quiet" onclick={() => (sure = false)}>Cancel</button>{/if}
    </div>
  {:else}
    <p class="hint">No app needed this so far.</p>
  {/if}
  {#if problem}<p class="problem" role="alert">{problem}</p>{/if}
</section>

<style>
  .card { flex: none; border: 1px solid var(--line); background: var(--surface); border-radius: var(--r-card); padding: 14px 18px; }
  .lab { margin: 0 0 8px; font: 500 11px/1.3 var(--mono); letter-spacing: .1em; text-transform: uppercase; color: var(--muted); }
  .lab.sub { margin-top: 20px; }
  .hint { margin: 2px 0 0; font-size: 12px; line-height: 1.45; color: var(--muted); max-width: 72ch; }
  .problem { margin: 8px 0 0; font-size: 12px; color: var(--bad); }
  .rname { font-size: 14px; font-weight: 600; color: var(--ink); }
  .share { display: flex; align-items: center; gap: 16px; }
  .rtext { flex: 1; min-width: 0; }
  ul { margin: 0; padding: 0; list-style: none; border-top: 1px solid var(--line); }
  li { display: grid; grid-template-columns: minmax(0, 1fr) auto auto; align-items: center; gap: 14px; padding: 8px 6px; border-bottom: 1px solid var(--hair); }
  .pat { font-size: 14px; color: var(--ink); overflow-wrap: anywhere; }
  .meta { font-size: 12px; color: var(--muted); white-space: nowrap; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; margin-top: 12px; }
  .quiet { height: 30px; padding: 0 12px; border-radius: var(--r-pill); border: 1px solid var(--line); background: var(--surface); color: var(--ink); font-size: 12px; font-weight: 600; white-space: nowrap; }
  .quiet.bad { color: var(--bad); border-color: var(--bad); }
</style>
