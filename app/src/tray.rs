//! The tray / menu bar (F12): status, mute, profile quick pick, open and quit. A
//! thread asks the library once a second and rebuilds the menu when it changed.

use crate::{Core, window};
use micmic::app::TrayState;
use std::time::Duration;
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, Wry};

const ID: &str = "main";
const PROFILE: &str = "profile:";

/// Managed when the tray icon is there.
pub struct Present;

fn status(t: &TrayState) -> String {
    let air = match t.air.as_str() {
        "on" if t.muted => "Muted",
        "on" => "On air",
        "waiting" => "Waiting",
        _ => "Off air",
    };
    match &t.mic {
        Some(m) => format!("{air} - {m}"),
        None => air.into(),
    }
}

/// What the icon shows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Look {
    On,
    Muted,
    Waiting,
    Off,
}

fn look(t: &TrayState) -> Look {
    match t.air.as_str() {
        "on" if t.muted => Look::Muted,
        "on" => Look::On,
        "waiting" => Look::Waiting,
        _ => Look::Off,
    }
}

/// The plain icon marked for `look`: a slash when muted, a dot in the corner when
/// waiting, faded when off. `mark` is the colour of the slash and the dot.
fn paint(rgba: &[u8], w: u32, h: u32, look: Look, mark: [u8; 3]) -> Vec<u8> {
    let mut out = rgba.to_vec();
    let (wf, hf) = (w as f32, h as f32);
    for (i, p) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let x = (i as u32 % w) as f32 / wf;
        let y = (i as u32 / w) as f32 / hf;
        let set = |p: &mut [u8; 4]| *p = [mark[0], mark[1], mark[2], 255];
        match look {
            Look::On => {}
            Look::Off => p[3] = (f32::from(p[3]) * 0.4) as u8,
            Look::Muted => match (x - y).abs() {
                d if d < 0.06 => set(p),
                // A clear edge, so the slash reads over the mic.
                d if d < 0.13 => p[3] = 0,
                _ => {}
            },
            Look::Waiting => match (x - 0.78).hypot(y - 0.78) {
                d if d < 0.18 => set(p),
                d if d < 0.26 => p[3] = 0,
                _ => {}
            },
        }
    }
    out
}

fn base_icon() -> Image<'static> {
    if cfg!(target_os = "macos") {
        // A black shape the menu bar colours for light and dark.
        tauri::include_image!("icons/tray.png")
    } else {
        tauri::include_image!("icons/32x32.png")
    }
}

fn icon_for(look: Look) -> Image<'static> {
    let base = base_icon();
    let (w, h) = (base.width(), base.height());
    let mark = if cfg!(target_os = "macos") {
        [0, 0, 0]
    } else {
        [220, 50, 50]
    };
    Image::new_owned(paint(base.rgba(), w, h, look, mark), w, h)
}

fn menu(app: &AppHandle, t: &TrayState) -> tauri::Result<Menu<Wry>> {
    let line = MenuItem::with_id(app, "status", status(t), false, None::<&str>)?;
    let mute = CheckMenuItem::with_id(app, "mute", "Mute", t.setup_done, t.muted, None::<&str>)?;
    let profiles = Submenu::with_id(app, "profiles", "Profile", t.setup_done)?;
    for p in &t.profiles {
        let id = format!("{PROFILE}{}", p.id);
        let star = if p.best_fit { " ★" } else { "" };
        let name = format!("{}{star}", p.name);
        profiles.append(&CheckMenuItem::with_id(
            app,
            id,
            name,
            true,
            p.id == t.profile,
            None::<&str>,
        )?)?;
    }
    Menu::with_items(
        app,
        &[
            &line,
            &PredefinedMenuItem::separator(app)?,
            &mute,
            &profiles,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "open", "Open micmic", true, None::<&str>)?,
            &MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?,
        ],
    )
}

/// Rebuild the menu when what it shows changed (or `force`: a click already ticked
/// an item itself).
fn refresh(app: &AppHandle, shown: &mut Option<TrayState>, force: bool) {
    let Ok(t) = app.state::<Core>().0.tray() else {
        return;
    };
    if !force && shown.as_ref() == Some(&t) {
        return;
    }
    let Some(icon) = app.tray_by_id(ID) else {
        return;
    };
    match menu(app, &t).and_then(|m| icon.set_menu(Some(m))) {
        Ok(()) => {
            let _ = icon.set_tooltip(Some(format!("micmic - {}", status(&t))));
            if shown.as_ref().map(look) != Some(look(&t)) {
                let _ = icon.set_icon(Some(icon_for(look(&t))));
                // Setting an icon forgets this on macOS.
                #[cfg(target_os = "macos")]
                let _ = icon.set_icon_as_template(true);
            }
            *shown = Some(t);
        }
        Err(e) => eprintln!("tray menu: {e}"),
    }
}

fn clicked(app: &AppHandle, id: &str) {
    match id {
        "open" => return window::show(app),
        "quit" => {
            window::remember(app);
            return app.exit(0);
        }
        _ => {}
    }
    // Off the UI thread: these write files.
    let (app, id) = (app.clone(), id.to_string());
    tauri::async_runtime::spawn_blocking(move || {
        let core = app.state::<Core>().0.clone();
        let done = if id == "mute" {
            core.tray().and_then(|t| core.set_mute(!t.muted))
        } else if let Some(profile) = id.strip_prefix(PROFILE) {
            core.apply_profile(profile)
        } else {
            return;
        };
        // The window shows why, on Home.
        if let Err(e) = done {
            eprintln!("{e}");
            window::show(&app);
        }
        refresh(&app, &mut None, true);
    });
}

pub fn open(app: &AppHandle) -> tauri::Result<()> {
    let mut icon = TrayIconBuilder::with_id(ID)
        .tooltip("micmic")
        .on_menu_event(|app, event| clicked(app, event.id().as_ref()));
    icon = icon.icon(base_icon()).icon_as_template(cfg!(target_os = "macos"));
    icon.build(app)?;

    let app = app.clone();
    std::thread::spawn(move || {
        let mut shown = None;
        loop {
            refresh(&app, &mut shown, false);
            std::thread::sleep(Duration::from_secs(1));
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_state_has_its_own_icon() {
        let plain = [255u8, 255, 255, 255].repeat(32 * 32);
        let all =
            [Look::On, Look::Muted, Look::Waiting, Look::Off].map(|l| paint(&plain, 32, 32, l, [1, 2, 3]));
        assert_eq!(all[0], plain);
        for (i, a) in all.iter().enumerate() {
            assert_eq!(a.len(), plain.len());
            assert!(all[i + 1..].iter().all(|b| a != b));
        }
    }
}
