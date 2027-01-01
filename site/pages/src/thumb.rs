//! Thumbnails: runs/<id>/thumb/<path of the picture>, a PNG of at most MAX_SIDE pixels a side.
//!
//! A picture is read row by row and averaged over the area each small pixel covers, so the
//! memory used is that of the thumbnail and of one row, whatever the header of the file says.
//! The pictures are screens: few colours and large even areas. The thumbnail has at most
//! COLOURS of them, chosen for the least error, which makes it a third of its size in full
//! colour and looks the same.
//!
//! A thumbnail says in a text chunk what it was made of (VERSION, and the length and a hash of
//! the picture). One that is whole and says the right thing is kept as it is, so that a
//! publish only makes the new ones and the gh-pages branch only grows by those.

use crate::run::Run;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;

pub const MAX_SIDE: u32 = 480;
/// The largest thumbnail.
pub const MAX_BYTES: usize = 65_536;
/// The pictures that are read at all: the largest side, and the most pixels.
const MAX_SOURCE_SIDE: u32 = 16_384;
const MAX_SOURCE_PIXELS: u64 = 40_000_000;
const COLOURS: usize = 64;
/// Changes when the same picture would give another thumbnail.
const VERSION: u32 = 1;
const KEYWORD: &str = "Source";

/// Width and height.
type Size = (u32, u32);

/// The thumbnails of one run: by the path of the picture, their width and height.
#[derive(Default)]
pub struct Thumbs {
    pub sizes: HashMap<String, Size>,
    /// The pictures without a thumbnail that are within its bounds themselves (`whole`).
    pub small: HashMap<String, Size>,
    pub made: usize,
    pub kept: usize,
}

impl Thumbs {
    /// What stands for a picture where a big one may not: its thumbnail, or itself when it is
    /// small. The path in the run's directory, and the size.
    pub fn within_bounds(&self, picture: &str) -> Option<(String, Size)> {
        let thumb = self.sizes.get(picture).map(|size| (format!("thumb/{picture}"), *size));
        thumb.or_else(|| self.small.get(picture).map(|size| (picture.to_string(), *size)))
    }
}

/// A picture in three colours, averaged down.
pub struct Small {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<[u8; 3]>,
}

fn limits() -> png::Limits {
    // What the decoder may take for its own buffers: a row of the widest picture fits well.
    png::Limits { bytes: 16 << 20 }
}

/// The size of the thumbnail of a picture of w x h.
fn fit(w: u32, h: u32) -> Size {
    let side = w.max(h);
    if side <= MAX_SIDE {
        return (w, h);
    }
    let scale = |n: u32| ((u64::from(n) * u64::from(MAX_SIDE) + u64::from(side) / 2) / u64::from(side)).max(1) as u32;
    (scale(w), scale(h))
}

/// For each of `to` small pixels along a side of `from`: the pixels under it, and how much of
/// each.
fn spans(from: u32, to: u32) -> Vec<Vec<(usize, f32)>> {
    let step = f64::from(from) / f64::from(to);
    (0..to)
        .map(|i| {
            let (a, b) = (f64::from(i) * step, (f64::from(i + 1) * step).min(f64::from(from)));
            (a as u32..(b.ceil() as u32).min(from))
                .map(|p| (p as usize, (b.min(f64::from(p) + 1.0) - a.max(f64::from(p))) as f32))
                .filter(|(_, w)| *w > 0.0)
                .collect()
        })
        .collect()
}

/// Reads a PNG and averages it down. Transparent parts are white, as on a page.
pub fn shrink(data: &[u8]) -> Result<Small, String> {
    let mut decoder = png::Decoder::new_with_limits(std::io::Cursor::new(data), limits());
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let (w, h) = (reader.info().width, reader.info().height);
    if w.max(h) > MAX_SOURCE_SIDE || u64::from(w) * u64::from(h) > MAX_SOURCE_PIXELS {
        return Err(format!("it is {w}x{h}, more than is read"));
    }
    if reader.info().interlaced {
        return Err("it is interlaced".into());
    }
    let channels = reader.output_color_type().0.samples();
    let (tw, th) = fit(w, h);
    let columns = spans(w, tw);
    // The rows of the thumbnail each row of the picture is part of: two at most.
    let mut rows_of = vec![Vec::new(); h as usize];
    for (ty, span) in spans(h, th).into_iter().enumerate() {
        for (y, weight) in span {
            rows_of[y].push((ty, weight));
        }
    }
    let mut sums = vec![[0f32; 4]; tw as usize * th as usize];
    for targets in &rows_of {
        let row = reader.next_row().map_err(|e| e.to_string())?.ok_or("it ends before its last row")?;
        let row = row.data();
        for (tx, span) in columns.iter().enumerate() {
            let mut sum = [0f32; 4];
            for (x, weight) in span {
                let p = row.get(x * channels..(x + 1) * channels).ok_or("a row is too short")?;
                let (rgb, alpha) = match *p {
                    [g] => ([g; 3], 255),
                    [g, a] => ([g; 3], a),
                    [r, g, b] => ([r, g, b], 255),
                    [r, g, b, a] => ([r, g, b], a),
                    _ => return Err("it has an unknown number of channels".into()),
                };
                let alpha = f32::from(alpha) / 255.0;
                for (s, v) in sum.iter_mut().zip(rgb) {
                    *s += weight * (f32::from(v) * alpha + 255.0 * (1.0 - alpha));
                }
                sum[3] += weight;
            }
            for (ty, weight) in targets {
                let to = &mut sums[ty * tw as usize + tx];
                for (t, s) in to.iter_mut().zip(sum) {
                    *t += weight * s;
                }
            }
        }
    }
    reader.finish().map_err(|e| e.to_string())?;
    let pixels = sums.iter().map(|[r, g, b, n]| [r, g, b].map(|v| (v / n).round() as u8)).collect();
    Ok(Small { width: tw, height: th, pixels })
}

