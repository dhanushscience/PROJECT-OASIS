<script>
  import { status } from '../status.svelte.js';
  import Switch from './Switch.svelte';

  /** `active`: this section is the one showing, so the list is read again each time it opens. */
  let { active = false, title = undefined } = $props();

  const { invoke } = window.__TAURI__?.core ?? { invoke: async () => { throw new Error('Not running inside OASIS.'); } };

  /** @typedef {{ id: string, time: string, style: string, raw: string, text: string, audio_ms: number, has_audio: boolean }} Entry */
  let entries = $state(/** @type {Entry[]} */ ([]));
  let keep = $state(false);
  let loaded = $state(false);
  let daily = $state(/** @type {Record<string, { words: number, fixes: number }>} */ ({})); // lifetime numbers, kept after a delete
  let usage = $state({ entries: 0, recordings: 0, bytes: 0 });
  let problem = $state('');
  const ready = $derived(!!status.engine);
  // Below 1400 px the streak card is a third of the row: show the day count only, no dot grid.
  let narrow = $state(false);
  $effect(() => {
    const q = matchMedia("(max-width: 1399px)");
    const set = () => (narrow = q.matches);
    set();
    q.addEventListener("change", set);
    return () => q.removeEventListener("change", set);
  });

  async function load() {
    try {
      const reply = await invoke('settings_fields');
      const fields = reply.sections.find((/** @type {{ id: string }} */ s) => s.id === 'voice')?.fields ?? [];
      keep = !!fields.find((/** @type {{ id: string }} */ f) => f.id === 'voice.keep_history')?.value;
      entries = await invoke('history_list');
      usage = await invoke('history_usage');
      daily = (await invoke('history_stats')).days;
      problem = '';
      loaded = true;
    } catch (e) { problem = String(e); }
  }
  $effect(() => { if (ready && active) load(); });
  // A dictation made while this section is open shows up at once (it is saved just before the text is typed).
  $effect(() => {
    const off = window.__TAURI__?.event.listen('engine-event', (/** @type {{ payload: { type: string } }} */ e) => {
      if (e.payload.type === 'transcript' && active && keep) setTimeout(load, 300);
    });
    return () => { off?.then((/** @type {() => void} */ stop) => stop()); };
  });

  async function setKeep(/** @type {boolean} */ on) {
    try { await invoke('set_setting', { id: 'voice.keep_history', value: on }); keep = on; problem = ''; } catch (e) { problem = String(e); }
  }
  const openFolder = () => invoke('open_history_folder').catch((/** @type {unknown} */ e) => (problem = String(e)));

  // ---- the list, a heading per day
  const pad = (/** @type {number} */ n) => String(n).padStart(2, '0');
  const ymd = (/** @type {Date} */ d) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
  function dayLabel(/** @type {string} */ day) {
    const t = new Date();
    if (day === ymd(t)) return 'Today';
    t.setDate(t.getDate() - 1);
    if (day === ymd(t)) return 'Yesterday';
    return new Date(`${day}T00:00:00`).toLocaleDateString(undefined, { weekday: 'long', month: 'short', day: 'numeric' });
  }
  const days = $derived.by(() => {
    /** @type {{ day: string, items: Entry[] }[]} */
    const out = [];
    for (const e of entries) {
      const day = e.time.slice(0, 10);
      if (out.at(-1)?.day === day) out.at(-1)?.items.push(e); else out.push({ day, items: [e] });
    }
    return out;
  });

  // ---- play and copy
  /** @type {HTMLAudioElement | null} */
  let player = null;
  let playing = $state('');
  let copied = $state('');
  function stop() { player?.pause(); if (player) URL.revokeObjectURL(player.src); player = null; playing = ''; }
  $effect(() => stop); // leaving the screen stops the sound
  async function play(/** @type {Entry} */ e) {
    const same = playing === e.id;
    stop();
    if (same) return;
    try {
      const bytes = Uint8Array.from(atob(await invoke('history_audio', { id: e.id })), (c) => c.charCodeAt(0));
      player = new Audio(URL.createObjectURL(new Blob([bytes], { type: 'audio/wav' })));
      player.onended = stop;
      playing = e.id;
      await player.play();
    } catch (x) { stop(); problem = String(x); }
  }
  // ---- the ⋮ menu: undo/redo the clean-up, delete, extract the audio
  let menu = $state(''); // id of the row whose menu is open
  let raws = $state(/** @type {Record<string, boolean>} */ ({})); // rows showing what the speech model heard
  let sure = $state(''); // id awaiting the second click on Delete
  const shown = (/** @type {Entry} */ e) => (raws[e.id] ? e.raw : e.text);
  // Word diff raw → edited (LCS): 'del' = the AI removed it, 'add' = the AI added it. Dictation-sized text, so O(n·m) is fine.
  function diff(/** @type {string} */ a, /** @type {string} */ b) {
    const x = a.split(/(\s+)/).filter(Boolean), y = b.split(/(\s+)/).filter(Boolean);
    const L = Array.from({ length: x.length + 1 }, () => new Array(y.length + 1).fill(0));
    for (let i = x.length - 1; i >= 0; i--) for (let j = y.length - 1; j >= 0; j--)
      L[i][j] = x[i] === y[j] ? L[i + 1][j + 1] + 1 : Math.max(L[i + 1][j], L[i][j + 1]);
    const out = [];
    let i = 0, j = 0;
    while (i < x.length || j < y.length) {
      if (i < x.length && j < y.length && x[i] === y[j]) { out.push({ t: x[i++], k: '' }); j++; }
      else if (j < y.length && (i >= x.length || L[i][j + 1] >= L[i + 1][j])) out.push({ t: y[j++], k: 'add' });
      else out.push({ t: x[i++], k: 'del' });
    }
    return out;
  }
  // An entry never changes once saved: each comparison is worked out once, not again after every reload.
  /** @type {Map<string, { t: string, k: string }[]>} */
  const diffs = new Map();
  function diffOf(/** @type {Entry} */ e) {
    let d = diffs.get(e.id);
    if (!d) diffs.set(e.id, (d = diff(e.raw, e.text)));
    return d;
  }
  // ---- stats: fixes = runs of changed words between what was heard and what was typed
  const stats = $derived.by(() => {
    let words = 0, fixes = 0;
    /** @type {Record<string, number>} */
    const perDay = {};
    for (const [day, d] of Object.entries(daily)) { words += d.words; fixes += d.fixes; perDay[day] = d.words; }
    const set = new Set(Object.keys(daily));
    let longest = 0, run = 0;
    const sorted = [...set].sort();
    for (let i = 0; i < sorted.length; i++) {
      const gap = i && (new Date(sorted[i]).getTime() - new Date(sorted[i - 1]).getTime()) / 864e5;
      run = i && gap === 1 ? run + 1 : 1;
      longest = Math.max(longest, run);
    }
    // current streak: back from today (or yesterday, if nothing is said yet today)
    const t = new Date();
    if (!set.has(ymd(t))) t.setDate(t.getDate() - 1);
    let current = 0;
    const inStreak = new Set();
    for (; set.has(ymd(t)); t.setDate(t.getDate() - 1)) { current++; inStreak.add(ymd(t)); }
    // the last 12 weeks, one dot a day, Sunday on the top row; a dot's shade follows that day's words
    const peak = Math.max(1, ...Object.values(perDay));
    // 13 week columns ending with this week, Sunday on the top row; days still to come stay empty
    const today = ymd(new Date());
    const first = new Date(); first.setDate(first.getDate() - first.getDay() - 77);
    const cells = [];
    for (let i = 0; i < 91; i++) {
      const d = new Date(first); d.setDate(first.getDate() + i);
      const day = ymd(d), n = perDay[day] ?? 0;
      cells.push(day > today ? null : { day, n, lvl: n ? Math.ceil(4 * n / peak) : 0, streak: inStreak.has(day) }); // 4 shades, by share of the busiest day
    }
    return { words, fixes, current, longest, cells };
  });
  $effect(() => {
    if (!menu) return;
    const close = () => { menu = ''; sure = ''; };
    const onKey = (/** @type {KeyboardEvent} */ k) => { if (k.key === 'Escape') close(); };
    window.addEventListener('click', close);
    window.addEventListener('keydown', onKey);
    return () => { window.removeEventListener('click', close); window.removeEventListener('keydown', onKey); };
  });
  async function remove(/** @type {Entry} */ e) {
    if (sure !== e.id) { sure = e.id; return; } // the menu stays open for the confirming click
    try { await invoke('history_delete', { id: e.id }); entries = entries.filter((x) => x.id !== e.id); } catch (x) { problem = String(x); }
    menu = ''; sure = '';
  }
  async function extract(/** @type {Entry} */ e) {
    try {
      const bytes = Uint8Array.from(atob(await invoke('history_audio', { id: e.id })), (c) => c.charCodeAt(0));
      const a = document.createElement('a');
      a.href = URL.createObjectURL(new Blob([bytes], { type: 'audio/wav' }));
      a.download = `${e.id}.wav`;
      a.click();
      setTimeout(() => URL.revokeObjectURL(a.href), 4000);
    } catch (x) { problem = String(x); }
  }
  let note = $state('');

  // ---- free up space: delete the recordings (or recordings and texts) of a range of days
  const size = (/** @type {number} */ b) => (b >= 1e9 ? `${(b / 1e9).toFixed(1)} GB` : b >= 1e6 ? `${Math.round(b / 1e6)} MB` : b >= 1e3 ? `${Math.round(b / 1e3)} KB` : `${b} B`);
  let clear = $state({ open: false, preset: 'w1', mode: 'older', days: 7, from: '', to: '', audioOnly: true, n: 0, bytes: 0, busy: false, err: '' });
  // The short list the dialog offers; each row shows how much it would free. "Custom" opens days or dates.
  // `main` ones are the four tiles shown at first; the rest wait under "More options".
  const PRESETS = [
    { id: 'w1', title: 'Older than 1 week', hint: 'Recommended', mode: 'older', days: 7, main: true },
    { id: 'm1', title: 'Older than 1 month', hint: '', mode: 'older', days: 30, main: true },
    { id: 'm3', title: 'Older than 3 months', hint: '', mode: 'older', days: 90, main: true },
    { id: 'all', title: 'Everything', hint: 'Every recording', mode: 'all', days: 0, main: true },
    { id: 'd1', title: 'Older than 1 day', hint: '', mode: 'older', days: 1, main: false },
    { id: 'd3', title: 'Older than 3 days', hint: '', mode: 'older', days: 3, main: false },
    { id: 'custom', title: 'Custom…', hint: '', mode: 'older', days: 0, main: false },
  ];
  let sizes = $state(/** @type {Record<string, number>} */ ({ w1: 0, m1: 0, m3: 0, all: 0, d1: 0, d3: 0 }));
  let moreOpen = $state(false);
  function pick(/** @type {string} */ id) {
    const p = PRESETS.find((x) => x.id === id);
    if (!p) return;
    clear.preset = id; clear.mode = p.mode;
    if (p.days) clear.days = p.days;
  }
  const kept = $derived(Math.max(0, usage.bytes - clear.bytes));
  const freedPct = $derived(usage.bytes ? Math.min(100, (clear.bytes / usage.bytes) * 100) : 0);
  const dayAgo = (/** @type {number} */ n) => { const d = new Date(); d.setDate(d.getDate() - n); return ymd(d); };
  /** The range as `[from, to]` (inclusive days, null = open), or null while the inputs are not usable. */
  function range() {
    const n = Math.max(1, Math.floor(Number(clear.days)) || 0);
    if (clear.mode === 'older') return [null, dayAgo(n)];
    if (clear.mode === 'newer') return [dayAgo(n - 1), null];
    if (clear.mode === 'between') return clear.from && clear.to && clear.from <= clear.to ? [clear.from, clear.to] : null;
    return [null, null];
  }
  async function count() {
    const r = range();
    if (!r) { clear.n = 0; clear.bytes = 0; return; }
    try {
      [clear.n, clear.bytes] = await invoke('history_clear_range', { from: r[0], to: r[1], audioOnly: clear.audioOnly, dryRun: true });
      clear.err = '';
    } catch (x) { clear.err = String(x); }
  }
  $effect(() => { if (clear.open) { void [clear.mode, clear.days, clear.from, clear.to, clear.audioOnly]; count(); } });
  // How much each row of the list would free (dry runs), read again when "also delete the texts" changes.
  async function loadSizes() {
    for (const p of PRESETS) {
      if (p.id === 'custom') continue;
      const to = p.mode === 'all' ? null : dayAgo(p.days);
      try { sizes[p.id] = (await invoke('history_clear_range', { from: null, to, audioOnly: clear.audioOnly, dryRun: true }))[1]; } catch { sizes[p.id] = 0; }
    }
  }
  $effect(() => { if (clear.open) { void clear.audioOnly; loadSizes(); } });
  async function doClear() {
    const r = range();
    if (!r) return;
    clear.busy = true;
    try {
      await invoke('history_clear_range', { from: r[0], to: r[1], audioOnly: clear.audioOnly, dryRun: false });
      clear.open = false; note = `Freed ${size(clear.bytes)}.`;
      await load();
    } catch (x) { clear.err = String(x); }
    clear.busy = false;
  }
  $effect(() => {
    if (!clear.open) return;
    const onKey = (/** @type {KeyboardEvent} */ k) => { if (k.key === 'Escape') clear.open = false; };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  });

  async function copy(/** @type {Entry} */ e) {
    try {
      await navigator.clipboard.writeText(shown(e));
      copied = e.id;
      setTimeout(() => { if (copied === e.id) copied = ''; }, 1400);
    } catch { problem = 'The text could not be copied.'; }
  }
