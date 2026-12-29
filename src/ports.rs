//! What the `app` use cases need from the outside, as traits: audio devices, the
//! operating system and the background run. `real` wraps the core's modules (under
//! `MICMIC_SIM` they reach the simulated computer only); `fake` is for tests.

pub mod fake;
pub mod real;

use crate::autostart::Login;
use crate::engine::Control;
use crate::error::AppError;
use crate::service::Status;
use crate::store::Store;
use crate::take::Clip;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

/// What one mic is doing now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MicLevel {
    pub name: String,
    pub rms_db: f32,
    pub peak_db: f32,
}

/// Open mics for the meters; dropping it closes them.
pub trait Meter: Send {
    fn levels(&self) -> Vec<MicLevel>;
    /// False once the mics were closed (a failure, or nobody read the levels).
    fn alive(&self) -> bool;
    /// The latest samples of one mic (at `METER_SR`), for the spectrum.
    fn recent(&self, mic: &str) -> Vec<f32>;
}

pub const METER_SR: u32 = 48_000;

/// "Hear myself": plays a setup to headphones; dropping it stops the sound.
pub trait Monitor: Send {
    fn update(&self, control: &Control);
    fn alive(&self) -> bool;
}

pub trait Audio: Send + Sync {
    /// Microphones (virtual devices left out).
    fn inputs(&self) -> Vec<String>;
    fn outputs(&self) -> Vec<String>;
    /// Every device, virtual ones too.
    fn names(&self) -> Vec<String>;
    /// Outputs that are safe to listen on.
    fn headphones(&self) -> Vec<String>;
    /// The other real outputs: they can be listened on, at the risk of feedback.
    fn speakers(&self) -> Vec<String>;
    fn meter(&self, mics: &[String]) -> Box<dyn Meter>;
    /// Record up to `secs` from `mics` (index in the setup, name). `tick` gets the
    /// seconds so far and the loudest mic's level and peak; false stops early.
    fn record(
        &self,
        mics: &[(usize, String)],
        secs: f32,
        tick: &mut dyn FnMut(f32, f32, f32) -> bool,
    ) -> Result<Clip, String>;
    /// Play once on `phones`; returns when done or `stop` is set.
    fn play(&self, phones: &str, x: &[f32], sr: f32, stop: &AtomicBool) -> Result<(), String>;
    /// Run `control` to its output (headphones).
    fn hear(&self, control: &Control) -> Result<Box<dyn Monitor>, String>;
}

/// Something the system opens for the user.
#[derive(Clone, Debug, PartialEq)]
pub enum Open {
    DriverPage,
    SoundSettings,
    /// Where the system lists what starts at login.
    LoginItems,
    File(PathBuf),
}

pub trait System: Send + Sync {
    /// "macos", "windows" or "linux".
    fn os(&self) -> &'static str;
    /// The system language as a two-letter code.
    fn locale(&self) -> Option<String>;
    /// Linux: the sound server answers, so MicMic can be made.
    fn pactl(&self) -> bool;
    fn login(&self) -> Result<Login, String>;
    fn set_login(&self, store: &Store, on: bool) -> Result<(), String>;
    /// Install or create the virtual mic.
    fn install_driver(&self) -> Result<(), AppError>;
    fn request_permission(&self);
    fn open(&self, what: Open) -> Result<(), String>;
    fn restart(&self) -> Result<(), String>;
}

/// The background feed.
pub trait Runner: Send + Sync {
    fn status(&self, store: &Store) -> Option<Status>;
    fn start(&self, store: &Store) -> Result<Status, String>;
    fn stop(&self, store: &Store) -> Result<bool, String>;
}
