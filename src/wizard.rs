//! First-run setup, shown by `micmic` when there is no config.json yet (and by `w`
//! on the home screen): virtual mic, mic with live meters, voice tune, start at
//! login, then save, start and check that micmic really runs before saying so.
//!
//! The step logic (`press`, `verify`) is pure; `run` draws on the screen `home`
//! already holds.

use crate::autostart::{self, Login};
use crate::check;
use crate::devices::{self, is_cable};
use crate::engine::{self, Control, Res};
use crate::home::{self, Line, Style, bold, plain, wrap};
use crate::keys::{self, Key};
use crate::service::{self, Status};
use crate::store::Store;
use crate::ui::{self, Panel};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Driver,
    Mic,
    Tune,
    Login,
}

impl Step {
    fn title(self) -> String {
        let (n, name) = match self {
            Step::Driver => (1, "Virtual mic"),
            Step::Mic => (2, "Your mic"),
            Step::Tune => (3, "Tune your voice"),
            Step::Login => (4, "Start at login"),
        };
        format!("micmic setup {n}/4: {name}")
    }

    fn keys(self) -> &'static str {
        match self {
            Step::Driver => "Enter check again  Esc leave setup",
            Step::Mic => "↑/↓ choose  Enter next  Esc leave setup",
            Step::Tune => "Enter tune now  s skip  Esc leave setup",
            Step::Login => "Enter/y yes  n no  Esc leave setup",
        }
    }
}

/// What a key asks for.
#[derive(Debug, PartialEq)]
pub enum Press {
    Stay,
    Leave,
    /// Driver: look again.
    Recheck,
    /// Mic: move the highlight to.
    Move(usize),
    /// Mic: take the highlighted one.
    Take(usize),
    Tune,
    SkipTune,
    /// Start at login or not; then save and start.
    Finish(bool),
}

/// `cur`, `len`: the highlight and length of the mic list ("Automatic" first).
pub fn press(step: Step, k: Key, cur: usize, len: usize) -> Press {
    if matches!(k, Key::Quit | Key::Char('q')) {
        return Press::Leave;
    }
    match (step, k) {
        (Step::Driver, Key::Enter | Key::Space) => Press::Recheck,
        (Step::Mic, Key::Up | Key::Left) => Press::Move(crate::cli::ring(Some(cur), len, -1)),
        (Step::Mic, Key::Down | Key::Right) => Press::Move(crate::cli::ring(Some(cur), len, 1)),
        (Step::Mic, Key::Enter | Key::Space) => Press::Take(cur),
        (Step::Tune, Key::Enter | Key::Char('y')) => Press::Tune,
        (Step::Tune, Key::Char('s' | 'n')) => Press::SkipTune,
        // Yes is the default.
        (Step::Login, Key::Enter | Key::Char('y')) => Press::Finish(true),
        (Step::Login, Key::Char('n')) => Press::Finish(false),
        _ => Press::Stay,
    }
}

/// Does the status prove that callers get micmic with `c`, saved at `saved_at`?
/// The name of the microphone to pick, or why not (yet).
pub fn verify(s: Option<&Status>, c: &Control, saved_at: u64) -> Result<String, String> {
    let s = s.ok_or("micmic is not running.")?;
    if s.updated <= saved_at {
        return Err("No sign of life from micmic since saving.".into());
    }
    if !s.waiting.is_empty() {
        return Err(format!("micmic is waiting for devices: {}", s.waiting));
    }
    if !check::reaches_callers(&s.output, &c.out) {
        return Err(format!(
            "micmic plays to {:?}, which callers do not get.",
            s.output
        ));
    }
    if s.muted {
        return Err("micmic is muted: `micmic unmute` turns it on.".into());
    }
    let fixed = (!c.auto && !c.blend).then(|| c.mics.get(c.fixed)).flatten();
    if !home::applied(s, c) || fixed.is_some_and(|m| m.name != s.mic) {
        return Err("The running micmic has not taken up these settings.".into());
    }
    if s.in_db <= -99.0 {
        return Err(if cfg!(target_os = "macos") {
            "micmic runs but hears only silence: allow the microphone in System Settings > \
             Privacy & Security > Microphone, and check the mic is not muted."
                .into()
        } else {
            "micmic runs but hears only silence: check the mic is not muted and that apps may \
             use it (the system's privacy settings)."
                .into()
        });
    }
    Ok(service::call_mic(&s.output))
}

