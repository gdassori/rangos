#!/usr/bin/env python3
"""Tests of the film of a run (F69): test/ci-list.py -> test/ci-collect.py ->
test/ci-film.py on a made-up job in a temporary directory, then the frames of the film
that came out. Needs no VM; needs what test/film-setup.sh installs (it is run first) and
the DejaVu fonts. Takes about half a minute.

Usage: test/film-test.py [--keep <dir>]

--keep leaves the report (film.mp4, run.json, the recordings) and a few frames of the
film as PNG files in <dir>, for a person to look at.

The job: five commands run by the real runner in its terminal (lines with `ok` and a
planted `FAIL`; test/fixtures/film/colours.txt, which draws with colours, boxes, blocks
and escape sequences an emulator may not know; test/fixtures/film/vw-run.txt, the output
of test/vw-run.sh in a CI run, with a view and its confirmation box as `vw` drew them;
400 lines at once; a line after a silence), and two pictures as the graphical smoke test
leaves them.

  1. The film is made: exit 0, film.mp4 in the report, "film" in run.json without an
     error. The file is what the site requires (site/film.py reads its header: H.264,
     its index first, 1280x720, the recorded duration, size and checksum, within the
     bound), and the entries of its list are the opening, the five tests in order with
     their commands and results, the graphical smoke test and the results.
  2. The time of the film: a silence is one second, a burst of 400 lines takes 400/30
     seconds, a `FAIL` line holds the film two seconds; on the functions themselves: the
     steps of a recording at the base pace, and the bounds of one test and of all. The
     home directory of whoever ran the tests is not in the text that is drawn.
  3. The frames, decoded from the film: the card of a failed test shows red and that of a
     passed one green; the last screen of the first test has a green mark left of each
     `ok` row and a red one left of the `FAIL` row, and none elsewhere; colours, bold
     and reverse are drawn; the lines of a box join from cell to cell and from row to
     row, in the made-up box and in the confirmation box of the real `vw` screen; the
     line after the unknown escape sequences is drawn where it belongs; the pictures of
     the graphical smoke test and the table of the results are there.
  4. The recording of the graphical session (F68): "desktop_film" in run.json naming a
     video in the report is shown in place of the pictures, at its own pace, and the log
     says how many of its frames differ and which of the pictures are in it. One that
     cannot be decoded, one in which nothing moves, a reason in place of a recording, and
     (with a stand-in for the decoder) one whose decoder gives moving frames and then fails,
     ends inside a frame, or gives another number of frames the second time: the pictures
     are shown, "notes" says why, nothing of the recording is in the film or in run.json. How test/qemu.py takes the recording out
     of the guest (a made-up guest): a whole one is named in run.json; a recorder that
     died, one that is not there, a copy that is not whole, and the passphrase of the disk
     in what the guest printed each give the reason and leave no file.
  5. A film that cannot be made (no fonts): exit 0, no film.mp4, run.json says why and
     keeps the results of the tests.
  6. A list whose recordings reached the bound of a run: one whole, one cut, one missing.
     The film has the entry of all three, the last as a card that says that its terminal
     is not shown; its entries are marked, the notes give the reason, the site takes it.
Prints one `ok`/`FAIL` line per check; exits 1 if any failed.
"""
import contextlib
import importlib.util
import io
import json
import os
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
FIXTURES = os.path.join(HERE, "fixtures", "film")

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
        cwd=cwd, env={**os.environ, "GITHUB_STEP_SUMMARY": "", **(env or {})},
        capture_output=True, text=True, check=False,
    )


def load(script, name):
    spec = importlib.util.spec_from_file_location(name, os.path.join(ROOT, script))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


COMMANDS = [
    "printf 'first line\\nok   - one\\nok   - two\\nFAIL - planted for the film\\nlast line\\n'; exit 1",
    f"cat {FIXTURES}/colours.txt",
    f"cat {FIXTURES}/vw-run.txt",
    "seq 1 400",
    "sleep 2.2; echo 'ok   - after a silence'",
]
PICTURES = (("01-desktop.png", (200, 60, 40)), ("02-browser.png", (40, 90, 200)))


def make_job(tmp, film):
    """A job directory after the list and the graphical smoke test: the recordings of
    COMMANDS made by the runner, two pictures and a run.json in out/report."""
    job = os.path.join(tmp, "job")
    os.makedirs(os.path.join(job, "t"))
    os.makedirs(os.path.join(job, "out", "report"))
    shutil.copy(os.path.join(ROOT, "recipe.conf"), job)
    with open(os.path.join(job, "t", "ci.list"), "w", encoding="utf-8") as f:
        f.write("\n".join(COMMANDS) + "\n")
    r = py("test/ci-list.py", "t/ci.list", "out/ci/ci-tests", cwd=job)
    report = os.path.join(job, "out", "report")
    from PIL import Image  # installed by test/film-setup.sh, found through test/ci-film.py

    for name, colour in PICTURES:
        Image.new("RGB", (1280, 720), colour).save(os.path.join(report, name))
    run = {"commit": "0" * 40, "date": "2026-12-25T10:00:00Z", "pass": True,
           "steps": {"desktop": "ok", "browser": "ok"},
           "images": {name: {"bytes": os.path.getsize(os.path.join(report, name))} for name, _ in PICTURES}}
    run["images"]["02-browser.png"]["caption"] = "CAPTION-OF-THE-BROWSER"
    with open(os.path.join(report, "run.json"), "w", encoding="utf-8") as f:
        json.dump(run, f)
    return job, report, r


