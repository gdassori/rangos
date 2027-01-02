// SPDX-License-Identifier: Apache-2.0
//! Draws a model into a window (D07.4): the same column of widgets as `vw run`, told in cards,
//! buttons and lines instead of cells. egui measures and shapes the text and makes triangles of
//! the shapes; which key or click does what is the model's, never a widget's of egui.
//! Everything that is text goes through `sanitize`, and is only ever text.
use egui::epaint::text::{FontData, FontDefinitions, LayoutJob, TextWrapping};
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{pos2, vec2, Align, Align2, Color32, Context, FontFamily, FontId, Galley, Id, LayerId, Order, Painter, Pos2, Rect};
use egui::{Shape, Stroke, StrokeKind};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use view_core::model::{Event, Grid, Key, Modal, Model, Reading, State};
use view_core::ui::{bar_ends, hints, over_time, range, share, state, unit, Scale, Tone, HELP};
use view_core::{runtime, sanitize, Kind};

/// The smallest window that shows a view: a confirmation fits, with two lines of its command.
pub const LEAST: (f32, f32) = (250.0, 240.0);
/// Lines longer than this are not easier to read for being wider.
const WIDEST: f32 = 1100.0;
const MARGIN: f32 = 16.0;
const GAP: f32 = 12.0;
const TITLE: f32 = 48.0;
const FOOT: f32 = 40.0;
/// Inside a card: the line with its name, a row, the names of the columns, a line of a log.
const HEAD: f32 = 40.0;
const ROW: f32 = 27.0;
const COLS: f32 = 26.0;
const LINE: f32 = 19.0;
const PAD: f32 = 10.0;
/// From the edge of a card to its text.
const SIDE: f32 = 16.0;
/// A widget that is one line: a text, a field, a toggle, a slider.
const SINGLE: f32 = 40.0;
const BUTTON: f32 = 34.0;
const CHART: f32 = 190.0;
const BAR: f32 = 88.0;
/// Least height of a table, list, log or chart that has more to show.
const FLEX_MIN: usize = 120;
/// More than any window has.
const ALL: f32 = 1e6;
/// Between the columns of a table where there is room, and the widest one of them.
const BETWEEN: f32 = 26.0;
const COLUMN_MAX: f32 = 420.0;
/// Characters of a cell or a line that are looked at: more than any window shows.
const LONGEST: usize = 2000;
/// A confirmation takes no click before it has been there this long: the second click of a
/// double one is none on what has just come up under the pointer.
const SETTLE: Duration = Duration::from_millis(500);

/// The colours of the theme (D08.7), by the names of its palette.
#[derive(Clone)]
pub struct Colours {
    pub background: Color32,
    foreground: Color32,
    accent: Color32,
    warning: Color32,
    error: Color32,
    success: Color32,
    card: Color32,
    selected: Color32,
    hairline: Color32,
    box_line: Color32,
    muted: Color32,
}

impl Colours {
    /// Every colour with the value `find` has for its name; `None` if one is missing.
    fn from(find: impl Fn(&str) -> Option<Color32>) -> Option<Colours> {
        Some(Colours {
            background: find("background")?,
            foreground: find("foreground")?,
            accent: find("accent")?,
            warning: find("warning")?,
            error: find("error")?,
            success: find("success")?,
            card: find("card")?,
            selected: find("selected")?,
            hairline: find("hairline")?,
            box_line: find("box_line")?,
            muted: find("muted")?,
        })
    }

    /// From what `rang theme --json` prints.
    pub fn of_json(json: &str) -> Option<Colours> {
        let palette = json.split_once("\"palette\"")?.1;
        Colours::from(|name| {
            let value = palette.split_once(&format!("\"{name}\":\""))?.1;
            Color32::from_hex(value.get(..7)?).ok()
        })
    }

    /// The dark theme as it is shipped: what there is without an answer from `rang`.
    pub fn shipped() -> Colours {
        let text = include_str!("../../../cli/data/theme.palette");
        let dark = text.split_once("[os-dark]").map_or("", |(_, t)| t);
        Colours::from(|name| {
            let value = dark.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix('='))?;
            Color32::from_hex(value.trim()).ok()
        })
        .expect("the shipped theme has every colour")
    }

    fn tone(&self, tone: Tone) -> Color32 {
        match tone {
            Tone::Good => self.success,
            Tone::Off => self.muted,
            Tone::Warn => self.warning,
            Tone::Bad => self.error,
        }
    }
}

/// The three faces of the desktop's font (D08.7) from the directory it is installed in.
pub fn fonts(dir: &Path) -> Result<FontDefinitions, String> {
    let mut fonts = FontDefinitions::empty();
    for name in ["DejaVuSans", "DejaVuSans-Bold", "DejaVuSansMono"] {
        let path = dir.join(format!("{name}.ttf"));
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_owned(bytes)));
    }
    let both = |first: &str, then: &str| vec![first.to_string(), then.to_string()];
    fonts.families.insert(FontFamily::Proportional, both("DejaVuSans", "DejaVuSansMono"));
    fonts.families.insert(FontFamily::Monospace, both("DejaVuSansMono", "DejaVuSans"));
    fonts.families.insert(FontFamily::Name("bold".into()), both("DejaVuSans-Bold", "DejaVuSans"));
    Ok(fonts)
}

fn text() -> FontId {
    FontId::proportional(14.0)
}
fn small() -> FontId {
    FontId::proportional(12.5)
}
fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}
fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

struct Hit {
    rect: Rect,
    widget: usize,
    /// For a table or list: where its first row begins, and the position of that row.
    rows: Option<(f32, usize)>,
}

/// What the renderer remembers between frames.
pub struct Ui {
    ctx: Context,
    pub t: Colours,
    /// How far down the view the scroll region is.
    scroll: f32,
    hits: Vec<Hit>,
    body: Rect,
    yes: Rect,
    no: Rect,
    /// The selected row, of the last table or list that is in sight.
    row: Option<Rect>,
    /// Which confirmation is guarded, and since when it is there.
    asked: Option<(u64, Instant)>,
    pointer: Option<Pos2>,
}

/// Where the parts of the scroll region are, from its top.
enum Part {
    /// Behind widgets of one line that stand together.
    Card,
    Single(usize),
    Button(usize),
    Flex(usize),
}

fn flexible(k: Kind) -> bool {
    matches!(k, Kind::Table | Kind::List | Kind::Log | Kind::Chart)
}

/// The start of a text, as long as any window has use for.
fn start(s: &str) -> &str {
    s.char_indices().nth(LONGEST).map_or(s, |(at, _)| &s[..at])
}

/// Paints on a part of the window.
struct Pen<'a> {
    p: Painter,
    t: &'a Colours,
}

