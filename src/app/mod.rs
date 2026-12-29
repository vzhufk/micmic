//! The use cases of the desktop app: one public method of `App` per command of
//! `docs/gui/spec/design.md`, with the same name, taking and returning the types in
//! `types`. `App` is `Send + Sync`; a shell keeps one and calls it from any thread.
//! Commands that wait for the background run (`save`, `setup_finish`) block for a
//! few seconds, so call them off the UI thread.

mod ai;
mod diagnose;
mod profiles;
mod setup;
mod sound;
mod tray;
mod tune;
pub mod types;

#[cfg(test)]
mod tests;

pub use crate::error::AppError;
pub use crate::supervisor::run_background;
pub use tray::TrayState;
pub use types::*;

use crate::autostart::Login;
use crate::draft::{self, put_mic, put_profile};
use crate::engine::{Control, MAX_DELAY_MS, MAX_MICS, MicCfg};
use crate::ports::{Audio, Meter, MicLevel, Monitor, Runner, System};
use crate::service::{self, Status};
use crate::store::{Store, write_atomic};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub type Result<T> = std::result::Result<T, AppError>;

/// The languages of the string tables; the flag is the file name in `ui/flags`.
pub const LANGUAGES: [(&str, &str, &str); 11] = [
    ("en", "English", "gb"),
    ("uk", "Українська", "ua"),
    ("ro", "Română", "ro"),
    ("de", "Deutsch", "de"),
    ("fr", "Français", "fr"),
    ("es", "Español", "es"),
    ("it", "Italiano", "it"),
    ("pt", "Português", "pt"),
    ("pl", "Polski", "pl"),
    ("nl", "Nederlands", "nl"),
    ("cs", "Čeština", "cz"),
];

const PREFS: &str = "app.json";
const SILENT_DB: f32 = -120.0;
/// How long device lists and the login item are taken as unchanged.
const CACHE: Duration = Duration::from_secs(2);
/// Mics that failed are not opened again sooner than this. A meter that closed
/// because nobody read it is older than this, so it reopens at once.
const RETRY: Duration = Duration::from_secs(3);

/// What only the app keeps, in `app.json` next to config.json.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Prefs {
    language: Option<String>,
    phones: Option<String>,
    mix_name: String,
    setup_done: bool,
    setup_step: String,
}

#[derive(Clone, Default)]
struct Devices {
    inputs: Vec<String>,
    outputs: Vec<String>,
    headphones: Vec<String>,
    speakers: Vec<String>,
}

#[derive(Default)]
struct Inner {
    /// config.json as last read, and the settings being edited on top of it.
    base: Control,
    draft: Control,
    /// config.json's text as last taken in. Not its modification time: two quick
    /// writes can carry the same one (Linux).
    seen: Option<Option<String>>,
    broken: Option<String>,
    prefs: Prefs,
    mix_name: String,
    devices: Option<(Instant, Devices)>,
    login: Option<(Instant, Option<Login>)>,
    locale: Option<Option<String>>,
    /// The open meter: its mics and when it was opened.
    meter: Option<(Vec<String>, Instant, Box<dyn Meter>)>,
    monitor: Option<(Vec<String>, String, Box<dyn Monitor>)>,
    /// Average spectrum heard so far.
    ghost: Vec<f32>,
    tune: Option<tune::Tuning>,
}

pub struct App {
    store: Store,
    audio: Arc<dyn Audio>,
    system: Arc<dyn System>,
    runner: Arc<dyn Runner>,
    inner: Mutex<Inner>,
    /// The window is not on screen: no mic is kept open for it.
    hidden: AtomicBool,
}

fn mic_names(c: &Control) -> Vec<String> {
    c.mics.iter().map(|m| m.name.clone()).collect()
}

