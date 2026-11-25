<script>
  import { onMount, tick } from 'svelte';
  import { initial, step, bars, padIdText, HINT, REOPEN, OPEN_EVENT, PAIR_WAIT_MS } from '../padPicker.js';

  // The pad picker: opens when OASIS pads are in range and none is trusted (nothing connects until
  // "Pair"), and when the trusted pad's pairing is broken ("Pair again"). Rules: ../padPicker.js.
  const tauri = /** @type {any} */ (window).__TAURI__;
  let s = $state(initial());
  /** @type {HTMLDivElement} */
  let box;
  let waitTimer = 0;
  let closeTimer = 0;

  function dispatch(/** @type {any} */ e) {
    const was = s.open;
    s = step(s, { now: Date.now(), ...e });
    if (s.phase !== 'pairing') clearTimeout(waitTimer);
    if (s.phase === 'paired') {
      clearTimeout(closeTimer);
      closeTimer = window.setTimeout(() => dispatch({ type: 'close' }), 2500);
    }
    // Closed (any way): a hand-opened look at the pads ends, so the trusted pad comes back at once.
    if (was && !s.open) tauri?.core.invoke('browse_pads', { on: false }).catch(() => {});
    if (s.open && !was) tick().then(() => /** @type {HTMLButtonElement | null} */ (box?.querySelector('button.go') ?? box?.querySelector('button'))?.focus());
  }

  onMount(() => {
    if (!tauri) return;
    const off = tauri.event.listen('engine-event', (/** @type {{ payload: any }} */ { payload: e }) => {
      if (e.type === 'pad_found' || e.type === 'pad_pair_failed' || e.type === 'pad_connected') dispatch(e);
    });
    // Settings > Input "Pair a pad": the engine offers the pads in range even with a trusted one.
    const manual = () => {
      tauri.core.invoke('browse_pads', { on: true }).catch(() => {});
      dispatch({ type: 'open' });
    };
    window.addEventListener(OPEN_EVENT, manual);
    return () => { window.removeEventListener(OPEN_EVENT, manual); off.then((/** @type {() => void} */ f) => f()); };
  });

  function pair(/** @type {string} */ id) {
    clearTimeout(waitTimer);
    dispatch({ type: 'pair', id });
    tauri?.core.invoke('pair_pad', { id }).catch(() => {});
    waitTimer = window.setTimeout(() => dispatch({ type: 'timeout' }), PAIR_WAIT_MS);
  }

  function ignore() {
    for (const p of s.pads) tauri?.core.invoke('ignore_pad', { id: p.id }).catch(() => {});
    dispatch({ type: 'ignore' });
  }

  function pairAgain() {
    tauri?.core.invoke('forget_pad').catch(() => {});
    dispatch({ type: 'pair_again' });
  }

  function esc(/** @type {KeyboardEvent} */ e) {
    if (!s.open || e.key !== 'Escape') return;
    e.preventDefault(); e.stopPropagation();
    dispatch({ type: s.phase === 'paired' ? 'close' : 'not_now' });
  }

  const target = $derived(s.pads.find((p) => p.id === s.target));
  const title = $derived(
    { pick: 'Pair your OASIS pad', pairing: 'Pairing…', paired: 'Paired', failed: 'Pairing did not work', refused: 'Pair your pad again' }[s.phase]
  );
</script>

<svelte:window onkeydowncapture={esc} />

