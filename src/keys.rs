//! Single keys from the terminal, for the doctor: Space to record, one letter per
//! choice, and in the `micmic run` window. Raw mode is on only while a `Raw` guard
//! lives (waiting, recording, or for all of `run` in a terminal), so
//! ordinary printing and line input work as usual in between.

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::terminal;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Space,
    Enter,
    Char(char),
    Left,
    Right,
    Up,
    Down,
    /// Ctrl-C or Esc.
    Quit,
}

/// Raw mode for as long as it lives. In raw mode a newline does not return the
/// cursor: print only `\r` lines while it is held.
pub struct Raw;

impl Raw {
    pub fn on() -> std::io::Result<Raw> {
        terminal::enable_raw_mode()?;
        Ok(Raw)
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
    }
}

fn key(k: KeyEvent) -> Option<Key> {
    if k.kind != KeyEventKind::Press {
        return None;
    }
    match k.code {
        KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => Some(Key::Quit),
        KeyCode::Esc => Some(Key::Quit),
        KeyCode::Char(' ') => Some(Key::Space),
        KeyCode::Enter => Some(Key::Enter),
        KeyCode::Left => Some(Key::Left),
        KeyCode::Right => Some(Key::Right),
        KeyCode::Up => Some(Key::Up),
        KeyCode::Down => Some(Key::Down),
        KeyCode::Char(c) => Some(Key::Char(c.to_ascii_lowercase())),
        _ => None,
    }
}

/// Wait for one key.
pub fn wait() -> std::io::Result<Key> {
    let _raw = Raw::on()?;
    wait_raw()
}

/// Wait for one key while a `Raw` guard is already held.
pub fn wait_raw() -> std::io::Result<Key> {
    loop {
        if let Event::Key(k) = event::read()?
            && let Some(k) = key(k)
        {
            return Ok(k);
        }
    }
}

/// A key, if one was pressed; never waits. Call while a `Raw` guard is held.
pub fn poll() -> Option<Key> {
    while event::poll(Duration::ZERO).ok()? {
        if let Ok(Event::Key(k)) = event::read()
            && let Some(k) = key(k)
        {
            return Some(k);
        }
    }
    None
}

/// Wait up to `d` for one key while a `Raw` guard is held. `None` when none came
/// (or the window was resized), so the caller can redraw.
pub fn wait_for(d: Duration) -> std::io::Result<Option<Key>> {
    let end = std::time::Instant::now() + d;
    loop {
        let left = end.saturating_duration_since(std::time::Instant::now());
        if !event::poll(left)? {
            return Ok(None);
        }
        match event::read()? {
            Event::Key(k) => {
                if let Some(k) = key(k) {
                    return Ok(Some(k));
                }
            }
            Event::Resize(..) => return Ok(None),
            _ => {}
        }
        if left.is_zero() {
            return Ok(None);
        }
    }
}

/// Print a message on its own lines, over the live meter line. Works in raw mode
/// too, where a bare newline does not return the cursor. While a panel owns the
/// screen (`home::Panel`), the message goes to its message line instead.
pub fn say(msg: &str) {
    use std::io::Write;
    if crate::home::panel_say(msg) {
        return;
    }
    let mut out = std::io::stdout().lock();
    let _ = write!(out, "\r\x1b[2K{}\r\n", msg.replace('\n', "\r\n"));
    let _ = out.flush();
}
