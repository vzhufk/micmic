//! The supervisor: opens the chosen devices, keeps them open, follows config.json,
//! writes the heartbeat and stops when asked. It prints only through `service::say`.

use crate::demand;
use crate::devices::{self, find, inputs, is_virtual, outputs};
use crate::engine::{self, Control, MAX_MICS, MicCfg, MicDev, Res, Running, Shared};
use crate::linux_mic;
use crate::service::{self, Live};
use crate::store::Store;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

/// Linux: MicMic was made at start (`linux_mic`), so "auto" plays to the sound server.
pub static LINUX_MICMIC: AtomicBool = AtomicBool::new(false);

/// What `supervise` leaves to its caller: showing things and putting the terminal back.
pub struct Hooks {
    /// Called every half second while the streams run (the live meter line).
    pub meter: Option<fn(&Shared)>,
    /// Called before the process exits on `micmic stop`.
    pub on_exit: fn(),
}

/// Every input that is not a virtual cable, up to `MAX_MICS`.
pub fn real_inputs(host: &cpal::Host) -> Vec<String> {
    inputs(host)
        .into_iter()
        .map(|(n, _)| n)
        .filter(|n| !is_virtual(n))
        .take(MAX_MICS)
        .collect()
}

/// The mics named, in that order, keeping the settings of those already set up.
pub fn reselect(old: &[MicCfg], names: &[String]) -> Vec<MicCfg> {
    names
        .iter()
        .take(MAX_MICS)
        .map(|n| {
            old.iter()
                .find(|m| &m.name == n)
                .cloned()
                .unwrap_or_else(|| MicCfg {
                    name: n.clone(),
                    ..Default::default()
                })
        })
        .collect()
}

pub fn mtime(store: &Store) -> Option<SystemTime> {
    std::fs::metadata(store.config_path())
        .and_then(|m| m.modified())
        .ok()
}

/// Opens the selected devices and keeps them open: picks up changes to config.json
/// (from `micmic set` and friends), rebuilds when the device selection changes or a
/// stream fails (device unplugged), and retries every few seconds while nothing opens.
/// `live`: what the keys change outside config.json (an output for this run only,
/// requests to reopen the devices). Writes the heartbeat (`service::Heartbeat`) and
/// exits with 0 when `micmic stop` asks. Only one micmic feeds the virtual mic: while
/// another one does (`service::held_off`), this one opens nothing and says why.
pub fn supervise(
    host: &cpal::Host,
    shared: &Arc<Shared>,
    store: &Store,
    live: &Live,
    hooks: Hooks,
    background: bool,
) -> ! {
    let mut last_msg = String::new();
    let mut say = |msg: String| {
        if msg != last_msg {
            service::say(&msg);
            last_msg = msg;
        }
    };
    let mut seen = mtime(store);
    let mut beat = service::Heartbeat::new(store, background);
    let me = std::process::id();
    // Would this run feed the call apps (its output is the virtual mic)?
    let wants = || service::feeds_callers(&shared.control().out, live.monitor().is_some());
    // Why it must not now: another micmic feeds them (checked every tick).
    let held = || service::held_off(service::status(store).as_ref(), service::now(), me, wants());
    // A background run opens the mics only while a call app records (`demand`).
    let mut gate = demand::Gate::default();
    let mut idle_now = |feeds: bool| background && feeds && gate.idle(demand::listening(), Instant::now());
    loop {
        let why = held();
        // No mic was there when the run began (at login, devices can be late).
        let mut c = shared.control();
        if c.mics.is_empty() && settle_mics(&mut c, &real_inputs(host)) {
            shared.set_control(c);
        }
        // Selected mics not connected when the devices were opened.
        let mut missing = 0;
        let idle = idle_now(wants() && why.is_none());
        let (running, out_name, waiting) = match &why {
            Some(why) => {
                say(format!("Not feeding callers: {why}"));
                (None, String::new(), why.clone())
            }
            None if idle => match pick(host, shared) {
                Ok(p) => {
                    say("Mics closed until an app records from the virtual mic.".into());
                    missing = p.missing.len();
                    (None, p.out_name, String::new())
                }
                Err(e) => {
                    say(format!("waiting for devices: {e}"));
                    (None, String::new(), e.to_string())
                }
            },
            None => match open(host, shared) {
                Ok((run, out_name, msg)) => {
                    say(msg);
                    missing = mic_devs(host, &shared.control()).1.len();
                    (Some(run), out_name, String::new())
                }
                Err(e) => {
                    say(format!("waiting for devices: {e}"));
                    (None, String::new(), e.to_string())
                }
            },
        };
        beat.call = if out_name.is_empty() {
            String::new()
        } else {
            devices::call_mic(&out_name, &devices::names(host))
        };
        beat.idle = idle && waiting.is_empty();
        beat.beat(store, shared, &out_name, &waiting, wants() && why.is_none(), true);
        let mut waited = 0;
        loop {
            std::thread::sleep(Duration::from_millis(250));
            waited += 1;
            let why_now = held();
            let feeds = wants() && why_now.is_none();
            if beat.stop_asked(store, feeds) {
                drop(running);
                service::quit(store);
                (hooks.on_exit)();
                service::say("Stopped (`micmic stop`).");
                std::process::exit(0);
            }
            // Another micmic began feeding callers, or the one that did is gone.
            if why_now.is_some() != why.is_some() || idle_now(feeds) != idle {
                break;
            }
            beat.beat(store, shared, &out_name, &waiting, feeds, false);
            if let Some(meter) = hooks.meter
                && running.is_some()
                && waited % 2 == 0
            {
                meter(shared);
            }
            let now = mtime(store);
            let asked = live.reopen.swap(false, Ordering::Relaxed);
            if now != seen || asked {
                seen = now;
                if reload(shared, store, live.monitor().as_deref(), background) {
                    break;
                }
            }
            // A mic that shows up late (USB or Bluetooth after login) joins.
            let joined =
                missing > 0 && waited % 20 == 0 && mic_devs(host, &shared.control()).1.len() < missing;
            if joined || shared.stream_failed.load(Ordering::Relaxed) || (running.is_none() && waited >= 12) {
                break;
            }
        }
        drop(running);
    }
}

