//! Files on disk: the running config and the user's profiles.
//!
//! Layout under the config dir (`%APPDATA%`, `$XDG_CONFIG_HOME` or `~/.config`):
//! `micmic/config.json` and `micmic/profiles/<slug>.json`; a running micmic adds
//! `status.json`, `stop` and `micmic.log` (see `service`).
//! Profile ids are `builtin:<slug>` or `user:<slug>`; slugs are checked so an id
//! can never point outside the profiles folder.

use crate::engine::Control;
use crate::profile::{PRESETS, Profile};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const BUILTIN: &str = "builtin:";
pub const USER: &str = "user:";

#[derive(Clone)]
pub struct Store {
    dir: PathBuf,
}

/// The doctor's ranking of the profiles on its last take.
#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct Ranking {
    /// The layer it was taken for: a mic name, or empty for the mixed mic.
    pub layer: String,
    /// Profile ids, best fit first, with their scores (lower is better).
    pub ranked: Vec<(String, f32)>,
}

impl Ranking {
    /// The best few, only those close to the best (within 1.5 of its score).
    pub fn best(&self) -> Vec<&str> {
        let top = self.ranked.first().map_or(0.0, |r| r.1);
        self.ranked
            .iter()
            .take(3)
            .filter(|r| r.1 <= top + 1.5)
            .map(|r| r.0.as_str())
            .collect()
    }
}

#[derive(Serialize, Clone)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub description: String,
    pub builtin: bool,
    pub has_setup: bool,
}

/// Lower-case letters, digits and dashes, 1 to 64 long.
pub fn slug(name: &str) -> String {
    let mut s = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c);
        } else if !s.ends_with('-') && !s.is_empty() {
            s.push('-');
        }
    }
    let s: String = s.trim_end_matches('-').chars().take(64).collect();
    if s.is_empty() { "profile".into() } else { s }
}

fn valid_slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Write to a temporary file, then rename over the target, so a crash never leaves half a file.
/// The temporary name is this process's and this call's own, so two writers at once
/// never write into the same one (the last rename wins, whole).
pub fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    static N: AtomicU64 = AtomicU64::new(0);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let name = path.file_name().map_or("file".into(), |n| n.to_string_lossy());
    let tmp = path.with_file_name(format!(
        ".{name}.{}.{}.tmp",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    if let Err(e) = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, path)) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

