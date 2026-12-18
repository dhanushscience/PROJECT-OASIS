<script>
  // Mr. Science inside the application: a card in the corner that says what to do at the guide's
  // current step and pulses the control it is about. It finds that control by a `data-guide` mark on
  // the real control, never by where it sits; with no such control he just talks.
  import { onMount } from 'svelte';
  import MrScience from './MrScience.svelte';
  import { guide, startGuide, send, at } from '../guide/onboarding.svelte.js';
  import { LINES, BLOCKED, DOWNLOAD, REFUSED, PRESS_STAGES, WAITS } from '../guide/lines.js';
  import { models } from '../models.svelte.js';
  import { status } from '../status.svelte.js';
  import { sure } from '../confirm.svelte.js';

  const tauri = /** @type {any} */ (window).__TAURI__;
  const invoke = (/** @type {string} */ c, /** @type {object} */ a = {}) => tauri.core.invoke(c, a);

  const running = $derived(guide.loaded && (guide.status === 'running' || guide.status === 'new'));
  const here = $derived(running && ['device', 'first_press', 'voice_key'].includes(guide.step));

  /** What button 2 said when it would not run. */
  let refused = $state('');
  // The first press only shows the labels; the second, while they show, runs the button. The engine says
  // when the labels come and go, so the card can say which half is next. `missed`: they closed unused.
  let labels = $state(false);
  let missed = $state(false);
  $effect(() => { guide.step; refused = ''; labels = false; missed = false; });
  onMount(() => {
    const off = tauri?.event.listen('engine-event', (/** @type {{ payload: { type: string } }} */ { payload: e }) => {
      if (!at('first_press')) return;
      if (e.type === 'show_labels') { labels = true; missed = false; }
      else if (e.type === 'hide_labels' && labels) { labels = false; missed = true; }
    });
    return () => off?.then((/** @type {() => void} */ f) => f());
  });

  const blocked = $derived(guide.blocked ? /** @type {Record<string, string>} */ (BLOCKED)[guide.blocked] : '');
  const text = $derived.by(() => {
    if (refused) return refused;
    if (blocked) return blocked;
    if (guide.step === 'device') return LINES.device[status.engine?.pad_name ? 1 : 0];
    if (guide.step === 'first_press') return LINES.first_press[labels ? 1 : missed ? 2 : 0];
    return /** @type {Record<string, string[]>} */ (LINES)[guide.step]?.[0] ?? '';
  });

  // The main button, in the card's bottom-right corner on every step. On a step that a press or the pad
  // moves on, it waits there and says why, so it is never searched for.
  /** @type {{ label: string, run?: () => void, why?: string }} */
  const primary = $derived.by(() => {
    if (guide.step === 'voice_key') return blocked ? { label: 'Got it', why: WAITS.blocked } : { label: 'Got it', run: () => send('next') };
    return { label: 'Next', why: guide.step === 'device' ? WAITS.device : WAITS.press };
  });
  /** @type {HTMLButtonElement | undefined} */
  let goButton = $state();
  $effect(() => { if (here && primary.run) goButton?.focus({ preventScroll: true }); });
  const mood = $derived(refused || blocked ? 'retry' : guide.step === 'first_press' ? 'point' : guide.step === 'voice_key' ? 'idle' : 'idle');

  // The last word, shown once when the guide finishes while this window is open.
  let finished = $state(false);
  let seenRunning = false;
  $effect(() => {
    if (running) seenRunning = true;
    else if (guide.status === 'complete' && seenRunning) { seenRunning = false; finished = true; setTimeout(() => (finished = false), 9000); }
  });

  // Pulse the control the step is about.
  const TARGET = /** @type {Record<string, string>} */ ({ device: 'device', first_press: 'button-2' });
  $effect(() => {
    const name = here ? TARGET[guide.step] : '';
    if (!name) return;
    const found = [...document.querySelectorAll(`[data-guide="${name}"]`)];
    found.forEach((el) => el.classList.add('guide-pulse'));
    return () => found.forEach((el) => el.classList.remove('guide-pulse'));
  });

  // Before the first press, on a PC with data from an earlier release: button 2 is in use, or there
  // is no way to press a button. Asked once, in one pop-up (beta testers only; a fresh install never sees it).
  let asking = false;
  $effect(() => {
    if (!(at('first_press') && guide.ask) || asking) return;
    asking = true;
    const parts = [
      guide.button_used ? 'Button 2 will open the OASIS website for this demo, then be cleared. What it does now is replaced.' : '',
      !guide.keyboard && guide.has_device !== true ? 'Keyboard keys will be switched on, so you can press a button without the OASIS pad.' : '',
    ].filter(Boolean);
    sure({ title: 'Change this for the demo?', body: parts.join(' '), yes: 'Go ahead', keep: 'Skip this part' }).then(async (ok) => {
      if (ok) await invoke('onboarding_prepare_press').catch((/** @type {unknown} */ e) => (refused = String(e)));
      else send('skip_step');
      asking = false;
    });
  });

  // Voice is switched on when the voice part begins. The talk key is not touched: button 1 is the default.
  let voiceOn = false;
  $effect(() => {
    if (!at('voice_key') || voiceOn) return;
    voiceOn = true;
    invoke('set_setting', { id: 'voice.enabled', value: true }).catch(() => {});
  });

  onMount(startGuide);

  const waiting = $derived(guide.loaded && guide.status === 'waiting_for_voice');
  const download = $derived.by(() => {
    const info = /** @type {any} */ (models.info);
    if (!info) return '';
    const line = /** @type {Record<string, string>} */ (DOWNLOAD)[info.phase] ?? '';
    return info.phase === 'downloading' && info.total_mb ? `${line} ${Math.round((info.done_mb / info.total_mb) * 100)}%` : line;
  });
