# The terminal interface

## Rules
- **One picture of the path.** you → micmic → call app. A broken arrow (`─x─`) means nothing gets through.
- **Arrows, Enter and Esc do everything.** Letters are shortcuts: they are dead on Cyrillic, Arabic, Greek or Hebrew layouts. `›` marks the highlight.
- **Plain mode** (`--plain`, `MICMIC_PLAIN`): numbered menus and lines instead of screens, for screen readers.
- **Short windows:** the header and blank lines go; a box that still does not fit scrolls with ↑/↓.
- **Never colour alone.** State has a word or a mark (`●`/`○`, `✓`/`!`/`✗`, `good`/`quiet`/`too loud`, `──>`/`─x─`).
- **The terminal's own colours.** Only its named green, yellow, red and cyan, never a background, so light and dark themes both work. `NO_COLOR` drops them.
- **One shape.** Header, one card, buttons, message, keys. Home adds the settings between card and buttons.
- **Small windows drop decoration first:** blank lines, headings, boxes, then the picture. The state, the microphone to pick and the keys stay.
- **Plain words.** "Tune my voice", not "doctor"; "Callers hear you", not "feeding".

Colours, not visible below: the brand and the highlight mark are cyan; the home card's border and state line are green, yellow or red with the state; meters likewise.

To print these screens again: `cargo test --bin micmic gallery -- --ignored --nocapture`.

## Before and after (80x24)
"Before" is the built program on the simulated computer, "after" the same screen drawn into a test backend with sample data, so names differ.

### Home

Before

```text
┌ micmic ──────────────────────────────────────────────────────────────────────┐
│ ● Live in the background (2 s) · starts at login                             │
│ Callers hear  Sim Mic A  ▮▮▮▮▮▮▯▯▯▯  -23 dBFS                                │
│               ->  your own settings  ->  BlackHole Sim                       │
│               In Teams, Zoom or Discord pick the microphone "BlackHole Sim". │
└──────────────────────────────────────────────────────────────────────────────┘
┌ Settings ────────────────────────────────────────────────────────────────────┐
│ > Profile   Your own settings (no profile)                                   │
│   Mic       Automatic (the clearest of your mics)                            │
│   Output    Automatic: BlackHole Sim (virtual mic)                           │
│   At login  On                                                               │
└──────────────────────────────────────────────────────────────────────────────┘
  What callers hear. * fits your voice (t tunes and finds out).









Done, pick "BlackHole Sim" as the microphone in your call app.
↑/↓ move  Enter change  s save & run  t tune  h hear  ? help  q quit
```

After

```text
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

  Save & run s    Tune my voice t    Listen h    Mute m
  Stop x    Check c    Setup w    Help ?    Quit q

 ↑/↓ move  ←/→ buttons  Enter choose  Esc quit  ? help
```

### Setup: your mic

Before

```text
┌ micmic setup 2/4: Your mic ──────────────────────────────────────────────────┐
│ Talk as you do on calls; the bars move.                                      │
│                                                                              │
│ > Automatic (recommended)                                                    │
│   Sim Mic A                          ▮▮▮▮▮▮▯▯▯▯  -23 dBFS                    │
│   Sim Mic B                          ▮▮▮▮▮▮▯▯▯▯  -23 dBFS                    │
│                                                                              │
│ Bars stay empty? Check the mic is not muted and this terminal may use it.    │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
└──────────────────────────────────────────────────────────────────────────────┘
↑/↓ choose  Enter next  Esc leave setup
```

After

```text
 ((•)) micmic  your voice, clearer on every call                          setup
╭ Step 2 of 4: Your mic ───────────────────────────────────────────────────────╮
│ ✓ Virtual mic ─ ● Your mic ─ ○ Your voice ─ ○ Start at login                 │
│                                                                              │
│ Talk as you do on calls. Pick the mic whose bar moves with you.              │
│                                                                              │
│   Automatic (recommended)                                                    │
│ › USB Mic                        ████████████░░░░░░░░ good                   │
│   Built-in Microphone            ████░░░░░░░░░░░░░░░░ quiet                  │
│                                                                              │
│ Bars stay empty? Check the mic is not muted and this terminal may use it.    │
╰──────────────────────────────────────────────────────────────────────────────╯











 ↑/↓ choose  Enter next  Esc leave setup
```

### Setup: your voice

Before

```text
┌ micmic setup 3/4: Tune your voice ───────────────────────────────────────────┐
│ micmic can record you once (a few minutes), measure your voice and propose   │
│ the best settings. You can also do it later with t.                          │
│                                                                              │
│ Recommended.                                                                 │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
└──────────────────────────────────────────────────────────────────────────────┘
Enter tune now  s skip  Esc leave setup
```

