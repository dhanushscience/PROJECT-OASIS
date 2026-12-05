<script>
  import { onMount, tick } from 'svelte';
  import { openSettings } from '../settings.svelte.js';

  // Windows (Smart App Control, Defender or another antivirus) would not let the speech engine run, so
  // the talk button did nothing. Says why, and offers what works: Groq always (it needs no local file),
  // an exclusion for an antivirus block, and the Windows Security page for Smart App Control, which
  // has no exclusions. Shown once per session; "Not now" keeps it away until OASIS restarts.
  const tauri = /** @type {any} */ (window).__TAURI__;
  let open = $state(false);
  let dismissed = false;
  let sac = $state(false);
  let busy = $state(false);
  let result = $state('');
  let ok = $state(false);
  /** @type {HTMLButtonElement} */
  let mainBtn;

  onMount(() => {
    if (!tauri) return;
    const off = tauri.event.listen('engine-event', (/** @type {{ payload: any }} */ { payload: e }) => {
      if (e.type !== 'speech_blocked' || open || dismissed) return;
      sac = e.smart_app_control;
      result = '';
      ok = false;
      open = true;
      tick().then(() => mainBtn?.focus());
    });
    return () => off.then((/** @type {() => void} */ f) => f());
  });

  const close = () => { if (!busy) { open = false; dismissed = true; } };
  function useGroq() {
    open = false;
    openSettings('voice', 'groq');
  }
  async function allow() {
    busy = true;
    result = '';
    try {
      await tauri.core.invoke('allow_speech_engine');
      ok = true;
      result = 'Allowed. Press your talk button again.';
    } catch (e) { result = String(e); }
    busy = false;
  }
  const appControl = () => tauri?.core.invoke('open_app_control').catch((/** @type {unknown} */ e) => (result = String(e)));

  function esc(/** @type {KeyboardEvent} */ e) {
    if (!open || e.key !== 'Escape') return;
    e.preventDefault(); e.stopPropagation(); close();
  }
</script>

<svelte:window onkeydowncapture={esc} />

<div class="scrim" class:open inert={!open} role="presentation" onclick={(e) => e.target === e.currentTarget && close()}>
  <div class="box" role="dialog" aria-modal="true" aria-labelledby="blocked-title" aria-describedby="blocked-body">
    <h2 id="blocked-title">Windows blocked voice</h2>
    {#if sac}
      <p id="blocked-body">Smart App Control stopped the speech engine because OASIS does not have a publisher signature yet. Windows cannot make an exception for one app, so until OASIS is signed you can:</p>
      <ul>
        <li><b>Use Groq for voice.</b> It turns speech into text online, needs no blocked file, and the key is free.</li>
        <li><b>Or switch Smart App Control off</b> in Windows Security. Every unsigned app can then run, and on some Windows versions it cannot be switched back on without resetting Windows.</li>
      </ul>
    {:else}
      <p id="blocked-body">Windows Security or an antivirus stopped the speech engine. You can allow just its three files; Windows asks for permission first. Or use Groq for voice: it needs no local file and the key is free.</p>
    {/if}
    {#if result}<p class="result" class:ok role="status">{result}</p>{/if}
    <div class="btns">
      <button class="quiet" onclick={close} disabled={busy}>{ok ? 'Close' : 'Not now'}</button>
      {#if sac}
        <button class="quiet" onclick={appControl}>Open Windows Security</button>
        <button bind:this={mainBtn} class="go" onclick={useGroq}>Use Groq</button>
      {:else if !ok}
        <button class="quiet" onclick={useGroq} disabled={busy}>Use Groq</button>
        <button bind:this={mainBtn} class="go" onclick={allow} disabled={busy}>{busy ? 'Waiting for Windows…' : 'Allow in Windows Security'}</button>
      {/if}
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
  ul { margin: 0 0 16px; padding-left: 18px; font-size: 13px; line-height: 1.5; color: var(--ink); }
  li + li { margin-top: 6px; }
  .result { color: var(--bad); }
  .result.ok { color: var(--ok); }
  .btns { display: flex; flex-wrap: wrap; justify-content: flex-end; gap: 10px; }
  button { height: 38px; padding: 0 18px; border-radius: var(--r-pill); font-size: 13px; font-weight: 600; }
  button:disabled { opacity: .5; }
  .quiet { border: 1px solid var(--line); background: transparent; color: var(--ink); }
  .go { border: 0; background: var(--signal); color: var(--on-signal); }
  button:focus-visible { outline: 2px solid var(--signal); outline-offset: 2px; }
</style>
