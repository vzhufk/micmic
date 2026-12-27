//! Drawing with ratatui. Screens are plain data (`HomeView`, `Panel`, `Line` lists)
//! turned into widgets here, so tests render them into a `TestBackend`. The terminal
//! itself (alternate screen, raw mode, restore) is `home`'s.

use crate::home::{Line, Style, hints, wrap};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style as Look};
use ratatui::text::{Line as Row, Text};
use ratatui::widgets::{Block, Clear, Paragraph};

/// How well things are, for the colour of a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tone {
    Good,
    Warn,
    Bad,
}

fn look(s: Style) -> Look {
    let l = Look::new();
    match s {
        Style::Plain => l,
        Style::Bold => l.add_modifier(Modifier::BOLD),
        Style::Dim => l.add_modifier(Modifier::DIM),
        Style::Selected => l.add_modifier(Modifier::REVERSED),
    }
}

fn row(l: &Line) -> Row<'_> {
    Row::styled(l.text.as_str(), look(l.style))
}

fn text(lines: &[Line]) -> Paragraph<'_> {
    Paragraph::new(Text::from(lines.iter().map(row).collect::<Vec<_>>()))
}

/// A plain screen: the lines from the top, each cut at the edge.
pub fn lines(f: &mut Frame, v: &[Line]) {
    f.render_widget(text(v), f.area());
}

/// The text width inside a box of this screen width (borders and one space each side).
pub fn inner(w: usize) -> usize {
    w.saturating_sub(4).max(10)
}

fn boxed(f: &mut Frame, area: Rect, title: &str, v: &[Line]) {
    let block = Block::bordered()
        .title(format!(" {title} "))
        .padding(ratatui::widgets::Padding::horizontal(1));
    f.render_widget(text(v).block(block), area);
}

pub struct HomeView {
    pub health: (Tone, String),
    /// What callers hear: the signal path and its meter.
    pub path: Vec<Line>,
    pub rows: Vec<(&'static str, String)>,
    pub cur: usize,
    /// About the highlighted setting.
    pub about: String,
    pub keys: &'static str,
    pub dirty: bool,
    pub msg: String,
    /// The `?` box, when open.
    pub help: Option<&'static [&'static str]>,
}

fn health_lines((tone, health): &(Tone, String), w: usize) -> Vec<Row<'static>> {
    let colour = match tone {
        Tone::Good => Color::Green,
        Tone::Warn => Color::Yellow,
        Tone::Bad => Color::Red,
    };
    wrap(health, w, 3)
        .into_iter()
        .map(|l| Row::styled(l, Look::new().fg(colour).add_modifier(Modifier::BOLD)))
        .collect()
}

/// The settings, a value that does not fit going on the lines below its name.
fn setting_lines(v: &HomeView, w: usize) -> Vec<Line> {
    let mut out = Vec::new();
    for (i, (name, value)) in v.rows.iter().enumerate() {
        let style = if i == v.cur { Style::Selected } else { Style::Plain };
        let mark = if i == v.cur { ">" } else { " " };
        let one = format!("{mark} {name:<9} {value}");
        let parts = if one.chars().count() <= w {
            vec![one]
        } else {
            std::iter::once(format!("{mark} {name}"))
                .chain(
                    wrap(value, w.saturating_sub(4), 3)
                        .into_iter()
                        .map(|l| format!("    {l}")),
                )
                .collect()
        };
        out.extend(parts.into_iter().map(|p| Line {
            style,
            text: format!("{p:<w$}"),
        }));
    }
    out
}

/// A line too long for `w` goes on over the next ones rather than being cut.
fn fold(l: &Line, w: usize) -> Vec<Line> {
    if l.text.chars().count() <= w {
        return vec![l.clone()];
    }
    wrap(&l.text, w, 4)
        .into_iter()
        .map(|text| Line { style: l.style, text })
        .collect()
}

