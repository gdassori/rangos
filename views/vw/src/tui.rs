//! The TUI renderer (D07.2): draws a `view_core::model::Model` with ratatui and maps
//! terminal input to its events. No state of its own beyond the scroll offset and where
//! the widgets were drawn (for the mouse); no command is built or run here. The look is
//! the launcher's (`tui_kit::look`): one thin frame around the view, a line of it over each
//! table, list, log and chart, `█` in front of what has the keyboard.
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{
    self as ct, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::widgets::{Clear, Widget};
use std::time::Instant;
use tui_kit::look::{self, Frame, Theme, BOTTOM, HLINE, MARK, TEE, TOP, VLINE};
use tui_kit::{fill, put, width};
use view_core::model::{Event, Grid, Key, Modal, Model, Reading, State};
use view_core::{runtime, sanitize, Kind};

/// Below this size the view only says so (and keeps running): nothing is shown, so no
/// key but quitting is taken (`Model::obscured`).
pub const MIN_W: u16 = 40;
pub const MIN_H: u16 = 10;
/// Flexible widgets (table, list, log, chart) never get fewer rows than this, unless what
/// they hold needs fewer.
const FLEX_MIN: usize = 3;
/// From this size on the view has a frame around it; below, every row and column is the
/// view's own.
const FRAME_MIN_W: u16 = 60;
const FRAME_MIN_H: u16 = 16;
/// The rows of a chart over time: its header and the line.
const CHART_ROWS: usize = 8;
/// Units a chart's label can end with (`Memory available, kB`): shown after the value.
const UNITS: &[&str] = &[
    "%", "B", "kB", "KB", "KiB", "MB", "MiB", "GB", "GiB", "TB", "TiB", "B/s", "kB/s", "KiB/s", "MB/s", "MiB/s",
    "kbit/s", "Mbit/s", "ms", "s", "min", "h", "Hz", "MHz", "GHz", "C", "\u{b0}C", "W", "V", "A", "mA", "dBm", "rpm",
];

const HELP: &[&str] = &[
    "Tab / Shift-Tab, Ctrl-n / Ctrl-p   next / previous widget",
    "Up/Down or j/k, PgUp/PgDn, g/G     move in a table, list or log",
    "/                                  filter rows (Esc clears)",
    "Enter                              press a button, submit a form",
    "Space                              flip a toggle",
    "Left/Right or h/l (Shift: by 10)   move a slider",
    "Ctrl-u                             clear a form field",
    "r                                  refresh every source now",
    "o                                  output of the last action",
    "?                                  this help",
    "q or Esc                           quit (not inside a form field)",
    "Ctrl-c                             quit anywhere",
];

/// Where a widget was drawn on screen, in the coordinates of the scroll region.
struct Hit {
    x: u16,
    /// Negative when the widget starts above the region.
    y: i64,
    w: u16,
    h: u16,
    widget: usize,
    /// For a table or list: the line of the widget its first row is on, and the position
    /// of that row.
    rows: Option<(u16, usize)>,
}

/// What the renderer remembers between frames.
#[derive(Default)]
pub struct Ui {
    /// First line of the view shown in the scroll region. A view can be longer than any
    /// screen coordinate: lines of the view are counted in `usize`.
    scroll: usize,
    hits: Vec<Hit>,
    /// The scroll region on screen.
    body: Rect,
    theme: Theme,
}

impl Ui {
    pub fn new(theme: Theme) -> Ui {
        Ui { theme, ..Ui::default() }
    }
}

enum Item {
    /// A widget of one row.
    Row(usize),
    /// Consecutive buttons, wrapped into rows: (widget, x, row, width).
    Buttons(Vec<(usize, u16, usize, u16)>),
    /// A table, list, log or chart.
    Flex(usize),
    /// A line of the frame, between such a widget and what comes after it.
    Rule,
}

/// A button, as wide with the keyboard on it as without.
fn button_width(label: &str) -> u16 {
    width(&sanitize::line(label)).saturating_add(4)
}

/// Draws a button in at most `max` cells: `[ Label ]`, or the mark and the label in a
/// reversed cell. Returns the x after it.
fn button(buf: &mut Buffer, x: u16, y: u16, max: u16, label: &str, focused: bool, t: &Theme) -> u16 {
    if !focused {
        return put(buf, x, y, max, &format!("[ {label} ]"), t.text);
    }
    let at = put(buf, x, y, max, MARK, t.accent);
    put(buf, at, y, max.saturating_sub(at - x), &format!(" {label}  "), t.selected)
}

/// The rows a flexible widget has a use for, its header included.
fn needs(m: &Model, i: usize) -> usize {
    match &m.w[i].state {
        // All rows, not those the filter leaves: the view keeps its place while one types.
        State::Grid(g) => g.rows.len().max(1) + 1 + usize::from(m.view.widgets[i].kind == Kind::Table),
        State::Log(l) => l.lines.len().max(1) + 1,
        State::Chart(c) if c.len() > 1 => CHART_ROWS,
        _ => 2,
    }
}

/// Shares `room` rows between widgets that want `wants`: each gets what it wants or an
/// equal part of the room, and what one leaves is the others'. Without room for the
/// minimum of each, that minimum.
fn share(wants: &[usize], room: usize) -> Vec<usize> {
    let mut got: Vec<usize> = wants.iter().map(|&w| w.min(FLEX_MIN)).collect();
    if got.iter().fold(0usize, |a, h| a.saturating_add(*h)) >= room {
        return got;
    }
    let mut order: Vec<usize> = (0..wants.len()).collect();
    order.sort_by_key(|&i| wants[i]);
    let (mut left, mut open) = (room, wants.len());
    for i in order {
        // Those that want least first, so that what they leave is shared by the rest.
        got[i] = wants[i].min(left.div_ceil(open)).max(got[i]);
        left = left.saturating_sub(got[i]);
        open -= 1;
    }
    got
}

/// The items of the scroll region in file order, with the height of each. `x0`: the column
/// the buttons start at. `rules`: a line closes a flexible widget off from what follows it.
fn plan(m: &Model, w: u16, avail: u16, x0: u16, rules: bool) -> Vec<(Item, usize)> {
    let mut items: Vec<(Item, usize)> = vec![];
    let mut i = 0;
    let ws = &m.view.widgets;
    let flexible = |k: Kind| matches!(k, Kind::Table | Kind::List | Kind::Log | Kind::Chart);
    while i < ws.len() {
        if rules && !flexible(ws[i].kind) && matches!(items.last(), Some((Item::Flex(_), _))) {
            items.push((Item::Rule, 1));
        }
        match ws[i].kind {
            Kind::Button => {
                let (mut placed, mut x, mut row) = (vec![], x0, 0usize);
                while i < ws.len() && ws[i].kind == Kind::Button {
                    let bw = button_width(&m.label(i)).min(w.saturating_sub(x0).max(1));
                    if x > x0 && u32::from(x) + u32::from(bw) > u32::from(w) {
                        x = x0;
                        row += 1;
                    }
                    placed.push((i, x, row, bw));
                    x = x.saturating_add(bw).saturating_add(2);
                    i += 1;
                }
                items.push((Item::Buttons(placed), row + 1));
                continue;
            }
            k if flexible(k) => items.push((Item::Flex(i), 0)),
            _ => items.push((Item::Row(i), 1)),
        }
        i += 1;
    }
    // Flexible widgets share what the fixed ones leave.
    let fixed = items.iter().fold(0usize, |a, (_, h)| a.saturating_add(*h));
    let wants: Vec<usize> =
        items.iter().filter_map(|(it, _)| if let Item::Flex(i) = it { Some(needs(m, *i)) } else { None }).collect();
    let mut got = share(&wants, usize::from(avail).saturating_sub(fixed)).into_iter();
    for (it, h) in &mut items {
        if matches!(it, Item::Flex(_)) {
            *h = got.next().unwrap_or(0);
        }
    }
    items
}

/// The label of a chart and the unit at its end: `Memory available, kB`, `Load (%)`.
fn unit(label: &str) -> (&str, &str) {
    let cut = label.strip_suffix(')').and_then(|l| l.rsplit_once(" (")).or_else(|| label.rsplit_once(", "));
    match cut {
        Some((name, u)) if UNITS.contains(&u) => (name, u),
        _ => (label, ""),
    }
}

/// The line over a flexible widget: its label, what it holds, and what is wrong with it.
/// With the keyboard on the widget: the mark, and the label in bold.
fn header(buf: &mut Buffer, y: u16, w: u16, m: &Model, i: usize, extra: &str, now: Instant, t: &Theme) {
    let focused = m.focus == Some(i);
    let label = m.label(i);
    let label = if m.view.widgets[i].kind == Kind::Chart { unit(&label).0 } else { label.as_str() };
    let mut x = put(buf, 0, y, 1, if focused { MARK } else { HLINE }, if focused { t.accent } else { t.line }) + 1;
    let mut part = |s: &str, style: Style| x = put(buf, x, y, w.saturating_sub(x), s, style).saturating_add(1);
    part(label, if focused { t.note } else { t.text });
    if !extra.is_empty() {
        part(extra, t.muted);
    }
    let src = m.w[i].src.as_ref();
    if let Some(n) = m.source_note(i, now) {
        let failed = src.is_some_and(|s| s.stale.is_some());
        if failed {
            part(MARK, t.bad);
        }
        part(&n, if failed { t.note } else { t.muted });
    }
    look::line(buf, x, y, w.saturating_sub(x), t.line);
}

/// The columns of a grid: how wide each is, and whether its cells have the mark of a state
/// in front of them.
fn columns(g: &Grid, with_header: bool) -> Vec<(u16, bool)> {
    let mut ws: Vec<(u16, bool)> = g.cols.iter().map(|c| (if with_header { width(c) } else { 0 }, false)).collect();
    for &r in g.vis.iter().take(2000) {
        for (c, f) in g.rows[r].iter().enumerate() {
            let Some((w, marked)) = ws.get_mut(c) else { continue };
            let state = look::state(f);
            *marked |= state.is_some();
            *w = (*w).max(width(&sanitize::line(state.map_or(f.as_str(), |s| s.1)))).min(48);
        }
    }
    ws
}

/// A cell of a table or list, or the value of a text. A word that names a state has its
/// mark in front; the word is there in any case.
fn cell(buf: &mut Buffer, x: u16, y: u16, max: u16, text: &str, marked: bool, style: Style, t: &Theme) -> u16 {
    let state = look::state(text);
    let mut at = x;
    if marked && max > 2 {
        if let Some((tone, _)) = state {
            let (mark, colour, _) = tone.look(t);
            // On the selected row only the full mark has a colour of its own.
            put(buf, x, y, 1, mark, if mark != MARK && style == t.selected { style } else { colour });
        }
        at = x + 2;
    }
    let style = match state {
        Some((tone, _)) if style == t.text => tone.look(t).2,
        _ => style,
    };
    put(buf, at, y, max.saturating_sub(at - x), state.map_or(text, |s| s.1), style)
}

fn grid_line(buf: &mut Buffer, y: u16, w: u16, cells: &[String], cols: &[(u16, bool)], style: Style, t: &Theme) {
    let mut x = 2;
    for (c, f) in cells.iter().enumerate() {
        if x >= w {
            break;
        }
        let (cw, marked) = cols.get(c).copied().unwrap_or_default();
        let cw = cw + 2 * u16::from(marked);
        // The last column takes what is left of the line.
        let cw = if c + 1 == cells.len() { w - x } else { cw };
        cell(buf, x, y, cw, f, marked, style, t);
        x = x.saturating_add(cw).saturating_add(2);
    }
}

fn draw_flex(buf: &mut Buffer, area: Rect, m: &mut Model, i: usize, now: Instant, hit: &mut Hit, t: &Theme) {
    let (y, h, w) = (area.y, area.height, area.width);
    let focused = m.focus == Some(i);
    let kind = m.view.widgets[i].kind;
    let stale = m.w[i].src.as_ref().is_some_and(|s| s.stale.is_some());
    let base = if stale { t.muted } else { t.text };
    let label = m.label(i);
    let unit = unit(&label).1;
    let extra = match &m.w[i].state {
        State::Grid(g) => {
            let n = if g.vis.len() == g.rows.len() {
                format!("{} rows", g.rows.len())
            } else {
                format!("{}/{} rows", g.vis.len(), g.rows.len())
            };
            match (g.filtering, g.filter.is_empty()) {
                (true, _) => format!("{n}  /{}_", g.filter),
                (false, false) => format!("{n}  /{}", g.filter),
                _ => n,
            }
        }
        // The value of now, and how many the line is made of.
        State::Chart(c) => match (c.back(), c.len()) {
            (None, _) => String::new(),
            (Some(&v), 1) => Scale::of(v, unit).label(v),
            (Some(&v), n) => format!("{}  last {n} values", Scale::of(v, unit).label(v)),
        },
        State::Log(l) if !l.follow => "(scrolled)".to_string(),
        _ => String::new(),
    };
    header(buf, y, w, m, i, &extra, now, t);
    match &mut m.w[i].state {
        State::Grid(g) => {
            let table = kind == Kind::Table;
            let cols = columns(g, table);
            let mut by = y + 1;
            if table {
                let mut x = 2;
                for (name, (cw, marked)) in g.cols.iter().zip(&cols) {
                    put(buf, x + 2 * u16::from(*marked), by, w.saturating_sub(x), name, t.muted);
                    x = x.saturating_add(cw + 2 * u16::from(*marked)).saturating_add(2);
                }
                by += 1;
            }
            let page = (y + h).saturating_sub(by) as usize;
            g.page = page;
            if let Some(p) = g.pos() {
                if p < g.top {
                    g.top = p;
                } else if page > 0 && p >= g.top + page {
                    g.top = (p + 1).saturating_sub(page);
                }
            }
            g.top = g.top.min(g.vis.len().saturating_sub(page));
            hit.rows = Some((by, g.top));
            for (n, &r) in g.vis.iter().skip(g.top).take(page).enumerate() {
                let y = by + n as u16;
                let style = match (g.sel == Some(r), focused) {
                    (true, true) => {
                        put(buf, 0, y, 1, MARK, t.accent);
                        fill(buf, Rect::new(1, y, w.saturating_sub(1), 1), t.selected);
                        t.selected
                    }
                    // The row an action would act on, while the keyboard is elsewhere.
                    (true, false) => {
                        put(buf, 0, y, 1, ">", t.note);
                        t.note
                    }
                    _ => base,
                };
                grid_line(buf, y, w, &g.rows[r], &cols, style, t);
            }
        }
        State::Log(l) => {
            let page = h.saturating_sub(1) as usize;
            l.page = page;
            let last = l.lines.len().saturating_sub(page);
            let top = if l.follow { last } else { l.top.min(last) };
            for (n, line) in l.lines.iter().skip(top).take(page).enumerate() {
                put(buf, 2, y + 1 + n as u16, w.saturating_sub(2), line, base);
            }
        }
        State::Chart(c) => {
            let vals: Vec<f64> = c.iter().copied().collect();
            let plot = Rect::new(2, y + 1, w.saturating_sub(2), h.saturating_sub(1));
            match vals[..] {
                [] => {}
                [v] => bar(buf, plot, v, unit, base, t),
                _ => curve(buf, plot, &vals, unit, base, t),
            }
        }
        _ => {}
    }
}

/// How the numbers of a chart are written: in the multiple of their unit that leaves three
/// digits or four. What a program gives in kB is told in GiB; a number without a unit gets
/// `k`, `M`, `G`. (`vw run --once` prints the values as they came.)
struct Scale<'a> {
    by: f64,
    unit: String,
    /// The unit the numbers came in.
    of: &'a str,
}

