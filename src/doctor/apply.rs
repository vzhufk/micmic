//! Writing a proposal to a layer, and putting back what it replaced.

use super::Undo;
use crate::analyze;
use crate::dsp::Settings;
use crate::engine::{MIX, Res};
use crate::store::Store;

/// Write `settings` to the layer, keeping what was there for `--undo`. Returns the
/// changes as lines.
pub fn save(store: &Store, layer: &str, settings: Settings, profile: String) -> Res<Vec<String>> {
    let mut c = store.load_control();
    let t = if layer.is_empty() {
        MIX
    } else {
        c.target(layer)
            .ok_or_else(|| format!("{layer} is no longer in the config"))?
    };
    let bypassed = std::mem::take(&mut c.bypass);
    let (s, p, on) = c.layer_mut(t).ok_or("no such layer")?;
    let undo = Undo {
        layer: layer.into(),
        voice: *on,
        profile: p.clone(),
        settings: *s,
    };
    std::fs::create_dir_all(store.dir().join("doctor"))?;
    std::fs::write(undo_path(store), serde_json::to_string_pretty(&undo)?)?;
    let mut lines: Vec<String> = Vec::new();
    if !*on {
        lines.push("processing: off -> on".into());
    }
    lines.extend(
        analyze::diff(s, &settings)
            .into_iter()
            .map(|(k, a, b)| format!("{k}: {a} -> {b}")),
    );
    *s = settings;
    *p = profile;
    *on = true;
    if bypassed {
        lines.push("bypass: on -> off".into());
    }
    store.save_control(&c)?;
    Ok(lines)
}

fn undo_path(store: &Store) -> std::path::PathBuf {
    store.dir().join("doctor").join("undo.json")
}

/// Put back what the last applied proposal replaced; returns which layer, in words.
pub fn undo(store: &Store) -> Res<String> {
    let path = undo_path(store);
    let text = std::fs::read_to_string(&path)
        .map_err(|_| "nothing to undo: the doctor has not applied anything yet")?;
    let u: Undo = serde_json::from_str(&text)?;
    let mut c = store.load_control();
    let t = if u.layer.is_empty() {
        MIX
    } else {
        c.target(&u.layer)
            .ok_or_else(|| format!("{} is no longer in the config", u.layer))?
    };
    let (s, p, on) = c.layer_mut(t).ok_or("no such layer")?;
    *s = u.settings;
    *p = u.profile;
    *on = u.voice;
    store.save_control(&c)?;
    std::fs::remove_file(&path)?;
    Ok(if u.layer.is_empty() {
        "the mixed mic".into()
    } else {
        u.layer
    })
}
