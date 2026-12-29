# Decisions for the unattended build run

## The plan

1. One pass over every pending design finding (`audit.md`), plus a light theme. No review loop. Update the canvas, then freeze the design.
2. Turn the frozen design into specs: feature set, requirements, design, tasks (`docs/gui/spec/`). The design screens are the blueprint; stay as close to their look and behaviour as possible.
3. Refactor the backend (SOLID, idiomatic Rust).
4. Build the desktop app.
5. Terminal side last.

## Owner answers

| Question | Answer |
|---|---|
| UI | Tauri 2 window (this replaces the earlier mention of Ratatui) |
| Frontend | Plain HTML, CSS and JavaScript. No Node, no build step |
| Scope | Every designed feature; terminal support comes last |
| Terminal | CLI commands only, no new terminal UI |
| Compatibility | Commands and file formats may change, with migration where easy |
| Git | New branch, local commits. No push, no PR, no release |
| Hardware | Simulator only: no real mic, no playback, no driver install, no login item |
| Agents | Subagents, in parallel, separate worktrees for independent tasks |
| Open choices | Decide, log here, continue |
| Dependencies | Few, each with a written reason. `tauri-cli` may be installed |
| Design edits | Apply without review and update the canvas; add a light theme that follows the system |

## Decided during the run

| Choice | Why |
|---|---|
| `CLAUDE.md`'s "no graphical UI" rule is updated as part of this run | The owner asked for a window |
| Time box | 4 hours. Core screens first; whatever does not fit stays listed in tasks |
| `micmic run` in a terminal prints lines and a live level line; "Hear myself" (`h`) went with the panel | CLI commands only; `micmic run --out` headphones does the same |
| `adaptive` keeps printing from the library | Its printers use private state; moving them was not cheap |
| `docs/UI.md` removed | It described only the removed screens |
| The window draws the pages at 80% | The owner found the design's sizes too big |
| Speakers can be picked for listening, with a warning; never by default | The owner's choice; the output callers get stays a virtual cable |
| Muted on Home is one line without a button; the header logo has no padding | Unmute is already under the mic; the logo lines up with the content |
