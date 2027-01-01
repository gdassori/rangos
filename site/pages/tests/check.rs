//! The built program on a site made here: what it makes passes `--check`, and each way to break
//! a page is refused. One test goes the way of the publish job, from a report through
//! site/add_run.py to site/check.py, and needs python3.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const RUN_699: &str = r#"{"pass": false, "date": "2026-12-25T10:00:00Z", "images": {"01-desktop.png": {"caption": "of 699"}},
  "ci": {"branch": "main", "tests": [{"cmd": "test/a.sh", "result": "fail", "seconds": 3, "ok": 1, "fail": 2}]}}"#;
const RUN_700: &str = r#"{"pass": true, "date": "2026-12-26T10:00:00Z", "film": {"format": 2, "items": [{"title": "x", "start": 1}]},
  "images": {"01-desktop.png": {"caption": "a whole one"}, "02-browser.png": {"caption": "cut short"}}}"#;
const SHOWCASE: &str = r#"{"captures": [{"id": "help", "file": "help.txt", "kind": "text"},
  {"id": "launcher", "file": "launcher.png", "kind": "picture"}]}"#;

/// A directory of this test, deleted with its value.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }
    fn write(&self, path: &str, data: impl AsRef<[u8]>) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }
    fn read(&self, path: &str) -> Vec<u8> {
        fs::read(self.0.join(path)).unwrap()
    }
    fn page(&self, path: &str) -> String {
        String::from_utf8(self.read(path)).unwrap()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A PNG in three colours; `compressed`: as small as it gets, or as it is.
fn png(w: u32, h: u32, compressed: bool, value: impl FnMut(u32) -> u8) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, w, h);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_compression(if compressed { png::Compression::Balanced } else { png::Compression::NoCompression });
    let data: Vec<u8> = (0..w * h * 3).map(value).collect();
    encoder.write_header().unwrap().write_image_data(&data).unwrap();
    out
}

fn stripes() -> Vec<u8> {
    png(1280, 720, true, |i| ((i % 3840) * (i / 3840) % 251) as u8)
}

