// SPDX-License-Identifier: Apache-2.0
//! Draws a model into a window (D07.4): the widgets of `vw run` as tiles that find their places
//! (D07.12, `place.rs`) in the look of the desktop (D08.10), with nothing between them but what is
//! behind the window. egui measures and shapes the text and makes triangles of
//! the shapes; which key or click does what is the model's, never a widget's of egui.
//! Everything that is text goes through `sanitize`, and is only ever text.
use egui::epaint::text::{FontData, FontDefinitions, LayoutJob, TextWrapping};
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{pos2, vec2, Align, Align2, Color32, Context, FontFamily, FontId, Galley, Id, LayerId, Order, Painter, Pos2, Rect};
use egui::{Shape, Stroke, StrokeKind};
use crate::lively::{Bad, Lively, Sign, Values};
use crate::place::{parts, place, Part, Placed, COLS, FOOT, GAP, HEAD, LINE, ROW, SIDE, TOP, UNDER};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use view_core::model::{Event, Grid, Key, Modal, Model, Reading, State};
use view_core::tiles::{self, keys, tiles, Glide};
use view_core::ui::{bar_ends, hints, over_time, range, share, state, unit, Scale, Tone, HELP};
use view_core::{sanitize, Kind};

/// The smallest window that shows a view: a confirmation fits, with two lines of its command.
pub const LEAST: (f32, f32) = (250.0, 240.0);
/// How round a tile is, and the box of a question.
const ROUND: u8 = 24;
const ROUNDER: u8 = 28;
/// The edge of everything, and of what the keyboard is at.
const EDGE: f32 = 1.5;
const RING: f32 = 3.0;
/// A row: where it begins in its tile, where its text begins in it, and the middle of its dot.
const INSET: f32 = 10.0;
const TEXT: f32 = 27.0;
const DOT: f32 = 14.0;
/// The widest box of a question, and of one that shows text.
const ASKS: f32 = 560.0;
const WIDEST: f32 = 1060.0;
/// How much of what is behind a question is gone.
const BEHIND: f32 = 0.72;
/// Between the columns of a table where there is room, and the widest one of them.
const BETWEEN: f32 = 26.0;
const COLUMN_MAX: f32 = 420.0;
/// A chart is not drawn lower than this.
const CHART_MIN: f32 = 40.0;
/// Characters of a cell or a line that are looked at: more than any window shows.
const LONGEST: usize = 2000;
/// A confirmation takes no click before it has been there this long: the second click of a
/// double one is none on what has just come up under the pointer.
const SETTLE: Duration = Duration::from_millis(500);
/// The one key this program has and `vw` has not.
const LARGE: &str = "z                                  enlarge a tile, and put it back";
/// What only the data moves waits until nobody has used a key or the pointer for this long.
const CALM: Duration = Duration::from_secs(1);
/// A pointer that has not moved for this long is not in use: what lies under it may change again.
const REST: Duration = Duration::from_secs(5);
/// Where the sign of a row is, from the right end of the row, and how large.
const SIGN: f32 = 9.0;
const SIGN_SIZE: f32 = 11.0;

/// The colours of the theme (D08.7), by the names of its palette.
#[derive(Clone)]
pub struct Colours {
    background: Color32,
    pub foreground: Color32,
    accent: Color32,
    warning: Color32,
    error: Color32,
    success: Color32,
    card: Color32,
    selected: Color32,
    hairline: Color32,
    box_line: Color32,
    muted: Color32,
    /// `motion_ms`: what every time of a motion is a multiple of; 0, and nothing moves.
    pub motion: Duration,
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
            motion: Duration::from_millis(120),
        })
    }

    /// From what `rang theme --json` prints.
    pub fn of_json(json: &str) -> Option<Colours> {
        let palette = json.split_once("\"palette\"")?.1;
        let mut all = Colours::from(|name| {
            let value = palette.split_once(&format!("\"{name}\":\""))?.1;
            Color32::from_hex(value.get(..7)?).ok()
        })?;
        let ms = json.split_once("\"motion_ms\":").map_or("", |(_, t)| t);
        let ms = ms.split(|c: char| !c.is_ascii_digit()).next().and_then(|n| n.parse::<u64>().ok());
        // More would be no motion but a wait.
        all.motion = ms.map_or(all.motion, |n| Duration::from_millis(n.min(500)));
        Some(all)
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

pub fn text() -> FontId {
    FontId::proportional(14.0)
}
fn small() -> FontId {
    FontId::proportional(13.0)
}
pub fn bold(size: f32) -> FontId {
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
    /// The window has the keyboard.
    pub active: bool,
    /// The size of the last picture.
    size: (f32, f32),
    /// The tiles of the view and where they belong, and their way there.
    placed: Vec<Placed>,
    glide: Glide<String>,
    /// What moves inside them.
    lively: Lively,
    /// The tile that has the whole window (`z`), and the one that is drawn over the others: the
    /// same, until it is back at its place.
    large: Option<String>,
    top: Option<String>,
    /// The tiles whose table has no row, as of the last time nobody did anything.
    empty: Vec<String>,
    /// What the tiles are called: for as long as one that left the view can be seen.
    names: Vec<(String, String)>,
    /// How far down the view the scroll region is.
    scroll: f32,
    hits: Vec<Hit>,
    /// What is drawn on, with how round it is: a question puts all of it, and nothing else, behind it.
    skins: Vec<(Rect, u8)>,
    body: Rect,
    yes: Rect,
    no: Rect,
    /// The selected row, of the last table or list that is in sight.
    row: Option<Rect>,
    /// Which confirmation is guarded, and since when it is there.
    asked: Option<(u64, Instant)>,
    pointer: Option<Pos2>,
    /// When the pointer last came to another place.
    pointed: Option<Instant>,
}

/// The start of a text, as long as any window has use for.
fn start(s: &str) -> &str {
    s.char_indices().nth(LONGEST).map_or(s, |(at, _)| &s[..at])
}

/// Paints on a part of the window.
pub struct Pen<'a> {
    p: Painter,
    pub t: &'a Colours,
}

