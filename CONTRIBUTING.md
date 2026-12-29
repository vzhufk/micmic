# Contributing

Thanks for helping. micmic is a small Rust project; keep it that way.

## Before you open a PR
```
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```
CI runs the same on Linux, macOS and Windows (and with `-p micmic-app` for the desktop app), and also checks the oldest supported Rust (1.88), dependency licences and advisories (`cargo deny check`) and the shell scripts (`shellcheck`).

If you add, remove or replace a dependency, run `scripts/third-party-notices.sh` and commit `THIRD-PARTY-NOTICES`; CI fails when it is out of date (this includes Dependabot updates that change a crate or a licence text).

## Rules of the road
- **Audio callbacks must not allocate, lock or block.** Anything new in `Mixer::block` or the input callbacks needs to respect that. If you cannot avoid it, say why in the PR.
- DSP code lives in `src/dsp/` and must have a unit test that runs without audio hardware.
- No hard-coded device names, paths or personal data in code, docs or tests.
- Changes to behaviour you can hear need a note in the PR on how you checked them (device, OS, what you listened for).
- Keep dependencies few. Say what a new crate buys us.

## Reporting bugs
Include OS, `micmic devices` output, the command you ran, and what you heard or saw. Audio problems are very device specific.

## Licence
By contributing you agree your work is dual licensed under MIT or Apache-2.0, like the rest of the project.
