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

## Install
Two steps: the audio driver, then micmic. Call apps hear micmic through a **virtual mic**, which the operating system needs a driver for.

### Windows (x64)
1. **Driver.** Download [VB-CABLE](https://vb-audio.com/Cable/) by VB-Audio, extract the zip, right-click `VBCABLE_Setup_x64.exe` > **Run as administrator**, click **Install Driver**, restart. VB-CABLE is donationware (www.vb-cable.com), all participations are welcome.
2. **micmic.** In PowerShell:
   ```
   irm https://raw.githubusercontent.com/vzhufk/micmic/main/scripts/install.ps1 | iex
   ```
   The install then runs `micmic virtual-mic` itself: it names the cable's mic **MicMic** and disables its unused 16-channel device (asks for administrator rights). See [Extra audio devices](#extra-audio-devices). Then open **micmic** from the Start menu (the script offers to start it for you when no restart is needed).

The [script](scripts/install.ps1) installs the latest release after checking its SHA-256, and also does step 1 if you skipped it, so it can be the only command. By hand instead: the `.msi` from [Releases](https://github.com/vzhufk/micmic/releases/latest) (from 1.2.0 it carries VB-CABLE and starts its setup if it is missing, which needs administrator rights; micmic itself does not). Both add **micmic** to the Start menu; it opens in a terminal window that stays open. The `.msi` is not signed: choose **More info > Run anyway**.

### macOS (Apple silicon and Intel)
The audio driver needs an administrator; micmic itself does not. No administrator rights on this Mac? [Ask IT](#asking-it-for-the-mac-audio-driver) for the driver.

1. **Driver.** [BlackHole](https://github.com/ExistentialAudio/BlackHole) (GPL-3.0, a separate program), then restart the Mac:
   ```
   brew install --cask blackhole-2ch
   ```
   Without [Homebrew](https://brew.sh), use the installer from [existential.audio](https://existential.audio/blackhole/).
2. **micmic.**
   ```
   curl -fsSL https://raw.githubusercontent.com/vzhufk/micmic/main/scripts/install.sh | sh
   ```

The [script](scripts/install.sh) checks the SHA-256 and installs to `/usr/local/bin` (asks for your password). If your account is not an administrator, the password step fails, or you set `MICMIC_USER=1` (`curl ... | MICMIC_USER=1 sh`), it installs to `~/.local/bin` for you only; if that folder is not on your PATH, it prints the line that adds it. By hand instead (needs an administrator): open `micmic.pkg` inside the `.dmg` from [Releases](https://github.com/vzhufk/micmic/releases/latest); it is not signed, so allow it in **System Settings > Privacy & Security**. micmic creates **MicMic Virtual Device** over BlackHole when it starts; BlackHole stays listed too (see [Extra audio devices](#extra-audio-devices)).

#### Asking IT for the Mac audio driver
Send this as it is:

> I would like to use micmic (https://github.com/vzhufk/micmic, MIT or Apache-2.0), a terminal tool that cleans up my microphone for calls. I need one thing from you: the BlackHole 2ch virtual audio driver by Existential Audio (https://github.com/ExistentialAudio/BlackHole, open source, GPL-3.0), installed with `brew install --cask blackhole-2ch` or the installer from https://existential.audio/blackhole/, followed by a restart. It installs to /Library/Audio/Plug-Ins/HAL, which needs administrator rights. micmic itself installs in my home folder without them. Please note that micmic's download is not signed or notarised by Apple; the install script checks it against the SHA-256 sums published with the release. micmic has no network code: audio is processed on this Mac. It will ask for microphone access for the terminal it runs in.

### Linux (x86_64)
No driver: micmic makes the **MicMic** mic itself with `pactl` (PipeWire or PulseAudio).
1. **pactl.** Debian, Ubuntu: `sudo apt install pulseaudio-utils`. Fedora: `sudo dnf install pulseaudio-utils`. Arch: `sudo pacman -S libpulse`.
2. **micmic.**
   ```
   curl -fsSL https://raw.githubusercontent.com/vzhufk/micmic/main/scripts/install.sh | sh
   ```

The [script](scripts/install.sh) checks the SHA-256, then installs the `.deb` where there is `apt-get` (with `pactl`, so one command is enough), else (also when `sudo` fails, or with `MICMIC_USER=1`) the binary to `~/.local/bin`, saying how to add that folder to your PATH if it is not there. By hand: `sudo apt install ./micmic-v*-linux-x64.deb` with the `.deb` from [Releases](https://github.com/vzhufk/micmic/releases/latest).

### Extra audio devices
A virtual mic has two ends: micmic plays into one, your call app records from the other. Only what neither end needs can be hidden, and only devices of the drivers micmic sets up are touched.

| System | What you see | Hidden by the install | Cannot be hidden |
|---|---|---|---|
| Windows | **MicMic** (mic), **CABLE Input** (speaker), **CABLE In 16ch** (speaker) | **CABLE In 16ch**, disabled. `micmic virtual-mic --undo` brings it back (and the old name). This also applies to a VB-CABLE you already had | **CABLE Input**: micmic plays into it, and a disabled device cannot be opened. Do not pick it as your speaker |
| macOS | **MicMic Virtual Device** and **BlackHole 2ch**, each as mic and speaker | nothing | macOS gives no way to hide a device from outside its driver. Pick **MicMic Virtual Device** as the mic and ignore the rest. To remove that entry, delete it in Audio MIDI Setup (micmic makes it again at its next start). One device only needs a BlackHole rebuilt under the name MicMic instead of the Homebrew one ([script](scripts/macos-virtual-mic.sh), needs Xcode) |
| Linux | **MicMic** (mic), **MicMic-internal** (speaker) and its monitor | nothing | micmic plays into **MicMic-internal**, and every sink has a monitor. They last until the sound server restarts |

### First run
Open a new terminal and type `micmic` (on Windows you can also open **micmic** from the Start menu). The first time, a setup walks you through it: the virtual mic (with the fix if it is missing), your mic (with live levels), an optional voice tune and start at login (yes by default). The tune and login steps have a **Back** button (`b`). Then it saves, starts micmic and checks that it really runs before it says so. In your call app, choose **MicMic Virtual Device** (macOS) or **MicMic** (Linux; Windows after `micmic virtual-mic`, **CABLE Output** before) as the microphone.

### From source
Rust 1.88 or newer; on Linux also `libasound2-dev` or your distro's ALSA headers.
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

## Status
**Early.** 1.1.0 is the latest [release](https://github.com/vzhufk/micmic/releases); this source is 1.2.0.

| Platform | State |
|---|---|
| macOS | Used by hand with real mics |
| Windows | Built, unit-tested and install-tested in CI; little tried by hand |
| Linux | Built, unit-tested and install-tested in CI, not tried by hand |

Next up (the full plan is in [docs/ROADMAP.md](docs/ROADMAP.md)): try the doctor on more voices and mics, test on real Windows and Linux machines, a signed MicMic driver, Homebrew and winget packages.

## Use
Type `micmic` in a terminal. The home screen is the main way to use it:

```
 ((•)) micmic  your voice, clearer on every call                         v1.2.0

╭──────────────────────────────────────────────────────────────────────────────╮
│ ● Live in the background (2 h 5 min) · starts at login                       │
│                                                                              │
│ ╭ you ────╮     ╭ micmic ─╮     ╭ call app ─────╮                            │
│ │ USB Mic │ ──> │ Neutral │ ──> │ BlackHole 2ch │                            │
│ ╰─────────╯     ╰─────────╯     ╰───────────────╯                            │
│                                                                              │
│ Your mic  ████████████████████░░░░░░░░░░░░  good      -23 dB                 │
│ Callers hear you. In your call app pick the microphone "BlackHole 2ch".      │
╰──────────────────────────────────────────────────────────────────────────────╯
 Settings
 › Profile    Neutral (built-in)
   Mic        Automatic (the clearest mic)
   Output     Automatic (BlackHole 2ch)
   At login   On
   Light touch: low cut, gentle expander and compressor, no tone change. A
   clean starting point.

  Save & run s    Tune my voice t    Hear myself h    Mute m
  Stop x    Check c    Setup w    Help ?    Quit q

 ↑/↓ move  ←/→ buttons  Enter choose  Esc quit  ? help
```
The top always says whether micmic is live, whether it starts at login (or why it will not), and what callers get right now. Below is what you are setting up. Everything works with the arrows, Enter and Esc alone, so any keyboard layout will do: ↑/↓ walk the settings and the buttons, ←/→ walk along the buttons. Each button also has a letter (`?` lists them); **Check** (`c`) runs the same check as `micmic check`, **Setup** (`w`) the first-time setup again, **Mute** (`m`) silences you for callers. Set `NO_COLOR` for no colour. A window too short for a screen (40x15 works) drops the header and blank lines; "↑/↓ more" on a box means the arrows scroll it.

**Screen reader or plain terminal:** `micmic --plain` (or set `MICMIC_PLAIN=1` once in your shell or system settings, to have it every time) replaces the screen with numbered menus and ordinary lines: nothing is redrawn, levels are said in words (silent, quiet, good, too loud), and you type a number and press Enter. It covers the home screen, the first-time setup and listening on headphones; `micmic run` prints lines, as with `--quiet`. The tune step still draws its own level meter.

1. **Tune once:** `t` runs the doctor (below) for what callers hear, then marks the profiles that fit your voice with `*`.
2. **Pick** with ↑/↓ and Enter: the **profile** (one profile for what callers hear; choosing one here turns off any mic's own profile, so only one runs), the **mic** (automatic or one of them), the **output** (only virtual mics that call apps can use; if there is none it says how to install one).
3. **Hear yourself:** `h` (**Hear myself**) is a switch: it plays your picks to your default output (headphones only, never speakers) while you stay on the home screen, and `h` again stops. `b` (**Raw mic**) flips between the raw mic and your profile, so you hear what changes; changing the profile or mic is heard at once. Callers keep getting what is saved.
4. **Save & run:** `s` saves and makes sure micmic runs in the background with it; a running micmic picks it up within a second, and the top shows it. Unsaved changes are marked; `q` asks before dropping them.
5. **Every day:** Enter on **At login** starts micmic in the background at every login. `x` stops it. Closing the home screen leaves it running.

You can also click settings, buttons and list entries with the mouse (to select text, hold Option or Shift).

The same, one command at a time:
```
micmic doctor                 # guided: record once, hear the fix, apply it
micmic start                  # run in the background with the saved setup
micmic run                    # the same in this window, with live keys. q stops
micmic check                  # is everything in place? one line each, with the fix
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
micmic check                  # virtual mic, mic, login item, running, gaps; exit 1 if broken
```
In Teams, Zoom, Discord or any other app, pick the virtual mic as the microphone: **MicMic Virtual Device** (macOS), **MicMic** (Linux, Windows), or **CABLE Output** (VB-Cable before `micmic virtual-mic`). `micmic start` and `micmic status` name the one to pick.

Change settings while it runs, from any terminal: `micmic set`, `micmic profile use`, `micmic setup`; it picks them up within a second. Only one micmic feeds the virtual mic: a second `micmic run` says one is already running, and a run whose output turns to the virtual mic while another feeds it sends nothing and says so. `micmic run --out "Your headphones"` may run next to it to hear yourself.

The background run (`micmic run --background`) has no window and never plays to speakers or headphones: a saved output that is not a virtual mic gives way to the automatic one. What it would print goes to `micmic.log` in the config folder; `status.json` there says what it is doing (`micmic status` reads it). `micmic stop` works the same on every system.

`micmic autostart on` starts `micmic run --background` at every login: a launchd agent on macOS (restarted after a crash, not after `micmic stop`), the `Run` key on Windows (a console window may flash at login; Windows may start it a little late), `~/.config/autostart/micmic.desktop` on Linux. GNOME, KDE, Xfce and other full desktops run that file; bare window managers (sway, i3, Hyprland) usually do not, and `micmic autostart` and `micmic check` say so: add `exec micmic run --background` to the window manager's config (Hyprland: `exec-once = micmic run --background`), with micmic's full path if it is not on the PATH there. `micmic autostart` says whether it is on and will really start (the program is still there and the system has not switched it off; `autostart on` fixes both); `micmic autostart off` removes it and leaves a running micmic alone. There is no tray icon. On macOS, if callers hear nothing, allow the microphone in System Settings > Privacy & Security. A login item written by an earlier micmic at the same path is brought up to date by `micmic start`, `micmic status` or the home screen (on macOS its running job is replaced too). To run a newly installed version: `micmic stop`, then `micmic start`.

### Learn from your calls (optional)

```
micmic adaptive on            # off until you do this
micmic adaptive status        # how much it has heard, and what it suggests
micmic adaptive accept        # apply the suggestion (`micmic doctor --undo` goes back)
micmic adaptive use always    # or: follow it in small steps (`use suggest` stops that)
micmic adaptive off           # stop; `reset` forgets what was learned
```

While micmic runs in the background (`micmic start`), it measures the raw voice on the mic in use, 30 seconds at a time. **Only numbers are saved** (level, noise, tone, sharp "s", pops, pitch, per day), in the config folder under `adaptive/`. Audio is never written to disk or sent anywhere. Nothing is learned while micmic is muted or bypassed, or from quiet, clipped or noisy stretches.

After about two minutes of clear talking it saves a profile named **Adaptive**, built from your own settings plus the doctor's small fixes, recent days counting more. Nothing changes until you accept it. To keep a version, accept it and run `micmic profile save NAME`, or `micmic profile export Adaptive`. Changing your settings yourself makes it start learning again from those. Mic mute inside a call app is not visible to micmic, and with speakers instead of headphones the mic also hears the other side.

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
That window is one panel, redrawn in place: what goes out (mic in use, profile, output), the live levels, a row of buttons (←/→ and Enter) and the last message. `l` shows every profile, the best fits from your last `doctor` first (`*`), then your own, then the rest (`>` is the one in use). Single keys, no Enter needed:

| Key | Does |
|---|---|
| `n` / `p` (or ↑/↓) | next / previous profile |
| ←/→, then Enter | walk the buttons and press one (Raw mic is highlighted first) |
| `1`-`9` | that profile; `0` puts back what you had when micmic started |
| Enter or Space (or `b`) | processing off and on (bypass): raw, profile A, raw, profile B |
| `i` | next mic: automatic, then each connected mic on its own |
| `o` | next output: the virtual mic, then each headphone or other output (speakers are skipped: they feed back). Anything but the virtual mic is for this run only |
| `l` | show or hide the profile list |
| `q`, Esc or Ctrl-C | quit |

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
- `cargo test` runs every command and screen against a simulated computer, never real audio devices or login items. What that leaves to check by hand is in [docs/TESTING.md](docs/TESTING.md).
- Built and tested by hand on macOS. Windows and Linux are built and unit-tested in CI; the Linux virtual mic and `autostart` on Windows and Linux have not been tried by hand yet.
- The doctor compares your voice with an average speech spectrum; mic, distance and room colour it. It has been checked on test signals more than on real voices so far: trust your ears, and use `l` before `a`.

## Contributing
See [CONTRIBUTING.md](CONTRIBUTING.md) and [CONTRIBUTORS.md](CONTRIBUTORS.md).

## Licence
Licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option. Licences of the crates built into the binaries are in [THIRD-PARTY-NOTICES](THIRD-PARTY-NOTICES).
