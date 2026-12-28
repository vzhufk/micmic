//! Check my setup (F11): the `micmic check` report as data.

use super::*;
use crate::check::{Facts, Level};

/// The command that fixes a failed item, and its button.
fn action(what: &str) -> (Option<&'static str>, &'static str) {
    match what {
        "Virtual mic" => (Some("driver_install"), "Install"),
        "Login item" => (Some("login_set"), "Start at login"),
        // Not "save": Check must not send the unsaved draft to callers.
        "Running" => (Some("start"), "Start micmic"),
        "Settings" => (Some("config_reset"), "Back up and start fresh"),
        _ => (None, ""),
    }
}

impl App {
    fn facts(&self) -> Facts {
        Facts {
            control: self.store.read_control(),
            inputs: self.audio.inputs(),
            outputs: self.audio.outputs(),
            names: self.audio.names(),
            pactl: self.system.pactl(),
            login: self.system.login(),
            status: self.runner.status(&self.store),
        }
    }

    pub fn check(&self) -> Result<CheckReport> {
        let mut report = CheckReport {
            problems: Vec::new(),
            fine: Vec::new(),
        };
        for item in crate::check::report(&self.facts()) {
            if item.level == Level::Ok {
                report.fine.push(CheckFine {
                    title: item.what.into(),
                    note: item.detail,
                });
                continue;
            }
            // Muted is fixed by the mute switch, not by starting again.
            let (action, label) = if item.detail == "muted" {
                (None, "")
            } else {
                action(item.what)
            };
            report.problems.push(CheckProblem {
                title: item.what.into(),
                note: if item.fix.is_empty() {
                    item.detail
                } else {
                    format!("{}. Fix: {}", item.detail, item.fix)
                },
                action: action.map(Into::into),
                action_label: label.into(),
            });
        }
        Ok(report)
    }
}
