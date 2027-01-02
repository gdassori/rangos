// SPDX-License-Identifier: Apache-2.0
//! T07.10 and T08.24: the tiles of a view in a window of its own, in the session of the desktop
//! (`views-look` and `views-tiles`, test/vw_gui.py). What is looked at are the pixels of pictures that grim takes:
//!
//! - the shapes of the Raft look (D08.10) in all three themes: the surface inside its round corners and
//!   what is behind the window outside of them, a view with the keyboard and one without, and a question;
//! - the tiles find their places (D07.12): columns by the width of the window, tiles on their way
//!   between two layouts, and none on its way with motion off;
//! - a file that changes under an open view: a new command waits for a yes, a text that does not pass
//!   changes nothing.
//!
//! The session has no window when this starts, and none when it ends.
use crate::machine::Machine;
use crate::views::{desktop, user};
use crate::Report;
use std::ops::Range;
use std::path::Path;
use std::process::Child;

pub type Colour = [u8; 3];

/// What grim writes with `-t ppm`: `P6 <width> <height> 255`, and three bytes for each pixel.
#[derive(Clone, PartialEq)]
pub struct Picture {
    pub w: usize,
    pub h: usize,
    px: Vec<u8>,
}

impl Picture {
    pub fn read(bytes: &[u8]) -> Option<Picture> {
        let mut at = 0;
        let mut word = || {
            let from = at + bytes[at..].iter().position(|b| !b.is_ascii_whitespace())?;
            let to = from + bytes[from..].iter().position(u8::is_ascii_whitespace)?;
            at = to;
            std::str::from_utf8(&bytes[from..to]).ok()
        };
        let (kind, w, h, most) = (word()?, word()?.parse().ok()?, word()?.parse().ok()?, word()?);
        let px = bytes.get(at + 1..)?.to_vec();
        (kind == "P6" && most == "255" && px.len() == w * h * 3).then_some(Picture { w, h, px })
    }

    pub fn at(&self, x: usize, y: usize) -> Colour {
        let i = (y * self.w + x) * 3;
        [self.px[i], self.px[i + 1], self.px[i + 2]]
    }

    /// Where a line of the picture is another one than that of `behind`: the tiles that it goes
    /// through. Between two of them there are 8 points of what is behind the window.
    fn tiles(&self, y: usize, behind: &Picture, line: usize) -> Vec<Range<usize>> {
        let mut all: Vec<Range<usize>> = vec![];
        for x in (0..self.w).filter(|&x| self.at(x, y) != behind.at(x, line)) {
            match all.last_mut() {
                Some(last) if x < last.end + 5 => last.end = x + 1,
                _ => all.push(x..x + 1),
            }
        }
        all
    }
}

/// The height of the screen at which the tiles are counted: no text begins there in every theme.
const LINE: usize = 400;
const KEYS: usize = 34;

struct Screen<'a> {
    m: &'a mut Machine,
    /// The environment of a program of the session.
    env: String,
    behind: Picture,
}

