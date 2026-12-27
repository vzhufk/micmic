//! Drawing with ratatui. Screens are plain data (`HomeView`, `Page`) turned into
//! widgets here, so tests render them into a `TestBackend`. The terminal itself
//! (alternate screen, raw mode, restore) is `home`'s.
//!
//! Two shapes: the home screen, and a `Page` (header, one card, buttons, message,
//! keys) for everything else. Colour is the terminal's own named colours, never a
//! background, so light and dark themes both work; it only repeats what a word or a
//! mark already says, and `NO_COLOR` drops it (`no_colour`).

use crate::home::{Line, Style, hints, wrap};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style as Look};
use ratatui::text::{Line as Row, Span, Text};
use ratatui::widgets::{Block, BorderType, Clear, Padding, Paragraph};

/// How well things are, for the colour of a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tone {
    Good,
    Warn,
    Bad,
}

const BRAND: &str = "((•)) micmic";
const TAGLINE: &str = "your voice, clearer on every call";
/// The colour of the brand and of the highlight mark.
const ACCENT: Color = Color::Cyan;
/// A meter spans this many dB below full scale.
const RANGE_DB: f32 = 60.0;

fn colour(t: Tone) -> Color {
    match t {
        Tone::Good => Color::Green,
        Tone::Warn => Color::Yellow,
        Tone::Bad => Color::Red,
    }
}

fn look(s: Style) -> Look {
    let l = Look::new();
    match s {
        Style::Plain => l,
        Style::Bold => l.add_modifier(Modifier::BOLD),
        Style::Dim => l.add_modifier(Modifier::DIM),
        Style::Selected => l.add_modifier(Modifier::REVERSED),
        Style::Good => l.fg(colour(Tone::Good)),
        Style::Warn => l.fg(colour(Tone::Warn)).add_modifier(Modifier::BOLD),
        Style::Bad => l.fg(colour(Tone::Bad)).add_modifier(Modifier::BOLD),
    }
}

fn row(l: &Line) -> Row<'static> {
    Row::styled(l.text.clone(), look(l.style))
}

