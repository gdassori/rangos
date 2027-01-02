//! Pixels of the surface skin in the Raft look (D08.10, T08.24): a pill for the typed line lies on
//! a round body with the rows, and the status fields are a bubble below it. One edge, no shadow,
//! nothing behind a text but one flat colour; the fin is in one place, the ring of the field.
//! A pure function of the core `State`, the `Palette`, the `Fonts` and the motion progress.
//! Places are in points; the picture has `scale` pixels for each of them.
use crate::draw::{wrap, FOOTER_MAX};
use crate::index::Kind;
use crate::keys;
use crate::matcher::{self, Class};
use crate::state::{self, State};
use crate::surface::font::{Face, Fonts};
use crate::surface::palette::{Palette, Rgb};

/// The body, and the room around it that the rise of a show needs.
const BODY_W: f32 = 700.0;
const MARGIN: f32 = 8.0;
/// The width of the surface. Its height is that of the screen.
pub const SURFACE_W: u32 = (BODY_W + 2.0 * MARGIN) as u32;
const BODY_R: f32 = 28.0;
const FIELD_W: f32 = 460.0;
const FIELD_H: f32 = 56.0;
/// How far the field lies over the body, and from its lower edge to the first row.
const OVERLAP: f32 = 20.0;
const PAD: f32 = 10.0;
const ROW_H: f32 = 44.0;
/// Above the row of the agent.
const ASK_GAP: f32 = 8.0;
const FOOT_H: f32 = 44.0;
const FOOT_PAD: f32 = 6.0;
/// The bubble of the status fields, and its distance from the bottom of the screen.
const STATUS_H: f32 = 34.0;
const STATUS_UP: f32 = 16.0;
/// Where the field is on a screen of 720 points, as a part of its height.
const TOP: f32 = 150.0 / 720.0;
/// The rows the body has room for at least and at most.
const ROWS: (usize, usize) = (6, 9);
/// A line of what the system has to say: its height, its text, and the characters that fit.
const NOTICE_H: f32 = 22.0;
const NOTICE_TEXT: f32 = 13.0;
/// Lines of them at most.
const NOTICES: usize = 6;
const NOTICE_MAX: u16 = 80;
const EDGE: f32 = 1.5;
const DOT: f32 = 10.0;
/// From the left edge of a row: its dot, its name, its description.
const DOT_X: f32 = 22.0;
const NAME_X: f32 = 40.0;
const NAME_W: f32 = 168.0;

/// A rectangle: left, top, width, height.
pub type Rect = (f32, f32, f32, f32);

/// Where everything of one frame is. The field never moves when the number of rows does.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub field: Rect,
    pub body: Rect,
    pub rows: Vec<Rect>,
    /// Between the field and the rows: what the system has to say, and where each line is.
    pub notices: Vec<(f32, String)>,
    /// The top of the bubble with the status fields.
    pub status: f32,
    /// Points of the surface for one of the numbers above: under 1 on a screen too low for them.
    pub zoom: f32,
}

/// The rows on the card: those of the list, or the keys when they are asked for.
fn shown(st: &State) -> usize {
    if st.help { keys::KEYS.len() } else { st.rows.len() }.min(ROWS.1)
}

fn body_h(rows: usize) -> f32 {
    OVERLAP + PAD + rows.clamp(ROWS.0, ROWS.1) as f32 * ROW_H + ASK_GAP + FOOT_H + FOOT_PAD
}

impl Layout {
    /// `high`: the points from the top of the screen to its bottom, which is the height of the surface.
    pub fn of(st: &State, high: u32, rise: i32) -> Layout {
        let mut said: Vec<String> = st.notices.iter().flat_map(|n| wrap(&view_core::sanitize::line(n), NOTICE_MAX, FOOTER_MAX)).collect();
        // More would make everything small on a low screen.
        if said.len() > NOTICES {
            let more = said.len() + 1 - NOTICES;
            said.truncate(NOTICES - 1);
            said.push(format!("and {more} more lines"));
        }
        let above = if said.is_empty() { 0.0 } else { said.len() as f32 * NOTICE_H + PAD };
        // The longest list with the bubble below it.
        let most = FIELD_H - OVERLAP + above + body_h(ROWS.1) + PAD + STATUS_H + STATUS_UP;
        let zoom = (high as f32 / (most + MARGIN)).clamp(0.1, 1.0);
        let high = high as f32 / zoom;
        let top = (high * TOP).min(high - most).floor() + rise as f32;
        let left = (SURFACE_W as f32 / zoom - BODY_W) / 2.0;
        let n = shown(st);
        let body = (left, top + FIELD_H - OVERLAP, BODY_W, above + body_h(n));
        let notices = said.into_iter().enumerate().map(|(i, line)| (top + FIELD_H + PAD + (i as f32 + 0.5) * NOTICE_H, line)).collect();
        let list = top + FIELD_H + PAD + above;
        let rows = (0..n)
            .map(|i| {
                let ask = !st.help && st.rows[i].0.row.kind == Kind::Agent;
                (left + PAD, list + i as f32 * ROW_H + if ask { ASK_GAP } else { 0.0 }, BODY_W - 2.0 * PAD, ROW_H)
            })
            .collect();
        let field = (left + (BODY_W - FIELD_W) / 2.0, top, FIELD_W, FIELD_H);
        Layout { field, body, rows, notices, status: high - STATUS_UP - STATUS_H, zoom }
    }