<div class="scrim" class:open={s.open} inert={!s.open} role="presentation">
  <div class="box" bind:this={box} role="dialog" aria-modal="true" aria-labelledby="pair-title" aria-describedby="pair-body">
    <h2 id="pair-title">{title}</h2>
    <div id="pair-body" aria-live="polite">
      {#if s.phase === 'refused'}
        <p>{s.reason}</p>
        <p>Pair again forgets this pad on this PC so you can pick it again. First hold Button 1 + 3 on the pad for 4 seconds.</p>
      {:else if s.phase === 'paired'}
        <p>{target?.name ?? 'The pad'} is paired and connected. From now on it connects by itself.</p>
      {:else}
        {#if s.phase === 'failed'}
          <p class="err" role="alert">{s.reason} {HINT}</p>
        {:else if s.phase === 'pairing'}
          <p>Pairing with {padIdText(s.target ?? '')}. This takes a few seconds.</p>
        {:else}
          <p>Only pair with a pad that is yours: once paired, it is the only one this computer connects to.</p>
        {/if}
        {#if s.pads.length}
          <ul class="pads">
            {#each s.pads as p (p.id)}
              {@const n = bars(p.rssi)}
              <li>
                <div class="who">
                  <span class="name">{p.name}</span>
                  <span class="id">{padIdText(p.id)}</span>
                </div>
                <span class="sig" role="img" aria-label={p.rssi === null ? 'Signal unknown' : `Signal ${n} of 4, ${p.rssi} dBm`}>
                  {#each [1, 2, 3, 4] as b}<i class:on={b <= n} style="height: {3 + b * 3}px"></i>{/each}
                  {#if p.rssi !== null}<small>{p.rssi} dBm</small>{/if}
                </span>
                <button class="go" disabled={s.phase === 'pairing'} onclick={() => pair(p.id)}>
                  {s.phase === 'pairing' && s.target === p.id ? 'Pairing…' : s.phase === 'failed' && s.target === p.id ? 'Try again' : 'Pair'}
                </button>
              </li>
            {/each}
          </ul>
        {:else}
          <p class="looking">Looking for OASIS pads nearby…</p>
        {/if}
        {#if s.phase === 'pick'}<p class="hint">Pad not listed, or pairing fails? {HINT}</p>{/if}
      {/if}
    </div>
    {#if s.phase !== 'paired' && s.phase !== 'pairing'}<p class="hint">Ignore or Not now closes this. {REOPEN}</p>{/if}
    <div class="btns">
      {#if s.phase === 'refused'}
        <button class="later" onclick={() => dispatch({ type: 'not_now' })}>Not now</button>
        <button class="go" onclick={pairAgain}>Pair again</button>
      {:else if s.phase === 'paired'}
        <button class="go" onclick={() => dispatch({ type: 'close' })}>Done</button>
      {:else}
        {#if s.pads.length && s.phase !== 'pairing'}<button class="later" onclick={ignore}>Ignore</button>{/if}
        <button class="later" onclick={() => dispatch({ type: 'not_now' })}>Not now</button>
      {/if}
    </div>
  </div>
</div>

<style>
  .scrim { position: fixed; inset: 0; z-index: 185; display: flex; align-items: center; justify-content: center; padding: 24px; background: rgb(20 20 24 / .45);
    opacity: 0; visibility: hidden; transition: opacity .18s var(--ease), visibility 0s linear .18s; }
  .scrim.open { opacity: 1; visibility: visible; transition-delay: 0s; }
  .box { width: min(480px, 100%); padding: 24px; background: var(--surface); border: 1px solid var(--line); border-radius: var(--r-panel); box-shadow: 0 24px 60px var(--shadow);
    transform: translateY(8px) scale(.98); transition: transform .22s var(--ease); }
  .scrim.open .box { transform: none; }
  h2 { margin: 0 0 8px; font-size: 18px; font-weight: 700; letter-spacing: -.02em; }
  p { margin: 0 0 14px; font-size: 14px; line-height: 1.5; color: var(--muted); }
  .err { color: var(--ink); }
  .hint, .looking { font-size: 13px; }
  .pads { list-style: none; margin: 0 0 14px; padding: 0; border: 1px solid var(--line); border-radius: 12px; max-height: 240px; overflow-y: auto; }
  .pads li { display: flex; align-items: center; gap: 12px; padding: 10px 12px; }
  .pads li + li { border-top: 1px solid var(--line); }
  .who { flex: 1; min-width: 0; display: flex; flex-direction: column; }
  .name { font-size: 14px; font-weight: 600; color: var(--ink); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .id { font-size: 12px; color: var(--muted); font-variant-numeric: tabular-nums; }
  .sig { display: flex; align-items: flex-end; gap: 2px; color: var(--muted); }
  .sig i { width: 4px; border-radius: 1px; background: var(--line); }
  .sig i.on { background: var(--signal); }
  .sig small { margin-left: 6px; font-size: 12px; font-variant-numeric: tabular-nums; }
  .btns { display: flex; justify-content: flex-end; gap: 10px; }
  button { height: 38px; padding: 0 18px; border-radius: var(--r-pill); font-size: 13px; font-weight: 600; }
  .pads button { height: 32px; padding: 0 14px; }
  .later { border: 1px solid var(--line); background: transparent; color: var(--ink); }
  .go { border: 0; background: var(--signal); color: var(--on-signal); }
  .go:disabled { opacity: .55; }
  button:focus-visible { outline: 2px solid var(--signal); outline-offset: 2px; }
</style>
