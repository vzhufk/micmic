//! Pure rules about the settings being edited (the draft), shared by the terminal
//! screens and the app: what choosing a profile or a mic changes, how a draft is
//! saved over config.json, and how a running micmic proves it took it up.

use crate::check;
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

/// The message after `put_profile`.
pub fn put_note(name: &str, put: &Put) -> String {
    let mut s = format!("Profile: {name}.");
    if put.setup {
        s += " It also set the mics and output.";
    }
    if !put.cleared.is_empty() {
        s += &format!(
            " Also turned off {}'s own profile so only one runs.",
            put.cleared.join(" and ")
        );
    }
    if put.bypass_off {
        s += " Bypass is off.";
    }
    s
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

/// Does the status prove that callers get micmic with `c`, saved at `saved_at`?
/// The name of the microphone to pick, or why not (yet).
pub fn verify(s: Option<&Status>, c: &Control, saved_at: u64) -> Result<String, String> {
    let s = s.ok_or("micmic is not running.")?;
    if s.updated <= saved_at {
        return Err("No sign of life from micmic since saving.".into());
    }
    if !s.waiting.is_empty() {
        return Err(format!("micmic is waiting for devices: {}", s.waiting));
    }
    if !check::reaches_callers(&s.output, &c.out) {
        return Err(format!(
            "micmic plays to {:?}, which callers do not get.",
            s.output
        ));
    }
    if s.muted {
        return Err("micmic is muted: `micmic unmute` turns it on.".into());
    }
    let fixed = (!c.auto && !c.blend).then(|| c.mics.get(c.fixed)).flatten();
    if !applied(s, c) || fixed.is_some_and(|m| m.name != s.mic) {
        return Err("The running micmic has not taken up these settings.".into());
    }
    if s.in_db <= -99.0 {
        return Err(if cfg!(target_os = "macos") {
            "micmic runs but hears only silence: allow the microphone in System Settings > \
             Privacy & Security > Microphone, and check the mic is not muted."
                .into()
        } else {
            "micmic runs but hears only silence: check the mic is not muted and that apps may \
             use it (the system's privacy settings)."
                .into()
        });
    }
    Ok(s.call_mic())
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
