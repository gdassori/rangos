//! The tests of a run: the ones that failed, open; the slowest; the ones that passed, folded by
//! the part of the system they test.

use crate::charts::{bar, bar_list};
use crate::run::{Run, Test};
use crate::text::{count, esc, mark, Unit};

/// The parts of the system, in the order of the page, each with the beginnings of the names of
/// its tests. The longest beginning wins; a test none of them fits is under OTHER.
const AREAS: &[(&str, &[&str])] = &[
    ("Boot, disks and recovery", &[
        "os-data-init", "esp", "boot", "kernel-upgrade", "secure-boot", "data-disk", "disk-full", "backup", "recovery",
        "usb", "hw-boot", "vm-session",
    ]),
    ("Installer", &["installer", "installed"]),
    ("Packages and updates", &["ao", "apk", "alpine-keys", "repo", "update", "cnf", "mise", "gen-commands"]),
    ("System services", &[
        "services", "sockets", "power", "clock", "timezone", "netstate", "apply", "diff", "priv", "ownership", "sandbox",
        "boxes", "telemetry",
    ]),
    ("Console, login and sessions", &[
        "console", "login", "keyboard", "tmux", "screen", "greetd", "session",
    ]),
    ("Views, launcher and desktop", &[
        "vw", "view", "launcher", "desk", "desktop", "theme", "keybindings", "wallpaper", "session-sway", "showcase",
        "smoke",
    ]),
    ("Agent, vault and remote", &["agent", "vault", "remote"]),
    ("Images, releases and keys", &[
        "variant", "variants", "sbom", "reproducible", "firmware", "version", "release", "test-release", "boot-image",
        "verify-root", "secdb", "key-rotation", "os-verify",
    ]),
    ("Test tools and the repository", &[
        "ci", "film", "matrix", "perf", "qemu", "guest-command", "boot-time-test", "boot-times-test", "test-privacy", "privacy",
        "site",
    ]),
];
const OTHER: &str = "Other tests";

/// The command without what follows its first `&&`, for where the whole does not fit.
fn short(cmd: &str) -> &str {
    cmd.split(" && ").next().unwrap_or(cmd).trim()
}

/// The part of the system a test is of.
pub fn area(cmd: &str) -> &'static str {
    let path = short(cmd).split_whitespace().find(|w| w.contains('/')).unwrap_or(cmd);
    if path.starts_with("site/") {
        return AREAS[AREAS.len() - 1].0;
    }
    let name = path.rsplit('/').next().unwrap_or(path).split('.').next().unwrap_or("");
    let fits = |start: &str| name.strip_prefix(start).is_some_and(|rest| rest.is_empty() || rest.starts_with(['-', '_']));
    AREAS
        .iter()
        .flat_map(|(area, starts)| starts.iter().filter(|s| fits(s)).map(move |s| (s.len(), *area)))
        .max_by_key(|(len, _)| *len)
        .map_or(OTHER, |(_, area)| area)
}

/// The tests that failed, in the order of the list, then the others, slowest first.
pub fn ordered(tests: &[Test]) -> (Vec<&Test>, Vec<&Test>) {
    let (mut passed, failed): (Vec<&Test>, Vec<&Test>) = tests.iter().partition(|t| t.passed);
    passed.sort_by(|a, b| b.seconds.unwrap_or(-1.0).total_cmp(&a.seconds.unwrap_or(-1.0)));
    (failed, passed)
}

/// What a failed test says of its checks.
pub fn verdict(t: &Test) -> String {
    match (t.ok.unwrap_or(0.0), t.fail.unwrap_or(0.0)) {
        (0.0, 0.0) => "no check was counted".into(),
        (_, 0.0) => "no check failed, and yet the test did".into(),
        (ok, fail) => format!("{fail:.0} of {:.0} checks failed", ok + fail),
    }
}