</script>

<svelte:window onkeydown={(e) => here && e.key === 'Escape' && !e.defaultPrevented && send('skip_all')} />

{#if here}
  <aside class="guide" aria-label="Getting Started">
    <div class="who"><MrScience {mood} scale={4} /></div>
    <div class="say">
      <button class="x" aria-label="Close the guide" title="Close the guide (Settings › Show me again brings it back)" onclick={() => send('skip_all')}>×</button>
      {#key text}<p class="bubble" role="status">{text}</p>{/key}
      {#if guide.step === 'first_press'}
        <!-- the two halves of a press: the current one is marked, the done one ticked -->
        <ol class="stages" aria-label="Two presses">
          {#each PRESS_STAGES as name, i}
            <li class:now={(labels ? 1 : 0) === i} class:done={labels && i === 0} aria-current={(labels ? 1 : 0) === i ? 'step' : undefined}>
              <span class="n" aria-hidden="true">{#if labels && i === 0}<svg viewBox="0 0 12 12"><path d="M2.5 6.2l2.3 2.3 4.7-4.9" /></svg>{:else}{i + 1}{/if}</span>{name}
            </li>
          {/each}
        </ol>
        {#if guide.keyboard && guide.chord}
          <div class="chord"><span>Button 2 on your keyboard</span><kbd>{guide.chord}</kbd></div>
        {/if}
      {/if}
      {#if guide.blocked === 'no_microphone'}
        <button class="quiet" onclick={() => invoke('onboarding_open_mic_settings').catch(() => {})}>Windows microphone settings</button>
      {/if}
      <!-- quiet ways out on the left; the main button always in the bottom-right corner, why it waits beside it -->
      <div class="acts">
        <span class="lead">
          {#if guide.step === 'device'}<button class="plain" onclick={() => send('device_answer', false)}>Use the keyboard instead</button>{/if}
          <button class="plain" onclick={() => send('skip_step')}>Skip</button>
        </span>
        {#if primary.why}<span class="why" id="guide-why">{primary.why}</span>{/if}
        <button bind:this={goButton} class="go" disabled={!primary.run} aria-describedby={primary.why ? 'guide-why' : undefined} onclick={() => primary.run?.()}>{primary.label}</button>
      </div>
    </div>
  </aside>
{:else if finished}
  <aside class="guide" aria-label="Getting Started">
    <div class="who"><MrScience mood="success" scale={4} /></div>
    <div class="say">
      <button class="x" aria-label="Close" title="Close" onclick={() => (finished = false)}>×</button>
      <p class="bubble" role="status">{LINES.done[0]}</p>
    </div>
  </aside>
{:else if waiting && download}
  <!-- the voice part waits for a model: one quiet row that says how the download is doing -->
  <aside class="wait" aria-label="Getting Started">
    <span class="lock" aria-hidden="true"><svg viewBox="0 0 24 24"><path d="M7 11V8a5 5 0 0 1 10 0v3M6 11h12v9H6z" /></svg></span>
    <span class="wtext"><b>Voice guide comes next.</b> {download}</span>
    <button class="plain" onclick={() => send('skip_all')}>Dismiss</button>
  </aside>
{/if}

<style>
  /* low on the left of the stage: clear of the Configure panel's Save, which sits bottom right */
  .guide { position: fixed; z-index: 40; left: 248px; bottom: 36px; width: min(460px, calc(100vw - 264px)); min-width: 300px; display: flex; align-items: flex-end; gap: 12px; animation: in .24s var(--ease); }
  .who { flex: none; }
  .say { position: relative; display: flex; flex-direction: column; align-items: flex-start; gap: 10px; padding: 16px 18px; border-radius: 20px 20px 20px 4px; background: var(--surface); border: 1px solid var(--line); box-shadow: 0 12px 34px var(--shadow); }
  /* close: small, top right of the bubble; the text keeps clear of it */
  .x { position: absolute; top: 6px; right: 6px; width: 24px; height: 24px; padding: 0; border: 0; border-radius: var(--r-pill); background: transparent; color: var(--muted); font-size: 18px; line-height: 1; }
  .x:hover { background: var(--hair); color: var(--ink); }
  .x:focus-visible { outline: 2px solid var(--ink); outline-offset: 1px; }
  .bubble { margin: 0; padding-right: 18px; font-size: 16px; font-weight: 600; line-height: 1.35; letter-spacing: -.01em; animation: in .24s var(--ease); }
  .chord { display: flex; align-items: center; gap: 10px; font-size: 12px; color: var(--muted); }
  kbd { padding: 4px 10px; border-radius: 8px; background: var(--ink); color: var(--inv); font: 600 13px/1.2 var(--mono); }
  /* the first press in two halves: see the labels, then run it */
  .stages { display: flex; flex-wrap: wrap; gap: 6px; margin: 0; padding: 0; list-style: none; }
  .stages li { display: flex; align-items: center; gap: 7px; height: 28px; padding: 0 12px 0 5px; border-radius: var(--r-pill); border: 1px solid var(--line); font-size: 13px; font-weight: 500; color: var(--muted); transition: border-color .24s var(--ease), color .24s var(--ease); }
  .stages .n { width: 19px; height: 19px; display: grid; place-items: center; border-radius: 50%; background: var(--sunk); font: 600 11px/1 var(--mono); color: var(--muted); }
  .stages .n svg { width: 11px; height: 11px; fill: none; stroke: currentColor; stroke-width: 1.8; stroke-linecap: round; stroke-linejoin: round; }
  .stages .now { border-color: var(--signal); color: var(--ink); font-weight: 600; }
  .stages .now .n { background: var(--signal); color: var(--on-signal); }
  .stages .done .n { background: var(--ok); color: #fff; }
  .quiet { height: 36px; padding: 0 14px; border-radius: var(--r-row); border: 1.5px solid var(--line); background: transparent; font-size: 13px; font-weight: 600; }
  .quiet:hover { border-color: var(--ink); }
  /* the action row: the same main button as the welcome window, in the bottom-right corner */
  .acts { align-self: stretch; display: flex; flex-wrap: wrap; align-items: center; justify-content: flex-end; gap: 8px 12px; margin-top: 2px; }
  .lead { margin-right: auto; display: flex; align-items: center; gap: 10px; }
  .why { font-size: 12px; line-height: 1.35; color: var(--muted); text-align: right; }
  .go { flex: none; height: 44px; min-width: 132px; padding: 0 24px; border: 0; border-radius: var(--r-bar); background: var(--signal); color: var(--on-signal); font-size: 15px; font-weight: 600; transition: background-color .24s var(--ease); }
  .go:hover:not(:disabled) { background: var(--signal-deep); }
  .plain { height: 32px; padding: 0 4px; border: 0; background: transparent; font-size: 13px; color: var(--muted); text-decoration: underline; text-underline-offset: 3px; }
  .plain:hover { color: var(--ink); }
  button:disabled { opacity: .4; cursor: default; }
  .go:disabled { opacity: .45; }

  .wait { position: fixed; z-index: 40; left: 248px; bottom: 36px; max-width: 460px; display: flex; align-items: center; gap: 10px; padding: 10px 14px; border-radius: var(--r-row); background: var(--surface); border: 1px solid var(--line); box-shadow: 0 8px 24px var(--shadow); font-size: 13px; color: var(--muted); }
  .wait b { color: var(--ink); font-weight: 600; }
  .lock { flex: none; width: 18px; height: 18px; }
  .lock svg { width: 18px; height: 18px; fill: none; stroke: currentColor; stroke-width: 1.8; stroke-linecap: round; stroke-linejoin: round; }
  .wtext { min-width: 0; }

  /* the control the step is about: a soft ring that breathes, in the app's own orange */
  :global(.guide-pulse) { animation: guide-pulse 1.4s ease-in-out infinite; }
  @keyframes -global-guide-pulse { 0%, 100% { box-shadow: 0 0 0 0 var(--halo); } 50% { box-shadow: 0 0 0 9px var(--halo); } }
  @keyframes in { from { opacity: 0; transform: translateY(8px); } }
  @media (prefers-reduced-motion: reduce) { :global(.guide-pulse) { animation: none; box-shadow: 0 0 0 4px var(--halo); } }
</style>