/// Take in a changed config.json. Returns true when the devices must be reopened.
/// `background`: never to a real output (`service::background_out`). A file that
/// cannot be read is said once and the settings in use are kept.
fn reload(shared: &Shared, store: &Store, monitor: Option<&str>, background: bool) -> bool {
    let mut new = match store.read_control() {
        Ok(c) => c,
        Err(e) => {
            service::say(&format!("{e} Keeping the settings in use."));
            return false;
        }
    };
    if background && service::background_out(&new.out).is_some() {
        new.out.clear();
    }
    if let Some(m) = monitor {
        new.out = m.to_string();
    }
    let old = shared.control();
    let devices = new.out != old.out
        || new
            .mics
            .iter()
            .map(|m| &m.name)
            .ne(old.mics.iter().map(|m| &m.name));
    shared.playback.store(!new.muted, Ordering::Relaxed);
    shared.set_control(new);
    devices
}

/// Old configs kept mics by position, without names: name them after the connected
/// mics in order. With none chosen, choose every real mic (what `run` uses then).
/// True when anything changed.
pub fn settle_mics(c: &mut engine::Control, real: &[String]) -> bool {
    let before = c.mics.clone();
    name_old_mics(&mut c.mics, real);
    if c.mics.is_empty() {
        c.mics = reselect(&[], real);
    }
    c.mics != before
}

/// Configs from v0.1 stored per-mic settings by position without names. Give them
/// the names of the mics v0.1 would have opened, and drop any left over.
pub fn name_old_mics(mics: &mut Vec<MicCfg>, names: &[String]) {
    if mics.iter().all(|m| !m.name.is_empty()) {
        return;
    }
    for (m, n) in mics.iter_mut().zip(names) {
        if m.name.is_empty() {
            m.name = n.clone();
        }
    }
    mics.retain(|m| !m.name.is_empty());
}

/// The mics of `c` that are connected, as `MicDev`s, and the names of those that are not.
pub fn mic_devs(host: &cpal::Host, c: &engine::Control) -> (Vec<MicDev>, Vec<String>) {
    let ins = inputs(host);
    let mut chosen = Vec::new();
    let mut missing = Vec::new();
    for (i, m) in c.mics.iter().enumerate().take(MAX_MICS) {
        match find(&ins, &m.name) {
            Some((_, d)) => chosen.push(MicDev {
                cfg: i,
                name: m.name.clone(),
                dev: d.clone(),
            }),
            None => missing.push(m.name.clone()),
        }
    }
    (chosen, missing)
}

/// The devices `open` would use.
struct Picked {
    chosen: Vec<MicDev>,
    missing: Vec<String>,
    out_name: String,
    out_dev: cpal::Device,
}

