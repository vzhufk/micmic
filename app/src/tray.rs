//! The tray / menu bar (F12): status, mute, profile quick pick, open and quit. A
//! thread asks the library once a second and rebuilds the menu when it changed.

use crate::{Core, window};
use micmic::app::TrayState;
use std::time::Duration;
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
    icon = if cfg!(target_os = "macos") {
        // A black shape the menu bar colours for light and dark.
        icon.icon(tauri::include_image!("icons/tray.png"))
            .icon_as_template(true)
    } else {
        icon.icon(tauri::include_image!("icons/32x32.png"))
    };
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