fn body(text: &str, style: Style, w: usize) -> impl Iterator<Item = Line> {
    wrap(text, w, 8).into_iter().map(move |text| Line { style, text })
}

fn width() -> usize {
    ui::inner(home::term_size().0)
}

fn show(title: String, lines: Vec<Line>, keys: &'static str) {
    let p = Panel {
        title,
        body: lines,
        keys,
    };
    home::draw_with(|f| ui::panel(f, &p));
}

/// The lines of the mic step. `levels`: one per mic of `mics`, dBFS.
pub fn mic_lines(mics: &[String], levels: &[f32], cur: usize, note: &str, w: usize) -> Vec<Line> {
    let mut v: Vec<Line> = body("Talk as you do on calls; the bars move.", Style::Plain, w).collect();
    v.push(plain(""));
    let item = |i: usize, text: String| {
        let text = format!("{} {text}", if i == cur { ">" } else { " " });
        if i == cur {
            Line {
                style: Style::Selected,
                text: format!("{text:<w$}"),
            }
        } else {
            plain(text)
        }
    };
    v.push(item(0, "Automatic (recommended)".into()));
    let name_w = w.saturating_sub(24).clamp(12, 34);
    for (i, m) in mics.iter().enumerate() {
        let name: String = m.chars().take(name_w).collect();
        let level = levels.get(i).copied().unwrap_or(f32::NEG_INFINITY);
        v.push(item(i + 1, format!("{name:<name_w$} {}", home::level(level))));
    }
    v.push(plain(""));
    v.extend(body(note, Style::Dim, w));
    v
}

/// The end of the setup, from what `verify` found.
pub fn done_lines(r: &Result<String, String>, login: bool, w: usize) -> Vec<Line> {
    match r {
        Ok(mic) => {
            let mut v: Vec<Line> = body(
                &format!("Done, pick \"{mic}\" as the microphone in your call app."),
                Style::Bold,
                w,
            )
            .collect();
            v.push(plain(""));
            v.extend(body(
                if login {
                    "micmic is running and starts at every login. Nothing else to do."
                } else {
                    "micmic is running. It does not start at login: after a restart, run `micmic start`."
                },
                Style::Plain,
                w,
            ));
            v.extend(body(
                "Turn off noise suppression and automatic volume in the call app: micmic does both.",
                Style::Dim,
                w,
            ));
            v
        }
        Err(why) => {
            let mut v = vec![bold("Not done yet."), plain("")];
            v.extend(body(why, Style::Plain, w));
            v.push(plain(""));
            v.extend(body("`micmic check` shows what is wrong.", Style::Dim, w));
            v
        }
    }
}

/// How the setup ended.
pub enum End {
    Done(String),
    Left,
}

/// Wait for a key on a still screen; `None` to redraw.
fn key() -> Res<Option<Key>> {
    Ok(keys::wait_for(Duration::from_millis(250))?)
}

