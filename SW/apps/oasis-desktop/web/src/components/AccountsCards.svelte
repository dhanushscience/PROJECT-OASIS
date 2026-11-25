<script>
  // The calendar and Spotify sign-ins, in Settings › Connections. Each asks for its state when drawn.
  const invoke = (/** @type {string} */ cmd, /** @type {any} */ args = undefined) => window.__TAURI__.core.invoke(cmd, args);

  let meet = $state('');
  let upcoming = $state(/** @type {{ when: string, title: string, can_join: boolean }[]} */ ([]));
  let spotify = $state('');

  const loadMeetings = () => invoke('meetings_status').then(
    (/** @type {any} */ r) => { meet = r.status + (r.error ? ' Last problem: ' + r.error : ''); upcoming = r.upcoming; },
    (/** @type {any} */ e) => { meet = String(e); });
  loadMeetings();
  invoke('spotify_status').then((/** @type {string} */ t) => (spotify = t), (/** @type {any} */ e) => (spotify = String(e)));

  /** @param {string} cmd */
  async function meetings(cmd) {
    if (cmd === 'meetings_connect') meet = 'Finish signing in in your browser…';
    try { await invoke(cmd); } catch (e) { meet = String(e); return; }
    loadMeetings();
  }
  /** @param {string} cmd */
  async function spotifyDo(cmd) {
    if (cmd === 'spotify_connect') spotify = 'Finish signing in in your browser…';
    try { spotify = await invoke(cmd); } catch (e) { spotify = String(e); }
  }
</script>

<section class="card">
  <div class="label">Google Calendar</div>
  <div class="srow">
    <div class="rtext">
      <div class="rname">Calendar account</div>
      <div class="hint">Shows your next meetings, reminds you, and lets "join my meeting" open the one that is starting. Uses the same sign-in as the older OASIS app.</div>
      <div class="hint">{meet}</div>
      <div class="hint">{#each upcoming as m}<div>{m.when + ' — ' + m.title + (m.can_join ? ' (has a link)' : '')}</div>{/each}</div>
    </div>
    <div class="ctl">
      <button class="action quiet" onclick={() => meetings('meetings_connect')}>Connect / reconnect</button>
      <button class="action quiet" onclick={() => meetings('meetings_disconnect')}>Disconnect</button>
    </div>
  </div>
</section>
<section class="card">
  <div class="label">Spotify</div>
  <div class="srow">
    <div class="rtext">
      <div class="rname">Spotify account</div>
      <div class="hint">Say "pause spotify", "next track on spotify" or "play loser on spotify". Uses the same sign-in as the older OASIS app.</div>
      <div class="hint">{spotify}</div>
    </div>
    <div class="ctl">
      <button class="action quiet" onclick={() => spotifyDo('spotify_connect')}>Connect / reconnect</button>
      <button class="action quiet" onclick={() => spotifyDo('spotify_disconnect')}>Disconnect</button>
    </div>
  </div>
</section>
