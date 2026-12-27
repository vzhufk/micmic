# User research (simulated)

**These interviews are simulated. No real people were asked.** The personas are invented, and their walkthroughs come from reading the README and source of this tree (1.2.0). micmic was not run and no audio was recorded. Screen text is quoted from the code. Treat every finding as a hypothesis until a real user or a real recording confirms it. "Code" marks behaviour read directly in the source; "guess" marks a prediction about people or sound.

"Affects" counts the 11 personas below; it is not a measure of real users.

## Personas

| # | Who | Role | Voice | Language | Tech skill |
|---|---|---|---|---|---|
| P1 | Margaret, 67, woman, Scotland, parish administrator | Windows, not tech savvy | soft, breathy | English (Scots accent) | low |
| P2 | Dmitri, 45, man, Bulgarian living in Italy, accountant | Windows, not tech savvy | deep | Bulgarian and Italian, limited English, Cyrillic layout | low |
| P3 | Huda, 34, woman, Jordan, tutor | Windows, not tech savvy | high | Arabic (right-to-left), good English | low-medium |
| P4 | Priya, 31, woman, India, consultant | Mac corporate | high, fast | English (Indian), Tamil | medium, no admin rights |
| P5 | Jonas, 52, man, Germany, engineering manager | Mac corporate | deep, resonant | German | medium |
| P6 | Mei, 27, woman, Taiwan, analyst | Mac corporate, open office | quiet, soft | Mandarin, second-language English | medium |
| P7 | Tyrone, 22, man, United States, student | Windows gamer | loud, excitable | English | high |
| P8 | Ana, 29, non-binary, Brazil, streamer | Windows gamer | nasal, mid pitch near 165 Hz | Portuguese | medium-high |
| P9 | Kwame, 40, man, Ghana, night-shift nurse | Windows gamer | raspy | English, Twi | low-medium |
| P10 | Léa, 26, woman, France, developer | Linux (Fedora, sway) | low for a woman, stutters | French | high |
| P11 | Arturo, 58, man, Mexico, retired teacher, low vision | Linux (Ubuntu), screen reader | hoarse, slow | Spanish, little English | medium |

## Interviews

### P1 Margaret (Windows, soft voice)
- **Install:** "The README says download a zip, right-click, Run as administrator, then paste `irm ... | iex` into PowerShell. My nephew would have to do that." The `.msi` means **More info > Run anyway** and adds no Start menu entry.
- **First run:** "Where is it? Nothing to click." She must open a terminal and type `micmic`.
- **Setup:** After `micmic virtual-mic` she is told `pick "MicMic"`, but setup ends with `Done, pick "CABLE Output (VB-Audio Virtual Cable)" as the microphone in your call app.` "Which one?"
- **Tune:** Line 5 asks for `softly, trailing off`, then answers `!    Very quiet (-48 dBFS). Move closer or raise the mic's input level.` "You asked me to be soft."
- **Daily:** "Is it on? I can't find it in the corner by the clock."

### P2 Dmitri (Windows, Cyrillic layout)
- **Install:** All instructions are English. He copies commands without reading them.
- **First run / setup:** At `micmic setup 3/4: Tune your voice` the footer says `Enter tune now  s skip  Esc leave setup`. His S key types "ы": nothing happens. Enter starts the doctor; Esc abandons setup.
- **Tune:** The five lines are English tongue-twisters. "I cannot read `She sells six fresh sea shells`." Nothing says his own language works.
- **Daily:** On the home screen arrows and Enter work; `s save & run`, `t`, `h`, `q` do nothing until he switches layout. "I changed the profile and cannot save it."
- **Voice:** A preset with a 100-140 Hz low cut may thin a deep voice (guess).

