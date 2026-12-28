//! `micmic check`: is everything in place? One line per thing, each with its fix.
//! Read-only: lists devices, reads config.json, the login item and status.json;
//! opens no mic and changes nothing.

use crate::autostart::Login;
use crate::devices::{self, is_cable, is_virtual};
use crate::engine::{Control, Res};
use crate::service::{self, Status};
use crate::store::Store;

/// How long after its start a silent mic is not yet held against a run, in seconds.
const SETTLE_S: u64 = 3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Level {
    Ok,
    /// Worth knowing; does not fail the check.
    Note,
    Fail,
}

#[derive(Debug)]
pub struct Item {
    pub level: Level,
    pub what: &'static str,
    pub detail: String,
    pub fix: String,
}

impl Item {
    pub fn line(&self) -> String {
        let tag = match self.level {
            Level::Ok => "ok  ",
            Level::Note => "note",
            Level::Fail => "FAIL",
        };
        let mut s = format!("{tag}  {:<13} {}", self.what, self.detail);
        if !self.fix.is_empty() {
            s += &format!("  Fix: {}", self.fix);
        }
        s
    }
}

/// What the check looks at.
pub struct Facts {
    pub control: Result<Control, String>,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    /// Every device name, virtual ones too (for `devices::call_mic`).
    pub names: Vec<String>,
    /// Linux: `pactl` answers (micmic makes its virtual mic with it).
    pub pactl: bool,
    pub login: Result<Login, String>,
    pub status: Option<Status>,
}

/// Linux: does `pactl` reach a sound server? False elsewhere.
pub fn pactl_works() -> bool {
    cfg!(target_os = "linux")
        && crate::simulated().is_none()
        && std::process::Command::new("pactl")
            .arg("info")
            .output()
            .is_ok_and(|o| o.status.success())
}

pub fn gather(host: &cpal::Host, store: &Store) -> Facts {
    Facts {
        control: store.read_control(),
        inputs: crate::supervisor::real_inputs(host),
        outputs: devices::outputs(host).into_iter().map(|(n, _)| n).collect(),
        names: devices::names(host),
        pactl: pactl_works(),
        login: crate::autostart::state().map_err(|e| e.to_string()),
        status: settled(store),
    }
}