fn text(rows: Vec<Row<'static>>) -> Paragraph<'static> {
    Paragraph::new(Text::from(rows))
}

/// Take every colour out of a drawn screen (bold, dim and reverse stay).
pub fn no_colour(b: &mut Buffer) {
    for c in &mut b.content {
        c.fg = Color::Reset;
        c.bg = Color::Reset;
    }
}

/// The text width inside a card on a screen this wide (borders and one space each side).
pub fn inner(w: usize) -> usize {
    w.saturating_sub(4).max(10)
}

fn chars(s: &str) -> usize {
    s.chars().count()
}

/// `s` cut to `w` columns, ending in an ellipsis when something was cut.
pub fn cut(s: &str, w: usize) -> String {
    if chars(s) <= w {
        return s.to_string();
    }
    s.chars()
        .take(w.saturating_sub(1))
        .chain(std::iter::once('…'))
        .collect()
}

/// What a level means, in words.
pub fn verdict(db: f32) -> (&'static str, Tone) {
    if !db.is_finite() || db <= -99.0 {
        ("no sound", Tone::Bad)
    } else if db < -55.0 {
        ("silent", Tone::Warn)
    } else if db < -42.0 {
        ("quiet", Tone::Warn)
    } else if db < -6.0 {
        ("good", Tone::Good)
    } else {
        ("too loud", Tone::Bad)
    }
}

/// A level as a bar of `width` cells: empty at -60 dBFS, full at 0.
pub fn bar(db: f32, width: usize) -> (String, String) {
    let frac = if db.is_finite() {
        ((db + RANGE_DB) / RANGE_DB).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let full = (frac * width as f32).round() as usize;
    ("█".repeat(full), "░".repeat(width - full))
}

/// `label  ████░░░░  good  -23 dB`, fitted to `w` columns.
pub fn meter(label: &str, db: f32, w: usize) -> Row<'static> {
    let (word, tone) = verdict(db);
    let number = if db.is_finite() && db > -99.0 {
        format!("{db:>4.0} dB")
    } else {
        "     ".into()
    };
    // label, two gaps, the word (8) and the number (7).
    let width = w.saturating_sub(chars(label) + 20).clamp(6, 32);
    let (full, empty) = bar(db, width);
    Row::from(vec![
        Span::raw(format!("{label}  ")),
        Span::styled(full, Look::new().fg(colour(tone))),
        Span::styled(empty, look(Style::Dim)),
        Span::styled(format!("  {word:<8}"), Look::new().add_modifier(Modifier::BOLD)),
        Span::styled(format!(" {number}"), look(Style::Dim)),
    ])
}

/// Where the voice goes: your mic, through micmic, to the call app.
#[derive(Clone, Debug, PartialEq)]
pub struct Signal {
    pub mic: String,
    /// What micmic does to it (the profile).
    pub voice: String,
    /// The microphone the call app picks.
    pub call: String,
    /// Sound is getting through.
    pub flowing: bool,
}

/// The picture of the path: three boxes side by side, else one line, else one
/// below the other.
pub fn path(s: &Signal, w: usize, boxes: bool) -> Vec<Row<'static>> {
    let titles = ["you", "micmic", "call app"];
    let names = [s.mic.as_str(), s.voice.as_str(), s.call.as_str()];
    let dim = look(Style::Dim);
    let arrow = if s.flowing { " ──> " } else { " ─x─ " };
    let arrow_look = Look::new().fg(if s.flowing {
        colour(Tone::Good)
    } else {
        colour(Tone::Bad)
    });
    if boxes && w >= 60 {
        // Each box as wide as its name asks, the widest giving way first.
        let mut wide: Vec<usize> = (0..3)
            .map(|i| chars(names[i]).max(chars(titles[i]) + 1) + 4)
            .collect();
        while wide.iter().sum::<usize>() + 2 * chars(arrow) > w {
            let i = (0..3).max_by_key(|i| wide[*i]).unwrap_or(0);
            wide[i] -= 1;
        }
        let gap = " ".repeat(chars(arrow));
        let mut rows = [Vec::new(), Vec::new(), Vec::new()];
        for (i, &b) in wide.iter().enumerate() {
            if i > 0 {
                rows[0].push(Span::raw(gap.clone()));
                rows[1].push(Span::styled(arrow, arrow_look));
                rows[2].push(Span::raw(gap.clone()));
            }
            let title = format!("╭ {} ", titles[i]);
            rows[0].push(Span::styled(
                format!("{title}{}╮", "─".repeat(b.saturating_sub(chars(&title) + 1))),
                dim,
            ));
            rows[1].push(Span::styled("│ ", dim));
            rows[1].push(Span::styled(
                format!("{:<n$}", cut(names[i], b - 4), n = b - 4),
                look(Style::Bold),
            ));
            rows[1].push(Span::styled(" │", dim));
            rows[2].push(Span::styled(format!("╰{}╯", "─".repeat(b - 2)), dim));
        }
        return rows.into_iter().map(Row::from).collect();
    }
    let one: usize = names.iter().map(|n| chars(n)).sum::<usize>() + 2 * chars(arrow);
    if one <= w {
        let mut spans = Vec::new();
        for (i, n) in names.iter().enumerate() {
            if i > 0 {
                spans.push(Span::styled(arrow, arrow_look));
            }
            spans.push(Span::styled(n.to_string(), look(Style::Bold)));
        }
        return vec![Row::from(spans)];
    }
    (0..3)
        .map(|i| {
            let mark = match (i, s.flowing) {
                (0, _) => "  ",
                (_, true) => "↓ ",
                (_, false) => "x ",
            };
            Row::from(vec![
                Span::styled(mark, arrow_look),
                Span::styled(format!("{:<9}", titles[i]), dim),
                Span::styled(cut(names[i], w.saturating_sub(11)), look(Style::Bold)),
            ])
        })
        .collect()
}

/// One thing to do, reachable with the arrows and Enter; `key` does it at once.
#[derive(Clone, Debug, PartialEq)]
pub struct Button {
    pub label: String,
    pub key: Option<char>,
}

pub fn button(label: &str, key: Option<char>) -> Button {
    Button {
        label: label.to_string(),
        key,
    }
}

/// The buttons, `cur` marked, on as many lines as `w` needs.
type Spot = (usize, u16, u16, usize);

fn placed(v: &[Button], cur: Option<usize>, w: usize) -> (Vec<Row<'static>>, Vec<Spot>) {
    let mut spots = Vec::new();
    let mut rows: Vec<Vec<Span<'static>>> = Vec::new();
    let mut used = 0;
    for (i, b) in v.iter().enumerate() {
        let on = cur == Some(i);
        let key = b.key.map_or(String::new(), |k| format!(" {k}"));
        // Mark, space, label, key, space.
        let n = chars(&b.label) + chars(&key) + 3;
        if rows.is_empty() || used + n + 1 > w {
            rows.push(Vec::new());
            used = 0;
        } else {
            rows.last_mut().unwrap().push(Span::raw(" "));
            used += 1;
        }
        spots.push((rows.len() - 1, used as u16, n as u16, i));
        used += n;
        let line = rows.last_mut().unwrap();
        let mut label = Look::new().add_modifier(Modifier::BOLD);
        let mut letter = look(Style::Dim);
        if on {
            label = label.add_modifier(Modifier::REVERSED);
            letter = look(Style::Selected);
        }
        line.push(Span::styled(
            if on { "›" } else { " " },
            Look::new().fg(ACCENT).add_modifier(Modifier::BOLD),
        ));
        line.push(Span::styled(format!(" {}", b.label), label));
        line.push(Span::styled(key, letter));
        line.push(Span::styled(" ", label));
    }
    (rows.into_iter().map(Row::from).collect(), spots)
}

