# OASIS Bridge (Chrome / Edge / Brave)

Connects your browser to the OASIS desktop app so page activity can drive macros and automations.

Websocket: `ws://127.0.0.1:17322/oasis` (falls back to `ws://localhost:17322/oasis`)

## Overview

A Manifest V3 extension (`manifest.json`, version 1.4.0, name "OASIS Bridge"). A service worker holds the
websocket to OASIS; content scripts on YouTube hosts report playback state and obey OASIS commands; a
popup shows connection status and the hold-speed setting.

## Interface

| File | Role |
|------|------|
| `background.js` | Service worker. Websocket client with token handshake (`hello`), reconnect backoff (1.5 s to 15 s), queued sends, 30 s keepalive alarm (`oasis-bridge-keepalive`, sends `ping`). Handles runtime messages `oasis.status`, `oasis.reconnect`, `oasis.holdRate`, and republishes any `youtube.*` message to OASIS. Forwards commands to YouTube tabs. |
| `content.js` | Content script (isolated world). Tracks the `<video>` element, sends `youtube.*` events, receives `oasis.command`, `oasis.settings`, `oasis.holdRate`; pauses and resumes video while OASIS's microphone is open (only a video it paused itself). |
| `adskip.js` | Content script in the page's `MAIN` world. Clicks Skip when it unlocks; on an unskippable ad it mutes it and raises the speed to 8x, then restores the saved rate and mute, posts `oasis.adSkipped` to the page. Never seeks to the end of an ad. |
| `page.js` | Injected on request into the active tab of the focused browser window (isolated world) for OASIS Goals: `list` returns the visible controls (id, tag, role, input type, name, value, disabled, checked, focused, secret, rect; at most 200, reading order, never the value of a password, card or one-time-code field); `click`, `type` (native value setter + input/change; contenteditable via insertText; select by option text) and `scroll` act by id. Ids live in a WeakMap, not the DOM. |
| `popup.html` / `popup.js` | Toolbar popup: CONNECTED / DISCONNECTED pill with reason, RETRY CONNECTION, hold-speed select, PAGE CONTROL (asks for the optional all-sites access). |
| `manifest.json` | Permissions `storage`, `alarms`, `scripting`, `tabs`; hosts are YouTube domains plus `127.0.0.1` / `localhost` (port 17322); optional hosts `http://*/*`, `https://*/*` (asked for only from the popup, for page control). |

Page protocol (from 1.4.0; the `hello` says `"page": true`): OASIS sends `{"type":"oasis.page","id":N,"op":"list"|"click"|"type"|"scroll", "el", "text", "append", "direction"}`; the extension answers `{"type":"page.reply","id":N,"ok":…}` (`list` adds `title` and `items`). It answers `ok:false` when its browser window is not in front or the site is not allowed.

## Invariants

- Hold playback speed is clamped to 1.25 to 4 (default 2) in both `popup.js` and `background.js`.
- The bridge token is read at runtime from `bridge-token.json` (or legacy `bridge-token.js`) in the extension folder, never imported, so a stale empty token is not cached.
- A video the viewer paused themselves is never resumed by OASIS.
- An ad speed-up is never remembered as the user's playback rate.

## Side Effects

- Opens a local websocket to OASIS; fetches the token file from the extension folder.
- Writes `holdPlaybackRate`, `oasisBridgeConnected`, `oasisBridgeError`, `oasisBridgeUrl`, `oasisLastForwarded` and `oasisLastForwardedAt` to `chrome.storage.local`; swaps the toolbar icon between `icons/iconNN.png` (connected) and `iconNN-off.png`.
- Clicks Skip buttons, pauses, resumes and changes playback rate on YouTube tabs.

## Install

1. Start OASIS (Browser Bridge **ENABLED**).
2. Settings → **OPEN EXT FOLDER**
3. Brave/Chrome → Extensions → Developer mode → **Load unpacked** → select that folder
4. The toolbar icon should be the coloured one (not the `-off` one); the popup should say **CONNECTED**

## Notes

- Prefer the LocalAppData copy (OPEN EXT FOLDER), not OneDrive Debug output.
- Reload the extension after OASIS updates.
- Current page hooks include video playback signals; more site automations can be added later.
- `icons/` (toolbar icons, on and off) and `APP_ICON.png` are assets only; the popup uses the system font (Consolas).

## Verification

- No automated tests. Load unpacked and check the popup reads **CONNECTED**.
