#!/usr/bin/env python3
"""Tests of the report pipeline that need no VM: test/ci-collect.py -> site/add_run.py ->
site/pages -> site/check.py, on made-up reports in a temporary directory.

Usage: site/test.py

  1. Nothing but the intended report files reaches the site. A report directory that also
     holds an unrelated file, next to a serial log (out/test/serial.log) with a marker
     string in it, is collected, added and built - once for a run that passed and once
     for a run that failed before the desktop smoke test. Afterwards the run's directory
     holds exactly the allowed files, and the marker strings are in no file of the site.
  2. site/check.py refuses a site whose run records a passing test/showcase.sh but has
     no showcase manifest, or a manifest without captures; it accepts the complete run
     and an older run that recorded no tests at all.
  3. A drawn view (`vw run`) that is an empty frame does not reach the site. On made-up
     screens: lib.view_frame_problems tells a view with its data from one that is still
     loading, has a table with no rows, or has nothing but headings and buttons; and
     site/check.py, at the end of the same pipeline, accepts the first and refuses the
     others, unless the capture is declared an empty state. A screen of `vw run` that
     does not say what it shows is refused in a current manifest and only counted in an
     older one. The note, the keys and "shows" of a capture reach the site and the page.
  4. The views in sway (F66): the pictures the graphical smoke test takes of `vw run` in
     a terminal window reach the site with their captions, and the text files next to
     them do not; the page shows each with its caption. site/check.py refuses a current
     run (run.json "smoke_format": 2) that passed with fewer than two of them, that
     records more view steps as ok than it has pictures, whose picture is missing, is not
     a PNG or is the very file of the bare desktop, or is without caption or not on the
     page; it accepts a current run that failed before its views, and only names in a
     note a run from before the smoke test showed views.
  5. On a branch (site/check.py --only-run <id>, F101) only what its own run adds decides:
     what is wrong with the page, the files or the film of another run is said in notes, also
     when that is the run index.html shows, and so is a page the branch does not know. Its own
     faults, a history.html that is not made, or a run that is not in the site still fail.
     Without the option each of these fails.
  6. The thumbnails and the limits (T10.19): a whole picture gets a thumbnail, smaller than it
     and in a link to it, which a second build keeps; a picture that cannot be read is shown
     itself and the site is built all the same. site/check.py refuses a thumbnail that is
     missing, cut short, too large, or leads elsewhere, and an image without alt. The
     limits that site/pages and the scripts both have are the same.
  The unit tests of site/pages are run from here too (cargo test): what the pages say of a
  failed or an incomplete run, the charts, escaping, the thumbnails, pruning.
  The film of a run (F69) has its checks in site/test_film.py, run from here: what of it
  reaches the site, what the page shows, what site/check.py requires and refuses.
The crate is built first, once (cargo, with the versions of its Cargo.lock; CARGO_TARGET_DIR
says where, as always). Prints one `ok`/`FAIL` line per check; exits 1 if any failed.
"""
import json
import os
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
sys.path.insert(0, HERE)
import check as site_check  # noqa: E402
import film  # noqa: E402
import lib  # noqa: E402
import test_film  # noqa: E402
SERIAL_MARK = "SERIAL-LOG-MARKER-5f1c"
EXTRA_MARK = "EXTRA-FILE-MARKER-9a2e"
# The 8-byte signature, then enough of a header for a file to be taken as a PNG.
PNG = b"\x89PNG\r\n\x1a\n" + b"\x00\x00\x00\rIHDR" + b"\x00" * 17

fails = 0


def check(desc, cond, detail=""):
    global fails
    if cond:
        print(f"ok   - {desc}")
    else:
        print(f"FAIL - {desc}" + (f": {detail}" if detail else ""))
        fails += 1


def py(script, *args, cwd=None, env=None):
    return subprocess.run(
        [sys.executable, os.path.join(ROOT, script), *args],
        cwd=cwd, env={**os.environ, **(env or {})}, capture_output=True, text=True, check=False,
    )


MANIFEST = os.path.join(HERE, "pages", "Cargo.toml")
generator = ""


def cargo(*args):
    return subprocess.run(["cargo", *args, "--locked", "--manifest-path", MANIFEST],
                          capture_output=True, text=True, check=False)


def build_generator():
    """Builds site/pages; the path of its program."""
    r = cargo("build", "--release", "--message-format=json-render-diagnostics")
    built = [json.loads(line) for line in r.stdout.splitlines() if line.startswith("{")]
    return next((m["executable"] for m in built if m.get("executable")), ""), r.stderr.strip()[-2000:]


def build(site):
    """Generates the pages of a site."""
    return subprocess.run([generator, site], capture_output=True, text=True, check=False)


