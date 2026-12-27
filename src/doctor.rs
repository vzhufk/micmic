//! `micmic doctor`: a short guided session that records your voice once and tunes
//! on that same take.
//!
//! 1. Level check: a live meter until the level is right; Enter starts recording.
//! 2. Record: a few seconds of silence for the room, then five lines on cue.
//! 3. Take check: a take that is too quiet, clipped, noisy at the start or too short
//!    goes back, with the fix (at the mic or in the room), before any tuning.
//! 4. Proposal: the take is rendered offline with the current settings, every
//!    built-in profile, and small fixes in chain order; only what measurably helps is
//!    kept. Listen to now against proposed (level-matched), pick a strength, apply
//!    (`micmic doctor --undo` goes back), or copy a prompt for any AI chat.

use crate::analyze::{self, Aim, Measures, Problem, Segments, Suggestion};
use crate::cli;
use crate::devices;
use crate::dsp::Settings;
use crate::dsp::denoise::Mode;
use crate::engine::{self, Control, Level, MAX_MICS, MIX, MicCfg, MicDev, Res};
use crate::keys::{self, Key};
use crate::options;
use crate::profile::{PRESETS, Profile};
use crate::store::{Ranking, Store};
use crate::take::{Clip, wav};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::{IsTerminal, Write};
use std::sync::Arc;

/// Lines to read, each with how to read it.
pub const PHRASES: [(&str, &str); 5] = [
    (
        "The birch canoe slid on the smooth planks. Glue the sheet to the dark blue background.",
        "your normal call voice",
    ),
    (
        "She sells six fresh sea shells; it's so simple, she says.",
        "\"s\" and \"sh\"",
    ),
    (
        "Bob bought a big blue pot, and Peter packed the pepper.",
        "\"p\" and \"b\"",
    ),
    (
        "Hey! Can everyone hear me? Great, let's get started!",
        "a little louder, as when you greet a room",
    ),
    ("Okay... let me think about that for a second.", SOFT),
];
/// The one line that asks for a quiet voice.
const SOFT: &str = "softly, trailing off";
/// Quietest the soft line may be, dBFS.
const SOFT_MIN_DB: f32 = -55.0;

/// Seconds of silence at the start, for the room tone.
pub const QUIET_SECS: f32 = 3.0;
const SR: u32 = 48000;
/// Seconds of each version played when listening.
const LISTEN_SECS: f32 = 8.0;
/// Level both versions are played at, so the louder one does not win by being louder.
const LISTEN_DB: f32 = -20.0;
const STRENGTHS: [(f32, &str); 3] = [(0.5, "gentle"), (1.0, "normal"), (1.5, "strong")];
/// A built-in profile is proposed only when it beats the current settings by this.
const PRESET_MARGIN: f32 = 1.0;
/// A fix that misses its aim is still kept when it improves the score by this.
const STEP_MARGIN: f32 = 0.25;
/// How much worse the score may get for a fix that does what it aims at.
const SLACK: f32 = 0.05;
/// Median pitch under which a built-in profile's low cut is held below the voice.
const DEEP_PITCH_HZ: f32 = 110.0;
/// A take quieter than this may hold talking the speech threshold misses.
const QUIET_VOICE_DB: f32 = -38.0;

pub struct Opts<'a> {
    pub mic: Option<&'a str>,
    /// Output to listen on; the system default when none.
    pub phones: Option<&'a str>,
}

/// A recorded take and what was found on the raw mic.
pub struct Take {
    pub clip: Arc<Clip>,
    pub seg: Segments,
    pub raw: Vec<f32>,
    pub m: Measures,
    pub problems: Vec<Problem>,
}

/// One render of the take.
#[derive(Clone)]
pub struct Render {
    pub settings: Settings,
    pub audio: Vec<f32>,
    pub m: Measures,
    pub score: f32,
}

/// One kept fix, with the take measured before and after it.
pub struct Step {
    pub fix: Suggestion,
    pub before: Measures,
    pub after: Measures,
}

pub struct Plan {
    /// What goes out today.
    pub now: Render,
    /// Where the strength scale starts: the current settings, or the default chain
    /// when processing is off.
    pub from: Settings,
    /// Profile the proposal starts from: (id, name).
    pub base: Option<(String, String)>,
    /// Every profile tried on the take, best fit first: (id, name, score).
    pub ranked: Vec<(String, String, f32)>,
    pub steps: Vec<Step>,
    /// The proposal at normal strength.
    pub full: Render,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.base.is_none() && self.steps.is_empty()
    }
}

/// The layer's state before the doctor changed it, for `--undo`.
#[derive(Serialize, Deserialize)]
struct Undo {
    /// Mic name; empty for the mixed mic.
    layer: String,
    voice: bool,
    profile: String,
    settings: Settings,
}

