// SPDX-License-Identifier: Apache-2.0
//! What happens inside a tile when its data changes (D07.12, `plan/notes/vw-motion.md`): rows go to
//! their new lines, the lines of a log and the values of a chart move on, and a row that came, moved
//! or changed has a sign for two seconds. It compares what was shown with what is there now; the
//! model knows nothing of it. A sign is information and stays with motion off.
use crate::place::{LINE, ROW};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use view_core::model::Grid;
use view_core::tiles::ease;
use view_core::ui::{state, Tone};

/// How long a sign stays, before it fades.
const HOLD: Duration = Duration::from_secs(2);

/// A row by its first cell, and how many rows with the same one are before it.
type Key = (String, usize);

/// Which data a widget shows: when it came, and of which command.
pub type Came = Option<(Instant, Vec<String>)>;

/// The rows that say that something failed: how many, and what the first one calls it.
pub type Bad = Option<(usize, String)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    New,
    Up,
    Down,
    Changed,
}

/// A number on its way.
#[derive(Clone, Copy, Debug)]
struct Way {
    from: f32,
    to: f32,
    since: Instant,
    long: Duration,
}

/// How much of a way is behind, from 0 to 1.
fn part(since: Instant, long: Duration, now: Instant) -> f32 {
    let gone = now.saturating_duration_since(since);
    if gone >= long { 1.0 } else { ease(gone.as_secs_f32() / long.as_secs_f32()) }
}

impl Way {
    fn at(&self, now: Instant) -> f32 {
        self.from + (self.to - self.from) * part(self.since, self.long, now)
    }

    fn over(&self, now: Instant) -> bool {
        now >= self.since + self.long
    }
}

/// A row to draw: `row` of the grid, or the cells of one that is no more there.
#[derive(Debug, PartialEq)]
pub struct Line {
    pub row: Result<usize, Vec<String>>,
    /// Its upper edge, from the first line of the rows, and how much of it is uncovered.
    pub y: f32,
    pub high: f32,
    pub moves: bool,
    /// What happened to it, and how much of the sign is there.
    pub sign: Option<(Sign, f32)>,
}

/// The rows of a table or a list.
#[derive(Default)]
struct Rows {
    came: Came,
    /// The key of every row, and the position of every row that the filter leaves.
    keys: Vec<Key>,
    places: HashMap<Key, usize>,
    vis: Vec<usize>,
    /// What the rows said, and the first one on the screen.
    cells: Vec<Vec<String>>,
    top: usize,
    page: usize,
    /// The rows on their way; whether one goes over the others.
    ways: HashMap<Key, (Way, bool)>,
    new: HashMap<Key, Way>,
    gone: Vec<(Vec<String>, f32, Way)>,
    signs: HashMap<Key, (Sign, Instant)>,
}

fn keys(rows: &[Vec<String>]) -> Vec<Key> {
    let mut before: HashMap<&str, usize> = HashMap::new();
    rows.iter().map(|r| {
        let name = r.first().map_or("", String::as_str);
        let n = before.entry(name).or_default();
        *n += 1;
        (name.to_string(), *n - 1)
    }).collect()
}

/// Of `old` positions, in their new order, those that kept their order: the longest such row of them.
/// The others are the ones that moved.
fn kept(old: &[usize]) -> HashSet<usize> {
    // ends[n]: the index of the smallest end of a rising row of n + 1.
    let (mut ends, mut before): (Vec<usize>, Vec<Option<usize>>) = (vec![], vec![None; old.len()]);
    for i in 0..old.len() {
        let n = ends.partition_point(|&e| old[e] < old[i]);
        before[i] = n.checked_sub(1).map(|n| ends[n]);
        if n == ends.len() {
            ends.push(i);
        } else {
            ends[n] = i;
        }
    }
    std::iter::successors(ends.last().copied(), |&i| before[i]).map(|i| old[i]).collect()
}

