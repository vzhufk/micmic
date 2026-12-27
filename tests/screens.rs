//! The interactive screens, driven through a pseudo-terminal in a sandbox with a
//! simulated computer (`support`). Each ends by checking the terminal was given back.

#![cfg(all(debug_assertions, unix))]

mod support;

use support::pty::*;
use support::*;

#[test]
fn first_run_setup_ends_with_micmic_running() {
    let s = Sandbox::new("wizard");
    let mut t = Term::start(&s, &[]);
    t.expect("Step 2 of 4: Your mic");
    t.expect("Automatic (recommended)");
    t.expect("good");
    t.send(DOWN);
    t.send(ENTER);
    t.expect("3 of 4");
    t.send("s");
    t.expect("4 of 4");
    t.send(ENTER);
    t.expect("Done, pick \"BlackHole Sim\"");
    t.send(ENTER);
    t.expect("starts at login");
    t.expect("Live in the background");
    t.send("q");
    let out = t.ends_restored();
    assert!(out.contains("It keeps running after this window closes."));
    let c = s.config();
    assert_eq!(c["auto"], false);
    assert_eq!(c["mics"][c["fixed"].as_u64().unwrap() as usize]["name"], MIC_A);
    assert!(s.ok(&["autostart"]).contains("on, it starts"));
    assert_eq!(s.status()["mic"], MIC_A);
}

#[test]
fn setup_waits_for_a_driver_and_can_be_left_and_run_again() {
    let s = Sandbox::new("nodriver");
    s.devices(&[("in", MIC_A), ("out", PHONES)]);
    let mut t = Term::start(&s, &[]);
    t.expect("1 of 4");
    t.expect("No virtual microphone is installed");
    t.send(ENTER);
    t.expect("Still not there.");
    s.devices(ALL);
    t.send(ENTER);
    t.expect("2 of 4");
    t.send(ESC);
    t.expect("Setup left.");
    assert!(!s.dir().join("config.json").exists(), "leaving saves nothing");
    // No letters: the tune step is skipped and login refused with arrows and Enter.
    t.send("w");
    t.expect("2 of 4");
    t.send(ENTER);
    t.expect("3 of 4");
    t.send(DOWN);
    t.send(ENTER);
    t.expect("4 of 4");
    t.send(RIGHT);
    t.send(ENTER);
    t.expect("It does not start at login");
    t.send(ENTER);
    t.expect("does not start at login");
    t.send("q");
    t.ends_restored();
    assert!(s.ok(&["autostart"]).contains("off"));
}

#[test]
fn setup_steps_go_back() {
    let s = Sandbox::new("back");
    let mut t = Term::start(&s, &[]);
    t.expect("2 of 4");
    t.send(ENTER);
    t.expect("3 of 4");
    t.send("s");
    t.expect("4 of 4");
    t.send("b");
    t.expect("Step 3 of 4: Your voice");
    // With arrows: the third button.
    t.send(RIGHT);
    t.send(RIGHT);
    t.send(ENTER);
    t.expect("Step 2 of 4: Your mic");
    t.send(ESC);
    t.expect("Setup left.");
    t.send("q");
    t.ends_restored();
}

#[test]
fn setup_says_not_done_when_callers_would_hear_nothing() {
    let s = Sandbox::new("notdone");
    s.hears(MIC_A, &[0.0; 480]);
    s.hears(MIC_B, &[0.0; 480]);
    let mut t = Term::start(&s, &[]);
    t.expect("2 of 4");
    t.send(ENTER);
    t.expect("3 of 4");
    t.send("s");
    t.expect("4 of 4");
    t.send("n");
    t.expect("Not done yet.");
    t.expect("only silence");
    // "Try again" is highlighted; the other button leaves.
    t.send(RIGHT);
    t.send(ENTER);
    t.expect("Setup not finished");
    t.send("q");
    t.ends_restored();
}