/// Mark buttons drawn from line `y` down, as far as the screen goes.
fn mark_buttons(spots: &[Spot], y: u16, below: u16) {
    for &(row, x, width, i) in spots {
        let at = y + row as u16;
        if at < below {
            mark(x, at, width, Hit::Button(i));
        }
    }
}

/// Something on the screen a click can reach.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    /// A setting of the home screen.
    Row(usize),
    Button(usize),
    /// An entry of a list.
    Choice(usize),
}

thread_local! {
    /// What the last frame of this thread put where (each screen draws and reads
    /// its keys on one thread).
    static HITS: std::cell::RefCell<Vec<(Rect, Hit)>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn clear_hits() {
    HITS.with_borrow_mut(Vec::clear);
}

fn mark(x: u16, y: u16, width: u16, hit: Hit) {
    HITS.with_borrow_mut(|h| h.push((Rect::new(x, y, width, 1), hit)));
}

/// What is at this cell of the screen.
pub fn hit(x: u16, y: u16) -> Option<Hit> {
    HITS.with_borrow(|h| {
        h.iter()
            .find(|(r, _)| r.contains((x, y).into()))
            .map(|(_, hit)| *hit)
    })
}

/// A click on a button or a list entry: the highlight goes there and it is Enter.
/// Every other key is passed through.
pub fn click(k: crate::keys::Key, cur: &mut usize) -> crate::keys::Key {
    use crate::keys::Key;
    if let Key::Click(x, y) = k
        && let Some(Hit::Button(i) | Hit::Choice(i)) = hit(x, y)
    {
        *cur = i;
        return Key::Enter;
    }
    k
}

/// The top line: the brand, and `right` at the other end (below it when too long).
fn header(right: &str, w: usize) -> Vec<Row<'static>> {
    let mut spans = vec![Span::styled(
        format!(" {BRAND}"),
        Look::new().fg(ACCENT).add_modifier(Modifier::BOLD),
    )];
    let mut left = 1 + chars(BRAND);
    if left + 2 + chars(TAGLINE) + 3 + chars(right) < w {
        spans.push(Span::raw(format!("  {TAGLINE}")));
        left += 2 + chars(TAGLINE);
    }
    if right.is_empty() {
        return vec![Row::from(spans)];
    }
    if left + 3 + chars(right) < w {
        let gap = " ".repeat(w - left - chars(right) - 1);
        spans.push(Span::styled(format!("{gap}{right}"), look(Style::Dim)));
        return vec![Row::from(spans)];
    }
    let mut v = vec![Row::from(spans)];
    v.extend(
        wrap(right, w.saturating_sub(2), 2)
            .into_iter()
            .map(|l| Row::styled(format!(" {l}"), look(Style::Dim))),
    );
    v
}

/// `more`: lines are out of view, scrolled to with the arrows.
fn card(f: &mut Frame, area: Rect, title: &str, tone: Option<Tone>, more: bool, v: Vec<Row<'static>>) {
    let mut block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(match tone {
            Some(t) => Look::new().fg(colour(t)),
            None => look(Style::Dim),
        })
        .padding(Padding::horizontal(1));
    if !title.is_empty() {
        block = block.title(Span::styled(format!(" {title} "), look(Style::Bold)));
    }
    if more {
        block = block.title_bottom(Span::styled(" ↑/↓ more ", look(Style::Bold)));
    }
    f.render_widget(text(v).block(block), area);
}

/// Put `rows` at line `*y`, cut at the bottom of the screen.
fn put(f: &mut Frame, y: &mut u16, rows: Vec<Row<'static>>) {
    let area = f.area();
    let n = (rows.len() as u16).min(area.height.saturating_sub(*y));
    f.render_widget(
        text(rows),
        Rect {
            y: *y,
            height: n,
            ..area
        },
    );
    *y += n;
}

/// Plain lines, indented one column.
fn margin(v: &[Line]) -> Vec<Row<'static>> {
    v.iter()
        .map(|l| Row::styled(format!(" {}", l.text), look(l.style)))
        .collect()
}

fn styled(style: Style, v: Vec<String>) -> Vec<Line> {
    v.into_iter()
        .map(|text| Line {
            style,
            text,
            choice: None,
        })
        .collect()
}