    /// The row at a place of the surface, or `None` beside them. The keys of the help are no rows
    /// to click.
    pub fn row_at(&self, st: &State, (x, y): (f32, f32)) -> Option<usize> {
        if st.help {
            return None;
        }
        let (x, y) = (x / self.zoom, y / self.zoom);
        self.rows.iter().position(|r| x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3)
    }

    /// The field and the body, in whole points of the surface (F173): a click beside them is none of
    /// the launcher's.
    pub fn input(&self) -> [(i32, i32, i32, i32); 2] {
        [self.field, self.body].map(|r| {
            let (x0, y0) = ((r.0 * self.zoom).floor(), (r.1 * self.zoom).floor());
            let (x1, y1) = (((r.0 + r.2) * self.zoom).ceil(), ((r.1 + r.3) * self.zoom).ceil());
            (x0 as i32, y0 as i32, (x1 - x0) as i32, (y1 - y0) as i32)
        })
    }
}

/// The canvas for a surface of `size` points.
pub fn canvas(size: (u32, u32), scale: f32) -> Canvas {
    let of = |points: u32| ((points as f32 * scale).round() as usize).max(1);
    Canvas::new(of(size.0), of(size.1))
}

/// Motion progress at one frame (D08.10, "Motion": 120 ms fade + 8 px rise, 80 ms selection).
#[derive(Debug, Clone, Copy)]
pub struct Motion {
    /// 0..255 opacity of the picture as a whole.
    pub alpha: u8,
    /// Pixels above the final place: 8 at the start of a show, 0 when settled.
    pub rise: i32,
    /// Where the selection bar was, in rows, for the 80 ms slide.
    pub from_row: f32,
    /// 0..1 progress of the selection slide.
    pub progress: f32,
}

impl Motion {
    /// Settled: no animation, or reduced motion (`motion_ms = 0`).
    pub fn still() -> Motion {
        Motion { alpha: 255, rise: 0, from_row: 0.0, progress: 1.0 }
    }
}

/// A surface in `wl_shm`'s ARGB8888 format, top to bottom. Alpha 0 outside the
/// shapes: the compositor blends it over whatever window is below.
pub struct Canvas {
    pub px: Vec<u32>,
    pub w: usize,
    pub h: usize,
}

impl Canvas {
    pub fn new(w: usize, h: usize) -> Canvas {
        Canvas { px: vec![0; w * h], w, h }
    }

    /// Source-over blend of `rgb` at `alpha` onto one pixel.
    pub fn blend(&mut self, x: usize, y: usize, rgb: Rgb, alpha: u8) {
        let Some(at) = y.checked_mul(self.w).and_then(|r| r.checked_add(x)) else { return };
        let Some(px) = self.px.get_mut(at) else { return };
        let over = (rgb.0 as u32) << 16 | (rgb.1 as u32) << 8 | rgb.2 as u32;
        let a = alpha as u32;
        if a == 0 {
            return;
        }
        let under = *px;
        if a == 255 {
            *px = 0xff00_0000 | over;
            return;
        }
        let old = (under >> 24) & 255;
        let out = |shift: u32| { (((over >> shift) & 255) * a + ((under >> shift) & 255) * (255 - a) + 127) / 255 << shift };
        let na = a + old * (255 - a) / 255;
        *px = na << 24 | out(16) | out(8) | out(0);
    }
}

