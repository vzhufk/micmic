//! The tray / menu bar (F12): status, mute, profile quick pick, open and quit. A
//! thread asks the library once a second and rebuilds the menu when it changed.

use crate::{Core, window};
use micmic::app::TrayState;
use std::time::Duration;
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, Theme, Wry};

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

const GREEN: [u8; 3] = [52, 199, 89];

/// The plain icon marked for `look`: a green dot in the corner on air, a slash when
/// muted, a dot when waiting, faded when off. `mark` is the colour of the slash and
/// the waiting dot.
fn paint(rgba: &[u8], w: u32, h: u32, look: Look, mark: [u8; 3]) -> Vec<u8> {
    let mut out = rgba.to_vec();
    let (wf, hf) = (w as f32, h as f32);
    for (i, p) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let x = (i as u32 % w) as f32 / wf;
        let y = (i as u32 / w) as f32 / hf;
        let mut dot = |colour: [u8; 3]| match (x - 0.78).hypot(y - 0.78) {
            d if d < 0.18 => *p = [colour[0], colour[1], colour[2], 255],
            // A clear edge, so the dot reads over the mic.
            d if d < 0.26 => p[3] = 0,
            _ => {}
        };
        match look {
            Look::On => dot(GREEN),
            Look::Waiting => dot(mark),
            Look::Off => p[3] = (f32::from(p[3]) * 0.4) as u8,
            Look::Muted => match (x - y).abs() {
                d if d < 0.06 => *p = [mark[0], mark[1], mark[2], 255],
                // A clear edge, so the slash reads over the mic.
                d if d < 0.13 => p[3] = 0,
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

/// macOS colours a template icon for the menu bar but drops the green, so the icon
/// on air is coloured here, after the system's theme.
fn is_template(look: Look) -> bool {
    cfg!(target_os = "macos") && look != Look::On
}

fn dark(app: &AppHandle) -> bool {
    app.get_webview_window("main").and_then(|w| w.theme().ok()) != Some(Theme::Light)
}

fn icon_for(look: Look, dark: bool) -> Image<'static> {
    let base = base_icon();
    let (w, h) = (base.width(), base.height());
    let mark = if cfg!(target_os = "macos") {
        [0, 0, 0]
    } else {
        [220, 50, 50]
    };
    let mut rgba = base.rgba().to_vec();
    if cfg!(target_os = "macos") && !is_template(look) && dark {
        for p in rgba.as_chunks_mut::<4>().0 {
            p[..3].fill(255);
        }
    }
    Image::new_owned(paint(&rgba, w, h, look, mark), w, h)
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
fn refresh(app: &AppHandle, shown: &mut Option<(TrayState, bool)>, force: bool) {
    let Ok(t) = app.state::<Core>().0.tray() else {
        return;
    };
    let dark = dark(app);
    if !force && shown.as_ref().is_some_and(|s| s.0 == t && s.1 == dark) {
        return;
    }
    let Some(icon) = app.tray_by_id(ID) else {
        return;
    };
    match menu(app, &t).and_then(|m| icon.set_menu(Some(m))) {
        Ok(()) => {
            let _ = icon.set_tooltip(Some(format!("micmic - {}", status(&t))));
            let now = (look(&t), dark);
            if shown.as_ref().map(|s| (look(&s.0), s.1)) != Some(now) {
                let _ = icon.set_icon(Some(icon_for(now.0, now.1)));
                // Setting an icon forgets this on macOS.
                #[cfg(target_os = "macos")]
                let _ = icon.set_icon_as_template(is_template(now.0));
            }
            *shown = Some((t, dark));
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
        assert!(all[0].as_chunks::<4>().0.iter().any(|p| p[..3] == GREEN));
        for (i, a) in all.iter().enumerate() {
            assert_eq!(a.len(), plain.len());
            assert!(all[i + 1..].iter().all(|b| a != b));
        }
    }
}
