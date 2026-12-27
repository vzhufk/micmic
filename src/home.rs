//! The home screen (`micmic` in a terminal) and the `micmic run` panel: one screen,
//! redrawn in place, that always says what callers hear.
//!
//! Home: the rows are a draft of config.json (profile on the mixed mic, mic, output)
//! plus start at login. `s` writes the draft (only what changed, so a `micmic mute`
//! meanwhile is kept) and makes sure the background micmic runs; it reloads
//! config.json by itself. `h` plays the draft to headphones in this process, writing
//! neither config.json nor status.json, so the background run keeps feeding callers.
//! `t` runs the doctor for the mixed mic. `c` shows `micmic check`, `w` (and a
//! first run without config.json) the setup (`wizard`).
//!
//! Drawing is ratatui's (`ui`). The terminal: alternate screen, hidden cursor and raw mode, all undone by
//! `restore` (on drop, on a panic, and before `process::exit`). Raw mode is switched
//! here and not with `keys::Raw` because `restore` must also work from other threads
//! that end the process.

use crate::autostart::Login;
use crate::cli::{self, Act, Pick, RunKeys};
use crate::devices::{self, is_cable, outputs};
use crate::engine::{self, Control, MAX_MICS, MicCfg, Res, Shared};
use crate::keys::{self, Key};
use crate::profile::Profile;
use crate::service::{self, Status};
use crate::store::Store;
use crate::ui::{self, HomeView, Tone};
use crate::wizard;
use ratatui::{Frame, Terminal, backend::CrosstermBackend};
use serde_json::Value;
use std::io::{IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::time::{Duration, Instant};

/// Redraw this often while no key comes.
const TICK: Duration = Duration::from_millis(250);
/// Device lists are read again this often (plugging in shows up).
const DEVICES_EVERY: Duration = Duration::from_secs(5);
/// The level bar spans this many dB below full scale.
const BAR_RANGE_DB: f32 = 60.0;
const BAR_WIDTH: usize = 10;
/// Lines of a message at most.
const MSG_LINES: usize = 4;

// --- The terminal ---

/// The alternate screen is ours; `draw` draws only while it is. Changed only with
/// the stdout lock held, so no frame lands on the normal screen after `restore`.
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// Some while the `micmic run` panel owns the screen: its message line.
static PANEL_MSG: Mutex<Option<String>> = Mutex::new(None);
static HOOK: Once = Once::new();
/// ratatui's screen, made anew by `enter`.
static TERM: Mutex<Option<Terminal<CrosstermBackend<std::io::Stdout>>>> = Mutex::new(None);

/// On a panic, give the terminal back first (once per process). Also used by the
/// line-by-line keys of `micmic run`, which hold raw mode on their own thread.
pub fn install_hook() {
    HOOK.call_once(|| {
        let old = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            restore();
            old(info);
        }));
    });
}

/// Take the screen: alternate screen, cursor hidden, raw mode.
pub fn enter() -> std::io::Result<()> {
    install_hook();
    crossterm::terminal::enable_raw_mode()?;
    let mut out = std::io::stdout().lock();
    ACTIVE.store(true, Ordering::SeqCst);
    write!(out, "\x1b[?1049h\x1b[?25l\x1b[H\x1b[2J")?;
    out.flush()?;
    if let Ok(mut t) = TERM.lock() {
        *t = Some(Terminal::new(CrosstermBackend::new(std::io::stdout()))?);
    }
    Ok(())
}

/// Give the terminal back as it was: raw mode off and the cursor shown always (a
/// `keys::Raw` on another thread may hold raw mode), and the alternate screen left
/// if it was entered. Safe to call any time, from any thread.
pub fn restore() {
    if let Ok(mut m) = PANEL_MSG.lock() {
        *m = None;
    }
    let mut out = std::io::stdout().lock();
    let entered = ACTIVE.swap(false, Ordering::SeqCst);
    if std::io::stdout().is_terminal() {
        let _ = write!(out, "\x1b[?25h{}", if entered { "\x1b[?1049l" } else { "" });
        let _ = out.flush();
    }
    let _ = crossterm::terminal::disable_raw_mode();
}

struct Guard;

impl Drop for Guard {
    fn drop(&mut self) {
        restore();
    }
}

/// A message for the `micmic run` panel's message line; false when no panel is open
/// (then the caller prints it). While the home screen is up it is dropped, so it
/// does not land in the middle of the screen (the screen says what went wrong).
pub fn panel_say(msg: &str) -> bool {
    match PANEL_MSG.lock() {
        Ok(mut m) => match m.as_mut() {
            Some(s) => {
                *s = msg.trim().to_string();
                true
            }
            None => ACTIVE.load(Ordering::SeqCst),
        },
        Err(_) => false,
    }
}

fn panel_msg() -> String {
    PANEL_MSG.lock().ok().and_then(|m| m.clone()).unwrap_or_default()
}

