<script>
  // Screen control (test, stage 1): D1-Omni sorts each spoken phrase; this card shows what it would do
  // and lets the owner mark each one right or wrong. Nothing on screen is clicked yet.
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
    ready: 'Ready · D1-Omni 600M on this computer. Phrases that start like a command (click, type, press, open, next…) are sorted; nothing is clicked in this stage. ✓ / ✗ judge only the kind.',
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
            {#if r.error}{r.error}{:else}{r.kind} {Number(r.confidence).toFixed(2)} → {r.route === 'screen' ? 'would use screen control' : 'normal voice'}{/if}
            · {r.ms} ms
          </span>
          <span class="mark">
            <button type="button" class="quiet" class:on={r.verdict === 'right'} aria-pressed={r.verdict === 'right'} aria-label="Kind is right" title="Kind is right" onclick={() => mark(r.id, true)}>✓</button>
            <button type="button" class="quiet" class:on={r.verdict === 'wrong'} aria-pressed={r.verdict === 'wrong'} aria-label="Kind is wrong" title="Kind is wrong" onclick={() => mark(r.id, false)}>✗</button>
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
  .heard { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .what { font-size: 11px; opacity: .75; white-space: nowrap; }
  .mark { display: flex; gap: 4px; }
  .mark .on { outline: 2px solid currentColor; }
</style>
