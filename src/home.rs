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
use crate::plain;
use crate::profile::Profile;
use crate::service::{self, Status};
use crate::store::Store;
use crate::ui::{self, Button, HomeView, Page, Part, Signal, Tone, button};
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
    crossterm::execute!(out, crossterm::event::EnableMouseCapture)?;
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
        if entered {
            let _ = crossterm::execute!(out, crossterm::event::DisableMouseCapture);
        }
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
    Good,
    Warn,
    Bad,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub style: Style,
    pub text: String,
    /// The entry of a list this line is, for a click.
    pub choice: Option<usize>,
}

impl Line {
    /// This line as entry `i` of its list.
    pub fn at(mut self, i: usize) -> Line {
        self.choice = Some(i);
        self
    }
}

fn line(style: Style, text: impl Into<String>) -> Line {
    Line {
        style,
        text: text.into(),
        choice: None,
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

pub fn selected(t: impl Into<String>) -> Line {
    line(Style::Selected, t)
}

/// `NO_COLOR` set to anything (no-color.org).
fn colourless() -> bool {
    std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty())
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
        let _ = t.draw(|f| {
            frame(f);
            if colourless() {
                ui::no_colour(f.buffer_mut());
            }
        });
    }
}

/// Draw a page.
pub fn show_page(p: &Page) {
    draw_with(|f| ui::page(f, p));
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

/// The home screen's picture of what callers get now.
#[derive(Debug)]
pub struct Now {
    pub signal: Signal,
    /// From the mic, dBFS; `None` while nothing is read.
    pub level: Option<f32>,
    /// What callers hear, or what to do about it.
    pub sentence: String,
    pub notes: Vec<String>,
}

/// `idle`: the path the draft would take, shown while nothing runs.
pub fn now_playing(s: Option<&Status>, idle: Signal) -> Now {
    let Some(s) = s else {
        return Now {
            signal: Signal {
                flowing: false,
                ..idle
            },
            level: None,
            sentence: "Callers hear nothing from micmic: it is not running. Save & run starts it.".into(),
            notes: Vec::new(),
        };
    };
    let voice = if s.bypass {
        "processing off"
    } else if s.profile.is_empty() {
        "your settings"
    } else {
        &s.profile_name
    };
    let waiting = !s.waiting.is_empty();
    let call = if s.output.is_empty() {
        idle.call
    } else {
        s.call_mic()
    };
    let sentence = if waiting {
        format!("Callers hear nothing yet: waiting for devices ({}).", s.waiting)
    } else if s.muted {
        "Callers hear silence: you are muted. Unmute (m) turns you back on.".into()
    } else if s.bypass {
        format!("Callers hear your mic as it is. In your call app pick the microphone \"{call}\".")
    } else {
        format!("Callers hear you. In your call app pick the microphone \"{call}\".")
    };
    let mut notes: Vec<String> = s
        .mic_profiles
        .iter()
        .map(|m| {
            let p = if m.profile_name.is_empty() {
                "own settings"
            } else {
                &m.profile_name
            };
            format!("(+ {}'s own profile {p} runs first)", m.mic)
        })
        .collect();
    if s.version != env!("CARGO_PKG_VERSION") {
        notes.push(format!(
            "It runs micmic {}: Stop, then Save & run, restarts it as {}.",
            s.version,
            env!("CARGO_PKG_VERSION")
        ));
    }
    Now {
        signal: Signal {
            mic: if s.mic.is_empty() { idle.mic } else { s.mic.clone() },
            voice: voice.to_string(),
            call,
            flowing: !waiting && !s.muted,
        },
        level: (!waiting).then_some(s.in_db),
        sentence,
        notes,
    }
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
        return "All your mics mixed (`micmic setup mode=auto` undoes it)".into();
    }
    if c.auto {
        return "Automatic (the clearest mic)".into();
    }
    match c.mics.get(c.fixed) {
        Some(m) if real.contains(&m.name) => m.name.clone(),
        Some(m) => format!("{} (not connected)", m.name),
        None => "Automatic (the clearest mic)".into(),
    }
}

