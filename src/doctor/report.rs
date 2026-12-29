//! What the doctor says about a take and its proposal, and the prompt for an AI chat.

use super::*;
use crate::analyze::{self, Measures};
use crate::engine::{Control, MIX};
use crate::options;
use crate::profile::{PRESETS, Profile};
use crate::store::Ranking;
use crate::text;
use serde_json::{Value, json};

pub fn findings_text(take: &Take, plan: &Plan) -> String {
    let mut s = String::new();
    for f in analyze::findings(&take.m, &plan.now.m) {
        s += &format!("  {:<4} {}\n", f.level, f.text);
    }
    for p in take.problems.iter().filter(|p| !p.redo) {
        s += &format!("  note {}\n", p.text);
    }
    s
}

/// `builtin:podcast` -> `podcast`: what `micmic profile use` takes.
fn short_id(id: &str) -> &str {
    id.split_once(':').map_or(id, |x| x.1)
}

/// The profiles that fit the take best, as one line.
fn best_fits(plan: &Plan) -> String {
    let r = Ranking {
        layer: String::new(),
        ranked: plan.ranked.iter().map(|r| (r.0.clone(), r.2)).collect(),
    };
    let best = r.best();
    plan.ranked
        .iter()
        .filter(|x| best.contains(&x.0.as_str()))
        .map(|x| x.1.clone())
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn plan_text(c: &Control, t: u8, plan: &Plan) -> String {
    let mut s = String::new();
    if !plan.ranked.is_empty() {
        s += &format!(
            "  Profiles that fit this take best: {} (marked * in `micmic profile list` and `micmic run`).\n",
            best_fits(plan)
        );
    }
    if plan.is_empty() {
        s += "  Nothing to change: the current settings already suit this take.\n";
        return s;
    }
    if let Some((_, name)) = &plan.base {
        s += &format!("  Start from the profile \"{name}\".\n");
    }
    if plan.steps.is_empty() {
        s += "  No further fixes needed.\n";
    }
    for (i, st) in plan.steps.iter().enumerate() {
        let fx = effect(st.fix.aim, &st.before, &st.after).unwrap_or_default();
        s += &format!("  {}. {:<34} {fx}\n", i + 1, st.fix.title);
    }
    s += &format!(
        "  Overall {:.1} -> {:.1} (lower is better). Strength: normal.\n",
        plan.now.score, plan.full.score
    );
    // One command a line: `&&` does not work in Windows PowerShell 5.
    s += "  Same by hand:\n";
    for cmd in commands(c, t, plan) {
        s += &format!("    {cmd}\n");
    }
    s
}

/// The proposal as micmic commands.
pub(crate) fn commands(c: &Control, t: u8, plan: &Plan) -> Vec<String> {
    let f = flag(c, t);
    let mut v = Vec::new();
    if let Some((id, _)) = &plan.base {
        v.push(format!("micmic profile use {}{f}", short_id(id)));
    }
    let ch: Vec<analyze::Change> = plan.steps.iter().flat_map(|s| s.fix.changes.clone()).collect();
    if !ch.is_empty() {
        v.push(format!("micmic set{f} {}", set_args(&ch)));
    }
    v
}

fn row(name: &str, cols: [String; 3]) -> String {
    format!("  {name:<28} {:>11} {:>11} {:>11}\n", cols[0], cols[1], cols[2])
}

/// The numbers behind the findings: raw mic, current settings, proposal.
pub fn details_text(take: &Take, plan: &Plan, shown: &Render) -> String {
    let ms = [&take.m, &plan.now.m, &shown.m];
    let col = |f: &dyn Fn(&Measures) -> String| [f(ms[0]), f(ms[1]), f(ms[2])];
    let mut s = String::from("\n");
    s += &row("", ["raw".into(), "now".into(), "proposed".into()]);
    s += &row("Talking level (dBFS)", col(&|m| format!("{:.1}", m.speech_db)));
    s += &row("Peak (dBFS)", col(&|m| format!("{:.1}", m.peak_db)));
    s += &row("Room (dBFS)", col(&|m| format!("{:.1}", m.noise_floor_db)));
    s += &row("Voice above room (dB)", col(&|m| format!("{:.1}", m.snr_db)));
    s += &row("\"s\" peaks (dB)", col(&|m| format!("{:.1}", m.sibilance_db)));
    s += &row("Pops a minute", col(&|m| format!("{:.0}", m.plosives_per_min)));
    for (i, r) in take.m.regions.iter().enumerate() {
        s += &row(
            &format!("{} vs speech (dB)", analyze::control_name(r.key)),
            col(&|m| {
                m.regions
                    .get(i)
                    .map_or("-".into(), |r| format!("{:+.1}", r.diff_db))
            }),
        );
    }
    s += &row(
        "Overall (lower is better)",
        [
            "".into(),
            format!("{:.1}", plan.now.score),
            format!("{:.1}", shown.score),
        ],
    );
    if let Some(p) = &take.m.pitch {
        s += &format!(
            "  Pitch {:.0} Hz typical ({:.0}-{:.0} Hz).\n",
            p.median_hz, p.low_hz, p.high_hz
        );
    }
    if !take.m.tones.is_empty() {
        let t: Vec<String> = take.m.tones.iter().map(|t| format!("{:.0} Hz", t.hz)).collect();
        s += &format!("  Steady tones in the pauses: {}.\n", t.join(", "));
    }
    s += &format!(
        "  {:.0} s recorded, {:.0} s of talking. Tone is against an average speech spectrum: trust your ears over it.\n",
        take.m.seconds, take.m.speech_seconds
    );
    s
}

/// Changes as `KEY=VALUE` words, quoted for a shell where needed.
pub(crate) fn set_args(changes: &[analyze::Change]) -> String {
    changes
        .iter()
        .map(|c| match &c.value {
            Value::String(s) => format!("{}={s}", c.path),
            Value::Object(_) => format!("{}='{}'", c.path, c.value),
            v => format!("{}={v}", c.path),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A prompt for any AI chat: what micmic is, how to change it from the command
/// line, every option with its range, the profiles, the current settings, the
/// doctor's own proposal, and last the measurements.
pub fn prompt(c: &Control, t: u8, take: &Take, plan: &Plan) -> String {
    let target = flag(c, t);
    let presets: String = PRESETS
        .iter()
        .filter_map(|(slug, text)| Profile::parse(text).ok().map(|p| (slug, p)))
        .map(|(slug, p)| format!("- {slug}: {}\n", p.description))
        .collect();
    let proposal = if plan.is_empty() {
        "(no change: the current settings already suit the take)".to_string()
    } else {
        commands(c, t, plan).join("\n")
    };
    let problems: String = take.problems.iter().map(|p| format!("- {}\n", p.text)).collect();
    let setup = json!({
        "mode": if c.blend { "overlay" } else if c.auto { "auto" } else { "fixed" },
        "mics": c.mics.len(),
    });
    let on = c.layer(t).is_some_and(|l| l.2);
    format!(
        r#"I use micmic, an open-source command-line voice processor, between my microphone and my call apps. Please suggest settings that make my voice clear and pleasant on calls. Explain each change in one short line.

## How micmic is configured
- Layers: each mic has its own voice settings, then the mics are mixed (auto picks the clearest), then the "mixed mic" layer processes what goes out. I am tuning {layer}.
- Change a setting (applies live): micmic set{target} KEY=VALUE [KEY=VALUE ...]
- Start from a built-in profile: micmic profile use NAME{target}
- Save the result as my own profile: micmic profile save "My voice"{target}
- Undo by going back to a profile, e.g. micmic profile use neutral{target}
- A whole profile can also be imported from a JSON file with micmic profile import FILE, in this form:
  {{"format":"micmic-profile","version":1,"name":"...","description":"...","voice":{{ KEY: VALUE, ... }}}}
  where "voice" holds only the keys that differ from the defaults (nested as in the dotted keys).

Voice chain, in order: {chain}

## Settings (KEY, allowed range, meaning)
{table}
## Built-in profiles
{presets}
## My current settings for this layer (KEY = VALUE){off}
{current}
## micmic's own proposal (tested on my recording: each fix was kept only if it measured better)
{proposal}

## Measurements
I read five test lines after {quiet} s of silence. "raw" is the microphone with all processing off, "now" is with my current settings, "proposed" with micmic's proposal. Tone values are relative to an average speech spectrum (Byrne 1994), overall level removed. Sample rate {sr} Hz.
{problems}{measures}

## What I need from you
Be conservative: few changes, cuts of at most 6 dB, boosts of at most 3 dB, cut before you boost, leave the fx.* voice effects alone unless I ask for them, and do not boost what is missing because of the microphone itself (for example above 8 kHz on a narrow-band mic). Clipping and a very quiet raw level are fixed at the mic or in the system sound settings, not here; say so if you see them.
Answer with:
1. One short paragraph on how my voice and room sound now.
2. One shell code block with the micmic commands to run, in order. Use only the keys listed above. Start with a built-in profile if one fits.
3. What to listen for to judge whether it worked.
"#,
        layer = if t == MIX {
            "the mixed mic (the output)".to_string()
        } else {
            format!("one mic ({})", c.mics[t as usize].name)
        },
        chain = options::CHAIN,
        table = options::table(options::VOICE),
        off = if on {
            ""
        } else {
            " (processing is off for this layer now)"
        },
        current = text::settings_lines(&plan.from, false),
        quiet = QUIET_SECS,
        sr = SR,
        measures = serde_json::to_string_pretty(&json!({
            "raw": analyze::measures_json(&take.m),
            "now": analyze::measures_json(&plan.now.m),
            "proposed": analyze::measures_json(&plan.full.m),
            "setup": setup,
        }))
        .unwrap_or_default(),
    )
}