After

```text
 ((•)) micmic  your voice, clearer on every call                          setup
╭ Step 3 of 4: Your voice ─────────────────────────────────────────────────────╮
│ ✓ Virtual mic ─ ✓ Your mic ─ ● Your voice ─ ○ Start at login                 │
│                                                                              │
│ Make your voice sound its best? micmic records a few short lines, measures   │
│ your voice and suggests settings. It takes a few minutes and needs a quiet   │
│ room.                                                                        │
│                                                                              │
│ Recommended. Not now? Skip it: Tune my voice is on the home screen.          │
╰──────────────────────────────────────────────────────────────────────────────╯

› Tune now    Skip for now s











 ←/→ choose  Enter press  s skip  Esc leave setup
```

### Check

Before

```text
┌ micmic check ────────────────────────────────────────────────────────────────┐
│ ok    Virtual mic   BlackHole Sim                                            │
│ ok    Mic           2 connected                                              │
│ ok    Login item    starts at login                                          │
│ ok    Running       pick "BlackHole Sim" in your call app                    │
│ note Sound gaps gaps: 1, skips: 0 since start Fix: if you hear them, close   │
│ heavy apps, then `micmic stop` and `micmic start`                            │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
│                                                                              │
└──────────────────────────────────────────────────────────────────────────────┘
any key back
```

After

```text
 ((•)) micmic  your voice, clearer on every call                          check
╭ micmic check ────────────────────────────────────────────────────────────────╮
│ 1 thing needs fixing.                                                        │
│                                                                              │
│ ✓ ok    Virtual mic   BlackHole 2ch                                          │
│ ✓ ok    Mic           2 connected                                            │
│ ! note  Login item    does not start at login                                │
│         Fix: micmic autostart on                                             │
│ ✗ FAIL  Running       not running                                            │
│         Fix: micmic start                                                    │
╰──────────────────────────────────────────────────────────────────────────────╯

› Back










 any key back
```

### Help

Before

```text
┌ micmic ──────────────────────────────────────────────────────────────────────┐
│ ● Live in the background (2 s) · starts at login                             │
│ Callers hear  Sim Mic A  ▮▮▮▮▮▮▯▯▯▯  -24 dBFS                                │
│               ->  your own settings  ->  BlackHole Sim                       │
│               In Teams, Zoom or Discord pick the microphone "BlackHole Sim". │
└─────────┌ Keys ────────────────────────────────────────────────────┐─────────┘
┌ Settings│ ↑/↓  choose a setting                                    │─────────┐
│ > Profil│ Enter  change it                                         │         │
│   Mic   │ s  save and run in the background                        │         │
│   Output│ t  tune my voice (the doctor)                            │         │
│   At log│ h  hear it on headphones before saving                   │         │
└─────────│ x  stop micmic                                           │─────────┘
  What cal│ c  check that everything is in place                     │
          │ w  setup again, step by step                             │
          │ q  quit (micmic keeps running)                           │
          │                                                          │
          │ Any key closes this.                                     │
          └──────────────────────────────────────────────────────────┘




Done, pick "BlackHole Sim" as the microphone in your call app.
↑/↓ move  Enter change  s save & run  t tune  h hear  ? help  q quit
```

After

```text
 ((•)) micmic  your voice, clearer on every call
╭ Keys ────────────────────────────────────────────────────────────────────────╮
│ Arrows move, Enter chooses, Esc goes back.                                   │
│ Every button also has a letter:                                              │
│                                                                              │
│ s  save and run in the background                                            │
│ t  tune my voice: record, measure, improve                                   │
│ h  listen on headphones before saving                                        │
│ m  mute or unmute (callers hear silence)                                     │
│ x  stop micmic                                                               │
│ c  check that everything is in place                                         │
│ w  setup again, step by step                                                 │
│ q  quit (micmic keeps running)                                               │
│                                                                              │
│ Any key closes this.                                                         │
╰──────────────────────────────────────────────────────────────────────────────╯
```

### Run panel

Before

```text
micmic run                                ● Feeding the virtual mic   (q stops)

Callers hear  Sim Mic A  ▮▮▮▮▮▮▯▯▯▯  -23 dBFS
              ->  your own settings  ->  BlackHole Sim
              In Teams, Zoom or Discord pick the microphone "BlackHole Sim".

  Profile   your own settings   on the mixed mic
  Mic       automatic, Sim Mic A in use
  Output    BlackHole Sim
  Levels    in ▮▮▮▮▮▮▯▯▯▯  -23 dBFS  (35 dB above noise)   out ▮▮▮▮▮▮▯▯▯▯  -24 d

n/p profile  1-9 pick  0 as at start  Enter bypass  i mic  o output  l list
q quit
Mics: Sim Mic A, Sim Mic B
Output: BlackHole Sim (pick it as the microphone in call apps)
```

