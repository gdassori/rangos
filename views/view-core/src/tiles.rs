// SPDX-License-Identifier: Apache-2.0
//! Where the parts of a view stand in a window, and how they get from one place to another (D07.12).
//! Nothing here draws or knows a clock of its own: a renderer gives the room, the heights and the
//! time, and gets rectangles. The file of a view says nothing about places.
use crate::{Kind, View};
use std::ops::Range;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// A part of a view that stays together: one table, list, log or chart, or lines that stand
/// together, with the buttons that come after it.
#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    /// The widgets of it, without the buttons.
    pub body: Range<usize>,
    pub buttons: Range<usize>,
}

impl Tile {
    pub fn has(&self, widget: usize) -> bool {
        self.body.contains(&widget) || self.buttons.contains(&widget)
    }
}

/// Whether a widget has a height that depends on its data or its room; the others take a line.
pub fn flexible(k: Kind) -> bool {
    matches!(k, Kind::Table | Kind::List | Kind::Log | Kind::Chart)
}

/// The tiles of a view, in file order. Every widget is in exactly one.
pub fn tiles(view: &View) -> Vec<Tile> {
    let ws = &view.widgets;
    let run = |from: usize, is: &dyn Fn(Kind) -> bool| (from..ws.len()).find(|&i| !is(ws[i].kind)).unwrap_or(ws.len());
    let (mut all, mut i) = (vec![], 0);
    while i < ws.len() {
        let end = match ws[i].kind {
            Kind::Button => i, // the first thing in the file: a tile of buttons alone
            k if flexible(k) => i + 1,
            _ => run(i, &|k| !flexible(k) && k != Kind::Button),
        };
        let last = run(end, &|k| k == Kind::Button);
        all.push(Tile { body: i..end, buttons: end..last });
        i = last;
    }
    all
}

/// What a tile is called from one version of a file to the next: the kind and the name of its
/// first widget. Of several with one name, the n-th of them.
pub fn keys(view: &View, tiles: &[Tile]) -> Vec<String> {
    let mut all: Vec<String> = vec![];
    for t in tiles {
        let wd = &view.widgets[t.body.start];
        let name = format!("{} {}", wd.kind.kw(), wd.id.as_ref().or(wd.label.as_ref()).map_or("", |s| s));
        let nth = all.iter().filter(|k| k.rsplit_once('#').is_some_and(|(n, _)| n == name)).count();
        all.push(format!("{name}#{nth}"));
    }
    all
}

/// How many columns have room in `w`: each at least `least` wide with `gap` between them, never more
/// than `most` or than there are tiles.
pub fn columns_in(w: f32, least: f32, gap: f32, most: usize, tiles: usize) -> usize {
    (((w + gap) / (least + gap)).max(1.0) as usize).clamp(1, most.max(1)).min(tiles.max(1))
}

/// Which tiles go into which of `n` columns: in order, top to bottom and then to the next column, so
/// that the highest column is as low as that order allows. `heights`: what each tile asks for. They
/// should not depend on data, or the tiles change columns when it comes.
pub fn split(heights: &[f32], n: usize) -> Vec<Range<usize>> {
    let (len, n) = (heights.len(), n.clamp(1, heights.len().max(1)));
    let sum = |r: Range<usize>| heights[r].iter().sum::<f32>();
    // best[k][e]: the least height of the highest of k + 1 columns with the first e tiles, and where
    // the last of them begins. Equal: the one that begins later, which fills the first columns.
    let mut best: Vec<Vec<(f32, usize)>> = vec![(0..=len).map(|e| (sum(0..e), 0)).collect()];
    for k in 1..n {
        let row = (0..=len).map(|e| {
            (k.min(e)..=e.saturating_sub(1).max(k.min(e)))
                .map(|b| (best[k - 1][b].0.max(sum(b..e)), b))
                .fold((f32::MAX, 0), |a, b| if b.0 <= a.0 { b } else { a })
        });
        best.push(row.collect());
    }
    let (mut all, mut e) = (vec![], len);
    for k in (0..n).rev() {
        let b = if k == 0 { 0 } else { best[k][e].1 };
        all.push(b..e);
        e = b;
    }
    all.reverse();
    all
}