/// Signed distance from a rounded rectangle's edge: inside is negative.
fn round_rect(x: f32, y: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> f32 {
    let cx = (x0 + x1) / 2.0;
    let cy = (y0 + y1) / 2.0;
    let qx = (x - cx).abs() - (x1 - x0) / 2.0 + r;
    let qy = (y - cy).abs() - (y1 - y0) / 2.0 + r;
    (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r
}

/// One colour of the fin at `t` in 0..1, from the palette's three stops (solid in high contrast).
fn fin(p: &Palette, t: f32) -> Rgb {
    if !p.gradient {
        return p.accent;
    }
    let mix = |a: Rgb, b: Rgb, t: f32| {
        let of = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        (of(a.0, b.0), of(a.1, b.1), of(a.2, b.2))
    };
    if t < 0.5 { mix(p.accent, p.fin_middle, t * 2.0) } else { mix(p.fin_middle, p.fin_end, t * 2.0 - 1.0) }
}

/// What draws on the canvas in points.
struct Pen<'a> {
    c: &'a mut Canvas,
    fonts: &'a Fonts,
    s: f32,
}

impl Pen<'_> {
    /// A rounded rectangle, filled, with an edge inside it. `colour`: of the fill and of the edge at
    /// a part of the width. The corners are smooth: a pixel on the line has a part of the colour.
    fn shape(&mut self, r: Rect, radius: f32, fill: Option<Rgb>, edge: Option<(f32, &dyn Fn(f32) -> Rgb)>) {
        let s = self.s;
        let (x0, y0, x1, y1) = (r.0 * s, r.1 * s, (r.0 + r.2) * s, (r.1 + r.3) * s);
        let to = |v: f32, most: usize| v.clamp(0.0, most as f32) as usize;
        for y in to(y0.floor(), self.c.h)..to(y1.ceil(), self.c.h) {
            for x in to(x0.floor(), self.c.w)..to(x1.ceil(), self.c.w) {
                let d = round_rect(x as f32 + 0.5, y as f32 + 0.5, x0, y0, x1, y1, radius * s);
                let part = |d: f32| ((0.5 - d).clamp(0.0, 1.0) * 255.0).round() as u8;
                let whole = part(d);
                if whole == 0 {
                    continue;
                }
                let inside = edge.map_or(255, |(w, _)| part(d + w * s));
                if let Some((_, colour)) = edge.filter(|_| inside < 255) {
                    let rgb = colour((x as f32 + 0.5 - x0) / (x1 - x0));
                    // Without a fill only the ring itself is drawn.
                    self.c.blend(x, y, rgb, if fill.is_some() { whole } else { whole.min(255 - inside) });
                }
                if let Some(fill) = fill {
                    self.c.blend(x, y, fill, whole.min(inside));
                }
            }
        }
    }

    fn surface(&mut self, r: Rect, radius: f32, p: &Palette) {
        let line = p.box_line;
        self.shape(r, radius, Some(p.card), Some((EDGE, &|_| line)));
    }

    fn width(&self, text: &str, size: f32, face: Face) -> f32 {
        self.fonts.width(text, size * self.s, face) / self.s
    }

    /// `text` from `x`, its capitals in the middle of `mid`. Returns where it ends.
    fn text(&mut self, x: f32, mid: f32, text: &str, size: f32, face: Face, rgb: Rgb) -> f32 {
        self.letters(x, mid, text, size, face, rgb, false)
    }

    #[allow(clippy::too_many_arguments)]
    fn letters(&mut self, x: f32, mid: f32, text: &str, size: f32, face: Face, rgb: Rgb, underline: bool) -> f32 {
        // The baseline is 0.92 of the size below the top, a capital is 0.73 of it high.
        let top = (mid + 0.365 * size - 0.92 * size) * self.s;
        self.fonts.text(self.c, (x * self.s).round() as i32, top.round() as i32, text, size * self.s, face, rgb, 255, underline);
        x + self.width(text, size, face)
    }

    /// `text`, cut with `...` at `max` points.
    fn fit(&self, text: &str, max: f32, size: f32, face: Face) -> String {
        if self.width(text, size, face) <= max {
            return text.to_string();
        }
        let mut out = String::new();
        for ch in text.chars() {
            out.push(ch);
            if self.width(&out, size, face) + self.width("...", size, face) > max {
                out.pop();
                break;
            }
        }
        out + "..."
    }

    /// The end of `text` that fits in `max` points: where the caret is, is always there.
    fn end_of<'t>(&self, text: &'t str, max: f32, size: f32, face: Face) -> &'t str {
        let mut from = text.char_indices().map(|(at, _)| at);
        loop {
            let rest = &text[from.next().unwrap_or(text.len())..];
            if rest.is_empty() || self.width(rest, size, face) <= max {
                return rest;
            }
        }
    }

    /// A key as a cap. Returns where it ends.
    fn cap(&mut self, x: f32, mid: f32, key: &str, p: &Palette) -> f32 {
        let w = self.width(key, 12.0, Face::Mono) + 14.0;
        self.shape((x, mid - 9.0, w, 18.0), 7.0, Some(p.selected), None);
        self.text(x + 7.0, mid, key, 12.0, Face::Mono, p.foreground);
        x + w
    }
}