impl Rows {
    /// Takes in what the grid has now. `unit` is zero where nothing may move.
    fn see(&mut self, g: &Grid, came: Came, unit: Duration, now: Instant) {
        if self.came == came {
            // The person scrolls or filters: the rows are where they belong at once.
            if (self.top, self.page) != (g.top, g.page) || self.vis != g.vis || self.keys.len() != g.rows.len() {
                self.settle(g);
            }
            return;
        }
        let new_keys = keys(&g.rows);
        // The first rows, and those of another command, are not news.
        let same = matches!((&self.came, &came), (Some(a), Some(b)) if a.1 == b.1);
        self.signs.retain(|_, (_, since)| same && now < *since + HOLD + 2 * unit);
        if !same {
            (self.came, self.keys, self.cells) = (came, new_keys, g.rows.clone());
            self.signs.clear();
            self.settle(g);
            return;
        }
        let places: HashMap<Key, usize> = g.vis.iter().enumerate().map(|(p, &i)| (new_keys[i].clone(), p)).collect();
        let (foot, line) = (g.page as f32 * ROW, |p: usize, top: usize| (p as f32 - top as f32) * ROW);
        let on = |y: f32| y > -ROW && y < foot;
        let both: Vec<(usize, usize, &Key)> = g.vis.iter().enumerate()
            .filter_map(|(p, &i)| Some((*self.places.get(&new_keys[i])?, p, &new_keys[i]))).collect();
        let kept = kept(&both.iter().map(|b| b.0).collect::<Vec<_>>());

        let (mut ways, mut new, mut signs) = (HashMap::new(), HashMap::new(), vec![]);
        for &(old, p, key) in &both {
            let (from, to, moved) = (self.y(key, old, now), line(p, g.top), !kept.contains(&old));
            if !on(from) && !on(to) {
                continue;
            }
            if from != to && !unit.is_zero() {
                // What comes from far out of sight comes from the edge.
                let long = if moved { unit * 3 / 2 } else { unit };
                let way = Way { from: from.clamp(-ROW, foot), to: to.clamp(-ROW, foot), since: now, long };
                ways.insert(key.clone(), (way, moved));
            }
            if moved {
                signs.push((key.clone(), if p < old { Sign::Up } else { Sign::Down }));
            } else if self.cells[self.vis[old]] != g.rows[g.vis[p]] {
                signs.push((key.clone(), Sign::Changed));
            }
        }
        for (p, &i) in g.vis.iter().enumerate().skip(g.top).take(g.page) {
            let key = &new_keys[i];
            if !self.places.contains_key(key) {
                signs.push((key.clone(), Sign::New));
                if !unit.is_zero() {
                    new.insert(key.clone(), Way { from: 0.0, to: ROW, since: now, long: unit });
                }
            }
            debug_assert!(on(line(p, g.top)));
        }
        let mut gone = vec![];
        if !unit.is_zero() {
            for (p, &i) in self.vis.iter().enumerate().skip(self.top).take(self.page) {
                if !places.contains_key(&self.keys[i]) {
                    let way = Way { from: ROW, to: 0.0, since: now, long: unit };
                    gone.push((self.cells[i].clone(), self.y(&self.keys[i], p, now), way));
                }
            }
        }
        // A sign on every other row says nothing: of one kind there are at most a third of the rows.
        let shown = g.vis.len().min(g.page);
        for kind in [&[Sign::New][..], &[Sign::Up, Sign::Down], &[Sign::Changed]] {
            let of: Vec<_> = signs.iter().filter(|(_, s)| kind.contains(s)).collect();
            if of.len() <= (shown / 3).max(1) {
                self.signs.extend(of.into_iter().map(|(k, s)| (k.clone(), (*s, now))));
            }
        }
        (self.ways, self.new, self.gone) = (ways, new, gone);
        (self.came, self.keys, self.places, self.cells) = (came, new_keys, places, g.rows.clone());
        (self.vis, self.top, self.page) = (g.vis.clone(), g.top, g.page);
    }

    /// Everything is where it belongs.
    fn settle(&mut self, g: &Grid) {
        if self.keys.len() != g.rows.len() {
            (self.keys, self.cells) = (keys(&g.rows), g.rows.clone());
        }
        (self.vis, self.top, self.page) = (g.vis.clone(), g.top, g.page);
        self.places = g.vis.iter().enumerate().map(|(p, &i)| (self.keys[i].clone(), p)).collect();
        (self.ways, self.new, self.gone) = Default::default();
    }

    /// Where the row at position `p` is now.
    fn y(&self, key: &Key, p: usize, now: Instant) -> f32 {
        self.ways.get(key).map_or((p as f32 - self.top as f32) * ROW, |(w, _)| w.at(now))
    }

