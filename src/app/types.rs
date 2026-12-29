//! The JSON the desktop app sends and gets (`docs/gui/spec/design.md`).

use crate::dsp::Settings;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Language {
    pub code: String,
    pub name: String,
    pub flag: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SetupState {
    pub done: bool,
    /// "language", "system", "driver", "permission", "mic", "tune", "login" or "done".
    pub step: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Mic {
    pub name: String,
    pub present: bool,
    pub in_mix: bool,
    pub level_db: f32,
    pub peak_db: f32,
    pub gain_db: f32,
    pub delay_ms: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ProfileInfo {
    pub id: String,
    pub name: String,
    pub note: String,
    /// "raw", "builtin", "user" or "adaptive".
    pub kind: String,
    pub best_fit: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct State {
    pub os: String,
    pub version: String,
    pub language: String,
    pub languages: Vec<Language>,
    pub language_auto: bool,
    pub setup: SetupState,
    /// "on", "off" or "waiting".
    pub air: String,
    pub problem: Option<crate::error::AppError>,
    pub muted: bool,
    pub mics: Vec<Mic>,
    /// "auto", "mix" or a mic's name.
    pub mic: String,
    pub active_mic: Option<String>,
    pub mix_name: String,
    pub profiles: Vec<ProfileInfo>,
    pub profile: String,
    pub outputs: Vec<String>,
    pub output: String,
    pub headphones: Vec<String>,
    pub speakers: Vec<String>,
    pub phones: Option<String>,
    pub hear: bool,
    /// How loud "Hear myself" plays, dB (0 or below).
    pub hear_db: f32,
    pub dirty: bool,
    pub level_db: f32,
    pub login: bool,
    pub adaptive: bool,
}

/// One mic of `mix_set`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MixMic {
    pub name: String,
    pub in_mix: bool,
    pub gain_db: f32,
    pub delay_ms: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct EqPoint {
    pub hz: f32,
    pub db: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Sound {
    pub settings: Settings,
    /// The eight equaliser bands, in the order of `settings.eq`.
    pub bands: Vec<EqPoint>,
    /// The average spectrum heard so far, 24 bands, 0 to 1.
    pub ghost: Vec<f32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Export {
    pub filename: String,
    pub json: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SetupItem {
    pub id: String,
    /// "ok", "todo", "bad" or "wait".
    pub status: String,
    pub title: String,
    pub note: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SetupCheck {
    pub items: Vec<SetupItem>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Finished {
    pub heard: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CheckProblem {
    pub title: String,
    pub note: String,
    /// The command that fixes it (`driver_install`, `login_set` with `on`, `save`,
    /// `config_reset`), if one does.
    pub action: Option<String>,
    pub action_label: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CheckFine {
    pub title: String,
    pub note: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CheckReport {
    pub problems: Vec<CheckProblem>,
    pub fine: Vec<CheckFine>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TuneLevel {
    pub db: f32,
    pub peak: f32,
    /// "low", "good" or "loud".
    pub verdict: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TuneRoom {
    pub recording: bool,
    pub seconds_left: f32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TuneLine {
    pub text: String,
    pub hint: String,
    /// "todo", "recording" or "done".
    pub status: String,
    pub seconds: f32,
    pub db: f32,
    pub problem: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TuneIssue {
    /// "todo" (must be fixed) or "info".
    pub mark: String,
    pub title: String,
    pub note: String,
    pub value: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TuneExtra {
    pub title: String,
    pub why: String,
    pub on: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TuneProgress {
    pub title: String,
    /// "todo", "wait" or "ok".
    pub status: String,
    pub note: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TuneStats {
    pub pitch_hz: f32,
    pub snr_db: f32,
    pub level_db: f32,
    pub peak_db: f32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TuneFinding {
    /// "OK", "INFO" or "FIX".
    pub tag: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TuneOption {
    /// "keep", "gentle", "normal", "strong" or "ai".
    pub id: String,
    pub title: String,
    pub note: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TuneFix {
    pub text: String,
    pub effect: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Tune {
    /// "level", "room", "lines", "takecheck", "extra", "measuring", "findings",
    /// "proposal" or "applied".
    pub phase: String,
    pub level: TuneLevel,
    pub room: TuneRoom,
    pub lines: Vec<TuneLine>,
    pub current: usize,
    pub issues: Vec<TuneIssue>,
    pub extra: Vec<TuneExtra>,
    pub progress: Vec<TuneProgress>,
    pub stats: TuneStats,
    pub findings: Vec<TuneFinding>,
    pub options: Vec<TuneOption>,
    pub picked: String,
    pub fixes: Vec<TuneFix>,
    pub score_before: f32,
    pub score_after: f32,
    pub start_from: String,
    pub curve_now: Vec<f32>,
    pub curve_proposed: Vec<f32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AiPrompt {
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AiChange {
    pub label: String,
    pub now: String,
    pub suggested: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AiAnswer {
    /// "commands" or "profile".
    pub kind: String,
    /// How many commands (or profiles) were read.
    pub read: usize,
    pub changes: Vec<AiChange>,
}
