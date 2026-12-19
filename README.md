<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="SW/OASIS_LOGO_LIGHT.png">
  <img alt="OASIS" src="SW/OASIS_LOGO_DARK.png" width="300">
</picture>

### Three buttons. Every app. Your voice.

Free, open-source voice control for Windows: an alternative to OpenAI Skydive that does everyday things on your own PC. It clicks buttons on your screen by name or number, has a hands-free live mode, and runs longer goals with a model you choose. Three buttons (a small pad, or your keyboard) change with the app in front.

[![Download](https://img.shields.io/badge/Download-Windows%2010%20%7C%2011-E8500F?style=for-the-badge&logo=windows&logoColor=white)](https://github.com/dhanushscience/PROJECT-OASIS/releases/latest/download/OASIS-setup.exe)

[![Release](https://img.shields.io/github/v/release/dhanushscience/PROJECT-OASIS?label=release&color=E8500F)](https://github.com/dhanushscience/PROJECT-OASIS/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/dhanushscience/PROJECT-OASIS/total?color=1E9A52)](https://github.com/dhanushscience/PROJECT-OASIS/releases)
[![Licence](https://img.shields.io/badge/licence-Apache--2.0-blue)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-stable-B7410E?logo=rust)](SW/)

<a href="https://www.opensourcealternatives.to/item/project-oasis"><img src="https://www.opensourcealternatives.to/badge-osa.svg" alt="As seen on Open Source Alternatives"></a>

[Website](https://dhanushscience.github.io/PROJECT-OASIS/) · [Compare](#oasis-and-other-voice-agents) · [Help build Mac and Linux](#help-wanted-mac-and-linux) · [Install guide](beta/INSTALL.md) · [User guide](beta/USING.md) · [Report a bug](beta/FEEDBACK.md) · [Changelog](CHANGELOG.md)

<img alt="Animated demo: you say a request and OASIS opens Notepad and moves it, sends a WhatsApp message after asking, clicks Send, and stops when told" src="assets/demo.gif" width="760">

<sub>A scripted animation of what OASIS does, with made-up names.</sub>

### Light and dark

<img alt="The OASIS app in light mode, showing the Chrome profile with its three buttons" src="assets/oasis-light.png" width="430"> <img alt="The OASIS app in dark mode, showing the same profile" src="assets/oasis-dark.png" width="430">

<sub>The app follows your Windows theme. Shown with sample profiles.</sub>

</div>

---

## Why it exists

A keyboard shortcut means one thing in VS Code and another in YouTube. A pad with fixed keys cannot keep up. OASIS watches which app is in front and gives each of the three buttons a meaning for **that app**. Then it adds the part a pad cannot do alone: you hold a button and talk.

| You press | Default profile | Chrome profile | Hold it in any text box |
|---|---|---|---|
| **Button 1** | Open VS Code | Open YouTube | Voice typing: your words are typed and tidied |
| **Button 2** | Yours to set | Open Mail | Voice command: "open Spotify", "new tab" |
| **Button 3** | Open Claude | Yours to set | Whatever you set |

> These are example profiles. Every button, in every app, is yours to set.

## What is inside

- **Screen control.** "Click Send", or "show numbers" then "click 4". It presses buttons, links and fields in the app in front.
- **Live mode.** Hands-free: keep talking and requests run in order. See [Live mode, goals and numbers](#live-mode-goals-and-numbers).
- **Goals.** A model you choose plans longer jobs, using the names of buttons and fields and a picture of the window when the screen changes. Pictures can be turned off.
- **Profiles per app.** One profile for each program, switched for you. A button can paste keys, open an app or page, or run a short series of steps.
- **Voice that stays on your PC.** Speech is recognised locally. The model that fits your PC is downloaded on first start. Online speech-to-text (Groq) is optional, uses your own key and is off until you turn it on.
- **Self-correcting dictation.** Say "my name is Dhanush", and a slip like "danush" is fixed as it is typed, by cleanup rules and, on PCs that use it, a small OASIS fine-tuned polish model.
- **Voice commands.** "Open Notes", "open a new window in Chrome", "new tab". Phrases are matched fuzzily, so close is good enough.
- **Quick Launch.** Open a set of apps and put each one where you want it across your screens, in one go.
- **The overlay.** Three faint bars at the screen edge always show what each button does right now.
- **Insights.** Optional, local history of what you dictated, with the audio, so you can see where it went wrong. Never uploaded.
- **No pad yet?** The three buttons work from your keyboard.

## Try saying

Hold a button, say it, let go. The same key types or acts, depending on what you say.

| Say | What happens |
|---|---|
| "my name is Dhanush" | Typed into the box you are in, with slips tidied up |
| "open Spotify" | Opens the app |
| "open a new window in Chrome" | A new Chrome window, not the last one |
| "new tab" | A new tab in your browser |
| Press button 1 in Chrome | Your own action: a site, a shortcut or a short series of steps |

## Live mode, goals and numbers

- **Live mode.** Keep talking and requests line up and run in order. "Stop", "wait", volume and media act at once. Your PC's own sound is ignored (works well, not perfectly).
- **Goals.** "Order a chocolate on Zepto" or "Book me an Uber from Mysore to Bangalore": a bigger model you choose (Gemini, OpenAI, Anthropic, Ollama and others) plans the steps, shown on screen, with Pause and Stop. Sign-in and payment are always yours.
- **Show numbers.** Every button and link gets a number; say "click 4".
- **No big model required.** Everyday commands and dictation run on the small models OASIS downloads, offline. The bigger model is only for goals.

## Already use Wispr Flow?

Choose **Wispr Flow** under Settings, Voice. Hold the talk button and Wispr Flow listens; OASIS takes its text and types it or runs it. No local speech model is needed for that. Wispr Flow sends your voice to its own service under its terms ([privacy](PRIVACY.md)); live mode does not use it.

## OASIS and other voice agents

| Feature | **Project OASIS** | OpenAI Skydive | OpenSky | Freefall |
|---|---|---|---|---|
| Price | **Free** | ChatGPT Pro or Business Premium | Free; you pay a paid model | Free; you pay a paid model |
| Open source | **Yes, Apache-2.0** | No | Yes, MIT | Yes, MIT |
| Windows | **Yes, the main platform** | Not listed | Yes | Preview |
| Mac and Linux | **Coming soon** | Mac | Yes | Mac; Linux preview |
| Everyday commands with no account or key | **Yes** | No | Built-in commands | Instant commands |
| Speech to text on your PC | **Yes, by default** | No | Yes, by default on Mac and Windows | Optional |
| Dictation into any text box, tidied as you go | **Yes** | Not listed | Not listed | Not listed |
| Live, hands-free mode | **Yes, runs on your PC** | Yes, cloud | Yes, cloud | Preview, cloud |
| Longer goals with a bigger model | **Yes: your key, or Ollama / LM Studio** | Yes | Yes | Yes |
| Asks before sending, buying or deleting | **Yes; payment and sign-in stay yours** | Yes | Yes | Yes |
| Numbers on screen (“click 4”) | **Yes, by voice** | Not listed | Yes, typed | Not listed |
| A profile for each app, three buttons | **Yes, pad or keyboard** | Not listed | Not listed | Not listed |
| Wispr Flow as your speech | **Yes** | Not listed | Not listed | Not listed |
| Model watches live screen video | **No** | Yes | With Gemini Live | Live mode |
| Spoken replies | **No** | Yes | Not listed | Optional |

<sub>From each project's public pages on 18 December 2026: [OpenAI Skydive](https://openai.com/index/meet-skydive/), [OpenSky](https://github.com/saadkamal/opensky), [Freefall](https://github.com/walidboulanouar/freefall). "Not listed" means we did not find it there. Tell us if a line is wrong. Need Mac or Linux today, or a model that watches live video? One of the others fits better for now.</sub>

OASIS is also covered in [Best Open-Source Alternatives to OpenAI Skydive](https://essamamdani.com/blog/best-open-source-alternatives-openai-skydive-freefall-2026), a guide by Essa Mamdani.

## Help wanted: Mac and Linux

Mac and Linux versions are coming soon, and I need help to build them. The core rules, settings and UI are portable; what is missing is the operating system layer (in `SW/crates/oasis-platform` and `oasis-win`): accessibility tree, typing and clicking, global keys, secrets and packaging. If you know macOS accessibility, X11 or Wayland automation, or Rust, open an issue or say hello on [Discord](https://discord.gg/H6YgKQDJt8).

Also in the pipeline: doing several things at once. Partly there today (instant volume, media and stop, and a request queue).

## Get it

1. **[Download the installer](https://github.com/dhanushscience/PROJECT-OASIS/releases/latest/download/OASIS-setup.exe)** (about 11 MB).
2. Run it. Windows 10 or 11, 64-bit. A guide (Mr. Science) walks you through the first minutes.
3. Hold a button and talk.

Updates arrive inside the app. Full steps: [beta/INSTALL.md](beta/INSTALL.md).

## How it is built

```mermaid
flowchart LR
  pad["OASIS pad<br/>3 buttons, BLE"] -->|press / release| ble[oasis-ble]
  kb[Keyboard keys] --> win[oasis-win]
  ble --> core
  win --> core
  mic[Microphone] --> voice[oasis-voice]
  voice -->|text| core
  core["oasis-core<br/>input, matching, actions,<br/>voice commands, speech cleanup"] --> engine[oasis-engine]
  engine -->|keys, apps, steps| os[Windows]
  core --> app["oasis-desktop<br/>Tauri + Svelte window"]
  settings[oasis-settings] --- core
  models[oasis-models] --- voice
```

The brain, `oasis-core`, has no operating-system code in it, so it is tested without a pad or a screen. Everything that touches Windows, Bluetooth or the microphone sits in a thin crate around it. Details in [SW/README.md](SW/README.md).

| Part | Where |
|---|---|
| Rust workspace (11 crates) | [`SW/crates/`](SW/crates) |
| Desktop app (Tauri + Svelte) | [`SW/apps/oasis-desktop/`](SW/apps/oasis-desktop) |
| Browser extension | [`SW/extensions/`](SW/extensions) |
| Tester guides and release notes | [`beta/`](beta) |
| Website | [`webpage` branch](../../tree/webpage) |
| Installers and update feed | [Releases](https://github.com/dhanushscience/PROJECT-OASIS/releases) |

### Build from source

You need stable Rust, Node 20+ and the WebView2 runtime. See [CONTRIBUTING.md](CONTRIBUTING.md) and [SW/scripts/README.md](SW/scripts/README.md).

```powershell
cd SW/apps/oasis-desktop/web
npm install; npm test; npm run build
cd ../../..
cargo build --release -p oasis-desktop
```

## Status

OASIS is a released app, used and tested on real Windows PCs. Report anything that breaks.

- [x] Pad, profiles, overlay, Quick Launch
- [x] Local voice typing and voice commands
- [x] Live mode, screen control, goals with your own model, Wispr Flow
- [ ] Mac and Linux
- [ ] Several tasks at once (partly done)
- [x] Self-updating installer
- [ ] Calendar and Spotify ("Coming soon", still being tested)

## Contributing

Bug reports are the most useful thing right now: [beta/FEEDBACK.md](beta/FEEDBACK.md) says what to include. Code changes are welcome too, read [CONTRIBUTING.md](CONTRIBUTING.md) first. Security issues go through [SECURITY.md](SECURITY.md).

## Licence

[Apache-2.0](LICENSE). The speech and polish models are downloaded separately and keep their own licences (see the release notes). The built-in emoji mood classifier was trained on [GoEmotions](https://github.com/google-research/google-research/tree/master/goemotions) (Apache-2.0); see `SW/crates/oasis-core/assets/emotion.NOTICE.txt`. Made by [Dhanush Science](https://github.com/dhanushscience).