def make_job(tmp, name, passed):
    """A job directory as the test job leaves it before the collect step."""
    job = os.path.join(tmp, name)
    os.makedirs(os.path.join(job, "out", "test"))
    os.makedirs(os.path.join(job, "out", "ci", "showcase"))
    os.makedirs(os.path.join(job, "out", "report"))
    shutil.copy(os.path.join(ROOT, "recipe.conf"), job)
    with open(os.path.join(job, "out", "test", "serial.log"), "w", encoding="utf-8") as f:
        f.write(f"boot messages\n{SERIAL_MARK}\n")
    report = os.path.join(job, "out", "report")
    for extra in ("notes.txt", "debug.log", "extra.png.txt"):
        with open(os.path.join(report, extra), "w", encoding="utf-8") as f:
            f.write(EXTRA_MARK + "\n")
    with open(os.path.join(report, "unlisted.png"), "wb") as f:
        f.write(PNG + EXTRA_MARK.encode())
    tests = [{"cmd": "test/showcase.sh", "result": "pass", "seconds": 30, "ok": 40, "fail": 0}]
    if passed:
        with open(os.path.join(report, "01-desktop.png"), "wb") as f:
            f.write(PNG)
        run = {"commit": "0" * 40, "date": "2026-12-25T10:00:00Z", "pass": True,
               "steps": {"desktop": "ok"}, "images": {"01-desktop.png": {"bytes": len(PNG)}},
               # Written as NaN, which is no JSON: it must not cost the run its page.
               "guest_uptime_s": {"page": float("nan")}}
        with open(os.path.join(report, "run.json"), "w", encoding="utf-8") as f:
            json.dump(run, f)
    else:
        tests.append({"cmd": "test/other.sh", "result": "fail", "seconds": 1, "ok": 0, "fail": 1})
    with open(os.path.join(job, "out", "ci", "ci-tests.json"), "w", encoding="utf-8") as f:
        json.dump(tests, f)
    showcase = os.path.join(job, "out", "ci", "showcase")
    with open(os.path.join(showcase, "rang-help.txt"), "w", encoding="utf-8") as f:
        f.write("usage: rang <verb>\n")
    with open(os.path.join(showcase, "stray.txt"), "w", encoding="utf-8") as f:
        f.write(EXTRA_MARK + "\n")
    with open(os.path.join(showcase, "launcher.png"), "wb") as f:
        f.write(PNG)
    with open(os.path.join(showcase, "no-picture.png"), "w", encoding="utf-8") as f:
        f.write(EXTRA_MARK + "\n")
    index = {"vw_mode": "check", "captures": [
        {"id": "launcher", "title": "a picture", "command": "sway", "kind": "picture", "file": "launcher.png", "exit_status": 0},
        {"id": "no-picture", "title": "none", "command": "sway", "kind": "picture", "file": "no-picture.png", "exit_status": 0},
        {"id": "rang-help", "title": "rang", "command": "rang --help", "kind": "text",
         "file": "rang-help.txt", "exit_status": 0}]}
    with open(os.path.join(showcase, "index.json"), "w", encoding="utf-8") as f:
        json.dump(index, f)
    return job


def files_under(path):
    out = []
    for base, _, names in os.walk(path):
        out += [os.path.relpath(os.path.join(base, n), path) for n in names]
    return sorted(out)


def marker_hits(site):
    hits = []
    for rel in files_under(site):
        with open(os.path.join(site, rel), "rb") as f:
            data = f.read()
        hits += [f"{rel} ({m})" for m in (SERIAL_MARK, EXTRA_MARK) if m.encode() in data]
    return hits


def test_allow_list(tmp):
    for name, passed, run_id in (("passed", True, "200"), ("failed", False, "100")):
        job = make_job(tmp, name, passed)
        site = os.path.join(tmp, f"site-{name}")
        os.makedirs(site)
        r = py("test/ci-collect.py", cwd=job, env={"GITHUB_STEP_SUMMARY": ""})
        check(f"{name} run: ci-collect.py succeeds", r.returncode == 0, r.stderr.strip())
        report = os.path.join(job, "out", "report")
        check(f"{name} run: no serial log in the report directory",
              not os.path.exists(os.path.join(report, "serial.log")))
        r = py("site/add_run.py", site, run_id, report)
        check(f"{name} run: add_run.py succeeds", r.returncode == 0, r.stderr.strip())
        r = build(site)
        check(f"{name} run: the generator succeeds", r.returncode == 0, r.stderr.strip())
        r = py("site/check.py", site)
        check(f"{name} run: check.py accepts the site", r.returncode == 0, r.stderr.strip())
        want = ["index.html", "run.json", "showcase/index.json", "showcase/launcher.png", "showcase/rang-help.txt"]
        if passed:
            want.append("01-desktop.png")
        got = files_under(os.path.join(site, "runs", run_id))
        check(f"{name} run: runs/{run_id}/ holds exactly the allowed files", got == sorted(want), f"got {got}")
        with open(os.path.join(site, "index.html"), encoding="utf-8") as f:
            check(f"{name} run: the picture of the showcase is on the first page", f'<img src="runs/{run_id}/showcase/launcher.png"' in f.read())
        with open(os.path.join(site, "index.html"), encoding="utf-8") as f:
            word = "passed" if passed else "failed"
            check(f"{name} run: the first page says that it {word}", f"run {run_id} {word}</h1>" in f.read())
        hits = marker_hits(site)
        check(f"{name} run: neither marker string is anywhere in the site", not hits, ", ".join(hits))


