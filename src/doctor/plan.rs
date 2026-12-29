//! Rendering the take and building the proposal.

use super::*;
use crate::analyze::{self, Aim, Measures, Suggestion};
use crate::dsp::Settings;
use crate::dsp::denoise::Mode;
use crate::dsp::fx::Fx;
use crate::engine::{self, Control, MIX};
#[cfg(test)]
use crate::profile::{PRESETS, Profile};
use crate::store::Store;
use crate::take::Clip;
use serde_json::json;
use std::sync::Arc;

/// Render the raw take (every chain off), find the talking, measure, check.
pub fn examine_take(c: &Control, t: u8, clip: Clip) -> Take {
    let clip = Arc::new(clip);
    let mut bare = c.clone();
    bare.voice = false;
    for m in &mut bare.mics {
        m.voice = false;
    }
    let raw = engine::render(&bare, clip.clone(), t);
    let seg = analyze::segment(&raw, clip.sr, QUIET_SECS);
    let mut m = analyze::measure(&raw, clip.sr, &seg, true);
    // A mic sampled at 16 kHz or less has nothing above 8 kHz, whatever the resampler left.
    if clip.rates.iter().any(|r| *r <= 16000) {
        m.narrowband = true;
    }
    let problems = analyze::check(&m, &seg);
    Take {
        clip,
        seg,
        raw,
        m,
        problems,
    }
}

/// Render the take with the layer as it is (`None`) or with `settings`, chain on.
pub fn render(c: &Control, t: u8, take: &Take, settings: Option<Settings>) -> Render {
    let mut pc = c.clone();
    if let (Some(s), Some((ls, _, on))) = (settings, pc.layer_mut(t)) {
        *ls = s;
        *on = true;
    }
    let audio = engine::render(&pc, take.clip.clone(), t);
    let settings = pc.layer(t).map(|l| *l.0).unwrap_or_default();
    // Effects are a matter of taste: heard, but left out of what is measured.
    let plain = settings.fx != Fx::default();
    if let (true, Some((ls, _, _))) = (plain, pc.layer_mut(t)) {
        ls.fx = Fx::default();
    }
    let dry = plain.then(|| engine::render(&pc, take.clip.clone(), t));
    let mut m = analyze::measure(dry.as_ref().unwrap_or(&audio), take.clip.sr, &take.seg, false);
    m.narrowband |= take.m.narrowband;
    let score = analyze::score(&m);
    Render {
        settings,
        audio,
        m,
        score,
    }
}

/// The user's own gains and effects, which no profile or fix should drop.
fn keep_own(from: &Settings, to: &mut Settings) {
    to.input_gain_db = from.input_gain_db;
    to.output_gain_db = from.output_gain_db;
    to.fx = from.fx;
}

/// Another active layer already suppresses noise: a second suppressor only adds
/// artefacts.
fn denoise_elsewhere(c: &Control, t: u8) -> bool {
    let on = |voice: bool, s: &Settings| voice && s.denoise.mode != Mode::Off;
    (t != MIX && on(c.voice, &c.settings))
        || c.mics
            .iter()
            .enumerate()
            .any(|(i, m)| i != t as usize && m.on && on(m.voice, &m.settings))
}

/// A profile to try: (id, name, voice settings).
pub type Choice = (String, String, Settings);

/// Every profile, built-in and the user's own.
pub fn choices(store: &Store) -> Vec<Choice> {
    store
        .list()
        .into_iter()
        .filter_map(|e| store.load(&e.id).ok().map(|p| (e.id, p.name, p.voice)))
        .collect()
}

/// The built-in profiles only.
#[cfg(test)]
pub fn builtins() -> Vec<Choice> {
    PRESETS
        .iter()
        .filter_map(|(slug, text)| {
            Profile::parse(text)
                .ok()
                .map(|p| (format!("builtin:{slug}"), p.name, p.voice))
        })
        .collect()
}

/// The highest low cut a built-in profile may bring to a deep voice. The score does
/// not look under 160 Hz, so it would not notice the voice being thinned.
fn low_cut_cap(pitch: Option<&analyze::Pitch>) -> Option<f32> {
    pitch
        .filter(|p| p.median_hz < DEEP_PITCH_HZ)
        .map(|p| ((p.low_hz * 0.9 / 5.0).floor() * 5.0).max(80.0))
}