impl Scale<'_> {
    /// The scale for numbers up to `most`.
    fn of(most: f64, unit: &str) -> Scale<'_> {
        // Bytes. The k of the kernel and of `ps`, `df` and `free` is 1024; MB, GB and TB
        // are taken as they are written.
        let (bytes, rate) = unit.strip_suffix("/s").map_or((unit, ""), |u| (u, "/s"));
        let (names, step, at): (&[&str], f64, usize) = match bytes {
            "B" => (&["B", "KiB", "MiB", "GiB", "TiB"], 1024.0, 0),
            "kB" | "KB" | "KiB" => (&["B", "KiB", "MiB", "GiB", "TiB"], 1024.0, 1),
            "MiB" => (&["B", "KiB", "MiB", "GiB", "TiB"], 1024.0, 2),
            "GiB" => (&["B", "KiB", "MiB", "GiB", "TiB"], 1024.0, 3),
            "MB" => (&["MB", "GB", "TB"], 1000.0, 0),
            "GB" => (&["GB", "TB"], 1000.0, 0),
            _ => (&[], 1.0, 0),
        };
        let (mut by, most) = (1.0, most.abs());
        if !names.is_empty() {
            let mut n = at;
            while n + 1 < names.len() && most / by >= step {
                (by, n) = (by * step, n + 1);
            }
            return Scale { by, unit: format!(" {}{rate}", names[n]), of: unit };
        }
        let mut k = "";
        for next in ["k", "M", "G", "T"] {
            if most / by < 10_000.0 {
                break;
            }
            (by, k) = (by * 1000.0, next);
        }
        Scale { by, unit: if unit.is_empty() { k.to_string() } else { format!("{k} {unit}") }, of: unit }
    }

    /// `v` as it is shown. What is not 0 never reads as 0.
    fn label(&self, v: f64) -> String {
        let s = self.short(v);
        if v == 0.0 || s.contains(|c: char| ('1'..='9').contains(&c)) {
            return format!("{s}{}", self.unit);
        }
        // Little beside the values the scale is for (100 bytes in GiB): in a multiple of
        // its own. Little by itself: with more digits.
        if self.by > 1.0 { Scale::of(v, self.of).label(v) } else { self.exact(v) }
    }

    /// The two ends of an axis: they never read the same when they differ.
    fn ends(&self, lo: f64, hi: f64) -> (String, String) {
        let (a, b) = (self.label(lo), self.label(hi));
        if a == b && lo != hi { (self.exact(lo), self.exact(hi)) } else { (a, b) }
    }

    /// Two digits after the zeros of a small number: `0.0095`, `9.5e-6`.
    fn exact(&self, v: f64) -> String {
        let v = v / self.by;
        let digits = match v.abs() {
            a if a >= 0.1 || a == 0.0 => 3,
            a if a >= 0.0001 => 1 + (-a.log10().floor()) as usize,
            _ => return format!("{v:.1e}{}", self.unit).replace(".0e", "e"),
        };
        let s = format!("{v:.digits$}");
        format!("{}{}", s.trim_end_matches('0').trim_end_matches('.'), self.unit)
    }

    /// Four digits at most, two of them after the point.
    fn short(&self, v: f64) -> String {
        let v = v / self.by;
        let digits = match v.abs() {
            v if v >= 99.95 => 0,
            v if v >= 9.995 => 1,
            _ => 2,
        };
        let s = format!("{v:.digits$}");
        let s = if digits > 0 { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
        if s == "-0" { "0" } else { s }.to_string()
    }
}

/// The end of a scale that holds `v` (over 0): 1, 2 or 5 times a power of ten.
fn round_up(v: f64) -> f64 {
    let ten = 10f64.powf(v.log10().floor());
    [1.0, 2.0, 5.0].iter().map(|k| k * ten).find(|&end| end >= v).unwrap_or(10.0 * ten)
}

/// One value: a bar on a scale from 0 to 100 for a percentage, to the next round number
/// for anything else, and at least to 1 for a number without a unit; both ends of the scale are written. The value is in the header.
fn bar(buf: &mut Buffer, r: Rect, v: f64, unit: &str, text: Style, t: &Theme) {
    if r.height == 0 {
        return;
    }
    // The end is round in the unit it is written in.
    let by = Scale::of(v, unit).by;
    let end = match v.abs() {
        a if unit == "%" && a <= 100.0 => 100.0,
        a if unit.is_empty() && a <= LEAST_PLAIN => LEAST_PLAIN,
        a if a > 0.0 => round_up(a / by) * by,
        _ => 1.0,
    };
    let (lo, hi) = if v < 0.0 { (-end, 0.0) } else { (0.0, end) };
    let scale = Scale::of(end, unit);
    let (left, right) = scale.ends(lo, hi);
    let x = put(buf, r.x, r.y, r.width, &left, text).saturating_add(1);
    let cells = r.right().saturating_sub(x).saturating_sub(width(&right) + 1);
    let on = (((v - lo) / (hi - lo)) * f64::from(cells)).round() as u16;
    for n in 0..cells {
        let (glyph, style) = if n < on { (MARK, t.accent) } else { (HLINE, t.line) };
        put(buf, x + n, r.y, 1, glyph, style);
    }
    put(buf, x + cells + 1, r.y, r.right().saturating_sub(x + cells + 1), &right, text);
}

/// The least range of a chart over time, as a part of the greatest value: a change of 2 %
/// is a fifth of the height, not a fall from the top to the bottom.
const LEAST_RANGE: f64 = 0.1;
/// The least range of a chart of numbers without a unit (a load, a count): between 0.01 and
/// 0.02 nothing has happened, and the line says so.
const LEAST_PLAIN: f64 = 1.0;

/// The scale of a chart over time: from the least value to the greatest, and never less
/// than `LEAST_RANGE` (and `LEAST_PLAIN` without a unit), the values in its middle, but not
/// past 0 when they are not. A value that does not change is a line in the middle; one that
/// stays 0, or near it without a unit, is at the bottom of 0 to 1.
fn range(vals: &[f64], unit: &str) -> (f64, f64) {
    let (lo, hi) = vals.iter().fold((f64::MAX, f64::MIN), |(lo, hi), &v| (f64::min(lo, v), f64::max(hi, v)));
    let least = (lo.abs().max(hi.abs()) * LEAST_RANGE).max(if unit.is_empty() { LEAST_PLAIN } else { 0.0 });
    if least == 0.0 {
        (0.0, 1.0)
    } else if hi - lo < least {
        let from = lo + (hi - lo) / 2.0 - least / 2.0;
        match from {
            f if lo >= 0.0 && f < 0.0 => (0.0, least),
            f if hi <= 0.0 && f + least > 0.0 => (-least, 0.0),
            f => (f, f + least),
        }
    } else {
        (lo, hi)
    }
}

/// The values over time as a line, the last one at the right edge: they take the whole
/// width, however many there are. Both ends of the scale are written at its left.
fn curve(buf: &mut Buffer, r: Rect, vals: &[f64], unit: &str, text: Style, t: &Theme) {
    let (lo, hi) = range(vals, unit);
    let scale = Scale::of(lo.abs().max(hi.abs()), unit);
    let (bottom, top) = scale.ends(lo, hi);
    let lw = width(&top).max(width(&bottom));
    // The scale and a line beside it; without room for a few values after them, neither.
    let x0 = if r.width > lw + 12 { r.x + lw + 2 } else { r.x };
    if x0 > r.x {
        for n in 0..r.height {
            let label = match n {
                0 => &top,
                n if n + 1 == r.height => &bottom,
                _ => "",
            };
            put(buf, r.x + lw - width(label), r.y + n, lw, label, text);
            put(buf, x0 - 1, r.y + n, 1, if label.is_empty() { VLINE } else { TEE.1 }, t.line);
        }
    }
    let cells = usize::from(r.right().saturating_sub(x0));
    // The row of a value, from the top. (A float becomes an integer by saturation, and 0 if
    // it is not a number.)
    let row = |v: f64| {
        ((1.0 - (v - lo) / (hi - lo)) * f64::from(r.height.saturating_sub(1))).round() as u16
    };
    let mut before = None;
    for x in 0..cells {
        // With more values than cells, the last one of those that share a cell.
        let now = row(vals[((x + 1) * vals.len()).div_ceil(cells) - 1]);
        let at = x0 + x as u16;
        let mut dot = |n: u16, glyph: &str| put(buf, at, r.y + n, 1, glyph, t.accent);
        match before {
            Some(old) if old != now => {
                let (leave, arrive) = if now < old { (BOTTOM.1, TOP.0) } else { (TOP.1, BOTTOM.0) };
                dot(old, leave);
                for n in old.min(now) + 1..old.max(now) {
                    dot(n, VLINE);
                }
                dot(now, arrive);
            }
            _ => _ = dot(now, HLINE),
        }
        before = Some(now);
    }
}

