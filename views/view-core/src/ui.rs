// SPDX-License-Identifier: Apache-2.0
//! What both renderers of a view have in common (D07.2, D07.4) and what is no state of it: the
//! keys as they are told, how the height of a window is shared, how the numbers of a chart are
//! written, and what a word says of the thing it names. Nothing here draws.
use crate::model::{Model, State};
use crate::{Kind, Widget};

/// Every key of a view: what it is, then from column 35 on what it does.
pub const HELP: &[&str] = &[
    "Tab / Shift-Tab, Ctrl-n / Ctrl-p   next / previous widget",
    "Up/Down or j/k, PgUp/PgDn, g/G     move in a table, list or log",
    "/                                  filter rows (Esc clears)",
    "Enter                              press a button, submit a form",
    "Space                              flip a toggle",
    "Left/Right or h/l (Shift: by 10)   move a slider",
    "Ctrl-u                             clear a form field",
    "r                                  refresh every source now",
    "o                                  output of the last action",
    "?                                  this help",
    "q or Esc                           quit (not inside a form field)",
    "Ctrl-c                             quit anywhere",
];

/// The keys that do something where the keyboard is: two spaces between them.
pub fn hints(m: &Model) -> &'static str {
    let Some(f) = m.focus else {
        return "r refresh  ? help  q quit";
    };
    match (&m.w[f].state, m.view.widgets[f].kind) {
        (State::Field(_), _) => "Enter submit  Ctrl-u clear  Tab next  Ctrl-c quit",
        (State::Grid(g), _) if g.filtering => "type to filter  Enter keep  Esc clear",
        (State::Grid(_), _) => "j/k move  / filter  Tab next  r refresh  ? help  q quit",
        (State::Log(_), _) => "j/k scroll  G tail  Tab next  ? help  q quit",
        (State::Toggle(_), _) => "Space flip  Tab next  r refresh  ? help  q quit",
        (State::Slider(_), _) => "h/l move  Tab next  r refresh  ? help  q quit",
        (_, Kind::Button) => "Enter run  Tab next  r refresh  ? help  q quit",
        _ => "Tab next  r refresh  ? help  q quit",
    }
}

/// Shares `room` rows between widgets that want `wants`: each gets what it wants or an
/// equal part of the room, and what one leaves is the others'. Without room for the
/// minimum of each (`least`, or what it wants if that is less), that minimum.
pub fn share(wants: &[usize], least: usize, room: usize) -> Vec<usize> {
    let mut got: Vec<usize> = wants.iter().map(|&w| w.min(least)).collect();
    if got.iter().fold(0usize, |a, h| a.saturating_add(*h)) >= room {
        return got;
    }
    let mut order: Vec<usize> = (0..wants.len()).collect();
    order.sort_by_key(|&i| wants[i]);
    let (mut left, mut open) = (room, wants.len());
    for i in order {
        // Those that want least first, so that what they leave is shared by the rest.
        got[i] = wants[i].min(left.div_ceil(open)).max(got[i]);
        left = left.saturating_sub(got[i]);
        open -= 1;
    }
    got
}

/// Whether a chart is drawn over time: its source has a timer, or gave more than one value. It has
/// that height from the start, so that nothing moves when the second value comes.
pub fn over_time(wd: &Widget, values: usize) -> bool {
    values > 1 || wd.source.as_ref().is_some_and(|s| s.every.is_some())
}

/// Units a chart's label can end with (`Memory available, kB`): shown after the value.
const UNITS: &[&str] = &[
    "%", "B", "kB", "KB", "KiB", "MB", "MiB", "GB", "GiB", "TB", "TiB", "B/s", "kB/s", "KiB/s", "MB/s", "MiB/s",
    "kbit/s", "Mbit/s", "ms", "s", "min", "h", "Hz", "MHz", "GHz", "C", "\u{b0}C", "W", "V", "A", "mA", "dBm", "rpm",
];

/// The label of a chart and the unit at its end: `Memory available, kB`, `Load (%)`.
pub fn unit(label: &str) -> (&str, &str) {
    let cut = label.strip_suffix(')').and_then(|l| l.rsplit_once(" (")).or_else(|| label.rsplit_once(", "));
    match cut {
        Some((name, u)) if UNITS.contains(&u) => (name, u),
        _ => (label, ""),
    }
}

/// How the numbers of a chart are written: in the multiple of their unit that leaves three
/// digits or four. What a program gives in kB is told in GiB; a number without a unit gets
/// `k`, `M`, `G`. (`vw run --once` prints the values as they came.)
pub struct Scale<'a> {
    by: f64,
    unit: String,
    /// The unit the numbers came in.
    of: &'a str,
}

