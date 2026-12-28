# Design audit: desktop window screens

**Status:** every finding below was addressed in one pass (hardening, then meter zones by shape, control edges, type size, focus ring, light theme). Item 5 was a false positive: the name field already had a focus ring. Flag images on Windows are left to the app build. Scores are from before the fixes.

Scope: the design screens on the canvas (static HTML), not the Rust app. No formal accessibility target.

| # | Dimension | Score (0-4) | Key finding |
|---|-----------|-------------|-------------|
| 1 | Accessibility | 2 | Equaliser points cannot be used from the keyboard |
| 2 | Performance | 4 | No downloads; static screens |
| 3 | Theming | 3 | Tokens used throughout; dark theme only |
| 4 | Responsive | 3 | No sideways overflow at 1120 or 720 wide; touch not tested |
| 5 | Implementation integrity | 3 | Coherent system; small heading inconsistencies |
| | **Total** | **15/20** | **Good** |

## Integrity verdict

Pass. The detector reported two rules:

- `overused-font` (128): Inter and Space Grotesk. The fonts are an accepted choice.
- `cramped-padding` (69): 63 are the screen's bottom edge, where the button bar has its own 16 px inset (false positive). 6 are rows touching their divider line, too minor to act on.

## Findings

**P1**

1. Equaliser points are drawn circles with no keyboard or screen reader access (Edit profile). `docs/UI.md` says everything works from the keyboard. Make each point a focusable slider with arrow keys and a spoken value. `/impeccable harden`
2. Fixed: fonts came from Google Fonts although micmic has no network code. Screens now use local fallback lists (Style board); nothing is downloaded.

**P2**

3. Level meter zones (low, good, too loud) differ by colour only. `docs/UI.md` rules that out. The words were removed on request, so add a shape or pattern difference instead. `/impeccable clarify`
4. Recording, measuring, "Applied" and the level verdict are not announced to screen readers. Only error cards use `role="alert"`. `/impeccable harden`
5. The mixed mic name field has no focus ring (`.title input{outline:0}`). `/impeccable polish`
6. Secondary button and card borders are 1.1 to 1.4:1 against their background, so their edges are hard to see. `/impeccable colorize`
7. Home and "Home, no microphone" have no `h1`; six failure screens have two. `/impeccable harden`
8. Translation: label columns have fixed widths (130 to 200 px) and no screen has been tried with long German or Ukrainian text. Flag emojis do not draw on Windows. `/impeccable harden`

10. No `forced-colors` rules (Windows high contrast). Meter segments, radio dots and toggle knobs are drawn with background colours, which that mode replaces, so they may vanish. Found in code, not rendered. `/impeccable harden`

**P3**

9. Meter scale numbers are 10 px. `/impeccable typeset`
11. No light theme; the window stays dark whatever the system says. A choice to make, not a defect. `/impeccable colorize`

## Working well

- All text colours pass 4.5:1 (lowest 4.7:1).
- Every control has an accessible name.
- Every animation stops under reduced motion (confetti is hidden).
- One button bar, same place on every step screen.
- Targets are at least 24 px; almost all are 44 px (row radios 41, re-record 32).

## Recommended order

1. `/impeccable harden`: items 1, 4, 7, 8, 10
2. `/impeccable clarify`: item 3
3. `/impeccable colorize`: item 6
4. `/impeccable polish`: items 5, 9