impl Pen<'_> {
    /// One line of text, cut with an ellipsis where `most` ends.
    fn lay(&self, s: &str, font: FontId, colour: Color32, most: f32) -> Arc<Galley> {
        let mut job = LayoutJob::simple_singleline(sanitize::line(start(s)), font, colour);
        job.wrap = TextWrapping { max_width: most.max(0.0), max_rows: 1, break_anywhere: true, overflow_character: Some('\u{2026}') };
        self.p.layout_job(job)
    }

    /// Writes a line whose middle is at the height of `at`. Returns the x after it.
    fn put(&self, at: Pos2, s: &str, font: FontId, colour: Color32, most: f32) -> f32 {
        let galley = self.lay(s, font, colour, most);
        let size = galley.size();
        self.p.galley(pos2(at.x, at.y - size.y / 2.0), galley, colour);
        at.x + size.x
    }

    /// The same, ending at `at`. Returns the x before it.
    fn put_right(&self, at: Pos2, s: &str, font: FontId, colour: Color32, most: f32) -> f32 {
        let galley = self.lay(s, font, colour, most);
        let size = galley.size();
        self.p.galley(at - vec2(size.x, size.y / 2.0), galley, colour);
        at.x - size.x
    }

    fn card(&self, r: Rect, focused: bool) {
        let line = if focused { Stroke::new(2.0, self.t.accent) } else { Stroke::new(1.0, self.t.hairline) };
        self.p.rect(r, 10.0, self.t.card, line, StrokeKind::Inside);
    }

    fn button(&self, r: Rect, label: &str, focused: bool, hover: bool, on: bool) {
        let t = self.t;
        let fill = if focused || (hover && on) { t.selected } else { t.card };
        let line = if focused { Stroke::new(2.0, t.accent) } else { Stroke::new(1.0, if on { t.box_line } else { t.hairline }) };
        self.p.rect(r, 7.0, fill, line, StrokeKind::Inside);
        let galley = self.lay(label, text(), if on { t.foreground } else { t.muted }, r.width() - 16.0);
        self.p.galley(r.center() - galley.size() / 2.0, galley, t.foreground);
    }

    /// The mark of a state: full for what needs a look or is well, a ring for what is off.
    fn mark(&self, at: Pos2, tone: Tone) {
        let colour = self.t.tone(tone);
        match tone {
            Tone::Off => self.p.circle_stroke(at, 3.5, Stroke::new(1.5, colour)),
            Tone::Good => self.p.circle_filled(at, 4.0, colour),
            Tone::Warn | Tone::Bad => self.p.circle_filled(at, 5.0, colour),
        };
    }

    /// Keys and what they do: `j/k move  Tab next`, at the end `align` says of the room from
    /// `left` to `right`; what does not fit is left out, the last first.
    fn keys(&self, left: f32, right: f32, y: f32, align: Align, keys: &str) {
        let t = self.t;
        let mut parts = vec![];
        let mut wide = 0.0;
        for part in keys.split("  ").filter(|p| !p.is_empty()) {
            // `type to filter` is no key.
            let (key, does) = part.split_once(' ').filter(|(k, _)| *k != "type").unwrap_or(("", part));
            let key = (!key.is_empty()).then(|| self.lay(key, mono(12.0), t.foreground, 200.0));
            let does = self.lay(does, small(), t.muted, 400.0);
            let w = key.as_ref().map_or(0.0, |k| k.size().x + 18.0) + does.size().x + 16.0;
            if left + wide + w > right + 16.0 {
                break;
            }
            wide += w;
            parts.push((key, does));
        }
        let mut x = if align == Align::Min { left } else { right + 16.0 - wide };
        for (key, does) in parts {
            if let Some(key) = key {
                let size = key.size();
                let r = Rect::from_min_size(pos2(x, y - 10.0), vec2(size.x + 12.0, 20.0));
                self.p.rect(r, 4.0, t.card, Stroke::new(1.0, t.hairline), StrokeKind::Inside);
                self.p.galley(r.center() - size / 2.0, key, t.foreground);
                x = r.max.x + 6.0;
            }
            let size = does.size();
            self.p.galley(pos2(x, y - size.y / 2.0), does, t.muted);
            x += size.x + 16.0;
        }
    }

    /// How much there is above and below what is shown, at the right edge of `r`.
    fn scrollbar(&self, r: Rect, first: usize, shown: usize, all: usize) {
        if shown == 0 || all <= shown {
            return;
        }
        let long = (r.height() * shown as f32 / all as f32).max(24.0).min(r.height());
        let from = r.min.y + (r.height() - long) * first as f32 / (all - shown) as f32;
        let bar = Rect::from_min_size(pos2(r.max.x - 4.0, from), vec2(4.0, long));
        self.p.rect_filled(bar, 2.0, self.t.hairline);
    }
}

/// How a column of a table is drawn.
struct Column {
    w: f32,
    /// Numbers stand at the right of their column.
    right: bool,
    /// Its cells have the mark of a state in front of them.
    marked: bool,
}

/// `12`, `3.4%`, `1.2G`.
fn number(s: &str) -> bool {
    let s = s.trim().trim_end_matches(['%', 'B', 'i', 'K', 'k', 'M', 'm', 'G', 'g', 'T']);
    s.parse::<f64>().is_ok_and(f64::is_finite)
}

/// The columns of a grid, and the room between two of them.
fn columns(pen: &Pen, g: &Grid, table: bool, room: f32) -> (Vec<Column>, f32) {
    const MARKED: f32 = 16.0;
    let mut cols: Vec<Column> = vec![];
    for (c, name) in g.cols.iter().enumerate() {
        let cells = || g.vis.iter().take(LONGEST).filter_map(|&r| g.rows[r].get(c)).map(|s| start(s));
        let marked = cells().any(|s| state(s).is_some());
        let right = table && cells().any(number) && cells().all(|s| number(s) || matches!(s.trim(), "" | "-"));
        // Those with the most letters: one of them is the widest, or next to it.
        let most = cells().map(|s| s.chars().count()).max().unwrap_or(0);
        let mut w = if table { pen.lay(name, small(), pen.t.muted, COLUMN_MAX).size().x } else { 0.0 };
        for s in cells().filter(|s| s.chars().count() * 5 >= most * 4).take(24) {
            w = w.max(pen.lay(state(s).map_or(s, |s| s.1), text(), pen.t.foreground, COLUMN_MAX).size().x);
        }
        cols.push(Column { w: (w + 1.0).ceil() + if marked { MARKED } else { 0.0 }, right, marked });
    }
    // Too wide together: they stand closer, and then the widest texts give way. A number with
    // its end cut off would be another number, so those go last.
    let gaps = cols.len().saturating_sub(1) as f32;
    let sum = |cols: &[Column], right: bool| cols.iter().filter(|c| c.right == right).map(|c| c.w).sum::<f32>();
    let wide = sum(&cols, true) + sum(&cols, false);
    let between = if wide + gaps * BETWEEN > room { BETWEEN / 2.0 } else { BETWEEN };
    let room = (room - between * gaps).max(0.0);
    if wide > room {
        for right in [false, true] {
            let wants: Vec<usize> = cols.iter().filter(|c| c.right == right).map(|c| c.w as usize).collect();
            let got = share(&wants, 30, (room - sum(&cols, !right)).max(0.0) as usize);
            for (col, w) in cols.iter_mut().filter(|c| c.right == right).zip(got) {
                col.w = w as f32;
            }
        }
    } else if let Some(last) = cols.last_mut().filter(|c| !c.right) {
        // The last one takes what is left of the line, unless it is of numbers.
        last.w += room - wide;
    }
    (cols, between)
}

/// A cell of a table or list, or the value of a text. A word that names a state has its mark in
/// front of it; the word is there in any case, in the colour of all text.
fn cell(pen: &Pen, at: Pos2, col: &Column, s: &str, font: FontId, colour: Color32) {
    if col.right {
        pen.put_right(at + vec2(col.w, 0.0), s, font, colour, col.w);
        return;
    }
    let state = state(s);
    let shift = if col.marked { 16.0 } else { 0.0 };
    if let Some((tone, _)) = state.filter(|_| col.marked) {
        pen.mark(at + vec2(5.0, 0.0), tone);
    }
    let font = if state.is_some_and(|s| s.0 == Tone::Bad) { bold(font.size) } else { font };
    pen.put(at + vec2(shift, 0.0), state.map_or(s, |s| s.1), font, colour, col.w - shift);
}

/// The height a table, list, log or chart has a use for. What only the data decides makes the things
/// below it move under the pointer when the data comes: the one table, list or log of a view takes
/// all there is.
fn needs(m: &Model, i: usize) -> f32 {
    let rows = |k: Kind| flexible(k) && k != Kind::Chart;
    match &m.w[i].state {
        State::Grid(_) | State::Log(_) if m.view.widgets.iter().filter(|w| rows(w.kind)).count() == 1 => ALL,
        // All rows, not those the filter leaves: the view keeps its place while one types.
        State::Grid(g) => {
            let names = if m.view.widgets[i].kind == Kind::Table { COLS } else { 0.0 };
            HEAD + names + g.rows.len().max(1) as f32 * ROW + PAD
        }
        State::Log(l) => HEAD + l.lines.len().max(1) as f32 * LINE + PAD,
        // A chart that shares the window must not resize when an asynchronous source
        // first produces a series (or a manual refresh appends to a one-value chart).
        // A lone chart can still use the compact bar layout without moving other widgets.
        State::Chart(c)
            if m.view.widgets.len() > 1 || over_time(&m.view.widgets[i], c.len()) => CHART,
        _ => BAR,
    }
}

