//! The use cases against a pretend computer (`ports::fake`): no device is opened.

use super::*;
use crate::ports::fake::{FakeAudio, FakeRunner, FakeSystem};
use std::sync::atomic::Ordering;

struct Rig {
    app: App,
    audio: Arc<FakeAudio>,
    system: Arc<FakeSystem>,
    runner: Arc<FakeRunner>,
    dir: std::path::PathBuf,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn rig(tag: &str) -> Rig {
    let dir = std::env::temp_dir().join(format!("micmic-app-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let audio = Arc::new(FakeAudio::typical());
    let system = Arc::new(FakeSystem::default());
    let runner = Arc::new(FakeRunner::default());
    let app = App::new(
        Store::new(dir.clone()),
        audio.clone(),
        system.clone(),
        runner.clone(),
    );
    Rig {
        app,
        audio,
        system,
        runner,
        dir,
    }
}

fn code<T: std::fmt::Debug>(r: Result<T>) -> String {
    r.unwrap_err().code
}

#[test]
fn a_draft_is_heard_by_callers_only_after_save() {
    let r = rig("session");
    let s = r.app.state().unwrap();
    assert_eq!((s.air.as_str(), s.mic.as_str(), s.dirty), ("off", "auto", false));
    assert_eq!(s.language, "de", "follows the system");
    assert!(s.language_auto && !s.setup.done && s.problem.is_none());
    assert_eq!(s.mics.len(), 2);
    assert_eq!(s.profiles[0].id, "raw");
    assert_eq!(s.output, "BlackHole 2ch");

    let s = r.app.select_profile("builtin:podcast").unwrap();
    assert!(s.dirty && s.profile == "builtin:podcast");
    assert!(!r.dir.join("config.json").exists(), "nothing written yet");
    let s = r.app.discard().unwrap();
    assert!(!s.dirty);

    r.app.select_mic("Webcam Mic").unwrap();
    let s = r.app.select_profile("raw").unwrap();
    assert_eq!((s.mic.as_str(), s.profile.as_str()), ("Webcam Mic", "raw"));
    let s = r.app.save().unwrap();
    assert!(!s.dirty);
    assert_eq!(s.air, "on");
    assert_eq!(s.active_mic.as_deref(), Some("Webcam Mic"));
}

#[test]
fn mute_applies_at_once_and_other_failures_have_codes() {
    let r = rig("mute");
    let s = r.app.set_mute(true).unwrap();
    assert!(s.muted && !s.dirty);
    let saved = std::fs::read_to_string(r.dir.join("config.json")).unwrap();
    assert!(saved.contains("\"muted\": true"));
    assert_eq!(code(r.app.select_output("Headphones")), "F4");
    r.runner.fails.store(true, Ordering::Relaxed);
    assert_eq!(code(r.app.save()), "F2");
}

#[test]
fn a_broken_settings_file_is_reported_and_only_reset_replaces_it() {
    let r = rig("broken");
    std::fs::create_dir_all(&r.dir).unwrap();
    std::fs::write(r.dir.join("config.json"), "{\"profile\": ").unwrap();
    assert_eq!(r.app.state().unwrap().problem.unwrap().code, "E2");
    assert_eq!(code(r.app.save()), "E2");
    r.app.config_reset().unwrap();
    assert!(r.dir.join("config.json.bak").exists());
    assert!(r.app.state().unwrap().problem.is_none());
    r.app.save().unwrap();
}

#[test]
fn no_mic_is_a_problem_and_a_late_one_is_taken() {
    let r = rig("nomic");
    r.audio.inputs.lock().unwrap().clear();
    assert_eq!(r.app.state().unwrap().problem.unwrap().code, "E1");
    assert_eq!(code(r.app.tune_start()), "E1");
}

#[test]
fn hear_follows_the_draft_and_needs_headphones() {
    let r = rig("hear");
    assert!(r.app.set_hear(true).unwrap().hear);
    r.app.select_profile("builtin:podcast").unwrap();
    let heard = r.audio.hearing.lock().unwrap().clone().unwrap();
    assert_eq!(
        (heard.out.as_str(), heard.profile.as_str()),
        ("Headphones", "builtin:podcast")
    );
    assert!(!r.app.set_hear(false).unwrap().hear);
    assert!(r.audio.hearing.lock().unwrap().is_none());
    r.audio.headphones.lock().unwrap().clear();
    std::thread::sleep(CACHE);
    assert_eq!(code(r.app.set_hear(true)), "T5");
}

#[test]
fn speakers_are_heard_only_when_picked() {
    let r = rig("speakers");
    *r.audio.speakers.lock().unwrap() = vec!["Speakers".into()];
    std::thread::sleep(CACHE);
    assert_eq!(r.app.state().unwrap().phones.as_deref(), Some("Headphones"));
    let s = r.app.select_phones("Speakers").unwrap();
    assert_eq!(s.phones.as_deref(), Some("Speakers"));
    r.app.set_hear(true).unwrap();
    assert_eq!(r.audio.hearing.lock().unwrap().clone().unwrap().out, "Speakers");
    assert_eq!(code(r.app.select_phones("BlackHole 2ch")), "T5");
}

#[test]
fn mix_sound_and_profiles_edit_the_draft() {
    let r = rig("edit");
    let mics = [MixMic {
        name: "Desk Mic".into(),
        in_mix: true,
        gain_db: 99.0,
        delay_ms: 5.0,
    }];
    let s = r.app.mix_set("Table", &mics).unwrap();
    assert_eq!(s.mix_name, "Table");
    let desk = s.mics.iter().find(|m| m.name == "Desk Mic").unwrap();
    assert_eq!((desk.gain_db, desk.delay_ms, desk.in_mix), (24.0, 5.0, true));
    assert_eq!(r.app.select_mic("mix").unwrap().mic, "mix");

    let mut sound = r.app.sound_get("mix").unwrap();
    assert_eq!(sound.bands.len(), 8);
    assert_eq!(sound.bands[6], EqPoint { hz: 4200.0, db: 0.0 });
    sound.settings.eq[6].on = true;
    sound.settings.eq[6].gain_db = 3.0;
    let out = r.app.sound_set("mix", sound.settings).unwrap();
    assert_eq!(out.bands[6], EqPoint { hz: 4200.0, db: 3.0 });
    assert_eq!(r.app.sound_reset("mix").unwrap().bands[6].db, 0.0);
    assert!(r.app.spectrum().unwrap().len() == 24);

    let s = r.app.profile_new("Mine", "builtin:podcast").unwrap();
    assert_eq!(s.profile, "user:mine");
    let out = r.app.profile_export().unwrap();
    assert_eq!(out.filename, "mine.json");
    let s = r.app.profile_import(&out.json).unwrap();
    assert_eq!(s.profile, "user:mine-2");
    assert!(r.app.profile_import("nonsense").is_err());
}

#[test]
fn saving_a_mics_sound_as_a_profile_leaves_the_other_layers_alone() {
    let r = rig("layer");
    let mut s = r.app.sound_get("Desk Mic").unwrap().settings;
    s.hpf_hz = 130.0;
    r.app.sound_set("Desk Mic", s).unwrap();
    s.hpf_hz = 70.0;
    r.app.sound_set("Webcam Mic", s).unwrap();
    let mix = r.app.sound_get("mix").unwrap().settings;
    let before = r.app.state().unwrap().profile;

    let state = r.app.profile_save("Desk", "Desk Mic").unwrap();
    assert_eq!(state.profile, before);
    assert_eq!(r.app.store.load("user:desk").unwrap().voice.hpf_hz, 130.0);
    assert_eq!(r.app.sound_get("mix").unwrap().settings, mix);
    let i = r.app.lock();
    let mic = |n: &str| i.draft.mics.iter().find(|m| m.name == n).unwrap().clone();
    assert_eq!(mic("Desk Mic").profile, "user:desk");
    assert!(mic("Desk Mic").voice && mic("Webcam Mic").voice);
    assert_eq!(mic("Webcam Mic").settings.hpf_hz, 70.0);
}

#[test]
fn a_hidden_window_keeps_no_mic_open() {
    let r = rig("hidden");
    r.app.setup_goto("done").unwrap();
    r.app.set_hear(true).unwrap();
    let open = || r.audio.open_meters.load(Ordering::Relaxed);
    assert_eq!(open(), 1);

    r.app.set_visible(false);
    assert_eq!(open(), 0);
    assert!(r.audio.hearing.lock().unwrap().is_none());
    let opened = r.audio.meters.load(Ordering::Relaxed);
    assert!(!r.app.state().unwrap().hear);
    r.app.spectrum().unwrap();
    r.app.tune_start().unwrap();
    r.app.tune_state().unwrap();
    assert!(!r.app.set_hear(true).unwrap().hear);
    assert_eq!(r.audio.meters.load(Ordering::Relaxed), opened);

    r.app.set_visible(true);
    r.app.state().unwrap();
    assert_eq!(open(), 1);
}

#[test]
fn a_meter_that_failed_is_not_reopened_at_once() {
    let r = rig("retry");
    r.audio.meter_fails.store(true, Ordering::Relaxed);
    r.app.setup_goto("done").unwrap();
    for _ in 0..5 {
        r.app.state().unwrap();
    }
    assert_eq!(r.audio.meters.load(Ordering::Relaxed), 1);
}

#[test]
fn starting_from_check_leaves_the_draft_unsaved() {
    let r = rig("start");
    r.app.select_profile("builtin:podcast").unwrap();
    let s = r.app.start().unwrap();
    assert_eq!(s.air, "on");
    assert!(s.dirty && !r.dir.join("config.json").exists());
}

#[test]
fn reset_keeps_good_settings_and_older_backups() {
    let r = rig("reset");
    std::fs::create_dir_all(&r.dir).unwrap();
    let config = r.dir.join("config.json");
    let read = |name: &str| std::fs::read_to_string(r.dir.join(name)).unwrap();
    r.app.set_mute(true).unwrap();
    r.app.config_reset().unwrap();
    assert!(config.exists() && !r.dir.join("config.json.bak").exists());
    for broken in ["{1", "{2"] {
        std::fs::write(&config, broken).unwrap();
        r.app.config_reset().unwrap();
    }
    assert_eq!(read("config.json.bak"), "{1");
    assert_eq!(read("config.json.bak2"), "{2");
}

#[test]
fn preferences_check_and_setup() {
    let r = rig("setup");
    let s = r.app.set_language(Some("uk")).unwrap();
    assert!(s.language == "uk" && !s.language_auto && s.languages.len() == 11);
    assert!(r.app.set_language(Some("xx")).is_err());
    assert_eq!(r.app.setup_goto("mic").unwrap().setup.step, "mic");
    let items = r.app.setup_check().unwrap().items;
    assert!(items.iter().all(|i| i.status == "ok"), "{items:?}");
    let report = r.app.check().unwrap();
    let running = report.problems.iter().find(|p| p.title == "Running").unwrap();
    assert_eq!(running.action.as_deref(), Some("start"));

    assert!(r.app.login_set(true).unwrap().login);
    r.system.login_fails.store(true, Ordering::Relaxed);
    assert_eq!(code(r.app.login_set(false)), "F8");
    *r.system.install.lock().unwrap() = Err(AppError::new("E5", "cancelled"));
    assert_eq!(code(r.app.driver_install()), "E5");
    r.app.driver_page().unwrap();
    assert_eq!(r.system.opened.lock().unwrap().len(), 1);
    r.app.restart_computer().unwrap();
    assert_eq!(*r.system.restarts.lock().unwrap(), 1);

    assert!(r.app.setup_finish().unwrap().heard);
    let s = r.app.state().unwrap();
    assert!(s.setup.done && s.setup.step == "done");
    r.runner.deaf.store(true, Ordering::Relaxed);
    assert_eq!(r.app.state().unwrap().problem.unwrap().code, "F6");
}

// --- Tuning ---

const SR: f32 = 48_000.0;

/// Quiet room noise for `quiet` s, then voiced "talking" for `talk` s.
fn voice(quiet: f32, talk: f32) -> Vec<f32> {
    let mut seed = 11u32;
    (0..((quiet + talk) * SR) as usize)
        .map(|i| {
            let t = i as f32 / SR;
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let noise = 0.0005 * ((seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0);
            if t < quiet {
                return noise;
            }
            let env = if (t * 3.0).fract() < 0.7 { 0.1 } else { 0.002 };
            (1..40)
                .map(|h| (std::f32::consts::TAU * 120.0 * h as f32 * t).sin() / h as f32)
                .sum::<f32>()
                * env
                + noise
        })
        .collect()
}

fn wait(app: &App, done: impl Fn(&Tune) -> bool) -> Tune {
    let t = Instant::now();
    loop {
        let v = app.tune_state().unwrap();
        if done(&v) {
            return v;
        }
        assert!(t.elapsed() < Duration::from_secs(120), "stuck in {}", v.phase);
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn tuning_goes_from_level_to_applied_and_back() {
    let r = rig("tune");
    {
        let mut takes = r.audio.takes.lock().unwrap();
        takes.push_back(voice(3.0, 0.0));
        for _ in 0..5 {
            takes.push_back(voice(0.2, 4.0));
        }
    }
    let v = r.app.tune_start().unwrap();
    assert_eq!((v.phase.as_str(), v.level.verdict.as_str()), ("level", "good"));
    assert_eq!(v.lines.len(), 5);
    assert_eq!(code(r.app.tune_analyse()), "T4", "nothing recorded");
    r.app.tune_room().unwrap();
    wait(&r.app, |v| v.phase == "lines");
    for i in 0..5 {
        r.app.tune_line(i).unwrap();
        let v = wait(&r.app, |v| v.lines[i].status != "recording");
        assert_eq!(v.lines[i].problem, None);
    }
    r.app.tune_analyse().unwrap();
    let mut v = wait(&r.app, |v| v.phase != "measuring");
    if v.phase == "takecheck" {
        r.app.tune_continue().unwrap();
        v = wait(&r.app, |v| v.phase != "measuring");
    }
    if v.phase == "extra" {
        v = r.app.tune_extra(&[]).unwrap();
    }
    assert_eq!(v.phase, "findings");
    assert!(!v.findings.is_empty() && v.options[0].id == "keep");
    assert_eq!(v.curve_now.len(), 24);
    assert_eq!(r.app.tune_continue().unwrap().phase, "proposal");

    assert!(r.app.ai_prompt().unwrap().text.contains("micmic set"));
    assert_eq!(code(r.app.ai_read("sounds fine to me")), "T6");
    let a = r
        .app
        .ai_read("micmic set hpf_hz = 90 comp_ratio = 2.5 nope = 1\nmicmic set deess.on=true")
        .unwrap();
    assert_eq!((a.kind.as_str(), a.read), ("commands", 2));
    assert!(
        a.changes
            .iter()
            .any(|c| c.label == "Low cut" && c.suggested.starts_with("90"))
    );
    let p = r
        .app
        .ai_read(r#"Try: {"format":"micmic-profile","version":1,"voice":{"hpf_hz":120}}"#)
        .unwrap();
    assert_eq!(p.kind, "profile");

    // "Keep what I have now" after an older tuning: undo must not revert that one.
    let hpf = || r.app.sound_get("mix").unwrap().settings.hpf_hz;
    let older = crate::dsp::Settings {
        hpf_hz: 100.0,
        ..Default::default()
    };
    crate::doctor::save(&r.app.store, "", older, String::new()).unwrap();
    assert_eq!(r.app.tune_apply("keep").unwrap().phase, "applied");
    assert_eq!(r.app.tune_undo().unwrap().phase, "proposal");
    assert_eq!(hpf(), 100.0);

    r.app.tune_play("ai").unwrap();
    let t = Instant::now();
    while r.audio.played.lock().unwrap().is_empty() {
        assert!(t.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(r.app.tune_apply("ai").unwrap().phase, "applied");
    assert_eq!(hpf(), 120.0);
    assert!(!r.app.state().unwrap().dirty);
    assert_eq!(r.app.tune_name("Tuned").unwrap().profile, "user:tuned");
    assert_eq!(r.app.tune_undo().unwrap().phase, "proposal");
    assert_eq!(hpf(), 100.0);
    r.app.tune_cancel().unwrap();
    assert!(r.app.tune_state().is_err());
}

#[test]
fn a_mic_that_stops_while_recording_is_reported_once() {
    let r = rig("stops");
    r.app.tune_start().unwrap();
    r.app.tune_room().unwrap();
    let t = Instant::now();
    loop {
        match r.app.tune_state() {
            Err(e) => {
                assert_eq!(e.code, "T3");
                break;
            }
            Ok(_) => assert!(t.elapsed() < Duration::from_secs(10)),
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(r.app.tune_state().unwrap().phase, "level");
}

#[test]
fn the_app_can_be_shared_between_threads() {
    fn shared<T: Send + Sync>() {}
    shared::<App>();
}

#[test]
fn the_tray_applies_a_profile_and_leaves_other_changes_unsaved() {
    let r = rig("tray");
    r.app.select_mic("Webcam Mic").unwrap();
    let s = r.app.apply_profile("builtin:podcast").unwrap();
    assert_eq!(s.profile, "builtin:podcast");
    assert!(s.dirty, "the mic is still a draft");
    let t = r.app.tray().unwrap();
    assert_eq!((t.profile.as_str(), t.air.as_str()), ("builtin:podcast", "off"));
    assert_eq!(r.app.discard().unwrap().profile, "builtin:podcast");
    r.app.apply_profile("raw").unwrap();
    assert_eq!(r.app.tray().unwrap().profile, "raw");
}

#[test]
fn done_only_when_the_heartbeat_proves_it() {
    let c = Control {
        mics: vec![MicCfg {
            name: "USB Mic".into(),
            ..Default::default()
        }],
        auto: false,
        ..Default::default()
    };
    let good = Status {
        pid: 1,
        mode: "fixed".into(),
        mic: "USB Mic".into(),
        profile: c.profile.clone(),
        output: "BlackHole 2ch".into(),
        in_db: -45.0,
        ..Default::default()
    };
    let code = |s: Option<&Status>| run_problem(s, &c).map(|e| e.code);
    assert_eq!(code(Some(&good)), None);
    assert_eq!(code(None).as_deref(), Some("F2"));
    let not = |change: fn(&mut Status), want: &str| {
        let mut s = good.clone();
        change(&mut s);
        assert_eq!(code(Some(&s)).as_deref(), Some(want));
    };
    not(|s| s.waiting = "no mic".into(), "F3");
    not(|s| s.muted = true, "F5");
    not(|s| s.mic = "Other".into(), "F7");
    not(|s| s.bypass = true, "F7");
    not(|s| s.in_db = -120.0, "F6");
    if !cfg!(target_os = "linux") {
        not(|s| s.output = "Headphones".into(), "F4");
    }
}

#[test]
fn deleting_a_profile_keeps_the_sound_and_spares_the_built_ins() {
    let r = rig("delete");
    let s = r.app.profile_new("Mine", "builtin:podcast").unwrap();
    assert_eq!(s.profile, "user:mine");
    r.app.save().unwrap();
    let sound = r.app.sound_get("mix").unwrap().settings;

    let s = r.app.profile_delete("user:mine").unwrap();
    assert!(s.profiles.iter().all(|p| p.id != "user:mine"));
    assert_eq!(s.profile, "");
    assert_eq!(r.app.sound_get("mix").unwrap().settings, sound);
    assert_eq!(r.app.store.read_control().unwrap().profile, "");
    assert!(r.app.profile_delete("builtin:podcast").is_err());
    assert!(r.app.profile_delete("user:mine").is_err());
}