/// A widget of one row. `x0`: the column text starts at.
#[allow(clippy::too_many_arguments)]
fn draw_row(buf: &mut Buffer, y: u16, w: u16, m: &Model, i: usize, now: Instant, x0: u16, t: &Theme) {
    let wd = &m.view.widgets[i];
    let focused = m.focus == Some(i);
    let style = if focused { t.note } else { t.text };
    let note = m.source_note(i, now).map(|n| format!("  [{n}]")).unwrap_or_default();
    let stale = m.w[i].src.as_ref().is_some_and(|s| s.stale.is_some());
    let data = if stale { t.muted } else { t.text };
    let label = m.label(i);
    if focused {
        put(buf, 0, y, 1, MARK, t.accent);
    }
    match (&m.w[i].state, wd.kind) {
        (State::Grid(g), kind) => {
            let first = g.rows.first().map(|r| r.join("  ")).unwrap_or_default();
            let lead = match (kind, &wd.label) {
                (Kind::Image, _) => "[image] ".to_string(),
                (_, Some(l)) => format!("{l}: "),
                _ => String::new(),
            };
            let x = put(buf, x0, y, w - x0, &lead, t.text);
            let x = cell(buf, x, y, w - x.min(w), &first, look::state(&first).is_some(), data, t);
            put(buf, x, y, w - x.min(w), &note, t.text);
        }
        (State::Field(v), _) => {
            let x = put(buf, 4, y, w - 4, &format!("{label}: "), style);
            let room = w.saturating_sub(x).saturating_sub(1) as usize;
            // The end of a long value stays visible while it is typed.
            let clean = sanitize::line(v);
            let chars: Vec<char> = clean.chars().collect();
            let tail: String = chars[chars.len().saturating_sub(room)..].iter().collect();
            let x = put(buf, x, y, w - x.min(w), &tail, t.text);
            if focused && x < w {
                put(buf, x, y, 1, "_", t.selected);
            }
        }
        (State::Toggle(on), _) => {
            let boxed = match on {
                Some(true) => "[x]",
                Some(false) => "[ ]",
                None => "[?]",
            };
            put(buf, 2, y, w - 2, &format!("{boxed} {label}{note}"), style);
        }
        (State::Slider(v), _) => {
            let (lo, hi) = wd.range.unwrap_or((0, 1));
            // In i128: the range of a slider may span all of i64.
            let cells = 20u16;
            let (pos, span) = (i128::from(*v) - i128::from(lo), (i128::from(hi) - i128::from(lo)).max(1));
            let on = (pos * i128::from(cells) / span).clamp(0, i128::from(cells)) as u16;
            let mut x = put(buf, 2, y, w - 2, &format!("{label} "), style);
            for n in 0..cells {
                let (glyph, style) = if n < on { (MARK, t.accent) } else { (HLINE, t.line) };
                x = put(buf, x, y, w - x.min(w), glyph, style);
            }
            put(buf, x, y, w - x.min(w), &format!(" {v}  ({lo}..{hi}){note}"), style);
        }
        (_, Kind::Form) => {
            put(buf, x0, y, w - x0, &format!("{label}:"), t.note);
        }
        _ => {
            put(buf, x0, y, w - x0, &label, t.text);
        }
    }
}

fn hints(m: &Model) -> &'static str {
    let Some(f) = m.focus else {
        return "r refresh  ? help  q quit";
    };
    match (&m.w[f].state, m.view.widgets[f].kind) {
        (State::Field(_), _) => "Enter submit  Ctrl-u clear  Tab next  Ctrl-c quit",
        (State::Grid(g), _) if g.filtering => "type to filter  Enter keep  Esc clear",
        (State::Grid(_), _) => "j/k move  / filter  Tab next  r refresh  ? help  q quit",
        (State::Log(_), _) => "j/k scroll  G tail  Tab next  ? help  q quit",
        (State::Toggle(_), _) => "Space flip  Tab next  r refresh  ? help  q quit",
        (State::Slider(_), _) => "h/l move  Tab next  r refresh  ? help  q quit",
        (_, Kind::Button) => "Enter run  Tab next  r refresh  ? help  q quit",
        _ => "Tab next  r refresh  ? help  q quit",
    }
}

/// A box with a frame and a title right under the view (`over`) where `area` has the room, so
/// that the row an action is about stays in sight; else over the middle of it. Returns its
/// inside. Its frame is the only one with the accent: it is what is in front.
fn popup(buf: &mut Buffer, area: Rect, over: Rect, w: u16, h: u16, title: &str, t: &Theme) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    let y = if area.bottom() - over.bottom().min(area.bottom()) >= h {
        over.bottom()
    } else {
        (over.y + over.height / 2).saturating_sub(h / 2).clamp(area.y, area.bottom() - h)
    };
    let r = Rect::new(area.x + (area.width - w) / 2, y, w, h);
    Clear.render(r, buf);
    if w < 2 || h < 2 {
        return Rect::new(r.x, r.y, 0, 0);
    }
    let f = Frame { x: r.x, w };
    f.rule(buf, r.y, TOP, t.accent);
    put(buf, r.x + 1, r.y, w - 2, &format!(" {title} "), t.note);
    for y in r.y + 1..r.bottom() - 1 {
        f.sides(buf, y, t.accent);
    }
    f.rule(buf, r.bottom() - 1, BOTTOM, t.accent);
    Rect::new(r.x + 1, r.y + 1, w - 2, h - 2)
}

/// Cut text into lines of at most `w` cells, at any character: an argv is shown as it is.
fn wrap(s: &str, w: u16) -> Vec<String> {
    let (mut out, mut cur, mut cw) = (vec![], String::new(), 0u32);
    for c in s.chars() {
        let n = u32::from(width(c.encode_utf8(&mut [0; 4])));
        if cw + n > u32::from(w.max(1)) && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
            cw = 0;
        }
        cur.push(c);
        cw += n;
    }
    out.push(cur);
    out
}

/// The rows of a confirm modal that are not the command: the border, the question, a
/// blank line, where the command stands, the buttons, the keys.
const CONFIRM_ROWS: u16 = 7;
/// The narrowest confirm modal: it fits the smallest terminal and holds its keys line.
const CONFIRM_MIN_W: u16 = MIN_W - 2;

fn draw_modal(buf: &mut Buffer, area: Rect, over: Rect, m: &mut Model, t: &Theme) {
    match &mut m.modal {
        Modal::None => {}
        Modal::Confirm { widget, label, argv, yes, read } => {
            let root = m.view.widgets[*widget].action.as_ref().is_some_and(|a| a.root);
            let text = sanitize::line(&runtime::display(argv));
            // As wide as the command, between the narrowest modal and the screen less a
            // margin; the screen itself is the last word (`max` then `min`, never `clamp`:
            // the bounds may cross).
            let w = width(&text)
                .saturating_add(4)
                .max(CONFIRM_MIN_W)
                .min(area.width.saturating_sub(2))
                .min(area.width);
            let cols = w.saturating_sub(4);
            let lines = wrap(&text, cols);
            let fit = usize::from(area.height.saturating_sub(CONFIRM_ROWS));
            let h = lines.len().min(fit) as u16 + CONFIRM_ROWS;
            let inner = popup(buf, area, over, w, h, &format!("Confirm: {label}"), t);
            // What is counted as read is what this frame really holds: the lines between
            // the question and the three rows at the bottom, each at its full width.
            let rows = inner.height.saturating_sub(5);
            let whole = cols > 0 && inner.width > cols;
            let page = if whole { lines.len().min(usize::from(rows)) } else { 0 };
            if read.width != cols {
                // Wrapped anew (first frame, or another size): read again from the top.
                *read = Reading { width: cols, ..Reading::default() };
            }
            read.page = page;
            read.top = read.top.min(lines.len() - page);
            if page > 0 && read.top <= read.shown {
                read.shown = read.shown.max(read.top + page);
            }
            read.complete = read.complete || read.shown >= lines.len();
            let (top, complete, more) = (read.top, read.complete, lines.len() > page);

            let tw = inner.width.saturating_sub(1);
            let ask = if root { "Run this command as root?" } else { "Run this command?" };
            put(buf, inner.x + 1, inner.y, tw, ask, t.text);
            for (n, l) in lines.iter().skip(top).take(page).enumerate() {
                put(buf, inner.x + 1, inner.y + 2 + n as u16, tw, l, t.note);
            }
            let y = inner.bottom().saturating_sub(3);
            if more {
                let at = format!("(lines {}-{} of {})", top + 1, top + page, lines.len());
                put(buf, inner.x + 1, y, tw, &at, t.muted);
            }
            // Yes cannot be chosen before the end of the command has been shown.
            let y = inner.bottom().saturating_sub(2);
            let x = button(buf, inner.x + 1, y, tw, "No", !*yes, t).saturating_add(2);
            let left = inner.right().saturating_sub(x);
            if complete || *yes {
                button(buf, x, y, left, "Yes", *yes, t);
            } else {
                put(buf, x, y, left, "[ Yes ]", t.inactive);
            }
            let keys = match (complete, more) {
                (false, _) => "j/k read to the end  n/Esc cancel",
                (true, true) => "y run  n/Esc cancel  j/k scroll",
                (true, false) => "y run  n/Esc cancel",
            };
            put(buf, inner.x + 1, inner.bottom().saturating_sub(1), tw, keys, t.muted);
        }
        Modal::Help => {
            let w = HELP.iter().map(|l| width(l)).max().unwrap_or(0) + 4;
            let inner = popup(buf, area, over, w, HELP.len() as u16 + 2, "Keys", t);
            for (n, l) in HELP.iter().take(usize::from(inner.height)).enumerate() {
                put(buf, inner.x + 1, inner.y + n as u16, inner.width.saturating_sub(1), l, t.text);
            }
        }
        Modal::Output { top } => {
            let label = m.status.as_ref().map(|s| s.label.clone()).unwrap_or_default();
            let inner = popup(
                buf,
                area,
                area,
                area.width,
                area.height,
                &format!("Output: {label}  (j/k scroll, any other key closes)"),
                t,
            );
            let text = m.output.as_deref().unwrap_or("");
            if text.is_empty() {
                put(buf, inner.x, inner.y, inner.width, "(no output)", t.muted);
            }
            for (n, l) in text.lines().skip(*top).take(inner.height as usize).enumerate() {
                put(buf, inner.x, inner.y + n as u16, inner.width, l, t.text);
            }
        }
    }
}