/// Where the widgets are, in file order in one column `w` wide, and how high it is. `room`: what
/// is shown of it at a time.
fn plan(pen: &Pen, m: &Model, w: f32, room: f32) -> (Vec<(Rect, Part)>, f32) {
    let ws = &m.view.widgets;
    let (mut parts, mut y, mut i) = (vec![], 0.0, 0);
    // First with the flexible ones at no height; then they share what the fixed ones leave.
    while i < ws.len() {
        let (first, kind) = (i, ws[i].kind);
        if flexible(kind) {
            parts.push((Rect::from_min_size(pos2(0.0, y), vec2(w, 0.0)), Part::Flex(i)));
            i += 1;
        } else if kind == Kind::Button {
            let mut x = 0.0;
            while i < ws.len() && ws[i].kind == Kind::Button {
                let bw = (pen.lay(&m.label(i), text(), pen.t.foreground, w).size().x + 36.0).ceil().clamp(84.0, w.max(84.0));
                if x > 0.0 && x + bw > w {
                    (x, y) = (0.0, y + BUTTON + 8.0);
                }
                parts.push((Rect::from_min_size(pos2(x, y), vec2(bw, BUTTON)), Part::Button(i)));
                x += bw + 8.0;
                i += 1;
            }
            y += BUTTON;
        } else {
            while i < ws.len() && !flexible(ws[i].kind) && ws[i].kind != Kind::Button {
                i += 1;
            }
            let h = (i - first) as f32 * SINGLE + 8.0;
            parts.push((Rect::from_min_size(pos2(0.0, y), vec2(w, h)), Part::Card));
            for n in first..i {
                let at = y + 4.0 + (n - first) as f32 * SINGLE;
                parts.push((Rect::from_min_size(pos2(0.0, at), vec2(w, SINGLE)), Part::Single(n)));
            }
            y += h;
        }
        y += GAP;
    }
    let fixed = (y - GAP).max(0.0);
    let wants: Vec<usize> = parts.iter().filter_map(|(_, p)| if let Part::Flex(i) = p { Some(needs(m, *i) as usize) } else { None }).collect();
    let mut got = share(&wants, FLEX_MIN, (room - fixed).max(0.0) as usize).into_iter();
    let mut down = 0.0;
    for (r, part) in &mut parts {
        *r = r.translate(vec2(0.0, down));
        if let Part::Flex(_) = part {
            let h = (got.next().unwrap_or(0) as f32).min(room.floor());
            r.max.y = r.min.y + h;
            down += h;
        }
    }
    (parts, fixed + down)
}

/// The first line of a card: what it is, what it holds, and at its right what is wrong with it.
fn head(pen: &Pen, r: Rect, m: &Model, i: usize, name: &str, extra: &str, now: Instant) {
    let t = pen.t;
    let y = r.min.y + HEAD / 2.0 + 1.0;
    let (left, mut right) = (r.min.x + SIDE, r.max.x - SIDE);
    if let Some(note) = m.source_note(i, now) {
        let failed = m.w[i].src.as_ref().is_some_and(|s| s.stale.is_some());
        right = pen.put_right(pos2(right, y), &note, small(), if failed { t.foreground } else { t.muted }, (right - left) * 0.6);
        if failed {
            right -= 12.0;
            pen.mark(pos2(right, y), Tone::Bad);
        }
        right -= 16.0;
    }
    let x = pen.put(pos2(left, y), name, bold(14.0), t.foreground, right - left) + 12.0;
    if let State::Grid(g) = &m.w[i].state {
        // What the rows are filtered by, with the cursor while it is typed.
        if g.filtering || !g.filter.is_empty() {
            let x = pen.put(pos2(x, y), extra, small(), t.muted, right - x) + 12.0;
            let end = pen.put(pos2(x, y), &format!("/{}", g.filter), mono(13.0), t.foreground, right - x - 4.0);
            if g.filtering {
                pen.p.vline(end + 2.0, y - 8.0..=y + 8.0, Stroke::new(2.0, t.accent));
            }
            return;
        }
    }
    pen.put(pos2(x, y), extra, small(), t.muted, right - x);
}

fn flex(pen: &Pen, r: Rect, m: &mut Model, i: usize, now: Instant, pointer: Option<Pos2>, row: &mut Option<Rect>) -> Option<(f32, usize)> {
    let t = pen.t;
    let focused = m.focus == Some(i);
    let table = m.view.widgets[i].kind == Kind::Table;
    let stale = m.w[i].src.as_ref().is_some_and(|s| s.stale.is_some());
    let loaded = m.w[i].src.as_ref().is_some_and(|s| s.loaded);
    let ink = if stale { t.muted } else { t.foreground };
    let label = m.label(i);
    let (name, unit) = if m.view.widgets[i].kind == Kind::Chart { unit(&label) } else { (label.as_str(), "") };
    let extra = match &m.w[i].state {
        State::Grid(g) if g.vis.len() != g.rows.len() => format!("{} of {} rows", g.vis.len(), g.rows.len()),
        State::Grid(g) if g.rows.len() == 1 => "1 row".into(),
        State::Grid(g) => format!("{} rows", g.rows.len()),
        State::Chart(c) if c.len() > 1 => format!("last {} values", c.len()),
        State::Log(l) if !l.follow => "scrolled, G follows the end".into(),
        _ => String::new(),
    };
    pen.card(r, focused);
    head(pen, r, m, i, name, &extra, now);
    let inside = Rect::from_min_max(pos2(r.min.x + SIDE, r.min.y + HEAD), pos2(r.max.x - SIDE, r.max.y - PAD));
    let clipped = Pen { p: pen.p.with_clip_rect(pen.p.clip_rect().intersect(r.shrink(2.0))), t };
    let pen = &clipped;
    match &mut m.w[i].state {
        State::Grid(g) => {
            let (cols, between) = columns(pen, g, table, inside.width() - 8.0);
            let mut y = inside.min.y;
            if table {
                let mut x = inside.min.x;
                for (name, col) in g.cols.iter().zip(&cols) {
                    let at = pos2(x + if col.marked { 16.0 } else { 0.0 }, y + COLS / 2.0 - 2.0);
                    if col.right {
                        pen.put_right(at + vec2(col.w, 0.0), name, small(), t.muted, col.w);
                    } else {
                        pen.put(at, name, small(), t.muted, col.w);
                    }
                    x += col.w + between;
                }
                y += COLS;
                if !cols.is_empty() {
                    pen.p.hline(r.min.x + 2.0..=r.max.x - 2.0, y - 1.0, Stroke::new(1.0, t.hairline));
                }
            }
            let page = ((inside.max.y - y + 1.0) / ROW).max(0.0) as usize;
            g.page = page;
            if let Some(p) = g.pos() {
                if p < g.top {
                    g.top = p;
                } else if page > 0 && p >= g.top + page {
                    g.top = (p + 1).saturating_sub(page);
                }
            }
            g.top = g.top.min(g.vis.len().saturating_sub(page));
            for (n, &at) in g.vis.iter().skip(g.top).take(page).enumerate() {
                let line = Rect::from_min_size(pos2(r.min.x + 6.0, y + n as f32 * ROW), vec2(r.width() - 12.0, ROW));
                if g.sel == Some(at) {
                    *row = Some(line);
                    pen.p.rect_filled(line, 5.0, t.selected);
                    // The row an action acts on; in the accent where the keyboard is.
                    let bar = Rect::from_min_size(line.min + vec2(0.0, 5.0), vec2(3.0, ROW - 10.0));
                    pen.p.rect_filled(bar, 1.5, if focused { t.accent } else { t.box_line });
                } else if pointer.is_some_and(|p| line.contains(p)) {
                    pen.p.rect_stroke(line, 5.0, Stroke::new(1.0, t.hairline), StrokeKind::Inside);
                }
                let mut x = inside.min.x;
                for (s, col) in g.rows[at].iter().zip(&cols) {
                    cell(pen, pos2(x, line.center().y), col, s, text(), ink);
                    x += col.w + between;
                }
            }
            if g.vis.is_empty() && loaded {
                let none = if g.rows.is_empty() { "nothing here" } else { "no row has that text" };
                pen.put(pos2(inside.min.x, y + ROW / 2.0), none, text(), t.muted, inside.width());
            }
            let bar = Rect::from_min_max(pos2(inside.min.x, y + 2.0), inside.max + vec2(SIDE - 6.0, 0.0));
            pen.scrollbar(bar, g.top, page, g.vis.len());
            Some((y, g.top))
        }
        State::Log(l) => {
            let page = ((inside.height() + 1.0) / LINE).max(0.0) as usize;
            l.page = page;
            let last = l.lines.len().saturating_sub(page);
            let top = if l.follow { last } else { l.top.min(last) };
            for (n, line) in l.lines.iter().skip(top).take(page).enumerate() {
                let at = inside.min + vec2(0.0, (n as f32 + 0.5) * LINE);
                pen.put(at, line, mono(13.0), ink, inside.width() - 4.0);
            }
            pen.scrollbar(inside.translate(vec2(SIDE - 6.0, 0.0)), top, page, l.lines.len());
            None
        }
        State::Chart(c) => {
            if let Some(&v) = c.back() {
                let value = Scale::of(v, unit).label(v);
                let at = pos2(r.max.x - SIDE, r.min.y + HEAD / 2.0 + 1.0);
                if !stale {
                    pen.put_right(at, &value, bold(16.0), t.foreground, inside.width() / 2.0);
                }
            }
            let values: Vec<f64> = c.iter().copied().collect();
            match values[..] {
                [] => {}
                [v] if !over_time(&m.view.widgets[i], 1) => bar(pen, inside, v, unit),
                _ => curve(pen, inside, &values, unit),
            }
            None
        }
        _ => None,
    }
}

