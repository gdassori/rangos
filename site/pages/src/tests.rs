use crate::charts::{axis, trend, Axis, Point, Trend};
use crate::page::{index_page, run_page};
use crate::testkit::*;
use crate::text::{date, esc, general, unesc, Unit};
use crate::{ansi, check, film, history, tests_section, thumb, timings, FILM_RUNS, MAX_RUNS};
use std::fs;

const FAILED: &str = r#"{"pass": false, "commit": "0123456789abcdef", "date": "2026-12-25T10:32:13Z",
  "workflow_run_url": "https://example.org/run/7",
  "reason": "part 8 handed on no report; failed in test/ci.list: test/b.sh, test/<c>.sh",
  "steps": {"desktop": "ok", "browser": "fail"},
  "ci": {"branch": "main", "job_seconds": 125, "tests": [
    {"cmd": "test/a.sh", "result": "pass", "seconds": 3, "ok": 5, "fail": 0},
    {"cmd": "test/b.sh", "result": "fail", "seconds": 60, "ok": 43, "fail": 5},
    {"cmd": "test/<c>.sh", "result": "fail", "seconds": 0, "ok": 0, "fail": 0},
    {"cmd": "test/installer.sh", "result": "pass", "seconds": 30, "ok": 9, "fail": 0}]}}"#;

/// The page between two marks.
fn between<'a>(page: &'a str, from: &str, to: &str) -> &'a str {
    let start = page.find(from).unwrap_or_else(|| panic!("no {from}"));
    &page[start..start + page[start..].find(to).unwrap_or_else(|| panic!("no {to} after {from}"))]
}

