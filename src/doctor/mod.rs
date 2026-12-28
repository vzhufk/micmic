//! The core of `micmic doctor` and of tuning in the app: recording rules (`lines`),
//! measuring and planning (`plan`), texts and the AI prompt (`report`), applying and
//! undoing (`apply`). Nothing here prints or reads keys.

mod apply;
mod lines;
mod plan;
mod report;

pub use apply::*;
pub use lines::*;
pub use plan::*;
pub use report::*;

use crate::analyze::{Measures, Problem, Segments, Suggestion};
use crate::dsp::Settings;
use crate::engine::{Control, MIX};
use crate::take::Clip;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Lines to read, each with how to read it.
pub const PHRASES: [(&str, &str); 5] = [
    (
        "The birch canoe slid on the smooth planks. Glue the sheet to the dark blue background.",
        "your normal call voice",
    ),
    (
        "She sells six fresh sea shells; it's so simple, she says.",
        "\"s\" and \"sh\"",
    ),
    (
        "Bob bought a big blue pot, and Peter packed the pepper.",
        "\"p\" and \"b\"",
    ),
    (
        "Hey! Can everyone hear me? Great, let's get started!",
        "a little louder, as when you greet a room",
    ),
    ("Okay... let me think about that for a second.", SOFT),
];
/// The one line that asks for a quiet voice.
pub const SOFT: &str = "softly, trailing off";
/// Quietest the soft line may be, dBFS.
pub const SOFT_MIN_DB: f32 = -55.0;

/// Seconds of silence at the start, for the room tone.
pub const QUIET_SECS: f32 = 3.0;
pub const SR: u32 = 48000;
pub const STRENGTHS: [(f32, &str); 3] = [(0.5, "gentle"), (1.0, "normal"), (1.5, "strong")];
/// A built-in profile is proposed only when it beats the current settings by this.
const PRESET_MARGIN: f32 = 1.0;
/// A fix that misses its aim is still kept when it improves the score by this.
const STEP_MARGIN: f32 = 0.25;
/// How much worse the score may get for a fix that does what it aims at.
const SLACK: f32 = 0.05;
/// Median pitch under which a built-in profile's low cut is held below the voice.
const DEEP_PITCH_HZ: f32 = 110.0;
/// A take quieter than this may hold talking the speech threshold misses.
const QUIET_VOICE_DB: f32 = -38.0;
/// A recorded take and what was found on the raw mic.
pub struct Take {
    pub clip: Arc<Clip>,
    pub seg: Segments,
    pub raw: Vec<f32>,
    pub m: Measures,
    pub problems: Vec<Problem>,
}

/// One render of the take.
#[derive(Clone)]
pub struct Render {
    pub settings: Settings,
    pub audio: Vec<f32>,
    pub m: Measures,
    pub score: f32,
}

/// One kept fix, with the take measured before and after it.
pub struct Step {
    pub fix: Suggestion,
    pub before: Measures,
    pub after: Measures,
}

pub struct Plan {
    /// What goes out today.
    pub now: Render,
    /// Where the strength scale starts: the current settings, or the default chain
    /// when processing is off.
    pub from: Settings,
    /// Profile the proposal starts from: (id, name).
    pub base: Option<(String, String)>,
    /// Every profile tried on the take, best fit first: (id, name, score).
    pub ranked: Vec<(String, String, f32)>,
    pub steps: Vec<Step>,
    /// The proposal at normal strength.
    pub full: Render,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.base.is_none() && self.steps.is_empty()
    }
}

/// The layer's state before the doctor changed it, for `--undo`.
#[derive(Serialize, Deserialize)]
struct Undo {
    /// Mic name; empty for the mixed mic.
    layer: String,
    voice: bool,
    profile: String,
    settings: Settings,
}