pub fn run(host: &cpal::Host, store: &Store, o: Opts) -> Res<()> {
    if !std::io::stdin().is_terminal() {
        return Err(
            "micmic doctor asks questions and shows a live meter: run it in a terminal window".into(),
        );
    }
    let mut c = store.load_control();
    // Saved, so the `--mic` commands the doctor suggests find the mic.
    if crate::settle_mics(&mut c, &crate::real_inputs(host)) {
        store.save_control(&c)?;
    }
    // The doctor tunes the processing: hear and measure it even while bypassed.
    c.bypass = false;
    let t = match o.mic {
        None => choose(host, store, &mut c)?,
        _ => cli::layer(&c, o.mic)?,
    };
    let (mut devs, missing) = crate::mic_devs(host, &c);
    if t != MIX {
        devs.retain(|d| d.cfg == t as usize);
    }
    if devs.is_empty() {
        return Err(format!("no selected mic is connected (missing: {})", missing.join(", ")).into());
    }
    let who = who(&c, t);
    let layer = if t == MIX {
        String::new()
    } else {
        c.mics[t as usize].name.clone()
    };
    println!("micmic doctor: {who}");
    println!("Use headphones if you listen back later. Nothing plays while recording.");
    println!("Keys: Space records, a letter chooses, Esc quits.");

    let profiles = choices(store);
    let mut out: Option<(String, cpal::Device)> = None;
    'take: loop {
        heading(1, "Level check");
        if !level_check(&devs)? {
            return quit();
        }
        heading(2, "Record, one line at a time");
        let mut takes = Takes::default();
        if !record_lines(&devs, &mut takes, &base_lines())? {
            return quit();
        }
        let mut asked = false;
        'analyse: loop {
            let take = examine_take(&c, t, takes.clip());
            if take.problems.iter().any(|p| p.redo) {
                heading(3, "Take check");
                for p in &take.problems {
                    println!("  {}  {}", if p.redo { "!" } else { "-" }, p.text);
                }
                println!();
                // Only the listed keys act: a stray one must not throw the take away.
                loop {
                    match keys::choose(&[
                        (Key::Space, "Space: record again (recommended)"),
                        (Key::Char('c'), "c: continue anyway"),
                        (Key::Char('q'), "q: quit"),
                    ])? {
                        Key::Char('c') => break,
                        Key::Space | Key::Enter | Key::Char('r') => continue 'take,
                        Key::Char('q') | Key::Quit => return quit(),
                        _ => {}
                    }
                }
            }

            println!("\nMeasuring (a few seconds)...");
            let plan = plan(&c, t, &take, &profiles);

            // Not sure about some sounds yet: a short set for each, once.
            let unsure = if asked {
                Vec::new()
            } else {
                unsure(&take, &plan, &takes)
            };
            asked = true;
            if !unsure.is_empty() {
                heading(3, "A few more sounds");
                let what: Vec<&str> = unsure.iter().map(|i| DRILLS[*i].1).collect();
                println!("  I am not sure yet about {}.", what.join(" and "));
                let record = format!("Space: record {} short lines for that", 2 * unsure.len());
                let more = loop {
                    match keys::choose(&[
                        (Key::Space, record.as_str()),
                        (Key::Char('s'), "s: skip"),
                        (Key::Char('q'), "q: quit"),
                    ])? {
                        Key::Space | Key::Enter => break true,
                        Key::Char('s') => break false,
                        Key::Char('q') | Key::Quit => return quit(),
                        _ => {}
                    }
                };
                if more {
                    let lines: Vec<LineSpec> = unsure.iter().flat_map(|i| drill_lines(*i)).collect();
                    if !record_lines(&devs, &mut takes, &lines)? {
                        return quit();
                    }
                    continue 'analyse;
                }
            }

            store.save_ranking(&Ranking {
                layer: layer.clone(),
                ranked: plan.ranked.iter().map(|r| (r.0.clone(), r.2)).collect(),
            });
            heading(3, "What I hear");
            print!("{}", findings_text(&take, &plan));
            heading(4, "Proposal");
            print!("{}", plan_text(&c, t, &plan));
            let dir = store.dir().join("doctor");
            std::fs::create_dir_all(&dir)?;
            let prompt_text = prompt(&c, t, &take, &plan);
            std::fs::write(dir.join("prompt.txt"), &prompt_text)?;
            std::fs::write(dir.join("raw.wav"), wav(&take.raw, SR))?;
            std::fs::write(dir.join("now.wav"), wav(&plan.now.audio, SR))?;

            let mut k: usize = 1;
            let mut shown = plan.full.clone();
            loop {
                println!();
                let mut options = vec![(Key::Char('l'), "l listen")];
                if !plan.is_empty() {
                    options.extend([
                        (Key::Char('a'), "a apply"),
                        (Key::Char('-'), "- softer"),
                        (Key::Char('+'), "+ stronger"),
                    ]);
                }
                options.extend([
                    (Key::Char('d'), "d details"),
                    (Key::Char('p'), "p AI prompt"),
                    (Key::Char('x'), "x extra sounds"),
                    (Key::Char('r'), "r record again"),
                    (Key::Char('q'), "q quit"),
                ]);
                match keys::choose(&options)? {
                    Key::Char('l') => {
                        if out.is_none() {
                            match output(host, o.phones) {
                                Ok(d) => out = Some(d),
                                Err(e) => {
                                    println!("  {e}");
                                    continue;
                                }
                            }
                        }
                        if let Some((name, dev)) = &out {
                            listen(name, dev, &take, &plan.now, &shown)?;
                        }
                    }
                    Key::Char('a') if !plan.is_empty() => {
                        std::fs::write(dir.join("proposed.wav"), wav(&shown.audio, SR))?;
                        let id = match &plan.base {
                            Some((id, _)) if plan.steps.is_empty() && k == 1 => id.clone(),
                            _ => String::new(),
                        };
                        let lines = save(store, &layer, shown.settings, id)?;
                        println!("\nApplied to {who}. A running `micmic run` picks it up within a second.");
                        for l in lines.iter().take(12) {
                            println!("  {l}");
                        }
                        if lines.len() > 12 {
                            println!(
                                "  ... and {} more (see `micmic show{}`)",
                                lines.len() - 12,
                                flag(&c, t)
                            );
                        }
                        println!("\nUndo:    micmic doctor --undo");
                        println!("Keep it: micmic profile save \"My voice\"{}", flag(&c, t));
                        println!(
                            "Compare: micmic run --out \"your headphones\", then pick profiles by number"
                        );
                        println!(
                            "Tip:     turn off noise suppression and automatic volume in your call app (Zoom, Teams, Discord, Meet): micmic does both, and doing it twice causes artefacts."
                        );
                        return Ok(());
                    }
                    key @ (Key::Char('+') | Key::Char('=') | Key::Char('-')) if !plan.is_empty() => {
                        let next = if key == Key::Char('-') {
                            k.saturating_sub(1)
                        } else {
                            (k + 1).min(STRENGTHS.len() - 1)
                        };
                        if next == k {
                            println!("  Already {}.", STRENGTHS[k].1);
                            continue;
                        }
                        k = next;
                        shown = if k == 1 {
                            plan.full.clone()
                        } else {
                            let s = analyze::blend(&plan.from, &plan.full.settings, STRENGTHS[k].0);
                            render(&c, t, &take, Some(s))
                        };
                        println!(
                            "  Strength: {}. Overall {:.1} (now {:.1}, lower is better).",
                            STRENGTHS[k].1, shown.score, plan.now.score
                        );
                    }
                    Key::Char('d') => print!("{}", details_text(&take, &plan, &shown)),
                    Key::Char('p') => {
                        let copied = to_clipboard(&prompt_text);
                        println!(
                            "  AI prompt {}{}. Paste it into any AI chat and run the micmic commands it suggests.",
                            if copied {
                                "copied to the clipboard; also in "
                            } else {
                                "in "
                            },
                            dir.join("prompt.txt").display()
                        );
                    }
                    Key::Char('x') => {
                        println!("\n  Extra sounds, two short lines each:");
                        for (i, d) in DRILLS.iter().enumerate() {
                            let done = if takes.has(d.0) { "  (recorded)" } else { "" };
                            println!("    {}  {}{done}", i + 1, d.1);
                        }
                        println!("  Pick a set to record:");
                        let mut sets: Vec<(Key, &str)> = ["1", "2", "3", "4", "5"]
                            .into_iter()
                            .zip('1'..)
                            .map(|(label, key)| (Key::Char(key), label))
                            .take(DRILLS.len())
                            .collect();
                        sets.push((Key::Quit, "back"));
                        if let Key::Char(ch) = keys::choose(&sets)?
                            && let Some(i) = ch
                                .to_digit(10)
                                .and_then(|n| (n as usize).checked_sub(1))
                                .filter(|i| *i < DRILLS.len())
                        {
                            if !record_lines(&devs, &mut takes, &drill_lines(i))? {
                                return quit();
                            }
                            continue 'analyse;
                        }
                    }
                    Key::Char('r') => continue 'take,
                    Key::Char('q') | Key::Quit => {
                        println!("Nothing changed. Takes are in {}.", dir.display());
                        return Ok(());
                    }
                    _ => {}
                }
            }
        }
    }
}

fn quit() -> Res<()> {
    println!("\nNothing changed.");
    Ok(())
}

fn heading(n: u8, what: &str) {
    println!("\nStep {n} of 4 · {what}");
}

fn who(c: &Control, t: u8) -> String {
    if t == MIX {
        "the mixed mic (what goes out)".into()
    } else {
        c.mics[t as usize].name.clone()
    }
}

fn flag(c: &Control, t: u8) -> String {
    if t == MIX {
        String::new()
    } else {
        format!(" --mic \"{}\"", c.mics[t as usize].name)
    }
}

/// Asks which mic to test: any connected mic, or the mixed mic. A mic that is not in
/// the config yet is added (out of the mix) so `micmic set --mic` works on it after.
fn choose(host: &cpal::Host, store: &Store, c: &mut Control) -> Res<u8> {
    let inputs = crate::real_inputs(host);
    if inputs.is_empty() {
        return Err("no mic is connected".into());
    }
    let selected: Vec<&str> = c
        .mics
        .iter()
        .filter(|m| m.on && inputs.contains(&m.name))
        .map(|m| m.name.as_str())
        .collect();
    println!("Which mic do you want to tune?");
    for (i, name) in inputs.iter().enumerate() {
        let tag = if selected.contains(&name.as_str()) {
            "  (in the mix)"
        } else {
            ""
        };
        println!("  {}. {name}{tag}", i + 1);
    }
    let mixed = inputs.len() + 1;
    if !selected.is_empty() {
        println!(
            "  {mixed}. The mixed mic, what goes out ({})",
            selected.join(", ")
        );
    }
    loop {
        print!("Number [1]: ");
        std::io::stdout().flush()?;
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line)? == 0 {
            return Err("no mic chosen".into());
        }
        let n = match line.trim() {
            "" => 1,
            s => s.parse::<usize>().unwrap_or(0),
        };
        if n == mixed && !selected.is_empty() {
            println!();
            return Ok(MIX);
        }
        let Some(name) = n.checked_sub(1).and_then(|i| inputs.get(i)) else {
            println!("Type a number from the list.");
            continue;
        };
        println!();
        if let Some(i) = c.mics.iter().position(|m| &m.name == name) {
            return Ok(i as u8);
        }
        if c.mics.len() >= MAX_MICS {
            return Err(format!(
                "micmic keeps at most {MAX_MICS} mics; remove one with `micmic setup mics=...`"
            )
            .into());
        }
        c.mics.push(MicCfg {
            name: name.clone(),
            on: false,
            ..Default::default()
        });
        store.save_control(c)?;
        return Ok((c.mics.len() - 1) as u8);
    }
}

fn bar(db: f32, width: usize) -> String {
    let n = (((db + 60.0) / 60.0).clamp(0.0, 1.0) * width as f32) as usize;
    format!("{}{}", "█".repeat(n), "░".repeat(width - n))
}

/// What the level of the last moment says, for the live meter.
fn verdict(rms: f32, peak: f32) -> &'static str {
    if peak >= -1.0 {
        "too loud: lower the mic's input level"
    } else if rms < -55.0 {
        "talk to see your level"
    } else if rms < -42.0 {
        "quiet: move closer or raise the mic's input level"
    } else {
        "good"
    }
}

