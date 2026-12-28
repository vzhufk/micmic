//! The desktop shell's view of the library: `App::real()` from another crate, on the
//! simulated computer (`src/sim.rs`), so no mic is opened and nothing is played aloud.
//! One test only: it sets environment variables for the whole process.

#![cfg(debug_assertions)]

use micmic::app::App;
use std::time::{Duration, Instant};

fn wait<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let t = Instant::now();
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(t.elapsed() < Duration::from_secs(60), "waited for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn the_real_adapters_reach_the_simulated_computer() {
    let root = std::env::temp_dir().join(format!("micmic-app-sim-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let sim = root.join("sim");
    std::fs::create_dir_all(sim.join("mics")).unwrap();
    std::fs::write(
        sim.join("devices"),
        "in Desk Mic\nout BlackHole 2ch\nout Headphones\n",
    )
    .unwrap();
    // A steady tone for the meters.
    let tone: Vec<f32> = (0..48_000)
        .map(|i| (i as f32 * 1000.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.2)
        .collect();
    std::fs::write(sim.join("mics/Desk Mic.wav"), wav(&tone)).unwrap();
    // SAFETY: the only test in this binary, before any thread of its own starts.
    unsafe {
        std::env::set_var("MICMIC_SIM", &sim);
        std::env::set_var("XDG_CONFIG_HOME", root.join("config"));
        std::env::set_var("APPDATA", root.join("config"));
    }

    let app = App::real();
    let s = app.state().unwrap();
    assert_eq!(s.mics.len(), 1);
    assert_eq!(s.output, "BlackHole 2ch");
    app.setup_goto("mic").unwrap();
    wait("the meter", || {
        (app.state().unwrap().level_db > -30.0).then_some(())
    });
    wait("the spectrum", || {
        app.spectrum().unwrap().iter().any(|v| *v > 0.5).then_some(())
    });
    assert!(app.set_hear(true).unwrap().hear);
    app.set_hear(false).unwrap();
    app.tune_start().unwrap();
    app.tune_room().unwrap();
    wait("the room", || {
        (app.tune_state().unwrap().phase == "lines").then_some(())
    });
    app.tune_cancel().unwrap();
    app.login_set(true).unwrap();
    assert!(app.state().unwrap().login);
    app.login_set(false).unwrap();
    let _ = std::fs::remove_dir_all(root);
}

/// 16-bit mono at 48 kHz.
fn wav(x: &[f32]) -> Vec<u8> {
    micmic::take::wav(x, 48_000)
}
