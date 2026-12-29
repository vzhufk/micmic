<p align="center">
  <img src="assets/logo.svg" alt="micmic: small mic, clear voice" width="560">
</p>

<p align="center">
  <a href="https://github.com/vzhufk/micmic/releases/latest"><img src="https://img.shields.io/github/v/release/vzhufk/micmic?color=f0a83a&labelColor=12100e" alt="Latest release"></a>
  <a href="https://github.com/vzhufk/micmic/actions/workflows/ci.yml"><img src="https://github.com/vzhufk/micmic/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <img src="https://img.shields.io/badge/macOS%20%7C%20Windows%20%7C%20Linux-f0a83a?labelColor=12100e" alt="macOS, Windows, Linux">
  <a href="#licence"><img src="https://img.shields.io/badge/licence-MIT%20OR%20Apache--2.0-f0a83a?labelColor=12100e" alt="Licence: MIT OR Apache-2.0"></a>
</p>

# micmic

**"Sorry, can you speak up?" No more.** micmic listens to all your mics, picks the clearest one, levels and cleans your voice, and hands your call app a single virtual microphone. It records you once, measures your voice and proposes the fix. A desktop app, with the same engine on the command line. Written in Rust, for macOS, Windows and Linux. Audio never leaves your computer.

*Mic* is Romanian for "small". *Mic* is also short for microphone. micmic: a small mic tool.

<p align="center">
  <img src="assets/screenshots/home.png" alt="Home: the mic in use with its level, the voice profile and the output" width="720">
</p>

## What you get
- **One virtual mic** for Teams, Zoom, Discord or any call app.
- **Tune my voice**: a level check, five short lines, plain-words findings, then listen to now against proposed and apply, or undo. Or paste a prompt into your own AI chat and paste its answer back.
- **Noise suppression, equaliser, auto-level, compressor, de-esser, de-popper, voice effects**, with fifteen built-in profiles and your own.
- **Several mics**: the clearest one wins, or mix them with per-mic delay and level.
- **Guided setup** that explains every failure and how to get past it, a tray menu, dark and light themes, eleven languages.

| Edit the sound | Tune your voice |
|---|---|
| <img src="assets/screenshots/sound.png" alt="Equaliser with your voice against clear speech, and noise cancelling" width="420"> | <img src="assets/screenshots/tune.png" alt="Now against proposed, each to listen to" width="420"> |
| **Record a few lines** | **Mix several mics** |
| <img src="assets/screenshots/record.png" alt="Recording line by line with a live level" width="420"> | <img src="assets/screenshots/mix.png" alt="A mixed mic with per-mic gain and delay" width="420"> |
| **Light theme** | |
| <img src="assets/screenshots/home-light.png" alt="Home in the light theme" width="420"> | Screenshots show example devices. |

## Install
Two steps: the audio driver, then the app. Call apps hear micmic through a **virtual mic**, which the operating system needs a driver for.

**1. Driver**

- **macOS:** [BlackHole](https://github.com/ExistentialAudio/BlackHole) (GPL-3.0, a separate program): `brew install --cask blackhole-2ch`, or the installer from [existential.audio](https://existential.audio/blackhole/). Then restart the Mac.
- **Windows:** [VB-CABLE](https://vb-audio.com/Cable/) by VB-Audio, donationware (www.vb-cable.com), all participations are welcome. Extract the zip, right-click `VBCABLE_Setup_x64.exe` > **Run as administrator**, click **Install Driver**, restart.
- **Linux:** no driver, only `pactl` (PipeWire or PulseAudio). Debian, Ubuntu: `sudo apt install pulseaudio-utils`. Fedora: `sudo dnf install pulseaudio-utils`. Arch: `sudo pacman -S libpulse`.

**2. The app,** from the [latest release](https://github.com/vzhufk/micmic/releases/latest):

| System | File | Then |
|---|---|---|
| macOS (Apple silicon and Intel) | `micmic-desktop-…-macos-universal.dmg` from [3.0.0](https://github.com/vzhufk/micmic/releases/tag/v3.0.0), the last release with a Mac build | Drag micmic to Applications |
| Windows (x64) | `micmic-desktop-…-windows-x64-setup.exe` | Run it |
| Linux (x86_64) | `micmic-desktop-…-linux-x64.deb` or `.AppImage` | `sudo apt install ./micmic-desktop-*.deb`, or make the AppImage executable and run it |

The app is **not signed**: on Windows choose **More info > Run anyway**; on macOS open it once, then allow it in **System Settings > Privacy & Security**.

It starts with a setup that checks each step. Then, in your call app, pick the virtual mic as the microphone (**MicMic Virtual Device** on macOS, **CABLE Output** on Windows, **MicMic** on Linux) and turn off its own noise suppression and automatic volume.

Prefer a terminal? The same engine has a [command line](docs/cli.md).

## Status
**Early.** 3.1.0 is the latest [release](https://github.com/vzhufk/micmic/releases).

| Platform | Status |
|---|---|
| macOS | New in 3.0.0, little tried with real mics |
| Windows | Built and unit-tested in CI, not tried by hand |
| Linux | Built and unit-tested in CI, not tried by hand |

Next up (the full plan is in [docs/ROADMAP.md](docs/ROADMAP.md)): try the app and the doctor on more voices and mics, test on real Windows and Linux machines, signed installers and a signed MicMic driver, Homebrew and winget packages.

## Building the desktop app
```
cargo install tauri-cli
cd app
cargo tauri build
```
The result is under `target/release/bundle/`. On Linux the build needs the libraries in [scripts/app-linux-deps.sh](scripts/app-linux-deps.sh).

## What it does
- **Mic choice**: auto-pick the clearest mic (speech above its own noise floor, crossfaded, with hysteresis), fix one, or **overlay** them with per-mic delay and level.
- **Voice chain**: input gain, high-pass, de-popper, noise suppression (RNNoise or a gentle spectral filter), EQ cuts, expander, auto-level (lifts a quiet voice and turns a loud one down to a steady speech level, -20 dBFS by default; `target_db`, `max_gain_db`, `max_cut_db`), compressor, EQ boosts (six emphasis controls and eight free bands), de-esser, voice effects (pitch, voice size, reverb, echo), output level, limiter.
- **Notch filters**: two per mic, for hum and whistles.
- **Profiles**: fifteen built-ins; save, share and import your own as JSON. The doctor marks the ones that fit your voice.

## Limits
- Overlay mode makes up for the delay of each mic's own noise suppression, but not for the distance between mics or the devices' own buffering: set `delay_ms` by hand.
- Hand testing so far is on macOS. Windows and Linux are built and unit-tested in CI; the Linux virtual mic and start at login on Windows and Linux have not been tried by hand yet.
- The doctor compares your voice with an average speech spectrum; mic, distance and room colour it. It has been checked on test signals more than on real voices so far: trust your ears, and listen before you apply.

## Contributing
See [CONTRIBUTING.md](CONTRIBUTING.md) and [CONTRIBUTORS.md](CONTRIBUTORS.md).

## Licence
Licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option. Licences of the crates built into the command line are in [THIRD-PARTY-NOTICES](THIRD-PARTY-NOTICES); the desktop app carries its own list inside its bundle.