    fn moves(&self, now: Instant) -> bool {
        self.ways.values().map(|w| &w.0).chain(self.new.values()).chain(self.gone.iter().map(|g| &g.2)).any(|w| !w.over(now))
    }

    /// The rows in the order they are drawn: what goes, what comes, what is pushed, what goes over the others.
    fn lines(&self, unit: Duration, now: Instant) -> Vec<Line> {
        let mut lines: Vec<(u8, Line)> = vec![];
        for (cells, y, way) in &self.gone {
            if !way.over(now) {
                lines.push((0, Line { row: Err(cells.clone()), y: *y, high: way.at(now), moves: true, sign: None }));
            }
        }
        let here = self.top..self.top + self.page;
        let sign = |key: &Key| {
            let (sign, since) = *self.signs.get(key)?;
            let seen = if now < since + HOLD { 1.0 } else { 1.0 - part(since + HOLD, 2 * unit, now) };
            // In four steps: a picture for every one of sixty a second is not worth it for a sign.
            let seen = (seen * 4.0).ceil() / 4.0;
            (seen > 0.0).then_some((sign, seen))
        };
        let leaving = self.ways.iter().filter(|(_, (w, _))| !w.over(now)).filter_map(|(k, _)| self.places.get(k)).filter(|p| !here.contains(p));
        let mut all: Vec<usize> = leaving.copied().chain(here.clone()).filter(|&p| p < self.vis.len()).collect();
        all.sort_unstable();
        for p in all {
            let (i, key) = (self.vis[p], &self.keys[self.vis[p]]);
            let (way, new) = (self.ways.get(key).filter(|w| !w.0.over(now)), self.new.get(key).filter(|w| !w.over(now)));
            let order = if new.is_some() { 1 } else { 2 + u8::from(way.is_some_and(|w| w.1)) };
            let (y, high) = (self.y(key, p, now), new.map_or(ROW, |w| w.at(now)));
            lines.push((order, Line { row: Ok(i), y, high, moves: way.is_some() || new.is_some(), sign: sign(key) }));
        }
        lines.sort_by_key(|(order, _)| *order);
        lines.into_iter().map(|(_, line)| line).collect()
    }
}

/// A chart as it is now.
#[derive(Clone, Debug, PartialEq)]
pub struct Values {
    /// With the one that is just leaving, if one is.
    pub values: Vec<f64>,
    /// How many steps there are from the left edge to the right one.
    pub steps: f32,
    /// How many steps all of them are still right of their places.
    pub behind: f32,
    /// The ends of the scale.
    pub range: (f64, f64),
}

#[derive(Default)]
struct Chart {
    values: Vec<f64>,
    leaves: Option<f64>,
    range: (f64, f64),
    steps: (f32, f32),
    from: (f64, f64),
    since: Option<Instant>,
}

#[derive(Default)]
struct Log {
    lines: u64,
    way: Option<Way>,
}

/// What moves in the tiles of a view, each by the name of its tile.
#[derive(Default)]
pub struct Lively {
    unit: Duration,
    /// What failed, of which rows.
    bad: HashMap<String, (Came, Bad)>,
    rows: HashMap<String, Rows>,
    charts: HashMap<String, Chart>,
    logs: HashMap<String, Log>,
}

impl Lively {
    /// The next picture is of these tiles; `unit` is zero where nothing may move.
    pub fn begin(&mut self, unit: Duration, tiles: &[&str]) {
        self.unit = unit;
        self.rows.retain(|k, _| tiles.contains(&k.as_str()));
        self.bad.retain(|k, _| tiles.contains(&k.as_str()));
        self.charts.retain(|k, _| tiles.contains(&k.as_str()));
        self.logs.retain(|k, _| tiles.contains(&k.as_str()));
    }

    /// Whether something goes to another place.
    pub fn moves(&self, now: Instant) -> bool {
        self.rows.values().any(|r| r.moves(now))
            || self.charts.values().any(|c| c.since.is_some_and(|s| now < s + self.unit))
            || self.logs.values().any(|l| l.way.is_some_and(|w| !w.over(now)))
    }

