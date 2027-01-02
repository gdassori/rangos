//! The wallpapers of assets/wallpaper: the bubble nest of the release, drawn from the palette.
//!
//! wallpaper [--check] [<root of the repository>]
//!
//! Reads cli/data/theme.palette and writes assets/wallpaper/<theme>.svg and .png for the three
//! themes, and docs/assets/raft-dark.svg and raft-light.svg, the picture at the head of the
//! documentation. With --check nothing is written: the program fails if a file is not what it would
//! write. The same source and palette give the same bytes on every machine: the layout uses
//! only +, -, *, / and the square root of f64, its own sine, and the pictures are rasterised
//! with whole numbers.

mod png;

use std::f64::consts::PI;
use std::fmt::Write as _;
use std::path::Path;
use std::process::ExitCode;

pub const WIDTH: i64 = 2560;
pub const HEIGHT: i64 = 1440;
/// The nest of this release. Another release has another seed, and another nest.
pub const SEED: &str = "betta-1.0-clean";
pub const THEMES: [&str; 3] = ["os-dark", "os-light", "high-contrast"];

/// The discs: (radius, how many).
const RADII: [(f64, usize); 4] = [(200.0, 1), (136.0, 4), (88.0, 6), (54.0, 3)];
/// Ground between two discs.
pub const GAP: f64 = 8.0;
/// A disc lies left of LEFT or above TOP: the middle and the launcher's place stay empty.
pub const LEFT: f64 = 500.0;
pub const TOP: f64 = 200.0;
const X_MAX: f64 = 1250.0;
const Y_MAX: f64 = 1000.0;
/// Where the eggs are wanted; they go to the free pocket under the raft nearest to it.
const EGGS_NEAR: (f64, f64) = (300.0, 930.0);
const EGG: f64 = 9.0;
/// Two bubbles on their way up: (x, y, radius).
const RISING: [(i64, i64, i64); 2] = [(210, 1290, 30), (262, 1190, 20)];

type Rgb = [u8; 3];

pub struct Palette {
    background: Rgb,
    foreground: Rgb,
    accent: Rgb,
    card: Rgb,
    fin_middle: Rgb,
}

fn hex(value: &str) -> Result<Rgb, String> {
    let v = value.strip_prefix('#').filter(|v| v.len() == 6 && v.is_ascii()).ok_or(format!("not a colour: {value}"))?;
    let part = |i: usize| u8::from_str_radix(&v[i..i + 2], 16).map_err(|_| format!("not a colour: {value}"));
    Ok([part(0)?, part(2)?, part(4)?])
}

/// The tokens of one theme from the text of cli/data/theme.palette.
pub fn palette(text: &str, theme: &str) -> Result<Palette, String> {
    let mut inside = false;
    let mut found = Vec::new();
    for line in text.lines() {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            inside = name == theme;
        } else if let (true, Some((key, value))) = (inside, line.split_once('=')) {
            found.push((key.trim(), value.trim()));
        }
    }
    let get = |key: &str| {
        let value = found.iter().find(|(k, _)| *k == key).ok_or(format!("{theme}: no token {key}"))?;
        hex(value.1)
    };
    Ok(Palette {
        background: get("background")?,
        foreground: get("foreground")?,
        accent: get("accent")?,
        card: get("card")?,
        fin_middle: get("fin_middle")?,
    })
}

fn mix(a: Rgb, b: Rgb, t: f64) -> Rgb {
    let part = |i: usize| (a[i] as f64 + (b[i] as f64 - a[i] as f64) * t + 0.5).floor().clamp(0.0, 255.0) as u8;
    [part(0), part(1), part(2)]
}