After

```text
 ((•)) micmic  your voice, clearer on every call      ● Feeding the virtual mic
╭ micmic run ──────────────────────────────────────────────────────────────────╮
│ ╭ you ────╮     ╭ micmic ─────────╮     ╭ call app ─────╮                    │
│ │ USB Mic │ ──> │ Clear for calls │ ──> │ BlackHole 2ch │                    │
│ ╰─────────╯     ╰─────────────────╯     ╰───────────────╯                    │
│ Callers hear you. In your call app pick the microphone "BlackHole 2ch".      │
│                                                                              │
│ Your mic   ████████████████████░░░░░░░░░░░░  good      -23 dB                │
│ Going out  ██████████████████████░░░░░░░░░░  good      -18 dB                │
│ Your voice is 35 dB above the room noise.                                    │
│                                                                              │
│ Profile  Clear for calls *   on the mixed mic                                │
│ Mic      automatic, USB Mic in use                                           │
│ Output   BlackHole 2ch                                                       │
╰──────────────────────────────────────────────────────────────────────────────╯

  Prev p    Next n  › Raw mic b    Next mic i    Output o    List l    Stop q
 Profile 3/15: Clear for calls





 ←/→ button  Enter press  ↑/↓ profile  1-9 pick  0 as at start  q quit
```

## Final screens

### Home, live

100x30

```text
 ((•)) micmic  your voice, clearer on every call                                             v1.2.0

╭──────────────────────────────────────────────────────────────────────────────────────────────────╮
│ ● Live in the background (2 h 5 min) · starts at login                                           │
│                                                                                                  │
│ ╭ you ────╮     ╭ micmic ─╮     ╭ call app ─────╮                                                │
│ │ USB Mic │ ──> │ Neutral │ ──> │ BlackHole 2ch │                                                │
│ ╰─────────╯     ╰─────────╯     ╰───────────────╯                                                │
│                                                                                                  │
│ Your mic  ████████████████████░░░░░░░░░░░░  good      -23 dB                                     │
│ Callers hear you. In your call app pick the microphone "BlackHole 2ch".                          │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
 Settings
 › Profile    Neutral (built-in)
   Mic        Automatic (the clearest mic)
   Output     Automatic (BlackHole 2ch)
   At login   On
   Light touch: low cut, gentle expander and compressor, no tone change. A clean starting point.

  Save & run s    Tune my voice t    Listen h    Mute m
  Stop x    Check c    Setup w    Help ?    Quit q








 ↑/↓ move  ←/→ buttons  Enter choose  Esc quit  ? help
```

80x24

```text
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

  Save & run s    Tune my voice t    Listen h    Mute m
  Stop x    Check c    Setup w    Help ?    Quit q

 ↑/↓ move  ←/→ buttons  Enter choose  Esc quit  ? help
```

50x20

```text
 ((•)) micmic                              v1.2.0
╭────────────────────────────────────────────────╮
│ ● Live in the background (2 h 5 min)           │
│ starts at login                                │
│ USB Mic ──> Neutral ──> BlackHole 2ch          │
│ Your mic  ███████████░░░░░░░  good      -23 dB │
│ Callers hear you. In your call app pick the    │
│ microphone "BlackHole 2ch".                    │
╰────────────────────────────────────────────────╯
 Settings
 › Profile    Neutral (built-in)
   Mic        Automatic (the clearest mic)
   Output     Automatic (BlackHole 2ch)
   At login   On

  Save & run s    Tune my voice t    Listen h
  Mute m    Stop x    Check c    Setup w
  Help ?    Quit q
 ↑/↓ move  ←/→ buttons  Enter choose  Esc quit
 ? help
```

### Home, not running, unsaved, a button highlighted

100x30

```text
 ((•)) micmic  your voice, clearer on every call                                             v1.2.0

╭──────────────────────────────────────────────────────────────────────────────────────────────────╮
│ ○ Not running · does not start at login                                                          │
│                                                                                                  │
│ ╭ you ────╮     ╭ micmic ─╮     ╭ call app ─────╮                                                │
│ │ USB Mic │ ─x─ │ Neutral │ ─x─ │ BlackHole 2ch │                                                │
│ ╰─────────╯     ╰─────────╯     ╰───────────────╯                                                │
│                                                                                                  │
│ Callers hear nothing from micmic: it is not running. Save & run starts it.                       │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
 Settings
   Profile    Neutral (built-in)
   Mic        USB Mic
   Output     Automatic (BlackHole 2ch)
   At login   Off

› Save & run s    Tune my voice t    Listen h    Mute m
  Stop x    Check c    Setup w    Help ?    Quit q









 ● Unsaved changes: Save & run (s) gives them to your callers.
 ↑/↓ move  ←/→ buttons  Enter choose  Esc quit  ? help
```

