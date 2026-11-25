<script>
  // DRAFT WORDING: the owner must approve the "Help improve OASIS" consent text below before release.
  import Switch from './Switch.svelte';
  import { describeLearned, exportLabel } from '../learned.js';

  const { invoke } = window.__TAURI__?.core ?? { invoke: async () => { throw new Error('Not running inside OASIS.'); } };

  /** @typedef {{ pattern: string, context: string, label: string, count: number, decided: boolean }} Learned */
  let { active = false } = $props();
  let items = $state(/** @type {Learned[]} */ ([]));
  let share = $state(false);
  let count = $state(0);
  let sure = $state(false); // "Forget everything" waits for a second click, inside the page
  let sureClear = $state(false);
  let problem = $state('');
  let note = $state('');

  async function load() {
    try {
      items = await invoke('learned_list');
      share = await invoke('share_examples_get');
      count = await invoke('examples_count');
      problem = '';
    } catch (e) { problem = String(e); }
  }
  $effect(() => { if (active) load(); });

  /** Run one call, then read everything again. */
  async function act(/** @type {() => Promise<any>} */ fn, /** @type {string | ((r: any) => string)} */ done = '') {
    try { const r = await fn(); note = typeof done === 'function' ? done(r) : done; problem = ''; } catch (e) { problem = String(e); note = ''; }
    sure = false; sureClear = false;
    await load();
  }
  const forget = (/** @type {Learned} */ e) => act(() => invoke('learned_forget', { pattern: e.pattern, context: e.context }));
  const reset = () => (sure ? act(() => invoke('learned_reset'), 'OASIS forgot everything it learned.') : (sure = true));
  const setShare = (/** @type {boolean} */ on) => act(() => invoke('share_examples_set', { on }));
  const exportAll = () => act(() => invoke('examples_export'), (/** @type {string} */ path) => `Saved to ${path}. Send that file to the developer.`);
  const clearAll = () => (sureClear ? act(() => invoke('examples_clear'), 'The examples are deleted.') : (sureClear = true));
</script>

<section class="card" aria-label="What OASIS learned">
  <h2 class="lab">What OASIS learned</h2>
  {#if items.length}
    <ul>
      {#each items as e (e.pattern + e.context)}
        {@const d = describeLearned(e)}
        <li>
          <span class="pat">{e.pattern}</span>
          <span class="meta">{d.where} · {d.what} · {d.times}</span>
          <button type="button" class="quiet" aria-label="Forget {e.pattern}" onclick={() => forget(e)}>Delete</button>
        </li>
      {/each}
    </ul>
    <div class="row">
      <button type="button" class="quiet" class:bad={sure} onclick={reset}>{sure ? 'Click again to forget everything' : 'Forget everything'}</button>
      {#if sure}<button type="button" class="quiet" onclick={() => (sure = false)}>Cancel</button>{/if}
    </div>
  {:else}
    <p class="hint">Nothing yet. When you say a short command and OASIS is not sure whether to run it or type it, it remembers your choice here, so it stops asking. Each one shows what you said (in a general form), where, and what OASIS does.</p>
  {/if}

  <h2 class="lab sub">Help improve OASIS</h2>
  <div class="share">
    <div class="rtext">
      <div class="rname">Share anonymous command examples</div>
      <div class="hint">Keeps only the shape of short commands (for example "set volume to &lt;N&gt;"), never your words, apps, windows, audio or dictation. Nothing is sent automatically: you export a file and send it to the developer yourself.</div>
    </div>
    <Switch checked={share} label="Share anonymous command examples" onchange={setShare} />
  </div>
  <div class="row">
    <button type="button" class="quiet" disabled={!count} onclick={exportAll}>{exportLabel(count)}</button>
    <button type="button" class="quiet" class:bad={sureClear} disabled={!count} onclick={clearAll}>{sureClear ? 'Click again to delete' : 'Delete examples'}</button>
    {#if sureClear}<button type="button" class="quiet" onclick={() => (sureClear = false)}>Cancel</button>{/if}
  </div>
  {#if problem}<p class="problem" role="alert">{problem}</p>{:else if note}<p class="hint" role="status">{note}</p>{/if}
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
  .quiet:disabled { opacity: .4; }
  .quiet.bad { color: var(--bad); border-color: var(--bad); }
</style>