fn name(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// A small generator of numbers in [0, 1) from a text: the same text, the same numbers.
pub struct Rng(u32);

impl Rng {
    pub fn new(seed: &str) -> Rng {
        let mut h = 2166136261u32;
        for c in seed.encode_utf16() {
            h = (h ^ c as u32).wrapping_mul(16777619);
        }
        Rng(h)
    }

    pub fn draw(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6d2b_79f5);
        let a = self.0;
        let mut t = (a ^ a >> 15).wrapping_mul(1 | a);
        t = t.wrapping_add((t ^ t >> 7).wrapping_mul(61 | t)) ^ t;
        (t ^ t >> 14) as f64 / 4294967296.0
    }
}

/// Sine of an angle in radians, from its series: the same bits on every machine.
fn sin(x: f64) -> f64 {
    let turns = (x / (2.0 * PI)).floor();
    let mut x = x - turns * 2.0 * PI;
    let mut sign = 1.0;
    if x > PI {
        x -= PI;
        sign = -1.0;
    }
    if x > PI / 2.0 {
        x = PI - x;
    }
    let (mut term, mut sum) = (x, x);
    for n in 1..14 {
        term *= -x * x / ((2 * n) as f64 * (2 * n + 1) as f64);
        sum += term;
    }
    sign * sum
}

fn cos(x: f64) -> f64 {
    sin(x + PI / 2.0)
}

fn far(ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    ((ax - bx) * (ax - bx) + (ay - by) * (ay - by)).sqrt()
}