/// Why callers would not get `c` from this run, as the code of its failure screen.
fn run_problem(s: Option<&Status>, c: &Control) -> Option<AppError> {
    let e = |code, detail: &str| Some(AppError::new(code, detail));
    let Some(s) = s else {
        return e("F2", "micmic is not running");
    };
    if !s.waiting.is_empty() {
        return e("F3", &s.waiting);
    }
    if !crate::check::reaches_callers(&s.output, &c.out) {
        return e("F4", &format!("micmic plays to {}", s.output));
    }
    let fixed = (!c.auto && !c.blend).then(|| c.mics.get(c.fixed)).flatten();
    if !draft::applied(s, c) || fixed.is_some_and(|m| !s.mic.is_empty() && m.name != s.mic) {
        return e("F7", "the running micmic has not taken up the settings");
    }
    if s.muted {
        return e("F5", "callers hear silence");
    }
    if !s.idle && s.in_db <= -99.0 && service::now().saturating_sub(s.started) >= 3 {
        return e("F6", "only silence from the mic");
    }
    None
}

impl App {
    pub fn new(
        store: Store,
        audio: Arc<dyn Audio>,
        system: Arc<dyn System>,
        runner: Arc<dyn Runner>,
    ) -> Self {
        Self {
            store,
            audio,
            system,
            runner,
            inner: Mutex::new(Inner::default()),
            hidden: AtomicBool::new(false),
        }
    }

    fn hidden(&self) -> bool {
        self.hidden.load(Ordering::Relaxed)
    }

    /// The shell calls this when it shows and hides the window. Hidden closes the
    /// meters and "Hear myself", and nothing opens them until it is shown again.
    pub fn set_visible(&self, visible: bool) {
        self.hidden.store(!visible, Ordering::Relaxed);
        if !visible {
            let mut i = self.lock();
            (i.meter, i.monitor) = (None, None);
        }
    }

    /// This computer (the simulated one under `MICMIC_SIM`).
    pub fn real() -> Self {
        use crate::ports::real::{RealAudio, RealRunner, RealSystem};
        // Make the MicMic device when BlackHole is there; asks and installs nothing.
        #[cfg(target_os = "macos")]
        if let Err(e) = crate::mac_mic::ensure(false) {
            service::note(&e);
        }
        Self::new(
            Store::default_location(),
            Arc::new(RealAudio),
            Arc::new(RealSystem),
            Arc::new(RealRunner),
        )
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        let mut i = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        self.refresh(&mut i);
        // No mic was there when the settings were read: take them when they appear.
        if i.draft.mics.is_empty() {
            let real = self.devices(&mut i).inputs;
            crate::supervisor::settle_mics(&mut i.base, &real);
            crate::supervisor::settle_mics(&mut i.draft, &real);
        }
        i
    }

    fn devices(&self, i: &mut Inner) -> Devices {
        if let Some((at, d)) = &i.devices
            && at.elapsed() < CACHE
        {
            return d.clone();
        }
        let d = Devices {
            inputs: self.audio.inputs(),
            outputs: self.audio.outputs(),
            headphones: self.audio.headphones(),
            speakers: self.audio.speakers(),
        };
        i.devices = Some((Instant::now(), d.clone()));
        d
    }

    fn login(&self, i: &mut Inner) -> Option<Login> {
        if let Some((at, l)) = &i.login
            && at.elapsed() < CACHE
        {
            return l.clone();
        }
        let l = self.system.login().ok();
        i.login = Some((Instant::now(), l.clone()));
        l
    }

    fn config_text(&self) -> Option<String> {
        std::fs::read_to_string(self.store.config_path()).ok()
    }

    /// Take in config.json when it changed on disk, keeping unsaved changes.
    fn refresh(&self, i: &mut Inner) {
        let now = self.config_text();
        if i.seen.as_ref() == Some(&now) {
            return;
        }
        let first = i.seen.is_none();
        i.seen = Some(now);
        if first {
            i.prefs = std::fs::read_to_string(self.store.dir().join(PREFS))
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or_default();
            if i.prefs.mix_name.is_empty() {
                i.prefs.mix_name = "Mixed mic".into();
            }
            i.mix_name = i.prefs.mix_name.clone();
        }
        let mut disk = match self.store.read_control() {
            Ok(c) => {
                i.broken = None;
                c
            }
            Err(e) => {
                i.broken = Some(e);
                Control::default()
            }
        };
        let real = self.devices(i).inputs;
        crate::supervisor::settle_mics(&mut disk, &real);
        i.draft = if first {
            disk.clone()
        } else {
            draft::merge(&disk, &i.base, &i.draft)
        };
        i.base = disk;
    }

