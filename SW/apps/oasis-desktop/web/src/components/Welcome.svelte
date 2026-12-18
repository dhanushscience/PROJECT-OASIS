<script>
  // The first-run welcome window: the small window that opens in place of the application.
  // It shows what OASIS does before it says it, then asks the two or three things the guide needs.
  // Which screen is up comes from the guide's one state (guide/onboarding.svelte.js), never from here.
  import { onMount, tick } from 'svelte';
  import MrScience from './MrScience.svelte';
  import TryCommands from './TryCommands.svelte';
  import DemoDesk from './DemoDesk.svelte';
  import { HUES } from '../hues.js';
  import { guide, startGuide, send } from '../guide/onboarding.svelte.js';
  import { LINES, BLOCKED, DOWNLOAD, PITCH, PITCH_PARTS, PITCH_PARTS_OPEN, WAITS } from '../guide/lines.js';

  const tauri = /** @type {any} */ (window).__TAURI__;
  const invoke = (/** @type {string} */ c, /** @type {object} */ a = {}) => tauri.core.invoke(c, a);
  const theme = document.documentElement.dataset.theme === 'dark' ? 'dark' : 'light';
  const closeWindow = () => tauri?.window.getCurrentWindow().close();

  /** The opening demo has been seen; the device question is up. */
  let asked = $state(false);
  /** Which idea the opening demo plays: 0 dictates, 1 opens an app. */
  let scene = $state(/** @type {0 | 1} */ (0));
  const parts = $derived(scene === 0 ? PITCH_PARTS : PITCH_PARTS_OPEN);
  const screen = $derived(!guide.loaded || (guide.step === 'welcome' && !asked) ? 'intro' : guide.step === 'welcome' ? 'device' : guide.step);

  // The model download, said in one plain line on every screen. Read only: the guide never starts or stops it.
  let models = $state(/** @type {any} */ (null));
  const download = $derived.by(() => {
    if (!models) return '';
    const text = /** @type {Record<string, string>} */ (DOWNLOAD)[models.phase] ?? '';
    return models.phase === 'downloading' && models.total_mb ? `${text} ${Math.round((models.done_mb / models.total_mb) * 100)}%` : text;
  });

  // Browser: the installed ones, with the saved choice marked.
  let browsers = $state(/** @type {{ value: string, label: string }[]} */ ([]));
  let browser = $state('');
  let savedBrowser = '';

  onMount(async () => {
    startGuide();
    if (!tauri) return;
    tauri.event.listen('models-status', (/** @type {{ payload: any }} */ e) => (models = e.payload));
    try { models = await invoke('models_status'); } catch { /* the line stays empty */ }
    try {
      const reply = await invoke('settings_fields');
      const field = reply.sections.flatMap((/** @type {any} */ s) => s.fields).find((/** @type {any} */ f) => f.id === 'preferences.browser');
      browsers = field?.options.filter((/** @type {any} */ o) => o.value) ?? [];
      browser = savedBrowser = field?.value || browsers[0]?.value || '';
      const micField = reply.sections.flatMap((/** @type {any} */ s) => s.fields).find((/** @type {any} */ f) => f.id === 'voice.microphone');
      mics = micField?.options ?? [];
      mic = savedMic = micField?.value ?? '';
    } catch { /* no list: the step is passed over by the guide when there are fewer than two */ }
  });

  // Microphone: asked before the voice part. The PC's default (the empty choice) is picked first.
  let mics = $state(/** @type {{ value: string, label: string }[]} */ ([]));
  let mic = $state('');
  let savedMic = '';
  let micFound = $state(true);
  $effect(() => {
    if (screen !== 'microphone') return;
    invoke('onboarding_check_mic').then((/** @type {{ names: string[] }} */ r) => (micFound = r.names.length > 0)).catch(() => {});
  });
  async function micChosen() {
    if (mic !== savedMic) await invoke('set_setting', { id: 'voice.microphone', value: mic }).catch(() => {});
    send('next');
  }

  // Vertical or horizontal pop-up: one click sets the overlay, the voice pop-up and the keys, and moves on.
  const LAYOUTS = [
    { vertical: false, name: 'Horizontal', where: 'Along the bottom', keys: ['F1', 'F2', 'F3'] },
    { vertical: true, name: 'Vertical', where: 'At the left edge', keys: ['`', 'Tab', 'Caps'] },
  ];
  let layoutNote = $state('');
  async function layoutChosen(/** @type {boolean} */ vertical) {
    layoutNote = '';
    try {
      await invoke('onboarding_layout', { vertical });
      send('next');
    } catch (e) {
      layoutNote = String(e);
    }
  }

  async function browserChosen() {
    if (browser && browser !== savedBrowser) await invoke('set_setting', { id: 'preferences.browser', value: browser }).catch(() => {});
    send('browser_chosen');
  }

  // Groq, only on a PC too light for a local model. Pressing Test is the consent: it is the first thing that sends anything.
  let key = $state('');
  let testing = $state(false);
  let passed = $state(false);
  let groqNote = $state('');
  async function testKey() {
    testing = true;
    groqNote = '';
    try {
      await invoke('set_groq_key', { key });
      const result = await invoke('onboarding_test_groq');
      passed = result.ok;
      groqNote = result.text;
      if (!passed) await invoke('set_groq_key', { key: '' }); // a key that failed is not kept
    } catch (e) {
      passed = false;
      groqNote = String(e);
    }
    testing = false;
  }
  async function useGroq() {
    await invoke('set_setting', { id: 'voice.stt_provider', value: 1 }).catch(() => {});
    send('groq_done');
  }

  // The exit: he hops off the window, then it closes and the application takes its place.
  let leaving = $state(false);
  function leave() {
    leaving = true;
    setTimeout(closeWindow, matchMedia('(prefers-reduced-motion: reduce)').matches ? 0 : 620);
  }

  // The one main button, always in the footer's right corner (testers looked for it). A question
  // answered by its own choice has nothing for it to do, so there it waits and says why beside it.
  /** @type {{ label: string, run?: () => void, why?: string }} */
  const primary = $derived.by(() => {
    switch (screen) {
      case 'intro': return { label: scene === 0 ? 'Next' : 'Get started', run: () => (scene === 0 ? (scene = 1) : (asked = true)) };
      case 'device': case 'layout': return { label: 'Next', why: WAITS.choose };
      case 'browser': return { label: 'Next', run: browserChosen };
      case 'microphone': return { label: 'Next', run: micChosen };
      case 'groq': return passed ? { label: 'Use Groq', run: useGroq } : { label: 'Use Groq', why: WAITS.test };
      case 'try_commands': return { label: 'Finish', run: () => send('next') };
      default: return { label: 'Open OASIS', run: leaving ? undefined : leave };
    }
  });
  const back = $derived(
    screen === 'device' ? () => (asked = false)
    : ['layout', 'browser', 'microphone', 'groq'].includes(screen) ? () => send('back')
    : screen === 'intro' && scene === 1 ? () => (scene = 0)
    : null,
  );

  // Focus on the main button on each screen, so Enter goes on. Not in the practice: dictated words land
  // there, and not on the Groq screen, where the key field comes first.
  /** @type {HTMLButtonElement | undefined} */
  let goButton = $state();
  $effect(() => {
    screen; scene;
    if (screen !== 'try_commands' && screen !== 'groq') tick().then(() => goButton?.focus());
  });
  function onKey(/** @type {KeyboardEvent} */ e) {
    if (e.key === 'Escape') send('skip_all');
    // Enter on a button or field already does that control's own thing
    else if (e.key === 'Enter' && screen !== 'try_commands' && !(e.target instanceof HTMLButtonElement || e.target instanceof HTMLInputElement)) primary.run?.();
  }
