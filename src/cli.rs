//! The commands that read and change the saved setup: `show`, `set`, `setup`,
//! `options`, `mute` and `profile`. They edit config.json; a running micmic sees
//! the change within a second.
//!
//! Layers: the mixed mic (what goes out) and each mic. Every layer has its own
//! voice settings and may come from a profile. `--mic NAME` picks a mic's layer;
//! without it, commands work on the mixed mic.

use crate::analyze::{self, Change};
use crate::devices::{find, inputs, outputs};
use crate::dsp::Settings;
use crate::engine::{Control, MAX_MICS, MIX, MicCfg, Res};
use crate::keys::{self, Key};
use crate::options;
use crate::profile::{Profile, Setup};
use crate::store::{self, Store};
use clap::Subcommand;
use serde_json::Value;
use std::io::{IsTerminal, Write};
use std::path::PathBuf;

#[derive(Subcommand)]
pub enum ProfileCmd {
    /// List built-in and saved profiles; * marks those in use.
    List,
    /// Show what a profile changes from the defaults.
    Show {
        name: String,
    },
    /// Use a profile on the mixed mic, or with --mic on one mic. "none" turns that layer's
    /// processing off (the sound passes through).
    Use {
        name: String,
        #[arg(long, short)]
        mic: Option<String>,
    },
    /// Save the current settings of the mixed mic (or --mic) as a profile.
    Save {
        name: String,
        #[arg(long, short)]
        mic: Option<String>,
        #[arg(long, short, default_value = "")]
        description: String,
        /// Also save the mics, mixing and output (mixed mic only).
        #[arg(long)]
        with_setup: bool,
        /// Replace a saved profile of the same name.
        #[arg(long, short)]
        force: bool,
    },
    Rename {
        name: String,
        new_name: String,
    },
    /// Delete one of your profiles. Asks first.
    Delete {
        name: String,
        /// Delete without asking.
        #[arg(long, short)]
        force: bool,
    },
    /// Add a profile file (for example one an AI wrote) to your profiles.
    Import {
        file: PathBuf,
    },
    /// Write a profile to a file, or to standard output.
    Export {
        name: String,
        #[arg(long, short)]
        out: Option<PathBuf>,
        /// Leave out the devices and mixing (for sharing).
        #[arg(long)]
        voice_only: bool,
        /// Replace the file given with --out if it exists.
        #[arg(long, short)]
        force: bool,
    },
}

/// A profile id from an id, a name or a slug (case-insensitive).
pub fn resolve(store: &Store, q: &str) -> Res<String> {
    let list = store.list();
    let ql = q.to_lowercase();
    list.iter()
        .find(|e| e.id == q)
        .or_else(|| list.iter().find(|e| e.name.to_lowercase() == ql))
        .or_else(|| {
            list.iter()
                .find(|e| e.id.ends_with(&format!(":{}", store::slug(q))))
        })
        .map(|e| e.id.clone())
        .ok_or_else(|| format!("no profile {q:?}; see `micmic profile list`").into())
}

/// The layer `--mic` names: exact device name, else a unique case-insensitive part of one.
pub fn layer(c: &Control, mic: Option<&str>) -> Res<u8> {
    let Some(q) = mic else { return Ok(MIX) };
    if let Some(i) = c.target(q) {
        return Ok(i);
    }
    let ql = q.to_lowercase();
    let hits: Vec<usize> = c
        .mics
        .iter()
        .take(MAX_MICS)
        .enumerate()
        .filter(|(_, m)| m.name.to_lowercase().contains(&ql))
        .map(|(i, _)| i)
        .collect();
    match hits[..] {
        [i] => Ok(i as u8),
        [] => Err(format!(
            "{q:?} is not one of the selected mics ({}). Select mics with `micmic setup mics=A,B`.",
            names(c)
        )
        .into()),
        _ => Err(format!("{q:?} matches more than one mic; give more of the name").into()),
    }
}

fn names(c: &Control) -> String {
    if c.mics.is_empty() {
        return "none yet".into();
    }
    c.mics
        .iter()
        .map(|m| m.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

fn layer_name(c: &Control, t: u8) -> String {
    if t == MIX {
        "Mixed mic (what goes out)".into()
    } else {
        format!("Mic {}", c.mics[t as usize].name)
    }
}

/// The value at a dotted path.
fn lookup<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(v, |at, seg| match at {
        Value::Object(o) => o.get(seg),
        Value::Array(a) => seg.parse::<usize>().ok().and_then(|i| a.get(i)),
        _ => None,
    })
}

/// `KEY=VALUE` pairs as changes, each value read as the kind the key already holds.
fn changes(current: &Value, pairs: &[String]) -> Res<Vec<Change>> {
    pairs
        .iter()
        .map(|p| {
            let (k, raw) = p
                .split_once('=')
                .ok_or_else(|| format!("{p:?} is not KEY=VALUE"))?;
            let (k, raw) = (k.trim(), raw.trim());
            let at =
                lookup(current, k).ok_or_else(|| format!("unknown setting {k:?}; see `micmic options`"))?;
            let value = match at {
                Value::Bool(_) => match raw.to_lowercase().as_str() {
                    "true" | "on" | "yes" | "1" => Value::Bool(true),
                    "false" | "off" | "no" | "0" => Value::Bool(false),
                    _ => return Err(format!("{k} takes on or off").into()),
                },
                Value::Number(_) => {
                    let n: f64 = raw
                        .trim_start_matches('+')
                        .parse()
                        .map_err(|_| format!("{k} takes a number"))?;
                    serde_json::Number::from_f64(n)
                        .map(Value::Number)
                        .ok_or_else(|| format!("{k} takes a number"))?
                }
                Value::String(_) => Value::String(raw.to_string()),
                _ => serde_json::from_str(raw).map_err(|e| format!("{k}: {e}"))?,
            };
            Ok(Change {
                path: k.to_string(),
                value,
            })
        })
        .collect()
}

/// Every leaf as (path, value).
fn flatten(v: &Value) -> Vec<(String, Value)> {
    fn walk(p: &str, v: &Value, out: &mut Vec<(String, Value)>) {
        let join = |k: &str| {
            if p.is_empty() {
                k.to_string()
            } else {
                format!("{p}.{k}")
            }
        };
        match v {
            Value::Object(o) => o.iter().for_each(|(k, x)| walk(&join(k), x, out)),
            Value::Array(a) => a
                .iter()
                .enumerate()
                .for_each(|(i, x)| walk(&join(&i.to_string()), x, out)),
            _ => out.push((p.to_string(), v.clone())),
        }
    }
    let mut out = Vec::new();
    walk("", v, &mut out);
    out
}

fn show_value(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => {
            let f = n.as_f64().unwrap_or_default();
            format!("{}", (f * 100.0).round() / 100.0)
        }
        _ => v.to_string(),
    }
}

