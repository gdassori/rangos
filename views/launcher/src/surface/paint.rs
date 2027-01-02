//! Pixels of the surface skin (D08.10, "Look"): 680 px card, 14 px corners, 1 px hairline,
//! the client's own soft shadow, the fin, rows of 42 px, and the configured palette.
//! A pure function of the core `State`, the `Palette`, the `Fonts` and the motion progress.
use crate::matcher::{self, Class};
use crate::state::{self, State};
use crate::surface::font::Fonts;
use crate::surface::palette::{Palette, Rgb};
use crate::surface::{CARD_W, HAIRLINE, MARGIN, RADIUS, ROW_H};

/// Motion progress at one frame (D08.10, "Motion": 120 ms fade + 8 px rise, 80 ms selection).
#[derive(Debug, Clone, Copy)]
pub struct Motion {
    /// 0..255 opacity of the card and everything on it.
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

/// A surface in `wl_shm`'s ARGB8888 format, top to bottom. Alpha 0 outside the card and
/// its shadow: the compositor blends it over whatever window is below.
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
    let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
    if t < 0.5 {
        let _ = t * 2.0;
        (mix(p.accent.0, p.fin_middle.0), mix(p.accent.1, p.fin_middle.1), mix(p.accent.2, p.fin_middle.2))
    } else {
        let _ = (t - 0.5) * 2.0;
        (mix(p.fin_middle.0, p.fin_end.0), mix(p.fin_middle.1, p.fin_end.1), mix(p.fin_middle.2, p.fin_end.2))
    }
}

/// A filled rounded rectangle with an optional 1 px hairline in `line`.
fn rounded(c: &mut Canvas, x0: f32, y0: f32, x1: f32, y1: f32, r: f32, fill: Rgb, line: Option<(Rgb, f32)>, a: u8) {
    let ax0 = x0.max(0.0) as usize;
    let ay0 = y0.max(0.0) as usize;
    let ax1 = x1.min(c.w as f32) as usize;
    let ay1 = y1.min(c.h as f32) as usize;
    for y in ay0..ay1 {
        for x in ax0..ax1 {
            let d = round_rect(x as f32 + 0.5, y as f32 + 0.5, x0, y0, x1, y1, r);
            if d <= 0.0 {
                let rgb = match line {
                    Some((lc, w)) if d > -w => lc,
                    _ => fill,
                };
                c.blend(x, y, rgb, a);
            }
        }
    }
}

/// The shadow the client draws underneath the card (sway draws none).
fn shadow(c: &mut Canvas, x0: f32, y0: f32, x1: f32, y1: f32, r: f32, reach: f32, a: u8) {
    let sx0 = (x0 - reach).max(0.0) as usize;
    let sy0 = (y0 - reach).max(0.0) as usize;
    let sx1 = (x1 + reach).min(c.w as f32) as usize;
    let sy1 = (y1 + reach + reach * 0.4).min(c.h as f32) as usize;
    for y in sy0..sy1 {
        for x in sx0..sx1 {
            let d = round_rect(x as f32 + 0.5, y as f32 + 0.5, x0, y0, x1, y1, r);
            if d > 0.0 {
                let fall = (1.0 - (d / reach).min(1.0)).powi(2);
                let alpha = ((a as f32 * fall) as u32).min(255) as u8;
                if alpha > 0 {
                    c.blend(x, y, (0, 0, 0), alpha);
                }
            }
        }
    }
}

/// The prompt chevron in three fin stops, drawn as two thick lines.
fn chevron(c: &mut Canvas, x: i32, y: i32, s: f32, p: &Palette, a: u8) {
    let steps = (18.0 * s) as i32;
    for dy in 0..=steps {
        for side in 0..2 {
            let dx = if side == 0 { (dy as f32 * 0.55) as i32 } else { (18.0 * s - dy as f32 * 0.55) as i32 };
            let t = (dx as f32 / (18.0 * s).max(1.0)).clamp(0.0, 1.0);
            for w in -1..=1 {
                c.blend((x + dx + w) as usize, (y + dy) as usize, fin(p, t), a);
            }
        }
    }
}

/// The width and height of the layer surface for `rows` rows at this UI scale.
pub fn surface_size(scale: f32, status: bool) -> (u32, u32) {
    let s = scale.max(0.5);
    let card_h = card_h(9, scale);
    let status_h = if status { 34.0 * s } else { 0.0 };
    let w = CARD_W as f32 * s + 2.0 * MARGIN as f32 * s;
    let h = card_h + 2.0 * MARGIN as f32 * s + 28.0 * s + status_h;
    (w.ceil() as u32, h.ceil() as u32)
}