#[test]
fn the_home_screen_changes_saves_listens_and_stops() {
    let s = Sandbox::new("home");
    s.ok(&["set", "hpf_hz=80"]);
    let mut t = Term::start(&s, &[]);
    t.expect("Not running");
    t.expect("› Profile");

    // A click presses what it is on (SGR mouse report, 1-based cells).
    let screen = t.screen();
    let (row, line) = screen
        .lines()
        .enumerate()
        .find(|(_, l)| l.contains("Help ?"))
        .expect("the Help button");
    let col = line[..line.find("Help ?").unwrap()].chars().count();
    t.send(&format!("\x1b[<0;{};{}M", col + 1, row + 1));
    t.expect("Keys");
    t.send("x");
    // The click left the highlight on the button; Down goes back to the first row.
    t.send(DOWN);

    // Help and check boxes.
    t.send("?");
    t.expect("Keys");
    t.send("x");
    t.send("c");
    t.expect("micmic check");
    t.expect("FAIL  Running");
    t.send("x");

    // Profile, mic, output.
    t.send(ENTER);
    t.expect("Profile: what callers hear");
    t.send(DOWN);
    t.send(ENTER);
    t.expect("Unsaved");
    t.send(DOWN);
    t.send(ENTER);
    t.expect("Mic: which one micmic reads");
    t.send(DOWN);
    t.send(DOWN);
    t.send(ENTER);
    t.expect("Mic: Sim Mic B.");
    t.send(DOWN);
    t.send(ENTER);
    t.expect("Output: the virtual mic callers get");
    assert!(!t.screen().contains(PHONES), "only cables: {}", t.screen());
    t.send(DOWN);
    t.send(ENTER);
    t.expect("In call apps pick the microphone \"BlackHole Sim\"");
    assert_eq!(s.config()["profile"], "", "nothing saved yet");

    // Hear the draft on headphones: nothing is saved and nothing starts.
    t.send("h");
    t.expect("You hear yourself on Sim Headphones");
    assert!(wait("sound", || (s.played(PHONES).len() > 9600).then_some(())).is_some());
    assert!(s.played(CABLE).is_empty() && s.status().is_null());
    t.send("b");
    t.expect("You hear the raw mic");
    t.send("b");
    t.expect("You hear your profile");
    t.send("h");
    t.expect("You no longer hear yourself");

    // Save and run.
    t.send("s");
    t.expect("Saved and started");
    let st = s.wait_status("running", |x| x["output"] == CABLE);
    assert_eq!(st["profile"], s.config()["profile"]);
    t.expect("Live in the background");
    t.expect("Callers hear");
    // Saving again goes to the running one.
    t.send(UP);
    t.send(UP);
    t.send(ENTER);
    t.send(DOWN);
    t.send(ENTER);
    t.send("s");
    t.expect("The running micmic uses it now");
    assert_eq!(s.status()["pid"], st["pid"]);

    // A change from another terminal shows here.
    s.ok(&["profile", "use", "deep-voice-tamer"]);
    t.expect("Deep-voice tamer");

    // Start at login, and stop. (Up from the top goes to the buttons, then the rows.)
    t.send(UP);
    t.send(UP);
    t.expect("› At login");
    t.send(ENTER);
    t.expect("Start at login: on, and it runs now.");
    t.send(ENTER);
    t.expect("Start at login: off. micmic keeps running");
    t.send("x");
    t.expect("Stopped: callers get nothing");
    t.expect("Not running");

    // The buttons do it without letters: mute and unmute.
    t.send(DOWN);
    t.send(RIGHT);
    t.send(RIGHT);
    t.send(RIGHT);
    t.send(ENTER);
    t.expect("Muted: callers hear silence");
    assert_eq!(s.config()["muted"], true);
    t.send(ENTER);
    t.expect("Unmuted");
    assert_eq!(s.config()["muted"], false);

    // Unsaved changes are asked about. (Down from the buttons is Profile.)
    t.send(DOWN);
    t.send(ENTER);
    t.send(DOWN);
    t.send(ENTER);
    t.send("q");
    t.expect("Save first?");
    t.send(ESC);
    // Discard with arrows and Enter.
    t.send("q");
    t.expect("Save first?");
    t.send(RIGHT);
    t.send(ENTER);
    let out = t.ends_restored();
    assert!(out.contains("micmic is not running"));
    assert_eq!(s.config()["profile"], "builtin:deep-voice-tamer");
}