def read_run(report):
    with open(os.path.join(report, "run.json"), encoding="utf-8") as f:
        return json.load(f)


class Frames:
    """Frames of a film, decoded by the ffmpeg the film was made with."""

    def __init__(self, film, path):
        self.exe = film.find_ffmpeg()[0]
        self.path = path
        self.width, self.height = film.WIDTH, film.HEIGHT

    def at(self, seconds):
        r = subprocess.run(
            [self.exe, "-hide_banner", "-loglevel", "error", "-ss", f"{seconds:.3f}", "-i", self.path,
             "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"],
            capture_output=True, check=False,
        )
        return r.stdout if len(r.stdout) == self.width * self.height * 3 else b"\0" * (self.width * self.height * 3)

    def save(self, seconds, path):
        subprocess.run(
            [self.exe, "-hide_banner", "-loglevel", "error", "-y", "-ss", f"{seconds:.3f}", "-i", self.path,
             "-frames:v", "1", path], capture_output=True, check=False,
        )

    def px(self, frame, x, y):
        i = (y * self.width + x) * 3
        return frame[i], frame[i + 1], frame[i + 2]

    def count(self, frame, box, test):
        """How many pixels of the box (x0, y0, x1, y1, inclusive) pass the test."""
        x0, y0, x1, y1 = box
        return sum(1 for y in range(y0, y1 + 1) for x in range(x0, x1 + 1) if test(self.px(frame, x, y)))


def near(target, tolerance=60):
    return lambda c: all(abs(a - b) <= tolerance for a, b in zip(c, target))


def bright(c):
    return sum(c) > 380


def reddish(c):
    return c[0] > 180 and c[1] < 170 and c[2] < 170 and c[0] - c[1] > 70


def greenish(c):
    return c[1] > 160 and c[0] < 170 and c[1] - c[0] > 50 and c[1] - c[2] > 40


# A stand-in for ffmpeg ($STUB_REAL, which does the work): when it decodes a recording into
# frames of the format $STUB_PIXELS it does as $STUB_HOW says. "exit": all but the last five
# frames, a lot of words, then exit status 1; "partial": the last frame cut in half, exit 0;
# "short": one frame fewer, exit 0.
STUB = """#!{python}
import os, subprocess, sys
args, real, how = sys.argv[1:], os.environ["STUB_REAL"], os.environ["STUB_HOW"]
pixels = os.environ["STUB_PIXELS"]
if args[-1] != "-" or args[args.index("-pix_fmt") + 1] != pixels:
    os.execv(real, [real, *args])
data = subprocess.run([real, *args], stdout=subprocess.PIPE).stdout
size = {{"gray": 320 * 180, "rgb24": 1280 * 668 * 3}}[pixels]
assert len(data) == 40 * size, len(data)
if how == "exit":
    sys.stderr.write("a word before the frames\\n" * 20000)
    sys.stderr.flush()
out = {{"exit": data[: -5 * size], "partial": data[: -size // 2], "short": data[:-size]}}[how]
sys.stdout.buffer.write(out)
sys.stdout.flush()
if how == "exit":
    path = args[args.index("-i") + 1]
    sys.stderr.write(f"\\x1b[31m{{path}}: STUB-FAILED at {{os.path.abspath(os.path.dirname(path))}}/x \\x07" + "y" * 900 + "\\n")
    sys.exit(1)
"""


