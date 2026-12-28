//! micmic as an everyday background job: `micmic start`, `status`, `stop`.
//!
//! Files in the config folder:
//! - `status.json`: a heartbeat, written about once a second by the supervisor (never
//!   the audio callback) of the run that feeds the call apps (`Heartbeat`). Older than
//!   `FRESH_S` seconds means nothing is running. A run that plays to headphones for
//!   itself (`run --out HEADPHONES`) neither writes it nor obeys `stop`.
//! - `stop`: `micmic stop` writes the running pid into it; that run removes it and its
//!   status and exits with 0, so launchd's KeepAlive (restart after a crash only) leaves
//!   it stopped. Works the same on every system, no signals needed.
//! - `micmic.log`: what a `run --background` would print, one timestamped line each.
//!
//! `status`, `start`, `stop` and `is_running` are the non-printing cores; the
//! `*_cmd` functions print for the commands.

use crate::devices::is_cable;
use crate::engine::{Res, Shared};
use crate::store::Store;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const STATUS_FILE: &str = "status.json";
pub const STOP_FILE: &str = "stop";
pub const LOG_FILE: &str = "micmic.log";
/// A status updated longer ago than this (seconds) is left over from a run that ended.
pub const FRESH_S: u64 = 3;
/// A log over this size is emptied when a background run starts.
const LOG_MAX: u64 = 1 << 20;
/// How often the heartbeat is written.
const BEAT: Duration = Duration::from_millis(900);
/// The level written when nothing is measured.
const SILENT_DB: f32 = -120.0;
/// What to say about changing a running micmic.
pub const CHANGE_HINT: &str =
    "Change settings with `micmic` or `micmic set`; it picks them up. `micmic stop` stops it.";
/// What to say when a second run that feeds callers is refused.
pub const RUN_HINT: &str = "Change what callers hear with `micmic` (it applies to the running one). \
     Hear yourself with `micmic run --out <your headphones>`. `micmic stop` stops it.";

/// A mic with its own voice chain on.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct MicLayer {
    pub mic: String,
    /// Profile id, empty if none.
    pub profile: String,
    pub profile_name: String,
}

/// What a running micmic is doing, from `status.json`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Status {
    pub pid: u32,
    /// micmic version of the running process.
    pub version: String,
    /// Unix seconds.
    pub started: u64,
    /// Unix seconds of the last heartbeat.
    pub updated: u64,
    /// Started with `run --background` (`micmic start`, start at login).
    pub background: bool,
    /// Output device open now; empty while waiting for devices.
    pub output: String,
    /// The microphone call apps pick for `output` (`devices::call_mic`).
    pub call: String,
    /// Why nothing is open (devices missing); empty while running.
    pub waiting: String,
    /// "auto", "fixed" or "overlay".
    pub mode: String,
    /// The mic in use now ("overlay" when overlaying), empty while waiting.
    pub mic: String,
    /// The mixed mic's profile id and name, empty if none.
    pub profile: String,
    pub profile_name: String,
    /// Mics with their own voice chain on.
    pub mic_profiles: Vec<MicLayer>,
    /// Level of the mic in use and of the output, dBFS.
    pub in_db: f32,
    pub out_db: f32,
    pub bypass: bool,
    pub muted: bool,
    /// Gaps filled with silence and backlogs thrown away since the run started.
    pub underruns: u64,
    pub skips: u64,
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn file(store: &Store, name: &str) -> PathBuf {
    store.dir().join(name)
}

/// The status file as it is, fresh or not.
fn read(store: &Store) -> Option<Status> {
    serde_json::from_str(&std::fs::read_to_string(file(store, STATUS_FILE)).ok()?).ok()
}

/// Written within the last `FRESH_S` seconds (by a process that said who it is).
pub fn fresh(s: &Status, now: u64) -> bool {
    s.pid != 0 && now.abs_diff(s.updated) <= FRESH_S
}

/// What the running micmic is doing, or `None` when none runs.
pub fn status(store: &Store) -> Option<Status> {
    read(store).filter(|s| fresh(s, now()))
}

pub fn is_running(store: &Store) -> bool {
    status(store).is_some()
}