80x24

```text
 ((•)) micmic  your voice, clearer on every call                         v1.2.0

╭──────────────────────────────────────────────────────────────────────────────╮
│ ○ Not running · does not start at login                                      │
│                                                                              │
│ ╭ you ────╮     ╭ micmic ─╮     ╭ call app ─────╮                            │
│ │ USB Mic │ ─x─ │ Neutral │ ─x─ │ BlackHole 2ch │                            │
│ ╰─────────╯     ╰─────────╯     ╰───────────────╯                            │
│                                                                              │
│ Callers hear nothing from micmic: it is not running. Save & run starts it.   │
╰──────────────────────────────────────────────────────────────────────────────╯
 Settings
   Profile    Neutral (built-in)
   Mic        USB Mic
   Output     Automatic (BlackHole 2ch)
   At login   Off

› Save & run s    Tune my voice t    Listen h    Mute m
  Stop x    Check c    Setup w    Help ?    Quit q



 ● Unsaved changes: Save & run (s) gives them to your callers.
 ↑/↓ move  ←/→ buttons  Enter choose  Esc quit  ? help
```

50x20

```text
 ((•)) micmic                              v1.2.0
╭────────────────────────────────────────────────╮
│ ○ Not running · does not start at login        │
│ USB Mic ─x─ Neutral ─x─ BlackHole 2ch          │
│ Callers hear nothing from micmic: it is not    │
│ running. Save & run starts it.                 │
╰────────────────────────────────────────────────╯
 Settings
   Profile    Neutral (built-in)
   Mic        USB Mic
   Output     Automatic (BlackHole 2ch)
   At login   Off

› Save & run s    Tune my voice t    Listen h
  Mute m    Stop x    Check c    Setup w
  Help ?    Quit q
 ● Unsaved changes: Save & run (s) gives them to
 your callers.
 ↑/↓ move  ←/→ buttons  Enter choose  Esc quit
 ? help
```

### Help

100x30

```text
 ((•)) micmic  your voice, clearer on every call
╭ Keys ────────────────────────────────────────────────────────────────────────────────────────────╮
│ Arrows move, Enter chooses, Esc goes back.                                                       │
│ Every button also has a letter:                                                                  │
│                                                                                                  │
│ s  save and run in the background                                                                │
│ t  tune my voice: record, measure, improve                                                       │
│ h  listen on headphones before saving                                                            │
│ m  mute or unmute (callers hear silence)                                                         │
│ x  stop micmic                                                                                   │
│ c  check that everything is in place                                                             │
│ w  setup again, step by step                                                                     │
│ q  quit (micmic keeps running)                                                                   │
│                                                                                                  │
│ Any key closes this.                                                                             │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
```

80x24

```text
 ((•)) micmic  your voice, clearer on every call
╭ Keys ────────────────────────────────────────────────────────────────────────╮
│ Arrows move, Enter chooses, Esc goes back.                                   │
│ Every button also has a letter:                                              │
│                                                                              │
│ s  save and run in the background                                            │
│ t  tune my voice: record, measure, improve                                   │
│ h  listen on headphones before saving                                        │
│ m  mute or unmute (callers hear silence)                                     │
│ x  stop micmic                                                               │
│ c  check that everything is in place                                         │
│ w  setup again, step by step                                                 │
│ q  quit (micmic keeps running)                                               │
│                                                                              │
│ Any key closes this.                                                         │
╰──────────────────────────────────────────────────────────────────────────────╯
```

50x20

```text
 ((•)) micmic
╭ Keys ──────────────────────────────────────────╮
│ Arrows move, Enter chooses, Esc goes back.     │
│ Every button also has a letter:                │
│                                                │
│ s  save and run in the background              │
│ t  tune my voice: record, measure, improve     │
│ h  listen on headphones before saving          │
│ m  mute or unmute (callers hear silence)       │
│ x  stop micmic                                 │
│ c  check that everything is in place           │
│ w  setup again, step by step                   │
│ q  quit (micmic keeps running)                 │
│                                                │
│ Any key closes this.                           │
╰────────────────────────────────────────────────╯
```

### Setup 1: no virtual mic

