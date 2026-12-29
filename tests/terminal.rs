//! What needs a terminal: the keys of `micmic run` and the doctor, driven through a
//! pseudo-terminal in a sandbox with a simulated computer (`support`). Each ends by
//! checking the terminal was given back.

#![cfg(all(debug_assertions, unix))]

mod support;

use support::pty::*;
use support::*;

#[test]
fn run_keys_change_what_callers_get() {
    let s = Sandbox::new("keys");
    let mut t = Term::start(&s, &["run"]);
    t.expect("q quit");
    t.send("n");
    t.expect("Profile 1/");
    s.wait_status("profile", |x| x["profile"] != "");
    t.send("p");
    t.send("2");
    t.expect("Profile 2/");
    t.send(" ");
    t.expect("Bypass on");
    s.wait_status("bypass", |x| x["bypass"] == true);
    t.send(" ");
    t.send("0");
    t.expect("Back to how it was.");
    t.send("i");
    t.expect("Mic: Sim Mic A");
    t.send("o");
    t.expect("for this run only");
    assert!(wait("sound", || (!s.played(PHONES).is_empty()).then_some(())).is_some());
    t.send("o");
    t.expect("Callers hear you.");
    t.send("q");
    t.ends_restored();
    assert!(s.status().is_null());
}

#[test]
fn stop_from_elsewhere_gives_the_terminal_back() {
    let s = Sandbox::new("keysstop");
    let t = Term::start(&s, &["run"]);
    t.expect("q quit");
    s.wait_status("up", |x| x["output"] == CABLE);
    s.ok(&["stop"]);
    t.ends_restored();
}

#[test]
fn quiet_run_takes_keys_line_by_line() {
    let s = Sandbox::new("quiet");
    let mut t = Term::start(&s, &["run", "--quiet"]);
    t.expect("q quit");
    t.expect("Output: BlackHole Sim");
    t.send("n");
    t.expect("Profile 1/");
    t.send("b");
    t.expect("Bypass on");
    t.send("q");
    t.ends_restored();
    assert!(s.status().is_null());

    let mut t = Term::start(&s, &["run", "--quiet"]);
    t.expect("q quit");
    t.send(CTRL_C);
    t.ends_restored();
}

#[test]
fn the_doctor_records_proposes_listens_applies_and_undoes() {
    let mut s = Sandbox::new("doctor");
    s.speed = 4;
    s.ok(&["set", "hpf_hz=20"]);
    let before = s.config()["settings"].clone();
    let line: Vec<f32> = [room(0.3), voice(4.0), room(30.0)].concat();
    let mut t = Term::start(&s, &["doctor", "--phones", PHONES]);
    t.expect("Which mic do you want to tune?");
    t.send("3\r");
    t.expect("Level check");
    t.expect("good");
    t.send(" ");
    t.expect("First the room");
    s.hears(MIC_A, &room(8.0));
    s.hears(MIC_B, &room(8.0));
    t.send(" ");
    t.expect("room recorded");
    s.hears(MIC_A, &line);
    s.hears(MIC_B, &line);
    for n in 1..=5 {
        t.expect(&format!("Line {n} of 5"));
        t.send(" ");
        t.expect_nth("of talking, level", n);
    }
    let shows = |a: &str, b: &str| {
        for _ in 0..8 {
            let found = wait("either", || {
                let x = t.screen();
                (x.contains(a) || x.contains(b)).then_some(x)
            });
            if let Some(x) = found {
                return x;
            }
        }
        panic!("neither {a:?} nor {b:?}:\n{}", t.screen());
    };
    if shows("d details", "A few more sounds").contains("A few more sounds") {
        t.send("s");
    }
    t.expect_nth("d details", 1);
    t.expect("Proposal");
    for f in [
        "doctor/raw.wav",
        "doctor/now.wav",
        "doctor/prompt.txt",
        "doctor/ranking.json",
    ] {
        assert!(s.dir().join(f).is_file(), "{f}");
    }
    t.send("d");
    t.send("p");
    t.expect("AI prompt in");
    let heard = s.played(PHONES).len();
    t.send("l");
    assert!(
        wait("playback", || (s.played(PHONES).len() > heard + 9600)
            .then_some(()))
        .is_some()
    );
    t.send(ESC);
    assert!(s.played(CABLE).is_empty(), "never to the virtual mic");
    assert!(
        t.raw().contains("a apply"),
        "nothing proposed for a flat test voice:\n{}",
        t.screen()
    );
    t.send("a");
    t.expect("Applied to");
    t.ends_restored();
    assert_ne!(s.config()["settings"], before);
    assert!(s.ok(&["profile", "list"]).contains('*'));
    s.ok(&["doctor", "--undo"]);
    assert_eq!(s.config()["settings"], before);
}

#[test]
fn the_doctor_turns_back_a_silent_line_and_quitting_changes_nothing() {
    let mut s = Sandbox::new("silentline");
    s.speed = 4;
    s.ok(&["set", "hpf_hz=80"]);
    let before = s.config()["settings"].clone();
    let mut t = Term::start(&s, &["doctor", "--mic", "Mic A"]);
    t.expect("Level check");
    t.expect("good");
    t.send(" ");
    t.expect("First the room");
    s.hears(MIC_A, &room(8.0));
    t.send(" ");
    t.expect("room recorded");
    t.send(" ");
    // Nobody talks: it runs the full 20 s of audio, then refuses the line.
    t.expect_nth("I hardly heard you", 1);
    t.send("k");
    t.expect("Line 2 of 5");
    t.send("r");
    t.expect("Line 1 of 5");
    t.send("q");
    t.ends_restored();
    assert_eq!(s.config()["settings"], before);
}