/// The colours of one entry of the palette, each with how often it occurs.
struct Group {
    colours: Vec<([u8; 3], f64)>,
    /// What is lost by showing them all as their mean, by channel.
    error: [f64; 3],
    mean: [f64; 3],
}

impl Group {
    fn new(colours: Vec<([u8; 3], f64)>) -> Group {
        let total: f64 = colours.iter().map(|(_, n)| n).sum();
        let about = |f: &dyn Fn(usize, f64) -> f64| {
            [0, 1, 2].map(|i| colours.iter().map(|(c, n)| f(i, f64::from(c[i])) * n).sum::<f64>())
        };
        let mean = about(&|_, v| v).map(|s| s / total);
        let error = about(&|i, v| (v - mean[i]).powi(2));
        Group { colours, error, mean }
    }
    fn widest(&self) -> (usize, f64) {
        (0..3).map(|i| (i, self.error[i])).fold((0, 0.0), |a, b| if b.1 > a.1 { b } else { a })
    }
}

/// At most `most` colours for the picture, and the place of each pixel's among them. The group
/// with the largest error is split at its mean until there are enough.
pub fn reduce(pixels: &[[u8; 3]], most: usize) -> (Vec<[u8; 3]>, Vec<u8>) {
    let mut counts: BTreeMap<[u8; 3], f64> = BTreeMap::new();
    for p in pixels {
        *counts.entry(*p).or_default() += 1.0;
    }
    let mut groups = vec![Group::new(counts.into_iter().collect())];
    while groups.len() < most {
        let Some((at, (channel, error))) =
            groups.iter().map(Group::widest).enumerate().reduce(|a, b| if b.1 .1 > a.1 .1 { b } else { a })
        else {
            break;
        };
        if error <= 0.0 {
            break;
        }
        let group = groups.swap_remove(at);
        let (low, high): (Vec<_>, Vec<_>) =
            group.colours.iter().partition(|(c, _)| f64::from(c[channel]) <= group.mean[channel]);
        if low.is_empty() || high.is_empty() {
            groups.push(group);
            break;
        }
        groups.push(Group::new(low));
        groups.push(Group::new(high));
    }
    let mut place = HashMap::new();
    for (i, group) in groups.iter().enumerate() {
        place.extend(group.colours.iter().map(|(c, _)| (*c, i as u8)));
    }
    let palette = groups.iter().map(|g| g.mean.map(|v| v.round() as u8)).collect();
    (palette, pixels.iter().map(|p| place[p]).collect())
}

fn encode(small: &Small, colours: usize, source: &str) -> Result<Vec<u8>, png::EncodingError> {
    let (palette, places) = reduce(&small.pixels, colours);
    let depth = if palette.len() <= 16 { png::BitDepth::Four } else { png::BitDepth::Eight };
    let data = if depth == png::BitDepth::Eight {
        places
    } else {
        let row = |r: &[u8]| r.chunks(2).map(|p| p[0] << 4 | p.get(1).unwrap_or(&0)).collect::<Vec<_>>();
        places.chunks(small.width as usize).flat_map(row).collect()
    };
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, small.width, small.height);
    encoder.set_color(png::ColorType::Indexed);
    encoder.set_depth(depth);
    encoder.set_palette(palette.concat());
    encoder.set_compression(png::Compression::High);
    encoder.set_filter(png::Filter::NoFilter);
    encoder.add_text_chunk(KEYWORD.into(), source.into())?;
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&data)?;
    writer.finish()?;
    Ok(out)
}

/// What a thumbnail says of the picture it was made of.
fn source_of(data: &[u8]) -> String {
    let hash = data.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3));
    format!("v{VERSION} {} {hash:016x}", data.len())
}

/// The last chunk of every PNG.
const END: &[u8] = b"\0\0\0\0IEND\xaeB`\x82";