100x30

```text
 ((•)) micmic  your voice, clearer on every call                                              setup
╭ Step 1 of 4: Virtual mic ────────────────────────────────────────────────────────────────────────╮
│ ● Virtual mic ─ ○ Your mic ─ ○ Your voice ─ ○ Start at login                                     │
│                                                                                                  │
│ No virtual microphone is installed yet. Call apps need one to pick, so micmic has somewhere to   │
│ send your voice. Fix:                                                                            │
│                                                                                                  │
│ brew install --cask blackhole-2ch                                                                │
│                                                                                                  │
│ ╭ you ─────╮     ╭ micmic ───╮     ╭ call app ───╮                                               │
│ │ your mic │ ─x─ │ cleans it │ ─x─ │ virtual mic │                                               │
│ ╰──────────╯     ╰───────────╯     ╰─────────────╯                                               │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯

› Check again    Leave setup














 ←/→ choose  Enter press  Esc leave setup
```

80x24

```text
 ((•)) micmic  your voice, clearer on every call                          setup
╭ Step 1 of 4: Virtual mic ────────────────────────────────────────────────────╮
│ ● Virtual mic ─ ○ Your mic ─ ○ Your voice ─ ○ Start at login                 │
│                                                                              │
│ No virtual microphone is installed yet. Call apps need one to pick, so       │
│ micmic has somewhere to send your voice. Fix:                                │
│                                                                              │
│ brew install --cask blackhole-2ch                                            │
│                                                                              │
│ ╭ you ─────╮     ╭ micmic ───╮     ╭ call app ───╮                           │
│ │ your mic │ ─x─ │ cleans it │ ─x─ │ virtual mic │                           │
│ ╰──────────╯     ╰───────────╯     ╰─────────────╯                           │
╰──────────────────────────────────────────────────────────────────────────────╯

› Check again    Leave setup








 ←/→ choose  Enter press  Esc leave setup
```

50x20

```text
 ((•)) micmic                               setup
╭ Step 1 of 4: Virtual mic ──────────────────────╮
│ ● Virtual mic ─ ○ ─ ○ ─ ○                      │
│                                                │
│ No virtual microphone is installed yet. Call   │
│ apps need one to pick, so micmic has somewhere │
│ to send your voice. Fix:                       │
│                                                │
│ brew install --cask blackhole-2ch              │
│                                                │
│ your mic ─x─ cleans it ─x─ virtual mic         │
╰────────────────────────────────────────────────╯

› Check again    Leave setup





 ←/→ choose  Enter press  Esc leave setup
```

### Setup 2: your mic

100x30

```text
 ((•)) micmic  your voice, clearer on every call                                              setup
╭ Step 2 of 4: Your mic ───────────────────────────────────────────────────────────────────────────╮
│ ✓ Virtual mic ─ ● Your mic ─ ○ Your voice ─ ○ Start at login                                     │
│                                                                                                  │
│ Talk as you do on calls. Pick the mic whose bar moves with you.                                  │
│                                                                                                  │
│   Automatic (recommended)                                                                        │
│ › USB Mic                        ████████████░░░░░░░░ good                                       │
│   Built-in Microphone            ████░░░░░░░░░░░░░░░░ quiet                                      │
│                                                                                                  │
│ Bars stay empty? Check the mic is not muted and this terminal may use it.                        │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯

















 ↑/↓ choose  Enter next  Esc leave setup
```

80x24

```text
 ((•)) micmic  your voice, clearer on every call                          setup
╭ Step 2 of 4: Your mic ───────────────────────────────────────────────────────╮
│ ✓ Virtual mic ─ ● Your mic ─ ○ Your voice ─ ○ Start at login                 │
│                                                                              │
│ Talk as you do on calls. Pick the mic whose bar moves with you.              │
│                                                                              │
│   Automatic (recommended)                                                    │
│ › USB Mic                        ████████████░░░░░░░░ good                   │
│   Built-in Microphone            ████░░░░░░░░░░░░░░░░ quiet                  │
│                                                                              │
│ Bars stay empty? Check the mic is not muted and this terminal may use it.    │
╰──────────────────────────────────────────────────────────────────────────────╯











 ↑/↓ choose  Enter next  Esc leave setup
```

50x20

```text
 ((•)) micmic                               setup
╭ Step 2 of 4: Your mic ─────────────────────────╮
│ ✓ ─ ● Your mic ─ ○ ─ ○                         │
│                                                │
│ Talk as you do on calls. Pick the mic whose    │
│ bar moves with you.                            │
│                                                │
│   Automatic (recommended)                      │
│ › USB Mic                  ██████░░░░ good     │
│   Built-in Microphone      ██░░░░░░░░ quiet    │
│                                                │
│ Bars stay empty? Check the mic is not muted    │
│ and this terminal may use it.                  │
╰────────────────────────────────────────────────╯





 ↑/↓ choose  Enter next  Esc leave setup
```

