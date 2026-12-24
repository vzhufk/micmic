//! Profiles: a named, versioned JSON file holding the voice settings and,
//! optionally, the device setup (mics, mixing, output).
//!
//! Files from elsewhere are untrusted: `parse` limits size, checks the format
//! and version, migrates old versions and clamps every value.

use crate::dsp::Settings;
use crate::engine::{Control, MAX_DELAY_MS, MAX_MICS, MicCfg, NotchCfg};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const FORMAT: &str = "micmic-profile";
/// Format name used before the app was renamed; still read.
const OLD_FORMAT: &str = "micboost-profile";
/// Current schema version. Bump it and add a step to `migrate` when the layout changes.
pub const VERSION: u32 = 1;
/// Largest profile file accepted.
pub const MAX_BYTES: usize = 64 * 1024;
const MAX_NAME: usize = 80;
const MAX_TEXT: usize = 500;

/// Built-in presets: id slug and file. Voice only, no device names.
pub const PRESETS: [(&str, &str); 15] = [
    ("neutral", include_str!("../presets/neutral.json")),
    ("clear-for-calls", include_str!("../presets/clear-for-calls.json")),
    ("warm-broadcast", include_str!("../presets/warm-broadcast.json")),
    (
        "deep-voice-tamer",
        include_str!("../presets/deep-voice-tamer.json"),
    ),
    ("thin-voice-fill", include_str!("../presets/thin-voice-fill.json")),
    ("noisy-room", include_str!("../presets/noisy-room.json")),
    ("podcast", include_str!("../presets/podcast.json")),
    (
        "laptop-mic-rescue",
        include_str!("../presets/laptop-mic-rescue.json"),
    ),
    ("headset-boom", include_str!("../presets/headset-boom.json")),
    (
        "bright-and-crisp",
        include_str!("../presets/bright-and-crisp.json"),
    ),
    ("soft-voice-lift", include_str!("../presets/soft-voice-lift.json")),
    (
        "bluetooth-headset",
        include_str!("../presets/bluetooth-headset.json"),
    ),
    ("echoey-room", include_str!("../presets/echoey-room.json")),
    (
        "high-voice-smoother",
        include_str!("../presets/high-voice-smoother.json"),
    ),
    ("steady-level", include_str!("../presets/steady-level.json")),
];

/// Devices and mixing, as stored in a profile.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Setup {
    pub auto: bool,
    pub fixed: usize,
    pub blend: bool,
    pub mics: Vec<MicCfg>,
    pub out: String,
}

impl Default for Setup {
    fn default() -> Self {
        Setup::of(&Control::default())
    }
}

impl Setup {
    pub fn of(c: &Control) -> Self {
        Self {
            auto: c.auto,
            fixed: c.fixed,
            blend: c.blend,
            mics: c.mics.clone(),
            out: c.out.clone(),
        }
    }

    pub fn clamped(mut self) -> Self {
        self.mics.truncate(MAX_MICS);
        for m in &mut self.mics {
            m.name = clean(&m.name, 200);
            m.gain_db = num(m.gain_db, 0.0, -30.0, 10.0);
            m.delay_ms = num(m.delay_ms, 0.0, 0.0, MAX_DELAY_MS);
            m.settings = m.settings.clamped();
            m.profile = clean(&m.profile, 200);
            for n in &mut m.notches {
                let d = NotchCfg::default();
                n.freq_hz = num(n.freq_hz, d.freq_hz, 20.0, 20000.0);
                n.q = num(n.q, d.q, 0.3, 30.0);
            }
        }
        self.mics.retain(|m| !m.name.is_empty());
        self.fixed = self.fixed.min(self.mics.len().saturating_sub(1));
        self.out = clean(&self.out, 200);
        self
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Profile {
    pub format: String,
    pub version: u32,
    pub name: String,
    pub description: String,
    pub voice: Settings,
    /// Absent in voice-only profiles; loading one then keeps the current devices.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setup: Option<Setup>,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            format: FORMAT.into(),
            version: VERSION,
            name: String::new(),
            description: String::new(),
            voice: Settings::default(),
            setup: None,
        }
    }
}

fn num(v: f32, fallback: f32, lo: f32, hi: f32) -> f32 {
    if v.is_finite() { v.clamp(lo, hi) } else { fallback }
}

/// Trim, drop control characters, cap the length.
fn clean(s: &str, max: usize) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Upgrade a profile object from version `from` to `from + 1`. When `VERSION`
/// becomes 2, add an arm `1 => { ...rewrite fields...; Ok(v) }`.
fn migrate(_v: Value, from: u32) -> Result<Value, String> {
    Err(format!("unknown profile version {from}"))
}

impl Profile {
    pub fn from_control(name: &str, description: &str, c: &Control, with_setup: bool) -> Self {
        Self {
            name: clean(name, MAX_NAME),
            description: clean(description, MAX_TEXT),
            voice: c.settings,
            setup: with_setup.then(|| Setup::of(c)),
            ..Default::default()
        }
    }

    /// Put this profile into `c`. Returns true when the device selection changed.
    pub fn apply(&self, c: &mut Control) -> bool {
        c.settings = self.voice;
        c.voice = true;
        let Some(s) = &self.setup else { return false };
        let devices_changed =
            s.out != c.out || s.mics.iter().map(|m| &m.name).ne(c.mics.iter().map(|m| &m.name));
        c.auto = s.auto;
        c.fixed = s.fixed;
        c.blend = s.blend;
        c.mics = s.mics.clone();
        c.out = s.out.clone();
        devices_changed
    }