pub struct HomeView {
    pub health: (Tone, String),
    pub signal: Signal,
    /// The level coming in from the mic, dBFS; `None` while nothing runs.
    pub level: Option<f32>,
    /// What callers hear, or what to do about it.
    pub sentence: String,
    pub notes: Vec<String>,
    pub rows: Vec<(&'static str, String)>,
    pub buttons: Vec<Button>,
    /// Highlight: a row, or (past the rows) a button.
    pub cur: usize,
    /// About the highlighted setting.
    pub about: String,
    pub keys: &'static str,
    pub dirty: bool,
    pub msg: String,
    /// A question with its own buttons (and the highlighted one), in place of the actions.
    pub ask: Option<(String, Vec<Button>, usize)>,
    /// The `?` box, when open.
    pub help: Option<&'static [&'static str]>,
}

/// The settings, a value that does not fit going on the lines below its name. On a
/// `short` window only the highlighted one does; the others are cut.
fn setting_lines(v: &HomeView, w: usize, short: bool) -> (Vec<Row<'static>>, Vec<usize>) {
    let mut out = Vec::new();
    let mut owners = Vec::new();
    for (i, (name, value)) in v.rows.iter().enumerate() {
        let on = i == v.cur && v.ask.is_none();
        let mark = if on { "›" } else { " " };
        let one = format!(" {mark} {name:<11}{value}");
        let parts = if chars(&one) <= w {
            vec![one]
        } else if short && !on {
            vec![cut(&one, w)]
        } else {
            std::iter::once(format!(" {mark} {name}"))
                .chain(
                    wrap(value, w.saturating_sub(6), 3)
                        .into_iter()
                        .map(|l| format!("     {l}")),
                )
                .collect()
        };
        let style = if on {
            look(Style::Selected).add_modifier(Modifier::BOLD)
        } else {
            Look::new()
        };
        owners.extend(std::iter::repeat_n(i, parts.len()));
        out.extend(parts.into_iter().map(|p| Row::styled(format!("{p:<w$}"), style)));
    }
    (out, owners)
}

/// The card at the top, in the richest form that fits `room` lines (borders included).
fn live_card(v: &HomeView, w: usize, room: usize) -> Vec<Row<'static>> {
    let health = || -> Vec<Row<'static>> {
        // A narrow window breaks between the two states, not inside one.
        let lines = if chars(&v.health.1) <= w {
            vec![v.health.1.clone()]
        } else {
            v.health.1.split(" · ").flat_map(|p| wrap(p, w, 2)).collect()
        };
        lines
            .into_iter()
            .map(|l| Row::styled(l, Look::new().fg(colour(v.health.0)).add_modifier(Modifier::BOLD)))
            .collect()
    };
    let level = v.level.map(|db| meter("Your mic", db, w));
    let sentence: Vec<Row<'static>> = wrap(&v.sentence, w, 4).into_iter().map(Row::raw).collect();
    let notes: Vec<String> = v.notes.iter().flat_map(|n| wrap(n, w, 3)).collect();
    let build = |boxes: bool, air: bool, picture: bool, meter: bool| {
        let mut rows = health();
        if air {
            rows.push(Row::default());
        }
        if picture {
            rows.extend(path(&v.signal, w, boxes));
        }
        if air {
            rows.push(Row::default());
        }
        if meter {
            rows.extend(level.clone());
        }
        rows.extend(sentence.iter().cloned());
        rows.extend(notes.iter().map(|l| Row::styled(l.clone(), look(Style::Dim))));
        rows
    };
    // (boxes, blank lines, picture, meter), the richest first.
    for (boxes, air, picture, meter) in [
        (true, true, true, true),
        (true, false, true, true),
        (false, false, true, true),
        (false, false, false, true),
    ] {
        let rows = build(boxes, air, picture, meter);
        let outside = if air { 3 } else { 0 };
        if rows.len() + 2 + outside <= room {
            return rows;
        }
    }
    let mut rows = build(false, false, false, false);
    rows.truncate(room.saturating_sub(2));
    rows
}

/// The actions: what you do with your voice on one line, the rest on the next,
/// where they fit so; else one after the other.
fn action_rows(v: &HomeView, w: usize) -> (Vec<Row<'static>>, Vec<Spot>) {
    let cur = v.cur.checked_sub(v.rows.len());
    let first = v.buttons.len().min(4);
    let (a, b) = v.buttons.split_at(first);
    let (mut top, mut spots) = placed(a, cur.filter(|c| *c < first), w);
    let (rest, more) = placed(b, cur.and_then(|c| c.checked_sub(first)), w);
    if top.len() == 1 && rest.len() <= 1 {
        spots.extend(more.into_iter().map(|(r, x, n, i)| (r + 1, x, n, i + first)));
        top.extend(rest);
        (top, spots)
    } else {
        placed(&v.buttons, cur, w)
    }
}

