//! history.html: what all the kept runs say together, then every run.

use crate::charts::{trend, Point, Trend};
use crate::page::{commit_link, cover, shell};
use crate::run::Run;
use crate::text::{count, date, esc, general, result, Unit, DASH};
use crate::{product_name, Site};

type Read = fn(&Run) -> Option<f64>;

/// title, unit, decimals, value of a run.
const TRENDS: [(&str, &str, usize, Read); 9] = [
    ("Whole run, first job to report", "min", 1, |r| r.num(&["ci", "job_seconds"]).map(|v| v / 60.0)),
    ("Tests in the list", "", 0, |r| r.test_counts().map(|(_, all)| all as f64)),
    ("Boot to ready, live image", "s", 1, |r| r.num(&["ci", "boot_s"])),
    ("Installed disk: root ready after the unlock", "s", 1, |r| r.num(&["timings_s", "root_ready"])),
    ("Desktop up (sway), guest uptime", "s", 1, |r| r.num(&["guest_uptime_s", "sway"])),
    ("Web page loaded, guest uptime", "s", 1, |r| r.num(&["guest_uptime_s", "page"])),
    ("UKI size", "MiB", 2, |r| r.num(&["ci", "sizes", "uki"]).map(|v| v / 1_048_576.0)),
    ("initrd size", "MiB", 2, |r| r.num(&["ci", "sizes", "initrd"]).map(|v| v / 1_048_576.0)),
    ("ISO size", "MiB", 2, |r| r.num(&["ci", "sizes", "iso"]).map(|v| v / 1_048_576.0)),
];

/// The columns of the table that are numbers: header, unit, path in run.json.
const COLUMNS: [(&str, Unit, &[&str]); 7] = [
    ("whole run", Unit::Duration, &["ci", "job_seconds"]),
    ("boot", Unit::Seconds, &["ci", "boot_s"]),
    ("root ready", Unit::Seconds, &["timings_s", "root_ready"]),
    ("desktop", Unit::Seconds, &["guest_uptime_s", "sway"]),
    ("page", Unit::Seconds, &["guest_uptime_s", "page"]),
    ("UKI", Unit::Bytes, &["ci", "sizes", "uki"]),
    ("ISO", Unit::Bytes, &["ci", "sizes", "iso"]),
];

/// The value in the middle; the mean of the two there when they are even in number.
pub fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    let n = values.len();
    match n {
        0 => None,
        n if n % 2 == 1 => Some(values[n / 2]),
        n => Some((values[n / 2 - 1] + values[n / 2]) / 2.0),
    }
}

fn day(run: &Run) -> String {
    run.text(&["date"]).unwrap_or("").chars().take(10).collect()
}

/// A run by its number and, where it has one, its day.
fn label(run: &Run) -> String {
    match day(run) {
        day if day.is_empty() => format!("run {}", run.id),
        day => format!("run {}, {day}", run.id),
    }
}

/// The branches of the runs, main first; the last is "" when a run did not record its own.
fn branches(runs: &[Run]) -> Vec<&str> {
    let mut all: Vec<&str> = runs.iter().map(|r| r.branch().unwrap_or("")).collect();
    all.sort_by_key(|b| (b.is_empty(), *b != "main", *b));
    all.dedup();
    all
}