pub fn home(f: &mut Frame, v: &HomeView) {
    let area = f.area();
    let w = inner(area.width as usize);
    let full = (area.width as usize).saturating_sub(1).max(10);
    let line = |style, t: String| Line { style, text: t };

    // The keys and what there is to say stay at the bottom, whatever the height.
    let mut foot: Vec<Line> = Vec::new();
    if v.dirty {
        let note = "Unsaved changes: s saves them, and callers get them.";
        foot.extend(wrap(note, full, 2).into_iter().map(|l| line(Style::Bold, l)));
    }
    foot.extend(wrap(&v.msg, full, 4).into_iter().map(|l| line(Style::Plain, l)));
    foot.extend(hints(v.keys, full).into_iter().map(|l| line(Style::Dim, l)));

    let mut top = health_lines(&v.health, w);
    let path: Vec<Line> = v.path.iter().flat_map(|l| fold(l, w)).collect();
    top.extend(path.iter().map(row));
    let settings = setting_lines(v, w);
    let [body, d] = Layout::vertical([Constraint::Min(0), Constraint::Length(foot.len() as u16)]).areas(area);
    let [a, b, c] = Layout::vertical([
        Constraint::Length(top.len() as u16 + 2),
        Constraint::Length(settings.len() as u16 + 2),
        Constraint::Min(0),
    ])
    .areas(body);
    f.render_widget(
        Paragraph::new(top).block(
            Block::bordered()
                .title(" micmic ")
                .padding(ratatui::widgets::Padding::horizontal(1)),
        ),
        a,
    );
    boxed(f, b, "Settings", &settings);
    let about: Vec<Line> = wrap(&v.about, full.saturating_sub(2), 3)
        .into_iter()
        .map(|l| line(Style::Dim, format!("  {l}")))
        .collect();
    f.render_widget(text(&about), c);
    f.render_widget(text(&foot), d);

    if let Some(keys) = v.help {
        let width = area.width.min(60);
        let body: Vec<Line> = keys
            .iter()
            .flat_map(|k| fold(&line(Style::Plain, k.to_string()), inner(width as usize)))
            .collect();
        let height = area.height.min(body.len() as u16 + 2);
        let at = Rect {
            x: (area.width - width) / 2,
            y: (area.height - height) / 2,
            width,
            height,
        };
        f.render_widget(Clear, at);
        boxed(f, at, "Keys", &body);
    }
}

/// A step of the first-run setup (or the check report): a titled box and its keys.
pub struct Panel {
    pub title: String,
    pub body: Vec<Line>,
    pub keys: &'static str,
}

pub fn panel(f: &mut Frame, p: &Panel) {
    let area = f.area();
    let full = (area.width as usize).saturating_sub(1).max(10);
    let keys: Vec<Line> = hints(p.keys, full)
        .into_iter()
        .map(|text| Line {
            style: Style::Dim,
            text,
        })
        .collect();
    let [a, b] = Layout::vertical([Constraint::Min(0), Constraint::Length(keys.len() as u16)]).areas(area);
    boxed(f, a, &p.title, &p.body);
    f.render_widget(text(&keys), b);
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    /// The screen as text, one line per row, trailing spaces cut.
    pub fn snapshot(w: u16, h: u16, draw: impl FnOnce(&mut Frame)) -> String {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(draw).unwrap();
        let buf = t.backend().buffer();
        (0..h)
            .map(|y| {
                let l: String = (0..w).map(|x| buf[(x, y)].symbol()).collect();
                l.trim_end().to_string() + "\n"
            })
            .collect()
    }

    fn view() -> HomeView {
        HomeView {
            health: (
                Tone::Good,
                "● Live in the background (2 h 5 min) · starts at login".into(),
            ),
            path: vec![
                Line {
                    style: Style::Plain,
                    text: "Callers hear  USB Mic  ▮▮▮▮▮▮▯▯▯▯  -23 dBFS".into(),
                },
                Line {
                    style: Style::Plain,
                    text: "              ->  Clear for calls  ->  BlackHole 2ch".into(),
                },
            ],
            rows: vec![
                ("Profile", "Clear for calls (built-in) *".into()),
                ("Mic", "Automatic (the clearest of your mics)".into()),
                ("Output", "Automatic: BlackHole 2ch (virtual mic)".into()),
                ("At login", "On".into()),
            ],
            cur: 0,
            about: "What callers hear. * fits your voice (t tunes and finds out).".into(),
            keys: crate::home::HOME_KEYS,
            dirty: false,
            msg: String::new(),
            help: None,
        }
    }

    #[test]
    fn home_at_80_by_24() {
        let s = snapshot(80, 24, |f| home(f, &view()));
        println!("{s}");
        for want in [
            "● Live in the background",
            "Callers hear  USB Mic",
            "> Profile   Clear for calls (built-in) *",
            "  Output    Automatic: BlackHole 2ch (virtual mic)",
            "What callers hear.",
            "? help  q quit",
        ] {
            assert!(s.contains(want), "{want}\n{s}");
        }
    }

    #[test]
    fn home_when_narrow_keeps_values_and_keys() {
        let mut v = view();
        v.dirty = true;
        v.cur = 2;
        let s = snapshot(40, 30, |f| home(f, &v));
        println!("{s}");
        for want in ["(virtual mic)", "Unsaved changes", "q quit", "h hear", "t tune"] {
            assert!(s.contains(want), "{want}\n{s}");
        }
        // Too short for everything: the keys stay.
        assert!(snapshot(40, 8, |f| home(f, &v)).contains("q quit"));
        snapshot(5, 2, |f| home(f, &v));
    }

    #[test]
    fn help_box_lists_the_other_keys() {
        let mut v = view();
        v.help = Some(crate::home::HELP);
        for (w, h) in [(80, 24), (40, 24)] {
            let s = snapshot(w, h, |f| home(f, &v));
            for want in ["Keys", "x  stop", "c  check", "w  setup"] {
                assert!(s.contains(want), "{want}\n{s}");
            }
        }
    }
}
