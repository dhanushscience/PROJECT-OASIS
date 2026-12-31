# Changelog

All notable changes to OASIS. The format follows [Keep a Changelog](https://keepachangelog.com). Full notes: [beta/RELEASE-NOTES.md](beta/RELEASE-NOTES.md).

## [Unreleased]

- Goals and errands work with current Claude models again: OASIS no longer sends settings that Anthropic refuses.
- Goals show their plan before the first action, look only as far as needed, and end with a clearer answer.
- VS Code by voice, with the OASIS extension (`SW/extensions/oasis-vscode`): files, folders, terminal, git, chat and more. A phrase that is not listed is matched to the commands VS Code has at that moment; when several fit, OASIS asks "Which one?".
- "Search for total" in VS Code searches the open file instead of Google, also by sound. "Search everywhere for …" searches the project, and "search Google for …" still opens the web.
- "Go to the Claude Code chat" and "go to Codex" open those panels.
- Start with "don't type" to have something done instead of typed: "don't type, open the terminal".
- "Keep scrolling until I say stop" scrolls on, faster or slower, until you say stop.
- "Paste and send" pastes what you copied and presses Enter, in any app.
- WhatsApp: "reply to the message starting with …" answers that message and asks before sending.
- "Clear the text" and "delete a word" work by voice. Words said into a search box get no full stop.

## [0.3.5]

- Live mode waits for any video or song, also a YouTube video you open yourself: it listens to what the speakers play. Pause the video or let it end, and live mode listens again 2 seconds later.
- Put the mouse on the live pill: a pause icon pauses live mode until you click Resume, and a settings icon opens Settings › Screen control.
- Quit closes OASIS in 3 seconds or less, also while it is busy.
- OASIS left unused uses less: hidden windows no longer use the graphics card, and after 10 minutes without use OASIS frees its speech model and stops the screen control model. The next talk-button press loads them again (the first command can take a few seconds more).

## [0.3.4]

- Live mode waits while a video or song plays, so it does not hear the speakers. Hold the talk button to speak meanwhile. Live mode listens again 2 seconds after the sound stops.
- While live mode waits, its pill becomes a thin bar at the top of the screen. Put the mouse on it to open it, then click Resume (listen with the video playing) or Stop (live mode off).
- Say "start live mode" or "stop live mode" to switch it on or off.
- With Wispr Flow as the speech source and live mode on, OASIS pauses the video or song while you hold the key, then plays it again.
- The log now records how long each spoken request takes, from your last word to the action.

## [0.3.3]

- Errands on websites are faster. "Order 3 Red Bulls and a gaming pad from Zepto" gets one plan, then OASIS searches and adds each item itself (about 7 seconds on Zepto). It works on Zepto, Blinkit, Amazon, Uber and Robu.in, and on a shop whose address you say ("order a mug from chumbak.com"). OASIS never pays or orders: you check the cart.
- Screen control has a better model on this computer: d1-2B by Liquid AI. It picks the right product or control much more often. Download it once in Screen control (about 1.1 GB).
- Say "create it as a goal", "start the goal" or "start an automated task" to make a request a goal.
- YouTube: "play Doomsday trailer on YouTube" opens the top video, and "search X" with YouTube in front opens its results. Nothing is typed into the page.
- A phrase that is no known command asks: Type, Run or Cancel.
- With the Clock's stopwatch or another "Keep on top" window in front, OASIS can still bring other windows forward.
- With Wispr Flow as the speech source, OASIS keeps no speech or cleanup model in memory.

## [0.3.2]

- Spotify Free: "Play Back in Black on Spotify" opens the search and plays the top result. "Play the second song" or "play the last album" plays that row.
- "Open Notepad and type hello" opens Notepad, makes a new tab and types the words, in one request.
- WhatsApp: "message Dhanush on WhatsApp" finds the name, and "send a message to this chat" types in the chat that is open.

## [0.3.1]

- Ask to book, order or buy something with Goals off, and OASIS says how to turn Goals on.
- A goal no longer presses the same button again and again.
- The small test speech model is off, so the main one has more of the processor.

## [0.3.0]

- Goals with your own model: sign-in and payment stay yours, the steps show on screen, with Pause and Stop. You can ask to approve the plan first.
- "Show numbers": every button and link gets a number; say "click 4".
- "Click the first link", WhatsApp groups, and faster goal steps.
- Screen pictures can go with a goal to your model provider (you can turn this off).
- Browser extension 1.4.0 can read and use the page for goals, after you allow it.
- No more beta label.

## [0.1.8]

### Changed
- The project is now at github.com/dhanushscience/PROJECT-OASIS, and the website at dhanushscience.github.io/PROJECT-OASIS. Updates and models come from there. Nothing to do on your side.

## [0.1.7]

### Changed
- Updates and voice models now come from one place, github.com/dhanushscience/OASIS. Nothing to do on your side: your models stay where they are.

## [0.1.6]

### Changed
- Voice commands understand spoken numbers; a failed command is never typed.
- Administrator mode is only turned on when OASIS is installed under Program Files, so other programs can't borrow its administrator rights.

## [0.1.5]

### Added
- Welcome screen with two short scenes: dictation that fixes a slip on its own, and a voice command that opens an app.
- Say "open a new window in (app)" to get a new window; plain "open" still reuses the last one.

### Changed
- Calendar, Spotify and the browser extension are greyed out as "Coming soon".
- The update prompt asks before upgrading.

## [0.1.3]

### Added
- OASIS's own fine-tuned S1-mini text-polish model, with about a quarter fewer mistakes than the stock one (downloaded once, about 460 MB).
- Guide for removing an old version and keeping your profiles.

### Changed
- PCs that suit QUALITY download it straight away instead of starting on the small set.

## [0.1.2]

### Added
- First-run Getting Started guide with Mr. Science (browser, microphone, first press, first voice command).
- Voice editing commands ("select all", "copy", "undo", "press enter" and more) and a Try voice commands practice box.
- Hands-free dictation by double-clicking the talk button; recordings up to 30 minutes.
- Layout choice (horizontal F1 F2 F3, or vertical keys), start and paste sounds, an update prompt once a day.

### Changed
- The voice pop-up and start sound appear right at the button press, with less waiting after you stop talking.
- Better dictation cleanup: capitals, filler words, corrections, question marks.
- Speech models renamed Basic and Balanced, with a one-click **Better accuracy** upgrade.
- The polish helper frees its memory after 10 idle minutes.
- The pad's buttons run their actions on the OASIS window itself.

### Removed
- Spoken replies. OASIS no longer talks back.

### Fixed
- A memory leak where leftover polish helpers held about 1.2 GB each and slowed the PC.