/// Draw the whole view. `m` is mutable only for what the renderer keeps in it: the
/// first row drawn and the page size of tables, lists and logs, how far the command of a
/// confirmation has been shown, and whether the view is on screen at all.
pub fn draw(f: &mut ratatui::Frame, m: &mut Model, ui: &mut Ui, now: Instant) {
    let area = f.area();
    let buf = f.buffer_mut();
    ui.hits.clear();
    if area.width < MIN_W || area.height < MIN_H {
        // Nothing of the view is shown: nothing in it can be answered or pressed.
        m.obscured = true;
        put(buf, area.x, area.y, area.width, "terminal too small", ui.theme.text);
        return;
    }
    m.obscured = false;
    let t = ui.theme.clone();
    let framed = area.width >= FRAME_MIN_W && area.height >= FRAME_MIN_H;
    // Of the screen the frame takes the first row (the title), a column and a blank at each
    // side, and three rows below the view: a line, the status, the last line. Without it,
    // the title and the status have a row each.
    let (side, below) = if framed { (2, 3) } else { (0, 1) };
    let w = area.width - 2 * side;
    let x0 = if framed { 2 } else { 0 };
    let room = area.height - 1 - below;

    // The scroll region: the view is a column of items that can be far longer than the
    // screen; the part around the focused widget is drawn. The frame closes under it when
    // it needs less.
    let items = plan(m, w, room, x0, framed);
    let (mut tops, mut total) = (Vec::with_capacity(items.len()), 0usize);
    for (_, h) in &items {
        tops.push(total);
        total = total.saturating_add(*h);
    }
    let body = Rect::new(area.x + side, area.y + 1, w, total.clamp(1, usize::from(room)) as u16);
    ui.body = body;
    let page = usize::from(body.height);

    // The title, and how old the data of the focused widget is.
    let frame = Frame { x: area.x, w: area.width };
    if framed {
        frame.rule(buf, area.y, TOP, t.line);
    } else {
        look::line(buf, area.x, area.y, area.width, t.line);
    }
    let end = put(buf, area.x + 1, area.y, area.width - 2, &format!(" {} ", m.view.title), t.note);
    if let Some(a) = m.focus_age(now) {
        let a = format!(" {} ", sanitize::line(&a));
        if u32::from(end) + u32::from(width(&a)) + 2 < u32::from(area.right()) {
            put(buf, area.right() - width(&a) - 1, area.y, width(&a), &a, t.muted);
        }
    }
    // The result of the last action, then the keys.
    let sy = if framed { body.bottom() + 1 } else { area.bottom() - 1 };
    let (left, right) = (area.x + (side + x0).max(1), area.right() - side.max(1));
    let mut x = left;
    if let Some(s) = m.status_text(now) {
        let s = if m.status.as_ref().is_some_and(|s| s.ran) { format!("{s}  (o: output)") } else { s };
        x = put(buf, x, sy, right - left, &s, t.note).saturating_add(2);
    }
    let h = hints(m);
    if u32::from(x) + u32::from(width(h)) <= u32::from(right) {
        put(buf, right - width(h), sy, width(h), h, t.muted);
    } else if x == left {
        put(buf, x, sy, right - left, h, t.muted);
    }
    if framed {
        for y in body.y..sy {
            frame.sides(buf, y, t.line);
        }
        frame.rule(buf, sy - 1, TEE, t.line);
        frame.sides(buf, sy, t.line);
        frame.rule(buf, sy + 1, BOTTOM, t.line);
    }

    let focus_span = items.iter().zip(&tops).find_map(|((item, h), &top)| match item {
        Item::Row(i) | Item::Flex(i) => (m.focus == Some(*i)).then_some((top, *h)),
        Item::Buttons(bs) => bs.iter().find(|b| m.focus == Some(b.0)).map(|b| (top.saturating_add(b.2), 1)),
        Item::Rule => None,
    });
    if let Some((fy, fh)) = focus_span {
        let end = fy.saturating_add(fh);
        if fy < ui.scroll {
            ui.scroll = fy;
        } else if end > ui.scroll.saturating_add(page) {
            ui.scroll = end.saturating_sub(page).min(fy);
        }
    }
    ui.scroll = ui.scroll.min(total.saturating_sub(page));
    let (from, to) = (ui.scroll, ui.scroll.saturating_add(page));
    // Line `v` of the view is on row `v - from` of the region, for `from <= v < to`.
    let mut canvas = Buffer::empty(Rect::new(0, 0, w, body.height));
    // The rows of it that are a line of the frame.
    let mut lines: Vec<u16> = vec![];
    for ((item, h), &top) in items.iter().zip(&tops) {
        if top >= to || top.saturating_add(*h) <= from {
            continue;
        }
        match item {
            Item::Row(i) => {
                let y = (top - from) as u16;
                draw_row(&mut canvas, y, w, m, *i, now, x0, &t);
                ui.hits.push(Hit { x: 0, y: i64::from(y), w, h: 1, widget: *i, rows: None });
            }
            Item::Buttons(bs) => {
                for &(i, bx, row, bw) in bs {
                    let v = top.saturating_add(row);
                    if v < from || v >= to {
                        continue;
                    }
                    let y = (v - from) as u16;
                    button(&mut canvas, bx, y, bw, &m.label(i), m.focus == Some(i), &t);
                    ui.hits.push(Hit { x: bx, y: i64::from(y), w: bw, h: 1, widget: i, rows: None });
                }
            }
            Item::Flex(i) => {
                // Never taller than the region (see `plan`); it may begin above it or end
                // below it, so it is drawn apart and the rows in sight are copied.
                let fh = (*h).min(page) as u16;
                let mut part = Buffer::empty(Rect::new(0, 0, w, fh));
                // Both differences are below `fh` or `page`: the item overlaps the region.
                let y = if top >= from { (top - from) as i64 } else { -((from - top) as i64) };
                let mut hit = Hit { x: 0, y, w, h: fh, widget: *i, rows: None };
                draw_flex(&mut part, Rect::new(0, 0, w, fh), m, *i, now, &mut hit, &t);
                for py in 0..fh {
                    let sy = y + i64::from(py);
                    if (0..i64::from(body.height)).contains(&sy) {
                        for xx in 0..w {
                            canvas[(xx, sy as u16)] = part[(xx, py)].clone();
                        }
                    }
                }
                if y >= 0 {
                    lines.push(y as u16);
                }
                ui.hits.push(hit);
            }
            Item::Rule => {
                look::line(&mut canvas, 0, (top - from) as u16, w, t.line);
                lines.push((top - from) as u16);
            }
        }
    }
    for yy in 0..body.height {
        for xx in 0..w {
            buf[(body.x + xx, body.y + yy)] = canvas[(xx, yy)].clone();
        }
    }
    if framed {
        for y in lines {
            let y = body.y + y;
            put(buf, area.x, y, 2, &format!("{}{HLINE}", TEE.0), t.line);
            put(buf, area.right() - 2, y, 2, &format!("{HLINE}{}", TEE.1), t.line);
        }
    }
    let over = Rect::new(area.x, area.y, area.width, if framed { body.height + 1 + below } else { area.height });
    draw_modal(buf, area, over, m, &t);
}