/// A run feeds the call apps unless it plays to headphones for itself (`monitor`) or
/// to a saved output that is not a virtual cable call apps can pick (an aggregate
/// device may hold speakers). Empty `out`: automatic.
pub fn feeds_callers(out: &str, monitor: bool) -> bool {
    !monitor && (out.is_empty() || is_cable(out))
}

/// Must a running micmic that would feed the call apps (`wants`) hold off now,
/// because another fresh run (`existing`, not `me`) feeds them? Why, when it must.
/// Checked every tick, so two runs never feed the virtual mic at once.
pub fn held_off(existing: Option<&Status>, now: u64, me: u32, wants: bool) -> Option<String> {
    let s = existing.filter(|s| wants && s.pid != me && fresh(s, now))?;
    Some(format!(
        "another micmic feeds the virtual mic ({}, pid {}), so this one sends nothing. \
         `micmic stop` stops the other; o plays to headphones.",
        if s.background {
            "in the background"
        } else {
            "in another terminal"
        },
        s.pid
    ))
}

/// May a run start, given the status file (`existing`)? Only one run feeds the
/// virtual mic; a run to headphones may run next to it.
pub fn may_run(existing: Option<&Status>, now: u64, me: u32, feeds: bool) -> Result<(), String> {
    match existing {
        Some(s) if feeds && s.pid != me && fresh(s, now) => Err(format!(
            "micmic is already running {} (pid {}, output {}). {RUN_HINT}",
            if s.background {
                "in the background"
            } else {
                "in another terminal"
            },
            s.pid,
            if s.output.is_empty() {
                "none yet"
            } else {
                &s.output
            }
        )),
        _ => Ok(()),
    }
}

/// A background run never plays to a real output (callers would get nothing, and
/// speakers feed back). `Some(why)` when the saved `out` must give way to automatic.
pub fn background_out(saved: &str) -> Option<String> {
    (!saved.is_empty() && !is_cable(saved)).then(|| {
        format!(
            "The saved output {saved:?} is not a virtual mic; a background run never plays to it. \
             Using the virtual mic instead (`micmic setup out=auto` saves that)."
        )
    })
}

/// Does the text of the stop file ask this run (`me`) to stop? It names the pid
/// `micmic stop` saw; an empty one asks whichever run feeds the call apps.
pub fn stop_for(text: &str, me: u32, feeding: bool) -> bool {
    match text.trim() {
        "" => feeding,
        t => t.parse::<u32>() == Ok(me),
    }
}

/// The config folder this run quit in (`quit`): no heartbeat is written there after
/// it. Locked while a heartbeat is written, so none lands after the clear.
static QUIT: Mutex<Option<PathBuf>> = Mutex::new(None);

/// This run ends: write no more heartbeats and remove its status (if it wrote it),
/// so `micmic start` right after does not see a run that is gone.
pub fn quit(store: &Store) {
    let mut q = QUIT.lock().unwrap_or_else(|e| e.into_inner());
    *q = Some(store.dir().to_path_buf());
    clear(store);
}

/// Remove the status file if this process wrote it (on a clean exit).
pub fn clear(store: &Store) {
    if read(store).is_some_and(|s| s.pid == std::process::id()) {
        let _ = std::fs::remove_file(file(store, STATUS_FILE));
    }
}

fn db(x: f32) -> f32 {
    if x.is_finite() {
        x.max(SILENT_DB)
    } else {
        SILENT_DB
    }
}

/// The name of a profile id, for people; empty for none.
fn profile_name(store: &Store, id: &str) -> String {
    if id.is_empty() {
        return String::new();
    }
    store.load(id).map_or_else(|_| id.to_string(), |p| p.name)
}

impl Status {
    /// The microphone to pick in a call app. A run older than the `call` field has
    /// only its output to go by.
    pub fn call_mic(&self) -> String {
        if self.call.is_empty() {
            crate::devices::call_mic(&self.output, &[])
        } else {
            self.call.clone()
        }
    }
}

/// The run's heartbeat and stop request, driven by the supervisor's 250 ms tick.
pub struct Heartbeat {
    pid: u32,
    started: u64,
    background: bool,
    /// This run wrote the status file and has not removed it.
    wrote: bool,
    last: Option<Instant>,
    /// `Status::call`, set by the supervisor when it opens the devices.
    pub call: String,
}

