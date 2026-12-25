//! The TUI renderer (D07.2): draws a `view_core::model::Model` with ratatui and maps
//! terminal input to its events. No state of its own beyond the scroll offset and where
//! the widgets were drawn (for the mouse); no command is built or run here.
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{
    self as ct, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use ratatui::widgets::{Block, Clear, Widget};
use ratatui::Frame;
use std::time::Instant;
use view_core::model::{Event, Grid, Key, Modal, Model, Reading, State};
use view_core::{runtime, sanitize, Kind};

/// Below this size the view only says so (and keeps running): nothing is shown, so no
/// key but quitting is taken (`Model::obscured`).
pub const MIN_W: u16 = 40;
pub const MIN_H: u16 = 10;
/// Flexible widgets (table, list, log, chart) never get fewer rows than this.
const FLEX_MIN: u16 = 3;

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
}

enum Item {
    /// A widget of one row.
    Row(usize),
    /// Consecutive buttons, wrapped into rows: (widget, x, row, width).
    Buttons(Vec<(usize, u16, usize, u16)>),
    /// A table, list, log or chart.
    Flex(usize),
}

fn width(s: &str) -> u16 {
    Span::raw(s).width().min(u16::MAX as usize) as u16
}

/// The only way text reaches the screen: everything is sanitised here (D07.2), whether
/// it came from a command or from the view file. Returns the x after the text.
fn put(buf: &mut Buffer, x: u16, y: u16, max: u16, s: &str, style: Style) -> u16 {
    let a = buf.area;
    if y >= a.bottom() || y < a.y || x >= a.right() || max == 0 {
        return x;
    }
    let max = max.min(a.right() - x);
    buf.set_stringn(x, y, sanitize::line(s), max as usize, style).0
}

fn fill(buf: &mut Buffer, r: Rect, style: Style) {
    for y in r.y..r.bottom().min(buf.area.bottom()) {
        for x in r.x..r.right().min(buf.area.right()) {
            buf[(x, y)].set_symbol(" ").set_style(style);
        }
    }
}

fn bold() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}
fn rev() -> Style {
    Style::new().add_modifier(Modifier::REVERSED)
}
fn dim() -> Style {
    Style::new().add_modifier(Modifier::DIM)
}

fn button_text(label: &str, focused: bool) -> String {
    if focused {
        format!(">[ {label} ]<")
    } else {
        format!(" [ {label} ] ")
    }
}

/// The items of the scroll region in file order, with the height of each.
fn plan(m: &Model, w: u16, avail: u16) -> Vec<(Item, usize)> {
    let mut items: Vec<(Item, usize)> = vec![];
    let mut i = 0;
    let ws = &m.view.widgets;
    while i < ws.len() {
        match ws[i].kind {
            Kind::Button => {
                let (mut placed, mut x, mut row) = (vec![], 0u16, 0usize);
                while i < ws.len() && ws[i].kind == Kind::Button {
                    let bw = width(&sanitize::line(&button_text(&m.label(i), false))).min(w.max(1));
                    if x > 0 && u32::from(x) + u32::from(bw) > u32::from(w) {
                        x = 0;
                        row += 1;
                    }
                    placed.push((i, x, row, bw));
                    x = x.saturating_add(bw).saturating_add(1);
                    i += 1;
                }
                items.push((Item::Buttons(placed), row + 1));
                continue;
            }
            Kind::Table | Kind::List | Kind::Log | Kind::Chart => {
                items.push((Item::Flex(i), FLEX_MIN as usize))
            }
            _ => items.push((Item::Row(i), 1)),
        }
        i += 1;
    }
    // Flexible widgets split what the fixed ones leave, equally, never below the minimum:
    // each gets at most `avail` rows, or the minimum.
    let flex = |it: &Item| matches!(it, Item::Flex(_));
    let fixed = items.iter().filter(|(it, _)| !flex(it)).fold(0usize, |a, (_, h)| a.saturating_add(*h));
    let nflex = items.iter().filter(|(it, _)| flex(it)).count();
    if nflex > 0 {
        let room = usize::from(avail).saturating_sub(fixed);
        let (each, mut extra) = if room >= nflex.saturating_mul(FLEX_MIN as usize) {
            (room / nflex, room % nflex)
        } else {
            (FLEX_MIN as usize, 0)
        };
        for (it, h) in &mut items {
            if flex(it) {
                *h = each + usize::from(extra > 0);
                extra = extra.saturating_sub(1);
            }
        }
    }
    items
}