impl Scale<'_> {
    /// The scale for numbers up to `most`.
    pub fn of(most: f64, unit: &str) -> Scale<'_> {
        // Bytes. The k of the kernel and of `ps`, `df` and `free` is 1024; MB, GB and TB
        // are taken as they are written.
        let (bytes, rate) = unit.strip_suffix("/s").map_or((unit, ""), |u| (u, "/s"));
        let (names, step, at): (&[&str], f64, usize) = match bytes {
            "B" => (&["B", "KiB", "MiB", "GiB", "TiB"], 1024.0, 0),
            "kB" | "KB" | "KiB" => (&["B", "KiB", "MiB", "GiB", "TiB"], 1024.0, 1),
            "MiB" => (&["B", "KiB", "MiB", "GiB", "TiB"], 1024.0, 2),
            "GiB" => (&["B", "KiB", "MiB", "GiB", "TiB"], 1024.0, 3),
            "MB" => (&["MB", "GB", "TB"], 1000.0, 0),
            "GB" => (&["GB", "TB"], 1000.0, 0),
            _ => (&[], 1.0, 0),
        };
        let (mut by, most) = (1.0, most.abs());
        if !names.is_empty() {
            let mut n = at;
            while n + 1 < names.len() && most / by >= step {
                (by, n) = (by * step, n + 1);
            }
            return Scale { by, unit: format!(" {}{rate}", names[n]), of: unit };
        }
        let mut k = "";
        for next in ["k", "M", "G", "T"] {
            // The whole-number label rounds 9999.5 to 10000, so use the next prefix.
            if most / by < 9_999.5 {
                break;
            }
            (by, k) = (by * 1000.0, next);
        }
        Scale { by, unit: if unit.is_empty() { k.to_string() } else { format!("{k} {unit}") }, of: unit }
    }

    /// `v` as it is shown. What is not 0 never reads as 0.
    pub fn label(&self, v: f64) -> String {
        let s = self.short(v);
        if v == 0.0 || s.contains(|c: char| ('1'..='9').contains(&c)) {
            return format!("{s}{}", self.unit);
        }
        // Little beside the values the scale is for (100 bytes in GiB): in a multiple of
        // its own. Little by itself: with more digits.
        if self.by > 1.0 { Scale::of(v, self.of).label(v) } else { self.exact(v) }
    }

    /// The two ends of an axis: they never read the same when they differ.
    pub fn ends(&self, lo: f64, hi: f64) -> (String, String) {
        let (a, b) = (self.label(lo), self.label(hi));
        if a == b && lo != hi { (self.exact(lo), self.exact(hi)) } else { (a, b) }
    }

    /// Two digits after the zeros of a small number: `0.0095`, `9.5e-6`.
    fn exact(&self, v: f64) -> String {
        let v = v / self.by;
        let digits = match v.abs() {
            a if a >= 0.1 || a == 0.0 => 3,
            a if a >= 0.0001 => 1 + (-a.log10().floor()) as usize,
            _ => return format!("{v:.1e}{}", self.unit).replace(".0e", "e"),
        };
        let s = format!("{v:.digits$}");
        format!("{}{}", s.trim_end_matches('0').trim_end_matches('.'), self.unit)
    }

    /// Four digits at most, two of them after the point.
    fn short(&self, v: f64) -> String {
        let v = v / self.by;
        let digits = match v.abs() {
            v if v >= 99.95 => 0,
            v if v >= 9.995 => 1,
            _ => 2,
        };
        let s = format!("{v:.digits$}");
        let s = if digits > 0 { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
        if s == "-0" { "0" } else { s }.to_string()
    }
}

/// The end of a scale that holds `v` (over 0): 1, 2 or 5 times a power of ten.
fn round_up(v: f64) -> f64 {
    let ten = 10f64.powf(v.log10().floor());
    [1.0, 2.0, 5.0].iter().map(|k| k * ten).find(|&end| end >= v).unwrap_or(10.0 * ten)
}

/// The two ends of the scale for one value: 0 to 100 for a percentage, to the next round number
/// for anything else, and at least to 1 for a number without a unit.
pub fn bar_ends(v: f64, unit: &str) -> (f64, f64) {
    // The end is round in the unit it is written in.
    let by = Scale::of(v, unit).by;
    let end = match v.abs() {
        a if unit == "%" && a <= 100.0 => 100.0,
        a if unit.is_empty() && a <= LEAST_PLAIN => LEAST_PLAIN,
        a if a > 0.0 => round_up(a / by) * by,
        _ => 1.0,
    };
    if v < 0.0 { (-end, 0.0) } else { (0.0, end) }
}