/// A live meter while the user talks; Space ends it. False when the user quit.
fn level_check(devs: &[MicDev]) -> Res<bool> {
    println!("  Talk as you do on calls, at your usual distance from the mic.");
    println!("  When it says \"good\", press Space.");
    let raw = keys::Raw::on()?;
    let mut recent: Vec<Level> = Vec::new();
    let mut quit = false;
    let mut said = String::new();
    engine::record(devs, 120.0, SR, |_, levels| {
        let l = levels.iter().fold(
            Level {
                rms_db: -120.0,
                peak_db: -120.0,
            },
            |a, b| Level {
                rms_db: a.rms_db.max(b.rms_db),
                peak_db: a.peak_db.max(b.peak_db),
            },
        );
        recent.push(l);
        if recent.len() > 15 {
            recent.remove(0);
        }
        let rms = recent.iter().map(|l| l.rms_db).fold(-120.0, f32::max);
        let peak = recent.iter().map(|l| l.peak_db).fold(-120.0, f32::max);
        if crate::plain::on() {
            // Say the verdict only when it changes.
            let now = verdict(rms, peak).to_string();
            if now != said {
                keys::say(&format!("  {now}"));
                said = now;
            }
        } else {
            print!(
                "\r\x1b[2K  {}  {:>4.0} dB  {}",
                bar(l.rms_db, 24),
                l.rms_db.max(-99.0),
                verdict(rms, peak)
            );
            let _ = std::io::stdout().flush();
        }
        match keys::poll() {
            Some(Key::Space | Key::Enter) => false,
            Some(Key::Quit | Key::Char('q')) => {
                quit = true;
                false
            }
            _ => true,
        }
    })?;
    drop(raw);
    println!("\r\x1b[2K");
    Ok(!quit)
}

/// Longest single line, seconds.
const MAX_LINE_SECS: f32 = 20.0;
/// A line stops by itself after this much silence once you have talked.
const AUTO_STOP_SECS: f32 = 3.0;

/// When a line ends by itself: a long pause after you have talked. Long, so slow
/// readers and people who stutter are not cut off.
#[derive(Default)]
struct LineStop {
    talked: f32,
    quiet: f32,
}

impl LineStop {
    /// Take in `dt` seconds at `level` dBFS over a room at `floor`; true to stop.
    fn tick(&mut self, level: f32, floor: f32, dt: f32) -> bool {
        if level > (floor + 12.0).max(-55.0) {
            self.talked += dt;
            self.quiet = 0.0;
        } else {
            self.quiet += dt;
        }
        self.talked > 0.8 && self.quiet > AUTO_STOP_SECS
    }
}

