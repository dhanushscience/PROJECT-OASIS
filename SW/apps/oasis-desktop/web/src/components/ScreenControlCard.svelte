<script>
  // Screen control (test, stage 2): D1-Omni sorts a spoken command and picks what to click in the window
  // in front. This card shows what it did and lets the owner mark each one right or wrong.
  import Head from './Head.svelte';
  import Switch from './Switch.svelte';

  /** @type {{ on: boolean, onchange: (on: boolean) => void }} */
  let { on, onchange } = $props();
  const { invoke } = window.__TAURI__?.core ?? { invoke: async () => { throw new Error('Not running inside OASIS.'); } };

  let runs = $state(/** @type {any[]} */ ([]));
  let phase = $state('off');
  let problem = $state('');

  const STATE = {
    off: 'Off.',
    missing: 'Model not found. Put d1-omni-600M-Q8_0.gguf in Models\llm\d1-omni.',
    loading: 'Starting D1-Omni…',
    ready: 'Ready · D1-Omni 600M on this computer. Say click, type, press, next or previous: OASIS acts in the window in front. Delete, send and close ask first. ✓ / ✗: did it do the right thing?',
  };

  async function refresh() {
    try { phase = await invoke('screen_control_status'); runs = await invoke('screen_control_recent'); problem = ''; } catch (e) { problem = String(e); }
  }
  async function mark(/** @type {string} */ id, /** @type {boolean} */ ok) {
    try { await invoke('screen_control_verdict', { id, ok }); await refresh(); } catch (e) { problem = String(e); }
  }

  $effect(() => {
    if (!on) { phase = 'off'; return; }
    refresh();
    const t = setInterval(refresh, 2000);
    return () => clearInterval(t);
  });
</script>

<section class="group" aria-label="Screen control (test)">
  <Head title="Screen control (test)" text={STATE[/** @type {keyof typeof STATE} */ (phase)] ?? phase}>
    <Switch checked={on} label="Screen control (test)" {onchange} />
  </Head>
  {#if on && runs.length}
    <ul class="runs" aria-label="Last spoken phrases">
      {#each runs as r (r.id)}
        <li class="run">
          <span class="heard">“{r.heard}”</span>
          <span class="what mono">
            {#if r.kind}{r.kind} {Number(r.confidence).toFixed(2)} →{/if} {#if r.chosen}{r.did ?? ''} {r.chosen}{:else if r.error}{r.error}{:else}normal voice{/if}
            · {r.ms} ms
          </span>
          <span class="mark">
            <button type="button" class="quiet" class:on={r.verdict === 'right'} aria-pressed={r.verdict === 'right'} aria-label="Right" title="Right" onclick={() => mark(r.id, true)}>✓</button>
            <button type="button" class="quiet" class:on={r.verdict === 'wrong'} aria-pressed={r.verdict === 'wrong'} aria-label="Wrong" title="Wrong" onclick={() => mark(r.id, false)}>✗</button>
          </span>
        </li>
      {/each}
    </ul>
  {/if}
  {#if problem}<span class="problem" role="alert">{problem}</span>{/if}
</section>

<style>
  .runs { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 6px; }
  .run { display: grid; grid-template-columns: minmax(0, 1fr) auto auto; gap: 10px; align-items: center; }
  .what { max-width: 55%; overflow: hidden; text-overflow: ellipsis; }
  .heard { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .what { font-size: 11px; opacity: .75; white-space: nowrap; }
  .mark { display: flex; gap: 4px; }
  .mark .on { outline: 2px solid currentColor; }
</style>