/// The matched characters of a row's name, for the underline on the selected row.
fn marked(st: &State, i: usize) -> Vec<usize> {
    let (hit, _) = &st.rows[i];
    if !matches!(hit.class, Some(Class::Exact | Class::Prefix | Class::WordStart | Class::Subsequence)) {
        return vec![];
    }
    let q = st.query();
    let word = if hit.row.kind.takes_arguments() { q.first.to_lowercase() } else { q.whole().to_lowercase() };
    if hit.row.name.chars().count() != hit.row.lower.chars().count() {
        return vec![];
    }
    matcher::positions(&hit.row.lower, &word)
}

/// Draw one frame on the `canvas` of a surface.
pub fn frame(c: &mut Canvas, st: &State, p: &Palette, fonts: &Fonts, motion: Motion, status: &str) {
    c.px.fill(0);
    let at = Layout::of(st, (c.h as f32 / p.scale).round() as u32, motion.rise);
    let mut pen = Pen { c, fonts, s: p.scale * at.zoom };
    pen.surface(at.body, BODY_R, p);
    pen.surface(at.field, FIELD_H / 2.0, p);
    field(&mut pen, st, p, at.field);
    for (mid, line) in &at.notices {
        pen.text(at.body.0 + PAD + 18.0, *mid, line, NOTICE_TEXT, Face::MonoBold, p.foreground);
    }
    if st.help {
        for (r, (key, what)) in at.rows.iter().zip(state::help(Some("hide"))) {
            pen.text(r.0 + NAME_X, r.1 + r.3 / 2.0, &keys::on_desktop(key), 14.0, Face::Mono, p.foreground);
            pen.text(r.0 + NAME_X + NAME_W, r.1 + r.3 / 2.0, &what, 14.0, Face::Sans, p.muted);
        }
    } else if at.rows.is_empty() {
        let hint = "Type a program, a view or a command; Enter opens the selected row.";
        let list = at.notices.last().map_or(at.field.1 + FIELD_H, |(mid, _)| mid + NOTICE_H / 2.0) + PAD;
        pen.text(at.body.0 + PAD + NAME_X, list + ROW_H / 2.0, hint, 14.0, Face::Sans, p.muted);
    } else {
        rows(&mut pen, st, p, &at.rows, &motion);
    }
    footer(&mut pen, st, p, at.body);
    if !status.is_empty() {
        let line = pen.fit(&view_core::sanitize::line(status), BODY_W - 40.0, 13.0, Face::Mono);
        let w = pen.width(&line, 13.0, Face::Mono) + 40.0;
        let x = at.body.0 + (BODY_W - w) / 2.0;
        pen.surface((x, at.status, w, STATUS_H), STATUS_H / 2.0, p);
        pen.text(x + 20.0, at.status + STATUS_H / 2.0, &line, 13.0, Face::Mono, p.muted);
    }
    fade(c, motion.alpha);
}

/// The whole picture at `alpha`: shapes that lie on each other do not shine through.
fn fade(c: &mut Canvas, alpha: u8) {
    if alpha == 255 {
        return;
    }
    for px in &mut c.px {
        let of = |at: u32| ((((*px >> at) & 255) * u32::from(alpha) + 127) / 255) << at;
        *px = of(24) | of(16) | of(8) | of(0);
    }
}

/// The ring of the fin, the typed line with its caret, and what `Tab` would add.
fn field(pen: &mut Pen, st: &State, p: &Palette, r: Rect) {
    let mid = r.1 + r.3 / 2.0;
    let ring = (r.0 + 20.0, mid - 11.0, 22.0, 22.0);
    pen.shape(ring, 11.0, None, Some((3.0, &|t| fin(p, t))));
    let x = ring.0 + ring.2 + 12.0;
    let end = r.0 + r.2 - 20.0;
    let typed = view_core::sanitize::line(&st.text);
    let typed = pen.end_of(&typed, end - x - 4.0, 20.0, Face::Sans);
    let caret = pen.text(x, mid, typed, 20.0, Face::Sans, p.foreground) + 1.0;
    pen.shape((caret, mid - 12.0, 2.0, 24.0), 1.0, Some(p.accent), None);
    let ghost = st.ghost();
    if pen.width(&ghost, 20.0, Face::Sans) <= end - caret - 3.0 {
        pen.text(caret + 3.0, mid, &ghost, 20.0, Face::Sans, p.muted);
    }
}