pub fn home(f: &mut Frame, v: &HomeView) {
    clear_hits();
    let area = f.area();
    let (width, height) = (area.width as usize, area.height as usize);
    let w = inner(width);
    let full = width.saturating_sub(2).max(10);

    // The keys and what there is to say stay at the bottom, whatever the height.
    let mut foot: Vec<Line> = Vec::new();
    if v.dirty {
        let note = "● Unsaved changes: Save & run (s) gives them to your callers.";
        foot.extend(styled(Style::Bold, wrap(note, full, 2)));
    }
    foot.extend(styled(Style::Plain, wrap(&v.msg, full, 4)));
    foot.extend(styled(Style::Dim, hints(v.keys, full)));

    let mut top = header(concat!("v", env!("CARGO_PKG_VERSION")), width);
    let (mut settings, mut owners) = setting_lines(v, width.saturating_sub(1), false);
    let (actions, spots) = match &v.ask {
        Some((question, b, cur)) => {
            let mut a = margin(&styled(Style::Bold, wrap(question, full, 3)));
            let lead = a.len();
            let (rows, spots) = placed(b, Some(*cur), full);
            a.extend(rows);
            let spots = spots.into_iter().map(|(r, x, n, i)| (r + lead, x, n, i));
            (a, spots.collect())
        }
        None => action_rows(v, width),
    };
    let mut need = top.len() + settings.len() + actions.len() + foot.len();
    // A short window: no header, one line a setting, so every action stays in view.
    let short = need + 5 > height;
    if short {
        top.clear();
        (settings, owners) = setting_lines(v, width.saturating_sub(1), true);
        need = settings.len() + actions.len() + foot.len();
    }
    // The live card comes before the headings and gaps.
    let room = height.saturating_sub(need);
    let live = live_card(v, w, room.max(if short { 3 } else { 5 }));
    let mut spare = room.saturating_sub(live.len() + 2);
    let mut take = |n: usize| {
        let ok = spare >= n;
        if ok {
            spare -= n;
        }
        ok
    };
    let heading = take(1);
    let gap = take(1);
    let gap_top = take(1);
    let about = wrap(&v.about, full.saturating_sub(2), 3);
    let about = if v.ask.is_none() && take(about.len()) {
        about
    } else {
        Vec::new()
    };

    let foot_at = area.height.saturating_sub(foot.len() as u16);
    let body = Rect {
        height: foot_at,
        ..area
    };
    {
        let mut y = 0;
        let mut put_in = |rows: Vec<Row<'static>>| {
            let (at, n) = (y, (rows.len() as u16).min(body.height.saturating_sub(y)));
            f.render_widget(text(rows), Rect { y, height: n, ..area });
            y += n;
            at
        };
        put_in(top);
        if gap_top {
            put_in(vec![Row::default()]);
        }
        let n = (live.len() as u16 + 2).min(body.height.saturating_sub(y));
        card(
            f,
            Rect { y, height: n, ..area },
            "",
            Some(v.health.0),
            false,
            live,
        );
        y += n;
        let mut put_in = |rows: Vec<Row<'static>>| {
            let (at, n) = (y, (rows.len() as u16).min(body.height.saturating_sub(y)));
            f.render_widget(text(rows), Rect { y, height: n, ..area });
            y += n;
            at
        };
        if heading {
            put_in(vec![Row::styled(" Settings", look(Style::Dim))]);
        }
        let at = put_in(settings);
        if v.ask.is_none() {
            for (y, i) in (at..body.height).zip(owners) {
                mark(0, y, area.width, Hit::Row(i));
            }
        }
        put_in(
            about
                .into_iter()
                .map(|l| Row::styled(format!("   {l}"), look(Style::Dim)))
                .collect(),
        );
        if gap {
            put_in(vec![Row::default()]);
        }
        let at = put_in(actions);
        mark_buttons(&spots, at, body.height);
    }
    let mut y = foot_at;
    put(f, &mut y, margin(&foot));

    if let Some(keys) = v.help {
        let inside = inner(width);
        // A short window: the blank lines go.
        let short = keys.len() + 3 > height;
        let body: Vec<Row> = keys
            .iter()
            .filter(|k| !short || !k.is_empty())
            .flat_map(|k| {
                if chars(k) <= inside {
                    vec![Row::raw(*k)]
                } else {
                    wrap(k, inside, 3).into_iter().map(Row::raw).collect()
                }
            })
            .collect();
        clear_hits();
        f.render_widget(Clear, area);
        let mut y = 0;
        put(f, &mut y, header("", width));
        let height = area.height.saturating_sub(y).min(body.len() as u16 + 2);
        card(f, Rect { y, height, ..area }, "Keys", None, false, body);
    }
}

/// A piece of a page's card.
pub enum Part {
    Text(Line),
    Path(Signal),
    Meter(String, f32),
}

/// Every screen but home: a titled card, what stays below it, buttons, a message
/// and the keys.
#[derive(Default)]
pub struct Page {
    /// The header's right side: where you are.
    pub right: String,
    pub title: String,
    pub tone: Option<Tone>,
    pub body: Vec<Part>,
    /// Below the card: about the highlighted line.
    pub note: Vec<Line>,
    pub buttons: Vec<Button>,
    pub cur: usize,
    pub msg: String,
    pub keys: &'static str,
    /// Lines of the card scrolled past, on a window too short for them.
    pub scroll: usize,
}