### P3 Huda (Windows, Arabic)
- **Install:** Manages with the README.
- **First run:** Setup step 1 says `install VB-Cable from vb-audio.com/Cable, restart, then ...`. After restarting she has to know to open a terminal again.
- **Setup:** Arabic device names may show unjoined or reversed, a terminal limitation (guess). With an Arabic layout the letter keys are dead, as for P2.
- **Tune:** Reads fine. Is told `Sounds harsh` and wonders whether that is her or the mic.
- **Daily:** Wants a mute key while her child is in the room. The home screen and its `?` list have none; `micmic mute` is a command.

### P4 Priya (Mac corporate)
- **Install:** `brew install --cask blackhole-2ch` needs admin. So does `install.sh` (`Installing micmic to /usr/local/bin (asks for your password)...`). "IT has the password. I stop here."
- **If IT installs it:** The package is unsigned; her security team asks why.
- **First run:** Microphone permission is asked for the terminal. `Bars stay empty? Check the mic is not muted and this terminal may use it.` She does not know where.
- **Daily:** Home names one device, `micmic check` says `Virtual mic   BlackHole 2ch`, the README says **MicMic Virtual Device**. "Which do I pick in Teams?"

### P5 Jonas (Mac corporate, German system)
- **Install / setup:** Smooth with admin rights.
- **Tune:** Listening plays on the system default output without asking for headphones.
- **Hear:** Presses `h`. The list is meant to hold `headphones only`, but a speaker with a localised name (for example "...-Lautsprecher") passes the English `speaker` filter. "It howled."
- **Voice:** Picks **Deep-voice tamer** by name; unsure what he loses.
- **Daily:** Profile descriptions are cut to one line in the picker, so he cannot compare.

### P6 Mei (Mac corporate, open office)
- **Setup:** "`record you once (a few minutes)`. I cannot read `Hey! Can everyone hear me?` aloud at my desk." `s` skips; nothing suggests tuning later in a quiet room beyond `with t`.
- **Tune:** First line: `!    Very quiet`. She can `k`eep it, but the take check then says `Very quiet (-46 dBFS while talking)` and asks to record again.
- **Daily:** Speech under -52 dBFS counts as not speech (the default `min_speech_db`), so very soft phrases are not lifted and may be faded by the expander.

### P7 Tyrone (Windows gamer, loud)
- **Install:** One PowerShell line. Happy.
- **Setup:** Sonar, NVIDIA Broadcast and similar software mics are not on micmic's virtual list, so **Automatic** may read an already processed mic (guess from code).
- **Tune:** Level check: `too loud: lower the mic's input level` appears only at clipping. Room tone is recorded in silence, so keyboard noise is never sampled.
- **Daily:** Likes `micmic run` keys. Wants to know the CPU cost and whether anything pops up at login (README: a console window may flash).

### P8 Ana (Windows gamer and streamer)
- **Setup:** Fine.
- **Tune:** `Sounds nasal (nasal honk, +5 dB against typical speech).` "Portuguese has nasal vowels. That is my language, not a honk." Two takes on different days propose different low-end changes, perhaps because the pitch sits at the 165 Hz switch (guess).
- **Daily:** Wants hear-yourself on a USB headset Windows calls "Speakers (...)"; micmic lists it, which works.

### P9 Kwame (Windows gamer, raspy)
- **Install:** VB-Cable's window, then restart: OK with the script's text.
- **Tune:** Rasp may defeat pitch detection, so the combined curve is used, or be treated as noise by suppression (guess; needs a recording). `Sharp "s"` and findings in dB mean little to him: "What is dBFS? Is -23 bad?"
- **Daily:** Plays after night shifts, quietly. Same soft-voice gate as P6.

### P10 Léa (Linux, stutters)
- **Install:** One script line, `~/.local/bin`; installs `libpulse` or `pulseaudio-utils` herself.
- **Tune:** A block of more than 1.5 s ends the line: the recorder cuts her off, and accepts the fragment with `ok`. Then `Only 6 s of talking found; at least 8 s are needed. Read every line, in your normal call voice.` "I did read every line."
- **Daily:** Turns on start at login; `micmic check` says `ok    Login item    starts at login`. On sway nothing reads XDG autostart, so after a reboot it is not running.

