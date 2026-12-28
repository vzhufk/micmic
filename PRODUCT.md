# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Users

Two groups, served equally:

- People on work calls, with no interest in audio tools, who want to sound clear and set it up once.
- Developers and power users who tune settings and use the terminal.

## Product Purpose

micmic reads one or more microphones, picks the clearest (or overlays them), levels and cleans the voice, and writes it to a virtual mic that call apps select. It exists so callers can hear the user clearly. Success is "set up once, forget": install, pick a mic, and it keeps working after restarts.

## Positioning

It records the user once, measures the voice and proposes a tested fix, all on the user's computer. It runs on macOS, Windows and Linux, is open source (MIT or Apache-2.0) and has no network code.

## Operating Context

Runs in the background during calls. The user picks the virtual mic (MicMic) in the call app. Today everything is driven from a terminal; a desktop window is being designed and is not built yet. When the window exists it is the primary interface and the command line stays.

## Capabilities and Constraints

- Up to 8 microphones; automatic choice of the clearest, or a mix with gain and delay per mic.
- Guided tuning: level check, recording, measurement, tested proposal, listen, apply or undo, optional prompt for the user's own AI assistant.
- Profiles (built-in and the user's), noise cancelling, equaliser, auto level, compressor, de-esser.
- Needs a virtual audio driver: BlackHole (macOS), VB-Cable (Windows), pactl (Linux).
- Product code is Rust only.
- Planned for the window: interface languages (English, Ukrainian, Romanian and other major European ones), preselected from the system language. Not implemented.
- Undecided: the toolkit for the desktop window.

## Brand Commitments

- Name: micmic. The virtual mic is called MicMic.
- Plain, direct wording; errors say how to recover.
- The Amber colour scheme has been chosen for the desktop window.

## Evidence on Hand

README, `docs/`, the built-in presets in `presets/`, logo in `assets/`. No testimonials, user numbers or benchmarks exist; do not invent any.

## Product Principles

- Set up once, then stay out of the way.
- Every failure says what happened and offers a way forward.
- Nothing changes for callers until the user applies it.
- Audio stays on the user's computer.
- Simple for the first-timer without taking control from the power user.

## Accessibility & Inclusion

No formal standard is targeted. Existing commitments in `docs/UI.md`: everything works from the keyboard, and nothing is told by colour alone.