/// One value on a scale whose ends are written under it.
fn bar(pen: &Pen, r: Rect, v: f64, unit: &str) {
    let t = pen.t;
    let (lo, hi) = bar_ends(v, unit);
    let (left, right) = Scale::of(lo.abs().max(hi), unit).ends(lo, hi);
    let track = Rect::from_min_size(r.min + vec2(0.0, 2.0), vec2(r.width(), 8.0));
    pen.p.rect(track, 4.0, t.selected, Stroke::new(1.0, t.hairline), StrokeKind::Inside);
    let on = ((v - lo) / (hi - lo)).clamp(0.0, 1.0) as f32 * track.width();
    if on > 0.0 {
        pen.p.rect_filled(Rect::from_min_size(track.min, vec2(on.max(8.0), 8.0)), 4.0, t.accent);
    }
    pen.put(pos2(r.min.x, track.max.y + 12.0), &left, small(), t.muted, r.width() / 2.0);
    pen.put_right(pos2(r.max.x, track.max.y + 12.0), &right, small(), t.muted, r.width() / 2.0);
}

/// The values over time as a line, the last one at the right edge, however many there are; the first
/// one alone is a point there. Both ends of the scale are written at its left.
fn curve(pen: &Pen, r: Rect, values: &[f64], unit: &str) {
    let t = pen.t;
    let (lo, hi) = range(values, unit);
    let (bottom, top) = Scale::of(lo.abs().max(hi.abs()), unit).ends(lo, hi);
    let r = Rect::from_min_max(r.min + vec2(0.0, 8.0), r.max - vec2(0.0, 6.0));
    let wide = [&top, &bottom].map(|s| pen.lay(s, small(), t.muted, r.width() / 3.0).size().x);
    let x0 = r.min.x + wide[0].max(wide[1]) + 10.0;
    for (s, y) in [(&top, r.min.y), (&bottom, r.max.y)] {
        pen.put_right(pos2(x0 - 10.0, y), s, small(), t.muted, r.width() / 3.0);
        pen.p.hline(x0..=r.max.x, y, Stroke::new(1.0, t.hairline));
    }
    let step = (r.max.x - x0) / (values.len() - 1).max(1) as f32;
    let points: Vec<Pos2> = values.iter().enumerate().map(|(n, v)| {
        let part = ((v - lo) / (hi - lo)).clamp(0.0, 1.0) as f32;
        pos2(r.max.x - (values.len() - 1 - n) as f32 * step, r.max.y - part * r.height())
    }).collect();
    if let [one] = points[..] {
        pen.p.circle_filled(one, 3.0, t.accent);
        return;
    }
    // What is under the line, in a breath of its colour.
    let mut under = Mesh::default();
    for p in &points {
        let n = under.vertices.len() as u32;
        if n > 0 {
            under.indices.extend([n - 2, n - 1, n, n, n - 1, n + 1]);
        }
        let color = t.accent.gamma_multiply(0.14);
        under.vertices.extend([*p, pos2(p.x, r.max.y)].map(|pos| Vertex { pos, uv: WHITE_UV, color }));
    }
    pen.p.add(Shape::mesh(under));
    pen.p.add(Shape::line(points, Stroke::new(2.0, t.accent)));
}

/// A widget of one line in its card.
fn single(pen: &Pen, r: Rect, m: &Model, i: usize, now: Instant) {
    let t = pen.t;
    let wd = &m.view.widgets[i];
    let focused = m.focus == Some(i);
    let stale = m.w[i].src.as_ref().is_some_and(|s| s.stale.is_some());
    let ink = if stale { t.muted } else { t.foreground };
    let (y, left, mut right) = (r.center().y, r.min.x + SIDE, r.max.x - SIDE);
    if let Some(note) = m.source_note(i, now) {
        right = pen.put_right(pos2(right, y), &note, small(), t.muted, (right - left) / 2.0);
        if stale {
            right -= 12.0;
            pen.mark(pos2(right, y), Tone::Bad);
        }
        right -= 12.0;
    }
    if focused {
        let bar = Rect::from_min_size(pos2(r.min.x + 6.0, y - 9.0), vec2(3.0, 18.0));
        pen.p.rect_filled(bar, 1.5, t.accent);
    }
    let label = m.label(i);
    // Labels of one card end at the same place, so that what follows them stands in a column.
    let after = |x: f32| x.max(left + 130.0f32.min(r.width() * 0.3)) + 14.0;
    match (&m.w[i].state, wd.kind) {
        (State::Grid(g), kind) => {
            let first = g.rows.first().map(|r| r.join("  ")).unwrap_or_default();
            let lead = match (kind, &wd.label) {
                (Kind::Image, _) => "image",
                (_, Some(l)) => l.as_str(),
                _ => "",
            };
            let x = if lead.is_empty() { left } else { after(pen.put(pos2(left, y), lead, text(), t.muted, right - left)) };
            let col = Column { w: (right - x).max(0.0), right: false, marked: state(&first).is_some() };
            cell(pen, pos2(x, y), &col, &first, text(), ink);
        }
        (State::Field(v), _) => {
            let x = after(pen.put(pos2(left, y), &label, text(), t.muted, (right - left) / 2.0));
            let edge = Rect::from_min_max(pos2(x, y - 15.0), pos2(right.min(x + 560.0), y + 15.0));
            let line = if focused { Stroke::new(2.0, t.accent) } else { Stroke::new(1.0, t.box_line) };
            pen.p.rect(edge, 6.0, t.background, line, StrokeKind::Inside);
            let inner = edge.shrink2(vec2(10.0, 0.0));
            let typed = pen.lay(v, text(), t.foreground, f32::INFINITY);
            // The end of a long value stays in sight while it is typed.
            let x = inner.min.x.min(inner.max.x - 3.0 - typed.size().x);
            let (h, end) = (typed.size().y, x + typed.size().x);
            pen.p.with_clip_rect(pen.p.clip_rect().intersect(inner)).galley(pos2(x, y - h / 2.0), typed, t.foreground);
            if focused {
                pen.p.vline(end + 1.5, y - 9.0..=y + 9.0, Stroke::new(1.5, t.accent));
            }
        }
        (State::Toggle(on), _) => {
            let x = after(pen.put(pos2(left, y), &label, text(), t.foreground, (right - left) / 2.0));
            let pill = Rect::from_min_size(pos2(x, y - 10.0), vec2(38.0, 20.0));
            let is = *on == Some(true);
            pen.p.rect(pill, 10.0, if is { t.accent } else { t.background }, Stroke::new(1.0, if is { t.accent } else { t.box_line }), StrokeKind::Inside);
            let knob = if is { t.background } else { t.box_line };
            let word = match on {
                Some(true) => "on",
                Some(false) => "off",
                None => "not known yet",
            };
            if on.is_some() {
                pen.p.circle_filled(pos2(if is { pill.max.x - 10.0 } else { pill.min.x + 10.0 }, y), 6.0, knob);
            }
            pen.put(pos2(pill.max.x + 10.0, y), word, small(), t.muted, right - pill.max.x);
        }
        (State::Slider(v), _) => {
            let (lo, hi) = wd.range.unwrap_or((0, 1));
            let x = after(pen.put(pos2(left, y), &label, text(), t.foreground, (right - left) / 2.0));
            // The range of a slider may span all of i64.
            let part = ((i128::from(*v) - i128::from(lo)) as f64 / (i128::from(hi) - i128::from(lo)).max(1) as f64).clamp(0.0, 1.0);
            let track = Rect::from_min_size(pos2(x, y - 3.0), vec2((right - x - 150.0).clamp(20.0, 280.0), 6.0));
            pen.p.rect(track, 3.0, t.selected, Stroke::new(1.0, t.hairline), StrokeKind::Inside);
            let at = track.min.x + part as f32 * track.width();
            pen.p.rect_filled(Rect::from_min_max(track.min, pos2(at, track.max.y)), 3.0, t.accent);
            pen.p.circle(pos2(at, y), 7.0, t.accent, Stroke::new(2.0, t.card));
            let x = pen.put(pos2(track.max.x + 16.0, y), &v.to_string(), bold(14.0), t.foreground, 100.0);
            pen.put(pos2(x + 8.0, y), &format!("{lo} to {hi}"), small(), t.muted, right - x);
        }
        (_, Kind::Form) => _ = pen.put(pos2(left, y), &label, bold(14.0), t.foreground, right - left),
        _ => _ = pen.put(pos2(left, y), &label, text(), t.foreground, right - left),
    }
}

