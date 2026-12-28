//! Profiles (F5): the list, new, save, import, export.

use super::*;
use crate::draft::picks;
use crate::dsp::Settings;
use crate::profile::Profile;

/// The id Home marks for `c`.
pub(super) fn current(c: &Control) -> String {
    if !c.voice || c.bypass {
        "raw".into()
    } else {
        c.profile.clone()
    }
}

impl App {
    pub(super) fn profile_list(&self) -> Vec<ProfileInfo> {
        let ranking = self.store.ranking().unwrap_or_default();
        let mut v = vec![ProfileInfo {
            id: "raw".into(),
            name: "Raw mic".into(),
            note: "No processing".into(),
            kind: "raw".into(),
            best_fit: false,
        }];
        v.extend(picks(&self.store, &ranking).into_iter().map(|p| {
            let kind = match p.kind {
                "built-in" => "builtin",
                _ if p.name == "Adaptive" => "adaptive",
                _ => "user",
            };
            ProfileInfo {
                id: p.id,
                name: p.name,
                note: p.description,
                kind: kind.into(),
                best_fit: p.fits,
            }
        }));
        v
    }

    /// Save `p` under a free name and put it on the draft.
    fn keep(&self, i: &mut Inner, p: &Profile) -> Result<()> {
        if p.name.is_empty() {
            return Err(AppError::other("the name is empty"));
        }
        let (id, p) = self.store.save_unique(p)?;
        put_profile(&mut i.draft, Some((&id, &p)));
        Ok(())
    }

    /// `from`: "current" (the draft's voice), "flat" or a profile id.
    pub fn profile_new(&self, name: &str, from: &str) -> Result<State> {
        self.edit(|app, i| {
            let voice = match from {
                "current" => i.draft.settings,
                "flat" => Settings::default(),
                id => app.store.load(id)?.voice,
            };
            let c = Control {
                settings: voice,
                ..i.draft.clone()
            };
            app.keep(i, &Profile::from_control(name, "", &c, false))
        })
    }

    /// Save the mixed mic's voice as it is in the draft.
    pub fn profile_save(&self, name: &str) -> Result<State> {
        self.edit(|app, i| app.keep(i, &Profile::from_control(name, "", &i.draft, false)))
    }

    /// Voice only: another computer's devices mean nothing here.
    pub fn profile_import(&self, json: &str) -> Result<State> {
        self.edit(|app, i| {
            let p = Profile::parse(json)?.voice_only();
            app.keep(i, &p)
        })
    }

    pub fn profile_export(&self) -> Result<Export> {
        let i = self.lock();
        let name = self
            .store
            .load(&i.draft.profile)
            .map_or_else(|_| "My voice".into(), |p| p.name);
        let p = Profile::from_control(&name, "", &i.draft, false);
        Ok(Export {
            filename: format!("{}.json", crate::store::slug(&p.name)),
            json: p.to_json(),
        })
    }
}