/// The voice chain in signal order, and the keys of each stage (a name covers all
/// keys under it). EQ cuts and boosts share their keys, so they are listed once.
const STAGES: [(&str, &[&str]); 8] = [
    ("high-pass", &["hpf_hz"]),
    ("denoise", &["denoise.mode", "denoise.amount"]),
    (
        "EQ",
        &[
            "macros.warmth",
            "macros.mud",
            "macros.boxy",
            "macros.nasal",
            "macros.presence",
            "macros.air",
            "eq",
        ],
    ),
    (
        "expander",
        &[
            "gate_margin_db",
            "gate_depth_db",
            "expander_ratio",
            "min_speech_db",
        ],
    ),
    ("auto-level", &["target_db", "max_gain_db", "max_cut_db"]),
    (
        "compressor",
        &[
            "comp_thresh_db",
            "comp_ratio",
            "comp_knee_db",
            "comp_attack_ms",
            "comp_release_ms",
        ],
    ),
    (
        "de-esser",
        &["deess.on", "deess.freq_hz", "deess.thresh_db", "deess.max_db"],
    ),
    ("limiter", &["ceiling_db"]),
];

/// A layer's settings as `key=value` words (each one fits `micmic set`), by stage.
/// Unless `all`, EQ bands that are off and emphasis centres left at their default
/// are left out.
pub fn settings_lines(s: &Settings, all: bool) -> String {
    const LABEL: usize = 14;
    const WIDTH: usize = 80;
    let v = serde_json::to_value(s).unwrap_or_default();
    let d = serde_json::to_value(Settings::default()).unwrap_or_default();
    let hidden = |path: &str, x: &Value| match path.split('.').collect::<Vec<_>>()[..] {
        ["eq", i, _] => lookup(&v, &format!("eq.{i}.on")) == Some(&Value::Bool(false)),
        ["macros", _, "freq_hz"] => lookup(&d, path) == Some(x),
        _ => false,
    };
    let mut out = String::new();
    for (stage, keys) in STAGES {
        let mut line = format!("  {stage:<w$}", w = LABEL - 2);
        let mut empty = true;
        for key in keys {
            let Some(at) = lookup(&v, key) else { continue };
            let leaves = flatten(at).into_iter().map(|(p, x)| match p.as_str() {
                "" => (key.to_string(), x),
                _ => (format!("{key}.{p}"), x),
            });
            for (path, x) in leaves.filter(|(p, x)| all || !hidden(p, x)) {
                let word = format!("{path}={}", show_value(&x));
                if !empty && line.len() + 1 + word.len() > WIDTH {
                    out.push_str(&line);
                    out.push('\n');
                    line = " ".repeat(LABEL);
                } else if !empty {
                    line.push(' ');
                }
                line.push_str(&word);
                empty = false;
            }
        }
        if !empty {
            out.push_str(&line);
            out.push('\n');
        }
    }
    out
}

/// Where a layer's settings came from, and whether they still match.
fn origin(store: &Store, c: &Control, t: u8) -> String {
    let Some((s, id, on)) = c.layer(t) else {
        return String::new();
    };
    if !on {
        return "no profile: sound passes through unchanged".into();
    }
    if id.is_empty() {
        return "own settings (no profile)".into();
    }
    match store.load(id) {
        Ok(p) if p.voice == *s => format!("profile {} ({id})", p.name),
        Ok(p) => format!("profile {} ({id}), changed since", p.name),
        Err(_) => format!("profile {id} (missing)"),
    }
}

pub fn show(store: &Store, c: &Control, mic: Option<&str>, all: bool) -> Res<()> {
    let t = layer(c, mic)?;
    if t == MIX {
        print!("{}", setup_lines(c));
        println!();
    }
    println!("{}: {}", layer_name(c, t), origin(store, c, t));
    let (s, _, on) = c.layer(t).ok_or("no such layer")?;
    if on {
        print!("{}", settings_lines(s, all));
        println!(
            "\nChange with `micmic set{} KEY=VALUE`; keys in `micmic options`.",
            mic_flag(mic)
        );
    } else {
        println!("Turn it on with `micmic profile use NAME{}`.", mic_flag(mic));
    }
    Ok(())
}

fn mic_flag(mic: Option<&str>) -> String {
    mic.map(|m| format!(" --mic {m:?}")).unwrap_or_default()
}

