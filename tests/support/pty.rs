//! micmic in a pseudo-terminal: send keys, read the screen. It runs under `sh`, which
//! prints `stty -a` afterwards, so a test can see the terminal was given back.

use super::{Sandbox, wait};
use std::io::{Read, Write};
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

const COLS: usize = 100;
const ROWS: usize = 30;

pub const UP: &str = "\x1b[A";
pub const DOWN: &str = "\x1b[B";
pub const RIGHT: &str = "\x1b[C";
pub const ENTER: &str = "\r";
pub const ESC: &str = "\x1b";
pub const CTRL_C: &str = "\x03";

pub struct Term {
    child: Child,
    master: std::fs::File,
    out: Arc<Mutex<Vec<u8>>>,
}

impl Term {
    pub fn start(s: &Sandbox, args: &[&str]) -> Term {
        let (mut master, mut slave) = (0, 0);
        let mut size = libc::winsize {
            ws_row: ROWS as u16,
            ws_col: COLS as u16,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // SAFETY: openpty fills the two descriptors; the other pointers may be null.
        let r = unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &raw mut size,
            )
        };
        assert_eq!(r, 0, "no pseudo-terminal");
        // SAFETY: both are open descriptors owned by nothing else.
        let (master, slave) = unsafe {
            libc::fcntl(master, libc::F_SETFD, libc::FD_CLOEXEC);
            (std::fs::File::from_raw_fd(master), OwnedFd::from_raw_fd(slave))
        };
        let mut cmd = Command::new("sh");
        cmd.args(["-c", r#""$0" "$@"; echo "exit=$?"; stty -a"#])
            .arg(env!("CARGO_BIN_EXE_micmic"))
            .args(args)
            .envs(s.env())
            .env("TERM", "xterm")
            .stdin(Stdio::from(slave.try_clone().unwrap()))
            .stdout(Stdio::from(slave.try_clone().unwrap()))
            .stderr(Stdio::from(slave));
        // SAFETY: only async-signal-safe calls between fork and exec.
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                libc::ioctl(0, libc::TIOCSCTTY as _, 0);
                Ok(())
            });
        }
        let child = cmd.spawn().unwrap();
        let out = Arc::new(Mutex::new(Vec::new()));
        let (mut from, to) = (master.try_clone().unwrap(), out.clone());
        std::thread::spawn(move || {
            let mut b = [0; 4096];
            while let Ok(n @ 1..) = from.read(&mut b) {
                to.lock().unwrap().extend_from_slice(&b[..n]);
            }
        });
        Term { child, master, out }
    }

    pub fn send(&mut self, keys: &str) {
        self.master.write_all(keys.as_bytes()).unwrap();
        // One key at a time, as a person types: a lone Esc must not join the next.
        std::thread::sleep(std::time::Duration::from_millis(150));
    }

    pub fn raw(&self) -> String {
        String::from_utf8_lossy(&self.out.lock().unwrap()).into_owned()
    }

    pub fn screen(&self) -> String {
        render(&self.raw())
    }

    /// Wait until the screen shows `want`.
    pub fn expect(&self, want: &str) {
        if wait(want, || self.screen().contains(want).then_some(())).is_none() {
            panic!("no {want:?} on screen:\n{}", self.screen());
        }
    }

    /// Wait until `want` has been written `times` times since the start.
    pub fn expect_nth(&self, want: &str, times: usize) {
        for _ in 0..4 {
            if wait(want, || (self.raw().matches(want).count() >= times).then_some(())).is_some() {
                return;
            }
        }
        panic!("no {times} x {want:?}:\n{}", self.screen());
    }

    /// micmic ended well and left the terminal as it found it.
    pub fn ends_restored(mut self) -> String {
        let done = wait("exit", || self.child.try_wait().unwrap().map(|_| ()));
        assert!(done.is_some(), "still running:\n{}", self.screen());
        std::thread::sleep(std::time::Duration::from_millis(100));
        let raw = self.raw();
        let after = &raw[raw.rfind("exit=").expect("exit status")..];
        assert!(after.starts_with("exit=0"), "{}", self.screen());
        let flags: Vec<&str> = after.split_whitespace().collect();
        for on in ["icanon", "echo"] {
            assert!(flags.contains(&on), "raw mode left on ({on}):\n{after}");
        }
        let last = |s: &str| raw.rfind(s);
        assert!(last("\x1b[?25l") <= last("\x1b[?25h"), "cursor left hidden");
        assert!(
            last("\x1b[?1049h") <= last("\x1b[?1049l"),
            "left on the other screen"
        );
        raw
    }
}

impl Drop for Term {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// What the written bytes leave on the screen: just the escapes micmic and ratatui use.
fn render(text: &str) -> String {
    let blank = || vec![vec![' '; COLS]; ROWS];
    let (mut main, mut alt, mut on_alt) = (blank(), blank(), false);
    let (mut row, mut col, mut saved) = (0, 0, (0, 0));
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let grid = if on_alt { &mut alt } else { &mut main };
        let mut down = false;
        match c {
            '\x1b' => {
                if chars.next_if_eq(&'[').is_none() {
                    chars.next();
                    continue;
                }
                let mut params = String::new();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if ('\x40'..='\x7e').contains(&c) {
                        last = c;
                        break;
                    }
                    params.push(c);
                }
                let mut n = params.split(';').map(|p| p.parse::<usize>().unwrap_or(0));
                let (a, b) = (n.next().unwrap_or(0), n.next().unwrap_or(0));
                match last {
                    'H' => (row, col) = (a.clamp(1, ROWS) - 1, b.max(1) - 1),
                    'G' => col = a.max(1) - 1,
                    'C' => col += a.max(1),
                    'A' => row = row.saturating_sub(a.max(1)),
                    'J' if a == 2 => *grid = blank(),
                    'J' => {
                        grid[row][col.min(COLS)..].fill(' ');
                        grid[row + 1..].iter_mut().for_each(|l| l.fill(' '));
                    }
                    'K' => {
                        let from = if a == 2 { 0 } else { col.min(COLS) };
                        grid[row][from..].fill(' ');
                    }
                    'h' if params == "?1049" => {
                        saved = (row, col);
                        *grid = blank();
                        on_alt = true;
                    }
                    'l' if params == "?1049" => {
                        (row, col) = saved;
                        on_alt = false;
                    }
                    _ => {}
                }
            }
            '\r' => col = 0,
            '\n' => down = true,
            c if c >= ' ' => {
                if col >= COLS {
                    col = 0;
                    row += 1;
                    if row >= ROWS {
                        grid.remove(0);
                        grid.push(vec![' '; COLS]);
                        row = ROWS - 1;
                    }
                }
                grid[row][col] = c;
                col += 1;
            }
            _ => {}
        }
        if down {
            row += 1;
            if row >= ROWS {
                grid.remove(0);
                grid.push(vec![' '; COLS]);
                row = ROWS - 1;
            }
        }
    }
    let grid = if on_alt { alt } else { main };
    grid.iter()
        .map(|l| l.iter().collect::<String>().trim_end().to_string())
        .collect::<Vec<_>>()
        .join("\n")
}
