//! Every command, end to end: the built binary in a sandbox with a simulated
//! computer (`support`). Debug builds only: a release build has no simulation, so
//! these tests must never run against one.

#![cfg(debug_assertions)]

mod support;

use serde_json::{Value, json};
use std::time::Duration;
use support::*;

#[test]
fn settings_and_profiles_from_the_command_line() {
    let s = Sandbox::new("settings");
    assert!(s.ok(&["options"]).contains("hpf_hz"));
    assert!(s.ok(&["options", "deess"]).contains("deess.on"));
    assert!(
        s.fails(&["options", "nothinglikethis"])
            .contains("no setting matches")
    );
    assert!(s.ok(&["show"]).contains("Mixed mic"));
    assert!(!s.dir().join("config.json").exists(), "looking writes nothing");

    assert!(
        s.ok(&["set", "hpf_hz=100", "macros.presence.gain_db=2"])
            .contains("hpf_hz")
    );
    assert_eq!(s.config()["settings"]["hpf_hz"], 100.0);
    assert!(s.ok(&["set", "hpf_hz=100000"]).contains("kept to its range"));
    assert!(s.fails(&["set", "nope=1"]).contains("unknown setting"));
    assert!(s.fails(&["set", "hpf_hz=loud"]).contains("takes a number"));
    assert!(s.fails(&["set", "mode=auto"]).contains("micmic setup"));
    assert!(s.fails(&["setup", "hpf_hz=80"]).contains("micmic set"));

    s.ok(&[
        "setup",
        &format!("mics={MIC_A},{MIC_B}"),
        "mode=overlay",
        &format!("out={CABLE}"),
    ]);
    let c = s.config();
    assert_eq!(c["mics"].as_array().unwrap().len(), 2);
    assert_eq!((&c["blend"], &c["out"]), (&json!(true), &json!(CABLE)));
    s.ok(&[
        "setup",
        "--mic",
        "mic b",
        "delay_ms=12",
        "gain_db=-3",
        "notches.0.on=on",
    ]);
    assert_eq!(s.config()["mics"][1]["delay_ms"], 12.0);
    assert!(s.ok(&["setup"]).contains("delay 12.0 ms"));
    s.ok(&["setup", "mode=auto", "out=auto"]);
    assert!(s.fails(&["setup", "mics=Nothing"]).contains("no mic matches"));
    assert!(s.fails(&["setup", "out=Nothing"]).contains("no output matches"));
    assert!(
        s.fails(&["set", "--mic", "Nothing", "hpf_hz=90"])
            .contains("Nothing")
    );
    s.ok(&["set", "--mic", "Mic A", "hpf_hz=90"]);
    assert!(s.ok(&["show", "--mic", "Mic A", "--all"]).contains("hpf_hz=90"));

    s.ok(&["mute"]);
    assert_eq!(s.config()["muted"], true);
    s.ok(&["unmute"]);
    assert_eq!(s.config()["muted"], false);
    s.ok(&["bypass"]);
    assert_eq!(s.config()["bypass"], true);
    s.ok(&["bypass", "off"]);
    assert_eq!(s.config()["bypass"], false);

    assert!(s.ok(&["profile", "list"]).contains("Clear for calls"));
    s.ok(&["profile", "use", "clear-for-calls"]);
    assert_eq!(s.config()["profile"], "builtin:clear-for-calls");
    s.ok(&["profile", "use", "Deep voice tamer", "--mic", "Mic A"]);
    assert_eq!(s.config()["mics"][0]["profile"], "builtin:deep-voice-tamer");
    s.ok(&["profile", "use", "none", "--mic", "Mic A"]);
    assert_eq!(s.config()["mics"][0]["voice"], false);
    s.ok(&["profile", "save", "Mine", "--with-setup"]);
    assert!(s.fails(&["profile", "save", "Mine"]).contains("already exists"));
    s.ok(&["profile", "save", "Mine", "--force"]);
    s.ok(&["profile", "rename", "Mine", "My voice"]);
    assert!(s.ok(&["profile", "show", "My voice"]).contains("user:my-voice"));
    let file = s.root.join("shared.json");
    let file = file.to_str().unwrap();
    s.ok(&["profile", "export", "My voice", "--voice-only", "--out", file]);
    assert!(
        !std::fs::read_to_string(file).unwrap().contains(MIC_A),
        "no device names"
    );
    assert!(
        s.fails(&["profile", "export", "My voice", "--out", file])
            .contains("--force")
    );
    assert!(s.ok(&["profile", "export", "My voice"]).contains("\"voice\""));
    s.ok(&["profile", "import", file]);
    assert!(s.ok(&["profile", "list"]).contains("My voice (2)"));
    assert!(s.fails(&["profile", "delete", "My voice"]).contains("--force"));
    s.ok(&["profile", "delete", "My voice", "--force"]);
    assert!(
        s.fails(&["profile", "show", "user:my-voice"])
            .contains("no profile")
    );
    assert!(
        s.fails(&["profile", "delete", "clear-for-calls", "--force"])
            .contains("built-in")
    );
}

