//! `micmic doctor` in the terminal: the guided session, one key at a time.
//! The rules it follows are in `doctor`.

use crate::analyze;
use crate::cli;
use crate::devices;
use crate::doctor::*;
use crate::engine::{self, Control, Level, MAX_MICS, MIX, MicCfg, MicDev, Res};
use crate::keys::{self, Key};
use crate::store::{Ranking, Store};
use crate::take::{Clip, wav};
use std::io::{IsTerminal, Write};

/// Seconds of each version played when listening.
const LISTEN_SECS: f32 = 8.0;
/// Level both versions are played at, so the louder one does not win by being louder.
const LISTEN_DB: f32 = -20.0;

pub struct Opts<'a> {
    pub mic: Option<&'a str>,
    /// Output to listen on; the system default when none.
    pub phones: Option<&'a str>,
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

enum Flow {
    Next,
    Back,
    Quit,
}

/// Record `lines` one at a time (the room first, when the take is empty). False
/// when the user quit.
fn record_lines(devs: &[MicDev], takes: &mut Takes, lines: &[LineSpec]) -> Res<bool> {
    if takes.is_empty() {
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

/// `micmic doctor --undo`: put back what the last applied proposal replaced.
pub fn undo_cmd(store: &Store) -> Res<()> {
    let layer = undo(store)?;
    println!("Restored {layer} as it was before the doctor.");
    Ok(())
}