### Setup 3: your voice

100x30

```text
 ((•)) micmic  your voice, clearer on every call                                              setup
╭ Step 3 of 4: Your voice ─────────────────────────────────────────────────────────────────────────╮
│ ✓ Virtual mic ─ ✓ Your mic ─ ● Your voice ─ ○ Start at login                                     │
│                                                                                                  │
│ Make your voice sound its best? micmic records a few short lines, measures your voice and        │
│ suggests settings. It takes a few minutes and needs a quiet room.                                │
│                                                                                                  │
│ Recommended. Not now? Skip it: Tune my voice is on the home screen.                              │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯

› Tune now    Skip for now s


















 ←/→ choose  Enter press  s skip  Esc leave setup
```

80x24

```text
 ((•)) micmic  your voice, clearer on every call                          setup
╭ Step 3 of 4: Your voice ─────────────────────────────────────────────────────╮
│ ✓ Virtual mic ─ ✓ Your mic ─ ● Your voice ─ ○ Start at login                 │
│                                                                              │
│ Make your voice sound its best? micmic records a few short lines, measures   │
│ your voice and suggests settings. It takes a few minutes and needs a quiet   │
│ room.                                                                        │
│                                                                              │
│ Recommended. Not now? Skip it: Tune my voice is on the home screen.          │
╰──────────────────────────────────────────────────────────────────────────────╯

› Tune now    Skip for now s











 ←/→ choose  Enter press  s skip  Esc leave setup
```

50x20

```text
 ((•)) micmic                               setup
╭ Step 3 of 4: Your voice ───────────────────────╮
│ ✓ ─ ✓ ─ ● Your voice ─ ○                       │
│                                                │
│ Make your voice sound its best? micmic records │
│ a few short lines, measures your voice and     │
│ suggests settings. It takes a few minutes and  │
│ needs a quiet room.                            │
│                                                │
│ Recommended. Not now? Skip it: Tune my voice   │
│ is on the home screen.                         │
╰────────────────────────────────────────────────╯

› Tune now    Skip for now s





 ←/→ choose  Enter press  s skip  Esc leave setup
```

### Setup 4: start at login

100x30

```text
 ((•)) micmic  your voice, clearer on every call                                              setup
╭ Step 4 of 4: Start at login ─────────────────────────────────────────────────────────────────────╮
│ ✓ Virtual mic ─ ✓ Your mic ─ ✓ Your voice ─ ● Start at login                                     │
│                                                                                                  │
│ Start micmic by itself every time you log in? Then you set it up once and forget it.             │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯

› Yes, start at login y    No n





















 ←/→ choose  Enter press  y yes  n no  Esc leave setup
```

80x24

```text
 ((•)) micmic  your voice, clearer on every call                          setup
╭ Step 4 of 4: Start at login ─────────────────────────────────────────────────╮
│ ✓ Virtual mic ─ ✓ Your mic ─ ✓ Your voice ─ ● Start at login                 │
│                                                                              │
│ Start micmic by itself every time you log in? Then you set it up once and    │
│ forget it.                                                                   │
╰──────────────────────────────────────────────────────────────────────────────╯

› Yes, start at login y    No n














 ←/→ choose  Enter press  y yes  n no  Esc leave setup
```

50x20

```text
 ((•)) micmic                               setup
╭ Step 4 of 4: Start at login ───────────────────╮
│ ✓ ─ ✓ ─ ✓ ─ ● Start at login                   │
│                                                │
│ Start micmic by itself every time you log in?  │
│ Then you set it up once and forget it.         │
╰────────────────────────────────────────────────╯

› Yes, start at login y    No n









 ←/→ choose  Enter press  y yes  n no
 Esc leave setup
```

### Setup: done

100x30

```text
 ((•)) micmic  your voice, clearer on every call                                              setup
╭ All set ─────────────────────────────────────────────────────────────────────────────────────────╮
│ Done, pick "BlackHole 2ch" as the microphone in your call app.                                   │
│                                                                                                  │
│ micmic is running and starts at every login. Nothing else to do.                                 │
│ Turn off noise suppression and automatic volume in the call app: micmic does both.               │
│                                                                                                  │
│ To check on it any time, open a terminal and type micmic.                                        │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯

› Open micmic


















 Enter go to micmic
```

80x24