</script>

<svelte:window onkeydown={onKey} />

<main>
  <header data-tauri-drag-region>
    <img class="logo" src={theme === 'dark' ? './oasis-logo-paper.png' : './oasis-logo-ink.png'} alt="OASIS" data-tauri-drag-region />
    <button class="x" aria-label="Close" onclick={closeWindow}>
      <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18" /></svg>
    </button>
  </header>

  {#if screen === 'intro'}
    <div class="words">
      <h1>{PITCH[0]} {PITCH[1]}</h1>
      <!-- the three parts light up as the demo below acts each one out (the same 8 s loop) -->
      {#key scene}<p class:open={scene === 1}><span class="b1">{parts[0]}</span> <span class="b2">{parts[1]}</span> <span class="b3">{parts[2]}</span></p>{/key}
    </div>
    <div class="show"><DemoDesk {scene} /></div>
  {:else if screen === 'try_commands'}
    <!-- after the voice part: he says it in one line on top, the practice fills the stage under it -->
    <div class="talk practice">
      <div class="line"><MrScience scale={2} /><div class="bubble">{LINES.try_commands[0]}</div></div>
      <div class="tryc"><TryCommands compact /></div>
    </div>
  {:else}
    <div class="talk">
      <div class="who" class:leaving><MrScience scale={7} mood={screen === 'exit' ? 'success' : screen === 'groq' ? 'thinking' : 'idle'} /></div>
      <div class="say">
        {#if screen === 'device'}
          <div class="bubble">{LINES.welcome[0]}<br />{LINES.welcome[1]}</div>
          <div class="choices">
            <button class="choice" onclick={() => send('device_answer', true)}>Yes, I have one</button>
            <button class="choice" onclick={() => send('device_answer', false)}>Not yet, I'll use my keyboard</button>
          </div>
        {:else if screen === 'layout'}
          <div class="bubble">{LINES.layout[0]}</div>
          <div class="choices row">
            {#each LAYOUTS as l}
              <button class="lay" onclick={() => layoutChosen(l.vertical)}>
                <!-- a small screen with the three bars where they will sit -->
                <span class="mini" class:vert={l.vertical} aria-hidden="true">
                  <span class="bars">{#each HUES as h}<i style="--c:{h.c}"></i>{/each}</span>
                </span>
                <span class="lname">{l.name}</span>
                <span class="lwhere">{l.where}</span>
                <span class="caps">{#each l.keys as k}<kbd>{k}</kbd>{/each}</span>
              </button>
            {/each}
          </div>
          <p class="fine">The keys are buttons 1, 2 and 3. You can change both later in Settings.</p>
          {#if layoutNote}<div class="note2" role="status">{layoutNote}</div>{/if}
        {:else if screen === 'browser'}
          <div class="bubble">{LINES.browser[0]}</div>
          <div class="choices row" role="radiogroup" aria-label="Browser">
            {#each browsers as b}
              <button class="pick" role="radio" aria-checked={browser === b.value} class:on={browser === b.value} onclick={() => (browser = b.value)}>{b.label}</button>
            {/each}
          </div>
        {:else if screen === 'microphone'}
          <div class="bubble">{LINES.microphone[0]}</div>
          <div class="choices row" role="radiogroup" aria-label="Microphone">
            {#each mics as m}
              <button class="pick" role="radio" aria-checked={mic === m.value} class:on={mic === m.value} onclick={() => (mic = m.value)}>{m.value === '' ? 'PC default' : m.label}</button>
            {/each}
          </div>
          {#if !micFound}<p class="fine warn">{BLOCKED.no_microphone} The voice part needs one; you can plug one in and carry on.</p>{/if}
          <div class="choices row">
            <button class="quiet" onclick={() => invoke('onboarding_open_mic_settings').catch(() => {})}>Windows microphone settings</button>
          </div>
        {:else if screen === 'groq'}
          <div class="bubble">{LINES.groq[0]}</div>
          <p class="fine">Groq is an online service. With it, what you say is sent to Groq's servers to be turned into text. Pressing <b>Test</b> sends a short silent sample to check your key. Nothing is sent before that.</p>
          <div class="keyrow">
            <input type="password" placeholder="Paste your Groq key" autocomplete="off" spellcheck="false" bind:value={key} oninput={() => { passed = false; groqNote = ''; }} />
            <button class="quiet" disabled={!key.trim() || testing} onclick={testKey}>{testing ? 'Testing…' : 'Test'}</button>
          </div>
          <div class="note2" class:ok={passed} role="status">{groqNote}</div>
          <div class="choices row">
            <button class="quiet" onclick={() => invoke('onboarding_open_groq_keys').catch(() => {})}>Get a key from Groq</button>
          </div>
        {:else}
          <div class="bubble">{LINES.exit[0]}</div>
        {/if}
      </div>
    </div>
  {/if}

  <!-- the same footer on every screen: the quiet ways out on the left, the main button in the right corner,
       and between them why it waits (if it does) over how the voice model download is going -->
  <footer>
    <span class="lead">
      {#if back}<button class="quiet" onclick={back}>Back</button>{/if}
      {#if screen === 'groq'}<button class="quiet" onclick={() => send('groq_declined')}>Not now</button>{/if}
      {#if screen === 'try_commands'}
        <button class="skip" onclick={() => send('skip_step')}>Skip</button>
      {:else}
        <button class="skip" onclick={() => send('skip_all')}>Skip the guide</button>
      {/if}
    </span>
    <span class="why" id="why" role="status">
      {#if primary.why}<b>{primary.why}</b>{/if}
      {#if download}<span>{download}</span>{/if}
    </span>
    <button bind:this={goButton} class="go" disabled={!primary.run} aria-describedby={primary.why ? 'why' : undefined} onclick={() => primary.run?.()}>{primary.label}</button>
  </footer>
</main>

<style>
  :global(html), :global(body) { background: var(--surface); overflow: hidden; }
  main { --loop: 8s; height: 100vh; display: flex; flex-direction: column; border: 1px solid var(--line); }

  header { height: 52px; flex: none; display: flex; align-items: center; justify-content: space-between; padding: 0 6px 0 28px; }
  .logo { height: 26px; width: auto; display: block; }
  .x { width: 32px; height: 28px; display: grid; place-items: center; border: 0; border-radius: var(--r-field); background: transparent; color: var(--ink); transition: background-color .24s var(--ease); }
  .x:hover { background: var(--hair); }
  .x svg { width: 14px; height: 14px; fill: none; stroke: currentColor; stroke-width: 1.8; stroke-linecap: round; }

  .words { padding: 6px 28px 0; }
  /* one line, so the demo gets the room */
  h1 { margin: 0; font-size: 30px; font-weight: 700; letter-spacing: -.025em; line-height: 1.1; }
  p { margin: 10px 0 0; font-size: 15px; color: var(--ink); }
  .words p span { animation: say var(--loop) var(--ease) infinite; }
  .words .b2 { animation-name: say2; }
  .words .b3 { animation-name: say3; }
  .words .open .b3 { animation-name: say3open; }
  .show { flex: 1; min-height: 0; display: flex; margin: 16px 28px 0; }

  /* the question screens: he stands on the left and talks; the answers sit under his bubble */
  .talk { flex: 1; min-height: 0; margin: 8px 28px 0; padding: 28px 32px; border-radius: var(--r-stage); background: var(--sunk); display: flex; align-items: center; gap: 28px; }
  .who { flex: none; }
  /* the practice: the same sunk stage, a smaller Mr. Science and bubble on top, the box and checklist filling the rest */
  .talk.practice { padding: 16px 22px; flex-direction: column; align-items: stretch; gap: 12px; }
  .line { flex: none; display: flex; align-items: flex-end; gap: 12px; animation: rise .24s var(--ease); }
  .line .bubble { align-self: auto; font-size: 16px; padding: 10px 16px; }
  .tryc { flex: 1; min-height: 0; padding: 12px 16px; border-radius: var(--r-card); background: var(--surface); border: 1px solid var(--line); }
  .who.leaving { animation: drop .6s var(--ease) forwards; }
  .say { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 14px; animation: rise .24s var(--ease); }
  .bubble { align-self: flex-start; padding: 14px 18px; border-radius: 20px 20px 20px 4px; background: var(--surface); border: 1px solid var(--line); box-shadow: 0 4px 14px rgb(0 0 0 / .08); font-size: 18px; font-weight: 600; line-height: 1.35; letter-spacing: -.01em; }
  .choices { display: flex; flex-direction: column; align-items: flex-start; gap: 8px; }
  .choices.row { flex-direction: row; flex-wrap: wrap; align-items: center; }
  .choice { height: 46px; padding: 0 20px; border-radius: var(--r-bar); border: 1.5px solid var(--line); background: var(--surface); font-size: 15px; font-weight: 600; transition: border-color .24s var(--ease), transform .24s var(--ease); }
  .choice:active, .go:active { transform: scale(.97); }
  .pick { height: 38px; padding: 0 16px; border-radius: var(--r-pill); border: 1.5px solid var(--line); background: var(--surface); font-size: 14px; font-weight: 600; transition: background-color .24s var(--ease), color .24s var(--ease), border-color .24s var(--ease); }
  .pick.on { background: var(--ink); color: var(--inv); border-color: var(--ink); }
  /* the layout question: two cards, each a small screen with the bars where they will sit, and its keys */
  .lay { width: 190px; padding: 12px 12px 14px; border-radius: var(--r-card); border: 1.5px solid var(--line); background: var(--surface); display: grid; justify-items: start; gap: 4px; text-align: left; transition: border-color .24s var(--ease), transform .24s var(--ease); }
  .lay:active { transform: scale(.97); }
  .mini { position: relative; width: 100%; height: 72px; margin-bottom: 6px; border-radius: 8px; background: var(--sunk); border: 1px solid var(--hair); }
  .mini .bars { position: absolute; display: flex; gap: 4px; left: 50%; bottom: 8px; transform: translateX(-50%); }
  .mini .bars i { width: 16px; height: 5px; border-radius: 3px; background: var(--c); }
  .mini.vert .bars { flex-direction: column; left: 8px; top: 50%; bottom: auto; transform: translateY(-50%); }
  .mini.vert .bars i { width: 5px; height: 12px; }
  .lname { font-size: 15px; font-weight: 700; }
  .lwhere { font-size: 12px; color: var(--muted); }
  .caps { display: flex; gap: 5px; margin-top: 4px; }
  kbd { min-width: 22px; height: 22px; padding: 0 6px; border-radius: 6px; border: 1px solid var(--line); border-bottom-width: 2px; display: inline-grid; place-items: center; font: 600 11px/1 var(--mono); color: var(--ink); background: var(--surface); }
  .fine { margin: 0; font-size: 13px; line-height: 1.5; color: var(--muted); }
  .fine.warn { color: var(--bad); }
  .keyrow { display: flex; gap: 8px; }
  input { flex: 1; min-width: 0; height: 40px; padding: 0 14px; border-radius: var(--r-row); border: 1.5px solid var(--line); background: var(--surface); color: var(--ink); font: 500 13px/1 var(--mono); outline: none; }
  input:focus-visible { border-color: var(--ink); }
  .quiet { height: 40px; padding: 0 16px; border-radius: var(--r-row); border: 1.5px solid var(--line); background: transparent; font-size: 13px; font-weight: 600; }
  .note2 { min-height: 18px; font-size: 12px; color: var(--bad); }
  .note2.ok { color: var(--ok); }

  /* the footer: quiet ways out left, why it waits in the middle, the main button always in the right corner */
  footer { height: 76px; flex: none; display: flex; align-items: center; gap: 16px; padding: 0 28px; }
  .lead { flex: none; display: flex; align-items: center; gap: 12px; }
  .why { flex: 1; min-width: 0; display: flex; flex-direction: column; align-items: flex-end; gap: 2px; text-align: right; font-size: 12px; line-height: 1.35; color: var(--muted); }
  .why > * { max-width: 100%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .why b { font-size: 13px; font-weight: 600; color: var(--ink); }
  .skip { border: 0; background: transparent; padding: 8px 4px; font-size: 13px; color: var(--muted); text-decoration: underline; text-underline-offset: 3px; }
  /* the same size on every screen, so it never jumps; a waiting button stays where it is, only faded */
  .go { flex: none; height: 44px; min-width: 132px; padding: 0 24px; border: 0; border-radius: var(--r-bar); background: var(--signal); color: var(--on-signal); font-size: 15px; font-weight: 600; transition: transform .24s var(--ease), background-color .24s var(--ease); }
  button:disabled { opacity: .4; cursor: default; }
  .go:disabled { opacity: .45; }
  @media (hover: hover) {
    .go:hover:not(:disabled) { background: var(--signal-deep); }
    .choice:hover, .lay:hover, .pick:hover:not(.on), .quiet:hover:not(:disabled) { border-color: var(--ink); }
    .skip:hover { color: var(--ink); }
  }

  /* The words over the demo light up with it, on the same eight-second loop (DemoDesk.svelte):
     the key is held at 16%, the voice comes at 22%, the words are typed from 22%, the app opens at 54%. */
  @keyframes say { 0%, 13% { color: var(--faint); } 17%, 93% { color: var(--ink); } 97%, 100% { color: var(--faint); } }
  @keyframes say2 { 0%, 19% { color: var(--faint); } 23%, 93% { color: var(--ink); } 97%, 100% { color: var(--faint); } }
  @keyframes say3 { 0%, 24% { color: var(--faint); } 30%, 93% { color: var(--ink); } 97%, 100% { color: var(--faint); } }
  @keyframes say3open { 0%, 52% { color: var(--faint); } 58%, 93% { color: var(--ink); } 97%, 100% { color: var(--faint); } }
  @keyframes rise { from { opacity: 0; transform: translateY(6px); } }
  @keyframes drop { 30% { transform: translateY(-22px); } 100% { transform: translateY(420px); } }

  /* Reduced motion: no loop; the words stay lit and the demo shows its finished frame. */
  @media (prefers-reduced-motion: reduce) {
    .words p span, .say, .line, .who.leaving { animation: none; }
  }
</style>