pub fn term_size() -> (usize, usize) {
    crossterm::terminal::size()
        .map(|(w, h)| (w as usize, h as usize))
        .unwrap_or((80, 24))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Style {
    Plain,
    Bold,
    Dim,
    Selected,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub style: Style,
    pub text: String,
}

fn line(style: Style, text: impl Into<String>) -> Line {
    Line {
        style,
        text: text.into(),
    }
}

pub fn plain(t: impl Into<String>) -> Line {
    line(Style::Plain, t)
}

pub fn dim(t: impl Into<String>) -> Line {
    line(Style::Dim, t)
}

pub fn bold(t: impl Into<String>) -> Line {
    line(Style::Bold, t)
}

/// Draw a frame, unless the screen has been given back.
pub fn draw_with(frame: impl FnOnce(&mut Frame)) {
    // Held while drawing (the backend's own writes re-enter it).
    let _out = std::io::stdout().lock();
    if !ACTIVE.load(Ordering::SeqCst) {
        return;
    }
    if let Ok(mut t) = TERM.lock()
        && let Some(t) = t.as_mut()
    {
        let _ = t.draw(frame);
    }
}

/// Draw `lines` from the top, each cut at the edge.
fn draw(lines: &[Line]) {
    draw_with(|f| ui::lines(f, lines));
}

/// `left` and `right` on one line of width `w` (right-aligned when there is room).
pub fn spread(left: &str, right: &str, w: usize) -> String {
    let used = left.chars().count() + right.chars().count();
    let gap = w.saturating_sub(used + 1).max(3);
    format!("{left}{}{right}", " ".repeat(gap))
}

/// Words wrapped to `w` columns, at most `max` lines.
pub fn wrap(text: &str, w: usize, max: usize) -> Vec<String> {
    let w = w.max(10);
    let mut out = Vec::new();
    for para in text.lines() {
        let mut cur = String::new();
        for word in para.split_whitespace() {
            if !cur.is_empty() && cur.chars().count() + 1 + word.chars().count() > w {
                out.push(std::mem::take(&mut cur));
            }
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur += word;
        }
        out.push(cur);
    }
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    out.truncate(max);
    out
}

/// A line of key hints (two spaces between hints) on as many lines as `w` needs,
/// so no key is cut off on a narrow window.
pub fn hints(text: &str, w: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for h in text.split("  ").map(str::trim).filter(|h| !h.is_empty()) {
        match out.last_mut() {
            Some(l) if l.chars().count() + 2 + h.chars().count() <= w => {
                l.push_str("  ");
                l.push_str(h);
            }
            _ => out.push(h.to_string()),
        }
    }
    out
}

/// `text` wrapped under the "Callers hear" column, dim.
fn indented(text: &str, w: usize) -> impl Iterator<Item = Line> {
    const IN: &str = "              ";
    wrap(text, w.saturating_sub(IN.len() + 1), MSG_LINES)
        .into_iter()
        .map(|l| dim(format!("{IN}{l}")))
}

/// A level as a bar of `width` cells: empty at -60 dBFS, full at 0.
pub fn bar(db: f32, width: usize) -> String {
    let frac = if db.is_finite() {
        ((db + BAR_RANGE_DB) / BAR_RANGE_DB).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let full = (frac * width as f32).round() as usize;
    "▮".repeat(full) + &"▯".repeat(width - full)
}

/// A level bar and its number.
pub fn level(db: f32) -> String {
    if !db.is_finite() || db <= -99.0 {
        return format!("{}  -- dBFS", bar(db, BAR_WIDTH));
    }
    format!("{} {:>4.0} dBFS", bar(db, BAR_WIDTH), db)
}

/// The rows of a list of `len` to show in `rows` lines so `cur` is in view.
pub fn window(cur: usize, len: usize, rows: usize) -> std::ops::Range<usize> {
    if len <= rows {
        return 0..len;
    }
    let rows = rows.max(1);
    let start = cur.saturating_sub(rows / 2).min(len - rows);
    start..start + rows
}

// --- What runs now ---

/// The top of every screen: is micmic running, and what callers hear.
pub fn status_lines(s: Option<&Status>, now: u64, w: usize) -> Vec<Line> {
    const IN: &str = "              ";
    let mut v = Vec::new();
    let Some(s) = s else {
        v.push(bold(spread("micmic", "○ Not running", w)));
        v.push(plain(""));
        v.push(plain(
            "Callers hear  nothing from micmic: it is not running. s saves and starts it.",
        ));
        return v;
    };
    let place = if s.background {
        format!(
            "● Running in the background ({})",
            service::ago(now.saturating_sub(s.started))
        )
    } else {
        "● Running in another terminal".into()
    };
    v.push(bold(spread("micmic", &place, w)));
    v.push(plain(""));
    if !s.waiting.is_empty() {
        v.push(plain(format!(
            "Callers hear  nothing yet: waiting for devices ({}).",
            s.waiting
        )));
    } else {
        let profile = if s.bypass {
            "raw mic (bypass)"
        } else if s.profile.is_empty() {
            "your own settings"
        } else {
            &s.profile_name
        };
        let from = format!("Callers hear  {}  {}", s.mic, level(s.in_db));
        let to = format!("->  {profile}  ->  {}", s.call_mic());
        // Two lines when one would cut the output off.
        if from.chars().count() + 2 + to.chars().count() < w {
            v.push(plain(format!("{from}  {to}")));
        } else {
            v.push(plain(from));
            v.push(plain(format!("{IN}{to}")));
        }
        if s.muted {
            v.push(plain(format!(
                "{IN}MUTED: callers hear silence (`micmic unmute`)."
            )));
        } else {
            v.push(dim(format!(
                "{IN}In Teams, Zoom or Discord pick the microphone \"{}\".",
                s.call_mic()
            )));
        }
        for m in &s.mic_profiles {
            let p = if m.profile_name.is_empty() {
                "own settings"
            } else {
                &m.profile_name
            };
            v.push(dim(format!("{IN}(+ {}'s own profile {p} runs first)", m.mic)));
        }
    }
    if s.version != env!("CARGO_PKG_VERSION") {
        v.push(dim(format!(
            "{IN}It runs micmic {}: x then s restarts it as {}.",
            s.version,
            env!("CARGO_PKG_VERSION")
        )));
    }
    v
}

// --- The draft: pure changes to a Control ---

/// What putting a profile on the mixed mic changed besides its voice.
#[derive(Debug, Default, PartialEq)]
pub struct Put {
    /// The profile also set the mics, mixing and output.
    pub setup: bool,
    /// Mics whose own voice chain was turned off.
    pub cleared: Vec<String>,
    /// Bypass was on and is off now.
    pub bypass_off: bool,
}

/// Put a profile (`None`: no processing) on the mixed mic, the one layer callers hear
/// from the home screen. Every mic's own chain goes off, so only one profile runs,
/// and bypass goes off, so it is heard.
pub fn put_profile(c: &mut Control, chosen: Option<(&str, &Profile)>) -> Put {
    let setup = match chosen {
        Some((id, p)) => {
            p.apply(c);
            c.profile = id.to_string();
            p.setup.is_some()
        }
        None => {
            c.voice = false;
            c.profile.clear();
            false
        }
    };
    let mut cleared = Vec::new();
    for m in c.mics.iter_mut().filter(|m| m.voice) {
        m.voice = false;
        cleared.push(m.name.clone());
    }
    Put {
        setup,
        cleared,
        bypass_off: std::mem::replace(&mut c.bypass, false),
    }
}

/// The message after `put_profile`.
pub fn put_note(name: &str, put: &Put) -> String {
    let mut s = format!("Profile: {name}.");
    if put.setup {
        s += " It also set the mics and output.";
    }
    if !put.cleared.is_empty() {
        s += &format!(
            " Also turned off {}'s own profile so only one runs.",
            put.cleared.join(" and ")
        );
    }
    if put.bypass_off {
        s += " Bypass is off.";
    }
    s
}

/// Use one mic (`None`: the clearest automatically). A connected mic micmic does
/// not know yet is added, out of the mix.
pub fn put_mic(c: &mut Control, mic: Option<&str>) -> Result<(), String> {
    let Some(name) = mic else {
        (c.auto, c.blend) = (true, false);
        return Ok(());
    };
    let k = match c.mics.iter().position(|m| m.name == name) {
        Some(k) => k,
        None if c.mics.len() < MAX_MICS => {
            c.mics.push(MicCfg {
                name: name.to_string(),
                on: false,
                ..Default::default()
            });
            c.mics.len() - 1
        }
        None => {
            return Err(format!(
                "micmic takes up to {MAX_MICS} mics; drop one with `micmic setup mics=...`."
            ));
        }
    };
    (c.auto, c.blend, c.fixed) = (false, false, k);
    Ok(())
}

/// The mic after the one in use, in the order: automatic, then each connected mic.
pub fn next_mic(c: &Control, real: &[String]) -> Option<String> {
    let cur = if c.auto || c.blend {
        None
    } else {
        c.mics
            .get(c.fixed)
            .and_then(|m| real.iter().position(|n| *n == m.name))
    };
    match cur {
        Some(i) => real.get(i + 1).cloned(),
        None => real.first().cloned(),
    }
}

/// Outputs to offer for callers: the virtual cables call apps can pick as a mic.
/// A BlackHole that micmic's own device stands for is left out: they are one mic.
pub fn output_choices(outs: &[String]) -> Vec<String> {
    let hidden = devices::wrapped(outs);
    outs.iter()
        .filter(|n| devices::is_cable(n) && Some(n.as_str()) != hidden)
        .cloned()
        .collect()
}

/// The name "Automatic" plays to now.
fn auto_name(outs: &[String]) -> Option<String> {
    let pairs: Vec<(String, ())> = outs.iter().map(|n| (n.clone(), ())).collect();
    devices::auto_output(&pairs).map(|p| p.0.clone())
}

/// How to get a virtual mic when there is none.
pub fn install_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        "No virtual mic found. Quit and run `micmic` again to install BlackHole (or \
         `brew install --cask blackhole-2ch`)."
    } else if cfg!(windows) {
        "No virtual mic found. Install VB-Cable (vb-audio.com/Cable), restart, then press \
         Enter here again."
    } else {
        "micmic makes the MicMic virtual mic when it starts: keep Automatic."
    }
}

/// Same settings (as saved).
pub fn same(a: &Control, b: &Control) -> bool {
    serde_json::to_value(a).ok() == serde_json::to_value(b).ok()
}

/// config.json to write: `disk` as it is now, with every top-level setting the
/// draft changed from `base` (what the draft started from).
pub fn merge(disk: &Control, base: &Control, draft: &Control) -> Control {
    let (Ok(Value::Object(mut d)), Ok(Value::Object(b)), Ok(Value::Object(n))) = (
        serde_json::to_value(disk),
        serde_json::to_value(base),
        serde_json::to_value(draft),
    ) else {
        return draft.clone();
    };
    for (k, v) in n {
        if b.get(&k) != Some(&v) {
            d.insert(k, v);
        }
    }
    let mut c: Control = serde_json::from_value(Value::Object(d)).unwrap_or_else(|_| draft.clone());
    c.fixed = c.fixed.min(c.mics.len().saturating_sub(1));
    c
}

fn mode_word(c: &Control) -> &'static str {
    if c.blend {
        "overlay"
    } else if c.auto {
        "auto"
    } else {
        "fixed"
    }
}

/// Does the running micmic's status show `c` (saved just now)?
pub fn applied(s: &Status, c: &Control) -> bool {
    let own = c.mics.iter().filter(|m| m.voice).map(|m| m.name.as_str());
    s.profile == c.profile
        && s.bypass == c.bypass
        && s.mode == mode_word(c)
        && s.mic_profiles.iter().map(|m| m.mic.as_str()).eq(own)
        && (c.out.is_empty() || !is_cable(&c.out) || !s.waiting.is_empty() || s.output == c.out)
}

/// The answer to "Save first?".
#[derive(Debug, PartialEq)]
pub enum Answer {
    Save,
    Discard,
    Back,
}

pub fn answer(k: Key) -> Option<Answer> {
    match k {
        Key::Char('s' | 'y') => Some(Answer::Save),
        Key::Char('d' | 'n') => Some(Answer::Discard),
        Key::Quit | Key::Char('b') => Some(Answer::Back),
        _ => None,
    }
}

/// What the headphone preview runs: the draft, to `phones`, never muted.
pub fn preview_control(draft: &Control, phones: &str, bypass: bool) -> Control {
    Control {
        out: phones.to_string(),
        muted: false,
        bypass,
        ..draft.clone()
    }
}

