//! The charts: bars as HTML, so that their labels wrap and stay readable on a narrow screen,
//! and the trends as small SVG line charts. Every chart has its numbers on the page as text too.

use crate::text::{count, esc, Unit};

/// A bar of `value` on a scale that ends at `longest`.
pub fn bar(value: f64, longest: f64, class: &str) -> String {
    let share = if longest > 0.0 { (100.0 * value / longest).clamp(0.0, 100.0) } else { 0.0 };
    if share == 0.0 {
        return String::new();
    }
    format!(r#"<span class="bar{class}" style="width:{:.1}%"></span>"#, share.max(0.3))
}

/// Bars with their names and values, on one scale from zero. rows: (name as HTML, value, class).
pub fn bar_list(rows: &[(String, f64, &str)], unit: Unit) -> String {
    let longest = rows.iter().map(|r| r.1).fold(0.0, f64::max);
    let row = |(name, value, class): &(String, f64, &str)| {
        format!(
            r#"<li><span class="name">{name}</span><span class="track">{}<span class="val">{}</span></span></li>"#,
            bar(*value, longest, class),
            unit.show(*value)
        )
    };
    format!(r#"<ul class="bars">{}</ul>"#, rows.iter().map(row).collect::<String>())
}

/// One bar of several parts.
pub struct Stack {
    pub name: String,
    pub values: Vec<f64>,
}

impl Stack {
    pub fn total(&self) -> f64 {
        self.values.iter().sum()
    }
}

/// Stacked bars of durations, on one scale from zero, under their legend. kinds: (name, class).
pub fn stacked(stacks: &[Stack], kinds: &[(&str, &str)]) -> String {
    let longest = stacks.iter().map(Stack::total).fold(0.0, f64::max);
    let used = |i: usize| stacks.iter().any(|s| s.values[i] > 0.0);
    let legend: String = kinds
        .iter()
        .enumerate()
        .filter(|(i, _)| used(*i))
        .map(|(_, (name, class))| format!(r#"<li><span class="key {class}"></span>{name}</li>"#))
        .collect();
    let row = |s: &Stack| {
        let shown = || kinds.iter().zip(&s.values).filter(|(_, v)| **v > 0.0);
        let segments: String = shown()
            .map(|((name, class), v)| {
                format!(r#"<span class="{class}" style="flex-grow:{v:.0}" title="{}: {name}, {}"></span>"#, esc(&s.name), Unit::Duration.show(*v))
            })
            .collect();
        let said: Vec<String> = shown().map(|((name, _), v)| format!("{name} {}", Unit::Duration.show(*v))).collect();
        let share = if longest > 0.0 { 100.0 * s.total() / longest } else { 0.0 };
        format!(
            r#"<li><span class="name">{}</span><span class="track"><span class="stack" style="width:{share:.1}%">{segments}</span><span class="val">{}</span></span><span class="sr">{}</span></li>"#,
            esc(&s.name),
            Unit::Duration.show(s.total()),
            said.join(", ")
        )
    };
    format!(
        r#"<ul class="legend">{legend}</ul><ul class="bars parts">{}</ul>"#,
        stacks.iter().map(row).collect::<String>()
    )
}

/// The vertical axis of a trend.
#[derive(Debug, PartialEq)]
pub struct Axis {
    pub low: f64,
    pub high: f64,
    pub step: f64,
}

/// The smallest of 1, 2, 2.5, 5, 10 x 10^n that is not below `v`.
fn nice(v: f64) -> f64 {
    let power = 10f64.powf(v.log10().floor());
    [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|s| s * power).find(|s| *s >= v * (1.0 - 1e-9)).unwrap_or(10.0 * power)
}

/// The axis for values from `min` to `max`. It starts at zero, unless `close` is asked for and
/// they all lie within the upper quarter of such an axis: a size that grew by 1% would be a
/// flat line. Then it is a part of the scale that is at least a twentieth of the largest value
/// high, so that noise does not look like a change, and the chart says that it does not start
/// at zero.
pub fn axis(min: f64, max: f64, close: bool) -> Axis {
    if max <= 0.0 {
        return Axis { low: 0.0, high: 1.0, step: 0.5 };
    }
    if !close || min < 0.75 * max {
        let step = nice(max / 4.0);
        return Axis { low: 0.0, high: step * (max / step - 1e-9).ceil(), step };
    }
    let margin = ((0.05 * max - (max - min)) / 2.0).max(0.0);
    let (min, max) = (min - margin, max + margin);
    let step = nice((max - min) / 3.0);
    Axis { low: (step * (min / step + 1e-9).floor()).max(0.0), high: step * (max / step - 1e-9).ceil(), step }
}

impl Axis {
    pub fn ticks(&self) -> Vec<f64> {
        let n = ((self.high - self.low) / self.step).round() as usize;
        (0..=n).map(|i| self.low + self.step * i as f64).collect()
    }
    /// A tick in as many decimals as the steps need.
    fn show(&self, v: f64) -> String {
        let digits = (0..4).find(|d| (self.step * 10f64.powi(*d)).fract().abs() < 1e-6).unwrap_or(4);
        format!("{v:.*}", digits as usize)
    }
}

/// A run in a trend.
pub struct Point {
    pub value: Option<f64>,
    pub passed: bool,
    pub href: String,
    /// The run, for the text that appears over its point.
    pub label: String,
}

pub struct Trend<'a> {
    pub title: &'a str,
    /// "" for a count.
    pub unit: &'a str,
    pub digits: usize,
    /// Small changes of it matter: see `axis`.
    pub close: bool,
    /// Oldest first, one per run.
    pub points: &'a [Point],
    /// The days of the first and the last run.
    pub from: &'a str,
    pub to: &'a str,
}

const WIDTH: f64 = 360.0;
const HEIGHT: f64 = 170.0;
const TOP: f64 = 10.0;
const BOTTOM: f64 = 24.0;
const RIGHT: f64 = 10.0;

/// One line chart. A run without a value leaves a gap; one that failed is a cross in a ring. The
/// whole column of a run is a link to its page with the value in its <title>. Only the value of
/// the newest run is called the latest: where it has none, the last one is given with its run.
pub fn trend(t: &Trend) -> String {
    let values: Vec<f64> = t.points.iter().filter_map(|p| p.value).collect();
    let head = format!(r#"<figure class="chart"><figcaption>{}</figcaption>"#, esc(t.title));
    let Some((at, last)) = t.points.iter().enumerate().rev().find_map(|(i, p)| Some((i, p.value?))) else {
        return format!(r#"{head}<p class="latest muted">No run has recorded this yet.</p></figure>"#);
    };
    let show = |v: f64| format!("{v:.*}{}{}", t.digits, if t.unit.is_empty() { "" } else { "&nbsp;" }, esc(t.unit));
    let min = values.iter().copied().fold(f64::INFINITY, f64::min);
    let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let axis = axis(min, max, t.close);
    let ticks = axis.ticks();
    let widest = ticks.iter().map(|v| axis.show(*v).len()).max().unwrap_or(1);
    let left = 10.0 + 6.5 * widest as f64;
    let slot = (WIDTH - left - RIGHT) / t.points.len() as f64;
    let x = |i: usize| left + slot * (i as f64 + 0.5);
    let y = |v: f64| TOP + (HEIGHT - TOP - BOTTOM) * (1.0 - (v - axis.low) / (axis.high - axis.low));

    let range = if t.digits == 0 && min == max || show(min) == show(max) {
        format!("the same in {}", count(values.len(), "run", "runs"))
    } else {
        format!("{} to {} over {}", show(min), show(max), count(values.len(), "run", "runs"))
    };
    let newest = at + 1 == t.points.len();
    let (strong, rest, said) = if newest {
        (show(last), "latest".into(), format!("latest {}, ", show(last)))
    } else {
        let recorded = format!("last recorded {} in {}", show(last), esc(&t.points[at].label));
        let none = "No value in the latest run";
        (none.into(), recorded.clone(), format!("{}, {recorded}; ", none.to_lowercase()))
    };
    let mut out = format!(
        r#"{head}<p class="latest"><strong>{strong}</strong> <span class="muted">{rest}; {range}</span></p><svg viewBox="0 0 {WIDTH} {HEIGHT}" role="group" aria-label="{}: {said}{range}">"#,
        esc(t.title),
    );
    for v in &ticks {
        out += &format!(
            r#"<path class="grid" d="M{left:.1} {0:.1}H{1:.1}"/><text class="axis" x="{2:.1}" y="{3:.1}" text-anchor="end">{4}</text>"#,
            y(*v),
            WIDTH - RIGHT,
            left - 5.0,
            y(*v) + 4.0,
            axis.show(*v)
        );
    }
    out += &format!(
        r#"<text class="axis" x="{left:.1}" y="{0:.1}">{1}</text><text class="axis" x="{2:.1}" y="{0:.1}" text-anchor="end">{3}</text>"#,
        HEIGHT - 6.0,
        esc(t.from),
        WIDTH - RIGHT,
        esc(t.to)
    );
    let mut line = String::new();
    let mut pen_down = false;
    for (i, p) in t.points.iter().enumerate() {
        if let Some(v) = p.value {
            line += &format!("{}{:.1} {:.1}", if pen_down { "L" } else { "M" }, x(i), y(v));
        }
        pen_down = p.value.is_some();
    }
    out += &format!(r#"<path class="ln" d="{line}"/>"#);
    for (i, p) in t.points.iter().enumerate() {
        let Some(v) = p.value else { continue };
        let (cx, cy) = (x(i), y(v));
        let dot = if p.passed {
            let (class, r) = if newest && i == at { ("pt last", 4.0) } else { ("pt", 2.0) };
            format!(r#"<circle class="{class}" cx="{cx:.1}" cy="{cy:.1}" r="{r}"/>"#)
        } else {
            format!(
                r#"<circle class="pt bad" cx="{cx:.1}" cy="{cy:.1}" r="5"/><path class="x" d="M{:.1} {:.1}l4 4m0-4l-4 4"/>"#,
                cx - 2.0,
                cy - 2.0
            )
        };
        out += &format!(
            r#"<a href="{}" tabindex="-1"><title>{}: {}{}</title><rect class="hit" x="{:.1}" y="0" width="{slot:.1}" height="{:.0}"/>{dot}</a>"#,
            p.href,
            esc(&p.label),
            show(v),
            if p.passed { "" } else { " (failed)" },
            cx - slot / 2.0,
            HEIGHT - BOTTOM,
        );
    }
    out += "</svg>";
    if axis.low > 0.0 {
        out += &format!(
            r#"<p class="note">The axis starts at {}{}{}, not at zero.</p>"#,
            axis.show(axis.low),
            if t.unit.is_empty() { "" } else { "&nbsp;" },
            esc(t.unit)
        );
    }
    out + "</figure>"
}