### P11 Arturo (Linux, screen reader)
- **Install:** `sudo apt` line and script work for him.
- **First run:** The full-screen interface redraws four times a second; the reader chatters about `▮▮▮▮▯▯▯▯▯▯` as the meter moves, and `· · ·` in the doctor's meter. No plain mode for home or setup; he finds the one-command forms only in the README.
- **Setup:** At large font (40 columns, ~15 rows) boxed text is clipped with no scroll (guess; only 80x24 and 40x24 are tested).
- **Tune:** Slow reading hits the same cut-off as P10. English lines.
- **Daily:** Status is readable: state is in words (`● Live`, `○ Not running`, `FAIL`), not colour alone. Keeps using `micmic status`.

## Findings, ranked

Severity: **High** blocks the task or risks harm, **Medium** causes wrong results or confusion, **Low** friction.

### Install and platform

| ID | Sev | Affects | Finding | Where | Proposed fix |
|---|---|---|---|---|---|
| I1 | High | 6 (P1-3, P7-9) | Code: the rename makes the mic **MicMic**, but home, setup, status and check still say `CABLE Output` | `src/service.rs:524` (`call_mic`) | Return MicMic when an input of that name from the cable exists; test both states |
| I2 | High | 3 (P4-6) | Code: both macOS steps need an admin password; no user-level path, unsigned package | `scripts/install.sh:56` | Offer `~/.local/bin` without sudo for micmic; state plainly that the driver needs IT, with a paragraph to send them; sign and notarise |
| I3 | High | 3 (P1-3) | Windows leaves nothing to click: PowerShell or an unsigned `.msi`, manual driver, then "open a new terminal" | `scripts/micmic.wxs:20`, README "Windows" | Start menu shortcut that opens `micmic`; launch setup after install; signing, winget |
| I4 | Medium | 3 (P4-6) | Code: `check` names the first cable found, not the one in use (the owner saw `BlackHole 2ch` against `MicMic Virtual Device`) | `src/check.rs:123` | Use `devices::auto_output` and the saved output, as home does |
| I5 | Medium | 2 (P10, P11) | Code: Linux login item counts as On whenever the file is right, though bare window managers ignore it | `src/autostart.rs:7,88` | Note in `check` when the desktop is unknown; offer a systemd user unit |
| I6 | Medium | all | README documents 1.2.0 setup while it says 1.1.0 is the latest release, which the install lines fetch | README "Status" | Release 1.2.0 before these instructions go live |

### UI design

| ID | Sev | Affects | Finding | Where | Proposed fix |
|---|---|---|---|---|---|
| U1 | High | 2 (P2, P3; any non-Latin layout) | Code: letter keys match the typed character, so `s`, `t`, `h`, `q`, `y`, `n` are dead on Cyrillic, Arabic, Greek, Hebrew layouts; setup's tune step cannot be skipped | `src/keys.rs:53`, `src/wizard.rs:75` | Make every action reachable with arrows and Enter (a selectable action list; Yes/No buttons); optionally map common layouts |
| U2 | Medium | 6 (P1-3, P6, P9, P11) | All text is English with `dBFS`, `profile`, `doctor`, `virtual mic`; no hint that a number is good or bad | `src/home.rs:250,626` | Say `quiet / good / too loud` beside meters; "tune my voice" instead of "doctor"; plan translation |
| U3 | Medium | 1 (P11) | Full-screen redraws and block glyphs are poor for screen readers; no plain mode | `src/home.rs:239`, `src/doctor.rs:459` | `--plain` (or honour a setting): numbered menus, no redraw, words for levels |
| U4 | Medium | 2 (P3, P6) | No mute or bypass on the home screen | `src/home.rs:629` | `m` and a row for mute |
| U5 | Low | 4 | Profile descriptions cut to one line | `src/home.rs:988` | Allow 3 lines |
| U6 | Low | 2 (P6, P11) | Setup has no back step; wrapped panels clip on short windows | `src/wizard.rs:65`, `src/ui.rs:186` | Back key; scroll or shorter text |
| U7 | Low | 2 (P1, P7) | No tray or other sign outside the terminal that micmic is live | README "Use" | Out of scope for a terminal tool; say how to check, in the setup's last screen |