#[test]
fn tune_from_the_home_screen_comes_back() {
    let s = Sandbox::new("hometune");
    s.ok(&["set", "hpf_hz=80"]);
    let mut t = Term::start(&s, &[]);
    t.expect("› Profile");
    t.send("t");
    t.expect("Level check");
    t.send("q");
    t.expect("Press any key to go back");
    t.send("x");
    t.expect("Nothing changed.");
    t.send(CTRL_C);
    t.ends_restored();
}

#[test]
fn the_run_panel_keys() {
    let s = Sandbox::new("panel");
    let mut t = Term::start(&s, &["run"]);
    t.expect("Feeding the virtual mic");
    t.expect("Callers hear");
    t.send("n");
    t.expect("Profile 1/");
    s.wait_status("profile", |x| x["profile"] != "");
    t.send("p");
    t.send("2");
    t.expect("Profile 2/");
    t.send(" ");
    t.expect("BYPASS");
    s.wait_status("bypass", |x| x["bypass"] == true);
    t.send(" ");
    t.send("l");
    t.expect("as it was when micmic started");
    t.send("l");
    t.send("0");
    t.expect("Back to how it was.");
    t.send("i");
    t.expect("Mic: Sim Mic A");
    t.send("o");
    t.expect("for this run only");
    t.expect("callers get nothing");
    assert!(wait("sound", || (!s.played(PHONES).is_empty()).then_some(())).is_some());
    t.send("o");
    t.expect("Callers hear you.");
    t.send("h");
    t.expect("You hear yourself on Sim Headphones");
    assert!(s.status()["output"] == CABLE, "callers keep being fed");
    t.send("h");
    t.expect("You no longer hear yourself");
    t.send("q");
    let out = t.ends_restored();
    assert!(out.contains("micmic stopped."));
    assert!(s.status().is_null());
}

#[test]
fn stop_from_elsewhere_gives_the_panel_terminal_back() {
    let s = Sandbox::new("panelstop");
    let t = Term::start(&s, &["run"]);
    t.expect("Feeding the virtual mic");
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

/// Plain mode is lines in and lines out: typed numbers, no screen taken over.
#[test]
fn plain_mode_sets_up_and_runs_the_home_menu() {
    let s = Sandbox::new("plain");
    let mut t = Term::start(&s, &["--plain"]);
    t.expect("Step 2 of 4: Your mic");
    t.send("\r");
    t.expect("1. Automatic (recommended)");
    t.expect(&format!("{MIC_A}, level good"));
    t.send("2\r");
    t.expect("Step 3 of 4: Your voice");
    t.send("2\r");
    t.expect("Step 4 of 4: Start at login");
    // Back, and forward again.
    t.send("3\r");
    t.expect_nth("Step 3 of 4", 2);
    t.send("2\r");
    t.expect_nth("Step 4 of 4", 2);
    t.send("1\r");
    t.expect("Done, pick \"BlackHole Sim\"");
    t.expect("Live in the background");
    t.expect("1. Profile:");
    // Mute, then check, then the mic list.
    t.send("8\r");
    t.expect("Muted: callers hear silence");
    t.send("10\r");
    t.expect("Virtual mic");
    t.send("2\r");
    t.expect("Mic: which one micmic reads");
    t.send("0\r");
    t.send("0\r");
    let out = t.ends_restored();
    assert_eq!(s.config()["muted"], true);
    assert_eq!(s.config()["auto"], false);
    assert!(!out.contains('\x1b'), "nothing redrawn");
}