fn mic_names(c: &Control) -> Vec<String> {
    c.mics.iter().map(|m| m.name.clone()).collect()
}

fn kind_word(kind: &str) -> &'static str {
    match kind {
        "built-in" => "built-in",
        "yours+dev" => "yours, with devices",
        _ => "yours",
    }
}

/// The Profile row: what the mixed mic runs.
pub fn profile_text(store: &Store, c: &Control, picks: &[Pick]) -> String {
    let mut t = if !c.voice {
        "None: the mic as it is".to_string()
    } else if c.profile.is_empty() {
        "Your own settings (no profile)".to_string()
    } else {
        match store.load(&c.profile) {
            Ok(p) => {
                let pk = picks.iter().find(|x| x.id == c.profile);
                format!(
                    "{} ({}){}{}",
                    p.name,
                    kind_word(pk.map_or("yours", |x| x.kind)),
                    if pk.is_some_and(|x| x.fits) { " *" } else { "" },
                    if p.voice != c.settings {
                        ", changed since"
                    } else {
                        ""
                    }
                )
            }
            Err(_) => format!("{} (missing)", c.profile),
        }
    };
    if c.bypass {
        t += "   [bypass on: callers hear the raw mic]";
    }
    t
}

/// The Mic row.
pub fn mic_text(c: &Control, real: &[String]) -> String {
    if c.blend {
        return "Overlay of your mics (`micmic setup mode=auto` undoes it)".into();
    }
    if c.auto {
        return "Automatic (the clearest of your mics)".into();
    }
    match c.mics.get(c.fixed) {
        Some(m) if real.contains(&m.name) => m.name.clone(),
        Some(m) => format!("{} (not connected)", m.name),
        None => "Automatic (the clearest of your mics)".into(),
    }
}

/// The Output row.
pub fn output_text(c: &Control, outs: &[String], names: &[String]) -> String {
    if c.out.is_empty() {
        return match auto_name(outs) {
            Some(n) => format!("Automatic: {} (virtual mic)", devices::call_mic(&n, names)),
            None if cfg!(target_os = "linux") => "Automatic: MicMic (made when micmic starts)".into(),
            None => "Automatic: no virtual mic found (Enter shows how to get one)".into(),
        };
    }
    if !is_cable(&c.out) {
        format!("{} (not a virtual mic: the background run uses Automatic)", c.out)
    } else if !outs.contains(&c.out) {
        format!("{} (not connected)", c.out)
    } else {
        format!("{} (virtual mic)", devices::call_mic(&c.out, names))
    }
}

// --- The home screen ---

const ROWS: [&str; 4] = ["Profile", "Mic", "Output", "At login"];

const ROW_HELP: [&str; 4] = [
    "What callers hear. * fits your voice (t tunes and finds out).",
    "Which mic is read. Automatic takes the clearest of your mics as you talk.",
    "The virtual mic micmic writes to. Call apps pick its other end as their microphone.",
    "Run micmic in the background every time you log in. Enter switches it.",
];

pub const HOME_KEYS: &str = "↑/↓ move  Enter change  s save & run  t tune  h hear  ? help  q quit";

/// The `?` box.
pub const HELP: &[&str] = &[
    "↑/↓  choose a setting",
    "Enter  change it",
    "s  save and run in the background",
    "t  tune my voice (the doctor)",
    "h  hear it on headphones before saving",
    "x  stop micmic",
    "c  check that everything is in place",
    "w  setup again, step by step",
    "q  quit (micmic keeps running)",
    "",
    "Any key closes this.",
];

/// One line on whether micmic is live and will be after the next login.
pub fn health(s: Option<&Status>, login: Option<&Login>, now: u64) -> (Tone, String) {
    let (mut tone, live) = match s {
        None => (Tone::Bad, "○ Not running".to_string()),
        Some(s) if !s.waiting.is_empty() => (Tone::Warn, "● Running, waiting for devices".into()),
        Some(s) => (
            if s.muted { Tone::Warn } else { Tone::Good },
            format!(
                "● Live{}{}",
                if s.background {
                    format!(
                        " in the background ({})",
                        service::ago(now.saturating_sub(s.started))
                    )
                } else {
                    " in another terminal".into()
                },
                if s.muted { ", MUTED" } else { "" }
            ),
        ),
    };
    let after = match login {
        Some(Login::On) => "starts at login".to_string(),
        Some(Login::Off) => "does not start at login".into(),
        Some(Login::Broken(why)) => {
            tone = Tone::Bad;
            format!("will NOT start at login: {why}")
        }
        None => "start at login unknown".into(),
    };
    (tone, format!("{live} · {after}"))
}

/// One entry of a picker.
struct Item {
    label: String,
    detail: String,
}

struct Home<'a> {
    host: &'a cpal::Host,
    store: &'a Store,
    /// config.json as last read or written.
    base: Control,
    draft: Control,
    seen: Option<std::time::SystemTime>,
    row: usize,
    msg: String,
    status: Option<Status>,
    login: Option<Login>,
    /// The `?` box is open.
    help: bool,
    picks: Vec<Pick>,
    inputs: Vec<String>,
    outs: Vec<String>,
    /// Every device name (`devices::call_mic`).
    names: Vec<String>,
    /// Outputs that may be worn, whatever their name (`devices::worn`).
    worn: Vec<String>,
    devices_at: Instant,
    /// Headphones last listened on.
    phones: Option<String>,
}

/// `micmic` in a terminal: the home screen. Leaves the background run as it is.
pub fn run(host: &cpal::Host, store: &Store) -> Res<()> {
    let mut h = Home {
        host,
        store,
        base: Control::default(),
        draft: Control::default(),
        seen: None,
        row: 0,
        msg: String::new(),
        status: None,
        login: None,
        help: false,
        picks: Vec::new(),
        inputs: Vec::new(),
        outs: Vec::new(),
        names: Vec::new(),
        worn: Vec::new(),
        devices_at: Instant::now(),
        phones: None,
    };
    let first_run = !store.config_path().exists();
    h.refresh_devices();
    h.load();
    if h.base.mics.is_empty() && h.msg.is_empty() {
        h.msg = "No mic is connected yet.".into();
    }
    // A login item left by an older micmic (it kept a stopped micmic alive).
    match crate::autostart::refresh(store) {
        Ok(true) => h.msg = "Updated the start-at-login item to this micmic.".into(),
        Ok(false) => {}
        Err(e) => h.msg = format!("Could not update the start-at-login item: {e}"),
    }
    let guard = Guard;
    enter()?;
    let r = if first_run {
        h.setup().and_then(|()| h.main())
    } else {
        h.main()
    };
    drop(guard);
    match service::status(store) {
        Some(s) => println!(
            "{}\nIt keeps running after this window closes.",
            service::line(&s)
        ),
        None => println!("micmic is not running: `micmic start` starts it (or `micmic`, then s)."),
    }
    r
}