fn rows(pen: &mut Pen, st: &State, p: &Palette, at: &[Rect], motion: &Motion) {
    let last = at.len() - 1;
    // The pill under the selected row glides from the row that was selected.
    let (from, to) = (at[(motion.from_row.max(0.0) as usize).min(last)], at[st.selected.min(last)]);
    let y = from.1 + (to.1 - from.1) * motion.progress.clamp(0.0, 1.0);
    pen.shape((to.0, y, to.2, to.3), ROW_H / 2.0, Some(p.selected), None);
    pen.shape((to.0 + DOT_X - DOT / 2.0, y + (ROW_H - DOT) / 2.0, DOT, DOT), DOT / 2.0, Some(p.accent), None);
    for (i, r) in at.iter().enumerate() {
        let (hit, _) = &st.rows[i];
        let mid = r.1 + r.3 / 2.0;
        let on = i == st.selected;
        // On the selected row every text is foreground; what was typed is underlined, not coloured.
        let small = if on { p.foreground } else { p.muted };
        let face = if on { Face::MonoBold } else { Face::Mono };
        let marks = marked(st, i);
        let name = pen.fit(&view_core::sanitize::line(&hit.row.name), NAME_W - 10.0, 15.0, face);
        let mut x = r.0 + NAME_X;
        for (j, ch) in name.chars().enumerate() {
            let found = marks.contains(&j);
            let rgb = if found && !on { p.accent } else { p.foreground };
            x = pen.letters(x, mid, ch.encode_utf8(&mut [0; 4]), 15.0, face, rgb, found && on);
        }
        let right = r.0 + r.2 - 18.0;
        let key = format!("Alt+{}", i + 1);
        pen.text(right - pen.width(&key, 12.0, Face::Mono), mid, &key, 12.0, Face::Mono, small);
        let kind = pen.fit(&view_core::sanitize::line(&state::kind_text(&hit.row)), 200.0, 13.0, Face::Sans);
        let kind_x = right - 40.0 - 18.0 - pen.width(&kind, 13.0, Face::Sans);
        pen.text(kind_x, mid, &kind, 13.0, Face::Sans, small);
        let what_x = r.0 + NAME_X + NAME_W;
        let what = pen.fit(&view_core::sanitize::line(&hit.row.description), kind_x - 12.0 - what_x, 14.0, Face::Sans);
        pen.text(what_x, mid, &what, 14.0, Face::Sans, small);
    }
}