fn setup_lines(c: &Control) -> String {
    let mode = if c.blend {
        "overlay".to_string()
    } else if c.auto {
        "auto (clearest mic)".to_string()
    } else {
        format!(
            "fixed ({})",
            c.mics.get(c.fixed).map(|m| m.name.as_str()).unwrap_or("?")
        )
    };
    let out = if c.out.is_empty() {
        "auto (MicMic or another virtual mic)"
    } else {
        &c.out
    };
    let mut s = format!(
        "Mode: {mode}\nOutput: {out}{}{}\nMics:\n",
        if c.muted { " (muted)" } else { "" },
        if c.bypass { " (bypass: no processing)" } else { "" }
    );
    if c.mics.is_empty() {
        s.push_str("  none yet: `micmic run` takes every real mic, or `micmic setup mics=A,B`\n");
    }
    for m in &c.mics {
        let mut extra = Vec::new();
        if !m.on {
            extra.push("left out of the mix".to_string());
        }
        if c.blend {
            extra.push(format!("gain {:+.1} dB, delay {:.1} ms", m.gain_db, m.delay_ms));
        }
        for n in m.notches.iter().filter(|n| n.on) {
            extra.push(format!("notch {:.0} Hz", n.freq_hz));
        }
        extra.push(if m.voice {
            if m.profile.is_empty() {
                "own settings".into()
            } else {
                format!("profile {}", m.profile)
            }
        } else {
            "no profile".into()
        });
        s.push_str(&format!("  {}: {}\n", m.name, extra.join(", ")));
    }
    s
}

pub fn set(store: &Store, mic: Option<&str>, pairs: &[String]) -> Res<()> {
    let mut c = store.load_control();
    let t = layer(&c, mic)?;
    for p in pairs {
        if let Some(hint) = setup_key_hint(p) {
            return Err(hint.into());
        }
    }
    let (s, _, on) = c.layer_mut(t).ok_or("no such layer")?;
    let before = *s;
    let ch = changes(&serde_json::to_value(before)?, pairs)?;
    let after = analyze::apply(&before, &ch)?;
    *s = after;
    let was_off = !*on;
    *on = true;
    store.save_control(&c)?;
    for (p, a, b) in analyze::diff(&before, &after) {
        println!("{p}: {} -> {}", show_value(&a), show_value(&b));
    }
    for x in &ch {
        let got = lookup(&serde_json::to_value(after)?, &x.path).cloned();
        if got.as_ref() != Some(&x.value) && x.value.is_number() {
            println!(
                "{}: kept to its range, {}",
                x.path,
                got.map(|g| show_value(&g)).unwrap_or_default()
            );
        }
    }
    if was_off {
        println!("Processing for this layer was off; it is on now.");
    }
    say_unheard(&c);
    Ok(())
}

/// The `micmic setup` command for a pair that `micmic set` was given by mistake.
fn setup_key_hint(pair: &str) -> Option<String> {
    let key = pair.split('=').next()?.trim();
    let flag = if options::SETUP.iter().any(|r| r.0 == key) {
        ""
    } else if matches!(key, "on" | "gain_db" | "delay_ms") || key.starts_with("notches.") {
        " --mic NAME"
    } else {
        return None;
    };
    Some(format!(
        "{key} is a mixing setting, not a voice one: use `micmic setup{flag} {}`",
        pair.trim()
    ))
}

/// The same the other way round: a voice key given to `micmic setup`.
fn voice_key_hint(pair: &str) -> Option<String> {
    let key = pair.split('=').next()?.trim();
    lookup(&serde_json::to_value(Settings::default()).ok()?, key)?;
    Some(format!(
        "{key} is a voice setting: use `micmic set {}`",
        pair.trim()
    ))
}

/// Why callers would not hear a change that was just saved.
fn unheard(c: &Control) -> Vec<&'static str> {
    let mut v = Vec::new();
    if c.bypass {
        v.push("Bypass is on, so callers still hear the raw mic: `micmic bypass off`.");
    }
    if c.muted {
        v.push("Output is muted, so callers hear nothing: `micmic unmute`.");
    }
    v
}

fn say_unheard(c: &Control) {
    for note in unheard(c) {
        println!("{note}");
    }
}

pub fn setup(host: &cpal::Host, store: &Store, mic: Option<&str>, pairs: &[String]) -> Res<()> {
    let mut c = store.load_control();
    if pairs.is_empty() {
        print!("{}", setup_lines(&c));
        println!("\nKeys:");
        print!("{}", options::table(options::SETUP));
        println!("With --mic NAME:");
        print!("{}", options::table(options::MIC));
        return Ok(());
    }
    if let Some(q) = mic {
        let i = layer(&c, Some(q))? as usize;
        if let Some(hint) = pairs.iter().find_map(|p| voice_key_hint(p)) {
            return Err(hint.into());
        }
        let ch = changes(&serde_json::to_value(mic_part(&c.mics[i]))?, pairs)?;
        let m = analyze::apply_to(&mic_part(&c.mics[i]), &ch)?;
        let keep = c.mics[i].clone();
        c.mics[i] = MicCfg {
            name: keep.name,
            voice: keep.voice,
            settings: keep.settings,
            profile: keep.profile,
            ..m
        };
    } else {
        for p in pairs {
            let (k, v) = p
                .split_once('=')
                .ok_or_else(|| format!("{p:?} is not KEY=VALUE"))?;
            let v = v.trim();
            match k.trim() {
                "mode" => match v {
                    "auto" => (c.auto, c.blend) = (true, false),
                    "fixed" => (c.auto, c.blend) = (false, false),
                    "overlay" => c.blend = true,
                    _ => return Err("mode is auto, fixed or overlay".into()),
                },
                "fixed" => {
                    c.fixed = layer(&c, Some(v))? as usize;
                    (c.auto, c.blend) = (false, false);
                }
                "out" => {
                    c.out = if v == "auto" {
                        String::new()
                    } else {
                        let outs = outputs(host);
                        find(&outs, v)
                            .ok_or_else(|| format!("no output matches {v:?}; see `micmic devices`"))?
                            .0
                            .clone()
                    }
                }
                "mics" => {
                    let ins = inputs(host);
                    let mut names = Vec::new();
                    for q in v.split(',').map(str::trim).filter(|q| !q.is_empty()) {
                        let (n, _) = find(&ins, q)
                            .ok_or_else(|| format!("no mic matches {q:?}; see `micmic devices`"))?;
                        if !names.contains(n) {
                            names.push(n.clone());
                        }
                    }
                    if names.is_empty() {
                        return Err("name at least one mic".into());
                    }
                    c.mics = crate::reselect(&c.mics, &names);
                }
                k => {
                    return Err(voice_key_hint(p)
                        .unwrap_or_else(|| format!("unknown key {k:?}; see `micmic setup`"))
                        .into());
                }
            }
        }
    }
    // Clamp as a profile's setup would be.
    let mut s = Setup::of(&c).clamped();
    c.fixed = s.fixed;
    c.mics = std::mem::take(&mut s.mics);
    c.out = s.out;
    store.save_control(&c)?;
    print!("{}", setup_lines(&c));
    Ok(())
}

