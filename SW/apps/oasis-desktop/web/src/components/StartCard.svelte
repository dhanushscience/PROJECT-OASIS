<script>
  // Settings › Getting started: how far the guide is (a small pie; more lessons come here later), and
  // where to join the beta testers. Moved here from the side menu so it never gets in the way (owner 2026-12-18).
  import Head from './Head.svelte';
  import { closeSettings } from '../settings.svelte.js';
  import { send as guideSend } from '../guide/onboarding.svelte.js';

  const invoke = window.__TAURI__?.core?.invoke;
  let percent = $state(0);
  let problem = $state('');
  $effect(() => {
    invoke?.('onboarding_state').then((/** @type {{ percent?: number }} */ v) => (percent = v.percent ?? 0), () => {});
  });

  /** @param {'discord' | 'github' | 'website'} which */
  function open(which) {
    problem = '';
    invoke?.('open_link', { which }).catch((/** @type {unknown} */ e) => (problem = String(e)));
  }
</script>

<section class="card">
  <Head title="Getting Started" text="Your progress through the guide. New lessons appear here as OASIS grows." />
  <div class="prog">
    <svg class="pie" viewBox="0 0 36 36" role="img" aria-label={`Getting Started is ${percent}% done`}>
      <circle class="track" cx="18" cy="18" r="15.9" />
      <circle class="done" cx="18" cy="18" r="15.9" pathLength="100" stroke-dasharray={`${percent} 100`} transform="rotate(-90 18 18)" />
      <text x="18" y="20.6" text-anchor="middle">{percent}%</text>
    </svg>
    <div class="rtext">
      <div class="rname">{percent >= 100 ? 'Guide finished' : percent > 0 ? 'Guide in progress' : 'Guide not started'}</div>
      <div class="hint">Mr. Science shows you around. Nothing is reset.</div>
    </div>
    <button class="action quiet" onclick={() => { closeSettings(); guideSend('replay'); }}>Show me again</button>
  </div>
</section>

<section class="card join">
  <Head title="Join the beta testers" text="OASIS is in public beta. Report a problem, get help, or suggest a command. Your feedback decides what we fix first." />
  <div class="links">
    <button class="action primary" onclick={() => open('discord')}>
      <svg viewBox="0 0 24 24" aria-hidden="true"><path fill="currentColor" d="M20.32 4.37a19.8 19.8 0 0 0-4.89-1.52l-.68 1.29a18.3 18.3 0 0 0-5.49 0l-.62-1.29a19.7 19.7 0 0 0-4.89 1.52C.53 9.05-.32 13.58.1 18.06a19.9 19.9 0 0 0 6.07 3.06l1.23-2.02a13 13 0 0 1-1.88-.89l.38-.3c3.93 1.8 8.18 1.8 12.06 0l.38.3c-.6.35-1.22.65-1.88.9l1.23 2.01a19.8 19.8 0 0 0 6.08-3.06c.5-5.18-.84-9.67-3.55-13.69zM8.02 15.33c-1.18 0-2.16-1.09-2.16-2.42s.96-2.42 2.16-2.42c1.21 0 2.18 1.1 2.16 2.42 0 1.33-.96 2.42-2.16 2.42zm7.97 0c-1.18 0-2.15-1.09-2.15-2.42s.95-2.42 2.15-2.42c1.21 0 2.18 1.1 2.16 2.42 0 1.33-.95 2.42-2.16 2.42z" /></svg>
      Join the beta on Discord
    </button>
    <button class="action quiet" onclick={() => open('github')}>Star on GitHub</button>
    <button class="action quiet" onclick={() => open('website')}>Website</button>
  </div>
  <p class="note">A star on GitHub is how you rate OASIS: it helps other people find it.</p>
  {#if problem}<p class="note bad" role="alert">{problem}</p>{/if}
</section>

<style>
  .prog { display: flex; align-items: center; gap: 16px; padding: 12px 0 10px; border-top: 1px solid var(--hair); }
  .prog .rtext { flex: 1; min-width: 0; }
  .pie { width: 52px; height: 52px; flex: none; }
  .pie circle { fill: none; stroke-width: 4; }
  .track { stroke: var(--hair); }
  .done { stroke: var(--signal); stroke-linecap: round; transition: stroke-dasharray .6s var(--ease); }
  .pie text { font: 700 8.5px var(--sans); fill: var(--ink); }
  /* The beta testers' card stands out: the accent edge, and the one filled accent button in Settings. */
  .join { border-color: color-mix(in srgb, var(--signal) 55%, var(--line)) !important; background: color-mix(in srgb, var(--signal) 5%, var(--surface)) !important; }
  .links { display: flex; flex-wrap: wrap; gap: 8px; padding: 10px 0 4px; }
  .links :global(button.action) { display: inline-flex; align-items: center; gap: 8px; }
  .links :global(button.action.primary) { background: var(--signal); color: var(--on-signal); height: 36px; padding: 0 16px; }
  .links svg { width: 16px; height: 16px; }
  .note { margin: 6px 0 4px; font-size: 12px; color: var(--muted); }
  .note.bad { color: var(--bad); }
  @media (prefers-reduced-motion: reduce) { .done { transition: none; } }
</style>