def test_showcase_required(tmp):
    job = make_job(tmp, "showcase", True)
    site = os.path.join(tmp, "site-showcase")
    os.makedirs(os.path.join(site, "runs", "50"))
    # An older run: no ci object, no showcase. Must stay valid.
    with open(os.path.join(site, "runs", "50", "run.json"), "w", encoding="utf-8") as f:
        json.dump({"commit": "1" * 40, "date": "2026-12-24T10:00:00Z", "pass": True}, f)
    py("test/ci-collect.py", cwd=job, env={"GITHUB_STEP_SUMMARY": ""})
    py("site/add_run.py", site, "300", os.path.join(job, "out", "report"))
    build(site)
    r = py("site/check.py", site)
    check("complete run plus an older run without tests: check.py accepts", r.returncode == 0, r.stderr.strip())

    manifest = os.path.join(site, "runs", "300", "showcase", "index.json")
    with open(manifest, "w", encoding="utf-8") as f:
        json.dump({"vw_mode": "check", "captures": []}, f)
    build(site)
    r = py("site/check.py", site)
    check("passing test/showcase.sh, manifest without captures: check.py refuses",
          r.returncode == 1 and "showcase" in r.stderr, r.stdout.strip() + r.stderr.strip())

    shutil.rmtree(os.path.join(site, "runs", "300", "showcase"))
    build(site)
    r = py("site/check.py", site)
    check("passing test/showcase.sh, no manifest: check.py refuses, naming the run",
          r.returncode == 1 and "300" in r.stderr and "showcase" in r.stderr, r.stdout.strip() + r.stderr.strip())

    # The same run with a failed showcase test may lack the captures.
    run_path = os.path.join(site, "runs", "300", "run.json")
    with open(run_path, encoding="utf-8") as f:
        run = json.load(f)
    run["ci"]["tests"][0]["result"] = "fail"
    with open(run_path, "w", encoding="utf-8") as f:
        json.dump(run, f)
    build(site)
    r = py("site/check.py", site)
    check("failed test/showcase.sh, no manifest: check.py accepts", r.returncode == 0, r.stderr.strip())


def frame(heading, rows, age="fs: 2s ago"):
    """A made-up 60x13 screen in the layout `vw run` draws: a frame with the title and the
    age of the data on its first line, the heading of a table on the second, its lines, a
    row of buttons, the keys."""
    def line(text, left="\u2502 ", right=" \u2502", fill=" "):
        shown = lib.strip_ansi(text)
        return left + text + fill * (60 - len(left) - len(right) - len(shown)) + right

    rule = line("", "\u251c", "\u2524", "\u2500")
    heading = "\x1b[94m\u2588\x1b[39m " + heading + " "
    lines = [line(" Disk ", "\u250c", f" {age} \u2510", "\u2500"), line(heading, "\u251c\u2500", "\u2500\u2524", "\u2500")]
    lines += [line(row) for row in rows] + [rule, line("  [ Unmount ]  [ Sync ]"), rule]
    lines += [line("j/k move  ? help  q quit".rjust(56)), line("", "\u2514", "\u2518", "\u2500")]
    return "\n".join(lines) + "\n"


def old_frame(heading, rows, age="fs: 2s ago"):
    """The same as it was drawn before F98: a title bar and a status bar in reverse video."""
    lines = ["\x1b[7m\x1b[1m Disk\x1b[22m" + age.rjust(54) + " \x1b[0m", f"\x1b[1m== {heading} ".ljust(64, "=") + "\x1b[0m"]
    lines += rows + [""] * (6 - len(rows))
    lines += [" [ Unmount ]   [ Sync ]", "\x1b[7m" + "j/k move  ? help  q quit ".rjust(60) + "\x1b[0m"]
    return "\n".join(lines) + "\n"