impl Ui {
    pub fn new(fonts: FontDefinitions, t: Colours) -> Ui {
        let ctx = Context::default();
        ctx.set_fonts(fonts);
        // Small discs as triangles too: as pictures they want a smoother look at the texture
        // than `raster` has for glyphs, which are on whole pixels.
        ctx.tessellation_options_mut(|o| o.prerasterized_discs = false);
        let none = Rect::NOTHING;
        Ui { ctx, t, scroll: 0.0, hits: vec![], body: none, yes: none, no: none, row: None, asked: None, pointer: None }
    }

    /// Lays out the model for a window of `size` points with `scale` pixels each. `m` is mutable
    /// only for what a renderer keeps in it: the first row and the page of tables, lists and
    /// logs, and how far the command of a confirmation has been shown.
    pub fn frame(&mut self, m: &mut Model, size: (f32, f32), scale: f32, now: Instant) -> egui::FullOutput {
        let window = Rect::from_min_size(Pos2::ZERO, vec2(size.0, size.1));
        let mut input = egui::RawInput { screen_rect: Some(window), max_texture_side: Some(4096), ..Default::default() };
        input.viewports.entry(input.viewport_id).or_default().native_pixels_per_point = Some(scale);
        self.ctx.begin_pass(input);
        let t = self.t.clone();
        let layer = |order| Painter::new(self.ctx.clone(), LayerId::new(order, Id::unique("view")), window);
        let pen = Pen { p: layer(Order::Background), t: &t };
        let front = Pen { p: layer(Order::Foreground), t: &t };
        self.hits.clear();
        (self.yes, self.no, self.row) = (Rect::NOTHING, Rect::NOTHING, None);
        if too_small(size) {
            pen.p.text(window.center(), Align2::CENTER_CENTER, "window too small", text(), t.foreground);
        } else {
            self.view(&pen, m, window, now);
            self.modal(&front, m, window, scale, now);
        }
        self.ctx.end_pass()
    }

    fn view(&mut self, pen: &Pen, m: &mut Model, window: Rect, now: Instant) {
        let t = pen.t;
        let w = (window.width() - 2.0 * MARGIN).min(WIDEST);
        let x0 = ((window.width() - w) / 2.0).round();
        let pointer = self.pointer.filter(|_| m.modal == Modal::None);

        // The title, and how old the data of the focused widget is.
        let y = TITLE / 2.0 + 2.0;
        let mut right = x0 + w;
        if let Some(age) = m.focus_age(now) {
            right = pen.put_right(pos2(right, y), &age, small(), t.muted, w / 2.0) - 16.0;
        }
        pen.put(pos2(x0, y), &m.view.title, bold(18.0), t.foreground, right - x0);

        // The result of the last action, then the keys.
        let line = window.max.y - FOOT;
        pen.p.hline(window.min.x..=window.max.x, line, Stroke::new(1.0, t.hairline));
        let y = line + FOOT / 2.0;
        let mut x = x0;
        if let Some(s) = m.status_text(now) {
            let ran = m.status.as_ref().is_some_and(|s| s.ran);
            x = pen.put(pos2(x, y), &s, bold(13.0), t.foreground, w * 0.6) + 12.0;
            if ran {
                x = pen.put(pos2(x, y), "o: output", small(), t.muted, w / 4.0) + 24.0;
            }
        }
        pen.keys(x, x0 + w, y, Align::Max, hints(m));

        // The view is a column that can be far longer than the window; the part around the
        // focused widget is shown.
        let body = Rect::from_min_max(pos2(0.0, TITLE), pos2(window.max.x, line - GAP));
        self.body = body;
        let (parts, long) = plan(pen, m, w, body.height());
        let of = |part: &Part| match part {
            Part::Single(i) | Part::Button(i) | Part::Flex(i) => Some(*i),
            Part::Card => None,
        };
        if let Some((r, _)) = parts.iter().find(|(_, p)| m.focus.is_some() && of(p) == m.focus) {
            if r.min.y < self.scroll {
                self.scroll = r.min.y;
            } else if r.max.y > self.scroll + body.height() {
                self.scroll = (r.max.y - body.height()).min(r.min.y);
            }
        }
        self.scroll = self.scroll.min(long - body.height()).max(0.0).round();
        let pen = &Pen { p: pen.p.with_clip_rect(body), t };
        for (r, part) in &parts {
            let r = r.translate(vec2(x0, body.min.y - self.scroll));
            if !r.intersects(body) {
                continue;
            }
            let mut rows = None;
            let hover = pointer.is_some_and(|p| r.contains(p) && body.contains(p));
            match *part {
                Part::Card => pen.card(r, false),
                Part::Single(i) => single(pen, r, m, i, now),
                Part::Button(i) => pen.button(r, &m.label(i), m.focus == Some(i), hover, true),
                Part::Flex(i) => rows = flex(pen, r, m, i, now, pointer.filter(|p| body.contains(*p)), &mut self.row),
            }
            if let Some(widget) = of(part) {
                self.hits.push(Hit { rect: r, widget, rows });
            }
        }
        if long > body.height() {
            let r = Rect::from_min_max(body.min, body.max - vec2(4.0, 0.0));
            pen.scrollbar(r, self.scroll as usize, body.height() as usize, long as usize);
        }
    }

    /// A box in front of the view, which is dimmed: beside the row an action is about, so that
    /// this stays in sight, else in the middle. Returns its inside.
    fn popup(pen: &Pen, window: Rect, size: egui::Vec2, beside: Option<Rect>, title: &str) -> Rect {
        let t = pen.t;
        pen.p.rect_filled(window, 0.0, Color32::from_black_alpha(110));
        let r = Rect::from_center_size(window.center(), size.min(window.size() - vec2(16.0, 16.0)));
        let y = beside.map_or(r.min.y, |row| match () {
            () if row.max.y + 12.0 + r.height() + 8.0 <= window.max.y => (row.max.y + 12.0).max(r.min.y),
            () if row.min.y - 12.0 - r.height() >= 8.0 => row.min.y - 12.0 - r.height(),
            () => r.min.y,
        });
        let r = Rect::from_min_size(pos2(r.min.x, y).round(), r.size().floor());
        pen.p.rect(r, 12.0, t.card, Stroke::new(2.0, t.accent), StrokeKind::Inside);
        pen.put(r.min + vec2(20.0, 28.0), title, bold(16.0), t.foreground, r.width() - 40.0);
        Rect::from_min_max(r.min + vec2(20.0, 48.0), r.max - vec2(20.0, 16.0))
    }

