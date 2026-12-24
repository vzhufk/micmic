# micmic

Open-source (MIT OR Apache-2.0) Rust CLI. It reads several mics, picks the clearest (or overlays them), levels and cleans the voice, and writes it to an output device, normally a virtual mic. Everything is driven from the terminal: `set`/`profile` edit config.json and a running `micmic run` picks changes up live; `doctor` is a guided record-once-then-adjust session (level check, take check, tested proposal, listen, apply or undo, AI prompt). Goal: the best cross-platform (macOS, Windows, Linux) voice tuning tool you can drive from a terminal. Keep it simple: no UI, few commands, helpful errors.

Roadmap: `docs/ROADMAP.md`. Start there when asked "what next".

## Commands
```
cargo build --release
cargo install --path .     # puts micmic on PATH (Cargo's bin folder); rerun after changes
cargo test
cargo fmt && cargo clippy --all-targets -- -D warnings   # CI enforces both
./target/release/micmic             # home screen in a terminal (opens mics only for h and t)
./target/release/micmic devices
./target/release/micmic run --mics "A,B" --out "Name" [--muted]
./target/release/micmic show | set KEY=VALUE | setup | options | profile ... | doctor
./target/release/micmic start | status | stop    # background run (spawns `run --background`)
```
Quick live check without a call app: run with `--out` set to the headset you are wearing; the live line shows the mic in use and levels. Never play to speakers while mics are live (feedback).