pub fn flag(c: &Control, t: u8) -> String {
    if t == MIX {
        String::new()
    } else {
        format!(" --mic \"{}\"", c.mics[t as usize].name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyze::{self, Aim, tests::voice};
    use crate::dsp::biquad::{Biquad, Coefs, Kind};
    use crate::dsp::denoise::Mode;
    use crate::engine::MicCfg;
    use crate::store::Store;
    use serde_json::json;

    /// A voice-like test signal after the quiet start: harmonics of 120 Hz in
    /// syllable bursts, with a little noise throughout.
    fn speech(secs: f32) -> Vec<f32> {
        let sr = SR as f32;
        let mut seed = 11u32;
        (0..(secs * sr) as usize)
            .map(|i| {
                let t = i as f32 / sr;
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = 0.0005 * ((seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0);
                if t < QUIET_SECS {
                    return noise;
                }
                let env = if (t * 3.0).fract() < 0.7 { 0.05 } else { 0.001 };
                (1..40)
                    .map(|h| (std::f32::consts::TAU * 120.0 * h as f32 * t).sin() / h as f32)
                    .sum::<f32>()
                    * env
                    + noise
            })
            .collect()
    }

    fn one_mic() -> Control {
        Control {
            mics: vec![MicCfg {
                name: "m0".into(),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    fn clip(x: Vec<f32>) -> Clip {
        Clip {
            mics: vec![x],
            names: vec!["m0".into()],
            sr: SR as f32,
            ..Default::default()
        }
    }

    #[test]
    fn doctor_proposes_only_fixes_that_help_and_writes_a_prompt() {
        // A dull voice: the doctor should find it and propose something better.
        let mut x = speech(20.0);
        let mut lp = Biquad::new(Coefs::new(Kind::LowPass, SR as f32, 1500.0, 0.707, 0.0));
        x.iter_mut().for_each(|v| *v = lp.tick(*v));
        let c = one_mic();
        let take = examine_take(&c, MIX, clip(x));
        assert!(!take.problems.iter().any(|p| p.redo), "{:?}", take.problems);
        let p = plan(&c, MIX, &take, &builtins());
        assert_eq!(p.now.audio.len(), take.raw.len());
        assert!(!p.is_empty());
        assert!(p.full.score < p.now.score, "{} vs {}", p.full.score, p.now.score);
        for st in &p.steps {
            assert!(!st.fix.changes.is_empty(), "{}", st.fix.title);
        }
        let text = plan_text(&c, MIX, &p);
        assert!(text.contains("Overall"));
        assert!(text.contains("micmic "));
        let pr = prompt(&c, MIX, &take, &p);
        assert!(pr.contains("micmic set KEY=VALUE"));
        assert!(pr.contains("macros.presence.gain_db"));
        assert!(pr.contains("\"proposed\""));
        assert!(pr.find("## Measurements").unwrap() > pr.find("## Settings").unwrap());
        assert!(!pr.contains("m0\""), "no device name for the mixed mic");
        assert!(details_text(&take, &p, &p.full).contains("proposed"));
    }

    #[test]
    fn a_noisy_room_gets_noise_suppression_that_measures_better() {
        let mut seed = 5u32;
        let x: Vec<f32> = speech(20.0)
            .into_iter()
            .map(|v| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                v + 0.016 * ((seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0)
            })
            .collect();
        let c = one_mic();
        let take = examine_take(&c, MIX, clip(x));
        assert!(take.m.snr_db < 25.0, "{}", take.m.snr_db);
        let p = plan(&c, MIX, &take, &builtins());
        let text = plan_text(&c, MIX, &p);
        // From a fix or a built-in profile: either way it is on and measures quieter.
        assert_ne!(p.full.settings.denoise.mode, Mode::Off, "{text}");
        assert!(p.full.m.snr_db >= p.now.m.snr_db + 3.0, "{text}");
        assert!(p.full.score < p.now.score, "{text}");
        // Tone steps only for regions that were still off when they were tried.
        for st in &p.steps {
            if let Aim::Region(key) = st.fix.aim {
                let before = st.before.regions.iter().find(|r| r.key == key).unwrap();
                assert!(before.diff_db.abs() > 4.0, "{text}");
            }
        }
    }

    #[test]
    fn a_take_spoken_over_the_quiet_start_goes_back() {
        let x: Vec<f32> = (0..(SR as usize * 15))
            .map(|i| {
                let t = i as f32 / SR as f32;
                if (t * 3.0).fract() < 0.7 {
                    0.05 * (std::f32::consts::TAU * 150.0 * t).sin()
                } else {
                    0.0005
                }
            })
            .collect();
        let take = examine_take(&one_mic(), MIX, clip(x));
        assert!(
            take.problems
                .iter()
                .any(|p| p.redo && p.text.contains("quiet start"))
        );
    }

    #[test]
    fn each_line_is_checked_as_it_is_recorded() {
        let floor = -66.0;
        let talk = speech(QUIET_SECS + 4.0)[(QUIET_SECS * SR as f32) as usize..].to_vec();
        assert!(judge(&clip(talk.clone()), floor, false).is_ok());
        let silent = vec![0.0005; SR as usize * 3];
        assert!(
            judge(&clip(silent), floor, false)
                .unwrap_err()
                .contains("hardly heard")
        );
        let quiet: Vec<f32> = talk.iter().map(|v| v * 0.08).collect();
        assert!(judge(&clip(quiet), floor, false).unwrap_err().contains("quiet"));
        let loud: Vec<f32> = talk.iter().map(|v| (v * 40.0).clamp(-1.0, 1.0)).collect();
        assert!(judge(&clip(loud), floor, false).unwrap_err().contains("clipped"));
    }

    /// `x` scaled so that its talking sits near `db` dBFS.
    fn at_level(x: &[f32], db: f32) -> Vec<f32> {
        let talk = &x[(QUIET_SECS * SR as f32) as usize..];
        let now = crate::dsp::rms_db(&talk[..(0.2 * SR as f32) as usize]);
        x.iter().map(|v| v * crate::dsp::lin(db - now)).collect()
    }

    #[test]
    fn a_soft_line_and_a_soft_voice_in_a_quiet_room_are_accepted() {
        let x = speech(QUIET_SECS + 4.0);
        let talk = |db| clip(at_level(&x, db)[(QUIET_SECS * SR as f32) as usize..].to_vec());
        // The soft line may be quieter than the others.
        assert!(judge(&talk(-50.0), -66.0, false).is_err());
        assert!(judge(&talk(-50.0), -66.0, true).is_ok());
        assert!(judge(&talk(-58.0), -80.0, true).is_err());
        // A soft voice far above a quiet room is usable; in a louder room it is not.
        assert!(judge(&talk(-47.0), -85.0, false).is_ok());
        assert!(judge(&talk(-47.0), -66.0, false).is_err());
        assert!(!analyze::too_quiet(-44.0, -50.0), "as before above -45");
    }

    #[test]
    fn a_long_pause_in_a_line_does_not_end_it() {
        // Half a line, 2.5 s of pause, the other half, then silence.
        let talk = &speech(QUIET_SECS + 2.0)[(QUIET_SECS * SR as f32) as usize..];
        let gap = |secs: f32| vec![0.0005f32; (secs * SR as f32) as usize];
        let x = [talk, &gap(2.5), talk, &gap(5.0)].concat();
        let (hop, mut pause) = (SR as usize / 50, LineStop::default());
        let at = x
            .chunks(hop)
            .position(|c| pause.tick(crate::dsp::rms_db(c), -66.0, 0.02))
            .map(|i| i as f32 * 0.02)
            .expect("it does stop");
        assert!(at > 6.5 && at < 10.0, "{at}");
        assert!(ANY_LANGUAGE.contains("Any language"));
    }

    #[test]
    fn a_deep_voice_keeps_its_lows_under_a_built_in_profile() {
        let low = |f0| {
            examine_take(
                &one_mic(),
                MIX,
                clip(crate::analyze::tests::after_quiet(voice(f0, 12.0, None))),
            )
        };
        let mut bright = Settings {
            hpf_hz: 140.0,
            ..Default::default()
        };
        bright.macros.presence.gain_db = 6.0;
        bright.macros.air.gain_db = 3.0;
        let choice = |id: &str| vec![(id.to_string(), "Bright".to_string(), bright)];
        let c = one_mic();
        let mut take = low(90.0);
        // Make the profile clearly better, so it is the one proposed.
        let mut lp = Biquad::new(Coefs::new(Kind::LowPass, SR as f32, 1500.0, 0.707, 0.0));
        let dull: Vec<f32> = take.clip.mics[0].iter().map(|v| lp.tick(*v)).collect();
        take = examine_take(&c, MIX, clip(dull));
        let p = plan(&c, MIX, &take, &choice("builtin:bright"));
        assert!(p.base.is_some(), "{:?} vs {}", p.ranked, p.now.score);
        assert!(p.full.settings.hpf_hz <= 100.0, "{}", p.full.settings.hpf_hz);
        assert!(commands(&c, MIX, &p).iter().any(|s| s.contains("hpf_hz=80")));
        // A user's own profile is theirs.
        let p = plan(&c, MIX, &take, &choice("user:bright"));
        assert_eq!(p.full.settings.hpf_hz, 140.0);
    }

    #[test]
    fn a_quiet_voice_gets_a_lower_speech_threshold() {
        let c = one_mic();
        let x = at_level(&speech(20.0), -43.0);
        let x: Vec<f32> = x
            .iter()
            .enumerate()
            .map(|(i, v)| if i < SR as usize * 3 { v * 0.05 } else { *v })
            .collect();
        let take = examine_take(&c, MIX, clip(x));
        let p = plan(&c, MIX, &take, &[]);
        assert!(
            p.full.settings.min_speech_db < -55.0,
            "{} {:?}",
            p.full.settings.min_speech_db,
            take.m.speech_db
        );
        assert!(commands(&c, MIX, &p).iter().any(|s| s.contains("min_speech_db=")));
    }

    #[test]
    fn an_ordinary_voice_is_tuned_as_before() {
        let c = one_mic();
        for f0 in [120.0, 210.0] {
            let x = crate::analyze::tests::after_quiet(voice(f0, 12.0, None));
            let take = examine_take(&c, MIX, clip(x));
            let p = plan(&c, MIX, &take, &builtins());
            assert_eq!(p.full.settings.min_speech_db, -52.0, "{f0}");
            assert!(!p.steps.iter().any(|s| s.fix.aim == Aim::Voice), "{f0}");
            // Every built-in is ranked as it ships: nothing eased.
            for (id, _, voice) in builtins() {
                let score = p.ranked.iter().find(|r| r.0 == id).unwrap().2;
                assert_eq!(score, render(&c, MIX, &take, Some(voice)).score, "{f0} {id}");
            }
        }
    }

    #[test]
    fn lines_join_into_one_take_and_the_last_can_be_redone() {
        let mut t = Takes::default();
        t.push("room", clip(vec![0.1; 480]));
        t.push("read", clip(vec![0.2; 960]));
        t.push("s", clip(vec![0.3; 960]));
        assert_eq!(t.clip().mics[0].len(), 480 + 960 * 2);
        assert!(t.has("s") && !t.has("pb"));
        assert_eq!(t.clip().mics[0][0], 0.0, "faded in");
        t.drop_last();
        assert_eq!(t.clip().mics[0].len(), 480 + 960);
        assert!(!t.has("s"));
    }

    #[test]
    fn a_short_take_asks_for_more_and_never_twice() {
        let c = one_mic();
        let x = speech(QUIET_SECS + 9.0);

        let take = examine_take(&c, MIX, clip(x.clone()));
        let p = plan(&c, MIX, &take, &[]);
        let mut t = Takes::default();
        t.push("room", clip(x));
        let u = unsure(&take, &p, &t);
        assert!(u.contains(&4), "free talk for a short take: {u:?}");
        assert!(u.len() <= 2);
        t.push(DRILLS[4].0, clip(vec![0.0; 10]));
        assert!(!unsure(&take, &p, &t).contains(&4), "not again once recorded");
        for i in 0..DRILLS.len() {
            assert_eq!(drill_lines(i).len(), 2);
        }
    }

    #[test]
    fn apply_and_undo_round_trip() {
        let dir = std::env::temp_dir().join(format!("micmic-doctor-{}", std::process::id()));
        let store = Store::new(dir.clone());
        let mut c = one_mic();
        c.settings.hpf_hz = 90.0;
        store.save_control(&c).unwrap();
        let mut s = c.settings;
        s.hpf_hz = 120.0;
        let lines = save(&store, "", s, String::new()).unwrap();
        assert!(lines.iter().any(|l| l.starts_with("hpf_hz")), "{lines:?}");
        assert_eq!(store.load_control().settings.hpf_hz, 120.0);
        assert!(store.load_control().voice);
        undo(&store).unwrap();
        let back = store.load_control();
        assert_eq!(back.settings.hpf_hz, 90.0);
        assert_eq!(back.voice, c.voice);
        assert!(undo(&store).is_err(), "nothing left to undo");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn suggestions_become_shell_words() {
        let ch = vec![
            analyze::Change {
                path: "denoise.mode".into(),
                value: json!("rnnoise"),
            },
            analyze::Change {
                path: "denoise.amount".into(),
                value: json!(85.0),
            },
            analyze::Change {
                path: "eq.2".into(),
                value: json!({"on": true}),
            },
        ];
        assert_eq!(
            set_args(&ch),
            "denoise.mode=rnnoise denoise.amount=85.0 eq.2='{\"on\":true}'"
        );
    }
}
