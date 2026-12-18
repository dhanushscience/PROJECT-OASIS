<script>
  // The opening demo: a small Windows desktop that plays one idea on a loop. It is a picture, not a
  // control: nothing in it takes the pointer or the keyboard, a "Demo" tag and a caption say so, and a
  // screen reader gets one plain sentence instead of the moving parts.
  // Every moving part rests on its finished look, so with reduced motion (tokens.css stops all
  // animation) the still frame is the result: the key held, the words typed or the app open.
  import { HUES } from '../hues.js';
  import { DEMO } from '../guide/lines.js';

  /** @type {{ scene?: 0 | 1 }} 0: hold a key and dictate into Notepad. 1: say "open Notes" and it opens. */
  let { scene = 0 } = $props();
  const key = $derived(HUES[scene]);
</script>

<figure class="demo">
  <figcaption><span class="tag">{DEMO.label}</span><span class="cap">{DEMO.caption}</span></figcaption>
  <p class="sr">{scene === 0 ? DEMO.dictate : DEMO.open}</p>

  <!-- `inert`: no focus, no clicks, no hover; the moving parts are hidden from screen readers -->
  {#key scene}
    <div class="desk s{scene}" aria-hidden="true" inert>
      <div class="wall"></div>

      {#if scene === 0}
        <div class="win note">
          <div class="tb"><i class="ico np"></i><span>Untitled - Notepad</span><span class="caps"><i></i><i></i><i></i></span></div>
          <div class="menu"><span>File</span><span>Edit</span><span>View</span></div>
          <div class="body">
            <div class="ln"><span class="typed">my name is danush</span><span class="fixed">My name is Dhanush.</span></div>
            <span class="clean">Cleaned up</span>
          </div>
        </div>
        <svg class="ptr" viewBox="0 0 20 24" width="16" height="19"><path d="M2 2v17l4.4-4 3.2 7 3-1.4-3.2-6.8H15z" /></svg>
        <span class="ring"></span>
      {:else}
        <div class="win notes">
          <div class="tb"><i class="ico nt"></i><span>Notes</span><span class="caps"><i></i><i></i><i></i></span></div>
          <div class="sheet"><b>Today</b><i></i><i></i><i></i></div>
        </div>
      {/if}

      <!-- the OASIS voice pill, the same white bar as the real one: the held key, the voice, what was heard -->
      <div class="pill" style="--c:{key.c};--e:{key.e}">
        <span class="k">0{scene + 1}</span>
        <span class="wave">{#each [0, 1, 2, 3, 4] as b}<i style="animation-delay: {b * -0.17}s"></i>{/each}</span>
        {#if scene === 0}<span class="word">Listening</span>{:else}<span class="said">"open Notes"</span>{/if}
      </div>

      <div class="taskbar">
        <span class="start"><i></i><i></i><i></i><i></i></span>
        <span class="search">Search</span>
        <span class="tile on0"><i class="ico np"></i></span>
        <span class="tile on1"><i class="ico nt"></i></span>
        <span class="clock">10:42</span>
      </div>
    </div>
  {/key}
</figure>

<style>
  /* the frame: the app's sunk stage with a tag row on top, so the picture never reads as a window of its own */
  .demo { flex: 1; min-height: 0; margin: 0; padding: 10px 10px 10px; border-radius: var(--r-stage); background: var(--sunk); display: flex; flex-direction: column; gap: 8px; cursor: default; user-select: none; }
  figcaption { display: flex; align-items: center; gap: 10px; padding: 0 4px; min-width: 0; }
  .tag { flex: none; padding: 3px 8px; border-radius: 6px; background: color-mix(in srgb, var(--signal) 14%, transparent); color: var(--signal-ink); font: 600 10.5px/1.2 var(--mono); letter-spacing: .1em; text-transform: uppercase; }
  .cap { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: 12.5px; color: var(--muted); }

  /* the picture itself: a Windows-like desktop, in the app's theme so a dark window holds a dark desktop */
  .desk { --loop: 8s; --w-bg: #fff; --w-bar: #F3F3F3; --w-ink: #1B1B1B; --w-muted: #6B6B6B; --w-line: rgb(0 0 0 / .12);
    --tb-bg: rgb(243 247 250 / .88); --pill-bg: #fff;
    position: relative; flex: 1; min-height: 0; overflow: hidden; border-radius: 12px; border: 1px solid var(--line); pointer-events: none;
    font: 400 11px/1.3 'Segoe UI Variable Text', 'Segoe UI', var(--sans); color: var(--w-ink); }
  :global([data-theme='dark']) .desk { --w-bg: #272727; --w-bar: #202020; --w-ink: #EDEDED; --w-muted: #A0A0A0; --w-line: rgb(255 255 255 / .1);
    --tb-bg: rgb(28 28 28 / .9); --pill-bg: #232323; }
  .wall { position: absolute; inset: 0;
    background: radial-gradient(60% 90% at 78% 10%, #F4F8FF 0, transparent 70%), radial-gradient(70% 80% at 10% 100%, #9DC0FA 0, transparent 70%), linear-gradient(160deg, #E2EDFD, #C9DCF9 60%, #DCE8FC); }
  :global([data-theme='dark']) .wall {
    background: radial-gradient(60% 90% at 78% 10%, #243B63 0, transparent 70%), radial-gradient(70% 80% at 10% 100%, #1C3F86 0, transparent 70%), linear-gradient(160deg, #0F1A2C, #12233F 60%, #0D1626); }

  /* a window: title bar with the three caption marks drawn as thin lines, never as buttons */
  .win { position: absolute; left: 50%; top: 12px; bottom: 76px; width: min(330px, 70%); transform: translateX(-50%); display: flex; flex-direction: column; overflow: hidden;
    border-radius: 8px; background: var(--w-bg); border: 1px solid var(--w-line); box-shadow: 0 1px 3px rgb(0 0 0 / .12), 0 12px 28px -8px rgb(0 0 0 / .3); }
  .tb { height: 24px; flex: none; display: flex; align-items: center; gap: 7px; padding-left: 9px; background: var(--w-bar); font-size: 10.5px; }
  .tb span:first-of-type { flex: 1; min-width: 0; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
  .caps { display: flex; height: 100%; }
  .caps i { position: relative; width: 26px; }
  .caps i::before, .caps i::after { content: ''; position: absolute; left: 50%; top: 50%; width: 8px; height: 1px; margin-left: -4px; background: var(--w-ink); opacity: .7; }
  .caps i:nth-child(2)::before { height: 7px; margin-top: -4px; background: none; border: 1px solid var(--w-ink); box-sizing: border-box; }
  .caps i:nth-child(2)::after, .caps i:first-child::after { display: none; }
  .caps i:last-child::before { transform: rotate(45deg); } .caps i:last-child::after { transform: rotate(-45deg); }
  .ico { width: 11px; height: 11px; border-radius: 2px; flex: none; }
  .ico.np { background: linear-gradient(#5DA9F5, #2F7FC1); }
  .ico.nt { background: linear-gradient(#FFD45E, #F0A81E); }
  .menu { display: flex; gap: 12px; padding: 2px 10px 3px; font-size: 10px; color: var(--w-muted); border-bottom: 1px solid var(--w-line); }
  .body { flex: 1; padding: 10px 12px; display: flex; flex-direction: column; align-items: flex-start; gap: 8px; font: 500 13px/1.4 var(--mono); }
  .ln { position: relative; height: 19px; }
  /* the slip, typed as heard; its right edge is the caret, so the caret follows the words */
  .typed { display: block; width: 0; height: 19px; overflow: hidden; white-space: nowrap; opacity: 0; border-right: 1.5px solid var(--w-ink);
    animation: type var(--loop) linear infinite, slip var(--loop) linear infinite, caret 1s steps(1) infinite; }
  .fixed { position: absolute; left: 0; top: 0; white-space: nowrap; animation: fix var(--loop) linear infinite; }
  .clean { padding: 2px 8px; border-radius: 999px; background: color-mix(in srgb, var(--ok) 14%, transparent); color: var(--ok); font: 600 10px/1.4 var(--mono); animation: fix var(--loop) linear infinite; }

  .sheet { flex: 1; padding: 10px 12px; display: flex; flex-direction: column; gap: 7px; }
  .sheet b { font-size: 12px; font-weight: 600; }
  .sheet i { height: 6px; border-radius: 3px; background: var(--w-line); }
  .sheet i:nth-of-type(2) { width: 72%; } .sheet i:nth-of-type(3) { width: 48%; }
  .notes { transform-origin: 62% 140%; animation: open var(--loop) var(--ease) infinite; }

  /* the pointer clicks into Notepad, then hides while the words come, as Windows hides it when typing */
  .ptr { position: absolute; left: calc(50% - 140px); top: 64px; opacity: 0; filter: drop-shadow(0 1px 1.5px rgb(0 0 0 / .35)); animation: ptr var(--loop) var(--ease) infinite; }
  .ptr path { fill: #141414; stroke: #fff; stroke-width: 1.4; stroke-linejoin: round; }
  .ring { position: absolute; left: calc(50% - 148px); top: 56px; width: 16px; height: 16px; border-radius: 50%; border: 1.5px solid var(--w-ink); opacity: 0; animation: ring var(--loop) var(--ease) infinite; }

  .pill { position: absolute; left: 50%; bottom: 36px; height: 32px; padding: 0 12px 0 4px; display: flex; align-items: center; gap: 9px; transform: translateX(-50%);
    border-radius: 999px; background: var(--pill-bg); border: 1.5px solid color-mix(in srgb, var(--signal) 65%, var(--pill-bg)); box-shadow: 0 3px 10px rgb(15 20 40 / .2);
    white-space: nowrap; animation: pill var(--loop) var(--ease) infinite; }
  /* the held key: the button's colour, pressed down on its edge */
  .k { height: 22px; padding: 0 7px; display: grid; place-items: center; border-radius: 999px; background: var(--c); box-shadow: 0 1px 0 var(--e); color: #fff; font: 600 10.5px/1 var(--mono); }
  .wave { display: flex; align-items: center; gap: 3px; height: 16px; }
  .wave i { width: 3px; height: 16px; border-radius: 2px; background: var(--signal); animation: bar .85s ease-in-out infinite alternate; }
  .word { font-size: 11.5px; font-weight: 600; }
  .said { width: 12ch; overflow: hidden; font: 500 11.5px/1 var(--mono); color: var(--signal-ink); animation: said var(--loop) linear infinite; }

  .taskbar { position: absolute; left: 0; right: 0; bottom: 0; height: 28px; display: flex; align-items: center; justify-content: center; gap: 4px; background: var(--tb-bg); border-top: 1px solid var(--w-line); }
  .start { width: 22px; height: 22px; display: grid; grid-template-columns: 5px 5px; gap: 1px; place-content: center; }
  .start i { width: 5px; height: 5px; background: #2F7FC1; border-radius: 1px; }
  .search { width: 84px; height: 18px; margin: 0 6px 0 2px; padding: 0 9px; display: flex; align-items: center; border-radius: 999px; background: var(--w-bg); border: 1px solid var(--w-line); color: var(--w-muted); font-size: 9.5px; }
  .tile { position: relative; width: 24px; height: 22px; display: grid; place-items: center; border-radius: 5px; }
  .tile .ico { width: 13px; height: 13px; }
  .tile::after { content: ''; position: absolute; bottom: 1px; left: 50%; width: 10px; height: 2px; margin-left: -5px; border-radius: 2px; background: var(--signal); opacity: 0; }
  .s0 .on0::after, .s1 .on1::after { opacity: 1; }
  .s1 .on1::after { animation: lit var(--loop) var(--ease) infinite; }
  .clock { position: absolute; right: 10px; font-size: 9.5px; color: var(--w-muted); }

  /* One loop, eight seconds: in (0-4%), pointer clicks (to 13%), key held and listening (16-62%),
     words come (22-50%), result (from 52-72%), rest, out (93-100%). The words above light up to match. */
  @keyframes ptr { 0%, 2% { opacity: 0; transform: translate(150px, 70px); } 4% { opacity: 1; transform: translate(150px, 70px); } 10% { opacity: 1; transform: none; } 11.5% { transform: scale(.88); } 13% { opacity: 1; transform: none; } 18%, 100% { opacity: 0; transform: none; } }
  @keyframes ring { 0%, 10% { opacity: 0; transform: scale(.4); } 11% { opacity: .6; } 17%, 100% { opacity: 0; transform: scale(1.6); } }
  @keyframes pill { 0%, 14% { opacity: 0; transform: translate(-50%, 8px) scale(.96); } 17%, 62% { opacity: 1; transform: translate(-50%, 0); } 66%, 100% { opacity: 0; transform: translate(-50%, 8px) scale(.96); } }
  @keyframes type { 0%, 22% { width: 0; animation-timing-function: steps(17); } 50%, 100% { width: calc(17ch + 2px); } }
  @keyframes slip { 0%, 60% { opacity: 1; color: var(--w-ink); } 64%, 68% { opacity: 1; color: var(--bad); } 72%, 100% { opacity: 0; color: var(--bad); } }
  @keyframes caret { 50% { border-right-color: transparent; } }
  @keyframes fix { 0%, 70% { opacity: 0; } 76%, 93% { opacity: 1; } 98%, 100% { opacity: 0; } }
  @keyframes said { 0%, 22% { width: 0; animation-timing-function: steps(12); } 48%, 100% { width: 12ch; } }
  @keyframes open { 0%, 52% { opacity: 0; transform: translateX(-50%) scale(.6); } 60%, 93% { opacity: 1; transform: translateX(-50%); } 98%, 100% { opacity: 0; transform: translateX(-50%); } }
  @keyframes lit { 0%, 54% { opacity: 0; } 60%, 93% { opacity: 1; } 98%, 100% { opacity: 0; } }
  @keyframes bar { from { transform: scaleY(.25); } to { transform: scaleY(1.1); } }

  /* Reduced motion (tokens.css zeroes every animation): the base styles above are the finished frame.
     The slip is not part of it, so the corrected line stands alone. */
  @media (prefers-reduced-motion: reduce) { .typed, .ptr, .ring { display: none; } }
</style>