fn totals(runs: &[Run]) -> String {
    let all = |path: &[&str]| runs.iter().filter_map(|r| r.num(path)).collect::<Vec<_>>();
    let passed = runs.iter().filter(|r| r.passed()).count();
    let streak = runs.iter().take_while(|r| r.passed()).count();
    let share = 100.0 * passed as f64 / runs.len() as f64;
    let tile = |name: &str, value: String, note: String| {
        format!(r#"<div><dt>{name}</dt><dd>{value}</dd><dd class="change">{note}</dd></div>"#)
    };
    let spread = |unit: Unit, path: &[&str]| {
        let values = all(path);
        let (low, high) = (values.iter().copied().reduce(f64::min), values.iter().copied().reduce(f64::max));
        let note = match (low, high) {
            (Some(low), Some(high)) => format!("from {} to {}", unit.show(low), unit.show(high)),
            _ => String::new(),
        };
        (unit.show_or_dash(median(values)), note)
    };
    let (duration, duration_note) = spread(Unit::Duration, &["ci", "job_seconds"]);
    let (boot, boot_note) = spread(Unit::Seconds, &["ci", "boot_s"]);
    let (desktop, desktop_note) = spread(Unit::Seconds, &["guest_uptime_s", "sway"]);
    let listed = |r: &Run| r.test_counts().map(|(_, all)| all);
    let recorded: Vec<(&Run, usize)> = runs.iter().filter_map(|r| Some((r, listed(r)?))).collect();
    let now = runs.first().and_then(listed);
    // The newest and the oldest run that recorded it may be neither of the runs at the ends.
    let tests_note = match (now, recorded.first(), recorded.last()) {
        (None, Some((run, n)), _) => format!("none in the latest run; last recorded {n} in {}", label(run)),
        (Some(_), _, Some((run, n))) if runs.last().is_some_and(|r| r.id == run.id) => format!("{n} in the oldest run kept"),
        (Some(_), _, Some((run, n))) => format!("{n} in {}, the oldest with a list", label(run)),
        _ => String::new(),
    };
    format!(
        r#"<dl class="facts">{}</dl>"#,
        [
            tile("Runs that passed", format!("{}%", general(share.floor())), format!("{passed} of {}", runs.len())),
            tile("Passed in a row, latest first", streak.to_string(), if streak == 0 { "the latest run failed".into() } else { String::new() }),
            tile("Median of the whole run", duration, duration_note),
            tile("Median boot, live image", boot, boot_note),
            tile("Median until the desktop is up", desktop, desktop_note),
            tile("Tests in the list", now.map_or(DASH.into(), |n| n.to_string()), esc(&tests_note)),
        ]
        .concat()
    )
}

/// One cell per run, oldest first: the result of every run at a glance.
fn strip(runs: &[Run]) -> String {
    let cell = |r: &Run| {
        let passed = r.passed();
        let word = if passed { "passed" } else { "failed" };
        format!(
            r#"<li><a class="{}" href="runs/{1}/index.html" tabindex="-1" title="run {1}, {2}: {word}"><span class="sr">run {1} {word}</span></a></li>"#,
            if passed { "pass" } else { "fail" },
            esc(&r.id),
            r.text(&["date"]).map_or_else(|| "no date".into(), |d| date(Some(d))),
        )
    };
    format!(
        r#"<ol class="strip">{}</ol><p class="muted ends"><span>oldest, {}</span><span>latest, {}</span></p>"#,
        runs.iter().rev().map(cell).collect::<String>(),
        runs.last().map_or(String::new(), |r| esc(&day(r))),
        runs.first().map_or(String::new(), |r| esc(&day(r))),
    )
}

fn trends(runs: &[Run]) -> String {
    let (from, to) = (runs.last().map_or(String::new(), day), runs.first().map_or(String::new(), day));
    TRENDS
        .iter()
        .map(|(title, unit, digits, read)| {
            let points: Vec<Point> = runs
                .iter()
                .rev()
                .map(|r| Point {
                    value: read(r).filter(|v| *v >= 0.0),
                    passed: r.passed(),
                    href: format!("runs/{}/index.html", esc(&r.id)),
                    label: label(r),
                })
                .collect();
            trend(&Trend { title, unit, digits: *digits, close: *unit == "MiB", points: &points, from: &from, to: &to })
        })
        .collect()
}

/// The filters, and the CSS that makes them work: a radio button that is on hides the rows of the
/// others through :has(). Where that is not supported they are not shown, and every run is.
fn filters(runs: &[Run], branches: &[&str]) -> (String, String) {
    let radio = |group: &str, id: &str, name: &str, n: usize, on: bool| {
        format!(
            r#"<label><input type="radio" name="{group}" id="{id}"{}><span>{name} ({n})</span></label>"#,
            if on { " checked" } else { "" }
        )
    };
    let passed = runs.iter().filter(|r| r.passed()).count();
    let mut html = format!(
        "<fieldset><legend>Result</legend>{}{}{}</fieldset>",
        radio("result", "r-all", "All", runs.len(), true),
        radio("result", "r-pass", "Passed", passed, false),
        radio("result", "r-fail", "Failed", runs.len() - passed, false),
    );
    let mut css = String::from(
        "\nbody:has(#r-pass:checked) #runs tbody tr:has(.result.fail), body:has(#r-fail:checked) #runs tbody tr:has(.result.pass) { display: none; }",
    );
    if branches.len() > 1 {
        html += &format!("<fieldset><legend>Branch</legend>{}", radio("branch", "b-all", "All", runs.len(), true));
        for (i, b) in branches.iter().enumerate() {
            let n = runs.iter().filter(|r| r.branch().unwrap_or("") == *b).count();
            let name = if b.is_empty() { "not recorded".into() } else { esc(b) };
            html += &radio("branch", &format!("b-{i}"), &name, n, false);
            css += &format!("\nbody:has(#b-{i}:checked) #runs tbody tr:not(:has(.branch-{i})) {{ display: none; }}");
        }
        html += "</fieldset>";
    }
    (format!(r#"<form class="filters" aria-label="Filter the runs">{html}</form>"#), css + "\n")
}

fn row(site: &Site, run: &Run, branches: &[&str]) -> String {
    let id = esc(&run.id);
    let cell = |name: &str, value: String| format!(r#"<td role="cell" class="num" data-name="{name}">{value}</td>"#);
    let mut cells = format!(
        r#"<td role="cell" class="pic"><a href="runs/{id}/index.html" tabindex="-1" aria-hidden="true">{}</a></td><th role="rowheader" scope="row"><a href="runs/{id}/index.html">{id}</a><span class="when">{}</span></th><td role="cell" class="res">{}</td><td role="cell" data-name="commit">{}</td>"#,
        cover(site, run, ""),
        date(run.text(&["date"])),
        result(run.passed()),
        commit_link(run, &site.repo),
    );
    if branches.len() > 1 {
        let i = branches.iter().position(|b| *b == run.branch().unwrap_or("")).unwrap_or(0);
        cells += &format!(r#"<td role="cell" data-name="branch" class="branch-{i}">{}</td>"#, run.branch().map_or(DASH.into(), esc));
    }
    cells += &cell("tests", run.test_counts().map_or(DASH.into(), |(ok, all)| format!("{ok} of {all}")));
    for (name, unit, path) in COLUMNS {
        cells += &cell(name, unit.show_or_dash(run.num(path)));
    }
    format!(r#"<tr data-run="{id}">{cells}</tr>"#)
}

pub fn page(site: &Site) -> String {
    let runs = site.runs;
    let title = format!("{} CI - build history", product_name());
    let head = r#"<h1 id="history">Build history</h1>"#;
    if runs.is_empty() {
        let body = format!(
            r#"{head}<p>No CI runs published yet.</p><h2 id="trends">Trends</h2><div class="charts">{}</div><h2 id="all-runs">All runs</h2><table id="runs"></table>"#,
            trends(runs)
        );
        return shell(&title, "", &body, "", "history.html");
    }
    let branches = branches(runs);
    let only = match branches.as_slice() {
        [b] if !b.is_empty() => format!(", all from the branch {}", esc(b)),
        _ => String::new(),
    };
    let (filters, css) = filters(runs, &branches);
    let mut headers = String::from(
        r#"<td role="cell"></td><th role="columnheader" scope="col">run</th><th role="columnheader" scope="col">result</th><th role="columnheader" scope="col">commit</th>"#,
    );
    if branches.len() > 1 {
        headers += r#"<th role="columnheader" scope="col">branch</th>"#;
    }
    for name in ["tests"].into_iter().chain(COLUMNS.iter().map(|c| c.0)) {
        headers += &format!(r#"<th role="columnheader" scope="col" class="num">{name}</th>"#);
    }
    let body = format!(
        r##"{head}<p>{}{only}. A dash is a value that run did not record: older runs recorded less, and a run that failed early never got there.</p>
<nav class="sections" aria-label="Sections of this page"><a href="#history">Totals</a><a href="#results">Results</a><a href="#trends">Trends</a><a href="#all-runs">All runs</a></nav>
{}
<section aria-labelledby="results"><h2 id="results">Results over time</h2><p>One mark per run, oldest first. A low mark is a run that passed, a tall one a run that failed.</p>{}</section>
<section aria-labelledby="trends"><h2 id="trends">Trends across runs</h2><p>One point per run, oldest on the left; a cross in a ring is a run that failed. Each point leads to its run. The numbers of most of them are in the table below.</p><div class="charts">{}</div></section>
<section aria-labelledby="all-runs"><h2 id="all-runs">All runs</h2><p>Newest first. boot: live image until it is ready. root ready: the installed disk, since it was unlocked. desktop, page: the same disk in the desktop smoke test, since its kernel started.</p>{filters}<div class="scroll"><table id="runs" role="table"><thead role="rowgroup"><tr role="row">{headers}</tr></thead><tbody role="rowgroup">{}</tbody></table></div></section>"##,
        count(runs.len(), "published run", "published runs"),
        totals(runs),
        strip(runs),
        trends(runs),
        runs.iter().map(|r| row(site, r, &branches)).collect::<String>()
    );
    shell(&title, &css, &body, "", "history.html")
}