    /// Without the device setup, for sharing.
    pub fn voice_only(&self) -> Self {
        Self {
            setup: None,
            ..self.clone()
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Read a profile from untrusted text.
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.len() > MAX_BYTES {
            return Err(format!("profile is larger than {} KB", MAX_BYTES / 1024));
        }
        let mut v: Value = serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
        let obj = v.as_object_mut().ok_or("a profile must be a JSON object")?;
        match obj.get("format").and_then(Value::as_str) {
            None | Some(FORMAT) | Some(OLD_FORMAT) => {}
            Some(other) => return Err(format!("not a micmic profile (format {other:?})")),
        }
        let version = match obj.get("version") {
            None => VERSION,
            Some(n) => n
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or("version must be a whole number")?,
        };
        if version > VERSION {
            return Err(format!(
                "made by a newer micmic (profile version {version}, this one reads up to {VERSION})"
            ));
        }
        let mut at = version;
        while at < VERSION {
            v = migrate(v, at)?;
            at += 1;
        }
        let mut p: Profile = serde_json::from_value(v).map_err(|e| format!("bad profile: {e}"))?;
        p.format = FORMAT.into();
        p.version = VERSION;
        p.name = clean(&p.name, MAX_NAME);
        if p.name.is_empty() {
            p.name = "Imported".into();
        }
        p.description = clean(&p.description, MAX_TEXT);
        p.voice = p.voice.clamped();
        p.setup = p.setup.map(Setup::clamped);
        Ok(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::biquad::Kind;

    #[test]
    fn presets_parse_and_carry_no_devices() {
        for (slug, text) in PRESETS {
            let p = Profile::parse(text).unwrap_or_else(|e| panic!("{slug}: {e}"));
            assert!(!p.name.is_empty(), "{slug}");
            assert!(p.setup.is_none(), "{slug} has a device setup");
            assert_eq!(p.voice, p.voice.clamped(), "{slug} has out-of-range values");
        }
        let noisy = Profile::parse(PRESETS.iter().find(|p| p.0 == "noisy-room").unwrap().1).unwrap();
        assert_eq!(noisy.voice.denoise.mode, crate::dsp::denoise::Mode::Rnnoise);
    }

    #[test]
    fn round_trip_keeps_everything() {
        let mut c = Control::default();
        c.settings.eq[2] = crate::dsp::eq::Band::new(Kind::HighShelf, 9000.0, 2.5, 0.7);
        c.settings.macros.presence.gain_db = 3.0;
        c.mics = vec![MicCfg {
            name: "Desk".into(),
            gain_db: -4.0,
            ..Default::default()
        }];
        c.out = "Cable".into();
        let p = Profile::from_control("Mine", "", &c, true);
        let back = Profile::parse(&p.to_json()).unwrap();
        assert_eq!(back, p);
        let mut d = Control::default();
        assert!(back.apply(&mut d));
        assert_eq!(d.settings, c.settings);
        assert_eq!(d.mics, c.mics);
    }

    #[test]
    fn voice_only_profiles_keep_the_devices() {
        let mut c = Control {
            out: "Cable".into(),
            ..Default::default()
        };
        let p = Profile::parse(r#"{"name":"x","voice":{"hpf_hz":120}}"#).unwrap();
        assert!(!p.apply(&mut c));
        assert_eq!(c.out, "Cable");
        assert_eq!(c.settings.hpf_hz, 120.0);
    }

    #[test]
    fn hostile_files_are_rejected_or_clamped() {
        assert!(Profile::parse("[]").is_err());
        assert!(Profile::parse(r#"{"format":"other"}"#).is_err());
        assert!(Profile::parse(r#"{"format":"micboost-profile"}"#).is_ok());
        assert!(Profile::parse(r#"{"version":99}"#).unwrap_err().contains("newer"));
        assert!(Profile::parse(&format!(r#"{{"name":"{}"}}"#, "a".repeat(MAX_BYTES))).is_err());
        let nine = [r#"{"on":true}"#; 9].join(",");
        assert!(Profile::parse(&format!(r#"{{"voice":{{"eq":[{nine}]}}}}"#)).is_err());
        let p = Profile::parse(
            r#"{"name":"  x\u0007y  ","voice":{"comp_ratio":1e30,"eq":[{"on":true,"gain_db":-1e9}]},
                "setup":{"mics":[{"name":"m","gain_db":99,"delay_ms":-5}],"fixed":7}}"#,
        )
        .unwrap();
        assert_eq!(p.name, "xy");
        assert_eq!(p.voice.comp_ratio, 20.0);
        assert_eq!(p.voice.eq[0].gain_db, -24.0);
        let s = p.setup.unwrap();
        assert_eq!((s.mics[0].gain_db, s.mics[0].delay_ms, s.fixed), (10.0, 0.0, 0));
    }

    #[test]
    fn fewer_than_eight_bands_are_padded() {
        let p = Profile::parse(
            r#"{"voice":{"eq":[{"on":true,"kind":"peak","freq_hz":300,"gain_db":-3,"q":1.2}]}}"#,
        )
        .unwrap();
        assert!(p.voice.eq[0].on);
        assert!(p.voice.eq[1..].iter().all(|b| !b.on));
    }
}
