# Changelog

All notable changes. Versions follow [Semantic Versioning](https://semver.org): from 1.0, the commands, `config.json` and the profile format change only in a major version, or with a migration.

## [Unreleased]

## [3.1.0]

**No macOS desktop app** (the hosted macOS runner did not take the job); the macOS command line is released. For the app on a Mac use 3.0.0 or build from source.

### Added
- Input gain, output level and a de-popper; voice effects (pitch, voice size, reverb, echo); hearing volume for "Hear myself" (`micmic setup monitor_db=-6`). All in the app, `micmic set`, the AI prompt; the doctor suggests input gain and the de-popper.
- The tray icon shows whether you are on air, muted, waiting or off.
- The release workflow signs the Windows app when signing secrets are set.

### Changed
- macOS 14.2 and newer: the background run opens your mics only while an app records from the virtual mic, and closes them a few seconds after. The first moment of a call may be lost.

## [3.0.0]

A desktop app becomes the main way to use micmic; the terminal keeps the commands.

### Added
- A desktop app (Tauri 2), released for macOS, Windows and Linux: guided first-time setup (and "Restart onboarding" in Settings), mics and mixed mic, sound editor, profiles, guided tuning with a pasted AI answer, tray menu, dark and light themes, eleven languages. Unsigned.
- The app's "Hear myself" can play on speakers when you pick them, with a feedback warning.

### Changed
- `micmic` with no command prints the help. `micmic run` in a terminal shows the live level line and takes its single keys line by line.
- `--plain` now only affects `doctor` and `run`.

### Removed
- The terminal home screen, the `micmic run` panel and the terminal first-run setup (with the mouse support and "Hear myself"). The commands and the desktop app do the same; `micmic run --out "Your headphones"` lets you hear yourself.

## [2.0.0]

### Added
- Windows: the `.msi` installs VB-CABLE (VB-Audio donationware, www.vb-cable.com) if it is missing, and names its mic "MicMic" after the restart.
- The mouse works: click a setting, a button or a list entry, and scroll long screens. To select text while micmic is open, hold Option or Shift.
- "Hear myself" on the home screen is a switch (`h`), with `b` for raw mic against your profile; it replaces the separate listening screen. The `micmic run` panel has the same switch. It plays on the system's default output when that is headphones.
- `micmic adaptive`: off until `adaptive on`. While micmic runs in the background it measures the voice on the mic in use (numbers only, no audio saved or sent) and suggests a profile named "Adaptive"; `adaptive accept` applies it (`doctor --undo` goes back), `adaptive use always` follows it in small steps.
- First-run setup when there is no config yet (`w` on the home screen runs it again): virtual mic, mic with live levels, optional voice tune, start at login; it says "Done" only after micmic verifiably runs.
- `micmic check`: read-only diagnostics, one line each with a fix; exit code 1 on failure. `c` on the home screen shows the same.
- The home screen is redrawn with ratatui: a health line, the signal path, the settings and `?` help.
- One-command install scripts: `scripts/install.sh` (macOS, Linux) and `scripts/install.ps1` (Windows, with VB-CABLE). They check SHA-256 sums.
- `micmic status` counts gaps and skips in the mics' sound.
- Plain mode for screen readers: `micmic --plain` or `MICMIC_PLAIN=1` gives numbered menus and ordinary lines for the home screen and setup, with levels in words.
- The setup's tune and start-at-login steps have a Back button.
- Windows: a "micmic" Start menu entry (`.msi` and `install.ps1`) that opens micmic in a terminal which stays open; `install.ps1` offers to start it.
- `install.sh` installs to `~/.local/bin` without administrator rights when the account has none, `sudo` fails or `MICMIC_USER=1` is set, and says how to add it to PATH.

### Fixed
- Short windows (40x15): every action on the home screen stays in view, and long boxes scroll with ↑/↓ instead of being cut off.
- Windows: start at login no longer leaves a console window that ends micmic when closed.
- Windows: `micmic autostart on` switches the item on again if it was switched off in Task Manager.
- `micmic autostart`, `micmic status` and the home screen say when the login item will not start micmic (switched off, or the program moved).
- `micmic doctor` accepts a soft voice: the "softly" line may be quieter, and so may every line in a very quiet room.
- `micmic doctor` waits 3 s of silence before ending a line, so slow readers are not cut off, and says any language is fine.
- `micmic doctor` eases a built-in profile's low cut for a deep voice, and lowers `min_speech_db` for a quiet one.
- Tone findings describe the sound ("strong around 1 kHz") instead of the person ("nasal"); voices near 165 Hz are no longer compared against a curve that jumps.
- `micmic devices` marks software mics (NVIDIA Broadcast, Sonar and the like) as already processed.
- Linux: `micmic autostart` no longer switches back on a login entry you switched off.
- Windows: `micmic start` no longer keeps a script that captures its output waiting.
- A mic that connects after micmic started (for example at login) joins without a restart.
- Every screen and message names the same mic to pick in call apps (macOS: "MicMic Virtual Device", not "BlackHole 2ch"; Windows: "MicMic" after `micmic virtual-mic`, not "CABLE Output").
- `micmic check` names the virtual mic in use, not the first one it finds.
- Linux: `micmic autostart` and `micmic check` no longer say micmic starts at login on a window manager that ignores autostart entries; they give the line to add to its config.
- Headphone preview skips speakers whose names the system translates ("Lautsprecher", "Динамики" and others).
- Linux: the output micmic plays into is labelled "MicMic-internal", so it is not mistaken for a speaker to pick.
- `micmic check` right after `micmic start` no longer reports a silent mic before the first sound has arrived.
- `install.sh` names the file a release does not have, instead of failing later with a copy or download error.

### Changed
- The `.deb` installs `pulseaudio-utils`, which micmic needs to create its virtual mic.

## [1.1.0]

### Added
- Windows: `micmic virtual-mic` names VB-Cable's mic "MicMic" and disables its unused 16-channel playback device; `--undo` puts both back.

## [1.0.0]

First stable release. micmic is now a terminal-only tool.

### Added
- Installers: Windows `.msi`, macOS `.dmg` (Apple silicon and Intel), Debian/Ubuntu `.deb`, plus `.zip` and `.tar.gz`.
- macOS: micmic creates a virtual mic named "MicMic Virtual Device" over BlackHole when it starts, and offers to install BlackHole with Homebrew if it is missing.
- Release archives include `THIRD-PARTY-NOTICES`, the licence texts of the crates built into micmic.
- Automatic input volume: the auto-level now turns a loud voice down as well as lifting a quiet one. It tracks the active speech level (power mean over speech only, ITU-T P.56 style), aims at `target_db` (-20 dBFS) within `max_cut_db` (new, 12 dB) and `max_gain_db` (24 dB), moves at most 6 dB/s up and 15 dB/s down (as WebRTC's AGC2), and holds still in pauses so room noise is never chased up.
- `micmic` in a terminal opens a home screen: what callers hear right now (mic in use, level, profile, output, the microphone to pick in call apps), then profile, mic, output and start at login to change with arrows and Enter. `t` tunes your voice (the doctor), `h` hears your picks on headphones before saving (raw mic or profile, next profile, next mic), `s` saves and runs micmic in the background, `x` stops it. Choosing a profile there turns off per-mic profiles so only one runs. Without a terminal `micmic` prints the help.
- The `micmic run` window is one panel redrawn in place (what goes out, live levels, keys, last message); `l` shows the profiles. `--quiet` and runs without a terminal print lines as before.
- `micmic doctor`, a guided session:
  - a live level check and a room-tone recording;
  - lines read one at a time (Space to record; it stops when you pause), with each line checked as soon as it is recorded;
  - short extra sets (s sounds, pops, vowels, nasal sounds, free talk) when a reading is too close to call;
  - a take check that sends bad takes back;
  - one proposal tested on your take, with level-matched listening on headphones and a gentle, normal or strong setting;
  - apply, with `--undo`;
  - a prompt to paste into any AI chat.
- The doctor ranks every profile, built-in and your own, on your take. The best fits are marked `*` in `micmic profile list` and in `micmic run`.
- Single keys in `micmic run`: `n`/`p` or arrows for the next or previous profile, `1`-`9` to pick one, `0` to go back, Enter for bypass, `i` to rotate mics, `o` to rotate outputs (speakers, screens and generic system outputs skipped; going back to the virtual mic keeps the cable you chose), `q` to quit.
- `micmic bypass [on|off]`: hear the raw mics; settings are kept.
- `micmic start | status | stop`: run micmic in the background with the saved setup, see what it is doing (output, mic in use, profile, levels; exit code 3 when not running) and stop it, the same on every system.
- `micmic run --background`: no keys or meter, messages to `micmic.log`, never to speakers or headphones. Only one micmic feeds the virtual mic, checked all the time: a run that would feed it while another does sends nothing and says why; a run to headphones may run next to it.
- `micmic autostart on|off`: start micmic in the background at login (macOS launchd, Windows Run key, Linux XDG autostart); `on` also starts it now. On macOS launchd restarts it only after a crash, so `micmic stop` stops it. `micmic start`, `micmic status` and the home screen bring a login item left by an earlier micmic at the same path up to date.
- `micmic show | set | setup | options | mute | unmute | profile …`. A running `micmic run` picks up changes live.
- Fifteen built-in profiles, seven of them new: headset boom, bright and crisp, soft-voice lift, Bluetooth headset, echoey room, high-voice smoother, steady level.
- Each mic and the mixed mic have their own settings and profile.
- `micmic options FILTER` shows only the matching settings.
- Listening in the doctor can be stopped with Space or Esc.
- `set` and `profile use` say when bypass or mute keeps callers from hearing the change; `mute` says when micmic is not running. `set` given a mixing setting (and `setup` given a voice one) names the right command.
- In the doctor, only the keys a question lists answer it, so a stray key no longer discards a take or starts recording.
- `profile delete` asks first (`--force` skips; required without a terminal), and `profile export --out` needs `--force` to replace a file.
- Key hints and long notes wrap on narrow windows instead of being cut off.
- `show --mic` no longer writes config.json.


### Changed
- Mics at a different sample rate than the output are resampled with an anti-alias filter (windowed sinc) instead of linear interpolation.
- `micmic show` is shorter: settings are grouped in voice-chain order, several `key=value` per line, each ready for `micmic set`. Emphasis centres left at their default are listed only with `--all`.
- `micmic run --out` saves only a virtual cable that call apps can pick as a mic; headphones, speakers or an aggregate device apply to that run only, so a plain `micmic run` goes back to the virtual mic. A saved output that is not a virtual mic gets a warning.
- `micmic run` keeps what `micmic mute` saved; only `--muted` changes it.
- A `config.json` that cannot be read is reported and never saved over; a running micmic keeps its settings until the file is fixed.
- The automatic output only uses cables that work as a mic (MicMic, BlackHole, VB-Cable and the like), never a call app's own device.
- The analyzer finds speech and room tone once on the raw take and reuses them for every comparison. Bands below your pitch are ignored. Hum, pops and "s" sounds are measured more carefully.

### Fixed
- Overlay mode: a mic whose own chain runs noise suppression no longer lags behind the others.
- Windows: USB and Bluetooth headsets that Windows names "Speakers (...)" can be picked to listen on.

### Removed
- The web page.

