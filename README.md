<p align="center">
  <img src="assets/logo.svg" alt="micmic: small mic, clear voice" width="560">
</p>

<p align="center">
  <a href="https://github.com/vzhufk/micmic/actions/workflows/ci.yml"><img src="https://github.com/vzhufk/micmic/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="#licence"><img src="https://img.shields.io/badge/licence-MIT%20OR%20Apache--2.0-blue" alt="Licence: MIT OR Apache-2.0"></a>
</p>

# micmic

**"Sorry, can you speak up?" No more.** micmic is a tiny terminal app that listens to all your mics, picks the clearest one, levels and cleans your voice, and hands your call app a single virtual microphone. It records you once, measures your voice and proposes the fix. Written in Rust, for macOS, Windows and Linux.

*Mic* is Romanian for "small". *Mic* is also short for microphone. micmic: a small mic tool.

## Status
**Early.** Version 1.0.0 in the source; no binary release published yet.

| Platform | State |
|---|---|
| macOS | Used by hand with real mics |
| Windows | Built and unit-tested in CI, not tried by hand |
| Linux | Built and unit-tested in CI, not tried by hand |

## TODO
Next up (the full plan is in [docs/ROADMAP.md](docs/ROADMAP.md)):
- [ ] Try the doctor on more real voices and mics, and tune its thresholds
- [ ] Test on real Windows and Linux machines
- [ ] First published release, with third-party licence notices
- [ ] A signed MicMic driver for macOS and Windows
- [ ] Homebrew, winget and Scoop packages

