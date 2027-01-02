// SPDX-License-Identifier: Apache-2.0
//! Which place each tile of a view has in a window of this size, and each widget in its tile
//! (D07.12). The numbers are those of the Raft look (D08.10), in points. Nothing here depends on
//! what the sources say, but for one thing: a table that has no row gives its room to the others.
use crate::draw::{bold, Pen};
use egui::{pos2, vec2, Rect};
use view_core::model::Model;
use view_core::tiles::{columns_in, flexible, keys, split, tiles, widths, Tile};
use view_core::ui::over_time;
use view_core::{model::State, Kind};

/// Between two tiles, and between them and the line of the keys.
pub const GAP: f32 = 8.0;
/// Inside a tile: over its first line, left and right of it, under its buttons.
pub const TOP: f32 = 12.0;
pub const SIDE: f32 = 16.0;
pub const END: f32 = 6.0;
/// The line with the name of a tile, and what is free under it.
pub const HEAD: f32 = 32.0;
pub const UNDER: f32 = 6.0;
/// A row, the names of the columns, a line of a log.
pub const ROW: f32 = 28.0;
pub const COLS: f32 = 24.0;
pub const LINE: f32 = 20.0;
/// A line that only says something, one that can be changed, and the name of a form.
const SAYS: f32 = 24.0;
const TAKES: f32 = 40.0;
const FORM: f32 = 28.0;
/// The buttons at the end of a tile; a second line of them, if they do not fit in one.
const BAR: f32 = 40.0;
const MORE: f32 = 36.0;
pub const BUTTON: f32 = 30.0;
/// A column is not narrower than this, and there are at most three.
const COLUMN: f32 = 316.0;
const MOST: usize = 3;
/// A table, list, log or chart with its name is never lower than this: two rows.
const LOW: f32 = TOP + HEAD + UNDER + COLS + 2.0 * ROW;
/// One value on its scale.
pub const VALUE: f32 = TOP + HEAD + UNDER + 48.0;

/// What is drawn in a tile, apart from the tile.
pub enum Part {
    Single(usize),
    Button(usize),
    Flex(usize),
}

pub struct Placed {
    pub key: String,
    pub tile: Tile,
    /// From the upper left corner of the view.
    pub rect: Rect,
}

fn line(k: Kind) -> f32 {
    match k {
        Kind::Form => FORM,
        Kind::Field | Kind::Toggle | Kind::Slider => TAKES,
        _ => SAYS,
    }
}

/// The buttons of a tile `w` wide, from the upper left corner of their bar, and how high that is.
fn bar(pen: &Pen, m: &Model, t: &Tile, w: f32) -> (Vec<Rect>, f32) {
    if t.buttons.is_empty() {
        return (vec![], 0.0);
    }
    let room = w - 2.0 * SIDE;
    let (mut all, mut x, mut y) = (vec![], 0.0, (BAR - BUTTON) / 2.0);
    for i in t.buttons.clone() {
        // As wide as with the keyboard on it, so that it stays as it is when that comes.
        let wide = pen.lay(&m.label(i), bold(14.0), pen.t.foreground, room).size().x;
        let bw = (wide + 2.0 * SIDE).ceil().clamp(64.0, room.max(64.0));
        if x > 0.0 && x + bw > room {
            (x, y) = (0.0, y + MORE);
        }
        all.push(Rect::from_min_size(pos2(SIDE + x, y), vec2(bw, BUTTON)));
        x += bw + 8.0;
    }
    (all, y + (BAR + BUTTON) / 2.0)
}

/// The body of a tile, if it is the one that can have any height.
fn flex(m: &Model, t: &Tile) -> Option<usize> {
    t.body.clone().next().filter(|&i| flexible(m.view.widgets[i].kind))
}

/// The height of a tile that has one, or the least of one that takes what there is.
fn least(pen: &Pen, m: &Model, t: &Tile, w: f32) -> f32 {
    let bar = bar(pen, m, t, w).1;
    if flex(m, t).is_some() {
        return LOW + if bar > 0.0 { bar + END } else { TOP };
    }
    let lines: f32 = t.body.clone().map(|i| line(m.view.widgets[i].kind)).sum();
    match (lines == 0.0, bar == 0.0) {
        (true, _) => END + bar + END,
        (false, true) => TOP + lines + TOP,
        (false, false) => TOP + lines + UNDER + bar + END,
    }
}