```text
 ((•)) micmic  your voice, clearer on every call                          setup
╭ All set ─────────────────────────────────────────────────────────────────────╮
│ Done, pick "BlackHole 2ch" as the microphone in your call app.               │
│                                                                              │
│ micmic is running and starts at every login. Nothing else to do.             │
│ Turn off noise suppression and automatic volume in the call app: micmic does │
│ both.                                                                        │
│                                                                              │
│ To check on it any time, open a terminal and type micmic.                    │
╰──────────────────────────────────────────────────────────────────────────────╯

› Open micmic











 Enter go to micmic
```

50x20

```text
 ((•)) micmic                               setup
╭ All set ───────────────────────────────────────╮
│ Done, pick "BlackHole 2ch" as the microphone   │
│ in your call app.                              │
│                                                │
│ micmic is running and starts at every login.   │
│ Nothing else to do.                            │
│ Turn off noise suppression and automatic       │
│ volume in the call app: micmic does both.      │
│                                                │
│ To check on it any time, open a terminal and   │
│ type micmic.                                   │
╰────────────────────────────────────────────────╯

› Open micmic




 Enter go to micmic
```

### Check

100x30

```text
 ((•)) micmic  your voice, clearer on every call                                              check
╭ micmic check ────────────────────────────────────────────────────────────────────────────────────╮
│ 1 thing needs fixing.                                                                            │
│                                                                                                  │
│ ✓ ok    Virtual mic   BlackHole 2ch                                                              │
│ ✓ ok    Mic           2 connected                                                                │
│ ! note  Login item    does not start at login                                                    │
│         Fix: micmic autostart on                                                                 │
│ ✗ FAIL  Running       not running                                                                │
│         Fix: micmic start                                                                        │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯

› Back
















 any key back
```

80x24

```text
 ((•)) micmic  your voice, clearer on every call                          check
╭ micmic check ────────────────────────────────────────────────────────────────╮
│ 1 thing needs fixing.                                                        │
│                                                                              │
│ ✓ ok    Virtual mic   BlackHole 2ch                                          │
│ ✓ ok    Mic           2 connected                                            │
│ ! note  Login item    does not start at login                                │
│         Fix: micmic autostart on                                             │
│ ✗ FAIL  Running       not running                                            │
│         Fix: micmic start                                                    │
╰──────────────────────────────────────────────────────────────────────────────╯

› Back










 any key back
```

50x20

```text
 ((•)) micmic                               check
╭ micmic check ──────────────────────────────────╮
│ 1 thing needs fixing.                          │
│                                                │
│ ✓ ok    Virtual mic: BlackHole 2ch             │
│ ✓ ok    Mic: 2 connected                       │
│ ! note  Login item: does not start at login    │
│         Fix: micmic autostart on               │
│ ✗ FAIL  Running: not running                   │
│         Fix: micmic start                      │
╰────────────────────────────────────────────────╯

› Back






 any key back
```

### Picking a profile

100x30

```text
 ((•)) micmic  your voice, clearer on every call
╭ Profile: what callers hear ──────────────────────────────────────────────────────────────────────╮
│ * fits your voice (Tune my voice marks them).                                                    │
│                                                                                                  │
│     Neutral                                                                                      │
│     Clear for calls                                                                              │
│ ›   Warm broadcast                                                                               │
│     Deep-voice tamer                                                                             │
│     Thin-voice fill                                                                              │
│     Noisy room                                                                                   │
│     Podcast                                                                                      │
│     Laptop-mic rescue                                                                            │
│     Headset boom                                                                                 │
│     Bright and crisp                                                                             │
│     Soft-voice lift                                                                              │
│     Bluetooth headset                                                                            │
│     Echoey room                                                                                  │
│     High-voice smoother                                                                          │
│     Steady level                                                                                 │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
  Fuller chest, less box, a little presence and air, firmer compression. Radio-style.








 ↑/↓ move  Enter choose  Esc back
```

80x24

```text
 ((•)) micmic  your voice, clearer on every call
╭ Profile: what callers hear ──────────────────────────────────────────────────╮
│ * fits your voice (Tune my voice marks them).                                │
│                                                                              │
│     Neutral                                                                  │
│     Clear for calls                                                          │
│ ›   Warm broadcast                                                           │
│     Deep-voice tamer                                                         │
│     Thin-voice fill                                                          │
│     Noisy room                                                               │
│     Podcast                                                                  │
│     Laptop-mic rescue                                                        │
│     Headset boom                                                             │
│     Bright and crisp                                                         │
│     Soft-voice lift                                                          │
│     Bluetooth headset                                                        │
│     Echoey room                                                              │
│     High-voice smoother                                                      │
│     Steady level                                                             │
╰──────────────────────────────────────────────────────────────────────────────╯
  Fuller chest, less box, a little presence and air, firmer compression.
  Radio-style.

 ↑/↓ move  Enter choose  Esc back
```

