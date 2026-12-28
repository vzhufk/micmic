//! What is read, when a line ends by itself and whether it can be used.

use super::*;
use crate::analyze;
use crate::take::Clip;

/// Longest single line, seconds.
pub const MAX_LINE_SECS: f32 = 20.0;
/// A line stops by itself after this much silence once you have talked.
pub const AUTO_STOP_SECS: f32 = 3.0;

/// When a line ends by itself: a long pause after you have talked. Long, so slow
/// readers and people who stutter are not cut off.
#[derive(Default)]
pub struct LineStop {
    talked: f32,
    quiet: f32,
}

impl LineStop {
    /// Take in `dt` seconds at `level` dBFS over a room at `floor`; true to stop.
    pub fn tick(&mut self, level: f32, floor: f32, dt: f32) -> bool {
        if level > (floor + 12.0).max(-55.0) {
            self.talked += dt;
            self.quiet = 0.0;
        } else {
            self.quiet += dt;
        }
        self.talked > 0.8 && self.quiet > AUTO_STOP_SECS
    }
}

/// One line to read: (label, text, how to read it). The label names the set it
/// belongs to.
pub type LineSpec = (&'static str, &'static str, &'static str);

pub fn base_lines() -> Vec<LineSpec> {
    PHRASES.iter().map(|(text, how)| ("read", *text, *how)).collect()
}

/// One extra set: (label, what it checks, two lines with how to read them).
pub type Drill = (&'static str, &'static str, [(&'static str, &'static str); 2]);

/// Short sets for sounds the doctor is not sure about.
pub const DRILLS: [Drill; 5] = [
    (
        "s",
        "\"s\", \"sh\" and \"z\" sounds",
        [
            (
                "Sister Susie sits and sews soft silk sashes.",
                "clearly, not softer than usual",
            ),
            (
                "Six sharp shoes and seven zesty zebras.",
                "your normal call voice",
            ),
        ],
    ),
    (
        "pb",
        "pops from \"p\" and \"b\"",
        [
            (
                "Pick up the paper and put back the purple box.",
                "at your usual distance",
            ),
            ("Big bold puppies bounce by the pond.", "your normal call voice"),
        ],
    ),
    (
        "vowels",
        "vowels and overall tone",
        [
            ("Ah... ee... oo... oh... eh...", "hold each about a second"),
            (
                "I owe you an apple and an orange, if you are hungry.",
                "your normal call voice",
            ),
        ],
    ),
    (
        "nasal",
        "\"m\", \"n\" and \"ng\" sounds",
        [
            (
                "Many men met in the morning, humming a melody.",
                "your normal call voice",
            ),
            (
                "Nine nice singing nannies, nodding along.",
                "your normal call voice",
            ),
        ],
    ),
    (
        "talk",
        "free talk",
        [
            (
                "Say a few sentences about your day, as on a call.",
                "no script: just talk",
            ),
            ("Now say what you plan to do next week.", "no script: just talk"),
        ],
    ),
];

pub fn drill_lines(i: usize) -> Vec<LineSpec> {
    let (label, _, lines) = &DRILLS[i];
    lines.iter().map(|(text, how)| (*label, *text, *how)).collect()
}

/// Sets worth recording because a reading sits too close to its limit to call, or
/// the take is short: at most two, not ones already recorded.
pub fn unsure(take: &Take, plan: &Plan, takes: &Takes) -> Vec<usize> {
    let now = &plan.now.m;
    let near = |key: &str| {
        now.regions
            .iter()
            .find(|r| r.key == key)
            .is_some_and(|r| (r.diff_db.abs() - analyze::limit(key)).abs() < 1.5)
    };
    let wants = [
        !take.m.narrowband && (now.sibilance_db + 10.0).abs() < 2.5,
        (2.0..8.0).contains(&take.m.plosives_per_min),
        ["warmth", "mud", "boxy", "presence"].iter().any(|k| near(k)),
        near("nasal"),
        take.m.speech_seconds < 15.0,
    ];
    wants
        .iter()
        .enumerate()
        .filter(|(i, w)| **w && !takes.has(DRILLS[*i].0))
        .map(|(i, _)| i)
        .take(2)
        .collect()
}

/// The take so far, part by part: the room first, then each line kept.
#[derive(Default)]
pub struct Takes {
    mics: Vec<Vec<f32>>,
    names: Vec<String>,
    rates: Vec<u32>,
    /// (label, first sample) of each part.
    parts: Vec<(String, usize)>,
    /// Level of the room, dBFS.
    pub floor_db: f32,
}

impl Takes {
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    fn len(&self) -> usize {
        self.mics.first().map_or(0, Vec::len)
    }

    pub fn has(&self, label: &str) -> bool {
        self.parts.iter().any(|p| p.0 == label)
    }

    /// Add a part, faded in and out over 10 ms so the joins do not click.
    pub fn push(&mut self, label: &str, clip: Clip) {
        if self.mics.is_empty() {
            self.mics = vec![Vec::new(); clip.mics.len()];
            self.names = clip.names.clone();
            self.rates = clip.rates.clone();
        }
        let start = self.len();
        let fade = (clip.sr * 0.01) as usize;
        for (dst, mut src) in self.mics.iter_mut().zip(clip.mics) {
            let n = src.len();
            for i in 0..fade.min(n / 2) {
                let g = i as f32 / fade as f32;
                src[i] *= g;
                src[n - 1 - i] *= g;
            }
            dst.extend(src);
        }
        self.parts.push((label.into(), start));
    }

    /// Take back the last part.
    pub fn drop_last(&mut self) {
        if let Some((_, start)) = self.parts.pop() {
            for m in &mut self.mics {
                m.truncate(start);
            }
        }
    }

    pub fn clip(&self) -> Clip {
        Clip {
            mics: self.mics.clone(),
            names: self.names.clone(),
            sr: SR as f32,
            rates: self.rates.clone(),
        }
    }
}
/// Whether a recorded line can be used: heard, not clipped, not far too quiet.
pub fn judge(clip: &Clip, floor_db: f32, soft: bool) -> Result<String, String> {
    let hop = (clip.sr * 0.02) as usize;
    let mut best: Option<(f32, f32, usize, f32)> = None;
    for x in &clip.mics {
        let levels: Vec<f32> = x.chunks(hop.max(1)).map(crate::dsp::rms_db).collect();
        let thresh = (floor_db + 10.0).max(-60.0);
        let talk: Vec<f32> = levels.into_iter().filter(|l| *l > thresh).collect();
        let secs = talk.len() as f32 * hop as f32 / clip.sr;
        let level = if talk.is_empty() {
            -120.0
        } else {
            10.0 * (talk.iter().map(|d| 10f32.powf(d / 10.0)).sum::<f32>() / talk.len() as f32).log10()
        };
        let mut run = 0;
        let mut clips = 0;
        for v in x {
            run = if v.abs() >= 0.99 { run + 1 } else { 0 };
            if run == 3 {
                clips += 1;
            }
        }
        let peak = crate::dsp::db(x.iter().fold(0.0f32, |a, v| a.max(v.abs())));
        if best.is_none_or(|b| level > b.1) {
            best = Some((secs, level, clips, peak));
        }
    }
    let (secs, level, clips, _) = best.unwrap_or((0.0, -120.0, 0, -120.0));
    if secs < 0.6 {
        Err("I hardly heard you. Is the mic muted, or far away?".into())
    } else if clips > 0 {
        Err("Too loud: it clipped. Lower the mic's input level or lean back a little.".into())
    } else if if soft {
        level < SOFT_MIN_DB
    } else {
        analyze::too_quiet(level, floor_db)
    } {
        Err(format!(
            "Very quiet ({level:.0} dBFS). Move closer or raise the mic's input level."
        ))
    } else {
        Ok(format!("{secs:.1} s of talking, level {level:.0} dBFS"))
    }
}

/// Said before the first line is recorded.
pub const ANY_LANGUAGE: &str =
    "Take your time. Any language is fine: read these lines, or talk as long in your own.";
