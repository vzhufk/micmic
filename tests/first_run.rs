//! A fresh install: the built binary against an empty config folder. Nothing here
//! opens a mic (only commands that look).

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("micmic-first-run-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn micmic(config: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_micmic"))
        .args(args)
        .env("XDG_CONFIG_HOME", config)
        .env("APPDATA", config)
        // A debug build then sees a simulated computer with nothing plugged in, not
        // this one's devices and login items.
        .env("MICMIC_SIM", config.join("sim"))
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn text(o: &Output) -> String {
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).into_owned()
}

#[test]
fn a_fresh_install_answers_and_writes_nothing() {
    let dir = scratch("looks");
    let version = text(&micmic(&dir, &["--version"]));
    assert_eq!(version.trim(), concat!("micmic ", env!("CARGO_PKG_VERSION")));
    // Plain `micmic` is the help, and names the desktop app.
    let help = text(&micmic(&dir, &[]));
    assert!(help.contains("desktop app"), "{help}");
    for cmd in ["doctor", "start", "autostart", "virtual-mic", "check"] {
        assert!(help.contains(cmd), "help lists {cmd}");
    }
    assert!(!text(&micmic(&dir, &["show"])).is_empty());
    assert!(text(&micmic(&dir, &["profile", "list"])).contains("Clear for calls"));
    assert_eq!(micmic(&dir, &["status"]).status.code(), Some(3), "not running");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "nothing written");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn check_fails_on_a_fresh_install_and_writes_nothing() {
    let dir = scratch("check");
    let o = micmic(&dir, &["check"]);
    assert_eq!(o.status.code(), Some(1), "not running");
    assert!(String::from_utf8_lossy(&o.stdout).contains("not running"));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "nothing written");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_first_setting_creates_the_config() {
    let dir = scratch("set");
    text(&micmic(&dir, &["set", "hpf_hz=100"]));
    assert!(dir.join("micmic").join("config.json").is_file());
    let _ = std::fs::remove_dir_all(&dir);
}
