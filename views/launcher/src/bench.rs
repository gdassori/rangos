//! `rang launcher bench` (D08.10, "Latency budget"): the two budgets of the core, measured
//! on a made-up system of 15 000 candidates (the planned ceiling: `PATH`, the package index,
//! the commands database, views, applications). The files are written under the temporary
//! directory, read back through the same code as the real sources, and removed.
//!
//! - `index_ms`: building the index, warm (the cache is there, the files are in memory): the
//!   95th percentile of `INDEX_RUNS` builds after a first one, which is `index_first_ms`.
//!   Budget 30 ms. The median and the slowest are printed next to it.
//! - `keystroke_p95_ms`: from a typed line to its ranked rows and their actions, at the
//!   95th percentile of `LINES` lines of one to four letters. Budget 16 ms.
//!
//! The percentile is the nearest rank: the smallest value that 95 in 100 are not above.
//!
//! Nothing here touches the network; the verb is run with no interface up.
use crate::cli::{self, Setup};
use crate::index::Sources;
use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs;
use std::hint::black_box;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::Instant;

pub const CANDIDATES: usize = 15_000;
pub const INDEX_BUDGET_MS: f64 = 30.0;
pub const KEYSTROKE_BUDGET_MS: f64 = 16.0;
pub const INDEX_RUNS: usize = 20;
pub const LINES: usize = 600;

// How the 15 000 are made up; with the 12 system rows they add up to CANDIDATES.
const PROGRAMS: [usize; 3] = [3000, 1088, 500];
const APPLICATIONS: usize = 300;
const VIEWS: usize = 100;
const DATABASE: usize = 1000;
const PACKAGE_INDEX: usize = 9000;
const SYSTEM: usize = 12;
const LAUNCHES: usize = 500;

#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub candidates: usize,
    pub index_first_ms: f64,
    pub index_p50_ms: f64,
    pub index_ms: f64,
    pub index_max_ms: f64,
    pub keystroke_p50_ms: f64,
    pub keystroke_p95_ms: f64,
    pub keystroke_max_ms: f64,
}

impl Report {
    pub fn within_budget(&self) -> bool {
        self.candidates == CANDIDATES && self.index_ms <= INDEX_BUDGET_MS && self.keystroke_p95_ms <= KEYSTROKE_BUDGET_MS
    }

    fn fields(&self) -> [(&'static str, String); 11] {
        let ms = |v: f64| format!("{v:.2}");
        [
            ("candidates", self.candidates.to_string()),
            ("index_first_ms", ms(self.index_first_ms)),
            ("index_p50_ms", ms(self.index_p50_ms)),
            ("index_ms", ms(self.index_ms)),
            ("index_max_ms", ms(self.index_max_ms)),
            ("index_budget_ms", INDEX_BUDGET_MS.to_string()),
            ("keystroke_p50_ms", ms(self.keystroke_p50_ms)),
            ("keystroke_p95_ms", ms(self.keystroke_p95_ms)),
            ("keystroke_max_ms", ms(self.keystroke_max_ms)),
            ("keystroke_budget_ms", KEYSTROKE_BUDGET_MS.to_string()),
            ("within_budget", self.within_budget().to_string()),
        ]
    }

    /// One `name value` per line.
    pub fn text(&self) -> String {
        self.fields().iter().fold(String::new(), |mut s, (k, v)| {
            let _ = writeln!(s, "{k} {v}");
            s
        })
    }

    pub fn json(&self) -> String {
        let body: Vec<String> = self.fields().iter().map(|(k, v)| format!("\"{k}\":{v}")).collect();
        format!("{{{}}}\n", body.join(","))
    }
}

/// Made-up names, each one once: two to four syllables, sometimes with a dash.
struct Names {
    seen: HashSet<String>,
    state: u64,
}

impl Names {
    fn roll(&mut self, n: usize) -> usize {
        self.state = self.state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.state >> 33) as usize) % n
    }

    fn word(&mut self) -> String {
        const SYLLABLES: [&str; 40] = [
            "al", "an", "ar", "ba", "bi", "co", "cu", "da", "de", "di", "el", "en", "fi", "fo", "ga", "gi", "ha", "in", "jo", "ka",
            "le", "li", "lo", "ma", "mi", "na", "no", "or", "pa", "pi", "ra", "re", "sa", "se", "ta", "ti", "to", "un", "ve", "zo",
        ];
        let mut s = String::new();
        for i in 0..2 + self.roll(3) {
            if i > 0 && self.roll(4) == 0 {
                s.push('-');
            }
            s.push_str(SYLLABLES[self.roll(SYLLABLES.len())]);
        }
        s
    }

    fn next(&mut self) -> String {
        loop {
            let mut name = self.word();
            if self.seen.contains(&name) {
                name.push_str(&self.roll(1000).to_string());
            }
            if self.seen.insert(name.clone()) {
                return name;
            }
        }
    }
}