#[test]
fn a_broken_config_is_named_and_never_saved_over() {
    let s = Sandbox::new("broken");
    std::fs::create_dir_all(s.dir()).unwrap();
    let path = s.dir().join("config.json");
    std::fs::write(&path, "{oops").unwrap();
    for args in [
        &["set", "hpf_hz=90"][..],
        &["mute"],
        &["profile", "use", "neutral"],
        &["run", "--quiet"],
    ] {
        assert!(s.fails(args).contains("cannot be read"), "{args:?}");
    }
    let check = s.run(&["check"]);
    assert!(text(&check.stdout).contains("FAIL  Settings"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{oops");
}

fn running(st: &Value) -> bool {
    st["output"] == CABLE && st["in_db"].as_f64().is_some_and(|d| d > -60.0)
}

#[test]
fn the_background_run_feeds_the_virtual_mic_and_takes_changes_live() {
    let s = Sandbox::new("background");
    assert_eq!(s.run(&["status"]).status.code(), Some(3));
    assert!(s.ok(&["stop"]).contains("was not running"));

    let started = s.ok(&["start"]);
    assert!(started.contains("Running in the background"), "{started}");
    let st = s.wait_status("sound flows", running);
    assert_eq!(st["background"], true);
    assert!(s.ok(&["start"]).contains("Already running"));
    let status = s.ok(&["status"]);
    for want in [CABLE, "Levels:", "Start at login: off"] {
        assert!(status.contains(want), "{want}\n{status}");
    }
    assert!(
        wait("voice on the cable", || (s.peak_next(CABLE, 300) > 0.05)
            .then_some(()))
        .is_some()
    );

    // A second run for callers is refused; one to headphones runs beside it.
    assert!(s.fails(&["run", "--quiet"]).contains("already running"));
    let mut own = s.command(&["run", "--quiet", "--out", PHONES]).spawn().unwrap();
    let heard = wait("headphones", || (s.played(PHONES).len() > 4800).then_some(()));
    let still = s.status()["pid"] == st["pid"];
    own.kill().unwrap();
    own.wait().unwrap();
    assert!(heard.is_some() && still);

    // Settings changed from another terminal arrive without a restart.
    s.ok(&["profile", "use", "deep-voice-tamer"]);
    s.wait_status("profile", |x| x["profile"] == "builtin:deep-voice-tamer");
    s.ok(&["set", "hpf_hz=120"]);
    s.ok(&["mute"]);
    s.wait_status("muted", |x| x["muted"] == true);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(s.peak_next(CABLE, 500), 0.0, "muted is silent");
    assert!(s.ok(&["status"]).contains("Muted:"));
    s.ok(&["unmute"]);
    s.ok(&["bypass", "on"]);
    s.wait_status("bypass", |x| x["bypass"] == true && x["muted"] == false);
    assert!(s.ok(&["status"]).contains("Bypass:"));
    s.ok(&["bypass", "off"]);
    s.ok(&["set", "--mic", "Mic A", "hpf_hz=90"]);
    s.wait_status("mic layer", |x| {
        x["mic_profiles"].as_array().is_some_and(|a| a.len() == 1)
    });
    s.ok(&["setup", "mode=overlay"]);
    s.wait_status("overlay", |x| x["mic"] == "overlay");
    s.ok(&["setup", &format!("fixed={MIC_B}")]);
    s.wait_status("fixed mic", |x| x["mode"] == "fixed" && x["mic"] == MIC_B);
    assert_eq!(s.status()["pid"], st["pid"], "never restarted");

    // The headphones saved as output are not used by a background run.
    s.ok(&["setup", &format!("out={PHONES}")]);
    std::thread::sleep(Duration::from_millis(800));
    let heard = s.played(PHONES).len();
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(
        s.played(PHONES).len(),
        heard,
        "a background run never plays there"
    );
    assert_eq!(s.wait_status("still the cable", running)["output"], CABLE);
    s.ok(&["setup", "out=auto"]);

    assert!(s.ok(&["stop"]).contains("Stopped."));
    assert_eq!(s.run(&["status"]).status.code(), Some(3));
    assert!(!s.dir().join("status.json").exists() && !s.dir().join("stop").exists());
    let log = s.log();
    assert!(
        log.contains("started in the background") && log.contains("Stopped"),
        "{log}"
    );
}

#[test]
fn unplugging_waiting_and_gaps_show_in_status_and_check() {
    let s = Sandbox::new("devices");
    s.ok(&["start"]);
    s.wait_status("sound flows", running);
    let ok = s.ok(&["check"]);
    for want in [
        "ok    Virtual mic",
        "ok    Mic",
        "note  Login item",
        "ok    Running",
        "Sound gaps",
    ] {
        assert!(ok.contains(want), "{want}\n{ok}");
    }

    // The mics go quiet for a while: gaps are counted and reported.
    std::fs::write(s.sim().join("stall"), "").unwrap();
    s.wait_status("gaps", |x| x["underruns"].as_u64().is_some_and(|n| n > 0));
    std::fs::remove_file(s.sim().join("stall")).unwrap();
    s.wait_status("sound again", running);
    assert!(s.ok(&["status"]).contains("Gaps:"));
    let check = s.ok(&["check"]);
    assert!(check.contains("note  Sound gaps"), "{check}");

    // All mics unplugged, then back.
    s.devices(&[("out", CABLE)]);
    s.wait_status("waiting", |x| {
        x["waiting"].as_str().is_some_and(|w| !w.is_empty())
    });
    assert!(s.ok(&["status"]).contains("Waiting for devices"));
    let o = s.run(&["check"]);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(1), "{out}");
    assert!(
        out.contains("FAIL  Mic") && out.contains("FAIL  Running"),
        "{out}"
    );
    s.devices(ALL);
    s.wait_status("back", running);

    // No virtual cable at all.
    s.devices(&[("in", MIC_A), ("out", PHONES)]);
    s.wait_status("no cable", |x| {
        x["waiting"].as_str().is_some_and(|w| !w.is_empty())
    });
    let out = text(&s.run(&["check"]).stdout);
    if !cfg!(target_os = "linux") {
        assert!(out.contains("FAIL  Virtual mic") && out.contains("Fix:"), "{out}");
    }
}

#[test]
fn a_silent_mic_fails_the_check() {
    let s = Sandbox::new("silent");
    s.hears(MIC_A, &[0.0; 480]);
    s.hears(MIC_B, &[0.0; 480]);
    s.ok(&["start"]);
    s.wait_status("running", |x| x["output"] == CABLE);
    std::thread::sleep(Duration::from_millis(1200));
    let out = text(&s.run(&["check"]).stdout);
    assert!(out.contains("the mic is silent"), "{out}");
}

#[test]
fn run_in_a_script_prints_lines_and_the_doctor_refuses() {
    let s = Sandbox::new("script");
    assert!(s.fails(&["doctor"]).contains("run it in a terminal"));
    assert!(s.fails(&["run", "--mics", "Nothing"]).contains("no mic matches"));
    assert!(
        s.fails(&["run", "--out", "Nothing"])
            .contains("no output matches")
    );
    assert!(
        s.fails(&["virtual-mic"])
            .contains(if cfg!(windows) { "simulated" } else { "for Windows" })
    );
    let out = s.root.join("run.txt");
    let file = std::fs::File::create(&out).unwrap();
    let mut run = s
        .command(&["run", "--mics", "Mic B", "--profile", "neutral", "--muted"])
        .stdout(file)
        .spawn()
        .unwrap();
    let st = s.wait_status("foreground run", |x| x["output"] == CABLE);
    assert_eq!((&st["background"], &st["muted"]), (&json!(false), &json!(true)));
    assert_eq!(st["profile"], "builtin:neutral");
    assert!(
        s.ok(&["stop"]).contains("Stopped"),
        "stop ends a foreground run too"
    );
    assert!(run.wait().unwrap().success());
    let said = std::fs::read_to_string(out).unwrap();
    assert!(said.contains(MIC_B) && said.contains("Stopped"), "{said}");
    assert_eq!(s.config()["mics"][0]["name"], MIC_B);
}

/// The login item of the simulated computer.
fn login_item(s: &Sandbox) -> std::path::PathBuf {
    if cfg!(target_os = "macos") {
        s.sim().join("Library/LaunchAgents/io.github.micmic.plist")
    } else if cfg!(windows) {
        s.sim()
            .join("registry-Software-Microsoft-Windows-CurrentVersion-Run")
    } else {
        s.sim().join("autostart/micmic.desktop")
    }
}

fn read_item(s: &Sandbox) -> String {
    let b = std::fs::read(login_item(s)).unwrap();
    if cfg!(windows) {
        let wide: Vec<u16> = b
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        String::from_utf16_lossy(&wide)
    } else {
        text(&b)
    }
}

fn write_item(s: &Sandbox, t: &str) {
    let b: Vec<u8> = if cfg!(windows) {
        t.encode_utf16().flat_map(u16::to_le_bytes).collect()
    } else {
        t.into()
    };
    std::fs::write(login_item(s), b).unwrap();
}

#[test]
fn start_at_login_on_off_and_what_it_says() {
    let s = Sandbox::new("autostart");
    assert!(s.ok(&["autostart"]).contains("Start at login: off"));
    let on = s.ok(&["autostart", "on"]);
    assert!(
        on.contains("Start at login: on") && on.contains("Running in the background"),
        "{on}"
    );
    let item = read_item(&s);
    let exe = env!("CARGO_BIN_EXE_micmic");
    assert!(item.contains(exe) && item.contains("--background"), "{item}");
    assert!(s.ok(&["autostart"]).contains("on, it starts"));
    assert!(s.ok(&["status"]).contains("Start at login: on"));
    assert!(s.ok(&["check"]).contains("ok    Login item"));

    // An item of an older micmic at this path is brought up to date.
    let older = item.replace("--background", "--quiet");
    write_item(&s, &older);
    assert!(text(&s.run(&["status"]).stdout).contains("Updated the start-at-login item"));
    assert_eq!(read_item(&s), item);

    // One that names a program that is gone will not start, and says so.
    write_item(&s, &item.replace(exe, "/gone/micmic"));
    assert!(s.ok(&["autostart"]).contains("will NOT start"));
    let check = s.run(&["check"]);
    assert_eq!(check.status.code(), Some(1));
    assert!(text(&check.stdout).contains("FAIL  Login item"));
    s.ok(&["autostart", "on"]);
    assert!(s.ok(&["autostart"]).contains("on, it starts"));

    let off = s.ok(&["autostart", "off"]);
    assert!(off.contains("keeps running"), "{off}");
    assert!(!login_item(&s).exists());
    assert!(s.run(&["status"]).status.success(), "off leaves micmic running");
    s.ok(&["stop"]);
    s.ok(&["autostart", "off"]);
    if cfg!(target_os = "macos") {
        let calls = std::fs::read_to_string(s.sim().join("system.log")).unwrap();
        assert!(calls.contains("launchctl bootstrap gui/"), "{calls}");
        assert!(calls.contains("launchctl bootout gui/"), "{calls}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_login_item_switched_off_by_the_desktop_is_reported() {
    let s = Sandbox::new("hidden");
    s.ok(&["autostart", "on"]);
    write_item(&s, &format!("{}Hidden=true\n", read_item(&s)));
    assert!(s.ok(&["autostart"]).contains("switched off"));
}

#[cfg(windows)]
#[test]
fn a_login_item_switched_off_in_task_manager_is_reported_and_switched_on_again() {
    let s = Sandbox::new("approved");
    s.ok(&["autostart", "on"]);
    let approved = s
        .sim()
        .join("registry-Software-Microsoft-Windows-CurrentVersion-Explorer-StartupApproved-Run");
    std::fs::write(&approved, [3u8, 0, 0, 0]).unwrap();
    assert!(s.ok(&["autostart"]).contains("switched off"));
    s.ok(&["autostart", "on"]);
    assert!(!approved.exists());
}

#[test]
fn adaptive_learns_from_the_background_run_and_applies_only_when_told() {
    let mut s = Sandbox::new("adaptive");
    // Its windows are 30 s of audio: run the clock faster.
    s.speed = 8;
    let st = |s: &Sandbox| s.ok(&["adaptive", "status"]);
    assert!(st(&s).contains("Adaptive: off"));
    assert!(s.fails(&["adaptive", "accept"]).contains("nothing to accept"));
    s.devices(&[("in", MIC_A), ("out", CABLE)]);
    assert!(s.ok(&["adaptive", "on"]).contains("no audio is written"));
    assert!(st(&s).contains("only while micmic runs"));
    let learned = |s: &Sandbox| s.json("adaptive/learned.json");
    // Nothing is learned while muted: several windows go by.
    s.ok(&["mute"]);
    s.ok(&["start"]);
    std::thread::sleep(Duration::from_secs(10));
    assert!(learned(&s).is_null(), "learned while muted");
    s.ok(&["unmute"]);
    wait_long("first window", || {
        learned(&s)["mics"][0]["days"][0]["secs"].as_f64()
    });
    assert!(st(&s).contains("Still listening"));

    // Stand in for the days of talking a suggestion needs.
    let mut all = learned(&s);
    all["mics"][0]["days"][0]["secs"] = json!(600.0);
    std::fs::write(s.dir().join("adaptive/learned.json"), all.to_string()).unwrap();
    wait_long("a suggestion", || {
        s.dir().join("profiles/adaptive.json").is_file().then_some(())
    });
    assert!(st(&s).contains("saved as profile \"Adaptive\""), "{}", st(&s));
    assert_eq!(s.config()["profile"], "", "nothing applied unasked");
    assert!(s.ok(&["profile", "list"]).contains("Adaptive"));

    let said = s.ok(&["adaptive", "accept"]);
    assert!(said.contains("Applied the suggestion for Sim Mic A"), "{said}");
    assert_eq!(s.config()["profile"], "user:adaptive");
    s.wait_status("uses it", |x| x["profile_name"] == "Adaptive");
    s.ok(&["doctor", "--undo"]);
    assert_eq!(s.config()["profile"], "");

    s.ok(&["adaptive", "use", "always"]);
    assert_eq!(s.config()["profile"], "user:adaptive", "applied at once");
    assert!(st(&s).contains("always"));
    s.ok(&["adaptive", "use", "suggest"]);
    assert!(st(&s).contains("suggest: nothing changes"));
    s.ok(&["adaptive", "off"]);
    assert!(st(&s).contains("Adaptive: off"));
    s.ok(&["adaptive", "reset"]);
    assert!(learned(&s)["mics"][0]["days"].as_array().unwrap().is_empty());

    // Only numbers are kept: nothing in the folder holds audio.
    let size = std::fs::metadata(s.dir().join("adaptive/learned.json"))
        .unwrap()
        .len();
    assert!(size < 4096, "{size}");
    assert!(!s.dir().join("doctor/raw.wav").exists());
}

/// A wait for what takes audio time, not just a reaction.
fn wait_long<T>(what: &str, mut got: impl FnMut() -> Option<T>) -> T {
    for _ in 0..8 {
        if let Some(v) = wait(what, &mut got) {
            return v;
        }
    }
    panic!("{what} did not happen");
}

#[test]
fn check_right_after_start_waits_for_the_first_sound() {
    let s = Sandbox::new("early");
    s.ok(&["start"]);
    let out = s.ok(&["check"]);
    assert!(out.contains("ok    Running"), "{out}");
}

#[test]
fn mics_open_only_while_an_app_records() {
    let s = Sandbox::new("demand");
    let idle = s.sim().join("idle");
    std::fs::write(&idle, "").unwrap();
    s.ok(&["start"]);
    s.wait_status("idle", |v| v["idle"] == true && v["mic"] == "");
    assert!(s.ok(&["check"]).contains("ok    Running"));
    assert!(s.played(CABLE).is_empty());

    std::fs::remove_file(&idle).unwrap();
    s.wait_status("open", |v| v["idle"] == false && v["mic"] != "");

    std::fs::write(&idle, "").unwrap();
    s.wait_status("closed again", |v| v["idle"] == true);
}

#[test]
fn settings_of_the_old_name_move_to_the_new_folder() {
    let s = Sandbox::new("oldname");
    let old = s.root.join("config").join("micboost");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join("config.json"), r#"{"muted":true}"#).unwrap();
    assert!(s.ok(&["show"]).contains("(muted)"));
    assert!(!old.exists() && s.dir().join("config.json").is_file());
}