/// How much of the room a tile gets that takes what there is.
fn weight(m: &Model, t: &Tile) -> f32 {
    match flex(m, t).map(|i| m.view.widgets[i].kind) {
        Some(Kind::Table | Kind::Log) => 3.0,
        Some(_) => 2.0,
        None => 0.0,
    }
}

/// A chart of one value that is all there is in its view: a line with two ends, not a curve.
fn value(m: &Model) -> bool {
    matches!(&m.view.widgets[..], [wd] if wd.kind == Kind::Chart)
        && matches!(&m.w[0].state, State::Chart(c) if !over_time(&m.view.widgets[0], c.len()))
}

/// Where the tiles are in a view `w` wide of which `room` is shown at a time, in file order, and
/// how high it is. `empty`: those that have no row.
pub fn place(pen: &Pen, m: &Model, w: f32, room: f32, empty: &[String]) -> (Vec<Placed>, f32) {
    let all = tiles(&m.view);
    let names = keys(&m.view, &all);
    let free = |i: usize| flex(m, &all[i]).is_some();
    // To find the columns, a tile counts as high as it is in a window of a common size.
    let asks = |i: usize, w: f32| least(pen, m, &all[i], w) + 60.0 * weight(m, &all[i]);
    let mut n = columns_in(w, COLUMN, GAP, MOST, all.len());
    let columns = loop {
        let asked: Vec<f32> = (0..all.len()).map(|i| asks(i, w / n as f32)).collect();
        let columns = split(&asked, n);
        // A column without anything that fills it would leave a hole in the window.
        if n == 1 || columns.iter().all(|c| c.clone().any(free)) {
            break columns;
        }
        n -= 1;
    };
    let heavy: Vec<f32> = columns.iter().map(|c| c.clone().map(|i| weight(m, &all[i])).fold(1.0, f32::max)).collect();
    let (mut placed, mut long, mut x) = (vec![], 0.0f32, 0.0);
    for (column, cw) in columns.into_iter().zip(widths(&heavy, w, COLUMN, GAP)) {
        let lows: Vec<f32> = column.clone().map(|i| least(pen, m, &all[i], cw)).collect();
        // What the column has over what it needs goes to those that take it, by weight; one without
        // a row takes none if there is another.
        let bare = |i: usize| empty.contains(&names[i]);
        let others = column.clone().any(|i| free(i) && !bare(i));
        let share = |i: usize| if bare(i) && others { 0.0 } else { weight(m, &all[i]) };
        let shares: f32 = column.clone().map(share).sum();
        let gaps = GAP * column.len().saturating_sub(1) as f32;
        let over = (room - gaps - lows.iter().sum::<f32>()).max(0.0);
        let (mut y, mut part) = (0.0f32, 0.0);
        let first = column.start;
        for i in column {
            let mut h = lows[i - first];
            if shares > 0.0 {
                // From the sum, so that what is rounded off does not add up.
                let before = (over * part / shares).round();
                part += share(i);
                h += (over * part / shares).round() - before;
            }
            if value(m) {
                h = VALUE;
            }
            let rect = Rect::from_min_size(pos2(x, y), vec2(cw, h));
            placed.push(Placed { key: names[i].clone(), tile: all[i].clone(), rect });
            y += h + GAP;
        }
        long = long.max(y - GAP);
        x += cw + GAP;
    }
    (placed, long)
}

/// The widgets of a tile of this size, from its upper left corner.
pub fn parts(pen: &Pen, m: &Model, t: &Tile, size: egui::Vec2) -> Vec<(Rect, Part)> {
    let (buttons, high) = bar(pen, m, t, size.x);
    let end = size.y - if high > 0.0 { high + END } else { TOP };
    let mut all = vec![];
    if let Some(i) = flex(m, t) {
        all.push((Rect::from_min_max(pos2(0.0, 0.0), pos2(size.x, end)), Part::Flex(i)));
    } else {
        let mut y = TOP;
        for i in t.body.clone() {
            let h = line(m.view.widgets[i].kind);
            all.push((Rect::from_min_size(pos2(0.0, y), vec2(size.x, h)), Part::Single(i)));
            y += h;
        }
    }
    let down = vec2(0.0, size.y - END - high);
    all.extend(t.buttons.clone().zip(buttons).map(|(i, r)| (r.translate(down), Part::Button(i))));
    all
}

/// The line of the keys at the lower edge of a window.
pub const FOOT: f32 = 34.0;
