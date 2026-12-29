//! The tray menu (F12): what it shows and its quick pick. It does not go through
//! `state`, which opens the meters and would keep the mics open while the window is
//! closed.

use super::*;

/// What callers get now, for the menu.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrayState {
    pub setup_done: bool,
    /// "on", "off" or "waiting", as in `State`.
    pub air: String,
    pub muted: bool,
    /// The mic the background run is using.
    pub mic: Option<String>,
    pub profiles: Vec<ProfileInfo>,
    pub profile: String,
}

impl App {
    pub fn tray(&self) -> Result<TrayState> {
        let i = self.lock();
        let status = self.runner.status(&self.store);
        let air = match &status {
            None => "off",
            Some(s) if !s.waiting.is_empty() => "waiting",
            Some(_) => "on",
        };
        Ok(TrayState {
            setup_done: i.prefs.setup_done,
            air: air.into(),
            muted: i.base.muted,
            mic: status.map(|s| s.mic).filter(|m| !m.is_empty()),
            profiles: self.profile_list(),
            profile: profiles::current(&i.base),
        })
    }

    /// Callers get the profile at once; other unsaved changes stay unsaved.
    /// `value`: a profile id, or "raw".
    pub fn apply_profile(&self, value: &str) -> Result<State> {
        self.edit(|app, i| {
            let profile = match value {
                "raw" => None,
                id => Some(app.store.load(id)?),
            };
            let pick = profile.as_ref().map(|p| (value, p));
            let mut disk = app.store.read_control().map_err(|e| AppError::new("E2", e))?;
            if !app.store.config_path().exists() {
                disk = i.base.clone();
            }
            put_profile(&mut disk, pick);
            app.store
                .save_control(&disk)
                .map_err(|e| AppError::new("F1", e))?;
            put_profile(&mut i.base, pick);
            put_profile(&mut i.draft, pick);
            Ok(())
        })
    }
}