    fn save_prefs(&self, i: &Inner) -> Result<()> {
        let text = serde_json::to_string_pretty(&i.prefs).map_err(AppError::other)?;
        write_atomic(&self.store.dir().join(PREFS), &text).map_err(|e| AppError::new("F1", e.to_string()))
    }

    /// Add connected mics the setup does not know yet, out of the mix.
    fn know(i: &mut Inner, name: &str) -> Result<usize> {
        if let Some(k) = i.draft.mics.iter().position(|m| m.name == name) {
            return Ok(k);
        }
        if i.draft.mics.len() >= MAX_MICS {
            return Err(AppError::other(format!("micmic takes up to {MAX_MICS} mics")));
        }
        i.draft.mics.push(MicCfg {
            name: name.into(),
            on: false,
            ..Default::default()
        });
        Ok(i.draft.mics.len() - 1)
    }

    fn phones(&self, i: &mut Inner) -> Option<String> {
        let d = self.devices(i);
        // Speakers only when picked: the default is always headphones.
        i.prefs
            .phones
            .clone()
            .filter(|p| d.headphones.contains(p) || d.speakers.contains(p))
            .or_else(|| d.headphones.first().cloned())
    }

    /// Keep "Hear myself" playing what the draft says.
    fn sync_monitor(&self, i: &mut Inner) {
        let Some((mics, phones, m)) = &i.monitor else {
            return;
        };
        if !m.alive() {
            i.monitor = None;
            return;
        }
        let next = draft::preview_control(&i.draft, phones, i.draft.bypass);
        if *mics == mic_names(&next) {
            m.update(&next);
        } else {
            let phones = phones.clone();
            i.monitor = None;
            i.monitor = self.audio.hear(&next).ok().map(|m| (mic_names(&next), phones, m));
        }
    }

    /// Open the meters (when the user is past the steps before the mic) and read them.
    fn levels(&self, i: &mut Inner, present: &[String]) -> Vec<MicLevel> {
        let step = i.prefs.setup_step.as_str();
        let wanted = i.prefs.setup_done || matches!(step, "permission" | "mic" | "tune") || i.tune.is_some();
        if !wanted || present.is_empty() || self.hidden() {
            i.meter = None;
            return Vec::new();
        }
        let mics: Vec<String> = present.iter().take(MAX_MICS).cloned().collect();
        let open = i
            .meter
            .as_ref()
            .is_none_or(|(n, at, m)| *n != mics || (!m.alive() && at.elapsed() >= RETRY));
        if open {
            i.meter = Some((mics.clone(), Instant::now(), self.audio.meter(&mics)));
        }
        i.meter.as_ref().map(|(_, _, m)| m.levels()).unwrap_or_default()
    }

