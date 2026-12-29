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

/// No layer of `c` points at profile `id` any more.
fn forget(c: &mut Control, id: &str) {
    for layer in c.layers_using(id) {
        if let Some((_, profile, _)) = c.layer_mut(layer) {
            profile.clear();
        }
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

    /// Save `p` under a free name.
    fn save_profile(&self, p: &Profile) -> Result<(String, Profile)> {
        if p.name.is_empty() {
            return Err(AppError::other("the name is empty"));
        }
        Ok(self.store.save_unique(p)?)
    }

    /// Save `p` under a free name and put it on the draft.
    fn keep(&self, i: &mut Inner, p: &Profile) -> Result<()> {
        let (id, p) = self.save_profile(p)?;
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

    /// Save the voice of `layer` ("mix" or a mic's name) as it is in the draft and
    /// put the profile on that layer. Other layers stay as they are.
    pub fn profile_save(&self, name: &str, layer: &str) -> Result<State> {
        self.edit(|app, i| {
            let mic = match layer {
                "mix" => None,
                name => Some(App::know(i, name)?),
            };
            let c = Control {
                settings: mic.map_or(i.draft.settings, |k| i.draft.mics[k].settings),
                ..i.draft.clone()
            };
            let p = Profile::from_control(name, "", &c, false);
            let id = app.save_profile(&p)?.0;
            match mic {
                None => (i.draft.profile, i.draft.voice) = (id, true),
                Some(k) => (i.draft.mics[k].profile, i.draft.mics[k].voice) = (id, true),
            }
            i.draft.bypass = false;
            Ok(())
        })
    }

    /// Delete one of the user's profiles. Layers using it keep their sound.
    pub fn profile_delete(&self, id: &str) -> Result<State> {
        self.edit(|app, i| {
            if !id.starts_with("user:") {
                return Err(AppError::other("built-in profiles cannot be deleted"));
            }
            app.store.delete(id)?;
            if app.store.config_path().exists()
                && let Ok(mut c) = app.store.read_control()
            {
                forget(&mut c, id);
                app.store.save_control(&c).map_err(|e| AppError::new("F1", e))?;
            }
            app.refresh(i);
            forget(&mut i.draft, id);
            Ok(())
        })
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
