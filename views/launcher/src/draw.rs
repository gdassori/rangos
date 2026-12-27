//! The text skin's picture (D08.10, "Look", text skin): a box 76 columns wide in the
//! upper third of the screen, with the typed line, the rows, and a footer that says what
//! Enter will do; the status fields on the last row of the screen. A function of the
//! `State` and the size: it reads nothing and is tested on a buffer.
//!
//! ```text
//! ┌──────────────────────────────────────────────────────────────────────────┐
//! │ > di                                                                     │
//! ├──────────────────────────────────────────────────────────────────────────┤
//! │                                                                          │
//! │ █ diff          Compare files line by line                      program  │
//! │   disk          Usage per filesystem                               view  │
//! │                                                                          │
//! ├──────────────────────────────────────────────────────────────────────────┤
//! │ Enter  run /usr/bin/diff                              Tab  M-Enter shell │
//! └──────────────────────────────────────────────────────────────────────────┘
//! ```
//!
//! Every string goes through `tui_kit::put`, which sanitises it: a name, a description or
//! a path read from a file cannot write an escape sequence to the screen. The glyphs are
//! ASCII and the box-drawing set the console's fonts hold; the mark of the selected row
//! is U+2588, which both console fonts have (U+258C is in neither; measured by T08.12).
use crate::matcher::{self, Class};
use crate::state::{self, State};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use tui_kit::{bold, dim, fill, put, rev, width};

/// The width of the box, in columns.
pub const WIDTH: u16 = 76;
/// The rows a list holds at most (the eight of the ranking, and a suspended program).
const LIST_MAX: u16 = 9;
/// The mark of the selected row, at its left edge.
pub const MARK: &str = "\u{2588}";
const NAME_MIN: u16 = 13;
const NAME_MAX: u16 = 28;
const KIND: u16 = 15;
/// What the footer says on its right.
const KEYS: &str = "Tab  M-Enter shell";
const KEYS_JOB: &str = "Ctrl-k end it";
/// The lines the footer takes at most.
const FOOTER_MAX: usize = 3;
/// Below this size there is no box: the typed line, the selected row and the footer.
const BOX_MIN_W: u16 = 44;
const BOX_MIN_H: u16 = 10;

/// The styles of the skin. Attributes only, as in `vw run` (`tui_kit`): text is readable
/// on any palette. The one colour is the accent, on the two glyphs that are not text (the
/// prompt's chevron and the mark): no meaning depends on it.
pub struct Theme {
    pub line: Style,
    pub text: Style,
    pub muted: Style,
    pub matched: Style,
    pub selected: Style,
    pub selected_matched: Style,
    pub accent: Style,
    pub note: Style,
}

impl Default for Theme {
    fn default() -> Theme {
        Theme {
            line: dim(),
            text: Style::new(),
            muted: dim(),
            matched: bold(),
            // Every text of the selected row in one colour; the matched letters are
            // marked by underline, not by colour (D08.10, "Contrast").
            selected: rev(),
            selected_matched: rev().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
            accent: Style::new().fg(Color::LightBlue).add_modifier(Modifier::BOLD),
            note: bold(),
        }
    }
}

/// `s` in at most `max` cells: cut with `...` when it is longer.
fn fit(s: &str, max: u16) -> String {
    if width(s) <= max {
        return s.to_string();
    }
    let mut out = String::new();
    for c in s.chars() {
        let mut next = out.clone();
        next.push(c);
        if width(&next) + 3 > max {
            break;
        }
        out = next;
    }
    if max >= 3 {
        out.push_str("...");
    }
    out
}

/// `s` on lines of at most `max` cells, `lines` of them at most; what does not fit is
/// cut with `...`. A footer that names an argv shows as much of it as three lines hold.
fn wrap(s: &str, max: u16, lines: usize) -> Vec<String> {
    let mut out = vec![String::new()];
    for c in s.chars() {
        let n = out.len();
        let last = &mut out[n - 1];
        last.push(c);
        if width(last) <= max {
            continue;
        }
        if n < lines {
            last.pop();
            out.push(c.to_string());
        } else {
            // One character too many on the last line: cut there.
            last.push_str("...");
            *last = fit(last, max);
            break;
        }
    }
    out
}

fn safe(s: &str) -> String {
    view_core::sanitize::line(s)
}

/// A name with its matched letters marked (`styles`: the plain and the marked one), in
/// at most `max` cells from `at`. Returns the x after it.
fn name(buf: &mut Buffer, at: (u16, u16), max: u16, text: &str, marked: &[usize], styles: (Style, Style)) -> u16 {
    let ((x, y), (plain, matched)) = (at, styles);
    let whole = safe(text);
    let cut = width(&whole) > max;
    let room = if cut { max.saturating_sub(3) } else { max };
    let mut at = x;
    for (i, c) in text.chars().enumerate() {
        let piece = safe(&c.to_string());
        if at - x + width(&piece) > room {
            break;
        }
        at = put(buf, at, y, room - (at - x), &piece, if marked.contains(&i) { matched } else { plain });
    }
    if cut {
        at = put(buf, at, y, max - (at - x), "...", plain);
    }
    at
}