    fn state_of(&self, i: &mut Inner) -> State {
        let d = self.devices(i);
        let status = self.runner.status(&self.store);
        let levels = self.levels(i, &d.inputs);
        let c = i.draft.clone();

        let mut names: Vec<String> = c.mics.iter().map(|m| m.name.clone()).collect();
        names.extend(
            d.inputs
                .iter()
                .filter(|n| !c.mics.iter().any(|m| &m.name == *n))
                .cloned(),
        );
        let mics: Vec<Mic> = names
            .into_iter()
            .map(|name| {
                let cfg = c.mics.iter().find(|m| m.name == name);
                let l = levels.iter().find(|l| l.name == name);
                Mic {
                    present: d.inputs.contains(&name),
                    in_mix: cfg.is_some_and(|m| m.on),
                    level_db: l.map_or(SILENT_DB, |l| l.rms_db),
                    peak_db: l.map_or(SILENT_DB, |l| l.peak_db),
                    gain_db: cfg.map_or(0.0, |m| m.gain_db),
                    delay_ms: cfg.map_or(0.0, |m| m.delay_ms),
                    name,
                }
            })
            .collect();
        let fixed = (!c.auto && !c.blend)
            .then(|| c.mics.get(c.fixed).map(|m| m.name.clone()))
            .flatten();
        let loudest = levels
            .iter()
            .max_by(|a, b| a.rms_db.total_cmp(&b.rms_db))
            .map(|l| l.name.clone());
        let active_mic = status
            .as_ref()
            .map(|s| s.mic.clone())
            .filter(|m| d.inputs.contains(m))
            .or_else(|| fixed.clone().filter(|m| d.inputs.contains(m)))
            .or(loudest);
        let level_db = active_mic
            .as_ref()
            .and_then(|a| levels.iter().find(|l| &l.name == a))
            .map(|l| l.rms_db)
            .or_else(|| status.as_ref().map(|s| s.in_db))
            .unwrap_or(SILENT_DB);

        let auto = draft::output_choices(&d.outputs);
        let output = if c.out.is_empty() {
            let pairs: Vec<(String, ())> = d.outputs.iter().map(|n| (n.clone(), ())).collect();
            crate::devices::auto_output(&pairs).map_or_else(String::new, |p| p.0.clone())
        } else {
            c.out.clone()
        };

        let air = match &status {
            None => "off",
            Some(s) if !s.waiting.is_empty() => "waiting",
            Some(_) => "on",
        };
        let muted = c.muted;
        let problem = self.problem(i, &d, status.as_ref(), &fixed);
        let login = matches!(self.login(i), Some(Login::On));
        let locale = i.locale.get_or_insert_with(|| self.system.locale()).clone();
        let language = i
            .prefs
            .language
            .clone()
            .or_else(|| locale.filter(|l| LANGUAGES.iter().any(|x| x.0 == l)))
            .unwrap_or_else(|| "en".into());
        let step = if i.prefs.setup_done {
            "done".into()
        } else if i.prefs.setup_step.is_empty() {
            "language".into()
        } else {
            i.prefs.setup_step.clone()
        };
        State {
            os: self.system.os().into(),
            version: env!("CARGO_PKG_VERSION").into(),
            language,
            languages: LANGUAGES
                .iter()
                .map(|(code, name, flag)| Language {
                    code: (*code).into(),
                    name: (*name).into(),
                    flag: (*flag).into(),
                })
                .collect(),
            language_auto: i.prefs.language.is_none(),
            setup: SetupState {
                done: i.prefs.setup_done,
                step,
            },
            air: air.into(),
            problem,
            muted,
            mics,
            mic: if c.blend {
                "mix".into()
            } else {
                fixed.unwrap_or_else(|| "auto".into())
            },
            active_mic,
            mix_name: i.mix_name.clone(),
            profiles: self.profile_list(),
            profile: profiles::current(&c),
            outputs: auto,
            output,
            headphones: d.headphones.clone(),
            speakers: d.speakers.clone(),
            phones: self.phones(i),
            hear: i.monitor.is_some(),
            hear_db: c.monitor_db,
            dirty: !draft::same(&i.base, &i.draft) || i.mix_name != i.prefs.mix_name,
            level_db,
            login,
            adaptive: crate::adaptive::is_on(&self.store),
        }
    }

    /// What Home shows as a problem, most basic first.
    fn problem(
        &self,
        i: &Inner,
        d: &Devices,
        status: Option<&Status>,
        fixed: &Option<String>,
    ) -> Option<AppError> {
        if let Some(e) = &i.broken {
            return Some(AppError::new("E2", e.clone()));
        }
        if d.inputs.is_empty() {
            return Some(AppError::new("E1", "no microphone"));
        }
        if let Some(m) = fixed.as_ref().filter(|m| !d.inputs.contains(m)) {
            return Some(AppError::new("E14", m.clone()));
        }
        if !i.prefs.setup_done {
            return None;
        }
        if i.base.muted {
            return Some(AppError::new("F5", "callers hear silence"));
        }
        // Not running is shown by `air`, not as a failure.
        status?;
        run_problem(status, &i.base)
    }

    pub fn state(&self) -> Result<State> {
        let mut i = self.lock();
        Ok(self.state_of(&mut i))
    }