/// The widths of columns that share `w`: by weight, whole numbers, with `gap` between them, none
/// under `least` where there is room for that.
pub fn widths(weights: &[f32], w: f32, least: f32, gap: f32) -> Vec<f32> {
    let n = weights.len();
    let room = (w - gap * n.saturating_sub(1) as f32).max(0.0);
    let least = least.min(room / n.max(1) as f32);
    let (all, over) = (weights.iter().sum::<f32>(), room - least * n as f32);
    let mut got: Vec<f32> = weights.iter().map(|k| (least + over * k / all).floor()).collect();
    // What the whole numbers leave is the last one's.
    let left = room - got.iter().sum::<f32>();
    if let Some(last) = got.last_mut() {
        *last += left;
    }
    got
}

/// How far the way is done when `t` of the time is over, both 0 to 1: fast at first, then slower.
/// A new target on the way therefore never looks like a stop and a start.
pub fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// A tile as it is to be drawn now.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown<K> {
    pub key: K,
    pub rect: Rect,
    /// 0 to 1: how much of it is there. Under 1 it comes, or it goes.
    pub seen: f32,
    /// It is not part of the view any more.
    pub gone: bool,
    /// Not where it belongs yet: no click is for anything in it.
    pub moves: bool,
}

#[derive(Debug, Clone)]
struct Way<K> {
    key: K,
    from: Rect,
    to: Rect,
    seen: (f32, f32),
    since: Instant,
    takes: Duration,
    gone: bool,
}

/// The tiles on their way from one layout to the next. First what left the view fades, then the
/// others go to their places, one a little after the other, then what is new appears: a tile that is
/// only half there never lies over another one.
#[derive(Debug, Clone)]
pub struct Glide<K> {
    /// `motion_ms` of the theme. Every time is a multiple of it; 0, and all is in its place at once.
    unit: Duration,
    ways: Vec<Way<K>>,
}

fn between(a: Rect, b: Rect, s: f32) -> Rect {
    let f = |a: f32, b: f32| a + (b - a) * s;
    Rect { x: f(a.x, b.x), y: f(a.y, b.y), w: f(a.w, b.w), h: f(a.h, b.h) }
}

impl<K: Clone + PartialEq> Way<K> {
    fn over(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.since) >= self.takes
    }
    fn ends(&self) -> Instant {
        self.since + self.takes
    }
    fn at(&self, now: Instant) -> (Rect, f32) {
        if self.over(now) {
            return (self.to, self.seen.1);
        }
        let s = ease(now.saturating_duration_since(self.since).as_secs_f32() / self.takes.as_secs_f32());
        (between(self.from, self.to, s), self.seen.0 + (self.seen.1 - self.seen.0) * s)
    }
}

impl<K: Clone + PartialEq> Glide<K> {
    pub fn new(unit: Duration) -> Glide<K> {
        Glide { unit, ways: vec![] }
    }

    /// Another `motion_ms`, for what starts from now on. Motion off is for what is on its way, too:
    /// it is at its end at once, and what was leaving is gone.
    pub fn set_unit(&mut self, unit: Duration) {
        self.unit = unit;
        if unit.is_zero() {
            self.ways.retain(|w| !w.gone);
            for w in &mut self.ways {
                (w.from, w.seen, w.takes) = (w.to, (1.0, 1.0), Duration::ZERO);
            }
        }
    }

    /// The window has become `k` times as wide, in one frame: so do all tiles, or they would stand
    /// outside of it. Before `aim`, with `x` from the left edge of the window.
    pub fn stretch(&mut self, k: f32) {
        for r in self.ways.iter_mut().flat_map(|w| [&mut w.from, &mut w.to]) {
            (r.x, r.w) = (r.x * k, r.w * k);
        }
    }