/// A length in tenths of a pixel: what the SVG says and what the PNG is drawn from.
fn tenths(v: f64) -> i64 {
    (v * 10.0 + 0.5).floor() as i64
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Disc {
    pub x: f64,
    pub y: f64,
    pub r: f64,
}

/// The raft: discs that touch, grown from the upper left corner.
pub fn raft(seed: &str) -> Vec<Disc> {
    grow(seed, &RADII, GAP, |x, y, r| {
        x - r <= X_MAX && y - r <= Y_MAX && x + r <= WIDTH as f64 + r * 0.4 && (x + r < LEFT || y + r < TOP)
    })
}

/// Discs of the given radii, (radius, how many), the largest first in the corner: each next
/// one touches the raft at the free place nearest to the corner that `place` allows.
fn grow(seed: &str, radii: &[(f64, usize)], gap: f64, place: impl Fn(f64, f64, f64) -> bool) -> Vec<Disc> {
    let mut rng = Rng::new(seed);
    let mut rest: Vec<f64> = radii[1..].iter().flat_map(|&(r, n)| vec![r; n]).collect();
    for i in (1..rest.len()).rev() {
        let j = (rng.draw() * (i + 1) as f64).floor() as usize;
        rest.swap(i, j);
    }
    let first = radii[0].0;
    let mut discs = vec![Disc { x: first * 0.8, y: first * 0.7, r: first }];
    for &r in &rest {
        let mut best: Option<(f64, f64, f64)> = None;
        for c in 0..discs.len() {
            let from = discs[c];
            for step in 0..90 {
                let a = (step * 4) as f64 * PI / 180.0;
                let d = from.r + r + gap;
                let (x, y) = (from.x + d * cos(a), from.y + d * sin(a));
                let fits = x >= -r * 0.22
                    && y >= -r * 0.22
                    && place(x, y, r)
                    && discs.iter().all(|o| far(o.x, o.y, x, y) >= o.r + r + gap - 0.01);
                if !fits {
                    continue;
                }
                // A place that touches a second disc is better: a raft, not a chain.
                let near =
                    (0..discs.len()).filter(|&o| o != c && far(discs[o].x, discs[o].y, x, y) < discs[o].r + r + gap + 14.0).count();
                let score = ((x * 0.8) * (x * 0.8) + y * y).sqrt() - near as f64 * 60.0 + rng.draw() * 30.0;
                if best.is_none_or(|b| score < b.0) {
                    best = Some((score, x, y));
                }
            }
        }
        if let Some((_, x, y)) = best {
            discs.push(Disc { x, y, r });
        }
    }
    discs
}

/// Six eggs in the pocket under the raft: two rows of three, the second half an egg further on.
/// Close together, and the group must not point anywhere.
pub fn eggs(discs: &[Disc]) -> Vec<(f64, f64)> {
    eggs_of(discs, EGG, EGGS_NEAR)
}

fn eggs_of(discs: &[Disc], egg: f64, near: (f64, f64)) -> Vec<(f64, f64)> {
    let room = egg * 4.4;
    let mut best: Option<(f64, f64, f64)> = None;
    for c in discs {
        for step in 0..120 {
            let a = (step * 3) as f64 * PI / 180.0;
            let d = c.r + room + 6.0;
            let (x, y) = (c.x + d * cos(a), c.y + d * sin(a));
            if x < room || y < room || discs.iter().any(|o| far(o.x, o.y, x, y) < o.r + room + 5.0) {
                continue;
            }
            let s = far(x, y, near.0, near.1);
            if best.is_none_or(|b| s < b.0) {
                best = Some((s, x, y));
            }
        }
    }
    let Some((_, x, y)) = best else { return Vec::new() };
    let (s, h) = (2.25 * egg, 1.95 * egg);
    let rows = [(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (0.5, 1.0), (1.5, 1.0), (2.5, 1.0)];
    let (ca, sa) = (cos(-0.45), sin(-0.45));
    let at: Vec<(f64, f64)> = rows.iter().map(|&(u, v)| (u * s * ca - v * h * sa, u * s * sa + v * h * ca)).collect();
    let n = at.len() as f64;
    let (mx, my) = (at.iter().map(|p| p.0).sum::<f64>() / n, at.iter().map(|p| p.1).sum::<f64>() / n);
    at.iter().map(|p| (x + p.0 - mx, y + p.1 - my)).collect()
}

/// What is drawn, in paint order. Lengths are tenths of a pixel.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Disc { x: i64, y: i64, r: i64, fill: Rgb },
    Ring { x: i64, y: i64, r: i64, width: i64, stroke: Rgb },
    /// A stroke with round ends along a circle about (x, y), from (x0, y0) clockwise to (x1, y1).
    Arc { x: i64, y: i64, r: i64, x0: i64, y0: i64, x1: i64, y1: i64, width: i64, stroke: Rgb },
}

pub fn shapes(seed: &str, theme: &str, p: &Palette) -> Vec<Shape> {
    let (contrast, light) = (theme == "high-contrast", theme == "os-light");
    let discs = raft(seed);
    let family = [p.accent, mix(p.accent, p.fin_middle, 0.5), p.fin_middle];
    let share = if light { [0.20, 0.27, 0.34] } else { [0.26, 0.34, 0.42] };
    let mut tone = Rng::new(&format!("{seed}-tone"));
    let mut out = Vec::new();
    for (i, c) in discs.iter().enumerate() {
        let u = (c.x / (X_MAX * 0.8) * 0.75 + tone.draw() * 0.35).clamp(0.0, 0.999);
        let t = (u * 3.0).floor() as usize;
        let fill = mix(p.background, family[t], share[(i + t) % 3]);
        let (x, y, r) = (tenths(c.x), tenths(c.y), tenths(c.r));
        if contrast {
            out.push(Shape::Ring { x, y, r, width: 40, stroke: p.foreground });
            continue;
        }
        out.push(Shape::Disc { x, y, r, fill });
        if c.r >= 92.0 {
            // One hairline of light on the larger discs.
            let (ar, a0, a1) = (c.r * 0.74, PI * 1.08, PI * 1.40);
            let stroke = if light { mix(fill, p.card, 0.75) } else { mix(fill, p.foreground, 0.38) };
            out.push(Shape::Arc {
                x,
                y,
                r: tenths(ar),
                x0: tenths(c.x + ar * cos(a0)),
                y0: tenths(c.y + ar * sin(a0)),
                x1: tenths(c.x + ar * cos(a1)),
                y1: tenths(c.y + ar * sin(a1)),
                width: 50,
                stroke,
            });
        }
    }
    for (x, y) in eggs(&discs) {
        out.push(Shape::Disc { x: tenths(x), y: tenths(y), r: tenths(EGG), fill: p.accent });
    }
    for (x, y, r) in RISING {
        let stroke = if contrast { p.foreground } else { mix(p.background, family[1], if light { 0.5 } else { 0.6 }) };
        out.push(Shape::Ring { x: x * 10, y: y * 10, r: r * 10, width: if contrast { 40 } else { 30 }, stroke });
    }
    out
}

fn tenth(v: i64) -> String {
    let (sign, v) = (if v < 0 { "-" } else { "" }, v.abs());
    if v % 10 == 0 {
        format!("{sign}{}", v / 10)
    } else {
        format!("{sign}{}.{}", v / 10, v % 10)
    }
}

pub fn svg(background: Rgb, shapes: &[Shape]) -> String {
    svg_of(WIDTH, HEIGHT, Some(background), shapes)
}

/// The shapes as an SVG of the given size; without a ground it is clear where nothing is drawn.
fn svg_of(width: i64, height: i64, ground: Option<Rgb>, shapes: &[Shape]) -> String {
    let mut o = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" viewBox=\"0 0 {width} {height}\">\n");
    if let Some(ground) = ground {
        writeln!(o, "<rect width=\"{width}\" height=\"{height}\" fill=\"{}\"/>", name(ground)).unwrap();
    }
    for s in shapes {
        match *s {
            Shape::Disc { x, y, r, fill } => {
                writeln!(o, "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{}\"/>", tenth(x), tenth(y), tenth(r), name(fill))
            }
            Shape::Ring { x, y, r, width, stroke } => writeln!(
                o,
                "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{}\"/>",
                tenth(x),
                tenth(y),
                tenth(r),
                name(stroke),
                tenth(width)
            ),
            Shape::Arc { r, x0, y0, x1, y1, width, stroke, .. } => writeln!(
                o,
                "<path d=\"M{} {}A{} {} 0 0 1 {} {}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{}\" stroke-linecap=\"round\"/>",
                tenth(x0),
                tenth(y0),
                tenth(r),
                tenth(r),
                tenth(x1),
                tenth(y1),
                name(stroke),
                tenth(width)
            ),
        }
        .unwrap();
    }
    o.push_str("</svg>\n");
    o
}