impl Home<'_> {
    fn refresh_devices(&mut self) {
        self.inputs = crate::real_inputs(self.host);
        let outs = outputs(self.host);
        self.worn = devices::worn(&outs);
        self.outs = outs.into_iter().map(|(n, _)| n).collect();
        self.names = devices::names(self.host);
        self.devices_at = Instant::now();
        self.login = crate::autostart::state().ok();
    }

    /// The step-by-step setup, then this screen with what came of it.
    fn setup(&mut self) -> Res<()> {
        let r = wizard::run(self.host, self.store);
        self.refresh_devices();
        self.load();
        self.msg = match r {
            Ok(wizard::End::Done(m)) => m,
            Ok(wizard::End::Left) => "Setup left. w runs it again.".into(),
            Err(e) => format!("Setup stopped: {e}"),
        };
        Ok(())
    }

    /// What `micmic check` says, until a key.
    fn check(&mut self) -> Res<()> {
        let items = crate::check::report(&crate::check::gather(self.host, self.store));
        loop {
            let w = ui::inner(term_size().0);
            let body = items
                .iter()
                .flat_map(|i| {
                    let style = if i.level == crate::check::Level::Fail {
                        Style::Bold
                    } else {
                        Style::Plain
                    };
                    // Wrap only what does not fit: wrapping collapses the column spacing.
                    let text = i.line();
                    let rows = if text.chars().count() <= w {
                        vec![text]
                    } else {
                        wrap(&text, w, 4)
                    };
                    rows.into_iter().map(move |t| line(style, t))
                })
                .collect();
            let p = ui::Panel {
                title: "micmic check".into(),
                body,
                keys: "any key back",
            };
            draw_with(|f| ui::panel(f, &p));
            if keys::wait_for(TICK)?.is_some() {
                return Ok(());
            }
        }
    }

    /// Read config.json (and the doctor's ranking) into a fresh draft.
    fn load(&mut self) {
        let mut c = match self.store.read_control() {
            Ok(c) => c,
            Err(e) => {
                // Shown as the defaults; saving is refused until the file is fixed.
                self.msg = e;
                Control::default()
            }
        };
        // Not on a first run: config.json appears when something is chosen.
        if crate::settle_mics(&mut c, &self.inputs) && self.store.config_path().exists() {
            let _ = self.store.save_control(&c);
        }
        self.base = c.clone();
        self.draft = c;
        self.seen = crate::mtime(self.store);
        self.picks = cli::picks(self.store, &self.store.ranking().unwrap_or_default());
    }

    fn dirty(&self) -> bool {
        !same(&self.base, &self.draft)
    }

    fn tick(&mut self) {
        self.status = service::status(self.store);
        if self.devices_at.elapsed() >= DEVICES_EVERY {
            self.refresh_devices();
        }
        // Changed elsewhere (`micmic set`) and nothing here to lose: show it.
        if !self.dirty() && crate::mtime(self.store) != self.seen {
            self.load();
        }
    }

    fn view(&self) -> HomeView {
        let w = ui::inner(term_size().0);
        let now = service::now();
        let c = &self.draft;
        // The signal path: `status_lines` below its title and blank line.
        let mut path = status_lines(self.status.as_ref(), now, w).split_off(2);
        if self.status.is_none() {
            path = wrap(&path[0].text, w, 3).into_iter().map(plain).collect();
        }
        for m in c.mics.iter().filter(|m| m.voice) {
            path.push(dim(format!(
                "{}'s own profile runs first (pick a profile to run only one)",
                m.name
            )));
        }
        let values = [
            profile_text(self.store, c, &self.picks),
            mic_text(c, &self.inputs),
            output_text(c, &self.outs, &self.names),
            match &self.login {
                Some(Login::On) => "On".into(),
                Some(Login::Off) => "Off".into(),
                Some(Login::Broken(_)) => "On, but it will NOT start (Enter fixes it)".into(),
                None => "Unknown".into(),
            },
        ];
        let mut about = ROW_HELP[self.row].to_string();
        if self.row == 0
            && c.voice
            && let Some(p) = self.picks.iter().find(|p| p.id == c.profile)
        {
            about = format!("{}: {} {about}", p.name, p.description);
        }
        HomeView {
            health: health(self.status.as_ref(), self.login.as_ref(), now),
            path,
            rows: ROWS.into_iter().zip(values).collect(),
            cur: self.row,
            about,
            keys: HOME_KEYS,
            dirty: self.dirty(),
            msg: self.msg.clone(),
            help: self.help.then_some(HELP),
        }
    }

    fn show(&self) {
        let v = self.view();
        draw_with(|f| ui::home(f, &v));
    }

    /// Show `msg` at once (before something slow).
    fn say_now(&mut self, msg: &str) {
        self.msg = msg.to_string();
        self.show();
    }

    fn main(&mut self) -> Res<()> {
        loop {
            self.tick();
            self.show();
            let Some(k) = keys::wait_for(TICK)? else {
                continue;
            };
            if std::mem::take(&mut self.help) {
                continue;
            }
            match k {
                Key::Char('?') => self.help = true,
                Key::Char('c') => self.check()?,
                Key::Char('w') => {
                    if self.settle_first("Set up with unsaved changes?")? {
                        self.setup()?;
                    }
                }
                Key::Up => self.row = (self.row + ROWS.len() - 1) % ROWS.len(),
                Key::Down => self.row = (self.row + 1) % ROWS.len(),
                Key::Enter | Key::Right => self.change()?,
                Key::Char('h') => self.hear()?,
                Key::Char('t') => self.tune()?,
                Key::Char('s') => {
                    self.save();
                }
                Key::Char('x') => self.stop(),
                Key::Char('q') | Key::Quit if self.leave()? => return Ok(()),
                _ => {}
            }
        }
    }

    /// Ask on the message line until s, d or Esc.
    fn ask(&mut self, question: &str) -> Res<Answer> {
        let keep = std::mem::replace(&mut self.msg, question.to_string());
        loop {
            self.tick();
            self.show();
            if let Some(k) = keys::wait_for(TICK)?
                && let Some(a) = answer(k)
            {
                self.msg = keep;
                return Ok(a);
            }
        }
    }

    /// True when the home screen may close.
    fn leave(&mut self) -> Res<bool> {
        if !self.dirty() {
            return Ok(true);
        }
        match self.ask("Save first?  s save and apply   d discard   Esc back")? {
            // Not saved: stay, so the reason can be read.
            Answer::Save => Ok(self.save()),
            Answer::Discard => Ok(true),
            Answer::Back => Ok(false),
        }
    }

    /// A list to choose from; `None` on Esc.
    fn pick(&mut self, title: &str, items: &[Item], cur: usize) -> Res<Option<usize>> {
        let mut cur = cur.min(items.len().saturating_sub(1));
        loop {
            self.tick();
            let (w, h) = term_size();
            let mut v = status_lines(self.status.as_ref(), service::now(), w);
            v.push(plain(""));
            v.push(bold(title));
            // Room left for the list: the lines above, and detail, keys below.
            let rows = h.saturating_sub(v.len() + 4).max(3);
            for i in window(cur, items.len(), rows) {
                let text = format!("{} {}", if i == cur { ">" } else { " " }, items[i].label);
                v.push(if i == cur {
                    line(Style::Selected, format!("{text:<w$}", w = w.saturating_sub(1)))
                } else {
                    plain(text)
                });
            }
            v.push(plain(""));
            if let Some(it) = items.get(cur) {
                v.extend(
                    wrap(&it.detail, w.saturating_sub(3), 1)
                        .into_iter()
                        .map(|l| dim(format!("  {l}"))),
                );
            }
            v.push(dim("↑/↓ move   Enter choose   Esc back"));
            draw(&v);
            let Some(k) = keys::wait_for(TICK)? else {
                continue;
            };
            match k {
                Key::Up | Key::Left => cur = cli::ring(Some(cur), items.len(), -1),
                Key::Down | Key::Right => cur = cli::ring(Some(cur), items.len(), 1),
                Key::Enter | Key::Space if !items.is_empty() => return Ok(Some(cur)),
                Key::Quit | Key::Char('q') => return Ok(None),
                _ => {}
            }
        }
    }

    fn change(&mut self) -> Res<()> {
        match self.row {
            0 => self.pick_profile(),
            1 => self.pick_mic(),
            2 => self.pick_output(),
            _ => {
                self.toggle_login();
                Ok(())
            }
        }
    }

    /// Put the profile `i` of `picks` (past the end: none) on the draft.
    fn choose_profile(&mut self, i: usize) -> Option<Put> {
        let Some(p) = self.picks.get(i) else {
            let put = put_profile(&mut self.draft, None);
            self.msg = put_note("none, the mic as it is", &put);
            return Some(put);
        };
        let (id, name) = (p.id.clone(), p.name.clone());
        match self.store.load(&id) {
            Ok(pr) => {
                let put = put_profile(&mut self.draft, Some((&id, &pr)));
                self.msg = put_note(&name, &put);
                Some(put)
            }
            Err(e) => {
                self.msg = e;
                None
            }
        }
    }

    fn profile_index(&self) -> Option<usize> {
        if !self.draft.voice {
            return None;
        }
        self.picks.iter().position(|p| p.id == self.draft.profile)
    }

    fn pick_profile(&mut self) -> Res<()> {
        let mut items: Vec<Item> = self
            .picks
            .iter()
            .map(|p| Item {
                label: format!(
                    "{} {:<24} {}{}",
                    if p.fits { "*" } else { " " },
                    p.name,
                    kind_word(p.kind),
                    if self.draft.voice && p.id == self.draft.profile {
                        "   (now)"
                    } else {
                        ""
                    }
                ),
                detail: p.description.clone(),
            })
            .collect();
        items.push(Item {
            label: format!(
                "  None: the mic as it is{}",
                if self.draft.voice { "" } else { "   (now)" }
            ),
            detail: "No cleaning or leveling: callers hear the mic as it is.".into(),
        });
        let cur = self
            .profile_index()
            .unwrap_or(if self.draft.voice { 0 } else { items.len() - 1 });
        if let Some(i) = self.pick(
            "Profile: what callers hear   (* fits your voice, from t tune)",
            &items,
            cur,
        )? {
            self.choose_profile(i);
        }
        Ok(())
    }

    fn pick_mic(&mut self) -> Res<()> {
        self.refresh_devices();
        let mut items = vec![Item {
            label: "Automatic (the clearest of your mics)".into(),
            detail: "Switches to whichever mic hears you best, as you talk.".into(),
        }];
        items.extend(self.inputs.iter().map(|n| Item {
            label: n.clone(),
            detail: "Always this mic.".into(),
        }));
        let c = &self.draft;
        let cur = if c.auto || c.blend {
            0
        } else {
            c.mics
                .get(c.fixed)
                .and_then(|m| self.inputs.iter().position(|n| *n == m.name))
                .map_or(0, |i| i + 1)
        };
        let Some(i) = self.pick("Mic: which one micmic reads", &items, cur)? else {
            return Ok(());
        };
        let mic = i.checked_sub(1).map(|k| self.inputs[k].clone());
        self.msg = match put_mic(&mut self.draft, mic.as_deref()) {
            Ok(()) => format!("Mic: {}.", mic.as_deref().unwrap_or("automatic, the clearest")),
            Err(e) => e,
        };
        Ok(())
    }

    fn pick_output(&mut self) -> Res<()> {
        self.refresh_devices();
        let cables = output_choices(&self.outs);
        let auto = auto_name(&self.outs);
        if cables.is_empty() && !cfg!(target_os = "linux") {
            self.msg = install_hint().into();
            return Ok(());
        }
        let mut items = vec![Item {
            label: format!(
                "Automatic: {}",
                auto.as_deref().map_or_else(
                    || "MicMic (made when micmic starts)".into(),
                    |n| devices::call_mic(n, &self.names)
                )
            ),
            detail: "MicMic if you have it, else the first virtual cable.".into(),
        }];
        items.extend(cables.iter().map(|n| {
            let call = devices::call_mic(n, &self.names);
            Item {
                detail: format!("Call apps pick \"{call}\" as their microphone."),
                label: call,
            }
        }));
        let cur = cables
            .iter()
            .position(|n| {
                devices::call_mic(n, &self.names) == devices::call_mic(&self.draft.out, &self.names)
            })
            .map_or(0, |i| i + 1);
        let Some(i) = self.pick("Output: the virtual mic callers get", &items, cur)? else {
            return Ok(());
        };
        self.draft.out = i.checked_sub(1).map(|k| cables[k].clone()).unwrap_or_default();
        let to = if self.draft.out.is_empty() {
            auto.unwrap_or_else(|| devices::MICMIC.into())
        } else {
            self.draft.out.clone()
        };
        let call = devices::call_mic(&to, &self.names);
        self.msg = format!("Output: {call}. In call apps pick the microphone \"{call}\".");
        Ok(())
    }

    fn toggle_login(&mut self) {
        let on = self.login != Some(Login::On);
        self.say_now(if on {
            "Turning start at login on…"
        } else {
            "Turning start at login off…"
        });
        let store = self.store;
        self.msg = if on {
            match crate::autostart::turn_on(store) {
                Ok(()) => {
                    let mut m = match service::start(store) {
                        Ok(s) => format!("Start at login: on, and it runs now. {}", service::line(&s)),
                        Err(e) => format!("Start at login: on. It did not start now: {e}"),
                    };
                    if self.dirty() {
                        m += " Your unsaved changes are not in it yet: s saves them.";
                    }
                    if cfg!(target_os = "macos") {
                        m += " If callers hear nothing, allow the mic in System Settings > Privacy & Security > Microphone.";
                    }
                    m
                }
                Err(e) => format!("Could not turn start at login on: {e}"),
            }
        } else {
            match crate::autostart::turn_off(store) {
                Ok(true) => "Start at login: off. micmic keeps running for now; x stops it.".into(),
                Ok(false) => "Start at login: off.".into(),
                Err(e) => format!("Could not turn start at login off: {e}"),
            }
        };
        self.login = crate::autostart::state().ok();
    }

    /// Write the draft, then make sure the background micmic runs with it. False when
    /// nothing could be saved (the message says why).
    fn save(&mut self) -> bool {
        // Without a config.json yet, what the draft started from is what there is.
        let disk = if self.store.config_path().exists() {
            self.store.read_control()
        } else {
            Ok(self.base.clone())
        };
        let saved = disk
            .map(|disk| merge(&disk, &self.base, &self.draft))
            .and_then(|m| self.store.save_control(&m).map(|()| m));
        let merged = match saved {
            Ok(m) => m,
            Err(e) => {
                self.msg = format!("Not saved: {e}");
                return false;
            }
        };
        self.base = merged.clone();
        self.draft = merged;
        self.seen = crate::mtime(self.store);
        if service::is_running(self.store) {
            self.say_now("Saved. Waiting for the running micmic to pick it up…");
            let t = Instant::now();
            while t.elapsed() < Duration::from_secs(2) {
                if let Some(s) = service::status(self.store)
                    && applied(&s, &self.draft)
                {
                    self.status = Some(s);
                    self.msg = "Saved. The running micmic uses it now: see Callers hear above.".into();
                    return true;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            self.msg =
                "Saved. The running micmic has not shown the change yet; watch Callers hear above.".into();
        } else {
            self.say_now("Saved. Starting micmic in the background…");
            self.msg = match service::start(self.store) {
                Ok(s) => {
                    let m = format!("Saved and started. {}", service::line(&s));
                    self.status = Some(s);
                    m
                }
                Err(e) => format!("Saved, but micmic did not start: {e}"),
            };
        }
        true
    }

    fn stop(&mut self) {
        if !service::is_running(self.store) {
            self.msg = "micmic is not running.".into();
            return;
        }
        self.say_now("Stopping…");
        self.msg = match service::stop(self.store) {
            Ok(true) => {
                let mut m = "Stopped: callers get nothing from micmic now. s starts it again.".to_string();
                if self.login == Some(Login::On) {
                    m += " It also starts at your next login.";
                }
                m
            }
            Ok(false) => "micmic was not running.".into(),
            Err(e) => e.to_string(),
        };
    }

    /// Before something that reads config.json: save or drop the draft. False: don't.
    fn settle_first(&mut self, question: &str) -> Res<bool> {
        if !self.dirty() {
            return Ok(true);
        }
        let question = format!("{question}  s save them first   d discard them   Esc back");
        Ok(match self.ask(&question)? {
            Answer::Save => self.save(),
            Answer::Discard => {
                self.draft = self.base.clone();
                true
            }
            Answer::Back => false,
        })
    }

    /// The doctor for the mixed mic, on the normal screen, then back here.
    fn tune(&mut self) -> Res<()> {
        if !self.settle_first("Tune with unsaved changes?")? {
            return Ok(());
        }
        let before = self.store.load_control();
        restore();
        println!();
        // "mix": the mixed mic, what callers hear; no question which mic.
        let r = crate::doctor::run(
            self.host,
            self.store,
            crate::doctor::Opts {
                mic: Some("mix"),
                phones: self.phones.as_deref(),
            },
        );
        if let Err(e) = &r {
            println!("\n{e}");
        }
        println!("\nPress any key to go back to micmic.");
        let _ = keys::wait();
        enter()?;
        self.refresh_devices();
        self.load();
        self.msg = match r {
            Err(e) => format!("The doctor stopped: {e}"),
            Ok(()) if !same(&before, &self.base) => {
                "Tuned and saved. A running micmic uses it now; * marks the profiles that fit you.".into()
            }
            Ok(()) => {
                "Nothing changed. * marks the profiles that fit your voice: Enter on Profile picks one."
                    .into()
            }
        };
        Ok(())
    }

    /// Pick headphones, then hear the draft on them.
    fn hear(&mut self) -> Res<()> {
        self.refresh_devices();
        let phones = devices::headphones(&self.outs, &self.worn);
        if phones.is_empty() {
            self.msg = "No headphones found. Plug some in, then press h. (Not speakers: they feed back into the mic.)".into();
            return Ok(());
        }
        let items: Vec<Item> = phones
            .iter()
            .map(|n| Item {
                label: n.clone(),
                detail: "Headphones only: speakers feed back into the mic.".into(),
            })
            .collect();
        let cur = self
            .phones
            .as_ref()
            .and_then(|p| phones.iter().position(|n| n == p))
            .unwrap_or(0);
        let Some(i) = self.pick(
            "Hear it on which headphones?   (headphones only, speakers feed back)",
            &items,
            cur,
        )?
        else {
            return Ok(());
        };
        self.phones = Some(phones[i].clone());
        self.preview(&phones[i])
    }

    /// Play the draft to `phones` in this process until Esc.
    fn preview(&mut self, phones: &str) -> Res<()> {
        let mut bypass = false;
        let mut note = String::new();
        'open: loop {
            let c = preview_control(&self.draft, phones, bypass);
            let (chosen, missing) = crate::mic_devs(self.host, &c);
            if chosen.is_empty() {
                self.msg = "None of the chosen mics is connected.".into();
                return Ok(());
            }
            if !missing.is_empty() {
                note = format!("Not connected: {}.", missing.join(", "));
            }
            let outs = outputs(self.host);
            let Some((_, dev)) = outs.iter().find(|(n, _)| n == phones) else {
                self.msg = format!("{phones} is not connected.");
                return Ok(());
            };
            let shared = Shared::new(c, true);
            let run = match engine::start(&shared, chosen, dev.clone()) {
                Ok(r) => r,
                Err(e) => {
                    self.msg = format!("Could not play to {phones}: {e}");
                    return Ok(());
                }
            };
            loop {
                self.status = service::status(self.store);
                draw(&self.preview_screen(&shared, phones, bypass, &note));
                if shared.stream_failed.load(Ordering::Relaxed) {
                    note = "A device stopped; opening again.".into();
                    drop(run);
                    std::thread::sleep(Duration::from_millis(500));
                    continue 'open;
                }
                let Some(k) = keys::wait_for(TICK)? else {
                    continue;
                };
                let names = mic_names(&self.draft);
                match k {
                    Key::Quit | Key::Char('q') => {
                        drop(run);
                        self.msg = if self.dirty() {
                            "Back. s saves what you picked; callers get it then.".into()
                        } else {
                            "Back from listening.".into()
                        };
                        return Ok(());
                    }
                    Key::Left | Key::Right | Key::Up | Key::Down | Key::Char('n' | 'p') => {
                        let step = if matches!(k, Key::Left | Key::Up | Key::Char('p')) {
                            -1
                        } else {
                            1
                        };
                        let i = cli::ring(self.profile_index(), self.picks.len(), step);
                        if self.choose_profile(i).is_some() {
                            bypass = false;
                        }
                        note = std::mem::take(&mut self.msg);
                    }
                    Key::Space | Key::Enter | Key::Char('b') => {
                        bypass = !bypass;
                        note = if bypass {
                            "Raw mic: no processing, to compare. Space turns the profile back on.".into()
                        } else {
                            "Profile on.".into()
                        };
                    }
                    Key::Char('i') => {
                        let next = next_mic(&self.draft, &self.inputs);
                        note = match put_mic(&mut self.draft, next.as_deref()) {
                            Ok(()) => {
                                format!("Mic: {}.", next.as_deref().unwrap_or("automatic, the clearest"))
                            }
                            Err(e) => e,
                        };
                    }
                    _ => continue,
                }
                if mic_names(&self.draft) != names {
                    drop(run);
                    continue 'open;
                }
                shared.set_control(preview_control(&self.draft, phones, bypass));
            }
        }
    }

    fn preview_screen(&self, shared: &Shared, phones: &str, bypass: bool, note: &str) -> Vec<Line> {
        let (w, _) = term_size();
        let c = &self.draft;
        let (mic, in_db, _, out_db) = meter(shared).unwrap_or_default();
        let mut v = vec![
            bold(spread("micmic", &format!("Listening on {phones}"), w)),
            plain(""),
            plain(format!(
                "  Profile   ← {} →",
                profile_text(self.store, c, &self.picks)
            )),
            plain(format!(
                "  Sound     {}",
                if bypass {
                    "RAW MIC: no processing   (Space: the profile)"
                } else {
                    "the profile   (Space: the raw mic, to compare)"
                }
            )),
            plain(format!("  Mic       {}   now {mic}", mic_text(c, &self.inputs))),
            plain(format!(
                "  Levels    in {}   you hear {}",
                level(in_db),
                level(out_db)
            )),
            plain(""),
        ];
        let only_you =
            "Only you hear this. Callers keep getting what is saved (and running) until you press s.";
        v.splice(1..1, wrap(only_you, w.saturating_sub(1), 3).into_iter().map(dim));
        v.extend(
            hints(
                "←/→ profile  Space raw mic / profile  i next mic  Esc back (keeps your picks)",
                w.saturating_sub(1),
            )
            .into_iter()
            .map(dim),
        );
        if self.dirty() {
            v.push(bold("Unsaved changes: s on the home screen saves them."));
        }
        v.extend(wrap(note, w.saturating_sub(1), MSG_LINES).into_iter().map(plain));
        v
    }
}

