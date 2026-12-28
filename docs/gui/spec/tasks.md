# micmic desktop: tasks

Each task ends with its check passing and a commit. Owned paths keep parallel agents apart.

## Phase A: core (owns `src/`, `tests/`, root `Cargo.toml`)

- [ ] A1 `src/lib.rs`; the binary uses the library. Check: `cargo test`.
- [ ] A2 Split supervisor, doctor and setup so the core has no printing or key reading. Check: `cargo test`, clippy.
- [ ] A3 Traits `Audio`, `System`, `Runner` with real and fake versions; `AppError` with codes.
- [ ] A4 `app` use cases: Session, Sound, Profiles, Mix, Prefs, Diagnose (F1 to F5, F10, F11), unit tested with fakes.
- [ ] A5 `app` use cases: Setup (F8, F9) and Tuning with the AI answer (F6, F7), unit tested with fakes and synthetic voices.

## Phase B: frontend (owns `app/ui/`)

- [ ] B1 Shell, router, bridge, mock, `style.css`, string table, language picker, flags. Check: screens open in a browser.
- [ ] B2 Home, problem states, Mix, New profile, Settings, Check.
- [ ] B3 Sound editor (drag and keyboard).
- [ ] B4 Onboarding and failure screens.
- [ ] B5 Tuning and AI screens.
- [ ] B6 Translations for the ten other languages.
- [ ] B7 Screenshot every screen at 1120x860 and 720x560, dark and light; compare with the design.

## Phase C: shell (owns `app/src/`, `app/Cargo.toml`, `app/tauri.conf.json`), after A

- [ ] C1 Tauri project, window rules (G1), CSP, commands from the contract.
- [ ] C2 Tray (F12), close to tray.
- [ ] C3 Start the app against the simulator and walk onboarding, Home, tuning.

## Phase D: command line and wrap-up, after C

- [ ] D1 Remove the old terminal home and wizard screens; keep commands (F13).
- [ ] D2 Update README, `CLAUDE.md`, `docs/TESTING.md`, packaging notes, changelog.
- [ ] D3 Review the whole diff; full test, fmt, clippy.
