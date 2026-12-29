//! The AI second opinion (F7): the prompt, and reading the pasted answer. The
//! answer is only read for settings; nothing in it is ever run.

use super::tune::lock;
use super::*;
use crate::analyze::{self, Change};
use crate::doctor;
use crate::dsp::Settings;
use crate::engine::MIX;
use crate::profile::{MAX_BYTES, Profile};
use crate::text::{lookup, show_value};
use serde_json::Value;

/// What a pasted answer asks for, on top of `from`.
struct Answer {
    kind: &'static str,
    read: usize,
    settings: Settings,
}

/// One `key=value` on top of `s`; unknown keys and bad values are skipped.
fn set(s: &Settings, key: &str, value: &str) -> Option<Settings> {
    let tree = serde_json::to_value(s).ok()?;
    let value = value.trim_matches(['"', '\'', '`', ',', ';']);
    let value = match lookup(&tree, key)? {
        Value::Number(_) => Value::from(value.parse::<f64>().ok().filter(|v| v.is_finite())?),
        Value::Bool(_) => Value::from(match value {
            "true" | "on" => true,
            "false" | "off" => false,
            _ => return None,
        }),
        Value::String(_) => Value::from(value),
        _ => return None,
    };
    let change = Change {
        path: key.into(),
        value,
    };
    analyze::apply(s, &[change]).ok()
}

fn parse(store: &Store, from: &Settings, text: &str) -> Option<Answer> {
    if text.len() > MAX_BYTES {
        return None;
    }
    // A whole profile, possibly inside other words.
    if let (Some(a), Some(b)) = (text.find('{'), text.rfind('}'))
        && a < b
        && text[a..b].contains("\"voice\"")
        && let Ok(p) = Profile::parse(&text[a..=b])
    {
        return Some(Answer {
            kind: "profile",
            read: 1,
            settings: p.voice.clamped(),
        });
    }
    // `micmic set k=v ...` (also written `k = v`) and `micmic profile use NAME`.
    let mut joined = text.to_string();
    while joined.contains(" =") || joined.contains("= ") {
        joined = joined.replace(" =", "=").replace("= ", "=");
    }
    let words: Vec<&str> = joined.split_whitespace().collect();
    let mut s = *from;
    let (mut read, mut taken, mut setting) = (0, 0, false);
    for (n, word) in words.iter().enumerate() {
        match word.trim_matches('`') {
            "micmic" => setting = false,
            "set" if n > 0 && words[n - 1].ends_with("micmic") => {
                setting = true;
                read += 1;
            }
            "use" if n > 1 && words[n - 1] == "profile" => {
                let name = words.get(n + 1).map_or("", |w| w.trim_matches(['"', '`']));
                if let Some(p) = [crate::store::BUILTIN, crate::store::USER]
                    .iter()
                    .find_map(|k| store.load(&format!("{k}{name}")).ok())
                {
                    s = p.voice;
                    read += 1;
                    taken += 1;
                }
            }
            w if setting => {
                if let Some((k, v)) = w.split_once('=')
                    && let Some(next) = set(&s, k, v)
                {
                    s = next;
                    taken += 1;
                }
            }
            _ => {}
        }
    }
    (taken > 0).then(|| Answer {
        kind: "commands",
        read,
        settings: s.clamped(),
    })
}

fn label(path: &str) -> String {
    match path {
        "hpf_hz" => "Low cut".into(),
        "input_gain_db" => "Input gain".into(),
        "output_gain_db" => "Output level".into(),
        "depop.on" => "De-popper".into(),
        "fx.pitch_st" => "Pitch".into(),
        "fx.formant_st" => "Voice size".into(),
        "fx.reverb_pct" => "Reverb".into(),
        "fx.echo_pct" => "Echo".into(),
        "fx.echo_ms" => "Echo time".into(),
        "comp_ratio" => "Compressor ratio".into(),
        "comp_thresh_db" => "Compressor threshold".into(),
        "target_db" => "Loudness".into(),
        "deess.on" => "De-esser".into(),
        "deess.thresh_db" => "De-esser threshold".into(),
        "denoise.mode" => "Noise cancelling".into(),
        "denoise.amount" => "Noise cancelling amount".into(),
        other => match other.strip_prefix("macros.").and_then(|r| r.split_once('.')) {
            Some((key, "gain_db")) => analyze::control_name(key).into(),
            _ => other.into(),
        },
    }
}

impl App {
    pub fn ai_prompt(&self) -> Result<AiPrompt> {
        let i = self.lock();
        let t = i.tune.as_ref();
        let got = t.and_then(|t| {
            let j = lock(&t.job);
            Some((t.c.clone(), j.take.clone()?, j.plan.clone()?))
        });
        let (c, take, plan) = got.ok_or_else(|| AppError::other("measure a take first"))?;
        Ok(AiPrompt {
            text: doctor::prompt(&c, MIX, &take, &plan),
        })
    }

    /// Read the pasted answer and add it as the option `ai`.
    pub fn ai_read(&self, text: &str) -> Result<AiAnswer> {
        let i = self.lock();
        let t = i.tune.as_ref();
        let t = t.ok_or_else(|| AppError::other("measure a take first"))?;
        let mut j = lock(&t.job);
        let (take, plan) = j
            .take
            .clone()
            .zip(j.plan.clone())
            .ok_or_else(|| AppError::other("measure a take first"))?;
        let found = parse(&self.store, &plan.from, text)
            .ok_or_else(|| AppError::new("T6", "no micmic set lines and no profile in the text"))?;
        let changes = analyze::diff(&plan.from, &found.settings)
            .into_iter()
            .map(|(path, now, suggested)| AiChange {
                label: label(&path),
                now: show_value(&now),
                suggested: show_value(&suggested),
            })
            .collect();
        let r = doctor::render(&t.c, MIX, &take, Some(found.settings));
        j.renders.insert("ai".into(), r);
        j.view.options.retain(|o| o.id != "ai");
        j.view.options.push(TuneOption {
            id: "ai".into(),
            title: "AI commands".into(),
            note: "The changes listed above".into(),
        });
        Ok(AiAnswer {
            kind: found.kind.into(),
            read: found.read,
            changes,
        })
    }
}
