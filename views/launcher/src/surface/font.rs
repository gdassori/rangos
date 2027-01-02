//! Text on the surface: glyphs from the desktop's DejaVu fonts (D08.10, "Type"), scaled with
//! `skrifa` and rasterised into the same `wl_shm` pixel buffer as the card. No font file is
//! embedded in the binary; no fontconfig, cairo, pango or GL is used.
use crate::surface::paint::Canvas;
use read_fonts::model::glyph::outline::PathElement;
use skrifa::font::Font;
use skrifa::{DrawMemory, ScalerFont};
use std::path::Path;

/// Which of the fonts a text is in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Face {
    Sans,
    Mono,
    MonoBold,
}

/// One font file, kept in memory for the life of the resident surface.
struct File {
    font: Font,
}

/// DejaVu Sans and DejaVu Sans Mono. Every size is in pixels.
pub struct Fonts {
    sans: File,
    mono: File,
    mono_bold: File,
}

impl Fonts {
    pub fn load(dir: &Path) -> Result<Fonts, String> {
        let file = |name: &str| -> Result<File, String> {
            let path = dir.join(format!("{name}.ttf"));
            let data = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let font = Font::new(data, 0).ok_or_else(|| format!("{}: not a font", path.display()))?;
            Ok(File { font })
        };
        Ok(Fonts { sans: file("DejaVuSans")?, mono: file("DejaVuSansMono")?, mono_bold: file("DejaVuSansMono-Bold")? })
    }

    fn of(&self, face: Face) -> &Font {
        match face {
            Face::Sans => &self.sans.font,
            Face::Mono => &self.mono.font,
            Face::MonoBold => &self.mono_bold.font,
        }
    }

    /// Width of `s` in pixels at `size` in `face`.
    pub fn width(&self, s: &str, size: f32, face: Face) -> f32 {
        let font = self.of(face).clone();
        let ppem = size;
        let scaler = ScalerFont::force_unhinted(font.clone(), Some(ppem));
        let metrics = scaler.linear_glyph_metrics();
        s.chars().map(|c| {
            let id = font.charmap().map_unicode(c).unwrap_or_default();
            metrics.h_advance(id)
        }).sum()
    }

    /// Draws `s` with its top at `(x, top)` and its baseline at `top + size * 0.92`, in
    /// `rgb` with alpha `a`. `underline` marks the matched letters of a selected row.
    pub fn text(&self, c: &mut Canvas, x: i32, top: i32, s: &str, size: f32, face: Face, rgb: (u8, u8, u8), a: u8, underline: bool) {
        let font = self.of(face).clone();
        let ppem = size;
        let scaler = ScalerFont::force_unhinted(font.clone(), Some(ppem));
        let metrics = scaler.linear_glyph_metrics();
        let mut pen = x as f32;
        let baseline = top as f32 + ppem * 0.92;
        let right = x + self.width(s, size, face).ceil() as i32 + 4;
        for ch in s.chars() {
            let id = font.charmap().map_unicode(ch).unwrap_or_default();
            if let Some(outline) = scaler.outline(id) {
                let mut elements = Vec::new();
                if outline.draw(DrawMemory::Scratch, &mut elements).is_ok() {
                    let mut poly = Vec::new();
                    flatten(&elements, &mut poly);
                    raster(c, &poly, pen, baseline, x, right, rgb, a);
                }
            }
            pen += metrics.h_advance(id);
        }
        if underline && !s.is_empty() && a > 0 {
            let y = top + (ppem * 1.05) as i32;
            for px in x..pen.round() as i32 {
                c.blend(px as usize, y as usize, rgb, a);
            }
        }
    }
}

/// Flatten quadratic and cubic curves into line segments.
fn flatten(elements: &[PathElement], out: &mut Vec<[(f32, f32); 2]>) {
    let mut at = (0.0f32, 0.0f32);
    let mut start = (0.0f32, 0.0f32);
    for e in elements {
        match *e {
            PathElement::MoveTo { x, y } => {
                at = (x, y);
                start = (x, y);
            }
            PathElement::LineTo { x, y } => {
                out.push([at, (x, y)]);
                at = (x, y);
            }
            PathElement::QuadTo { cx0, cy0, x, y } => {
                let mut before = at;
                for i in 1..=8 {
                    let t = i as f32 / 8.0;
                    let u = 1.0 - t;
                    let now = (u * u * at.0 + 2.0 * u * t * cx0 + t * t * x, u * u * at.1 + 2.0 * u * t * cy0 + t * t * y);
                    out.push([before, now]);
                    before = now;
                }
                at = (x, y);
            }
            PathElement::CurveTo { cx0, cy0, cx1, cy1, x, y } => {
                let mut before = at;
                for i in 1..=12 {
                    let t = i as f32 / 12.0;
                    let u = 1.0 - t;
                    let now = (
                        u * u * u * at.0 + 3.0 * u * u * t * cx0 + 3.0 * u * t * t * cx1 + t * t * t * x,
                        u * u * u * at.1 + 3.0 * u * u * t * cy0 + 3.0 * u * t * t * cy1 + t * t * t * y,
                    );
                    out.push([before, now]);
                    before = now;
                }
                at = (x, y);
            }
            PathElement::Close => {
                out.push([at, start]);
                at = start;
            }
        }
    }
}