pub fn card_h(rows: usize, scale: f32) -> f32 {
    let s = scale.max(0.5);
    (68.0 + 2.0 + 16.0 + rows as f32 * ROW_H as f32 + 40.0) * s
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

/// Draw one frame into `c`, which has the size `surface_size(rows, p.scale, status)`.
pub fn frame(c: &mut Canvas, st: &State, p: &Palette, fonts: &Fonts, motion: Motion, status: &str) {
    let s = p.scale.max(0.5);
    let a = motion.alpha;
    let x0 = MARGIN as f32 * s;
    let x1 = x0 + CARD_W as f32 * s;
    let rows = st.rows.len().min(9);
    let height = card_h(rows.max(6).min(9), p.scale);
    let status_h = if status.is_empty() { 0.0 } else { 34.0 * s };
    let y0 = ((c.h as f32 - height - 28.0 * s - status_h) / 2.0).max(MARGIN as f32 * s) + motion.rise as f32 * s;
    let y1 = y0 + height;
    let rad = RADIUS as f32 * s;
    c.px.fill(0);

    shadow(c, x0, y0, x1, y1, rad, 24.0 * s, (150 * a as u32 / 255) as u8);
    let line_w = if p.high_contrast { 2.0 * s } else { HAIRLINE as f32 * s };
    rounded(c, x0, y0, x1, y1, rad, p.card, Some((p.hairline, line_w)), a);

    // The text field: chevron, typed line, caret, ghost completion.
    let box_y = y0 + 18.0 * s;
    chevron(c, (x0 + 20.0 * s).round() as i32, (y0 + 21.0 * s).round() as i32, s, p, a);
    let tx = (x0 + 52.0 * s).round() as i32;
    let ty = box_y.round() as i32;
    let typed = view_core::sanitize::line(&st.text);
    fonts.text(c, tx, ty, &typed, 22.0, false, p.foreground, a, false);
    let caret_x = tx + fonts.width(&typed, 22.0, false).round() as i32;
    for dx in 0..(2.0 * s).round() as i32 {
        for dy in 0..(24.0 * s).round() as i32 {
            c.blend((caret_x + dx) as usize, (ty + dy) as usize, p.accent, a);
        }
    }
    fonts.text(c, caret_x + (5.0 * s).round() as i32, ty, &st.ghost(), 22.0, false, p.muted, a * 3 / 4, false);

    // The fin under the text field (2 px; solid accent in high contrast).
    let hair_y = (y0 + 68.0 * s).round() as i32;
    for x in (x0 as i32 + 1)..(x1 as i32 - 1) {
        let t = (x as f32 - x0) / (x1 - x0);
        for dy in 0..(2.0 * s).round() as i32 {
            c.blend(x as usize, (hair_y + dy) as usize, fin(p, t), a);
        }
    }

    // Rows, starting below the 8 px padding.
    let list_y = y0 + 70.0 * s + 8.0 * s;
    let bar_from = lerp(motion.from_row, st.selected as f32, motion.progress.clamp(0.0, 1.0));
    if !st.rows.is_empty() {
        let sy = list_y + bar_from * ROW_H as f32 * s;
        rounded(c, x0 + 8.0 * s, sy + 2.0 * s, x1 - 8.0 * s, sy + (ROW_H as f32 - 2.0) * s, 9.0 * s, p.selected, None, a);
        // The 3 px fin bar on the selected row.
        for dy in 0..(24.0 * s).round() as i32 {
            let t = dy as f32 / (24.0 * s).max(1.0);
            for dx in 0..(3.0 * s).round() as i32 {
                c.blend((x0 + 10.0 * s).round() as usize + dx as usize, (sy + 9.0 * s).round() as usize + dy as usize, fin(p, t), a);
            }
        }
    }
    for i in 0..rows {
        let (hit, _) = &st.rows[i];
        let ry = list_y + i as f32 * ROW_H as f32 * s;
        let selected = i == st.selected;
        let name_x = (x0 + 24.0 * s).round() as i32;
        let name_y = (ry + (ROW_H as f32 * s - 15.0 * s) / 2.0).round() as i32;
        let marks = marked(st, i);
        let name = view_core::sanitize::line(&hit.row.name);
        let name_size = 15.0;
        let mut ox = name_x;
        // On the selected row every text is foreground; matches are underlined, not coloured.
        let name_rgb = if selected { p.foreground } else { p.accent };
        for (j, ch) in name.chars().enumerate() {
            let piece = ch.to_string();
            let w = fonts.width(&piece, name_size, true);
            fonts.text(c, ox, name_y, &piece, name_size, true, name_rgb, a, selected && marks.contains(&j));
            ox += w.round() as i32;
        }
        let desc = view_core::sanitize::line(&hit.row.description);
        let desc_x = (x0 + 212.0 * s).round() as i32;
        let desc_rgb = if selected { p.foreground } else { p.muted };
        fonts.text(c, desc_x, (ry + (ROW_H as f32 * s - 14.0 * s) / 2.0).round() as i32, &fit(&desc, 250.0 * s, fonts, 14.0, false), 14.0, false, desc_rgb, a, false);
        let kind = view_core::sanitize::line(&state::kind_text(&hit.row));
        let kind_w = fonts.width(&kind, 12.0, false) + 20.0 * s;
        let key = format!("Alt+{}", i + 1);
        let key_w = fonts.width(&key, 12.0, true);
        let key_x = (x1 - 14.0 * s - key_w).round() as i32;
        let kind_x1 = key_x - (14.0 * s).round() as i32;
        let kind_x0 = (kind_x1 as f32 - kind_w).round() as i32;
        let pill_y = ry + (ROW_H as f32 * s - 22.0 * s) / 2.0;
        rounded(c, kind_x0 as f32, pill_y, kind_x1 as f32, pill_y + 22.0 * s, 11.0 * s, p.card, Some((p.hairline, s)), a);
        fonts.text(c, (kind_x0 as f32 + 10.0 * s).round() as i32, (pill_y + 4.0 * s).round() as i32, &kind, 12.0, false, desc_rgb, a, false);
        fonts.text(c, key_x, (ry + (ROW_H as f32 * s - 12.0 * s) / 2.0).round() as i32, &key, 12.0, true, desc_rgb, a, false);
    }
    if st.rows.is_empty() {
        let hint = "Type a program, a view or a command; Enter opens the selected row.";
        fonts.text(c, (x0 + 24.0 * s).round() as i32, (list_y + 13.0 * s).round() as i32, hint, 14.0, false, p.muted, a, false);
    }

    // The footer, above the card's bottom edge.
    let foot_y = y1 - 40.0 * s;
    for x in (x0 as i32 + 1)..(x1 as i32 - 1) {
        c.blend(x as usize, foot_y as usize, p.hairline, a);
    }
    let fy = (foot_y + 13.0 * s).round() as i32;
    let footer = view_core::sanitize::line(&st.footer());
    fonts.text(c, (x0 + 16.0 * s).round() as i32, fy, &fit(&footer, 400.0 * s, fonts, 13.0, false), 13.0, false, p.foreground, a, false);
    let keys = if st.help { "any key  back" } else { "Tab complete   Alt+Enter terminal   Esc hide" };
    let keys_w = fonts.width(keys, 13.0, false);
    fonts.text(c, (x1 - keys_w - 16.0 * s).round() as i32, fy, keys, 13.0, false, p.muted, a, false);

    // Status fields below the card, when the session supplies them.
    if !status.is_empty() {
        let line = view_core::sanitize::line(status);
        let w = fonts.width(&line, 13.0, true);
        fonts.text(c, ((c.w as f32 - w) / 2.0).round() as i32, (y1 + 22.0 * s).round() as i32, &line, 13.0, true, p.muted, a, false);
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// `s` cut with `...` at `max` pixels of one face.
fn fit(s: &str, max: f32, fonts: &Fonts, size: f32, mono: bool) -> String {
    if fonts.width(s, size, mono) <= max {
        return s.to_string();
    }
    let mut out = String::new();
    for ch in s.chars() {
        let mut next = out.clone();
        next.push(ch);
        if fonts.width(&next, size, mono) + fonts.width("...", size, mono) > max {
            break;
        }
        out = next;
    }
    out.push_str("...");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_geometry_and_fixed_point_colour() {
        let (w, h) = surface_size(1.0, false);
        assert_eq!(w, CARD_W as u32 + 2 * MARGIN as u32);
        let c = Canvas::new(w as usize, h as usize);
        assert_eq!(c.px.len(), w as usize * h as usize);
        let (x0, y0) = (MARGIN as f32, MARGIN as f32);
        let inside = round_rect(x0 + 300.0, y0 + 200.0, x0, y0, x0 + CARD_W as f32, y0 + card_h(6, 1.0), RADIUS as f32);
        assert!(inside < 0.0);
        let corner = round_rect(x0 + 1.0, y0 + 1.0, x0, y0, x0 + CARD_W as f32, y0 + card_h(6, 1.0), RADIUS as f32);
        assert!(corner > 0.0);
    }
}
