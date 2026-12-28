//! Pure rules about the settings being edited (the draft), for the app and the keys
//! of `micmic run`: what choosing a profile or a mic changes, how a draft is
//! saved over config.json, and how a running micmic proves it took it up.

use crate::devices::{self, is_cable};
use crate::engine::{Control, MAX_MICS, MicCfg};
use crate::profile::Profile;
use crate::service::Status;
use crate::store::{self, Store};
use serde_json::Value;

// --- The draft: pure changes to a Control ---

/// What putting a profile on the mixed mic changed besides its voice.
#[derive(Debug, Default, PartialEq)]
pub struct Put {
    /// The profile also set the mics, mixing and output.
    pub setup: bool,
    /// Mics whose own voice chain was turned off.
    pub cleared: Vec<String>,
    /// Bypass was on and is off now.
    pub bypass_off: bool,
}

/// Put a profile (`None`: no processing) on the mixed mic, the one layer callers hear
/// from the home screen. Every mic's own chain goes off, so only one profile runs,
/// and bypass goes off, so it is heard.
pub fn put_profile(c: &mut Control, chosen: Option<(&str, &Profile)>) -> Put {
    let setup = match chosen {
        Some((id, p)) => {
            p.apply(c);
            c.profile = id.to_string();
            p.setup.is_some()
        }
        None => {
            c.voice = false;
            c.profile.clear();
            false
        }
    };
    let mut cleared = Vec::new();
    for m in c.mics.iter_mut().filter(|m| m.voice) {
        m.voice = false;
        cleared.push(m.name.clone());
    }
    Put {
        setup,
        cleared,
        bypass_off: std::mem::replace(&mut c.bypass, false),
    }
}

/// Use one mic (`None`: the clearest automatically). A connected mic micmic does
/// not know yet is added, out of the mix.
pub fn put_mic(c: &mut Control, mic: Option<&str>) -> Result<(), String> {
    let Some(name) = mic else {
        (c.auto, c.blend) = (true, false);
        return Ok(());
    };
    let k = match c.mics.iter().position(|m| m.name == name) {
        Some(k) => k,
        None if c.mics.len() < MAX_MICS => {
            c.mics.push(MicCfg {
                name: name.to_string(),
                on: false,
                ..Default::default()
            });
            c.mics.len() - 1
        }
        None => {
            return Err(format!(
                "micmic takes up to {MAX_MICS} mics; drop one with `micmic setup mics=...`."
            ));
        }
    };
    (c.auto, c.blend, c.fixed) = (false, false, k);
    Ok(())
}

/// The mic after the one in use, in the order: automatic, then each connected mic.
pub fn next_mic(c: &Control, real: &[String]) -> Option<String> {
    let cur = if c.auto || c.blend {
        None
    } else {
        c.mics
            .get(c.fixed)
            .and_then(|m| real.iter().position(|n| *n == m.name))
    };
    match cur {
        Some(i) => real.get(i + 1).cloned(),
        None => real.first().cloned(),
    }
}

/// Outputs to offer for callers: the virtual cables call apps can pick as a mic.
/// A BlackHole that micmic's own device stands for is left out: they are one mic.
pub fn output_choices(outs: &[String]) -> Vec<String> {
    let hidden = devices::wrapped(outs);
    outs.iter()
        .filter(|n| devices::is_cable(n) && Some(n.as_str()) != hidden)
        .cloned()
        .collect()
}

/// Same settings (as saved).
pub fn same(a: &Control, b: &Control) -> bool {
    serde_json::to_value(a).ok() == serde_json::to_value(b).ok()
}

/// config.json to write: `disk` as it is now, with every top-level setting the
/// draft changed from `base` (what the draft started from).
pub fn merge(disk: &Control, base: &Control, draft: &Control) -> Control {
    let (Ok(Value::Object(mut d)), Ok(Value::Object(b)), Ok(Value::Object(n))) = (
        serde_json::to_value(disk),
        serde_json::to_value(base),
        serde_json::to_value(draft),
    ) else {
        return draft.clone();
    };
    for (k, v) in n {
        if b.get(&k) != Some(&v) {
            d.insert(k, v);
        }
    }
    let mut c: Control = serde_json::from_value(Value::Object(d)).unwrap_or_else(|_| draft.clone());
    c.fixed = c.fixed.min(c.mics.len().saturating_sub(1));
    c
}