/// The mic in use, its level and distance above its noise, and the output level.
fn meter(shared: &Shared) -> Option<(String, f32, f32, f32)> {
    let s = shared.snapshot.read().ok()?;
    let m = s.mics.get(s.active)?;
    let name = if s.blend {
        "overlay".to_string()
    } else {
        m.name.clone()
    };
    Some((name, m.level_db, m.snr_db, s.chain.level_db))
}

// --- The `micmic run` panel ---

const RUN_KEYS: &str = "n/p profile  1-9 pick  0 as at start  Enter bypass  i mic  o output  l list  q quit";

/// The `micmic run` window in a terminal: keys (`cli::RunKeys`) and a panel redrawn
/// in place. The supervisor's messages land on its message line (`keys::say`).
/// `notice`: what `run` had to say at start, shown until the first key.
pub fn run_panel(store: Store, live: Arc<cli::Live>, shared: Arc<Shared>, mut notice: String) {
    let Some(k) = RunKeys::new(store.clone(), live.clone()) else {
        return;
    };
    if enter().is_err() {
        restore();
        return;
    }
    if let Ok(mut m) = PANEL_MSG.lock() {
        *m = Some(String::new());
    }
    let mut list = false;
    loop {
        draw(&run_screen(&k, &live, &shared, list, &notice));
        let key = match keys::wait_for(TICK) {
            Ok(Some(key)) => key,
            Ok(None) => continue,
            Err(_) => {
                restore();
                return;
            }
        };
        notice.clear();
        match k.handle(key) {
            Act::Quit => {
                service::quit(&store);
                restore();
                println!("micmic stopped.");
                std::process::exit(0);
            }
            Act::List => list = !list,
            Act::Say(m) => {
                panel_say(&m);
            }
            Act::Nothing => {}
        }
    }
}