fn header(buf: &mut Buffer, y: u16, w: u16, m: &Model, i: usize, extra: &str, now: Instant) {
    let focused = m.focus == Some(i);
    let (lead, style) = if focused { ('=', bold()) } else { ('-', Style::new()) };
    let mut text = format!("{lead}{lead} {} ", m.label(i));
    if !extra.is_empty() {
        text.push_str(extra);
        text.push(' ');
    }
    if let Some(n) = m.source_note(i, now) {
        text.push_str(&n);
        text.push(' ');
    }
    let x = put(buf, 0, y, w, &text, style);
    for xx in x..w {
        buf[(xx, y)].set_char(lead).set_style(style);
    }
}

fn col_widths(g: &Grid, with_header: bool) -> Vec<u16> {
    let mut ws: Vec<u16> = g.cols.iter().map(|c| if with_header { width(c) } else { 0 }).collect();
    for &r in g.vis.iter().take(2000) {
        for (c, f) in g.rows[r].iter().enumerate() {
            if let Some(w) = ws.get_mut(c) {
                *w = (*w).max(width(&sanitize::line(f))).min(48);
            }
        }
    }
    ws
}

fn grid_line(buf: &mut Buffer, y: u16, w: u16, cells: &[String], widths: &[u16], lead: &str, style: Style) {
    fill(buf, Rect::new(0, y, w, 1), style);
    let mut x = put(buf, 0, y, w, lead, style);
    for (c, f) in cells.iter().enumerate() {
        if x >= w {
            break;
        }
        // The last column takes what is left of the line.
        let cw = if c + 1 == cells.len() { w - x } else { widths.get(c).copied().unwrap_or(0) };
        put(buf, x, y, cw, f, style);
        x = x.saturating_add(cw).saturating_add(2);
    }
}

fn draw_flex(buf: &mut Buffer, area: Rect, m: &mut Model, i: usize, now: Instant, hit: &mut Hit) {
    let (y, h, w) = (area.y, area.height, area.width);
    let focused = m.focus == Some(i);
    let kind = m.view.widgets[i].kind;
    let stale = m.w[i].src.as_ref().is_some_and(|s| s.stale.is_some());
    let base = if stale { dim() } else { Style::new() };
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
        State::Chart(c) => c.back().map(|v| v.to_string()).unwrap_or_default(),
        State::Log(l) if !l.follow => "(scrolled)".to_string(),
        _ => String::new(),
    };
    header(buf, y, w, m, i, &extra, now);
    match &mut m.w[i].state {
        State::Grid(g) => {
            let table = kind == Kind::Table;
            let widths = col_widths(g, table);
            let mut by = y + 1;
            if table {
                grid_line(buf, by, w, &g.cols, &widths, "  ", bold());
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
                let sel = g.sel == Some(r);
                let style = match (sel, focused) {
                    (true, true) => base.add_modifier(Modifier::REVERSED),
                    (true, false) => base.add_modifier(Modifier::BOLD),
                    _ => base,
                };
                grid_line(buf, by + n as u16, w, &g.rows[r], &widths, if sel { "> " } else { "  " }, style);
            }
        }
        State::Log(l) => {
            let page = h.saturating_sub(1) as usize;
            l.page = page;
            let last = l.lines.len().saturating_sub(page);
            let top = if l.follow { last } else { l.top.min(last) };
            for (n, line) in l.lines.iter().skip(top).take(page).enumerate() {
                put(buf, 0, y + 1 + n as u16, w, line, base);
            }
        }
        State::Chart(c) => {
            let rows = h.saturating_sub(1);
            let vals: Vec<f64> = c.iter().rev().take(w as usize).rev().copied().collect();
            let lo = vals.iter().copied().fold(0.0, f64::min);
            let hi = vals.iter().copied().fold(f64::MIN, f64::max).max(lo + f64::MIN_POSITIVE);
            for (x, v) in vals.iter().enumerate() {
                // Half rows: a full cell is '#', a half one '.'; no glyph outside ASCII.
                // (A float becomes an integer by saturation, and 0 if it is not a number.)
                let halves = (((v - lo) / (hi - lo)) * f64::from(rows) * 2.0).round() as u32;
                for r in 0..rows {
                    let ch = match halves.saturating_sub(u32::from(r) * 2) {
                        0 => continue,
                        1 => '.',
                        _ => '#',
                    };
                    buf[(x as u16, y + h - 1 - r)].set_char(ch).set_style(base);
                }
            }
        }
        _ => {}
    }
}