DATA = frame("fs 2 rows", ["\x1b[2m  dev    size  mnt\x1b[0m", "\u2588\x1b[7m tmpfs  64M   /dev\x1b[0m", "  tmpfs  16M   /run"])
LOADING = frame("fs 0 rows loading", [], age="fs: no data yet")
NO_ROWS = frame("fs 0 rows", ["\x1b[1m  dev    size  mnt\x1b[0m"])
BARE = frame("fs", [])
FILTERED_OUT = frame("fs 0/2 rows  /zz_", ["\x1b[1m  dev    size  mnt\x1b[0m"])
TEXT_LOADING = frame("fs 2 rows", ["  Kernel:   [loading]", "\u2588 tmpfs  64M   /dev"])
OLD_DATA = old_frame("fs 2 rows", ["\x1b[1m  dev    size  mnt\x1b[0m", "\x1b[7m> tmpfs  64M   /dev\x1b[0m"])
OLD_LOADING = old_frame("fs 0 rows loading", [], age="fs: no data yet")
OLD_NO_ROWS = old_frame("fs 0 rows", ["\x1b[1m  dev    size  mnt\x1b[0m"])
OLD_BARE = old_frame("fs", [])


def test_view_frames(tmp):
    check("a view with rows is not an empty frame", lib.view_frame_problems(DATA) == [],
          str(lib.view_frame_problems(DATA)))
    # The site keeps the captures of older runs, and site/check.py reads them again.
    check("nor is one of a run before F98", lib.view_frame_problems(OLD_DATA) == [], str(lib.view_frame_problems(OLD_DATA)))
    focus = DATA.replace("  [ Unmount ]  [ Sync ]", "  \u2588 Unmount    [ Sync ]")
    check("what a view shows is read without its frame", lib.view_lines(focus) == [
        " Disk " + "\u2500" * 40 + " fs: 2s ago", "\u2588 fs 2 rows " + "\u2500" * 45, "  dev    size  mnt", "\u2588 tmpfs  64M   /dev",
        "  tmpfs  16M   /run", "  \u2588 Unmount    [ Sync ]", "j/k move  ? help  q quit".rjust(56), ""], str(lib.view_lines(focus)))
    bare = BARE.replace("  [ Unmount ]  [ Sync ]", "  \u2588 Unmount    [ Sync ]")
    for name, text, word in (
        ("still loading", LOADING, "loading"),
        ("with headings and a focused button only", bare, "no line of data"),
        ("of a run before F98, still loading", OLD_LOADING, "is still loading"),
        ("of a run before F98, with a table of 0 rows", OLD_NO_ROWS, "no rows"),
        ("of a run before F98, with headings and buttons only", OLD_BARE, "no line of data"),
        ("still loading", LOADING, "no data yet"),
        ("with a table of 0 rows", NO_ROWS, "no rows"),
        ("whose filter keeps 0 rows", FILTERED_OUT, "no rows"),
        ("with headings and buttons only", BARE, "no line of data"),
        ("with a line of text still loading", TEXT_LOADING, "[loading]"),
    ):
        why = lib.view_frame_problems(text)
        check(f"a view {name} is an empty frame ({word!r} in the reasons)", any(word in w for w in why), str(why))

    job = make_job(tmp, "frames", True)
    showcase = os.path.join(job, "out", "ci", "showcase")
    cap = {"id": "vw-disk", "title": "vw: a table", "command": "vw run disk.view", "kind": "screen",
           "file": "vw-disk.ansi", "exit_status": 0, "note": "NOTE-OF-THE-CAPTURE", "keys": ["j", "Tab"],
           "shows": "data", "unknown": "dropped"}
    with open(os.path.join(showcase, "vw-disk.ansi"), "w", encoding="utf-8") as f:
        f.write(DATA)
    with open(os.path.join(showcase, "index.json"), "w", encoding="utf-8") as f:
        json.dump({"format": 2, "vw_mode": "run", "captures": [cap]}, f)
    site = os.path.join(tmp, "site-frames")
    os.makedirs(site)
    py("test/ci-collect.py", cwd=job, env={"GITHUB_STEP_SUMMARY": ""})
    py("site/add_run.py", site, "400", os.path.join(job, "out", "report"))
    manifest_path = os.path.join(site, "runs", "400", "showcase", "index.json")
    capture_path = os.path.join(site, "runs", "400", "showcase", "vw-disk.ansi")
    with open(manifest_path, encoding="utf-8") as f:
        published = json.load(f)
    want = {k: v for k, v in cap.items() if k != "unknown"}
    check("add_run.py keeps the format of the manifest, and the note, keys and shows of a capture",
          published.get("format") == 2 and published.get("captures") == [want], json.dumps(published))

    def checked(text, change=None):
        """Publishes text as the capture (and a changed manifest), builds, checks."""
        with open(capture_path, "w", encoding="utf-8") as f:
            f.write(text)
        manifest = json.loads(json.dumps(published))
        if change:
            change(manifest)
        with open(manifest_path, "w", encoding="utf-8") as f:
            json.dump(manifest, f)
        build(site)
        return py("site/check.py", site)

    r = checked(DATA)
    check("a view with its data: check.py accepts", r.returncode == 0, r.stderr.strip())
    with open(os.path.join(site, "runs", "400", "index.html"), encoding="utf-8") as f:
        page = f.read()
    check("the page shows the note of the capture and the keys pressed",
          "NOTE-OF-THE-CAPTURE" in page and "<code>j</code> <code>Tab</code>" in page)
    for name, text in (("still loading", LOADING), ("with a table of 0 rows", NO_ROWS),
                       ("with headings and buttons only", BARE)):
        r = checked(text)
        check(f"a view {name}: check.py refuses, naming the capture as an empty frame",
              r.returncode == 1 and "vw-disk" in r.stderr and "empty frame" in r.stderr,
              r.stdout.strip() + r.stderr.strip())
    r = checked(LOADING, lambda m: m["captures"][0].update(shows="empty"))
    check("the same screen declared an empty state: check.py accepts", r.returncode == 0, r.stderr.strip())
    r = checked(DATA, lambda m: m["captures"][0].pop("shows"))
    check("a screen of vw run that does not say what it shows: check.py refuses",
          r.returncode == 1 and "vw-disk" in r.stderr and "shows" in r.stderr, r.stdout.strip() + r.stderr.strip())
    r = checked(DATA, lambda m: m["captures"][0].update(shows="everything"))
    check('"shows" with another value: check.py refuses',
          r.returncode == 1 and "vw-disk" in r.stderr and "shows" in r.stderr, r.stdout.strip() + r.stderr.strip())

    def older(m):
        del m["format"]
        del m["captures"][0]["shows"]

    r = checked(LOADING, older)
    check("an older manifest (no format, no shows): check.py accepts and names the run in a note",
          r.returncode == 0 and "note:" in r.stdout and "400 (1)" in r.stdout, r.stdout.strip() + r.stderr.strip())


