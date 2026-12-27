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
use crate::home::{self, Line, Style, bold, plain, selected, wrap};
use crate::keys::{self, Key};
use crate::plain as lines;
use crate::service::{self, Status};
use crate::store::Store;
use crate::ui::{self, Button, Page, Part, Signal, Tone, button};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Driver,
    Mic,
    Tune,
    Login,
}

impl Step {
    const ALL: [(Step, &str); 4] = [
        (Step::Driver, "Virtual mic"),
        (Step::Mic, "Your mic"),
        (Step::Tune, "Your voice"),
        (Step::Login, "Start at login"),
    ];

    fn index(self) -> usize {
        Self::ALL.iter().position(|s| s.0 == self).unwrap_or(0)
    }

    fn title(self) -> String {
        format!("Step {} of 4: {}", self.index() + 1, Self::ALL[self.index()].1)
    }

    /// Where this step is among the four: done, here, to come.
    fn track(self, w: usize) -> Vec<Line> {
        let parts: Vec<String> = Self::ALL
            .iter()
            .enumerate()
            .map(|(i, (_, name))| {
                let mark = match i.cmp(&self.index()) {
                    std::cmp::Ordering::Less => "✓",
                    std::cmp::Ordering::Equal => "●",
                    std::cmp::Ordering::Greater => "○",
                };
                // Narrow windows keep the marks and this step's name.
                if w >= 64 || i == self.index() {
                    format!("{mark} {name}")
                } else {
                    mark.to_string()
                }
            })
            .collect();
        vec![Line {
            choice: None,
            style: Style::Dim,
            text: parts.join(" ─ "),
        }]
    }

    fn keys(self) -> &'static str {
        match self {
            Step::Driver => "←/→ choose  Enter press  Esc leave setup",
            Step::Mic => "↑/↓ choose  Enter next  Esc leave setup",
            Step::Tune => "←/→ choose  Enter press  s skip  b back  Esc leave setup",
            Step::Login => "←/→ choose  Enter press  y yes  n no  b back  Esc leave setup",
        }
    }

    /// The step's buttons, the recommended one first.
    fn buttons(self) -> Vec<Button> {
        match self {
            Step::Driver => vec![button("Check again", None), button("Leave setup", None)],
            Step::Mic => Vec::new(),
            Step::Tune => vec![
                button("Tune now", None),
                button("Skip for now", Some('s')),
                button("Back", Some('b')),
            ],
            Step::Login => vec![
                button("Yes, start at login", Some('y')),
                button("No", Some('n')),
                button("Back", Some('b')),
            ],
        }
    }
}