struct Frame {
    x: u16,
    w: u16,
}

impl Frame {
    /// A horizontal line of the box, with its two ends.
    fn rule(&self, buf: &mut Buffer, y: u16, left: &str, right: &str, style: Style) {
        put(buf, self.x, y, 1, left, style);
        for x in self.x + 1..self.x + self.w - 1 {
            put(buf, x, y, 1, "\u{2500}", style);
        }
        put(buf, self.x + self.w - 1, y, 1, right, style);
    }

    /// The two sides of a line of the box, drawn last: nothing of the line is on them.
    fn sides(&self, buf: &mut Buffer, y: u16, style: Style) {
        put(buf, self.x, y, 1, "\u{2502}", style);
        put(buf, self.x + self.w - 1, y, 1, "\u{2502}", style);
    }
}

/// The typed line and, dimmed after it, the rest of the name it would complete to.
/// Returns where the cursor is.
fn field(buf: &mut Buffer, x: u16, y: u16, max: u16, st: &State, t: &Theme) -> (u16, u16) {
    let x = put(buf, x, y, max, ">", t.accent) + 1;
    let room = max.saturating_sub(3);
    // A line longer than the field shows its end, where the cursor is.
    let mut shown: String = safe(&st.text);
    while width(&shown) > room {
        shown.remove(0);
    }
    let at = put(buf, x, y, room, &shown, t.text);
    put(buf, at, y, room.saturating_sub(at - x), &st.ghost(), t.muted);
    (at, y)
}

/// What one row of the list shows.
struct Line<'a> {
    selected: bool,
    name: &'a str,
    /// The positions of the name's matched letters.
    marked: &'a [usize],
    description: &'a str,
    kind: &'a str,
}

/// One row of the list: the mark when it is selected, the name, the description, the kind.
fn row(buf: &mut Buffer, f: &Frame, y: u16, name_w: u16, line: &Line, t: &Theme) {
    let Line { selected, name: text, marked, description, kind } = *line;
    let (left, right) = (f.x + 2, f.x + f.w - 2);
    if selected {
        put(buf, left, y, 1, MARK, t.accent);
        fill(buf, Rect::new(left + 1, y, right.saturating_sub(left + 1), 1), t.selected);
    }
    let (plain, matched, muted) = if selected { (t.selected, t.selected_matched, t.selected) } else { (t.text, t.matched, t.muted) };
    let kind_w = KIND.min(right.saturating_sub(left + 3));
    let kind_x = right - 1 - kind_w;
    let after = name(buf, (left + 2, y), name_w.min(kind_x.saturating_sub(left + 3)), text, marked, (plain, matched));
    let desc_x = left + 2 + name_w + 1;
    if desc_x < kind_x && after < desc_x {
        put(buf, desc_x, y, kind_x - 1 - desc_x, &fit(&safe(description), kind_x - 1 - desc_x), muted);
    }
    let kind = fit(&safe(kind), kind_w);
    put(buf, kind_x + kind_w - width(&kind), y, kind_w, &kind, muted);
}

/// The positions of the letters of a row's name that the typed word matched.
fn marked(st: &State, i: usize) -> Vec<usize> {
    let (hit, _) = &st.rows[i];
    if !matches!(hit.class, Some(Class::Exact | Class::Prefix | Class::WordStart | Class::Subsequence)) {
        return vec![];
    }
    let q = st.query();
    let word = if hit.row.kind.takes_arguments() { q.first.to_lowercase() } else { q.whole().to_lowercase() };
    // Positions are counted in the lowercase name: they are the name's own only when
    // lowercasing did not change the number of its characters.
    if hit.row.name.chars().count() != hit.row.lower.chars().count() {
        return vec![];
    }
    matcher::positions(&hit.row.lower, &word)
}

/// Without room for the box: the typed line, the selected row, the footer, one line each.
fn small(buf: &mut Buffer, area: Rect, st: &State, t: &Theme) -> (u16, u16) {
    let cursor = field(buf, area.x, area.y, area.width, st, t);
    if let Some((hit, _)) = st.current() {
        put(buf, area.x, area.y + 1, area.width, &format!("{}  {}", hit.row.name, state::kind_text(&hit.row)), t.text);
    }
    put(buf, area.x, area.y + 2, area.width, &st.footer(), t.muted);
    cursor
}