    fn modal(&mut self, pen: &Pen, m: &mut Model, window: Rect, scale: f32, now: Instant) {
        let t = pen.t;
        if !matches!(m.modal, Modal::Confirm { .. }) {
            self.asked = None;
        } else if !self.asked.is_some_and(|(id, _)| id == m.modal_gen) {
            self.asked = Some((m.modal_gen, now));
        }
        match &mut m.modal {
            Modal::None => {}
            Modal::Confirm { widget, label, argv, yes, read } => {
                let root = m.view.widgets[*widget].action.as_ref().is_some_and(|a| a.root);
                // Heights: the question; around the command; the buttons and what is over them.
                const ASK: f32 = 30.0;
                const FRAME: f32 = 20.0;
                let w = window.width().min(680.0) - 16.0;
                let cols = (w - 40.0 - 28.0).floor();
                let mut job = LayoutJob::simple(sanitize::line(&runtime::display(argv)), mono(14.0), t.foreground, cols);
                job.sections[0].format.line_height = Some(20.0);
                // As it is: at any character, and no blank at the end of a line is dropped.
                job.wrap.break_anywhere = true;
                job.keep_trailing_whitespace = true;
                let command = pen.p.layout_job(job);
                let lines = command.rows.len();
                let high = command.rows.iter().map(|r| r.rect().height()).fold(1.0, f32::max).ceil();
                let chrome = 48.0 + 16.0 + ASK + FRAME + 20.0 + BUTTON;
                let fits = |chrome: f32| ((window.height() - 16.0 - chrome) / high).max(0.0) as usize;
                // A line that says where it is, if not all of the command fits.
                let chrome = if lines > fits(chrome).min(16) { chrome + 16.0 } else { chrome };
                let page = lines.min(fits(chrome)).min(16);
                let inner = Self::popup(pen, window, vec2(w, chrome + page as f32 * high), self.row, &format!("Confirm: {label}"));
                // What is counted as read is what this frame really holds.
                let wrapped = (cols * scale) as u16;
                if read.width != wrapped {
                    // Wrapped anew (first frame, or another size): read again from the top.
                    *read = Reading { width: wrapped, ..Reading::default() };
                }
                read.page = page;
                read.top = read.top.min(lines - page);
                if page > 0 && read.top <= read.shown {
                    read.shown = read.shown.max(read.top + page);
                }
                read.complete = read.complete || read.shown >= lines;
                let (top, complete, more) = (read.top, read.complete, lines > page);

                let ask = if root { "Run this command as root?" } else { "Run this command?" };
                pen.put(inner.min + vec2(0.0, 12.0), ask, text(), t.foreground, inner.width());
                let frame = Rect::from_min_size(inner.min + vec2(0.0, ASK), vec2(inner.width(), page as f32 * high + FRAME));
                pen.p.rect(frame, 7.0, t.background, Stroke::new(1.0, t.box_line), StrokeKind::Inside);
                for (n, row) in command.rows.iter().skip(top).take(page).enumerate() {
                    // Row by row, so that what is on the screen is what was counted.
                    let mut one = Galley::clone(&command);
                    one.rows = vec![row.clone()];
                    let up = row.pos.y;
                    pen.p.galley(frame.min + vec2(14.0, FRAME / 2.0 + n as f32 * high - up), Arc::new(one), t.foreground);
                }
                let y = frame.max.y + 14.0;
                if more {
                    let at = format!("lines {} to {} of {lines}", top + 1, top + page);
                    pen.put(pos2(inner.min.x, y), &at, small(), t.muted, inner.width());
                    let track = Rect::from_min_max(frame.min + vec2(0.0, 6.0), frame.max - vec2(5.0, 6.0));
                    pen.scrollbar(track, top, page, lines);
                }
                // Yes cannot be chosen before the end of the command has been shown.
                let size = vec2(92.0, BUTTON);
                self.yes = Rect::from_min_size(inner.max - size, size);
                self.no = self.yes.translate(vec2(-size.x - 8.0, 0.0));
                let over = |r: Rect| self.pointer.is_some_and(|p| r.contains(p));
                pen.button(self.no, "No", !*yes, over(self.no), true);
                pen.button(self.yes, "Yes", *yes, over(self.yes), complete);
                let keys = match (complete, more) {
                    (false, _) => "j/k read to the end  n/Esc cancel",
                    (true, true) => "y run  n/Esc cancel  j/k scroll",
                    (true, false) => "y run  n/Esc cancel",
                };
                pen.keys(inner.min.x, self.no.min.x - 12.0, self.no.center().y, Align::Min, keys);
            }
            Modal::Help => {
                let size = vec2(620.0, 48.0 + 24.0 + HELP.len() as f32 * 26.0);
                let inner = Self::popup(pen, window, size, None, "Keys");
                let pen = &Pen { p: pen.p.with_clip_rect(inner.expand(4.0)), t };
                for (n, line) in HELP.iter().enumerate() {
                    let at = inner.min + vec2(0.0, 13.0 + n as f32 * 26.0);
                    let (keys, does) = line.split_at(35.min(line.len()));
                    pen.put(at, keys.trim_end(), mono(12.5), t.foreground, 270.0);
                    pen.put(at + vec2(280.0, 0.0), does, text(), t.muted, inner.width() - 280.0);
                }
            }
            Modal::Output { top } => {
                let label = m.status.as_ref().map(|s| s.label.clone()).unwrap_or_default();
                let out = m.output.as_deref().unwrap_or("");
                let all = out.lines().count();
                let size = vec2(WIDEST - 40.0, 48.0 + 6.0 + all.max(1) as f32 * LINE + 26.0);
                let inner = Self::popup(pen, window, size, None, &format!("Output: {label}"));
                pen.keys(inner.min.x + inner.width() / 2.0, inner.max.x, inner.min.y - 20.0, Align::Max, "j/k scroll  Esc close");
                if out.is_empty() {
                    pen.put(inner.min + vec2(0.0, LINE), "(no output)", text(), t.muted, inner.width());
                }
                let page = ((inner.height() - 6.0) / LINE).max(0.0) as usize;
                for (n, line) in out.lines().skip(*top).take(page).enumerate() {
                    pen.put(inner.min + vec2(0.0, 6.0 + (n as f32 + 0.5) * LINE), line, mono(13.0), t.foreground, inner.width() - 8.0);
                }
                pen.scrollbar(inner.translate(vec2(12.0, 0.0)), (*top).min(all.saturating_sub(page)), page, all);
            }
        }
    }

    pub fn pointer(&mut self, at: Option<(f32, f32)>) {
        self.pointer = at.map(|(x, y)| pos2(x, y));
    }

    fn hit(&self) -> Option<(Pos2, &Hit)> {
        let at = self.pointer.filter(|p| self.body.contains(*p))?;
        Some((at, self.hits.iter().find(|h| h.rect.contains(at))?))
    }

    /// What a click where the pointer is means to the model.
    pub fn press(&self, m: &Model, now: Instant) -> Option<Event> {
        match m.modal {
            Modal::None => {
                let (at, hit) = self.hit()?;
                let row = hit.rows.and_then(|(y, first)| (at.y >= y).then(|| first + ((at.y - y) / ROW) as usize));
                Some(Event::Click { widget: hit.widget, row })
            }
            Modal::Confirm { .. } => {
                // The keys of the two buttons: what they do and when is the model's.
                let at = self.pointer.filter(|_| self.asked.is_some_and(|(id, t)| id == m.modal_gen && now >= t + SETTLE))?;
                match at {
                    at if self.yes.contains(at) => Some(Event::ch('y')),
                    at if self.no.contains(at) => Some(Event::ch('n')),
                    _ => None,
                }
            }
            Modal::Help | Modal::Output { .. } => Some(Event::key(Key::Esc)),
        }
    }

    pub fn wheel(&self, m: &Model, down: bool) -> Vec<Event> {
        match m.modal {
            Modal::None => self.hit().map(|(_, h)| Event::Wheel { widget: h.widget, down }).into_iter().collect(),
            Modal::Help => vec![],
            _ => vec![Event::key(if down { Key::Down } else { Key::Up }); 3],
        }
    }

    pub fn tessellate(&self, shapes: Vec<egui::epaint::ClippedShape>, scale: f32) -> Vec<egui::ClippedPrimitive> {
        self.ctx.tessellate(shapes, scale)
    }
}