</script>

<div class="wrap">
  <div class="topline">
    {@render title?.()}
    {#if ready && loaded}
    <section class="card head" aria-label="History settings" title="Each dictation is saved on this PC as a recording and its text. Nothing is sent anywhere; to help improve the speech model, share the folder yourself, when you choose to.">
      <div class="used" title="Recordings and texts kept on this PC"><b>{size(usage.bytes)}</b><span class="lab">{usage.entries.toLocaleString()} dictation{usage.entries === 1 ? '' : 's'} stored</span></div>
      <button type="button" class="quiet" onclick={() => { clear.open = true; clear.err = ''; note = ''; }}>Free up space…</button>
      <button type="button" class="quiet" onclick={openFolder}>Open folder</button>
      <Switch checked={keep} label="Keep my dictation history" onchange={setKeep} />
    </section>
    {/if}
  </div>

  {#if !ready}
    <p class="hint">The history appears here once OASIS is running.</p>
  {:else if loaded}

    {#if problem}<span class="problem" role="alert">{problem}</span>{:else if note}<span class="hint" role="status">{note}</span>{/if}

    <div class="body">
    <div class="stats" aria-label="Your numbers">
      <section class="card stat"><div class="big">{stats.fixes.toLocaleString()}</div><div class="lab">Fixes made</div></section>
      <section class="card stat"><div class="big">{stats.words.toLocaleString()}</div><div class="lab">Total words dictated</div></section>
      <section class="card stat">
        <div class="big">{stats.current} day{stats.current === 1 ? '' : 's'}</div>
        <div class="lab">Streak · longest {stats.longest}</div>
        {#if !narrow}
        <div class="heat" role="img" aria-label="Days you dictated in the last 12 weeks">
          {#each stats.cells as c}
            {#if c}<i class="l{c.lvl}" class:streak={c.streak} title="{dayLabel(c.day)}: {c.n} word{c.n === 1 ? '' : 's'}"></i>{:else}<i class="pad"></i>{/if}
          {/each}
        </div>
        <div class="key">
          <span>Less</span>{#each [1, 2, 3, 4] as l}<i class="l{l}"></i>{/each}<span>More</span>
          <i class="streak"></i><span>Current streak</span>
        </div>
        {/if}
      </section>
    </div>

    <div class="list" aria-label="Dictation history">
      {#each days as d (d.day)}
        <h2 class="day lab">{dayLabel(d.day)}</h2>
        <ul>
          {#each d.items as e (e.id)}
            <li class="row">
              <time class="when mono" datetime={e.time.replace(' ', 'T')} title={e.time}>{e.time.slice(11, 16)}</time>
              <p class="text">{#if raws[e.id]}{#each diffOf(e) as s}<span class={s.k}>{s.t}</span>{/each}{:else}{e.text}{/if}</p>
              <span class="acts" class:show={playing === e.id || copied === e.id || menu === e.id}>
                {#if e.has_audio}
                  <button type="button" class="quiet" onclick={() => play(e)}>{playing === e.id ? 'Stop audio' : 'Play audio'}</button>
                {/if}
                <button type="button" class="quiet" onclick={() => copy(e)}>{copied === e.id ? 'Copied' : 'Copy text'}</button>
                <span class="mwrap">
                  <button type="button" class="quiet dots" aria-label="More" aria-expanded={menu === e.id}
                    onclick={(ev) => { ev.stopPropagation(); menu = menu === e.id ? '' : e.id; sure = ''; }}>⋮</button>
                  {#if menu === e.id}
                    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
                    <div class="menu" onclick={(ev) => ev.stopPropagation()}>
                      {#if e.raw !== e.text}
                        <button type="button" onclick={() => { raws[e.id] = !raws[e.id]; menu = ''; }}>{raws[e.id] ? 'Redo AI edit' : 'Undo AI edit'}</button>
                      {/if}
                      {#if e.has_audio}
                        <button type="button" onclick={() => { extract(e); menu = ''; }}>Extract audio</button>
                      {/if}
                      <button type="button" class="bad" onclick={() => remove(e)}>{sure === e.id ? 'Click again to delete' : 'Delete transcript'}</button>
                    </div>
                  {/if}
                </span>
              </span>
            </li>
          {/each}
        </ul>
      {:else}
        <p class="hint empty">{keep ? 'Nothing yet. Hold your talk button and dictate: it shows up here.' : 'The history is off. Turn it on above, and each dictation from then on is kept here.'}</p>
      {/each}
    </div>
    </div>
  {:else}
    <p class="hint" role="status">{problem || 'Loading the history…'}</p>
  {/if}

  {#if clear.open}
    <div class="scrim" role="presentation" onclick={(e) => e.target === e.currentTarget && (clear.open = false)}>
      <div class="box" role="dialog" aria-modal="true" aria-labelledby="clear-title">
        <div class="dh">
          <h2 id="clear-title">Free up space</h2>
          <p class="mtop"><b>{size(usage.bytes)}</b> used by {usage.entries.toLocaleString()} dictations</p>
        </div>

        <div class="meter" role="img" aria-label="{size(usage.bytes)} used. {size(clear.bytes)} would be deleted.">
          <div class="track"><i style:width="{freedPct}%"></i></div>
          <p class="mkey"><span class="gone">Delete {size(clear.bytes)}</span><span>Keep {size(kept)}</span></p>
        </div>

        <div class="tiles" role="radiogroup" aria-label="What to delete">
          {#each PRESETS.filter((p) => p.main) as p}
            <label class="tile">
              <input type="radio" name="clear-preset" value={p.id} checked={clear.preset === p.id} onchange={() => pick(p.id)} />
              <span class="tt">{p.title}</span>
              <span class="ts" class:none={!sizes[p.id]}>{sizes[p.id] ? size(sizes[p.id]) : 'Nothing to free'}</span>
              {#if p.hint}<span class="th">{p.hint}</span>{/if}
            </label>
          {/each}
        </div>

        <button type="button" class="more" aria-expanded={moreOpen} onclick={() => (moreOpen = !moreOpen)}>
          More options{#if !PRESETS.find((p) => p.id === clear.preset)?.main} · {PRESETS.find((p) => p.id === clear.preset)?.title}{/if}
          <svg viewBox="0 0 12 12" aria-hidden="true"><path d="M2.5 4.5 6 8l3.5-3.5" /></svg>
        </button>

        {#if moreOpen}
          <div class="morebox">
            <div class="quick" role="radiogroup" aria-label="More choices">
              {#each PRESETS.filter((p) => !p.main) as p}
                <label class="pillopt">
                  <input type="radio" name="clear-preset" value={p.id} checked={clear.preset === p.id} onchange={() => pick(p.id)} />
                  <span>{p.title}{#if p.id !== 'custom'} <em class:none={!sizes[p.id]}>{sizes[p.id] ? size(sizes[p.id]) : '·'}</em>{/if}</span>
                </label>
              {/each}
            </div>

            {#if clear.preset === 'custom'}
              <div class="custom">
                <div class="seg" role="radiogroup" aria-label="Custom range">
                  <label class="chip"><input type="radio" bind:group={clear.mode} value="older" /><span>Older than</span></label>
                  <label class="chip"><input type="radio" bind:group={clear.mode} value="newer" /><span>Newer than</span></label>
                  <label class="chip"><input type="radio" bind:group={clear.mode} value="between" /><span>Between dates</span></label>
                </div>
                {#if clear.mode === 'between'}
                  <div class="detail"><input type="date" aria-label="From" bind:value={clear.from} /><span>to</span><input type="date" aria-label="To" bind:value={clear.to} /></div>
                {:else}
                  <div class="detail"><input class="num" type="number" min="1" aria-label="Number of days" bind:value={clear.days} /><span>days</span></div>
                {/if}
              </div>
            {/if}

            <label class="texts">
              <input type="checkbox" checked={!clear.audioOnly} onchange={(e) => (clear.audioOnly = !e.currentTarget.checked)} />
              <span><b>Also delete the written texts</b><small>Off keeps your texts in the history.</small></span>
            </label>
          </div>
        {/if}

        {#if clear.err}<p class="problem" role="status">{clear.err}</p>
        {:else if clear.preset === 'custom' && !range()}<p class="keepnote" role="status">Pick a start and an end date.</p>{/if}

        <div class="foot">
          <p class="keepnote">Word count, fixes and streak always stay.</p>
          <div class="btns">
            <button type="button" class="keep" onclick={() => (clear.open = false)}>Cancel</button>
            <button type="button" class="yes" disabled={clear.busy || !clear.n} onclick={doClear}>{clear.n ? `Delete ${size(clear.bytes)}` : 'Nothing to delete'}</button>
          </div>
        </div>
      </div>
    </div>
  {/if}
</div>

<style>
  .wrap { flex: 1; min-height: 0; display: flex; flex-direction: column; gap: 14px; min-width: 0; max-width: 980px; }
  .card { border: 1px solid var(--line); background: var(--surface); border-radius: var(--r-card); padding: 14px 18px; }
  /* the title on the left, the small history box on the right; the box drops below the title when the window is narrow */
  .topline { display: flex; align-items: flex-end; justify-content: space-between; flex-wrap: wrap; gap: 10px 24px; }
  .topline > :global(.titlerow) { flex: 1 1 520px; min-width: 0; }
  .head { flex: none; display: flex; align-items: center; gap: 6px; padding: 10px 14px 10px 18px; }
  /* Inside the small box the two actions are plain text and the switch is scaled down, so nothing outweighs the figures. */
  .head { gap: 8px; }
  .head .used { margin-right: 8px; }
  .head .quiet { height: 28px; padding: 0 12px; font-weight: 600; }
  .head .quiet:hover { border-color: var(--ink); }
  .head :global(.switch) { zoom: .875; margin-left: 4px; }
  .rtext { flex: 1 1 320px; min-width: 0; }
  .rname { font-size: 14px; font-weight: 600; color: var(--ink); }
  .hint { margin: 2px 0 0; font-size: 12px; line-height: 1.45; color: var(--muted); max-width: 72ch; }
  .body { flex: 1; min-height: 320px; display: grid; grid-template-columns: minmax(0, 1fr); grid-template-rows: auto minmax(0, 1fr); gap: 14px; }
  .stats { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 12px; align-items: start; }
  .heat { margin-top: 12px; display: grid; grid-template-columns: repeat(13, 1fr); grid-template-rows: repeat(7, auto); grid-auto-flow: column; gap: 4px; }
  .heat i { aspect-ratio: 1; border-radius: 50%; background: var(--hair); }
  .heat i.l1, .key i.l1 { background: color-mix(in srgb, var(--ok) 30%, var(--hair)); }
  .heat i.l2, .key i.l2 { background: color-mix(in srgb, var(--ok) 55%, var(--hair)); }
  .heat i.l3, .key i.l3 { background: color-mix(in srgb, var(--ok) 80%, var(--hair)); }
  .heat i.l4, .key i.l4 { background: var(--ok); }
  .heat i.streak, .key i.streak { box-shadow: 0 0 0 1.5px var(--ok); }
  .key { margin-top: 12px; display: flex; align-items: center; flex-wrap: wrap; gap: 5px; font: 500 11px/1 var(--mono); color: var(--muted); }
  .key i { width: 12px; height: 12px; border-radius: 50%; background: var(--hair); }
  .key i.streak { background: none; margin-left: 10px; }
  .heat i.pad { background: none; }
  /* wide window: the numbers sit in a column at the right of the list */
  @media (min-width: 1400px) {
    .wrap { max-width: 1320px; }
    .body { grid-template-columns: minmax(0, 1fr) 320px; grid-template-rows: minmax(0, 1fr); align-items: start; }
    .stats { grid-column: 2; grid-row: 1; grid-template-columns: minmax(0, 1fr); }
    .list { grid-column: 1; grid-row: 1; height: 100%; }
  }
  .stat .big { font-size: 28px; font-weight: 600; color: var(--ink); line-height: 1.1; }
  .stat .lab { margin-top: 4px; }
  .empty { padding: 18px 4px; }
  .problem { font-size: 12px; color: var(--bad); }
  .lab { font: 500 11px/1.3 var(--mono); letter-spacing: .1em; text-transform: uppercase; color: var(--muted); }
  .used { display: flex; flex-direction: column; align-items: flex-end; gap: 2px; font-size: 14px; color: var(--ink); }
  .scrim { position: fixed; inset: 0; z-index: 150; display: flex; align-items: center; justify-content: center; padding: 24px; background: rgb(20 20 24 / .45); }
  .box { width: min(480px, 100%); max-height: calc(100vh - 48px); overflow-y: auto; padding: 24px; background: var(--surface); border: 1px solid var(--line); border-radius: var(--r-panel); box-shadow: 0 24px 60px var(--shadow); }
  .dh { display: flex; align-items: baseline; justify-content: space-between; gap: 12px; flex-wrap: wrap; }
  .box h2 { margin: 0; font-size: 20px; font-weight: 700; letter-spacing: -.02em; }
  .mtop { margin: 0; font-size: 12px; color: var(--muted); }
  .mtop b { font-size: 13px; color: var(--ink); font-weight: 600; }
  .meter { margin-top: 14px; }
  .track { height: 8px; border-radius: 999px; background: var(--hair); overflow: hidden; display: flex; justify-content: flex-end; }
  .track i { display: block; height: 100%; background: var(--bad); border-radius: 999px; transition: width .25s ease; }
  .mkey { margin: 6px 0 0; display: flex; justify-content: space-between; font-size: 12px; color: var(--muted); }
  .mkey .gone { color: var(--bad); font-weight: 600; }
  .tiles { margin-top: 16px; display: grid; grid-template-columns: 1fr 1fr; gap: 8px; }
  .tile { position: relative; display: flex; flex-direction: column; gap: 2px; padding: 12px 14px; border: 1px solid var(--line); border-radius: 12px; cursor: pointer; }
  .tile input, .pillopt input, .chip input { position: absolute; opacity: 0; pointer-events: none; }
  .tt { font-size: 13px; font-weight: 600; color: var(--ink); }
  .ts { font-size: 18px; font-weight: 700; letter-spacing: -.02em; color: var(--ink); font-variant-numeric: tabular-nums; }
  .ts.none { font-size: 12px; font-weight: 400; letter-spacing: 0; color: var(--muted); }
  .th { font-size: 11px; color: var(--muted); }
  .tile:has(input:checked) { border-color: var(--ink); box-shadow: inset 0 0 0 1px var(--ink); background: var(--hair); }
  .tile:has(input:focus-visible), .pillopt:has(input:focus-visible) span, .chip:has(input:focus-visible) span { outline: 2px solid var(--ink); outline-offset: 2px; }
  .more { margin-top: 12px; display: inline-flex; align-items: center; gap: 6px; padding: 6px 4px; border: 0; background: transparent; color: var(--muted); font-size: 12px; font-weight: 600; cursor: pointer; }
  .more:hover { color: var(--ink); }
  .more svg { width: 12px; height: 12px; fill: none; stroke: currentColor; stroke-width: 1.6; stroke-linecap: round; stroke-linejoin: round; transition: transform .2s ease; }
  .more[aria-expanded='true'] svg { transform: rotate(180deg); }
  .morebox { margin-top: 6px; padding: 14px; border-radius: 12px; background: var(--hair); display: flex; flex-direction: column; gap: 14px; }
  .quick { display: flex; gap: 6px; flex-wrap: wrap; }
  .pillopt { position: relative; display: flex; cursor: pointer; }
  .pillopt span { padding: 6px 12px; border: 1px solid var(--line); border-radius: var(--r-pill); background: var(--surface); font-size: 12px; color: var(--ink); }
  .pillopt em { font-style: normal; color: var(--muted); margin-left: 4px; }
  .pillopt:has(input:checked) span { border-color: var(--ink); box-shadow: inset 0 0 0 1px var(--ink); font-weight: 600; }
  .custom { display: flex; flex-direction: column; gap: 10px; }
  .seg { display: grid; grid-template-columns: repeat(3, 1fr); gap: 4px; padding: 4px; border-radius: var(--r-pill); background: var(--surface); }
  .chip { display: flex; position: relative; }
  .chip span { flex: 1; text-align: center; padding: 6px 6px; border-radius: var(--r-pill); font-size: 12px; color: var(--muted); cursor: pointer; white-space: nowrap; }
  .chip:has(input:checked) span { background: var(--hair); color: var(--ink); font-weight: 600; }
  .detail { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; font-size: 13px; color: var(--ink); }
  .num { width: 72px; } input[type='date'], .num { height: 32px; padding: 0 10px; border: 1px solid var(--line); border-radius: 10px; background: var(--surface); color: var(--ink); font-size: 13px; }
  .texts { display: flex; align-items: flex-start; gap: 10px; cursor: pointer; }
  .texts input { accent-color: var(--ink); margin-top: 2px; }
  .texts > span { display: flex; flex-direction: column; gap: 2px; }
  .texts b { font-size: 13px; font-weight: 600; color: var(--ink); }
  .texts small { font-size: 12px; color: var(--muted); }
  .keepnote { margin: 0; font-size: 12px; color: var(--muted); }
  .foot { margin-top: 18px; display: flex; align-items: center; justify-content: space-between; gap: 12px; flex-wrap: wrap; }
  .btns { display: flex; gap: 10px; margin-left: auto; }
  .btns button { height: 40px; padding: 0 20px; border-radius: var(--r-pill); font-size: 13px; font-weight: 600; cursor: pointer; }
  .keep { border: 1px solid var(--line); background: transparent; color: var(--ink); }
  .yes { border: 0; background: var(--bad); color: var(--surface); } .yes:disabled { opacity: .4; cursor: default; }
  @media (max-width: 460px) { .tiles { grid-template-columns: 1fr; } .seg { grid-template-columns: 1fr; border-radius: 14px; } }
  .mono { font-family: var(--mono); }

  .list { flex: 1; min-height: 0; overflow-y: auto; padding-right: 4px; }
  .day { margin: 18px 0 6px; font-weight: 500; }
  .day:first-child { margin-top: 0; }
  ul { margin: 0; padding: 0; list-style: none; border-top: 1px solid var(--line); }
  /* time on the left, the text beside it, and the two actions at the right edge once the row is hovered or focused */
  .row { display: grid; grid-template-columns: 56px minmax(0, 1fr) auto; align-items: start; gap: 14px; padding: 12px 6px; border-bottom: 1px solid var(--hair); }
  .row:hover, .row:focus-within { background: var(--sunk); }
  .when { padding-top: 2px; font-size: 12px; color: var(--muted); }
  .text { margin: 0; font-size: 14px; line-height: 1.5; color: var(--ink); overflow-wrap: anywhere; white-space: pre-wrap; }
  .del { color: var(--bad); background: color-mix(in srgb, var(--bad) 14%, transparent); text-decoration: line-through; }
  .add { color: var(--ok); background: color-mix(in srgb, var(--ok) 14%, transparent); }
  .acts { display: flex; gap: 6px; opacity: 0; transition: opacity .15s var(--ease); }
  .row:hover .acts, .row:focus-within .acts, .acts.show { opacity: 1; }
  .quiet { height: 30px; padding: 0 12px; border-radius: var(--r-pill); border: 1px solid var(--line); background: var(--surface); color: var(--ink); font-size: 12px; font-weight: 600; white-space: nowrap; }
  .mwrap { position: relative; }
  .dots { width: 30px; padding: 0; font-size: 16px; line-height: 1; }
  .menu { position: absolute; right: 0; top: 34px; z-index: 5; min-width: 190px; display: flex; flex-direction: column; padding: 6px; border: 1px solid var(--line); border-radius: var(--r-card); background: var(--surface); box-shadow: 0 8px 24px rgba(0, 0, 0, .35); }
  .menu button { text-align: left; padding: 9px 12px; border: 0; border-radius: 8px; background: none; color: var(--ink); font-size: 13px; }
  .menu button:hover, .menu button:focus-visible { background: var(--sunk); }
  .menu .bad { color: var(--bad); }
  @media (hover: none) { .acts { opacity: 1; } }
  @media (max-width: 700px) { .row { grid-template-columns: 48px minmax(0, 1fr); } .acts { grid-column: 2; } }
</style>