### DSP and doctor

| ID | Sev | Affects | Finding | Where | Proposed fix |
|---|---|---|---|---|---|
| D1 | High | 3 (P5, P8 on a localised system; P3) | Code: speakers are excluded by English words only, so localised speaker names are offered for live `h` preview: feedback risk | `src/devices.rs:81` | Use device type/interface on every OS; unknown outputs need a "are these headphones?" confirmation |
| D2 | High | 3 (P1, P6, P9) | Code: one `-45 dBFS` threshold rejects any line, including the one that asks to speak softly | `src/doctor.rs:844`, `:47` | Lower limit for the soft line; judge quietness against the room floor and the other lines |
| D3 | High | 2 (P10, P11; also slow readers) | Code: 1.5 s of pause ends a line, and 0.6 s of talk passes; blocks and slow reading lose the rest | `src/doctor.rs:525,804` | Longer pause (3 s) or Space-only option; say "take your time" |
| D4 | Medium | 6 (P2, P5, P6, P8, P10, P11) | Code: reading lines are English only, yet the check measures level and time, not words; the reference spectrum is from an international comparison | `src/doctor.rs:30`, `src/analyze.rs:19` | Say "any language is fine"; offer free talk as the default for non-English; translated lines later |
| D5 | Medium | 3 (P2, P5, P7) | Code: the score ignores bands under 160 Hz, so a preset with a 100-140 Hz low cut is not penalised for thinning a deep voice. Deep-voice tamer also cuts 140 Hz | `src/analyze.rs:992`, `presets/laptop-mic-rescue.json` | Cap a preset's `hpf_hz` against the measured low pitch before ranking |
| D6 | Medium | 1-2 (P8) | Code: hard switch of reference lows at 165 Hz median pitch (about 4 dB at 160-200 Hz) | `src/analyze.rs:60` | Blend the curves between about 145 and 185 Hz |
| D7 | Medium | 1 (P8), likely many accents | `Nasal honk`, `boomy`, `harsh` judge the person; nasal vowels in some languages may be cut (guess) | `src/analyze.rs:87,789` | Neutral wording ("more 1 kHz than average"); test with recordings before cutting |
| D8 | Medium | 2 (P6, P9) | Code: speech under `min_speech_db` -52 is treated as silence; whether quiet speakers reach that depends on mic gain | `src/dsp/mod.rs:101,340` | Let the doctor set it from the measured voice and floor |
| D9 | Low | 2 (P7, P9) | Code: software mics such as Sonar or NVIDIA Broadcast are treated as physical mics | `src/devices.rs:12` | Recognise them; label in the mic picker |
| D10 | Low | 2 (P7, P6) | Room tone is silent, so keyboard and office voices are not measured | `src/doctor.rs:705` | Optional "type as you would" sample |
| D11 | Low | 1 (P9) | Raspy voices may yield no pitch or be suppressed as noise (guess) | `src/analyze.rs:590` | Record test takes before changing anything |

## What to check with real people first
1. I1 on a real Windows machine after `micmic virtual-mic`.
2. D1 on a non-English macOS and Windows.
3. U1 with a Cyrillic or Arabic layout in Windows Terminal (the console may report keys differently from what the code suggests).
4. D2, D3 and D8 with recordings from soft, slow and stuttering speakers.
5. I2 with someone on a managed Mac.