50x20

```text
 ((•)) micmic
╭ Profile: what callers hear ────────────────────╮
│ * fits your voice (Tune my voice marks them).  │
│                                                │
│     Neutral                                    │
│     Clear for calls                            │
│ ›   Warm broadcast                             │
│     Deep-voice tamer                           │
│     Thin-voice fill                            │
│     Noisy room                                 │
│     Podcast                                    │
│     Laptop-mic rescue                          │
│     Headset boom                               │
│     Bright and crisp                           │
│     Soft-voice lift                            │
│     Bluetooth headset                          │
╰────────────────────────────────────────────────╯
  Fuller chest, less box, a little presence and
  air, firmer compression. Radio-style.
 ↑/↓ move  Enter choose  Esc back
```

### The run panel

100x30

```text
 ((•)) micmic  your voice, clearer on every call                          ● Feeding the virtual mic
╭ micmic run ──────────────────────────────────────────────────────────────────────────────────────╮
│ ╭ you ────╮     ╭ micmic ─────────╮     ╭ call app ─────╮                                        │
│ │ USB Mic │ ──> │ Clear for calls │ ──> │ BlackHole 2ch │                                        │
│ ╰─────────╯     ╰─────────────────╯     ╰───────────────╯                                        │
│ Callers hear you. In your call app pick the microphone "BlackHole 2ch".                          │
│                                                                                                  │
│ Your mic   ████████████████████░░░░░░░░░░░░  good      -23 dB                                    │
│ Going out  ██████████████████████░░░░░░░░░░  good      -18 dB                                    │
│ Your voice is 35 dB above the room noise.                                                        │
│                                                                                                  │
│ Profile  Clear for calls *   on the mixed mic                                                    │
│ Mic      automatic, USB Mic in use                                                               │
│ Output   BlackHole 2ch                                                                           │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯

  Prev p    Next n  › Raw mic b    Next mic i    Output o    List l    Stop q
 Profile 3/15: Clear for calls











 ←/→ button  Enter press  ↑/↓ profile  1-9 pick  0 as at start  q quit
```

80x24

```text
 ((•)) micmic  your voice, clearer on every call      ● Feeding the virtual mic
╭ micmic run ──────────────────────────────────────────────────────────────────╮
│ ╭ you ────╮     ╭ micmic ─────────╮     ╭ call app ─────╮                    │
│ │ USB Mic │ ──> │ Clear for calls │ ──> │ BlackHole 2ch │                    │
│ ╰─────────╯     ╰─────────────────╯     ╰───────────────╯                    │
│ Callers hear you. In your call app pick the microphone "BlackHole 2ch".      │
│                                                                              │
│ Your mic   ████████████████████░░░░░░░░░░░░  good      -23 dB                │
│ Going out  ██████████████████████░░░░░░░░░░  good      -18 dB                │
│ Your voice is 35 dB above the room noise.                                    │
│                                                                              │
│ Profile  Clear for calls *   on the mixed mic                                │
│ Mic      automatic, USB Mic in use                                           │
│ Output   BlackHole 2ch                                                       │
╰──────────────────────────────────────────────────────────────────────────────╯

  Prev p    Next n  › Raw mic b    Next mic i    Output o    List l    Stop q
 Profile 3/15: Clear for calls





 ←/→ button  Enter press  ↑/↓ profile  1-9 pick  0 as at start  q quit
```

50x20

```text
 ((•)) micmic           ● Feeding the virtual mic
╭ micmic run ────────────────────────────────────╮
│ USB Mic ──> Clear for calls ──> BlackHole 2ch  │
│ Callers hear you. In your call app pick the    │
│ microphone "BlackHole 2ch".                    │
│                                                │
│ Your mic   ██████████░░░░░░░  good      -23 dB │
│ Going out  ████████████░░░░░  good      -18 dB │
│ Your voice is 35 dB above the room noise.      │
│                                                │
│ Profile  Clear for calls *   on the mixed mic  │
│ Mic      automatic, USB Mic in use             │
│ Output   BlackHole 2ch                         │
╰────────────────────────────────────────────────╯

  Prev p    Next n  › Raw mic b    Next mic i
  Output o    List l    Stop q
 Profile 3/15: Clear for calls
 ←/→ button  Enter press  ↑/↓ profile  1-9 pick
 0 as at start  q quit
```