impl Heartbeat {
    /// Clears a stop request left over from a run that is gone.
    pub fn new(store: &Store, background: bool) -> Self {
        if !is_running(store) {
            let _ = std::fs::remove_file(file(store, STOP_FILE));
        }
        Self {
            pid: std::process::id(),
            started: now(),
            background,
            wrote: false,
            last: None,
            call: String::new(),
        }
    }

    /// True when `micmic stop` asked this run to stop; the request is removed.
    pub fn stop_asked(&self, store: &Store, feeding: bool) -> bool {
        let path = file(store, STOP_FILE);
        let Ok(text) = std::fs::read_to_string(&path) else {
            return false;
        };
        if !stop_for(&text, self.pid, feeding) {
            return false;
        }
        let _ = std::fs::remove_file(path);
        true
    }

    /// Write the status about once a second (at once with `force`), while this run
    /// feeds the call apps and no other fresh run owns the file. `output`: the device
    /// open now; `waiting`: why none is.
    pub fn beat(
        &mut self,
        store: &Store,
        shared: &Shared,
        output: &str,
        waiting: &str,
        feeding: bool,
        force: bool,
    ) {
        if !feeding {
            if self.wrote {
                clear(store);
                self.wrote = false;
            }
            return;
        }
        if !force && self.last.is_some_and(|t| t.elapsed() < BEAT) {
            return;
        }
        self.last = Some(Instant::now());
        let t = now();
        if read(store).is_some_and(|s| s.pid != self.pid && fresh(&s, t)) {
            return;
        }
        let s = self.build(store, shared, output, waiting, t);
        let Ok(text) = serde_json::to_string_pretty(&s) else {
            return;
        };
        let q = QUIT.lock().unwrap_or_else(|e| e.into_inner());
        if q.as_deref() != Some(store.dir())
            && crate::store::write_atomic(&file(store, STATUS_FILE), &text).is_ok()
        {
            self.wrote = true;
        }
    }

    fn build(&self, store: &Store, shared: &Shared, output: &str, waiting: &str, t: u64) -> Status {
        let c = shared.control();
        let (mut mic, mut in_db, mut out_db) = (String::new(), SILENT_DB, SILENT_DB);
        if waiting.is_empty()
            && let Ok(s) = shared.snapshot.read()
        {
            if let Some(m) = s.mics.get(s.active) {
                mic = if s.blend { "overlay".into() } else { m.name.clone() };
                in_db = db(m.level_db);
            }
            out_db = db(s.chain.level_db);
        }
        Status {
            pid: self.pid,
            call: self.call.clone(),
            version: env!("CARGO_PKG_VERSION").into(),
            started: self.started,
            updated: t,
            background: self.background,
            output: output.into(),
            waiting: waiting.into(),
            mode: if c.blend {
                "overlay"
            } else if c.auto {
                "auto"
            } else {
                "fixed"
            }
            .into(),
            mic,
            profile_name: profile_name(store, &c.profile),
            profile: c.profile.clone(),
            mic_profiles: c
                .mics
                .iter()
                .filter(|m| m.voice)
                .map(|m| MicLayer {
                    mic: m.name.clone(),
                    profile: m.profile.clone(),
                    profile_name: profile_name(store, &m.profile),
                })
                .collect(),
            in_db,
            out_db,
            bypass: c.bypass,
            muted: !shared.playback.load(Ordering::Relaxed),
            underruns: shared.underruns.load(Ordering::Relaxed),
            skips: shared.skips.load(Ordering::Relaxed),
        }
    }
}

// --- The log of a background run ---

static LOG: OnceLock<PathBuf> = OnceLock::new();
/// How a message reaches the terminal (the binary sets one that works in raw mode).
pub static SAY: OnceLock<fn(&str)> = OnceLock::new();

