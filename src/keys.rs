//! Single keys from the terminal, for the doctor: Space to record, one letter per
//! choice, and in the `micmic run` window. Raw mode is on only while a `Raw` guard
//! lives (waiting, recording, or for all of `run` in a terminal), so
//! ordinary printing and line input work as usual in between.

use crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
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
    /// The left button, at (column, row). Only while a screen captures the mouse
    /// (`home::enter`); `ui::click` says what is there.
    Click(u16, u16),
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

/// A click, or the wheel as ↑/↓.
fn mouse(m: MouseEvent) -> Option<Key> {
    match m.kind {
        MouseEventKind::Down(MouseButton::Left) => Some(Key::Click(m.column, m.row)),
        MouseEventKind::ScrollUp => Some(Key::Up),
        MouseEventKind::ScrollDown => Some(Key::Down),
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
        let k = match event::read() {
            Ok(Event::Key(k)) => key(k),
            Ok(Event::Mouse(m)) => mouse(m),
            _ => None,
        };
        if k.is_some() {
            return k;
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
            Event::Mouse(m) => {
                if let Some(k) = mouse(m) {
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

/// What a key means on a line of choices: the new highlight, or the choice made.
/// Enter and Space take the highlighted one; anything else passes as typed.
pub fn pick_choice(options: &[(Key, &str)], cur: usize, k: Key) -> Result<Key, usize> {
    let n = options.len().max(1);
    match k {
        Key::Left | Key::Up => Err((cur + n - 1) % n),
        Key::Right | Key::Down => Err((cur + 1) % n),
        Key::Enter | Key::Space => Ok(options.get(cur).map_or(k, |o| o.0)),
        k => Ok(k),
    }
}

/// The choices on as many lines as `w` needs, the highlighted one marked.
fn choice_lines(options: &[(Key, &str)], cur: usize, w: usize) -> Vec<String> {
    let mut lines = vec![String::from(" ")];
    let mut used = 1;
    for (i, (_, label)) in options.iter().enumerate() {
        let n = label.chars().count() + 3;
        if used + n > w && used > 1 {
            lines.push(String::from(" "));
            used = 1;
        }
        used += n;
        let line = lines.last_mut().unwrap();
        if i == cur {
            line.push_str(&format!(" >\x1b[7m{label}\x1b[0m "));
        } else {
            line.push_str(&format!("  {label} "));
        }
    }
    lines
}

/// Show choices, the first highlighted: arrows move and Enter or Space takes it,
/// or a letter is typed, so no layout or keyboard is locked out. Esc is `Quit`.
pub fn choose(options: &[(Key, &str)]) -> std::io::Result<Key> {
    use std::io::Write;
    let _raw = Raw::on()?;
    let w = crate::home::term_size().0.saturating_sub(1);
    let mut cur = 0;
    let mut drawn = 0;
    loop {
        let lines = choice_lines(options, cur, w);
        let mut out = std::io::stdout().lock();
        if drawn > 0 {
            write!(out, "\x1b[{drawn}A")?;
        }
        for l in &lines {
            write!(out, "\r\x1b[2K{l}\r\n")?;
        }
        out.flush()?;
        drop(out);
        drawn = lines.len();
        match pick_choice(options, cur, wait_raw()?) {
            Ok(k) => return Ok(k),
            Err(to) => cur = to,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_work_with_arrows_alone_and_with_letters() {
        let o = [
            (Key::Char('l'), "l listen"),
            (Key::Char('a'), "a apply"),
            (Key::Char('q'), "q quit"),
        ];
        assert_eq!(pick_choice(&o, 0, Key::Right), Err(1));
        assert_eq!(pick_choice(&o, 0, Key::Left), Err(2));
        assert_eq!(pick_choice(&o, 1, Key::Enter), Ok(Key::Char('a')));
        assert_eq!(pick_choice(&o, 2, Key::Space), Ok(Key::Char('q')));
        assert_eq!(pick_choice(&o, 0, Key::Char('a')), Ok(Key::Char('a')));
        assert_eq!(pick_choice(&o, 0, Key::Quit), Ok(Key::Quit));
        let lines = choice_lines(&o, 1, 24);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[0].contains(">\x1b[7ma apply"), "{lines:?}");
    }
}