/// Run the steps. The home screen's terminal is up.
pub fn run(host: &cpal::Host, store: &Store) -> Res<End> {
    let mut c = store.read_control()?;
    if !driver(host)? {
        return Ok(End::Left);
    }
    let inputs = crate::real_inputs(host);
    crate::settle_mics(&mut c, &inputs);
    // A headphone output saved earlier would not reach callers.
    if !is_cable(&c.out) {
        c.out.clear();
    }
    if !mic(host, &mut c)? {
        return Ok(End::Left);
    }
    loop {
        let w = width();
        let mut v: Vec<Line> = body(
            "micmic can record you once (a few minutes), measure your voice and propose the best \
             settings. You can also do it later with t.",
            Style::Plain,
            w,
        )
        .collect();
        v.push(plain(""));
        v.extend(body("Recommended.", Style::Dim, w));
        show(Step::Tune.title(), v, Step::Tune.keys());
        let Some(k) = key()? else { continue };
        match press(Step::Tune, k, 0, 0) {
            Press::Tune => {
                tune(host, store, &mut c)?;
                break;
            }
            Press::SkipTune => break,
            Press::Leave => return Ok(End::Left),
            _ => {}
        }
    }
    let login = loop {
        let w = width();
        let v: Vec<Line> = body(
            "Run micmic in the background every time you log in? Then this is set up once and \
             for all. (Yes is the default.)",
            Style::Plain,
            w,
        )
        .collect();
        show(Step::Login.title(), v, Step::Login.keys());
        let Some(k) = key()? else { continue };
        match press(Step::Login, k, 0, 0) {
            Press::Finish(login) => break login,
            Press::Leave => return Ok(End::Left),
            _ => {}
        }
    };
    finish(store, &c, login)
}

/// Step 1: a virtual mic to write to, with the fix when there is none.
fn driver(host: &cpal::Host) -> Res<bool> {
    let pactl = check::pactl_works();
    let look = || {
        #[cfg(target_os = "macos")]
        let _ = crate::mac_mic::ensure(false);
        let outs: Vec<String> = devices::outputs(host).into_iter().map(|(n, _)| n).collect();
        check::driver_ok(&outs, pactl || check::pactl_works())
    };
    let mut ok = look();
    let mut again = false;
    while !ok {
        let w = width();
        let mut v: Vec<Line> = body(
            "Call apps need a virtual microphone to pick. None is installed. Fix:",
            Style::Plain,
            w,
        )
        .collect();
        v.push(plain(""));
        v.extend(body(check::driver_fix(), Style::Bold, w));
        if again {
            v.push(plain(""));
            v.extend(body("Still not there.", Style::Dim, w));
        }
        show(Step::Driver.title(), v, Step::Driver.keys());
        let Some(k) = key()? else { continue };
        match press(Step::Driver, k, 0, 0) {
            Press::Recheck => {
                ok = look();
                again = true;
            }
            Press::Leave => return Ok(false),
            _ => {}
        }
    }
    Ok(true)
}

/// Step 2: pick the mic while its level shows. False when the setup was left.
fn mic(host: &cpal::Host, c: &mut Control) -> Res<bool> {
    // The highlight; until the mics are listed, the one in use now.
    let mut highlight = None;
    loop {
        let mut all = c.clone();
        all.mics = crate::reselect(&c.mics, &crate::real_inputs(host));
        let (devs, _) = crate::mic_devs(host, &all);
        let names: Vec<String> = devs.iter().map(|d| d.name.clone()).collect();
        let len = names.len() + 1;
        let mut cur = highlight.unwrap_or_else(|| {
            let fixed = (!c.auto && !c.blend).then(|| c.mics.get(c.fixed)).flatten();
            fixed
                .and_then(|m| names.iter().position(|n| *n == m.name))
                .map_or(0, |i| i + 1)
        });
        cur = cur.min(len - 1);
        let mut chosen = None;
        let mut leave = false;
        let note = "Bars stay empty? Check the mic is not muted and this terminal may use it.";
        let mut on_key = |k: Key, cur: &mut usize| match press(Step::Mic, k, *cur, len) {
            Press::Move(to) => {
                *cur = to;
                false
            }
            Press::Take(i) => {
                chosen = Some(i);
                true
            }
            Press::Leave => {
                leave = true;
                true
            }
            _ => false,
        };
        let draw = |levels: &[f32], cur: usize, note: &str| {
            let v = mic_lines(&names, levels, cur, note, width());
            show(Step::Mic.title(), v, Step::Mic.keys());
        };
        let recorded = if devs.is_empty() {
            Err("No mic is connected. Plug one in.".into())
        } else {
            // Metering only: the audio is thrown away, a minute at a time.
            engine::record(&devs, 60.0, 48_000, |_, levels| {
                let db: Vec<f32> = levels.iter().map(|l| l.rms_db).collect();
                while let Some(k) = keys::poll() {
                    if on_key(k, &mut cur) {
                        return false;
                    }
                }
                draw(&db, cur, note);
                true
            })
            .map(|_| ())
        };
        if let Err(e) = recorded {
            // No meters: the mic can still be picked.
            let note = e.to_string();
            loop {
                draw(&[], cur, &note);
                if let Some(k) = key()?
                    && on_key(k, &mut cur)
                {
                    break;
                }
                // Look again: a mic may have been plugged in.
                if names.is_empty() && crate::real_inputs(host).len() > names.len() {
                    break;
                }
            }
        }
        highlight = Some(cur);
        if leave {
            return Ok(false);
        }
        if let Some(i) = chosen {
            let name = i.checked_sub(1).and_then(|k| names.get(k));
            home::put_mic(c, name.map(String::as_str))?;
            return Ok(true);
        }
    }
}

