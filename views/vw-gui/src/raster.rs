// SPDX-License-Identifier: Apache-2.0
//! egui's triangles on pixels in memory (D07.4): what a graphics card does for other programs.
//! There is one kind of picture to draw, flat colours and glyphs, so this is all of it: every
//! triangle once, blended the way egui expects (colours premultiplied, in sRGB as they are).
use egui::epaint::{ClippedPrimitive, ImageData, Mesh, Primitive, Vertex};
use egui::{Color32, TextureId, TexturesDelta};
use std::collections::HashMap;

/// Parts of a pixel the corners are rounded to. Whole numbers make the edge that two triangles
/// share the same line for both: no pixel of it is drawn twice, and none is left out.
const SUB: i64 = 256;

/// A picture in the format of `wl_shm`: 0xAARRGGBB, a row after the other, each colour already
/// multiplied by how much of the pixel is there.
pub struct Canvas<'a> {
    pub px: &'a mut [u32],
    pub w: usize,
    pub h: usize,
}

#[derive(Default)]
pub struct Raster {
    textures: HashMap<TextureId, ([usize; 2], Vec<Color32>)>,
}

impl Raster {
    /// Takes the changes of the textures: the glyphs egui has drawn since the last frame.
    pub fn update(&mut self, mut delta: TexturesDelta) {
        for (id, images) in std::mem::take(&mut delta.set) {
            for change in images {
                let ImageData::Color(image) = change.image;
                match (change.pos, self.textures.get_mut(&id)) {
                    (Some([x, y]), Some((size, pixels))) => {
                        for (row, line) in image.pixels().chunks_exact(image.resolution()[0].max(1)).enumerate() {
                            let at = (y + row) * size[0] + x;
                            if let Some(place) = pixels.get_mut(at..at + line.len()) {
                                place.copy_from_slice(line);
                            }
                        }
                    }
                    _ => _ = self.textures.insert(id, (image.resolution(), image.pixels().to_vec())),
                }
            }
        }
        for id in std::mem::take(&mut delta.free) {
            self.textures.remove(&id);
        }
    }

    /// Draws `shapes` over `ground`. `scale`: pixels of one point.
    pub fn draw(&self, to: &mut Canvas, ground: Color32, shapes: &[ClippedPrimitive], scale: f32) {
        to.px.fill(pack(ground));
        for shape in shapes {
            let Primitive::Mesh(mesh) = &shape.primitive else { continue };
            let Some((size, pixels)) = self.textures.get(&mesh.texture_id) else { continue };
            let edge = |v: f32, most: usize| (v * scale).round().clamp(0.0, most as f32) as i64;
            let clip = Clip {
                x0: edge(shape.clip_rect.min.x, to.w),
                x1: edge(shape.clip_rect.max.x, to.w),
                y0: edge(shape.clip_rect.min.y, to.h),
                y1: edge(shape.clip_rect.max.y, to.h),
            };
            self.mesh(to, mesh, *size, pixels, &clip, scale);
        }
    }

    fn mesh(&self, to: &mut Canvas, mesh: &Mesh, size: [usize; 2], pixels: &[Color32], clip: &Clip, scale: f32) {
        for t in mesh.indices.chunks_exact(3) {
            let corner = |i: usize| mesh.vertices.get(t[i] as usize).copied().unwrap_or_default();
            triangle(to, [corner(0), corner(1), corner(2)], size, pixels, clip, scale);
        }
    }
}

struct Clip {
    x0: i64,
    x1: i64,
    y0: i64,
    y1: i64,
}

fn pack(c: Color32) -> u32 {
    u32::from_be_bytes([c.a(), c.r(), c.g(), c.b()])
}

/// `a * b / 255`, rounded.
fn mul(a: u32, b: u32) -> u32 {
    let v = a * b + 128;
    (v + (v >> 8)) >> 8
}

fn blend(under: u32, r: u32, g: u32, b: u32, a: u32) -> u32 {
    let keep = 255 - a;
    let part = |at: u32, over: u32| (over + mul((under >> at) & 255, keep)).min(255) << at;
    part(24, a) | part(16, r) | part(8, g) | part(0, b)
}

