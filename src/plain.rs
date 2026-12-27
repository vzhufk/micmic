//! Plain mode (`--plain` or `MICMIC_PLAIN`), for screen readers and dumb terminals:
//! numbered menus and ordinary lines, nothing redrawn, levels in words. `home` and
//! `wizard` ask here instead of drawing; what an answer does is the same code.

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};

static ON: AtomicBool = AtomicBool::new(false);

/// `--plain` was given, or `MICMIC_PLAIN` is set to anything but `0` or nothing.
pub fn wanted(flag: bool, env: Option<&std::ffi::OsStr>) -> bool {
    flag || env.is_some_and(|v| !v.is_empty() && v != "0")
}

pub fn init(flag: bool) {
    let on = wanted(flag, std::env::var_os("MICMIC_PLAIN").as_deref());
    ON.store(on, Ordering::Relaxed);
}

pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// One typed line, trimmed and lower case; `None` at the end of input.
pub fn read(prompt: &str) -> Option<String> {
    print!("{prompt}: ");
    let _ = std::io::stdout().flush();
    let mut s = String::new();
    match std::io::stdin().read_line(&mut s) {
        Ok(0) | Err(_) => {
            println!();
            None
        }
        Ok(_) => Some(s.trim().to_lowercase()),
    }
}

#[derive(Debug, PartialEq)]
pub enum Typed {
    /// The nth entry, from 0.
    Nth(usize),
    /// `0` or `q`.
    Back,
    /// Enter alone.
    Enter,
    Other,
}

pub fn parse(line: &str, len: usize) -> Typed {
    match line {
        "" => Typed::Enter,
        "0" | "q" => Typed::Back,
        n => match n.parse::<usize>() {
            Ok(n) if (1..=len).contains(&n) => Typed::Nth(n - 1),
            _ => Typed::Other,
        },
    }
}

/// A numbered list; `zero` says what 0 does, `default` what Enter alone takes.
/// `None` for 0, q or the end of input.
pub fn menu(items: &[String], zero: &str, default: Option<usize>) -> Option<usize> {
    for (i, item) in items.iter().enumerate() {
        println!("{}. {item}", i + 1);
    }
    println!("0. {zero}");
    let prompt = match default {
        Some(d) => format!("Type a number, then Enter (Enter alone: {})", d + 1),
        None => "Type a number, then Enter".to_string(),
    };
    loop {
        match parse(&read(&prompt)?, items.len()) {
            Typed::Nth(i) => return Some(i),
            Typed::Back => return None,
            Typed::Enter if default.is_some() => return default,
            _ => println!("Not in the list."),
        }
    }
}

/// A level in words.
pub fn level(db: f32) -> &'static str {
    crate::ui::verdict(db).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_numbers() {
        assert_eq!(parse("2", 3), Typed::Nth(1));
        assert_eq!(parse("4", 3), Typed::Other);
        assert_eq!(parse("0", 3), Typed::Back);
        assert_eq!(parse("q", 3), Typed::Back);
        assert_eq!(parse("", 3), Typed::Enter);
        assert_eq!(parse("x", 3), Typed::Other);
    }

    #[test]
    fn the_flag_or_the_variable_turns_it_on() {
        let v = |s: &'static str| Some(std::ffi::OsStr::new(s));
        assert!(wanted(true, None));
        assert!(wanted(false, v("1")));
        assert!(!wanted(false, v("0")));
        assert!(!wanted(false, v("")));
        assert!(!wanted(false, None));
    }
}