    /// Change the draft, keep "Hear myself" in step and answer the new state.
    fn edit(&self, f: impl FnOnce(&Self, &mut Inner) -> Result<()>) -> Result<State> {
        let mut i = self.lock();
        f(self, &mut i)?;
        self.sync_monitor(&mut i);
        Ok(self.state_of(&mut i))
    }

    /// `value`: "auto", "mix" or a mic's name.
    pub fn select_mic(&self, value: &str) -> Result<State> {
        self.edit(|_, i| {
            match value {
                "mix" => (i.draft.auto, i.draft.blend) = (false, true),
                "auto" => put_mic(&mut i.draft, None)?,
                name => put_mic(&mut i.draft, Some(name))?,
            }
            Ok(())
        })
    }

    /// `value`: a profile id, or "raw".
    pub fn select_profile(&self, value: &str) -> Result<State> {
        self.edit(|app, i| {
            if value == "raw" {
                put_profile(&mut i.draft, None);
            } else {
                let p = app.store.load(value)?;
                put_profile(&mut i.draft, Some((value, &p)));
            }
            Ok(())
        })
    }

    /// `value`: a virtual cable's name, or empty (or "auto") for automatic.
    pub fn select_output(&self, value: &str) -> Result<State> {
        self.edit(|app, i| {
            if value.is_empty() || value == "auto" {
                i.draft.out.clear();
                return Ok(());
            }
            if !draft::output_choices(&app.devices(i).outputs)
                .iter()
                .any(|o| o == value)
            {
                return Err(AppError::new("F4", format!("{value} is not a virtual mic")));
            }
            i.draft.out = value.into();
            Ok(())
        })
    }

    /// Where to listen on yourself (headphones, or speakers if picked); kept at once.
    pub fn select_phones(&self, value: &str) -> Result<State> {
        self.edit(|app, i| {
            // Empty goes back to the system's default.
            if value.is_empty() {
                i.prefs.phones = None;
            } else {
                let d = app.devices(i);
                if !d.headphones.iter().chain(&d.speakers).any(|h| h == value) {
                    return Err(AppError::new("T5", format!("{value} cannot be listened on")));
                }
            }
            i.prefs.phones = Some(value.into());
            app.save_prefs(i)?;
            if i.monitor.take().is_some() {
                app.start_hearing(i)?;
            }
            Ok(())
        })
    }

    /// Mute applies at once: it is written to config.json.
    pub fn set_mute(&self, on: bool) -> Result<State> {
        self.edit(|app, i| {
            let mut disk = app.store.read_control().map_err(|e| AppError::new("E2", e))?;
            if !app.store.config_path().exists() {
                disk = i.base.clone();
            }
            disk.muted = on;
            app.store
                .save_control(&disk)
                .map_err(|e| AppError::new("F1", e))?;
            (i.base.muted, i.draft.muted) = (on, on);
            Ok(())
        })
    }

    /// How loud you hear yourself; written to config.json at once, like mute.
    pub fn set_hear_level(&self, db: f32) -> Result<State> {
        let db = if db.is_finite() { db.clamp(-30.0, 0.0) } else { 0.0 };
        self.edit(|app, i| {
            let mut disk = app.store.read_control().map_err(|e| AppError::new("E2", e))?;
            if !app.store.config_path().exists() {
                disk = i.base.clone();
            }
            disk.monitor_db = db;
            app.store
                .save_control(&disk)
                .map_err(|e| AppError::new("F1", e))?;
            (i.base.monitor_db, i.draft.monitor_db) = (db, db);
            Ok(())
        })
    }

    fn start_hearing(&self, i: &mut Inner) -> Result<()> {
        if self.hidden() {
            return Ok(());
        }
        let phones = self
            .phones(i)
            .ok_or_else(|| AppError::new("T5", "no headphones found"))?;
        let c = draft::preview_control(&i.draft, &phones, i.draft.bypass);
        let m = self.audio.hear(&c)?;
        i.monitor = Some((mic_names(&c), phones, m));
        Ok(())
    }

    pub fn set_hear(&self, on: bool) -> Result<State> {
        self.edit(|app, i| {
            i.monitor = None;
            if on {
                app.start_hearing(i)?;
            }
            Ok(())
        })
    }