/// Where the sound of the `micmic run` window goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Feed {
    /// The virtual mic: callers hear it.
    Callers,
    /// Another micmic feeds the virtual mic, so this run sends nothing.
    Held,
    /// Headphones, for this run only.
    Headphones,
    /// An output that is not a virtual mic (saved or given): only whoever listens there.
    Device,
}

/// `out`: the output of the run (the headphones while `monitor`); `held`: another
/// micmic feeds the virtual mic.
pub fn feed(out: &str, monitor: bool, held: bool) -> Feed {
    if monitor {
        Feed::Headphones
    } else if !service::feeds_callers(out, false) {
        Feed::Device
    } else if held {
        Feed::Held
    } else {
        Feed::Callers
    }
}

/// The panel's top right, and the word for who hears it.
pub fn feed_words(f: Feed) -> (&'static str, &'static str) {
    match f {
        Feed::Callers => ("● Feeding the virtual mic   (q stops)", "Callers hear"),
        Feed::Held => ("○ Not feeding: another micmic does", "This run    "),
        Feed::Headphones => ("Listening on headphones: callers get nothing", "You hear    "),
        Feed::Device => ("○ Not a virtual mic: callers get nothing", "You hear    "),
    }
}

fn run_screen(k: &RunKeys, live: &cli::Live, shared: &Shared, list: bool, notice: &str) -> Vec<Line> {
    const IN: &str = "              ";
    let (w, h) = term_size();
    let c = shared.control();
    let monitor = live.monitor();
    let (output, waiting, call) = live.device();
    let f = feed(&c.out, monitor.is_some(), live.held.load(Ordering::Relaxed));
    let (top, who) = feed_words(f);
    let (id, on) = k.now(&c);
    let pick = k.list.iter().find(|p| p.id == id);
    let profile = if !on {
        "none (the mic as it is)".to_string()
    } else if id.is_empty() {
        "your own settings".to_string()
    } else {
        pick.map_or(id.clone(), |p| p.name.clone())
    };
    let fits = if pick.is_some_and(|p| p.fits) { " *" } else { "" };
    let mut v = vec![bold(spread("micmic run", top, w)), plain("")];
    let m = meter(shared);
    match &m {
        _ if f == Feed::Held => {
            v.push(plain(format!("{who}  sends nothing.")));
            v.extend(
                wrap(&waiting, w.saturating_sub(IN.len() + 1), 2)
                    .into_iter()
                    .map(|l| dim(format!("{IN}{l}"))),
            );
        }
        _ if !waiting.is_empty() => v.push(plain(format!(
            "{who}  nothing yet: waiting for devices ({waiting})."
        ))),
        None => v.push(plain(format!("{who}  starting…"))),
        Some((mic, in_db, _, _)) => {
            let p = if c.bypass { "raw mic (bypass)" } else { &profile };
            let from = format!("{who}  {mic}  {}", level(*in_db));
            let shown = if f == Feed::Callers { &call } else { &output };
            let to = format!("->  {p}  ->  {shown}");
            if from.chars().count() + 2 + to.chars().count() < w {
                v.push(plain(format!("{from}  {to}")));
            } else {
                v.push(plain(from));
                v.push(plain(format!("{IN}{to}")));
            }
            let note = if f == Feed::Headphones {
                "For this run only, to hear yourself: callers do not get this. o goes back to the virtual mic.".to_string()
            } else if f == Feed::Device {
                "Not a virtual mic: callers get nothing. o picks headphones or the virtual mic; `micmic run --out auto` sends to it.".to_string()
            } else if c.muted {
                "MUTED: callers hear silence (`micmic unmute`).".to_string()
            } else {
                format!("In Teams, Zoom or Discord pick the microphone \"{call}\".")
            };
            v.extend(indented(&note, w));
        }
    }
    v.push(plain(""));
    v.push(plain(format!(
        "  Profile   {profile}{fits}   on {}",
        k.layer_label()
    )));
    let in_use = m.as_ref().map_or("", |m| m.0.as_str());
    v.push(plain(format!(
        "  Mic       {}",
        if c.blend {
            "overlay of your mics".to_string()
        } else if c.auto {
            format!("automatic, {in_use} in use")
        } else {
            in_use.to_string()
        }
    )));
    v.push(plain(format!("  Output    {output}")));
    if let Some((_, in_db, snr, out_db)) = &m {
        v.push(plain(format!(
            "  Levels    in {}  ({snr:.0} dB above noise)   out {}",
            level(*in_db),
            level(*out_db)
        )));
    }
    if c.bypass {
        v.push(bold(
            "  BYPASS    the raw mic goes out: Enter turns the profile back on",
        ));
    }
    v.push(plain(""));
    let msg = wrap(&panel_msg(), w.saturating_sub(1), MSG_LINES);
    if list {
        let lines = k.list_lines(&c);
        let cur = k.list.iter().position(|p| p.id == id).map_or(0, |i| i + 1);
        let keys = hints(RUN_KEYS, w.saturating_sub(1)).len();
        let rows = h.saturating_sub(v.len() + 2 + keys + msg.len()).max(3);
        v.push(dim(format!(
            "Profiles for {}   (* fits your voice, > in use)",
            k.layer_label()
        )));
        for i in window(cur, lines.len(), rows) {
            v.push(plain(lines[i].clone()));
        }
    }
    v.extend(hints(RUN_KEYS, w.saturating_sub(1)).into_iter().map(dim));
    v.extend(wrap(notice, w.saturating_sub(1), MSG_LINES).into_iter().map(bold));
    v.extend(msg.into_iter().map(plain));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::MicLayer;

    fn control() -> Control {
        Control {
            mics: vec![
                MicCfg {
                    name: "USB Desk Mic".into(),
                    voice: true,
                    profile: "builtin:podcast".into(),
                    ..Default::default()
                },
                MicCfg {
                    name: "Built-in Microphone".into(),
                    ..Default::default()
                },
            ],
            profile: "builtin:neutral".into(),
            bypass: true,
            ..Default::default()
        }
    }

    fn preset(slug: &str) -> Profile {
        let t = crate::profile::PRESETS
            .iter()
            .find(|(s, _)| *s == slug)
            .unwrap()
            .1;
        Profile::parse(t).unwrap()
    }

    #[test]
    fn one_profile_runs_for_callers() {
        let mut c = control();
        let p = preset("podcast");
        let put = put_profile(&mut c, Some(("builtin:podcast", &p)));
        assert_eq!((c.profile.as_str(), c.voice), ("builtin:podcast", true));
        assert_eq!(c.settings, p.voice);
        assert!(c.mics.iter().all(|m| !m.voice), "per-mic chains off");
        assert_eq!(put.cleared, ["USB Desk Mic"]);
        assert!(put.bypass_off && !c.bypass && !put.setup);
        let note = put_note("Podcast", &put);
        assert!(note.contains("Also turned off USB Desk Mic's own profile so only one runs."));
        // Again: nothing more to clear.
        let put = put_profile(&mut c, Some(("builtin:podcast", &p)));
        assert_eq!(put, Put::default());
        assert_eq!(put_note("Podcast", &put), "Profile: Podcast.");
        // None: no processing at all.
        let mut c = control();
        let put = put_profile(&mut c, None);
        assert!(!c.voice && c.profile.is_empty() && c.mics.iter().all(|m| !m.voice));
        assert_eq!(put.cleared.len(), 1);
    }

    #[test]
    fn choosing_a_mic_fixes_it_and_adds_new_ones_out_of_the_mix() {
        let mut c = control();
        c.blend = true;
        put_mic(&mut c, Some("Built-in Microphone")).unwrap();
        assert_eq!((c.auto, c.blend, c.fixed), (false, false, 1));
        put_mic(&mut c, Some("Webcam Mic")).unwrap();
        assert_eq!(c.mics.len(), 3);
        assert_eq!(c.fixed, 2);
        assert!(!c.mics[2].on, "new mic is not mixed in");
        put_mic(&mut c, None).unwrap();
        assert!(c.auto && !c.blend);
        let mut full = Control::default();
        for i in 0..MAX_MICS {
            put_mic(&mut full, Some(&format!("Mic {i}"))).unwrap();
        }
        assert!(put_mic(&mut full, Some("One more")).is_err());

        let real: Vec<String> = ["USB Desk Mic", "Built-in Microphone"].map(String::from).to_vec();
        let mut c = control();
        assert_eq!(
            next_mic(&c, &real).as_deref(),
            Some("USB Desk Mic"),
            "auto -> first"
        );
        put_mic(&mut c, Some("USB Desk Mic")).unwrap();
        assert_eq!(next_mic(&c, &real).as_deref(), Some("Built-in Microphone"));
        put_mic(&mut c, Some("Built-in Microphone")).unwrap();
        assert_eq!(next_mic(&c, &real), None, "last -> automatic");
        assert_eq!(next_mic(&Control::default(), &[]), None);
    }

    #[test]
    fn outputs_for_callers_are_virtual_cables_only() {
        let outs: Vec<String> = [
            "External Headphones",
            "Laptop Speakers",
            "BlackHole 2ch",
            "Microsoft Teams Audio",
            "MicMic",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(output_choices(&outs), ["BlackHole 2ch", "MicMic"]);
        assert_eq!(auto_name(&outs).as_deref(), Some("MicMic"));
        assert!(output_choices(&outs[..2]).is_empty());
        let mut c = Control::default();
        assert_eq!(output_text(&c, &outs, &outs), "Automatic: MicMic (virtual mic)");
        c.out = "BlackHole 2ch".into();
        assert_eq!(output_text(&c, &outs, &outs), "BlackHole 2ch (virtual mic)");
        // With micmic's own device over BlackHole, the two are one mic to pick.
        let mac: Vec<String> = ["BlackHole 2ch", "MicMic Virtual Device"]
            .map(String::from)
            .to_vec();
        assert_eq!(output_choices(&mac), ["MicMic Virtual Device"]);
        assert_eq!(output_text(&c, &mac, &mac), "MicMic Virtual Device (virtual mic)");
        c.out = "External Headphones".into();
        assert!(output_text(&c, &outs, &outs).contains("not a virtual mic"));
        c.out = "CABLE Input (VB-Audio Virtual Cable)".into();
        assert!(output_text(&c, &outs, &outs).contains("not connected"));
        let step = if cfg!(target_os = "macos") {
            "brew install --cask blackhole-2ch"
        } else if cfg!(windows) {
            "vb-audio.com/Cable"
        } else {
            "Automatic"
        };
        assert!(install_hint().contains(step), "{}", install_hint());
    }

    #[test]
    fn preview_plays_the_draft_to_headphones_only_here() {
        let draft = Control {
            muted: true,
            ..control()
        };
        let p = preview_control(&draft, "External Headphones", false);
        assert_eq!(p.out, "External Headphones");
        assert!(!p.muted && !p.bypass);
        assert_eq!(p.profile, draft.profile);
        assert_eq!(mic_names(&p), mic_names(&draft));
        assert!(preview_control(&draft, "X", true).bypass);
    }

    #[test]
    fn unsaved_changes_and_quitting() {
        let base = control();
        let mut draft = base.clone();
        assert!(same(&base, &draft));
        put_mic(&mut draft, Some("Built-in Microphone")).unwrap();
        assert!(!same(&base, &draft));
        assert_eq!(answer(Key::Char('s')), Some(Answer::Save));
        assert_eq!(answer(Key::Char('d')), Some(Answer::Discard));
        assert_eq!(answer(Key::Quit), Some(Answer::Back));
        assert_eq!(answer(Key::Char('x')), None);
    }

    #[test]
    fn saving_keeps_what_changed_elsewhere() {
        let base = control();
        let mut draft = base.clone();
        let p = preset("podcast");
        put_profile(&mut draft, Some(("builtin:podcast", &p)));
        // Meanwhile `micmic mute` and `micmic setup out=...` ran.
        let mut disk = base.clone();
        disk.muted = true;
        disk.out = "BlackHole 2ch".into();
        let m = merge(&disk, &base, &draft);
        assert!(m.muted, "kept from disk");
        assert_eq!(m.out, "BlackHole 2ch", "kept from disk");
        assert_eq!(m.profile, "builtin:podcast", "from the draft");
        assert!(m.mics.iter().all(|x| !x.voice) && !m.bypass);
        // The draft's own output wins when it changed it.
        draft.out = "MicMic".into();
        assert_eq!(merge(&disk, &base, &draft).out, "MicMic");
    }

    #[test]
    fn saved_settings_are_seen_in_the_status() {
        let mut c = control();
        let p = preset("podcast");
        put_profile(&mut c, Some(("builtin:podcast", &p)));
        let mut s = Status {
            pid: 1,
            profile: "builtin:neutral".into(),
            mode: "auto".into(),
            output: "BlackHole 2ch".into(),
            mic_profiles: vec![MicLayer {
                mic: "USB Desk Mic".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(!applied(&s, &c), "old profile");
        s.profile = "builtin:podcast".into();
        assert!(!applied(&s, &c), "per-mic chain still on");
        s.mic_profiles.clear();
        assert!(applied(&s, &c));
        c.out = "MicMic".into();
        assert!(!applied(&s, &c), "other output");
        s.output = "MicMic".into();
        assert!(applied(&s, &c));
        put_mic(&mut c, Some("Built-in Microphone")).unwrap();
        assert!(!applied(&s, &c), "mode");
    }

    #[test]
    fn drawing_helpers() {
        assert_eq!(bar(-60.0, 8), "▯▯▯▯▯▯▯▯");
        assert_eq!(bar(-120.0, 8), "▯▯▯▯▯▯▯▯");
        assert_eq!(bar(0.0, 8), "▮▮▮▮▮▮▮▮");
        assert_eq!(bar(6.0, 8), "▮▮▮▮▮▮▮▮");
        assert_eq!(bar(-30.0, 8), "▮▮▮▮▯▯▯▯");
        assert_eq!(bar(f32::NAN, 4), "▯▯▯▯");
        assert!(level(-23.4).ends_with(" -23 dBFS"));
        assert!(level(-120.0).ends_with("-- dBFS"));
        assert_eq!(window(0, 5, 10), 0..5);
        assert_eq!(window(0, 30, 10), 0..10);
        assert_eq!(window(15, 30, 10), 10..20);
        assert_eq!(window(29, 30, 10), 20..30);
        assert!(window(29, 30, 10).contains(&29));
        assert_eq!(window(3, 30, 0), 3..4);
        assert_eq!(spread("a", "b", 10), "a       b", "one column spare");
        assert_eq!(spread("long", "text", 4), "long   text");
        assert_eq!(wrap("one two three four", 10, 9), ["one two", "three four"]);
        assert_eq!(wrap("a\nb\nc", 10, 2), ["a", "b"]);
        assert!(wrap("", 10, 3).is_empty());
    }

    #[test]
    fn the_top_says_what_callers_hear() {
        assert!(
            status_lines(None, 0, 80)[2]
                .text
                .contains("nothing from micmic: it is not running")
        );
        let mut s = Status {
            pid: 1,
            started: 100,
            updated: 7600,
            background: true,
            version: env!("CARGO_PKG_VERSION").into(),
            output: "BlackHole 2ch".into(),
            mic: "USB Desk Mic".into(),
            profile: "builtin:podcast".into(),
            profile_name: "Podcast".into(),
            in_db: -23.0,
            ..Default::default()
        };
        let v = status_lines(Some(&s), 7600, 100);
        assert!(v[0].text.ends_with("● Running in the background (2 h 5 min)"));
        assert!(v[2].text.starts_with("Callers hear  USB Desk Mic  "));
        assert!(v[2].text.ends_with("->  Podcast  ->  BlackHole 2ch"));
        assert!(v[3].text.contains("pick the microphone \"BlackHole 2ch\""));
        assert_eq!(v.len(), 4);
        s.bypass = true;
        s.mic_profiles = vec![MicLayer {
            mic: "USB Desk Mic".into(),
            profile_name: "Clean".into(),
            ..Default::default()
        }];
        s.version = "0.9.0".into();
        let v = status_lines(Some(&s), 7600, 100);
        assert!(v[2].text.contains("raw mic (bypass)"));
        assert!(v[4].text.contains("USB Desk Mic's own profile Clean runs first"));
        assert!(v[5].text.contains("It runs micmic 0.9.0"));
        s.waiting = "no mic selected".into();
        assert!(
            status_lines(Some(&s), 7600, 80)[2]
                .text
                .contains("waiting for devices (no mic selected)")
        );
    }

    #[test]
    fn rows_name_the_profile_and_mic() {
        let dir = std::env::temp_dir().join(format!("micmic-home-{}", std::process::id()));
        let store = Store::new(dir.clone());
        let picks = cli::picks(&store, &Default::default());
        let mut c = control();
        assert!(profile_text(&store, &c, &picks).contains("bypass on"));
        let p = preset("podcast");
        put_profile(&mut c, Some(("builtin:podcast", &p)));
        assert_eq!(profile_text(&store, &c, &picks), format!("{} (built-in)", p.name));
        c.settings.hpf_hz += 20.0;
        assert!(profile_text(&store, &c, &picks).ends_with(", changed since"));
        c.voice = false;
        assert_eq!(profile_text(&store, &c, &picks), "None: the mic as it is");
        let real: Vec<String> = vec!["USB Desk Mic".into()];
        assert!(mic_text(&c, &real).starts_with("Automatic"));
        put_mic(&mut c, Some("USB Desk Mic")).unwrap();
        assert_eq!(mic_text(&c, &real), "USB Desk Mic");
        put_mic(&mut c, Some("Built-in Microphone")).unwrap();
        assert_eq!(mic_text(&c, &real), "Built-in Microphone (not connected)");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn health_says_live_and_login() {
        let on = Login::On;
        let (tone, text) = health(None, Some(&on), 0);
        assert_eq!(
            (tone, text.as_str()),
            (Tone::Bad, "○ Not running · starts at login")
        );
        let mut s = Status {
            started: 100,
            background: true,
            ..Default::default()
        };
        let (tone, text) = health(Some(&s), Some(&Login::Off), 160);
        assert_eq!(tone, Tone::Good);
        assert_eq!(text, "● Live in the background (1 min) · does not start at login");
        let broken = Login::Broken("moved".into());
        let (tone, text) = health(Some(&s), Some(&broken), 160);
        assert_eq!(tone, Tone::Bad);
        assert!(text.ends_with("will NOT start at login: moved"));
        s.muted = true;
        assert!(health(Some(&s), None, 160).1.contains("MUTED"));
        s.waiting = "no mic".into();
        assert!(health(Some(&s), None, 160).1.contains("waiting for devices"));
    }

    #[test]
    fn the_run_panel_says_who_hears_it() {
        assert_eq!(feed("", false, false), Feed::Callers);
        assert_eq!(feed("BlackHole 2ch", false, false), Feed::Callers);
        assert_eq!(feed("BlackHole 2ch", false, true), Feed::Held);
        assert_eq!(feed("External Headphones", true, true), Feed::Headphones);
        // A saved real output (or an aggregate device) feeds nobody but you.
        assert_eq!(feed("External Headphones", false, false), Feed::Device);
        assert_eq!(feed("Aggregate Device", false, true), Feed::Device);
        assert!(feed_words(Feed::Callers).0.contains("Feeding the virtual mic"));
        assert_eq!(feed_words(Feed::Callers).1, "Callers hear");
        for f in [Feed::Held, Feed::Headphones, Feed::Device] {
            assert!(!feed_words(f).0.contains("Feeding"), "{f:?}");
            assert_ne!(feed_words(f).1, "Callers hear", "{f:?}");
        }
    }

    #[test]
    fn narrow_windows_lose_no_key() {
        for text in [HOME_KEYS, RUN_KEYS] {
            let lines = hints(text, 39);
            assert!(lines.iter().all(|l| l.chars().count() <= 39), "{lines:?}");
            assert!(lines.last().is_some_and(|l| l.ends_with("q quit")));
        }
        let s = Status {
            mic: "A Very Long Microphone Name Indeed".into(),
            output: "BlackHole 2ch".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            ..Default::default()
        };
        let v = status_lines(Some(&s), 0, 80);
        assert!(v[3].text.ends_with("->  BlackHole 2ch"), "{v:?}");
    }

    #[test]
    fn panel_messages_go_to_the_panel_only_while_it_is_open() {
        // No panel: the caller prints.
        assert!(!panel_say("hello"));
    }
}