    /// The places the tiles belong to from now on, in the order they are drawn. What is already on
    /// its way there goes on; anything else starts from where it is at this moment, so that nothing
    /// ever jumps. The first layout of all is there at once.
    pub fn aim(&mut self, places: &[(K, Rect)], now: Instant) {
        let (m, first) = (self.unit, self.ways.is_empty());
        let mut old = std::mem::take(&mut self.ways);
        let mut kept: Vec<Option<Way<K>>> =
            places.iter().map(|(key, _)| old.iter().position(|w| w.key == *key).map(|i| old.remove(i))).collect();
        // What has no place any more fades where it is, and the others wait for that.
        for w in &mut old {
            if !w.gone {
                let (at, seen) = w.at(now);
                (w.from, w.to, w.seen, w.since, w.takes, w.gone) = (at, at, (seen, 0.0), now, m, true);
            }
        }
        old.retain(|w| !w.over(now) && w.seen.0 > 0.0);
        let free = old.iter().map(Way::ends).fold(now, Instant::max);
        // The order to start in is the one of reading the new layout.
        let mut order: Vec<usize> = (0..places.len()).collect();
        order.sort_by(|&a, &b| {
            let (a, b) = (places[a].1, places[b].1);
            a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x))
        });
        let (mut movers, mut rest) = (0, free);
        for &i in &order {
            let (key, to) = &places[i];
            let Some(w) = &mut kept[i] else { continue };
            let (from, seen) = w.at(now);
            if seen == 0.0 {
                kept[i] = None; // nobody has seen it yet: it is as new as before
                continue;
            }
            if w.to != *to || w.gone {
                let since = free + (m * movers / 4).min(m);
                *w = Way { key: key.clone(), from, to: *to, seen: (seen, 1.0), since, takes: m * 2, gone: false };
                movers += 1;
            }
            rest = rest.max(w.ends());
        }
        self.ways = old;
        for ((key, to), w) in places.iter().zip(kept) {
            self.ways.push(w.unwrap_or_else(|| {
                let (since, takes) = if first { (now, Duration::ZERO) } else { (rest, m) };
                Way { key: key.clone(), from: *to, to: *to, seen: (0.0, 1.0), since, takes, gone: false }
            }));
        }
    }

    /// Every tile as it is now: those that go, then the others in the order of `aim`.
    pub fn at(&mut self, now: Instant) -> Vec<Shown<K>> {
        self.ways.retain(|w| !(w.gone && w.over(now)));
        let shown = self.ways.iter().map(|w| {
            let (rect, seen) = w.at(now);
            Shown { key: w.key.clone(), rect, seen, gone: w.gone, moves: !w.over(now) }
        });
        shown.collect()
    }

    /// Nothing moves: a renderer may wait for the next event, and a question may be shown.
    pub fn still(&self, now: Instant) -> bool {
        self.ways.iter().all(|w| w.over(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;
    const M: Duration = Duration::from_millis(120);

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    fn view(src: &str) -> View {
        let (v, d) = crate::load(src);
        assert!(d.iter().all(|d| d.warn), "{d:?}");
        v
    }

    #[test]
    fn buttons_belong_to_what_they_act_on() {
        let v = view(
            "view \"V\"\nbutton \"First\" -> true\ntext a <- echo 1\ntext b <- echo 2\nchart c \"C\" <- echo 3\n\
             table t <- echo 4 | cols n\nbutton \"X\" -> true\nbutton \"Y\" -> true\ntext \"end\"\n",
        );
        let t = tiles(&v);
        let seen: Vec<_> = t.iter().map(|t| (t.body.clone(), t.buttons.clone())).collect();
        assert_eq!(seen, [(0..0, 0..1), (1..3, 3..3), (3..4, 4..4), (4..5, 5..7), (7..8, 8..8)]);
        // Every widget once, in the order of the file.
        assert!((0..v.widgets.len()).all(|i| t.iter().filter(|t| t.has(i)).count() == 1));
        assert_eq!(keys(&v, &t), ["button First#0", "text a#0", "chart c#0", "table t#0", "text end#0"]);
        assert!(tiles(&View::default()).is_empty());
    }

    #[test]
    fn two_tiles_with_one_name_are_told_apart() {
        let v = view("view \"V\"\ntext \"Load\"\nchart c <- echo 1\ntext \"Load\"\n");
        assert_eq!(keys(&v, &tiles(&v)), ["text Load#0", "chart c#0", "text Load#1"]);
    }

    #[test]
    fn as_many_columns_as_have_room() {
        let n = |w| columns_in(w, 400.0, 12.0, 3, 5);
        assert_eq!([n(0.0), n(399.0), n(811.0), n(812.0), n(1223.0), n(1224.0), n(9000.0)], [1, 1, 1, 2, 2, 3, 3]);
        assert_eq!((columns_in(9000.0, 400.0, 12.0, 3, 2), columns_in(9000.0, 400.0, 12.0, 3, 0)), (2, 1));
    }

    #[test]
    fn the_columns_keep_the_order_and_are_as_low_as_it_allows() {
        assert_eq!(split(&[1.0, 2.0, 9.0], 2), [0..2, 2..3]);
        assert_eq!(split(&[9.0, 1.0, 2.0], 2), [0..1, 1..3]);
        assert_eq!(split(&[1.0, 1.0, 1.0, 1.0], 3), [0..2, 2..3, 3..4]);
        assert_eq!(split(&[5.0], 3), [0..1]);
        assert_eq!(split(&[], 2), [0..0]);
        // Against every way there is, for all small views.
        for code in 0..4usize.pow(5) {
            let h: Vec<f32> = (0..5).map(|k| (1 + code / 4usize.pow(k) % 4) as f32).collect();
            for n in 1..=3 {
                let got = split(&h, n);
                assert!(got.len() == n && got[0].start == 0 && got[n - 1].end == 5 && got.iter().all(|c| !c.is_empty()), "{h:?} {got:?}");
                assert!(got.windows(2).all(|w| w[0].end == w[1].start), "{h:?} {got:?}");
                let high = |cuts: &[usize]| cuts.windows(2).map(|c| h[c[0]..c[1]].iter().sum::<f32>()).fold(0.0, f32::max);
                let least = match n {
                    1 => high(&[0, 5]),
                    2 => (1..5).map(|a| high(&[0, a, 5])).fold(f32::MAX, f32::min),
                    _ => (1..4).flat_map(|a| (a + 1..5).map(move |b| (a, b))).map(|(a, b)| high(&[0, a, b, 5])).fold(f32::MAX, f32::min),
                };
                let mut cuts: Vec<usize> = got.iter().map(|c| c.start).collect();
                cuts.push(5);
                assert_eq!(high(&cuts), least, "{h:?} in {n}: {got:?}");
            }
        }
    }

    #[test]
    fn the_columns_fill_the_width() {
        for w in [300.0, 812.0, 1000.0, 1279.0] {
            for weights in [&[1.0][..], &[2.0, 3.0], &[2.0, 3.0, 3.0]] {
                let got = widths(weights, w, 380.0, 12.0);
                assert_eq!(got.iter().sum::<f32>() + 12.0 * (got.len() - 1) as f32, w, "{got:?}");
            }
        }
        let got = widths(&[2.0, 3.0], 1012.0, 380.0, 12.0);
        assert!(got[0] >= 380.0 && got[1] > got[0], "{got:?}");
    }

    #[test]
    fn the_way_starts_and_ends_where_it_should_and_never_turns_back() {
        assert_eq!((ease(-1.0), ease(0.0), ease(0.5), ease(1.0), ease(7.0)), (0.0, 0.0, 0.875, 1.0, 1.0));
        let way: Vec<f32> = (0..=100).map(|n| ease(n as f32 / 100.0)).collect();
        assert!(way.windows(2).all(|w| w[1] >= w[0]), "{way:?}");
    }

    #[test]
    fn a_tile_goes_from_where_it_is_to_where_it_belongs() {
        let t0 = Instant::now();
        let mut g = Glide::new(M);
        g.aim(&[("a", r(0.0, 0.0, 100.0, 100.0))], t0);
        assert!(g.still(t0) && !g.at(t0)[0].moves, "the first layout is there at once");
        g.aim(&[("a", r(200.0, 0.0, 300.0, 50.0))], t0);
        assert_eq!(g.at(t0)[0].rect, r(0.0, 0.0, 100.0, 100.0));
        let mid = g.at(t0 + MS(120))[0].clone();
        assert!(mid.moves && mid.rect == r(175.0, 0.0, 275.0, 56.25), "{mid:?}");
        assert!(!g.still(t0 + MS(239)) && g.still(t0 + MS(240)));
        let end = Shown { key: "a", rect: r(200.0, 0.0, 300.0, 50.0), seen: 1.0, gone: false, moves: false };
        assert_eq!(g.at(t0 + MS(240)), [end]);
    }

    #[test]
    fn tiles_start_one_after_the_other_in_reading_order() {
        let t0 = Instant::now();
        let all = |y: f32| -> Vec<(usize, Rect)> { (0..8).rev().map(|i| (i, r((i % 2) as f32 * 50.0, y + (i / 2) as f32 * 50.0, 40.0, 40.0))).collect() };
        let mut g = Glide::new(M);
        g.aim(&all(0.0), t0);
        g.aim(&all(500.0), t0);
        let started = |g: &mut Glide<usize>, ms| {
            let mut s: Vec<usize> = g.at(t0 + MS(ms)).iter().filter(|s| s.rect.y >= 500.0 || s.rect.y % 50.0 != 0.0).map(|s| s.key).collect();
            s.sort();
            s
        };
        assert_eq!(started(&mut g, 1), [0]);
        assert_eq!(started(&mut g, 31), [0, 1]);
        assert_eq!(started(&mut g, 119), [0, 1, 2, 3]);
        assert_eq!(started(&mut g, 121), [0, 1, 2, 3, 4, 5, 6, 7]);
        // The longest way there is without a tile that comes or goes: three units.
        assert!(!g.still(t0 + M * 3 - MS(1)) && g.still(t0 + M * 3));
    }

    #[test]
    fn a_second_change_on_the_way_makes_no_jump() {
        let t0 = Instant::now();
        let mut g = Glide::new(M);
        let places = [r(0.0, 0.0, 100.0, 100.0), r(400.0, 0.0, 100.0, 100.0), r(0.0, 300.0, 200.0, 100.0), r(400.0, 300.0, 50.0, 20.0)];
        // A new target every 30 ms: the picture of that moment is the same before and after it.
        for n in 0..40u64 {
            let now = t0 + MS(30 * n);
            let before = g.at(now).first().map(|s| (s.rect, s.seen));
            g.aim(&[("a", places[n as usize % places.len()])], now);
            let after = g.at(now).first().map(|s| (s.rect, s.seen));
            assert!(n == 0 || before == after, "{n}: {before:?} {after:?}");
        }
        // The same target again does not start the way anew.
        let now = t0 + MS(1200);
        g.aim(&[("a", places[0])], now);
        g.aim(&[("a", places[0])], now + MS(200));
        assert!(g.still(now + MS(240)));
    }

    #[test]
    fn what_left_goes_first_and_what_is_new_comes_last() {
        let (t0, a, b) = (Instant::now(), r(0.0, 0.0, 10.0, 10.0), r(20.0, 0.0, 10.0, 10.0));
        let mut g = Glide::new(M);
        g.aim(&[("a", a), ("b", b)], t0);
        g.aim(&[("b", a), ("c", b)], t0);
        // No moment in which a tile that is only half there lies over another one.
        for ms in 0..600 {
            let s = g.at(t0 + MS(ms));
            let over = |p: Rect, q: Rect| p.x < q.x + q.w && q.x < p.x + p.w;
            for h in s.iter().filter(|s| s.seen > 0.0 && s.seen < 1.0) {
                assert!(s.iter().all(|o| o.key == h.key || o.seen == 0.0 || !over(o.rect, h.rect)), "{ms}: {s:?}");
            }
        }
        // One unit to go, two to move, one to come.
        assert!(!g.still(t0 + M * 4 - MS(1)) && g.still(t0 + M * 4));
        assert_eq!(g.at(t0 + M * 4).iter().map(|s| (s.key, s.seen, s.gone)).collect::<Vec<_>>(), [("b", 1.0, false), ("c", 1.0, false)]);
        // Gone for a moment, and back from what was left of it.
        g.aim(&[("c", b)], t0 + M * 4);
        let now = t0 + M * 4 + MS(30);
        let left = g.at(now)[0].clone();
        assert!(left.key == "b" && left.gone && left.seen < 1.0);
        g.aim(&[("b", a), ("c", b)], now);
        assert!(g.at(now).iter().any(|s| s.key == "b" && !s.gone && s.seen == left.seen));
        // New, and somewhere else before anybody saw it: it comes there.
        let mut g = Glide::new(M);
        g.aim(&[("a", a)], t0);
        g.aim(&[("a", b), ("n", a)], t0);
        g.aim(&[("a", a), ("n", b)], t0 + MS(100));
        assert_eq!(g.at(t0 + MS(100)).iter().find(|s| s.key == "n").map(|s| (s.rect, s.seen)), Some((b, 0.0)));
        assert!(g.still(t0 + MS(100) + M * 3));
    }

    #[test]
    fn a_narrower_window_has_all_tiles_in_it_at_once() {
        let t0 = Instant::now();
        let mut g = Glide::new(M);
        g.aim(&[("a", r(0.0, 0.0, 600.0, 10.0)), ("b", r(612.0, 0.0, 588.0, 10.0))], t0);
        g.aim(&[("a", r(0.0, 0.0, 700.0, 10.0)), ("b", r(712.0, 0.0, 488.0, 10.0))], t0);
        g.stretch(0.5);
        g.aim(&[("a", r(0.0, 0.0, 600.0, 10.0)), ("b", r(0.0, 22.0, 600.0, 10.0))], t0 + MS(50));
        for ms in 50..600 {
            assert!(g.at(t0 + MS(ms)).iter().all(|s| s.rect.x + s.rect.w <= 600.01), "{ms}");
        }
    }

    #[test]
    fn motion_that_is_turned_off_on_the_way_ends_there_and_then() {
        let (t0, a, b) = (Instant::now(), r(0.0, 0.0, 10.0, 10.0), r(20.0, 0.0, 10.0, 10.0));
        let places = [("b", a), ("c", b)];
        // While one goes, while one moves, while one waits to come and while it comes.
        for ms in [0, 60, 150, 300, 420] {
            let mut g = Glide::new(M);
            g.aim(&[("a", a), ("b", b)], t0);
            g.aim(&places, t0);
            let now = t0 + MS(ms);
            assert!(!g.still(now));
            g.set_unit(Duration::ZERO);
            assert!(g.still(now), "{ms}");
            let all = g.at(now);
            assert_eq!(all.iter().map(|s| (s.key, s.rect)).collect::<Vec<_>>(), places, "{ms}");
            assert!(all.iter().all(|s| s.seen == 1.0 && !s.moves && !s.gone), "{ms}: {all:?}");
            // And on again: the next change moves.
            g.set_unit(M);
            g.aim(&[("b", b), ("c", a)], now);
            assert!(!g.still(now));
        }
    }

    #[test]
    fn with_motion_off_everything_is_in_its_place_at_once() {
        let (t0, a) = (Instant::now(), r(0.0, 0.0, 10.0, 10.0));
        let mut g = Glide::new(Duration::ZERO);
        g.aim(&[("a", a), ("b", a)], t0);
        g.aim(&[("b", r(5.0, 5.0, 1.0, 1.0)), ("c", a)], t0);
        assert!(g.still(t0));
        let all = g.at(t0);
        assert!(all.len() == 2 && all.iter().all(|s| s.seen == 1.0 && !s.moves && !s.gone), "{all:?}");
        assert_eq!(all[0].rect, r(5.0, 5.0, 1.0, 1.0));
    }
}