## Install
**Download** from [Releases](https://github.com/vzhufk/micmic/releases/latest): `.msi` (Windows, no admin rights, adds `micmic` to PATH), `.dmg` (macOS, Apple silicon and Intel: open `micmic.pkg` inside), `.deb` (Debian, Ubuntu), or a `.zip` / `.tar.gz` to unpack anywhere on your PATH. Then open a new terminal and type `micmic`. Nothing is signed: on Windows choose **More info > Run anyway**, on macOS allow it in **System Settings > Privacy & Security**.

**From source** (Rust 1.88 or newer; on Linux also `libasound2-dev` or your distro's ALSA headers):
```
git clone https://github.com/vzhufk/micmic
cd micmic
cargo install --path .
```
This builds micmic and puts it in `~/.cargo/bin`, so `micmic` works in any terminal. That is also how the commands the doctor (or your AI chat) suggests are run. If your shell says `command not found: micmic`, add Cargo's folder to your PATH and open a new terminal:

| Shell | Add this line to |
|---|---|
| zsh (macOS default) | `~/.zshrc`: `export PATH="$HOME/.cargo/bin:$PATH"` |
| bash | `~/.bashrc`: `export PATH="$HOME/.cargo/bin:$PATH"` |
| PowerShell | usually done by rustup; otherwise add `%USERPROFILE%\.cargo\bin` to Path in the system settings |

After `git pull`, run `cargo install --path .` again to update. `cargo uninstall micmic` removes it.

Call apps see micmic through a **virtual mic named MicMic**. The operating system needs a driver for it:

| OS | MicMic |
|---|---|
| macOS | micmic creates **MicMic Virtual Device** over [BlackHole](https://github.com/ExistentialAudio/BlackHole) (GPL-3.0, a separate program) when you start it. If BlackHole is missing, it offers `brew install --cask blackhole-2ch` (asks for your password). BlackHole stays listed too; remove the MicMic device in Audio MIDI Setup. |
| Windows | [VB-CABLE](https://vb-audio.com/Cable/) by VB-Audio (www.vb-cable.com) is donationware, all participations are welcome. The `.msi` carries it and starts its setup if it is missing (click Install Driver, restart). `micmic virtual-mic` names its mic **MicMic** and disables its unused 16-channel device (`--undo` puts both back) |
| Linux | micmic creates MicMic itself with `pactl` (PipeWire or PulseAudio) when the output is automatic |

In your call app, choose **MicMic Virtual Device** (macOS), **MicMic** (Linux, and Windows after `micmic virtual-mic`; CABLE Output before) as the microphone.

## Use
Type `micmic` in a terminal. The home screen is the main way to use it:

```
micmic                         ● Running in the background (2 h 5 min)

Callers hear  USB Mic  ▮▮▮▮▮▮▯▯▯▯  -23 dBFS  ->  Clear for calls  ->  BlackHole 2ch
              In Teams, Zoom or Discord pick the microphone "BlackHole 2ch".

> Profile    Clear for calls (built-in) *
  Mic        Automatic (the clearest of your mics)
  Output     Automatic: BlackHole 2ch (virtual mic)
  At login   On
```
The top always says what callers get right now: the mic in use and its level, the profile, the output, and the microphone to pick in your call app. Below it is what you are setting up:

1. **Tune once:** `t` runs the doctor (below) for what callers hear, then marks the profiles that fit your voice with `*`.
2. **Pick** with ↑/↓ and Enter: the **profile** (one profile for what callers hear; choosing one here turns off any mic's own profile, so only one runs), the **mic** (automatic or one of them), the **output** (only virtual mics that call apps can use; if there is none it says how to install one).
3. **Hear it:** `h` plays your picks to your headphones (never speakers) in that window: ←/→ switches profile, Space switches between the raw mic and the profile, `i` the mic, Esc goes back. Callers keep getting what is saved meanwhile.
4. **Save & run:** `s` saves and makes sure micmic runs in the background with it; a running micmic picks it up within a second, and the top shows it. Unsaved changes are marked; `q` asks before dropping them.
5. **Every day:** Enter on **At login** starts micmic in the background at every login. `x` stops it. Closing the home screen leaves it running.

The same, one command at a time:
```
micmic doctor                 # guided: record once, hear the fix, apply it
micmic start                  # run in the background with the saved setup
micmic run                    # the same in this window, with live keys. q stops
```
`doctor` takes a few minutes, step by step. Space records, one letter chooses, Esc quits:
1. **Level check.** A live meter while you talk. Fix the level at the mic or in your system sound settings until it says "good", then press Space.
2. **Record, one line at a time.** First 3 s of silence for the room. Then each line is shown; press Space, read it, and it stops by itself when you pause (or press Space). Each line is checked at once: if it was too quiet, clipped or not heard, you record it again (`k` keeps it anyway, `r` redoes the line before). Five lines: normal voice, "s" sounds, "p" and "b", a louder greeting, a soft ending.
3. **A few more sounds, if needed.** When a reading sits too close to call (s sounds, pops, vowels and tone, nasal sounds) or there was too little talking, the doctor asks for a short set of two lines aimed at just that. `x` in the menu records any set by choice.
4. **Proposal.** The take is played through your current settings, every profile (built-in and yours) and small fixes in chain order (low cut, hum, noise, cuts, boosts, de-esser). A fix is kept only if it measurably moves what it aims at without making the whole worse. The profiles that fit your voice best are named and marked `*` in `micmic profile list` and in `micmic run`. Then:
   - `l` listen: the same few seconds now and proposed, at the same loudness, on your headphones (`--phones NAME`; never a virtual cable); Space or Esc stops it
   - `a` apply (a running `micmic run` picks it up; `micmic doctor --undo` goes back)
   - `-` / `+` gentle, normal or strong
   - `d` the numbers behind it
   - `p` copy a prompt for any AI chat: every micmic option, the proposal and the measurements
   - `x` record an extra set, `r` start over, `q` quit without changes

The takes (`raw.wav`, `now.wav`, `proposed.wav`) and `prompt.txt` are kept in the config folder under `doctor/`.

After applying, turn off noise suppression and automatic volume in your call app: micmic does both, and doing it twice causes artefacts. Then make a test call there.

### Every day: run it in the background
Once the voice sounds right, let micmic run on its own so every call app gets it:
```
micmic start                  # run in the background with the saved setup
micmic status                 # running? output, mic in use, profile, levels
micmic stop                   # stop it
micmic autostart on           # start it at every login too (and now); `off` undoes
```
In Teams, Zoom, Discord or any other app, pick the virtual mic as the microphone: **MicMic**, **BlackHole 2ch**, or **CABLE Output** (VB-Cable). `micmic start` and `micmic status` name the one to pick.

Change settings while it runs, from any terminal: `micmic set`, `micmic profile use`, `micmic setup`; it picks them up within a second. Only one micmic feeds the virtual mic: a second `micmic run` says one is already running, and a run whose output turns to the virtual mic while another feeds it sends nothing and says so. `micmic run --out "Your headphones"` may run next to it to hear yourself.

The background run (`micmic run --background`) has no window and never plays to speakers or headphones: a saved output that is not a virtual mic gives way to the automatic one. What it would print goes to `micmic.log` in the config folder; `status.json` there says what it is doing (`micmic status` reads it). `micmic stop` works the same on every system.

`micmic autostart on` starts `micmic run --background` at every login: a launchd agent on macOS (restarted after a crash, not after `micmic stop`), the `Run` key on Windows (a console window may flash at login; Windows may start it a little late), `~/.config/autostart/micmic.desktop` on Linux (bare window managers may not read it). `micmic autostart` says whether it is on and will really start (the program is still there and the system has not switched it off; `autostart on` fixes both); `micmic autostart off` removes it and leaves a running micmic alone. There is no tray icon. On macOS, if callers hear nothing, allow the microphone in System Settings > Privacy & Security. A login item written by an earlier micmic at the same path is brought up to date by `micmic start`, `micmic status` or the home screen (on macOS its running job is replaced too). To run a newly installed version: `micmic stop`, then `micmic start`.

### Tuning
Settings apply live: change them from a second terminal while `micmic run` is on.
```
micmic options                               # every setting, its range, what it does
micmic options deess                         # only the matching ones
micmic show                                  # setup and current settings
micmic set hpf_hz=100 macros.presence.gain_db=2 denoise.mode=rnnoise
micmic profile list                          # built-in and your own
micmic profile use clear-for-calls
micmic profile save "My voice"
micmic profile import answer.json            # e.g. a profile an AI wrote
micmic profile delete "My voice"             # asks first; --force does not
micmic mute / micmic unmute
micmic bypass [on|off]                       # no processing, to compare; settings kept
```

### Hear yourself live, with and without processing
Play micmic into the headphones you are wearing instead of the virtual mic (headphones only: speakers feed back into the mic):
```
micmic devices                               # find your headphones' output name
micmic run --out "Your headphones"
```
That window is one panel, redrawn in place: what goes out (mic in use, profile, output), the live levels, one line of keys and the last message. `l` shows every profile, the best fits from your last `doctor` first (`*`), then your own, then the rest (`>` is the one in use). Single keys, no Enter needed:

| Key | Does |
|---|---|
| `n` / `p` (or arrows) | next / previous profile |
| `1`-`9` | that profile; `0` puts back what you had when micmic started |
| Enter or Space | processing off and on (bypass): raw, profile A, raw, profile B |
| `i` | next mic: automatic, then each connected mic on its own |
| `o` | next output: the virtual mic, then each headphone or other output (speakers are skipped: they feed back). Anything but the virtual mic is for this run only |
| `l` | show or hide the profile list |
| `q` or Ctrl-C | quit |

Profiles go on the layer the doctor last tuned (or the mixed mic) and are saved, as with `micmic profile use`. The panel shows `BYPASS` while bypass is on. `micmic run --quiet`, or a run without a terminal, prints plain lines instead. Bypass is also quieter,
 because the auto-level is off too: judge clarity and noise, not loudness. When done, start `micmic run --out auto` again so call apps get MicMic. You hear yourself with a little delay; that is the buffering, not what callers get.

There are layers: each mic has its own settings (`--mic NAME` on `set`, `show`, `profile use`, `doctor`), then the mics are mixed, then the **mixed mic** settings shape what goes out. Most people only tune the mixed mic.

### Mics and output
```
micmic devices
micmic setup mics="Headset,Webcam" mode=auto      # auto | fixed | overlay
micmic setup --mic Webcam delay_ms=12 gain_db=-3  # overlay alignment
micmic setup --mic Headset notches.0.on=on notches.0.freq_hz=60
micmic run --out "Headphones" --muted             # listen test: never speakers
```
Settings live in `~/.config/micmic/` (`%APPDATA%\micmic\` on Windows): `config.json` and `profiles/`, plus `status.json` and `micmic.log` while micmic runs in the background.

## What it does
- **Mic choice**: auto-pick the clearest mic (speech above its own noise floor, crossfaded, with hysteresis), fix one, or **overlay** them with per-mic delay and level.
- **Voice chain**: high-pass, noise suppression (RNNoise or a gentle spectral filter), EQ cuts, expander, auto-level (lifts a quiet voice and turns a loud one down to a steady speech level, -20 dBFS by default; `target_db`, `max_gain_db`, `max_cut_db`), compressor, EQ boosts (six emphasis controls and eight free bands), de-esser, limiter.
- **Notch filters**: two per mic, for hum and whistles.
- **Profiles**: fifteen built-ins; save, share and import your own as JSON. The doctor marks the ones that fit your voice; `micmic run` switches between them live.

## Limits
- Overlay mode makes up for the delay of each mic's own noise suppression, but not for the distance between mics or the devices' own buffering: set `delay_ms` by hand.
- `cargo test` covers the DSP, mixing, analysis and the CLI, not the live audio streams.
- Built and tested by hand on macOS. Windows and Linux are built and unit-tested in CI; the Linux virtual mic and `autostart` on Windows and Linux have not been tried by hand yet.
- The doctor compares your voice with an average speech spectrum; mic, distance and room colour it. It has been checked on test signals more than on real voices so far: trust your ears, and use `l` before `a`.

## Contributing
See [CONTRIBUTING.md](CONTRIBUTING.md) and [CONTRIBUTORS.md](CONTRIBUTORS.md).

## Licence
Licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option. Licences of the crates built into the binaries are in [THIRD-PARTY-NOTICES](THIRD-PARTY-NOTICES).
