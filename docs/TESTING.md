# Testing

```
cargo test                # the core and the command line
cargo test --workspace    # and the desktop shell
```
No test opens a mic, plays a sound, changes a login item, installs anything or touches a running micmic.

## The simulated computer
In debug builds only, `MICMIC_SIM=<folder>` makes micmic use a simulated computer (`src/sim.rs`): fake mics that "hear" WAV files, fake outputs that record what they get, and stand-ins for the login item, `launchctl` and the Windows registry. It also skips `pactl`, Homebrew, the clipboard and VB-Cable changes. Release builds compile none of it, so the end-to-end tests (`tests/e2e.rs`, `tests/terminal.rs`) are empty under `cargo test --release`.

Each test has its own folder for settings, and first checks that `micmic devices` lists only the fake ones. `tests/terminal.rs` (macOS, Linux) drives the `run` keys and the doctor through a pseudo-terminal and checks after each that the terminal was given back (line mode, echo, cursor, screen). `tests/app_sim.rs` and the tests in `src/app/` cover the desktop app's use cases; the window itself has no automated test. `tests/install.rs` runs `scripts/install.sh` with a PATH that holds stand-ins for `sudo`, `hdiutil`, `apt-get` and `uname`.

## Coverage
**Auto**: an end-to-end test drives the built program. **Unit**: only the logic is tested. **Manual**: needs real hardware or the real system; see the checklists. The end-to-end tests have been run on macOS; the Linux and Windows paths in them count once CI has passed there.

| Feature | Coverage | Left to check by hand |
|---|---|---|
| `devices`, `show`, `set`, `setup`, `options` | Auto | Real device names |
| `mute`, `unmute`, `bypass` | Auto (silence checked at the output) | |
| `profile list/show/use/save/rename/delete/import/export` | Auto | |
| Broken `config.json`, old `micboost` folder | Auto | |
| `start`, `status`, `stop`, `run`, one feeder only | Auto | |
| Live changes to a running micmic | Auto | |
| Unplug, replug, waiting for devices | Auto (simulated) | Real hot-plug |
| Gap counts in `status` and `check` | Auto (simulated stall); skips Unit | Gaps under real load |
| `check` | Auto | |
| `autostart on/off`, state, stale and broken items | Auto (simulated system) | A real logout and login |
| `adaptive` (all commands, learning, nothing while muted) | Auto (learning time seeded); limits Unit | Suggestions on a real voice |
| `run` keys | Auto (macOS, Linux) | |
| `doctor`: level check, record, redo, proposal, listen, apply, undo | Auto (macOS, Linux); analysis Unit | How it sounds |
| `doctor`: strength, extra sound sets, AI prompt on the clipboard | Unit or none | By hand |
| Mic picking, mixing, voice chain, noise suppression | Unit; levels seen end to end | By ear |
| `virtual-mic` (Windows) | Unit (the plan only) | All of it |
| macOS MicMic device, BlackHole install offer | Unit (the decision only) | All of it |
| Linux MicMic (`pactl`) | Unit (the calls only) | All of it |
| `scripts/install.sh` | Auto (stubbed system tools), CI installs the real package, system-wide and in the home folder | |
| `scripts/install.ps1` | Checksum refusal on Windows; CI installs the real package without the driver | The driver step |
| `.msi`, `.pkg`, `.deb` contents | Static checks; CI smoke install | The installers' own windows |

## By hand before a release
Every system, with headphones on:
1. `micmic doctor`, then `l`: the proposal sounds better than now.
2. `micmic start`, make a test call: the other side hears you, without echo or dropouts.
3. Unplug the mic in use and plug it back during the call.
4. `micmic autostart on`, restart the computer, `micmic check`: all `ok`.
5. After an hour of calls, `micmic status`: few or no gaps.

macOS:
- On a machine without BlackHole, `micmic run` or `micmic start` offers the install; `MicMic Virtual Device` appears and call apps can pick it.
- The microphone permission is asked for and works for the background run.
- `launchctl print gui/$(id -u)/io.github.micmic` shows the job; `micmic stop` leaves it stopped.

Windows:
- Run the install command on a clean machine: VB-CABLE's setup appears, and after the restart the mic is named MicMic.
- The Start menu has **micmic**; it opens a terminal with the list of commands, which stays open. Try a user name with a space. Uninstalling removes the entry.
- With VB-CABLE already there, the script's "Open a micmic terminal now?" opens one.
- `micmic virtual-mic` and `--undo`.
- After login no console window stays; switching micmic off in Task Manager > Startup apps shows in `micmic check`.
- `micmic run` and `micmic doctor` in Windows Terminal and in the old console: keys, and the terminal after `q`.

Linux:
- `micmic start` creates `MicMic` under PipeWire and under PulseAudio; call apps can pick it.
- It starts after logout and login on your desktop.
- On sway or i3, `micmic check` notes the login item, and the line it gives starts micmic.
- On a managed Mac without administrator rights, `install.sh` installs to `~/.local/bin` and that micmic runs.

## Desktop app (`app/`)
Everything about it was checked against the simulated computer or in a browser with the mock (`app/ui/js/mock.js`). Not checked at all:

- Real hardware: meters, spectrum, Hear myself, recording and playback in guided tuning.
- Driver installs from the app, including the macOS password dialog and the Windows installer's own windows.
- The system's microphone permission prompt, and a real login item (log out and in).
- Windows and Linux: neither the shell nor the platform code added with it has ever been compiled there.
- Tray / menu bar: clicks on its items (mute, profile, open, quit).
- Close to tray: early in testing the app once exited unexpectedly on closing the window. Close and reopen it several times.
- A built bundle (`cargo tauri build`): install, first start, and the background run that the app's own executable starts.

A manual run without hardware needs a debug build, `MICMIC_SIM` and `XDG_CONFIG_HOME` pointing into `target/`.

Before the app is released, the owner has to decide two things, because `deny.toml` and the CI workflows were left as they are: Tauri brings crates under MPL-2.0, which `deny.toml` does not allow, and on Linux the GTK3 bindings, which are unmaintained and flagged by advisories; CI also does not install the system libraries Tauri needs to build `app/`. `THIRD-PARTY-NOTICES` covers the command line's binaries only.