fn program(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ci-pages")).args(args).output().unwrap()
}
fn said(out: &Output) -> String {
    format!("{:?} {}{}", out.status.code(), String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}
fn build(site: &Dir) -> String {
    let out = program(&[site.0.to_str().unwrap()]);
    assert!(out.status.success(), "{}", said(&out));
    said(&out)
}
/// The exit code of the check, and what it said on stdout and on stderr.
fn check(site: &Dir, only: Option<&str>) -> (i32, String, String) {
    let root = site.0.to_str().unwrap();
    let out = match only {
        None => program(&["--check", root]),
        Some(id) => program(&["--check", "--only-run", id, root]),
    };
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (out.status.code().unwrap(), text(&out.stdout), text(&out.stderr))
}

/// Three runs: one that recorded nothing, one that failed, and one with everything.
fn site(name: &str) -> (Dir, String) {
    let site = Dir::new(name);
    site.write("runs/698/run.json", "{}");
    site.write("runs/699/run.json", RUN_699);
    site.write("runs/699/01-desktop.png", stripes());
    site.write("runs/700/run.json", RUN_700);
    site.write("runs/700/01-desktop.png", stripes());
    site.write("runs/700/02-browser.png", &stripes()[..stripes().len() / 2]);
    site.write("runs/700/film.mp4", "film");
    site.write("runs/700/showcase/index.json", SHOWCASE);
    site.write("runs/700/showcase/help.txt", "usage");
    site.write("runs/700/showcase/launcher.png", stripes());
    let built = build(&site);
    (site, built)
}

#[test]
fn a_picture_is_shown_as_its_thumbnail_which_a_second_build_keeps() {
    let (site, built) = site("thumbs");
    assert!(built.contains("3 thumbnail(s) made, 0 kept"), "{built}");
    assert!(built.contains("no thumbnail of 02-browser.png of run 700"), "{built}");
    let page = site.page("runs/700/index.html");
    assert!(page.contains(r#"<a class="shot" href="01-desktop.png""#) && page.contains(r#"<img src="thumb/01-desktop.png""#));
    assert!(page.contains(r#"<img src="02-browser.png""#) && !site.0.join("runs/700/thumb/02-browser.png").exists());
    assert!(site.page("index.html").contains("run 700 passed</h1>"));
    let (code, out, err) = check(&site, None);
    // Two on the page of run 700, one on that of 699; on index.html those three, on history.html
    // one for each of the two runs.
    assert!(code == 0 && err.is_empty() && out.contains("check ok, 5 page(s)") && out.contains(" 8 of them thumbnails"), "{out}{err}");

    let thumb = site.0.join("runs/700/thumb/01-desktop.png");
    let before = fs::metadata(&thumb).unwrap().modified().unwrap();
    let built = build(&site);
    assert!(built.contains("0 thumbnail(s) made, 3 kept"), "{built}");
    assert_eq!(fs::metadata(&thumb).unwrap().modified().unwrap(), before);
}

#[test]
fn a_broken_thumbnail_image_or_link_is_refused() {
    let (site, _) = site("broken");
    const THUMB: &str = "runs/700/thumb/01-desktop.png";
    const INDEX: &str = "index.html";
    let (good, index) = (site.read(THUMB), site.page(INDEX));
    let changed = |from: &str, to: &str| {
        assert!(index.contains(from), "no {from}");
        index.replace(from, to).into_bytes()
    };
    let mut flipped = good.clone();
    flipped[200] ^= 1;
    let mut seed = 1u32;
    let noise = png(400, 300, false, |_| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) as u8
    });
    let link = r#"<a class="shot" href="runs/700/01-desktop.png""#;
    for (what, words, path, data) in [
        ("cut short", "is not a whole PNG", THUMB, good[..good.len() - 20].to_vec()),
        ("with a byte changed", "is not a whole PNG", THUMB, flipped),
        ("with more after its end", "is not a whole PNG", THUMB, [&good[..], b"more"].concat()),
        ("without a byte", "is not a whole PNG", THUMB, Vec::new()),
        ("that is no PNG", "is not a whole PNG", THUMB, b"GIF89a".to_vec()),
        ("481 wide", "at most 480 pixels a side and 65536 bytes: it is 481x2", THUMB, png(481, 2, true, |_| 0)),
        ("481 high", "at most 480 pixels a side and 65536 bytes: it is 2x481", THUMB, png(2, 481, true, |_| 0)),
        ("of too many bytes", "65536 bytes: it has 36", THUMB, noise),
        ("that leads nowhere", "does not lead to its full picture", INDEX, changed(link, "<a")),
        ("outside its link", "does not lead to its full picture", INDEX, changed(link, &format!("{link}></a><b"))),
        ("that leads to another picture", "does not lead to its full picture", INDEX,
         changed(link, r#"<a class="shot" href="runs/700/02-browser.png""#)),
        ("that leads to the picture of another run", "does not lead to its full picture", INDEX,
         changed(link, r#"<a class="shot" href="runs/699/01-desktop.png""#)),
        ("beside a link to no place", "a link to a place the page does not have: #build", INDEX, changed(r#"id="build""#, r#"id="build-2""#)),
        ("without alt", "an image without alt: runs/700/thumb/01-desktop.png", INDEX, changed(r#" alt="a whole one""#, "")),
        ("shown in full, without alt", "an image without alt: runs/700/02-browser.png", INDEX, changed(r#" alt="cut short""#, "")),
    ] {
        site.write(path, data);
        let (code, out, err) = check(&site, None);
        assert!(code == 1 && err.contains(words) && !out.contains("check ok"), "{what}: {code} {out}{err}");
        assert!(err.contains("problem(s):\n") && err.lines().skip(1).all(|l| l.starts_with("  ") && l.contains(".html: ")), "{err}");
        site.write(THUMB, &good);
        site.write(INDEX, &index);
    }
    fs::remove_file(site.0.join(THUMB)).unwrap();
    let (code, _, err) = check(&site, None);
    assert!(code == 1 && err.contains("3 problem(s)"), "on index.html, history.html and the page of the run: {err}");
    assert!(err.lines().skip(1).all(|l| l.contains("thumb/01-desktop.png is not there")), "{err}");
    site.write(THUMB, &good);
    assert_eq!(check(&site, None).0, 0, "whole again");
}

/// A small picture stands for its run itself; a card with a big one, one of another run or none
/// that is there is refused, and so is one that hides a picture or a fault of it.
#[test]
fn a_card_shows_a_small_picture_of_its_run_or_says_why_not() {
    let (site, _) = site("cards");
    const RUN: &str = r#"{"pass": true, "images": {"01-desktop.png": {"caption": "small"}}}"#;
    let small = png(40, 30, true, |_| 7);
    for id in ["696", "697"] {
        site.write(&format!("runs/{id}/run.json"), RUN);
        site.write(&format!("runs/{id}/01-desktop.png"), &small);
    }
    // Listed, and not there; site/check.py is who refuses that, for the page of the run.
    site.write("runs/695/run.json", RUN);
    build(&site);
    assert!(!site.0.join("runs/697/thumb").exists());
    let good = check(&site, None);
    assert!(good.0 == 0 && good.1.contains(" 8 of them thumbnails"), "{good:?}");
    let noise = {
        let mut seed = 1u32;
        png(400, 300, false, move |_| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) as u8
        })
    };
    const NONE: &str = r#"<span class="nopic">no picture</span>"#;
    const UNUSABLE: &str = r#"<span class="nopic unusable">picture not usable</span>"#;
    const PICTURE: &str = "runs/697/01-desktop.png";
    let img = format!(r#"<img src="{PICTURE}" alt="" width="40" height="30" loading="lazy">"#);
    let big = r#"src="runs/699/thumb/01-desktop.png" alt="" "#;
    for page in ["index.html", "history.html"] {
        let text = site.page(page);
        let card = |id: &str, from: &str, to: &str| {
            let at = text.find(&format!(r#"runs/{id}/index.html" tabindex="-1" aria-hidden"#));
            let at = at.or_else(|| text.find(&format!(r#"class="card" href="runs/{id}/index.html""#))).unwrap();
            assert!(text[at..].split("</a>").next().unwrap().contains(from), "{page}: no {from} on the card of {id}");
            format!("{}{}", &text[..at], text[at..].replacen(from, to, 1))
        };
        for (what, words, changed) in [
            ("a big original", "01-desktop.png stands for a run and is not a whole PNG of at most 480 pixels a side and 65536 bytes",
             card("699", big, r#"src="runs/699/01-desktop.png" alt="" "#)),
            ("one of another run", "runs/696/01-desktop.png stands for a run and is none of that run",
             card("697", PICTURE, "runs/696/01-desktop.png")),
            ("one that is not there", "runs/697/02-none.png is not there", card("697", PICTURE, "runs/697/02-none.png")),
            ("no picture, and has a small one", "run 697 is shown without a picture and has one that can be used: 01-desktop.png",
             card("697", &img, NONE)),
            ("an unusable one that is not", "run 697 is shown without a picture and has one", card("697", &img, UNUSABLE)),
            ("no picture, and lists one", "run 695 is said to have no picture and lists one that cannot be used",
             card("695", UNUSABLE, NONE)),
            ("an unusable one, and lists none", "run 698 is said to have a picture that cannot be used and lists none",
             card("698", NONE, UNUSABLE)),
        ] {
            site.write(page, changed);
            let (code, _, err) = check(&site, None);
            assert!(code == 1 && err.contains("1 problem(s)") && err.contains(words) && err.contains(page), "{page}, {what}: {code} {err}");
            site.write(page, &text);
        }
        // No picture, and has a big one a thumbnail can be made of.
        let start = text.find(r#"<img src="runs/699/thumb/01-desktop.png" alt="""#).unwrap();
        let end = start + text[start..].find('>').unwrap() + 1;
        site.write(page, format!("{}{NONE}{}", &text[..start], &text[end..]));
        let (code, _, err) = check(&site, None);
        assert!(code == 1 && err.contains("run 699 is shown without a picture and has one that can be used"), "{page}: {err}");
        site.write(page, &text);
    }
    for (what, words, data) in [
        ("gone", "01-desktop.png is not there", None),
        ("cut short", "is not a whole PNG", Some(small[..small.len() - 5].to_vec())),
        ("481 wide", "65536 bytes: it is 481x2", Some(png(481, 2, true, |_| 0))),
        ("of too many bytes", "65536 bytes: it has 36", Some(noise)),
    ] {
        match data {
            Some(data) => site.write(PICTURE, data),
            None => fs::remove_file(site.0.join(PICTURE)).unwrap(),
        }
        let (code, _, err) = check(&site, None);
        assert!(code == 1 && err.contains("2 problem(s)") && err.matches(words).count() == 2, "{what}: {err}");
        site.write(PICTURE, &small);
    }
    assert_eq!(check(&site, None), good);
}

/// F101, as site/check.py: a branch answers for its own run and for the two shared pages.
#[test]
fn on_a_branch_only_its_own_run_and_the_shared_pages_decide() {
    let (site, _) = site("only");
    const BAD: &str = r#"<img src="x.png">"#;
    const BOTH: &[&str] = &["699", "700"];
    for (path, data, fails_for) in [
        ("runs/698/index.html", None, &[][..]),
        ("runs/699/index.html", None, &["699"]),
        ("runs/700/index.html", None, &["700"]),
        ("index.html", None, BOTH),
        ("history.html", None, BOTH),
        ("films.html", Some(BAD), &[]),
        // Index.html shows run 700, and the branch of either run made the page.
        ("runs/699/thumb/01-desktop.png", Some(""), BOTH),
        ("runs/700/thumb/showcase/launcher.png", Some(""), BOTH),
    ] {
        let before = fs::read(site.0.join(path)).ok();
        let data = data.map_or_else(|| site.page(path).replace("</main>", &format!("{BAD}</main>")), String::from);
        assert_ne!(Some(data.as_bytes()), before.as_deref(), "{path} did not change");
        site.write(path, data);
        let (code, out, _) = check(&site, None);
        assert!(code == 1 && !out.contains("not judged"), "{path}: on main any fault fails: {out}");
        for id in BOTH {
            let (code, out, err) = check(&site, Some(id));
            assert_eq!(code == 1, fails_for.contains(id), "{path}, run {id}: {out}{err}");
            assert!(code == 1 || out.contains(&format!("not judged for run {id}")) && out.contains(path.split("/thumb").next().unwrap()), "{out}");
        }
        match before {
            Some(before) => site.write(path, before),
            None => fs::remove_file(site.0.join(path)).unwrap(),
        }
    }
    let (code, out, _) = check(&site, Some("700"));
    assert!(code == 0 && !out.contains("note"), "{out}");
    let (code, _, err) = check(&site, Some("701"));
    assert!(code == 1 && err.contains("run 701 is not in the site"), "{err}");
}

#[test]
fn a_wrong_call_is_a_usage_error_and_a_site_without_pages_is_refused() {
    let dir = Dir::new("usage");
    let root = dir.0.to_str().unwrap();
    for args in [
        &[][..], &["--check"], &["--check", "--only-run"], &["--check", "--only-run", "700"],
        &["--check", "--only-run", "", root], &["--only-run", "700", root], &["--limits"], &[root, root],
    ] {
        let out = program(args);
        assert!(out.status.code() == Some(2) && said(&out).contains("usage: ci-pages"), "{args:?}: {}", said(&out));
    }
    assert!(check(&dir, None).0 == 1 && check(&dir, None).2.contains("no *.html files"));
}

/// Python writes NaN and Infinity, which are no JSON, and reads them: they stay in the site, and
/// cost neither the run its page nor the site its check.
#[test]
fn a_report_with_values_that_are_no_numbers_is_published() {
    let dir = Dir::new("nan");
    dir.write("report/run.json", r#"{"pass": true, "date": "2026-12-25T10:00:00Z", "title": "NaN \" -Infinity",
        "guest_uptime_s": {"page": NaN}, "timings_s": {"boot": Infinity, "desktop": -Infinity},
        "ci": {"job_seconds": NaN, "boot_s": 3.5}}"#);
    dir.write("report/showcase/index.json", r#"{"format": 2, "captures": [{"id": "help", "title": "The help",
        "file": "help.txt", "kind": "text", "exit_status": NaN}]}"#);
    dir.write("report/showcase/help.txt", "usage: of NaN");
    fs::create_dir(dir.0.join("site")).unwrap();
    let scripts = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let python = |script: &str, args: &[&str]| {
        let out = Command::new("python3").arg("-B").arg(scripts.join(script)).args(args).current_dir(&dir.0).output().unwrap();
        assert!(out.status.success(), "{script}: {}", said(&out));
    };
    python("add_run.py", &["site", "700", "report"]);
    for file in ["run.json", "showcase/index.json"] {
        assert!(dir.page(&format!("site/runs/700/{file}")).contains(": NaN"), "{file} has no NaN: nothing is tested");
    }
    let root = dir.0.join("site");
    let root = root.to_str().unwrap();
    let out = program(&[root]);
    assert!(out.status.success() && !said(&out).contains("cannot be read"), "{}", said(&out));
    let page = dir.page("site/runs/700/index.html");
    assert!(page.contains("Run 700 passed</h1>") && page.contains("3.5&nbsp;s") && page.contains("usage: of NaN"), "{page}");
    python("check.py", &[root]);
    let out = program(&["--check", root]);
    assert!(out.status.success(), "{}", said(&out));
}