/// Samples in a pixel, each way. A pixel is 80 units: 8 samples, each of 10 units, so that
/// a tenth of a pixel is 8 units and every test is one of whole numbers.
const SAMPLES: i64 = 8;

impl Shape {
    /// The pixels that can be touched: x0, y0, x1, y1, the last ones not included.
    fn bounds(&self) -> (i64, i64, i64, i64) {
        let (x, y, reach) = match *self {
            Shape::Disc { x, y, r, .. } => (x, y, r),
            Shape::Ring { x, y, r, width, .. } | Shape::Arc { x, y, r, width, .. } => (x, y, r + width / 2 + 1),
        };
        let low = |v: i64| (v - reach).div_euclid(10).max(0);
        let high = |v: i64, most: i64| ((v + reach).div_euclid(10) + 2).min(most);
        (low(x), low(y), high(x, WIDTH), high(y, HEIGHT))
    }

    /// Is the point (in 1/80 of a pixel) inside?
    fn holds(&self, px: i64, py: i64) -> bool {
        let sq = |v: i64| v * v;
        match *self {
            Shape::Disc { x, y, r, .. } => sq(px - x * 8) + sq(py - y * 8) <= sq(r * 8),
            Shape::Ring { x, y, r, width, .. } => {
                let d = sq(px - x * 8) + sq(py - y * 8);
                d >= sq(r * 8 - width * 4) && d <= sq(r * 8 + width * 4)
            }
            Shape::Arc { x, y, r, x0, y0, x1, y1, width, .. } => {
                let (vx, vy) = (px - x * 8, py - y * 8);
                let (ax, ay, bx, by) = ((x0 - x) * 8, (y0 - y) * 8, (x1 - x) * 8, (y1 - y) * 8);
                let d = sq(vx) + sq(vy);
                let between = ax * vy - ay * vx >= 0 && vx * by - vy * bx >= 0;
                (between && d >= sq(r * 8 - width * 4) && d <= sq(r * 8 + width * 4))
                    || sq(px - x0 * 8) + sq(py - y0 * 8) <= sq(width * 4)
                    || sq(px - x1 * 8) + sq(py - y1 * 8) <= sq(width * 4)
            }
        }
    }