/// The mixing part of a mic: what `setup --mic` may change.
fn mic_part(m: &MicCfg) -> MicCfg {
    MicCfg {
        name: String::new(),
        voice: false,
        settings: Settings::default(),
        profile: String::new(),
        ..m.clone()
    }
}

pub fn options(filter: Option<&str>) -> Res<()> {
    let sections = [
        (
            format!(
                "Voice settings, for `micmic set KEY=VALUE` (add --mic NAME for one mic):\nChain, in order: {}\n",
                options::CHAIN
            ),
            options::VOICE,
        ),
        (
            "Mixing and devices, for `micmic setup KEY=VALUE`:".to_string(),
            options::SETUP,
        ),
        (
            "Per mic, for `micmic setup --mic NAME KEY=VALUE`:".to_string(),
            options::MIC,
        ),
        (
            "Learning from calls, set with `micmic adaptive`:".to_string(),
            options::ADAPTIVE,
        ),
    ];
    let mut shown = false;
    for (title, rows) in sections {
        let rows = options::matching(rows, filter);
        if rows.is_empty() {
            continue;
        }
        if shown {
            println!();
        }
        println!("{title}");
        print!("{}", options::table(&rows));
        shown = true;
    }
    if !shown {
        return Err(format!(
            "no setting matches {:?}; `micmic options` lists all",
            filter.unwrap_or_default()
        )
        .into());
    }
    Ok(())
}

pub fn mute(store: &Store, on: bool) -> Res<()> {
    let mut c = store.load_control();
    c.muted = on;
    store.save_control(&c)?;
    println!("{}", mute_text(on, crate::service::is_running(store)));
    Ok(())
}

fn mute_text(on: bool, running: bool) -> &'static str {
    match (on, running) {
        (true, true) => "Output muted: callers hear silence until `micmic unmute`.",
        (true, false) => "Output muted. micmic is not running: it will start muted until `micmic unmute`.",
        (false, true) => "Output on.",
        (false, false) => "Output on. micmic is not running: `micmic start` starts it.",
    }
}

/// Ask before something that cannot be undone. Without a terminal it needs --force.
fn confirm(question: &str) -> Res<bool> {
    if !std::io::stdin().is_terminal() {
        return Err("add --force to do this without a terminal".into());
    }
    print!("{question} [y/N] ");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(matches!(line.trim(), "y" | "Y" | "yes"))
}

/// A profile in pick order.
pub struct Pick {
    pub id: String,
    pub name: String,
    pub description: String,
    pub kind: &'static str,
    /// Among the best fits on the last doctor take.
    pub fits: bool,
}

/// Every profile, best fits on the last doctor take first (best first), then the
/// user's own, then the other built-ins.
pub fn picks(store: &Store, ranking: &store::Ranking) -> Vec<Pick> {
    let best = ranking.best();
    let mut v: Vec<Pick> = store
        .list()
        .into_iter()
        .map(|e| Pick {
            fits: best.contains(&e.id.as_str()),
            kind: if e.builtin {
                "built-in"
            } else if e.has_setup {
                "yours+dev"
            } else {
                "yours"
            },
            id: e.id,
            name: e.name,
            description: e.description,
        })
        .collect();
    let rank = |p: &Pick| -> usize {
        match best.iter().position(|b| *b == p.id) {
            Some(i) => i,
            None if p.kind != "built-in" => 10,
            None => 20,
        }
    };
    v.sort_by_key(rank);
    v
}

/// What the `micmic run` keys change outside config.json: an output used for this
/// run only (headphones), and a request to reopen the devices.
/// The supervisor fills in the output open now and why nothing is (for the panel).
#[derive(Default)]
pub struct Live {
    pub monitor: std::sync::Mutex<Option<String>>,
    pub reopen: std::sync::atomic::AtomicBool,
    /// (output open now, why none is, mic call apps pick): set by the supervisor.
    pub device: std::sync::Mutex<(String, String, String)>,
    /// Another micmic feeds the virtual mic, so this run sends nothing (`service::held_off`).
    pub held: std::sync::atomic::AtomicBool,
}

impl Live {
    pub fn monitor(&self) -> Option<String> {
        self.monitor.lock().ok().and_then(|m| m.clone())
    }

    pub fn device(&self) -> (String, String, String) {
        self.device.lock().map(|d| d.clone()).unwrap_or_default()
    }

    pub fn set_device(&self, output: &str, waiting: &str, call: &str) {
        if let Ok(mut d) = self.device.lock() {
            *d = (output.to_string(), waiting.to_string(), call.to_string());
        }
    }
}

/// `step` places on from `cur` in a ring of `len` (none yet: the first or last).
pub fn ring(cur: Option<usize>, len: usize, step: isize) -> usize {
    let len = len.max(1) as isize;
    match cur {
        Some(i) => (i as isize + step).rem_euclid(len) as usize,
        None if step < 0 => (len - 1) as usize,
        None => 0,
    }
}