impl Pen<'_> {
    /// The same where it may also draw in no more than `clip`.
    fn within(&self, clip: Rect) -> Pen<'_> {
        Pen { p: self.p.with_clip_rect(self.p.clip_rect().intersect(clip)), t: self.t }
    }

    /// One line of text, cut with an ellipsis where `most` ends.
    pub fn lay(&self, s: &str, font: FontId, colour: Color32, most: f32) -> Arc<Galley> {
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

    fn card(&self, r: Rect, round: u8, ring: bool) {
        let line = if ring { Stroke::new(RING, self.t.accent) } else { Stroke::new(EDGE, self.t.box_line) };
        self.p.rect(r, round, self.t.card, line, StrokeKind::Inside);
    }

    /// The round mark of a tile, a row or a line: full where the keyboard is, else a ring.
    fn dot(&self, at: Pos2, wide: f32, full: bool, ring: Color32) {
        if full {
            self.p.circle_filled(at, wide / 2.0, self.t.accent);
        } else {
            self.p.circle_stroke(at, wide / 2.0 - 1.0, Stroke::new(2.0, ring));
        }
    }

    /// `chosen`: what Enter presses. `on`: it can be pressed now.
    fn button(&self, r: Rect, label: &str, font: f32, chosen: bool, hover: bool, on: bool) {
        let t = self.t;
        let round = (r.height() / 2.0) as u8;
        let (fill, ink) = match (chosen, on) {
            (true, _) => (t.foreground, t.background),
            (_, false) => (t.card, t.muted),
            _ => (if hover { t.selected } else { t.card }, t.foreground),
        };
        let line = if chosen { Stroke::NONE } else { Stroke::new(EDGE, t.box_line) };
        self.p.rect(r, round, fill, line, StrokeKind::Inside);
        let galley = self.lay(label, if chosen { bold(font) } else { FontId::proportional(font) }, ink, r.width() - 16.0);
        self.p.galley(r.center() - galley.size() / 2.0, galley, ink);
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
            let w = key.as_ref().map_or(0.0, |k| k.size().x + 20.0) + does.size().x + 16.0;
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
                let r = Rect::from_min_size(pos2(x, y - 10.0), vec2(size.x + 14.0, 20.0));
                self.p.rect_filled(r, 7, t.selected);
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
            // The first one is bold in the selected row, and so is a word for what failed.
            let state = state(s);
            let font = if c == 0 || state.is_some_and(|s| s.0 == Tone::Bad) { bold(14.0) } else { text() };
            w = w.max(pen.lay(state.map_or(s, |s| s.1), font, pen.t.foreground, COLUMN_MAX).size().x);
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

/// The first line of a tile: what it is, what it holds, and at its right how old that is or what is
/// wrong with it. Returns the x after its name.
#[allow(clippy::too_many_arguments)]
fn head(pen: &Pen, r: Rect, m: &Model, i: usize, focused: bool, name: &str, extra: &str, bad: Bad, waits: Option<&str>, now: Instant) -> f32 {
    let t = pen.t;
    let y = r.min.y + TOP + HEAD / 2.0;
    let (left, mut right) = (r.min.x + SIDE, r.max.x - SIDE);
    pen.dot(pos2(left + 6.0, y), 12.0, focused, t.box_line);
    if let Some(note) = m.source_note(i, now).or_else(|| m.age_of(i, now)) {
        let failed = m.w[i].src.as_ref().is_some_and(|s| s.stale.is_some());
        right = pen.put_right(pos2(right, y), &note, small(), if failed { t.foreground } else { t.muted }, (right - left) * 0.6);
        if failed {
            right -= 12.0;
            pen.mark(pos2(right, y), Tone::Bad);
        }
        right -= 16.0;
    }
    let left = left + 20.0;
    let x = pen.put(pos2(left, y), name, if focused { bold(16.0) } else { FontId::proportional(16.0) }, t.foreground, right - left) + 12.0;
    if let State::Grid(g) = &m.w[i].state {
        // What the rows are filtered by, with the cursor while it is typed.
        if g.filtering || !g.filter.is_empty() {
            let x = pen.put(pos2(x, y), extra, small(), t.muted, right - x) + 12.0;
            let end = pen.put(pos2(x, y), &format!("/{}", g.filter), mono(13.0), t.foreground, right - x - 4.0);
            if g.filtering {
                pen.p.vline(end + 2.0, y - 8.0..=y + 8.0, Stroke::new(2.0, t.accent));
            }
            return x;
        }
    }
    // Where there is no room for it, its first letter and three dots say nothing.
    if right - x > 40.0 {
        let mut at = pen.put(pos2(x, y), extra, small(), t.muted, right - x);
        let bad = bad.map(|(n, word)| (format!("{n} {word}"), t.error));
        for (s, colour) in bad.into_iter().chain(waits.map(|s| (s.to_string(), t.foreground))) {
            if right - at > 60.0 {
                at = pen.put(pos2(at + 12.0, y), &s, bold(13.0), colour, right - at - 12.0);
            }
        }
    }
    x
}

/// A table, list, log or chart with its name, in the upper part of a tile. `here`: the keyboard is
/// in the tile; `focused`: it is at the rows. Returns where its first row begins, and the position of that
/// row, if its rows stand still.
#[allow(clippy::too_many_arguments)]
fn flex(pen: &Pen, r: Rect, m: &mut Model, i: usize, here: bool, focused: bool, now: Instant, pointer: Option<Pos2>, row: &mut Option<Rect>, tile: &str, lively: &mut Lively) -> Option<(f32, usize)> {
    let t = pen.t;
    let table = m.view.widgets[i].kind == Kind::Table;
    let stale = m.w[i].src.as_ref().is_some_and(|s| s.stale.is_some());
    let loaded = m.w[i].src.as_ref().is_some_and(|s| s.loaded);
    let ink = if stale { t.muted } else { t.foreground };
    // What has no name in the file has that of the view, if it is all there is in it.
    let only = tiles(&m.view).len() == 1 && m.view.widgets[i].label.is_none();
    let label = if only { m.view.title.clone() } else { m.label(i) };
    let (name, unit) = if m.view.widgets[i].kind == Kind::Chart { unit(&label) } else { (label.as_str(), "") };
    let extra = match &m.w[i].state {
        State::Grid(g) if g.vis.len() != g.rows.len() => format!("{} of {} rows", g.vis.len(), g.rows.len()),
        State::Grid(g) if g.rows.len() == 1 => "1 row".into(),
        State::Grid(g) => format!("{} rows", g.rows.len()),
        State::Log(l) if !l.follow => "scrolled, G follows the end".into(),
        _ => String::new(),
    };
    // What is new and waits for the person to be done with what is there.
    let waits = m.waiting(i).filter(|(_, since)| now.saturating_duration_since(*since) >= CALM);
    let waits = waits.map(|(n, _)| format!("{n} change{} waiting", if n == 1 { "" } else { "s" }));
    let came = m.came(i);
    let bad = if let State::Grid(g) = &m.w[i].state { lively.bad(tile, g, &came) } else { None };
    let x = head(pen, r, m, i, here, name, &extra, bad, waits.as_deref(), now);
    let inside = Rect::from_min_max(pos2(r.min.x + SIDE, r.min.y + TOP + HEAD + UNDER), pos2(r.max.x - SIDE, r.max.y));
    match &mut m.w[i].state {
        State::Grid(g) => {
            let left = r.min.x + INSET + TEXT;
            let (cols, between) = columns(pen, g, table, r.max.x - INSET - 14.0 - left);
            let mut y = inside.min.y;
            if table {
                let mut x = left;
                for (name, col) in g.cols.iter().zip(&cols) {
                    let at = pos2(x + if col.marked { 16.0 } else { 0.0 }, y + COLS / 2.0);
                    if col.right {
                        pen.put_right(at + vec2(col.w, 0.0), name, small(), t.muted, col.w);
                    } else {
                        pen.put(at, name, small(), t.muted, col.w);
                    }
                    x += col.w + between;
                }
                y += COLS;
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
            let (lines, still) = lively.rows(tile, g, came, now);
            let area = Rect::from_min_size(pos2(r.min.x, y), vec2(r.width(), page as f32 * ROW));
            for l in &lines {
                let at = y + if l.moves { l.y.round() } else { l.y };
                let line = Rect::from_min_size(pos2(r.min.x + INSET, at), vec2(r.width() - 2.0 * INSET, ROW));
                // On its way a row is over others, and only as much of it is seen as is uncovered.
                let clip = if l.moves { area.intersect(Rect::from_min_size(pos2(r.min.x, at), vec2(r.width(), l.high.round()))) } else { Rect::EVERYTHING };
                let pen = &pen.within(clip);
                if l.moves {
                    pen.p.rect_filled(line, 0, t.card);
                }
                let selected = g.sel.is_some() && l.row.as_ref().ok() == g.sel.as_ref();
                if selected {
                    // The row an action acts on; its dot is full where the keyboard is.
                    *row = Some(line);
                    pen.p.rect_filled(line, (ROW / 2.0) as u8, t.selected);
                    pen.dot(pos2(line.min.x + DOT, line.center().y), 10.0, focused, t.foreground);
                } else if still && pointer.is_some_and(|p| line.contains(p)) {
                    pen.p.rect_stroke(line, (ROW / 2.0) as u8, Stroke::new(1.0, t.hairline), StrokeKind::Inside);
                }
                let cells = l.row.as_ref().map_or_else(|gone| gone, |&at| &g.rows[at]);
                if cells.iter().any(|s| state(s).is_some_and(|s| s.0 == Tone::Bad)) {
                    pen.p.rect_stroke(line, (ROW / 2.0) as u8, Stroke::new(2.0, t.error), StrokeKind::Inside);
                }
                let mut x = left;
                for (c, (s, col)) in cells.iter().zip(&cols).enumerate() {
                    let font = if selected && c == 0 { bold(14.0) } else { text() };
                    cell(pen, pos2(x, line.center().y), col, s, font, if selected { t.foreground } else { ink });
                    x += col.w + between;
                }
                if let Some((sign, seen)) = l.sign {
                    let sign = match sign { Sign::New => "+", Sign::Up => "\u{25b2}", Sign::Down => "\u{25bc}", Sign::Changed => "\u{25cf}" };
                    let mut p = pen.p.clone();
                    p.multiply_opacity(seen);
                    p.text(pos2(line.max.x - SIGN, line.center().y), Align2::CENTER_CENTER, sign, bold(SIGN_SIZE), t.foreground);
                }
            }
            if g.vis.is_empty() && loaded && page > 0 {
                let none = if g.rows.is_empty() { "nothing here" } else { "no row has that text" };
                pen.put(pos2(left, y + ROW / 2.0), none, text(), t.muted, inside.max.x - left);
            }
            let bar = Rect::from_min_max(pos2(inside.min.x, y + 2.0), pos2(r.max.x - 5.0, y + page as f32 * ROW - 2.0));
            pen.scrollbar(bar, g.top, page, g.vis.len());
            still.then_some((y, g.top))
        }
        State::Log(l) => {
            let page = ((inside.height() + 1.0) / LINE).max(0.0) as usize;
            l.page = page;
            let last = l.lines.len().saturating_sub(page);
            let top = if l.follow { last } else { l.top.min(last) };
            // Lines that come push the others up: what is over the upper edge meanwhile is seen in part.
            let under = lively.log(tile, l.all, page, l.follow, now).round();
            let over = ((under / LINE).ceil() as usize).min(top);
            let area = if under > 0.0 { Rect::from_min_size(inside.min, vec2(inside.width(), page as f32 * LINE)) } else { Rect::EVERYTHING };
            let on = pen.within(area);
            for (n, line) in l.lines.iter().skip(top - over).take(page + over).enumerate() {
                let at = inside.min + vec2(0.0, (n as f32 - over as f32 + 0.5) * LINE + under);
                on.put(at, line, mono(13.0), ink, inside.width() - 4.0);
            }
            pen.scrollbar(inside.translate(vec2(SIDE - 5.0, 0.0)), top, page, l.lines.len());
            None
        }
        State::Chart(c) => {
            if let Some(&v) = c.back().filter(|_| !stale) {
                let value = Scale::of(v, unit).label(v);
                pen.put(pos2(x, r.min.y + TOP + HEAD / 2.0), &value, bold(16.0), t.foreground, inside.width() / 3.0);
            }
            let values: Vec<f64> = c.iter().copied().collect();
            match values[..] {
                [] => {}
                [v] if !over_time(&m.view.widgets[i], 1) => bar(pen, inside, v, unit),
                _ if inside.height() < CHART_MIN => {}
                _ => curve(pen, inside, &lively.chart(tile, &values, range(&values, unit), now), range(&values, unit), unit),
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
fn curve(pen: &Pen, r: Rect, v: &Values, ends: (f64, f64), unit: &str) {
    let t = pen.t;
    let (bottom, top) = Scale::of(ends.0.abs().max(ends.1.abs()), unit).ends(ends.0, ends.1);
    let ((lo, hi), values) = (v.range, &v.values[..]);
    let r = Rect::from_min_max(r.min + vec2(0.0, 8.0), r.max - vec2(4.0, 8.0));
    let wide = [&top, &bottom].map(|s| pen.lay(s, small(), t.muted, r.width() / 3.0).size().x);
    let x0 = r.min.x + wide[0].max(wide[1]) + 10.0;
    for (s, y) in [(&top, r.min.y), (&bottom, r.max.y)] {
        pen.put_right(pos2(x0 - 10.0, y), s, small(), t.muted, r.width() / 3.0);
        pen.p.hline(x0..=r.max.x, y, Stroke::new(1.0, t.hairline));
    }
    let step = (r.max.x - x0) / v.steps;
    let points: Vec<Pos2> = values.iter().enumerate().map(|(n, value)| {
        let part = ((value - lo) / (hi - lo)).clamp(0.0, 1.0) as f32;
        pos2(r.max.x - ((values.len() - 1 - n) as f32 - v.behind) * step, r.max.y - part * r.height())
    }).collect();
    if let [one] = points[..] {
        pen.p.circle_filled(one, 3.0, t.accent);
        return;
    }
    // A value on its way comes in over the right edge, and the oldest one leaves over the left.
    let moving = v.behind > 0.0;
    let all = pen;
    let pen = &pen.within(if moving { Rect::from_min_max(pos2(x0, r.min.y - 4.0), pos2(r.max.x, r.max.y + 4.0)) } else { Rect::EVERYTHING });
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
    let (last, before) = (points[points.len() - 1], points[points.len() - 2]);
    let newest = pos2(r.max.x - 1.0, last.y + (before.y - last.y) * v.behind);
    pen.p.add(Shape::line(points, Stroke::new(2.0, t.accent)));
    all.p.circle_filled(newest, 3.5, t.foreground);
}

/// A widget of one line in its tile.
fn single(pen: &Pen, r: Rect, m: &Model, i: usize, focused: bool, now: Instant) {
    let t = pen.t;
    let wd = &m.view.widgets[i];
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
        pen.dot(pos2(r.min.x + 9.0, y), 8.0, true, t.accent);
    }
    let label = m.label(i);
    let named = if focused { bold(14.0) } else { text() };
    // Labels of one tile end at the same place, so that what follows them stands in a column.
    let after = |x: f32| x.max(left + 110.0f32.min(r.width() * 0.3)) + 14.0;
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
            let x = after(pen.put(pos2(left, y), &label, named, t.muted, (right - left) / 2.0));
            let edge = Rect::from_min_max(pos2(x, y - 15.0), pos2(right.min(x + 560.0), y + 15.0));
            let line = if focused { Stroke::new(RING, t.accent) } else { Stroke::new(EDGE, t.box_line) };
            pen.p.rect(edge, 15, t.background, line, StrokeKind::Inside);
            let inner = edge.shrink2(vec2(14.0, 0.0));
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
            let x = after(pen.put(pos2(left, y), &label, named, t.foreground, (right - left) / 2.0));
            let pill = Rect::from_min_size(pos2(x, y - 10.0), vec2(38.0, 20.0));
            let is = *on == Some(true);
            pen.p.rect(pill, 10.0, if is { t.accent } else { t.background }, Stroke::new(EDGE, if is { t.accent } else { t.box_line }), StrokeKind::Inside);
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
            let x = after(pen.put(pos2(left, y), &label, named, t.foreground, (right - left) / 2.0));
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
        let glide = Glide::new(t.motion);
        Ui {
            ctx, t, active: true, size: (0.0, 0.0), placed: vec![], glide, lively: Lively::default(), large: None, top: None, empty: vec![], names: vec![],
            scroll: 0.0, hits: vec![], skins: vec![], body: none, yes: none, no: none, row: None, asked: None,
            pointer: None, pointed: None,
        }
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
        self.skins.clear();
        (self.yes, self.no, self.row) = (Rect::NOTHING, Rect::NOTHING, None);
        if too_small(size) {
            pen.card(window, 12, false);
            pen.p.text(window.center(), Align2::CENTER_CENTER, "window too small", text(), t.foreground);
        } else {
            self.aim(&pen, m, size, now);
            self.view(&pen, m, window, scale, now);
            // A question stands still, and so does all that is behind it: it waits for the last tile and row.
            let asks = matches!(m.modal, Modal::Confirm { .. });
            if self.glide.still(now) && !(asks && self.lively.moves(now)) {
                self.modal(&front, m, window, scale, now);
            }
        }
        self.ctx.end_pass()
    }

    /// Whether another picture is due before anything happens.
    pub fn moves(&self, now: Instant) -> bool {
        !self.glide.still(now) || self.lively.moves(now) || self.lively.fades(now)
    }

    /// Finds the places of the tiles and sends them there.
    fn aim(&mut self, pen: &Pen, m: &Model, size: (f32, f32), now: Instant) {
        let (held, resized) = (m.modal != Modal::None, self.size != size);
        if resized && self.size.0 > 0.0 {
            self.glide.stretch(size.0 / self.size.0);
        }
        self.size = size;
        let same = |placed: &[Placed]| {
            let all = tiles(&m.view);
            let keys = keys(&m.view, &all);
            placed.len() == all.len() && placed.iter().zip(all.iter().zip(&keys)).all(|(p, (t, k))| p.tile == *t && p.key == *k)
        };
        // While a question is open nothing moves, whatever else there is to show.
        if held && !resized && same(&self.placed) {
            return;
        }
        if !held && m.untouched(now, CALM) && self.pointed.is_none_or(|t| now.saturating_duration_since(t) >= CALM) {
            self.empty = self.bare(m);
        }
        let room = size.1 - FOOT - GAP;
        let (placed, long) = place(pen, m, size.0, room, &self.empty);
        let at = |i: usize| placed.iter().find(|p| p.tile.has(i));
        // The keyboard has left the tile that has the window: that one goes back.
        self.large = self.large.take().filter(|k| m.focus.and_then(at).is_some_and(|p| p.key == *k));
        self.follow(pen, m, &placed, long, room);
        let all = Rect::from_min_size(pos2(0.0, self.scroll), vec2(size.0, room));
        self.placed = placed;
        for p in &mut self.placed {
            if self.large.as_ref() == Some(&p.key) {
                p.rect = all;
            }
        }
        let places: Vec<(String, tiles::Rect)> = self.placed.iter().map(|p| {
            let (a, s) = (p.rect.min, p.rect.size());
            (p.key.clone(), tiles::Rect { x: a.x, y: a.y, w: s.x, h: s.y })
        }).collect();
        self.glide.set_unit(if held { Duration::ZERO } else { self.t.motion });
        self.glide.aim(&places, now);
    }

    /// The tiles whose source has run and has given no row.
    fn bare(&self, m: &Model) -> Vec<String> {
        let all = tiles(&m.view);
        let names = keys(&m.view, &all);
        let none = |i: usize| {
            let well = m.w[i].src.as_ref().is_some_and(|s| s.loaded && s.stale.is_none());
            well && matches!(&m.w[i].state, State::Grid(g) if g.rows.is_empty())
        };
        all.iter().zip(names).filter(|(t, _)| t.body.len() == 1 && none(t.body.start)).map(|(_, k)| k).collect()
    }

    /// A view can be far longer than the window; the part around the focused widget is shown.
    fn follow(&mut self, pen: &Pen, m: &Model, placed: &[Placed], long: f32, room: f32) {
        // Under a tile that has the whole window the others stay where they are.
        if self.large.is_some() {
            return;
        }
        let tile = m.focus.and_then(|f| Some((f, placed.iter().find(|p| p.tile.has(f))?)));
        if let Some((f, p)) = tile {
            let inner = parts(pen, m, &p.tile, p.rect.size());
            let of = |part: &Part| matches!(part, Part::Single(i) | Part::Button(i) | Part::Flex(i) if *i == f);
            let r = inner.iter().find(|(_, part)| of(part)).map_or(p.rect, |(r, _)| r.translate(p.rect.min.to_vec2()));
            // The whole tile if it fits, else what is in it, with the edge of the tile if that is next to it.
            let (from, to) = if p.rect.height() <= room { (p.rect.min.y, p.rect.max.y) } else { ((r.min.y - TOP - HEAD).max(p.rect.min.y), (r.max.y + TOP).min(p.rect.max.y)) };
            if from < self.scroll {
                self.scroll = from;
            } else if to > self.scroll + room {
                self.scroll = (to - room).min(r.min.y);
            }
        }
        self.scroll = self.scroll.min(long - room).max(0.0).round();
    }

    fn view(&mut self, pen: &Pen, m: &mut Model, window: Rect, scale: f32, now: Instant) {
        let t = pen.t;
        let pointer = self.pointer.filter(|_| m.modal == Modal::None);
        self.foot(pen, m, window, now);

        let body = Rect::from_min_max(window.min, window.max - vec2(0.0, FOOT + GAP));
        self.body = body;
        // Of what stands still while the one on top is on its way, nothing takes a click either.
        let still = self.glide.still(now);
        let mut shown = self.glide.at(now);
        if self.large.is_some() {
            self.top = self.large.clone();
        } else if still {
            self.top = None;
        }
        if let Some(at) = self.top.as_ref().and_then(|top| shown.iter().position(|s| s.key == *top)) {
            let last = shown.remove(at);
            if still {
                shown.clear();
            }
            shown.push(last);
        }
        let whole = |v: f32| (v * scale).round() / scale;
        let placed = std::mem::take(&mut self.placed);
        self.lively.begin(t.motion, &placed.iter().map(|p| p.key.as_str()).collect::<Vec<_>>());
        for s in shown {
            let (a, b) = (pos2(s.rect.x, s.rect.y - self.scroll), pos2(s.rect.x + s.rect.w, s.rect.y + s.rect.h - self.scroll));
            let r = Rect::from_min_max(pos2(whole(a.x), whole(a.y)), pos2(whole(b.x), whole(b.y)));
            if !r.intersects(body) || r.width() < 1.0 || r.height() < 1.0 {
                continue;
            }
            let on = |clip: Rect| {
                let mut p = pen.p.with_clip_rect(clip);
                p.set_opacity(s.seen);
                Pen { p, t }
            };
            let Some(tile) = placed.iter().find(|p| !s.gone && p.key == s.key) else {
                // There is no more of it than its name.
                let pen = &on(body.intersect(r));
                pen.card(r, ROUND, false);
                if let Some((_, name)) = self.names.iter().find(|(k, _)| *k == s.key) {
                    pen.put(pos2(r.min.x + SIDE + 20.0, r.min.y + TOP + HEAD / 2.0), name, FontId::proportional(16.0), t.muted, r.width());
                }
                continue;
            };
            let here = self.active && m.focus.is_some_and(|f| tile.tile.has(f));
            on(body).card(r, ROUND, here);
            self.skins.push((r, ROUND));
            // What is in it is laid out once, for the place it goes to, and only uncovered or covered on
            // the way.
            let pen = &on(body.intersect(r.shrink(EDGE)));
            for (at, part) in parts(pen, m, &tile.tile, tile.rect.size()) {
                let at = at.translate(r.min.to_vec2());
                if !at.intersects(body) {
                    continue;
                }
                let over = pointer.filter(|p| at.contains(*p) && body.contains(*p) && still);
                let (widget, mut rows) = (match part { Part::Single(i) | Part::Button(i) | Part::Flex(i) => i }, None);
                let focused = self.active && m.focus == Some(widget);
                match part {
                    Part::Single(i) => single(pen, at, m, i, focused, now),
                    Part::Button(i) => pen.button(at, &m.label(i), 14.0, focused, over.is_some(), !s.moves),
                    Part::Flex(i) => rows = flex(pen, at, m, i, here, focused, now, over, &mut self.row, &tile.key, &mut self.lively),
                }
                if still {
                    self.hits.push(Hit { rect: at.intersect(r), widget, rows });
                }
            }
        }
        self.names = placed.iter().map(|p| (p.key.clone(), m.label(p.tile.body.start.min(p.tile.buttons.end.saturating_sub(1)).min(m.w.len() - 1)))).collect();
        let long = placed.iter().map(|p| p.rect.max.y).fold(0.0, f32::max);
        self.placed = placed;
        // A person is at these rows: new ones wait.
        let at = self.hit().filter(|(at, h)| h.rows.is_some_and(|(y, _)| at.y >= y)).map(|(_, h)| h.widget);
        let pointed = at.filter(|_| self.pointed.is_some_and(|t| now.saturating_duration_since(t) < REST));
        m.held = pointed.into_iter().chain(m.focus.filter(|_| !m.untouched(now, CALM))).collect();
        if self.large.is_none() && long > body.height() {
            pen.scrollbar(body, self.scroll as usize, body.height() as usize, long as usize);
        }
    }

    /// The line at the lower edge: whose window this is, the result of the last action, the keys.
    fn foot(&mut self, pen: &Pen, m: &Model, window: Rect, now: Instant) {
        let t = pen.t;
        let r = Rect::from_min_max(pos2(window.min.x, window.max.y - FOOT), window.max);
        let round = (FOOT / 2.0) as u8;
        pen.card(r, round, false);
        self.skins.push((r, round));
        let (y, right) = (r.center().y, r.max.x - SIDE);
        pen.dot(pos2(r.min.x + SIDE + 5.0, y), 10.0, self.active, t.box_line);
        let status = m.status_text(now);
        let font = if self.active { bold(14.0) } else { text() };
        let most = r.width() * if status.is_some() { 0.3 } else { 0.6 };
        let mut x = pen.put(pos2(r.min.x + SIDE + 20.0, y), &m.view.title, font, t.foreground, most) + 16.0;
        if let Some(s) = status {
            let ran = m.status.as_ref().is_some_and(|s| s.ran);
            x = pen.put(pos2(x, y), &s, bold(13.0), t.foreground, (right - x) * if ran { 0.8 } else { 1.0 }) + 12.0;
            if ran {
                x = pen.put(pos2(x, y), "o: output", small(), t.muted, right - x) + 16.0;
            }
        }
        let mut keys = hints(m).to_string();
        if self.large.is_some() {
            keys = keys.replace("? help", "z back  ? help");
        } else if self.focused(m).is_some() {
            keys = keys.replace("? help", "z enlarge  ? help");
        }
        pen.keys(x, right, y, Align::Max, &keys);
    }

    /// The tile with the keyboard, if it is one that has a use for the whole window.
    fn focused(&self, m: &Model) -> Option<String> {
        let f = m.focus?;
        let tile = self.placed.iter().find(|p| p.tile.has(f)).filter(|_| self.placed.len() > 1)?;
        tile.tile.body.clone().next().filter(|&i| tiles::flexible(m.view.widgets[i].kind)).map(|_| tile.key.clone())
    }

    /// The keys that are about the picture and nothing of the view: `z` gives the tile with the
    /// keyboard the whole window and takes it back, Esc takes it back. Whether this was one.
    pub fn key(&mut self, m: &Model, key: Key, ctrl: bool) -> bool {
        if m.modal != Modal::None || m.obscured || m.typing() || ctrl {
            return false;
        }
        match key {
            Key::Char('z') if self.large.is_none() => self.large = self.focused(m),
            Key::Char('z') | Key::Esc if self.large.is_some() => self.large = None,
            _ => return false,
        }
        true
    }

    /// A box in front of the view, which is dimmed: beside the row an action is about, so that
    /// this stays in sight, else in the middle. Returns its inside, under its title.
    fn popup(&self, pen: &Pen, window: Rect, size: egui::Vec2, beside: Option<Rect>, title: &str, pad: f32) -> Rect {
        let t = pen.t;
        let gone = t.background.gamma_multiply(BEHIND);
        for (r, round) in &self.skins {
            let clip = if *round == ROUND { self.body } else { window };
            pen.p.with_clip_rect(clip).rect_filled(*r, *round, gone);
        }
        let r = Rect::from_center_size(window.center(), size.min(window.size() - vec2(16.0, 16.0)));
        let y = beside.map_or(r.min.y, |row| match () {
            () if row.max.y + 12.0 + r.height() + 8.0 <= window.max.y => (row.max.y + 12.0).max(r.min.y),
            () if row.min.y - 12.0 - r.height() >= 8.0 => row.min.y - 12.0 - r.height(),
            () => r.min.y,
        });
        let r = Rect::from_min_size(pos2(r.min.x, y).round(), r.size().floor());
        pen.card(r, ROUNDER, true);
        pen.put(r.min + vec2(pad, pad + 12.0), title, bold(18.0), t.foreground, r.width() - 2.0 * pad);
        Rect::from_min_max(r.min + vec2(pad, pad + 24.0), r.max - vec2(pad, pad))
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
            Modal::Confirm { ask, label, yes, read } => {
                // Heights: the question; around the command; what is over the buttons; the buttons.
                let tight = window.width() < 420.0 || window.height() < 360.0;
                let (pad, question, over, high, least) = if tight { (12.0, 26.0, 12.0, 30.0, 84.0) } else { (24.0, 34.0, 20.0, 40.0, 104.0) };
                const FRAME: f32 = 20.0;
                const LEFT: f32 = 18.0;
                let w = window.width().min(ASKS + 16.0) - 16.0;
                let cols = (w - 2.0 * (pad + LEFT)).floor();
                let mut job = LayoutJob::simple(ask.text(), mono(15.0), t.foreground, cols);
                job.sections[0].format.line_height = Some(20.0);
                // As it is: at any character, and no blank at the end of a line is dropped.
                job.wrap.break_anywhere = true;
                job.keep_trailing_whitespace = true;
                let command = pen.p.layout_job(job);
                let lines = command.rows.len();
                let row = command.rows.iter().map(|r| r.rect().height()).fold(1.0, f32::max).ceil();
                let chrome = 2.0 * pad + 24.0 + question + FRAME + over + high;
                let fits = |chrome: f32| ((window.height() - 16.0 - chrome) / row).max(0.0) as usize;
                // A line that says where it is, if not all of the command fits.
                let chrome = if lines > fits(chrome).min(16) { chrome + 16.0 } else { chrome };
                let page = lines.min(fits(chrome)).min(16);
                let size = vec2(w, chrome + page as f32 * row);
                let inner = self.popup(pen, window, size, self.row, &format!("Confirm: {label}"), pad);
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

                pen.put(inner.min + vec2(0.0, question / 2.0 - 2.0), ask.question(&m.view), text(), t.foreground, inner.width());
                let frame = Rect::from_min_size(inner.min + vec2(0.0, question), vec2(inner.width(), page as f32 * row + FRAME));
                pen.p.rect(frame, 20, t.background, Stroke::new(EDGE, t.box_line), StrokeKind::Inside);
                for (n, line) in command.rows.iter().skip(top).take(page).enumerate() {
                    // Row by row, so that what is on the screen is what was counted.
                    let mut one = Galley::clone(&command);
                    one.rows = vec![line.clone()];
                    let up = line.pos.y;
                    pen.p.galley(frame.min + vec2(LEFT, FRAME / 2.0 + n as f32 * row - up), Arc::new(one), t.foreground);
                }
                if more {
                    let at = format!("lines {} to {} of {lines}", top + 1, top + page);
                    pen.put(pos2(inner.min.x + LEFT, frame.max.y + 11.0), &at, small(), t.muted, inner.width());
                    let track = Rect::from_min_max(frame.min + vec2(0.0, 14.0), frame.max - vec2(6.0, 14.0));
                    pen.scrollbar(track, top, page, lines);
                }
                // Yes cannot be chosen before the end of the command has been shown.
                let size = vec2(least, high);
                self.yes = Rect::from_min_size(inner.max - size, size);
                self.no = self.yes.translate(vec2(-size.x - 16.0, 0.0));
                let over = |r: Rect| self.pointer.is_some_and(|p| r.contains(p));
                for (r, name, chosen, on) in [(self.no, "No", !*yes, true), (self.yes, "Yes", *yes, complete)] {
                    pen.button(r, name, 15.0, chosen, over(r), on);
                    if chosen {
                        // A second ring: which one Enter presses is seen without a colour.
                        pen.p.rect_stroke(r.expand(3.0), (high / 2.0) as u8 + 3, Stroke::new(2.0, t.accent), StrokeKind::Outside);
                    }
                }
                let keys = match (complete, more) {
                    (false, _) => "j/k read to the end  n/Esc cancel".to_string(),
                    (true, true) => format!("y {}  n/Esc cancel  j/k scroll", ask.yes()),
                    (true, false) => format!("y {}  n/Esc cancel", ask.yes()),
                };
                pen.keys(inner.min.x, self.no.min.x - 16.0, self.no.center().y, Align::Min, &keys);
            }
            Modal::Help => {
                let all: Vec<&str> = HELP.iter().copied().chain([LARGE]).collect();
                let size = vec2(640.0, 48.0 + 24.0 + 10.0 + all.len() as f32 * 26.0);
                let inner = self.popup(pen, window, size, None, "Keys", 24.0);
                let pen = &Pen { p: pen.p.with_clip_rect(inner.expand(4.0)), t };
                for (n, line) in all.iter().enumerate() {
                    let at = inner.min + vec2(0.0, 23.0 + n as f32 * 26.0);
                    let (keys, does) = line.split_at(35.min(line.len()));
                    pen.put(at, keys.trim_end(), mono(13.0), t.foreground, 274.0);
                    pen.put(at + vec2(280.0, 0.0), does, text(), t.muted, inner.width() - 280.0);
                }
            }
            Modal::Output { top } => {
                let label = m.status.as_ref().map(|s| s.label.clone()).unwrap_or_default();
                let out = m.output.as_deref().unwrap_or("");
                let all = out.lines().count();
                let size = vec2(WIDEST, 48.0 + 24.0 + 10.0 + all.max(1) as f32 * LINE);
                let inner = self.popup(pen, window, size, None, &format!("Output: {label}"), 24.0);
                pen.keys(inner.min.x + inner.width() / 2.0, inner.max.x, inner.min.y - 12.0, Align::Max, "j/k scroll  Esc close");
                if out.is_empty() {
                    pen.put(inner.min + vec2(0.0, LINE), "(no output)", text(), t.muted, inner.width());
                }
                let page = ((inner.height() - 10.0) / LINE).max(0.0) as usize;
                for (n, line) in out.lines().skip(*top).take(page).enumerate() {
                    pen.put(inner.min + vec2(0.0, 10.0 + (n as f32 + 0.5) * LINE), line, mono(13.0), t.foreground, inner.width() - 8.0);
                }
                pen.scrollbar(inner.translate(vec2(14.0, 0.0)), (*top).min(all.saturating_sub(page)), page, all);
            }
        }
    }

    pub fn pointer(&mut self, at: Option<(f32, f32)>, now: Instant) {
        let at = at.map(|(x, y)| pos2(x, y));
        if at != self.pointer {
            (self.pointer, self.pointed) = (at, Some(now));
        }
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
            // Without motion: what is looked at is the layout. The tests of motion turn it on.
            let still = Colours { motion: Duration::ZERO, ..Colours::shipped() };
            let (mut m, ui) = (Model::new(view), Ui::new(fonts, still));
            m.stands = true;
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
            self.ui.pointer(Some((at.x, at.y)), self.now);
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
        t.ui.pointer(Some((at.x, at.y)), t.now);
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
        t.ui.pointer(Some((60.0, 60.0)), t.now);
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
        // Between two tiles and on the line of the keys there is nothing.
        t.ui.pointer(Some((60.0, 410.0)), t.now);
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
        assert_eq!(t.ui.placed[0].rect.height(), crate::place::VALUE);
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

    const TILES: &str = "view \"T\"\ntext a \"A\" <- echo x\nchart c \"Load\" <- printf '3\\n4\\n'\n\
                         table t \"Rows\" <- seq 1 90 | cols n\nbutton \"Go\" -> touch @D/went\nbutton \"Ask\" -> true confirm\n";
    const WIDE: (f32, f32) = (1200.0, 700.0);
    const NARROW: (f32, f32) = (600.0, 700.0);
    const M: Duration = Duration::from_millis(120);

    /// The tiles as they are now: where, and how much of each is there.
    fn now(t: &mut T) -> Vec<(String, tiles::Rect)> {
        t.draw();
        t.ui.glide.at(t.now).into_iter().map(|s| (s.key, s.rect)).collect()
    }

    fn columns_of(t: &T) -> usize {
        let mut x: Vec<i32> = t.ui.placed.iter().map(|p| p.rect.min.x as i32).collect();
        x.sort_unstable();
        x.dedup();
        x.len()
    }

    #[test]
    fn a_wide_window_has_columns_and_a_narrow_one_has_one() {
        let mut t = T::new("tiles", WIDE, TILES);
        assert_eq!(t.ui.placed.len(), 3);
        for (size, n) in [(WIDE, 2), (NARROW, 1), (LEAST, 1), ((2400.0, 700.0), 2)] {
            t.size = size;
            t.draw();
            assert_eq!(columns_of(&t), n, "{size:?}");
            let all: Vec<Rect> = t.ui.placed.iter().map(|p| p.rect).collect();
            for (i, a) in all.iter().enumerate() {
                assert!(a.min.x >= 0.0 && a.max.x <= size.0 && a.height() > 0.0, "{size:?} {a:?}");
                assert!(all[..i].iter().all(|b| !a.intersects(*b)), "{size:?}: one tile is on another: {all:?}");
            }
            if n > 1 {
                // No hole: each column goes down to the line of the keys, and the last one to the edge.
                let low = all.iter().filter(|r| r.max.y == size.1 - FOOT - GAP).count();
                assert_eq!((low, all[2].max.x), (n, size.0), "{all:?}");
            }
        }
    }

    #[test]
    fn a_window_of_another_size_sends_its_tiles_to_their_places() {
        let mut t = T::new("glide", WIDE, TILES);
        t.ui.t.motion = M;
        let wide = now(&mut t);
        t.size = NARROW;
        let first = now(&mut t);
        // In the first picture they are all inside of the new window, where they were in the old one.
        assert!(t.ui.moves(t.now) && first.iter().all(|(_, r)| r.x + r.w <= NARROW.0 + 0.1), "{first:?}");
        assert!(wide.iter().zip(&first).all(|((_, a), (_, b))| a.y == b.y && a.h == b.h && (a.x / 2.0 - b.x).abs() < 0.1));
        let (mut last, mut between) = (first, 0);
        let end = t.now + M * 3;
        while t.now < end {
            t.now += Duration::from_millis(5);
            let here = now(&mut t);
            between += usize::from(here != last);
            for ((_, a), (_, b)) in last.iter().zip(&here) {
                let far = [a.x - b.x, a.y - b.y, a.w - b.w, a.h - b.h].iter().fold(0.0f32, |m, d| m.max(d.abs()));
                assert!(far < 60.0, "a tile jumps by {far} points in 5 ms");
            }
            last = here;
        }
        assert!(between > 30 && !t.ui.moves(t.now), "{between}");
        assert_eq!(last.iter().map(|(_, r)| (r.x, r.w)).collect::<Vec<_>>(), [(0.0, 600.0); 3]);
        // Without motion the first picture is the last one.
        t.ui.t.motion = Duration::ZERO;
        t.size = WIDE;
        assert!(now(&mut t) == wide && !t.ui.moves(t.now));
    }

    /// What this thread has used of a processor: other tests run at the same time.
    fn used() -> Duration {
        let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: it writes one timespec, of this function.
        assert_eq!(unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) }, 0);
        Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
    }

    #[test]
    fn a_picture_of_moving_tiles_is_drawn_in_time() {
        let size = (1280.0, 800.0);
        let mut t = T::new("time", (1000.0, 800.0), TILES);
        t.ui.t.motion = M;
        t.size = size;
        let mut raster = crate::raster::Raster::default();
        let mut px = vec![0; 1280 * 800];
        // The letters are made once, with the first picture.
        t.ui.ctx.set_fonts({
            let mut f = FontDefinitions::default();
            let first = f.families[&FontFamily::Proportional].clone();
            f.families.insert(FontFamily::Name("bold".into()), first);
            f
        });
        let mut took = vec![];
        for n in 0..36 {
            let start = used();
            let out = t.ui.frame(&mut t.m, size, 1.0, t.now);
            assert!(t.ui.moves(t.now), "picture {n}");
            raster.update(out.textures_delta);
            let triangles = t.ui.tessellate(out.shapes, 1.0);
            raster.draw(&mut crate::raster::Canvas { px: &mut px, w: 1280, h: 800 }, Color32::TRANSPARENT, &triangles, 1.0);
            took.push(used() - start);
            t.now += Duration::from_millis(7);
        }
        took.sort();
        let (half, most) = (took[took.len() / 2], took[took.len() - 1]);
        println!("a picture of moving tiles, 1280x800: {half:?} in the middle, {most:?} at most");
        // A program that is not optimized is not the one that is shipped.
        assert!(cfg!(debug_assertions) || half <= Duration::from_millis(16), "{took:?}");
    }

    const ROWS: &str = "view \"R\"\ntable t <- cat @D/rows | sep ws | cols name,state every 1s\nbutton \"Ask\" -> true confirm\n";

    impl T {
        /// The source of `ROWS` says this from now on, and a person asks for it.
        fn rows(&mut self, rows: &str) {
            std::fs::write(self.dir.join("rows"), rows).unwrap();
            self.m.refresh_all(Instant::now());
            self.settle();
        }

        /// The source is run by its timer until `done`.
        fn until(&mut self, what: &str, done: impl Fn(&Model) -> bool) {
            let end = Instant::now() + Duration::from_secs(20);
            while !done(&self.m) {
                assert!(Instant::now() < end, "{what}");
                std::thread::sleep(Duration::from_millis(20));
                self.m.tick(Instant::now());
                self.draw();
            }
        }
    }

    #[test]
    fn rows_glide_to_their_lines_and_take_no_click_on_the_way() {
        let mut t = T::new("rows", WIDE, ROWS);
        t.rows("a x\nb x\nc x\n");
        t.ui.t.motion = M;
        t.now += M;
        let (a, c) = (t.at("a").y, t.at("c").y);
        t.rows("c x\na x\nb x\n");
        assert_eq!((t.at("a").y, t.at("c").y), (a, c), "where they were");
        assert!(t.ui.moves(t.now));
        t.now += M / 2;
        t.draw();
        let half = (t.at("a").y, t.at("c").y);
        assert!(half.0 > a && half.0 < a + ROW && half.1 < c && half.1 > a && half.0.fract() == a.fract(), "{half:?}");
        t.ui.pointer(Some((t.at("a").x, t.at("a").y)), t.now);
        assert!(matches!(t.ui.press(&t.m, t.now), Some(Event::Click { row: None, .. })));
        // A question waits for them, and then it is there.
        t.m.focus = Some(1);
        t.m.handle(ENTER, t.now);
        t.draw();
        assert!(t.asks() && !t.has("Confirm: Ask"));
        t.now += M * 2;
        t.draw();
        assert!(t.has("Confirm: Ask"));
        t.keys(&[Event::ch('n')]);
        assert_eq!((t.at("c").y, t.at("a").y), (a, a + ROW));
        assert!(t.has("\u{25b2}") && !t.has("\u{25cf}"));
        t.now += Duration::from_secs(3);
        t.draw();
        assert!(!t.has("\u{25b2}") && !t.ui.moves(t.now));
    }

    #[test]
    fn rows_under_the_pointer_and_behind_a_question_stay_as_they_are() {
        let mut t = T::new("held", WIDE, ROWS);
        t.rows("a x\nb x\n");
        t.now += CALM * 2;
        let at = t.at("b");
        t.ui.pointer(Some((at.x, at.y)), t.now);
        t.draw();
        std::fs::write(t.dir.join("rows"), "b x\na x\n").unwrap();
        t.until("rows wait", |m| m.waiting(0).is_some());
        assert_eq!(t.at("b"), at);
        t.now = Instant::now() + CALM;
        t.ui.pointer(Some((at.x + 1.0, at.y)), t.now);
        t.draw();
        assert!(t.seen.iter().any(|(s, _)| s.ends_with(" waiting")), "{:?}", t.seen);
        // What the person asks for comes, and so does all else when the pointer has gone.
        t.rows("b x\na x\n");
        assert!(t.at("b").y < at.y && t.m.waiting(0).is_none());
        t.ui.pointer(Some((at.x + 2.0, at.y)), t.now);
        t.draw();
        std::fs::write(t.dir.join("rows"), "a x\nb x\n").unwrap();
        t.until("rows wait", |m| m.waiting(0).is_some());
        // A pointer that only lies there is not in use.
        t.now += REST;
        t.draw();
        t.m.tick(Instant::now());
        t.draw();
        assert_eq!(t.at("b"), at);

        t.m.focus = Some(1);
        t.m.handle(ENTER, t.now);
        t.draw();
        std::fs::write(t.dir.join("rows"), "b x\na x\n").unwrap();
        for _ in 0..30 {
            std::thread::sleep(Duration::from_millis(50));
            t.m.tick(Instant::now());
            t.draw();
            assert_eq!(t.at("b"), at);
        }
        t.m.handle(Event::ch('n'), t.now);
        t.until("the rows after the question", |m| matches!(&m.w[0].state, State::Grid(g) if g.rows[0][0] == "b"));
    }

    #[test]
    fn what_failed_has_a_ring_a_word_and_a_count() {
        fn rings(shape: &Shape, colour: Color32) -> usize {
            match shape {
                Shape::Vec(all) => all.iter().map(|s| rings(s, colour)).sum(),
                Shape::Rect(r) => usize::from(r.stroke.color == colour && r.stroke.width == 2.0),
                _ => 0,
            }
        }
        let mut t = T::new("failed", WIDE, ROWS);
        for (rows, n) in [("a started\nb crashed\nc crashed\n", 2), ("a started\nb started\n", 0)] {
            t.rows(rows);
            let out = t.ui.frame(&mut t.m, t.size, 1.0, t.now);
            assert_eq!(out.shapes.iter().map(|s| rings(&s.shape, t.ui.t.error)).sum::<usize>(), n);
            assert_eq!((t.has("2 crashed"), t.has("crashed")), (n == 2, n == 2), "{:?}", t.seen);
        }
    }

    #[test]
    fn a_log_and_a_chart_move_on() {
        let src = "view \"L\"\nlog l <- cat @D/log\nchart c \"Load\" <- cat @D/n every 300s\n";
        let mut t = T::new("moveon", (900.0, 500.0), src);
        std::fs::write(t.dir.join("log"), "").unwrap();
        for n in ["3", "4"] {
            std::fs::write(t.dir.join("n"), n).unwrap();
            t.typed("r");
        }
        let lines = |m: &Model| matches!(&m.w[0].state, State::Log(l) if l.lines.len() == 100);
        std::fs::write(t.dir.join("log"), (0..100).map(|n| format!("line {n}\n")).collect::<String>()).unwrap();
        t.typed("r");
        t.until("the log", lines);
        t.ui.t.motion = M;
        t.now += M;
        let last = t.at("line 99").y;
        let State::Log(l) = &mut t.m.w[0].state else { panic!() };
        l.lines.push_back("line 100".into());
        l.all += 1;
        t.draw();
        assert!(t.at("line 99").y == last && t.ui.moves(t.now));
        t.now += M / 2;
        t.draw();
        let half = t.at("line 99").y;
        assert!(half < last && half > last - LINE);
        t.now += M;
        t.draw();
        assert!(t.at("line 99").y == last - LINE && t.at("line 100").y == last && !t.ui.moves(t.now));
        std::fs::write(t.dir.join("n"), "5").unwrap();
        t.m.refresh_all(Instant::now());
        t.settle();
        assert!(t.ui.moves(t.now));
        t.now += M;
        t.draw();
        assert!(!t.ui.moves(t.now));
    }

    #[test]
    fn what_moves_takes_no_click_and_a_question_stands_still() {
        let mut t = T::new("moves", WIDE, TILES);
        t.ui.t.motion = M;
        t.size = NARROW;
        t.draw();
        assert!(!t.click("Go") && t.ui.wheel(&t.m, true).is_empty() && !t.dir.join("went").exists());
        // A question that is asked now is there when the last tile has arrived.
        let ask = t.m.view.widgets.iter().position(|w| w.label.as_deref() == Some("Ask"));
        t.m.focus = ask;
        t.m.handle(ENTER, t.now);
        t.draw();
        assert!(t.asks() && !t.has("Confirm: Ask") && t.ui.moves(t.now));
        t.now += M * 3;
        t.draw();
        assert!(t.has("Confirm: Ask") && !t.ui.moves(t.now));
        // Behind it even another size of the window moves nothing: it is there at once.
        t.size = WIDE;
        t.draw();
        assert!(t.has("Confirm: Ask") && !t.ui.moves(t.now) && columns_of(&t) == 2);
        t.keys(&[Event::ch('n')]);
        assert!(t.click("Go") && t.dir.join("went").exists());
    }

    #[test]
    fn z_gives_a_tile_the_window_and_takes_it_back() {
        let mut t = T::new("large", WIDE, TILES);
        let before = now(&mut t);
        let z = |t: &mut T, key| {
            let used = t.ui.key(&t.m, key, false);
            t.draw();
            used
        };
        assert!(z(&mut t, Key::Char('z')) && t.ui.placed[2].rect.width() == WIDE.0 && t.has("90 rows") && !t.has("Load"));
        // Esc takes it back before it is the one that closes the view.
        assert!(z(&mut t, Key::Esc) && now(&mut t) == before && t.has("Load") && !z(&mut t, Key::Esc));
        // On its way it is over the others, and it goes back when the keyboard leaves it.
        t.ui.t.motion = M;
        t.ui.key(&t.m, Key::Char('z'), false);
        t.draw();
        t.now += M;
        t.draw();
        assert!(t.ui.moves(t.now) && t.ui.skins.len() == 4 && t.ui.skins[3].0.width() > before[2].1.w);
        t.now += M;
        t.draw();
        assert!(!t.ui.moves(t.now) && t.ui.skins.len() == 2);
        t.m.focus = None;
        t.draw();
        t.now += M * 2;
        assert!(now(&mut t) == before);
        // While something is typed `z` is a letter.
        t.m.focus = Some(2);
        t.keys(&[Event::ch('/')]);
        assert!(!t.ui.key(&t.m, Key::Char('z'), false));
    }

    #[test]
    fn a_table_without_a_row_gives_its_room_away_when_nobody_does_anything() {
        let src = "view \"E\"\ntable a \"A\" <- cat @D/a | cols n every 300s\ntable b \"B\" <- seq 1 90 | cols n\n";
        let mut t = T::new("empty", NARROW, src);
        let high = |t: &T| t.ui.placed[0].rect.height();
        let half = high(&t);
        std::fs::write(t.dir.join("a"), "").unwrap();
        t.typed("r");
        assert_eq!(high(&t), half, "a key was used just now");
        t.now += CALM;
        t.ui.pointer(Some((9.0, 9.0)), t.now);
        t.draw();
        assert_eq!(high(&t), half, "the pointer was moved just now");
        t.now += CALM;
        t.draw();
        assert!(high(&t) < half && t.has("nothing here"), "{} {half}", high(&t));
    }

    /// Pictures of the shipped views, for a person: VW_GUI_PICTURES=<dir> cargo test -- --ignored pictures
    /// Pictures of data that changes, every 20 ms of it: VW_GUI_PICTURES=<dir> cargo test -- --ignored changes
    #[test]
    #[ignore = "makes pictures for a person to look at"]
    fn changes() {
        let dir = PathBuf::from(std::env::var("VW_GUI_PICTURES").expect("VW_GUI_PICTURES=<dir>"));
        let size = (900.0, 600.0);
        let src = "view \"Live\"\ntable s \"Services\" <- cat @D/rows | sep ws | cols name,state,memory every 300s\n\
                   chart c \"Memory, MB\" <- cat @D/n every 300s\nlog l \"Messages\" <- true\n";
        let mut v = T::new("changes", size, src);
        let faces = ["/usr/share/fonts/dejavu", "/usr/share/fonts/truetype/dejavu"].iter().find_map(|d| fonts(Path::new(d)).ok()).unwrap();
        let steps = [
            "sshd started 4.1M\nchronyd started 1.9M\ndbus started 2.2M\nseatd started 0.8M\ncrond started 0.6M\nfoot started 9.0M\n",
            "sshd started 4.1M\nfoot started 24.8M\nchronyd started 1.9M\ndbus started 2.2M\nseatd started 0.8M\ncrond started 0.6M\n",
            "sshd started 4.1M\nfoot started 24.8M\nchronyd crashed 0\ndbus started 2.2M\nsway started 31.0M\nseatd started 0.8M\ncrond started 0.6M\n",
            "sshd started 4.1M\nfoot started 24.8M\nchronyd crashed 0\nsway started 31.0M\nseatd started 0.8M\ncrond started 0.6M\n",
        ];
        for n in [30.0, 34.0, 33.0, 38.0, 41.0f64] {
            std::fs::write(v.dir.join("n"), n.to_string()).unwrap();
            v.rows(steps[0]);
        }
        // The letters are in the first picture of a Ui, and that one is not thrown away.
        v.ui = Ui::new(faces, Colours { motion: M, ..theme("os-dark") });
        let (mut log, mut took) = (std::collections::VecDeque::new(), vec![]);
        let (mut raster, mut picture) = (crate::raster::Raster::default(), 0);
        for (n, rows) in steps.iter().enumerate() {
            std::fs::write(v.dir.join("n"), (44 + 9 * (n % 3)).to_string()).unwrap();
            std::fs::write(v.dir.join("rows"), rows).unwrap();
            v.m.refresh_all(Instant::now());
            while { v.m.tick(Instant::now()); !v.m.settled() } {
                std::thread::sleep(Duration::from_millis(2));
            }
            let State::Log(l) = &mut v.m.w[2].state else { panic!() };
            let old = if n == 0 { 30 } else { 1 };
            log.extend((0..old).map(|k| format!("10:42:{:02} daemon.info something happened, {}", n * 7 + k, k + n)));
            (l.lines, l.all) = (log.clone(), log.len() as u64);
            for _ in 0..30 {
                let start = used();
                let mut out = v.ui.frame(&mut v.m, size, 1.0, v.now);
                raster.update(std::mem::take(&mut out.textures_delta));
                let triangles = v.ui.tessellate(out.shapes, 1.0);
                let (w, h) = (size.0 as usize, size.1 as usize);
                let mut px = vec![0; w * h];
                raster.draw(&mut crate::raster::Canvas { px: &mut px, w, h }, Color32::from_rgb(0x3a, 0x5a, 0x6e), &triangles, 1.0);
                took.push(used() - start);
                let rgb: Vec<u8> = px.iter().flat_map(|p| { let p = p.to_be_bytes(); [p[1], p[2], p[3]] }).collect();
                std::fs::write(dir.join(format!("change-{picture:03}.ppm")), [format!("P6 {w} {h} 255\n").as_bytes(), &rgb].concat()).unwrap();
                picture += 1;
                v.now += Duration::from_millis(20);
            }
            v.now += Duration::from_secs(1);
        }
        took.sort();
        println!("{:?} in the middle, {:?} at most", took[took.len() / 2], took[took.len() - 1]);
    }

    #[test]
    #[ignore = "makes pictures for a person to look at"]
    fn pictures() {
        let dir = PathBuf::from(std::env::var("VW_GUI_PICTURES").expect("VW_GUI_PICTURES=<dir>"));
        let wall = Color32::from_rgb(0x3a, 0x5a, 0x6e);
        for name_of in ["os-dark", "os-light", "high-contrast"] {
            let t = theme(name_of);
            for (name, size, ask) in [("disk", (640.0, 480.0), false), ("processes", (1252.0, 772.0), false), ("processes", (620.0, 692.0), true), ("services", (900.0, 600.0), false), ("wifi", LEAST, false)] {
                let src = std::fs::read_to_string(format!("../examples/{name}.view")).unwrap();
                let mut v = T::new("pictures", size, &src);
                if ask {
                    v.keys(&[TAB, ENTER]);
                }
                if let Some(f) = ["/usr/share/fonts/dejavu", "/usr/share/fonts/truetype/dejavu"].iter().find_map(|d| fonts(Path::new(d)).ok()) {
                    v.ui = Ui::new(f, Colours { motion: Duration::ZERO, ..t.clone() });
                }
                let mut raster = crate::raster::Raster::default();
                let mut out = v.ui.frame(&mut v.m, size, 1.0, v.now);
                raster.update(std::mem::take(&mut out.textures_delta));
                let start = Instant::now();
                let out = v.ui.frame(&mut v.m, size, 1.0, v.now);
                let triangles = v.ui.tessellate(out.shapes, 1.0);
                let (w, h) = (size.0 as usize, size.1 as usize);
                let mut px = vec![0; w * h];
                raster.draw(&mut crate::raster::Canvas { px: &mut px, w, h }, Color32::TRANSPARENT, &triangles, 1.0);
                eprintln!("{name_of} {name} {size:?}: {:?}", start.elapsed());
                let mut ppm = format!("P6 {} {} 255\n", w + 40, h + 40).into_bytes();
                for y in 0..h + 40 {
                    for x in 0..w + 40 {
                        let at = (x >= 20 && y >= 20 && x < w + 20 && y < h + 20).then(|| px[(y - 20) * w + x - 20]).unwrap_or(0).to_be_bytes();
                        ppm.extend([0, 1, 2].map(|c| (u32::from(at[c + 1]) + u32::from(wall.to_array()[c]) * (255 - u32::from(at[0])) / 255).min(255) as u8));
                    }
                }
                std::fs::write(dir.join(format!("{name}-{}-{name_of}{}.ppm", size.0, if ask { "-ask" } else { "" })), ppm).unwrap();
            }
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

    /// The colours of a theme as they are shipped.
    fn theme(name: &str) -> Colours {
        let all = include_str!("../../../cli/data/theme.palette");
        let part = all.split_once(&format!("[{name}]")).unwrap().1.split('[').next().unwrap();
        let of = |n: &str| part.lines().find_map(|l| l.strip_prefix(n)?.strip_prefix('='));
        Colours::from(|n| Color32::from_hex(of(n)?.trim()).ok()).unwrap()
    }

    #[test]
    fn every_two_colours_that_meet_can_be_told_apart() {
        let light = |c: Color32| {
            let part = |v: u8| {
                let v = f64::from(v) / 255.0;
                if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * part(c.r()) + 0.7152 * part(c.g()) + 0.0722 * part(c.b())
        };
        for name in ["os-dark", "os-light", "high-contrast"] {
            let t = theme(name);
            // What is read (WCAG AAA), then what is only seen: an edge, a ring, a mark.
            let read = [
                ("text on a tile", t.foreground, t.card), ("its second text", t.muted, t.card),
                ("text in a selected row, in a key", t.foreground, t.selected),
                ("the button that Enter presses", t.background, t.foreground),
                ("a command, what is typed", t.foreground, t.background),
            ];
            let seen = [
                ("the edge of a tile", t.box_line, t.card), ("the edge of a field", t.box_line, t.background),
                ("the ring of a tile", t.accent, t.card), ("the ring of a field", t.accent, t.background),
                ("the dot of a row", t.accent, t.selected), ("the dot of a row without the keyboard", t.foreground, t.selected),
                ("a good mark", t.success, t.card), ("a warning", t.warning, t.card), ("an error", t.error, t.card), ("what is off", t.muted, t.card),
                ("a good mark, selected", t.success, t.selected), ("a warning, selected", t.warning, t.selected),
                ("an error, selected", t.error, t.selected), ("what is off, selected", t.muted, t.selected),
            ];
            for (pairs, least) in [(&read[..], 7.0), (&seen[..], 3.0)] {
                for (what, a, b) in pairs {
                    let (a, b) = (light(*a), light(*b));
                    let is = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                    assert!(is >= least, "{name}: {what}: {is:.2}, not {least}");
                }
            }
        }
    }

    #[test]
    fn the_colours_are_those_of_the_theme() {
        let json = r##"{"theme":"os-light","scale":1.5,"motion_ms":0,"palette":{"background":"#f6f7f9","foreground":"#14161b",
            "accent":"#0b4a94","warning":"#684900","error":"#981b32","success":"#18552e","card":"#ffffff",
            "selected":"#e6ecf7","hairline":"#8a94a6","box_line":"#6b7586","muted":"#3d4656"}}"##.replace([' ', '\n'], "");
        let light = Colours::of_json(&json).unwrap();
        assert_eq!((light.background, light.muted), (Color32::from_rgb(0xf6, 0xf7, 0xf9), Color32::from_rgb(0x3d, 0x46, 0x56)));
        assert!(light.motion.is_zero() && Colours::of_json(&json.replace(":0,", ":90,")).unwrap().motion.as_millis() == 90);
        assert!(Colours::of_json(&json.replace("card", "kard")).is_none() && Colours::of_json("").is_none());
        assert_eq!(Colours::shipped().background, Color32::from_rgb(0x14, 0x16, 0x1b));
    }
}