/// The size of a thumbnail and what it says it was made of, or why it is none: it must be a
/// whole PNG within the bounds, every checksum right and nothing after its end. A picture that
/// is all that can stand for its thumbnail.
pub fn whole(data: &[u8]) -> Result<(Size, String), String> {
    if data.len() > MAX_BYTES {
        return Err(format!("it has {} bytes", data.len()));
    }
    // By itself the decoder passes over a damaged chunk that is no part of the picture.
    let mut options = png::DecodeOptions::default();
    options.set_ignore_checksums(false);
    options.set_skip_ancillary_crc_failures(false);
    let mut decoder = png::Decoder::new_with_options(std::io::Cursor::new(data), options);
    decoder.set_limits(limits());
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let info = reader.info();
    let size = (info.width, info.height);
    let source = info.uncompressed_latin1_text.iter().find(|t| t.keyword == KEYWORD);
    let source = source.map_or_else(String::new, |t| t.text.clone());
    if size.0.max(size.1) > MAX_SIDE {
        return Err(format!("it is {}x{}", size.0, size.1));
    }
    while reader.next_row().map_err(|e| e.to_string())?.is_some() {}
    reader.finish().map_err(|e| e.to_string())?;
    if data.windows(END.len()).position(|w| w == END) != Some(data.len() - END.len()) {
        return Err("it does not stop at its end".into());
    }
    Ok((size, source))
}

/// The size of a thumbnail that is whole and was made of this source.
fn valid(path: &Path, source: &str) -> Option<Size> {
    let (size, made_of) = whole(&fs::read(path).ok()?).ok()?;
    (made_of == source).then_some(size)
}

/// The thumbnail of a picture, its file and its size.
fn make(data: &[u8]) -> Result<(Vec<u8>, Size), String> {
    let source = source_of(data);
    let small = shrink(data)?;
    let mut made = encode(&small, COLOURS, &source).map_err(|e| e.to_string())?;
    if made.len() > MAX_BYTES {
        made = encode(&small, COLOURS / 4, &source).map_err(|e| e.to_string())?;
    }
    if made.len() > MAX_BYTES {
        return Err(format!("its thumbnail has {} bytes, more than {MAX_BYTES}", made.len()));
    }
    Ok((made, (small.width, small.height)))
}

/// Whether a picture can stand for its run on a card, by itself or as its thumbnail.
pub fn usable(path: &Path) -> bool {
    fs::read(path).is_ok_and(|data| whole(&data).is_ok() || make(&data).is_ok())
}

/// The thumbnail of `picture` (a path in the run's directory): its size, and whether it was
/// made now. None for a picture that is as small itself: no more bytes, and within the bounds.
fn thumbnail(dir: &Path, picture: &str) -> Result<Option<(Size, bool)>, String> {
    let data = fs::read(dir.join(picture)).map_err(|e| e.to_string())?;
    let source = source_of(&data);
    let path = dir.join("thumb").join(picture);
    let folder = path.parent().unwrap_or(dir);
    if [&dir.join("thumb"), folder].iter().any(|p| p.is_symlink()) {
        return Err("thumb/ is a link to another place".into());
    }
    if !path.is_symlink() {
        if let Some(size) = valid(&path, &source) {
            return Ok(Some((size, false)));
        }
    }
    // One of an older form of the picture, or a link: neither stays, whatever comes next.
    let _ = fs::remove_file(&path);
    let (made, size) = make(&data)?;
    if made.len() >= data.len() && whole(&data).is_ok() {
        return Ok(None);
    }
    fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    fs::write(&path, made).map_err(|e| e.to_string())?;
    Ok(Some((size, true)))
}

/// The pictures a run lists, as paths in its directory, the one that says most of it first: the
/// last of the desktop in the smoke test (the browser with a page), the others of it, the
/// views, those of the showcase. As in Run::shots, a name that is no file of the run is left out.
pub fn pictures(run: &Run) -> Vec<String> {
    let (views, desktop): (Vec<_>, Vec<_>) = run.shots().into_iter().partition(|s| s.is_view);
    let shots = desktop.iter().rev().chain(&views).map(|s| s.name.to_string());
    let (captures, _) = run.showcase();
    shots.chain(captures.iter().filter(|c| c.kind == "picture" && plain(&c.file)).map(|c| format!("showcase/{}", c.file))).collect()
}

/// A name that is a file of the run's directory and nothing else.
fn plain(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\', '\0'])
}

/// Makes what is missing of the thumbnails of a run. A picture that gives none is named on
/// stderr and has no entry: the pages show the picture itself.
pub fn of_run(run: &Run) -> Thumbs {
    let mut out = Thumbs::default();
    for picture in pictures(run) {
        match thumbnail(&run.dir, &picture) {
            Ok(Some((size, new))) => {
                out.sizes.insert(picture, size);
                *(if new { &mut out.made } else { &mut out.kept }) += 1;
                continue;
            }
            Ok(None) => {}
            Err(why) => eprintln!("ci-pages: no thumbnail of {picture} of run {}, the page shows it in full: {why}", run.id),
        }
        if let Some((size, _)) = fs::read(run.dir.join(&picture)).ok().and_then(|data| whole(&data).ok()) {
            out.small.insert(picture, size);
        }
    }
    out
}
