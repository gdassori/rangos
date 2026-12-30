//! Pixels of the surface skin: rounded card, hairline, own soft shadow, then the text.
//! All geometry is in surface pixels at scale 1 (or scaled by `rang ui scale`).
use crate::state::State;
use crate::surface::{CARD_W, HAIRLINE, MARGIN, RADIUS, ROW_H};

/// A surface in `wl_shm`'s ARGB8888 format, top to bottom.
pub struct Canvas {
    pub px: Vec<u32>,
    pub w: usize,
    pub h: usize,
}

impl Canvas {
    pub fn new(w: usize, h: usize) -> Canvas {
        Canvas { px: vec![0; w * h], w, h }
    }

    pub fn blend(&mut self, x: usize, y: usize, rgb: (u8, u8, u8), alpha: u8) {
        let Some(at) = y.checked_mul(self.w).and_then(|r| r.checked_add(x)) else { return };
        let Some(px) = self.px.get_mut(at) else { return };
        let (r, g, b) = (rgb.0 as u32, rgb.1 as u32, rgb.2 as u32);
        let a = alpha as u32;
        if a == 255 {
            *px = 0xff00_0000 | r << 16 | g << 8 | b;
            return;
        }
        let under = *px;
        let old = under & 0xff;
        let out = |c: u32| (c * a + ((under >> c) & 255) * (255 - a) + 127) / 255;
        let na = a + old * (255 - a) / 255;
        *px = na << 24 | out(16) << 16 | out(8) << 8 | out(0);
    }
}

/// Signed distance from a rounded rectangle's edge: inside is negative.
fn round_rect(x: f32, y: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> f32 {
    let cx = (x0 + x1) / 2.0;
    let cy = (y0 + y1) / 2.0;
    let qx = (x - cx).abs() - (x1 - x0) / 2.0 + r;
    let qy = (y - cy).abs() - (y1 - y0) / 2.0 + r;
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - r
}

/// One rectangle of the card, with the shadow underneath, in `os-dark`'s palette.
pub fn card(c: &mut Canvas, scale: i32, rows: usize, card_rgb: (u8, u8, u8), line_rgb: (u8, u8, u8), shadow_alpha: u8) {
    let s = scale.max(1) as f32;
    let w = CARD_W as f32 * s;
    let h = (72 + 8 + rows as i32 * ROW_H + 8 + 40) as f32 * s;
    let x0 = (MARGIN as f32 * s + ((c.w as f32 - w) / 2.0 - MARGIN as f32 * s).max(0.0)).max(0.0);
    let y0 = (MARGIN as f32 * s + ((c.h as f32 - h) / 2.0 - MARGIN as f32 * s).max(0.0)).max(0.0);
    let x1 = x0 + w;
    let y1 = y0 + h;
    let r = RADIUS as f32 * s;
    let half = HAIRLINE as f32 * s;

    // The client's own soft shadow: 24 px of falloff outside the card, darker near it.
    let reach = 24.0 * s;
    let sx0 = (x0 - reach).max(0.0) as usize;
    let sy0 = (y0 - reach).max(0.0) as usize;
    let sx1 = (x1 + reach).min(c.w as f32) as usize;
    let sy1 = (y1 + reach + 10.0 * s).min(c.h as f32) as usize;
    for y in sy0..sy1 {
        for x in sx0..sx1 {
            let d = round_rect(x as f32 + 0.5, y as f32 + 0.5, x0, y0, x1, y1, r);
            if d > 0.0 {
                let t = (1.0 - (d / reach).min(1.0)).powi(2);
                let a = ((shadow_alpha as f32 * t) as u32).min(255) as u8;
                if a > 0 {
                    c.blend(x, y, (0, 0, 0), a);
                }
            }
        }
    }
    // The card, with a 1 px hairline in the palette's colour.
    let ax0 = x0.max(0.0) as usize;
    let ay0 = y0.max(0.0) as usize;
    let ax1 = x1.min(c.w as f32) as usize;
    let ay1 = y1.min(c.h as f32) as usize;
    for y in ay0..ay1 {
        for x in ax0..ax1 {
            let d = round_rect(x as f32 + 0.5, y as f32 + 0.5, x0, y0, x1, y1, r);
            if d <= 0.0 {
                c.blend(x, y, if d > -half { line_rgb } else { card_rgb }, 255);
            }
        }
    }
}

/// The spike's picture: the card with its fin, selected row and divider, no text yet.
pub fn spike(st: &State) -> Canvas {
    let (w, h) = (CARD_W as usize + 2 * MARGIN as usize, 580);
    let mut c = Canvas::new(w, h);
    card(&mut c, 1, st.rows.len().max(6).min(9), (0x1b, 0x1e, 0x25), (0x39, 0x40, 0x4e), 140);
    let x0 = MARGIN as usize;
    let y0 = (h - (72 + 8 + 6 * ROW_H as usize + 8 + 40)) / 2;
    // The fin: 2 px under the text field.
    for x in x0 + 1..x0 + CARD_W as usize - 1 {
        let t = (x - x0) as f32 / CARD_W as f32;
        let rgb = if t < 0.5 { (0x6f, 0xb1, 0xff) } else { (0xf0, 0x8b, 0xd8) };
        c.blend(x, y0 + 70, rgb, 255);
        c.blend(x, y0 + 71, rgb, 255);
    }
    // The selected row.
    for y in y0 + 80..y0 + 80 + ROW_H as usize {
        for x in x0 + 10..x0 + CARD_W as usize - 10 {
            c.blend(x, y, (0x25, 0x2a, 0x35), 255);
        }
    }
    c
}