fn mode_word(c: &Control) -> &'static str {
    if c.blend {
        "overlay"
    } else if c.auto {
        "auto"
    } else {
        "fixed"
    }
}

/// Does the running micmic's status show `c` (saved just now)?
pub fn applied(s: &Status, c: &Control) -> bool {
    let own = c.mics.iter().filter(|m| m.voice).map(|m| m.name.as_str());
    s.profile == c.profile
        && s.bypass == c.bypass
        && s.mode == mode_word(c)
        && s.mic_profiles.iter().map(|m| m.mic.as_str()).eq(own)
        && (c.out.is_empty() || !is_cable(&c.out) || !s.waiting.is_empty() || s.output == c.out)
}

/// What the headphone preview runs: the draft, to `phones`, never muted.
pub fn preview_control(draft: &Control, phones: &str, bypass: bool) -> Control {
    Control {
        out: phones.to_string(),
        muted: false,
        bypass,
        ..draft.clone()
    }
}

/// A profile in pick order.
pub struct Pick {
    pub id: String,
    pub name: String,
    pub description: String,
    pub kind: &'static str,
    /// Among the best fits on the last doctor take.
    pub fits: bool,
}

/// Every profile, best fits on the last doctor take first (best first), then the
/// user's own, then the other built-ins.
pub fn picks(store: &Store, ranking: &store::Ranking) -> Vec<Pick> {
    let best = ranking.best();
    let mut v: Vec<Pick> = store
        .list()
        .into_iter()
        .map(|e| Pick {
            fits: best.contains(&e.id.as_str()),
            kind: if e.builtin {
                "built-in"
            } else if e.has_setup {
                "yours+dev"
            } else {
                "yours"
            },
            id: e.id,
            name: e.name,
            description: e.description,
        })
        .collect();
    let rank = |p: &Pick| -> usize {
        match best.iter().position(|b| *b == p.id) {
            Some(i) => i,
            None if p.kind != "built-in" => 10,
            None => 20,
        }
    };
    v.sort_by_key(rank);
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::MicLayer;

    fn control() -> Control {
        Control {
            mics: vec![
                MicCfg {
                    name: "USB Desk Mic".into(),
                    voice: true,
                    profile: "builtin:podcast".into(),
                    ..Default::default()
                },
                MicCfg {
                    name: "Built-in Microphone".into(),
                    ..Default::default()
                },
            ],
            profile: "builtin:neutral".into(),
            bypass: true,
            ..Default::default()
        }
    }

    fn preset(slug: &str) -> Profile {
        let t = crate::profile::PRESETS
            .iter()
            .find(|(s, _)| *s == slug)
            .unwrap()
            .1;
        Profile::parse(t).unwrap()
    }

    #[test]
    fn one_profile_runs_for_callers() {
        let mut c = control();
        let p = preset("podcast");
        let put = put_profile(&mut c, Some(("builtin:podcast", &p)));
        assert_eq!((c.profile.as_str(), c.voice), ("builtin:podcast", true));
        assert_eq!(c.settings, p.voice);
        assert!(c.mics.iter().all(|m| !m.voice), "per-mic chains off");
        assert_eq!(put.cleared, ["USB Desk Mic"]);
        assert!(put.bypass_off && !c.bypass && !put.setup);
        // Again: nothing more to clear.
        let put = put_profile(&mut c, Some(("builtin:podcast", &p)));
        assert_eq!(put, Put::default());
        // None: no processing at all.
        let mut c = control();
        let put = put_profile(&mut c, None);
        assert!(!c.voice && c.profile.is_empty() && c.mics.iter().all(|m| !m.voice));
        assert_eq!(put.cleared.len(), 1);
    }

    #[test]
    fn choosing_a_mic_fixes_it_and_adds_new_ones_out_of_the_mix() {
        let mut c = control();
        c.blend = true;
        put_mic(&mut c, Some("Built-in Microphone")).unwrap();
        assert_eq!((c.auto, c.blend, c.fixed), (false, false, 1));
        put_mic(&mut c, Some("Webcam Mic")).unwrap();
        assert_eq!(c.mics.len(), 3);
        assert_eq!(c.fixed, 2);
        assert!(!c.mics[2].on, "new mic is not mixed in");
        put_mic(&mut c, None).unwrap();
        assert!(c.auto && !c.blend);
        let mut full = Control::default();
        for i in 0..MAX_MICS {
            put_mic(&mut full, Some(&format!("Mic {i}"))).unwrap();
        }
        assert!(put_mic(&mut full, Some("One more")).is_err());

        let real: Vec<String> = ["USB Desk Mic", "Built-in Microphone"].map(String::from).to_vec();
        let mut c = control();
        assert_eq!(
            next_mic(&c, &real).as_deref(),
            Some("USB Desk Mic"),
            "auto -> first"
        );
        put_mic(&mut c, Some("USB Desk Mic")).unwrap();
        assert_eq!(next_mic(&c, &real).as_deref(), Some("Built-in Microphone"));
        put_mic(&mut c, Some("Built-in Microphone")).unwrap();
        assert_eq!(next_mic(&c, &real), None, "last -> automatic");
        assert_eq!(next_mic(&Control::default(), &[]), None);
    }

    #[test]
    fn outputs_for_callers_are_virtual_cables_only() {
        let outs: Vec<String> = [
            "External Headphones",
            "Laptop Speakers",
            "BlackHole 2ch",
            "Microsoft Teams Audio",
            "MicMic",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(output_choices(&outs), ["BlackHole 2ch", "MicMic"]);
        assert!(output_choices(&outs[..2]).is_empty());
        // With micmic's own device over BlackHole, the two are one mic to pick.
        let mac: Vec<String> = ["BlackHole 2ch", "MicMic Virtual Device"]
            .map(String::from)
            .to_vec();
        assert_eq!(output_choices(&mac), ["MicMic Virtual Device"]);
    }

    #[test]
    fn preview_plays_the_draft_to_headphones_only_here() {
        let draft = Control {
            muted: true,
            ..control()
        };
        let p = preview_control(&draft, "External Headphones", false);
        assert_eq!(p.out, "External Headphones");
        assert!(!p.muted && !p.bypass);
        assert_eq!(p.profile, draft.profile);
        assert!(
            p.mics
                .iter()
                .map(|m| &m.name)
                .eq(draft.mics.iter().map(|m| &m.name))
        );
        assert!(preview_control(&draft, "X", true).bypass);
    }

    #[test]
    fn unsaved_changes_are_seen() {
        let base = control();
        let mut draft = base.clone();
        assert!(same(&base, &draft));
        put_mic(&mut draft, Some("Built-in Microphone")).unwrap();
        assert!(!same(&base, &draft));
    }

    #[test]
    fn saving_keeps_what_changed_elsewhere() {
        let base = control();
        let mut draft = base.clone();
        let p = preset("podcast");
        put_profile(&mut draft, Some(("builtin:podcast", &p)));
        // Meanwhile `micmic mute` and `micmic setup out=...` ran.
        let mut disk = base.clone();
        disk.muted = true;
        disk.out = "BlackHole 2ch".into();
        let m = merge(&disk, &base, &draft);
        assert!(m.muted, "kept from disk");
        assert_eq!(m.out, "BlackHole 2ch", "kept from disk");
        assert_eq!(m.profile, "builtin:podcast", "from the draft");
        assert!(m.mics.iter().all(|x| !x.voice) && !m.bypass);
        // The draft's own output wins when it changed it.
        draft.out = "MicMic".into();
        assert_eq!(merge(&disk, &base, &draft).out, "MicMic");
    }

    #[test]
    fn saved_settings_are_seen_in_the_status() {
        let mut c = control();
        let p = preset("podcast");
        put_profile(&mut c, Some(("builtin:podcast", &p)));
        let mut s = Status {
            pid: 1,
            profile: "builtin:neutral".into(),
            mode: "auto".into(),
            output: "BlackHole 2ch".into(),
            call: "BlackHole 2ch".into(),
            mic_profiles: vec![MicLayer {
                mic: "USB Desk Mic".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(!applied(&s, &c), "old profile");
        s.profile = "builtin:podcast".into();
        assert!(!applied(&s, &c), "per-mic chain still on");
        s.mic_profiles.clear();
        assert!(applied(&s, &c));
        c.out = "MicMic".into();
        assert!(!applied(&s, &c), "other output");
        s.output = "MicMic".into();
        assert!(applied(&s, &c));
        put_mic(&mut c, Some("Built-in Microphone")).unwrap();
        assert!(!applied(&s, &c), "mode");
    }
}