/// The Output row.
pub fn output_text(c: &Control, outs: &[String], names: &[String]) -> String {
    if c.out.is_empty() {
        return match auto_name(outs) {
            Some(n) => format!("Automatic ({})", devices::call_mic(&n, names)),
            None if cfg!(target_os = "linux") => "Automatic (MicMic, made on start)".into(),
            None => "No virtual mic found (Enter shows how to get one)".into(),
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
    "How your voice sounds to callers. * fits your voice: Tune my voice finds out.",
    "Which mic micmic listens to. Automatic takes the clearest one as you talk.",
    "The virtual mic micmic speaks into. Your call app picks its other end.",
    "Start micmic by itself every time you log in. Enter switches it.",
];

pub const HOME_KEYS: &str = "↑/↓ move  ←/→ buttons  Enter choose  Esc quit  ? help";

/// The keys of the action buttons, in their order: Enter on a button is its key.
const ACTIONS: [char; 9] = ['s', 't', 'h', 'm', 'x', 'c', 'w', '?', 'q'];

/// The action buttons of the home screen.
/// `raw`: whether the raw mic is heard, `None` while not hearing yourself.
pub fn actions(muted: bool, raw: Option<bool>) -> Vec<Button> {
    let hear = if raw.is_some() {
        "Stop hearing"
    } else {
        "Hear myself"
    };
    let effects = if raw == Some(true) {
        "Effects on"
    } else {
        "Raw mic"
    };
    let mute = if muted { "Unmute" } else { "Mute" };
    let mut labels = vec![
        "Save & run",
        "Tune my voice",
        hear,
        mute,
        "Stop",
        "Check",
        "Setup",
        "Help",
        "Quit",
    ];
    let mut keys = ACTIONS.to_vec();
    if raw.is_some() {
        labels.insert(3, effects);
        keys.insert(3, 'b');
    }
    labels
        .into_iter()
        .zip(keys)
        .map(|(l, k)| button(l, Some(k)))
        .collect()
}

/// Where the highlight goes: the rows one below the other, then the buttons as one
/// line of their own, which ←/→ walk along.
/// `n`: how many buttons there are.
pub fn step(cur: usize, k: Key, n: usize) -> usize {
    let rows = ROWS.len();
    let on_button = cur >= rows;
    match k {
        Key::Up if on_button => rows - 1,
        Key::Up if cur == 0 => rows,
        Key::Up => cur - 1,
        Key::Down if on_button => 0,
        Key::Down => cur + 1,
        Key::Left if on_button => rows + cli::ring(Some(cur - rows), n, -1),
        Key::Right if on_button => rows + cli::ring(Some(cur - rows), n, 1),
        _ => cur,
    }
}

/// The `?` box.
pub const HELP: &[&str] = &[
    "Arrows, Enter, Esc. Or a letter:",
    "",
    "s  save, run in the background",
    "t  tune my voice: record, improve",
    "h  hear myself on headphones, on/off",
    "b  raw mic or effects, to compare",
    "m  mute or unmute (callers hear silence)",
    "x  stop micmic",
    "c  check everything is in place",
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
        Some(Login::On) if crate::autostart::caveat().is_some() => {
            "may not start at login (check says why)".to_string()
        }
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

/// The home screen's words, without marks, boxes or bars.
fn plain_status(v: &HomeView) -> Vec<String> {
    let health = v
        .health
        .1
        .trim_start_matches(['●', '○', ' '])
        .replace(" · ", ", ");
    let mut out = vec![format!("{health}."), v.sentence.clone()];
    out.extend(v.notes.iter().cloned());
    if let Some(db) = v.level {
        out.push(format!("Your mic level: {}.", plain::level(db)));
    }
    if v.dirty {
        out.push("Unsaved changes: Save and run gives them to your callers.".into());
    }
    out
}

/// The numbered menu: the settings (keys `1` to `4`, their row), then the actions
/// but Help and Quit, each with the key that does it.
fn plain_menu(v: &HomeView) -> Vec<(String, Key)> {
    let rows = v
        .rows
        .iter()
        .zip('1'..)
        .map(|((name, value), n)| (format!("{name}: {value}"), Key::Char(n)));
    let actions = v
        .buttons
        .iter()
        .filter_map(|b| Some((b.label.clone(), b.key?)))
        .filter(|(_, k)| !matches!(k, '?' | 'q'))
        .map(|(l, k)| (l, Key::Char(k)));
    rows.chain(actions).collect()
}

/// A picker's entry on one line: no columns, the mark in words.
fn plain_item(label: &str, detail: &str) -> String {
    let words = label.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut s = match words.strip_prefix("* ") {
        Some(rest) => format!("{rest}, fits your voice"),
        None => words,
    };
    if !detail.is_empty() {
        s = format!("{s}. {detail}");
    }
    s
}

/// One entry of a picker.
struct Item {
    label: String,
    detail: String,
}

/// `text` after `head`, the lines that follow indented under it.
fn hanging(head: &str, text: &str, w: usize) -> Vec<String> {
    let n = head.chars().count();
    wrap(text, w.saturating_sub(n).max(16), 6)
        .into_iter()
        .enumerate()
        .map(|(i, l)| {
            if i == 0 {
                format!("{head}{l}")
            } else {
                format!("{}{l}", " ".repeat(n))
            }
        })
        .collect()
}

/// The `micmic check` report as a page: a verdict, then a mark and a word per line.
pub fn check_page(items: &[crate::check::Item], w: usize) -> Page {
    use crate::check::Level;
    let count = |l: Level| items.iter().filter(|i| i.level == l).count();
    let (fails, notes) = (count(Level::Fail), count(Level::Note));
    let (tone, verdict) = match (fails, notes) {
        (0, 0) => (Tone::Good, "All good: micmic is ready.".to_string()),
        (0, _) => (Tone::Good, "Ready. There are notes worth a look.".into()),
        (1, _) => (Tone::Bad, "1 thing needs fixing.".into()),
        (n, _) => (Tone::Bad, format!("{n} things need fixing.")),
    };
    let mut body = vec![Part::Text(bold(verdict)), Part::Text(plain(""))];
    for i in items {
        let (tag, style) = match i.level {
            Level::Ok => ("✓ ok  ", Style::Good),
            Level::Note => ("! note", Style::Warn),
            Level::Fail => ("✗ FAIL", Style::Bad),
        };
        let head = if w >= 50 {
            format!("{tag}  {:<13} ", i.what)
        } else {
            format!("{tag}  {}: ", i.what)
        };
        body.extend(
            hanging(&head, &i.detail, w)
                .into_iter()
                .map(|t| Part::Text(line(style, t))),
        );
        if !i.fix.is_empty() {
            body.extend(
                hanging("        Fix: ", &i.fix, w)
                    .into_iter()
                    .map(|t| Part::Text(plain(t))),
            );
        }
    }
    Page {
        right: "check".into(),
        title: "micmic check".into(),
        tone: Some(tone),
        body,
        buttons: vec![button("Back", None)],
        keys: "any key back",
        ..Default::default()
    }
}

/// A list to choose from, the highlighted entry explained below it.
pub fn pick_page(title: &str, about: &str, items: &[(String, String)], cur: usize, w: usize) -> Page {
    let mut body: Vec<Part> = Vec::new();
    if !about.is_empty() {
        body.extend(wrap(about, w, 3).into_iter().map(|l| Part::Text(dim(l))));
        body.push(Part::Text(plain("")));
    }
    for (i, (label, _)) in items.iter().enumerate() {
        let mark = if i == cur { "›" } else { " " };
        let text = ui::cut(&format!("{mark} {label}"), w);
        let l = if i == cur { selected(text) } else { plain(text) };
        body.push(Part::Text(l.at(i)));
    }
    let note = items.get(cur).map_or_else(Vec::new, |(_, detail)| {
        wrap(detail, w, 3)
            .into_iter()
            .map(|l| dim(format!(" {l}")))
            .collect()
    });
    Page {
        title: title.to_string(),
        body,
        note,
        keys: "↑/↓ move  Enter choose  Esc back",
        ..Default::default()
    }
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
    /// A question and the highlighted answer.
    asking: Option<(String, usize)>,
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
    hearing: Option<Hearing>,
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
        asking: None,
        help: false,
        picks: Vec::new(),
        inputs: Vec::new(),
        outs: Vec::new(),
        names: Vec::new(),
        worn: Vec::new(),
        devices_at: Instant::now(),
        phones: None,
        hearing: None,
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
    let guard = if plain::on() {
        println!("micmic {}, plain mode.", env!("CARGO_PKG_VERSION"));
        None
    } else {
        let g = Guard;
        enter()?;
        Some(g)
    };
    let main = |h: &mut Home| {
        if plain::on() { h.plain_main() } else { h.main() }
    };
    let r = if first_run {
        h.setup().and_then(|()| main(&mut h))
    } else {
        main(&mut h)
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
        self.hearing = None;
        let r = wizard::run(self.host, self.store);
        self.refresh_devices();
        self.load();
        self.msg = match r {
            Ok(wizard::End::Done(m)) => m,
            Ok(wizard::End::Left) => "Setup left. The Setup button (w) runs it again.".into(),
            Err(e) => format!("Setup stopped: {e}"),
        };
        Ok(())
    }

    /// What `micmic check` says, until a key.
    fn check(&mut self) -> Res<()> {
        let items = crate::check::report(&crate::check::gather(self.host, self.store));
        if plain::on() {
            for i in &items {
                println!("{}", i.line());
            }
            return Ok(());
        }
        let mut scroll = 0;
        loop {
            let mut p = check_page(&items, ui::inner(term_size().0));
            p.scroll = scroll;
            let (w, h) = term_size();
            let max = ui::overflow(&p, w, h);
            if max > 0 {
                p.keys = "↑/↓ scroll  any other key back";
            }
            show_page(&p);
            if let Some(k) = keys::wait_for(TICK)?
                && !ui::scrolled(k, &mut scroll, max)
            {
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
        self.follow_draft();
    }

    /// The path the draft would take, for while nothing runs.
    fn idle(&self) -> Signal {
        let c = &self.draft;
        let voice = match self.picks.iter().find(|p| p.id == c.profile) {
            _ if !c.voice => "processing off".to_string(),
            Some(p) => p.name.clone(),
            None => "your settings".to_string(),
        };
        let out = if is_cable(&c.out) {
            Some(c.out.clone())
        } else {
            auto_name(&self.outs)
        };
        Signal {
            mic: c
                .mics
                .get(c.fixed)
                .filter(|_| !c.auto && !c.blend)
                .map_or_else(|| "your mic".into(), |m| m.name.clone()),
            voice,
            call: out.map_or_else(|| "virtual mic".into(), |n| devices::call_mic(&n, &self.names)),
            flowing: false,
        }
    }

    fn buttons(&self) -> Vec<Button> {
        let raw = self.hearing.as_ref().map(|h| h.control.bypass);
        actions(self.draft.muted, raw)
    }

    fn view(&self) -> HomeView {
        let now = service::now();
        let c = &self.draft;
        let mut playing = now_playing(self.status.as_ref(), self.idle());
        for m in c.mics.iter().filter(|m| m.voice) {
            playing.notes.push(format!(
                "{}'s own profile runs first (pick a profile to run only one)",
                m.name
            ));
        }
        let values = [
            profile_text(self.store, c, &self.picks),
            mic_text(c, &self.inputs),
            output_text(c, &self.outs, &self.names),
            match &self.login {
                Some(Login::On) if crate::autostart::caveat().is_some() => {
                    "On, but may not start (Check says why)".into()
                }
                Some(Login::On) => "On".into(),
                Some(Login::Off) => "Off".into(),
                Some(Login::Broken(_)) => "On, but it will NOT start (Enter fixes it)".into(),
                None => "Unknown".into(),
            },
        ];
        if let Some(h) = &self.hearing {
            let what = if h.control.bypass {
                "the raw mic"
            } else {
                "your profile"
            };
            playing
                .notes
                .insert(0, format!("\u{266a} You hear {what} on {}.", h.control.out));
            if let Some((_, in_db, ..)) = meter(&h.shared) {
                playing.level = Some(in_db);
            }
        }
        let mut about = ROW_HELP.get(self.row).copied().unwrap_or_default().to_string();
        if self.row == 0
            && c.voice
            && let Some(p) = self.picks.iter().find(|p| p.id == c.profile)
        {
            about = p.description.clone();
        }
        HomeView {
            health: health(self.status.as_ref(), self.login.as_ref(), now),
            signal: playing.signal,
            level: playing.level,
            sentence: playing.sentence,
            notes: playing.notes,
            rows: ROWS.into_iter().zip(values).collect(),
            buttons: self.buttons(),
            cur: self.row,
            about,
            keys: HOME_KEYS,
            dirty: self.dirty(),
            msg: self.msg.clone(),
            ask: self.asking.as_ref().map(|(q, cur)| {
                (
                    q.clone(),
                    vec![
                        button("Save", Some('s')),
                        button("Discard", Some('d')),
                        button("Go back", None),
                    ],
                    *cur,
                )
            }),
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
        if plain::on() {
            println!("{msg}");
        } else {
            self.show();
        }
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
            let k = match k {
                Key::Click(x, y) => match ui::hit(x, y) {
                    Some(ui::Hit::Row(i)) => {
                        self.row = i;
                        Key::Enter
                    }
                    Some(ui::Hit::Button(i)) => {
                        self.row = ROWS.len() + i;
                        Key::Enter
                    }
                    _ => continue,
                },
                k => k,
            };
            // Enter on a button is the button's key.
            let k = match k {
                Key::Enter | Key::Space if self.row >= ROWS.len() => self
                    .buttons()
                    .get(self.row - ROWS.len())
                    .and_then(|b| b.key)
                    .map_or(k, Key::Char),
                k => k,
            };
            if self.act(k)? {
                return Ok(());
            }
        }
    }

    /// Do what a key of the home screen asks for. True to close it.
    fn act(&mut self, k: Key) -> Res<bool> {
        match k {
            Key::Char('?') => self.help = true,
            Key::Char('c') => self.check()?,
            Key::Char('w') => {
                if self.settle_first("Set up with unsaved changes?")? {
                    self.setup()?;
                }
            }
            Key::Up | Key::Down | Key::Left => self.row = step(self.row, k, self.buttons().len()),
            Key::Right if self.row >= ROWS.len() => self.row = step(self.row, k, self.buttons().len()),
            Key::Enter | Key::Right => self.change()?,
            Key::Char('m') => self.mute(),
            Key::Char('h') => self.hear()?,
            Key::Char('b') => self.raw()?,
            Key::Char('t') => self.tune()?,
            Key::Char('s') => {
                self.save();
            }
            Key::Char('x') => self.stop(),
            Key::Char('q') | Key::Quit => return self.leave(),
            _ => {}
        }
        Ok(false)
    }

    /// The home screen as lines and a numbered menu (`plain`): the settings, then
    /// the actions, in the order of the buttons. Their letters work too.
    fn plain_main(&mut self) -> Res<()> {
        loop {
            self.tick();
            let v = self.view();
            println!();
            for l in plain_status(&v) {
                println!("{l}");
            }
            let msg = std::mem::take(&mut self.msg);
            if !msg.is_empty() {
                println!("{msg}");
            }
            let items = plain_menu(&v);
            for (i, (label, _)) in items.iter().enumerate() {
                println!("{}. {label}", i + 1);
            }
            println!("0. Quit");
            let Some(line) = plain::read("Type a number, then Enter (Enter alone: read the status again)")
            else {
                return Ok(());
            };
            let k = match plain::parse(&line, items.len()) {
                plain::Typed::Nth(i) => items[i].1,
                plain::Typed::Back => Key::Quit,
                plain::Typed::Enter => continue,
                plain::Typed::Other => match line.chars().next() {
                    Some(c) if line.len() == 1 && (ACTIONS.contains(&c) || c == 'b') && c != '?' => {
                        Key::Char(c)
                    }
                    _ => {
                        println!("Not in the list.");
                        continue;
                    }
                },
            };
            // A setting is picked by putting the highlight on its row.
            let k = match k {
                Key::Char(n @ '1'..='4') => {
                    self.row = n as usize - '1' as usize;
                    Key::Enter
                }
                k => k,
            };
            if self.act(k)? {
                return Ok(());
            }
        }
    }

    /// Ask with buttons until one is chosen (arrows and Enter, or s, d, Esc).
    fn ask(&mut self, question: &str) -> Res<Answer> {
        if plain::on() {
            println!("{question}");
            let items = ["Save", "Discard the changes"].map(String::from);
            return Ok(match plain::menu(&items, "Go back", None) {
                Some(0) => Answer::Save,
                Some(_) => Answer::Discard,
                None => Answer::Back,
            });
        }
        let mut cur = 0;
        loop {
            self.tick();
            self.asking = Some((question.to_string(), cur));
            self.show();
            let Some(k) = keys::wait_for(TICK)? else {
                continue;
            };
            let k = ui::click(k, &mut cur);
            let a = match k {
                Key::Left | Key::Up => {
                    cur = cli::ring(Some(cur), 3, -1);
                    None
                }
                Key::Right | Key::Down => {
                    cur = cli::ring(Some(cur), 3, 1);
                    None
                }
                Key::Enter | Key::Space => Some(match cur {
                    0 => Answer::Save,
                    1 => Answer::Discard,
                    _ => Answer::Back,
                }),
                k => answer(k),
            };
            if let Some(a) = a {
                self.asking = None;
                return Ok(a);
            }
        }
    }

    /// Mute or unmute callers at once: saved by itself, whatever the draft holds.
    fn mute(&mut self) {
        let on = !self.draft.muted;
        let saved = if self.store.config_path().exists() {
            self.store.read_control()
        } else {
            Ok(self.base.clone())
        };
        let saved = saved.and_then(|mut c| {
            c.muted = on;
            self.store.save_control(&c)
        });
        self.msg = match saved {
            Ok(()) => {
                (self.base.muted, self.draft.muted) = (on, on);
                self.seen = crate::mtime(self.store);
                if on {
                    "Muted: callers hear silence until you unmute.".into()
                } else {
                    "Unmuted: callers hear you again.".into()
                }
            }
            Err(e) => format!("Not changed: {e}"),
        };
    }

    /// True when the home screen may close.
    fn leave(&mut self) -> Res<bool> {
        if !self.dirty() {
            return Ok(true);
        }
        match self.ask("Save first? Your changes are not saved yet.")? {
            // Not saved: stay, so the reason can be read.
            Answer::Save => Ok(self.save()),
            Answer::Discard => Ok(true),
            Answer::Back => Ok(false),
        }
    }

    /// A list to choose from; `None` on Esc.
    fn pick(&mut self, title: &str, about: &str, items: &[Item], cur: usize) -> Res<Option<usize>> {
        let mut cur = cur.min(items.len().saturating_sub(1));
        if plain::on() {
            println!("\n{title}");
            // The note on the `*` mark is left out: each entry says it in words.
            if !about.is_empty() && !about.starts_with('*') {
                println!("{about}");
            }
            let lines: Vec<String> = items.iter().map(|i| plain_item(&i.label, &i.detail)).collect();
            return Ok(plain::menu(&lines, "Keep it as it is", None));
        }
        let list: Vec<(String, String)> = items
            .iter()
            .map(|i| (i.label.clone(), i.detail.clone()))
            .collect();
        loop {
            self.tick();
            show_page(&pick_page(title, about, &list, cur, ui::inner(term_size().0)));
            let Some(k) = keys::wait_for(TICK)? else {
                continue;
            };
            match ui::click(k, &mut cur) {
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
            "Profile: what callers hear",
            "* fits your voice (Tune my voice marks them).",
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
        let Some(i) = self.pick("Mic: which one micmic reads", "", &items, cur)? else {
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
        let Some(i) = self.pick("Output: the virtual mic callers get", "", &items, cur)? else {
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
                        m += " Your unsaved changes are not in it yet: Save & run saves them.";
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
                Ok(true) => "Start at login: off. micmic keeps running for now; Stop ends it.".into(),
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
                    self.msg = "Saved. The running micmic uses it now.".into();
                    return true;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            self.msg = "Saved. The running micmic has not shown the change yet; watch the top.".into();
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
                let mut m = "Stopped: callers get nothing from micmic now. Save & run starts it.".to_string();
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
        Ok(match self.ask(question)? {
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
        self.hearing = None;
        if !plain::on() {
            restore();
        }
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
        if !plain::on() {
            println!("\nPress any key to go back to micmic.");
            let _ = keys::wait();
            enter()?;
        }
        self.refresh_devices();
        self.load();
        self.msg = match r {
            Err(e) => format!("Tuning stopped: {e}"),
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

    /// The "Hear myself" switch: play the draft to headphones, or stop.
    fn hear(&mut self) -> Res<()> {
        if self.hearing.take().is_some() {
            self.msg = "You no longer hear yourself.".into();
            return Ok(());
        }
        self.refresh_devices();
        let phones = devices::headphones(&self.outs, &self.worn);
        if phones.is_empty() {
            self.msg = "No headphones found. Plug some in, then choose Hear myself. (Not speakers: they feed back into the mic.)".into();
            return Ok(());
        }
        let cur = self
            .phones
            .as_ref()
            .and_then(|p| phones.iter().position(|n| n == p))
            .unwrap_or(0);
        let default = devices::default_output(self.host).and_then(|d| phones.iter().position(|n| *n == d));
        let i = if let Some(i) = default {
            i
        } else if phones.len() == 1 {
            0
        } else {
            let items: Vec<Item> = phones
                .iter()
                .map(|n| Item {
                    label: n.clone(),
                    detail: "Headphones only: speakers feed back into the mic.".into(),
                })
                .collect();
            let Some(i) = self.pick(
                "Hear it on which headphones?",
                "Headphones only: speakers feed back into the mic.",
                &items,
                cur,
            )?
            else {
                return Ok(());
            };
            i
        };
        self.phones = Some(phones[i].clone());
        self.start_hearing(&phones[i], false);
        Ok(())
    }

    /// Switch between the raw mic and the profile, turning the listening on first.
    fn raw(&mut self) -> Res<()> {
        let bypass = match &self.hearing {
            Some(h) => !h.control.bypass,
            None => {
                self.hear()?;
                true
            }
        };
        if let Some(h) = &mut self.hearing {
            h.control.bypass = bypass;
            h.shared.set_control(h.control.clone());
            self.msg = if bypass {
                "You hear the raw mic. Callers are not affected.".into()
            } else {
                "You hear your profile. Callers are not affected.".into()
            };
        }
        Ok(())
    }

    fn start_hearing(&mut self, phones: &str, bypass: bool) {
        let control = preview_control(&self.draft, phones, bypass);
        match Hearing::open(self.host, control) {
            Ok((h, missing)) => {
                self.msg = if missing.is_empty() {
                    format!("You hear yourself on {phones}. Callers are not affected.")
                } else {
                    format!("Not connected: {}.", missing.join(", "))
                };
                self.hearing = Some(h);
            }
            Err(e) => self.msg = e,
        }
    }

    /// Keep what is heard the same as the draft.
    fn follow_draft(&mut self) {
        let Some(h) = &mut self.hearing else { return };
        if h.shared.stream_failed.load(Ordering::Relaxed) {
            self.hearing = None;
            self.msg = "A device stopped, so you no longer hear yourself.".into();
            return;
        }
        let (phones, bypass) = (h.control.out.clone(), h.control.bypass);
        let next = preview_control(&self.draft, &phones, bypass);
        if mic_names(&next) != mic_names(&h.control) {
            self.hearing = None;
            self.start_hearing(&phones, bypass);
        } else if !same(&next, &h.control) {
            h.shared.set_control(next.clone());
            h.control = next;
        }
    }
}

/// What "Hear myself" runs; dropping it stops the sound.
struct Hearing {
    _run: engine::Running,
    shared: std::sync::Arc<Shared>,
    control: Control,
}

impl Hearing {
    /// Play `control` to its output, which must be headphones; also the chosen mics
    /// that are not connected.
    fn open(host: &cpal::Host, control: Control) -> Result<(Hearing, Vec<String>), String> {
        let phones = control.out.clone();
        let (chosen, missing) = crate::mic_devs(host, &control);
        if chosen.is_empty() {
            return Err("None of the chosen mics is connected.".into());
        }
        let outs = outputs(host);
        let Some((_, dev)) = outs.iter().find(|(n, _)| *n == phones) else {
            return Err(format!("{phones} is not connected."));
        };
        let shared = Shared::new(control.clone(), true);
        let run = engine::start(&shared, chosen, dev.clone())
            .map_err(|e| format!("Could not play to {phones}: {e}"))?;
        let h = Hearing {
            _run: run,
            shared,
            control,
        };
        Ok((h, missing))
    }
}

/// The run panel's "Hear myself": on the system output (if headphones), next to what
/// callers get. It asks nothing: the panel has no picker.
fn hear_run(host: &cpal::Host, control: &Control) -> Result<Hearing, String> {
    let found = outputs(host);
    let outs: Vec<String> = found.iter().map(|(n, _)| n.clone()).collect();
    let phones = devices::headphones(&outs, &devices::worn(&found));
    let default = devices::default_output(host).filter(|d| phones.contains(d));
    let Some(phones) = default.as_ref().or(phones.first()) else {
        return Err("No headphones found (speakers would feed back).".into());
    };
    let control = preview_control(control, phones, control.bypass);
    Ok(Hearing::open(host, control)?.0)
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

const RUN_KEYS: &str = "←/→ button  Enter press  ↑/↓ profile  1-9 pick  0 as at start  q quit";

/// The buttons of the run panel; Enter on one is its key.
const RUN_ACTIONS: [(&str, char); 8] = [
    ("Prev", 'p'),
    ("Next", 'n'),
    ("Raw mic", 'b'),
    ("Hear myself", 'h'),
    ("Next mic", 'i'),
    ("Output", 'o'),
    ("List", 'l'),
    ("Stop", 'q'),
];
/// Highlighted at start, so Enter switches processing off and on.
const RUN_FIRST: usize = 2;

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
    let mut at = RUN_FIRST;
    let host = devices::host();
    let mut hearing: Option<Hearing> = None;
    loop {
        // What you hear follows what runs: the profile, raw mic, the mics.
        if let Some(h) = &mut hearing {
            let next = preview_control(&shared.control(), &h.control.out, shared.control().bypass);
            if h.shared.stream_failed.load(Ordering::Relaxed) {
                hearing = None;
                panel_say("A device stopped, so you no longer hear yourself.");
            } else if mic_names(&next) != mic_names(&h.control) {
                hearing = None;
                match hear_run(&host, &shared.control()) {
                    Ok(h) => hearing = Some(h),
                    Err(e) => {
                        panel_say(&e);
                    }
                }
            } else if !same(&next, &h.control) {
                h.shared.set_control(next.clone());
                h.control = next;
            }
        }
        let mut now = run_now(&k, &live, &shared, list, &notice);
        now.hearing = hearing.as_ref().map(|h| h.control.out.clone());
        show_page(&run_page(&now, at, ui::inner(term_size().0)));
        let key = match keys::wait_for(TICK) {
            Ok(Some(key)) => key,
            Ok(None) => continue,
            Err(_) => {
                restore();
                return;
            }
        };
        notice.clear();
        let key = match key {
            Key::Click(x, y) => match ui::hit(x, y) {
                Some(ui::Hit::Button(i)) => {
                    at = i;
                    Key::Char(RUN_ACTIONS[i].1)
                }
                Some(ui::Hit::Choice(i @ 0..=9)) => Key::Char(char::from(b'0' + i as u8)),
                _ => continue,
            },
            k => k,
        };
        let key = match key {
            Key::Left | Key::Right => {
                at = cli::ring(Some(at), RUN_ACTIONS.len(), if key == Key::Left { -1 } else { 1 });
                continue;
            }
            Key::Enter => Key::Char(RUN_ACTIONS[at].1),
            key => key,
        };
        if key == Key::Char('h') {
            if hearing.take().is_some() {
                panel_say("You no longer hear yourself.");
            } else {
                match hear_run(&host, &shared.control()) {
                    Ok(h) => {
                        panel_say(&format!(
                            "You hear yourself on {}. Raw mic (b) changes callers too.",
                            h.control.out
                        ));
                        hearing = Some(h);
                    }
                    Err(e) => {
                        panel_say(&e);
                    }
                }
            }
            continue;
        }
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
        Feed::Callers => ("● Feeding the virtual mic", "Callers hear"),
        Feed::Held => ("○ Not feeding: another micmic does", "This run"),
        Feed::Headphones => ("Listening on headphones: callers get nothing", "You hear"),
        Feed::Device => ("○ Not a virtual mic: callers get nothing", "You hear"),
    }
}

/// What the run panel shows.
pub struct RunNow {
    pub feed: Feed,
    pub waiting: String,
    /// The microphone to pick in the call app.
    pub call: String,
    /// The profile's name, or what there is instead of one.
    pub profile: String,
    pub fits: bool,
    pub layer: String,
    pub bypass: bool,
    pub muted: bool,
    pub output: String,
    /// The mic in use, its level, how far above the noise, the output level.
    pub meter: Option<(String, f32, f32, f32)>,
    /// "automatic", "all mixed" or nothing (one fixed mic).
    pub mode: &'static str,
    /// The profile list, when open, and its highlighted line.
    pub list: Option<(Vec<String>, usize)>,
    pub notice: String,
    pub msg: String,
    /// The headphones you hear yourself on.
    pub hearing: Option<String>,
}

fn run_now(k: &RunKeys, live: &cli::Live, shared: &Shared, list: bool, notice: &str) -> RunNow {
    let c = shared.control();
    let (output, waiting, call) = live.device();
    let (id, on) = k.now(&c);
    let pick = k.list.iter().find(|p| p.id == id);
    RunNow {
        feed: feed(
            &c.out,
            live.monitor().is_some(),
            live.held.load(Ordering::Relaxed),
        ),
        waiting,
        call,
        profile: if !on {
            "none (the mic as it is)".to_string()
        } else if id.is_empty() {
            "your own settings".to_string()
        } else {
            pick.map_or(id.clone(), |p| p.name.clone())
        },
        fits: pick.is_some_and(|p| p.fits),
        layer: k.layer_label().to_string(),
        bypass: c.bypass,
        muted: c.muted,
        output,
        meter: meter(shared),
        mode: if c.blend {
            "all mixed"
        } else if c.auto {
            "automatic"
        } else {
            ""
        },
        list: list.then(|| {
            let cur = k.list.iter().position(|p| p.id == id).map_or(0, |i| i + 1);
            (k.list_lines(&c), cur)
        }),
        notice: notice.to_string(),
        msg: panel_msg(),
        hearing: None,
    }
}

/// The `micmic run` window. `at`: the highlighted button.
pub fn run_page(n: &RunNow, at: usize, w: usize) -> Page {
    let (top, who) = feed_words(n.feed);
    let mut body = Vec::new();
    let text = |l: Line| Part::Text(l);
    match &n.meter {
        _ if n.feed == Feed::Held => {
            body.push(text(bold(format!("{who} sends nothing."))));
            body.push(text(dim(n.waiting.clone())));
        }
        _ if !n.waiting.is_empty() => body.push(text(bold(format!(
            "{who} nothing yet: waiting for devices ({}).",
            n.waiting
        )))),
        None => body.push(text(bold(format!("{who} nothing yet: starting…")))),
        Some((mic, in_db, snr, out_db)) => {
            let call = &n.call;
            body.push(Part::Path(Signal {
                mic: mic.clone(),
                voice: if n.bypass {
                    "processing off".into()
                } else {
                    n.profile.clone()
                },
                call: if n.feed == Feed::Callers {
                    call.clone()
                } else {
                    n.output.clone()
                },
                flowing: !n.muted,
            }));
            let note = match n.feed {
                Feed::Headphones => "For this run only, to hear yourself: callers do not get this. Output goes back to the virtual mic.".to_string(),
                Feed::Device => "Not a virtual mic: callers get nothing. Output picks headphones or the virtual mic; `micmic run --out auto` sends to it.".to_string(),
                _ if n.muted => "Callers hear silence: you are muted (`micmic unmute`).".to_string(),
                _ => format!("Callers hear you. In your call app pick the microphone \"{call}\"."),
            };
            body.extend(wrap(&note, w, 4).into_iter().map(|l| text(plain(l))));
            body.push(text(plain("")));
            body.push(Part::Meter("Your mic".into(), *in_db));
            body.push(Part::Meter("Going out".into(), *out_db));
            body.push(text(dim(format!(
                "Your voice is {snr:.0} dB above the room noise."
            ))));
            body.push(text(plain("")));
            let fits = if n.fits { " *" } else { "" };
            body.push(text(plain(format!(
                "Profile  {}{fits}   on {}",
                n.profile, n.layer
            ))));
            body.push(text(plain(match n.mode {
                "" => format!("Mic      {mic}"),
                m => format!("Mic      {m}, {mic} in use"),
            })));
            body.push(text(plain(format!("Output   {}", n.output))));
        }
    }
    if n.bypass {
        body.push(text(line(
            Style::Warn,
            "BYPASS   the raw mic goes out: Raw mic turns the profile back on",
        )));
    }
    let mut tone = match n.feed {
        Feed::Callers if !n.muted && n.waiting.is_empty() => Tone::Good,
        _ => Tone::Warn,
    };
    let mut title = "micmic run".to_string();
    if let Some((lines, cur)) = &n.list {
        // The list takes the card: it needs the room.
        title = format!("Profiles for {}", n.layer);
        tone = Tone::Good;
        body = vec![text(dim("* fits your voice, > in use"))];
        for (i, l) in lines.iter().enumerate() {
            let l = if i == *cur {
                selected(l.clone())
            } else {
                plain(l.clone())
            };
            body.push(text(l.at(i)));
        }
    }
    let mut msg = n.notice.clone();
    if !n.msg.is_empty() {
        if !msg.is_empty() {
            msg.push('\n');
        }
        msg += &n.msg;
    }
    Page {
        right: top.to_string(),
        title,
        tone: Some(tone),
        body,
        buttons: RUN_ACTIONS
            .iter()
            .map(|(l, k)| match (*k, &n.hearing) {
                ('h', Some(_)) => button("Stop hearing", Some(*k)),
                _ => button(l, Some(*k)),
            })
            .collect(),
        cur: at,
        msg,
        keys: RUN_KEYS,
        ..Default::default()
    }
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
        assert_eq!(output_text(&c, &outs, &outs), "Automatic (MicMic)");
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
            call: "BlackHole 2ch".into(),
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
        assert_eq!(window(0, 5, 10), 0..5);
        assert_eq!(window(0, 30, 10), 0..10);
        assert_eq!(window(15, 30, 10), 10..20);
        assert_eq!(window(29, 30, 10), 20..30);
        assert!(window(29, 30, 10).contains(&29));
        assert_eq!(window(3, 30, 0), 3..4);
        assert_eq!(wrap("one two three four", 10, 9), ["one two", "three four"]);
        assert_eq!(wrap("a\nb\nc", 10, 2), ["a", "b"]);
        assert!(wrap("", 10, 3).is_empty());
    }

    #[test]
    fn arrows_reach_every_setting_and_action() {
        let rows = ROWS.len();
        assert_eq!(step(0, Key::Down, ACTIONS.len()), 1);
        assert_eq!(
            step(rows - 1, Key::Down, ACTIONS.len()),
            rows,
            "the buttons follow"
        );
        assert_eq!(step(rows, Key::Up, ACTIONS.len()), rows - 1);
        assert_eq!(step(0, Key::Up, ACTIONS.len()), rows, "round to the buttons");
        assert_eq!(step(rows + 3, Key::Down, ACTIONS.len()), 0);
        assert_eq!(step(rows, Key::Right, ACTIONS.len()), rows + 1);
        assert_eq!(step(rows, Key::Left, ACTIONS.len()), rows + ACTIONS.len() - 1);
        assert_eq!(step(1, Key::Left, ACTIONS.len()), 1);
        let keys: Vec<_> = actions(false, None).iter().map(|b| b.key).collect();
        assert_eq!(keys, ACTIONS.map(Some));
        for k in ACTIONS {
            let help = format!("{k}  ");
            assert!(
                k == '?' || HELP.iter().any(|l| l.starts_with(&help)),
                "{k} in help"
            );
        }
    }

    #[test]
    fn the_top_says_what_callers_hear() {
        let idle = Signal {
            mic: "your mic".into(),
            voice: "Podcast".into(),
            call: "BlackHole 2ch".into(),
            flowing: false,
        };
        let n = now_playing(None, idle.clone());
        assert!(n.sentence.contains("nothing from micmic: it is not running"));
        assert!(n.level.is_none() && !n.signal.flowing);
        let mut s = Status {
            pid: 1,
            version: env!("CARGO_PKG_VERSION").into(),
            output: "BlackHole 2ch".into(),
            call: "BlackHole 2ch".into(),
            mic: "USB Desk Mic".into(),
            profile: "builtin:podcast".into(),
            profile_name: "Podcast".into(),
            in_db: -23.0,
            ..Default::default()
        };
        let n = now_playing(Some(&s), idle.clone());
        assert_eq!(
            (n.signal.mic.as_str(), n.signal.voice.as_str()),
            ("USB Desk Mic", "Podcast")
        );
        assert!(n.sentence.contains("pick the microphone \"BlackHole 2ch\""));
        assert!(n.signal.flowing && n.level == Some(-23.0) && n.notes.is_empty());
        s.bypass = true;
        s.mic_profiles = vec![MicLayer {
            mic: "USB Desk Mic".into(),
            profile_name: "Clean".into(),
            ..Default::default()
        }];
        s.version = "0.9.0".into();
        let n = now_playing(Some(&s), idle.clone());
        assert_eq!(n.signal.voice, "processing off");
        assert!(n.notes[0].contains("USB Desk Mic's own profile Clean runs first"));
        assert!(n.notes[1].contains("It runs micmic 0.9.0"));
        s.muted = true;
        let n = now_playing(Some(&s), idle.clone());
        assert!(n.sentence.contains("muted") && !n.signal.flowing);
        s.waiting = "no mic selected".into();
        let n = now_playing(Some(&s), idle);
        assert!(n.sentence.contains("waiting for devices (no mic selected)"));
        assert!(n.level.is_none());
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
    fn plain_mode_words() {
        assert_eq!(
            plain_item("* Clear          built-in   (now)", "Crisp."),
            "Clear built-in (now), fits your voice. Crisp."
        );
        assert_eq!(plain_item("USB Mic", ""), "USB Mic");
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
        for (text, last) in [(HOME_KEYS, "? help"), (RUN_KEYS, "q quit")] {
            let lines = hints(text, 39);
            assert!(lines.iter().all(|l| l.chars().count() <= 39), "{lines:?}");
            assert!(lines.last().is_some_and(|l| l.ends_with(last)));
        }
    }

    #[test]
    fn panel_messages_go_to_the_panel_only_while_it_is_open() {
        // No panel: the caller prints.
        assert!(!panel_say("hello"));
    }
}

/// `cargo test gallery -- --ignored --nocapture`: every screen at three sizes, for
/// docs/UI.md and for looking at a change.
#[cfg(test)]
mod gallery {
    use super::*;
    use crate::check::{Facts, report};
    use crate::service::Status;
    use crate::ui::tests::snapshot;

    const SIZES: [(u16, u16); 3] = [(100, 30), (80, 24), (50, 20)];

    fn print(name: &str, draw: &dyn Fn(&mut Frame, usize)) {
        println!("\n## {name}");
        for (w, h) in SIZES {
            println!("\n### {w}x{h}\n\n```text");
            print!("{}", snapshot(w, h, |f| draw(f, ui::inner(w as usize))));
            println!("```");
        }
    }

    #[test]
    #[ignore = "prints screens; not a check"]
    fn screens() {
        let store = Store::new(std::env::temp_dir().join(format!("micmic-gallery-{}", std::process::id())));
        let host = cpal::default_host();
        let mics: Vec<String> = ["USB Mic", "Built-in Microphone"].map(String::from).to_vec();
        let status = Status {
            pid: 1,
            started: service::now() - 7500,
            background: true,
            version: env!("CARGO_PKG_VERSION").into(),
            output: "BlackHole 2ch".into(),
            call: "BlackHole 2ch".into(),
            mic: "USB Mic".into(),
            profile: "builtin:neutral".into(),
            profile_name: "Neutral".into(),
            in_db: -23.0,
            ..Default::default()
        };
        let control = Control {
            voice: true,
            profile: "builtin:neutral".into(),
            settings: store.load("builtin:neutral").unwrap().voice,
            ..Default::default()
        };
        let mut h = Home {
            host: &host,
            store: &store,
            base: control.clone(),
            draft: control,
            seen: None,
            row: 0,
            msg: String::new(),
            status: Some(status.clone()),
            login: Some(Login::On),
            asking: None,
            help: false,
            picks: cli::picks(&store, &Default::default()),
            inputs: mics.clone(),
            outs: vec!["BlackHole 2ch".into()],
            names: vec!["BlackHole 2ch".into()],
            worn: Vec::new(),
            devices_at: Instant::now(),
            phones: None,
            hearing: None,
        };
        let v = h.view();
        print("Home, live", &|f, _| ui::home(f, &v));
        h.status = None;
        h.login = Some(Login::Off);
        h.row = ROWS.len();
        h.draft.auto = false;
        h.draft.mics = vec![MicCfg {
            name: "USB Mic".into(),
            ..Default::default()
        }];
        let v = h.view();
        print("Home, not running, unsaved, a button highlighted", &|f, _| {
            ui::home(f, &v)
        });
        h.help = true;
        let v = h.view();
        print("Help", &|f, _| ui::home(f, &v));

        let driver = |f: &mut Frame, w| ui::page(f, &wizard::driver_page(false, 0, w));
        print("Setup 1: no virtual mic", &driver);
        print("Setup 2: your mic", &|f, w| {
            let note = "Bars stay empty? Check the mic is not muted and this terminal may use it.";
            let v = wizard::mic_lines(&mics, &[-23.0, -48.0], 1, note, w);
            ui::page(f, &wizard::step_page(wizard::Step::Mic, v, 0, w));
        });
        print("Setup 3: your voice", &|f, w| {
            ui::page(f, &wizard::tune_page(0, w))
        });
        print("Setup 4: start at login", &|f, w| {
            ui::page(f, &wizard::login_page(0, w))
        });
        print("Setup: done", &|f, w| {
            ui::page(f, &wizard::done_page(&Ok("BlackHole 2ch".into()), true, 0, w));
        });

        let items = report(&Facts {
            control: Ok(h.base.clone()),
            inputs: mics.clone(),
            outputs: vec!["BlackHole 2ch".into()],
            names: vec!["BlackHole 2ch".into()],
            pactl: false,
            login: Ok(Login::Off),
            status: None,
        });
        print("Check", &|f, w| ui::page(f, &check_page(&items, w)));

        let profiles: Vec<(String, String)> = h
            .picks
            .iter()
            .map(|p| (format!("  {}", p.name), p.description.clone()))
            .collect();
        print("Picking a profile", &|f, w| {
            let about = "* fits your voice (Tune my voice marks them).";
            ui::page(
                f,
                &pick_page("Profile: what callers hear", about, &profiles, 2, w),
            );
        });

        let run = RunNow {
            feed: Feed::Callers,
            waiting: String::new(),
            profile: "Clear for calls".into(),
            fits: true,
            layer: "the mixed mic".into(),
            bypass: false,
            muted: false,
            output: "BlackHole 2ch".into(),
            call: "BlackHole 2ch".into(),
            meter: Some(("USB Mic".into(), -23.0, 35.0, -18.0)),
            mode: "automatic",
            list: None,
            notice: String::new(),
            msg: "Profile 3/15: Clear for calls".into(),
            hearing: None,
        };
        print("The run panel", &|f, w| {
            ui::page(f, &run_page(&run, RUN_FIRST, w))
        });
    }
}