/// What `Enter` does at the left, and the other keys at the right where there is room for them:
/// what will run is never cut for the keys.
fn footer(pen: &mut Pen, st: &State, p: &Palette, body: Rect) {
    let mid = body.1 + body.3 - FOOT_PAD - FOOT_H / 2.0;
    let (x, end) = (body.0 + PAD + 18.0, body.0 + body.2 - PAD - 18.0);
    let line = view_core::sanitize::line(&st.footer());
    let (x, line) = match line.strip_prefix("Enter  ") {
        Some(rest) => (pen.cap(x, mid, "Enter", p) + 6.0, rest),
        None => (x, line.as_str()),
    };
    let text = pen.fit(line, end - x, 13.0, Face::Sans);
    let to = pen.text(x, mid, &text, 13.0, Face::Sans, p.foreground);
    if st.help {
        return;
    }
    let keys = [("Tab", "complete"), ("Alt+Enter", "terminal"), ("Esc", "hide")];
    let wide = |pen: &Pen, (key, what): &(&str, &str)| pen.width(key, 12.0, Face::Mono) + 14.0 + 6.0 + pen.width(what, 13.0, Face::Sans);
    let all = keys.iter().map(|k| wide(pen, k)).sum::<f32>() + 12.0 * (keys.len() - 1) as f32;
    let mut x = end - all;
    if x < to + 16.0 {
        return;
    }
    for (key, what) in keys {
        x = pen.cap(x, mid, key, p) + 6.0;
        x = pen.text(x, mid, what, 13.0, Face::Sans, p.muted) + 12.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::{Row, Target};
    use crate::rank::Hit;
    use crate::resolve::Action;

    pub fn list(names: &[&str], ask: bool) -> State {
        let run = || Ok(Action::Run { argv: vec!["/bin/x".into()], terminal: true, confirm: false });
        let mut st = State::default();
        st.rows = names.iter().map(|name| {
            let row = Row::new(Kind::Program, *name, "What it is", false, Target::Program { path: format!("/bin/{name}") });
            (Hit { row, class: Some(Class::Prefix) }, run())
        }).collect();
        if ask {
            st.rows.push((Hit { row: Row::new(Kind::Agent, "Ask one", "di", false, Target::Agent), class: None }, run()));
        }
        st
    }

    /// Fonts where the desktop has them, or those of the machine the tests run on.
    fn fonts() -> Option<Fonts> {
        let dirs = [crate::surface::palette::font_dir(), "/usr/share/fonts/truetype/dejavu".into()];
        let found = dirs.iter().find_map(|dir| Fonts::load(dir).ok());
        if found.is_none() {
            eprintln!("skipped: no DejaVu fonts here");
        }
        found
    }

    #[test]
    fn places_on_the_screen_of_the_drawing() {
        let six = Layout::of(&list(&["a", "b", "c", "d", "e"], true), 800, 0);
        assert_eq!((six.field.2, six.field.3, six.body.2, six.body.3), (460.0, 56.0, 700.0, 352.0));
        assert_eq!((six.field.1, six.body.1), (166.0, 202.0));
        assert_eq!(six.rows[0].1, six.field.1 + 56.0 + 10.0);
        assert_eq!(six.rows[5].1 - six.rows[4].1, 52.0, "room above the row of the agent");
        assert_eq!(six.status, 750.0);
        // Another number of rows moves nothing that was there.
        for n in [0, 1, 7, 9] {
            let other = Layout::of(&list(&["a"; 9][..n], false), 800, 0);
            assert_eq!((other.field, other.body.1), (six.field, six.body.1));
            assert_eq!(other.body.3, 352.0 + 44.0 * n.saturating_sub(6) as f32);
        }
    }

    #[test]
    fn the_longest_list_and_the_bubble_fit_on_every_screen() {
        let st = list(&["a"; 9], false);
        for high in [300, 400, 540, 600, 720, 768, 800, 1080, 2160] {
            let at = Layout::of(&st, high, 0);
            assert!(at.field.1 >= 0.0 && at.body.1 + at.body.3 < at.status, "{high}: {at:?}");
            assert!((at.status + STATUS_H + STATUS_UP) * at.zoom <= high as f32 + 0.01, "{high}: {at:?}");
            assert!(at.body.0 * at.zoom >= MARGIN - 0.01);
            assert_eq!(at.zoom < 1.0, high < 588, "{high}");
        }
    }

    #[test]
    fn what_the_system_has_to_say_is_whole_above_the_rows() {
        let mut st = list(&["a"; 9], false);
        let plain = Layout::of(&st, 800, 0);
        st.notices = vec!["The disk is almost full".into(), "x".repeat(150)];
        for high in [400, 720, 800] {
            let at = Layout::of(&st, high, 0);
            assert_eq!(at.notices.iter().map(|(_, l)| l.len()).collect::<Vec<_>>(), [23, 80, 70]);
            assert!(at.notices[0].0 > at.field.1 + FIELD_H && at.notices[2].0 + NOTICE_H / 2.0 <= at.rows[0].1);
            assert!(at.body.1 + at.body.3 < at.status && at.field.1 >= 0.0, "{high}");
            assert_eq!(at.row_at(&st, (300.0, at.notices[1].0 * at.zoom)), None);
        }
        st.notices = vec!["low".into(); 20];
        let at = Layout::of(&st, 800, 0);
        assert_eq!((at.notices.len(), at.notices[5].1.as_str(), at.zoom), (6, "and 15 more lines", 1.0));
        assert!(plain.notices.is_empty() && plain.rows[0].1 == plain.field.1 + FIELD_H + PAD);
        let Some(fonts) = fonts() else { return };
        assert!(fonts.width("x", NOTICE_TEXT, Face::MonoBold) * f32::from(NOTICE_MAX) <= BODY_W - 2.0 * (PAD + 18.0));
    }

    #[test]
    fn a_place_is_a_row_only_where_the_row_is_drawn() {
        let mut st = list(&["a", "b"], true);
        for high in [400, 800] {
            let at = Layout::of(&st, high, 0);
            let mid = |r: Rect| ((r.0 + r.2 / 2.0) * at.zoom, (r.1 + r.3 / 2.0) * at.zoom);
            for (i, r) in at.rows.iter().enumerate() {
                assert_eq!(at.row_at(&st, mid(*r)), Some(i));
            }
            assert_eq!(at.row_at(&st, mid(at.field)), None, "the field");
            assert_eq!(at.row_at(&st, (at.rows[0].0 * at.zoom - 2.0, mid(at.rows[0]).1)), None, "beside the row");
            assert_eq!(at.row_at(&st, (mid(at.rows[2]).0, (at.rows[2].1 - 4.0) * at.zoom)), None, "above the row of the agent");
            assert_eq!(at.row_at(&st, (mid(at.rows[2]).0, (at.rows[2].1 + ROW_H + 4.0) * at.zoom)), None, "the foot");
        }
        // At the start of a show everything is 8 points lower, and so is what a click finds.
        let (still, low) = (Layout::of(&st, 800, 0), Layout::of(&st, 800, 8));
        let y = still.rows[1].1 + 4.0;
        assert_eq!((still.row_at(&st, (300.0, y)), low.row_at(&st, (300.0, y))), (Some(1), Some(0)));
        st.help = true;
        assert_eq!(Layout::of(&st, 800, 0).rows.len(), keys::KEYS.len());
        assert_eq!(Layout::of(&st, 800, 0).row_at(&st, (300.0, y)), None, "the keys are no rows");
    }

    #[test]
    fn the_input_region_is_the_field_and_the_body() {
        let [field, body] = Layout::of(&list(&["a"; 3], false), 800, 0).input();
        assert_eq!(field, (128, 166, 460, 56));
        assert_eq!(body, (8, 202, 700, 352));
        assert_eq!(Layout::of(&list(&["a"; 3], false), 800, 8).input()[1].1, 210);
        let small = Layout::of(&list(&["a"; 9], false), 302, 0).input()[1];
        assert_eq!(small.2, 360, "{small:?}");
    }

    fn at(c: &Canvas, x: f32, y: f32) -> u32 {
        c.px[y as usize * c.w + x as usize]
    }

    #[test]
    fn the_shapes_are_round_have_one_edge_and_nothing_around_them() {
        let Some(fonts) = fonts() else { return };
        let st = list(&["alpha", "beta"], true);
        let rgb = |c: Rgb| u32::from_be_bytes([255, c.0, c.1, c.2]);
        for scale in [1.0, 2.0] {
            let p = Palette { scale, ..Palette::default() };
            let mut c = canvas((SURFACE_W, 800), scale);
            frame(&mut c, &st, &p, &fonts, Motion::still(), "net:up");
            let l = Layout::of(&st, 800, 0);
            let see = |x: f32, y: f32| at(&c, x * scale, y * scale);
            for r in [l.field, l.body] {
                assert_eq!(see(r.0 + 2.0, r.1 + 2.0), 0, "a corner of the field or of the body is clear");
            }
            assert_eq!(see(l.body.0 + 2.0, l.body.1 + l.body.3 - 3.0), 0);
            assert_eq!(see(l.body.0 - 3.0, l.body.1 + 100.0), 0, "no shadow beside the body");
            assert_eq!(see(l.field.0 + 230.0, l.field.1 + 0.5), rgb(p.box_line), "the edge of the field");
            assert_eq!(see(l.field.0 + 230.0, l.field.1 + FIELD_H - 1.0), rgb(p.box_line), "and where it lies on the body");
            assert_eq!(see(l.body.0 + 300.0, l.body.1 + 10.0), rgb(p.card), "the field hides the edge of the body");
            assert_eq!(see(l.body.0 + 30.0, l.body.1 + 10.0), rgb(p.card));
            let first = l.rows[0];
            assert_eq!(see(first.0 + DOT_X, first.1 + ROW_H / 2.0), rgb(p.accent), "the dot of the selected row");
            assert_eq!(see(first.0 + 300.0, first.1 + 3.0), rgb(p.selected));
            assert_eq!(see(l.rows[1].0 + DOT_X, l.rows[1].1 + ROW_H / 2.0), rgb(p.card), "no dot on another row");
            assert_eq!(see(358.0, l.status + 4.0), rgb(p.card), "the bubble of the status fields");
            assert_eq!(see(300.0, l.status + 17.0), 0, "which is only as wide as its text");
        }
    }

    #[test]
    fn a_frame_on_its_way_shines_through_as_a_whole() {
        let Some(fonts) = fonts() else { return };
        let p = Palette::default();
        let st = list(&["alpha"], false);
        let mut c = canvas((SURFACE_W, 800), 1.0);
        frame(&mut c, &st, &p, &fonts, Motion { alpha: 128, ..Motion::still() }, "");
        let l = Layout::of(&st, 800, 0);
        let (one, two) = (at(&c, l.body.0 + 30.0, l.body.1 + 10.0), at(&c, l.field.0 + 200.0, l.field.1 + 50.0));
        assert_eq!(one >> 24, 128);
        assert_eq!(one, two, "the field does not lie twice on the body");
        assert!(c.px.iter().all(|px| [16, 8, 0].iter().all(|at| (px >> at) & 255 <= px >> 24)), "premultiplied");
    }

    #[test]
    fn a_long_line_shows_its_end_and_what_runs_is_not_cut_for_the_keys() {
        let Some(fonts) = fonts() else { return };
        let mut c = canvas((SURFACE_W, 800), 1.0);
        let pen = Pen { c: &mut c, fonts: &fonts, s: 1.0 };
        let long = "systemctl-like --with --many --options and-a-last-word";
        let end = pen.end_of(long, 380.0, 20.0, Face::Sans);
        assert!(long.ends_with(end) && end.len() < long.len() && end.ends_with("last-word"));
        assert!(pen.width(end, 20.0, Face::Sans) <= 380.0);
        assert_eq!(pen.end_of("short", 380.0, 20.0, Face::Sans), "short");
        assert_eq!(pen.fit("short", 380.0, 13.0, Face::Sans), "short");
        assert!(pen.fit(long, 100.0, 13.0, Face::Sans).ends_with("..."));
    }

    #[test]
    fn the_fin_has_its_three_colours() {
        let p = Palette::default();
        assert_eq!([fin(&p, 0.0), fin(&p, 0.5), fin(&p, 1.0)], [p.accent, p.fin_middle, p.fin_end]);
        assert_eq!(fin(&Palette { gradient: false, ..p.clone() }, 1.0), p.accent);
    }

    /// What is written and what has to be seen, on what lies behind it (D08.7): 7:1 and 3:1.
    #[test]
    fn every_two_colours_that_meet_can_be_told_apart() {
        let text = include_str!("../../../../cli/data/theme.palette");
        let light = |c: Rgb| {
            let of = |v: u8| {
                let v = f64::from(v) / 255.0;
                if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * of(c.0) + 0.7152 * of(c.1) + 0.0722 * of(c.2)
        };
        for theme in ["os-dark", "os-light", "high-contrast"] {
            let tokens = text.split_once(&format!("[{theme}]")).unwrap().1.split('[').next().unwrap();
            let of = |name: &str| {
                let value = tokens.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix('='));
                crate::surface::palette::hex(value.unwrap().trim()).unwrap()
            };
            let ratio = |a: &str, b: &str| {
                let (a, b) = (light(of(a)), light(of(b)));
                (a.max(b) + 0.05) / (a.min(b) + 0.05)
            };
            for (ink, on) in [("foreground", "card"), ("foreground", "selected"), ("muted", "card"), ("accent", "card")] {
                assert!(ratio(ink, on) >= 7.0, "{theme}: {ink} on {on}: {:.2}", ratio(ink, on));
            }
            for (ink, on) in [("box_line", "card"), ("accent", "selected"), ("fin_middle", "card"), ("fin_end", "card")] {
                assert!(ratio(ink, on) >= 3.0, "{theme}: {ink} on {on}: {:.2}", ratio(ink, on));
            }
        }
    }

    /// Pictures to look at: `LOOK=<directory> cargo test --features surface pictures -- --ignored`.
    #[test]
    #[ignore = "makes pictures for a person to look at"]
    fn pictures() {
        let (Some(fonts), Some(dir)) = (fonts(), std::env::var_os("LOOK")) else { return };
        let run = || Ok(Action::Run { argv: vec!["/usr/bin/diff".into()], terminal: true, confirm: false });
        let row = |name: &str, what: &str| {
            let row = Row::new(Kind::Program, name, what, false, Target::Program { path: format!("/usr/bin/{name}") });
            (Hit { row, class: Some(Class::Prefix) }, run())
        };
        let mut st = list(&[], true);
        st.text = "di".into();
        let agent = st.rows.remove(0);
        st.rows = vec![row("diff", "Compare files line by line"), row("dig", "DNS lookup utility"),
            row("difftastic-with-a-long-name", "A structural diff that understands the syntax of many languages and says so at length"),
            row("Disk", "Usage per filesystem"), row("Display", "Scale and brightness"), agent];
        let json = include_str!("../../../../cli/data/theme.palette");
        for (name, selected, help) in [("os-dark", 0, false), ("os-light", 2, false), ("high-contrast", 5, false), ("os-dark", 0, true)] {
            let part = json.split_once(&format!("[{name}]")).unwrap().1.split('[').next().unwrap();
            let of = |t: &str| crate::surface::palette::hex(part.lines().find_map(|l| l.strip_prefix(t)?.strip_prefix('=')).unwrap().trim()).unwrap();
            let p = Palette { gradient: name != "high-contrast", background: of("background"), foreground: of("foreground"), accent: of("accent"), card: of("card"),
                selected: of("selected"), box_line: of("box_line"), muted: of("muted"), fin_middle: of("fin_middle"), fin_end: of("fin_end"), ..Palette::default() };
            (st.selected, st.help) = (selected, help);
            let mut c = canvas((SURFACE_W, 720), 1.0);
            frame(&mut c, &st, &p, &fonts, Motion::still(), "agent:claude   net:wifi home 72%   bat:87%+   10:42");
            let mut out = format!("P6 {} {} 255\n", c.w, c.h).into_bytes();
            for px in &c.px {
                let keep = 255 - (px >> 24);
                let back = [u32::from(p.background.0), u32::from(p.background.1), u32::from(p.background.2)];
                out.extend([16, 8, 0].iter().zip(back).map(|(at, b)| (((px >> at) & 255) + b * keep / 255) as u8));
            }
            std::fs::write(std::path::Path::new(&dir).join(format!("{name}{}.ppm", if help { "-help" } else { "" })), out).unwrap();
        }
    }
}
