<script>
  import Head from './Head.svelte';
  import Ico from './Ico.svelte';
  import Select from './Select.svelte';
  import { status } from '../status.svelte.js';

  const invoke = (/** @type {string} */ cmd, /** @type {any} */ args = undefined) => window.__TAURI__.core.invoke(cmd, args);

  // The browsers on this PC that can load it (the extension is a Chromium one; the list is the Preferred browser's).
  let browsers = $state(/** @type {{ value: string, label: string }[]} */ ([]));
  let browser = $state('');
  let busy = $state(false);
  let msg = $state({ text: '', ok: true });

  invoke('settings_fields').then((/** @type {any} */ r) => {
    const field = r.sections.flatMap((/** @type {any} */ s) => s.fields).find((/** @type {any} */ f) => f.id === 'preferences.browser');
    browsers = (field?.options ?? []).filter((/** @type {any} */ o) => o.value && o.value !== 'firefox');
    browser = browsers.find((b) => b.value === field?.value)?.value ?? browsers[0]?.value ?? '';
  }).catch(() => {});

  // The link to the extension, from the engine's status.
  const s = $derived(status.engine);
  const bridge = $derived(status.loaded ? s?.bridge_status || 'OFF' : 'Off');
  const bridgeHint = $derived(!s ? '' : s.bridge_clients > 0
    ? s.bridge_clients + ' browser' + (s.bridge_clients > 1 ? 's' : '') + ' connected'
    : (bridge.startsWith('LISTENING') ? 'No browser connected yet.' : ''));
  /** @type {Record<string, string>} */
  const YOUTUBE = { 'youtube.playing': 'A video is playing', 'youtube.ended': 'A video has ended', 'youtube.shorts': 'Watching Shorts' };
  const youtube = $derived(s?.youtube ? (YOUTUBE[s.youtube] || s.youtube) + (s.youtube_title ? ': ' + s.youtube_title : '') : '');

  async function install() {
    busy = true;
    msg = { text: '', ok: true };
    try {
      await invoke('set_setting', { id: 'general.bridge_enabled', value: true });
      const folder = await invoke('install_extension', { browser });
      await navigator.clipboard.writeText(folder).catch(() => {});
      msg = { text: 'The folder is copied. In the extensions page that just opened: switch on Developer mode, click Load unpacked, paste (Ctrl V) and press Select Folder. This is needed once.', ok: true };
    } catch (e) { msg = { text: String(e), ok: false }; }
    busy = false;
  }
</script>

<section class="card" id="bridgeCard">
  <Head title="Browser extension" text="Lets OASIS see what YouTube is doing, for the hidden gestures and ad skipping." />
  <div class="srow">
    <Ico n="globe" />
    <div class="rtext"><div class="rname">Install the extension</div><div class="hint">Pick your browser. OASIS prepares the extension and opens the page to add it.</div></div>
    <div class="ctl">
      {#if browsers.length}
        <div class="pick"><Select value={browser} options={browsers} label="Browser" onchange={(x) => (browser = x)} /></div>
        <button class="pillbtn dark" onclick={install} disabled={busy || !browser}>Install extension</button>
      {:else}<span class="hint">No Chrome, Edge, Brave, Opera or Vivaldi found.</span>{/if}
    </div>
  </div>
  <div class="srow">
    <Ico n="link" />
    <div class="rtext"><div class="rname">Connection</div><div class="hint">{bridgeHint}</div><div class="hint">{youtube}</div></div>
    <div class="ctl"><span class="state">{bridge}</span></div>
  </div>
  <div class="msg" class:ok={msg.ok} class:bad={!msg.ok} role="status">{msg.text}</div>
</section>

<style>
  .ctl { display: flex; align-items: center; gap: 10px; flex-wrap: nowrap; }
  .pick { width: 200px; }
  .pick :global(button.sel) { width: 100%; }
  .ctl :global(.pillbtn) { white-space: nowrap; flex: none; }
</style>
