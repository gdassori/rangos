//! Text for the pages: escaping, and how values are written.

/// What stands where a run recorded nothing.
pub const DASH: &str = r#"<span class="na" title="not recorded by this run">&ndash;</span>"#;

const MIB: f64 = 1_048_576.0;

/// Escaped for HTML text and for a quoted attribute (as html.escape of Python, which
/// site/check.py compares with).
pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            c => out.push(c),
        }
    }
    out
}

/// The text that `esc` was given.
pub fn unesc(s: &str) -> String {
    // The ampersand last: what it stands before is text.
    [("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#x27;", "'"), ("&amp;", "&")]
        .iter()
        .fold(s.to_string(), |s, (from, to)| s.replace(from, to))
}

/// What a number of run.json measures, and so how it is written.
#[derive(Clone, Copy, PartialEq)]
pub enum Unit {
    Seconds,
    Duration,
    Bytes,
    Count,
}

impl Unit {
    pub fn show(self, v: f64) -> String {
        match self {
            Unit::Seconds => format!("{v:.1}&nbsp;s"),
            Unit::Duration => {
                let s = v.round().max(0.0) as u64;
                match (s / 60, s % 60) {
                    (0, s) => format!("{s}&nbsp;s"),
                    (m, s) => format!("{m}&nbsp;min&nbsp;{s:02}&nbsp;s"),
                }
            }
            Unit::Bytes => format!("{:.2}&nbsp;MiB", v / MIB),
            Unit::Count => format!("{v:.0}"),
        }
    }

    pub fn show_or_dash(self, v: Option<f64>) -> String {
        v.map_or_else(|| DASH.into(), |v| self.show(v))
    }

    /// The change from `before` to `now` in words. Both are taken as they are shown: a change
    /// that cannot be seen in the numbers is none.
    pub fn change(self, now: f64, before: f64) -> String {
        // In the smallest steps show() tells apart, rounded by the same formatting.
        let digits = |s: String| s.parse::<f64>().unwrap_or(0.0);
        let steps = |v: f64| match self {
            Unit::Seconds => (digits(format!("{v:.1}")) * 10.0).round(),
            Unit::Duration => v.round().max(0.0),
            Unit::Count => digits(format!("{v:.0}")),
            Unit::Bytes => (digits(format!("{:.2}", v / MIB)) * 100.0).round(),
        };
        let more = steps(now) - steps(before);
        if more == 0.0 {
            return "no change".into();
        }
        let by = more.abs()
            * match self {
                Unit::Seconds => 0.1,
                Unit::Duration | Unit::Count => 1.0,
                Unit::Bytes => MIB / 100.0,
            };
        let up = more > 0.0;
        let word = match self {
            Unit::Seconds => ["faster", "slower"],
            Unit::Duration => ["shorter", "longer"],
            Unit::Bytes => ["smaller", "larger"],
            Unit::Count => ["fewer", "more"],
        }[usize::from(up)];
        format!("{} {} {word}", if up { "&#9650;" } else { "&#9660;" }, self.show(by))
    }
}

/// 2026-12-25T10:32:13Z as 2026-12-25 10:32 UTC; anything else as it is.
pub fn date(v: Option<&str>) -> String {
    let Some(v) = v else { return DASH.into() };
    let shape: String = v.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
    if shape == "0000-00-00T00:00:00Z" {
        return format!("{} {}&nbsp;UTC", &v[..10], &v[11..16]);
    }
    esc(v)
}

/// "1 test", "2 tests".
pub fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// A number as `%g` writes it: six significant digits, no trailing zeros.
pub fn general(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let trim = |s: &str| {
        if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s.to_string() }
    };
    let e = format!("{v:.5e}");
    let (mantissa, exp) = e.split_once('e').unwrap_or((&e, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    if (-4..6).contains(&exp) {
        trim(&format!("{v:.*}", (5 - exp) as usize))
    } else {
        format!("{}e{}{:02}", trim(mantissa), if exp < 0 { '-' } else { '+' }, exp.abs())
    }
}

/// The mark of a result: a shape as well as a colour.
pub fn mark(ok: bool) -> &'static str {
    if ok {
        r#"<svg class="mark pass" viewBox="0 0 16 16" aria-hidden="true"><circle cx="8" cy="8" r="8"/><path d="M4.4 8.3l2.4 2.4 4.8-5"/></svg>"#
    } else {
        r#"<svg class="mark fail" viewBox="0 0 16 16" aria-hidden="true"><path class="sq" d="M5 0h6l5 5v6l-5 5H5l-5-5V5z"/><path d="M5.2 5.2l5.6 5.6M10.8 5.2l-5.6 5.6"/></svg>"#
    }
}

/// The result of a run, in a mark and a word.
pub fn result(ok: bool) -> String {
    let (class, word) = if ok { ("pass", "Passed") } else { ("fail", "Failed") };
    format!(r#"<span class="result {class}">{}{word}</span>"#, mark(ok))
}