/// One line to read: (label, text, how to read it). The label names the set it
/// belongs to.
pub type LineSpec = (&'static str, &'static str, &'static str);

fn base_lines() -> Vec<LineSpec> {
    PHRASES.iter().map(|(text, how)| ("read", *text, *how)).collect()
}

/// One extra set: (label, what it checks, two lines with how to read them).
pub type Drill = (&'static str, &'static str, [(&'static str, &'static str); 2]);

/// Short sets for sounds the doctor is not sure about.
pub const DRILLS: [Drill; 5] = [
    (
        "s",
        "\"s\", \"sh\" and \"z\" sounds",
        [
            (
                "Sister Susie sits and sews soft silk sashes.",
                "clearly, not softer than usual",
            ),
            (
                "Six sharp shoes and seven zesty zebras.",
                "your normal call voice",
            ),
        ],
    ),
    (
        "pb",
        "pops from \"p\" and \"b\"",
        [
            (
                "Pick up the paper and put back the purple box.",
                "at your usual distance",
            ),
            ("Big bold puppies bounce by the pond.", "your normal call voice"),
        ],
    ),
    (
        "vowels",
        "vowels and overall tone",
        [
            ("Ah... ee... oo... oh... eh...", "hold each about a second"),
            (
                "I owe you an apple and an orange, if you are hungry.",
                "your normal call voice",
            ),
        ],
    ),
    (
        "nasal",
        "\"m\", \"n\" and \"ng\" sounds",
        [
            (
                "Many men met in the morning, humming a melody.",
                "your normal call voice",
            ),
            (
                "Nine nice singing nannies, nodding along.",
                "your normal call voice",
            ),
        ],
    ),
    (
        "talk",
        "free talk",
        [
            (
                "Say a few sentences about your day, as on a call.",
                "no script: just talk",
            ),
            ("Now say what you plan to do next week.", "no script: just talk"),
        ],
    ),
];

fn drill_lines(i: usize) -> Vec<LineSpec> {
    let (label, _, lines) = &DRILLS[i];
    lines.iter().map(|(text, how)| (*label, *text, *how)).collect()
}

/// Sets worth recording because a reading sits too close to its limit to call, or
/// the take is short: at most two, not ones already recorded.
pub fn unsure(take: &Take, plan: &Plan, takes: &Takes) -> Vec<usize> {
    let now = &plan.now.m;
    let near = |key: &str| {
        now.regions
            .iter()
            .find(|r| r.key == key)
            .is_some_and(|r| (r.diff_db.abs() - analyze::limit(key)).abs() < 1.5)
    };
    let wants = [
        !take.m.narrowband && (now.sibilance_db + 10.0).abs() < 2.5,
        (2.0..8.0).contains(&take.m.plosives_per_min),
        ["warmth", "mud", "boxy", "presence"].iter().any(|k| near(k)),
        near("nasal"),
        take.m.speech_seconds < 15.0,
    ];
    wants
        .iter()
        .enumerate()
        .filter(|(i, w)| **w && !takes.has(DRILLS[*i].0))
        .map(|(i, _)| i)
        .take(2)
        .collect()
}

/// The take so far, part by part: the room first, then each line kept.
#[derive(Default)]
pub struct Takes {
    mics: Vec<Vec<f32>>,
    names: Vec<String>,
    rates: Vec<u32>,
    /// (label, first sample) of each part.
    parts: Vec<(String, usize)>,
    /// Level of the room, dBFS.
    floor_db: f32,
}

impl Takes {
    fn len(&self) -> usize {
        self.mics.first().map_or(0, Vec::len)
    }

    pub fn has(&self, label: &str) -> bool {
        self.parts.iter().any(|p| p.0 == label)
    }

    /// Add a part, faded in and out over 10 ms so the joins do not click.
    pub fn push(&mut self, label: &str, clip: Clip) {
        if self.mics.is_empty() {
            self.mics = vec![Vec::new(); clip.mics.len()];
            self.names = clip.names.clone();
            self.rates = clip.rates.clone();
        }
        let start = self.len();
        let fade = (clip.sr * 0.01) as usize;
        for (dst, mut src) in self.mics.iter_mut().zip(clip.mics) {
            let n = src.len();
            for i in 0..fade.min(n / 2) {
                let g = i as f32 / fade as f32;
                src[i] *= g;
                src[n - 1 - i] *= g;
            }
            dst.extend(src);
        }
        self.parts.push((label.into(), start));
    }

    /// Take back the last part.
    pub fn drop_last(&mut self) {
        if let Some((_, start)) = self.parts.pop() {
            for m in &mut self.mics {
                m.truncate(start);
            }
        }
    }

    pub fn clip(&self) -> Clip {
        Clip {
            mics: self.mics.clone(),
            names: self.names.clone(),
            sr: SR as f32,
            rates: self.rates.clone(),
        }
    }
}

enum Flow {
    Next,
    Back,
    Quit,
}

const ANY_LANGUAGE: &str =
    "Take your time. Any language is fine: read these lines, or talk as long in your own.";

/// Record `lines` one at a time (the room first, when the take is empty). False
/// when the user quit.
fn record_lines(devs: &[MicDev], takes: &mut Takes, lines: &[LineSpec]) -> Res<bool> {
    if takes.parts.is_empty() {
        println!("  First the room: stay silent and press Space. It records {QUIET_SECS:.0} s by itself.");
        loop {
            match keys::wait()? {
                Key::Space | Key::Enter => break,
                Key::Char('q') | Key::Quit => return Ok(false),
                _ => {}
            }
        }
        let clip = capture(devs, QUIET_SECS, None)?;
        takes.floor_db = clip
            .mics
            .iter()
            .map(|m| crate::dsp::rms_db(&m[m.len() / 6..]))
            .fold(-120.0, f32::max);
        takes.push("room", clip);
        println!("  ok   room recorded");
    }
    println!("\n  {ANY_LANGUAGE}");
    let mut i = 0;
    while i < lines.len() {
        let (label, text, how) = lines[i];
        println!("\n  Line {} of {}  ({how})", i + 1, lines.len());
        println!("    {text}");
        match record_line(devs, takes, label, how == SOFT, i > 0)? {
            Flow::Next => i += 1,
            Flow::Back => {
                takes.drop_last();
                i -= 1;
            }
            Flow::Quit => return Ok(false),
        }
    }
    Ok(true)
}

/// Record one line until it is usable or the user keeps it anyway.
fn record_line(devs: &[MicDev], takes: &mut Takes, label: &str, soft: bool, back: bool) -> Res<Flow> {
    let mut go = false;
    loop {
        if !go {
            let mut options = vec![(Key::Space, "Space: record")];
            if back {
                options.push((Key::Char('r'), "r: redo the line before"));
            }
            options.push((Key::Char('q'), "q: quit"));
            match keys::choose(&options)? {
                Key::Space | Key::Enter => {}
                Key::Char('r') if back => return Ok(Flow::Back),
                Key::Char('q') | Key::Quit => return Ok(Flow::Quit),
                _ => continue,
            }
        }
        let clip = capture(devs, MAX_LINE_SECS, Some(takes.floor_db))?;
        match judge(&clip, takes.floor_db, soft) {
            Ok(how) => {
                takes.push(label, clip);
                println!("  ok   {how}");
                return Ok(Flow::Next);
            }
            Err(why) => {
                println!("  !    {why}");
                loop {
                    match keys::choose(&[
                        (Key::Space, "Space: record it again"),
                        (Key::Char('k'), "k: keep it anyway"),
                        (Key::Char('q'), "q: quit"),
                    ])? {
                        Key::Space | Key::Enter => break go = true,
                        Key::Char('k') => {
                            takes.push(label, clip);
                            return Ok(Flow::Next);
                        }
                        Key::Char('q') | Key::Quit => return Ok(Flow::Quit),
                        _ => {}
                    }
                }
            }
        }
    }
}

/// Record up to `max_secs`. With the room level (`floor`), Space stops it, and so
/// does a pause once you have talked; without it, it runs the full time.
fn capture(devs: &[MicDev], max_secs: f32, floor: Option<f32>) -> Res<Clip> {
    let raw = keys::Raw::on()?;
    let (mut pause, mut last) = (LineStop::default(), 0.0f32);
    let plain = crate::plain::on();
    if plain {
        keys::say(if floor.is_some() {
            "    Recording. Space stops."
        } else {
            "    Silence, please..."
        });
    }
    let clip = engine::record(devs, max_secs, SR, |at, levels| {
        let dt = at - last;
        last = at;
        let l = levels.iter().map(|l| l.rms_db).fold(-120.0f32, f32::max);
        let Some(f) = floor else {
            if !plain {
                print!("\r\x1b[2K    [{}] {at:>4.1} s   silence...", bar(l, 16));
                let _ = std::io::stdout().flush();
            }
            return true;
        };
        let done = pause.tick(l, f, dt);
        if !plain {
            print!("\r\x1b[2K    REC [{}] {at:>4.1} s   Space: stop", bar(l, 16));
            let _ = std::io::stdout().flush();
        }
        let stop = matches!(keys::poll(), Some(Key::Space | Key::Enter | Key::Quit));
        !(stop || done)
    });
    drop(raw);
    print!("\r\x1b[2K");
    std::io::stdout().flush()?;
    clip
}

/// Whether a recorded line can be used: heard, not clipped, not far too quiet.
pub fn judge(clip: &Clip, floor_db: f32, soft: bool) -> Result<String, String> {
    let hop = (clip.sr * 0.02) as usize;
    let mut best: Option<(f32, f32, usize, f32)> = None;
    for x in &clip.mics {
        let levels: Vec<f32> = x.chunks(hop.max(1)).map(crate::dsp::rms_db).collect();
        let thresh = (floor_db + 10.0).max(-60.0);
        let talk: Vec<f32> = levels.into_iter().filter(|l| *l > thresh).collect();
        let secs = talk.len() as f32 * hop as f32 / clip.sr;
        let level = if talk.is_empty() {
            -120.0
        } else {
            10.0 * (talk.iter().map(|d| 10f32.powf(d / 10.0)).sum::<f32>() / talk.len() as f32).log10()
        };
        let mut run = 0;
        let mut clips = 0;
        for v in x {
            run = if v.abs() >= 0.99 { run + 1 } else { 0 };
            if run == 3 {
                clips += 1;
            }
        }
        let peak = crate::dsp::db(x.iter().fold(0.0f32, |a, v| a.max(v.abs())));
        if best.is_none_or(|b| level > b.1) {
            best = Some((secs, level, clips, peak));
        }
    }
    let (secs, level, clips, _) = best.unwrap_or((0.0, -120.0, 0, -120.0));
    if secs < 0.6 {
        Err("I hardly heard you. Is the mic muted, or far away?".into())
    } else if clips > 0 {
        Err("Too loud: it clipped. Lower the mic's input level or lean back a little.".into())
    } else if if soft {
        level < SOFT_MIN_DB
    } else {
        analyze::too_quiet(level, floor_db)
    } {
        Err(format!(
            "Very quiet ({level:.0} dBFS). Move closer or raise the mic's input level."
        ))
    } else {
        Ok(format!("{secs:.1} s of talking, level {level:.0} dBFS"))
    }
}

/// Render the raw take (every chain off), find the talking, measure, check.
pub fn examine_take(c: &Control, t: u8, clip: Clip) -> Take {
    let clip = Arc::new(clip);
    let mut bare = c.clone();
    bare.voice = false;
    for m in &mut bare.mics {
        m.voice = false;
    }
    let raw = engine::render(&bare, clip.clone(), t);
    let seg = analyze::segment(&raw, clip.sr, QUIET_SECS);
    let mut m = analyze::measure(&raw, clip.sr, &seg, true);
    // A mic sampled at 16 kHz or less has nothing above 8 kHz, whatever the resampler left.
    if clip.rates.iter().any(|r| *r <= 16000) {
        m.narrowband = true;
    }
    let problems = analyze::check(&m, &seg);
    Take {
        clip,
        seg,
        raw,
        m,
        problems,
    }
}

/// Render the take with the layer as it is (`None`) or with `settings`, chain on.
pub fn render(c: &Control, t: u8, take: &Take, settings: Option<Settings>) -> Render {
    let mut pc = c.clone();
    if let (Some(s), Some((ls, _, on))) = (settings, pc.layer_mut(t)) {
        *ls = s;
        *on = true;
    }
    let audio = engine::render(&pc, take.clip.clone(), t);
    let mut m = analyze::measure(&audio, take.clip.sr, &take.seg, false);
    m.narrowband |= take.m.narrowband;
    let score = analyze::score(&m);
    let settings = pc.layer(t).map(|l| *l.0).unwrap_or_default();
    Render {
        settings,
        audio,
        m,
        score,
    }
}

/// Another active layer already suppresses noise: a second suppressor only adds
/// artefacts.
fn denoise_elsewhere(c: &Control, t: u8) -> bool {
    let on = |voice: bool, s: &Settings| voice && s.denoise.mode != Mode::Off;
    (t != MIX && on(c.voice, &c.settings))
        || c.mics
            .iter()
            .enumerate()
            .any(|(i, m)| i != t as usize && m.on && on(m.voice, &m.settings))
}

/// A profile to try: (id, name, voice settings).
pub type Choice = (String, String, Settings);

/// Every profile, built-in and the user's own.
pub fn choices(store: &Store) -> Vec<Choice> {
    store
        .list()
        .into_iter()
        .filter_map(|e| store.load(&e.id).ok().map(|p| (e.id, p.name, p.voice)))
        .collect()
}

/// The built-in profiles only.
#[cfg(test)]
pub fn builtins() -> Vec<Choice> {
    PRESETS
        .iter()
        .filter_map(|(slug, text)| {
            Profile::parse(text)
                .ok()
                .map(|p| (format!("builtin:{slug}"), p.name, p.voice))
        })
        .collect()
}

/// The highest low cut a built-in profile may bring to a deep voice. The score does
/// not look under 160 Hz, so it would not notice the voice being thinned.
fn low_cut_cap(pitch: Option<&analyze::Pitch>) -> Option<f32> {
    pitch
        .filter(|p| p.median_hz < DEEP_PITCH_HZ)
        .map(|p| ((p.low_hz * 0.9 / 5.0).floor() * 5.0).max(80.0))
}

/// A lower speech threshold for a quiet voice, so soft words are not taken for the
/// room: 15 dB under the voice, but 10 dB over the room. None when `now` will do.
fn speech_threshold(m: &Measures, now: f32) -> Option<f32> {
    let want = (m.speech_db - 15.0)
        .max(m.noise_floor_db + 10.0)
        .round()
        .max(-70.0);
    (m.speech_db < QUIET_VOICE_DB && want < now - 1.0).then_some(want)
}

/// The proposal: start from the current settings or a profile that clearly beats
/// them, then try each fix in chain order on the same take and keep it only if it
/// helps. Tone fixes that overshoot are tried again at half size.
pub fn plan(c: &Control, t: u8, take: &Take, profiles: &[Choice]) -> Plan {
    let now = render(c, t, take, None);
    let on = c.layer(t).is_some_and(|l| l.2);
    let from = if on { now.settings } else { Settings::default() };
    let start = if on {
        now.clone()
    } else {
        render(c, t, take, Some(from))
    };

    let cap = low_cut_cap(take.m.pitch.as_ref());
    let mut tried: Vec<(String, String, Render)> = std::thread::scope(|scope| {
        let jobs: Vec<_> = profiles
            .iter()
            .map(|(id, name, voice)| {
                let mut voice = *voice;
                if let Some(cap) = cap.filter(|_| id.starts_with("builtin:")) {
                    voice.hpf_hz = voice.hpf_hz.min(cap);
                }
                scope.spawn(move || (id.clone(), name.clone(), render(c, t, take, Some(voice))))
            })
            .collect();
        jobs.into_iter().filter_map(|j| j.join().ok()).collect()
    });
    tried.sort_by(|a, b| a.2.score.total_cmp(&b.2.score));
    let ranked = tried
        .iter()
        .map(|(id, name, r)| (id.clone(), name.clone(), r.score))
        .collect();
    let (base, mut cur) = match tried.into_iter().next() {
        Some((id, name, r)) if r.score < start.score - PRESET_MARGIN => (Some((id, name)), r),
        _ => (None, start),
    };

    let elsewhere = denoise_elsewhere(c, t);
    let start = cur.settings;
    let mut steps: Vec<Step> = Vec::new();
    // `micmic profile use` brings the profile's own low cut: say the eased one too.
    let eased = base.as_ref().filter(|(id, _)| {
        profiles
            .iter()
            .any(|p| &p.0 == id && p.2.hpf_hz > cur.settings.hpf_hz)
    });
    if eased.is_some() && cap.is_some() {
        steps.push(Step {
            fix: Suggestion {
                title: format!("Low cut eased to {:.0} Hz", cur.settings.hpf_hz),
                why: "Your voice is deep: the profile's low cut would thin it.".into(),
                changes: vec![analyze::Change {
                    path: "hpf_hz".into(),
                    value: json!(cur.settings.hpf_hz),
                }],
                aim: Aim::Voice,
            },
            before: cur.m.clone(),
            after: cur.m.clone(),
        });
    }
    for _ in 0..2 {
        let mut kept = false;
        let mut tried: Vec<Aim> = Vec::new();
        // Ask again after every kept fix: an earlier fix can settle a later one.
        while let Some(fix) = analyze::candidates(&take.m, &cur.m, &cur.settings, elsewhere)
            .into_iter()
            .find(|f| !tried.contains(&f.aim))
        {
            tried.push(fix.aim);
            let Ok(s) = analyze::apply(&cur.settings, &fix.changes) else {
                continue;
            };
            if s == cur.settings {
                continue;
            }
            let mut r = render(c, t, take, Some(s));
            // Kept when it moves what it aims at and the whole is no worse, or when
            // the whole is clearly better.
            let good = |r: &Render| {
                (analyze::helped(fix.aim, &cur.m, &r.m) && r.score <= cur.score + SLACK)
                    || r.score < cur.score - STEP_MARGIN
            };
            if !good(&r) && matches!(fix.aim, Aim::Region(_)) {
                r = render(c, t, take, Some(analyze::blend(&cur.settings, &s, 0.5)));
            }
            if !good(&r) {
                continue;
            }
            let changes = changes_between(&cur.settings, &r.settings);
            match steps.iter_mut().find(|st| st.fix.aim == fix.aim) {
                // A second pass on the same thing: one step, from the first before.
                Some(st) => {
                    for ch in changes {
                        st.fix.changes.retain(|x| x.path != ch.path);
                        st.fix.changes.push(ch);
                    }
                    st.after = r.m.clone();
                }
                None => steps.push(Step {
                    fix: Suggestion { changes, ..fix },
                    before: cur.m.clone(),
                    after: r.m.clone(),
                }),
            }
            cur = r;
            kept = true;
        }
        if !kept {
            break;
        }
    }
    if let Some(db) = speech_threshold(&take.m, cur.settings.min_speech_db) {
        let mut s = cur.settings;
        s.min_speech_db = db;
        let r = render(c, t, take, Some(s));
        steps.push(Step {
            fix: Suggestion {
                title: format!("Hear speech down to {db:.0} dB"),
                why: "Your voice is quiet: soft words would be taken for the room.".into(),
                changes: changes_between(&cur.settings, &r.settings),
                aim: Aim::Voice,
            },
            before: cur.m.clone(),
            after: r.m.clone(),
        });
        cur = r;
    }
    // Tone steps say how far they move in all.
    for st in &mut steps {
        if let Aim::Region(key) = st.fix.aim {
            let d = analyze::macro_gain(&cur.settings, key) - analyze::macro_gain(&start, key);
            st.fix.title = format!("{} {d:+.1} dB", analyze::control_name(key));
        }
    }
    Plan {
        now,
        from,
        base,
        ranked,
        steps,
        full: cur,
    }
}

/// Every leaf that differs, as changes from `a` to `b`.
fn changes_between(a: &Settings, b: &Settings) -> Vec<analyze::Change> {
    analyze::diff(a, b)
        .into_iter()
        .map(|(path, _, value)| analyze::Change { path, value })
        .collect()
}

/// How a fix moved what it aimed at, in words.
fn effect(aim: Aim, b: &Measures, a: &Measures) -> Option<String> {
    match aim {
        Aim::Noise => Some(format!(
            "room {:.0} -> {:.0} dB below the voice",
            b.snr_db, a.snr_db
        )),
        Aim::Sibilance => Some(format!(
            "\"s\" peaks {:.0} -> {:.0} dB",
            b.sibilance_db, a.sibilance_db
        )),
        Aim::Pops => Some(format!(
            "pops {:.0} -> {:.0} a minute",
            b.plosives_per_min, a.plosives_per_min
        )),
        Aim::Region(key) => {
            let r = |m: &Measures| {
                m.regions
                    .iter()
                    .find(|r| r.key == key)
                    .map(|r| (r.name, r.diff_db))
            };
            let ((name, x), (_, y)) = (r(b)?, r(a)?);
            Some(format!("{} {x:+.0} -> {y:+.0} dB", name.to_lowercase()))
        }
        Aim::Hum | Aim::Voice => None,
    }
}

pub fn findings_text(take: &Take, plan: &Plan) -> String {
    let mut s = String::new();
    for f in analyze::findings(&take.m, &plan.now.m) {
        s += &format!("  {:<4} {}\n", f.level, f.text);
    }
    for p in take.problems.iter().filter(|p| !p.redo) {
        s += &format!("  note {}\n", p.text);
    }
    s
}

/// `builtin:podcast` -> `podcast`: what `micmic profile use` takes.
fn short_id(id: &str) -> &str {
    id.split_once(':').map_or(id, |x| x.1)
}

/// The profiles that fit the take best, as one line.
fn best_fits(plan: &Plan) -> String {
    let r = Ranking {
        layer: String::new(),
        ranked: plan.ranked.iter().map(|r| (r.0.clone(), r.2)).collect(),
    };
    let best = r.best();
    plan.ranked
        .iter()
        .filter(|x| best.contains(&x.0.as_str()))
        .map(|x| x.1.clone())
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn plan_text(c: &Control, t: u8, plan: &Plan) -> String {
    let mut s = String::new();
    if !plan.ranked.is_empty() {
        s += &format!(
            "  Profiles that fit this take best: {} (marked * in `micmic profile list` and `micmic run`).\n",
            best_fits(plan)
        );
    }
    if plan.is_empty() {
        s += "  Nothing to change: the current settings already suit this take.\n";
        return s;
    }
    if let Some((_, name)) = &plan.base {
        s += &format!("  Start from the profile \"{name}\".\n");
    }
    if plan.steps.is_empty() {
        s += "  No further fixes needed.\n";
    }
    for (i, st) in plan.steps.iter().enumerate() {
        let fx = effect(st.fix.aim, &st.before, &st.after).unwrap_or_default();
        s += &format!("  {}. {:<34} {fx}\n", i + 1, st.fix.title);
    }
    s += &format!(
        "  Overall {:.1} -> {:.1} (lower is better). Strength: normal.\n",
        plan.now.score, plan.full.score
    );
    // One command a line: `&&` does not work in Windows PowerShell 5.
    s += "  Same by hand:\n";
    for cmd in commands(c, t, plan) {
        s += &format!("    {cmd}\n");
    }
    s
}

/// The proposal as micmic commands.
fn commands(c: &Control, t: u8, plan: &Plan) -> Vec<String> {
    let f = flag(c, t);
    let mut v = Vec::new();
    if let Some((id, _)) = &plan.base {
        v.push(format!("micmic profile use {}{f}", short_id(id)));
    }
    let ch: Vec<analyze::Change> = plan.steps.iter().flat_map(|s| s.fix.changes.clone()).collect();
    if !ch.is_empty() {
        v.push(format!("micmic set{f} {}", set_args(&ch)));
    }
    v
}

fn row(name: &str, cols: [String; 3]) -> String {
    format!("  {name:<28} {:>11} {:>11} {:>11}\n", cols[0], cols[1], cols[2])
}

/// The numbers behind the findings: raw mic, current settings, proposal.
pub fn details_text(take: &Take, plan: &Plan, shown: &Render) -> String {
    let ms = [&take.m, &plan.now.m, &shown.m];
    let col = |f: &dyn Fn(&Measures) -> String| [f(ms[0]), f(ms[1]), f(ms[2])];
    let mut s = String::from("\n");
    s += &row("", ["raw".into(), "now".into(), "proposed".into()]);
    s += &row("Talking level (dBFS)", col(&|m| format!("{:.1}", m.speech_db)));
    s += &row("Peak (dBFS)", col(&|m| format!("{:.1}", m.peak_db)));
    s += &row("Room (dBFS)", col(&|m| format!("{:.1}", m.noise_floor_db)));
    s += &row("Voice above room (dB)", col(&|m| format!("{:.1}", m.snr_db)));
    s += &row("\"s\" peaks (dB)", col(&|m| format!("{:.1}", m.sibilance_db)));
    s += &row("Pops a minute", col(&|m| format!("{:.0}", m.plosives_per_min)));
    for (i, r) in take.m.regions.iter().enumerate() {
        s += &row(
            &format!("{} vs speech (dB)", analyze::control_name(r.key)),
            col(&|m| {
                m.regions
                    .get(i)
                    .map_or("-".into(), |r| format!("{:+.1}", r.diff_db))
            }),
        );
    }
    s += &row(
        "Overall (lower is better)",
        [
            "".into(),
            format!("{:.1}", plan.now.score),
            format!("{:.1}", shown.score),
        ],
    );
    if let Some(p) = &take.m.pitch {
        s += &format!(
            "  Pitch {:.0} Hz typical ({:.0}-{:.0} Hz).\n",
            p.median_hz, p.low_hz, p.high_hz
        );
    }
    if !take.m.tones.is_empty() {
        let t: Vec<String> = take.m.tones.iter().map(|t| format!("{:.0} Hz", t.hz)).collect();
        s += &format!("  Steady tones in the pauses: {}.\n", t.join(", "));
    }
    s += &format!(
        "  {:.0} s recorded, {:.0} s of talking. Tone is against an average speech spectrum: trust your ears over it.\n",
        take.m.seconds, take.m.speech_seconds
    );
    s
}

/// The listening output: `phones`, else the system default, never a virtual cable
/// (that would play into the call).
fn output(host: &cpal::Host, phones: Option<&str>) -> Res<(String, cpal::Device)> {
    use cpal::traits::HostTrait;
    let (name, dev) = match phones {
        Some(q) => {
            let outs = devices::outputs(host);
            let (n, d) = devices::find(&outs, q).ok_or_else(|| format!("no output matches \"{q}\""))?;
            (n.clone(), d.clone())
        }
        None => {
            let d = host
                .default_output_device()
                .ok_or("no output device to listen on; pick one with --phones NAME")?;
            (devices::name_of(&d), d)
        }
    };
    if devices::is_virtual(&name) {
        return Err(format!(
            "\"{name}\" is a virtual cable, not something you can hear. Pick your headphones with `micmic doctor --phones NAME`."
        )
        .into());
    }
    Ok((name, dev))
}

/// The same few seconds, now and proposed, at the same level.
fn listen(name: &str, dev: &cpal::Device, take: &Take, now: &Render, proposed: &Render) -> Res<()> {
    let sr = take.clip.sr;
    let first = take.seg.speech.iter().position(|s| *s).unwrap_or(0) * take.seg.hop;
    let part = |r: &Render| -> Vec<f32> {
        let end = (first + (LISTEN_SECS * sr) as usize).min(r.audio.len());
        let g = crate::dsp::lin(LISTEN_DB - r.m.speech_db);
        let mut v: Vec<f32> = r.audio[first.min(end)..end].iter().map(|x| x * g).collect();
        let peak = v.iter().fold(0.0f32, |a, x| a.max(x.abs()));
        if peak > 0.95 {
            v.iter_mut().for_each(|x| *x *= 0.95 / peak);
        }
        v
    };
    println!("  Playing on {name}, both at the same loudness. Space or Esc stops.");
    let raw = keys::Raw::on()?;
    let stop = || {
        matches!(
            keys::poll(),
            Some(Key::Space | Key::Enter | Key::Quit | Key::Char('q'))
        )
    };
    print!("  now...");
    std::io::stdout().flush()?;
    let mut stopped = engine::play(dev, &part(now), sr, stop)?;
    if !stopped {
        std::thread::sleep(std::time::Duration::from_millis(400));
        print!(" proposed...");
        std::io::stdout().flush()?;
        stopped = engine::play(dev, &part(proposed), sr, stop)?;
    }
    drop(raw);
    println!(" {}.", if stopped { "stopped" } else { "done" });
    Ok(())
}

/// Write `settings` to the layer, keeping what was there for `--undo`. Returns the
/// changes as lines.
pub(crate) fn save(store: &Store, layer: &str, settings: Settings, profile: String) -> Res<Vec<String>> {
    let mut c = store.load_control();
    let t = if layer.is_empty() {
        MIX
    } else {
        c.target(layer)
            .ok_or_else(|| format!("{layer} is no longer in the config"))?
    };
    let bypassed = std::mem::take(&mut c.bypass);
    let (s, p, on) = c.layer_mut(t).ok_or("no such layer")?;
    let undo = Undo {
        layer: layer.into(),
        voice: *on,
        profile: p.clone(),
        settings: *s,
    };
    std::fs::create_dir_all(store.dir().join("doctor"))?;
    std::fs::write(undo_path(store), serde_json::to_string_pretty(&undo)?)?;
    let mut lines: Vec<String> = Vec::new();
    if !*on {
        lines.push("processing: off -> on".into());
    }
    lines.extend(
        analyze::diff(s, &settings)
            .into_iter()
            .map(|(k, a, b)| format!("{k}: {a} -> {b}")),
    );
    *s = settings;
    *p = profile;
    *on = true;
    if bypassed {
        lines.push("bypass: on -> off".into());
    }
    store.save_control(&c)?;
    Ok(lines)
}

fn undo_path(store: &Store) -> std::path::PathBuf {
    store.dir().join("doctor").join("undo.json")
}

/// `micmic doctor --undo`: put back what the last applied proposal replaced.
pub fn undo(store: &Store) -> Res<()> {
    let path = undo_path(store);
    let text = std::fs::read_to_string(&path)
        .map_err(|_| "nothing to undo: the doctor has not applied anything yet")?;
    let u: Undo = serde_json::from_str(&text)?;
    let mut c = store.load_control();
    let t = if u.layer.is_empty() {
        MIX
    } else {
        c.target(&u.layer)
            .ok_or_else(|| format!("{} is no longer in the config", u.layer))?
    };
    let (s, p, on) = c.layer_mut(t).ok_or("no such layer")?;
    *s = u.settings;
    *p = u.profile;
    *on = u.voice;
    store.save_control(&c)?;
    std::fs::remove_file(&path)?;
    println!(
        "Restored {} as it was before the doctor.",
        if u.layer.is_empty() {
            "the mixed mic"
        } else {
            &u.layer
        }
    );
    Ok(())
}

/// Changes as `KEY=VALUE` words, quoted for a shell where needed.
fn set_args(changes: &[analyze::Change]) -> String {
    changes
        .iter()
        .map(|c| match &c.value {
            Value::String(s) => format!("{}={s}", c.path),
            Value::Object(_) => format!("{}='{}'", c.path, c.value),
            v => format!("{}={v}", c.path),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A prompt for any AI chat: what micmic is, how to change it from the command
/// line, every option with its range, the profiles, the current settings, the
/// doctor's own proposal, and last the measurements.
pub fn prompt(c: &Control, t: u8, take: &Take, plan: &Plan) -> String {
    let target = flag(c, t);
    let presets: String = PRESETS
        .iter()
        .filter_map(|(slug, text)| Profile::parse(text).ok().map(|p| (slug, p)))
        .map(|(slug, p)| format!("- {slug}: {}\n", p.description))
        .collect();
    let proposal = if plan.is_empty() {
        "(no change: the current settings already suit the take)".to_string()
    } else {
        commands(c, t, plan).join("\n")
    };
    let problems: String = take.problems.iter().map(|p| format!("- {}\n", p.text)).collect();
    let setup = json!({
        "mode": if c.blend { "overlay" } else if c.auto { "auto" } else { "fixed" },
        "mics": c.mics.len(),
    });
    let on = c.layer(t).is_some_and(|l| l.2);
    format!(
        r#"I use micmic, an open-source command-line voice processor, between my microphone and my call apps. Please suggest settings that make my voice clear and pleasant on calls. Explain each change in one short line.

## How micmic is configured
- Layers: each mic has its own voice settings, then the mics are mixed (auto picks the clearest), then the "mixed mic" layer processes what goes out. I am tuning {layer}.
- Change a setting (applies live): micmic set{target} KEY=VALUE [KEY=VALUE ...]
- Start from a built-in profile: micmic profile use NAME{target}
- Save the result as my own profile: micmic profile save "My voice"{target}
- Undo by going back to a profile, e.g. micmic profile use neutral{target}
- A whole profile can also be imported from a JSON file with micmic profile import FILE, in this form:
  {{"format":"micmic-profile","version":1,"name":"...","description":"...","voice":{{ KEY: VALUE, ... }}}}
  where "voice" holds only the keys that differ from the defaults (nested as in the dotted keys).

Voice chain, in order: {chain}

## Settings (KEY, allowed range, meaning)
{table}
## Built-in profiles
{presets}
## My current settings for this layer (KEY = VALUE){off}
{current}
## micmic's own proposal (tested on my recording: each fix was kept only if it measured better)
{proposal}

## Measurements
I read five test lines after {quiet} s of silence. "raw" is the microphone with all processing off, "now" is with my current settings, "proposed" with micmic's proposal. Tone values are relative to an average speech spectrum (Byrne 1994), overall level removed. Sample rate {sr} Hz.
{problems}{measures}

## What I need from you
Be conservative: few changes, cuts of at most 6 dB, boosts of at most 3 dB, cut before you boost, and do not boost what is missing because of the microphone itself (for example above 8 kHz on a narrow-band mic). Clipping and a very quiet raw level are fixed at the mic or in the system sound settings, not here; say so if you see them.
Answer with:
1. One short paragraph on how my voice and room sound now.
2. One shell code block with the micmic commands to run, in order. Use only the keys listed above. Start with a built-in profile if one fits.
3. What to listen for to judge whether it worked.
"#,
        layer = if t == MIX {
            "the mixed mic (the output)".to_string()
        } else {
            format!("one mic ({})", c.mics[t as usize].name)
        },
        chain = options::CHAIN,
        table = options::table(options::VOICE),
        off = if on {
            ""
        } else {
            " (processing is off for this layer now)"
        },
        current = cli::settings_lines(&plan.from, false),
        quiet = QUIET_SECS,
        sr = SR,
        measures = serde_json::to_string_pretty(&json!({
            "raw": analyze::measures_json(&take.m),
            "now": analyze::measures_json(&plan.now.m),
            "proposed": analyze::measures_json(&plan.full.m),
            "setup": setup,
        }))
        .unwrap_or_default(),
    )
}

/// Put text on the clipboard with the system's own tool. False when none worked.
fn to_clipboard(text: &str) -> bool {
    let tools: &[(&str, &[&str])] = if cfg!(target_os = "macos") {
        &[("pbcopy", &[])]
    } else if cfg!(windows) {
        &[("clip", &[])]
    } else {
        &[
            ("wl-copy", &[]),
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
        ]
    };
    // A test must not replace the clipboard.
    if crate::simulated().is_some() {
        return false;
    }
    for (cmd, args) in tools {
        let Ok(mut child) = std::process::Command::new(cmd)
            .args(*args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        else {
            continue;
        };
        let wrote = child
            .stdin
            .take()
            .is_some_and(|mut i| i.write_all(text.as_bytes()).is_ok());
        if wrote && child.wait().is_ok_and(|s| s.success()) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyze::tests::voice;
    use crate::dsp::biquad::{Biquad, Coefs, Kind};

    /// A voice-like test signal after the quiet start: harmonics of 120 Hz in
    /// syllable bursts, with a little noise throughout.
    fn speech(secs: f32) -> Vec<f32> {
        let sr = SR as f32;
        let mut seed = 11u32;
        (0..(secs * sr) as usize)
            .map(|i| {
                let t = i as f32 / sr;
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = 0.0005 * ((seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0);
                if t < QUIET_SECS {
                    return noise;
                }
                let env = if (t * 3.0).fract() < 0.7 { 0.05 } else { 0.001 };
                (1..40)
                    .map(|h| (std::f32::consts::TAU * 120.0 * h as f32 * t).sin() / h as f32)
                    .sum::<f32>()
                    * env
                    + noise
            })
            .collect()
    }

    fn one_mic() -> Control {
        Control {
            mics: vec![MicCfg {
                name: "m0".into(),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    fn clip(x: Vec<f32>) -> Clip {
        Clip {
            mics: vec![x],
            names: vec!["m0".into()],
            sr: SR as f32,
            ..Default::default()
        }
    }

    #[test]
    fn doctor_proposes_only_fixes_that_help_and_writes_a_prompt() {
        // A dull voice: the doctor should find it and propose something better.
        let mut x = speech(20.0);
        let mut lp = Biquad::new(Coefs::new(Kind::LowPass, SR as f32, 1500.0, 0.707, 0.0));
        x.iter_mut().for_each(|v| *v = lp.tick(*v));
        let c = one_mic();
        let take = examine_take(&c, MIX, clip(x));
        assert!(!take.problems.iter().any(|p| p.redo), "{:?}", take.problems);
        let p = plan(&c, MIX, &take, &builtins());
        assert_eq!(p.now.audio.len(), take.raw.len());
        assert!(!p.is_empty());
        assert!(p.full.score < p.now.score, "{} vs {}", p.full.score, p.now.score);
        for st in &p.steps {
            assert!(!st.fix.changes.is_empty(), "{}", st.fix.title);
        }
        let text = plan_text(&c, MIX, &p);
        assert!(text.contains("Overall"));
        assert!(text.contains("micmic "));
        let pr = prompt(&c, MIX, &take, &p);
        assert!(pr.contains("micmic set KEY=VALUE"));
        assert!(pr.contains("macros.presence.gain_db"));
        assert!(pr.contains("\"proposed\""));
        assert!(pr.find("## Measurements").unwrap() > pr.find("## Settings").unwrap());
        assert!(!pr.contains("m0\""), "no device name for the mixed mic");
        assert!(details_text(&take, &p, &p.full).contains("proposed"));
    }

    #[test]
    fn a_noisy_room_gets_noise_suppression_that_measures_better() {
        let mut seed = 5u32;
        let x: Vec<f32> = speech(20.0)
            .into_iter()
            .map(|v| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                v + 0.016 * ((seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0)
            })
            .collect();
        let c = one_mic();
        let take = examine_take(&c, MIX, clip(x));
        assert!(take.m.snr_db < 25.0, "{}", take.m.snr_db);
        let p = plan(&c, MIX, &take, &builtins());
        let text = plan_text(&c, MIX, &p);
        // From a fix or a built-in profile: either way it is on and measures quieter.
        assert_ne!(p.full.settings.denoise.mode, Mode::Off, "{text}");
        assert!(p.full.m.snr_db >= p.now.m.snr_db + 3.0, "{text}");
        assert!(p.full.score < p.now.score, "{text}");
        // Tone steps only for regions that were still off when they were tried.
        for st in &p.steps {
            if let Aim::Region(key) = st.fix.aim {
                let before = st.before.regions.iter().find(|r| r.key == key).unwrap();
                assert!(before.diff_db.abs() > 4.0, "{text}");
            }
        }
    }

    #[test]
    fn a_take_spoken_over_the_quiet_start_goes_back() {
        let x: Vec<f32> = (0..(SR as usize * 15))
            .map(|i| {
                let t = i as f32 / SR as f32;
                if (t * 3.0).fract() < 0.7 {
                    0.05 * (std::f32::consts::TAU * 150.0 * t).sin()
                } else {
                    0.0005
                }
            })
            .collect();
        let take = examine_take(&one_mic(), MIX, clip(x));
        assert!(
            take.problems
                .iter()
                .any(|p| p.redo && p.text.contains("quiet start"))
        );
    }

    #[test]
    fn each_line_is_checked_as_it_is_recorded() {
        let floor = -66.0;
        let talk = speech(QUIET_SECS + 4.0)[(QUIET_SECS * SR as f32) as usize..].to_vec();
        assert!(judge(&clip(talk.clone()), floor, false).is_ok());
        let silent = vec![0.0005; SR as usize * 3];
        assert!(
            judge(&clip(silent), floor, false)
                .unwrap_err()
                .contains("hardly heard")
        );
        let quiet: Vec<f32> = talk.iter().map(|v| v * 0.08).collect();
        assert!(judge(&clip(quiet), floor, false).unwrap_err().contains("quiet"));
        let loud: Vec<f32> = talk.iter().map(|v| (v * 40.0).clamp(-1.0, 1.0)).collect();
        assert!(judge(&clip(loud), floor, false).unwrap_err().contains("clipped"));
    }

    /// `x` scaled so that its talking sits near `db` dBFS.
    fn at_level(x: &[f32], db: f32) -> Vec<f32> {
        let talk = &x[(QUIET_SECS * SR as f32) as usize..];
        let now = crate::dsp::rms_db(&talk[..(0.2 * SR as f32) as usize]);
        x.iter().map(|v| v * crate::dsp::lin(db - now)).collect()
    }

    #[test]
    fn a_soft_line_and_a_soft_voice_in_a_quiet_room_are_accepted() {
        let x = speech(QUIET_SECS + 4.0);
        let talk = |db| clip(at_level(&x, db)[(QUIET_SECS * SR as f32) as usize..].to_vec());
        // The soft line may be quieter than the others.
        assert!(judge(&talk(-50.0), -66.0, false).is_err());
        assert!(judge(&talk(-50.0), -66.0, true).is_ok());
        assert!(judge(&talk(-58.0), -80.0, true).is_err());
        // A soft voice far above a quiet room is usable; in a louder room it is not.
        assert!(judge(&talk(-47.0), -85.0, false).is_ok());
        assert!(judge(&talk(-47.0), -66.0, false).is_err());
        assert!(!analyze::too_quiet(-44.0, -50.0), "as before above -45");
    }

    #[test]
    fn a_long_pause_in_a_line_does_not_end_it() {
        // Half a line, 2.5 s of pause, the other half, then silence.
        let talk = &speech(QUIET_SECS + 2.0)[(QUIET_SECS * SR as f32) as usize..];
        let gap = |secs: f32| vec![0.0005f32; (secs * SR as f32) as usize];
        let x = [talk, &gap(2.5), talk, &gap(5.0)].concat();
        let (hop, mut pause) = (SR as usize / 50, LineStop::default());
        let at = x
            .chunks(hop)
            .position(|c| pause.tick(crate::dsp::rms_db(c), -66.0, 0.02))
            .map(|i| i as f32 * 0.02)
            .expect("it does stop");
        assert!(at > 6.5 && at < 10.0, "{at}");
        assert!(ANY_LANGUAGE.contains("Any language"));
    }

    #[test]
    fn a_deep_voice_keeps_its_lows_under_a_built_in_profile() {
        let low = |f0| {
            examine_take(
                &one_mic(),
                MIX,
                clip(crate::analyze::tests::after_quiet(voice(f0, 12.0, None))),
            )
        };
        let mut bright = Settings {
            hpf_hz: 140.0,
            ..Default::default()
        };
        bright.macros.presence.gain_db = 6.0;
        bright.macros.air.gain_db = 3.0;
        let choice = |id: &str| vec![(id.to_string(), "Bright".to_string(), bright)];
        let c = one_mic();
        let mut take = low(90.0);
        // Make the profile clearly better, so it is the one proposed.
        let mut lp = Biquad::new(Coefs::new(Kind::LowPass, SR as f32, 1500.0, 0.707, 0.0));
        let dull: Vec<f32> = take.clip.mics[0].iter().map(|v| lp.tick(*v)).collect();
        take = examine_take(&c, MIX, clip(dull));
        let p = plan(&c, MIX, &take, &choice("builtin:bright"));
        assert!(p.base.is_some(), "{:?} vs {}", p.ranked, p.now.score);
        assert!(p.full.settings.hpf_hz <= 100.0, "{}", p.full.settings.hpf_hz);
        assert!(commands(&c, MIX, &p).iter().any(|s| s.contains("hpf_hz=80")));
        // A user's own profile is theirs.
        let p = plan(&c, MIX, &take, &choice("user:bright"));
        assert_eq!(p.full.settings.hpf_hz, 140.0);
    }

    #[test]
    fn a_quiet_voice_gets_a_lower_speech_threshold() {
        let c = one_mic();
        let x = at_level(&speech(20.0), -43.0);
        let x: Vec<f32> = x
            .iter()
            .enumerate()
            .map(|(i, v)| if i < SR as usize * 3 { v * 0.05 } else { *v })
            .collect();
        let take = examine_take(&c, MIX, clip(x));
        let p = plan(&c, MIX, &take, &[]);
        assert!(
            p.full.settings.min_speech_db < -55.0,
            "{} {:?}",
            p.full.settings.min_speech_db,
            take.m.speech_db
        );
        assert!(commands(&c, MIX, &p).iter().any(|s| s.contains("min_speech_db=")));
    }

    #[test]
    fn an_ordinary_voice_is_tuned_as_before() {
        let c = one_mic();
        for f0 in [120.0, 210.0] {
            let x = crate::analyze::tests::after_quiet(voice(f0, 12.0, None));
            let take = examine_take(&c, MIX, clip(x));
            let p = plan(&c, MIX, &take, &builtins());
            assert_eq!(p.full.settings.min_speech_db, -52.0, "{f0}");
            assert!(!p.steps.iter().any(|s| s.fix.aim == Aim::Voice), "{f0}");
            // Every built-in is ranked as it ships: nothing eased.
            for (id, _, voice) in builtins() {
                let score = p.ranked.iter().find(|r| r.0 == id).unwrap().2;
                assert_eq!(score, render(&c, MIX, &take, Some(voice)).score, "{f0} {id}");
            }
        }
    }

    #[test]
    fn lines_join_into_one_take_and_the_last_can_be_redone() {
        let mut t = Takes::default();
        t.push("room", clip(vec![0.1; 480]));
        t.push("read", clip(vec![0.2; 960]));
        t.push("s", clip(vec![0.3; 960]));
        assert_eq!(t.clip().mics[0].len(), 480 + 960 * 2);
        assert!(t.has("s") && !t.has("pb"));
        assert_eq!(t.clip().mics[0][0], 0.0, "faded in");
        t.drop_last();
        assert_eq!(t.clip().mics[0].len(), 480 + 960);
        assert!(!t.has("s"));
    }

    #[test]
    fn a_short_take_asks_for_more_and_never_twice() {
        let c = one_mic();
        let x = speech(QUIET_SECS + 9.0);

        let take = examine_take(&c, MIX, clip(x.clone()));
        let p = plan(&c, MIX, &take, &[]);
        let mut t = Takes::default();
        t.push("room", clip(x));
        let u = unsure(&take, &p, &t);
        assert!(u.contains(&4), "free talk for a short take: {u:?}");
        assert!(u.len() <= 2);
        t.push(DRILLS[4].0, clip(vec![0.0; 10]));
        assert!(!unsure(&take, &p, &t).contains(&4), "not again once recorded");
        for i in 0..DRILLS.len() {
            assert_eq!(drill_lines(i).len(), 2);
        }
    }

    #[test]
    fn apply_and_undo_round_trip() {
        let dir = std::env::temp_dir().join(format!("micmic-doctor-{}", std::process::id()));
        let store = Store::new(dir.clone());
        let mut c = one_mic();
        c.settings.hpf_hz = 90.0;
        store.save_control(&c).unwrap();
        let mut s = c.settings;
        s.hpf_hz = 120.0;
        let lines = save(&store, "", s, String::new()).unwrap();
        assert!(lines.iter().any(|l| l.starts_with("hpf_hz")), "{lines:?}");
        assert_eq!(store.load_control().settings.hpf_hz, 120.0);
        assert!(store.load_control().voice);
        undo(&store).unwrap();
        let back = store.load_control();
        assert_eq!(back.settings.hpf_hz, 90.0);
        assert_eq!(back.voice, c.voice);
        assert!(undo(&store).is_err(), "nothing left to undo");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn suggestions_become_shell_words() {
        let ch = vec![
            analyze::Change {
                path: "denoise.mode".into(),
                value: json!("rnnoise"),
            },
            analyze::Change {
                path: "denoise.amount".into(),
                value: json!(85.0),
            },
            analyze::Change {
                path: "eq.2".into(),
                value: json!({"on": true}),
            },
        ];
        assert_eq!(
            set_args(&ch),
            "denoise.mode=rnnoise denoise.amount=85.0 eq.2='{\"on\":true}'"
        );
    }
}