impl Screen<'_> {
    /// A workspace without a window, and a ground of one colour that no theme has: with high contrast
    /// the surface is as black as the wallpaper.
    fn on_a_plain_ground(m: &mut Machine) -> Result<Screen<'_>, String> {
        let env = desktop(m)?;
        let mut s = Screen { m, env, behind: Picture { w: 0, h: 0, px: vec![] } };
        s.run("swaymsg -q workspace number 9")?;
        s.run("swaymsg -q 'output * bg #305070 solid_color'")?;
        if !s.m.until(20.0, || s.take("").is_ok_and(|p| p.px.chunks(3).all(|c| c == [0x30, 0x50, 0x70]))) {
            return Err("the screen does not become one colour".into());
        }
        s.behind = s.take("")?;
        Ok(s)
    }

    /// The wallpaper again. swaymsg waits three seconds for the answer, and a slow machine may need more.
    fn leave(&self) -> Result<(), String> {
        self.run("swaymsg -q workspace number 1")?;
        let _ = self.run("swaymsg -q reload");
        self.m.rest(3.0);
        Ok(())
    }

    fn run(&self, command: &str) -> Result<String, String> {
        user(self.m, &format!("{} {command}", self.env))
    }

    fn take(&self, args: &str) -> Result<Picture, String> {
        let file = "/tmp/tiles.ppm";
        self.run(&format!("grim -t ppm {args} {file}"))?;
        let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
        Picture::read(&bytes).ok_or(format!("{file}: no picture of grim"))
    }

    fn tiles(&self) -> Result<Vec<Range<usize>>, String> {
        Ok(self.take("")?.tiles(LINE, &self.behind, LINE))
    }

    /// Waits until the same number of tiles stands side by side in two pictures.
    fn settles(&self, n: usize) -> (bool, String) {
        let mut last = None;
        let good = self.m.until(20.0, || {
            let now = self.tiles();
            let same = last.as_ref().is_some_and(|l| *l == now) && now.as_ref().is_ok_and(|t| t.len() == n);
            last = Some(now);
            same
        });
        (good, format!("the tiles at y={LINE}: {last:?}, not {n}"))
    }

    fn open(&self, view: &str) -> Result<Child, String> {
        self.m.start(&format!("{} vw-gui {view}", self.env))
    }

    /// The view that has the keyboard is closed with its key.
    fn close(&mut self, view: Child) -> Result<(), String> {
        self.m.types("q")?;
        self.m.end(view, 20.0).map(drop)
    }

    /// Pictures of one line, one right after the other, while `z` enlarges a tile and puts it back four
    /// times: how many of them show the tiles neither as they are before nor as they are after, and how
    /// many there are.
    fn on_their_way(&mut self) -> Result<(usize, usize), String> {
        let from = self.tiles()?;
        self.m.types("z")?;
        let (large, told) = self.settles(1);
        let to = self.tiles()?;
        self.m.types("z")?;
        if !large || !self.settles(from.len()).0 {
            return Err(format!("z does not enlarge a tile and put it back: {told}"));
        }
        self.run("sh -c 'rm -f /tmp/way-*'")?;
        let strip = format!("i=0; while [ ! -e /tmp/way-end ] && [ $i -lt 900 ]; do grim -t ppm -g \"0,{LINE} {}x1\" /tmp/way-$i.ppm; i=$((i+1)); done", self.behind.w);
        let taking = self.m.start(&format!("{} sh -c '{strip}'", self.env))?;
        for _ in 0..8 {
            self.m.types("z")?;
            self.m.rest(1.0);
        }
        self.run("touch /tmp/way-end")?;
        self.m.end(taking, 20.0)?;
        let (mut between, mut all) = (0, 0);
        while let Ok(bytes) = std::fs::read(format!("/tmp/way-{all}.ppm")) {
            let now = Picture::read(&bytes).ok_or("no picture of a line")?.tiles(0, &self.behind, LINE);
            between += usize::from(now != from && now != to);
            all += 1;
        }
        Ok((between, all))
    }
}

/// A colour of `rang theme --json`.
pub fn colour(json: &str, name: &str) -> Result<Colour, String> {
    let of = || {
        let hex = json.split_once(&format!("\"{name}\":\"#"))?.1.get(..6)?;
        let n = u32::from_str_radix(hex, 16).ok()?;
        Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
    };
    of().ok_or(format!("no colour {name} in {json}"))
}

/// The places of a picture that have another colour than they should.
fn wrong(p: &Picture, want: &[(&str, usize, usize, Colour)]) -> Vec<String> {
    let other = want.iter().filter(|(_, x, y, c)| p.at(*x, *y) != *c);
    other.map(|(what, x, y, c)| format!("{what} at {x},{y}: {:?}, not {c:?}", p.at(*x, *y))).collect()
}

