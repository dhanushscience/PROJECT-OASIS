<script>
  import { onMount, tick } from 'svelte';
  import { openSettings } from '../settings.svelte.js';

  // Something to book, order or buy was asked for, and Goals has no model: say what to do.
  // Shown again each time it is asked for; "Not now" only closes it.
  const tauri = /** @type {any} */ (window).__TAURI__;
  let open = $state(false);
  /** @type {HTMLButtonElement | undefined} */
  let mainBtn = $state();

  onMount(() => {
    if (!tauri) return;
    const off = tauri.event.listen('engine-event', (/** @type {{ payload: any }} */ { payload: e }) => {
      if (e.type !== 'goals_off') return;
      open = true;
      tick().then(() => mainBtn?.focus());
    });
    return () => off.then((/** @type {() => void} */ f) => f());
  });

  function setUp() {
    open = false;
    openSettings('screen');
  }
  function esc(/** @type {KeyboardEvent} */ e) {
    if (!open || e.key !== 'Escape') return;
    e.preventDefault(); e.stopPropagation(); open = false;
  }
</script>

<svelte:window onkeydowncapture={esc} />

<div class="scrim" class:open inert={!open} role="presentation" onclick={(e) => e.target === e.currentTarget && (open = false)}>
  <div class="box" role="dialog" aria-modal="true" aria-labelledby="goals-off-title" aria-describedby="goals-off-body">
    <h2 id="goals-off-title">Goals are off</h2>
    <p id="goals-off-body">To book or order something for you, OASIS needs a bigger model. In Settings, Screen control, Goals, choose a provider and add its API key. Ollama and LM Studio run on this PC and need no key.</p>
    <div class="btns">
      <button class="quiet" onclick={() => (open = false)}>Not now</button>
      <button bind:this={mainBtn} class="go" onclick={setUp}>Set up Goals</button>
    </div>
  </div>
</div>

<style>
  .scrim { position: fixed; inset: 0; z-index: 190; display: flex; align-items: center; justify-content: center; padding: 24px; background: rgb(20 20 24 / .45);
    opacity: 0; visibility: hidden; transition: opacity .18s var(--ease), visibility 0s linear .18s; }
  .scrim.open { opacity: 1; visibility: visible; transition-delay: 0s; }
  .box { width: min(480px, 100%); padding: 24px; background: var(--surface); border: 1px solid var(--line); border-radius: var(--r-panel); box-shadow: 0 24px 60px var(--shadow);
    transform: translateY(8px) scale(.98); transition: transform .22s var(--ease); }
  .scrim.open .box { transform: none; }
  h2 { margin: 0 0 8px; font-size: 18px; font-weight: 700; letter-spacing: -.02em; }
  p { margin: 0 0 12px; font-size: 14px; line-height: 1.5; color: var(--muted); }
  .btns { display: flex; flex-wrap: wrap; justify-content: flex-end; gap: 10px; }
  button { height: 38px; padding: 0 18px; border-radius: var(--r-pill); font-size: 13px; font-weight: 600; }
  button:disabled { opacity: .5; }
  .quiet { border: 1px solid var(--line); background: transparent; color: var(--ink); }
  .go { border: 0; background: var(--signal); color: var(--on-signal); }
  button:focus-visible { outline: 2px solid var(--signal); outline-offset: 2px; }
</style>