/// Step 3: the doctor, on the normal screen. It tunes what is saved, so the mic
/// picked so far is saved first; `c` takes up what the doctor applied.
fn tune(host: &cpal::Host, store: &Store, c: &mut Control) -> Res<()> {
    store.save_control(c)?;
    home::restore();
    println!();
    let r = crate::doctor::run(
        host,
        store,
        crate::doctor::Opts {
            mic: Some("mix"),
            phones: None,
        },
    );
    if let Err(e) = &r {
        println!("\n{e}");
    }
    println!("\nPress any key to go on with the setup.");
    let _ = keys::wait();
    home::enter()?;
    *c = store.read_control()?;
    Ok(())
}

/// Save, set start at login, start, and wait for proof that it works.
fn finish(store: &Store, c: &Control, login: bool) -> Res<End> {
    loop {
        let w = width();
        show(
            Step::Login.title(),
            body(
                "Saving, starting micmic and checking that it works…",
                Style::Plain,
                w,
            )
            .collect(),
            "",
        );
        let r = start(store, c, login);
        loop {
            let w = width();
            let keys = if r.is_ok() {
                "Enter go to micmic"
            } else {
                "r try again  Enter go to micmic"
            };
            show("micmic setup".into(), done_lines(&r, login, w), keys);
            match key()? {
                Some(Key::Char('r')) if r.is_err() => break,
                Some(Key::Enter | Key::Quit | Key::Char('q')) => {
                    return Ok(match &r {
                        Ok(mic) => End::Done(format!(
                            "Done, pick \"{mic}\" as the microphone in your call app."
                        )),
                        Err(why) => End::Done(format!("Setup not finished: {why}")),
                    });
                }
                _ => {}
            }
        }
    }
}