fn look(s: &mut Screen, report: &mut Report, theme: &str) -> Result<(), String> {
    s.run(&format!("rang theme {theme}"))?;
    let json = s.run("rang theme --json")?;
    let (card, edge, accent, ground) = (colour(&json, "card")?, colour(&json, "box_line")?, colour(&json, "accent")?, colour(&json, "background")?);
    let view = s.open("processes")?;
    let (good, told) = s.settles(2);
    report.check(&format!("T07.10: in a wide window the tiles of processes stand in two columns ({theme})"), good, &told);
    let p = s.take("")?;
    let Some(right) = p.tiles(LINE, &s.behind, LINE).pop().filter(|t| t.len() > 200) else { return Err(told) };
    let (low, b) = (p.h - KEYS, |x, y| s.behind.at(x, y));
    let places = [
        ("behind the corner of the first tile", 1, 1, b(1, 1)),
        ("the edge of it, which has no keyboard", 60, 0, edge),
        ("its surface", 60, 6, card),
        ("behind the corner of the tile with the keyboard", right.start + 2, 2, b(right.start + 2, 2)),
        ("its ring", right.start + 60, 1, accent),
        ("its surface", right.start + 60, 6, card),
        ("between two tiles", right.start - 4, LINE, b(right.start - 4, LINE)),
        ("behind the corner of the line of the keys", 1, p.h - 2, b(1, p.h - 2)),
        ("the line of the keys", 30, low + 4, card),
    ];
    let bad = wrong(&p, &places);
    report.check(&format!("T08.24: the shapes of a view are round, and what is behind it shows around them ({theme})"), bad.is_empty(), &bad.join("\n"));

    // A question: the first button asks nothing of anybody but the person.
    s.m.types("\t\n")?;
    let mut asked = None;
    let came = s.m.until(20.0, || {
        asked = s.take("").ok().filter(|p| p.at(60, 0) != edge);
        asked.is_some()
    });
    let p = asked.unwrap_or(p);
    let (x, mixed) = (p.w / 2, |a: Colour, b: Colour| [0, 1, 2].map(|i| (f32::from(a[i]) * 0.72 + f32::from(b[i]) * 0.28).round() as i32));
    // The edge of a tile: with high contrast a surface is as black as what dims it.
    let dim = p.at(60, 0);
    let close = (0..3).all(|i| (i32::from(dim[i]) - mixed(ground, edge)[i]).abs() <= 2);
    // From the middle of its width down: the ring, the surface, and at the end the ring again.
    let rings: Vec<usize> = (1..p.h).filter(|&y| p.at(x, y) == accent && p.at(x, y - 1) != accent).collect();
    let body = rings.first().is_some_and(|&y| p.at(x, y + 6) == card) && rings.len() >= 2;
    let clear = p.at(1, 1) == s.behind.at(1, 1) && p.at(right.start - 4, 2) == s.behind.at(right.start - 4, 2);
    report.check(&format!("T08.24: a question has its ring and its surface, the view behind it is dimmed, and what is around the tiles is not ({theme})"),
        came && close && body && clear, &format!("came {came}, the edge of a tile {dim:?}, not {:?}, rings from y={rings:?}, around {clear}", mixed(ground, edge)));
    s.m.types("n")?;
    s.m.rest(1.0);

    // Another window takes the keyboard: no ring any more, and its dot is a ring.
    let other = s.open("disk")?;
    let gone = s.m.until(20.0, || s.take("").is_ok_and(|p| (1..p.w / 2 - 20).all(|x| p.at(x, LINE) != accent)));
    s.m.rest(2.0);
    let p = s.take("")?;
    let side = p.tiles(LINE, &s.behind, LINE);
    // The gaps of sway take the rest.
    let half = |t: &Range<usize>| t.len() > p.w / 2 - 40;
    report.check(&format!("T07.10: with half of the width they stand in one column ({theme})"), side.len() == 2 && side.iter().all(half), &format!("the tiles of both windows at y={LINE}: {side:?}"));
    let row = |x: Range<usize>| x.filter(|&x| (0..p.h).any(|y| p.at(x, y) == accent)).count();
    let (here, there) = (row(0..p.w / 2 - 10), row(p.w / 2 + 10..p.w));
    // The line of the keys: in the middle of its dot the surface is seen, or the dot is full.
    let (dot, full) = (p.at(14 + 21, p.h - 14 - 17), p.at(p.w / 2 + 7 + 21, p.h - 14 - 17));
    report.check(&format!("T08.24: a view without the keyboard has no ring, and its mark is an open circle ({theme})"),
        gone && dot == card && full == accent && there > 400, &format!("accent in {here} columns of it and {there} of the other one; its mark {dot:?}, that of the other {full:?}"));
    s.close(other)?;
    s.m.rest(1.0);
    s.close(view)
}

/// `views-look`.
pub fn looks(m: &mut Machine, report: &mut Report) -> Result<(), String> {
    let mut s = Screen::on_a_plain_ground(m)?;
    for theme in ["os-light", "contrast", "os-dark"] {
        look(&mut s, report, theme)?;
    }
    s.leave()
}