VIEW_SHOTS = (
    ("view-services", "04-vw-services.png", "services.view", "CAPTION-OF-THE-SERVICES-VIEW <in sway>"),
    ("view-processes", "05-vw-processes.png", "processes.view", "CAPTION-OF-THE-PROCESSES-VIEW"),
    ("view-confirm", "06-vw-confirm.png", "disk.view", "CAPTION-OF-THE-CONFIRMATION"),
)


def test_views_in_sway(tmp):
    job = make_job(tmp, "views", True)
    report = os.path.join(job, "out", "report")
    with open(os.path.join(report, "run.json"), encoding="utf-8") as f:
        run = json.load(f)
    run["smoke_format"] = 2
    run["view_window"] = "98x25"
    run["images"]["01-desktop.png"]["caption"] = "CAPTION-OF-THE-DESKTOP"
    for i, (step, png, view, caption) in enumerate(VIEW_SHOTS):
        data = PNG + bytes([i + 1]) * 8
        with open(os.path.join(report, png), "wb") as f:
            f.write(data)
        with open(os.path.join(report, png[:-4] + ".txt"), "w", encoding="utf-8") as f:
            f.write(EXTRA_MARK + "\n")
        run["steps"][step] = "ok"
        run["images"][png] = {"bytes": len(data), "caption": caption, "view": view}
    with open(os.path.join(report, "run.json"), "w", encoding="utf-8") as f:
        json.dump(run, f)
    site = os.path.join(tmp, "site-views")
    os.makedirs(site)
    py("test/ci-collect.py", cwd=job, env={"GITHUB_STEP_SUMMARY": ""})
    r = py("site/add_run.py", site, "500", report)
    check("views in sway: add_run.py succeeds", r.returncode == 0, r.stderr.strip())
    run_dir = os.path.join(site, "runs", "500")
    got = files_under(run_dir)
    check("views in sway: the pictures reach the site, the text files next to them do not",
          all(png in got for _, png, _, _ in VIEW_SHOTS) and not [n for n in got if n.endswith(".txt") and "/" not in n]
          and not marker_hits(site), f"got {got}")
    run_path = os.path.join(run_dir, "run.json")
    with open(run_path, encoding="utf-8") as f:
        published = f.read()

    def checked(change=None, files=None, page=None):
        """Restores the run as published, applies a change to its run.json, to its files
        (files(run_dir)) or to its built page (page(text) -> text), builds, checks."""
        for i, (_, png, _, _) in enumerate(VIEW_SHOTS):
            with open(os.path.join(run_dir, png), "wb") as f:
                f.write(PNG + bytes([i + 1]) * 8)
        current = json.loads(published)
        if change:
            change(current)
        with open(run_path, "w", encoding="utf-8") as f:
            json.dump(current, f)
        if files:
            files(run_dir)
        build(site)
        if page:
            for html_path in (os.path.join(run_dir, "index.html"), os.path.join(site, "index.html")):
                with open(html_path, encoding="utf-8") as f:
                    text = f.read()
                with open(html_path, "w", encoding="utf-8") as f:
                    f.write(page(text))
        return py("site/check.py", site)

    r = checked()
    check("views in sway: a run with its three views: check.py accepts and counts them",
          r.returncode == 0 and "3 view(s) in sway" in r.stdout
          # the one note there is says that this made-up run has no film (F69), nothing of its views
          and not [line for line in r.stdout.split("\n") if "note:" in line and "without a film" not in line],
          r.stdout.strip() + r.stderr.strip())
    with open(os.path.join(run_dir, "index.html"), encoding="utf-8") as f:
        page = f.read()
    check("views in sway: the page shows each view in its own figure, with its caption",
          all(f'id="shot-{png[:-4]}"' in page for _, png, _, _ in VIEW_SHOTS)
          and "<figcaption>CAPTION-OF-THE-SERVICES-VIEW &lt;in sway&gt;</figcaption>" in page
          and "<figcaption>CAPTION-OF-THE-CONFIRMATION</figcaption>" in page)
    check("views in sway: the page says what they are and the size of the terminal window, and "
          "shows the caption of the desktop screenshot",
          'id="views-in-sway"' in page and "98x25 characters" in page
          and "<figcaption>CAPTION-OF-THE-DESKTOP</figcaption>" in page)

    def refused(desc, word, **how):
        r = checked(**how)
        check(f"views in sway: {desc}: check.py refuses", r.returncode == 1 and word in r.stderr,
              r.stdout.strip() + r.stderr.strip())

    def only_one(run):
        for _, png, _, _ in VIEW_SHOTS[1:]:
            run["images"][png] = None

    refused("a run that passed with one view only", "fewer than 2", change=only_one)

    def none_listed(run):
        for _, png, _, _ in VIEW_SHOTS:
            run["images"][png] = None

    refused("a run that passed with no view at all", "fewer than 2", change=none_listed)

    def one_unlisted(run):
        run["pass"] = False
        run["images"]["06-vw-confirm.png"] = None

    refused("three view steps ok, two pictures", "3 view step(s) as ok", change=one_unlisted)
    refused("a picture that is not on the site", "missing or is not a PNG",
            files=lambda d: os.remove(os.path.join(d, "05-vw-processes.png")))

    def not_png(d):
        with open(os.path.join(d, "05-vw-processes.png"), "wb") as f:
            f.write(b"not a picture")

    refused("a picture that is not a PNG", "missing or is not a PNG", files=not_png)
    refused("a picture that is the file of the bare desktop", "bare desktop",
            files=lambda d: shutil.copyfile(os.path.join(d, "01-desktop.png"), os.path.join(d, "04-vw-services.png")))
    refused("a view without caption", "has no caption",
            change=lambda run: run["images"]["04-vw-services.png"].pop("caption"))
    refused("a view that the page does not show", "is not shown",
            page=lambda text: text.replace('id="shot-06-vw-confirm"', 'id="shot-other"'))
    refused("a view shown without its caption", "without its caption",
            page=lambda text: text.replace("CAPTION-OF-THE-CONFIRMATION", "another caption"))

    def failed_early(run):
        run["pass"] = False
        run["steps"] = {"desktop": "ok", "browser": "fail"}
        none_listed(run)

    r = checked(change=failed_early)
    check("views in sway: a current run that failed before its views: check.py accepts",
          r.returncode == 0 and "0 view(s) in sway" in r.stdout, r.stdout.strip() + r.stderr.strip())

    def older(run):
        del run["smoke_format"]
        none_listed(run)

    r = checked(change=older)
    check("views in sway: a run from before the smoke test showed views: check.py accepts and "
          "names the run in a note",
          r.returncode == 0 and "note: graphical smoke tests run before they showed views in sway" in r.stdout
          and "by run: 500" in r.stdout, r.stdout.strip() + r.stderr.strip())