/// Map a terminal event to a model event; `None` for what the view ignores.
pub fn translate(ev: &ct::Event, ui: &Ui) -> Option<Event> {
    match ev {
        ct::Event::Key(k) if k.kind != KeyEventKind::Release => {
            let key = match k.code {
                KeyCode::Char(c) => Key::Char(c),
                KeyCode::Enter => Key::Enter,
                KeyCode::Esc => Key::Esc,
                KeyCode::Tab => Key::Tab,
                KeyCode::BackTab => Key::BackTab,
                KeyCode::Backspace => Key::Backspace,
                KeyCode::Up => Key::Up,
                KeyCode::Down => Key::Down,
                KeyCode::Left => Key::Left,
                KeyCode::Right => Key::Right,
                KeyCode::PageUp => Key::PageUp,
                KeyCode::PageDown => Key::PageDown,
                KeyCode::Home => Key::Home,
                KeyCode::End => Key::End,
                _ => return None,
            };
            // Alt-letter is not text and no key of the view.
            if k.modifiers.contains(KeyModifiers::ALT) {
                return None;
            }
            Some(Event::Key {
                key,
                ctrl: k.modifiers.contains(KeyModifiers::CONTROL),
                shift: k.modifiers.contains(KeyModifiers::SHIFT),
            })
        }
        ct::Event::Mouse(me) => {
            let b = ui.body;
            if me.row < b.y || me.row >= b.bottom() || me.column < b.x || me.column >= b.right() {
                return None;
            }
            let (x, y) = (me.column - b.x, i64::from(me.row - b.y));
            let hit = ui.hits.iter().find(|h| {
                x >= h.x
                    && u32::from(x) < u32::from(h.x) + u32::from(h.w)
                    && y >= h.y
                    && y < h.y + i64::from(h.h)
            })?;
            match me.kind {
                MouseEventKind::Down(MouseButton::Left) => {
                    let line = y - hit.y;
                    let row = hit.rows.and_then(|(y0, first)| {
                        (line >= i64::from(y0)).then(|| first + (line - i64::from(y0)) as usize)
                    });
                    Some(Event::Click { widget: hit.widget, row })
                }
                MouseEventKind::ScrollDown => Some(Event::Wheel { widget: hit.widget, down: true }),
                MouseEventKind::ScrollUp => Some(Event::Wheel { widget: hit.widget, down: false }),
                _ => None,
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyEvent, MouseEvent};
    use ratatui::style::{Color, Modifier};
    use ratatui::Terminal;
    use std::path::PathBuf;
    use std::time::Duration;
    use view_core::model::Quit;

    /// A view under test: the model, a `TestBackend` terminal and a scratch directory.
    /// `@D` in the view source is replaced by that directory.
    struct T {
        m: Model,
        ui: Ui,
        term: Terminal<TestBackend>,
        dir: PathBuf,
    }

    impl T {
        fn new(name: &str, w: u16, h: u16, files: &[(&str, &str)], src: &str) -> T {
            let dir = std::env::temp_dir().join(format!("vw-test-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            for (f, content) in files {
                std::fs::create_dir_all(dir.join(f).parent().unwrap()).unwrap();
                std::fs::write(dir.join(f), content).unwrap();
            }
            let src = src.replace("@D", dir.to_str().unwrap());
            let (view, diags) = view_core::load(&src);
            assert!(!diags.iter().any(|d| !d.warn), "{diags:?}");
            let mut m = Model::new(view);
            m.start(Instant::now());
            let mut t = T { m, ui: Ui::default(), term: Terminal::new(TestBackend::new(w, h)).unwrap(), dir };
            t.settle();
            t
        }

        /// Run the model until every source has run and no action is in flight.
        fn settle(&mut self) {
            let end = Instant::now() + Duration::from_secs(20);
            loop {
                self.m.tick(Instant::now());
                // The streams of these tests are finite: wait for their end too.
                let streaming = self.m.w.iter().any(|w| w.src.as_ref().is_some_and(|s| s.running));
                if self.m.settled() && !self.m.busy() && !streaming {
                    return;
                }
                assert!(Instant::now() < end, "the view did not settle");
                std::thread::sleep(Duration::from_millis(2));
            }
        }

        fn draw(&mut self) -> Vec<String> {
            let (m, ui) = (&mut self.m, &mut self.ui);
            self.term.draw(|f| draw(f, m, ui, Instant::now())).unwrap();
            let b = self.term.backend().buffer();
            (0..b.area.height)
                .map(|y| {
                    (0..b.area.width).map(|x| b[(x, y)].symbol()).collect::<String>().trim_end().to_string()
                })
                .collect()
        }

        /// Send keys (one event each), settle, draw.
        fn keys(&mut self, evs: &[Event]) -> Vec<String> {
            for e in evs {
                self.draw(); // page sizes and hit boxes come from the last frame
                self.m.handle(*e, Instant::now());
            }
            self.settle();
            self.draw()
        }

        fn typed(&mut self, s: &str) -> Vec<String> {
            let evs: Vec<Event> = s.chars().map(Event::ch).collect();
            self.keys(&evs)
        }

        fn read(&self, f: &str) -> String {
            std::fs::read_to_string(self.dir.join(f)).unwrap_or_default()
        }
    }

    impl Drop for T {
        fn drop(&mut self) {
            self.m.stop();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    const TAB: Event = Event::Key { key: Key::Tab, ctrl: false, shift: false };
    const ENTER: Event = Event::Key { key: Key::Enter, ctrl: false, shift: false };
    const ESC: Event = Event::Key { key: Key::Esc, ctrl: false, shift: false };

    fn find(lines: &[String], needle: &str) -> usize {
        lines
            .iter()
            .position(|l| l.contains(needle))
            .unwrap_or_else(|| panic!("no line with {needle:?} in:\n{}", lines.join("\n")))
    }

    /// The lines without the sides of the frame, for a view that has one.
    fn inside(lines: &[String]) -> Vec<String> {
        lines
            .iter()
            .map(|l| {
                let body = l.strip_prefix("│ ").or(l.strip_prefix("├─")).unwrap_or(l);
                let body = body.strip_suffix('│').or(body.strip_suffix("─┤")).unwrap_or(body);
                body.trim_end().to_string()
            })
            .collect()
    }

    fn has(lines: &[String], needle: &str) -> bool {
        lines.iter().any(|l| l.contains(needle))
    }

    #[test]
    fn layout_stacks_in_file_order_buttons_share_a_row_flex_splits_equally() {
        let mut t = T::new(
            "layout",
            80,
            24,
            &[("f", "a\nb\nc\n")],
            "view \"Layout\"\ntext \"A static line\"\ntable t \"Files\" <- cat @D/f | cols name\nbutton \"One\" -> true\nbutton \"Two\" -> true\nlist l \"Again\" <- cat @D/f\n",
        );
        let s = t.draw();
        assert_eq!(s.len(), 24);
        // One frame: the title on its first line with the age of the focused widget, a line
        // of it over each table and list, the keys at its end. Each widget is as high as
        // what it holds, and the frame closes under the last one.
        assert!(s[0].starts_with("┌ Layout ────") && s[0].ends_with("──── t: 0s ago ┐"), "{}", s[0]);
        assert_eq!(s[1], format!("│   A static line{}│", " ".repeat(62)));
        assert!(s[2].starts_with("├─█ Files 3 rows ────") && s[2].ends_with("────┤"), "{}", s[2]);
        let i = inside(&s);
        assert_eq!(i[3..7], ["  name", "█ a", "  b", "  c"]);
        assert_eq!(s[7], format!("├{}┤", "─".repeat(78)));
        assert_eq!(i[8], "  [ One ]  [ Two ]");
        assert!(s[9].starts_with("├── Again 3 rows ────"), "{}", s[9]);
        assert_eq!(i[10..13], ["> a", "  b", "  c"]);
        assert_eq!(s[13], s[7]);
        assert!(s[14].ends_with("j/k move  / filter  Tab next  r refresh  ? help  q quit │"), "{}", s[14]);
        assert_eq!(s[15], format!("└{}┘", "─".repeat(78)));
        assert!(s[16..].iter().all(|l| l.is_empty()), "{}", s.join("\n"));
        // Focus moves to the first button: the mark, and the line over the table changes.
        // The row the table keeps selected has the other mark now.
        let s = t.keys(&[TAB]);
        assert_eq!(inside(&s)[8], "  █ One    [ Two ]");
        assert!(s[2].starts_with("├── Files 3 rows ────"), "{}", s[2]);
        assert_eq!(inside(&s)[4], "> a");
        assert!(s[14].ends_with("Enter run  Tab next  r refresh  ? help  q quit │"), "{}", s[14]);
    }

    #[test]
    fn the_rows_of_the_screen_are_shared_by_what_needs_them() {
        assert_eq!(share(&[100, 100], 20), [10, 10]);
        assert_eq!(share(&[100, 100, 100], 20), [7, 7, 6]);
        // What one does not need is the others'.
        assert_eq!(share(&[100, 4, 100], 20), [8, 4, 8]);
        assert_eq!(share(&[2, 5, 9], 20), [2, 5, 9]);
        // Never under the minimum, unless less is needed; the view scrolls then.
        assert_eq!(share(&[100, 2, 100], 6), [3, 2, 3]);
        assert_eq!(share(&[], 6), [0usize; 0]);
        // On a screen: two long lists, nothing cut off below them.
        let many: String = (0..100).map(|n| format!("row{n}\n")).collect();
        let src = "view \"S\"\nlist a <- cat @D/f\nlist b <- cat @D/f\nbutton \"Go\" -> true\n";
        let s = T::new("shared", 80, 24, &[("f", &many)], src).draw();
        let at = (find(&s, "█ a 100 rows"), find(&s, "─ b 100 rows"), find(&s, "[ Go ]"), find(&s, "└"));
        assert_eq!(at, (1, 10, 20, 23), "{}", s.join("\n"));
    }

    #[test]
    fn a_state_has_its_word_and_a_mark_and_what_is_wrong_stands_out() {
        let rows = " acpid  [  started  ]\n crond  [  crashed  ]\n swap   [  stopped  ]\n udev   [  starting  ]\n";
        let src = "view \"V\"\ntable t <- cat @D/f | sep ws | cols name,state\nbutton \"B\" -> true\n";
        let mut t = T::new("states", 80, 20, &[("f", rows)], src);
        let i = inside(&t.draw());
        assert_eq!(i[2..7], ["  name     state", "█ acpid  · started", "  crond  █ crashed", "  swap     stopped", "  udev   █ starting"]);
        let cell = |t: &T, x: u16, y: u16| t.term.backend().buffer()[(x, y)].clone();
        // The mark has the colour, the word has none; the word of what failed is bold.
        assert_eq!([4, 6].map(|y| cell(&t, 11, y).fg), [Color::LightRed, Color::LightYellow]);
        for y in 3..7 {
            assert_eq!(cell(&t, 13, y).fg, Color::Reset);
        }
        assert!(cell(&t, 13, 4).modifier.contains(Modifier::BOLD) && !cell(&t, 13, 6).modifier.contains(Modifier::BOLD));
        // The selected row is in one style, the mark of what is wrong apart.
        t.keys(&[Event::ch('j')]);
        assert_eq!((cell(&t, 11, 3).fg, cell(&t, 11, 4).fg), (Color::LightGreen, Color::LightRed));
        assert!([5, 13, 60].iter().all(|&x| cell(&t, x, 4).modifier == Modifier::REVERSED));
        // Without colours the same words and marks, and no colour on any cell.
        t.ui = Ui::new(Theme::new(false, false));
        let i = inside(&t.draw());
        assert_eq!(i[3..5], ["  acpid  · started", "█ crond  █ crashed"]);
        assert!(t.term.backend().buffer().content().iter().all(|c| c.fg == Color::Reset && c.bg == Color::Reset));
    }

    #[test]
    fn every_glyph_is_one_the_console_fonts_have() {
        let src = concat!(
            "view \"G\"\ntext \"line\"\ntable t <- cat @D/f | cols name\nchart c <- cat @D/n\nchart d <- cat @D/one\n",
            "slider v 0 9 -> true\nbutton \"B\" -> true confirm\n"
        );
        for (w, h) in [(40, 10), (80, 40)] {
            let mut t = T::new(&format!("glyphs{w}"), w, h, &[("f", "started\nfailed\n"), ("n", "1\n9\n4\n"), ("one", "7\n")], src);
            let mut seen = t.draw().concat();
            seen += &t.typed("?").concat();
            seen += &t.keys(&[ESC, TAB, TAB, ENTER]).concat();
            assert!(seen.contains("Confirm: B"));
            let other: String = seen.chars().filter(|c| !c.is_ascii() && !look::GLYPHS.contains(*c)).collect();
            assert_eq!(other, "", "{w}x{h}");
        }
    }

    #[test]
    fn a_chart_of_small_numbers_is_told_from_one_of_zeros() {
        // The load of an idle machine: a line at the bottom of 0 to 1, whatever it does
        // between 0.01 and 0.02, and the number in the heading.
        let chart = |name: &str, label: &str, values: &str| {
            let src = format!("view \"C\"\nchart m \"{label}\" <- cat @D/n\n");
            let s = inside(&T::new(name, 80, 24, &[("n", values)], &src).draw());
            s[1..1 + CHART_ROWS.min(s.len() - 1)].to_vec()
        };
        for (name, values, head) in [
            ("load1", "0.01\n0.01\n0.01\n", "─ Load 0.01  last 3 values ──"),
            ("load2", "0.02\n0.02\n0.02\n", "─ Load 0.02  last 3 values ──"),
            ("load3", "0.02\n0.03\n0.01\n", "─ Load 0.01  last 3 values ──"),
            ("load0", "0\n0\n0\n", "─ Load 0  last 3 values ──"),
        ] {
            let s = chart(name, "Load", values);
            assert!(s[0].starts_with(head), "{}", s.join("\n"));
            assert!(s[1].starts_with("  1 ┤") && s[7] == format!("  0 ┤{}", "─".repeat(71)), "{}", s.join("\n"));
        }
        // One value: the same scale, as a bar. 0.001 is not 0, in the heading.
        for (name, values, head) in [("one", "0.001\n", "─ Load 0.001 ──"), ("none", "0\n", "─ Load 0 ──")] {
            let s = chart(name, "Load", values);
            assert!(s[0].starts_with(head) && s[1].starts_with("  0 ─") && s[1].ends_with("─ 1"), "{}", s.join("\n"));
        }
        // With a unit the scale is the values', and its ends are told apart.
        let s = chart("percent", "Load, %", "0.01\n0.01\n");
        assert!(s[0].starts_with("─ Load 0.01 %") && s[1].contains(" % ┤") && s[7].starts_with("  0.0095 % ┤"), "{}", s.join("\n"));
        // An axis of a load over 1 goes on from there without a step, and none crosses 0.
        assert_eq!(range(&[0.5, 0.5], ""), (0.0, 1.0));
        assert_eq!(range(&[0.9, 1.1], ""), (0.5, 1.5));
        assert_eq!(range(&[-0.01, -0.01], ""), (-1.0, 0.0));
        assert_eq!(range(&[20.0, 80.0], ""), (20.0, 80.0));
        for (v, most, u, want) in [
            (0.001, 0.001, "", "0.001"),
            (-0.001, 0.001, "ms", "-0.001 ms"),
            (0.00001, 0.00001, "", "1e-5"),
            (0.0, 0.00001, "", "0"),
            (100.0, 14e9, "B", "100 B"),
            (3.0, 20000.0, "", "3"),
        ] {
            assert_eq!(Scale::of(most, u).label(v), want, "{v} {u}");
        }
        // What the two rules promise, over many values and units.
        for u in ["", "%", "ms", "B", "kB", "MB/s"] {
            for n in -120..130 {
                for part in [0.0, 0.03, 0.099, 0.2, 0.999] {
                    let v = 1.23 * 10f64.powf(f64::from(n) / 11.0);
                    for vals in [[v * (1.0 - part), v], [-v, v * (part - 1.0)]] {
                        let (lo, hi) = range(&vals, u);
                        let scale = Scale::of(lo.abs().max(hi.abs()), u);
                        let (a, b) = scale.ends(lo, hi);
                        assert_ne!(a, b, "{lo} {hi} {u}");
                        assert!(width(&a).max(width(&b)) <= 13, "{a:?} {b:?}");
                        let zero = |s: &str| !s.contains(|c: char| ('1'..='9').contains(&c));
                        assert!([(lo, &a), (hi, &b)].iter().all(|(v, s)| zero(s) == (*v == 0.0)), "{lo} {hi}: {a:?} {b:?}");
                        assert!(vals.iter().all(|&v| !zero(&Scale::of(v, u).label(v))), "{vals:?} {u}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_chart_is_written_in_numbers_a_person_reads() {
        for (label, want) in [
            ("Memory available, kB", ("Memory available", "kB")),
            ("Load (%)", ("Load", "%")),
            ("CPU, all", ("CPU, all", "")),
            ("Load", ("Load", "")),
        ] {
            assert_eq!(unit(label), want);
        }
        for (v, u, want) in [
            (14043680.0, "kB", "13.4 GiB"),
            (900.0, "kB", "900 KiB"),
            (1536.0, "B/s", "1.5 KiB/s"),
            (62.0, "%", "62 %"),
            (0.42, "", "0.42"),
            (3.0, "", "3"),
            (1234.0, "", "1234"),
            (14043680.0, "", "14M"),
            (25000.0, "ms", "25k ms"),
            (2500.0, "MB", "2.5 GB"),
            (0.0, "kB", "0 KiB"),
            (-3.0, "C", "-3 C"),
        ] {
            assert_eq!(Scale::of(v, u).label(v), want, "{v} {u}");
        }
        // The range: the values', but never less than a tenth of the greatest.
        assert_eq!(range(&[20.0, 80.0], "%"), (20.0, 80.0));
        assert_eq!(range(&[100.0, 100.0], "%"), (95.0, 105.0));
        assert_eq!(range(&[0.0, 0.0], "%"), (0.0, 1.0));
        let (lo, hi) = range(&[98.0, 100.0], "");
        assert!((hi - lo - 10.0).abs() < 1e-9 && lo > 93.0 && hi < 105.0);
        let chart = |name: &str, values: &str| {
            let src = "view \"C\"\nchart m \"Memory available, kB\" <- cat @D/n\n";
            let s = inside(&T::new(name, 80, 24, &[("n", values)], src).draw());
            s[1..1 + CHART_ROWS.min(s.len() - 1)].to_vec()
        };
        // A constant value: a flat line in the middle.
        let s = chart("flat", "14043680\n14043680\n14043680\n");
        assert!(s[0].starts_with("─ Memory available 13.4 GiB  last 3 values ───"), "{}", s.join("\n"));
        assert!(s[1].starts_with("  14.1 GiB ┤") && s[7].starts_with("  12.7 GiB ┤"), "{}", s.join("\n"));
        assert_eq!(s[4], format!("           │{}", "─".repeat(64)));
        assert!([2, 3, 5, 6].iter().all(|&n| s[n] == "           │"), "{}", s.join("\n"));
        // 2 % less: one row lower in seven, not at the bottom.
        let s = chart("small", "14043680\n13762806\n");
        let (from, to) = (find(&s, "┐"), find(&s, "└"));
        assert!(to - from <= 2 && from >= 3 && to <= 5, "{}", s.join("\n"));
    }

    #[test]
    fn command_output_is_sanitised_before_it_is_drawn() {
        // OSC 0 (title), a tab, a bidi override, CSI clear-screen, the C1 CSI, invalid UTF-8.
        let evil = r"\033]0;x\007\tb\n\342\200\256rtl\n\033[2J\033[H\n\302\233c1\n\377bad\n";
        let src = format!(
            "view \"T\x1b]0;t\x07\"\ntext one <- printf '{evil}'\ntable t <- printf '{evil}'\nbutton \"Go\" -> echo -- {{t.line!}} confirm\nlog l <- printf '{evil}'\nbutton \"Out\" -> printf '{evil}'\n"
        );
        let mut t = T::new("sanitise", 100, 30, &[], &src);
        let s = t.draw();
        assert!(s[0].starts_with("┌ T^[]0;t^G "), "{}", s[0]);
        let i = inside(&s);
        assert_eq!(i[1], "  ^[]0;x^G    b");
        for want in ["█ ^[]0;x^G    b", "  \u{fffd}rtl", "  ^[[2J^[[H", "  \u{fffd}c1", "  \u{fffd}bad"] {
            assert!(i.iter().any(|l| l == want), "{want:?} not in\n{}", s.join("\n"));
        }
        // The log shows the same lines, and so do the confirm modal and the output overlay.
        assert!(i.iter().filter(|l| l.as_str() == "  ^[]0;x^G    b").count() >= 2, "{}", s.join("\n"));
        let m = t.keys(&[TAB, ENTER]);
        assert!(has(&m, r"echo -- '^[]0;x^G\tb'"), "{}", m.join("\n"));
        t.keys(&[ESC, TAB, TAB, ENTER]);
        let o = t.typed("o");
        assert!(
            has(&o, "Output: Out") && has(&o, "│^[]0;x^G    b") && has(&o, "│^[[2J^[[H"),
            "{}",
            o.join("\n")
        );
        // Whatever was drawn in any of these frames: no cell holds a control character
        // or a bidi override, so nothing can move the cursor or change the title.
        for frame in [&s, &m, &o] {
            for c in frame.iter().flat_map(|l| l.chars()) {
                assert!(
                    !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'),
                    "{c:?}"
                );
            }
        }
    }

    #[test]
    fn confirm_modal_prints_the_exact_argv_and_defaults_to_no() {
        let mut t = T::new(
            "confirm",
            120,
            24,
            &[("d/x; touch pwn", "")],
            "view \"C\"\ntable t <- ls -1 @D/d | cols name\nbutton \"Del\" -> rm -- @D/d/{t.name} confirm\n",
        );
        let file = t.dir.join("d/x; touch pwn");
        let argv = format!("rm -- '{}/d/x; touch pwn'", t.dir.display());
        let s = t.keys(&[TAB, ENTER]);
        assert!(has(&s, "Confirm: Del") && has(&s, "Run this command?"), "{}", s.join("\n"));
        assert!(has(&s, &format!("│ {argv} ")), "{}", s.join("\n"));
        assert!(has(&s, "█ No    [ Yes ]"), "{}", s.join("\n"));
        // The view is short: the question stands under it, the row it is about is in sight.
        let at = |what: &str| s.iter().position(|l| l.contains(what)).unwrap();
        assert!(at("> x; touch pwn ") < at("└──") && at("└──") < at("┌ Confirm"), "{}", s.join("\n"));
        // Enter with the default focus (No) cancels; so do n and Esc; other keys do nothing.
        for cancel in [ENTER, Event::ch('n'), ESC] {
            let s = t.keys(&[cancel]);
            assert!(
                !has(&s, "Confirm") && has(&s, "Del: not run: cancelled") && file.exists(),
                "{}",
                s.join("\n")
            );
            let s = t.keys(&[ENTER, Event::ch('x'), Event::ch('q')]);
            assert!(has(&s, "Confirm: Del") && t.m.quit.is_none() && file.exists(), "{}", s.join("\n"));
        }
        // Tab moves the focus to Yes; Enter then runs. The table refreshes after success.
        let s = t.keys(&[TAB]);
        assert!(has(&s, " [ No ]  █ Yes "), "{}", s.join("\n"));
        let s = t.keys(&[ENTER]);
        assert!(!file.exists() && has(&s, "Del: ok") && has(&s, "t 0 rows"), "{}", s.join("\n"));
        // One argv element, no shell: the `; touch pwn` part ran nowhere.
        assert_eq!(std::fs::read_dir(t.dir.join("d")).unwrap().count(), 0);
        assert!(!t.dir.join("pwn").exists() && !std::path::Path::new("pwn").exists());
        // Nothing selected any more: the action is refused, not run with a hole in it.
        let s = t.keys(&[ENTER]);
        assert!(has(&s, "Del: not run: no value for {t.name}"), "{}", s.join("\n"));
    }

    #[test]
    fn an_imported_view_asks_before_every_action() {
        assert!(view_core::imported(
            "# a comment\n#! from https://example.org/x.view sha256=00\nview \"I\"\n"
        ));
        assert!(!view_core::imported("view \"I\"\n#! from https://example.org/x.view\n"));
        let mut t = T::new("imported", 80, 12, &[], "view \"I\"\nbutton \"Mark\" -> touch @D/marked\n");
        t.m.confirm_all = true;
        let s = t.keys(&[ENTER]);
        assert!(
            has(&s, "Confirm: Mark") && has(&s, &format!("touch {}/marked", t.dir.display())),
            "{}",
            s.join("\n")
        );
        assert!(!t.dir.join("marked").exists());
        t.typed("y");
        assert!(t.dir.join("marked").exists());
    }

    #[test]
    fn a_root_action_of_which_the_broker_does_not_say_whether_it_ran() {
        let mut t = T::new("unknown", 80, 14, &[], "view \"M\"\nbutton \"Mark\" -> touch @D/marked  root\n");
        t.m.broker = t.dir.join("priv.sock");
        let l = std::os::unix::net::UnixListener::bind(&t.m.broker).unwrap();
        // It takes the request, says that it asks, and is gone.
        let gone = std::thread::spawn(move || {
            use std::io::{Read, Write};
            let (mut c, _) = l.accept().unwrap();
            let mut len = [0; 4];
            c.read_exact(&mut len).unwrap();
            c.read_exact(&mut vec![0; u32::from_be_bytes(len) as usize]).unwrap();
            c.write_all(b"m\0\0\0\x07waiting").unwrap();
        });
        let s = t.keys(&[ENTER, Event::ch('y')]);
        gone.join().unwrap();
        assert!(has(&s, "Mark: not known whether it ran: look before you do it again") && !has(&s, "not run") && !has(&s, "o: output"), "{}", s.join("\n"));
    }

    #[test]
    fn a_root_action_goes_to_the_broker_and_nowhere_else() {
        let src = "view \"R\"\nbutton \"Mark\" -> touch @D/marked root\n";
        let mut t = T::new("root", 80, 14, &[], src);
        t.m.broker = t.dir.join("priv.sock");
        let s = t.keys(&[ENTER]);
        assert!(has(&s, "Confirm: Mark") && has(&s, "Run this command as root?"), "{}", s.join("\n"));
        let s = t.typed("y");
        assert!(has(&s, "Mark: not run: no broker") && !has(&s, "o: output"), "{}", s.join("\n"));
        // An imported view is not even asked about (D07.11).
        t.m.confirm_all = true;
        let s = t.keys(&[ENTER]);
        assert!(!has(&s, "Confirm") && has(&s, "Mark: not run: an imported view gets nothing as root"), "{}", s.join("\n"));
        assert!(!t.dir.join("marked").exists());
    }

    #[test]
    fn y_runs_a_confirmed_action() {
        let mut t = T::new(
            "yes",
            100,
            20,
            &[("d/alpha", ""), ("d/beta", "")],
            "view \"Y\"\ntable t <- ls -1 @D/d | cols name every 60s\nbutton \"Del\" -> rm -- @D/d/{t.name} confirm\n",
        );
        let s = t.keys(&[TAB, ENTER, Event::ch('y')]);
        assert!(!t.dir.join("d/alpha").exists() && t.dir.join("d/beta").exists());
        // `every 60s` is far away: the row is gone because every source refreshes after success.
        assert!(
            has(&s, "│ > beta ") && !has(&s, "alpha") && has(&s, "t 1 rows") && has(&s, "Del: ok"),
            "{}",
            s.join("\n")
        );
    }

    #[test]
    fn a_failed_refresh_keeps_the_old_rows_dimmed_with_a_stale_header() {
        let mut t = T::new(
            "stale",
            80,
            12,
            &[],
            "view \"S\"\ntable t <- sh -c 'test -e @D/gate && {{ echo boom >&2; exit 3; }}; echo a; echo b' | cols name\n",
        );
        let s = t.draw();
        assert_eq!(s[3..5], ["█ a", "  b"]);
        assert!(!has(&s, "stale"));
        std::fs::write(t.dir.join("gate"), "").unwrap();
        let s = t.typed("r");
        assert!(s[1].starts_with("█ t 2 rows █ stale (exit 3, 0s ago): boom ────"), "{}", s[1]);
        assert_eq!(s[3..5], ["█ a", "  b"]);
        let b = t.term.backend().buffer();
        // The selected row keeps its one style; the header says it in words and with a mark.
        assert!(!b[(2, 3)].modifier.contains(Modifier::DIM) && b[(2, 4)].modifier.contains(Modifier::DIM));
        assert_eq!((b[(11, 1)].symbol(), b[(11, 1)].fg), (MARK, Color::LightRed));
        // The view keeps running; the next good refresh clears it.
        std::fs::remove_file(t.dir.join("gate")).unwrap();
        let s = t.typed("r");
        assert!(s[1].starts_with("█ t 2 rows ────"), "{}", s[1]);
        assert!(!t.term.backend().buffer()[(2, 4)].modifier.contains(Modifier::DIM));
    }

    #[test]
    fn below_40x10_it_says_so_and_keeps_running() {
        for (w, h, small) in [(39, 10, true), (40, 9, true), (40, 10, false)] {
            let mut t = T::new(
                &format!("small{w}x{h}"),
                w,
                h,
                &[("f", "a\n")],
                "view \"Small\"\ntable t <- cat @D/f\n",
            );
            let s = t.draw();
            assert_eq!(s[0] == "terminal too small", small, "{w}x{h}: {}", s.join("\n"));
            assert_eq!(has(&s, "█ a"), !small);
            // Keys still work at any size.
            t.typed("q");
            assert_eq!(t.m.quit, Some(Quit::Normal));
        }
    }

    /// Several rows of `df` are called tmpfs: a refresh does not put the selection on another one,
    /// or an action would be about a row nobody chose.
    #[test]
    fn selection_stays_on_its_row_among_rows_with_the_same_key() {
        let src = "view \"K\"\ntable t <- cat @D/f | sep ws | cols dev,used,mnt\nbutton \"Off\" -> echo off {t.mnt} confirm\n";
        let mut t = T::new("samekey", 80, 16, &[("f", "tmpfs 0 /run\ntmpfs 5 /tmp\ntmpfs 0 /srv\n")], src);
        t.typed("j");
        for f in ["tmpfs 0 /run\ntmpfs 6 /tmp\ntmpfs 0 /srv\n", "new 1 /mnt\ntmpfs 0 /run\ntmpfs 0 /srv\ntmpfs 7 /tmp\n"] {
            std::fs::write(t.dir.join("f"), f).unwrap();
            let s = t.typed("r");
            assert!(s.iter().any(|l| l.contains("█ tmpfs") && l.contains(" /tmp")), "{}", s.join("\n"));
        }
        assert!(has(&t.keys(&[Event::key(Key::Tab), ENTER]), "echo off /tmp"));
        // Rows that are the same in every column: it does not move among them either.
        std::fs::write(t.dir.join("f"), "x 1 /a\nx 1 /a\nx 1 /a\n").unwrap();
        let s = inside(&t.keys(&[ESC, Event::key(Key::BackTab), Event::ch('r'), Event::ch('g'), Event::ch('j'), Event::ch('r')]));
        assert!(s[4].starts_with("█ x"), "{}", s.join("\n"));
    }

    #[test]
    fn selection_follows_the_row_key_and_filter_narrows_rows() {
        let mut t = T::new(
            "select",
            80,
            16,
            &[("f", "a\nb\nc\nd\n")],
            "view \"K\"\ntable t <- cat @D/f | cols name\n",
        );
        let s = inside(&t.typed("jj"));
        assert_eq!(s[5], "█ c");
        // The rows change under the selection: it stays on `c`, now the first row.
        std::fs::write(t.dir.join("f"), "c\na\nzeta\n").unwrap();
        let s = inside(&t.typed("r"));
        assert_eq!(s[3..6], ["█ c", "  a", "  zeta"]);
        let s = inside(&t.typed("G"));
        assert_eq!(s[5], "█ zeta");
        let s = inside(&t.typed("g"));
        assert_eq!(s[3], "█ c");
        let s = inside(&t.keys(&[Event::key(Key::Down), Event::key(Key::Up), Event::key(Key::PageDown)]));
        assert_eq!(s[5], "█ zeta");
        // `/` filters by substring; `q` is text there, not quit; Esc clears.
        let s = inside(&t.typed("/q"));
        assert!(s[1].starts_with("█ t 0/3 rows  /q_ "), "{}", s[1]);
        assert!(t.m.quit.is_none());
        let s = inside(&t.keys(&[Event::key(Key::Backspace), Event::ch('E'), Event::ch('t')]));
        assert!(s[1].starts_with("█ t 1/3 rows  /Et_ "), "{}", s[1]);
        assert_eq!(s[3..5], ["█ zeta", ""]);
        let s = inside(&t.keys(&[ENTER]));
        assert!(s[1].starts_with("█ t 1/3 rows  /Et ─"), "{}", s[1]);
        let s = inside(&t.keys(&[ESC]));
        assert!(s[1].starts_with("█ t 3 rows ─"), "{}", s[1]);
        assert!(t.m.quit.is_none());
        assert_eq!(s[3..6], ["  c", "  a", "█ zeta"]);
    }

    #[test]
    fn a_value_starting_with_a_dash_is_not_run() {
        let mut t = T::new(
            "f6",
            100,
            12,
            &[("f", "-rf\n")],
            "view \"F6\"\ntable t <- cat @D/f | cols name\nbutton \"Run\" -> touch @D/ran {t.name}\nbutton \"Raw\" -> sh -c 'echo \"$2\" > @D/raw' sh -- {t.name!}\n",
        );
        let s = t.keys(&[TAB, ENTER]);
        assert!(has(&s, "Run: not run: value of {t.name} starts with '-'"), "{}", s.join("\n"));
        assert!(!t.dir.join("ran").exists());
        // The raw form after a literal `--` passes the value on as it is.
        let s = t.keys(&[TAB, ENTER]);
        assert!(has(&s, "Raw: ok"), "{}", s.join("\n"));
        assert_eq!(t.read("raw"), "-rf\n");
    }

    #[test]
    fn toggle_slider_form_log_and_chart() {
        let mut t = T::new(
            "widgets",
            90,
            24,
            &[("flag", "off\n"), ("n", "3\n")],
            concat!(
                "view \"W\"\n",
                "toggle f \"Flag\" <- cat @D/flag -> sh -c 'echo \"$1\" > @D/flag' sh {f}\n",
                "slider v \"Vol\" 0 50 -> sh -c 'echo \"$1\" > @D/vol' sh {v}\n",
                "form note \"Note\" -> sh -c 'echo \"$1\" >> @D/notes' sh {msg}\n",
                "  field msg \"Message\"\n",
                "log l \"Log\" <- sh -c 'for i in 1 2 3; do echo line$i; done'\n",
                "chart c \"Load\" <- cat @D/n\n",
            ),
        );
        let s = inside(&t.draw());
        assert_eq!(s[1], "█ [ ] Flag");
        assert_eq!(s[2], "  Vol ──────────────────── 0  (0..50)");
        assert_eq!(s[3..5], ["  Note:", "    Message:"]);
        let log = find(&s, "─ Log ended (ok) ────");
        assert_eq!(s[log + 1..log + 4], ["  line1", "  line2", "  line3"]);
        let chart = find(&s, "─ Load 3 ────");
        // One value: a bar, as wide as the view, on a scale with both its ends.
        let (on, off) = (s[chart + 1].matches('█').count(), s[chart + 1].matches('─').count());
        assert_eq!((s[chart + 1].as_str(), on, on + off), (format!("  0 {}{} 5", "█".repeat(on), "─".repeat(off)).as_str(), 48, 80));
        // Space flips the toggle: the action gets the new state, the source reads it back.
        let s = inside(&t.typed(" "));
        assert_eq!((t.read("flag").as_str(), s[1].as_str()), ("on\n", "█ [x] Flag"));
        // The slider moves by 1, with Shift by 10, and stops at its ends.
        let right = |shift| Event::Key { key: Key::Right, ctrl: false, shift };
        let s = inside(&t.keys(&[TAB, Event::ch('l'), right(false), right(true)]));
        assert_eq!(
            (t.read("vol").as_str(), s[2].as_str()),
            ("12\n", "█ Vol ████──────────────── 12  (0..50)")
        );
        let s = inside(&t.keys(&[Event::ch('L'), Event::ch('L'), Event::ch('L'), Event::ch('L'), Event::ch('L')]));
        assert_eq!(t.read("vol"), "50\n");
        assert!(s[2].ends_with("50  (0..50)"), "{}", s[2]);
        t.keys(&[Event::ch('h'), Event::Key { key: Key::Left, ctrl: false, shift: true }]);
        assert_eq!(t.read("vol"), "39\n");
        // A field takes text (`q`, `r`, `?` included); Ctrl-u clears; Enter submits the form.
        let s = inside(&t.keys(&[TAB]));
        assert_eq!(s[4], "█   Message: _");
        let s = inside(&t.typed("oops"));
        assert_eq!(s[4], "█   Message: oops_");
        t.keys(&[Event::ctrl('u')]);
        let s = inside(&t.typed("q r? x"));
        assert_eq!(s[4], "█   Message: q r? x_");
        assert!(t.m.quit.is_none() && t.m.modal == Modal::None);
        let s = inside(&t.keys(&[Event::key(Key::Backspace), Event::key(Key::Backspace), ENTER]));
        assert_eq!(t.read("notes"), "q r?\n");
        assert!(has(&s, "Note: ok") && s[4] == "█   Message: _", "{}", s.join("\n"));
        // Esc does not quit from a field; Ctrl-c does, anywhere.
        t.keys(&[ESC]);
        assert!(t.m.quit.is_none());
        // A chart accumulates one value per refresh (every action above refreshed it): from
        // the second on it is a line over time, the last value at its right end.
        std::fs::write(t.dir.join("n"), "6\n").unwrap();
        let s = inside(&t.keys(&[TAB, Event::ch('r')]));
        let chart = find(&s, "─ Load 6  last ");
        let plot = &s[chart + 1..chart + CHART_ROWS];
        assert!(plot[0].starts_with("  6 ┤") && plot[0].contains('┌') && plot[0].ends_with("─────"), "{}", s.join("\n"));
        assert!(plot[6].starts_with("  3 ┤─────") && plot[6].ends_with('┘'), "{}", s.join("\n"));
        assert!(plot[1..6].iter().all(|l| l.starts_with("    │") && l.ends_with('│')), "{}", s.join("\n"));
        // The stream ran again with the refresh and shows its new output only.
        assert_eq!(s[log + 1..log + 4], ["  line1", "  line2", "  line3"]);
        assert!(s[log + 4].starts_with("─ Load"), "{}", s.join("\n"));
        t.keys(&[Event::ctrl('c')]);
        assert_eq!(t.m.quit, Some(Quit::Interrupted));
    }

    #[test]
    fn action_results_in_the_status_bar_and_the_output_overlay() {
        let mut t = T::new(
            "results",
            100,
            16,
            &[],
            concat!(
                "view \"R\"\n",
                "button \"Ok\" -> true\n",
                "button \"Seven\" -> sh -c 'echo to-out; echo to-err >&2; exit 7'\n",
                "button \"Missing\" -> /nonexistent/vw-test-cmd\n",
                "button \"Killed\" -> sh -c 'kill -9 $$'\n",
            ),
        );
        let s = t.keys(&[ENTER]);
        assert!(s[3].starts_with("│   Ok: ok  (o: output)"), "{}", s[3]);
        let s = t.keys(&[TAB, ENTER]);
        assert!(s[3].starts_with("│   Seven: exit 7  (o: output)"), "{}", s[3]);
        let o = t.typed("o");
        assert!(has(&o, "Output: Seven") && has(&o, "│to-out") && has(&o, "│to-err"), "{}", o.join("\n"));
        let s = t.keys(&[ESC, TAB, ENTER]);
        assert!(s[3].starts_with("│   Missing: not found"), "{}", s[3]);
        let s = t.keys(&[TAB, ENTER]);
        assert!(s[3].starts_with("│   Killed: killed by SIGKILL"), "{}", s[3]);
        // An action exit code is shown, never returned: the view is still open.
        assert!(t.m.quit.is_none());
    }

    #[test]
    fn help_overlay_and_quit_keys() {
        let mk = || T::new("quit", 90, 20, &[("f", "a\n")], "view \"Q\"\nlist l <- cat @D/f\n");
        let mut t = mk();
        let s = t.typed("?");
        assert!(has(&s, " Keys ") && has(&s, "Ctrl-c") && has(&s, "quit anywhere"), "{}", s.join("\n"));
        // Any key closes the help, and is not acted on.
        let s = t.typed("q");
        assert!(!has(&s, " Keys ") && t.m.quit.is_none());
        t.typed("q");
        assert_eq!(t.m.quit, Some(Quit::Normal));
        let mut t = mk();
        t.keys(&[ESC]);
        assert_eq!(t.m.quit, Some(Quit::Normal));
        let mut t = mk();
        t.keys(&[Event::ch('?'), Event::ctrl('c')]);
        assert_eq!(t.m.quit, Some(Quit::Interrupted));
    }

    #[test]
    fn the_scroll_region_follows_the_focus() {
        let mut src = String::from("view \"Long\"\nbutton \"Top\" -> true\n");
        for i in 0..30 {
            src.push_str(&format!("text \"line {i}\"\n"));
        }
        src.push_str("button \"Bottom\" -> true\n");
        let mut t = T::new("scroll", 60, 12, &[], &src);
        let s = t.draw();
        assert!(s[1] == "█ Top" && s[2] == "line 0" && !has(&s, "Bottom"), "{}", s.join("\n"));
        let s = t.keys(&[TAB]);
        assert!(s[10] == "█ Bottom" && s[9] == "line 29" && !has(&s, "Top"), "{}", s.join("\n"));
        let s = t.keys(&[Event::key(Key::BackTab)]);
        assert_eq!(s[1], "█ Top");
        // Ctrl-n / Ctrl-p cycle like Tab / Shift-Tab.
        let s = t.keys(&[Event::ctrl('n')]);
        assert_eq!(s[10], "█ Bottom");
        let s = t.keys(&[Event::ctrl('p')]);
        assert_eq!(s[1], "█ Top");
    }

    #[test]
    fn mouse_click_selects_a_row_and_presses_a_button() {
        let mut t = T::new(
            "mouse",
            80,
            14,
            &[("f", "a\nb\nc\n")],
            "view \"M\"\nbutton \"Mark\" -> touch @D/marked\ntable t <- cat @D/f | cols name\n",
        );
        let s = t.draw();
        assert_eq!(s[1], "█ Mark");
        let row_c = find(&s, "  c") as u16;
        let mouse = |kind, column, row| {
            ct::Event::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE })
        };
        let ev = translate(&mouse(MouseEventKind::Down(MouseButton::Left), 3, row_c), &t.ui).unwrap();
        assert_eq!(ev, Event::Click { widget: 1, row: Some(2) });
        let s = t.keys(&[ev]);
        assert_eq!(s[row_c as usize], "█ c");
        assert_eq!(t.m.focus, Some(1));
        let ev = translate(&mouse(MouseEventKind::ScrollUp, 3, row_c), &t.ui).unwrap();
        let s = t.keys(&[ev]);
        assert_eq!(s[row_c as usize - 2], "█ a");
        let ev = translate(&mouse(MouseEventKind::Down(MouseButton::Left), 4, 1), &t.ui).unwrap();
        t.keys(&[ev]);
        assert!(t.dir.join("marked").exists());
        // The title bar and the status bar are not widgets.
        assert!(translate(&mouse(MouseEventKind::Down(MouseButton::Left), 4, 0), &t.ui).is_none());
        assert!(translate(&mouse(MouseEventKind::Down(MouseButton::Left), 4, 13), &t.ui).is_none());
        // Keys: a release is ignored, Ctrl and Shift are carried.
        let mut k = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(translate(&ct::Event::Key(k), &t.ui), Some(Event::ctrl('c')));
        k.kind = KeyEventKind::Release;
        assert_eq!(translate(&ct::Event::Key(k), &t.ui), None);
    }

    #[test]
    fn a_source_with_a_placeholder_follows_the_selection() {
        let mut t = T::new(
            "detail",
            80,
            20,
            &[("d/one/x1", ""), ("d/two/y1", ""), ("d/two/y2", "")],
            "view \"D\"\nlist dirs <- ls -1 @D/d\nlist files <- ls -1 @D/d/{dirs}\n",
        );
        let s = t.draw();
        assert!(has(&s, "─ files 1 rows") && has(&s, "> x1"), "{}", s.join("\n"));
        let s = t.typed("j");
        assert!(
            has(&s, "─ files 2 rows") && has(&s, "> y1") && has(&s, "  y2") && !has(&s, "x1"),
            "{}",
            s.join("\n")
        );
    }
    /// The text inside the boxes on a frame, one entry per line, trimmed.
    fn boxed(lines: &[String]) -> Vec<String> {
        lines
            .iter()
            .filter_map(|l| {
                let (a, b) = (l.find('│')?, l.rfind('│')?);
                (a < b).then(|| l[a + '│'.len_utf8()..b].trim().to_string())
            })
            .collect()
    }

    /// The lines of the command a confirm modal shows on this frame.
    fn argv_lines(lines: &[String]) -> Vec<String> {
        let b = boxed(lines);
        let from = b.iter().position(|l| l == "Run this command?").expect("no confirm modal") + 1;
        let to = b.iter().position(|l| l.contains("[ No ]") || l.starts_with("█ No ")).expect("no buttons in the modal");
        b[from..to].iter().filter(|l| !l.is_empty() && !l.starts_with("(lines ")).cloned().collect()
    }

    fn no_blanks(s: &str) -> String {
        s.chars().filter(|c| !c.is_whitespace()).collect()
    }

    #[test]
    fn the_confirm_modal_is_drawn_whole_at_the_smallest_widths() {
        for w in [40u16, 41, 42, 39] {
            let mut t = T::new(
                &format!("narrow{w}"),
                w,
                12,
                &[("some file", "")],
                "view \"N\"\nbutton \"Del\" -> rm -- '@D/some file' confirm\n",
            );
            let argv = no_blanks(&format!("rm -- '{}/some file'", t.dir.display()));
            let s = t.keys(&[ENTER]);
            if w < MIN_W {
                // Too small to show anything: nothing was opened, nothing can run.
                assert_eq!(s[0], "terminal too small");
                t.typed("y");
                assert!(t.dir.join("some file").exists() && t.m.modal == Modal::None, "width {w}");
                continue;
            }
            assert!(has(&s, "Confirm: Del") && has(&s, "█ No "), "width {w}:\n{}", s.join("\n"));
            // The whole command is there, wrapped inside the box.
            assert_eq!(no_blanks(&argv_lines(&s).concat()), argv, "width {w}:\n{}", s.join("\n"));
            t.typed("y");
            assert!(!t.dir.join("some file").exists(), "width {w}");
        }
    }

    #[test]
    fn nothing_runs_while_the_view_is_too_small_to_show_it() {
        let mut t = T::new(
            "hidden",
            80,
            20,
            &[],
            "view \"H\"\nbutton \"Mark\" -> touch @D/marked confirm\nbutton \"Plain\" -> touch @D/plain\n",
        );
        let s = t.keys(&[ENTER]);
        assert!(has(&s, "Confirm: Mark"), "{}", s.join("\n"));
        // The terminal shrinks under the open confirmation: no key answers it unseen.
        for (w, h) in [(39, 20), (80, 9), (10, 3)] {
            t.term.backend_mut().resize(w, h);
            let s = t.draw();
            assert!(
                !s[0].is_empty() && "terminal too small".starts_with(s[0].as_str()),
                "{w}x{h}: {:?}",
                s[0]
            );
            assert!(!has(&s, "Confirm") && !has(&s, "touch"), "{w}x{h}:\n{}", s.join("\n"));
            for e in [Event::ch('y'), ENTER, TAB, ENTER, Event::ch('Y'), Event::ch(' '), Event::ch('q'), ESC]
            {
                t.keys(&[e]);
            }
            assert!(!t.dir.join("marked").exists() && !t.dir.join("plain").exists(), "{w}x{h}");
            assert!(matches!(t.m.modal, Modal::Confirm { yes: false, .. }), "{w}x{h}: {:?}", t.m.modal);
            assert!(t.m.quit.is_none());
        }
        // Back at a size that shows it: the same confirmation, answered in sight.
        t.term.backend_mut().resize(80, 20);
        let s = t.draw();
        assert!(has(&s, "Confirm: Mark") && has(&s, "█ No "), "{}", s.join("\n"));
        // A change of size that no frame has followed yet (the event loop marks it) is
        // the same: the key was typed at a screen that is no longer the one shown.
        t.m.obscured = true;
        t.m.handle(Event::ch('y'), Instant::now());
        t.settle();
        assert!(!t.dir.join("marked").exists() && matches!(t.m.modal, Modal::Confirm { .. }));
        t.typed("y");
        assert!(t.dir.join("marked").exists());
        // Without a modal a hidden button is not pressed either; q still quits.
        let s = t.keys(&[TAB]);
        assert!(has(&s, "█ Plain "), "{}", s.join("\n"));
        t.term.backend_mut().resize(39, 20);
        t.keys(&[ENTER]);
        assert!(!t.dir.join("plain").exists());
        t.typed("q");
        assert_eq!(t.m.quit, Some(Quit::Normal));
        // Ctrl-c quits at any size, an open confirmation included.
        let mut t =
            T::new("hidden2", 80, 20, &[], "view \"H\"\nbutton \"Mark\" -> touch @D/marked confirm\n");
        t.keys(&[ENTER]);
        t.term.backend_mut().resize(20, 5);
        t.keys(&[Event::ctrl('c')]);
        assert_eq!(t.m.quit, Some(Quit::Interrupted));
        assert!(!t.dir.join("marked").exists());
    }

    #[test]
    fn a_long_command_must_be_read_to_its_end_before_it_runs() {
        let long = format!("{}-THE-END", "0123456789".repeat(40));
        let src = format!("view \"L\"\nbutton \"Go\" -> sh -c 'echo \"$1\" > @D/out' sh {long} confirm\n");
        let mut t = T::new("long", 60, 12, &[], &src);
        let full = no_blanks(&format!("sh -c 'echo \"$1\" > {}/out' sh {long}", t.dir.display()));
        let s = t.keys(&[ENTER]);
        let mut lines = argv_lines(&s);
        assert!(has(&s, "Confirm: Go") && !has(&s, "THE-END"), "{}", s.join("\n"));
        assert!(full.starts_with(&no_blanks(&lines.concat())) && lines.len() >= 2, "{}", s.join("\n"));
        // Its end was never on screen: neither y nor Enter on Yes runs it.
        let s = t.typed("y");
        assert!(!t.dir.join("out").exists() && has(&s, "Confirm: Go"), "{}", s.join("\n"));
        let s = t.keys(&[TAB, ENTER]);
        assert!(!t.dir.join("out").exists() && has(&s, "Confirm: Go"), "{}", s.join("\n"));
        t.keys(&[TAB]);
        // Scrolling moves the window one line at a time, without a gap, down to the end.
        let window = lines.len();
        for _ in 0..40 {
            let s = t.typed("j");
            let now = argv_lines(&s);
            if now[..] == lines[lines.len() - window..] {
                break; // the end: the window no longer moves
            }
            assert_eq!(now[..window - 1], lines[lines.len() - window + 1..], "{}", s.join("\n"));
            lines.push(now[window - 1].clone());
        }
        assert_eq!(no_blanks(&lines.concat()), full);
        let s = t.draw();
        assert!(has(&s, "-THE-END"), "{}", s.join("\n"));
        // Scrolling back does not take the answer away again; k works.
        let s = t.typed("kk");
        assert!(!has(&s, "-THE-END"), "{}", s.join("\n"));
        // Another width wraps the command anew: what was read at the old one does not count.
        t.term.backend_mut().resize(50, 12);
        let s = t.typed("y");
        assert!(
            !t.dir.join("out").exists() && has(&s, "Confirm: Go") && has(&s, "(lines 1-5 of "),
            "{}",
            s.join("\n")
        );
        // PageDown reads on by whole pages, and stops at the end.
        for _ in 0..6 {
            t.keys(&[Event::key(Key::PageDown)]);
        }
        let s = t.draw();
        assert!(has(&s, "-THE-END") && has(&s, "y run  n/Esc cancel  j/k scroll"), "{}", s.join("\n"));
        t.typed("y");
        assert_eq!(t.read("out"), format!("{long}\n"));
    }

    #[test]
    fn a_confirmation_that_was_never_on_screen_cannot_be_answered() {
        let mut t = T::new("unseen", 80, 12, &[], "view \"U\"\nbutton \"Mark\" -> touch @D/marked confirm\n");
        // Enter and y arrive in one burst, before any frame has shown the modal.
        t.draw();
        let now = Instant::now();
        t.m.handle(ENTER, now);
        t.m.handle(Event::ch('y'), now);
        t.settle();
        assert!(!t.dir.join("marked").exists());
        let s = t.draw();
        assert!(has(&s, "Confirm: Mark"), "{}", s.join("\n"));
        t.typed("y");
        assert!(t.dir.join("marked").exists());
    }

    #[test]
    fn a_view_taller_than_any_screen_is_drawn_and_scrolled() {
        // More rows than a u16 holds, a slider at its numeric limits, buttons that wrap.
        let mut src = String::from("view \"Tall\"\nbutton \"Top\" -> true\n");
        for i in 0..70_000 {
            src.push_str(&format!("text \"line {i}\"\n"));
        }
        src.push_str("slider v \"Wide\" -9223372036854775808 9223372036854775807 -> true {v}\n");
        for i in 0..30 {
            src.push_str(&format!("button \"B{i}\" -> true\n"));
        }
        let mut t = T::new("tall", 40, 10, &[], &src);
        let s = t.draw();
        assert_eq!(s[1..3], ["█ Top", "line 0"]);
        // Shift-Tab wraps to the last button: the region scrolls to the very end.
        let s = t.keys(&[Event::key(Key::BackTab)]);
        assert!(s[8].ends_with("█ B29") && has(&s, "[ B0 ]") && !has(&s, "Top"), "{}", s.join("\n"));
        // The slider sits above the button rows; moving it at its limit does not overflow.
        for _ in 0..30 {
            t.keys(&[Event::key(Key::BackTab)]);
        }
        let s = t.keys(&[Event::ch('H'), Event::ch('h')]);
        assert!(has(&s, "█ Wide ──────────────────── -922337203"), "{}", s.join("\n"));
        assert!(matches!(t.m.w[70_001].state, State::Slider(i64::MIN)), "{:?}", t.m.w[70_001].state);
        let s = t.keys(&[TAB, Event::key(Key::BackTab), Event::key(Key::BackTab)]);
        assert_eq!(s[1], "█ Top");
    }
}