/// `views-tiles`.
pub fn moves(m: &mut Machine, report: &mut Report) -> Result<(), String> {
    let mut s = Screen::on_a_plain_ground(m)?;
    // Motion: `z` gives the tile with the keyboard the whole window, with nothing of sway in between.
    for (motion, turned) in [(true, "on"), (false, "off")] {
        s.run(&format!("rang ui motion {turned}"))?;
        let view = s.open("processes")?;
        let (good, told) = s.settles(2);
        report.check(&format!("T07.10: with motion {turned} the view opens in two columns"), good, &told);
        s.m.rest(1.0);
        // A slow machine takes one picture in the time of a few moves: then again.
        let (mut between, mut all) = (0, 0);
        for _ in 0..if motion { 6 } else { 1 } {
            let (b, a) = s.on_their_way()?;
            (between, all) = (between + b, all + a);
            if between > 0 {
                break;
            }
        }
        let what = if motion { "pictures show a tile on its way" } else { "with motion off no picture shows a tile on its way: the first one is the last" };
        report.check(&format!("T07.10: {what} ({between} of {all})"), all > 0 && (between > 0) == motion, "");
        s.close(view)?;
    }
    s.run("rang ui motion on")?;

    // The file changes while the view is open.
    let (file, ran) = ("/tmp/tiles-live.view", "/tmp/tiles-ran");
    let write = |text: &str| std::fs::write(file, text).map_err(|e| format!("{file}: {e}"));
    let first = "view \"Live\"\ntable a \"A\" <- seq 1 5 | cols n\ntable b \"B\" <- seq 1 5 | cols n\n";
    write(first)?;
    let view = s.open(file)?;
    let (good, told) = s.settles(2);
    report.check("T07.10: a view with two tables has two tiles side by side", good, &told);
    write(&format!("{first}table c \"C\" <- sh -c 'echo 1; touch {ran}' | cols n\n"))?;
    let asked = s.m.until(20.0, || s.tiles().is_ok_and(|t| t.len() != 2));
    s.m.rest(3.0);
    let waits = !Path::new(ran).exists();
    report.check("T07.10: a new command in the file is asked about, and does not run before the yes", asked && waits, &format!("asked {asked}, not run {waits}"));
    s.m.types("y")?;
    let (three, told) = s.settles(3);
    report.check("T07.10: after the yes its tile is there, without opening the view again", three && s.m.until(10.0, || Path::new(ran).exists()), &told);
    write("view \"Live\"\ntable a \"A\" <- \n")?;
    s.m.rest(3.0);
    let (three, told) = s.settles(3);
    report.check("T07.10: a text that does not pass `check` leaves the view as it was", three, &told);
    write(first)?;
    let (two, told) = s.settles(2);
    report.check("T07.10: a tile that is taken out of the file goes, and the others take its room", two, &told);
    s.close(view)?;
    s.leave()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(line: &[u8]) -> Picture {
        Picture { w: line.len(), h: 1, px: line.iter().flat_map(|&b| [b; 3]).collect() }
    }

    #[test]
    fn a_picture_of_grim_is_read() {
        let p = Picture::read(b"P6\n2 1\n255\n\x01\x02\x03\n\n ").unwrap();
        assert_eq!((p.w, p.h, p.at(0, 0), p.at(1, 0)), (2, 1, [1, 2, 3], [10, 10, 32]));
        for bad in [&b"P6\n2 1\n255\n\x01\x02\x03"[..], b"P5 1 1 255 \x01\x02\x03", b"", b"P6"] {
            assert!(Picture::read(bad).is_none());
        }
    }

    #[test]
    fn tiles_are_where_the_ground_is_covered() {
        let ground = picture(&[7; 30]);
        let mut line = [7; 30];
        line[2..10].fill(9);
        line[5] = 7; // a pixel that is by chance what is behind it makes no second tile
        line[18..30].fill(8);
        assert_eq!(picture(&line).tiles(0, &ground, 0), [2..10, 18..30]);
        assert!(ground.tiles(0, &ground, 0).is_empty());
    }

    #[test]
    fn the_colours_of_the_theme_are_found() {
        let json = r##"{"palette":{"card":"#1b1e25","box_line":"#6c7689"}}"##;
        assert_eq!(colour(json, "card"), Ok([0x1b, 0x1e, 0x25]));
        assert!(colour(json, "accent").is_err() && colour("\"card\":\"#12", "card").is_err());
    }
}
