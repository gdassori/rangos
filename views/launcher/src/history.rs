//! The history and the settings of one user (D08.10): what raises a row.
//!
//! History, `~/.local/state/PRODUCT_ID/launcher/history.tsv` (mode 0600), one launch per
//! line: `timestamp<TAB>kind<TAB>key<TAB>line`. The timestamp is in seconds since the epoch,
//! `kind` and `key` name the row (`program` and the program's name, `app` and the entry's
//! file name without `.desktop`, `view` and the view's name, `system` and the row's name),
//! `line` is what was typed. This module only reads it: a launch is recorded by whatever
//! runs the action.
//!
//! Settings, `~/.config/PRODUCT_ID/launcher`: `key = value` lines, `#` comments.
//! `history = off` stores nothing; `pin = <kind> <key>` pins a row, one line per pin, in the
//! order they are shown in.
use std::collections::HashMap;

/// A launch counts half after this many days (D07.7's formula, so views and programs age alike).
pub const HALF_LIFE_DAYS: f64 = 10.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Launch {
    pub time: i64,
    pub kind: String,
    pub key: String,
    pub line: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct History {
    pub launches: Vec<Launch>,
}

impl History {
    /// Lines that are not four fields with a number first are skipped.
    pub fn parse(text: &str) -> History {
        let launches = text
            .lines()
            .filter_map(|l| {
                let mut f = l.splitn(4, '\t');
                let (time, kind, key, line) = (f.next()?, f.next()?, f.next()?, f.next()?);
                Some(Launch { time: time.parse().ok()?, kind: kind.to_string(), key: key.to_string(), line: line.to_string() })
            })
            .collect();
        History { launches }
    }

    /// Frecency of every row (kind, key) at `now`: the sum over its launches of
    /// `0.5^(age_days/10)`. A launch dated after `now` counts as one made now.
    pub fn frecency(&self, now: i64) -> HashMap<(&str, &str), f32> {
        let mut out: HashMap<(&str, &str), f32> = HashMap::new();
        for l in &self.launches {
            let age_days = (now - l.time).max(0) as f64 / 86400.0;
            *out.entry((l.kind.as_str(), l.key.as_str())).or_default() += 0.5f64.powf(age_days / HALF_LIFE_DAYS) as f32;
        }
        out
    }

    /// The typed lines, latest first, each one once: what `Up` recalls in an empty box.
    pub fn lines(&self) -> Vec<&str> {
        let mut out: Vec<&str> = vec![];
        for l in self.launches.iter().rev() {
            if !l.line.is_empty() && !out.contains(&l.line.as_str()) {
                out.push(&l.line);
            }
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// `history = off` makes this false: nothing is stored.
    pub history: bool,
    /// Kind and key of each pinned row, in the order of the file.
    pub pins: Vec<(String, String)>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { history: true, pins: vec![] }
    }
}

impl Settings {
    /// Unknown keys and lines that are not `key = value` are skipped.
    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else { continue };
            match (key.trim(), value.trim()) {
                ("history", v) => s.history = v != "off",
                ("pin", v) => {
                    if let Some((kind, key)) = v.split_once(char::is_whitespace) {
                        let pin = (kind.to_string(), key.trim().to_string());
                        if !s.pins.contains(&pin) {
                            s.pins.push(pin);
                        }
                    }
                }
                _ => {}
            }
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86400;

    #[test]
    fn frecency_halves_every_ten_days() {
        let now = 1_000 * DAY;
        let text = format!(
            "{}\tprogram\ttmux\ttmux\n{}\tprogram\ttmux\ttmux a\n{}\tview\twifi\twifi\nnot a line\nx\tprogram\tbad\tbad\n{}\tprogram\tlater\tlater\n",
            now,
            now - 10 * DAY,
            now - 20 * DAY,
            now + 5 * DAY,
        );
        let h = History::parse(&text);
        assert_eq!(h.launches.len(), 4);
        let f = h.frecency(now);
        assert!((f[&("program", "tmux")] - 1.5).abs() < 1e-6);
        assert!((f[&("view", "wifi")] - 0.25).abs() < 1e-6);
        assert!((f[&("program", "later")] - 1.0).abs() < 1e-6);
        assert!(!f.contains_key(&("program", "bad")));
        assert_eq!(h.lines(), ["later", "wifi", "tmux a", "tmux"]);
    }

    #[test]
    fn a_line_with_tabs_in_it_is_kept_whole() {
        let h = History::parse("5\tprogram\techo\techo a\tb\n");
        assert_eq!(h.launches[0].line, "echo a\tb");
    }

    #[test]
    fn settings() {
        assert_eq!(Settings::parse(""), Settings { history: true, pins: vec![] });
        let s = Settings::parse("# mine\nhistory = off\npin = program tmux\npin=system power off\npin = program tmux\npin = broken\nother = 1\nnonsense\n");
        assert!(!s.history);
        assert_eq!(s.pins, [("program".to_string(), "tmux".to_string()), ("system".to_string(), "power off".to_string())]);
        assert!(Settings::parse("history = on\n").history);
    }
}