/// The name of the call mic once micmic verifiably runs with `c`, else why not.
fn start(store: &Store, c: &Control, login: bool) -> Result<String, String> {
    // Muting is left as it is on disk: `micmic unmute` before a retry must hold.
    let mut c = c.clone();
    c.muted = store.read_control()?.muted;
    let c = &c;
    store.save_control(c)?;
    let saved_at = service::now();
    let now = autostart::state().map_err(|e| e.to_string())?;
    let login_err = if login && now != Login::On {
        autostart::turn_on(store).err()
    } else if !login && now != Login::Off {
        autostart::turn_off(store).err()
    } else {
        None
    };
    service::start(store).map_err(|e| e.to_string())?;
    let t = Instant::now();
    let proof = loop {
        let r = verify(service::status(store).as_ref(), c, saved_at);
        if r.is_ok() || t.elapsed() >= Duration::from_secs(8) {
            break r;
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    let mic = proof?;
    if let Some(e) = login_err {
        return Err(format!("micmic runs, but start at login failed: {e}"));
    }
    if login && autostart::state().map_err(|e| e.to_string())? != Login::On {
        return Err("micmic runs, but it will not start at login: see `micmic check`.".into());
    }
    Ok(mic)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::MicCfg;
    use crate::ui::tests::snapshot;

    #[test]
    fn keys_move_through_the_steps() {
        assert_eq!(press(Step::Driver, Key::Enter, 0, 0), Press::Recheck);
        assert_eq!(press(Step::Mic, Key::Down, 0, 3), Press::Move(1));
        assert_eq!(press(Step::Mic, Key::Up, 0, 3), Press::Move(2));
        assert_eq!(press(Step::Mic, Key::Enter, 2, 3), Press::Take(2));
        assert_eq!(press(Step::Tune, Key::Enter, 0, 0), Press::Tune);
        assert_eq!(press(Step::Tune, Key::Char('s'), 0, 0), Press::SkipTune);
        assert_eq!(
            press(Step::Login, Key::Enter, 0, 0),
            Press::Finish(true),
            "yes is the default"
        );
        assert_eq!(press(Step::Login, Key::Char('n'), 0, 0), Press::Finish(false));
        assert_eq!(press(Step::Login, Key::Char('x'), 0, 0), Press::Stay);
        for s in [Step::Driver, Step::Mic, Step::Tune, Step::Login] {
            assert_eq!(press(s, Key::Quit, 0, 1), Press::Leave);
        }
    }

    #[test]
    fn done_only_when_the_heartbeat_proves_it() {
        let c = Control {
            mics: vec![MicCfg {
                name: "USB Mic".into(),
                ..Default::default()
            }],
            auto: false,
            ..Default::default()
        };
        let good = Status {
            pid: 1,
            updated: 101,
            mode: "fixed".into(),
            mic: "USB Mic".into(),
            profile: c.profile.clone(),
            output: "BlackHole 2ch".into(),
            in_db: -45.0,
            ..Default::default()
        };
        assert_eq!(verify(Some(&good), &c, 100), Ok("BlackHole 2ch".into()));
        assert!(verify(None, &c, 100).is_err());
        let not = |change: fn(&mut Status), why: &str| {
            let mut s = good.clone();
            change(&mut s);
            let e = verify(Some(&s), &c, 100).unwrap_err();
            assert!(e.contains(why), "{e}");
        };
        not(|s| s.updated = 100, "since saving");
        not(|s| s.waiting = "no mic".into(), "waiting");
        not(|s| s.muted = true, "muted");
        not(|s| s.mic = "Other".into(), "settings");
        not(|s| s.bypass = true, "settings");
        not(|s| s.in_db = -120.0, "silence");
        if !cfg!(target_os = "linux") {
            not(|s| s.output = "Headphones".into(), "do not get");
        }
    }

    #[test]
    fn screens_at_80_by_24_and_narrow() {
        let mics = vec!["USB Mic".to_string(), "Built-in Microphone".to_string()];
        for (w, h) in [(80u16, 24u16), (40, 24)] {
            let p = Panel {
                title: Step::Mic.title(),
                body: mic_lines(&mics, &[-23.0, -48.0], 0, "note", ui::inner(w as usize)),
                keys: Step::Mic.keys(),
            };
            let s = snapshot(w, h, |f| ui::panel(f, &p));
            println!("{s}");
            for want in ["2/4", "> Automatic", "USB Mic", "-23 dBFS", "Esc leave setup"] {
                assert!(s.contains(want), "{want}\n{s}");
            }
            let p = Panel {
                title: "micmic setup".into(),
                body: done_lines(&Ok("MicMic".into()), true, ui::inner(w as usize)),
                keys: "Enter go to micmic",
            };
            let s = snapshot(w, h, |f| ui::panel(f, &p));
            println!("{s}");
            assert!(s.contains("Done, pick \"MicMic\""), "{s}");
        }
        let failed = done_lines(&Err("micmic is not running.".into()), true, 40);
        assert!(failed.iter().all(|l| !l.text.contains("Done, pick")));
        assert_eq!(failed[0].text, "Not done yet.");
    }
}
