//! The history and the settings of one user (D08.10): what raises a row.
//!
//! History, `~/.local/state/PRODUCT_ID/launcher/history.tsv` (mode 0600), one launch per
//! line: `timestamp<TAB>kind<TAB>key<TAB>line`. The timestamp is in seconds since the epoch,
//! `kind` and `key` name the row (`program` and the program's name, `app` and the entry's
//! file name without `.desktop`, `view` and the view's name, `system` and the row's name),
//! `line` is what was typed. A launch is recorded by whatever runs the action (`append`):
//! the text skin and the plain mode, never a query.
//!
//! Settings, `~/.config/PRODUCT_ID/launcher`: `key = value` lines, `#` comments.
//! `history = off` stores nothing; `pin = <kind> <key>` pins a row, one line per pin, in the
//! order they are shown in.
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;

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
            // Saturation keeps future dates at zero age and very old dates at zero weight.
            let age_days = now.saturating_sub(l.time).max(0) as f64 / 86400.0;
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

/// A history file longer than this is cut to its later half when a launch is added.
const MAX_BYTES: u64 = 256 * 1024;

/// Add one launch to the history file: the directory is made for the user alone (0700),
/// the file is 0600. A launch whose kind or key would not read back as its own field (a
/// tab, a line break) is not recorded, and neither is a line with a line break. An error
/// is the caller's to ignore: a history that cannot be written must not stop a launch.
pub fn append(path: &Path, launch: &Launch) -> std::io::Result<()> {
    let field = |s: &str| !s.is_empty() && !s.contains(['\t', '\n', '\r']);
    if !field(&launch.kind) || !field(&launch.key) || launch.line.contains(['\n', '\r']) {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    let mut f = fs::OpenOptions::new().append(true).create(true).mode(0o600).open(path)?;
    writeln!(f, "{}\t{}\t{}\t{}", launch.time, launch.kind, launch.key, launch.line)?;
    if f.metadata()?.len() > MAX_BYTES {
        // The later half, from the start of a line, written whole and renamed into place.
        let text = fs::read_to_string(path)?;
        let cut = text.len() / 2;
        // The byte midpoint need not be a UTF-8 character boundary.
        let from = text.as_bytes()[cut..].iter().position(|&b| b == b'\n').map_or(text.len(), |i| cut + i + 1);
        let tmp = path.with_extension("tsv.new");
        let mut t = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
        t.write_all(&text.as_bytes()[from..])?;
        fs::rename(&tmp, path)?;
    }
    Ok(())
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
    fn frecency_keeps_ancient_dates_below_recent_ones() {
        let now = 1_000 * DAY;
        let h = History::parse(&format!(
            "{}\tprogram\told\told\n{}\tprogram\trecent\trecent\n{}\tprogram\tfuture\tfuture\n",
            i64::MIN,
            now - 10 * DAY,
            i64::MAX,
        ));
        assert_eq!(h.launches.len(), 3);
        let f = h.frecency(now);
        assert_eq!(f[&("program", "old")], 0.0);
        assert_eq!(f[&("program", "recent")], 0.5);
        assert_eq!(f[&("program", "future")], 1.0);
    }

    #[test]
    fn frecency_handles_both_timestamp_boundaries() {
        let h = History::parse(&format!(
            "{}\tprogram\tfirst\tfirst\n{}\tprogram\tlast\tlast\n",
            i64::MIN,
            i64::MAX,
        ));
        for (now, first) in [(i64::MIN, 1.0), (i64::MIN + 20 * DAY, 0.25), (i64::MAX, 0.0)] {
            let f = h.frecency(now);
            assert_eq!(f[&("program", "first")], first);
            assert_eq!(f[&("program", "last")], 1.0);
        }
    }

    #[test]
    fn a_line_with_tabs_in_it_is_kept_whole() {
        let h = History::parse("5\tprogram\techo\techo a\tb\n");
        assert_eq!(h.launches[0].line, "echo a\tb");
    }

    #[test]
    fn append_writes_a_private_file_that_reads_back() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("launcher-history-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("state/launcher/history.tsv");
        let launch = |key: &str, line: &str| Launch { time: 7, kind: "program".into(), key: key.into(), line: line.into() };
        append(&path, &launch("tmux", "tmux a\tb")).unwrap();
        append(&path, &launch("vi", "vi 'x y'")).unwrap();
        // Not recorded: a key or a line that would not read back as one field of one line.
        append(&path, &launch("a\tb", "x")).unwrap();
        append(&path, &launch("a\nb", "x")).unwrap();
        append(&path, &launch("", "x")).unwrap();
        append(&path, &launch("ok", "x\ny")).unwrap();
        let h = History::parse(&fs::read_to_string(&path).unwrap());
        assert_eq!(h.launches, [launch("tmux", "tmux a\tb"), launch("vi", "vi 'x y'")]);
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::metadata(path.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        // A long history is cut to its later half, whole lines only.
        let long = "x".repeat(1000);
        for i in 0..300 {
            append(&path, &Launch { time: i, kind: "program".into(), key: "k".into(), line: long.clone() }).unwrap();
        }
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.len() as u64 <= MAX_BYTES && text.len() as u64 > MAX_BYTES / 3);
        let h = History::parse(&text);
        assert_eq!(h.launches.len(), text.lines().count());
        assert_eq!(h.launches.last().unwrap().time, 299);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn compaction_keeps_complete_records_across_utf8_boundaries() {
        // Build a history just below the cap, with a chosen character at the byte
        // midpoint after the next launch. Exercise every byte of 1- to 4-byte characters.
        let dir = std::env::temp_dir().join(format!("launcher-history-compact-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("history.tsv");
        let row = format!("1\tprogram\techo\t{}\n", "x".repeat(1024 - "1\tprogram\techo\t\n".len()));
        let launch = Launch { time: 4, kind: "program".into(), key: "echo".into(), line: "echo latest 日".into() };
        let last = "4\tprogram\techo\techo latest 日\n";
        let total = MAX_BYTES as usize + 2;
        for c in ['a', 'é', '日', '🟢'] {
            for offset in 0..c.len_utf8() {
                let mut first = row.repeat(127);
                first.push_str("2\tprogram\techo\t");
                first.push_str(&"x".repeat(total / 2 - offset - first.len()));
                first.push(c);
                first.push('\n');

                // The expected suffix is independent of the midpoint search. It includes
                // UTF-8 data and a final row padded to reach the intended byte length.
                let kept = "3\tprogram\techo\techo retained é日🟢\n";
                let room = total - first.len() - last.len();
                let mut suffix = kept.repeat((room - kept.len()) / kept.len());
                suffix.push_str("3\tprogram\techo\t");
                suffix.push_str(&"x".repeat(room - suffix.len() - 1));
                suffix.push('\n');
                first.push_str(&suffix);
                assert!(first.len() <= MAX_BYTES as usize);
                assert_eq!(first.len() + last.len(), total);
                assert_eq!(first.is_char_boundary(total / 2), offset == 0);
                fs::write(&path, first).unwrap();
                append(&path, &launch).unwrap();
                suffix.push_str(last);
                let actual = fs::read_to_string(&path).unwrap();
                assert_eq!(actual, suffix, "{c}, byte offset {offset}");
                assert_eq!(History::parse(&actual).launches.last(), Some(&launch));
            }
        }
        fs::remove_dir_all(&dir).unwrap();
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
