//! A layer's settings as words: `key=value`, grouped by stage of the voice chain.

use crate::dsp::Settings;
use serde_json::Value;

/// Every leaf as (path, value).
pub fn flatten(v: &Value) -> Vec<(String, Value)> {
    fn walk(p: &str, v: &Value, out: &mut Vec<(String, Value)>) {
        let join = |k: &str| {
            if p.is_empty() {
                k.to_string()
            } else {
                format!("{p}.{k}")
            }
        };
        match v {
            Value::Object(o) => o.iter().for_each(|(k, x)| walk(&join(k), x, out)),
            Value::Array(a) => a
                .iter()
                .enumerate()
                .for_each(|(i, x)| walk(&join(&i.to_string()), x, out)),
            _ => out.push((p.to_string(), v.clone())),
        }
    }
    let mut out = Vec::new();
    walk("", v, &mut out);
    out
}

pub fn show_value(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => {
            let f = n.as_f64().unwrap_or_default();
            format!("{}", (f * 100.0).round() / 100.0)
        }
        _ => v.to_string(),
    }
}

/// The voice chain in signal order, and the keys of each stage (a name covers all
/// keys under it). EQ cuts and boosts share their keys, so they are listed once.
pub const STAGES: [(&str, &[&str]); 12] = [
    ("input gain", &["input_gain_db"]),
    ("high-pass", &["hpf_hz"]),
    ("de-popper", &["depop.on", "depop.thresh_db", "depop.max_db"]),
    ("denoise", &["denoise.mode", "denoise.amount"]),
    (
        "EQ",
        &[
            "macros.warmth",
            "macros.mud",
            "macros.boxy",
            "macros.nasal",
            "macros.presence",
            "macros.air",
            "eq",
        ],
    ),
    (
        "expander",
        &[
            "gate_margin_db",
            "gate_depth_db",
            "expander_ratio",
            "min_speech_db",
        ],
    ),
    ("auto-level", &["target_db", "max_gain_db", "max_cut_db"]),
    (
        "compressor",
        &[
            "comp_thresh_db",
            "comp_ratio",
            "comp_knee_db",
            "comp_attack_ms",
            "comp_release_ms",
        ],
    ),
    (
        "de-esser",
        &["deess.on", "deess.freq_hz", "deess.thresh_db", "deess.max_db"],
    ),
    (
        "effects",
        &[
            "fx.pitch_st",
            "fx.formant_st",
            "fx.reverb_pct",
            "fx.echo_pct",
            "fx.echo_ms",
        ],
    ),
    ("output", &["output_gain_db"]),
    ("limiter", &["ceiling_db"]),
];

/// A layer's settings as `key=value` words (each one fits `micmic set`), by stage.
/// Unless `all`, EQ bands that are off and emphasis centres left at their default
/// are left out.
pub fn settings_lines(s: &Settings, all: bool) -> String {
    const LABEL: usize = 14;
    const WIDTH: usize = 80;
    let v = serde_json::to_value(s).unwrap_or_default();
    let d = serde_json::to_value(Settings::default()).unwrap_or_default();
    let hidden = |path: &str, x: &Value| match path.split('.').collect::<Vec<_>>()[..] {
        ["eq", i, _] => lookup(&v, &format!("eq.{i}.on")) == Some(&Value::Bool(false)),
        ["macros", _, "freq_hz"] => lookup(&d, path) == Some(x),
        _ => false,
    };
    let mut out = String::new();
    for (stage, keys) in STAGES {
        let mut line = format!("  {stage:<w$}", w = LABEL - 2);
        let mut empty = true;
        for key in keys {
            let Some(at) = lookup(&v, key) else { continue };
            let leaves = flatten(at).into_iter().map(|(p, x)| match p.as_str() {
                "" => (key.to_string(), x),
                _ => (format!("{key}.{p}"), x),
            });
            for (path, x) in leaves.filter(|(p, x)| all || !hidden(p, x)) {
                let word = format!("{path}={}", show_value(&x));
                if !empty && line.len() + 1 + word.len() > WIDTH {
                    out.push_str(&line);
                    out.push('\n');
                    line = " ".repeat(LABEL);
                } else if !empty {
                    line.push(' ');
                }
                line.push_str(&word);
                empty = false;
            }
        }
        if !empty {
            out.push_str(&line);
            out.push('\n');
        }
    }
    out
}

/// The value at a dotted path.
pub fn lookup<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(v, |at, seg| match at {
        Value::Object(o) => o.get(seg),
        Value::Array(a) => seg.parse::<usize>().ok().and_then(|i| a.get(i)),
        _ => None,
    })
}
