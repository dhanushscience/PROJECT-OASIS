<script>
  import { tick, untrack } from 'svelte';
  import { settingsUi, closeSettings } from '../settings.svelte.js';
  import InputScreen from './InputScreen.svelte';
  import VoiceScreen from './VoiceScreen.svelte';
  import ModelsCard from './ModelsCard.svelte';
  import OverlayScreen from './OverlayScreen.svelte';
  import AppearanceCard from './AppearanceCard.svelte';
  import UpdateCard from './UpdateCard.svelte';
  import PrivacyCard from './PrivacyCard.svelte';
  import ExtensionCard from './ExtensionCard.svelte';
  import LearnedCard from './LearnedCard.svelte';
  import SmartTypingCard from './SmartTypingCard.svelte';
  import Head from './Head.svelte';
  import Ico from './Ico.svelte';
  import FieldCards from './FieldCards.svelte';
  import AccountsCards from './AccountsCards.svelte';
  import SystemCard from './SystemCard.svelte';
  import ScreenControlScreen from './ScreenControlScreen.svelte';
  import StartCard from './StartCard.svelte';
  import { fields, loadFields } from '../fields.svelte.js';
  import { activity, describe } from '../activity.svelte.js';
  import { status } from '../status.svelte.js';
  import { sure } from '../confirm.svelte.js';
  import '../settings.css';

  const wipe = $state({ msg: '', ok: true });
  async function deleteAll() {
    wipe.msg = '';
    if (!(await sure({ title: 'Delete all data?', body: 'Every dictation recording and its text in Insights will be deleted. Your word count, fixes and streak are kept. This cannot be undone.', yes: 'Delete all data', keep: 'Cancel' }))) return;
    try { await window.__TAURI__.core.invoke('history_delete_all'); Object.assign(wipe, { msg: 'All recordings and transcripts are deleted.', ok: true }); } catch (e) { Object.assign(wipe, { msg: String(e), ok: false }); }
  }

  const reload = $state({ msg: '', kind: '' });
  async function reloadProfiles() {
    Object.assign(reload, { msg: 'Reloading…', kind: '' });
    try { await window.__TAURI__.core.invoke('reload_settings'); Object.assign(reload, { msg: 'Reloaded from the file.', kind: 'ok' }); }
    catch (e) { Object.assign(reload, { msg: String(e), kind: 'bad' }); }
  }

  // The last press: the status's own once it has one, else the last press event.
  const last = $derived(status.engine?.last_press ?? activity.pressed);

  // The engine's settings are read again each time the pop-up opens.
  $effect(() => { if (settingsUi.open) loadFields(); });

  // Most used first (DESIGN.md: order by frequency); rare and technical ones at the bottom.
  const SECTIONS = [
    { id: 'start', join: true, name: 'Getting started', about: 'How far the guide is, and the beta testers on Discord: get help and give feedback.', icon: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM15.5 8.5l-2 5-5 2 2-5z' },
    { id: 'general', name: 'General', about: 'Starting with Windows, button labels and scripts.', icon: 'M4 7h10M18 7h2M4 17h2M10 17h10M16 4v6M8 14v6' },
    { id: 'input', name: 'Pad & keys', about: 'How you press the three buttons: the OASIS interface, keyboard keys, or other ways. At least one stays on.', icon: 'M7 3h10a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2zM12 8h.01M12 12h.01M12 16h.01' },
    { id: 'screen', name: 'Screen control', about: 'What OASIS may do in the window in front when you speak, and how it shows where it acts.', icon: 'M5 4l6 15 2.2-6.3L19.5 10.5zM13.2 12.7 19 18.5' },
    { id: 'voice', name: 'Voice', about: 'How a recording is turned into text and tidied, and what voice commands may do.', icon: 'M12 3a3 3 0 0 0-3 3v6a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3zM6 11a6 6 0 0 0 12 0M12 17v4' },
    { id: 'models', name: 'Voice models', about: 'The speech and polish models on this PC, and which set it uses.', icon: 'M4 7h16v10H4zM8 7V4M16 7V4M8 20v-3M16 20v-3M9 11h6v2H9z' },
    { id: 'overlay', name: 'Overlay & look', about: 'The three bars on your screen and how OASIS itself looks.', icon: 'M3 5h18v11H3zM8 20h8M12 16v4' },
    { id: 'updates', name: 'Updates & data', about: 'New versions of OASIS, and reading your profiles from the file again.', icon: 'M12 4v11M7 10l5 5 5-5M5 20h14' },
    { id: 'privacy', name: 'Privacy', about: 'What OASIS may send to help improve it. All off until you switch it on.', icon: 'M12 3l7 3v5c0 5-3 8-7 10-4-2-7-5-7-10V6z' },
    { id: 'gestures', name: 'Gestures', about: 'Pad gestures that work in every program.', icon: 'M9 11V5a2 2 0 0 1 4 0v6M13 10V8a2 2 0 0 1 4 0v5a7 7 0 0 1-7 7 5 5 0 0 1-4.5-2.8L4 14a2 2 0 0 1 3.4-2L9 14' },
    { id: 'extension', name: 'Browser extension', about: 'Install the extension in your browser, see if it is connected, and the YouTube gestures it serves.', icon: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM3 12h18M12 3c3 3 3 15 0 18M12 3c-3 3-3 15 0 18' },
    { id: 'activity', name: 'Activity', about: 'The last button press and what OASIS did recently.', icon: 'M3 12h4l3-8 4 16 3-8h4' },
    { id: 'connections', soon: true, name: 'Connections', about: 'Your calendar and Spotify.', icon: 'M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1' },
  ];

  /** @type {Record<string, HTMLElement>} */
  const panes = {};
  let query = $state('');
  let active = $state(0); // the highlighted search result
  /** @type {HTMLInputElement} */
  let searchBox;
  /** @type {HTMLElement} */
  let body;

  const current = $derived(SECTIONS.find((s) => s.id === settingsUi.section) ?? SECTIONS[0]);

  // ---- search: read the labels straight from the sections, so every setting is found without a list to keep up
  const LABELS = 'h3, strong, legend, .lab, .label, .name, .rname, .fl, .nm';
  /** The row a label names: only its own words count, not the whole card around it. */
  const ROW = '.setting, .srow, li, label, .what';

  /** Lower case, with the British and American spellings alike: "color" finds "colour". */
  const fold = (/** @type {string} */ t) => t.trim().toLowerCase().replace(/colour/g, 'color');

  /** Text with a space between the pieces (textContent runs "ends." and "15" together). */
  function words(/** @type {Element | null | undefined} */ el) {
    if (!el) return '';
    const parts = [];
    const walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    for (let n = walk.nextNode(); n; n = walk.nextNode()) { const t = n.textContent?.trim(); if (t) parts.push(t); }
    return parts.join(' ').replace(/\s+/g, ' ');
  }

  /** @typedef {{ sid: string, section: string, label: string, hint: string, el: HTMLElement, score: number }} Hit */
  const results = $derived.by(() => {
    const want = fold(query).split(/\s+/).filter(Boolean);
    if (!want.length) return /** @type {Hit[]} */ ([]);
    /** @type {Hit[]} */
    const hits = [];
    for (const s of SECTIONS) {
      const pane = panes[s.id];
      if (!pane) continue;
      const seen = new Set();
      for (const el of /** @type {NodeListOf<HTMLElement>} */ (pane.querySelectorAll(LABELS))) {
        const label = words(el);
        if (label.length < 2 || label.length > 70 || seen.has(label)) continue;
        // a heading of a group has no row: its own description is what it is about
        const row = el.closest(ROW);
        const own = row ? words(row) : `${label} ${words(el.nextElementSibling)}`;
        const hint = (own.startsWith(label) ? own.slice(label.length) : own).trim();
        if (!want.every((w) => fold(`${label} ${hint} ${s.name}`).includes(w))) continue;
        seen.add(label);
        const low = fold(label);
        const score = (want.every((w) => low.includes(w)) ? (low.startsWith(want[0]) ? 0 : 1) : 2) + (row ? 0 : 0.5);
        hits.push({ sid: s.id, section: s.name, label, hint: hint.slice(0, 120), el, score });
      }
      // the section itself, by its name or what it is for
      if (want.every((w) => fold(`${s.name} ${s.about}`).includes(w)))
        hits.push({ sid: s.id, section: s.name, label: s.name, hint: s.about, el: pane, score: 0.5 });
    }
    return hits.sort((a, b) => a.score - b.score).slice(0, 40);
  });
  const counts = $derived(results.reduce((/** @type {Record<string, number>} */ m, h) => ((m[h.sid] = (m[h.sid] ?? 0) + 1), m), {}));
  $effect(() => { void query; active = 0; });

  /** @param {string} id */
  function show(id) {
    settingsUi.section = id;
    body?.scrollTo({ top: 0 });
  }

  /** Open the section a result is in, bring the setting into view and light it up for a moment. */
  async function go(/** @type {Hit} */ hit) {
    query = '';
    settingsUi.section = hit.sid;
    await tick();
    const row = /** @type {HTMLElement} */ (hit.el.closest('.setting, .srow, .card') ?? hit.el);
    row.scrollIntoView({ block: 'center', behavior: 'smooth' });
    row.classList.remove('s-flash');
    void row.offsetWidth; // restart the animation when the same row is picked twice
    row.classList.add('s-flash');
    setTimeout(() => row.classList.remove('s-flash'), 1800);
  }

  /** @param {KeyboardEvent} e */
  function searchKeys(e) {
    if (!results.length) return;
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      active = (active + (e.key === 'ArrowDown' ? 1 : -1) + results.length) % results.length;
      document.getElementById(`s-hit-${active}`)?.scrollIntoView({ block: 'nearest' });
    } else if (e.key === 'Enter') {
      e.preventDefault();
      go(results[active]);
    }
  }

  /** Esc clears the search first, then closes. */
  function keys(/** @type {KeyboardEvent} */ e) {
    if (!settingsUi.open || e.key !== 'Escape') return;
    if (query) { query = ''; searchBox?.focus(); } else closeSettings();
  }

  // Ctrl+F goes to the search box; the pad's "back" (hold 02) closes the pop-up.
  function shortcut(/** @type {KeyboardEvent} */ e) {
    if (settingsUi.open && (e.ctrlKey || e.metaKey) && e.key === 'f') { e.preventDefault(); searchBox?.focus(); searchBox?.select(); }
  }
  // Opened to point at one setting ("Allow scripts" from the steps builder): its section is already
  // picked; find the row by its name (the rows are drawn a moment after start-up, so look a few times),
  // scroll to it and blink a box round it until it is switched or a few seconds pass.
  /** @type {HTMLElement | null} */
  let spotted = null;
  function unspot() { spotted?.classList.remove('spot'); spotted = null; }
  async function spotlight(/** @type {string} */ name) {
    for (let tries = 0; tries < 30 && settingsUi.open; tries++) {
      await tick();
      const row = [...(panes[settingsUi.section]?.querySelectorAll('.setting, .srow') ?? [])].find((r) => words(r.querySelector('.name, .rname')) === name);
      if (row) {
        unspot();
        spotted = /** @type {HTMLElement} */ (row);
        spotted.scrollIntoView({ block: 'center', behavior: 'smooth' });
        spotted.classList.add('spot');
        spotted.addEventListener('change', unspot, { once: true });
        setTimeout(unspot, 9000);
        return;
      }
      await new Promise((r) => setTimeout(r, 100));
    }
  }
  $effect(() => {
    if (!settingsUi.open) { unspot(); return; }
    const name = untrack(() => settingsUi.spot);
    settingsUi.spot = '';
    if (name) spotlight(name);
  });
  // Opened from the top bar's search: the words typed there are searched here at once.
  $effect(() => {
    if (settingsUi.open) { query = untrack(() => settingsUi.query); settingsUi.query = ''; tick().then(() => searchBox?.focus()); } else query = '';
  });
</script>

<svelte:window onkeydown={(e) => { keys(e); shortcut(e); }} />

<!-- Always in the page (hidden while shut), so its cards keep their state and the search finds every row. -->
<div class="scrim" class:open={settingsUi.open} inert={!settingsUi.open} role="presentation"
  onclick={(e) => e.target === e.currentTarget && closeSettings()}>
  <div class="dialog" role="dialog" aria-modal="true" aria-labelledby="settings-title">
    <header class="top">
      <h2 id="settings-title">Settings</h2>
      <label class="search">
        <svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="11" cy="11" r="7" /><path d="m20 20-3.5-3.5" /></svg>
        <input bind:this={searchBox} bind:value={query} onkeydown={searchKeys} type="search" placeholder="Search settings" aria-label="Search settings"
          aria-controls="settings-results" autocomplete="off" spellcheck="false" />
        {#if query}<button class="clear" aria-label="Clear the search" onclick={() => { query = ''; searchBox.focus(); }}><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6 6l12 12M18 6 6 18" /></svg></button>
        {:else}<kbd>Ctrl F</kbd>{/if}
      </label>
      <button class="x" aria-label="Close settings" title="Close (Esc)" onclick={closeSettings}><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6 6l12 12M18 6 6 18" /></svg></button>
    </header>

    <div class="split">
      <nav aria-label="Settings sections">
        {#each SECTIONS as s}
          <button class:cur={!query && s.id === current.id} class:dim={!!query && !counts[s.id]} aria-current={!query && s.id === current.id ? 'page' : undefined}
            onclick={() => { query = ''; show(s.id); }}>
            <svg viewBox="0 0 24 24" aria-hidden="true"><path d={s.icon} /></svg>
            <span class="w">{s.name}</span>
            {#if s.soon}<span class="soon">Coming soon</span>{/if}
            {#if s.join}<span class="joinTag">Join</span>{/if}
            {#if query && counts[s.id]}<span class="n">{counts[s.id]}</span>{/if}
          </button>
        {/each}
      </nav>

      <div class="body" bind:this={body}>
        {#if query}
          <div id="settings-results" class="results" role="listbox" aria-label="Matching settings">
            {#if results.length}
              <p class="count">{results.length === 40 ? '40+' : results.length} {results.length === 1 ? 'match' : 'matches'} for “{query.trim()}”</p>
              {#each results as r, i}
                <button id="s-hit-{i}" role="option" aria-selected={i === active} class:on={i === active} onmouseenter={() => (active = i)} onclick={() => go(r)}>
                  <span class="rs">{r.section}</span>
                  <span class="rt">{r.label}</span>
                  {#if r.hint}<span class="rh">{r.hint}</span>{/if}
                </button>
              {/each}
            {:else}
              <div class="none"><strong>No setting matches “{query.trim()}”</strong><span>Try a shorter word, like “mic”, “start”, “colour” or “key”.</span></div>
            {/if}
          </div>
        {/if}

        <div class="sections" class:hidden={!!query}>
          <div class="shead">
            <h3>{current.name}</h3>
            <p>{current.about}</p>
          </div>
          <div class="banner" hidden={!fields.warnings.length}>{fields.warnings.join(' ')}</div>

          <div class="pane" bind:this={panes.input} hidden={current.id !== 'input'}><InputScreen /></div>
          <div class="pane" bind:this={panes.voice} hidden={current.id !== 'voice'}><VoiceScreen part="settings" /><LearnedCard active={settingsUi.open && current.id === 'voice'} /><SmartTypingCard active={settingsUi.open && current.id === 'voice'} /></div>
          <div class="pane" bind:this={panes.models} hidden={current.id !== 'models'}><ModelsCard /></div>
          <div class="pane" bind:this={panes.screen} hidden={current.id !== 'screen'}><ScreenControlScreen part="settings" /></div>
          <div class="pane" bind:this={panes.overlay} hidden={current.id !== 'overlay'}><OverlayScreen /><AppearanceCard /></div>
          <div class="pane legacy" bind:this={panes.gestures} hidden={current.id !== 'gestures'}><FieldCards host="gestures" /></div>

          <div class="pane legacy greyed" bind:this={panes.connections} hidden={current.id !== 'connections'}>
            <p class="soonnote">Coming soon. Calendar and Spotify are still being tested, so they are switched off in this beta.</p>
            <div class="soonbody" inert>
            <FieldCards host="connections" />
            {#key fields.drawn}{#if fields.drawn}<AccountsCards />{/if}{/key}
            </div>
          </div>

          <div class="pane legacy" bind:this={panes.extension} hidden={current.id !== 'extension'}>
            <ExtensionCard />
            <FieldCards host="extension" />
          </div>



          <div class="pane legacy" bind:this={panes.start} hidden={current.id !== 'start'}>
            <StartCard />
          </div>

          <div class="pane legacy" bind:this={panes.general} hidden={current.id !== 'general'}>
            <SystemCard />
            <FieldCards host="general" />
          </div>

          <div class="pane legacy" bind:this={panes.updates} hidden={current.id !== 'updates'}>
            <UpdateCard />
            <section class="card">
              <Head title="Data" text="Your profiles and recordings on this PC." />
              <div class="srow">
                <Ico n="refresh" />
                <div class="rtext"><div class="rname">Reload profiles</div><div class="hint">Read profiles.json again.</div><div class="msg" class:ok={reload.kind === 'ok'} class:bad={reload.kind === 'bad'} role="status">{reload.msg}</div></div>
                <div class="ctl"><button class="action quiet" onclick={reloadProfiles}>Reload from file</button></div>
              </div>
              <div class="srow">
                <Ico n="trash" />
                <div class="rtext"><div class="rname">Delete all data</div><div class="hint">Every recording and its text in Insights. Your totals and streak stay. Cannot be undone.</div><div class="msg" class:ok={wipe.ok} class:bad={!wipe.ok} role="status">{wipe.msg}</div></div>
                <div class="ctl"><button class="action quiet danger" onclick={deleteAll}>Delete all data</button></div>
              </div>
            </section>
          </div>

          <div class="pane legacy" bind:this={panes.privacy} hidden={current.id !== 'privacy'}><PrivacyCard /></div>

          <div class="pane legacy" bind:this={panes.activity} hidden={current.id !== 'activity'}>
            <section class="card">
              <Head title="Last press" />
              <div class="big">{last ? 'Button ' + last.button + ' → ' + describe(last) : 'Nothing yet'}</div>
              <div class="hint">{last ? last.profile + (last.config && last.config !== last.profile ? ' / ' + last.config : '') + (last.runs ? '' : ' · not run') : ''}</div>
            </section>
            <section class="card">
              <Head title="Recent activity" />
              <div class="empty" hidden={activity.feed.length > 0}>Press an OASIS interface button to see what it would do.</div>
              <ul>{#each activity.feed as l (l.id)}<li class={l.cls}><time>{l.time}</time><span>{l.text}</span></li>{/each}</ul>
            </section>
          </div>
        </div>
      </div>
    </div>
    <footer><span class="msg" class:ok={fields.msg && fields.ok} class:bad={!fields.ok} role="status">{fields.msg}</span><span class="tip">Changes save as you make them.</span></footer>
  </div>
</div>

<style>
  .scrim { position: fixed; inset: 0; z-index: 90; display: flex; align-items: center; justify-content: center; padding: 24px; background: rgb(20 20 24 / .38);
    opacity: 0; visibility: hidden; transition: opacity .22s var(--ease), visibility 0s linear .22s; }
  .scrim.open { opacity: 1; visibility: visible; transition-delay: 0s; }
  .dialog { width: min(1080px, 100%); height: min(780px, 100%); display: flex; flex-direction: column; background: var(--surface); border: 1px solid var(--line); border-radius: var(--r-panel);
    box-shadow: 0 24px 60px var(--shadow); overflow: hidden; transform: translateY(10px) scale(.985); transition: transform .26s var(--ease); }
  .scrim.open .dialog { transform: none; }

  /* top: the title, the search box in the middle, close on the right */
  .top { flex: none; display: flex; align-items: center; gap: 16px; padding: 14px 16px 14px 22px; border-bottom: 1px solid var(--hair); }
  .top h2 { margin: 0; width: 196px; flex: none; font-size: 20px; font-weight: 700; letter-spacing: -.02em; }
  .search { flex: 1; max-width: 560px; height: 40px; display: flex; align-items: center; gap: 10px; padding: 0 8px 0 14px; border-radius: var(--r-pill); border: 1.5px solid var(--line); background: var(--sunk); transition: border-color .2s var(--ease), background-color .2s var(--ease); }
  .search:focus-within { border-color: var(--ink); background: var(--surface); }
  .search > svg { width: 17px; height: 17px; flex: none; fill: none; stroke: var(--muted); stroke-width: 1.9; stroke-linecap: round; }
  .search input { flex: 1; min-width: 0; height: 100%; border: 0; background: transparent; color: var(--ink); font: 500 14px var(--sans); outline: none; }
  .search input::-webkit-search-cancel-button { display: none; }
  kbd { flex: none; font: 500 10px/1 var(--mono); letter-spacing: .06em; color: var(--faint); border: 1px solid var(--line); border-radius: 6px; padding: 4px 6px; }
  .clear, .x { flex: none; display: flex; align-items: center; justify-content: center; padding: 0; border-radius: 50%; color: var(--ink); }
  .clear { width: 26px; height: 26px; border: 0; background: var(--hair); }
  .x { width: 34px; height: 34px; margin-left: auto; border: 1px solid var(--line); background: var(--surface); }
  .clear svg, .x svg { width: 14px; height: 14px; fill: none; stroke: currentColor; stroke-width: 1.9; stroke-linecap: round; }

  .split { flex: 1; min-height: 0; display: flex; }
  nav { width: 230px; flex: none; padding: 14px 12px; display: flex; flex-direction: column; gap: 2px; overflow-y: auto; border-right: 1px solid var(--hair); background: var(--bg); }
  nav button { display: flex; align-items: center; gap: 11px; height: 40px; padding: 0 12px; border: 0; border-radius: var(--r-row); background: transparent; color: var(--muted); font-size: 14px; font-weight: 500; text-align: left;
    transition: background-color .2s var(--ease), color .2s var(--ease), opacity .2s var(--ease); }
  nav button:hover { background: var(--hair); color: var(--ink); }
  nav button.cur { background: var(--ink); color: var(--inv); font-weight: 600; }
  nav button.dim { opacity: .38; }
  /* Getting started stands out in the list: it is where the beta testers join. */
  nav .joinTag { margin-left: auto; padding: 2px 7px; border-radius: var(--r-pill); background: var(--signal); color: var(--on-signal); font: 600 10.5px/1.3 var(--sans); }
  nav .soon { margin-left: auto; font: 500 10px/1 var(--mono); color: var(--faint); white-space: nowrap; }
  .soonnote { margin: 0 0 12px; padding: 10px 14px; border-radius: var(--r-row); background: var(--sunk); color: var(--muted); font-size: 13px; }
  .soonbody { opacity: .42; filter: grayscale(1); pointer-events: none; user-select: none; }
  nav svg { width: 18px; height: 18px; flex: none; fill: none; stroke: currentColor; stroke-width: 1.7; stroke-linecap: round; stroke-linejoin: round; }
  nav .w { flex: 1; min-width: 0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  nav .n { flex: none; min-width: 20px; height: 20px; padding: 0 6px; border-radius: var(--r-pill); background: var(--signal); color: var(--on-signal); font: 600 11px/20px var(--mono); text-align: center; }

  .body { flex: 1; min-width: 0; overflow-y: auto; padding: 22px 28px 28px; scroll-padding: 24px; }
  .hidden { display: none; }
  .shead { margin-bottom: 18px; }
  .shead h3 { margin: 0 0 4px; font-size: 26px; font-weight: 700; letter-spacing: -.03em; }
  .shead p { margin: 0; max-width: 70ch; font-size: 14px; line-height: 1.5; color: var(--muted); }
  .banner { margin-bottom: 14px; padding: 10px 12px; border-radius: var(--r-row); border: 1px solid var(--warn); color: var(--warn); font-size: 13px; }
  .pane { max-width: 860px; }
  /* the section's own title is shown above; the screens' built-in headings would repeat it */
  .pane :global(.page > header), .pane :global(.voice.set > header) { display: none; }

  /* search results: a flat list, the section in small type above each setting */
  .results { display: flex; flex-direction: column; gap: 2px; max-width: 860px; }
  .count { margin: 0 0 10px; font: 500 11px/1.3 var(--mono); letter-spacing: .1em; text-transform: uppercase; color: var(--muted); }
  .results button { display: grid; grid-template-columns: 1fr; gap: 1px; padding: 10px 14px; border: 1px solid transparent; border-radius: var(--r-row); background: transparent; text-align: left; color: var(--ink); }
  .results button.on { background: var(--sunk); border-color: var(--line); }
  .rs { font: 500 10px/1.4 var(--mono); letter-spacing: .1em; text-transform: uppercase; color: var(--signal-ink); }
  .rt { font-size: 14px; font-weight: 600; }
  .rh { font-size: 12px; color: var(--muted); line-height: 1.35; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .none { display: flex; flex-direction: column; gap: 4px; padding: 40px 0; text-align: center; }
  .none strong { font-size: 15px; }
  .none span { font-size: 13px; color: var(--muted); }

  footer { flex: none; display: flex; align-items: center; justify-content: space-between; gap: 12px; padding: 8px 22px; border-top: 1px solid var(--hair); min-height: 36px; }
  footer .tip { font: 500 11px/1.3 var(--mono); letter-spacing: .06em; color: var(--faint); }
  footer :global(.msg) { font-size: 12px; }
  footer :global(.msg.ok) { color: var(--ok); }
  footer :global(.msg.bad) { color: var(--bad); }

  /* ---- the engine's settings (FieldCards) and the older cards, in the profile-settings row style:
     a group with a small heading, rows of name and hint on the left and the control on the right */
  .groups { display: contents; }
  .legacy { max-width: 860px; display: flex; flex-direction: column; gap: 14px; font-size: 14px; }
  .legacy :global(.card) { background: var(--surface); border: 1px solid var(--line); border-radius: var(--r-card); padding: 6px 20px 8px; box-shadow: 0 1px 3px var(--shadow); }
  .legacy :global(.card > .label) { margin: 12px 0 2px; font: 600 11px/1.3 var(--mono); letter-spacing: .12em; text-transform: uppercase; color: var(--muted); }
  .legacy :global(.card > .hint) { margin: 0 0 6px; font-size: 13px; color: var(--muted); line-height: 1.45; max-width: 70ch; }
  .legacy :global(.setting), .legacy :global(.srow) { display: grid; grid-template-columns: minmax(0, 1fr) auto; align-items: center; gap: 6px 24px; padding: 12px 0; border-top: 1px solid var(--hair); }
  .legacy :global(.card > .hint + .setting), .legacy :global(.card > .label + .setting), .legacy :global(.card > .hint + .srow), .legacy :global(.card > .label + .srow) { border-top: 0; }
  .legacy :global(.setting .name), .legacy :global(.rname) { font-size: 14px; font-weight: 600; color: var(--ink); }
  .legacy :global(.setting .hint), .legacy :global(.rtext .hint) { margin-top: 2px; font-size: 12px; color: var(--muted); line-height: 1.4; }
  .legacy :global(.setting .control), .legacy :global(.ctl) { display: flex; align-items: center; justify-content: flex-end; gap: 10px; flex-wrap: wrap; }
  .legacy :global(.setting select), .legacy :global(input[type=number]), .legacy :global(input[type=text]), .legacy :global(input[type=password]), .legacy :global(textarea) {
    height: 36px; min-width: 170px; max-width: 260px; padding: 0 12px; border-radius: var(--r-field); border: 1.5px solid var(--line); background: var(--surface); color: var(--ink); font: 500 13px var(--sans); outline: none; }
  .legacy :global(textarea) { height: auto; padding: 8px 12px; }
  /* an engine setting's drop-down (Select): as wide and heavy as the old one */
  .legacy :global(.setting .sel) { min-width: 170px; max-width: 260px; font: 500 13px var(--sans); cursor: pointer; }
  .legacy :global(.setting .text) { min-width: 0; }
  .legacy :global(select:focus-visible), .legacy :global(input:focus-visible), .legacy :global(textarea:focus-visible) { border-color: var(--ink); }
  .legacy :global(input[type=range]) { width: 170px; accent-color: var(--ink); }
  .legacy :global(.num) { min-width: 3em; text-align: right; font: 500 12px var(--mono); color: var(--muted); }
  .legacy :global(.state) { font: 600 11px/1 var(--mono); letter-spacing: .08em; text-transform: uppercase; color: var(--muted); }
  .legacy :global(.big) { margin: 4px 0 2px; font-size: 16px; font-weight: 600; }
  .legacy :global(.swatch) { width: 16px; height: 16px; border-radius: 5px; border: 1px solid var(--line); display: inline-block; }
  .legacy :global(.tail) { display: flex; align-items: center; justify-content: space-between; gap: 12px; }
  .legacy :global(.msg) { font-size: 12px; color: var(--muted); min-height: 1.4em; }
  .legacy :global(.msg:empty) { display: none; }
  .legacy :global(.msg.ok) { color: var(--ok); }
  .legacy :global(.msg.bad) { color: var(--bad); }
  /* buttons: quiet pills, as in the profile settings */
  .legacy :global(button.action) { height: 32px; padding: 0 14px; border-radius: var(--r-pill); border: 0; background: var(--ink); color: var(--inv); font: 600 12px var(--sans); cursor: pointer; }
  .legacy :global(button.action.quiet) { border: 1px solid var(--line); background: transparent; color: var(--ink); }
  .legacy :global(button.action.danger) { color: var(--bad); }
  .legacy :global(.card > button.action) { margin: 6px 8px 8px 0; }
  .legacy :global(button.action:disabled) { opacity: .45; cursor: default; }
  /* the switch: the same pill as the profile settings, knob slides right and turns orange when on */
  .legacy :global(.switch) { position: relative; width: 52px; height: 30px; flex: none; }
  .legacy :global(.switch input) { position: absolute; inset: 0; z-index: 1; width: 100%; height: 100%; margin: 0; opacity: 0; cursor: pointer; }
  .legacy :global(.track) { position: absolute; inset: 0; border-radius: var(--r-pill); border: 1.5px solid var(--line); background: var(--hair); transition: background-color .2s var(--ease), border-color .2s var(--ease); }
  .legacy :global(.track::after) { content: ''; position: absolute; top: 2px; left: 2px; width: 23px; height: 23px; border-radius: 50%; background: var(--surface); box-shadow: var(--shadow-chosen); transition: transform .22s var(--ease), background-color .2s var(--ease); }
  .legacy :global(.switch input:checked + .track) { background: var(--ink); border-color: var(--ink); }
  .legacy :global(.switch input:checked + .track::after) { transform: translateX(22px); background: var(--signal); }
  .legacy :global(.switch input:focus-visible + .track) { outline: 2px solid var(--signal); outline-offset: 2px; }
  .legacy :global(.switch input:disabled) { cursor: not-allowed; }
  .legacy :global(.switch input:disabled + .track) { opacity: .5; }
  /* activity */
  .legacy :global(ul) { list-style: none; margin: 6px 0 4px; padding: 0; max-height: 360px; overflow: auto; }
  .legacy :global(li) { display: flex; gap: 12px; padding: 7px 0; border-top: 1px solid var(--hair); font-size: 13px; }
  .legacy :global(li:first-child) { border-top: 0; }
  .legacy :global(li time) { flex: none; font: 500 12px var(--mono); color: var(--muted); }
  .legacy :global(li.bad) { color: var(--bad); }
  .legacy :global(li.note) { color: var(--warn); }
  .legacy :global(li.skipped) { color: var(--muted); }
  .legacy :global(.empty) { padding: 8px 0 10px; font-size: 13px; color: var(--muted); }

  /* a setting found by search lights up for a moment */
  :global(.s-flash) { animation: s-flash 1.8s var(--ease); border-radius: var(--r-row); }
  @keyframes -global-s-flash { 0%, 35% { box-shadow: 0 0 0 3px var(--halo); background-color: color-mix(in srgb, var(--signal) 7%, transparent); } 100% { box-shadow: 0 0 0 3px transparent; } }

  /* a setting the app points at: a box round the row that blinks (a steady box if motion is reduced) */
  :global(.spot) { border-radius: var(--r-row); outline: 3px solid var(--signal); outline-offset: 6px; animation: spot .9s ease-in-out infinite; }
  @keyframes -global-spot { 0%, 100% { outline-color: var(--signal); box-shadow: 0 0 0 10px var(--halo); } 50% { outline-color: transparent; box-shadow: 0 0 0 10px transparent; } }
  @media (prefers-reduced-motion: reduce) { :global(.spot) { animation: none; } }

  /* a small window: the sections become a row of tabs over the content */
  @media (max-width: 820px) {
    .scrim { padding: 12px; }
    .top h2 { display: none; }
    .split { flex-direction: column; }
    nav { width: auto; flex-direction: row; overflow-x: auto; overflow-y: hidden; border-right: 0; border-bottom: 1px solid var(--hair); padding: 8px; scrollbar-width: none; }
    nav button { flex: none; height: 34px; }
    .body { padding: 18px; }
    .legacy :global(.setting), .legacy :global(.srow) { grid-template-columns: minmax(0, 1fr); }
    .legacy :global(.setting .control), .legacy :global(.ctl) { justify-content: flex-start; }
  }
</style>
