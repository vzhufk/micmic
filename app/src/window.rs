//! The window (G1): the design's 1120x860 drawn at 80% (or 90% of a smaller screen,
//! at least 576x448), the size it had last time, and a title bar in the theme's colour.

use micmic::store::{Store, write_atomic};
use tauri::window::Color;
use tauri::{AppHandle, Manager, Theme, WebviewUrl, WebviewWindowBuilder};

/// The page is zoomed out, so the screens keep the design's layout in a smaller window.
const ZOOM: f64 = 0.8;
const WANTED: (f64, f64) = (1120.0 * ZOOM, 860.0 * ZOOM);
const MIN: (f64, f64) = (720.0 * ZOOM, 560.0 * ZOOM);
/// Next to config.json: `[width, height]` in logical pixels.
const FILE: &str = "window-size.json";
const LABEL: &str = "main";

/// `saved` may fill the screen; a first start takes at most 90% of it.
fn size(saved: Option<(f64, f64)>, screen: Option<(f64, f64)>) -> (f64, f64) {
    let (want, share) = match saved {
        Some(s) => (s, 1.0),
        None => (WANTED, 0.9),
    };
    let (sw, sh) = screen.unwrap_or((f64::INFINITY, f64::INFINITY));
    (
        want.0.min(sw * share).max(MIN.0),
        want.1.min(sh * share).max(MIN.1),
    )
}

fn saved() -> Option<(f64, f64)> {
    let text = std::fs::read_to_string(Store::default_location().dir().join(FILE)).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn open(app: &AppHandle) -> tauri::Result<()> {
    let screen = app.primary_monitor()?.map(|m| {
        let s = m.size().to_logical::<f64>(m.scale_factor());
        (s.width, s.height)
    });
    let (w, h) = size(saved(), screen);
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::default())
        .title("micmic")
        .inner_size(w, h)
        .min_inner_size(MIN.0, MIN.1)
        .center()
        // The page handles its own drags (equaliser); the system's file drop would eat them.
        .disable_drag_drop_handler();
    // The title bar shows the window's own background instead of the system's grey.
    #[cfg(target_os = "macos")]
    let window = window.title_bar_style(tauri::TitleBarStyle::Transparent);
    let window = window.build()?;
    window.set_zoom(ZOOM)?;
    paint(app, window.theme()?);
    Ok(())
}

/// `--bg` of style.css behind the page and, on macOS, the title bar.
pub fn paint(app: &AppHandle, theme: Theme) {
    let Some(w) = app.get_webview_window(LABEL) else {
        return;
    };
    let bg = match theme {
        Theme::Light => Color(0xf7, 0xf3, 0xec, 0xff),
        _ => Color(0x12, 0x10, 0x0e, 0xff),
    };
    if let Err(e) = w.set_background_color(Some(bg)) {
        eprintln!("window colour not set: {e}");
    }
}

/// Keep the size for the next start.
pub fn remember(app: &AppHandle) {
    let Some(w) = app.get_webview_window(LABEL) else {
        return;
    };
    let is = |r: tauri::Result<bool>| r.unwrap_or(false);
    if is(w.is_maximized()) || is(w.is_minimized()) || is(w.is_fullscreen()) {
        return;
    }
    let (Ok(px), Ok(scale)) = (w.inner_size(), w.scale_factor()) else {
        return;
    };
    let s = px.to_logical::<f64>(scale);
    if let Ok(text) = serde_json::to_string(&(s.width, s.height))
        && let Err(e) = write_atomic(&Store::default_location().dir().join(FILE), &text)
    {
        eprintln!("window size not kept: {e}");
    }
}

pub fn show(app: &AppHandle) {
    // Showing only sets a flag: nothing to wait for.
    app.state::<crate::Core>().0.set_visible(true);
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Close to the tray. Nobody is looking, so close the mics and stop playing on the
/// headphones.
pub fn hide(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.hide();
    }
    let core = app.state::<crate::Core>().0.clone();
    tauri::async_runtime::spawn_blocking(move || core.set_visible(false));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_fits_the_screen_and_keeps_its_size() {
        assert_eq!(size(None, Some((1920.0, 1080.0))), WANTED);
        assert_eq!(size(None, None), WANTED);
        assert_eq!(size(None, Some((900.0, 700.0))), (810.0, 630.0));
        assert_eq!(size(None, Some((600.0, 400.0))), MIN);
        assert_eq!(
            size(Some((1500.0, 900.0)), Some((1920.0, 1080.0))),
            (1500.0, 900.0)
        );
        assert_eq!(
            size(Some((2500.0, 100.0)), Some((1920.0, 1080.0))),
            (1920.0, MIN.1)
        );
    }
}