/// Outputs the `o` key goes through: "" (the virtual mic) unless another micmic
/// feeds it (`virtual_mic` false), then every output that is neither a virtual device
/// nor a speaker (speakers feed back).
pub fn output_ring(outs: &[String], worn: &[String], virtual_mic: bool) -> Vec<String> {
    virtual_mic
        .then(String::new)
        .into_iter()
        .chain(crate::devices::headphones(outs, worn))
        .collect()
}

/// The saved output after `o` goes back to the virtual mic: a cable stays as it is
/// (a chosen "BlackHole 2ch" is not turned into Automatic); anything else becomes
/// Automatic, since it does not reach callers.
pub fn back_to_virtual(out: &str) -> &str {
    if crate::devices::is_cable(out) { out } else { "" }
}

pub const KEYS_HELP: &str = "n/p (or arrows) next/prev profile   1-9 pick   0 as at start   Enter bypass\n\
     i next mic   o next output   l list   q quit";

/// What a key in the `micmic run` window asks for.
pub enum Act {
    Quit,
    /// Show (or hide) the profile list.
    List,
    Say(String),
    Nothing,
}

/// The keys of the `micmic run` window. Profiles go on the layer the doctor last
/// tuned (or the mixed mic) and switch bypass off, so you hear them; inputs and
/// outputs rotate. Changes are saved to config.json (the run picks them up), except
/// an output for this run only, which goes to `Live`.
pub struct RunKeys {
    store: Store,
    live: std::sync::Arc<Live>,
    host: cpal::Host,
    /// A mic's name, or empty for the mixed mic.
    pub layer: String,
    /// The layer as it was at start (`0`).
    start: (Settings, String, bool),
    pub list: Vec<Pick>,
}

impl RunKeys {
    pub fn new(store: Store, live: std::sync::Arc<Live>) -> Option<Self> {
        let c = store.load_control();
        let ranking = store.ranking().unwrap_or_default();
        // The doctor's layer if that mic is still set up, else the mixed mic.
        let layer = if c.target(&ranking.layer).is_some() {
            ranking.layer.clone()
        } else {
            String::new()
        };
        let list = picks(&store, &ranking);
        let mut k = Self {
            store,
            live,
            host: crate::devices::host(),
            layer,
            start: Default::default(),
            list,
        };
        let start = k.target(&c).and_then(|t| c.layer(t))?;
        k.start = (*start.0, start.1.to_string(), start.2);
        Some(k)
    }

    fn target(&self, c: &Control) -> Option<u8> {
        if self.layer.is_empty() {
            Some(MIX)
        } else {
            c.target(&self.layer)
        }
    }

    /// The profile id on the layer the keys change, and whether its chain is on.
    pub fn now(&self, c: &Control) -> (String, bool) {
        self.target(c)
            .and_then(|t| c.layer(t))
            .map(|l| (l.1.to_string(), l.2))
            .unwrap_or_default()
    }

    /// "the mixed mic" or the mic's name.
    pub fn layer_label(&self) -> &str {
        if self.layer.is_empty() {
            "the mixed mic"
        } else {
            &self.layer
        }
    }

    /// The profile list as lines, numbered as the keys pick them.
    pub fn list_lines(&self, c: &Control) -> Vec<String> {
        let now = self.now(c).0;
        let mut v = vec!["   0  as it was when micmic started".to_string()];
        for (i, p) in self.list.iter().enumerate() {
            v.push(format!(
                "  {:>2}{}{} {:<22} {}",
                i + 1,
                if p.fits { "*" } else { " " },
                if p.id == now { ">" } else { " " },
                p.name,
                p.kind
            ));
        }
        v
    }

    fn pick(&self, c: &mut Control, tl: u8, i: usize) -> String {
        let Some(p) = self.list.get(i) else {
            return "No profile with that number; l lists them.".into();
        };
        match self.store.load(&p.id) {
            Ok(pr) => {
                if let Some((s, id, on)) = c.layer_mut(tl) {
                    (*s, *id, *on) = (pr.voice, p.id.clone(), true);
                }
                c.bypass = false;
                format!(
                    "Profile {}/{}: {}{}",
                    i + 1,
                    self.list.len(),
                    p.name,
                    if p.fits { "  * fits your voice" } else { "" }
                )
            }
            Err(e) => e,
        }
    }