def test_only_run(tmp):
    """Two runs, 600 the latest. Each fault below: (what, what it does to the site, the runs
    whose branch it fails)."""
    base = os.path.join(tmp, "site-only")
    os.makedirs(base)

    def picture(run, report):
        run["images"] = {"01-desktop.png": 9}
        with open(os.path.join(report, "01-desktop.png"), "wb") as f:
            f.write(b"\x89PNG\r\n\x1a\n1")

    for run_id in ("599", "600"):
        py("site/add_run.py", base, run_id, test_film.make_report(tmp, f"only-{run_id}", change=picture))
    build(base)

    def remove(*path):
        return lambda site: os.remove(os.path.join(site, *path))

    def edit(*path, change):
        def after(site):
            name = os.path.join(site, *path)
            with open(name, encoding="utf-8") as f:
                text = f.read()
            with open(name, "w", encoding="utf-8") as f:
                f.write(change(text))
        return after

    def another_form(run_id):
        """The film of that run is of a form this checker does not know, as if main were ahead;
        the pages are built by the branch."""
        def after(site):
            edit("runs", run_id, "run.json", change=lambda text: json.dumps({**json.loads(text), "film": {
                **json.loads(text)["film"], "format": 3}}))(site)
            build(site)
        return after

    def blank_capture(site):
        edit("runs", "600", "showcase", "rang-help.txt", change=lambda text: " \n")(site)
        build(site)

    def index_with(more):
        return edit("index.html", change=lambda text: text.replace("</main>", more + "</main>"))

    def new_page(site):
        with open(os.path.join(site, "films.html"), "w", encoding="utf-8") as f:
            f.write("<script>1</script>")

    for what, after, fails_for in (
        ("nothing", lambda site: None, ()),
        ("the film of run 599 in a form the checker does not know", another_form("599"), ("599",)),
        ("the film of run 600 likewise, which index.html shows", another_form("600"), ("600",)),
        ("the film of run 599 gone", remove("runs", "599", "film.mp4"), ("599",)),
        # The generator makes every page, and history.html leads to each.
        ("the page of run 600 gone", remove("runs", "600", "index.html"), ("599", "600")),
        ("a script on the page of run 599", edit("runs", "599", "index.html", change=lambda t: t + "<script>1</script>"), ("599",)),
        ("a capture of run 600 gone", remove("runs", "600", "showcase", "rang-help.txt"), ("600",)),
        ("a page the checker does not know, with a script", new_page, ()),
        ("no history.html", remove("history.html"), ("599", "600")),
        ("a run missing in history.html", edit("history.html", change=lambda t: t.replace('<tr data-run="599">', "<tr>")), ("599", "600")),
        ("no index.html", remove("index.html"), ("599", "600")),
        # index.html shows run 600, and the branch of run 599 made it.
        ("a script in index.html", index_with("<script>1</script>"), ("599", "600")),
        ("a script in history.html", edit("history.html", change=lambda t: t + "<script>1</script>"), ("599", "600")),
        ("a picture of another site in index.html", index_with('<img src="https://example.org/a.png">'), ("599", "600")),
        ("a link in index.html to a page nobody makes", index_with('<a href="other.html">x</a>'), ("599", "600")),
        ("a picture in index.html run 600 does not name", index_with('<img src="runs/600/02-browser.png">'), ("599", "600")),
        ("a picture of run 600 gone, which index.html shows", remove("runs", "600", "01-desktop.png"), ("600",)),
        ("the text of a capture lost in index.html",
         edit("index.html", change=lambda t: t.replace("usage: rang &lt;verb&gt;", "")), ("599", "600")),
        ("a capture of run 600 without text, which index.html shows", blank_capture, ("600",)),
        ("a section missing in index.html", edit("index.html", change=lambda t: t.replace('id="build"', "")), ("599", "600")),
    ):
        site = os.path.join(tmp, "site-only-bad")
        shutil.copytree(base, site)
        after(site)
        whole = py("site/check.py", site)
        of = {run_id: py("site/check.py", "--only-run", run_id, site) for run_id in ("599", "600")}
        shutil.rmtree(site)
        noted = all("not judged for run" in r.stdout for run_id, r in of.items() if run_id not in fails_for) if what != "nothing" else True
        check(f"on a branch, with {what}: fails for {' and '.join(fails_for) or 'none'}, else a note says it; on main it "
              + ("passes" if what == "nothing" else "fails"),
              whole.returncode == (what != "nothing") and "not judged" not in whole.stdout and noted
              and all(r.returncode == (run_id in fails_for) for run_id, r in of.items()),
              f"{whole.returncode} {[(k, r.returncode, r.stdout[-300:], r.stderr[-300:]) for k, r in of.items()]}")
    r = py("site/check.py", "--only-run", "601", base)
    check("on a branch whose run did not reach the site: fails", r.returncode == 1 and "run 601 is not in the site" in r.stderr, r.stderr)
    check("--only-run without its run, or without the site, is a usage error",
          all(py("site/check.py", *args).returncode == 2 for args in ((), ("--only-run",), ("--only-run", "600"), ("--only-run", "", base))))