fn draw_row(buf: &mut Buffer, y: u16, w: u16, m: &Model, i: usize, now: Instant) {
    let wd = &m.view.widgets[i];
    let focused = m.focus == Some(i);
    let mark = if focused { "> " } else { "  " };
    let style = if focused { bold() } else { Style::new() };
    let note = m.source_note(i, now).map(|n| format!("  [{n}]")).unwrap_or_default();
    let stale = m.w[i].src.as_ref().is_some_and(|s| s.stale.is_some());
    let data = if stale { dim() } else { Style::new() };
    match (&m.w[i].state, wd.kind) {
        (State::Grid(g), kind) => {
            let first = g.rows.first().map(|r| r.join("  ")).unwrap_or_default();
            let lead = match (kind, &wd.label) {
                (Kind::Image, _) => "[image] ".to_string(),
                (_, Some(l)) => format!("{l}: "),
                _ => String::new(),
            };
            let x = put(buf, 0, y, w, &lead, Style::new());
            let x = put(buf, x, y, w - x.min(w), &first, data);
            put(buf, x, y, w - x.min(w), &note, Style::new());
        }
        (State::Field(v), _) => {
            let x = put(buf, 0, y, w, &format!("  {mark}{}: ", m.label(i)), style);
            let room = w.saturating_sub(x).saturating_sub(1) as usize;
            // The end of a long value stays visible while it is typed.
            let clean = sanitize::line(v);
            let chars: Vec<char> = clean.chars().collect();
            let tail: String = chars[chars.len().saturating_sub(room)..].iter().collect();
            let x = put(buf, x, y, w - x.min(w), &tail, Style::new());
            if focused && x < w {
                buf[(x, y)].set_char('_').set_style(rev());
            }
        }
        (State::Toggle(t), _) => {
            let boxed = match t {
                Some(true) => "[x]",
                Some(false) => "[ ]",
                None => "[?]",
            };
            put(buf, 0, y, w, &format!("{mark}{boxed} {}{note}", m.label(i)), style);
        }
        (State::Slider(v), _) => {
            let (lo, hi) = wd.range.unwrap_or((0, 1));
            // In i128: the range of a slider may span all of i64.
            let cells = 20usize;
            let (pos, span) = (i128::from(*v) - i128::from(lo), (i128::from(hi) - i128::from(lo)).max(1));
            let on = ((pos * cells as i128 / span).max(0) as usize).min(cells);
            let bar = format!("[{}{}]", "#".repeat(on), "-".repeat(cells - on));
            put(buf, 0, y, w, &format!("{mark}{} {bar} {v}  ({lo}..{hi}){note}", m.label(i)), style);
        }
        (_, Kind::Form) => {
            put(buf, 0, y, w, &format!("{}:", m.label(i)), bold());
        }
        _ => {
            put(buf, 0, y, w, &m.label(i), Style::new());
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

/// A centred box with a border and a title; returns its inside.
fn popup(buf: &mut Buffer, area: Rect, w: u16, h: u16, title: &str) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    let r = Rect::new(area.x + (area.width - w) / 2, area.y + (area.height - h) / 2, w, h);
    Clear.render(r, buf);
    let block = Block::bordered().title(format!(" {} ", sanitize::line(title)));
    let inner = block.inner(r);
    block.render(r, buf);
    inner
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

fn draw_modal(buf: &mut Buffer, area: Rect, m: &mut Model) {
    match &mut m.modal {
        Modal::None => {}
        Modal::Confirm { label, argv, yes, read, .. } => {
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
            let inner = popup(buf, area, w, h, &format!("Confirm: {label}"));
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
            put(buf, inner.x + 1, inner.y, tw, "Run this command?", Style::new());
            for (n, l) in lines.iter().skip(top).take(page).enumerate() {
                put(buf, inner.x + 1, inner.y + 2 + n as u16, tw, l, bold());
            }
            let y = inner.bottom().saturating_sub(3);
            if more {
                let at = format!("(lines {}-{} of {})", top + 1, top + page, lines.len());
                put(buf, inner.x + 1, y, tw, &at, dim());
            }
            // Yes cannot be chosen before the end of the command has been shown.
            let y = inner.bottom().saturating_sub(2);
            let on = |sel: bool| if sel { rev() } else { Style::new() };
            let x = put(buf, inner.x + 1, y, tw, &button_text("No", !*yes), on(!*yes));
            let yes_style = if complete { on(*yes) } else { on(*yes).add_modifier(Modifier::DIM) };
            put(
                buf,
                x.saturating_add(1),
                y,
                inner.right().saturating_sub(x.saturating_add(1)),
                &button_text("Yes", *yes),
                yes_style,
            );
            let keys = match (complete, more) {
                (false, _) => "j/k read to the end  n/Esc cancel",
                (true, true) => "y run  n/Esc cancel  j/k scroll",
                (true, false) => "y run  n/Esc cancel",
            };
            put(buf, inner.x + 1, inner.bottom().saturating_sub(1), tw, keys, dim());
        }
        Modal::Help => {
            let w = HELP.iter().map(|l| width(l)).max().unwrap_or(0) + 4;
            let inner = popup(buf, area, w, HELP.len() as u16 + 2, "Keys");
            for (n, l) in HELP.iter().take(usize::from(inner.height)).enumerate() {
                put(buf, inner.x + 1, inner.y + n as u16, inner.width.saturating_sub(1), l, Style::new());
            }
        }
        Modal::Output { top } => {
            let label = m.status.as_ref().map(|s| s.label.clone()).unwrap_or_default();
            let inner = popup(
                buf,
                area,
                area.width,
                area.height,
                &format!("Output: {label}  (j/k scroll, any other key closes)"),
            );
            let text = m.output.as_deref().unwrap_or("");
            if text.is_empty() {
                put(buf, inner.x, inner.y, inner.width, "(no output)", dim());
            }
            for (n, l) in text.lines().skip(*top).take(inner.height as usize).enumerate() {
                put(buf, inner.x, inner.y + n as u16, inner.width, l, Style::new());
            }
        }
    }
}

/// Draw the whole view. `m` is mutable only for what the renderer keeps in it: the
/// first row drawn and the page size of tables, lists and logs, how far the command of a
/// confirmation has been shown, and whether the view is on screen at all.
pub fn draw(f: &mut Frame, m: &mut Model, ui: &mut Ui, now: Instant) {
    let area = f.area();
    let buf = f.buffer_mut();
    ui.hits.clear();
    if area.width < MIN_W || area.height < MIN_H {
        // Nothing of the view is shown: nothing in it can be answered or pressed.
        m.obscured = true;
        put(buf, area.x, area.y, area.width, "terminal too small", Style::new());
        return;
    }
    m.obscured = false;
    let w = area.width;
    // Title bar: the title, and how old the data of the focused widget is.
    fill(buf, Rect::new(area.x, area.y, w, 1), rev());
    put(buf, area.x + 1, area.y, w - 1, &m.view.title, rev().add_modifier(Modifier::BOLD));
    if let Some(a) = m.focus_age(now) {
        let a = sanitize::line(&a);
        let aw = width(&a).saturating_add(1);
        if u32::from(aw) + u32::from(width(&sanitize::line(&m.view.title))) + 3 < u32::from(w) {
            put(buf, area.right() - aw, area.y, aw, &a, rev());
        }
    }
    // Status bar: the result of the last action, then the keys.
    let sy = area.bottom() - 1;
    fill(buf, Rect::new(area.x, sy, w, 1), rev());
    let mut x = area.x + 1;
    if let Some(s) = m.status_text(now) {
        let s = if m.status.as_ref().is_some_and(|s| s.ran) { format!("{s}  (o: output)") } else { s };
        x = put(buf, x, sy, w - 1, &s, rev().add_modifier(Modifier::BOLD)).saturating_add(2);
    }
    let h = hints(m);
    let hw = width(h);
    if u32::from(x) + u32::from(hw) < u32::from(area.right()) {
        put(buf, area.right() - hw - 1, sy, hw, h, rev());
    } else if x == area.x + 1 {
        put(buf, x, sy, w - 1, h, rev());
    }

    // The scroll region: the view is a column of items that can be far longer than the
    // screen; the part around the focused widget is drawn.
    let body = Rect::new(area.x, area.y + 1, w, area.height - 2);
    ui.body = body;
    let page = usize::from(body.height);
    let items = plan(m, w, body.height);
    let (mut tops, mut total) = (Vec::with_capacity(items.len()), 0usize);
    for (_, h) in &items {
        tops.push(total);
        total = total.saturating_add(*h);
    }
    let focus_span = items.iter().zip(&tops).find_map(|((item, h), &top)| match item {
        Item::Row(i) | Item::Flex(i) => (m.focus == Some(*i)).then_some((top, *h)),
        Item::Buttons(bs) => bs.iter().find(|b| m.focus == Some(b.0)).map(|b| (top.saturating_add(b.2), 1)),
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
    for ((item, h), &top) in items.iter().zip(&tops) {
        if top >= to || top.saturating_add(*h) <= from {
            continue;
        }
        match item {
            Item::Row(i) => {
                let y = (top - from) as u16;
                draw_row(&mut canvas, y, w, m, *i, now);
                ui.hits.push(Hit { x: 0, y: i64::from(y), w, h: 1, widget: *i, rows: None });
            }
            Item::Buttons(bs) => {
                for &(i, bx, row, bw) in bs {
                    let v = top.saturating_add(row);
                    if v < from || v >= to {
                        continue;
                    }
                    let y = (v - from) as u16;
                    let focused = m.focus == Some(i);
                    let style = if focused { rev().add_modifier(Modifier::BOLD) } else { Style::new() };
                    put(&mut canvas, bx, y, bw, &button_text(&m.label(i), focused), style);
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
                draw_flex(&mut part, Rect::new(0, 0, w, fh), m, *i, now, &mut hit);
                for py in 0..fh {
                    let sy = y + i64::from(py);
                    if (0..i64::from(body.height)).contains(&sy) {
                        for xx in 0..w {
                            canvas[(xx, sy as u16)] = part[(xx, py)].clone();
                        }
                    }
                }
                ui.hits.push(hit);
            }
        }
    }
    for yy in 0..body.height {
        for xx in 0..w {
            buf[(body.x + xx, body.y + yy)] = canvas[(xx, yy)].clone();
        }
    }
    draw_modal(buf, area, m);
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
        // Title bar on top with the age of the focused widget, status bar with key hints below.
        assert!(s[0].starts_with(" Layout") && s[0].ends_with("t: 0s ago"), "{}", s[0]);
        assert!(s[23].ends_with("j/k move  / filter  Tab next  r refresh  ? help  q quit"), "{}", s[23]);
        assert_eq!(s[1], "A static line");
        // 22 rows of body, 2 fixed (text, buttons): the table and the list get 10 each.
        assert!(s[2].starts_with("== Files 3 rows ====") && s[2].ends_with("===="), "{}", s[2]);
        assert_eq!(s[3..7], ["  name", "> a", "  b", "  c"]);
        assert_eq!(s[12], " [ One ]   [ Two ]");
        assert!(s[13].starts_with("-- Again 3 rows ----"), "{}", s[13]);
        assert_eq!(s[14..17], ["> a", "  b", "  c"]);
        // Focus moves to the first button: its marks, and the table header changes.
        let s = t.keys(&[TAB]);
        assert_eq!(s[12], ">[ One ]<  [ Two ]");
        assert!(s[2].starts_with("-- Files 3 rows ----"), "{}", s[2]);
        assert!(s[23].ends_with("Enter run  Tab next  r refresh  ? help  q quit"), "{}", s[23]);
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
        assert!(s[0].starts_with(" T^[]0;t^G"), "{}", s[0]);
        assert_eq!(s[1], "^[]0;x^G    b");
        for want in ["> ^[]0;x^G    b", "  \u{fffd}rtl", "  ^[[2J^[[H", "  \u{fffd}c1", "  \u{fffd}bad"] {
            assert!(s.iter().any(|l| l == want), "{want:?} not in\n{}", s.join("\n"));
        }
        // The log shows the same lines, and so do the confirm modal and the output overlay.
        assert!(s.iter().filter(|l| l.as_str() == "^[]0;x^G    b").count() >= 2, "{}", s.join("\n"));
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
        assert!(has(&s, ">[ No ]<  [ Yes ]"), "{}", s.join("\n"));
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
        assert!(has(&s, " [ No ]  >[ Yes ]<"), "{}", s.join("\n"));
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
            has(&s, "> beta") && !has(&s, "alpha") && has(&s, "t 1 rows") && has(&s, "Del: ok"),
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
        assert_eq!(s[3..5], ["> a", "  b"]);
        assert!(!has(&s, "stale"));
        std::fs::write(t.dir.join("gate"), "").unwrap();
        let s = t.typed("r");
        assert!(s[1].starts_with("== t 2 rows stale (exit 3, 0s ago): boom ===="), "{}", s[1]);
        assert_eq!(s[3..5], ["> a", "  b"]);
        let b = t.term.backend().buffer();
        assert!(b[(2, 3)].modifier.contains(Modifier::DIM) && b[(2, 4)].modifier.contains(Modifier::DIM));
        // The view keeps running; the next good refresh clears it.
        std::fs::remove_file(t.dir.join("gate")).unwrap();
        let s = t.typed("r");
        assert!(s[1].starts_with("== t 2 rows ===="), "{}", s[1]);
        assert!(!t.term.backend().buffer()[(2, 3)].modifier.contains(Modifier::DIM));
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
            assert_eq!(has(&s, "> a"), !small);
            // Keys still work at any size.
            t.typed("q");
            assert_eq!(t.m.quit, Some(Quit::Normal));
        }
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
        let s = t.typed("jj");
        assert_eq!(s[5], "> c");
        // The rows change under the selection: it stays on `c`, now the first row.
        std::fs::write(t.dir.join("f"), "c\na\nzeta\n").unwrap();
        let s = t.typed("r");
        assert_eq!(s[3..6], ["> c", "  a", "  zeta"]);
        let s = t.typed("G");
        assert_eq!(s[5], "> zeta");
        let s = t.typed("g");
        assert_eq!(s[3], "> c");
        let s = t.keys(&[Event::key(Key::Down), Event::key(Key::Up), Event::key(Key::PageDown)]);
        assert_eq!(s[5], "> zeta");
        // `/` filters by substring; `q` is text there, not quit; Esc clears.
        let s = t.typed("/q");
        assert!(s[1].starts_with("== t 0/3 rows  /q_ "), "{}", s[1]);
        assert!(t.m.quit.is_none());
        let s = t.keys(&[Event::key(Key::Backspace), Event::ch('E'), Event::ch('t')]);
        assert!(s[1].starts_with("== t 1/3 rows  /Et_ "), "{}", s[1]);
        assert_eq!(s[3..5], ["> zeta", ""]);
        let s = t.keys(&[ENTER]);
        assert!(s[1].starts_with("== t 1/3 rows  /Et ="), "{}", s[1]);
        let s = t.keys(&[ESC]);
        assert!(s[1].starts_with("== t 3 rows ="), "{}", s[1]);
        assert!(t.m.quit.is_none());
        assert_eq!(s[3..6], ["  c", "  a", "> zeta"]);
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
        let s = t.draw();
        assert_eq!(s[1], "> [ ] Flag");
        assert_eq!(s[2], "  Vol [--------------------] 0  (0..50)");
        assert_eq!(s[3..5], ["Note:", "    Message:"]);
        let log = find(&s, "-- Log ended (ok) ----");
        assert_eq!(s[log + 1..log + 4], ["line1", "line2", "line3"]);
        let chart = find(&s, "-- Load 3 ----");
        assert!(s[22].starts_with('#'), "{}", s[22]);
        // Space flips the toggle: the action gets the new state, the source reads it back.
        let s = t.typed(" ");
        assert_eq!((t.read("flag").as_str(), s[1].as_str()), ("on\n", "> [x] Flag"));
        // The slider moves by 1, with Shift by 10, and stops at its ends.
        let right = |shift| Event::Key { key: Key::Right, ctrl: false, shift };
        let s = t.keys(&[TAB, Event::ch('l'), right(false), right(true)]);
        assert_eq!(
            (t.read("vol").as_str(), s[2].as_str()),
            ("12\n", "> Vol [####----------------] 12  (0..50)")
        );
        let s = t.keys(&[Event::ch('L'), Event::ch('L'), Event::ch('L'), Event::ch('L'), Event::ch('L')]);
        assert_eq!(t.read("vol"), "50\n");
        assert!(s[2].ends_with("50  (0..50)"), "{}", s[2]);
        t.keys(&[Event::ch('h'), Event::Key { key: Key::Left, ctrl: false, shift: true }]);
        assert_eq!(t.read("vol"), "39\n");
        // A field takes text (`q`, `r`, `?` included); Ctrl-u clears; Enter submits the form.
        let s = t.keys(&[TAB]);
        assert_eq!(s[4], "  > Message: _");
        let s = t.typed("oops");
        assert_eq!(s[4], "  > Message: oops_");
        t.keys(&[Event::ctrl('u')]);
        let s = t.typed("q r? x");
        assert_eq!(s[4], "  > Message: q r? x_");
        assert!(t.m.quit.is_none() && t.m.modal == Modal::None);
        let s = t.keys(&[Event::key(Key::Backspace), Event::key(Key::Backspace), ENTER]);
        assert_eq!(t.read("notes"), "q r?\n");
        assert!(has(&s, "Note: ok") && s[4] == "  > Message: _", "{}", s.join("\n"));
        // Esc does not quit from a field; Ctrl-c does, anywhere.
        t.keys(&[ESC]);
        assert!(t.m.quit.is_none());
        // A chart accumulates one value per refresh (every action above refreshed it):
        // the new, higher value is the last and tallest column.
        std::fs::write(t.dir.join("n"), "6\n").unwrap();
        let s = t.keys(&[TAB, Event::ch('r')]);
        assert!(s[chart].starts_with("-- Load 6 ----"), "{}", s[chart]);
        let (top, bottom) = (s[chart + 1].clone(), s[22].clone());
        assert!(bottom.len() >= 2 && bottom.chars().all(|c| c == '#'), "{bottom:?}");
        assert_eq!(top, format!("{}#", " ".repeat(bottom.len() - 1)));
        // The stream ran again with the refresh and shows its new output only.
        assert_eq!(s[log + 1..log + 5], ["line1", "line2", "line3", ""]);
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
        assert!(s[15].starts_with(" Ok: ok  (o: output)"), "{}", s[15]);
        let s = t.keys(&[TAB, ENTER]);
        assert!(s[15].starts_with(" Seven: exit 7  (o: output)"), "{}", s[15]);
        let o = t.typed("o");
        assert!(has(&o, "Output: Seven") && has(&o, "│to-out") && has(&o, "│to-err"), "{}", o.join("\n"));
        let s = t.keys(&[ESC, TAB, ENTER]);
        assert!(s[15].starts_with(" Missing: not found"), "{}", s[15]);
        let s = t.keys(&[TAB, ENTER]);
        assert!(s[15].starts_with(" Killed: killed by SIGKILL"), "{}", s[15]);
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
        assert!(s[1] == ">[ Top ]<" && s[2] == "line 0" && !has(&s, "Bottom"), "{}", s.join("\n"));
        let s = t.keys(&[TAB]);
        assert!(s[10] == ">[ Bottom ]<" && s[9] == "line 29" && !has(&s, "Top"), "{}", s.join("\n"));
        let s = t.keys(&[Event::key(Key::BackTab)]);
        assert_eq!(s[1], ">[ Top ]<");
        // Ctrl-n / Ctrl-p cycle like Tab / Shift-Tab.
        let s = t.keys(&[Event::ctrl('n')]);
        assert_eq!(s[10], ">[ Bottom ]<");
        let s = t.keys(&[Event::ctrl('p')]);
        assert_eq!(s[1], ">[ Top ]<");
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
        assert_eq!(s[1], ">[ Mark ]<");
        let row_c = find(&s, "  c") as u16;
        let mouse = |kind, column, row| {
            ct::Event::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE })
        };
        let ev = translate(&mouse(MouseEventKind::Down(MouseButton::Left), 3, row_c), &t.ui).unwrap();
        assert_eq!(ev, Event::Click { widget: 1, row: Some(2) });
        let s = t.keys(&[ev]);
        assert_eq!(s[row_c as usize], "> c");
        assert_eq!(t.m.focus, Some(1));
        let ev = translate(&mouse(MouseEventKind::ScrollUp, 3, row_c), &t.ui).unwrap();
        let s = t.keys(&[ev]);
        assert_eq!(s[row_c as usize - 2], "> a");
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
        assert!(has(&s, "-- files 1 rows") && has(&s, "> x1"), "{}", s.join("\n"));
        let s = t.typed("j");
        assert!(
            has(&s, "-- files 2 rows") && has(&s, "> y1") && has(&s, "  y2") && !has(&s, "x1"),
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
        let to = b.iter().position(|l| l.contains("[ No ]")).expect("no buttons in the modal");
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
            assert!(has(&s, "Confirm: Del") && has(&s, ">[ No ]<"), "width {w}:\n{}", s.join("\n"));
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
        assert!(has(&s, "Confirm: Mark") && has(&s, ">[ No ]<"), "{}", s.join("\n"));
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
        assert!(has(&s, ">[ Plain ]<"), "{}", s.join("\n"));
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
        assert_eq!(s[1..3], [">[ Top ]<", "line 0"]);
        // Shift-Tab wraps to the last button: the region scrolls to the very end.
        let s = t.keys(&[Event::key(Key::BackTab)]);
        assert!(s[8].ends_with(">[ B29 ]<") && has(&s, " [ B0 ]") && !has(&s, "Top"), "{}", s.join("\n"));
        // The slider sits above the button rows; moving it at its limit does not overflow.
        for _ in 0..30 {
            t.keys(&[Event::key(Key::BackTab)]);
        }
        let s = t.keys(&[Event::ch('H'), Event::ch('h')]);
        assert!(has(&s, "> Wide [--------------------] -922337203"), "{}", s.join("\n"));
        assert!(matches!(t.m.w[70_001].state, State::Slider(i64::MIN)), "{:?}", t.m.w[70_001].state);
        let s = t.keys(&[TAB, Event::key(Key::BackTab), Event::key(Key::BackTab)]);
        assert_eq!(s[1], ">[ Top ]<");
    }
}
