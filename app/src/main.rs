//! micmic desktop: a window and a tray menu over `micmic::app::App`. No rules of its
//! own: commands parse, call the library and serialise.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod export;
mod tray;
mod window;

use micmic::app::App;
use std::sync::Arc;
use tauri::{Manager, RunEvent, WindowEvent};

/// The library, shared by the commands and the tray.
#[derive(Clone)]
pub struct Core(pub Arc<App>);

fn main() {
    // `save` and the login item start this program with these arguments.
    if std::env::args().skip(1).eq(["run", "--background"]) {
        micmic::app::run_background();
    }
    let app = tauri::Builder::default()
        // First, so a second start does nothing else.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| window::show(app)))
        .invoke_handler(commands::handler())
        .setup(|app| {
            app.manage(Core(Arc::new(App::real())));
            window::open(app.handle())?;
            // Without a tray (some Linux desktops) closing the window quits.
            match tray::open(app.handle()) {
                Ok(()) => {
                    app.manage(tray::Present);
                }
                Err(e) => eprintln!("no tray icon: {e}"),
            }
            Ok(())
        })
        .on_window_event(|w, event| {
            if let WindowEvent::ThemeChanged(theme) = event {
                window::paint(w.app_handle(), *theme);
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                window::remember(w.app_handle());
                if w.app_handle().try_state::<tray::Present>().is_some() {
                    api.prevent_close();
                    window::hide(w.app_handle());
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("micmic could not open its window");
    app.run(|app, event| match event {
        // Cmd+Q on macOS comes as `Exit` only.
        RunEvent::ExitRequested { .. } | RunEvent::Exit => window::remember(app),
        // A click on the Dock icon.
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => window::show(app),
        _ => {}
    });
}
