//! Printing for the commands whose work the core does: `start`, `stop`, `status`,
//! `check` and `autostart`.

use micmic::autostart::{self, ARGS};
use micmic::check;
use micmic::engine::Res;
use micmic::service::{self, CHANGE_HINT, Status, ago, line, now, status};
use micmic::store::Store;

pub fn start(store: &Store) -> Res<()> {
    autostart::refresh_say(store);
    if let Some(s) = status(store) {
        println!("Already running. {}", line(&s));
        return Ok(());
    }
    let s = service::start(store)?;
    println!("{}", line(&s));
    println!("{CHANGE_HINT}");
    Ok(())
}

pub fn stop(store: &Store) -> Res<()> {
    if service::stop(store)? {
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
pub fn print_status(store: &Store) -> bool {
    autostart::refresh_say(store);
    let login = match autostart::state() {
        Ok(s) => autostart::report(&s, None),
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
        if s.idle {
            println!("  Mic:      closed until an app records ({mode})");
        } else {
            println!("  Mic:      {} ({mode})", s.mic);
        }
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
    if s.waiting.is_empty() && !s.idle {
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

/// `on`: add the login item and make sure micmic runs now; `off`: remove it (a
/// running micmic keeps running); `None`: say whether it is there.
pub fn login(store: &Store, on: Option<bool>) -> Res<()> {
    let exe = std::env::current_exe()?;
    match on {
        None => {
            autostart::refresh_say(store);
            println!(
                "Start at login: {}",
                autostart::report(&autostart::state()?, autostart::installed()?.as_deref())
            );
        }
        Some(true) => {
            autostart::turn_on(store)?;
            match autostart::caveat() {
                Some((why, fix)) => println!("Start at login: entry written, but {why}. To fix: {fix}."),
                None => println!(
                    "Start at login: on. micmic runs `{} {}` when you log in.",
                    exe.display(),
                    ARGS.join(" ")
                ),
            }
            match service::start(store) {
                Ok(s) => println!("{}", service::line(&s)),
                Err(e) => println!("It did not start now: {e}"),
            }
            if cfg!(target_os = "macos") {
                println!("If callers hear nothing, check System Settings > Privacy & Security > Microphone.");
            }
            println!("Turn it off: micmic autostart off");
        }
        Some(false) => {
            println!("Start at login: off.");
            if autostart::turn_off(store)? {
                println!("micmic keeps running until you log out; `micmic stop` stops it now.");
            }
        }
    }
    Ok(())
}

/// Print the report; an error (exit 1) when something fails.
pub fn health(host: &cpal::Host, store: &Store) -> Res<()> {
    let items = check::report(&check::gather(host, store));
    for i in &items {
        println!("{}", i.line());
    }
    if check::passed(&items) {
        Ok(())
    } else {
        Err("the check found problems (see FAIL above)".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