/// A window in which nothing of a view can be shown whole, and so nothing answered.
pub fn too_small(size: (f32, f32)) -> bool {
    size.0 < LEAST.0 || size.1 < LEAST.1
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::epaint::ClippedShape;
    use std::path::PathBuf;

    const TAB: Event = Event::Key { key: Key::Tab, ctrl: false, shift: false };
    const ENTER: Event = Event::Key { key: Key::Enter, ctrl: false, shift: false };

    /// A view under test, in a window of `size` points that has no screen. `@D` in the source
    /// is a scratch directory.
    struct T {
        m: Model,
        ui: Ui,
        size: (f32, f32),
        dir: PathBuf,
        now: Instant,
        /// The text on the screen, a line each, with its middle.
        seen: Vec<(String, Pos2)>,
    }

    fn walk(shape: &Shape, clip: Rect, seen: &mut Vec<(String, Pos2)>) {
        match shape {
            Shape::Vec(all) => all.iter().for_each(|s| walk(s, clip, seen)),
            Shape::Text(t) => {
                for row in &t.galley.rows {
                    let at = row.rect().translate(t.pos.to_vec2());
                    if clip.contains(at.center()) {
                        seen.push((row.row.text(), at.center()));
                    }
                }
            }
            _ => {}
        }
    }

    impl T {
        fn new(name: &str, size: (f32, f32), src: &str) -> T {
            let dir = std::env::temp_dir().join(format!("vw-gui-test-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let (view, diags) = view_core::load(&src.replace("@D", dir.to_str().unwrap()));
            assert!(!diags.iter().any(|d| !d.warn), "{diags:?}");
            let mut fonts = FontDefinitions::default();
            let first = fonts.families[&FontFamily::Proportional].clone();
            fonts.families.insert(FontFamily::Name("bold".into()), first);
            let (m, ui) = (Model::new(view), Ui::new(fonts, Colours::shipped()));
            let mut t = T { m, ui, size, dir, now: Instant::now(), seen: vec![] };
            t.m.start(t.now);
            t.settle();
            t
        }

        /// Waits until every source has run and no action does, and shows that.
        fn settle(&mut self) {
            let end = Instant::now() + Duration::from_secs(20);
            loop {
                self.m.tick(Instant::now());
                let running = self.m.w.iter().any(|w| w.src.as_ref().is_some_and(|s| s.running));
                if self.m.settled() && !self.m.busy() && !running {
                    break;
                }
                assert!(Instant::now() < end, "the view did not settle");
                std::thread::sleep(Duration::from_millis(2));
            }
            self.draw();
        }

        fn draw(&mut self) {
            let mut out = self.ui.frame(&mut self.m, self.size, 1.0, self.now);
            self.m.obscured = too_small(self.size);
            out.textures_delta.clear();
            self.seen.clear();
            for ClippedShape { clip_rect, shape, .. } in &out.shapes {
                walk(shape, *clip_rect, &mut self.seen);
            }
        }

        fn keys(&mut self, evs: &[Event]) {
            for e in evs {
                self.m.handle(*e, self.now);
                self.settle();
            }
        }

        fn typed(&mut self, s: &str) {
            self.keys(&s.chars().map(Event::ch).collect::<Vec<_>>());
        }

        fn has(&self, what: &str) -> bool {
            self.seen.iter().any(|(s, _)| s == what)
        }

        fn at(&self, what: &str) -> Pos2 {
            self.seen.iter().find(|(s, _)| s == what).unwrap_or_else(|| panic!("no {what}: {:?}", self.seen)).1
        }

        /// Clicks on a text; whether that was anything to the view.
        fn click(&mut self, what: &str) -> bool {
            let at = self.at(what);
            self.ui.pointer(Some((at.x, at.y)));
            let ev = self.ui.press(&self.m, self.now);
            self.keys(&ev.into_iter().collect::<Vec<_>>());
            ev.is_some()
        }

        /// The command of the confirmation, as much of it as is on the screen.
        fn command(&self) -> Vec<String> {
            let (from, to) = (self.at("Run this command?").y, self.at("No").y);
            let lines = self.seen.iter().filter(|(_, p)| p.y > from + 1.0 && p.y < to - 1.0);
            lines.map(|(s, _)| s.clone()).filter(|s| !s.starts_with("lines ")).collect()
        }

        fn asks(&self) -> bool {
            matches!(self.m.modal, Modal::Confirm { .. })
        }
    }

    impl Drop for T {
        fn drop(&mut self) {
            self.m.stop();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    const DEL: &str = "view \"C\"\ntable t <- ls -1 @D/d | cols name\nbutton \"Del\" -> rm -- @D/d/{t.name} confirm\n";

    #[test]
    fn a_confirmation_shows_the_command_as_it_is_and_no_is_no() {
        let mut t = T::new("confirm", (900.0, 600.0), DEL);
        let file = t.dir.join("d/x; touch pwn");
        std::fs::create_dir(t.dir.join("d")).unwrap();
        std::fs::write(&file, "").unwrap();
        t.typed("r");
        assert!(t.click("Del") && t.asks() && t.has("Confirm: Del"));
        // The text of `vw run`: one argument is seen to be one.
        let argv = format!("rm -- '{}/d/x; touch pwn'", t.dir.display());
        assert_eq!(t.command().concat(), argv);
        // Each way to say no, and what is no answer.
        for no in [Event::ch('n'), Event::key(Key::Esc), ENTER] {
            t.keys(&[no]);
            assert!(!t.asks() && file.exists() && t.has("Del: not run: cancelled"));
            t.keys(&[ENTER, Event::ch('x'), Event::ch('q')]);
            assert!(t.asks() && t.m.quit.is_none());
        }
        // A click, but not one that was meant for what was there before.
        for button in ["Yes", "No"] {
            assert!(!t.click(button) && t.asks() && file.exists());
        }
        t.now += SETTLE;
        assert!(!t.click("Confirm: Del") && t.asks());
        assert!(t.click("No") && !t.asks() && file.exists());
        // The time counts from when this one came up.
        t.keys(&[ENTER]);
        assert!(!t.click("Yes") && t.asks());
        t.now += SETTLE;
        assert!(t.click("Yes") && !file.exists() && t.has("Del: ok"));
        assert!(!t.dir.join("d/pwn").exists());
    }

    #[test]
    fn a_new_confirmation_is_armed_anew_even_without_a_frame_between() {
        let mut t = T::new("rearm", (900.0, 600.0), "view \"R\"\nbutton \"Go\" -> touch @D/out confirm\n");
        t.keys(&[ENTER]);
        assert!(t.asks());
        // A confirmation closed and another opened before a frame showed the view without one:
        // the second must not inherit the first one's arming time.
        t.m.handle(Event::ch('n'), t.now);
        assert!(!t.asks());
        t.now += Duration::from_millis(100);
        t.m.handle(ENTER, t.now);
        t.draw();
        assert!(t.asks());
        t.now += SETTLE - Duration::from_millis(50);
        let at = t.at("No");
        t.ui.pointer(Some((at.x, at.y)));
        assert!(t.ui.press(&t.m, t.now).is_none(), "a click 450 ms after the new confirmation is too early");
        t.now += Duration::from_millis(100);
        assert!(t.ui.press(&t.m, t.now).is_some(), "a click 550 ms after the new confirmation counts");
    }

    #[test]
    fn a_long_command_is_read_to_its_end_before_yes_counts() {
        let long = format!("{}-THE-END", "0123456789".repeat(90));
        let src = format!("view \"L\"\nbutton \"Go\" -> sh -c 'echo \"$1\" > @D/out' sh {long} confirm\n");
        let mut t = T::new("long", LEAST, &src);
        let full = format!("sh -c 'echo \"$1\" > {}/out' sh {long}", t.dir.display());
        t.keys(&[ENTER]);
        let mut read = t.command();
        let page = read.len();
        assert!(page >= 2 && full.starts_with(&read.concat()), "{read:?}");
        t.now += SETTLE;
        for _ in 0..2 {
            // Neither the key nor the button, nor Enter with the keyboard on it.
            t.typed("y");
            t.click("Yes");
            t.keys(&[TAB, ENTER, TAB]);
            assert!(t.asks() && !t.dir.join("out").exists());
        }
        // Line by line without a gap.
        while full != read.concat() {
            t.typed("j");
            let now = t.command();
            assert_eq!(now[..page - 1], read[read.len() - page + 1..]);
            read.push(now[page - 1].clone());
            assert!(read.len() < 100, "{read:?}");
        }
        // Another width is another reading.
        t.size.0 += 50.0;
        t.draw();
        t.typed("y");
        assert!(t.asks() && !t.dir.join("out").exists());
        t.keys(&[Event::key(Key::PageDown); 60]);
        t.typed("y");
        assert_eq!(std::fs::read_to_string(t.dir.join("out")).unwrap(), format!("{long}\n"));
    }

    #[test]
    fn nothing_runs_in_a_window_too_small_to_show_it() {
        let mut t = T::new("small", (900.0, 600.0), "view \"S\"\nbutton \"Mark\" -> touch @D/marked\n");
        t.size = (LEAST.0, LEAST.1 - 1.0);
        t.draw();
        assert!(t.has("window too small"));
        t.ui.pointer(Some((60.0, 60.0)));
        assert!(t.ui.press(&t.m, t.now).is_none());
        t.keys(&[ENTER]);
        assert!(!t.dir.join("marked").exists());
        t.size = LEAST;
        t.draw();
        assert!(t.click("Mark") && t.dir.join("marked").exists());
    }

    #[test]
    fn what_commands_print_is_text() {
        let src = "view \"T\"\ntext a \"A\" <- printf 'a\\033]0;x\\007b'\nlist l <- printf '\\342\\200\\256gnp\\nhttps://example.org\\n'\n";
        let mut t = T::new("text", (900.0, 600.0), src);
        assert!(t.has("a^[]0;x^Gb") && t.has("\u{fffd}gnp"), "{:?}", t.seen);
        // An address is a row like any other.
        assert!(t.click("https://example.org"));
        assert!(matches!(&t.m.w[1].state, State::Grid(g) if g.sel == Some(1)));
    }

    #[test]
    fn clicks_and_the_wheel_are_for_what_is_under_the_pointer() {
        let src = "view \"W\"\ntable n \"N\" <- seq 100 200 | cols n\ntoggle g \"G\" <- echo off -> touch @D/{g}\n";
        let mut t = T::new("click", (700.0, 420.0), src);
        assert!(t.has("101 rows") && t.has("100") && !t.has("150"));
        assert!(t.click("103"));
        let sel = |t: &T| if let State::Grid(g) = &t.m.w[0].state { g.sel } else { None };
        assert_eq!(sel(&t), Some(3));
        let down = t.ui.wheel(&t.m, true);
        t.keys(&down);
        assert_eq!(sel(&t), Some(6));
        t.typed("G");
        assert!(t.has("200") && !t.has("100"));
        assert!(t.click("195"));
        assert_eq!(sel(&t), Some(95));
        // On the title of the window and under the last widget there is nothing.
        t.ui.pointer(Some((60.0, 10.0)));
        assert!(t.ui.press(&t.m, t.now).is_none() && t.ui.wheel(&t.m, true).is_empty());
        assert!(t.click("G") && t.dir.join("on").exists());
        // Any click closes the help.
        t.typed("?");
        assert!(t.has("Keys") && t.click("Keys") && !t.has("Keys"));
    }

    /// Where the widgets and the first rows are.
    fn places(t: &T) -> Vec<(Rect, Option<f32>)> {
        t.ui.hits.iter().map(|h| (h.rect, h.rows.map(|r| r.0))).collect()
    }

    #[test]
    fn nothing_moves_when_the_data_comes() {
        // The view as it opens, with nothing yet, then with one value and all rows, then with two.
        let src = "view \"M\"\ntext a \"A\" <- echo x\nchart c \"Load\" <- cat @D/n every 300s\n\
                   table t <- cat @D/rows | cols n every 300s\nbutton \"Go\" -> true\n";
        for size in [(900.0, 700.0), (900.0, 420.0), LEAST] {
            let (view, _) = view_core::load(src);
            let mut t = T::new("still", size, src);
            let ready = std::mem::replace(&mut t.m, Model::new(view));
            t.draw();
            let empty = places(&t);
            t.m = ready;
            std::fs::write(t.dir.join("n"), "3\n").unwrap();
            t.typed("r");
            std::fs::write(t.dir.join("rows"), "row\n".repeat(50)).unwrap();
            assert!(matches!(&t.m.w[1].state, State::Chart(c) if c.len() == 1));
            let one = places(&t);
            t.typed("r");
            assert!(matches!(&t.m.w[1].state, State::Chart(c) if c.len() == 2));
            assert!(matches!(&t.m.w[2].state, State::Grid(g) if g.rows.len() == 50));
            assert_eq!((&empty, &one), (&one, &places(&t)), "{size:?}");
        }
        // A lone chart without a timer may show a compact bar without moving anything else.
        let t = T::new("bar", (900.0, 700.0), "view \"M\"\nchart c \"Load\" <- echo 3\n");
        assert_eq!(t.ui.hits[0].rect.height(), BAR);
    }

    #[test]
    fn a_chart_without_a_timer_does_not_move_other_widgets() {
        let src = "view \"M\"\nchart c \"Load\" <- printf '3\\n4\\n'\n\
                   table t <- echo row | cols n\nbutton \"Go\" -> true\n";
        for size in [(900.0, 700.0), (900.0, 420.0), LEAST] {
            let mut t = T::new("still-once", size, src);
            let series = places(&t);
            let State::Chart(c) = &mut t.m.w[0].state else {
                panic!("expected chart");
            };
            assert_eq!(c.len(), 2);
            // Recreate the frame before the asynchronous source has produced any values.
            c.clear();
            t.draw();
            assert_eq!(series, places(&t), "initial result: {size:?}");
            let State::Chart(c) = &mut t.m.w[0].state else {
                panic!("expected chart");
            };
            c.push_back(3.0);
            t.draw();
            // A one-value bar can become a series on a later refresh as well.
            assert_eq!(series, places(&t), "manual refresh: {size:?}");
        }
    }

    #[test]
    fn a_view_longer_than_its_window_follows_the_keyboard() {
        let buttons: String = (0..40).map(|n| format!("text t{n} \"T{n}\" <- echo {n}\nbutton \"B{n}\" -> true\n")).collect();
        let mut t = T::new("tall", (500.0, 400.0), &format!("view \"H\"\n{buttons}"));
        assert!(t.has("B0") && !t.has("B39"));
        t.keys(&[Event::key(Key::BackTab)]);
        assert!(!t.has("B0") && t.has("B39"));
    }

    #[test]
    fn the_columns_of_a_table() {
        let src = "view \"T\"\ntable t <- printf 'a,1.5G,started\\na-longer-name-than-most,20,x\\n' | sep , | cols name,size,what\n";
        let mut t = T::new("columns", (900.0, 600.0), src);
        let right = |s: &str| {
            let galley = t.ui.ctx.fonts_mut(|f| f.layout_no_wrap(s.into(), text(), Color32::WHITE));
            t.at(s).x + galley.size().x / 2.0
        };
        // Numbers end at one place; a word that is a state leaves room for its mark in all rows.
        assert!((right("1.5G") - right("20")).abs() < 1.0);
        assert!(number("3.4%") && number("-1") && !number("%") && !number("inf") && !number("1.2.3") && number("123m") && number("4.5GiB"));
        assert!(t.at("started").x > t.at("size").x);
        // Without room a text is cut, and it shows; a number is not.
        t.size = LEAST;
        t.draw();
        assert!(t.has("1.5G") && t.has("20") && t.seen.iter().any(|(s, _)| s.ends_with('\u{2026}')), "{:?}", t.seen);
    }

    #[test]
    fn the_colours_are_those_of_the_theme() {
        let json = r##"{"theme":"os-light","scale":1.5,"palette":{"background":"#f6f7f9","foreground":"#14161b",
            "accent":"#0b4a94","warning":"#684900","error":"#981b32","success":"#18552e","card":"#ffffff",
            "selected":"#e6ecf7","hairline":"#8a94a6","box_line":"#6b7586","muted":"#3d4656"}}"##.replace([' ', '\n'], "");
        let light = Colours::of_json(&json).unwrap();
        assert_eq!((light.background, light.muted), (Color32::from_rgb(0xf6, 0xf7, 0xf9), Color32::from_rgb(0x3d, 0x46, 0x56)));
        assert!(Colours::of_json(&json.replace("card", "kard")).is_none() && Colours::of_json("").is_none());
        assert_eq!(Colours::shipped().background, Color32::from_rgb(0x14, 0x16, 0x1b));
    }
}