def test_times(film):
    saved = (film.TEST_MAX, film.TESTS_MAX)
    events = [(0.0, "o", "a\r\n"), (0.8, "o", "b\r\n"), (0.8, "m", "idle 60.0"), (5.8, "o", "c\r\nok - d\r\n"),
              (5.9, "o", "FAIL - e\r\n" + "x" * 250 + "\r\n"), (6.0, "o", "no end"), (6.0, "m", "exit 0")]
    steps, end = film.timeline(events, 5.0, 120)
    row = 1 / film.LINE_RATE
    expected = [
        (0.0, "a\r\n", 0.0, 0, 0),
        (0.1, "b\r\n", 0.8, 0, 0),  # 0.8 s, eight times faster
        (1.1, "c\r\n", 60.8, 0, 0),  # a silence: one second; the run's clock has the 60 s
        (1.1 + row, "ok - d\r\n", 60.8, 1, 0),
        (1.1 + 2 * row, "FAIL - e\r\n", 60.9, 1, 1),
        (3.1 + 2 * row, "x" * 120, 60.9, 1, 1),  # the FAIL line held the film two seconds
        (3.1 + 3 * row, "x" * 120, 60.9, 1, 1),  # a long line: one step per row of the terminal
        (3.1 + 4 * row, "x" * 10 + "\r\n", 60.9, 1, 1),
        (3.1 + 5 * row, "no end", 61.0, 1, 1),
    ]
    got = [(round(s[0], 4), s[1], round(s[2], 4), s[3], s[4]) for s in steps]
    want = [(round(e[0], 4), e[1], round(e[2], 4), e[3], e[4]) for e in expected]
    check("the steps of a recording: short gaps 8 times faster, a silence one second, a row at a time, "
          "two seconds after a FAIL line, the clock of the run kept",
          got == want and abs(end - (3.1 + 5 * row + film.END_HOLD)) < 1e-6, f"{got} end {end}")

    # Made-up names, put into the paths here so that scripts/privacy-check finds none.
    some, other, hidden = "someone", "other", ".local"
    events = [(0.0, "o", f"built /home/{some[:4]}"), (0.5, "m", "idle 9.0"),
              (1.0, "o", f"{some[4:]}/work/x, /home/user/y\r\n"),
              (2.0, "o", f"/tmp/a/home/{hidden}/z /Users/{other}/ /mnt/home/{other}/b /home/{other}"), (3.0, "o", "/")]
    got = film.without_host_homes(events)
    check("a home directory in the output of a test is shown as /home/user, also when it comes in two pieces; "
          "the timing and every other path stay",
          got == [(0.0, "o", "built /home/user"), (0.5, "m", "idle 9.0"), (1.0, "o", "/work/x, /home/user/y\r\n"),
                  (2.0, "o", f"/tmp/a/home/{hidden}/z /home/user/ /mnt/home/user/b /home/user"), (3.0, "o", "/")]
          and film.without_host_homes(events[1:2]) == events[1:2], str(got))

    def part(rows):
        steps, end = film.timeline([(0.0, "o", "line\r\n" * rows)], 5.0, 120)
        return {"steps": steps, "end": end}

    parts = [part(30), part(6000), part(300)]
    overall = film.pace(parts)
    check("a test that would last more than TEST_MAX is held to it, the others keep their pace",
          overall == 1.0 and abs(parts[1]["end"] - film.TEST_MAX) < 1e-6 and parts[1]["by"] > 2
          and parts[0]["by"] == parts[2]["by"] == 1.0 and abs(parts[1]["steps"][-1][0] - (film.TEST_MAX - film.END_HOLD / parts[1]["by"])) < 0.1,
          str([(p["by"], p["end"]) for p in parts]))
    film.TEST_MAX, film.TESTS_MAX = 50.0, 60.0
    parts = [part(1500), part(1500), part(600)]
    overall = film.pace(parts)
    film.TEST_MAX, film.TESTS_MAX = saved
    check("the tests together are held to TESTS_MAX by running all of them faster",
          abs(sum(p["end"] for p in parts) - 60.0) < 1e-6 and abs(overall - (50 + 50 + 21) / 60) < 0.01
          and abs(parts[2]["by"] - overall) < 1e-9, f"{overall} {[(p['by'], p['end']) for p in parts]}")