/// Even-odd fill of `poly` at four sub-scanlines per pixel, giving 0..255 coverage scaled by `a`.
fn raster(c: &mut Canvas, poly: &[[(f32, f32); 2]], ox: f32, oy: f32, clip_x0: i32, clip_x1: i32, rgb: (u8, u8, u8), a: u8) {
    if poly.is_empty() || a == 0 {
        return;
    }
    let xs = poly.iter().flat_map(|e| [e[0].0, e[1].0]).fold(f32::INFINITY, f32::min);
    let xe = poly.iter().flat_map(|e| [e[0].0, e[1].0]).fold(f32::NEG_INFINITY, f32::max);
    let ys = poly.iter().flat_map(|e| [e[0].1, e[1].1]).fold(f32::INFINITY, f32::min);
    let ye = poly.iter().flat_map(|e| [e[0].1, e[1].1]).fold(f32::NEG_INFINITY, f32::max);
    let x0 = (ox + xs).floor().max(clip_x0 as f32) as i32;
    let x1 = (ox + xe).ceil().min(clip_x1 as f32) as i32;
    // skrifa emits y-up coordinates from the baseline; the surface is y-down.
    let y0 = (oy - ye).floor().max(0.0) as i32;
    let y1 = (oy - ys).ceil().min(c.h as f32) as i32;
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let mut cover = vec![0u8; (x1 - x0) as usize];
    for y in y0..y1 {
        cover.fill(0);
        for sub in 0..4 {
            let sy = oy - (y as f32 + (sub as f32 + 0.5) / 4.0);
            let mut cross = Vec::new();
            for [p, q] in poly {
                if (p.1 <= sy && q.1 > sy) || (q.1 <= sy && p.1 > sy) {
                    let t = (sy - p.1) / (q.1 - p.1);
                    cross.push(p.0 + t * (q.0 - p.0));
                }
            }
            cross.sort_by(|u, v| u.partial_cmp(v).unwrap());
            for pair in cross.chunks_exact(2) {
                let from = (ox + pair[0]).max(x0 as f32);
                let to = (ox + pair[1]).min(x1 as f32);
                for px in from.floor() as i32..to.ceil() as i32 {
                    let part = (to - px as f32).clamp(0.0, 1.0) - (from - px as f32).clamp(0.0, 1.0);
                    if part > 0.0 && px >= x0 && px < x1 {
                        let at = (px - x0) as usize;
                        cover[at] = cover[at].saturating_add((part * 64.0).round() as u8);
                    }
                }
            }
        }
        for (i, cov) in cover.iter().enumerate() {
            if *cov > 0 {
                let alpha = ((*cov as u32) * (a as u32) + 127) / 255;
                c.blend((x0 + i as i32) as usize, y as usize, rgb, alpha.min(255) as u8);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The builder of the CI image need not have the desktop's DejaVu fonts: when they are
    /// absent (or RANG_FONT_DIR points somewhere without them), skip instead of panicking.
    fn load_for_test(dir: &Path) -> Option<Fonts> {
        let missing: Vec<&str> = ["DejaVuSans.ttf", "DejaVuSansMono.ttf", "DejaVuSansMono-Bold.ttf"]
            .into_iter().filter(|name| !dir.join(name).is_file()).collect();
        if !missing.is_empty() {
            eprintln!("font test skipped: {} lacks {}", dir.display(), missing.join(", "));
            return None;
        }
        match Fonts::load(dir) {
            Ok(fonts) => Some(fonts),
            Err(e) => {
                eprintln!("font test skipped: {e}");
                None
            }
        }
    }

    #[test]
    fn glyphs_are_rasterised_above_the_baseline() {
        let Some(fonts) = load_for_test(&crate::surface::palette::font_dir()) else { return; };
        let mut c = Canvas::new(40, 40);
        fonts.text(&mut c, 2, 4, "A", 22.0, Face::Sans, (255, 255, 255), 255, false);
        let ink = |y: usize| (0..30).filter(|x| (c.px[y * c.w + *x] >> 24) > 0).count();
        assert_eq!(ink(2), 0);
        assert!(ink(10) > 0 && ink(20) > 0);
        assert_eq!(ink(30), 0);
        assert!(fonts.width("A", 22.0, Face::Sans) > 10.0);
    }

    #[test]
    fn missing_fonts_are_skipped() {
        assert!(load_for_test(Path::new("/nonexistent/rang-fonts")).is_none());
    }
}