    /// Do what `key` asks.
    pub fn handle(&self, key: Key) -> Act {
        let mut c = self.store.load_control();
        let Some(tl) = self.target(&c) else {
            return Act::Say(format!("{} is no longer set up.", self.layer));
        };
        let mut save = true;
        let msg = match key {
            Key::Quit | Key::Char('q') => return Act::Quit,
            Key::Space | Key::Enter | Key::Char('b') => {
                c.bypass = !c.bypass;
                bypass_text(c.bypass).to_string()
            }
            Key::Char('l' | '?' | 'h') => return Act::List,
            Key::Char('0') => {
                if let Some((s, id, on)) = c.layer_mut(tl) {
                    (*s, *id, *on) = (self.start.0, self.start.1.clone(), self.start.2);
                }
                c.bypass = false;
                "Back to how it was.".into()
            }
            Key::Char(d @ '1'..='9') => self.pick(&mut c, tl, d as usize - '1' as usize),
            Key::Char('n') | Key::Right | Key::Down | Key::Char('p') | Key::Left | Key::Up => {
                let step = if matches!(key, Key::Char('p') | Key::Left | Key::Up) {
                    -1
                } else {
                    1
                };
                let now = self.now(&c).0;
                let cur = self.list.iter().position(|p| p.id == now);
                self.pick(&mut c, tl, ring(cur, self.list.len(), step))
            }
            Key::Char('i') => {
                let real = crate::real_inputs(&self.host);
                let next = crate::home::next_mic(&c, &real);
                match crate::home::put_mic(&mut c, next.as_deref()) {
                    Ok(()) if next.is_none() => "Mic: automatic (the clearest mic in the mix)".into(),
                    Ok(()) => format!("Mic: {}", next.unwrap_or_default()),
                    Err(e) => e,
                }
            }
            Key::Char('o') => {
                let devs = outputs(&self.host);
                let outs: Vec<String> = devs.iter().map(|(n, _)| n.clone()).collect();
                // Only one micmic feeds the virtual mic: skip it while another does.
                let other = crate::service::held_off(
                    crate::service::status(&self.store).as_ref(),
                    crate::service::now(),
                    std::process::id(),
                    true,
                );
                let ring_ = output_ring(&outs, &crate::devices::worn(&devs), other.is_none());
                let now = self.live.monitor().unwrap_or_default();
                let cur = ring_.iter().position(|n| *n == now);
                let Some(next) = ring_.get(ring(cur, ring_.len(), 1)).cloned() else {
                    return Act::Say(match other {
                        Some(why) => format!("No headphones found, and {why}"),
                        None => "No headphones found.".into(),
                    });
                };
                if next.is_empty() {
                    let keep = back_to_virtual(&c.out).to_string();
                    save = keep != c.out;
                    c.out = keep;
                    if let Ok(mut m) = self.live.monitor.lock() {
                        *m = None;
                    }
                    let to = if c.out.is_empty() {
                        crate::devices::auto_output(&devs)
                            .map(|o| o.0.clone())
                            .unwrap_or_else(|| "none found".into())
                    } else {
                        c.out.clone()
                    };
                    let to = crate::devices::call_mic(&to, &crate::devices::names(&self.host));
                    format!("Output: the virtual mic ({to}). Callers hear you.")
                } else if Some(&next) == self.live.monitor().as_ref() {
                    save = false;
                    format!(
                        "Output stays {next}: {}",
                        other.unwrap_or_else(|| "no other headphones found.".into())
                    )
                } else {
                    save = false;
                    if let Ok(mut m) = self.live.monitor.lock() {
                        *m = Some(next.clone());
                    }
                    format!(
                        "Output: {next}, for this run only. Headphones only, or it feeds back. Callers hear nothing now."
                    )
                }
            }
            _ => return Act::Nothing,
        };
        if save && let Err(e) = self.store.save_control(&c) {
            return Act::Say(format!("Not changed: {e}"));
        }
        self.live.reopen.store(true, std::sync::atomic::Ordering::Relaxed);
        Act::Say(msg)
    }
}

/// The keys of `micmic run` line by line (`--quiet`, or no terminal for the
/// panel): every message on its own line. q or Ctrl-C quits.
pub fn live_keys(store: Store, live: std::sync::Arc<Live>) {
    // Raw mode lives on this thread; a panic or `micmic stop` elsewhere ends the
    // process, and `home::restore` gives the terminal back then.
    crate::home::install_hook();
    let Ok(raw) = keys::Raw::on() else { return };
    let Some(k) = RunKeys::new(store.clone(), live) else {
        return;
    };
    let show = |c: &Control| {
        let mut s = format!("\nProfiles for {}:\n", k.layer_label());
        for l in k.list_lines(c) {
            s += &l;
            s.push('\n');
        }
        s += "(* fits your voice, > in use)\n";
        s += KEYS_HELP;
        keys::say(&s);
    };
    show(&store.load_control());
    loop {
        let Ok(key) = keys::wait_raw() else { return };
        match k.handle(key) {
            Act::Quit => {
                drop(raw);
                crate::service::quit(&store);
                keys::say("");
                std::process::exit(0);
            }
            Act::List => show(&store.load_control()),
            Act::Say(m) => keys::say(&m),
            Act::Nothing => {}
        }
    }
}

/// Skip every voice chain, or run them again; `None` switches. Settings are kept.
pub fn bypass(store: &Store, on: Option<bool>) -> Res<()> {
    let mut c = store.load_control();
    c.bypass = on.unwrap_or(!c.bypass);
    store.save_control(&c)?;
    println!("{}", bypass_text(c.bypass));
    Ok(())
}

pub fn bypass_text(on: bool) -> &'static str {
    if on {
        "Bypass on: you hear the mic as it is (also quieter: auto-level is off too)."
    } else {
        "Bypass off: processing is back."
    }
}