    /// Whether a sign is on its way out.
    pub fn fades(&self, now: Instant) -> bool {
        let fades = |s: &(Sign, Instant)| now >= s.1 + HOLD && now < s.1 + HOLD + 2 * self.unit;
        self.rows.values().flat_map(|r| r.signs.values()).any(fades)
    }

    /// The rows of a grid as they are now, and whether all of them are at their places.
    pub fn rows(&mut self, tile: &str, g: &Grid, came: Came, now: Instant) -> (Vec<Line>, bool) {
        let rows = self.rows.entry(tile.to_string()).or_default();
        rows.see(g, came, self.unit, now);
        (rows.lines(self.unit, now), !rows.moves(now))
    }

    /// What failed, as the rows say.
    pub fn bad(&mut self, tile: &str, g: &Grid, came: &Came) -> Bad {
        let known = self.bad.entry(tile.to_string()).or_default();
        if known.0 != *came {
            let all = g.rows.iter().flatten().filter_map(|c| state(c)).filter(|(tone, _)| *tone == Tone::Bad);
            let mut all = all.map(|(_, word)| word);
            *known = (came.clone(), all.next().map(|word| (1 + all.count(), word.to_string())));
        }
        known.1.clone()
    }

    /// How far under their places the lines of a log are that follows its end. `all`: the lines it has had.
    pub fn log(&mut self, tile: &str, all: u64, page: usize, follows: bool, now: Instant) -> f32 {
        let fresh = !self.logs.contains_key(tile);
        let log = self.logs.entry(tile.to_string()).or_default();
        let more = all.saturating_sub(log.lines);
        let first = fresh || log.lines == 0 || all < log.lines;
        log.lines = all;
        if !follows || first || more >= page as u64 || self.unit.is_zero() {
            if more > 0 || !follows {
                log.way = None;
            }
        } else if more > 0 {
            let now_at = log.way.map_or(0.0, |w| w.at(now));
            let from = (now_at + more as f32 * LINE).min(page as f32 * LINE);
            log.way = Some(Way { from, to: 0.0, since: now, long: self.unit });
        }
        log.way.map_or(0.0, |w| w.at(now))
    }