/// Send what this run says to `micmic.log` (for `run --background`, whose output
/// goes nowhere). Empties a log over 1 MB first, and logs a crash.
pub fn log_to_file(store: &Store) {
    let path = file(store, LOG_FILE);
    let _ = std::fs::create_dir_all(store.dir());
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > LOG_MAX)
        && let Ok(f) = std::fs::OpenOptions::new().write(true).open(&path)
    {
        let _ = f.set_len(0);
    }
    let _ = LOG.set(path);
    std::panic::set_hook(Box::new(|info| log_line(&format!("crashed: {info}"))));
    log_line(&format!(
        "micmic {} started in the background (pid {}).",
        env!("CARGO_PKG_VERSION"),
        std::process::id()
    ));
}

fn log_line(msg: &str) {
    let Some(path) = LOG.get() else { return };
    let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) else {
        return;
    };
    let t = utc(now());
    for line in msg.lines().filter(|l| !l.trim().is_empty()) {
        let _ = writeln!(f, "{t} {line}");
    }
}

/// A message from the supervisor: over the live meter line, or to the log.
pub fn say(msg: &str) {
    if LOG.get().is_some() {
        log_line(msg);
    } else {
        match SAY.get() {
            Some(say) => say(msg),
            None => println!("{msg}"),
        }
    }
}

/// A plain message: printed, or to the log.
pub fn note(msg: &str) {
    if LOG.get().is_some() {
        log_line(msg);
    } else {
        println!("{msg}");
    }
}

/// `secs` since 1970 as "YYYY-MM-DD HH:MM:SSZ" (UTC: no time zone data without a crate).
pub fn utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Civil date from days since 1970-01-01 (H. Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// The last `n` lines of a text file.
fn tail(path: &Path, n: usize) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

// --- Start and stop ---

/// Windows: keep this process's standard handles from the background run, which
/// would else hold a script's output pipe open for as long as it lives.
#[cfg(windows)]
fn keep_own_pipes() {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation};
    for h in [
        std::io::stdin().as_raw_handle(),
        std::io::stdout().as_raw_handle(),
        std::io::stderr().as_raw_handle(),
    ] {
        // SAFETY: a standard handle of this process; a missing one only errs.
        let _ = unsafe { SetHandleInformation(HANDLE(h), HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)) };
    }
}