def test_film(tmp, film, site, keep):
    job, report, r = make_job(tmp, film)
    check("the runner ran the five commands in its terminal", "ci-list: 4 of 5 test(s) passed" in r.stdout, r.stdout[-300:])
    r = py("test/ci-collect.py", cwd=job)
    check("the report is collected, with the recordings",
          r.returncode == 0 and os.path.isfile(os.path.join(report, "casts", "index.json"))
          and os.path.isfile(os.path.join(report, "casts", "05.cast")), r.stderr[-300:])
    before = read_run(report)
    check('before the film is made, run.json says that there is none and why',
          isinstance(before.get("film", {}).get("error"), str) and "did not run" in before["film"]["error"],
          str(before.get("film")))
    r = py("test/ci-film.py", "out/report", cwd=job)
    run = read_run(report)
    meta = run.get("film") or {}
    path = os.path.join(report, "film.mp4")
    check("the film is made: exit 0, film.mp4 in the report, no error in run.json",
          r.returncode == 0 and os.path.isfile(path) and "error" not in meta and meta.get("file") == "film.mp4",
          r.stdout[-300:] + r.stderr[-600:])
    if not os.path.isfile(path):
        return
    info = site.mp4_info(path)
    check("it is an MP4 with H.264 video of a profile up to High, its index first, 1280x720",
          info.get("codec") == "avc1" and info.get("profile", 255) <= 100 and info["faststart"]
          and (info.get("width"), info.get("height")) == (1280, 720), str(info))
    check("its duration is its frames at 10 per second, and what run.json says",
          abs(info["seconds"] - meta["frames"] / 10) < 0.01 and abs(meta["seconds"] - info["seconds"]) < 0.01, str(info))
    check("the site takes it: the recorded size, checksum and duration, within the bound, every test with its entry",
          site.film_problems(run, meta, path) == [] and meta["bytes"] <= site.FILM_MAX_BYTES,
          str(site.film_problems(run, meta, path)))
    items = meta.get("items", [])
    starts = [i["start"] for i in items]
    check("the entries: the opening, the five tests in order with their commands and results, the smoke test, the results",
          [i["kind"] for i in items] == ["title"] + ["test"] * 5 + ["desktop", "results"]
          and [i["title"] for i in items[1:6]] == COMMANDS
          and [i.get("result") for i in items[1:6]] == ["fail", "pass", "pass", "pass", "pass"]
          and starts == sorted(set(starts)) and starts[0] == 0, str(items))
    check("the log of the renderer names every entry, the pace, and the film with its size and checksum",
          all(f"{i['start']:8.3f} s)" in r.stdout for i in items) and "ci-film: pace: " in r.stdout
          and f"sha256 {meta['sha256']}" in r.stdout and f"{meta['bytes']} bytes" in r.stdout, r.stdout[-500:])
    check("it says how the time was made shorter: 8 times faster, silences of one second, 30 rows a second",
          (meta.get("speed"), meta.get("idle_cap_s"), meta.get("line_rate")) == (8.0, 1.0, 30.0), str(meta))
    # The fonts are the runner's: a build of them that is not known is a note, by design
    # (checked further down with files made up for it), and is no defect of this film.
    def other_notes(m):
        return [n for n in m.get("notes", ["no notes"]) if not n.endswith(film.FONT_NOTE)]

    check("nothing was left out (no note but one on the build of the fonts)", other_notes(meta) == [], str(meta.get("notes")))

    card = film.CARD_SECONDS
    length = [b - a for a, b in zip(starts[1:6], starts[2:7])]
    check("a FAIL line holds the film two seconds (the first test: its card, five rows, the hold, the last screen)",
          card + 3.1 <= length[0] <= card + 3.4, str(length))
    check("400 lines at once take 400/30 seconds", card + 14.2 <= length[3] <= card + 14.6, str(length))
    check("a silence of 2.2 s is one second of film", card + 2.0 <= length[4] <= card + 2.3, str(length))

    frames = Frames(film, path)
    x0, y0, cw, ch = film.TERM_X, film.TERM_Y, film.CELL_W, film.CELL_H

    def marks(frame):
        """Per row of the terminal: "ok", "FAIL" or "" by the mark left of it."""
        out = []
        for row in range(36):
            box = (x0 - 19, y0 + row * ch + 6, x0 - 13, y0 + row * ch + ch - 7)
            green, red = frames.count(frame, box, greenish), frames.count(frame, box, reddish)
            out.append("ok" if green > 20 else "FAIL" if red > 20 else "")
        return out

    def cells(row, first, last):
        """The box of the cells first..last of a row."""
        return (x0 + first * cw, y0 + row * ch, x0 + (last + 1) * cw - 1, y0 + (row + 1) * ch - 1)

    whole = (0, 0, frames.width - 1, frames.height - 1)
    f = frames.at(starts[1] + 0.7)
    check("the card of the failed test shows its result in red", frames.count(f, whole, reddish) > 300
          and frames.count(f, whole, greenish) < 20)
    f = frames.at(starts[2] + 0.7)
    check("the card of a passed test shows its result in green", frames.count(f, whole, greenish) > 300
          and frames.count(f, whole, reddish) < 20)

    last_a = frames.at(starts[2] - 0.4)
    check("the last screen of the first test: a green mark left of each ok row, a red one left of the FAIL row, no other",
          marks(last_a) == ["", "ok", "ok", "FAIL", ""] + [""] * 31, str(marks(last_a)))
    check("its rows hold text, the rows below are empty, the bar on top is written",
          all(frames.count(last_a, cells(row, 0, 30), bright) > 80 for row in range(5))
          and frames.count(last_a, cells(6, 0, 119), bright) == 0
          and frames.count(last_a, (x0, 4, 400, 24), bright) > 100)

    colours = frames.at(starts[3] - 0.4)
    check("colours are drawn: red, green, the 256 colours, true colour",
          frames.count(colours, cells(1, 0, 2), reddish) > 15 and frames.count(colours, cells(1, 4, 8), greenish) > 25
          and frames.count(colours, cells(2, 0, 16), near((255, 135, 0), 70)) > 40
          and frames.count(colours, cells(2, 18, 28), near((120, 200, 255), 60)) > 30,
          str([frames.count(colours, cells(1, 0, 2), reddish), frames.count(colours, cells(1, 4, 8), greenish),
               frames.count(colours, cells(2, 0, 16), near((255, 135, 0), 70)),
               frames.count(colours, cells(2, 18, 28), near((120, 200, 255), 60))]))
    line = open(os.path.join(FIXTURES, "colours.txt"), encoding="utf-8").read().split("\n")[1]
    plain = film_plain(line)
    bold_at, reverse_at = plain.index("bold"), plain.index(" reverse ")
    check("bold is heavier than plain text, and reverse swaps the colours",
          frames.count(colours, cells(1, bold_at, bold_at + 3), bright) > 1.15 * frames.count(colours, cells(1, bold_at - 11, bold_at - 8), bright)
          and frames.count(colours, cells(1, reverse_at, reverse_at + 8), bright) > 0.6 * 9 * cw * ch,
          str([frames.count(colours, cells(1, bold_at, bold_at + 3), bright),
               frames.count(colours, cells(1, bold_at - 11, bold_at - 8), bright),
               frames.count(colours, cells(1, reverse_at, reverse_at + 8), bright)]))
    middle_y, middle_x = ch // 2, cw // 2
    across = [bright(frames.px(colours, x, y0 + 3 * ch + middle_y)) for x in range(x0 + middle_x, x0 + 14 * cw + middle_x + 1)]
    down = [bright(frames.px(colours, x0 + middle_x, y)) for y in range(y0 + 3 * ch + middle_y, y0 + 6 * ch + middle_y + 1)]
    check("the lines of a box join: from cell to cell along its top, from row to row down its side",
          all(across) and all(down), f"{across.count(False)} gap(s) across, {down.count(False)} down")
    double = [frames.px(colours, x0 + 20 * cw, y0 + 3 * ch + middle_y + dy) for dy in (-2, 0, 2)]
    check("a double line is two lines with a gap between them",
          bright(double[0]) and bright(double[2]) and not bright(double[1]), str(double))
    check("the line after the escape sequences an emulator may not know is drawn, with its mark, and the last one",
          marks(colours)[9] == "ok" and marks(colours)[11:13] == ["ok", "ok"] and marks(colours).count("ok") == 3,
          str(marks(colours)))

    screen = frames.at(starts[4] - 0.4)
    lines = open(os.path.join(FIXTURES, "vw-run.txt"), encoding="utf-8").read().split("\n")[:-1]
    first = len(lines) - 35  # the last 35 lines are on the screen, the cursor on the row below
    top = next(i for i, text in enumerate(lines) if "\u250c" in text)
    bottom = next(i for i, text in enumerate(lines) if "\u2514" in text)
    left, right = lines[top].index("\u250c"), lines[top].index("\u2510")
    dash = lines[top].index("\u2500")
    y = y0 + (top - first) * ch + middle_y
    across = [bright(frames.px(screen, x, y)) for x in range(x0 + dash * cw, x0 + right * cw + middle_x + 1)]
    x = x0 + left * cw + middle_x
    down = [bright(frames.px(screen, x, yy)) for yy in range(y, y0 + (bottom - first) * ch + middle_y + 1)]
    below = [bright(frames.px(screen, xx, y0 + (bottom - first) * ch + middle_y))
             for xx in range(x0 + left * cw + middle_x, x0 + right * cw + middle_x + 1)]
    check("the real vw screen: the confirmation box is closed, its lines join along the top, down the side and along the bottom",
          all(across) and all(down) and all(below) and bottom - top == 7,
          f"{across.count(False)} gap(s) on top, {down.count(False)} down, {below.count(False)} below, rows {top}-{bottom}")
    expected = ["ok" if lines[first + row].startswith("ok ") else "" for row in range(35)] + [""]
    check("the real vw screen: its rows are where the terminal put them (the marks of its ok lines)",
          marks(screen) == expected and expected.count("ok") >= 2, str(marks(screen)))

    centre = (frames.width // 2, 300)
    shot1 = frames.at(starts[6] + card + 1.0)
    shot2 = frames.at(starts[6] + card + film.PICTURE_SECONDS + 1.0)
    check("the pictures of the graphical smoke test are shown in order, each with a caption",
          near(PICTURES[0][1], 40)(frames.px(shot1, *centre)) and near(PICTURES[1][1], 40)(frames.px(shot2, *centre))
          and frames.count(shot1, (0, 668, 1279, 719), bright) > 100
          and frames.count(shot2, (0, 668, 1279, 719), bright) > frames.count(shot1, (0, 668, 1279, 719), bright),
          f"{frames.px(shot1, *centre)} {frames.px(shot2, *centre)}")
    pictures_card = frames.count(frames.at(starts[6] + 0.7), whole, lambda c: sum(c) > 200)
    table = frames.at(starts[7] + 1.0)
    check("the table of the results shows the failed test in red and the others in green",
          frames.count(table, (840, 108, 1200, 130), reddish) > 40 and frames.count(table, (840, 108, 940, 130), greenish) == 0
          and all(frames.count(table, (840, 108 + 22 * n, 940, 130 + 22 * n), greenish) > 30 for n in (1, 2, 3, 4)),
          str([frames.count(table, (840, 108 + 22 * n, 1200, 130 + 22 * n), reddish) for n in range(5)]
              + [frames.count(table, (840, 108 + 22 * n, 940, 130 + 22 * n), greenish) for n in range(5)]))
    check("the film ends with the table: six seconds after its entry",
          abs(meta["seconds"] - starts[7] - film.RESULTS_SECONDS) < 0.11, f"{meta['seconds']} {starts[7]}")

    if keep:
        os.makedirs(keep, exist_ok=True)
        for name, seconds in (("frame-card.png", starts[2] + 0.7), ("frame-ok-lines.png", starts[2] - 0.4),
                              ("frame-colours-boxes.png", starts[3] - 0.4), ("frame-vw-screen.png", starts[4] - 0.4),
                              ("frame-picture.png", starts[6] + card + film.PICTURE_SECONDS + 1.0),
                              ("frame-results.png", starts[7] + 1.0), ("frame-opening.png", 1.0)):
            frames.save(seconds, os.path.join(keep, name))
        shutil.rmtree(os.path.join(keep, "report"), ignore_errors=True)
        shutil.copytree(report, os.path.join(keep, "report"))

    # The recording of the graphical session, in place of the pictures: three seconds of
    # green, then one of the colour of the first picture.
    video = os.path.join(report, "desktop.mp4")

    def record(*parts):
        sources = [x for colour, seconds in parts for x in
                   ("-f", "lavfi", "-i", "color=c=0x%02x%02x%02x:s=640x360:r=25:d=%d" % (*colour, seconds))]
        subprocess.run(
            [frames.exe, "-hide_banner", "-loglevel", "error", "-y", *sources,
             "-filter_complex", f"concat=n={len(parts)}:v=1", "-pix_fmt", "yuv420p", video],
            capture_output=True, check=False,
        )

    check('without a recording "desktop" of the film says that the pictures are shown', meta.get("desktop") == "pictures",
          str(meta.get("desktop")))
    record(((0x30, 0xA0, 0x60), 3), (PICTURES[0][1], 1))
    with_video = dict(run, desktop_film={"file": "desktop.mp4", "caption": "CAPTION-OF-THE-SESSION"})
    with open(os.path.join(report, "run.json"), "w", encoding="utf-8") as f:
        json.dump(with_video, f)
    r = py("test/ci-film.py", "out/report", cwd=job)
    meta2 = read_run(report).get("film") or {}
    items2 = meta2.get("items", [])
    ok = r.returncode == 0 and "error" not in meta2 and len(items2) == 8 and other_notes(meta2) == []
    inside = frames.at(items2[6]["start"] + card + 2.0) if ok else b""
    check("desktop_film: the video of the session is shown in place of the pictures, at its own pace, with its caption",
          ok and near((0x30, 0xA0, 0x60), 40)(frames.px(inside, *centre))
          and abs((items2[7]["start"] - items2[6]["start"]) - (card + 4.0)) < 0.25
          and frames.count(inside, (0, 668, 1279, 719), bright) > 100 and meta2.get("desktop") == "recording",
          f"{meta2.get('error')} {meta2.get('notes')} {r.stderr[-300:]}")
    later = frames.at(items2[6]["start"] + card + 3.5) if ok else b""
    check("desktop_film: it moves in the film when it moves in the recording",
          ok and near(PICTURES[0][1], 40)(frames.px(later, *centre)), str(ok and frames.px(later, *centre)))
    check("desktop_film: the log says its length, its frames, how many differ, and which of the pictures are in it",
          "recording desktop.mp4: 4.0 s, " in r.stdout and " 40 frames at 10 per second, 1 of them differ" in r.stdout
          and "01-desktop.png is in it at 3.0 s" in r.stdout and "02-browser.png is NOT in it" in r.stdout, r.stdout[:900])

    check("desktop_film: the recording's card says more than the card before the pictures",
          ok and frames.count(frames.at(items2[6]["start"] + 0.7), whole, lambda c: sum(c) > 200) > 1.3 * pictures_card)
    check("desktop_film: the log says that all of its frames were decoded before they were shown, and what that took",
          "recording desktop.mp4: all 40 frames decoded for the film in " in r.stdout, r.stdout[:900])

    stub = os.path.join(tmp, "stub-ffmpeg")
    with open(stub, "w", encoding="utf-8") as f:
        f.write(STUB.format(python=sys.executable))
    os.chmod(stub, 0o755)

    def pictures_instead(desc, reason, desktop_film, env=None):
        with open(os.path.join(report, "run.json"), "w", encoding="utf-8") as f:
            json.dump(dict(run, desktop_film=desktop_film), f)
        r = py("test/ci-film.py", "out/report", cwd=job, env=env)
        after = read_run(report)
        made = after.get("film") or {}
        items = made.get("items", [])
        ok = r.returncode == 0 and "error" not in made and len(items) == 8
        inside = frames.at(items[6]["start"] + card + 1.0) if ok else b""
        check(f"desktop_film {desc}: the pictures are shown and the notes of the film say why",
              ok and near(PICTURES[0][1], 40)(frames.px(inside, *centre)) and made.get("desktop") == "pictures"
              and any("video of the graphical session was not used: " in n and reason in n for n in made.get("notes", [])),
              f"{made.get('error')} {made.get('notes')}")
        length = items[7]["start"] - items[6]["start"] if ok else 0
        said = " ".join(made.get("notes", []))
        check(f"desktop_film {desc}: no card and no frame of it is in the film, nothing of it in run.json, "
              "and the note is one short line without a path",
              ok and abs(length - card - 2 * film.PICTURE_SECONDS) < 0.01
              and abs(frames.count(frames.at(items[6]["start"] + 0.7), whole, lambda c: sum(c) > 200) - pictures_card)
              < 0.05 * pictures_card
              and "desktop_film" not in after and said.isprintable() and len(max(made["notes"], key=len)) < 450
              and tmp not in said and tmp not in r.stdout + r.stderr,
              f"{length} s, {sorted(after)}, {said}")

    moving = {"file": "desktop.mp4", "caption": "CAPTION-OF-THE-SESSION"}
    for desc, reason, pixels, how in (
        ("whose decoder fails after moving frames, the first time", "exit status 1: desktop.mp4: STUB-FAILED at (a path) y",
         "gray", "exit"),
        ("whose decoder fails after moving frames, only when it decodes them for the film",
         "exit status 1: desktop.mp4: STUB-FAILED at (a path) y", "rgb24", "exit"),
        ("whose decoder ends inside a frame, the first time", "ended inside a frame of desktop.mp4: 28800 of 57600", "gray", "partial"),
        ("whose decoder ends inside a frame, only when it decodes them for the film",
         "ended inside a frame of desktop.mp4: 1282560 of 2565120", "rgb24", "partial"),
        ("whose decoder gives one frame fewer the second time",
         "gave 40 frames of desktop.mp4 the first time and 39 the second", "rgb24", "short"),
    ):
        pictures_instead(desc, reason, moving,
                         {"FILM_FFMPEG": stub, "STUB_REAL": frames.exe, "STUB_PIXELS": pixels, "STUB_HOW": how})

    record(((0x30, 0xA0, 0x60), 4))
    pictures_instead("in which nothing moves", "nothing moves in desktop.mp4", {"file": "desktop.mp4"})
    pictures_instead("that is only a reason", "the recorder ended with status 137", {"error": "the recorder ended with status 137"})
    with open(os.path.join(report, "run.json"), "w", encoding="utf-8") as f:
        json.dump(with_video, f)
    with open(video, "wb") as f:
        f.write(b"this is not a video\n" * 50)
    r = py("test/ci-film.py", "out/report", cwd=job)
    meta3 = read_run(report).get("film") or {}
    items3 = meta3.get("items", [])
    ok = r.returncode == 0 and "error" not in meta3 and len(items3) == 8
    inside = frames.at(items3[6]["start"] + card + 1.0) if ok else b""
    check("desktop_film that cannot be decoded: the pictures are shown and the notes of the film say why",
          ok and near(PICTURES[0][1], 40)(frames.px(inside, *centre))
          and any("video of the graphical session was not used" in n for n in meta3.get("notes", [])),
          f"{meta3.get('error')} {meta3.get('notes')}")
    os.remove(video)

    # Fonts of a build that is not known: used all the same, and named.
    other_fonts = os.path.join(tmp, "other-fonts")
    os.makedirs(other_fonts)
    font_dir = os.environ.get("FILM_FONT_DIR") or film.FONT_DIR
    for name in film.FONT_SHA256:
        with open(os.path.join(font_dir, name), "rb") as f:
            data = f.read()
        with open(os.path.join(other_fonts, name), "wb") as f:
            f.write(data + b"\0")
    with open(os.path.join(report, "run.json"), "w", encoding="utf-8") as f:
        json.dump(run, f)
    r = py("test/ci-film.py", "out/report", cwd=job, env={"FILM_FONT_DIR": other_fonts})
    meta4 = read_run(report).get("film") or {}
    check("fonts of a build that is not known: the film is made with them, and its notes and the log name both files",
          r.returncode == 0 and "error" not in meta4 and len(meta4.get("items", [])) == 8
          and sorted(meta4.get("notes", [])) == sorted(f"{name} {film.FONT_NOTE}" for name in film.FONT_SHA256)
          and all(f"ci-film: note: {name} {film.FONT_NOTE}" in r.stdout for name in film.FONT_SHA256),
          f"{meta4.get('error')} {meta4.get('notes')} {r.stderr[-300:]}")
    check("the two builds of the fonts that are known: the one this was made with and the one of the CI runner",
          all(len(known) == 2 and len(set(known)) == 2 and all(len(h) == 64 for h in known)
              for known in film.FONT_SHA256.values()))

    # A film that cannot be made.
    with open(os.path.join(report, "run.json"), "w", encoding="utf-8") as f:
        json.dump(run, f)
    r = py("test/ci-film.py", "out/report", cwd=job, env={"FILM_FONT_DIR": os.path.join(tmp, "no-fonts")})
    after = read_run(report)
    check("a film that cannot be made (no fonts): exit 0, no film.mp4, run.json says why",
          r.returncode == 0 and not os.path.exists(path) and not os.path.exists(os.path.join(report, "film.new.mp4"))
          and sorted(after.get("film", {})) == ["error", "format"] and "font" in after["film"]["error"]
          and "ci-film: no film: " in r.stderr, f"{r.returncode} {after.get('film')} {r.stderr[-300:]}")
    check("and the results of the tests are what they were",
          after.get("ci") == run.get("ci") and after.get("pass") == run.get("pass") and after["pass"] is False)
    r = py("test/ci-film.py")
    check("no argument is a usage error", r.returncode == 2 and "usage" in r.stderr)


def test_fetch(tmp):
    """test/qemu.py takes the recording out of the guest, or says why it does not."""
    qemu = load("test/qemu.py", "qemu_py")
    data = b"the recording" * 100
    status = f"0 14.20 34.90 asked\nsize {len(data)}\nlog:\nlast words\n"

    def fetch(answer, printed="ROOT-READY\n~$ \n", pulled=data, screen="a view\n"):
        out = os.path.join(tmp, "fetched")
        shutil.rmtree(out, ignore_errors=True)
        os.makedirs(out)
        with open(os.path.join(out, "04-vw-services.txt"), "w", encoding="utf-8") as f:
            f.write(screen)

        class Guest:
            def text(self):
                return "before the unlocking: SECRET-WORD\n" + printed

        def pull(_vm, _remote, local):
            with open(local, "wb") as f:
                f.write(pulled)
            return len(pulled)

        qemu.run_capture = lambda *a, **k: (answer, 0 if answer else None)
        qemu.pull_file = pull
        said = io.StringIO()
        with contextlib.redirect_stdout(said):
            film = qemu.fetch_recording(Guest(), out, "SECRET-WORD", len("before the unlocking: SECRET-WORD\n"))
        return film, os.path.exists(os.path.join(out, qemu.RECORDING)), said.getvalue()

    film, there, said = fetch(status)
    check("a whole recording comes out of the guest and is named in run.json, with its caption; the log has its size and length",
          there and film == {"file": "desktop.mkv", "caption": qemu.RECORDING_CAPTION}
          and f"desktop.mkv: {len(data)} bytes, " in said and "(20.7 s)" in said, f"{film} {said}")
    film, there, said = fetch(status.replace("asked", "alone"))
    check("one that ended before the session did says so in its caption", there and film["caption"].endswith("(cut short)"), str(film))
    for desc, reason, args in (
        ("a recorder that died", "ended with status 137 after 20.7 s", {"answer": status.replace("0 14", "137 14", 1)}),
        ("a recorder that is not there", "ended with status 127", {"answer": "127 14.20 14.20 alone\nsize \nlog:\nno such file\n"}),
        ("a recorder that left no status", "did not end its file", {"answer": "size 0\nlog:\n"}),
        ("a guest that does not answer", "did not end its file", {"answer": None}),
        ("a copy that is not whole", "came out", {"answer": status, "pulled": data[:-1]}),
        ("the passphrase of the disk on the console after the unlocking", "the passphrase of the disk is in",
         {"answer": status, "printed": "ROOT-READY\nSECRET-WORD\n"}),
        ("the passphrase of the disk on a screen of the views", "the passphrase of the disk is in",
         {"answer": status, "screen": "SECRET-WORD\n"}),
    ):
        film, there, said = fetch(**args)
        check(f"{desc}: no recording is taken, run.json and the log say why",
              not there and list(film) == ["error"] and reason in film["error"] and film["error"] in said
              and "SECRET-WORD" not in said, f"{film} {said}")


def test_missing(tmp, film, site, keep):
    """The film of a list whose recordings reached the bound of a run."""
    job = os.path.join(tmp, "bounded")
    report = os.path.join(job, "out", "report")
    os.makedirs(report)
    shutil.copy(os.path.join(ROOT, "recipe.conf"), job)
    commands = ["echo 'ok   - whole'", "seq 1 300; echo 'ok   - cut'", "echo 'ok   - missing'; exit 1"]
    with open(os.path.join(job, "ci.list"), "w", encoding="utf-8") as f:
        f.write("\n".join(commands) + "\n")
    code = (
        "import importlib.util, sys\n"
        f"spec = importlib.util.spec_from_file_location('ci_list', {os.path.join(HERE, 'ci-list.py')!r})\n"
        "m = importlib.util.module_from_spec(spec); spec.loader.exec_module(m)\n"
        "m.RUN_MAX_BYTES = 800\n"
        "sys.argv = ['ci-list.py', 'ci.list', 'out/ci/ci-tests']\n"
        "sys.exit(m.main())\n"
    )
    r = subprocess.run([sys.executable, "-c", code], cwd=job, capture_output=True, text=True, check=False,
                       env={**os.environ, "GITHUB_STEP_SUMMARY": ""})
    py("test/ci-collect.py", cwd=job)
    made = py("test/ci-film.py", "out/report", cwd=job)
    run = read_run(report)
    meta = run.get("film") or {}
    items = meta.get("items", [])
    path = os.path.join(report, "film.mp4")
    check("recordings that reached the bound of the run: the runner made one whole, one cut, one not at all",
          "1 cut at the bound, 1 test(s) without one" in r.stdout and "2 of 3 test(s) passed" in r.stdout, r.stdout[-400:])
    ok = made.returncode == 0 and "error" not in meta and os.path.isfile(path) and len(items) == 5
    check("the film has the entry of every test, with its result, and marks the cut and the missing one",
          ok and [(i.get("title"), i.get("result"), i.get("recording")) for i in items[1:4]]
          == [(commands[0], "pass", None), (commands[1], "pass", "cut"), (commands[2], "fail", "missing")],
          f"{meta} {made.stderr[-300:]}")
    check("its notes and the log say that the recording is missing, and why",
          any(n.startswith("test 3 has no recording: the recordings of the run reached their bound") for n in meta.get("notes", []))
          and "ci-film: note: test 3 has no recording" in made.stdout and "  (no recording)" in made.stdout
          and "  (recording cut)" in made.stdout, f"{meta.get('notes')}")
    check("the site takes this film", ok and site.film_problems(run, meta, path) == [],
          str(site.film_problems(run, meta, path)) if ok else "no film")
    if not ok:
        return
    frames = Frames(film, path)
    frame = frames.at(items[3]["start"] + 1.0)
    check("the missing one is a card of three seconds: its command and result, then lines that say why its terminal is not shown",
          abs(items[4]["start"] - items[3]["start"] - film.CARD_ALONE_SECONDS) < 0.01
          and frames.count(frame, (0, 0, 1279, 719), reddish) > 300
          and frames.count(frame, (96, 380, 1200, 420), bright) > 300, str(items))
    if keep:
        frames.save(items[3]["start"] + 1.0, os.path.join(keep, "frame-missing.png"))
        frames.save(items[2]["start"] + 1.0, os.path.join(keep, "frame-cut-card.png"))
        frames.save(items[3]["start"] - 0.4, os.path.join(keep, "frame-cut-end.png"))


def film_plain(text):
    """text without its escape sequences (the columns of what is drawn)."""
    import re

    return re.sub(r"\x1b\[[0-9;]*m", "", text)


def main():
    keep = sys.argv[2] if len(sys.argv) == 3 and sys.argv[1] == "--keep" else None
    if len(sys.argv) != 1 and not keep:
        print(f"usage: {sys.argv[0]} [--keep <dir>]", file=sys.stderr)
        return 2
    r = subprocess.run([os.path.join(HERE, "film-setup.sh")], capture_output=True, text=True, check=False)
    check("test/film-setup.sh: the pinned packages are installed and the fonts are there",
          r.returncode == 0 and "film-setup: fonts in " in r.stdout, r.stdout[-300:] + r.stderr[-300:])
    if r.returncode:
        print("film-test: nothing else can be checked without them", file=sys.stderr)
        return 1
    film = load("test/ci-film.py", "ci_film")
    site = film.sitefilm
    test_times(film)
    with tempfile.TemporaryDirectory() as tmp:
        test_film(tmp, film, site, keep)
        test_missing(tmp, film, site, keep)
        test_fetch(tmp)
    if fails:
        print(f"film-test: {fails} check(s) FAILED", file=sys.stderr)
        return 1
    print("film-test: all checks passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
