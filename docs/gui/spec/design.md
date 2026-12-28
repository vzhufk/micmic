# micmic desktop: technical design

## Layout

```
src/lib.rs          the core: everything with no terminal and no window
src/main.rs         command line only (clap, printing, keys)
app/Cargo.toml      Tauri 2 shell (workspace member `micmic-app`)
app/src/            commands: parse, call the core, serialise. No rules of their own
app/ui/             index.html, style.css, js/ (plain ES modules), i18n/*.json, flags/*.svg
```

The root package stays `micmic` (lib + bin) so packaging, CI and the install scripts keep working.

## SOLID in this code base

- **One job per module.** Split the large files by responsibility: supervisor out of `main.rs`; `doctor.rs` into recording, planning, applying, AI prompt and terminal flow; setup rules out of the terminal wizard.
- **The core never prints or reads keys.** It returns data and errors; the CLI and the app present them.
- **Depend on traits at the edges**, each with a fake for tests:
  - `Audio`: list devices, record mic inputs, play a clip to headphones.
  - `System`: OS kind, driver present / install, microphone permission, login item, open settings, restart.
  - `Runner`: start, stop, status of the background feed.
  The real implementations wrap the existing modules; the simulator (`MICMIC_SIM`) keeps working underneath.
- **Errors are a type**: `AppError { code: String, detail: String }`, where `code` is one from `errors.json` or `E_OTHER`.
- Audio callbacks still never allocate, lock or block.
- Behaviour of the existing commands stays unless a spec says otherwise; existing tests move with their code.

## Use cases (core `app` module)

`Session` (home draft, save, discard, mute, hear), `Sound` (layer settings, spectrum), `Profiles`, `Mix`, `Setup` (steps, resume, checks, installs), `Tuning` (state machine over the recorder, no keys), `Diagnose` (check), `Prefs` (language, headphones, login, adaptive; stored in `app.json` next to config.json).

## Command contract (UI to core)

Tauri `invoke(name, args)`; JSON, snake_case. Every command returns its value or `{code, detail}`. The UI keeps no business state: it renders what `state` returns and polls it every 100 ms while visible (500 ms when hidden).

```
State {
  os: "macos"|"windows"|"linux", version,
  language, languages: [{code, name, flag}], language_auto: bool,
  setup: { done: bool, step: "language"|"system"|"driver"|"permission"|"mic"|"tune"|"login"|"done" },
  air: "on"|"off"|"waiting", problem: null | {code, detail}, muted: bool,
  mics: [{name, present, in_mix, level_db, peak_db, gain_db, delay_ms}],
  mic: "auto" | "mix" | <name>, active_mic: name|null, mix_name,
  profiles: [{id, name, note, kind: "raw"|"builtin"|"user"|"adaptive", best_fit}], profile: id,
  outputs: [name], output, headphones: [name], phones: name|null,
  hear: bool, dirty: bool, level_db, login: bool, adaptive: bool
}
```

| Command | Args | Returns |
|---|---|---|
| `state` | | State |
| `select_mic` / `select_profile` / `select_output` / `select_phones` | `{value}` | State (draft) |
| `set_mute` / `set_hear` | `{on}` | State (applies at once) |
| `save` / `discard` | | State |
| `mix_set` | `{name, mics:[{name,in_mix,gain_db,delay_ms}]}` | State (draft) |
| `sound_get` | `{layer}` layer = "mix" or mic name | `{settings, bands:[{hz,db}], ghost:[f32;24]}` |
| `sound_set` | `{layer, settings}` | same |
| `sound_reset` | `{layer}` | same |
| `spectrum` | | `[f32;24]` 0..1, live |
| `profile_new` | `{name, from: "current"|"flat"|id}` | State |
| `profile_save` | `{name}` | State |
| `profile_import` | `{json}` | State |
| `profile_export` | | `{filename, json}` |
| `setup_check` | | `{items:[{id, status:"ok"|"todo"|"bad"|"wait", title, note}]}` |
| `setup_goto` | `{step}` | State |
| `driver_install` / `driver_page` / `permission_request` / `open_sound_settings` / `restart_computer` / `stop_other` / `config_reset` / `config_open` / `show_log` | | null |
| `login_set` / `adaptive_set` | `{on}` | State |
| `setup_finish` | | `{heard: bool}` |
| `set_language` | `{code}` or `{code: null}` | State |
| `check` | | `{problems:[{title, note, action: command|null, action_label}], fine:[{title, note}]}` |
| `tune_start` | | Tune |
| `tune_state` | | Tune |
| `tune_room` / `tune_line` | `{index}` for line | Tune (returns at once; progress through `tune_state`) |
| `tune_continue` | | Tune (accept a take despite issues) |
| `tune_extra` | `{picked:[usize]}` | Tune |
| `tune_analyse` | | Tune |
| `tune_play` | `{which}` | null |
| `tune_apply` | `{which}` | Tune |
| `tune_name` / `tune_undo` / `tune_cancel` | `{name}` for name | Tune or State |
| `ai_prompt` | | `{text}` |
| `ai_read` | `{text}` | `{kind:"commands"|"profile", read: usize, changes:[{label, now, suggested}]}` |

```
Tune {
  phase: "level"|"room"|"lines"|"takecheck"|"extra"|"measuring"|"findings"|"proposal"|"applied",
  level: {db, peak, verdict: "low"|"good"|"loud"},
  room: {recording, seconds_left},
  lines: [{text, hint, status: "todo"|"recording"|"done", seconds, db, problem}], current,
  issues: [{mark: "todo"|"info", title, note, value}],
  extra: [{title, why, on}],
  progress: [{title, status, note}],
  stats: {pitch_hz, snr_db, level_db, peak_db}, findings: [{tag: "OK"|"INFO"|"FIX", text}],
  options: [{id: "keep"|"gentle"|"normal"|"strong"|"ai", title, note}], picked,
  fixes: [{text, effect}], score_before, score_after, start_from, curve_now: [f32], curve_proposed: [f32]
}
```

## Frontend rules

- Screens are copied from `docs/gui/design/` markup and classes; do not restyle. Static numbers and names become state.
- Router: `#/screen`. A `problem` code on Home shows that error's card; a command failing with a code during setup or tuning shows that error screen, with buttons from `errors.json`.
- `js/bridge.js` is the only file that knows Tauri (`window.__TAURI__.core.invoke`). Without Tauri it answers from `js/mock.js`, so every screen can be opened and screenshotted in a plain browser (`index.html?screen=Main&theme=light&lang=de`).
- No `innerHTML` with device, profile or pasted text: build nodes or escape.
- Strict Content Security Policy: self only.
- Tray (F12) is native: a Tauri menu with status, mute, profiles, open, quit.
