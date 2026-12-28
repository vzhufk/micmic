# Roadmap

Goal: a cross-platform voice tuner you drive from the terminal or a small desktop app, simple enough that nobody hates it. It covers EQ, dynamics, noise suppression, profiles and a voice doctor. It must use few resources and run on macOS, Windows and Linux.

Status: runs on macOS with real mics. Windows and Linux are little tried by hand. The web page (Phases 0–8 of earlier versions) was removed for simplicity.

## Now: command line and desktop app
- [x] `micmic show | set KEY=VALUE | setup | options | mute | unmute`; settings apply live (the running process watches config.json).
- [x] Profiles from the CLI: `list | show | use [--mic] | save | rename | delete | import | export`; `use none` turns a layer off.
- [x] `micmic doctor`: 3 s of room tone, five phrases, raw vs processed report, suggested `micmic set` commands, best-fitting built-ins, an AI prompt (clipboard + `doctor/prompt.txt`) and both WAVs.
- [x] Doctor as a guided record-once-then-adjust flow (from engineer and product research): mic picker, live level check, take check that sends bad takes back (quiet, clipped, sound in the room tone, too short), plain-words findings, one proposal tested on the take (built-in profile only if clearly better, then fixes in chain order kept only when they move their aim), level-matched listen on headphones, gentle/normal/strong, apply with `--undo`, AI prompt on request.
- [x] Analyzer: speech and room tone found once on the raw take and reused; noise from the room tone; pops need low-frequency energy to dominate; bands below the voice's pitch ignored; hum notch not repeated; low cut never under 80 Hz; no Air boost in a noisy room.
- [x] Doctor records one line at a time (Space; stops on a pause), checks each line at once, and asks for a short extra set (s, pops, vowels, nasal, free talk) only when a reading is too close to call; `x` records any set.
- [x] 15 built-in profiles. The doctor ranks every profile (built-in and yours) on the take; best fits are marked `*` in `profile list` and in `micmic run`, where a number switches profile live and Enter toggles bypass.
- [x] `micmic autostart on|off` (macOS launchd, Windows Run key, Linux XDG autostart). Windows and Linux paths not yet tried on a machine.
- [x] Everyday background job: `micmic start | status | stop`, `run --background` (log file, never a real output, one feeder only), heartbeat `status.json`, stop without signals, login item runs `run --background` and stays stopped after `micmic stop`. Windows and Linux spawn not yet tried on a machine.
- [x] Desktop app (`app/`, Tauri 2) in place of the terminal home screen, run panel and setup. Tried against the simulated computer only (`docs/TESTING.md`).
- [ ] Try the app on real hardware and on Windows and Linux; signed bundles.
- [ ] Owner: allow MPL-2.0 and decide on the GTK3 crates in `deny.toml`, and let CI build `app/`, before the app is released.
- [ ] Try `doctor` on several real voices and mics; tune the wording, thresholds and score weights (all are rules of thumb so far).
- [x] Male and female reference spectra below 250 Hz (picked by pitch) instead of one combined curve.
- [ ] Calibrate the "s" measure against the de-esser's own detector.
- [x] Shorter `show` (group keys in chain order).

## Done before (kept)
- Lock-free settings to the audio thread; no allocation in the callback (tested).
- Chain: high-pass, noise suppression (RNNoise, spectral), EQ cuts, expander, auto-level, compressor, EQ boosts (8 bands, 6 emphasis macros), de-esser, soft limiter.
- Per-mic layers with their own settings, and the mixed mic on top.
- Versioned profiles with migrations, built-in presets, import clamped and size-limited.
- Voice analyzer: level, peaks, clipping, noise and SNR, pitch, HNR, tone against average speech by region, tilt, sibilance, pops, hum.
- MicMic virtual mic: Linux via pactl (untested), macOS script that builds BlackHole renamed (untested without Xcode).

## Install
- [x] Publish releases (`v1.0.0`, `v1.1.0`, `v2.0.0`) with `.msi`, `.dmg`, `.deb` and archives.
- [x] Windows `.msi` carries VB-CABLE and sets it up (2.0.0).
- [x] One-command install scripts with checksums (`scripts/install.sh`, `scripts/install.ps1`), run in CI against the built packages.
- [x] Linux: create the MicMic virtual mic with pactl at start (not yet tried on Linux).
- [x] macOS: script that builds BlackHole renamed MicMic (`scripts/macos-virtual-mic.sh`).
- [ ] A signed MicMic driver for macOS and Windows that others can install.
- [x] Ship third-party licence notices with releases (`THIRD-PARTY-NOTICES`, made by `scripts/third-party-notices.sh`, checked in CI).
- [ ] A Homebrew tap with a cask that depends on `blackhole-2ch` (one command on macOS). A winget manifest for the `.msi` (winget has no VB-CABLE package, so the `.msi` keeps carrying it) and a Scoop package. Unsigned to begin with.

## Later: CLAP plugin host
- [ ] Scan the standard CLAP folders; load a plugin into the noise-suppression slot (`clack-host`, on crates.io). Parameters are set with `micmic set`. Nothing is loaded without confirmation, including from imported profiles.
- [ ] One instance per running mixer (live and offline render); mono and stereo ports; report latency.
- [ ] Test with a small CLAP plugin built for the tests.
- [ ] Optional catalog of vetted open-source plugins (Re:Nooice, NoiseRF), pinned by SHA-256.
- Note: plugins run in-process, so a crashing plugin stops micmic.

## Also open
- [x] Better resampler with an anti-alias filter for mics above 48 kHz.
- [ ] Test on Windows (WASAPI) and Linux (ALSA/PipeWire).
- [ ] Multi-mic overlay: automatic delay alignment.
- [ ] Optional look-ahead limiter.
- [x] Compensate per-mic chain latency in overlay mode.