/// Start `micmic run --background` detached from this terminal.
fn spawn() -> Res<()> {
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.args(["run", "--background"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Its own process group: Ctrl-C or closing this terminal does not reach it.
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
        keep_own_pipes();
    }
    cmd.spawn()?;
    Ok(())
}

fn wait_for(store: &Store, limit: Duration, done: impl Fn(Option<Status>) -> bool) -> bool {
    let t = Instant::now();
    loop {
        if done(status(store)) {
            return true;
        }
        if t.elapsed() >= limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Make sure micmic runs in the background: the status of the run already going, or
/// of one started now (the login item on macOS if installed, else a detached
/// `micmic run --background`). Waits up to 5 s for it to come up.
pub fn start(store: &Store) -> Res<Status> {
    // An older micmic's login item may restart a run that ignores `micmic stop`.
    let _ = crate::autostart::refresh(store);
    if let Some(s) = status(store) {
        return Ok(s);
    }
    if !crate::autostart::kickstart() {
        spawn()?;
    }
    if wait_for(store, Duration::from_secs(5), |s| s.is_some())
        && let Some(s) = status(store)
    {
        return Ok(s);
    }
    let log = file(store, LOG_FILE);
    let last = tail(&log, 8);
    Err(if last.is_empty() {
        format!(
            "micmic did not start within 5 s, and {} is empty. Run `micmic run` to see why.",
            log.display()
        )
    } else {
        format!(
            "micmic did not start within 5 s. Last lines of {}:\n{last}",
            log.display()
        )
    }
    .into())
}

/// Ask the running micmic to stop and wait up to 3 s. False when none was running.
pub fn stop(store: &Store) -> Res<bool> {
    let Some(s) = status(store) else {
        return Ok(false);
    };
    std::fs::create_dir_all(store.dir())?;
    std::fs::write(file(store, STOP_FILE), s.pid.to_string())?;
    if wait_for(store, Duration::from_secs(FRESH_S), |n| {
        n.is_none_or(|n| n.pid != s.pid)
    }) {
        return Ok(true);
    }
    Err(format!(
        "micmic (pid {}) did not stop within {FRESH_S} s; end it with your task manager.",
        s.pid
    )
    .into())
}

// --- Words for people ---

/// "2 h 5 min" and the like.
pub fn ago(secs: u64) -> String {
    match secs {
        0..60 => format!("{secs} s"),
        60..3600 => format!("{} min", secs / 60),
        3600..86_400 => format!("{} h {} min", secs / 3600, secs % 3600 / 60),
        _ => format!("{} d {} h", secs / 86_400, secs % 86_400 / 3600),
    }
}

/// One line about a running micmic.
pub fn line(s: &Status) -> String {
    let place = if s.background {
        "Running in the background"
    } else {
        "Running in a terminal"
    };
    if !s.waiting.is_empty() {
        return format!("{place}, waiting for devices: {}.", s.waiting);
    }
    let profile = if s.profile_name.is_empty() {
        "your settings"
    } else {
        &s.profile_name
    };
    format!(
        "{place}: {profile} -> {}. Pick \"{}\" as the microphone in Teams, Zoom or Discord.",
        s.call_mic(),
        s.call_mic()
    )
}

pub fn start_cmd(store: &Store) -> Res<()> {
    crate::autostart::refresh_say(store);
    if let Some(s) = status(store) {
        println!("Already running. {}", line(&s));
        return Ok(());
    }
    let s = start(store)?;
    println!("{}", line(&s));
    println!("{CHANGE_HINT}");
    Ok(())
}

pub fn stop_cmd(store: &Store) -> Res<()> {
    if stop(store)? {
        println!("Stopped.");
    } else {
        println!("micmic was not running.");
    }
    Ok(())
}

/// Lost or missing sound, in words; nothing when there was none.
fn glitch_lines(s: &Status) -> Vec<String> {
    let mut v = Vec::new();
    if s.underruns > 0 {
        v.push(format!(
            "  Gaps:     {} (a mic's sound came late, silence filled in)",
            s.underruns
        ));
    }
    if s.skips > 0 {
        v.push(format!(
            "  Skips:    {} (a mic ran ahead, some sound dropped to keep the delay short)",
            s.skips
        ));
    }
    v
}

/// Print the status; true when micmic runs.
pub fn status_cmd(store: &Store) -> bool {
    crate::autostart::refresh_say(store);
    let login = match crate::autostart::state() {
        Ok(s) => crate::autostart::report(&s, None),
        Err(e) => format!("unknown ({e})"),
    };
    let Some(s) = status(store) else {
        println!("micmic is not running.");
        println!("  Start at login: {login}");
        println!("Not running: `micmic start` starts it in the background.");
        return false;
    };
    println!(
        "{} for {} (pid {}, micmic {}).",
        if s.background {
            "Running in the background"
        } else {
            "Running in a terminal"
        },
        ago(now().saturating_sub(s.started)),
        s.pid,
        s.version
    );
    if s.waiting.is_empty() {
        println!(
            "  Call mic: {} (pick it as the microphone in your call app)",
            s.call_mic()
        );
        let mode = match s.mode.as_str() {
            "auto" => "automatic: the clearest mic",
            "overlay" => "overlay of the mics",
            _ => "fixed",
        };
        println!("  Mic:      {} ({mode})", s.mic);
    } else {
        println!("  Waiting for devices: {}", s.waiting);
    }
    if s.profile.is_empty() {
        println!("  Profile:  none (your own settings)");
    } else {
        println!("  Profile:  {} ({})", s.profile_name, s.profile);
    }
    for m in &s.mic_profiles {
        let p = if m.profile.is_empty() {
            "own settings"
        } else {
            &m.profile_name
        };
        println!("  Mic {}: {p}, before the mix", m.mic);
    }
    if s.waiting.is_empty() {
        println!("  Levels:   in {:.0} dBFS, out {:.0} dBFS", s.in_db, s.out_db);
    }
    for l in glitch_lines(&s) {
        println!("{l}");
    }
    if s.bypass {
        println!("  Bypass:   on, callers hear the raw mic (`micmic bypass off`)");
    }
    if s.muted {
        println!("  Muted:    callers hear nothing (`micmic unmute`)");
    }
    println!("  Start at login: {login}");
    if s.version != env!("CARGO_PKG_VERSION") {
        println!(
            "It runs micmic {}; `micmic stop` then `micmic start` to use {}.",
            s.version,
            env!("CARGO_PKG_VERSION")
        );
    }
    println!("{CHANGE_HINT}");
    true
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

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(tag: &str) -> Store {
        let d = std::env::temp_dir().join(format!("micmic-svc-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Store::new(d)
    }

    fn running(pid: u32, updated: u64, output: &str) -> Status {
        Status {
            pid,
            updated,
            output: output.into(),
            background: true,
            ..Default::default()
        }
    }

    #[test]
    fn status_is_fresh_only_for_a_few_seconds() {
        let s = temp_store("fresh");
        assert_eq!(status(&s), None, "missing file");
        std::fs::write(file(&s, STATUS_FILE), "{not json").unwrap();
        assert_eq!(status(&s), None, "garbage");
        let mut st = running(42, now(), "BlackHole 2ch");
        crate::store::write_atomic(&file(&s, STATUS_FILE), &serde_json::to_string(&st).unwrap()).unwrap();
        assert_eq!(status(&s).map(|x| x.pid), Some(42));
        assert!(is_running(&s));
        st.updated = now() - 10;
        crate::store::write_atomic(&file(&s, STATUS_FILE), &serde_json::to_string(&st).unwrap()).unwrap();
        assert_eq!(status(&s), None, "stale");
        assert!(fresh(&running(1, 100, ""), 103));
        assert!(!fresh(&running(1, 100, ""), 104));
        assert!(!fresh(&running(0, 100, ""), 100), "no pid");
        // Not ours: clear leaves it.
        clear(&s);
        assert!(file(&s, STATUS_FILE).exists());
        let _ = std::fs::remove_dir_all(s.dir());
    }

    #[test]
    fn stop_file_names_the_run() {
        assert!(stop_for("42", 42, false));
        assert!(stop_for(" 42\n", 42, true));
        assert!(!stop_for("41", 42, true));
        assert!(stop_for("", 42, true), "empty asks the run that feeds callers");
        assert!(!stop_for("", 42, false), "not a run to headphones");
        assert!(!stop_for("x", 42, true));

        let s = temp_store("stop");
        std::fs::write(file(&s, STOP_FILE), "1").unwrap();
        let hb = Heartbeat::new(&s, true);
        assert!(!file(&s, STOP_FILE).exists(), "leftover cleared at start");
        assert!(!hb.stop_asked(&s, true));
        std::fs::write(file(&s, STOP_FILE), std::process::id().to_string()).unwrap();
        assert!(hb.stop_asked(&s, true));
        assert!(!file(&s, STOP_FILE).exists(), "request removed");
        let _ = std::fs::remove_dir_all(s.dir());
    }

    #[test]
    fn heartbeat_writes_and_clears_its_own_status() {
        let s = temp_store("beat");
        let shared = Shared::new(crate::engine::Control::default(), true);
        let mut hb = Heartbeat::new(&s, true);
        hb.beat(&s, &shared, "BlackHole 2ch", "", true, true);
        let st = status(&s).expect("written");
        assert_eq!(st.pid, std::process::id());
        assert_eq!((st.output.as_str(), st.mode.as_str()), ("BlackHole 2ch", "auto"));
        assert!(st.background && !st.muted);
        // Playing to headphones now: the status goes.
        hb.beat(&s, &shared, "Headphones", "", false, true);
        assert!(!file(&s, STATUS_FILE).exists());
        // Another fresh run owns the file: left alone.
        let other = running(std::process::id() + 1, now(), "MicMic");
        crate::store::write_atomic(&file(&s, STATUS_FILE), &serde_json::to_string(&other).unwrap()).unwrap();
        hb.beat(&s, &shared, "BlackHole 2ch", "", true, true);
        assert_eq!(status(&s).unwrap().output, "MicMic");
        let _ = std::fs::remove_dir_all(s.dir());
    }

    #[test]
    fn only_one_run_feeds_the_virtual_mic() {
        let t = 1000;
        let other = running(7, t, "BlackHole 2ch");
        let err = may_run(Some(&other), t, 8, true).unwrap_err();
        assert!(err.contains("already running in the background (pid 7, output BlackHole 2ch)"));
        assert!(
            may_run(Some(&other), t, 8, false).is_ok(),
            "headphones run alongside"
        );
        assert!(may_run(Some(&other), t, 7, true).is_ok(), "own pid");
        assert!(may_run(Some(&other), t + 10, 8, true).is_ok(), "stale");
        assert!(may_run(None, t, 8, true).is_ok());
        assert!(feeds_callers("", false));
        assert!(feeds_callers("BlackHole 2ch", false));
        assert!(!feeds_callers("BlackHole 2ch", true));
        assert!(!feeds_callers("External Headphones", false));
        assert!(!feeds_callers("Aggregate Device", false), "may hold speakers");
    }

    #[test]
    fn a_running_micmic_holds_off_while_another_feeds() {
        let t = 1000;
        let other = running(7, t, "MicMic");
        let why = held_off(Some(&other), t, 8, true).expect("held off");
        assert!(why.contains("another micmic feeds the virtual mic (in the background, pid 7)"));
        assert_eq!(held_off(Some(&other), t, 8, false), None, "to headphones");
        assert_eq!(held_off(Some(&other), t, 7, true), None, "its own status");
        assert_eq!(held_off(Some(&other), t + 10, 8, true), None, "the other is gone");
        assert_eq!(held_off(None, t, 8, true), None);
    }

    #[test]
    fn no_heartbeat_after_quitting() {
        let s = temp_store("quit");
        let shared = Shared::new(crate::engine::Control::default(), true);
        let mut hb = Heartbeat::new(&s, true);
        hb.beat(&s, &shared, "MicMic", "", true, true);
        assert!(is_running(&s));
        quit(&s);
        assert!(!is_running(&s), "status removed");
        hb.beat(&s, &shared, "MicMic", "", true, true);
        assert!(!file(&s, STATUS_FILE).exists(), "and not written again");
        let _ = std::fs::remove_dir_all(s.dir());
    }

    #[test]
    fn background_runs_never_play_to_real_outputs() {
        assert!(background_out("External Headphones").is_some());
        assert!(background_out("").is_none(), "automatic");
        assert!(background_out("BlackHole 2ch").is_none());
        assert!(background_out("CABLE Input (VB-Audio Virtual Cable)").is_none());
        assert!(
            background_out("Aggregate Device").is_some(),
            "virtual, but may hold speakers"
        );
    }

    #[test]
    fn words() {
        assert_eq!(utc(0), "1970-01-01 00:00:00Z");
        assert_eq!(utc(1_767_225_600 + 3661), "2026-01-01 01:01:01Z");
        assert_eq!(utc(951_825_600), "2000-02-29 12:00:00Z");
        assert_eq!(ago(42), "42 s");
        assert_eq!(ago(7500), "2 h 5 min");
        let mut s = running(1, 1, "MicMic");
        s.profile_name = "Clean".into();
        assert_eq!(
            line(&s),
            "Running in the background: Clean -> MicMic. Pick \"MicMic\" as the microphone in Teams, Zoom or Discord."
        );
        s.waiting = "no mic selected".into();
        assert!(line(&s).contains("waiting for devices: no mic selected"));
    }

    #[test]
    fn gaps_and_skips_show_only_when_there_were_some() {
        // A status written before the counters existed.
        let mut s: Status = serde_json::from_str(r#"{"pid":1,"muted":false}"#).unwrap();
        assert!(glitch_lines(&s).is_empty());
        s.skips = 3;
        let v = glitch_lines(&s);
        assert_eq!(v.len(), 1);
        assert!(v[0].starts_with("  Skips:    3 "));
        s.underruns = 2;
        assert_eq!(glitch_lines(&s).len(), 2);
    }

    #[test]
    fn levels_survive_json() {
        let mut s = running(1, 1, "MicMic");
        s.in_db = db(f32::NAN);
        s.out_db = db(f32::NEG_INFINITY);
        let back: Status = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.in_db, SILENT_DB);
    }
}