def test_thumbnails(tmp):
    limits = dict(line.split() for line in subprocess.run([generator, "--limits"], capture_output=True, text=True, check=False).stdout.splitlines())
    want = {"max_runs": "50", "film_runs": str(film.FILM_RUNS), "thumb_width": str(site_check.THUMB_MAX_SIDE),
            "thumb_max_bytes": str(site_check.THUMB_MAX_BYTES)}
    check("the limits of site/pages are those of site/film.py and site/check.py", limits == want, str(limits))

    def pictures(run, report):
        run["images"] = {"01-desktop.png": {"caption": "a whole one"}, "02-browser.png": {"caption": "cut short"}}
        stripes = b"".join(b"\0" + bytes((x * y) % 251 for x in range(1280 * 3)) for y in range(720))
        whole = test_film.png(1280, 720, rows=stripes)
        for name, data in (("01-desktop.png", whole), ("02-browser.png", whole[: len(whole) // 2])):
            with open(os.path.join(report, name), "wb") as f:
                f.write(data)

    site = os.path.join(tmp, "site-thumbs")
    os.makedirs(site)
    py("site/add_run.py", site, "700", test_film.make_report(tmp, "thumbs", change=pictures))
    first, r = build(site), py("site/check.py", site)
    thumb = os.path.join(site, "runs", "700", "thumb", "01-desktop.png")
    with open(os.path.join(site, "runs", "700", "index.html"), encoding="utf-8") as f:
        page = f.read()
    check("thumbnails: a picture is shown as its thumbnail, in a link to it, and check.py accepts",
          os.path.isfile(thumb) and '<a class="shot" href="01-desktop.png"' in page and '<img src="thumb/01-desktop.png"' in page
          and r.returncode == 0 and "3 thumbnail(s) shown" in r.stdout, r.stdout + r.stderr)
    check("thumbnails: a picture cut short is shown itself, named on stderr, and the site is built",
          first.returncode == 0 and "no thumbnail of 02-browser.png of run 700" in first.stderr and '<img src="02-browser.png"' in page
          and not os.path.exists(os.path.join(site, "runs", "700", "thumb", "02-browser.png")), first.stderr)
    before = os.stat(thumb).st_mtime_ns
    second = build(site)
    check("thumbnails: a second build keeps it", "0 thumbnail(s) made, 1 kept" in second.stdout and os.stat(thumb).st_mtime_ns == before, second.stdout)

    with open(thumb, "rb") as f:
        good = f.read()
    index = os.path.join(site, "index.html")
    with open(index, encoding="utf-8") as f:
        text = f.read()

    def put(path, data):
        with open(path, "wb") as f:
            f.write(data)

    for what, words, path, data in (
        ("cut short", "is not a whole PNG", thumb, good[:-20]),
        ("with a byte changed", "is not a whole PNG", thumb, good[:200] + bytes([good[200] ^ 1]) + good[201:]),
        ("of 481 pixels", "of at most 480 pixels", thumb, test_film.png(481, 2)),
        ("over the bound", "65536 bytes", thumb, test_film.png(400, 300, rows=os.urandom(70000))),
        ("that leads nowhere", "does not lead to its full picture", index, text.replace('<a class="shot" href="runs/700/01-desktop.png"', "<a").encode()),
        ("that leads to another picture", "does not lead to its full picture", index,
         text.replace('href="runs/700/01-desktop.png"', 'href="runs/700/02-browser.png"').encode()),
        ("beside a link to no place", "a place the page does not have", index, text.replace('id="build"', 'id="build-2"').encode()),
        ("without alt", "an image without alt", index, text.replace(' alt="a whole one"', "").encode()),
    ):
        put(path, data)
        r = py("site/check.py", site)
        check(f"thumbnails: one {what}: check.py refuses", r.returncode == 1 and words in r.stderr, r.stdout + r.stderr)
        put(thumb, good)
        put(index, text.encode())
    os.remove(thumb)
    r = py("site/check.py", site)
    check("thumbnails: one that is missing: check.py refuses", r.returncode == 1 and "broken local link/image" in r.stderr, r.stdout + r.stderr)


def main():
    global generator
    generator, why = build_generator()
    check("site/pages builds with the versions of its Cargo.lock", bool(generator), why)
    if not generator:
        return 1
    r = cargo("test", "--quiet")
    check("the unit tests of site/pages pass", r.returncode == 0 and "test result: ok" in r.stdout, r.stdout[-3000:] + r.stderr[-1000:])
    with tempfile.TemporaryDirectory() as tmp:
        test_film.run(tmp, check, py, build)
        test_thumbnails(tmp)
        test_only_run(tmp)
        test_allow_list(tmp)
        test_showcase_required(tmp)
        test_view_frames(tmp)
        test_views_in_sway(tmp)
    if fails:
        print(f"site/test.py: {fails} check(s) FAILED above", file=sys.stderr)
        return 1
    print("site/test.py: all checks passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