/// A lower speech threshold for a quiet voice, so soft words are not taken for the
/// room: 15 dB under the voice, but 10 dB over the room. None when `now` will do.
fn speech_threshold(m: &Measures, now: f32) -> Option<f32> {
    let want = (m.speech_db - 15.0)
        .max(m.noise_floor_db + 10.0)
        .round()
        .max(-70.0);
    (m.speech_db < QUIET_VOICE_DB && want < now - 1.0).then_some(want)
}

/// The proposal: start from the current settings or a profile that clearly beats
/// them, then try each fix in chain order on the same take and keep it only if it
/// helps. Tone fixes that overshoot are tried again at half size.
pub fn plan(c: &Control, t: u8, take: &Take, profiles: &[Choice]) -> Plan {
    let now = render(c, t, take, None);
    let on = c.layer(t).is_some_and(|l| l.2);
    let from = if on { now.settings } else { Settings::default() };
    let start = if on {
        now.clone()
    } else {
        render(c, t, take, Some(from))
    };

    let cap = low_cut_cap(take.m.pitch.as_ref());
    let mut tried: Vec<(String, String, Render)> = std::thread::scope(|scope| {
        let jobs: Vec<_> = profiles
            .iter()
            .map(|(id, name, voice)| {
                let mut voice = *voice;
                keep_own(&from, &mut voice);
                if let Some(cap) = cap.filter(|_| id.starts_with("builtin:")) {
                    voice.hpf_hz = voice.hpf_hz.min(cap);
                }
                scope.spawn(move || (id.clone(), name.clone(), render(c, t, take, Some(voice))))
            })
            .collect();
        jobs.into_iter().filter_map(|j| j.join().ok()).collect()
    });
    tried.sort_by(|a, b| a.2.score.total_cmp(&b.2.score));
    let ranked = tried
        .iter()
        .map(|(id, name, r)| (id.clone(), name.clone(), r.score))
        .collect();
    let (base, mut cur) = match tried.into_iter().next() {
        Some((id, name, r)) if r.score < start.score - PRESET_MARGIN => (Some((id, name)), r),
        _ => (None, start),
    };

    // `micmic profile use` would drop these: say them too.
    let own: Vec<analyze::Change> = base
        .as_ref()
        .and_then(|(id, _)| profiles.iter().find(|p| &p.0 == id))
        .map(|p| {
            let mut kept = p.2;
            keep_own(&from, &mut kept);
            changes_between(&p.2, &kept)
        })
        .unwrap_or_default();
    let elsewhere = denoise_elsewhere(c, t);
    let start = cur.settings;
    let mut steps: Vec<Step> = Vec::new();
    // `micmic profile use` brings the profile's own low cut: say the eased one too.
    let eased = base.as_ref().filter(|(id, _)| {
        profiles
            .iter()
            .any(|p| &p.0 == id && p.2.hpf_hz > cur.settings.hpf_hz)
    });
    if eased.is_some() && cap.is_some() {
        steps.push(Step {
            fix: Suggestion {
                title: format!("Low cut eased to {:.0} Hz", cur.settings.hpf_hz),
                why: "Your voice is deep: the profile's low cut would thin it.".into(),
                changes: vec![analyze::Change {
                    path: "hpf_hz".into(),
                    value: json!(cur.settings.hpf_hz),
                }],
                aim: Aim::Voice,
            },
            before: cur.m.clone(),
            after: cur.m.clone(),
        });
    }
    if !own.is_empty() {
        steps.push(Step {
            fix: Suggestion {
                title: "Keep your gain and effects".into(),
                why: "They are your choice, not the profile's.".into(),
                changes: own,
                aim: Aim::Voice,
            },
            before: cur.m.clone(),
            after: cur.m.clone(),
        });
    }
    for _ in 0..2 {
        let mut kept = false;
        let mut tried: Vec<Aim> = Vec::new();
        // Ask again after every kept fix: an earlier fix can settle a later one.
        while let Some(fix) = analyze::candidates(&take.m, &cur.m, &cur.settings, elsewhere)
            .into_iter()
            .find(|f| !tried.contains(&f.aim))
        {
            tried.push(fix.aim);
            let Ok(s) = analyze::apply(&cur.settings, &fix.changes) else {
                continue;
            };
            if s == cur.settings {
                continue;
            }
            let mut r = render(c, t, take, Some(s));
            // Kept when it moves what it aims at and the whole is no worse, or when
            // the whole is clearly better.
            let good = |r: &Render| {
                (analyze::helped(fix.aim, &cur.m, &r.m) && r.score <= cur.score + SLACK)
                    || r.score < cur.score - STEP_MARGIN
            };
            if !good(&r) && matches!(fix.aim, Aim::Region(_)) {
                r = render(c, t, take, Some(analyze::blend(&cur.settings, &s, 0.5)));
            }
            if !good(&r) {
                continue;
            }
            let changes = changes_between(&cur.settings, &r.settings);
            match steps.iter_mut().find(|st| st.fix.aim == fix.aim) {
                // A second pass on the same thing: one step, from the first before.
                Some(st) => {
                    for ch in changes {
                        st.fix.changes.retain(|x| x.path != ch.path);
                        st.fix.changes.push(ch);
                    }
                    st.after = r.m.clone();
                }
                None => steps.push(Step {
                    fix: Suggestion { changes, ..fix },
                    before: cur.m.clone(),
                    after: r.m.clone(),
                }),
            }
            cur = r;
            kept = true;
        }
        if !kept {
            break;
        }
    }
    if let Some(db) = speech_threshold(&take.m, cur.settings.min_speech_db) {
        let mut s = cur.settings;
        s.min_speech_db = db;
        let r = render(c, t, take, Some(s));
        steps.push(Step {
            fix: Suggestion {
                title: format!("Hear speech down to {db:.0} dB"),
                why: "Your voice is quiet: soft words would be taken for the room.".into(),
                changes: changes_between(&cur.settings, &r.settings),
                aim: Aim::Voice,
            },
            before: cur.m.clone(),
            after: r.m.clone(),
        });
        cur = r;
    }
    // Tone steps say how far they move in all.
    for st in &mut steps {
        if let Aim::Region(key) = st.fix.aim {
            let d = analyze::macro_gain(&cur.settings, key) - analyze::macro_gain(&start, key);
            st.fix.title = format!("{} {d:+.1} dB", analyze::control_name(key));
        }
    }
    Plan {
        now,
        from,
        base,
        ranked,
        steps,
        full: cur,
    }
}

