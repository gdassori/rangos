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
use crate::index::Kind;
use crate::keys;
use crate::matcher::{self, Class};
use crate::state::{self, State};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use tui_kit::look::{fit, Frame, BOTTOM, HLINE, TEE, TOP};
pub use tui_kit::look::{Theme, MARK};
use tui_kit::{fill, put, width};

/// The width of the box, in columns.
pub const WIDTH: u16 = 76;
/// The rows a list holds, as a rule (the eight of the ranking and the agent's; a suspended
/// program is one more).
const LIST_MAX: u16 = 9;
const NAME_MIN: u16 = 13;
const NAME_MAX: u16 = 28;
const KIND: u16 = 15;
/// What the footer says on its right.
const KEYS: &str = "Tab  M-Enter shell";
const KEYS_JOB: &str = "Ctrl-k end it";
/// The lines the footer takes at most.
pub(crate) const FOOTER_MAX: usize = 3;
/// Below this size there is no box: the typed line, the selected row and the footer.
const BOX_MIN_W: u16 = 44;
const BOX_MIN_H: u16 = 10;

/// `s` on lines of at most `max` cells, `lines` of them at most; what does not fit is
/// cut with `...`. A footer that names an argv shows as much of it as three lines hold.
pub(crate) fn wrap(s: &str, max: u16, lines: usize) -> Vec<String> {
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

/// The typed line and, dimmed after it, the rest of the name it would complete to.
/// Returns where the cursor is.
fn field(buf: &mut Buffer, x: u16, y: u16, max: u16, st: &State, t: &Theme) -> (u16, u16) {
    let x = put(buf, x, y, max, ">", t.accent) + 1;
    typed(buf, x, y, max.saturating_sub(3), st, (t.text, t.muted))
}

/// The line itself, in at most `room` cells.
fn typed(buf: &mut Buffer, x: u16, y: u16, room: u16, st: &State, (text, ghost): (Style, Style)) -> (u16, u16) {
    // A line longer than the field shows its end, where the cursor is.
    let mut shown: String = safe(&st.text);
    while width(&shown) > room {
        shown.remove(0);
    }
    let at = put(buf, x, y, room, &shown, text);
    put(buf, at, y, room.saturating_sub(at - x), &st.ghost(), ghost);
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
    let help = state::help((!st.home).then_some("leave"));
    let lines: u16 = if st.help { help.len() as u16 } else { (st.rows.len() as u16 + u16::from(st.job.is_some())).max(1) };
    // The list never pushes the footer off the screen.
    let lines = lines.min(area.bottom().saturating_sub(top + 7 + foot_lines)).max(1);

    for (i, line) in lines_of.iter().take(said_above as usize).enumerate() {
        put(buf, f.x, top.saturating_sub(said_above + 1).max(area.y) + i as u16, w, line, t.note);
    }
    f.rule(buf, top, TOP, t.line);
    let cursor = field(buf, f.x + 2, top + 1, inner - 2, st, t);
    f.sides(buf, top + 1, t.line);
    f.rule(buf, top + 2, TEE, t.line);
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
        // With less room than rows, the last ones shown end with the selected one.
        let above = usize::from(st.job.is_some());
        let skip = if st.on_job { 0 } else { (st.selected + above + 1).saturating_sub(lines as usize) };
        if let (Some(job), 0) = (&st.job, skip) {
            row(buf, &f, y, inner.saturating_sub(4 + 1 + KIND + 2), &Line { selected: st.on_job, name: job, marked: &[], description: "", kind: "suspended" }, t);
            y += 1;
        }
        for (i, (hit, _)) in st.rows.iter().enumerate().skip(skip.saturating_sub(above)) {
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
    f.rule(buf, foot - 1, TEE, t.line);
    for (i, line) in said.iter().enumerate() {
        let y = foot + i as u16;
        put(buf, f.x + 2, y, room, line, if st.note.is_some() || st.choice.is_some() { t.note } else { t.text });
        f.sides(buf, y, t.line);
    }
    if show_keys {
        put(buf, f.x + w - 2 - width(keys), foot, width(keys), keys, t.muted);
    }
    let bottom = foot + foot_lines;
    f.rule(buf, bottom, BOTTOM, t.line);

    // The status fields: the last row of the screen, when the box leaves it free.
    let last = area.bottom() - 1;
    if last > bottom {
        let status = fit(&safe(status), area.width);
        put(buf, area.x + (area.width - width(&status)) / 2, last, area.width, &status, t.muted);
    }
    cursor
}

/// The colours of the launcher's own window on the desktop: entries of its palette, which
/// `rang theme` writes for that window alone (`launcher.ini`, `cli/src/theme.rs`). The text and
/// the ground (the card) are the window's own.
mod card_colours {
    use ratatui::style::Color;
    pub const SELECTED: Color = Color::Indexed(16);
    pub const LINE: Color = Color::Indexed(17);
    pub const MUTED: Color = Color::Indexed(18);
    pub const ACCENT: Color = Color::Indexed(19);
    /// The fin, a gradient of 24 steps. It is never under a text, and says nothing by itself.
    pub const FIN: u8 = 232;
    pub const FIN_STEPS: u16 = 24;
}

/// The size of that window, in cells (`cli/data/session/launcher.ini` has it too).
pub const CARD: (u16, u16) = (WIDTH, 17);
/// The rows of its list: those of the box, and a line above the agent's.
const CARD_LIST: u16 = LIST_MAX + 1;

/// The launcher as a window of its own (D08.10, "Look"; T08.18): the window is the card, so
/// there is no frame. The typed line over the fin, the rows, what Enter will do, the status
/// fields. Returns where the cursor belongs.
pub fn card(buf: &mut Buffer, area: Rect, st: &State, status: &str) -> (u16, u16) {
    use card_colours::*;
    if area.width < BOX_MIN_W || area.height < CARD.1 {
        return small(buf, area, st, &Theme::new(false, true));
    }
    let plain = Style::new();
    let (muted, hairline, accent) = (plain.fg(MUTED), plain.fg(LINE), plain.fg(ACCENT));
    let fin = |i: u16| plain.fg(Color::Indexed(FIN + i.min(FIN_STEPS - 1) as u8));
    let (x, w) = (area.x, area.width);
    let (left, right) = (x + 3, x + w - 3);
    let room = right - left;

    // The typed line, and the fin from edge to edge.
    put(buf, left, area.y + 1, 1, "\u{276f}", fin(0).add_modifier(Modifier::BOLD));
    let cursor = typed(buf, left + 2, area.y + 1, room - 2, st, (plain.add_modifier(Modifier::BOLD), muted));
    for i in 0..w {
        put(buf, x + i, area.y + 2, 1, "\u{2501}", fin(i * FIN_STEPS / w));
    }

    // From the bottom: the status fields, what Enter does, a line.
    let status = fit(&safe(status), room);
    put(buf, x + (w - width(&status)) / 2, area.bottom() - 1, room, &status, muted);
    let question = st.choice.is_some();
    // What the two keys do now.
    let keys = match st.current() {
        _ if question || st.help => "",
        _ if st.text.is_empty() => "Alt+Enter a shell   Esc hide",
        Some((hit, _)) if hit.row.kind != Kind::Agent => "Alt+Enter in a terminal   Esc clear",
        _ => "Esc clear",
    };
    let said = safe(&st.footer());
    let beside = room.saturating_sub(width(keys) + 2);
    let alone = width(&said) > beside;
    let said = if alone { wrap(&said, room, FOOTER_MAX) } else { vec![said] };
    let foot = area.bottom() - 1 - said.len() as u16;
    let loud = if question || st.note.is_some() { plain.add_modifier(Modifier::BOLD) } else { plain };
    for (i, line) in said.iter().enumerate() {
        put(buf, left, foot + i as u16, room, line, loud);
    }
    if !alone {
        put(buf, right - width(keys), foot, width(keys), keys, muted);
    }
    for i in 0..w {
        put(buf, x + i, foot - 1, 1, HLINE, hairline);
    }

    // What is between: what the system has to say, then the rows.
    let mut y = area.y + 3;
    let end = foot - 1;
    for line in st.notices.iter().flat_map(|n| wrap(&safe(n), room, FOOTER_MAX)) {
        if y + 4 < end {
            y = put_line(buf, (left, y), room, &line, plain.add_modifier(Modifier::BOLD));
        }
    }
    // The first time there is nothing to show under an empty line: then the keys are there.
    let first = st.rows.is_empty() && st.text.trim().is_empty();
    if first {
        y = put_line(buf, (left, y), room, "Type the name of a program, a view, or what the system should do.", plain) + 1;
    }
    if st.help || first {
        for (keys, what) in state::help(Some("hide")) {
            if y < end {
                put(buf, left, y, 16, &keys::on_desktop(keys), plain);
                put(buf, left + 17, y, room - 17, &fit(&what, room - 17), muted);
                y += 1;
            }
        }
        return cursor;
    }
    if st.rows.is_empty() {
        put(buf, left, y, room, "no match", muted);
        return cursor;
    }
    let name_w = st.rows.iter().map(|(h, _)| width(&safe(&h.row.name))).max().unwrap_or(0).clamp(NAME_MIN, NAME_MAX);
    // With less room than rows, the last ones shown end with the selected one.
    let lines = (end - y).min(CARD_LIST);
    let separate = st.rows.len() > 1 && st.rows.last().is_some_and(|(h, _)| h.row.kind == Kind::Agent) && st.rows.len() < lines as usize;
    let skip = (st.selected + 1).saturating_sub(lines as usize);
    for (i, (hit, _)) in st.rows.iter().enumerate().skip(skip) {
        if y >= end {
            break;
        }
        if separate && i + 1 == st.rows.len() {
            for x in left..right {
                put(buf, x, y, 1, HLINE, hairline);
            }
            y += 1;
        }
        let ground = if i == st.selected { plain.bg(SELECTED) } else { plain };
        // On the selected row every text has the colour of the text (contrast), and the letters
        // that were typed are underlined; on the others they have the accent.
        let (second, matched) = if i == st.selected {
            fill(buf, Rect::new(x + 1, y, w - 2, 1), ground);
            put(buf, x + 1, y, 1, "\u{258e}", ground.patch(fin(0)));
            (ground, ground.add_modifier(Modifier::BOLD | Modifier::UNDERLINED))
        } else {
            (muted, accent.add_modifier(Modifier::BOLD))
        };
        let key = format!("Alt+{}", i + 1);
        let key_x = right - 5;
        put(buf, key_x, y, 5, &key, second);
        let kind = fit(&safe(&state::kind_text(&hit.row)), KIND + 3);
        let kind_x = key_x - 2 - width(&kind);
        put(buf, kind_x, y, width(&kind), &kind, second);
        // The name ends two cells before the kind: where its column does not fit there is no
        // description, and then it is the name that is cut.
        name(buf, (left, y), name_w.min(kind_x.saturating_sub(left + 2)), &hit.row.name, &marked(st, i), (ground, matched));
        let desc_x = left + name_w + 2;
        if desc_x + 2 < kind_x {
            put(buf, desc_x, y, kind_x - 2 - desc_x, &fit(&safe(&hit.row.description), kind_x - 2 - desc_x), second);
        }
        y += 1;
    }
    cursor
}

/// A line of text; the row after it.
fn put_line(buf: &mut Buffer, at: (u16, u16), max: u16, text: &str, style: Style) -> u16 {
    put(buf, at.0, at.1, max, text, style);
    at.1 + 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::{Row, Target};
    use crate::rank::Hit;
    use crate::resolve::Action;
    use view_core::commands::Target as Package;

    const SHORT: &str = "diff";
    const LONG: &str = "abcdefghijklmnopqrstuvwxyz1234";
    /// 15 characters of two cells each.
    const WIDE: &str = "\u{65e5}\u{672c}\u{8a9e}\u{65e5}\u{672c}\u{8a9e}\u{65e5}\u{672c}\u{8a9e}\u{65e5}\u{672c}\u{8a9e}\u{65e5}\u{672c}\u{8a9e}";
    /// The fin's mark at the left edge of the selected row.
    const CHOSEN: &str = "\u{258e}";

    fn program(name: &str) -> Row {
        Row::new(Kind::Program, name, "Synthetic program", false, Target::Program { path: "/usr/bin/example".into() })
    }

    /// The kinds by their length: `program`, `install . apk`, and one that is itself cut.
    fn rows(name: &str) -> [Row; 3] {
        let install = |user| Row::new(Kind::Install, name, "Synthetic program", user, Target::Install(Package::Apk { package: "example".into(), sandbox: false }));
        [program(name), install(false), install(true)]
    }

    fn state(rows: impl IntoIterator<Item = Row>) -> State {
        let mut st = State::new(false, false);
        st.text = "zz".into();
        st.rows = rows.into_iter().map(|row| (Hit { row, class: None }, Ok(Action::Run { argv: vec!["/usr/bin/example".into()], terminal: true, confirm: false }))).collect();
        st
    }

    /// The card `w` cells wide, by rows of the screen. A character of two cells is there once.
    fn drawn(st: &State, w: u16) -> Vec<String> {
        let area = Rect::new(0, 0, w, CARD.1);
        let mut buf = Buffer::empty(area);
        card(&mut buf, area, st, "");
        let text = |y| {
            let (mut x, mut out) = (0, String::new());
            while x < w {
                out.push_str(buf[(x, y)].symbol());
                x += width(buf[(x, y)].symbol()).max(1);
            }
            out
        };
        (0..area.height).map(text).collect()
    }

    /// `s` and the blanks up to `cells`.
    fn pad(s: &str, cells: u16) -> String {
        format!("{s}{}", " ".repeat(cells.checked_sub(width(s)).unwrap_or_else(|| panic!("{s:?} is wider than {cells}")) as usize))
    }

    /// At every width, for every kind, selected or not: the kind and the shortcut are whole, two
    /// cells are free before each, the name has all the room there is up to its column, and the
    /// description is there only beside a name that has its whole column.
    #[test]
    fn card_a_name_ends_two_cells_before_the_kind() {
        for name in [SHORT, LONG, WIDE] {
            let column = width(name).clamp(NAME_MIN, NAME_MAX);
            for w in BOX_MIN_W..=WIDTH {
                let mut st = state(rows(name));
                for selected in 0..3 {
                    st.selected = selected;
                    let got = drawn(&st, w);
                    for (i, kind) in ["program", "install \u{b7} apk", "install \u{b7} apk \u{b7}..."].iter().enumerate() {
                        let mark = if i == selected { CHOSEN } else { " " };
                        let tail = format!("  {kind}  Alt+{}   ", i + 1);
                        let room = w - 3 - width(&tail);
                        let about = room.saturating_sub(column + 2);
                        let said = if about > 0 { format!("{}  {}", pad(&fit(name, column), column), fit("Synthetic program", about)) } else { fit(name, column.min(room)) };
                        assert_eq!(got[3 + i], format!(" {mark} {}{tail}", pad(&said, room)), "{name}, {w} cells, row {i}, selected {selected}");
                    }
                }
            }
        }
    }

    /// The same as it reads, at the widths where something changes.
    #[test]
    fn card_a_long_name_as_it_reads() {
        let long = state([program(LONG)]);
        for (w, want) in [
            (44, " \u{258e} abcdefghijklmnopqrs...  program  Alt+1   "),
            (47, " \u{258e} abcdefghijklmnopqrstuv...  program  Alt+1   "),
            (48, " \u{258e} abcdefghijklmnopqrstuvw...  program  Alt+1   "),
            (49, " \u{258e} abcdefghijklmnopqrstuvwx...  program  Alt+1   "),
            (50, " \u{258e} abcdefghijklmnopqrstuvwxy...  program  Alt+1   "),
            (76, " \u{258e} abcdefghijklmnopqrstuvwxy...  Synthetic program         program  Alt+1   "),
        ] {
            assert_eq!(drawn(&long, w)[3], want, "{w} cells");
        }
        // Two cells a character: where the last one has room for half of it, a cell stays free.
        let wide = state([program(WIDE)]);
        let of = |n: usize| WIDE.chars().take(n).collect::<String>();
        assert_eq!(drawn(&wide, 44)[3], format!(" \u{258e} {}...   program  Alt+1   ", of(9)));
        assert_eq!(drawn(&wide, 45)[3], format!(" \u{258e} {}...  program  Alt+1   ", of(10)));
    }

    /// A combining character takes no cell: 20 letters with one each are 20 cells, not 40.
    #[test]
    fn card_a_combining_character_takes_no_cell() {
        let st = state([program(&"e\u{301}".repeat(20))]);
        for w in BOX_MIN_W..=WIDTH {
            let got = drawn(&st, w)[3].replace('\u{301}', "");
            assert!(got.starts_with(&format!(" \u{258e} {}  ", "e".repeat(20))) && got.ends_with("  program  Alt+1   "), "{w} cells: {got}");
        }
        let st = state([program(&"e\u{301}".repeat(30))]);
        assert_eq!(drawn(&st, 44)[3].replace('\u{301}', ""), format!(" \u{258e} {}...  program  Alt+1   ", "e".repeat(19)));
    }

    /// Too small for the card: the line, the name and the kind, what Enter does, one line each.
    #[test]
    fn card_the_narrow_fallback_is_as_it_was() {
        for name in [SHORT, LONG, WIDE] {
            let got = drawn(&state([program(name)]), BOX_MIN_W - 1);
            assert_eq!(got[..3].iter().map(|l| l.trim_end()).collect::<Vec<_>>(), ["> zz", &format!("{name}  program"), "Enter  run /usr/bin/example"]);
            assert!(got[3..].iter().all(|l| l.trim().is_empty()));
        }
    }
}