/// config.json's text as settings. `None` (no file yet): the defaults.
pub fn parse_control(text: Option<&str>) -> Result<Control, String> {
    match text {
        None => Ok(Control::default()),
        Some(t) => serde_json::from_str(t).map_err(|e| e.to_string()),
    }
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// The per-user location.
    pub fn default_location() -> Self {
        let base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from))
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .unwrap_or_else(|| PathBuf::from("."));
        let dir = base.join("micmic");
        // The app used to be called micboost: move its folder once, keep using it if that fails.
        let old = base.join("micboost");
        if !dir.exists() && old.is_dir() {
            match std::fs::rename(&old, &dir) {
                Ok(()) => eprintln!("Moved settings from {} to {}", old.display(), dir.display()),
                Err(_) => return Self::new(old),
            }
        }
        Self::new(dir)
    }

    pub fn dir(&self) -> &std::path::Path {
        &self.dir
    }

    pub fn config_path(&self) -> PathBuf {
        self.dir.join("config.json")
    }

    pub fn profiles_dir(&self) -> PathBuf {
        self.dir.join("profiles")
    }

    /// config.json: the defaults when there is none yet, an error when it cannot be
    /// read or parsed (then it must not be saved over: `save_control` refuses).
    pub fn read_control(&self) -> Result<Control, String> {
        let path = self.config_path();
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => Some(t),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(self.broken(&e.to_string())),
        };
        parse_control(text.as_deref()).map_err(|e| self.broken(&e))
    }

    fn broken(&self, why: &str) -> String {
        format!(
            "{} cannot be read ({why}). Fix it, or delete it to start from the defaults; \
             micmic does not save over it.",
            self.config_path().display()
        )
    }

    /// config.json, or the defaults when it is missing or broken: for reading only
    /// (whatever is saved from it is refused while the file is broken).
    pub fn load_control(&self) -> Control {
        self.read_control().unwrap_or_default()
    }

    /// How every profile scored on the last doctor take, best first.
    pub fn ranking(&self) -> Option<Ranking> {
        let text = std::fs::read_to_string(self.dir.join("doctor").join("ranking.json")).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn save_ranking(&self, r: &Ranking) {
        let dir = self.dir.join("doctor");
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(s) = serde_json::to_string_pretty(r) {
            let _ = write_atomic(&dir.join("ranking.json"), &s);
        }
    }

    /// Write config.json; refused while the file there cannot be read, so settings
    /// read as defaults from a broken file never replace it.
    pub fn save_control(&self, c: &Control) -> Result<(), String> {
        self.read_control()?;
        let s = serde_json::to_string_pretty(c).map_err(|e| e.to_string())?;
        write_atomic(&self.config_path(), &s)
            .map_err(|e| format!("could not save {}: {e}", self.config_path().display()))
    }

    fn user_path(&self, id: &str) -> Result<PathBuf, String> {
        let s = id.strip_prefix(USER).ok_or("not a user profile")?;
        if !valid_slug(s) {
            return Err("bad profile id".into());
        }
        Ok(self.profiles_dir().join(format!("{s}.json")))
    }

    /// Built-ins first, then the user's profiles by name.
    pub fn list(&self) -> Vec<Entry> {
        let entry = |id: String, p: &Profile, builtin| Entry {
            id,
            name: p.name.clone(),
            description: p.description.clone(),
            builtin,
            has_setup: p.setup.is_some(),
        };
        let mut out: Vec<Entry> = PRESETS
            .iter()
            .filter_map(|(s, t)| {
                Profile::parse(t)
                    .ok()
                    .map(|p| entry(format!("{BUILTIN}{s}"), &p, true))
            })
            .collect();
        let mut mine: Vec<Entry> = std::fs::read_dir(self.profiles_dir())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let path = e.path();
                let stem = path.file_stem()?.to_str()?.to_string();
                if path.extension()? != "json" || !valid_slug(&stem) {
                    return None;
                }
                let p = Profile::parse(&std::fs::read_to_string(&path).ok()?).ok()?;
                Some(entry(format!("{USER}{stem}"), &p, false))
            })
            .collect();
        mine.sort_by_key(|e| e.name.to_lowercase());
        out.extend(mine);
        out
    }

    pub fn load(&self, id: &str) -> Result<Profile, String> {
        if let Some(s) = id.strip_prefix(BUILTIN) {
            let (_, text) = PRESETS
                .iter()
                .find(|(k, _)| *k == s)
                .ok_or("no such built-in profile")?;
            return Profile::parse(text);
        }
        let text =
            std::fs::read_to_string(self.user_path(id)?).map_err(|_| "profile not found".to_string())?;
        Profile::parse(&text)
    }

    /// Save under the profile's name. Fails if that name is taken by another
    /// profile, unless `replace` is that profile's id. Returns the id.
    pub fn save(&self, p: &Profile, replace: Option<&str>) -> Result<String, String> {
        let id = format!("{USER}{}", slug(&p.name));
        let path = self.user_path(&id)?;
        if path.exists() && replace != Some(id.as_str()) {
            return Err(format!("a profile named \"{}\" already exists", p.name));
        }
        write_atomic(&path, &p.to_json()).map_err(|e| e.to_string())?;
        if let Some(old) = replace
            && old != id
            && old.starts_with(USER)
        {
            let _ = std::fs::remove_file(self.user_path(old)?);
        }
        Ok(id)
    }

    /// Save with a free name: "Name", "Name (2)", ...
    pub fn save_unique(&self, p: &Profile) -> Result<(String, Profile), String> {
        let mut q = p.clone();
        for n in 1..1000 {
            if n > 1 {
                q.name = format!("{} ({n})", p.name);
            }
            if !self.user_path(&format!("{USER}{}", slug(&q.name)))?.exists() {
                return Ok((self.save(&q, None)?, q));
            }
        }
        Err("too many profiles with this name".into())
    }

    pub fn rename(&self, id: &str, name: &str) -> Result<String, String> {
        let mut p = self.load(id)?;
        if id.starts_with(BUILTIN) {
            return Err("built-in profiles cannot be renamed; use Save as".into());
        }
        p.name = name.trim().to_string();
        if p.name.is_empty() {
            return Err("name is empty".into());
        }
        self.save(&p, Some(id))
    }

    pub fn delete(&self, id: &str) -> Result<(), String> {
        std::fs::remove_file(self.user_path(id)?).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(tag: &str) -> Store {
        let d = std::env::temp_dir().join(format!("micmic-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        Store::new(d)
    }

    fn named(n: &str) -> Profile {
        Profile {
            name: n.into(),
            ..Default::default()
        }
    }

    #[test]
    fn slugs_are_safe() {
        assert_eq!(slug("My Voice!"), "my-voice");
        assert_eq!(slug("../../etc/passwd"), "etc-passwd");
        assert_eq!(slug("???"), "profile");
        assert!(!valid_slug("../x"));
        assert!(!valid_slug("A"));
    }

    #[test]
    fn ids_cannot_escape_the_folder() {
        let s = temp_store("escape");
        assert!(s.load("user:../config").is_err());
        assert!(s.delete("user:..").is_err());
        assert!(s.load("builtin:nope").is_err());
    }

    #[test]
    fn save_list_rename_delete() {
        let s = temp_store("crud");
        let id = s.save(&named("Morning voice"), None).unwrap();
        assert_eq!(id, "user:morning-voice");
        assert!(
            s.save(&named("Morning voice"), None).is_err(),
            "duplicate name accepted"
        );
        let (id2, p2) = s.save_unique(&named("Morning voice")).unwrap();
        assert_eq!(p2.name, "Morning voice (2)");
        let names: Vec<String> = s
            .list()
            .into_iter()
            .filter(|e| !e.builtin)
            .map(|e| e.name)
            .collect();
        assert_eq!(names, ["Morning voice", "Morning voice (2)"]);
        let id3 = s.rename(&id2, "Evening").unwrap();
        assert_eq!(id3, "user:evening");
        assert!(s.load(&id2).is_err(), "old file kept after rename");
        s.delete(&id3).unwrap();
        s.delete(&id).unwrap();
        assert!(s.list().iter().all(|e| e.builtin));
        assert_eq!(s.list().len(), PRESETS.len());
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    #[test]
    fn a_first_run_reads_the_defaults_writes_nothing_then_saves() {
        let s = temp_store("first-run");
        let c = s.read_control().unwrap();
        assert!(c.mics.is_empty() && c.out.is_empty(), "automatic mic and output");
        assert!(!s.dir().exists(), "reading creates nothing");
        s.save_control(&c).unwrap();
        assert!(s.config_path().is_file());
        let _ = std::fs::remove_dir_all(s.dir());
    }

    #[test]
    fn config_round_trips() {
        let s = temp_store("cfg");
        let c = Control {
            profile: "builtin:podcast".into(),
            ..Default::default()
        };
        assert!(s.read_control().is_ok(), "none yet: defaults");
        s.save_control(&c).unwrap();
        assert_eq!(s.load_control().profile, "builtin:podcast");
        let leftovers = std::fs::read_dir(&s.dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .count();
        assert_eq!(leftovers, 0, "temporary files renamed away");
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    #[test]
    fn a_broken_config_is_never_saved_over() {
        assert!(parse_control(None).is_ok());
        assert!(parse_control(Some("{}")).is_ok());
        assert!(parse_control(Some("{\"profile\": ")).is_err());
        let s = temp_store("broken");
        std::fs::create_dir_all(&s.dir).unwrap();
        std::fs::write(s.config_path(), "{\"profile\": ").unwrap();
        let err = s.read_control().unwrap_err();
        assert!(err.contains("cannot be read") && err.contains("delete it"));
        assert!(s.load_control().profile.is_empty(), "defaults for reading");
        assert!(s.save_control(&Control::default()).is_err());
        assert_eq!(
            std::fs::read_to_string(s.config_path()).unwrap(),
            "{\"profile\": ",
            "left as it was"
        );
        let _ = std::fs::remove_dir_all(&s.dir);
    }
}