/// An argument of an `Exec` line, quoted, as a value of type string.
fn exec_quoted(arg: &str) -> String {
    let mut quoted = String::from("\"");
    for c in arg.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    quoted.replace('\\', "\\\\")
}

struct Fixture {
    dir: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn io(what: &Path, e: std::io::Error) -> String {
    format!("{}: {e}", what.display())
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    fs::write(path, text).map_err(|e| io(path, e))
}

fn program(path: &Path) -> Result<(), String> {
    fs::OpenOptions::new().write(true).create_new(true).mode(0o755).open(path).map(|_| ()).map_err(|e| io(path, e))
}

/// Write the made-up system under a new directory of its own (mode 0700; an existing name
/// is an error, never reused). Returns it, where to read it from, and every name in it.
fn fixture() -> Result<(Fixture, Setup, Vec<String>), String> {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("os-launcher-bench-{}-{stamp}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&dir).map_err(|e| io(&dir, e))?;
    let fx = Fixture { dir: dir.clone() };
    let home = dir.join("home");
    let path = vec![dir.join("bin1"), dir.join("bin2"), home.join(".local/bin")];
    let (apps, views, commands, opt) = (dir.join("apps"), dir.join("views"), dir.join("commands"), dir.join("opt"));
    for d in path.iter().chain([&apps, &views, &commands, &opt]) {
        fs::create_dir_all(d).map_err(|e| io(d, e))?;
    }
    let mut names = Names { seen: HashSet::new(), state: 0x5eed };
    let mut all = vec![];
    let mut programs = vec![];
    for (d, n) in path.iter().zip(PROGRAMS) {
        for _ in 0..n {
            let name = names.next();
            program(&d.join(&name))?;
            programs.push(name);
        }
    }
    let run = opt.join("run");
    program(&run)?;
    let run = exec_quoted(run.to_str().ok_or("the temporary directory is not UTF-8")?);
    for i in 0..APPLICATIONS {
        let name = format!("{} {}", names.next(), names.word());
        let text = format!(
            "[Desktop Entry]\nType=Application\nName={name}\nComment={} {} {}\nExec={run} --app {i} %U\nTerminal={}\n",
            names.word(),
            names.word(),
            names.word(),
            i % 2 == 0
        );
        write(&apps.join(format!("app-{i}.desktop")), &text)?;
        all.push(name);
    }
    for _ in 0..VIEWS {
        let name = names.next();
        write(&views.join(format!("{name}.view")), &format!("view \"{} {}\"\ntext t \"x\" <- echo x\n", names.word(), names.word()))?;
        all.push(name);
    }
    let mut database = String::new();
    for i in 0..DATABASE {
        let name = names.next();
        let route = if i % 25 == 0 { "mise" } else if i % 10 == 0 { "deb" } else { "apk" };
        let _ = writeln!(database, "{name} {route} {} \"{} {} {}\"", names.word(), names.word(), names.word(), names.word());
        all.push(name);
    }
    write(&commands.join("bench.cmd"), &database)?;
    let mut package_index = String::new();
    for _ in 0..PACKAGE_INDEX {
        let name = names.next();
        let _ = writeln!(package_index, "{name}\t{}", names.word());
        all.push(name);
    }
    let alpine_idx = commands.join("alpine.idx");
    write(&alpine_idx, &package_index)?;
    let now = 2_000_000_000i64;
    let mut history = String::new();
    for i in 0..LAUNCHES {
        let name = &programs[(i * 31) % 97];
        let _ = writeln!(history, "{}\tprogram\t{name}\t{name}", now - (i as i64) * 7200);
    }
    let setup = Setup {
        sources: Sources {
            path,
            home: Some(home),
            applications: vec![apps],
            views: vec![views],
            commands: vec![commands],
            alpine_idx: Some(alpine_idx),
            graphical: true,
            desktops: vec![],
            cache: Some(dir.join("cache/index")),
            passwd: None,
            uid: None,
            agent: vec![],
            vault: None,
        },
        settings: Some(dir.join("settings")),
        history: Some(dir.join("history.tsv")),
        now,
    };
    write(setup.history.as_deref().unwrap_or(&dir), &history)?;
    write(setup.settings.as_deref().unwrap_or(&dir), &format!("pin = program {}\npin = program {}\n", programs[0], programs[1]))?;
    all.extend(programs);
    // The cache does not trust a file changed a moment ago. These were all written just
    // now: date them back, as the files of a system that has been there for a while.
    let then = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
    let settle = |p: &Path| fs::File::open(p).and_then(|f| f.set_modified(then)).map_err(|e| io(p, e));
    for d in setup.sources.path.iter().chain(&setup.sources.commands) {
        settle(d)?;
        for e in fs::read_dir(d).map_err(|e| io(d, e))?.flatten().filter(|e| e.path().extension().is_some()) {
            settle(&e.path())?;
        }
    }
    Ok((fx, setup, all))
}

/// The lines typed: the first one, two and four letters of a name, and every second letter
/// of one (a subsequence).
fn lines(names: &[String]) -> Vec<String> {
    (0..LINES)
        .map(|i| {
            let name: Vec<char> = names[(i * 7919) % names.len()].chars().collect();
            match i % 4 {
                0 => name.iter().take(1).collect(),
                1 => name.iter().take(2).collect(),
                2 => name.iter().take(4).collect(),
                _ => name.iter().step_by(2).take(4).collect(),
            }
        })
        .collect()
}

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

/// The value at the `p`th percentile of `took`, by nearest rank. Sorts `took`.
fn percentile(took: &mut [f64], p: usize) -> f64 {
    took.sort_by(f64::total_cmp);
    took[(took.len() * p).div_ceil(100).max(1) - 1]
}

pub fn run() -> Result<Report, String> {
    let (_fixture, setup, names) = fixture()?;
    let start = Instant::now();
    let mut index = setup.index();
    let index_first_ms = ms(start);
    let mut builds = Vec::with_capacity(INDEX_RUNS);
    for _ in 0..INDEX_RUNS {
        let start = Instant::now();
        let again = setup.index();
        builds.push(ms(start));
        index = again;
    }
    let candidates = index.rows.len();
    if candidates != CANDIDATES {
        return Err(format!("the made-up system has {candidates} candidates, not {CANDIDATES}"));
    }
    debug_assert_eq!(PROGRAMS.iter().sum::<usize>() + APPLICATIONS + VIEWS + DATABASE + PACKAGE_INDEX + SYSTEM, CANDIDATES);
    let mut took: Vec<f64> = lines(&names)
        .iter()
        .map(|line| {
            let start = Instant::now();
            black_box(cli::answer(&index, black_box(line)));
            ms(start)
        })
        .collect();
    Ok(Report {
        candidates,
        index_first_ms,
        index_p50_ms: percentile(&mut builds, 50),
        index_ms: percentile(&mut builds, 95),
        index_max_ms: percentile(&mut builds, 100),
        keystroke_p50_ms: percentile(&mut took, 50),
        keystroke_p95_ms: percentile(&mut took, 95),
        keystroke_max_ms: percentile(&mut took, 100),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The made-up system has exactly the planned ceiling, and the report says so. The times
    /// are not asserted here: a test run is not a measurement.
    #[test]
    fn the_fixture_has_fifteen_thousand_candidates() {
        let report = run().unwrap();
        assert_eq!(report.candidates, CANDIDATES);
        assert!(report.keystroke_p50_ms <= report.keystroke_p95_ms && report.keystroke_p95_ms <= report.keystroke_max_ms);
        assert!(report.index_p50_ms <= report.index_ms && report.index_ms <= report.index_max_ms);
        let text = report.text();
        assert!(text.starts_with("candidates 15000\nindex_first_ms "), "{text}");
        assert!(text.contains("\nindex_budget_ms 30\n") && text.contains("\nkeystroke_budget_ms 16\n"), "{text}");
        assert!(report.json().starts_with("{\"candidates\":15000,\"index_first_ms\":"));
    }

    #[test]
    fn over_budget_is_not_within_budget() {
        let ok = Report {
            candidates: CANDIDATES,
            index_first_ms: 99.0,
            index_p50_ms: 1.0,
            index_ms: 30.0,
            index_max_ms: 99.0,
            keystroke_p50_ms: 1.0,
            keystroke_p95_ms: 16.0,
            keystroke_max_ms: 99.0,
        };
        assert!(ok.within_budget());
        assert!(!Report { index_ms: 30.01, ..ok.clone() }.within_budget());
        assert!(!Report { keystroke_p95_ms: 16.01, ..ok.clone() }.within_budget());
        assert!(!Report { candidates: 14_999, ..ok }.within_budget());
    }

    #[test]
    fn the_percentile_is_the_nearest_rank() {
        let mut twenty: Vec<f64> = (1..=20).rev().map(f64::from).collect();
        assert_eq!((percentile(&mut twenty, 50), percentile(&mut twenty, 95), percentile(&mut twenty, 100)), (10.0, 19.0, 20.0));
        let mut many: Vec<f64> = (1..=600).map(f64::from).collect();
        assert_eq!((percentile(&mut many, 50), percentile(&mut many, 95)), (300.0, 570.0));
        assert_eq!(percentile(&mut [7.0], 95), 7.0);
    }

    /// The second build reads the cache the first one wrote, and gives the same rows.
    #[test]
    fn a_warm_build_gives_the_rows_of_a_cold_one() {
        let (fixture, setup, _) = fixture().unwrap();
        let cache = fixture.dir.join("cache/index");
        assert!(!cache.exists());
        let cold = setup.index();
        let written = fs::read_to_string(&cache).unwrap();
        assert!(written.starts_with("launcher-cache 1\nD\t"), "{}", &written[..60]);
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&cache).unwrap().permissions().mode() & 0o777, 0o600);
        let warm = setup.index();
        assert_eq!(cold.rows.len(), warm.rows.len());
        let sorted = |index: &crate::index::Index| {
            let mut rows = index.rows.clone();
            rows.sort_by(|a, b| (a.kind.as_str(), &a.name, a.key()).cmp(&(b.kind.as_str(), &b.name, b.key())));
            rows
        };
        assert!(sorted(&cold) == sorted(&warm));
        // Unchanged sources: the cache file is not written again.
        assert_eq!(fs::read_to_string(&cache).unwrap(), written);
        // The fixture's directories are dated back a minute: all of it was kept as valid.
        assert!(!written.contains("unsettled"), "{}", &written[..200]);
        // A new program in a directory of the system is seen: the directory is not the same one.
        let bin = &setup.sources.path[0];
        program(&bin.join("zz-new-program")).unwrap();
        assert!(setup.index().rows.iter().any(|r| r.name == "zz-new-program"));
        // So is a new line of the database, and a file made executable in the user's directory.
        let commands = &setup.sources.commands[0];
        write(&commands.join("zz.cmd"), "zz-new-command apk zz\n").unwrap();
        let user_bin = &setup.sources.path[2];
        write(&user_bin.join("zz-script"), "#!/bin/sh\n").unwrap();
        let index = setup.index();
        assert!(index.rows.iter().any(|r| r.name == "zz-new-command"));
        assert!(!index.rows.iter().any(|r| r.name == "zz-script"));
        fs::set_permissions(user_bin.join("zz-script"), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(setup.index().rows.iter().any(|r| r.name == "zz-script" && r.user));
        // What was read from a directory changed a moment ago is used once and not kept as valid.
        // One dated ahead counts as that however long the lines above took (F144).
        let ahead = std::time::SystemTime::now() + std::time::Duration::from_secs(3600);
        fs::File::open(bin).and_then(|f| f.set_modified(ahead)).unwrap();
        assert!(setup.index().rows.iter().any(|r| r.name == "zz-new-program"));
        assert!(fs::read_to_string(&cache).unwrap().contains("\tunsettled\t"));
        // A forged cache names a path outside its directory: it is ignored as a whole.
        fs::write(&cache, written.replacen("\n", "\nD\t1\tstamp\t/usr/bin\n../../tmp/evil\n", 1)).unwrap();
        assert!(!setup.index().rows.iter().any(|r| r.name.contains("evil")));
    }

    #[test]
    fn exec_quoting_round_trips() {
        for arg in ["/tmp/a b", "/tmp/a\"b", "/tmp/$x`y`", "/tmp/a\\b"] {
            let src = format!("[Desktop Entry]\nType=Application\nName=x\nExec={} y\n", exec_quoted(arg));
            assert_eq!(crate::desktop::parse(&src).unwrap().exec, [arg, "y"]);
        }
    }
}