/// The running micmic's status. A run that has just started writes its first one
/// before any sound has arrived, so give it `SETTLE_S` before calling its mic silent.
fn settled(store: &Store) -> Option<Status> {
    loop {
        let s = service::status(store)?;
        let early =
            s.waiting.is_empty() && s.in_db <= -99.0 && service::now().saturating_sub(s.started) < SETTLE_S;
        if !early {
            return Some(s);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// Is there a virtual mic to write to (or, on Linux, the means to make one)?
pub fn driver_ok(outputs: &[String], pactl: bool) -> bool {
    pactl || outputs.iter().any(|n| is_cable(n))
}

/// The one line that gets a virtual mic.
pub fn driver_fix() -> &'static str {
    if cfg!(target_os = "macos") {
        "brew install --cask blackhole-2ch"
    } else if cfg!(windows) {
        "install VB-Cable from vb-audio.com/Cable, restart, then `micmic virtual-mic`"
    } else {
        "sudo apt install pulseaudio-utils (or your distro's package with pactl)"
    }
}

/// Is `output` (of a running micmic) one callers get? On Linux the automatic output
/// is the sound server, which routes to the MicMic micmic made.
pub fn reaches_callers(output: &str, saved: &str) -> bool {
    !output.is_empty() && (is_cable(output) || (cfg!(target_os = "linux") && saved.is_empty()))
}

pub fn report(f: &Facts) -> Vec<Item> {
    use Level::{Fail, Note, Ok as Good};
    let item = |level, what, detail: String, fix: &str| Item {
        level,
        what,
        detail,
        fix: fix.to_string(),
    };
    let mut v = Vec::new();

    // The mic to pick: for the output in use, else the saved one, else the automatic one.
    let outs: Vec<(String, ())> = f.outputs.iter().map(|n| (n.clone(), ())).collect();
    let there = |want: &str| f.outputs.iter().find(|n| *n == want && is_cable(n));
    let cable = f
        .status
        .as_ref()
        .and_then(|s| there(&s.output))
        .or_else(|| f.control.as_ref().ok().and_then(|c| there(&c.out)))
        .or_else(|| devices::auto_output(&outs).map(|o| &o.0));
    v.push(if driver_ok(&f.outputs, f.pactl) {
        let d = cable.map_or("MicMic, made by micmic with pactl".into(), |n| {
            devices::call_mic(n, &f.names)
        });
        item(Good, "Virtual mic", d, "")
    } else {
        item(Fail, "Virtual mic", "no driver found".into(), driver_fix())
    });

    let saved = f.control.clone().unwrap_or_default();
    if let Err(e) = &f.control {
        v.push(item(Fail, "Settings", e.clone(), "fix or delete config.json"));
    }

    let real: Vec<&String> = f.inputs.iter().filter(|n| !is_virtual(n)).collect();
    let wanted: Vec<&str> = if !saved.auto && !saved.blend {
        saved.mics.get(saved.fixed).into_iter().collect::<Vec<_>>()
    } else {
        saved.mics.iter().collect()
    }
    .into_iter()
    .map(|m| m.name.as_str())
    .collect();
    let missing: Vec<&str> = wanted
        .iter()
        .copied()
        .filter(|w| !f.inputs.iter().any(|n| n == w))
        .collect();
    v.push(if real.is_empty() {
        item(Fail, "Mic", "no mic connected".into(), "plug one in")
    } else if missing.is_empty() {
        item(Good, "Mic", format!("{} connected", real.len()), "")
    } else {
        item(
            if missing.len() == wanted.len() { Fail } else { Note },
            "Mic",
            format!("not connected: {}", missing.join(", ")),
            "plug it in, or pick another in `micmic`",
        )
    });

    v.push(match &f.login {
        Ok(Login::On) => login_on(crate::autostart::caveat()),
        Ok(Login::Off) => item(
            Note,
            "Login item",
            "does not start at login".into(),
            "micmic autostart on",
        ),
        Ok(Login::Broken(why)) => item(
            Fail,
            "Login item",
            format!("will NOT start: {why}"),
            "micmic autostart on",
        ),
        Err(e) => item(Fail, "Login item", format!("unreadable: {e}"), ""),
    });

    let Some(s) = &f.status else {
        v.push(item(Fail, "Running", "not running".into(), "micmic start"));
        return v;
    };
    v.push(if !s.waiting.is_empty() {
        item(
            Fail,
            "Running",
            format!("waiting for devices: {}", s.waiting),
            "plug the device in, or pick another in `micmic`",
        )
    } else if !reaches_callers(&s.output, &saved.out) {
        item(
            Fail,
            "Running",
            format!("plays to {}, which callers do not get", s.output),
            "micmic setup out=auto",
        )
    } else if s.muted {
        item(Note, "Running", "muted".into(), "micmic unmute")
    } else if s.in_db <= -99.0 {
        item(
            Fail,
            "Running",
            "the mic is silent".into(),
            "unmute it, or allow the microphone in the system's privacy settings",
        )
    } else {
        let call = s.call_mic();
        item(Good, "Running", format!("pick \"{call}\" in your call app"), "")
    });

    v.push(if s.underruns == 0 && s.skips == 0 {
        item(Good, "Sound gaps", "none".into(), "")
    } else {
        item(
            Note,
            "Sound gaps",
            format!("gaps: {}, skips: {} since start", s.underruns, s.skips),
            "if you hear them, close heavy apps, then `micmic stop` and `micmic start`",
        )
    });
    v
}

/// The login item is in place; `caveat`: this desktop may not run it.
fn login_on(caveat: Option<(String, String)>) -> Item {
    let (level, detail, fix) = match caveat {
        Some((why, fix)) => (Level::Note, why, fix),
        None => (Level::Ok, "starts at login".into(), String::new()),
    };
    Item {
        level,
        what: "Login item",
        detail,
        fix,
    }
}

pub fn passed(items: &[Item]) -> bool {
    items.iter().all(|i| i.level != Level::Fail)
}

/// The command: print the report; an error (exit 1) when something fails.
pub fn cmd(host: &cpal::Host, store: &Store) -> Res<()> {
    let items = report(&gather(host, store));
    for i in &items {
        println!("{}", i.line());
    }
    if passed(&items) {
        Ok(())
    } else {
        Err("the check found problems (see FAIL above)".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::MicCfg;

    fn healthy() -> Facts {
        Facts {
            control: Ok(Control::default()),
            inputs: vec!["USB Mic".into()],
            outputs: vec!["BlackHole 2ch".into()],
            names: vec!["BlackHole 2ch".into()],
            pactl: false,
            login: Ok(Login::On),
            status: Some(Status {
                pid: 1,
                output: "BlackHole 2ch".into(),
                in_db: -40.0,
                ..Default::default()
            }),
        }
    }

    fn level(f: &Facts, what: &str) -> Level {
        report(f).iter().find(|i| i.what == what).unwrap().level
    }

    #[test]
    fn all_in_place_passes() {
        let items = report(&healthy());
        assert!(passed(&items), "{items:?}");
        assert!(items.iter().all(|i| i.level == Level::Ok && i.fix.is_empty()));
        assert!(items[0].line().starts_with("ok    Virtual mic"));
    }

    #[test]
    fn each_problem_fails_with_a_fix() {
        let mut f = healthy();
        f.outputs.clear();
        f.inputs.clear();
        f.login = Ok(Login::Broken("moved".into()));
        f.status = None;
        let items = report(&f);
        assert!(!passed(&items));
        for i in &items {
            assert_eq!(i.level, Level::Fail, "{i:?}");
            assert!(i.line().contains("  Fix: "), "{}", i.line());
        }

        let mut f = healthy();
        f.control = Ok(Control {
            auto: false,
            mics: vec![MicCfg {
                name: "Gone Mic".into(),
                ..Default::default()
            }],
            ..Default::default()
        });
        assert_eq!(level(&f, "Mic"), Level::Fail);

        let mut f = healthy();
        f.status.as_mut().unwrap().in_db = -120.0;
        assert_eq!(level(&f, "Running"), Level::Fail);
        f.status.as_mut().unwrap().waiting = "no mic".into();
        assert_eq!(level(&f, "Running"), Level::Fail);
        f.control = Err("broken".into());
        assert_eq!(level(&f, "Settings"), Level::Fail);
    }

    #[test]
    fn choices_and_gaps_are_notes_only() {
        let mut f = healthy();
        f.login = Ok(Login::Off);
        let s = f.status.as_mut().unwrap();
        (s.underruns, s.skips) = (2, 1);
        assert_eq!(level(&f, "Login item"), Level::Note);
        assert_eq!(level(&f, "Sound gaps"), Level::Note);
        assert!(passed(&report(&f)));
    }

    #[test]
    fn a_login_item_nothing_may_run_is_not_called_ok() {
        let i = login_on(Some(("may not start".into(), "add a line".into())));
        assert_eq!(i.level, Level::Note);
        assert!(!i.detail.contains("starts at login") && i.line().contains("Fix: add a line"));
        assert_eq!(login_on(None).level, Level::Ok);
    }

    #[test]
    fn the_mic_in_use_is_named_and_by_the_name_to_pick() {
        let mic = |f: &Facts| report(f)[0].detail.clone();
        let strings = |n: &[&str]| n.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let status = |output: &str, call: &str| {
            Some(Status {
                output: output.into(),
                call: call.into(),
                ..Default::default()
            })
        };
        let mut f = Facts {
            control: Ok(Control::default()),
            inputs: Vec::new(),
            outputs: strings(&["BlackHole 2ch", "MicMic Virtual Device"]),
            names: strings(&["BlackHole 2ch", "MicMic Virtual Device"]),
            pactl: false,
            login: Ok(Login::Off),
            status: None,
        };
        assert_eq!(mic(&f), "MicMic Virtual Device", "automatic");
        // Not the first cable listed: the one micmic plays to.
        f.outputs = strings(&["BlackHole 2ch", "CABLE Input (VB-Audio Virtual Cable)"]);
        f.names = f.outputs.clone();
        f.names.push("MicMic (VB-Audio Virtual Cable)".into());
        f.status = status("CABLE Input (VB-Audio Virtual Cable)", "");
        assert_eq!(mic(&f), "MicMic (VB-Audio Virtual Cable)");
    }
}