    fn colour(&self) -> Rgb {
        match *self {
            Shape::Disc { fill, .. } => fill,
            Shape::Ring { stroke, .. } | Shape::Arc { stroke, .. } => stroke,
        }
    }
}

/// The picture as rows of RGB: each shape is laid over what is there, by the share of the
/// pixel it covers.
pub fn raster(background: Rgb, shapes: &[Shape]) -> Vec<u8> {
    let mut out: Vec<u8> = (0..WIDTH * HEIGHT).flat_map(|_| background).collect();
    let all = SAMPLES * SAMPLES;
    for s in shapes {
        let (x0, y0, x1, y1) = s.bounds();
        let colour = s.colour();
        for y in y0..y1 {
            for x in x0..x1 {
                let mut n = 0;
                for j in 0..SAMPLES {
                    for i in 0..SAMPLES {
                        n += s.holds(x * 80 + i * 10 + 5, y * 80 + j * 10 + 5) as i64;
                    }
                }
                if n == 0 {
                    continue;
                }
                let at = ((y * WIDTH + x) * 3) as usize;
                for k in 0..3 {
                    out[at + k] = ((out[at + k] as i64 * (all - n) + colour[k] as i64 * n + all / 2) / all) as u8;
                }
            }
        }
    }
    out
}

/// The two files of a theme: (SVG, PNG).
pub fn files(seed: &str, theme: &str, palette_text: &str) -> Result<(String, Vec<u8>), String> {
    let p = palette(palette_text, theme)?;
    let shapes = shapes(seed, theme, &p);
    Ok((svg(p.background, &shapes), png::encode(WIDTH as usize, HEIGHT as usize, &raster(p.background, &shapes))))
}

/// The picture at the head of the documentation: the same raft in small, in the upper right
/// corner of a card, where no text is. (file, theme)
pub const HERO: [(&str, &str); 2] = [("raft-dark.svg", "os-dark"), ("raft-light.svg", "os-light")];
pub const HERO_WIDTH: i64 = 360;
pub const HERO_HEIGHT: i64 = 400;
const HERO_RADII: [(f64, usize); 4] = [(104.0, 1), (68.0, 2), (44.0, 3), (27.0, 2)];
const HERO_GAP: f64 = 5.0;
const HERO_EGG: f64 = 5.5;

/// The discs and the eggs of the hero, laid out from the left and then mirrored.
pub fn hero_layout(seed: &str) -> (Vec<Disc>, Vec<(f64, f64)>) {
    let (w, h) = (HERO_WIDTH as f64, HERO_HEIGHT as f64);
    let discs = grow(&format!("{seed}-hero"), &HERO_RADII, HERO_GAP, |x, y, r| x + r <= w - 8.0 && y + r <= h * 0.74);
    let eggs = eggs_of(&discs, HERO_EGG, (w * 0.36, h * 0.8)).into_iter().filter(|&(x, y)| x < w && y < h).collect::<Vec<_>>();
    (discs.iter().map(|d| Disc { x: w - d.x, ..*d }).collect(), eggs.iter().map(|&(x, y)| (w - x, y)).collect())
}