/// Every leaf that differs, as changes from `a` to `b`.
fn changes_between(a: &Settings, b: &Settings) -> Vec<analyze::Change> {
    analyze::diff(a, b)
        .into_iter()
        .map(|(path, _, value)| analyze::Change { path, value })
        .collect()
}

/// How a fix moved what it aimed at, in words.
pub(crate) fn effect(aim: Aim, b: &Measures, a: &Measures) -> Option<String> {
    match aim {
        Aim::Noise => Some(format!(
            "room {:.0} -> {:.0} dB below the voice",
            b.snr_db, a.snr_db
        )),
        Aim::Sibilance => Some(format!(
            "\"s\" peaks {:.0} -> {:.0} dB",
            b.sibilance_db, a.sibilance_db
        )),
        Aim::Pops | Aim::Blast => Some(format!(
            "pops {:.0} -> {:.0} a minute",
            b.plosives_per_min, a.plosives_per_min
        )),
        Aim::Region(key) => {
            let r = |m: &Measures| {
                m.regions
                    .iter()
                    .find(|r| r.key == key)
                    .map(|r| (r.name, r.diff_db))
            };
            let ((name, x), (_, y)) = (r(b)?, r(a)?);
            Some(format!("{} {x:+.0} -> {y:+.0} dB", name.to_lowercase()))
        }
        Aim::Hum | Aim::Voice => None,
    }
}

/// Seconds of each version played when listening.
pub const LISTEN_SECS: f32 = 8.0;
/// Level both versions are played at, so the louder one does not win by being louder.
pub const LISTEN_DB: f32 = -20.0;

/// The few seconds of `r` to listen to, from the first talking, level-matched.
pub fn excerpt(take: &Take, r: &Render) -> Vec<f32> {
    let sr = take.clip.sr;
    let first = take.seg.speech.iter().position(|s| *s).unwrap_or(0) * take.seg.hop;
    let end = (first + (LISTEN_SECS * sr) as usize).min(r.audio.len());
    let g = crate::dsp::lin(LISTEN_DB - r.m.speech_db);
    let mut v: Vec<f32> = r.audio[first.min(end)..end].iter().map(|x| x * g).collect();
    let peak = v.iter().fold(0.0f32, |a, x| a.max(x.abs()));
    if peak > 0.95 {
        v.iter_mut().for_each(|x| *x *= 0.95 / peak);
    }
    v
}