    /// The values of a chart. Those that follow on what was there come in from the right; anything
    /// else is another chart.
    pub fn chart(&mut self, tile: &str, values: &[f64], range: (f64, f64), now: Instant) -> Values {
        let chart = self.charts.entry(tile.to_string()).or_default();
        let steps = values.len().saturating_sub(1).max(1) as f32;
        if chart.values != values {
            // One more at the end, and perhaps the first one gone.
            let n = values.len();
            let old = &chart.values[..];
            let more = old.len() >= 2 && n >= 3 && (old == &values[..n - 1] || (old.len() == n && old[1..] == values[..n - 1]));
            chart.from = chart.range;
            chart.leaves = old.first().copied().filter(|_| more && old.len() == n);
            chart.steps = (if more { old.len().saturating_sub(1).max(1) as f32 } else { steps }, steps);
            chart.since = (more && !self.unit.is_zero()).then_some(now);
            (chart.values, chart.range) = (values.to_vec(), range);
        }
        let p = chart.since.map_or(1.0, |since| part(since, self.unit, now));
        let mix = |a: f64, b: f64| a + (b - a) * f64::from(p);
        Values {
            values: chart.leaves.filter(|_| p < 1.0).into_iter().chain(values.iter().copied()).collect(),
            steps: chart.steps.0 + (chart.steps.1 - chart.steps.0) * p,
            behind: 1.0 - p,
            range: if p < 1.0 { (mix(chart.from.0, range.0), mix(chart.from.1, range.1)) } else { range },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: Duration = Duration::from_millis(120);

    fn grid(rows: &[&str], page: usize) -> Grid {
        let rows: Vec<Vec<String>> = rows.iter().map(|r| r.split(' ').map(String::from).collect()).collect();
        Grid { vis: (0..rows.len()).collect(), rows, page, ..Grid::default() }
    }

    /// Feeds data that comes a second apart and looks at the rows.
    struct T {
        l: Lively,
        now: Instant,
        came: Came,
        g: Grid,
    }

    impl T {
        fn new(unit: Duration, g: Grid) -> T {
            let now = Instant::now();
            let mut t = T { l: Lively { unit, ..Lively::default() }, now, came: Some((now, vec!["ps".into()])), g };
            t.look();
            t
        }
        fn look(&mut self) -> Vec<Line> {
            self.l.rows("t", &self.g, self.came.clone(), self.now).0
        }
        fn next(&mut self, g: Grid) -> Vec<Line> {
            self.now += Duration::from_secs(1);
            self.came = Some((self.now, vec!["ps".into()]));
            self.g = g;
            self.look()
        }
        fn later(&mut self, ms: u64) -> Vec<Line> {
            self.now += Duration::from_millis(ms);
            self.look()
        }
        /// What is on each line: the first cell, and its sign.
        fn rest(&mut self) -> Vec<(f32, String, Option<Sign>)> {
            let g = self.g.clone();
            self.look().into_iter().map(|l| (l.y, g.rows[l.row.unwrap()][0].clone(), l.sign.map(|s| s.0))).collect()
        }
    }

    fn of(lines: &[Line], i: usize) -> &Line {
        lines.iter().find(|l| l.row == Ok(i)).unwrap()
    }

    #[test]
    fn the_first_rows_are_no_news_and_the_same_ones_are_none_either() {
        let mut t = T::new(M, grid(&["a 1", "b 2"], 5));
        for _ in 0..2 {
            let lines = t.next(grid(&["a 1", "b 2"], 5));
            assert!(lines.iter().all(|l| !l.moves && l.sign.is_none() && l.high == ROW), "{lines:?}");
        }
        assert!(!t.l.moves(t.now));
    }

    #[test]
    fn a_row_that_comes_is_uncovered_while_those_under_it_make_room() {
        let mut t = T::new(M, grid(&["a", "c", "d"], 5));
        let at_once = t.next(grid(&["a", "b", "c", "d"], 5));
        assert_eq!((of(&at_once, 1).y, of(&at_once, 1).high, of(&at_once, 2).y), (ROW, 0.0, ROW));
        assert!(t.l.moves(t.now) && !t.l.rows("t", &t.g, t.came.clone(), t.now).1);
        let half = t.later(60);
        let (new, next) = (of(&half, 1), of(&half, 2));
        assert!(new.high > ROW / 2.0 && new.high < ROW && (next.y - ROW - new.high).abs() < 0.01, "{half:?}");
        assert!(!of(&half, 0).moves);
        t.later(60);
        assert_eq!(t.rest(), [(0.0, "a".into(), None), (ROW, "b".into(), Some(Sign::New)), (2.0 * ROW, "c".into(), None), (3.0 * ROW, "d".into(), None)]);
        assert!(!t.l.moves(t.now));
    }

    #[test]
    fn a_row_that_goes_is_covered_and_those_under_it_move_up() {
        let mut t = T::new(M, grid(&["a", "b", "c"], 5));
        t.next(grid(&["a", "c"], 5));
        let half = t.later(40);
        let gone = half.iter().find(|l| l.row == Err(vec!["b".to_string()])).unwrap();
        assert!(gone.y == ROW && gone.high > 0.0 && gone.high < ROW);
        assert_eq!(half[0].row, Err(vec!["b".to_string()]), "under the others");
        assert!((of(&half, 1).y - ROW - gone.high).abs() < 0.01);
        assert_eq!(t.later(80).len(), 2);
    }

    #[test]
    fn a_row_that_overtakes_others_goes_over_them_and_only_it_has_a_sign() {
        let mut t = T::new(M, grid(&["a", "b", "c", "d"], 5));
        t.next(grid(&["d", "a", "b", "c"], 5));
        let half = t.later(60);
        assert_eq!(half.last().unwrap().row, Ok(0), "over the others");
        assert!(half.iter().all(|l| l.moves));
        // The others take one unit, this one half a unit more.
        let most = t.later(60);
        assert!(of(&most, 0).moves && !of(&most, 1).moves);
        t.later(60);
        let signs: Vec<_> = t.rest().into_iter().map(|r| r.2).collect();
        assert_eq!(signs, [Some(Sign::Up), None, None, None]);
        t.next(grid(&["a", "b", "c", "d"], 5));
        t.later(200);
        assert_eq!(t.rest()[3], (3.0 * ROW, "d".into(), Some(Sign::Down)));
    }

    #[test]
    fn a_second_change_on_the_way_makes_no_jump() {
        let mut t = T::new(M, grid(&["a", "b", "c", "d"], 5));
        t.next(grid(&["d", "a", "b", "c"], 5));
        let before = of(&t.later(50), 0).y;
        t.came = Some((t.now, vec!["ps".into()]));
        t.g = grid(&["a", "d", "b", "c"], 5);
        assert_eq!(of(&t.look(), 1).y, before);
    }

    #[test]
    fn a_sign_stays_two_seconds_and_goes_once() {
        let mut t = T::new(M, grid(&["a 1", "b 1", "c 1"], 5));
        t.next(grid(&["a 1", "b 2", "c 1"], 5));
        assert!(!t.l.moves(t.now), "a value that changes moves nothing");
        assert_eq!(of(&t.later(1999), 1).sign, Some((Sign::Changed, 1.0)));
        assert!(!t.l.moves(t.now));
        let (_, seen) = of(&t.later(60), 1).sign.unwrap();
        assert!(seen > 0.0 && seen < 1.0 && t.l.fades(t.now) && !t.l.moves(t.now));
        assert_eq!((seen * 4.0).fract(), 0.0, "a picture for every step, not for every frame");
        assert_eq!(of(&t.later(240), 1).sign, None);
        assert!(!t.l.fades(t.now));
    }

    #[test]
    fn a_sign_on_everything_is_none() {
        let mut t = T::new(M, grid(&["a 1", "b 1", "c 1", "d 1", "e 1", "f 1"], 9));
        t.next(grid(&["a 2", "b 2", "c 2", "d 1", "e 1", "f 1"], 9));
        assert!(t.rest().iter().all(|r| r.2.is_none()));
        t.next(grid(&["a 3", "b 3", "c 2", "d 1", "e 1", "f 1"], 9));
        assert_eq!(t.rest().iter().filter(|r| r.2.is_some()).count(), 2);
        // A new one among many that changed is still told.
        t.now += Duration::from_secs(5);
        t.next(grid(&["a 4", "b 4", "c 3", "d 2", "e 2", "f 2", "g 1"], 9));
        assert_eq!(t.rest().iter().filter_map(|r| r.2).collect::<Vec<_>>(), [Sign::New]);
    }

    #[test]
    fn with_motion_off_everything_is_in_its_place_at_once_and_the_sign_stays() {
        let mut t = T::new(Duration::ZERO, grid(&["a", "b", "c", "d"], 5));
        t.next(grid(&["d", "a", "b", "x", "c"], 5));
        assert!(!t.l.moves(t.now));
        let rest = t.rest();
        assert_eq!(rest[0], (0.0, "d".into(), Some(Sign::Up)));
        assert_eq!(rest[3], (3.0 * ROW, "x".into(), Some(Sign::New)));
        assert_eq!(t.later(1999).iter().filter(|l| l.sign.is_some()).count(), 2);
        assert!(t.later(1).iter().all(|l| l.sign.is_none()));
    }

    #[test]
    fn scrolling_filtering_and_another_command_move_nothing() {
        let many: Vec<String> = (0..50).map(|n| format!("r{n}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let mut t = T::new(M, grid(&many, 5));
        t.g.top = 20;
        assert!(t.look().iter().all(|l| !l.moves));
        t.g.vis = vec![1, 11, 21];
        t.g.top = 0;
        assert_eq!(t.look().iter().map(|l| (l.row.clone().unwrap(), l.y)).collect::<Vec<_>>(), [(1, 0.0), (11, ROW), (21, 2.0 * ROW)]);
        // Rows without word of when they came are where they belong, too.
        t.g = grid(&["r1", "r2", "r3"], 5);
        assert!(t.look().len() == 3 && !t.l.moves(t.now));
        t.came = Some((t.now + M, vec!["ps".into(), "-e".into()]));
        t.g = grid(&["r1", "new"], 5);
        assert!(t.look().iter().all(|l| !l.moves && l.sign.is_none()));
    }

    #[test]
    fn rows_from_out_of_sight_come_over_the_edge_and_others_cost_nothing() {
        let names: Vec<String> = (0..2000).map(|n| format!("r{n}")).collect();
        let mut order: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut t = T::new(M, grid(&order, 5));
        order.rotate_right(1);
        let lines = t.next(grid(&order, 5));
        // The last one is the first now: it comes from under the lower edge. One is pushed out there.
        assert_eq!(lines.len(), 6);
        assert_eq!(of(&lines, 0).y, 5.0 * ROW);
        assert!(lines.iter().all(|l| l.y >= -ROW && l.y <= 5.0 * ROW), "{lines:?}");
        assert_eq!(t.later(200).len(), 5);
    }

    #[test]
    fn rows_with_one_name_are_told_apart() {
        let mut t = T::new(M, grid(&["a 1", "a 2", "b 1"], 5));
        t.next(grid(&["a 1", "a 2", "a 3", "b 1"], 5));
        t.later(200);
        assert_eq!(t.rest().into_iter().map(|r| r.2).collect::<Vec<_>>(), [None, None, Some(Sign::New), None]);
    }

    #[test]
    fn what_failed_is_counted() {
        let mut t = T::new(M, grid(&["a started", "b crashed", "c crashed"], 5));
        assert_eq!(t.l.bad("t", &t.g, &t.came), Some((2, "crashed".to_string())));
        t.next(grid(&["a started", "b started", "c started"], 5));
        assert_eq!(t.l.bad("t", &t.g, &t.came), None);
    }

    #[test]
    fn the_lines_of_a_log_move_up_together() {
        let now = Instant::now();
        let mut l = Lively { unit: M, ..Lively::default() };
        assert_eq!(l.log("l", 40, 10, true, now), 0.0, "what was there first");
        assert_eq!(l.log("l", 41, 10, true, now), LINE);
        let half = l.log("l", 41, 10, true, now + M / 2);
        assert!(half > 0.0 && half < LINE / 2.0);
        assert!((l.log("l", 43, 10, true, now + M / 2) - half - 2.0 * LINE).abs() < 0.01, "no jump");
        assert_eq!(l.log("l", 43, 10, true, now + 2 * M), 0.0);
        assert!(!l.moves(now + 2 * M));
        // A flood, a log that is read further up, and one that began anew just change.
        assert_eq!(l.log("l", 90, 10, true, now + 2 * M), 0.0);
        assert_eq!(l.log("l", 91, 10, false, now + 2 * M), 0.0);
        assert_eq!(l.log("l", 2, 10, true, now + 2 * M), 0.0);
        l.unit = Duration::ZERO;
        assert_eq!(l.log("l", 3, 10, true, now + 2 * M), 0.0);
    }

    #[test]
    fn a_value_comes_into_a_chart_from_the_right() {
        let now = Instant::now();
        let mut l = Lively { unit: M, ..Lively::default() };
        assert_eq!(l.chart("c", &[1.0, 2.0], (0.0, 2.0), now).behind, 0.0);
        let first = l.chart("c", &[1.0, 2.0, 4.0], (0.0, 4.0), now);
        assert_eq!((first.steps, first.behind, first.range), (1.0, 1.0, (0.0, 2.0)));
        let half = l.chart("c", &[1.0, 2.0, 4.0], (0.0, 4.0), now + M / 2);
        assert!(half.steps > 1.5 && half.behind < 0.5 && half.range.1 > 3.0 && half.range.1 < 4.0);
        let end = l.chart("c", &[1.0, 2.0, 4.0], (0.0, 4.0), now + M);
        assert_eq!((end.steps, end.behind, end.range), (2.0, 0.0, (0.0, 4.0)));
        // A full chart loses its first one; another series is another chart.
        let full = l.chart("c", &[2.0, 4.0, 3.0], (0.0, 4.0), now + M);
        assert_eq!((full.behind, &full.values[..]), (1.0, &[1.0, 2.0, 4.0, 3.0][..]));
        assert_eq!(l.chart("c", &[9.0, 8.0, 7.0], (0.0, 9.0), now + 2 * M).behind, 0.0);
    }

    #[test]
    fn those_that_kept_their_order() {
        let of = |old: &[usize]| { let mut k: Vec<_> = kept(old).into_iter().collect(); k.sort_unstable(); k };
        assert_eq!(of(&[]), [0usize; 0]);
        assert_eq!(of(&[3, 0, 1, 2]), [0, 1, 2]);
        assert_eq!(of(&[0, 1, 2, 3]), [0, 1, 2, 3]);
        assert_eq!(of(&[1, 2, 0, 3]), [1, 2, 3]);
    }
}