## Layout
- `src/main.rs`: clap CLI, `run`, and the **supervisor** loop that (re)opens devices, polls config.json's mtime every 250 ms (`reload`: new settings go to `Shared::set_control`; changed mics or output rebuild the streams), retries while devices are missing, and prints the live meter line (or, in a terminal, hands the screen to `home::run_panel`). No subcommand in a terminal opens `home::run`; without one it prints the help.
- `src/cli.rs`: `show`, `set`, `setup`, `options`, `mute`, `profile`. `picks` orders profiles (doctor's best fits `*`, then the user's, then built-ins); `RunKeys` are the single keys of `micmic run` (`handle` returns an `Act`; n/p/1-9/0 profiles on the doctor's layer, Enter bypass, i mic, o output); `live_keys` runs them line by line for `--quiet`, `home::run_panel` with the panel. `Live` carries a this-run-only output, reopen requests and the open output/waiting reason between keys, panel and supervisor. `KEY=VALUE` pairs are read as the kind the key already holds (`changes`), applied with `analyze::apply`/`apply_to` (dotted paths, must exist, clamped). `--mic` finds a layer by exact name or unique substring (`layer`).
- `src/options.rs`: the table of every key with range and meaning. Used by `micmic options` and the doctor prompt; update it when settings change.
- `src/keys.rs`: single keys (crossterm, raw mode only while a `Raw` guard lives), `say` for printing in raw mode; used by the doctor and `run` (`wait_for` waits with a timeout, for redraws). `say` goes to the panel's message line while a panel is open (`home::panel_say`).
- `src/home.rs`: the home screen (`micmic` in a terminal) and the `micmic run` panel. Screens are `Line` lists drawn in place (`draw`: alternate screen, hidden cursor, raw mode; `restore` undoes it on drop, on panic (`install_hook`, also used by `live_keys`) and before `process::exit`: raw mode off and cursor shown always, the alternate screen left if entered; `draw` draws only while `ACTIVE`, checked under the stdout lock, so no frame lands after `restore`), redrawn every 250 ms. The run panel shows where the sound goes (`feed`: callers, held off by another micmic, headphones, or a non-cable device). Top: `status_lines` from `status.json` (what callers hear now). Rows are a draft of config.json; pure helpers change it (`put_profile` puts a profile on the mixed mic and turns per-mic chains off, `put_mic`, `output_choices` = cables only, `merge` writes only what the draft changed, `applied` checks the running status shows it). `h` previews the draft on headphones in this process (`preview_control`, own `Shared`, never writes config or status); `t` runs the doctor with `mic: Some("mix")`; `s` saves and `service::start`s.
- `src/doctor.rs`: the guided flow, keys via `keys.rs`. `level_check` and `capture` use `engine::record` (inputs only, 48 kHz, early stop). `record_lines` records the room, then one line at a time (Space starts; stops on a pause); `judge` checks each line at once; lines join into `Takes` (10 ms fades). After a first plan, `unsure` picks up to two `DRILLS` (s, pops, vowels/tone, nasal, free talk) when a reading is too close to call, recorded once, then the take is analysed again. `examine_take` renders the raw take (every chain off) and runs `analyze::segment`/`measure`/`check`; a take with a `redo` problem is sent back. `plan` renders the current settings, every profile, built-in and the user's (in threads; the best is used only if it beats the current score by `PRESET_MARGIN`; the ranking goes to `doctor/ranking.json`, `store::Ranking`), then tries `analyze::candidates` one at a time in chain order and keeps a fix only if `analyze::helped` says it moved its aim and the score is no worse (or the score is clearly better). Listening plays the same excerpt now/proposed, level-matched, with `engine::play` on `--phones` or the default output (never a virtual cable). Apply writes the layer and `doctor/undo.json` (`--undo`). Files: `doctor/raw.wav|now.wav|proposed.wav|prompt.txt`.
- `src/devices.rs`: device names, lookup (exact, then case-insensitive substring), listing, virtual-cable detection: `is_virtual` (never read as a mic) vs `is_cable` (a cable call apps can pick: the only outputs saved, fed in the background or counted as feeding callers); `headphones` (outputs for listening: no speakers, screens or generic system outputs).
- `src/engine.rs`: cpal streams. Each mic input callback downmixes to mono, linear-resamples to the output rate, pushes into a lock-free ring (`ringbuf`). The **output callback is the master clock**: `Mixer::block` pops a block per mic, measures level and noise floor, runs notches, each mic's own voice chain (if on), picker or overlay, the mixed mic's chain (`Control.voice`), then the mute. Layers: each mic (`MicCfg.voice/settings/profile`) and the mixed mic (`Control.voice/settings/profile`), addressed as a mic index or `MIX`. Settings reach the callback as a fixed-size `Params` (`Control::params()`, clamped) through a `ringbuf` ring; `Shared::set_control` is the only way to change them. Per-mic settings are keyed by device name; `Mixer.map` maps running mics to `Control::mics`. `render(control, clip, layer)` runs the same mixer offline over a `take::Clip`.
- `src/take.rs`: `Clip` (raw audio per mic), `ClipReader`, `wav()` (16-bit mono).
- `src/dsp/`: `mod.rs` `Chain` (high-pass, noise suppression, EQ cuts, expander, auto-level, compressor, EQ boosts, de-esser, soft limiter), `Settings` (+ `clamped()`), `NoiseFloor`; `biquad.rs` RBJ filters with f64 state; `eq.rs` 8 free bands + 6 emphasis macros with parameter glide; `fft.rs` small FFT for analysis. `denoise.rs` noise suppression (RNNoise, spectral Wiener), fixed buffers, one frame of latency. Time constants are scaled by block duration so any callback size works.
- `src/picker.rs`: best-clarity mic with 4 dB margin and 0.3 s hold; only mics with `on` (in the mix) are picked, unless none is.
- `src/profile.rs`: versioned profile schema (`voice` + optional `setup`), `parse` for untrusted text (64 KB cap, format/version check, `migrate` chain, clamping), built-in presets from `presets/*.json` (voice only, no device names).
- `src/store.rs`: config dir, atomic writes (per-process temp names), `read_control` (missing file: defaults; unreadable or broken: an error, and `save_control` refuses to save over it), profile files `profiles/<slug>.json`; ids are `builtin:<slug>` or `user:<slug>` and slugs are validated so ids cannot leave the folder. Each layer's `profile` holds the id it came from.
- `src/analyze.rs`: voice analyzer. `segment` (speech and room-tone frames, pitch) is decided once on the raw take and reused by `measure` for every render, so numbers compare like with like. `check` (take quality), `findings` (plain words), `candidates` (small fixes in chain order, each with an `Aim`), `helped`, `score` (lower is better: speech-weighted tone deviation beyond 2 dB, noise up to 30 dB, sibilance, pops), `blend` (strength), `apply`/`apply_to`/`diff`, `measures_json`.
- `src/autostart.rs`: `micmic autostart on|off` (launchd agent with KeepAlive only after a crash / HKCU Run key / XDG autostart), runs `run --background`; `on` also starts it now; `kickstart` starts the launchd agent for `micmic start`; `refresh` rewrites (and on macOS reloads, booting out the old job) an installed item that differs from what this exe writes and names the same exe (`stale`), called from `start`, `status`, `autostart` and the home screen; only the text builders and `stale` are tested.
- `src/service.rs`: the everyday background job. The supervisor's `Heartbeat` writes `status.json` (`Status`: pid, output, mic in use, profiles, levels, bypass, muted) about once a second while the run feeds the call apps; older than 3 s means not running. `micmic stop` writes the pid into `stop`, the run removes it and exits 0. `run --background`: no keys or meter, messages to `micmic.log` (`say`/`note`), never a real output (`background_out`), one feeder only: `may_run` at start, `held_off` every supervisor tick (a run that would feed while another fresh status exists opens nothing and says why; `o` skips the virtual mic then). `quit` ends a run without a late heartbeat. API for a UI: `status`, `is_running`, `start`, `stop`; the `*_cmd` functions print.
- `src/linux_mic.rs`: makes the MicMic virtual mic with pactl on Linux.

## Rules
- **Rust only.** Do not add Python or Node tooling for the product. Helper scripts, if needed, are Rust or shell.
- **Audio callbacks must not allocate, lock or block.** `engine::tests::block_does_not_allocate_once_warm` enforces this; extend it when adding stages.
- DSP gets a unit test that needs no hardware (see `src/dsp/` tests). Audio streams cannot be tested in CI; say how you checked by ear.
- This is a public repo: no personal data, device names, paths or contact details in code, docs, tests or commit messages. Copyright line is "micmic contributors".
- Keep dependencies few; justify new crates.

## cpal 0.18 notes (this version differs from older docs)
- Device name: `device.description()` (not `name()`); `config.sample_rate()` is a plain `u32`.
- `StreamConfig` is `Copy`; `build_*_stream` takes it by value.
- Use `Sample::from_sample` for f32 conversion; generic over `SizedSample`.

## Known behaviour and gotchas
- The virtual mic is called MicMic. macOS: `scripts/macos-virtual-mic.sh` builds BlackHole renamed MicMic (needs Xcode). Windows: VB-Cable (fixed name). Linux: `linux_mic.rs` makes it with `pactl` and sets `PULSE_SINK` (unverified on Linux). Automatic output prefers MicMic (`devices::auto_output`); "MicMic" counts as virtual, so it is never read as a mic.
- Noise floor is a minimum tracker clamped at -80 dBFS; speech also needs `min_speech_db`. Without these a muted or idle mic produced a false high SNR and the auto-level boosted room noise by +30 dB.
- Overlay mode sums mics with per-mic delay and gain. Equal-weight overlay of far mics sounds worse than the best single mic; single mic is usually best.
- Process control during dev: `micmic stop` (or `pkill -f "micmic run"`) stops it. `micmic start` and `autostart on` open the real mic: run them only with the owner.
- Dev runs: set `XDG_CONFIG_HOME` to a scratch dir to keep your real config untouched (on Windows `APPDATA` wins). `micmic doctor` opens the real mic for the level check and the take; run it only with the owner. Its logic is covered by tests on synthetic voices (`doctor::tests`, `analyze::tests`).

## Conventions
- Commit messages: imperative, one line plus body if needed.
- Do not push, publish to crates.io or create releases without the owner's say-so.