/// The least range of a chart over time, as a part of the greatest value: a change of 2 %
/// is a fifth of the height, not a fall from the top to the bottom.
const LEAST_RANGE: f64 = 0.1;
/// The least range of a chart of numbers without a unit (a load, a count): between 0.01 and
/// 0.02 nothing has happened, and the line says so.
const LEAST_PLAIN: f64 = 1.0;

/// The scale of a chart over time: from the least value to the greatest, and never less
/// than `LEAST_RANGE` (and `LEAST_PLAIN` without a unit), the values in its middle, but not
/// past 0 when they are not. A value that does not change is a line in the middle; one that
/// stays 0, or near it without a unit, is at the bottom of 0 to 1.
pub fn range(vals: &[f64], unit: &str) -> (f64, f64) {
    let (lo, hi) = vals.iter().fold((f64::MAX, f64::MIN), |(lo, hi), &v| (f64::min(lo, v), f64::max(hi, v)));
    let least = (lo.abs().max(hi.abs()) * LEAST_RANGE).max(if unit.is_empty() { LEAST_PLAIN } else { 0.0 });
    if least == 0.0 {
        (0.0, 1.0)
    } else if hi - lo < least {
        let from = lo + (hi - lo) / 2.0 - least / 2.0;
        match from {
            f if lo >= 0.0 && f < 0.0 => (0.0, least),
            f if hi <= 0.0 && f + least > 0.0 => (-least, 0.0),
            f => (f, f + least),
        }
    } else {
        (lo, hi)
    }
}

/// What a word says of the thing it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// It works.
    Good,
    /// It does not run, and nothing is wrong with that.
    Off,
    /// It is on its way, or needs a look.
    Warn,
    /// It has failed.
    Bad,
}

const WORDS: &[(Tone, &[&str])] = &[
    (Tone::Good, &["started", "running", "active", "online", "connected", "mounted", "enabled", "up"]),
    (Tone::Off, &["stopped", "inactive", "offline", "disconnected", "unmounted", "disabled", "down"]),
    (Tone::Warn, &["starting", "stopping", "scheduled", "degraded", "paused", "pending", "unknown"]),
    (Tone::Bad, &["crashed", "failed", "error", "dead", "unreachable"]),
];

/// The state a whole text names, with the words to show for it: `started`, and
/// `[  started  ]` as the service manager prints it (`[ started 02:11:09 (0) ]` for a
/// supervised one), without the brackets. `None` for any other text: a sentence that has
/// one of the words in it is not a state.
pub fn state(text: &str) -> Option<(Tone, &str)> {
    let whole = text.trim();
    let inner = whole.strip_prefix('[').and_then(|s| s.strip_suffix(']')).map(str::trim);
    let word = match inner {
        Some(s) => s.split_whitespace().next()?,
        None => whole,
    };
    let tone = WORDS.iter().find(|(_, ws)| ws.iter().any(|w| w.eq_ignore_ascii_case(word)))?.0;
    Some((tone, inner.unwrap_or(whole)))
}

#[cfg(test)]
mod tests {
    use super::{range, Scale};

    #[test]
    fn decimal_scale_promotes_values_that_round_to_five_digits() {
        for (value, unit, expected) in [
            (9_999.49, "", "9999"),
            (9_999.5, "", "10k"),
            (9_999.9, "", "10k"),
            (-9_999.9, "", "-10k"),
            (9_999_499.0, "", "9999k"),
            (9_999_500.0, "", "10M"),
            (9_999_500_000.0, "", "10G"),
            (9_999_500_000_000.0, "", "10T"),
            (9_999.9, "ms", "10k ms"),
        ] {
            assert_eq!(Scale::of(value, unit).label(value), expected, "{value} {unit}");
        }
    }

    #[test]
    fn decimal_axis_uses_the_promoted_scale_for_both_ends() {
        let (lo, hi) = range(&[8_000.0, 9_999.9], "");
        assert_eq!((lo, hi), (8_000.0, 9_999.9));
        let (bottom, top) = Scale::of(lo.abs().max(hi.abs()), "").ends(lo, hi);
        assert_eq!(bottom, "8k");
        assert_eq!(top, "10k");
    }

    #[test]
    fn byte_scales_keep_their_unit_thresholds() {
        for (value, unit, expected) in [
            (1_023.9, "B", "1024 B"),
            (1_024.0, "B", "1 KiB"),
            (9_999.9, "B", "9.77 KiB"),
            (1_536.0, "B/s", "1.5 KiB/s"),
            (999.9, "MB", "1000 MB"),
            (1_000.0, "MB", "1 GB"),
        ] {
            assert_eq!(Scale::of(value, unit).label(value), expected, "{value} {unit}");
        }
    }
}
