<script>
  import { sure } from '../confirm.svelte.js';
  // Screen control. `status`: the state and the switch, beside the section title. `home`: what to say and
  // what it did lately, in the main window. `settings`: every switch, the safety rules and the model, in
  // Settings › Screen control.
  import Head from './Head.svelte';
  import Ico from './Ico.svelte';
  import Switch from './Switch.svelte';
  import Select from './Select.svelte';
  import { status } from '../status.svelte.js';
  import { openSettings, settingsUi } from '../settings.svelte.js';
  import { screen, on, setScreen, markRun, watchScreen, downloadScreenModel, deleteScreenModel } from '../screen.svelte.js';

  /** @type {{ part?: 'status' | 'home' | 'settings', active?: boolean }} */
  let { part = 'home', active = true } = $props();

  const ready = $derived(!!status.engine);
  const isOn = $derived(on());
  // Read while it is on the screen: the main section while open, Settings while that section is open.
  const shown = $derived(ready && (part === 'settings' ? settingsUi.open && settingsUi.section === 'screen' : active));
  $effect(() => { if (shown) return watchScreen(part === 'status' ? 4000 : 2500); });

  const PHASE = /** @type {Record<string, [string, string]>} */ ({
    off: ['Off', 'Turn it on to act in the window in front by voice.'],
    missing: ['Model missing', 'The d1-2B model is not on this computer yet. Download it once (about 1.1 GB); it then runs on this computer.'],
    loading: ['Starting', 'The model is starting on this computer. It takes a few seconds.'],
    ready: ['Ready', 'Say what to do. OASIS acts in the window in front.'],
  });
  const phase = $derived(PHASE[screen.phase] ?? PHASE.off);

  // What to say: a few of each kind, as they are said.
  const SAY = [
    { title: 'Click and open', ico: 'press', lines: ['Click on Performance', 'Open Kaver’s chat', 'Click on the first one', 'Show numbers'] },
    { title: 'Type and search', ico: 'keyboard', lines: ['Search for Iron Man trailer', 'Type see you at five', 'Press enter'] },
    { title: 'Windows', ico: 'layout', lines: ['Move Chrome to the left half', 'Make it maximized', 'Put this on my second screen'] },
    { title: 'Messages and email', ico: 'mail', lines: ['Send a message to Kaver saying I am on my way', 'Write a mail to Mahesh, subject hello, say the parts are here'] },
    { title: 'Goals (with a bigger model)', ico: 'sparkle', lines: ['Achieve: find the cheapest flight to Goa', 'Reply to this email saying I will be there'] },
  ];

  const TOGGLES = [
    ['screen.live', 'mic'],
    ['screen.pointer', 'eye'],
    ['screen.split', 'list'],
    ['screen.other_windows', 'layout'],
    ['screen.ocr', 'text'],
  ];

  // ---- goals with a bigger model: the key and the model list
  const { invoke } = window.__TAURI__?.core ?? { invoke: async () => { throw new Error('Not running inside OASIS.'); } };
  const f = (/** @type {string} */ id) => screen.fields[id];
  const goals = $derived(f('screen.planner')?.value === 'provider');

  // Pictures leave the PC, so turning them on is asked first.
  const askPictures = () => sure({ title: 'Send screen pictures?', body: 'While a goal runs, pictures of the window in front go from this PC to your provider. They can show private data. A new picture is sent only when the screen changed.', yes: 'Send pictures', keep: 'Do not send', tone: 'go' });
  async function setPictures(/** @type {boolean} */ on) {
    setScreen('screen.provider_images', on && (await askPictures()));
  }
  async function setPlanner(/** @type {string} */ v) {
    await setScreen('screen.planner', v);
    if (v === 'provider' && f('screen.provider_images')?.value && !(await askPictures())) setScreen('screen.provider_images', false);
  }
  const provider = $derived(String(f('screen.provider')?.value ?? 'openai'));
  const local = $derived(provider === 'ollama' || provider === 'lmstudio');
  let keySaved = $state(false);
  let keyText = $state('');
  let keyNote = $state('');
  let models = $state(/** @type {string[]} */ ([]));
  let modelNote = $state('');
  $effect(() => {
    const p = provider;
    models = []; modelNote = ''; keyNote = '';
    invoke('planner_key_status', { provider: p }).then((/** @type {boolean} */ ok) => (keySaved = ok), () => (keySaved = false));
  });
  async function saveKey() {
    keyNote = '';
    try { await invoke('set_planner_key', { provider, key: keyText }); keySaved = !!keyText.trim(); keyText = ''; keyNote = keySaved ? 'Key saved in Windows’ protected store.' : 'Key removed.'; } catch (e) { keyNote = String(e); }
  }
  async function fetchModels() {
    modelNote = 'Asking the provider…';
    try { models = await invoke('planner_models'); modelNote = models.length ? `${models.length} models. The key and address work.` : 'The provider listed no models.'; } catch (e) { models = []; modelNote = String(e); }
  }

  /** What a run did, in a few words. */
  function outcome(/** @type {any} */ r) {
    if (r.error) return { text: r.error, bad: true };
    if (r.did) return { text: r.did, bad: false };
    return { text: 'Run as a normal voice command', bad: false };
  }
  /** How long ago, from the log's seconds. */
  function ago(/** @type {number} */ at) {
    const s = Math.max(0, Math.round(Date.now() / 1000 - at));
    if (s < 60) return 'now';
    if (s < 3600) return `${Math.round(s / 60)} min`;
    if (s < 86400) return `${Math.round(s / 3600)} h`;
    return `${Math.round(s / 86400)} d`;
  }