fn table(tests: &[&Test], longest: f64, caption: &str) -> String {
    let row = |t: &&Test| {
        format!(
            r#"<tr id="test-{}"><th scope="row"><code>{}</code></th><td class="num">{}</td><td class="barcell" aria-hidden="true">{}</td><td class="num">{}</td><td class="num{}">{}</td></tr>"#,
            t.index,
            esc(&t.cmd),
            Unit::Duration.show_or_dash(t.seconds),
            bar(t.seconds.unwrap_or(0.0), longest, if t.passed { "" } else { " bad" }),
            Unit::Count.show_or_dash(t.ok),
            if t.fail.unwrap_or(0.0) > 0.0 { " fail" } else { "" },
            Unit::Count.show_or_dash(t.fail),
        )
    };
    format!(
        r#"<table class="tests"><caption class="sr">{caption}</caption><thead><tr><th scope="col">test</th><th scope="col" class="num">duration</th><td></td><th scope="col" class="num">ok</th><th scope="col" class="num">FAIL</th></tr></thead><tbody>{}</tbody></table>"#,
        tests.iter().map(row).collect::<String>()
    )
}

pub fn section(run: &Run) -> String {
    let head = r#"<section aria-labelledby="tests"><h2 id="tests">Tests</h2>"#;
    let tests = run.tests();
    if tests.is_empty() {
        return format!(r#"{head}<p class="muted">This run recorded no table of tests.</p></section>"#);
    }
    let (failed, passed) = ordered(&tests);
    let longest = tests.iter().filter_map(|t| t.seconds).fold(0.0, f64::max);
    let checks: f64 = tests.iter().filter_map(|t| t.ok).sum();
    let mut out = format!(
        "{head}<p>{} passed, {} failed, with {checks:.0} checks that were ok. A test is one line of <code>test/ci.list</code> or of a file of <code>test/ci.d</code>; \
         its last two numbers count the <code>ok</code> and <code>FAIL</code> lines it printed for its own checks. All duration bars have one scale.</p>",
        passed.len(),
        failed.len(),
    );
    if !failed.is_empty() {
        out += &format!(
            r#"<div class="failed"><h3>{}{}</h3>{}</div>"#,
            mark(false),
            count(failed.len(), "test failed", "tests failed"),
            table(&failed, longest, "Tests that failed")
        );
    }
    let mut slowest: Vec<&Test> = tests.iter().filter(|t| t.seconds.is_some_and(|s| s > 0.0)).collect();
    slowest.sort_by(|a, b| b.seconds.unwrap_or(0.0).total_cmp(&a.seconds.unwrap_or(0.0)));
    slowest.truncate(10);
    if slowest.len() > 1 {
        let bars: Vec<_> = slowest
            .iter()
            .map(|t| {
                let name = format!("<code>{}</code>{}", esc(short(&t.cmd)), if t.passed { "" } else { " (failed)" });
                (name, t.seconds.unwrap_or(0.0), if t.passed { "" } else { " bad" })
            })
            .collect();
        let total: f64 = tests.iter().filter_map(|t| t.seconds).sum();
        let share = 100.0 * slowest.iter().filter_map(|t| t.seconds).sum::<f64>() / total;
        out += &format!(
            r#"<h3 id="slowest">The slowest {}</h3><p class="muted">{share:.0}% of the time of all tests together ({}).</p>{}"#,
            slowest.len(),
            Unit::Duration.show(total),
            bar_list(&bars, Unit::Duration)
        );
    }
    if !passed.is_empty() {
        out += "<h3>Tests that passed, by what they test</h3>";
    }
    for name in AREAS.iter().map(|(name, _)| *name).chain([OTHER]) {
        let of_area: Vec<&Test> = passed.iter().copied().filter(|t| area(&t.cmd) == name).collect();
        if of_area.is_empty() {
            continue;
        }
        let sum = |f: fn(&Test) -> Option<f64>| of_area.iter().filter_map(|t| f(t)).sum::<f64>();
        out += &format!(
            r#"<details class="fold"><summary><span class="name">{}{name}</span> <span class="muted">{} passed, {:.0} checks, {}</span></summary>{}</details>"#,
            mark(true),
            of_area.len(),
            sum(|t| t.ok),
            Unit::Duration.show(sum(|t| t.seconds)),
            table(&of_area, longest, name)
        );
    }
    out + "</section>"
}