    /// config.json := the draft (keeping what changed elsewhere).
    fn write_draft(&self, i: &mut Inner) -> Result<()> {
        if let Some(e) = &i.broken {
            return Err(AppError::new("E2", e.clone()));
        }
        let disk = if self.store.config_path().exists() {
            self.store.read_control().map_err(|e| AppError::new("E2", e))?
        } else {
            i.base.clone()
        };
        let merged = draft::merge(&disk, &i.base, &i.draft);
        self.store
            .save_control(&merged)
            .map_err(|e| AppError::new("F1", e))?;
        i.base = merged.clone();
        i.draft = merged;
        i.seen = Some(self.config_text());
        i.prefs.mix_name = i.mix_name.clone();
        self.save_prefs(i)
    }

    /// Wait for the run to show `c`; start one if none runs.
    fn feed(&self, c: &Control) -> Result<Status> {
        if self.runner.status(&self.store).is_none() {
            return self.runner.start(&self.store).map_err(|e| AppError::new("F2", e));
        }
        let t = Instant::now();
        loop {
            match self.runner.status(&self.store) {
                Some(s) if draft::applied(&s, c) || t.elapsed() > Duration::from_secs(3) => {
                    return Ok(s);
                }
                None if t.elapsed() > Duration::from_secs(3) => {
                    return Err(AppError::new("F2", "micmic stopped"));
                }
                _ => std::thread::sleep(Duration::from_millis(100)),
            }
        }
    }

    /// Callers hear the draft from now on: saved, and micmic started if needed.
    pub fn save(&self) -> Result<State> {
        self.edit(|app, i| {
            app.write_draft(i)?;
            let s = app.feed(&i.base)?;
            if !draft::applied(&s, &i.base) && s.waiting.is_empty() {
                return Err(AppError::new(
                    "F7",
                    "the running micmic has not taken up the settings",
                ));
            }
            Ok(())
        })
    }

    /// Start micmic with the saved settings; the draft stays unsaved.
    pub fn start(&self) -> Result<State> {
        self.edit(|app, i| app.feed(&i.base).map(|_| ()))
    }

    pub fn discard(&self) -> Result<State> {
        self.edit(|_, i| {
            i.draft = i.base.clone();
            i.mix_name = i.prefs.mix_name.clone();
            Ok(())
        })
    }

    /// Name, members, gain and delay of the mixed mic (draft).
    pub fn mix_set(&self, name: &str, mics: &[MixMic]) -> Result<State> {
        self.edit(|_, i| {
            let num = |v: f32, lo: f32, hi: f32| if v.is_finite() { v.clamp(lo, hi) } else { 0.0 };
            for m in mics {
                let k = App::know(i, &m.name)?;
                let cfg = &mut i.draft.mics[k];
                cfg.on = m.in_mix;
                cfg.gain_db = num(m.gain_db, -24.0, 24.0);
                cfg.delay_ms = num(m.delay_ms, 0.0, MAX_DELAY_MS);
            }
            let name: String = name.chars().filter(|c| !c.is_control()).take(80).collect();
            if !name.trim().is_empty() {
                i.mix_name = name.trim().into();
            }
            Ok(())
        })
    }

    /// `code`: a language of `LANGUAGES`, or none to follow the system.
    pub fn set_language(&self, code: Option<&str>) -> Result<State> {
        self.edit(|app, i| {
            if let Some(c) = code
                && !LANGUAGES.iter().any(|l| l.0 == c)
            {
                return Err(AppError::other(format!("no language {c}")));
            }
            i.prefs.language = code.map(Into::into);
            app.save_prefs(i)
        })
    }

    pub fn adaptive_set(&self, on: bool) -> Result<State> {
        self.edit(|app, _| crate::adaptive::set_on(&app.store, on).map_err(AppError::other))
    }

    /// Turn start at login on or off.
    pub fn login_set(&self, on: bool) -> Result<State> {
        self.edit(|app, i| {
            i.login = None;
            app.system
                .set_login(&app.store, on)
                .map_err(|e| AppError::new("F8", e))?;
            if on && let Ok(Login::Broken(why)) = app.system.login() {
                return Err(AppError::new("F9", why));
            }
            Ok(())
        })
    }
}
