# micmic desktop: requirements

The blueprint is `docs/gui/design/` (one HTML page per screen, shared `style.css`, `boards.json` with titles). Where this file and a screen disagree, the screen wins; record the choice in `../decisions.md`.

## General

- G1 Window: draws the 1120x860 design at 80% (896x688, or 90% of a smaller screen; minimum 576x448), remembers its size, and its title bar takes the theme's colour on macOS. Content scrolls; the button bar stays at the bottom (back on the left, main action last on the right).
- G2 Look: `style.css` as designed. Dark and light follow the system. No network requests of any kind; local font fallbacks only.
- G3 Keyboard: everything works without a mouse. Visible focus ring. Progress and results use `role=status`; failure cards `role=alert`.
- G4 Text: all visible text comes from one string table per language. Languages: English, Ukrainian, Romanian, German, French, Spanish, Italian, Portuguese, Polish, Dutch, Czech. Follows the system locale until the user picks one; unknown locale means English. Flags are drawn as images (Windows has no flag emoji).
- G5 Long device and profile names are cut with an ellipsis; nothing scrolls sideways.
- G6 Callers hear changes only after "Save settings", except where a screen says otherwise (mute, Apply in tuning, the tray).

## Feature set

| ID | Feature | Screens |
|---|---|---|
| F1 | Home: mic (Automatic, one mic, mixed mic), mute, level meter, profile list, output, Hear myself, save/discard | Main |
| F2 | Home problem state: no microphone or mic unplugged, with recovery | Problem, EGone, EMuted, EOutput, EStale, EWaiting, EHearsNothing |
| F3 | Mixed mic: name, mics in the mix (up to 8), gain, delay, merged meter, per-mic sound | Mix, SetupMix |
| F4 | Sound editor: 8-band equaliser (drag and keyboard) over live and ghost spectrum, noise cancelling (Off, Gentle, Strong, amount, quieten pauses), auto level, compressor, de-esser, save as profile, reset | Sound |
| F5 | Profiles: pick, new (from current, flat, built-in), import, export; Raw mic is a profile with no processing; marks for best fit and personal | Main, NewProfile, Settings |
| F6 | Guided tuning: level check, silent room, read lines (previous/next, re-record), take check, extra sounds, measuring, findings, proposal with A/B play, apply, name the profile, undo | Level, Room, Tune, Takecheck, Extra, Measure, Findings, Compare, Saved |
| F7 | AI second opinion: copy prompt, paste answer (commands or profile JSON), review changes, listen, apply | AskAI, AICommands, AIProfile |
| F8 | Onboarding: language, system check, virtual mic install (macOS, Windows, Linux), restart, permission, pick mic, tune offer, start at login, starting, ready; leaving and resuming | Language, Welcome, InstallMac, InstallWin, Restart, Permission, Setup, TuneOffer, Login, Starting, Ready, NotFinished |
| F9 | Failure screens with recovery, from `errors.json` (29 cases) | E*.html |
| F10 | Settings: headphones for listening, profile import/export, language, start at login, dynamic adjustment (adaptive), check my setup, restart onboarding, open terminal | Settings |
| F11 | Check: what is wrong, how to fix, what is fine, run again | Check |
| F12 | Tray / menu bar: status, meter, mute, profile quick pick, open window; closing the window keeps the app in the tray | Tray |
| F13 | Command line keeps working with the same core (last phase) | none |

`flow.json` is the onboarding and tuning sequence with the errors each step can raise. `Sequence.html` and `Style.html` are references, not app screens.

## Done means

1. Every screen in F1 to F12 is reachable in the app and matches its design page at 1120x860 and 720x560 (page sizes, before the 80% zoom).
2. Every error code in `errors.json` has a screen and each of its buttons does what its label says.
3. `cargo test`, `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` pass.
4. Everything is checked against the simulator only; what needs real hardware is listed in `docs/TESTING.md`.
