<script>
  // Settings › General › Windows: start with Windows and run as administrator (the real Windows entries).
  import Head from './Head.svelte';
  import Ico from './Ico.svelte';

  const invoke = (/** @type {string} */ cmd, /** @type {any} */ args = undefined) => window.__TAURI__.core.invoke(cmd, args);

  let autostart = $state(false);
  let admin = $state(false);
  let adminText = $state('');
  let restart = $state(false);
  let busy = $state('');
  let msg = $state('');

  /** @param {any} s */
  function show(s) {
    autostart = s.start_with_windows;
    admin = s.run_as_administrator;
    adminText = s.admin_text;
    restart = s.needs_restart;
    if (s.rehearsal) msg = 'Rehearsal mode: these switches still change the real Windows entries.';
  }
  async function refresh() {
    try { show(await invoke('system_status')); } catch (e) { msg = String(e); }
  }
  /** @param {string} command @param {boolean} on */
  async function change(command, on) {
    msg = command === 'set_run_as_administrator' ? 'Waiting for Windows approval…' : '';
    busy = command;
    try {
      show(await invoke(command, { on }));
      msg = 'Saved.';
    } catch (e) {
      msg = String(e);
      await refresh();
    }
    busy = '';
  }
  refresh();
</script>

<section class="card">
  <Head title="Windows" text="How OASIS starts and what it may control." />
  <div class="srow">
    <Ico n="power" />
    <div class="rtext"><div class="rname">Start with Windows</div><div class="hint">Starts hidden in the tray.</div></div>
    <div class="ctl"><label class="switch" aria-label="Start with Windows"><input type="checkbox" bind:checked={autostart} disabled={busy === 'set_start_with_windows'}
      onchange={() => change('set_start_with_windows', autostart)}><span class="track"></span></label></div>
  </div>
  <div class="srow">
    <Ico n="shield" />
    <div class="rtext"><div class="rname">Run as administrator</div><div class="hint">To control admin windows. Windows asks once.</div><div class="hint">{adminText}</div></div>
    <div class="ctl"><label class="switch" aria-label="Run as administrator"><input type="checkbox" bind:checked={admin} disabled={busy === 'set_run_as_administrator'}
      onchange={() => change('set_run_as_administrator', admin)}><span class="track"></span></label></div>
  </div>
  <div class="tail"><div class="msg" role="status">{msg}</div><button class="action quiet" hidden={!restart}
    onclick={async () => { try { await invoke('restart_oasis'); } catch (e) { msg = String(e); } }}>Restart OASIS</button></div>
</section>