pub fn profile(store: &Store, cmd: ProfileCmd) -> Res<()> {
    match cmd {
        ProfileCmd::List => {
            let c = store.load_control();
            let ranking = store.ranking().unwrap_or_default();
            for p in picks(store, &ranking) {
                let used = if c.layers_using(&p.id).is_empty() {
                    " "
                } else {
                    ">"
                };
                println!(
                    "{used}{} {:<22} {:<10} {}",
                    if p.fits { "*" } else { " " },
                    p.name,
                    p.kind,
                    p.description
                );
            }
            println!("\n> in use   * fits your voice best (from your last `micmic doctor`)");
            println!("Use one: `micmic profile use NAME [--mic MIC]`. Details: `micmic profile show NAME`.");
        }
        ProfileCmd::Show { name } => {
            let id = resolve(store, &name)?;
            let p = store.load(&id)?;
            println!("{} ({id})", p.name);
            if !p.description.is_empty() {
                println!("{}", p.description);
            }
            let d = analyze::diff(&Settings::default(), &p.voice);
            if d.is_empty() {
                println!("Same as the defaults.");
            } else {
                println!("Changes from the defaults:");
                for (k, a, b) in d {
                    println!("  {k} = {}   (default {})", show_value(&b), show_value(&a));
                }
            }
            if let Some(s) = &p.setup {
                let n: Vec<&str> = s.mics.iter().map(|m| m.name.as_str()).collect();
                println!("Also sets the mics ({}) and mixing.", n.join(", "));
            }
        }
        ProfileCmd::Use { name, mic } => {
            let mut c = store.load_control();
            let t = layer(&c, mic.as_deref())?;
            if name.eq_ignore_ascii_case("none") {
                let (_, id, on) = c.layer_mut(t).ok_or("no such layer")?;
                *on = false;
                id.clear();
                store.save_control(&c)?;
                println!("{}: no profile, sound passes through.", layer_name(&c, t));
                return Ok(());
            }
            let id = resolve(store, &name)?;
            let p = store.load(&id)?;
            if t == MIX {
                if p.apply(&mut c) {
                    println!("This profile also chose the mics and output.");
                }
                c.profile = id;
            } else {
                let m = &mut c.mics[t as usize];
                m.settings = p.voice;
                m.voice = true;
                m.profile = id;
            }
            store.save_control(&c)?;
            println!("{}: profile {}.", layer_name(&c, t), p.name);
            say_unheard(&c);
        }
        ProfileCmd::Save {
            name,
            mic,
            description,
            with_setup,
            force,
        } => {
            let mut c = store.load_control();
            let t = layer(&c, mic.as_deref())?;
            if with_setup && t != MIX {
                return Err("--with-setup is for the mixed mic only".into());
            }
            let (s, _, _) = c.layer(t).ok_or("no such layer")?;
            let mut lc = c.clone();
            lc.settings = *s;
            let p = Profile::from_control(&name, &description, &lc, with_setup);
            if p.name.is_empty() {
                return Err("name is empty".into());
            }
            let same = format!("user:{}", store::slug(&p.name));
            let id = store
                .save(&p, force.then_some(same.as_str()))
                .map_err(|e| format!("{e}; add --force to replace it"))?;
            if let Some((_, pid, on)) = c.layer_mut(t) {
                *pid = id.clone();
                *on = true;
            }
            store.save_control(&c)?;
            println!("Saved {} as {id}.", p.name);
        }
        ProfileCmd::Rename { name, new_name } => {
            let id = resolve(store, &name)?;
            let new = store.rename(&id, &new_name)?;
            let mut c = store.load_control();
            for t in c.layers_using(&id) {
                if let Some((_, pid, _)) = c.layer_mut(t) {
                    *pid = new.clone();
                }
            }
            store.save_control(&c)?;
            println!("Renamed to {new_name} ({new}).");
        }
        ProfileCmd::Delete { name, force } => {
            let id = resolve(store, &name)?;
            if !id.starts_with("user:") {
                return Err("built-in profiles cannot be deleted".into());
            }
            if !force && !confirm(&format!("Delete {id}? This cannot be undone."))? {
                println!("Kept.");
                return Ok(());
            }
            store.delete(&id)?;
            let mut c = store.load_control();
            // Layers keep the settings; they just no longer point at a profile.
            for t in c.layers_using(&id) {
                if let Some((_, pid, _)) = c.layer_mut(t) {
                    pid.clear();
                }
            }
            store.save_control(&c)?;
            println!("Deleted {id}.");
        }
        ProfileCmd::Import { file } => {
            let text = std::fs::read_to_string(&file)?;
            let p = Profile::parse(&text)?;
            let (id, p) = store.save_unique(&p)?;
            println!(
                "Imported \"{}\" as {id}{}. Use it: `micmic profile use {:?}`",
                p.name,
                if p.setup.is_some() {
                    " (includes devices and mixing)"
                } else {
                    ""
                },
                p.name
            );
        }
        ProfileCmd::Export {
            name,
            out,
            voice_only,
            force,
        } => {
            let p = store.load(&resolve(store, &name)?)?;
            let p = if voice_only { p.voice_only() } else { p };
            match out {
                Some(path) if !force && path.exists() => {
                    return Err(format!("{} exists; add --force to replace it", path.display()).into());
                }
                Some(path) => std::fs::write(path, p.to_json())?,
                None => println!("{}", p.to_json()),
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_rotate_profiles_and_outputs_without_speakers() {
        assert_eq!(ring(Some(14), 15, 1), 0);
        assert_eq!(ring(Some(0), 15, -1), 14);
        assert_eq!(ring(None, 15, 1), 0);
        assert_eq!(ring(None, 15, -1), 14);
        assert_eq!(ring(None, 0, 1), 0);
        let outs: Vec<String> = [
            "Monitor",
            "Headset",
            "Laptop Speakers",
            "BlackHole 2ch",
            "Microsoft Teams Audio",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(output_ring(&outs, &[], true), ["", "Monitor", "Headset"]);
        assert_eq!(
            output_ring(&outs, &[], false),
            ["Monitor", "Headset"],
            "another micmic feeds the virtual mic"
        );
        // Back to the virtual mic keeps a chosen cable, and drops a real output.
        assert_eq!(back_to_virtual("BlackHole 2ch"), "BlackHole 2ch");
        assert_eq!(back_to_virtual(""), "");
        assert_eq!(back_to_virtual("External Headphones"), "");
        assert_eq!(back_to_virtual("Aggregate Device"), "");
    }

    #[test]
    fn best_fits_come_first_then_yours_then_the_rest() {
        let dir = std::env::temp_dir().join(format!("micmic-picks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::new(dir.clone());
        let mine = Profile {
            name: "Mine".into(),
            ..Profile::parse(crate::profile::PRESETS[0].1).unwrap()
        };
        let my_id = store.save(&mine, None).unwrap();
        let ranking = store::Ranking {
            layer: String::new(),
            ranked: vec![
                ("builtin:podcast".into(), 1.0),
                ("builtin:neutral".into(), 1.5),
                ("builtin:noisy-room".into(), 9.0),
            ],
        };
        let p = picks(&store, &ranking);
        assert_eq!(p[0].id, "builtin:podcast");
        assert!(p[0].fits && p[1].fits);
        assert!(
            !p.iter().any(|x| x.id == "builtin:noisy-room" && x.fits),
            "too far behind"
        );
        assert_eq!(p[2].id, my_id, "yours next");
        assert_eq!(p.len(), store.list().len());
        let _ = std::fs::remove_dir_all(dir);
    }

    fn control() -> Control {
        Control {
            mics: vec![
                MicCfg {
                    name: "USB Desk Mic".into(),
                    ..Default::default()
                },
                MicCfg {
                    name: "Built-in Microphone".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn mic_is_found_by_a_unique_part_of_its_name() {
        let c = control();
        assert_eq!(layer(&c, None).unwrap(), MIX);
        assert_eq!(layer(&c, Some("desk")).unwrap(), 0);
        assert_eq!(layer(&c, Some("Built-in Microphone")).unwrap(), 1);
        assert!(layer(&c, Some("mic")).is_err(), "ambiguous");
        assert!(layer(&c, Some("webcam")).is_err());
    }

    #[test]
    fn pairs_take_the_kind_of_the_key() {
        let v = serde_json::to_value(Settings::default()).unwrap();
        let pairs: Vec<String> = [
            "hpf_hz=100",
            "macros.presence.gain_db=+2.5",
            "deess.on=on",
            "denoise.mode=rnnoise",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let ch = changes(&v, &pairs).unwrap();
        let s = analyze::apply(&Settings::default(), &ch).unwrap();
        assert_eq!(s.hpf_hz, 100.0);
        assert_eq!(s.macros.presence.gain_db, 2.5);
        assert!(s.deess.on);
        assert_eq!(s.denoise.mode, crate::dsp::denoise::Mode::Rnnoise);
        assert!(changes(&v, &["nope=1".into()]).is_err());
        assert!(changes(&v, &["hpf_hz=loud".into()]).is_err());
        assert!(changes(&v, &["deess.on=maybe".into()]).is_err());
        assert!(changes(&v, &["hpf_hz".into()]).is_err());
        // An unknown mode is refused when the settings are read back.
        let bad = changes(&v, &["denoise.mode=loud".into()]).unwrap();
        assert!(analyze::apply(&Settings::default(), &bad).is_err());
    }

    #[test]
    fn messages_point_to_the_right_command_and_say_what_is_unheard() {
        assert!(
            setup_key_hint("mode=fixed")
                .unwrap()
                .contains("`micmic setup mode=fixed`")
        );
        assert!(setup_key_hint("delay_ms=5").unwrap().contains("--mic NAME"));
        assert_eq!(setup_key_hint("hpf_hz=90"), None);
        assert!(
            voice_key_hint("hpf_hz=90")
                .unwrap()
                .contains("`micmic set hpf_hz=90`")
        );
        assert_eq!(voice_key_hint("nope=1"), None);
        let mut c = control();
        assert!(unheard(&c).is_empty());
        (c.bypass, c.muted) = (true, true);
        assert_eq!(unheard(&c).len(), 2);
        assert!(mute_text(true, false).contains("start muted"));
        assert_eq!(options::matching(options::VOICE, Some("DEESS")).len(), 4);
        assert!(options::matching(options::VOICE, Some("zzz")).is_empty());
    }

    #[test]
    fn show_lists_every_key_once_in_chain_order_as_set_pairs() {
        let v = serde_json::to_value(Settings::default()).unwrap();
        let words = |text: &str| -> Vec<String> {
            text.split_whitespace()
                .filter(|w| w.contains('='))
                .map(String::from)
                .collect()
        };
        let all = settings_lines(&Settings::default(), true);
        assert!(all.lines().all(|l| l.len() <= 80), "{all}");
        let pairs = words(&all);
        let mut shown: Vec<&str> = pairs.iter().map(|p| p.split_once('=').unwrap().0).collect();
        let at = |k: &str| shown.iter().position(|x| *x == k).unwrap();
        assert!(at("hpf_hz") < at("denoise.mode"));
        assert!(at("gate_depth_db") < at("target_db"));
        assert!(at("comp_ratio") < at("ceiling_db"));
        let mut keys: Vec<String> = flatten(&v).into_iter().map(|(p, _)| p).collect();
        keys.sort();
        shown.sort();
        assert_eq!(shown, keys, "a setting is missing from STAGES or listed twice");
        // Every word can be given back to `micmic set` (which takes a limited number).
        for some in pairs.chunks(8) {
            let ch = changes(&v, some).unwrap();
            assert_eq!(
                analyze::apply(&Settings::default(), &ch).unwrap(),
                Settings::default()
            );
        }
    }

    #[test]
    fn off_eq_bands_and_default_centres_are_hidden() {
        let mut s = Settings::default();
        let short = settings_lines(&s, false);
        assert!(short.contains("macros.warmth.gain_db=0"));
        assert!(!short.contains("eq.") && !short.contains("macros.warmth.freq_hz"));
        s.eq[3].on = true;
        s.macros.warmth.freq_hz = 150.0;
        let short = settings_lines(&s, false);
        assert!(short.contains("eq.3.gain_db=0"));
        assert!(short.contains("macros.warmth.freq_hz=150"));
    }

    #[test]
    fn mic_part_drops_the_voice() {
        let mut m = control().mics[0].clone();
        m.voice = true;
        m.gain_db = -3.0;
        let p = mic_part(&m);
        assert!(!p.voice);
        assert_eq!(p.gain_db, -3.0);
        let v = serde_json::to_value(&p).unwrap();
        assert!(lookup(&v, "notches.1.freq_hz").is_some());
    }
}
