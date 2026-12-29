//! First-run setup and its failure screens (F8, F9).

use super::*;
use crate::ports::Open;

pub const STEPS: [&str; 8] = [
    "language",
    "system",
    "driver",
    "permission",
    "mic",
    "tune",
    "login",
    "done",
];
/// How long a new run has to prove that callers get the sound.
const PROOF: Duration = Duration::from_secs(8);

fn item(id: &str, status: &str, title: &str, note: impl Into<String>) -> SetupItem {
    SetupItem {
        id: id.into(),
        status: status.into(),
        title: title.into(),
        note: note.into(),
    }
}

impl App {
    pub fn setup_check(&self) -> Result<SetupCheck> {
        let mut i = self.lock();
        // "Check again" must look again.
        i.devices = None;
        let d = self.devices(&mut i);
        let os = self.system.os();
        let mut items = vec![item("os", "ok", "System", os)];
        items.push(match d.inputs.len() {
            0 => item("mic", "bad", "Microphone", "No microphone found"),
            n => item("mic", "ok", "Microphone", format!("{n} found")),
        });
        items.push(match d.headphones.first() {
            Some(h) => item("headphones", "ok", "Headphones", h.clone()),
            None => item("headphones", "todo", "Headphones", "Needed only to listen back"),
        });
        items.push(match &i.broken {
            Some(e) => item("config", "bad", "Settings", e.clone()),
            None => item("config", "ok", "Settings", "Readable"),
        });
        let running = self.runner.status(&self.store).is_some() && !i.prefs.setup_done;
        items.push(if running {
            item("running", "bad", "Other micmic", "Another micmic is running")
        } else {
            item("running", "ok", "Other micmic", "None in the way")
        });
        let driver = crate::check::driver_ok(&d.outputs, self.system.pactl());
        items.push(if driver {
            item("driver", "ok", "Virtual mic", "Installed")
        } else {
            item("driver", "todo", "Virtual mic", crate::check::driver_fix())
        });
        let heard = self.levels(&mut i, &d.inputs).iter().any(|l| l.rms_db > -119.0);
        items.push(if heard {
            item("permission", "ok", "Microphone access", "Allowed")
        } else {
            item("permission", "todo", "Microphone access", "Not heard yet")
        });
        Ok(SetupCheck { items })
    }

    pub fn setup_goto(&self, step: &str) -> Result<State> {
        self.edit(|app, i| {
            if !STEPS.contains(&step) {
                return Err(AppError::other(format!("no setup step {step}")));
            }
            i.prefs.setup_step = step.into();
            // "language" again runs the setup anew; the rest only remembers the place.
            if step == "done" {
                i.prefs.setup_done = true;
            } else if step == "language" {
                i.prefs.setup_done = false;
            }
            app.save_prefs(i)
        })
    }

    pub fn driver_install(&self) -> Result<()> {
        let done = self.system.install_driver();
        self.lock().devices = None;
        done
    }

    fn open(&self, what: Open) -> Result<()> {
        self.system.open(what).map_err(AppError::other)
    }

    pub fn driver_page(&self) -> Result<()> {
        self.open(Open::DriverPage)
    }

    pub fn open_sound_settings(&self) -> Result<()> {
        self.open(Open::SoundSettings)
    }

    pub fn open_login_items(&self) -> Result<()> {
        self.open(Open::LoginItems)
    }

    pub fn permission_request(&self) -> Result<()> {
        self.system.request_permission();
        self.lock().meter = None;
        Ok(())
    }

    pub fn restart_computer(&self) -> Result<()> {
        self.system.restart().map_err(AppError::other)
    }

    pub fn stop_other(&self) -> Result<()> {
        self.runner
            .stop(&self.store)
            .map(|_| ())
            .map_err(|e| AppError::new("E3", e))
    }

    /// Keep unreadable settings as `config.json.bak` (`.bak2`, ... so no backup is
    /// overwritten) and start from the defaults. Readable settings stay.
    pub fn config_reset(&self) -> Result<()> {
        let path = self.store.config_path();
        if self.store.read_control().is_err() {
            let mut backup = path.with_extension("json.bak");
            let mut n = 1;
            while backup.exists() {
                n += 1;
                backup = path.with_extension(format!("json.bak{n}"));
            }
            std::fs::rename(&path, backup).map_err(|e| AppError::new("F1", e.to_string()))?;
        }
        // Read it all again.
        self.lock().seen = None;
        drop(self.lock());
        Ok(())
    }

    /// config.json, or its folder while there is none.
    pub fn config_open(&self) -> Result<()> {
        let path = self.store.config_path();
        let what = if path.exists() {
            path
        } else {
            self.store.dir().to_path_buf()
        };
        self.open(Open::File(what))
    }

    pub fn show_log(&self) -> Result<()> {
        self.open(Open::File(self.store.dir().join(service::LOG_FILE)))
    }

    /// Save, start and wait for proof that callers get the sound.
    pub fn setup_finish(&self) -> Result<Finished> {
        let mut i = self.lock();
        self.write_draft(&mut i)?;
        let c = i.base.clone();
        self.feed(&c)?;
        let started = Instant::now();
        loop {
            let status = self.runner.status(&self.store);
            match run_problem(status.as_ref(), &c) {
                // A new run may not have heard anything yet.
                None if status.as_ref().is_some_and(|s| s.in_db > -99.0) => break,
                _ if started.elapsed() < PROOF => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                Some(e) => return Err(e),
                None => return Err(AppError::new("F6", "only silence from the mic")),
            }
        }
        i.prefs.setup_done = true;
        i.prefs.setup_step = "done".into();
        self.save_prefs(&i)?;
        i.login = None;
        if let Some(Login::Broken(why)) = self.login(&mut i) {
            return Err(AppError::new("F9", why));
        }
        Ok(Finished { heard: true })
    }
}