/// The hero of a theme as SVG. Its ground is the card it lies on, so it has none of its own.
pub fn hero(seed: &str, theme: &str, palette_text: &str) -> Result<String, String> {
    let p = palette(palette_text, theme)?;
    let light = theme == "os-light";
    let (discs, eggs) = hero_layout(seed);
    let family = [p.accent, mix(p.accent, p.fin_middle, 0.5), p.fin_middle];
    let share = if light { [0.20, 0.27, 0.34] } else { [0.26, 0.34, 0.42] };
    let mut tone = Rng::new(&format!("{seed}-hero-tone"));
    let mut out = Vec::new();
    for (i, c) in discs.iter().enumerate() {
        let u = ((HERO_WIDTH as f64 - c.x) / HERO_WIDTH as f64 * 0.75 + tone.draw() * 0.35).clamp(0.0, 0.999);
        let t = (u * 3.0).floor() as usize;
        let fill = mix(p.card, family[t], share[(i + t) % 3]);
        let (x, y) = (tenths(c.x), tenths(c.y));
        out.push(Shape::Disc { x, y, r: tenths(c.r), fill });
        if c.r >= 60.0 {
            let (ar, a0, a1) = (c.r * 0.74, PI * 1.08, PI * 1.40);
            let stroke = if light { mix(fill, p.card, 0.75) } else { mix(fill, p.foreground, 0.38) };
            out.push(Shape::Arc {
                x,
                y,
                r: tenths(ar),
                x0: tenths(c.x + ar * cos(a0)),
                y0: tenths(c.y + ar * sin(a0)),
                x1: tenths(c.x + ar * cos(a1)),
                y1: tenths(c.y + ar * sin(a1)),
                width: 30,
                stroke,
            });
        }
    }
    for (x, y) in eggs {
        out.push(Shape::Disc { x: tenths(x), y: tenths(y), r: tenths(HERO_EGG), fill: p.accent });
    }
    Ok(svg_of(HERO_WIDTH, HERO_HEIGHT, None, &out))
}

fn run(args: &[String]) -> Result<(), String> {
    let mut check = false;
    let mut root = ".".to_string();
    for a in args {
        match a.as_str() {
            "--check" => check = true,
            a if a.starts_with('-') => return Err(format!("usage: wallpaper [--check] [<root of the repository>] (not {a})")),
            a => root = a.to_string(),
        }
    }
    let root = Path::new(&root);
    let source = root.join("cli/data/theme.palette");
    let text = std::fs::read_to_string(&source).map_err(|e| format!("{}: {e}", source.display()))?;
    let mut stale = Vec::new();
    let mut total = 0;
    for theme in THEMES {
        let (svg, png) = files(SEED, theme, &text)?;
        total += png.len();
        for (ending, bytes) in [("svg", svg.as_bytes()), ("png", &png[..])] {
            let file = root.join(format!("assets/wallpaper/{theme}.{ending}"));
            if check {
                match std::fs::read(&file) {
                    Ok(there) if there == bytes => println!("ok   - {theme}.{ending} is what the generator writes ({} bytes)", bytes.len()),
                    _ => stale.push(format!("{theme}.{ending}")),
                }
            } else {
                std::fs::write(&file, bytes).map_err(|e| format!("{}: {e}", file.display()))?;
                println!("wrote {} ({} bytes)", file.display(), bytes.len());
            }
        }
    }
    for (file, theme) in HERO {
        let svg = hero(SEED, theme, &text)?;
        let path = root.join("docs/assets").join(file);
        if check {
            match std::fs::read(&path) {
                Ok(there) if there == svg.as_bytes() => println!("ok   - docs/assets/{file} is what the generator writes ({} bytes)", svg.len()),
                _ => stale.push(format!("docs/assets/{file}")),
            }
        } else {
            std::fs::write(&path, &svg).map_err(|e| format!("{}: {e}", path.display()))?;
            println!("wrote {} ({} bytes)", path.display(), svg.len());
        }
    }
    if !stale.is_empty() {
        return Err(format!("not what the generator writes: {} (run it without --check)", stale.join(", ")));
    }
    if total > 1024 * 1024 {
        return Err(format!("the three PNG files have {total} bytes together, more than 1 MiB"));
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("FAIL: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests;