fn pick(host: &cpal::Host, shared: &Shared) -> Res<Picked> {
    let c = shared.control();
    let (chosen, missing) = mic_devs(host, &c);
    if chosen.is_empty() {
        return Err(if c.mics.is_empty() {
            "no mic selected".into()
        } else {
            "none of the selected mics is connected".into()
        });
    }
    let outs = outputs(host);
    let (out_name, out_dev) = if c.out.is_empty() {
        devices::auto_output(&outs)
            .or_else(|| {
                LINUX_MICMIC
                    .load(Ordering::Relaxed)
                    .then(|| linux_mic::output(&outs))
                    .flatten()
            })
            .ok_or("no virtual mic found. Install BlackHole 2ch (Mac) or VB-Cable (Windows), or pass --out")?
    } else {
        find(&outs, &c.out).ok_or_else(|| format!("output {:?} not found", c.out))?
    };
    Ok(Picked {
        chosen,
        missing,
        out_name: out_name.clone(),
        out_dev: out_dev.clone(),
    })
}
/// Open the devices: the streams, the output's name and what to say about them.
fn open(host: &cpal::Host, shared: &Arc<Shared>) -> Res<(Running, String, String)> {
    let Picked {
        chosen,
        missing,
        out_name,
        out_dev,
    } = pick(host, shared)?;
    let c = shared.control();
    let run = engine::start(shared, chosen, out_dev)?;
    let to = if devices::is_cable(&out_name) {
        let call = devices::call_mic(&out_name, &devices::names(host));
        format!("{call} (pick it as the microphone in call apps)")
    } else {
        out_name.clone()
    };
    let mut msg = format!(
        "Mics: {}\nOutput: {to}",
        c.mics
            .iter()
            .filter(|m| !missing.contains(&m.name))
            .map(|m| m.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    );
    if !missing.is_empty() {
        msg += &format!("\nNot found: {}", missing.join(", "));
    }
    Ok((run, out_name, msg))
}

/// `run --background` for any program built on this library (the desktop app is
/// what `service::start` and the login item run when it started them): feed the
/// virtual mic with the saved setup until `micmic stop`. Never returns.
pub fn run_background() -> ! {
    let store = Store::default_location();
    service::log_to_file(&store);
    #[cfg(target_os = "macos")]
    if let Err(e) = crate::mac_mic::ensure(false) {
        service::note(&e);
    }
    let host = devices::host();
    let mut control = store.read_control().unwrap_or_else(|e| {
        service::note(&e);
        Control::default()
    });
    settle_mics(&mut control, &real_inputs(&host));
    control.fixed = control.fixed.min(control.mics.len().saturating_sub(1));
    let me = std::process::id();
    if let Err(e) = service::may_run(service::status(&store).as_ref(), service::now(), me, true) {
        // Nothing to do; exit 0 so start at login does not try again.
        service::note(&e);
        std::process::exit(0);
    }
    if let Err(e) = store.save_control(&control) {
        service::note(&e);
    }
    if let Some(why) = service::background_out(&control.out) {
        service::note(&why);
        control.out.clear();
    }
    #[cfg(target_os = "linux")]
    if control.out.is_empty() {
        match crate::linux_mic::ensure() {
            Ok(()) => LINUX_MICMIC.store(true, Ordering::Relaxed),
            Err(e) => service::note(&e),
        }
    }
    let playing = !control.muted;
    let shared = Shared::new(control, playing);
    crate::adaptive::spawn(store.clone(), shared.clone());
    let hooks = Hooks {
        meter: None,
        on_exit: || {},
    };
    supervise(&host, &shared, &store, &Arc::new(Live::default()), hooks, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reselect_keeps_known_mics_and_adds_new_ones() {
        let old = vec![
            MicCfg {
                name: "A".into(),
                gain_db: -3.0,
                ..Default::default()
            },
            MicCfg {
                name: "B".into(),
                ..Default::default()
            },
        ];
        let new = reselect(&old, &["C".into(), "A".into()]);
        assert_eq!(new.len(), 2);
        assert_eq!(new[0].name, "C");
        assert_eq!(new[0].gain_db, 0.0);
        assert_eq!(new[1].name, "A");
        assert_eq!(new[1].gain_db, -3.0);
    }

    #[test]
    fn old_nameless_mics_get_names_and_none_means_all() {
        let real: Vec<String> = vec!["A".into(), "B".into()];
        // An early config: mics by position, without names.
        let mut c: engine::Control =
            serde_json::from_str(r#"{"mics":[{"on":true,"gain_db":-4},{"on":false}]}"#).unwrap();
        assert!(settle_mics(&mut c, &real));
        assert_eq!(c.mics[0].name, "A");
        assert_eq!(c.mics[0].gain_db, -4.0, "old settings are kept");
        assert_eq!(c.mics[1].name, "B");
        assert!(!settle_mics(&mut c, &real), "nothing more to do");
        let mut none = engine::Control::default();
        assert!(settle_mics(&mut none, &real));
        assert_eq!(none.mics.len(), 2);
    }
}