</script>

{#snippet toggle(/** @type {string} */ id, /** @type {string} */ ico)}
  {@const f = screen.fields[id]}
  {#if f}
    <div class="srow">
      <Ico n={ico} />
      <div class="rtext"><div class="rname">{f.label}</div>{#if f.hint}<div class="hint">{f.hint}</div>{/if}</div>
      <Switch checked={!!f.value} label={f.label} onchange={(v) => setScreen(id, v)} />
    </div>
  {/if}
{/snippet}

{#snippet download()}
  {#if screen.model.state === 'downloading'}
    <span class="fixed mono">{screen.model.percent}% · {screen.model.done_mb} of {screen.model.total_mb} MB</span>
  {:else}
    <button type="button" class="dark" onclick={downloadScreenModel}>{screen.model.state === 'failed' ? 'Try again' : 'Download model'}</button>
  {/if}
{/snippet}

{#snippet rule(/** @type {string} */ ico, /** @type {string} */ name, /** @type {string} */ hint)}
  <div class="srow">
    <Ico n={ico} />
    <div class="rtext"><div class="rname">{name}</div><div class="hint">{hint}</div></div>
    <span class="fixed mono">Always</span>
  </div>
{/snippet}

{#if part === 'status'}
  {#if ready && screen.loaded}
    <div class="sbar">
      <span class="state mono"><span class="sdot" class:ok={screen.phase === 'ready'} class:off={screen.phase === 'off'}></span>{phase[0]}</span>
      <Switch checked={isOn} label="Screen control" onchange={(v) => setScreen('voice.screen_control', v)} />
      {#if isOn && screen.fields['screen.live']}
        <span class="state mono">Live</span>
        <Switch checked={!!screen.fields['screen.live'].value} label="Live mode" onchange={(v) => setScreen('screen.live', v)} />
      {/if}
      <button type="button" class="gear" aria-label="Screen control settings" title="Settings" onclick={() => openSettings('screen')}>
        <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 7h10M18 7h2M4 17h2M10 17h10M16 4v6M8 14v6" /></svg>
      </button>
    </div>
  {/if}

{:else if !ready}
  <p class="hint">Screen control appears here once OASIS is running.</p>

{:else if part === 'home'}
  <div class="home">
    {#if !isOn}
      <div class="offcard">
        <div class="rtext"><div class="rname">Screen control is off</div><div class="hint">Turn it on, then hold your talk button and say what to do, like “click on Performance”.</div></div>
        <button type="button" class="dark" onclick={() => setScreen('voice.screen_control', true)}>Turn on</button>
      </div>
    {:else if screen.phase === 'missing'}
      <div class="offcard">
        <div class="rtext"><div class="rname">{screen.model.state === 'downloading' ? 'Downloading the model' : 'The model is not on this computer yet'}</div><div class="hint">{screen.model.error ?? 'About 450 MB, downloaded once from GitHub. It then runs on this computer.'}</div></div>
        {@render download()}
      </div>
    {/if}
    <div class="cols">
      <section class="card" aria-label="What to say">
        <div class="chead"><span class="lab">What to say</span></div>
        {#each SAY as g}
          <div class="say">
            <div class="sayhead"><Ico n={g.ico} /><span class="rname">{g.title}</span></div>
            <ul class="lines">{#each g.lines as l}<li class="mono">“{l}”</li>{/each}</ul>
          </div>
        {/each}
        <div class="live">
          <span class="rname">Live mode</span>
          <p class="hint">Turn on Live beside the title: OASIS listens all the time, and a small OASIS at the top of the screen shows what it is doing. Each thing you say runs in turn, in the order said. Click a text box and talk to type there, or say “type …” to always type. Answer a question with “run” or “cancel”, or with the pad.</p>
        </div>
        <p class="hint">Sending, deleting and closing always ask first.</p>
      </section>

      <section class="card" aria-label="Recent">
        <div class="chead">
          <span class="lab">Recent</span>
          <button type="button" class="viewall" onclick={() => openSettings('screen')}>Settings</button>
        </div>
        {#if screen.runs.length}
          <ul class="runs">
            {#each screen.runs as r (r.id)}
              {@const o = outcome(r)}
              <li class="run">
                <div class="rtext">
                  <div class="heard">“{r.heard}”</div>
                  <div class="what" class:bad={o.bad}>{o.text}</div>
                </div>
                <span class="when mono">{ago(r.at)}</span>
                <span class="mark">
                  <button type="button" class:on={r.verdict === 'right'} aria-pressed={r.verdict === 'right'} aria-label="It did the right thing" title="Right" onclick={() => markRun(r.id, true)}>✓</button>
                  <button type="button" class:on={r.verdict === 'wrong'} aria-pressed={r.verdict === 'wrong'} aria-label="It did the wrong thing" title="Wrong" onclick={() => markRun(r.id, false)}>✗</button>
                </span>
              </li>
            {/each}
          </ul>
        {:else}
          <p class="empty">Nothing yet. What you say to screen control shows here, with what it did.</p>
        {/if}
      </section>
    </div>
    {#if screen.problem}<p class="problem" role="alert">{screen.problem}</p>{/if}
  </div>

{:else if screen.loaded}
  <div class="set">
    <section class="group" aria-label="Screen control">
      <Head title="Screen control" text={phase[1]}>
        <Switch checked={isOn} label="Screen control" onchange={(v) => setScreen('voice.screen_control', v)} />
      </Head>
      <div class="srow">
        <Ico n="chip" />
        <div class="rtext"><div class="rname">Model</div><div class="hint">d1-2B by Liquid AI, on this computer. It helps choose what to click when the words alone do not decide. Nothing is sent anywhere.</div></div>
        <!-- One cell: the row's grid has a column for the control, so the state and the button share it. -->
        <div class="ctl">
          {#if screen.phase === 'missing'}
            {@render download()}
          {:else}
            <span class="fixed mono"><span class="sdot" class:ok={screen.phase === 'ready'} class:off={screen.phase === 'off'}></span>{phase[0]}</span>
          {/if}
          {#if screen.model.on_disk && screen.model.state !== 'downloading'}
            <button type="button" class="quiet" onclick={deleteScreenModel}>Delete model</button>
          {/if}
        </div>
      </div>
      {#if screen.model.error}<p class="problem" role="alert">{screen.model.error}</p>{/if}
    </section>

    <section class="group" class:dim={!isOn} aria-label="How it acts">
      <Head title="How it acts" text="All on by default. Each one works the same with screen control on." />
      {#each TOGGLES as [id, ico]}{@render toggle(id, ico)}{/each}
    </section>

    <section class="group" aria-label="Goals">
      <Head title="Goals" text="For what the rules cannot do. Say “achieve …”, or just ask: “find the cheapest flight to Goa”." />
      {#if f('screen.planner')}
        <div class="srow">
          <Ico n="sparkle" />
          <div class="rtext"><div class="rname">{f('screen.planner').label}</div><div class="hint">{f('screen.planner').hint}</div></div>
          <div class="ctl sel"><Select value={f('screen.planner').value} options={f('screen.planner').options ?? []} label="Goals" onchange={setPlanner} /></div>
        </div>
      {/if}
      {#if goals}
        <div class="srow">
          <Ico n="cloud" />
          <div class="rtext"><div class="rname">Provider</div><div class="hint">{f('screen.provider')?.hint}</div></div>
          <div class="ctl sel"><Select value={provider} options={f('screen.provider')?.options ?? []} label="Provider" onchange={(v) => setScreen('screen.provider', v)} /></div>
        </div>
        {#if f('screen.goal_ask_first')}
          <div class="srow">
            <Ico n="list" />
            <div class="rtext"><div class="rname">{f('screen.goal_ask_first').label}</div><div class="hint">{f('screen.goal_ask_first').hint}</div></div>
            <Switch checked={!!f('screen.goal_ask_first').value} label="Ask before a goal acts" onchange={(v) => setScreen('screen.goal_ask_first', v)} />
          </div>
        {/if}
        {#if f('screen.provider_images')}
          <div class="srow">
            <Ico n="eye" />
            <div class="rtext"><div class="rname">{f('screen.provider_images').label}</div><div class="hint">{f('screen.provider_images').hint}</div></div>
            <Switch checked={!!f('screen.provider_images').value} label="Screen pictures" onchange={setPictures} />
          </div>
        {/if}
        {#if provider === 'custom'}
          <div class="srow">
            <Ico n="link" />
            <div class="rtext"><div class="rname">Address</div><div class="hint">{f('screen.provider_url')?.hint}</div></div>
            <div class="ctl"><input type="text" aria-label="Address" placeholder="http://localhost:8000/v1" value={f('screen.provider_url')?.value ?? ''} onchange={(e) => setScreen('screen.provider_url', e.currentTarget.value)} /></div>
          </div>
        {/if}
        {#if !local}
          <div class="srow">
            <Ico n="apikey" />
            <div class="rtext"><div class="rname">Key</div><div class="hint">{keySaved ? 'A key is saved. Type a new one to replace it, or save it empty to remove it.' : 'Paste your key from the provider’s site. It stays on this PC.'}</div>{#if keyNote}<div class="hint note">{keyNote}</div>{/if}</div>
            <div class="ctl"><input type="password" aria-label="Key" placeholder={keySaved ? '••••••••' : 'sk-…'} bind:value={keyText} autocomplete="off" /><button type="button" class="quiet" onclick={saveKey}>Save</button></div>
          </div>
        {/if}
        <div class="srow">
          <Ico n="chip" />
          <div class="rtext"><div class="rname">Model</div><div class="hint">{f('screen.provider_model')?.hint}</div>{#if modelNote}<div class="hint note">{modelNote}</div>{/if}</div>
          <div class="ctl">
            {#if models.length}
              <Select value={f('screen.provider_model')?.value ?? ''} options={[{ value: '', label: 'The usual one' }, ...models.map((m) => ({ value: m, label: m }))]} label="Model" onchange={(v) => setScreen('screen.provider_model', v)} />
            {:else}
              <input type="text" aria-label="Model" placeholder="The usual one" value={f('screen.provider_model')?.value ?? ''} onchange={(e) => setScreen('screen.provider_model', e.currentTarget.value)} />
            {/if}
            <button type="button" class="quiet" onclick={fetchModels}>Fetch models</button>
          </div>
        </div>
      {/if}
    </section>

    <section class="group" aria-label="Safety">
      <Head title="Safety" text="These rules always apply." />
      {@render rule('shield', 'Asks before it sends', 'A message or an email is typed and checked first. Then OASIS asks “Send it?”. Say Run to send, or Cancel.')}
      {@render rule('lock', 'Asks before delete and close', 'A button that deletes, sends or closes something is pressed only after you say Run.')}
      <div class="srow">
        <Ico n="power" />
        <div class="rtext"><div class="rname">Windows that run as administrator</div><div class="hint">Task Manager and other admin windows accept clicks only when OASIS runs as administrator too.</div></div>
        <button type="button" class="quiet" onclick={() => (settingsUi.section = 'general')}>Open General</button>
      </div>
    </section>
    {#if screen.problem}<p class="problem" role="alert">{screen.problem}</p>{/if}
  </div>
{/if}

<style>
  .mono { font-family: var(--mono); }
  .lab { font: 500 11px/1.3 var(--mono); letter-spacing: .1em; text-transform: uppercase; color: var(--muted); }
  .hint { margin: 0; font-size: 12px; line-height: 1.45; color: var(--muted); }
  .rname { font-size: 14px; font-weight: 600; color: var(--ink); }
  .problem { margin: 0; font-size: 12px; color: var(--bad); }
  .quiet { height: 32px; padding: 0 12px; border-radius: var(--r-pill); border: 1px solid var(--line); background: transparent; color: var(--ink); font-size: 12px; font-weight: 600; white-space: nowrap; }
  .dark { height: 36px; padding: 0 16px; border-radius: var(--r-pill); border: 0; background: var(--ink); color: var(--inv); font: 500 12px/1 var(--mono); white-space: nowrap; }
  .sdot { display: inline-block; width: 7px; height: 7px; margin-right: 7px; border-radius: 50%; background: var(--warn); vertical-align: middle; }
  .sdot.ok { background: var(--ok); }
  .sdot.off { background: var(--faint); }

  /* beside the title: the state, the switch and the way to its settings */
  .sbar { display: flex; align-items: center; gap: 10px; }
  .state { font-size: 10px; letter-spacing: .1em; text-transform: uppercase; white-space: nowrap; color: var(--muted); }
  .gear { width: 28px; height: 28px; flex: none; display: flex; align-items: center; justify-content: center; padding: 0; border-radius: 50%; border: 0; background: transparent; color: var(--muted); }
  .gear:hover { background: var(--hair); color: var(--ink); }
  .gear svg { width: 16px; height: 16px; fill: none; stroke: currentColor; stroke-width: 1.7; stroke-linecap: round; stroke-linejoin: round; }

  /* the main window: what to say beside what it did */
  .home { flex: 1; min-height: 0; display: flex; flex-direction: column; gap: 14px; padding-top: 12px; }
  .offcard { display: flex; align-items: center; justify-content: space-between; gap: 16px; padding: 14px 18px; border-radius: var(--r-card); background: var(--sunk); }
  .cols { flex: 1; min-height: 0; display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); gap: 16px; }
  @media (max-width: 1100px) { .cols { grid-template-columns: minmax(0, 1fr); } }
  .card { min-height: 0; overflow-y: auto; scrollbar-width: thin; display: flex; flex-direction: column; gap: 12px; padding: 16px 18px; border: 1px solid var(--line); border-radius: var(--r-card); background: var(--surface); }
  .chead { display: flex; align-items: center; justify-content: space-between; min-height: 28px; }
  .say { display: flex; flex-direction: column; gap: 6px; padding-top: 10px; border-top: 1px solid var(--hair); }
  .sayhead { display: flex; align-items: center; gap: 10px; }
  .sayhead :global(.ico) { width: 28px; height: 28px; flex: none; display: grid; place-items: center; border-radius: 8px; background: var(--hair); color: var(--ink); }
  .sayhead :global(.ico svg) { width: 16px; height: 16px; fill: none; stroke: currentColor; stroke-width: 1.7; stroke-linecap: round; stroke-linejoin: round; }
  .lines { list-style: none; margin: 0; padding: 0 0 0 38px; display: flex; flex-direction: column; gap: 3px; }
  .lines li { font-size: 12px; color: var(--muted); }
  .live { display: flex; flex-direction: column; gap: 4px; padding: 12px 14px; border-radius: var(--r-field); background: var(--sunk); }
  .viewall { border: 0; background: transparent; padding: 2px 0; color: var(--ink); font: 600 12px/1 var(--mono); text-decoration: underline; text-decoration-color: var(--line); text-underline-offset: 4px; }
  .viewall:hover, .viewall:focus-visible { text-decoration-color: var(--ink); }
  .runs { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; }
  .run { display: grid; grid-template-columns: minmax(0, 1fr) auto auto; align-items: center; gap: 12px; padding: 10px 0; border-top: 1px solid var(--hair); }
  .run:first-child { border-top: 0; }
  .heard { font-size: 13px; font-weight: 600; color: var(--ink); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .what { margin-top: 2px; font-size: 12px; color: var(--muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .what.bad { color: var(--warn); }
  .when { font-size: 11px; color: var(--faint); white-space: nowrap; }
  .mark { display: flex; gap: 4px; }
  .mark button { width: 28px; height: 28px; padding: 0; border-radius: 50%; border: 1px solid var(--line); background: transparent; color: var(--muted); font-size: 13px; }
  .mark button:hover { color: var(--ink); border-color: var(--muted); }
  .mark button.on { background: var(--ink); border-color: var(--ink); color: var(--inv); }
  .empty { margin: 0; padding: 8px 0; font-size: 13px; color: var(--muted); }

  /* Settings: stacked groups, a small heading and rows divided by hairlines, as in Voice */
  .set { display: flex; flex-direction: column; gap: 14px; min-width: 0; max-width: 860px; }
  .group { padding: 4px 20px 6px; border: 1px solid var(--line); border-radius: var(--r-card); background: var(--surface); box-shadow: 0 1px 3px var(--shadow); transition: opacity .2s var(--ease); }
  .group.dim { opacity: .55; }
  .srow { display: grid; grid-template-columns: minmax(0, 1fr) auto; align-items: center; gap: 6px 24px; padding: 13px 0; border-top: 1px solid var(--hair); }
  .srow .hint { margin-top: 2px; }
  .ctl { display: flex; align-items: center; justify-content: flex-end; gap: 8px; min-width: 0; }
  .ctl.sel { width: 280px; }
  .ctl input { height: 36px; width: 220px; min-width: 0; padding: 0 12px; border-radius: var(--r-field); border: 1.5px solid var(--line); background: var(--surface); color: var(--ink); font: 500 13px var(--sans); outline: none; }
  .ctl input:focus-visible { border-color: var(--ink); }
  .note { color: var(--ink); }
  .fixed { font-size: 11px; letter-spacing: .08em; text-transform: uppercase; color: var(--muted); white-space: nowrap; }
</style>