fn triangle(to: &mut Canvas, mut v: [Vertex; 3], size: [usize; 2], pixels: &[Color32], clip: &Clip, scale: f32) {
    let at = |p: egui::Pos2| ((p.x * scale * SUB as f32).round() as i64, (p.y * scale * SUB as f32).round() as i64);
    let mut p = v.map(|v| at(v.pos));
    let mut area = (p[1].0 - p[0].0) * (p[2].1 - p[0].1) - (p[1].1 - p[0].1) * (p[2].0 - p[0].0);
    if area == 0 {
        return;
    }
    if area < 0 {
        p.swap(1, 2);
        v.swap(1, 2);
        area = -area;
    }
    let least = |of: [i64; 3]| of[0].min(of[1]).min(of[2]);
    let most = |of: [i64; 3]| of[0].max(of[1]).max(of[2]);
    let (xs, ys) = (p.map(|p| p.0), p.map(|p| p.1));
    // The pixels whose middle can be inside.
    let first = |v: i64| (v - SUB / 2).div_euclid(SUB);
    let (x0, x1) = (first(least(xs)).max(clip.x0), (first(most(xs)) + 1).min(clip.x1));
    let (y0, y1) = (first(least(ys)).max(clip.y0), (first(most(ys)) + 1).min(clip.y1));
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    // For each edge its function at the middle of the pixel (0, 0), and what a step to the right and down
    // adds. Inside, all three are over 0; on the line itself a pixel is of the triangle whose
    // left or upper edge that is.
    let edges = [(1, 2), (2, 0), (0, 1)].map(|(a, b)| {
        let (dx, dy) = (p[b].0 - p[a].0, p[b].1 - p[a].1);
        let mine = dy < 0 || (dy == 0 && dx > 0);
        let start = dx * (SUB / 2 - p[a].1) - dy * (SUB / 2 - p[a].0) - i64::from(!mine);
        (start, -dy * SUB, dx * SUB)
    });
    let flat = v[0].color == v[1].color && v[1].color == v[2].color;
    let plain = flat && v[0].uv == v[1].uv && v[1].uv == v[2].uv;
    let texel = |u: f32, w: f32| {
        let x = ((u * size[0] as f32) as usize).min(size[0].saturating_sub(1));
        let y = ((w * size[1] as f32) as usize).min(size[1].saturating_sub(1));
        pixels.get(y * size[0] + x).copied().unwrap_or(Color32::WHITE)
    };
    let ink = v[0].color.to_array().map(u32::from);
    // The one colour of a plain triangle.
    let whole = plain.then(|| {
        let t = texel(v[0].uv.x, v[0].uv.y).to_array().map(u32::from);
        [0, 1, 2, 3].map(|i| mul(ink[i], t[i]))
    });
    if whole == Some([0; 4]) {
        return;
    }
    let per_area = 1.0 / area as f32;
    for y in y0..y1 {
        let (mut from, mut till) = (x0, x1);
        let row = edges.map(|(start, right, down)| (start + down * y, right));
        for (start, right) in row {
            match right {
                0 if start < 0 => till = from,
                0 => {}
                r if r > 0 => from = from.max((-start).div_euclid(r) + i64::from((-start).rem_euclid(r) != 0)),
                r => till = till.min(start.div_euclid(-r) + 1),
            }
        }
        if from >= till {
            continue;
        }
        let line = y as usize * to.w;
        let span = &mut to.px[line + from as usize..line + till as usize];
        match whole {
            Some([r, g, b, 255]) => span.fill(0xff << 24 | r << 16 | g << 8 | b),
            Some([r, g, b, a]) => span.iter_mut().for_each(|px| *px = blend(*px, r, g, b, a)),
            None => {
                // How much of each corner the first pixel has, and what the next one adds.
                let (mut wb, mut wc) = (
                    (row[1].0 + row[1].1 * from) as f32 * per_area,
                    (row[2].0 + row[2].1 * from) as f32 * per_area,
                );
                let (db, dc) = (row[1].1 as f32 * per_area, row[2].1 as f32 * per_area);
                let mix = |a: f32, b: f32, c: f32, wb: f32, wc: f32| a + (b - a) * wb + (c - a) * wc;
                for px in span {
                    let t = texel(
                        mix(v[0].uv.x, v[1].uv.x, v[2].uv.x, wb, wc),
                        mix(v[0].uv.y, v[1].uv.y, v[2].uv.y, wb, wc),
                    );
                    if t.a() != 0 {
                        let c = if flat {
                            ink
                        } else {
                            let of = |i: usize| {
                                let [a, b, c] = v.map(|v| f32::from(v.color.to_array()[i]));
                                (mix(a, b, c, wb, wc) + 0.5).clamp(0.0, 255.0) as u32
                            };
                            [of(0), of(1), of(2), of(3)]
                        };
                        let t = t.to_array().map(u32::from);
                        *px = blend(*px, mul(c[0], t[0]), mul(c[1], t[1]), mul(c[2], t[2]), mul(c[3], t[3]));
                    }
                    wb += db;
                    wc += dc;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::epaint::ColorImage;
    use egui::{pos2, Pos2, Rect};

    const FONT: TextureId = TextureId::Managed(0);

    /// One frame of `w` by `h` pixels on black, with a texture of two texels: white and clear.
    fn frame(w: usize, h: usize, scale: f32, corners: &[(Pos2, f32, Color32)], clip: Rect) -> Vec<u32> {
        let mut raster = Raster::default();
        let image = ColorImage::new([2, 1], vec![Color32::WHITE, Color32::TRANSPARENT]);
        let mut delta = TexturesDelta::default();
        delta.set.entry(FONT).or_default().push(egui::epaint::ImageDelta::full(image, egui::TextureOptions::NEAREST));
        raster.update(delta);
        let mesh = Mesh {
            indices: (0..corners.len() as u32).collect(),
            vertices: corners.iter().map(|&(pos, u, color)| Vertex { pos, uv: pos2(u, 0.5), color }).collect(),
            texture_id: FONT,
        };
        let shape = ClippedPrimitive { clip_rect: clip, primitive: Primitive::Mesh(mesh) };
        let mut px = vec![0x55; w * h];
        raster.draw(&mut Canvas { px: &mut px, w, h }, Color32::BLACK, &[shape], scale);
        px
    }

    const ALL: Rect = Rect { min: Pos2::ZERO, max: pos2(1000.0, 1000.0) };

    #[test]
    fn what_covers_a_shared_edge_is_drawn_once() {
        // A fan around a point that is on no pixel: with half of white, a pixel drawn twice
        // would be lighter and one left out black.
        let half = Color32::from_rgba_premultiplied(128, 128, 128, 128);
        let middle = pos2(7.3, 5.9);
        let round = [pos2(0.0, 0.0), pos2(9.1, 0.0), pos2(16.0, 0.0), pos2(16.0, 12.0), pos2(3.7, 12.0), pos2(0.0, 12.0)];
        for turned in [false, true] {
            let mut corners = vec![];
            for i in 0..round.len() {
                let (a, b) = (round[i], round[(i + 1) % round.len()]);
                let (a, b) = if turned { (b, a) } else { (a, b) };
                corners.extend([(middle, 0.1, half), (a, 0.1, half), (b, 0.1, half)]);
            }
            assert!(frame(16, 12, 1.0, &corners, ALL).iter().all(|&px| px == 0xff808080));
        }
    }

    #[test]
    fn a_square_has_its_pixels_at_every_scale_and_none_outside_its_clip() {
        let red = Color32::from_rgb(255, 0, 0);
        let (a, b, c, d) = (pos2(1.0, 1.0), pos2(3.0, 1.0), pos2(3.0, 3.0), pos2(1.0, 3.0));
        let square = [a, b, c, a, c, d].map(|p| (p, 0.1, red));
        for (scale, side) in [(1.0, 2), (1.5, 3), (2.0, 4)] {
            let px = frame(8, 8, scale, &square, ALL);
            assert_eq!(px.iter().filter(|&&p| p == 0xffff0000).count(), side * side, "{scale}");
            assert_eq!(px.iter().filter(|&&p| p == 0xff000000).count(), 64 - side * side, "{scale}");
        }
        let px = frame(8, 8, 1.0, &square, Rect::from_min_max(pos2(2.0, 0.0), pos2(8.0, 2.0)));
        assert_eq!(px.iter().position(|&p| p != 0xff000000), Some(8 + 2));
        assert_eq!(px.iter().filter(|&&p| p != 0xff000000).count(), 1);
        // Outside the picture there is nothing to write to.
        let far = [pos2(-90.0, -90.0), pos2(90.0, -90.0), pos2(0.0, 90.0)].map(|p| (p, 0.1, red));
        assert!(frame(3, 2, 1.0, &far, ALL).iter().all(|&p| p == 0xffff0000));
    }

    #[test]
    fn a_glyph_and_a_soft_edge() {
        // The texture goes from its white texel to its clear one: the left half is there.
        let ink = Color32::from_rgb(10, 200, 30);
        let (a, b, c, d) = (pos2(0.0, 0.0), pos2(4.0, 0.0), pos2(4.0, 1.0), pos2(0.0, 1.0));
        let quad = [(a, 0.0, ink), (b, 1.0, ink), (c, 1.0, ink), (a, 0.0, ink), (c, 1.0, ink), (d, 0.0, ink)];
        assert_eq!(frame(4, 1, 1.0, &quad, ALL), [0xff0ac81e, 0xff0ac81e, 0xff000000, 0xff000000]);
        // From white to clear in four pixels, each at its middle.
        let clear = Color32::TRANSPARENT;
        let white = Color32::WHITE;
        let quad = [(a, 0.1, white), (b, 0.1, clear), (c, 0.1, clear), (a, 0.1, white), (c, 0.1, clear), (d, 0.1, white)];
        let got: Vec<u32> = frame(4, 1, 1.0, &quad, ALL).iter().map(|p| p & 255).collect();
        for (got, want) in got.iter().zip([223, 159, 96, 32]) {
            assert!(got.abs_diff(want) <= 1, "{got} {want}");
        }
    }

    #[test]
    fn what_is_not_drawn_on_is_clear() {
        let mut px = vec![0xff123456; 4];
        Raster::default().draw(&mut Canvas { px: &mut px, w: 2, h: 2 }, Color32::TRANSPARENT, &[], 1.0);
        assert_eq!(px, [0; 4]);
        // Half of white over nothing is half of white, and over that three quarters of it.
        assert_eq!(blend(0, 128, 128, 128, 128), 0x80808080);
        assert_eq!(blend(0x80808080, 128, 128, 128, 128), 0xc0c0c0c0);
        assert_eq!(blend(0xff000000, 128, 128, 128, 128), 0xff808080);
    }

    #[test]
    fn a_part_of_a_texture_changes() {
        let mut raster = Raster::default();
        let change = |size, pos| {
            let image = ColorImage::filled(size, if pos == None::<[usize; 2]> { Color32::BLACK } else { Color32::WHITE });
            let mut delta = TexturesDelta::default();
            let one = egui::epaint::ImageDelta { image: image.into(), options: egui::TextureOptions::NEAREST, pos };
            delta.set.entry(FONT).or_default().push(one);
            delta
        };
        raster.update(change([4, 3], None));
        raster.update(change([2, 1], Some([1, 2])));
        let (size, pixels) = &raster.textures[&FONT];
        let white: Vec<usize> = (0..pixels.len()).filter(|&i| pixels[i] == Color32::WHITE).collect();
        assert_eq!((*size, white), ([4, 3], vec![9, 10]));
        let mut delta = TexturesDelta::default();
        delta.free.insert(FONT);
        raster.update(delta);
        assert!(raster.textures.is_empty());
    }
}