/// A page fitted to a window.
struct Laid {
    top: Vec<Row<'static>>,
    body: Vec<Row<'static>>,
    /// The line to keep in view; `None`: the reader scrolls.
    at: Option<usize>,
    below: Vec<Row<'static>>,
    /// The buttons: where they start in `below`, and each one's place.
    buttons: (usize, Vec<Spot>),
    /// The list entry of each line of `body`.
    choices: Vec<Option<usize>>,
    keys: Vec<Row<'static>>,
    /// Lines for the card, borders included.
    room: usize,
}

/// How far a page can be scrolled on a window of this size.
pub fn overflow(p: &Page, width: usize, height: usize) -> usize {
    let l = lay(p, width, height);
    match l.at {
        Some(_) => 0,
        None => l.body.len().saturating_sub(l.room.saturating_sub(2)),
    }
}

/// ↑/↓ on a page that does not fit; false when the key is not for scrolling.
pub fn scrolled(k: crate::keys::Key, scroll: &mut usize, max: usize) -> bool {
    use crate::keys::Key;
    match k {
        Key::Up if max > 0 => *scroll = (*scroll).min(max).saturating_sub(1),
        Key::Down if max > 0 => *scroll = (*scroll + 1).min(max),
        _ => return false,
    }
    true
}

fn lay(p: &Page, width: usize, height: usize) -> Laid {
    let w = inner(width);
    let full = width.saturating_sub(2).max(10);

    let mut top = header(&p.right, width);
    let mut below = margin(&p.note);
    let mut buttons = (0, Vec::new());
    if !p.buttons.is_empty() {
        below.push(Row::default());
        let (rows, spots) = placed(&p.buttons, Some(p.cur), width);
        buttons = (below.len(), spots);
        below.extend(rows);
    }
    below.extend(margin(&styled(Style::Plain, wrap(&p.msg, full, 4))));
    let keys = margin(&styled(Style::Dim, hints(p.keys, full)));

    let mut room = height.saturating_sub(top.len() + below.len() + keys.len());
    let mut body: Vec<(Row<'static>, Option<usize>)> = Vec::new();
    // The line that must stay in view on a short window.
    let mut at = None;
    let label_w = p
        .body
        .iter()
        .filter_map(|p| match p {
            Part::Meter(l, _) => Some(chars(l)),
            _ => None,
        })
        .max()
        .unwrap_or(0);
    for part in &p.body {
        match part {
            Part::Text(l) => {
                if l.style == Style::Selected {
                    at = Some(body.len());
                    body.push((Row::styled(format!("{:<w$}", l.text), look(l.style)), l.choice));
                } else if chars(&l.text) <= w {
                    body.push((row(l), l.choice));
                } else {
                    body.extend(
                        wrap(&l.text, w, 6)
                            .into_iter()
                            .map(|t| (Row::styled(t, look(l.style)), l.choice)),
                    );
                }
            }
            Part::Path(s) => body.extend(path(s, w, room >= 14).into_iter().map(|r| (r, None))),
            Part::Meter(label, db) => body.push((meter(&format!("{label:<label_w$}"), *db, w), None)),
        }
    }
    // Too long for the window: the blank lines and then the header go.
    if body.len() + 2 > room {
        let blank = |r: &Row| r.spans.iter().all(|s| s.content.trim().is_empty());
        let before = at.map(|a| body[..a].iter().filter(|r| !blank(&r.0)).count());
        body.retain(|r| !blank(&r.0));
        at = before;
        if !p.buttons.is_empty() {
            let n = below.len();
            let lead = below[..buttons.0].iter().filter(|r| blank(r)).count();
            buttons.0 -= lead;
            below.retain(|r| !blank(r));
            room += n - below.len();
        }
        if body.len() + 2 > room {
            room += top.len();
            top.clear();
        }
    }
    let (body, choices) = body.into_iter().unzip();
    Laid {
        top,
        body,
        at,
        below,
        buttons,
        choices,
        keys,
        room,
    }
}

pub fn page(f: &mut Frame, p: &Page) {
    clear_hits();
    let area = f.area();
    let Laid {
        top,
        mut body,
        at,
        below,
        buttons,
        mut choices,
        keys,
        room,
    } = lay(p, area.width as usize, area.height as usize);
    let inside = room.saturating_sub(2);
    let mut more = false;
    if body.len() > inside {
        let range = match at {
            Some(at) => crate::home::window(at, body.len(), inside),
            None => {
                more = true;
                let start = p.scroll.min(body.len() - inside);
                start..start + inside
            }
        };
        body = body.drain(range.clone()).collect();
        choices = choices.drain(range).collect();
    }

    let mut y = 0;
    put(f, &mut y, top);
    let n = (body.len() as u16 + 2).min(room as u16);
    card(f, Rect { y, height: n, ..area }, &p.title, p.tone, more, body);
    for (at, choice) in (y + 1..y + n.saturating_sub(1)).zip(choices) {
        if let Some(i) = choice {
            mark(0, at, area.width, Hit::Choice(i));
        }
    }
    y += n;
    mark_buttons(&buttons.1, y + buttons.0 as u16, area.height);
    put(f, &mut y, below);
    let mut y = area.height.saturating_sub(keys.len() as u16);
    put(f, &mut y, keys);
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn buffer(w: u16, h: u16, draw: impl FnOnce(&mut Frame)) -> Buffer {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(draw).unwrap();
        t.backend().buffer().clone()
    }

    /// The screen as text, one line per row, trailing spaces cut.
    pub fn snapshot(w: u16, h: u16, draw: impl FnOnce(&mut Frame)) -> String {
        let buf = buffer(w, h, draw);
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
            signal: Signal {
                mic: "USB Mic".into(),
                voice: "Clear for calls".into(),
                call: "BlackHole 2ch".into(),
                flowing: true,
            },
            level: Some(-23.0),
            sentence: "Callers hear you. In your call app pick the microphone \"BlackHole 2ch\".".into(),
            notes: Vec::new(),
            rows: vec![
                ("Profile", "Clear for calls (built-in) *".into()),
                ("Mic", "Automatic (the clearest of your mics)".into()),
                ("Output", "Automatic (BlackHole 2ch)".into()),
                ("At login", "On".into()),
            ],
            buttons: crate::home::actions(false, None),
            cur: 0,
            about: "What callers hear. * fits your voice.".into(),
            keys: crate::home::HOME_KEYS,
            dirty: false,
            msg: String::new(),
            ask: None,
            help: None,
        }
    }

    #[test]
    fn home_at_80_by_24() {
        let s = snapshot(80, 24, |f| home(f, &view()));
        println!("{s}");
        for want in [
            "((•)) micmic",
            "● Live in the background",
            "╭ you",
            "│ USB Mic",
            "──>",
            "good",
            "› Profile    Clear for calls (built-in) *",
            "  Output     Automatic (BlackHole 2ch)",
            "What callers hear.",
            "Tune my voice t",
            "Quit q",
            "? help",
        ] {
            assert!(s.contains(want), "{want}\n{s}");
        }
    }

    #[test]
    fn home_when_narrow_keeps_values_actions_and_keys() {
        let mut v = view();
        v.dirty = true;
        v.cur = 2;
        v.rows[2].1 = "CABLE Input (VB-Audio Virtual Cable) (virtual mic)".into();
        for (w, h) in [(50, 20), (40, 30)] {
            let s = snapshot(w, h, |f| home(f, &v));
            println!("{s}");
            for want in [
                "(virtual mic)",
                "Unsaved changes",
                "Save & run",
                "Quit q",
                "Esc quit",
            ] {
                assert!(s.contains(want), "{w}x{h}: {want}\n{s}");
            }
        }
        // Too short for everything: the keys stay.
        assert!(snapshot(40, 8, |f| home(f, &v)).contains("Esc quit"));
        snapshot(5, 2, |f| home(f, &v));
    }

    #[test]
    fn a_small_window_keeps_the_path_and_the_mic_to_pick() {
        let s = snapshot(50, 20, |f| home(f, &view()));
        println!("{s}");
        for want in ["↓ micmic", "\"BlackHole 2ch\"", "starts at login", "good"] {
            let found = s.contains(want) || (want.starts_with('↓') && s.contains("──>"));
            assert!(found, "{want}\n{s}");
        }
    }

    #[test]
    fn a_question_has_buttons_of_its_own() {
        let mut v = view();
        v.ask = Some((
            "Save first?".into(),
            vec![button("Save", Some('s')), button("Discard", Some('d'))],
            1,
        ));
        let s = snapshot(80, 24, |f| home(f, &v));
        assert!(s.contains("Save first?") && s.contains("› Discard"), "{s}");
        assert!(!s.contains("Tune my voice"), "{s}");
    }

    #[test]
    fn help_box_lists_the_keys() {
        let mut v = view();
        v.help = Some(crate::home::HELP);
        for (w, h) in [(80, 24), (50, 20)] {
            let s = snapshot(w, h, |f| home(f, &v));
            for want in ["Keys", "x  stop", "c  check", "w  setup"] {
                assert!(s.contains(want), "{want}\n{s}");
            }
        }
    }

    #[test]
    fn levels_and_state_are_told_without_colour() {
        assert_eq!(verdict(-120.0).0, "no sound");
        assert_eq!(verdict(f32::NAN).0, "no sound");
        assert_eq!(verdict(-60.0).0, "silent");
        assert_eq!(verdict(-48.0).0, "quiet");
        assert_eq!(verdict(-23.0).0, "good");
        assert_eq!(verdict(-2.0).0, "too loud");
        let both = |db| {
            let (a, b) = bar(db, 8);
            a + &b
        };
        assert_eq!(both(-120.0), "░░░░░░░░");
        assert_eq!(both(f32::NAN), "░░░░░░░░");
        assert_eq!(both(-30.0), "████░░░░");
        assert_eq!(both(6.0), "████████");
        let mut v = view();
        let mut plain = buffer(80, 24, |f| home(f, &v));
        assert!(plain.content.iter().any(|c| c.fg != Color::Reset));
        no_colour(&mut plain);
        assert!(plain.content.iter().all(|c| c.fg == Color::Reset));
        v.signal.flowing = false;
        assert!(snapshot(80, 24, |f| home(f, &v)).contains("─x─"));
        assert!(snapshot(50, 20, |f| home(f, &v)).contains("x "));
    }

    #[test]
    fn every_action_stays_on_a_40_by_15_window() {
        let mut v = view();
        let s = snapshot(40, 15, |f| home(f, &v));
        println!("{s}");
        for want in [
            "› Profile",
            "At login",
            "Save & run",
            "Help ?",
            "Quit q",
            "Esc quit",
        ] {
            assert!(s.contains(want), "{want}\n{s}");
        }
        v.help = Some(crate::home::HELP);
        let s = snapshot(40, 15, |f| home(f, &v));
        println!("{s}");
        for want in ["s  save", "q  quit", "Any key closes"] {
            assert!(s.contains(want), "{want}\n{s}");
        }
    }

    #[test]
    fn a_long_page_scrolls_on_a_short_window() {
        let mut p = Page {
            title: "Long".into(),
            body: (0..30)
                .map(|i| {
                    Part::Text(Line {
                        choice: None,
                        style: Style::Plain,
                        text: format!("line {i};"),
                    })
                })
                .collect(),
            keys: "Esc back",
            ..Default::default()
        };
        let max = overflow(&p, 40, 15);
        assert!(max > 0);
        let s = snapshot(40, 15, |f| page(f, &p));
        assert!(s.contains("line 0;") && s.contains("more"), "{s}");
        while p.scroll < max {
            assert!(scrolled(crate::keys::Key::Down, &mut p.scroll, max));
        }
        let s = snapshot(40, 15, |f| page(f, &p));
        assert!(s.contains("line 29;") && s.contains("Esc back"), "{s}");
        assert!(!scrolled(crate::keys::Key::Down, &mut 0, 0));
    }

    #[test]
    fn a_long_list_keeps_the_highlight_in_view() {
        let p = Page {
            title: "Pick".into(),
            body: (0..40)
                .map(|i| {
                    Part::Text(Line {
                        choice: None,
                        style: if i == 33 { Style::Selected } else { Style::Plain },
                        text: format!("item {i}"),
                    })
                })
                .collect(),
            keys: "Esc back",
            ..Default::default()
        };
        let s = snapshot(50, 20, |f| page(f, &p));
        assert!(s.contains("item 33") && s.contains("Esc back"), "{s}");
        snapshot(5, 2, |f| page(f, &p));
    }

    #[test]
    fn a_click_reaches_what_is_drawn_there() {
        for (width, height) in [(80, 24), (40, 15)] {
            let v = view();
            let screen = snapshot(width, height, |f| home(f, &v));
            let find = |want: &str| {
                let (y, l) = screen
                    .lines()
                    .enumerate()
                    .find(|(_, l)| l.contains(want))
                    .unwrap_or_else(|| panic!("{want}\n{screen}"));
                let x = l[..l.find(want).unwrap()].chars().count();
                (x as u16, y as u16)
            };
            let (x, y) = find("At login");
            assert_eq!(hit(x, y), Some(Hit::Row(3)), "{screen}");
            let (x, y) = find("Quit q");
            assert_eq!(hit(x, y), Some(Hit::Button(v.buttons.len() - 1)), "{screen}");
            let mut cur = 0;
            let k = click(crate::keys::Key::Click(x, y), &mut cur);
            assert_eq!((k, cur), (crate::keys::Key::Enter, v.buttons.len() - 1));
        }
        let page_of = crate::home::pick_page(
            "Pick",
            "",
            &[("first".into(), String::new()), ("second".into(), String::new())],
            0,
            76,
        );
        let screen = snapshot(80, 24, |f| page(f, &page_of));
        let y = screen.lines().position(|l| l.contains("second")).unwrap();
        assert_eq!(hit(5, y as u16), Some(Hit::Choice(1)), "{screen}");
    }
}