#[test]
fn a_failed_run_says_why_at_the_top_and_links_to_the_failed_tests() {
    let page = with_runs(&[("7", FAILED)], |site| run_page(site, 0));
    let summary = between(&page, r#"<div class="summary bad">"#, r#"<nav class="sections""#);
    assert!(summary.contains("Run 7 failed</h1>"), "{summary}");
    assert!(summary.contains("2 of 4 passed") && summary.contains("2&nbsp;min&nbsp;05&nbsp;s"));
    assert!(summary.contains("2026-12-25 10:32&nbsp;UTC") && summary.contains("https://example.org/o/r/commit/0123456789abcdef"));
    assert!(summary.contains("<p>part 8 handed on no report</p>"), "the list of tests is not said twice: {summary}");
    assert!(summary.contains("2 of 4 tests failed"));
    assert!(summary.contains(r##"<a href="#test-1"><code>test/b.sh</code></a> <span class="muted">5 of 48 checks failed"##));
    assert!(summary.contains(r##"<a href="#test-2"><code>test/&lt;c&gt;.sh</code></a> <span class="muted">no check was counted"##));
    assert!(summary.contains("desktop smoke test</a>: <code>browser</code>"));
    assert!(page.contains(r#"<tr id="test-1">"#) && page.contains(r#"<tr id="test-2">"#));
    assert!(with_runs(&[("7", FAILED)], index_page).contains("run 7 failed</h1>"));
    // A run that failed and does not say why, and one that passed.
    let silent = with_runs(&[("7", r#"{"pass": false}"#)], |site| run_page(site, 0));
    assert!(silent.contains("The run recorded no reason"));
    let passed = with_runs(&[("7", r#"{"pass": true}"#)], |site| run_page(site, 0));
    assert!(passed.contains("Run 7 passed</h1>") && !passed.contains("Why it failed"));
}

#[test]
fn failed_tests_come_first_then_the_slowest() {
    let tests = one(FAILED).tests();
    let (failed, passed) = tests_section::ordered(&tests);
    let names = |list: Vec<&crate::run::Test>| list.iter().map(|t| t.cmd.clone()).collect::<Vec<_>>();
    assert_eq!(names(failed), ["test/b.sh", "test/<c>.sh"]);
    assert_eq!(names(passed), ["test/installer.sh", "test/a.sh"]);
    let html = tests_section::section(&one(FAILED));
    let at = |what: &str| html.find(what).unwrap_or_else(|| panic!("no {what}"));
    assert!(at("2 tests failed") < at("The slowest 3") && at("The slowest 3") < at("<details"));
    assert!(at("test-1") < at("test-0") && !between(&html, "2 tests failed", "The slowest").contains("<details"));
}

#[test]
fn tests_are_grouped_by_what_they_test() {
    for (cmd, area) in [
        ("test/installer-views.sh", "Installer"),
        ("python3 test/apk-repo-test.py", "Packages and updates"),
        ("test/session-sway.sh", "Views, launcher and desktop"),
        ("test/session.sh", "Console, login and sessions"),
        ("test/boot-image.sh", "Images, releases and keys"),
        ("test/boot-medium.sh", "Boot, disks and recovery"),
        ("site/test.py", "Test tools and the repository"),
        ("scripts/privacy-check && echo \"ok   - a/b\"", "Test tools and the repository"),
        ("test/aorta.sh", "Other tests"),
        ("", "Other tests"),
    ] {
        assert_eq!(tests_section::area(cmd), area, "{cmd}");
    }
}

#[test]
fn an_axis_starts_at_zero_unless_it_says_otherwise() {
    assert_eq!(axis(2.2, 3.1, false), Axis { low: 0.0, high: 4.0, step: 1.0 });
    assert_eq!(axis(10.5, 11.9, false).low, 0.0);
    assert_eq!(axis(3.0, 23.0, true).low, 0.0, "values that differ much are shown from zero");
    assert_eq!(axis(0.0, 0.0, false), Axis { low: 0.0, high: 1.0, step: 0.5 });
    let close = axis(22.85, 23.15, true);
    assert!(close.low > 20.0 && close.low <= 22.85 && close.high >= 23.15, "{close:?}");
    assert!(close.high - close.low >= 0.05 * 23.15, "a change of 1% does not fill the chart: {close:?}");
    let same = axis(28.4, 28.4, true);
    assert!(same.low < 28.4 && same.high > 28.4, "{same:?}");
    for (min, max) in [(0.001, 0.0011), (1e-9, 1e9), (999.9, 1000.1), (7.0, 7.0), (5e11, 5.1e11)] {
        for close in [false, true] {
            let a = axis(min, max, close);
            assert!(a.low <= min && a.high >= max * (1.0 - 1e-6) && a.ticks().len() < 12, "{min} {max} {a:?}");
        }
    }
}

fn chart(values: &[Option<f64>], close: bool) -> String {
    let points: Vec<Point> = values
        .iter()
        .enumerate()
        .map(|(i, v)| Point { value: *v, passed: i != 1, href: format!("runs/{i}/index.html"), label: format!("run {i}") })
        .collect();
    trend(&Trend { title: "A <trend>", unit: "s", digits: 1, close, points: &points, from: "2026-12-25", to: "2026-12-26" })
}

#[test]
fn a_trend_shows_one_point_gaps_and_equal_values() {
    let none = chart(&[None, None], false);
    assert!(none.contains("No run has recorded this yet") && !none.contains("<svg"));
    let single = chart(&[Some(3.0)], false);
    assert!(single.contains("the same in 1 run") && single.contains(r#"class="pt last""#) && !single.contains("NaN"));
    let gap = chart(&[Some(1.0), Some(2.0), None, Some(3.0), Some(2.5)], false);
    let line = between(&gap, r#"<path class="ln" d=""#, r#""/>"#);
    assert_eq!((line.matches('M').count(), line.matches('L').count()), (2, 2), "a gap breaks the line: {line}");
    assert!(gap.contains("1.0&nbsp;s to 3.0&nbsp;s over 4 runs") && gap.contains("<strong>2.5&nbsp;s</strong>"));
    assert!(gap.contains(r#"<a href="runs/1/index.html" tabindex="-1"><title>run 1: 2.0&nbsp;s (failed)</title>"#));
    assert_eq!(gap.matches("pt bad").count(), 1);
    assert!(gap.contains("A &lt;trend&gt;"));
    let equal = chart(&[Some(28.4), Some(28.4), Some(28.4)], true);
    assert!(equal.contains("the same in 3 runs") && equal.contains("not at zero") && !equal.contains("NaN"));
    assert!(!chart(&[Some(28.4), Some(28.5)], false).contains("not at zero"));
}

#[test]
fn nothing_a_run_lacks_or_has_wrong_stops_its_page() {
    let wrong = r#"{"pass": "yes", "commit": 5, "date": ["x"], "reason": {"a": 1}, "images": ["a.png"], "steps": 3,
      "timings_s": {"root_ready": "soon"}, "guest_uptime_s": {"sway": -1, "page": null}, "workflow_run_url": "javascript:alert(1)",
      "view_window": "<b>", "film": {"items": [1, {"start": "x"}], "format": []},
      "ci": {"branch": 7, "job_seconds": true, "boot_s": 1e999, "sizes": {"uki": "big", "iso": -3},
             "tests": [3, {}, {"cmd": ["x"], "seconds": "long", "ok": -2, "fail": null}], "steps_s": [["a"], [1, 2], ["b", "x"], "c"]}}"#;
    for json in ["{}", "[]", "null", "", "{\"pass\": tru", wrong, r#"{"ci": []}"#, r#"{"ci": {"tests": {}, "steps_s": {}, "sizes": []}}"#] {
        let pages = with_runs(&[("9", json), ("8", "{}")], |site| [run_page(site, 0), index_page(site), history::page(site)]);
        for page in &pages {
            assert!(page.ends_with("</html>\n") && !page.contains("NaN") && !page.contains("inf"), "{json}");
            assert!(!page.contains("javascript:") && !page.contains("<b>"), "{json}");
        }
        for id in ["run", "tests", "showcase", "desktop", "build", "timings", "screenshots", "numbers"] {
            assert!(pages[0].contains(&format!(r#"id="{id}""#)), "{id} of {json}");
        }
        assert!(pages[0].contains("not recorded by this run"), "{json}");
    }
    let page = with_runs(&[("9", "{\"pass\": tru")], |site| run_page(site, 0));
    assert!(page.contains("The run.json of this run could not be read"));
    let empty = with_runs(&[], |site| [index_page(site), history::page(site)]);
    assert!(empty[0].contains("No CI runs published yet") && empty[1].contains(r#"id="runs""#));
}

#[test]
fn what_a_run_says_is_escaped() {
    let evil = r#"<script>alert("1")</script>'&"#;
    let quoted = crate::json::quote(evil);
    let json = format!(
        r#"{{"pass": false, "commit": {quoted}, "date": {quoted}, "reason": {quoted}, "steps": {{{quoted}: "fail"}},
        "guest_uptime_s": {{{quoted}: 3}}, "images": {{{quoted}: {{"caption": {quoted}, "view": "x"}}}}, "workflow_run_url": "https://x/\"><script>",
        "film": {{"error": {quoted}}}, "ci": {{"branch": {quoted}, "sizes": {{{quoted}: 5}}, "steps_s": [[{quoted}, 4]],
        "tests": [{{"cmd": {quoted}, "result": "fail", "seconds": 9}}, {{"cmd": {quoted}, "result": "pass", "seconds": 9}}]}}}}"#
    );
    let site = TestSite::new();
    let dir = site.run("9", &json);
    site.run("8", r#"{"ci": {"branch": "main"}}"#);
    let capture = format!(r#"{{"id": {quoted}, "title": {quoted}, "command": {quoted}, "note": {quoted}, "keys": [{quoted}], "file": "a""#);
    let index = format!(r#"{{"captures": [{capture}, "kind": "screen"}}, {capture}, "kind": "text"}}, {capture}, "kind": "picture"}}]}}"#);
    fs::write(dir.join("showcase/index.json"), index).unwrap();
    fs::write(dir.join("showcase/a"), evil).unwrap();
    site.build();
    for page in ["index.html", "history.html", "runs/9/index.html"] {
        let html = site.page(page);
        assert!(!html.contains("<script") && html.contains(&esc(evil)), "{page}");
    }
}

#[test]
fn a_filter_of_branches_only_where_there_are_several() {
    let run = |branch: &str| format!(r#"{{"pass": true, "ci": {{"branch": "{branch}"}}}}"#);
    let (main, task) = (run("main"), run("task/x"));
    let page = with_runs(&[("2", &main), ("1", &main)], history::page);
    assert!(page.contains("all from the branch main") && !page.contains("<legend>Branch") && page.contains("<legend>Result"));
    let page = with_runs(&[("3", "{}"), ("2", &task), ("1", &main)], history::page);
    assert!(page.contains("<legend>Branch") && page.contains("task/x (1)") && page.contains("not recorded (1)"));
    assert!(page.contains("#b-1:checked") && page.contains(r#"class="branch-1">task/x"#));
}

#[test]
fn changes_are_against_the_last_run_before_that_passed_on_main() {
    let run = |pass: bool, branch: &str, boot: f64| format!(r#"{{"pass": {pass}, "ci": {{"branch": "{branch}", "boot_s": {boot}}}}}"#);
    let runs = [run(true, "task/x", 2.5), run(false, "main", 9.0), run(true, "task/y", 8.0), run(true, "main", 3.0), run(true, "main", 1.0)];
    let listed: Vec<(&str, &str)> = ["5", "4", "3", "2", "1"].into_iter().zip(runs.iter().map(String::as_str)).collect();
    let page = with_runs(&listed, |site| run_page(site, 0));
    assert!(page.contains(r#"<a href="../../runs/2/index.html">run 2</a>"#) && page.contains("0.5&nbsp;s faster"));
    let oldest = with_runs(&listed, |site| run_page(site, 4));
    assert!(oldest.contains("there is nothing to compare with") && !oldest.contains(r#"<dd class="change">"#));
}

#[test]
fn values_and_changes_in_words() {
    assert_eq!(Unit::Duration.show(1284.0), "21&nbsp;min&nbsp;24&nbsp;s");
    assert_eq!(Unit::Duration.show(59.6), "1&nbsp;min&nbsp;00&nbsp;s");
    assert_eq!(Unit::Seconds.change(3.04, 3.0), "no change");
    assert_eq!(Unit::Seconds.change(3.0, 2.4), "&#9650; 0.6&nbsp;s slower");
    assert_eq!(Unit::Bytes.change(24_277_504.0, 24_188_416.0), "&#9650; 0.08&nbsp;MiB larger");
    assert_eq!(Unit::Count.change(3.0, 5.0), "&#9660; 2 fewer");
    assert_eq!(date(Some("2026-12-25T10:32:13Z")), "2026-12-25 10:32&nbsp;UTC");
    assert_eq!(date(Some("<yesterday>")), "&lt;yesterday&gt;");
    let g = [(0.0, "0"), (4.0, "4"), (9.5, "9.5"), (7.933, "7.933"), (101.26749, "101.267"), (1234567.0, "1.23457e+06"), (0.00001, "1e-05"), (0.5, "0.5")];
    for (v, text) in g {
        assert_eq!(general(v), text);
    }
    assert_eq!(history::median(vec![3.0, 1.0, 2.0]), Some(2.0));
    assert_eq!(history::median(vec![4.0, 1.0]), Some(2.5));
    assert_eq!(history::median(vec![]), None);
}

#[test]
fn steps_are_stacked_by_part_and_kind() {
    let steps = |list: &[(&str, f64)]| list.iter().map(|(n, s)| (n.to_string(), Some(*s))).collect::<Vec<_>>();
    let parts = timings::by_part(&steps(&[
        ("build: setup", 5.0),
        ("build: build.sh all, every variant", 100.0),
        ("build: boot test", 7.0),
        ("part 1: unpack the images", 2.0),
        ("part 1: film tooling", 1.0),
        ("part 1: task tests (test/ci.list)", 40.0),
        ("part 1: recording of the film", 9.0),
        ("part 1: something new", 3.0),
    ]));
    assert_eq!(parts.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["build", "part 1"]);
    assert_eq!(parts[0].values, [5.0, 100.0, 7.0, 0.0, 0.0]);
    assert_eq!(parts[1].values, [3.0, 0.0, 40.0, 9.0, 3.0]);
    assert_eq!(timings::by_part(&steps(&[("boot test", 4.0)]))[0].name, "the job");
}

#[test]
fn a_terminal_screen_keeps_its_colours_and_loses_its_other_sequences() {
    let html = ansi::to_html("\x1b[1;31mred <b>\x1b[0m plain\x1b[?25l\x1b]0;title\x07\x1b[38;5;196mx\x1b[48;2;1;2;300my\x1b[m\r\n\n  ");
    assert_eq!(
        html,
        "<span class=\"b f1\">red &lt;b&gt;</span> plain<span style=\"color:#ff0000\">x</span>\
         <span style=\"color:#ff0000;background:#0102ff\">y</span>"
    );
    assert_eq!(ansi::strip("a\x1b[7mb\x1b(c\x1b[\u{e9}\x1b"), "ab(c\u{e9}");
    for odd in ["\x1b", "\x1b[", "\x1b[38;5m", "\x1b]", "\x1b[99999999999m\u{1f600}"] {
        ansi::to_html(odd);
    }
}

#[test]
fn a_thumbnail_is_small_right_and_made_once() {
    let site = TestSite::new();
    let dir = site.run("5", r#"{"images": {"a.png": {"caption": "x"}, "b.png": null, "../c.png": {"caption": "y"}}}"#);
    let picture = png(1280, 720, screen);
    fs::write(dir.join("a.png"), &picture).unwrap();
    let first = thumbs(&site, "5");
    assert_eq!((first.made, first.kept, first.sizes.get("a.png")), (1, 0, Some(&(480, 270))));
    assert_eq!(first.sizes.len(), 1);
    let path = dir.join("thumb/a.png");
    let made = fs::read(&path).unwrap();
    assert!(made.len() < picture.len() && made.len() <= thumb::MAX_BYTES);
    let second = thumbs(&site, "5");
    assert_eq!((second.made, second.kept), (0, 1));
    // One that is damaged, or was made of another picture, is made again, and comes out the same.
    fs::write(&path, &made[..made.len() / 2]).unwrap();
    assert_eq!(thumbs(&site, "5").made, 1);
    assert_eq!(fs::read(&path).unwrap(), made);
    fs::write(dir.join("a.png"), png(1280, 720, |x, y| screen(y, x))).unwrap();
    assert_eq!(thumbs(&site, "5").made, 1);
    assert_ne!(fs::read(&path).unwrap(), made);
}

#[test]
fn a_picture_is_averaged_over_its_area() {
    // Columns of black and white, one pixel wide each: grey, wherever they fall.
    let small = thumb::shrink(&png(960, 960, |x, _| [if x % 2 == 0 { 0 } else { 255 }; 3])).unwrap();
    assert_eq!((small.width, small.height), (480, 480));
    assert!(small.pixels.iter().all(|p| p.iter().all(|v| (127..=128).contains(v))));
    let even = thumb::shrink(&png(1277, 797, |_, _| [9, 120, 250])).unwrap();
    assert_eq!((even.width, even.height), (480, 300));
    assert!(even.pixels.iter().all(|p| *p == [9, 120, 250]));
    assert_eq!(thumb::shrink(&png(5000, 1, |_, _| [1, 2, 3])).unwrap().height, 1);
    let (palette, places) = thumb::reduce(&[[0, 0, 0], [255, 255, 255], [0, 0, 0], [250, 255, 255]], 2);
    assert_eq!((palette.len(), places[0] == places[2], places[1] == places[3]), (2, true, true));
}

#[test]
fn a_picture_that_cannot_be_read_is_shown_itself() {
    let site = TestSite::new();
    let names = ["cut.png", "huge.png", "wide.png", "empty.png", "text.png", "missing.png"];
    let images: Vec<String> = names.iter().map(|n| format!(r#""{n}": {{"caption": "c"}}"#)).collect();
    let dir = site.run("5", &format!(r#"{{"images": {{{}}}}}"#, images.join(",")));
    let whole = png(1280, 720, screen);
    fs::write(dir.join("cut.png"), &whole[..whole.len() / 2]).unwrap();
    // The size in the header alone must not make it take memory.
    fs::write(dir.join("huge.png"), hollow(1_000_000, 1_000_000)).unwrap();
    fs::write(dir.join("wide.png"), hollow(0x7fff_ffff, 1)).unwrap();
    fs::write(dir.join("empty.png"), "").unwrap();
    fs::write(dir.join("text.png"), "no picture").unwrap();
    assert!(thumb::shrink(&hollow(1_000_000, 1_000_000)).is_err());
    assert!(thumb::shrink(&hollow(1280, 720)).is_err());
    site.build();
    let page = site.page("runs/5/index.html");
    for name in names {
        assert!(page.contains(&format!(r#"href="{name}" title="Open the full picture"><img src="{name}""#)), "{name}");
    }
    assert!(!dir.join("thumb").exists());
}

#[test]
fn old_runs_and_old_films_are_deleted() {
    let site = TestSite::new();
    for id in 1..=MAX_RUNS + 2 {
        let dir = site.run(&id.to_string(), r#"{"film": {"format": 2, "items": []}}"#);
        fs::write(dir.join("film.mp4"), "film").unwrap();
        fs::write(dir.join("film-poster.png"), "poster").unwrap();
    }
    site.build();
    let has = |id: usize, file: &str| site.root.join(format!("runs/{id}/{file}")).exists();
    assert!(!has(1, "") && !has(2, "") && has(3, "index.html") && has(MAX_RUNS + 2, "index.html"));
    let last = MAX_RUNS + 2;
    assert!(has(last - FILM_RUNS + 1, "film.mp4") && !has(last - FILM_RUNS, "film.mp4") && !has(last - FILM_RUNS, "film-poster.png"));
    assert!(site.page(&format!("runs/{}/index.html", last - FILM_RUNS)).contains("no longer kept"));
    let history = site.page("history.html");
    assert_eq!(history.matches("<tr data-run=").count(), MAX_RUNS);
    assert!(history.find(&format!(r#"<tr data-run="{last}">"#)) < history.find(r#"<tr data-run="9">"#), "by number, not by name");
}

#[test]
fn a_second_build_changes_nothing() {
    let site = TestSite::new();
    for id in ["1", "2"] {
        fs::write(site.run(id, FAILED).join("x"), "").unwrap();
    }
    site.build();
    let pages = ["index.html", "history.html", "runs/1/index.html", "runs/2/index.html"].map(|p| site.page(p));
    site.build();
    assert_eq!(pages, ["index.html", "history.html", "runs/1/index.html", "runs/2/index.html"].map(|p| site.page(p)));
}

#[test]
fn only_numbers_of_a_sensible_size_and_changes_as_they_are_shown() {
    assert_eq!(one(r#"{"a": 1.5e308}"#).num(&["a"]), None);
    assert_eq!(one(r#"{"a": -3.5}"#).num(&["a"]), Some(-3.5));
    assert_eq!(Unit::Seconds.show(2.25), Unit::Seconds.show(2.2));
    assert_eq!(Unit::Seconds.change(2.25, 2.2), "no change");
    assert_eq!(Unit::Seconds.change(8.25, 0.0), "&#9650; 8.2&nbsp;s slower");
}

#[test]
fn a_run_without_a_date_keeps_the_strip_of_results_whole() {
    let page = with_runs(&[("7", "{}")], history::page);
    assert!(page.contains(r#"title="run 7, no date: failed""#), "{page}");
}

#[test]
fn a_picture_with_a_name_that_is_no_file_of_the_run_is_left_out() {
    let names = ["javascript:alert(1)", "//evil.example/x.png", "../a.png", "A.png", ".png", "-a.png", "01-desktop.png"];
    let images = names.map(|n| format!(r#""{n}": {{"caption": "c"}}"#)).join(",");
    let run = one(&format!(r#"{{"images": {{{images}}}}}"#));
    assert_eq!(run.shots().iter().map(|s| s.name).collect::<Vec<_>>(), ["01-desktop.png"]);
}

#[cfg(unix)]
#[test]
fn a_thumbnail_is_never_written_through_a_link_and_an_old_one_goes() {
    use std::os::unix::fs::symlink;
    let site = TestSite::new();
    let dir = site.run("7", r#"{"images": {"a.png": {"caption": "c"}}}"#);
    fs::write(dir.join("a.png"), png(900, 600, screen)).unwrap();
    let outside = site.root.join("outside");
    fs::write(&outside, "mine").unwrap();
    fs::create_dir(dir.join("thumb")).unwrap();
    symlink(&outside, dir.join("thumb/a.png")).unwrap();
    assert_eq!(thumbs(&site, "7").made, 1);
    assert_eq!(fs::read_to_string(&outside).unwrap(), "mine");
    assert!(!dir.join("thumb/a.png").is_symlink());
    // The picture breaks: what was made of it goes.
    fs::write(dir.join("a.png"), "no picture").unwrap();
    assert!(thumbs(&site, "7").sizes.is_empty() && !dir.join("thumb/a.png").exists());
    // The whole directory is a link.
    fs::write(dir.join("a.png"), png(900, 600, screen)).unwrap();
    fs::remove_dir(dir.join("thumb")).unwrap();
    fs::create_dir(site.root.join("elsewhere")).unwrap();
    symlink(site.root.join("elsewhere"), dir.join("thumb")).unwrap();
    assert!(thumbs(&site, "7").sizes.is_empty());
    assert_eq!(fs::read_dir(site.root.join("elsewhere")).unwrap().count(), 0);
}

#[test]
fn values_that_are_no_numbers_are_null_and_strings_keep_them() {
    let run = one(r#"{"a": NaN, "b": [-Infinity, Infinity, 2], "NaN": "NaN \" Infinity", "c": "\\", "d": NaN, "e": "\\\"NaN"}"#);
    assert_eq!(run.unreadable, None);
    for key in ["a", "d"] {
        assert_eq!(run.dig(&[key]), Some(&crate::json::Value::Null), "{key}");
    }
    assert_eq!(run.dig(&["b"]).and_then(|b| b.as_arr()).map(|b| b.iter().filter_map(crate::run::number).count()), Some(1));
    assert_eq!((run.text(&["NaN"]), run.text(&["c"]), run.text(&["e"])), (Some("NaN \" Infinity"), Some("\\"), Some("\\\"NaN")));
    for bad in [r#"{"a": -NaN}"#, r#"{"a": nan}"#, r#"{"a": "NaN}"#, r#"{"a": 1NaN}"#, r#"{NaN: 1}"#] {
        assert!(one(bad).unreadable.is_some(), "{bad}");
    }
}

#[test]
fn a_thumbnail_is_whole_only_to_its_last_byte() {
    let site = TestSite::new();
    let dir = site.run("5", r#"{"images": {"a.png": {"caption": "c"}}}"#);
    fs::write(dir.join("a.png"), png(900, 40, screen)).unwrap();
    thumbs(&site, "5");
    let good = fs::read(dir.join("thumb/a.png")).unwrap();
    assert_eq!(thumb::whole(&good).map(|(size, _)| size), Ok((480, 21)));
    for at in 0..good.len() {
        let mut bad = good.clone();
        bad[at] ^= 1;
        assert!(thumb::whole(&bad).is_err(), "byte {at} of {} changed", good.len());
        assert!(thumb::whole(&good[..at]).is_err(), "cut at {at} of {}", good.len());
    }
    assert!(thumb::whole(&[&good[..], &good[good.len() - 12..]].concat()).is_err(), "a second end");
    assert!(thumb::whole(&hollow(480, 270)).is_err(), "no picture");
    assert!(thumb::whole(&hollow(0x7fff_ffff, 1)).is_err());
}

#[test]
fn the_tags_of_a_page_are_read_as_a_browser_reads_them() {
    let page = r##"<!DOCTYPE html>a < b<!-- <img src="no"> --><A Href='x?a=1&amp;b' id=one><img alt="1 > 0 <b>" src="t/a.png"/></a>
        <script>if (a < b) { "<img>" }</script><img alt><br/><p class = "x" id="&lt;&amp;lt;">"##;
    let seen: Vec<String> = check::tags(page)
        .iter()
        .map(|t| format!("{} {}", t.name, t.attrs.iter().map(|(k, v)| format!("{k}={v};")).collect::<String>()))
        .collect();
    assert_eq!(seen, [
        "a href=x?a=1&amp;b;id=one;", "img alt=1 > 0 <b>;src=t/a.png;", "/a ", "script ", "/script ", "img alt=;", "br ",
        "p class=x;id=&lt;&amp;lt;;",
    ]);
    for cut in (0..page.len()).filter(|at| page.is_char_boundary(*at)) {
        check::tags(&page[..cut]);
    }
    let text = r#"<a href="x">&lt;'&amp;"#;
    assert_eq!(unesc(&esc(text)), text);
}

#[test]
fn the_limits_are_those_of_the_film_and_of_the_readme() {
    assert!(include_str!("../../film.py").lines().any(|l| l == format!("FILM_RUNS = {FILM_RUNS}")));
    let readme = include_str!("../../../README.md").split_whitespace().collect::<Vec<_>>().join(" ");
    for words in [
        format!("at most the latest {MAX_RUNS} runs"),
        format!("are kept for the latest {FILM_RUNS} runs"),
        format!("at most {} pixels a side, {} KiB", thumb::MAX_SIDE, thumb::MAX_BYTES / 1024),
    ] {
        assert!(readme.contains(&words), "README.md does not say {words:?}");
    }
}

#[test]
fn the_page_says_what_its_film_is() {
    let site = TestSite::new();
    for (id, format) in [("1", 1), ("2", 2)] {
        let dir = site.run(id, &format!(r#"{{"film": {{"format": {format}, "items": []}}}}"#));
        fs::write(dir.join("film.mp4"), "film").unwrap();
    }
    site.build();
    let (tests, in_use) = (site.page("runs/1/index.html"), site.page("runs/2/index.html"));
    assert!(in_use.contains(film::ABOUT) && !in_use.contains("Not in real time"));
    assert!(tests.contains("Not in real time") && !tests.contains(film::ABOUT));
}