/// What a key asks for.
#[derive(Debug, PartialEq)]
pub enum Press {
    Stay,
    Leave,
    /// Tune, start at login: to the step before.
    Back,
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

/// `cur`, `len`: the highlight and length of the mic list ("Automatic" first), or of
/// the step's buttons.
pub fn press(step: Step, k: Key, cur: usize, len: usize) -> Press {
    if matches!(k, Key::Quit | Key::Char('q')) {
        return Press::Leave;
    }
    let chosen = matches!(k, Key::Enter | Key::Space);
    match (step, k) {
        (_, Key::Up | Key::Left) => Press::Move(crate::cli::ring(Some(cur), len, -1)),
        (_, Key::Down | Key::Right) => Press::Move(crate::cli::ring(Some(cur), len, 1)),
        (Step::Driver, _) if chosen && cur == 0 => Press::Recheck,
        (Step::Driver, _) if chosen => Press::Leave,
        (Step::Mic, _) if chosen => Press::Take(cur),
        (Step::Tune | Step::Login, Key::Char('b')) => Press::Back,
        (Step::Tune | Step::Login, _) if chosen && cur == 2 => Press::Back,
        (Step::Tune, Key::Char('y')) => Press::Tune,
        (Step::Tune, Key::Char('s' | 'n')) => Press::SkipTune,
        (Step::Tune, _) if chosen && cur == 0 => Press::Tune,
        (Step::Tune, _) if chosen => Press::SkipTune,
        // Yes is highlighted first, so Enter alone says yes.
        (Step::Login, Key::Char('y')) => Press::Finish(true),
        (Step::Login, Key::Char('n')) => Press::Finish(false),
        (Step::Login, _) if chosen => Press::Finish(cur == 0),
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
    Ok(s.call_mic())
}

fn body(text: &str, style: Style, w: usize) -> impl Iterator<Item = Line> {
    wrap(text, w, 8).into_iter().map(move |text| Line {
        style,
        text,
        choice: None,
    })
}

fn width() -> usize {
    ui::inner(home::term_size().0)
}

/// A step's page: where we are, what it says, its buttons.
pub fn step_page(step: Step, lines: Vec<Line>, cur: usize, w: usize) -> Page {
    let mut all = step.track(w);
    all.push(plain(""));
    all.extend(lines);
    Page {
        right: "setup".into(),
        title: step.title(),
        body: all.into_iter().map(Part::Text).collect(),
        buttons: step.buttons(),
        cur,
        keys: step.keys(),
        ..Default::default()
    }
}

/// The first step while there is no virtual mic.
pub fn driver_page(again: bool, cur: usize, w: usize) -> Page {
    let mut v: Vec<Line> = body(
        "No virtual microphone is installed yet. Call apps need one to pick, so micmic has \
         somewhere to send your voice. Fix:",
        Style::Plain,
        w,
    )
    .collect();
    v.push(plain(""));
    v.extend(body(check::driver_fix(), Style::Bold, w));
    if again {
        v.push(plain(""));
        v.extend(body("Still not there.", Style::Warn, w));
    }
    let mut p = step_page(Step::Driver, v, cur, w);
    p.body.push(Part::Text(plain("")));
    p.body.push(Part::Path(Signal {
        mic: "your mic".into(),
        voice: "cleans it".into(),
        call: "virtual mic".into(),
        flowing: false,
    }));
    p
}

pub fn tune_page(cur: usize, w: usize) -> Page {
    let mut v: Vec<Line> = body(
        "Make your voice sound its best? micmic records a few short lines, measures your voice and \
         suggests settings. It takes a few minutes and needs a quiet room.",
        Style::Plain,
        w,
    )
    .collect();
    v.push(plain(""));
    v.extend(body(
        "Recommended. Not now? Skip it: Tune my voice is on the home screen.",
        Style::Dim,
        w,
    ));
    step_page(Step::Tune, v, cur, w)
}

pub fn login_page(cur: usize, w: usize) -> Page {
    let v = body(
        "Start micmic by itself every time you log in? Then you set it up once and forget it.",
        Style::Plain,
        w,
    )
    .collect();
    step_page(Step::Login, v, cur, w)
}

/// The lines of the mic step. `levels`: one per mic of `mics`, dBFS.
pub fn mic_lines(mics: &[String], levels: &[f32], cur: usize, note: &str, w: usize) -> Vec<Line> {
    let mut v: Vec<Line> = body(
        "Talk as you do on calls. Pick the mic whose bar moves with you.",
        Style::Plain,
        w,
    )
    .collect();
    v.push(plain(""));
    let item = |i: usize, text: String| {
        let text = format!("{} {text}", if i == cur { "›" } else { " " });
        let l = if i == cur { selected(text) } else { plain(text) };
        l.at(i)
    };
    v.push(item(0, "Automatic (recommended)".into()));
    // The mark, the name, the bar and its word.
    let name_w = w.saturating_sub(22).clamp(10, 30);
    let bar_w = w.saturating_sub(name_w + 12).clamp(4, 20);
    for (i, m) in mics.iter().enumerate() {
        let name = ui::cut(m, name_w);
        let level = levels.get(i).copied().unwrap_or(f32::NEG_INFINITY);
        let (full, empty) = ui::bar(level, bar_w);
        let word = ui::verdict(level).0;
        v.push(item(i + 1, format!("{name:<name_w$} {full}{empty} {word}")));
    }
    v.push(plain(""));
    if let Some(m) = mics.iter().find(|m| crate::devices::is_software_mic(m)) {
        let text = format!("{m} already processes your voice: pick your real mic.");
        v.extend(body(&text, Style::Dim, w));
    }
    v.extend(body(note, Style::Dim, w));
    v
}

/// The end of the setup, from what `verify` found.
pub fn done_lines(r: &Result<String, String>, login: bool, w: usize) -> Vec<Line> {
    match r {
        Ok(mic) => {
            let mut v: Vec<Line> = body(
                &format!("Done, pick \"{mic}\" as the microphone in your call app."),
                Style::Good,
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
                Style::Plain,
                w,
            ));
            v.push(plain(""));
            v.extend(body(
                "To check on it any time, open a terminal and type micmic.",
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

/// The last screen: what `verify` found, and where to go from here.
pub fn done_page(r: &Result<String, String>, login: bool, cur: usize, w: usize) -> Page {
    let (tone, title) = match r {
        Ok(_) => (Tone::Good, "All set"),
        Err(_) => (Tone::Bad, "Setup not finished"),
    };
    let open = button("Open micmic", None);
    let (buttons, keys) = if r.is_ok() {
        (vec![open], "Enter go to micmic")
    } else {
        (
            vec![button("Try again", Some('r')), open],
            "←/→ choose  Enter press  Esc go to micmic",
        )
    };
    Page {
        right: "setup".into(),
        title: title.into(),
        tone: Some(tone),
        body: done_lines(r, login, w)
            .into_iter()
            .chain(
                crate::autostart::caveat()
                    .filter(|_| login && r.is_ok())
                    .into_iter()
                    .flat_map(|(why, fix)| {
                        body(&format!("But {why}. To fix: {fix}."), Style::Warn, w).collect::<Vec<_>>()
                    }),
            )
            .map(Part::Text)
            .collect(),
        buttons,
        cur,
        keys,
        ..Default::default()
    }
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
    let mut step = Step::Mic;
    loop {
        step = match step {
            Step::Driver | Step::Mic => {
                let picked = if lines::on() {
                    mic_plain(host, &mut c)?
                } else {
                    mic(host, &mut c)?
                };
                if !picked {
                    return Ok(End::Left);
                }
                Step::Tune
            }
            Step::Tune => match ask(Step::Tune)? {
                Press::Tune => {
                    tune(host, store, &mut c)?;
                    Step::Login
                }
                Press::SkipTune => Step::Login,
                Press::Back => Step::Mic,
                _ => return Ok(End::Left),
            },
            Step::Login => match ask(Step::Login)? {
                Press::Finish(login) => return finish(store, &c, login),
                Press::Back => Step::Tune,
                _ => return Ok(End::Left),
            },
        };
    }
}

/// The tune or login step, until it is answered.
fn ask(step: Step) -> Res<Press> {
    let page = |cur| {
        let w = width();
        if step == Step::Tune {
            tune_page(cur, w)
        } else {
            login_page(cur, w)
        }
    };
    if lines::on() {
        say(&page(0));
        let items: Vec<String> = step.buttons().into_iter().map(|b| b.label).collect();
        // The buttons are the menu; "Back" is its last entry.
        return Ok(match lines::menu(&items, "Leave setup", Some(0)) {
            Some(i) => press(step, Key::Enter, i, items.len()),
            None => Press::Leave,
        });
    }
    let (mut cur, mut scroll) = (0, 0);
    loop {
        let mut p = page(cur);
        p.scroll = scroll;
        let max = overflow(&p);
        home::show_page(&p);
        let Some(k) = key()? else { continue };
        if ui::scrolled(k, &mut scroll, max) {
            continue;
        }
        let k = ui::click(k, &mut cur);
        match press(step, k, cur, 3) {
            Press::Move(to) => cur = to,
            Press::Stay => {}
            answer => return Ok(answer),
        }
    }
}

fn overflow(p: &Page) -> usize {
    let (w, h) = home::term_size();
    ui::overflow(p, w, h)
}

/// A step's page as lines (`lines`): its title and words, not the progress marks.
fn say(p: &Page) {
    println!("\n{}", p.title);
    let text = p.body.iter().filter_map(|part| match part {
        Part::Text(l) if !l.text.is_empty() => Some(l.text.as_str()),
        _ => None,
    });
    // A step's first line is the track of marks.
    for l in text.skip(usize::from(p.title.starts_with("Step "))) {
        println!("{l}");
    }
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
    let (mut again, mut cur, mut scroll) = (false, 0, 0);
    while !ok {
        if lines::on() {
            say(&driver_page(again, 0, width()));
            if lines::menu(&["Check again".into()], "Leave setup", Some(0)).is_none() {
                return Ok(false);
            }
            (ok, again) = (look(), true);
            continue;
        }
        let mut p = driver_page(again, cur, width());
        p.scroll = scroll;
        let max = overflow(&p);
        home::show_page(&p);
        let Some(k) = key()? else { continue };
        if ui::scrolled(k, &mut scroll, max) {
            continue;
        }
        let k = ui::click(k, &mut cur);
        match press(Step::Driver, k, cur, 2) {
            Press::Move(to) => cur = to,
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
        let mut on_key = |k: Key, cur: &mut usize| match press(Step::Mic, ui::click(k, cur), *cur, len) {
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
            let w = width();
            let v = mic_lines(&names, levels, cur, note, w);
            home::show_page(&step_page(Step::Mic, v, 0, w));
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

/// Step 2 in plain mode: listen for a few seconds, then say each mic's level.
fn mic_plain(host: &cpal::Host, c: &mut Control) -> Res<bool> {
    loop {
        let mut all = c.clone();
        all.mics = crate::reselect(&c.mics, &crate::real_inputs(host));
        let (devs, _) = crate::mic_devs(host, &all);
        let names: Vec<String> = devs.iter().map(|d| d.name.clone()).collect();
        println!("\n{}", Step::Mic.title());
        println!("Press Enter, then talk for 3 seconds as you do on calls.");
        if lines::read("Enter to listen, q to leave setup").is_none_or(|l| l == "q") {
            return Ok(false);
        }
        let mut loudest = vec![f32::NEG_INFINITY; names.len()];
        let heard = if devs.is_empty() {
            Err("No mic is connected. Plug one in.".into())
        } else {
            engine::record(&devs, 3.0, 48_000, |_, levels| {
                for (max, l) in loudest.iter_mut().zip(levels) {
                    *max = max.max(l.rms_db);
                }
                true
            })
            .map(|_| ())
        };
        if let Err(e) = heard {
            println!("{e}");
        }
        let mut items = vec!["Automatic (recommended)".to_string()];
        items.extend(
            names
                .iter()
                .zip(&loudest)
                .map(|(n, db)| format!("{n}, level {}", lines::level(*db))),
        );
        items.push("Listen again".into());
        match lines::menu(&items, "Leave setup", Some(0)) {
            None => return Ok(false),
            Some(i) if i == names.len() + 1 => {}
            Some(i) => {
                let name = i.checked_sub(1).and_then(|k| names.get(k));
                home::put_mic(c, name.map(String::as_str))?;
                return Ok(true);
            }
        }
    }
}

/// Step 3: the doctor, on the normal screen. It tunes what is saved, so the mic
/// picked so far is saved first; `c` takes up what the doctor applied.
fn tune(host: &cpal::Host, store: &Store, c: &mut Control) -> Res<()> {
    store.save_control(c)?;
    if !lines::on() {
        home::restore();
    }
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
    if !lines::on() {
        println!("\nPress any key to go on with the setup.");
        let _ = keys::wait();
        home::enter()?;
    }
    *c = store.read_control()?;
    Ok(())
}

/// Save, set start at login, start, and wait for proof that it works.
fn finish(store: &Store, c: &Control, login: bool) -> Res<End> {
    let end = |r: &Result<String, String>| {
        Ok(End::Done(match r {
            Ok(mic) => format!("Done, pick \"{mic}\" as the microphone in your call app."),
            Err(why) => format!("Setup not finished: {why}"),
        }))
    };
    loop {
        let w = width();
        let saving = "Saving, starting micmic and checking that it works…";
        if lines::on() {
            println!("{saving}");
        } else {
            let text = body(saving, Style::Plain, w).collect();
            let mut p = step_page(Step::Login, text, 0, w);
            p.buttons.clear();
            p.keys = "";
            home::show_page(&p);
        }
        let r = start(store, c, login);
        if lines::on() {
            say(&done_page(&r, login, 0, width()));
            // On success the home screen says it again.
            if r.is_ok() || lines::menu(&["Try again".into()], "Go on to micmic", Some(0)).is_none() {
                return end(&r);
            }
            continue;
        }
        // "Try again" first when it failed.
        let (mut cur, mut scroll) = (0, 0);
        loop {
            let mut p = done_page(&r, login, cur, width());
            p.scroll = scroll;
            let max = overflow(&p);
            home::show_page(&p);
            let Some(k) = key()? else { continue };
            if ui::scrolled(k, &mut scroll, max) {
                continue;
            }
            let k = ui::click(k, &mut cur);
            let again = r.is_err() && matches!(k, Key::Enter | Key::Space) && cur == 0;
            match k {
                _ if again => break,
                Key::Char('r') if r.is_err() => break,
                Key::Left | Key::Up | Key::Right | Key::Down if r.is_err() => cur = 1 - cur,
                Key::Enter | Key::Space | Key::Quit | Key::Char('q') => return end(&r),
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
        assert_eq!(press(Step::Driver, Key::Enter, 1, 2), Press::Leave);
        assert_eq!(press(Step::Tune, Key::Enter, 0, 2), Press::Tune);
        assert_eq!(press(Step::Tune, Key::Char('s'), 0, 2), Press::SkipTune);
        // Without letters: move to the second button and press it.
        assert_eq!(press(Step::Tune, Key::Right, 0, 2), Press::Move(1));
        assert_eq!(press(Step::Tune, Key::Enter, 1, 2), Press::SkipTune);
        assert_eq!(
            press(Step::Login, Key::Enter, 0, 2),
            Press::Finish(true),
            "yes is the default"
        );
        assert_eq!(press(Step::Login, Key::Enter, 1, 2), Press::Finish(false));
        assert_eq!(press(Step::Login, Key::Char('n'), 0, 0), Press::Finish(false));
        assert_eq!(press(Step::Login, Key::Char('x'), 0, 0), Press::Stay);
        for s in [Step::Tune, Step::Login] {
            assert_eq!(press(s, Key::Char('b'), 0, 3), Press::Back);
            assert_eq!(press(s, Key::Enter, 2, 3), Press::Back);
        }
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
        for (w, h) in [(80u16, 24u16), (50, 20), (40, 24), (40, 15)] {
            let inner = ui::inner(w as usize);
            let v = mic_lines(&mics, &[-23.0, -48.0], 0, "note", inner);
            let p = step_page(Step::Mic, v, 0, inner);
            let s = snapshot(w, h, |f| ui::page(f, &p));
            println!("{s}");
            for want in [
                "2 of 4",
                "› Automatic",
                "USB Mic",
                "good",
                "quiet",
                "Esc leave setup",
            ] {
                assert!(s.contains(want), "{w}x{h}: {want}\n{s}");
            }
            for (p, want) in [
                (tune_page(1, inner), "› Skip for now"),
                (login_page(0, inner), "› Yes, start at login"),
                (driver_page(true, 0, inner), "Still not there."),
                (done_page(&Ok("MicMic".into()), true, 0, inner), "› Open micmic"),
                (
                    done_page(&Err("micmic is not running.".into()), true, 0, inner),
                    "› Try again",
                ),
            ] {
                let s = snapshot(w, h, |f| ui::page(f, &p));
                println!("{s}");
                assert!(s.contains(want), "{w}x{h}: {want}\n{s}");
            }
            let p = done_page(&Ok("MicMic".into()), true, 0, inner);
            let s = snapshot(w, h, |f| ui::page(f, &p));
            assert!(s.contains("Done, pick \"MicMic\""), "{s}");
        }
        let failed = done_lines(&Err("micmic is not running.".into()), true, 40);
        assert!(failed.iter().all(|l| !l.text.contains("Done, pick")));
        assert_eq!(failed[0].text, "Not done yet.");
    }
}