/// Draw the launcher into `area`. Returns where the cursor belongs: at the end of the
/// typed line.
pub fn draw(buf: &mut Buffer, area: Rect, st: &State, status: &str, t: &Theme) -> (u16, u16) {
    if area.width == 0 || area.height == 0 {
        return (area.x, area.y);
    }
    if area.width < BOX_MIN_W || area.height < BOX_MIN_H {
        return small(buf, area, st, t);
    }
    let w = WIDTH.min(area.width);
    // The top of the box does not move while the list grows and shrinks.
    let top = area.y + area.height.saturating_sub(LIST_MAX + 8) / 3;
    // Above it, what the system has to say, and a blank line. When there is more than fits
    // there the box moves down, for as long as it keeps the room it needs.
    let lines_of: Vec<String> = st.notices.iter().flat_map(|n| wrap(&safe(n), w, FOOTER_MAX)).collect();
    let said_above = (lines_of.len() as u16).min(area.height - BOX_MIN_H);
    let top = if said_above > 0 { top.max(area.y + said_above + 1).min(area.bottom() - BOX_MIN_H) } else { top };
    let f = Frame { x: area.x + (area.width - w) / 2, w };
    let inner = w - 2;

    // What the footer says: beside the keys when it fits there, else on lines of its own.
    let keys = match (&st.choice, st.on_job) {
        // The keys that answer a question are in its own text.
        (Some(_), _) => "",
        (None, true) => KEYS_JOB,
        (None, false) => KEYS,
    };
    let said = safe(&st.footer());
    let room = inner.saturating_sub(2);
    let beside = room.saturating_sub(width(keys) + 2);
    let said = if width(&said) <= beside { vec![said] } else { wrap(&said, room, FOOTER_MAX) };
    let show_keys = said.len() == 1 && width(&said[0]) <= beside;
    let foot_lines = said.len() as u16;

    // What the list holds.
    let help = state::help(st.home);
    let lines: u16 = if st.help { help.len() as u16 } else { (st.rows.len() as u16 + u16::from(st.job.is_some())).max(1) };
    // The list never pushes the footer off the screen.
    let lines = lines.min(area.bottom().saturating_sub(top + 7 + foot_lines)).max(1);

    for (i, line) in lines_of.iter().take(said_above as usize).enumerate() {
        put(buf, f.x, top.saturating_sub(said_above + 1).max(area.y) + i as u16, w, line, t.note);
    }
    f.rule(buf, top, "\u{250c}", "\u{2510}", t.line);
    let cursor = field(buf, f.x + 2, top + 1, inner - 2, st, t);
    f.sides(buf, top + 1, t.line);
    f.rule(buf, top + 2, "\u{251c}", "\u{2524}", t.line);
    f.sides(buf, top + 3, t.line);

    let first = top + 4;
    if st.help {
        for (i, (keys, what)) in help.iter().enumerate().take(lines as usize) {
            let y = first + i as u16;
            put(buf, f.x + 4, y, 15, keys, t.text);
            put(buf, f.x + 20, y, inner.saturating_sub(21), &fit(what, inner.saturating_sub(21)), t.muted);
        }
    } else {
        let name_w = st.rows.iter().map(|(h, _)| width(&safe(&h.row.name))).max().unwrap_or(0).clamp(NAME_MIN, NAME_MAX);
        // Narrow boxes give the description up first.
        let name_w = name_w.min(inner.saturating_sub(4 + 1 + KIND + 2));
        let mut y = first;
        if let Some(job) = &st.job {
            row(buf, &f, y, inner.saturating_sub(4 + 1 + KIND + 2), &Line { selected: st.on_job, name: job, marked: &[], description: "", kind: "suspended" }, t);
            y += 1;
        }
        for (i, (hit, _)) in st.rows.iter().enumerate() {
            if y >= first + lines {
                break;
            }
            let selected = !st.on_job && i == st.selected;
            let line = Line { selected, name: &hit.row.name, marked: &marked(st, i), description: &hit.row.description, kind: &state::kind_text(&hit.row) };
            row(buf, &f, y, name_w, &line, t);
            y += 1;
        }
        if st.rows.is_empty() && st.job.is_none() {
            let hint = if st.text.trim().is_empty() { "Type the name of a program." } else { "no match" };
            put(buf, f.x + 4, first, inner.saturating_sub(5), hint, t.muted);
        }
    }
    for y in first..first + lines {
        f.sides(buf, y, t.line);
    }

    let foot = first + lines + 2;
    f.sides(buf, foot - 2, t.line);
    f.rule(buf, foot - 1, "\u{251c}", "\u{2524}", t.line);
    for (i, line) in said.iter().enumerate() {
        let y = foot + i as u16;
        put(buf, f.x + 2, y, room, line, if st.note.is_some() || st.choice.is_some() { t.note } else { t.text });
        f.sides(buf, y, t.line);
    }
    if show_keys {
        put(buf, f.x + w - 2 - width(keys), foot, width(keys), keys, t.muted);
    }
    let bottom = foot + foot_lines;
    f.rule(buf, bottom, "\u{2514}", "\u{2518}", t.line);

    // The status fields: the last row of the screen, when the box leaves it free.
    let last = area.bottom() - 1;
    if last > bottom {
        let status = fit(&safe(status), area.width);
        put(buf, area.x + (area.width - width(&status)) / 2, last, area.width, &status, t.muted);
    }
    cursor
}
