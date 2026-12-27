#!/usr/bin/env python3
"""Tests of the film of a run (F80) without a VM: test/ci-film.py on a made-up recording,
then the frames of the film that came out; the reader of the screen (test/film_read.py); and
the parts of the recorder (test/film_record.py) that need no machine. Needs the ffmpeg that
test/film-setup.sh installs (it is run first). Takes a few seconds.

Usage: test/film-test.py

The recording is six pictures drawn here with the glyphs the reader knows: what QEMU shows
before the machine draws anything; an empty screen; a small text screen; the console with a question; a window with a terminal; a picture without
text.

  1. The film is made: exit 0, film.mp4 in the report, "film" in run.json without an error,
     and the site takes it (site/film.py). It begins with the first picture that is
     neither QEMU's nor empty, each picture is shown for as long as it was on the screen, a smaller one stands
     in the middle, the entries are the parts of the recording at their seconds, and the log
     says at which second each was found and what was read there.
     --stills prints pictures of the film, and none of a question for a secret. The poster is
     the picture of the recorder at the first of its parts; without one the film stands.
  2. No film, exit 0, the reason in run.json, the results of the tests kept and no file left:
     the recorder gave a reason; it never ran; a part whose text is not in the film (a film
     that got stuck before it); a part without a text whose picture is another one in the
     film; a damaged picture; an encoder that fails; a film over the bound.
  3. The reader: every character of the glyph file, plain and bold, light on dark and dark on
     light; what is no letter; the last line; a secret in a text, whole, in part, over two
     rows; PPM pictures, whole and cut short.
  4. The recorder: the keys of what is typed; the button found on a picture of the question
     before leaving, and none on other pictures; a secret that shows in a picture, on the
     console or on the serial line stops the recording, and its words do not repeat it; the
     launcher after the passphrase is the login, and a question before it is none; the launcher
     of the session is found with a program started before in its box, and without; the
     parts of the film are each recorded once, in the order of the list.
  5. The secrets: a made-up machine asks for them on its console, and the real recorder types them
     (the film itself types the passphrase only).
     Without an echo the film stands still on each question while its secret is typed, and the
     time goes on. With an echo (of every character; of characters the reader takes for others;
     of one character; after Enter; a message of the kernel) there is no film, no picture with
     it is in frames.bin, and nothing of the screen is printed; nor when the entry fails, or
     when a later part does not come with the console of the entry still there.
     A message that comes after one of the two questions: the machine is started again, and
     there is a film if the next start is quiet; none after three, and the log says in numbers
     what differed. A screen that is only drawn anew is waited for.
  6. test/film-record.sh without the installed disk leaves the reason.
Prints one `ok`/`FAIL` line per check; exits 1 if any failed.
"""
import base64
import contextlib
import importlib.util
import io
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import types
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
sys.path[:0] = [HERE, os.path.join(ROOT, "site")]
import film as sitefilm  # noqa: E402
import film_read  # noqa: E402
import film_record  # noqa: E402

W, H, FPS = 1280, 800, 15
BLACK, GREY, NIGHT, LIGHT, ACCENT = (0, 0, 0), (170, 170, 170), (0x15, 0x17, 0x1C), (0xE8, 0xE8, 0xE8), (0x6F, 0xB1, 0xFF)
AREA = [212, 110, 800, 525]

fails = 0


def check(desc, cond, detail=""):
    global fails
    if cond:
        print(f"ok   - {desc}")
    else:
        print(f"FAIL - {desc}" + (f": {detail}" if detail else ""))
        fails += 1


class Picture:
    def __init__(self, width=W, height=H, colour=BLACK):
        self.width, self.height = width, height
        self.pixels = bytearray(bytes(colour) * (width * height))

    def box(self, x, y, w, h, colour):
        for row in range(y, y + h):
            start = (row * self.width + x) * 3
            self.pixels[start : start + w * 3] = bytes(colour) * w

    def text(self, x, y, text, font="console", colour=GREY, bold=False):
        w, h = film_read.CELLS[font]
        for n, c in enumerate(text):
            bits = GLYPHS[font + ("-bold" if bold else "")].get(c, 0)
            for i in range(w * h):
                if bits >> (w * h - 1 - i) & 1:
                    at = ((y + i // w) * self.width + x + n * w + i % w) * 3
                    self.pixels[at : at + 3] = bytes(colour)
        return self

    def get(self):
        return self.width, self.height, bytes(self.pixels)


def read_glyphs():
    """{font as the file names it: {character: bits}}"""
    fonts = {}
    with open(film_read.GLYPHS, encoding="utf-8") as f:
        for line in f:
            if line.strip() and not line.startswith("#"):
                font, code, bits = line.split()
                fonts.setdefault(font, {})[chr(int(code, 16))] = int(bits, 16)
    return fonts


GLYPHS = read_glyphs()


def placeholder():
    """What QEMU shows until the machine uses its display."""
    return Picture(640, 480).text(18 * 8, 14 * 16, "Guest has not initialized the display (yet).")


def pictures():
    """[(the second it came, the picture)]"""
    small = Picture(640, 400).text(0, 16, "a small text screen")
    console = Picture().text(0, 0, "[  OK  ] a line of the boot").text(0, 32, "Please enter passphrase for /dev/vda2: ")
    window = Picture(colour=NIGHT)
    window.box(200, 100, 824, 545, ACCENT)
    window.box(202, 102, 820, 541, NIGHT)
    window.text(AREA[0], AREA[1], "~ $ vw run services", "terminal", LIGHT)
    window.text(AREA[0], AREA[1] + 21, "services 3/40 rows  /net", "terminal", LIGHT, bold=True)
    plain = Picture(colour=(40, 90, 200))
    plain.box(300, 200, 500, 300, (240, 240, 240))
    return [(0.0, placeholder()), (0.3, Picture()), (0.62, small), (1.4, console), (3.0, window), (5.2, plain)]


STEPS = [
    {"id": "passphrase", "title": "The question", "at": 1.4, "font": "console", "area": None, "text": r"[Ee]nter passphrase for \S+:"},
    {"id": "filter", "title": "The services", "at": 3.5, "font": "terminal", "area": AREA, "text": r"services \d+/\d+ rows +/net"},
    {"id": "page", "title": "The page", "at": 5.2, "font": "console", "area": None, "text": ""},
]


def recording(where, steps=STEPS, end=6.4, damage=False):
    os.makedirs(where)
    frames, at = [], 0
    with open(os.path.join(where, "frames.bin"), "wb") as f:
        for second, picture in pictures():
            data = zlib.compress(bytes(picture.pixels), 1)
            f.write(b"\0" * len(data) if damage and second > 4 else data)
            frames.append([second, at, len(data), picture.width, picture.height])
            at += len(data)
    with open(os.path.join(where, "record.json"), "w", encoding="utf-8") as f:
        json.dump({"width": W, "height": H, "fps": FPS, "seconds": end, "frames": frames, "steps": steps}, f)
    return where


RUN = {"commit": "0" * 40, "pass": True, "ci": {"tests": [{"cmd": "test/one.sh", "result": "pass"}]}}


def report(where):
    os.makedirs(where)
    with open(os.path.join(where, "run.json"), "w", encoding="utf-8") as f:
        json.dump({**RUN, "film": {"format": 2, "error": "not made"}}, f)
    return where


def make(ci_film, where, source, env=None):
    """ci-film.py on a recording: (exit status, what it printed, run.json, the report)."""
    where = report(where)
    r = subprocess.run([sys.executable, os.path.join(HERE, "ci-film.py"), where, source], capture_output=True, text=True,
                       env={**os.environ, "GITHUB_STEP_SUMMARY": "", **(env or {})}, check=False)
    return r.returncode, r.stdout + r.stderr, ci_film.load_json(os.path.join(where, "run.json"), {}), where


def test_film(tmp, ci_film):
    rc, said, run, where = make(ci_film, os.path.join(tmp, "good"), recording(os.path.join(tmp, "rec")))
    film, path = run.get("film", {}), os.path.join(where, "film.mp4")
    check("the film is made: exit 0, film.mp4, no error in run.json, the rest of run.json as it was",
          rc == 0 and os.path.isfile(path) and "error" not in film and {k: v for k, v in run.items() if k != "film"} == RUN, said[-600:])
    if not os.path.isfile(path):
        return
    problems = sitefilm.film_problems(run, film, path)
    check("the site takes it: H.264, its index first, 1280x800, the recorded size, checksum and duration",
          problems == [] and (film["width"], film["height"], film["format"]) == (W, H, 2), str(problems))
    # From 0.62 s, where the first picture came that is neither QEMU's nor empty, to 6.4 s.
    check("it lasts as long as the screen was used, from the first picture the machine drew itself",
          film["frames"] == 87 and abs(film["seconds"] - 87 / FPS) < 0.05, f"{film['frames']} frames, {film['seconds']} s")
    # Frame 12 is the first at or after 0.78 s, 36 at or after 2.38 s, 69 at or after 4.58 s.
    check("its entries are the parts of the recording, at the frames that show them first",
          [(i["id"], i["kind"], i["start"]) for i in film["items"]] ==
          [("passphrase", "step", 0.8), ("filter", "step", 2.4), ("page", "step", 4.6)], str(film["items"]))
    check("the log says at which second each part was found and what was read there",
          "0.8 s  The question  (read: enter passphrase for /dev/vda2:)" in said
          and "2.4 s  The services  (read: services 3/40 rows /net)" in said
          and re.search(r"4\.6 s  The page  \(the picture of the recorder, \d\.\d\d of 255 apart\)", said), said[-900:])
    check("without a part for the poster there is none, a note says so, and the film is as good",
          "poster" not in film and any(n.startswith("no poster: ") for n in film["notes"]) and sorted(os.listdir(where)) == ["film.mp4", "run.json"], str(film["notes"]))
    exe = ci_film.find_ffmpeg()[0]
    made = dict((s, p.get()) for s, p in pictures())
    for number, want, what in ((0, 0.62, "the smaller one in the middle"), (11, 0.62, "it to its end"), (12, 1.4, "the console"),
                               (35, 1.4, "the console to its end"), (36, 3.0, "the window"), (68, 3.0, "the window to its end"),
                               (69, 5.2, "the picture without text"), (86, 5.2, "that one to the end")):
        w, h, pixels = made[want]
        if (w, h) != (W, H):
            whole = Picture()
            for y in range(h):
                start = ((y + (H - h) // 2) * W + (W - w) // 2) * 3
                whole.pixels[start : start + w * 3] = pixels[y * w * 3 : (y + 1) * w * 3]
            pixels = bytes(whole.pixels)
        seen = ci_film.film_frame(exe, path, number, FPS, (W, H))
        differs = ci_film.apart(seen, (W, H, pixels))
        others = min(ci_film.apart(seen, p) for s, p in made.items() if s != want and p[0] == W)
        check(f"frame {number} of the film shows {what}", differs < 1.5 and differs < others, f"{differs:.2f}, others from {others:.2f}")
    seen = ci_film.film_frame(exe, path, 80, FPS, (W, H))[2]
    colours = [tuple(seen[(y * W + x) * 3 :][:3]) for x, y in ((100, 100), (500, 300))]
    check("the colours are those of the screen", all(abs(a - b) <= 4 for c, want in zip(colours, ((40, 90, 200), (240, 240, 240)))
                                                      for a, b in zip(c, want)), str(colours))


def test_poster(tmp, ci_film):
    """The first picture of the film, and the one the page shows before it is played."""
    source = recording(os.path.join(tmp, "rec3"), [STEPS[0], {**STEPS[1], "id": "processes"}, {**STEPS[1], "id": "services", "at": 3.9}, STEPS[2]])
    rc, said, run, where = make(ci_film, os.path.join(tmp, "poster"), source)
    film, path = run["film"], os.path.join(where, sitefilm.POSTER_NAME)
    check("the poster is made of the first of its parts that the film has, and the site takes it",
          film.get("poster", {}).get("part") == "services" and sitefilm.poster_problems(film, path) == []
          and sitefilm.film_problems(run, film, os.path.join(where, "film.mp4")) == [], f"{film} {said[-300:]}")
    exe = ci_film.find_ffmpeg()[0]
    r = subprocess.run([exe, "-loglevel", "error", "-i", path, "-f", "rawvideo", "-pix_fmt", "rgb24", "-"], capture_output=True, check=False)
    window = dict(pictures())[3.0].get()
    check("it is the picture the recorder took there, every pixel", r.stdout == window[2], r.stderr.decode()[-200:])
    check("its parts are parts of the film in which no secret is typed: the launcher, or a view in the terminal",
          ci_film.POSTER[0] == "launcher" and set(ci_film.POSTER) <= {s for s, _ in film_record.STEPS} - {"passphrase", "login", "login-again"})

    whole = ci_film.Recording(source)
    bound, sitefilm.POSTER_MAX_BYTES = sitefilm.POSTER_MAX_BYTES, 100
    try:
        got = ci_film.make_poster(whole, film, path)
    finally:
        sitefilm.POSTER_MAX_BYTES = bound
    whole.data.close()
    broken = ci_film.make_poster(whole, film, path)
    check("a poster that is too large, or cannot be made, is none, with the reason", got[0] is broken[0] is None and "more than the bound" in got[1] and broken[1],
          f"{got} {broken}")

    whole.picture = lambda n: seen
    said = []
    for seen in (placeholder().get(), Picture().get(), placeholder().text(0, 0, "a line of the machine").get(), window):
        said.append(whole._undrawn(0))
    check("QEMU's words alone and an empty screen are not pictures of the machine; with a line of the machine next to them they are",
          said == [True, True, False, False], str(said))


def test_stills(tmp, ci_film):
    """--stills: the parts of the list, each within its size, and never the question for a secret."""
    where = report(os.path.join(tmp, "stills"))
    steps = [STEPS[0], {**STEPS[1], "id": "services"}, STEPS[2]]
    r = subprocess.run([sys.executable, os.path.join(HERE, "ci-film.py"), "--stills", where, recording(os.path.join(tmp, "rec2"), steps)],
                       capture_output=True, text=True, env={**os.environ, "GITHUB_STEP_SUMMARY": ""}, check=False)
    found = {}
    for part, text in re.findall(r"^ci-film: still (\S+) (\S+)$", r.stdout, re.M):
        found[part] = found.get(part, "") + text
    good = all(len(t) <= ci_film.STILL_MAX and base64.b64decode(t)[:2] == b"\xff\xd8" for t in found.values())
    check("--stills prints a JPEG picture of the parts it is for, and none of a question for a secret",
          r.returncode == 0 and list(found) == ["services", "page"] and good, f"{list(found)} {r.stderr[-300:]}")
    check("the parts it is for are parts of the film, without the passphrase and the login after it",
          set(ci_film.STILLS) <= {s for s, _ in film_record.STEPS} - {"passphrase", "login"} and len(ci_film.STILLS) <= 7)


LIME, INK = (157, 221, 54), (0x1B, 0x1E, 0x25)
STATUS = r"^\[\S+\] +0:agent\* +1:sh"


def status_line(text='[rangos] 0:agent* 1:sh', right='"rangos" 01:07 27-Dec-26'):
    """A terminal window over the whole screen with tmux in it, its status line dark on lime."""
    picture = Picture(colour=NIGHT)
    y = 18 + 35 * 21
    picture.box(20, y, 1240, 21, LIME)
    picture.text(20, y, text, "terminal", INK).text(1260 - 10 * len(right), y, right, "terminal", INK)
    return picture


def test_strong_ground(tmp, ci_film):
    """F102: a part whose text stands on a strong colour, which the encoder makes many of."""
    area = [20, 18, 1240, 764]
    window = Picture(colour=NIGHT).text(20, 18, "rangos:~$ rang session", "terminal", LIGHT)
    step = {"id": "layout", "title": "The layout", "font": "terminal", "area": area, "text": STATUS}

    def source(name, shots, at):
        where, frames = os.path.join(tmp, name), []
        os.makedirs(where)
        with open(os.path.join(where, "frames.bin"), "wb") as f:
            for second, picture in shots:
                data = zlib.compress(bytes(picture.pixels), 1)
                frames.append([second, f.tell(), len(data), W, H])
                f.write(data)
        with open(os.path.join(where, "record.json"), "w", encoding="utf-8") as f:
            json.dump({"width": W, "height": H, "fps": FPS, "seconds": 5.0, "frames": frames, "steps": [{**step, "at": at}]}, f)
        return where

    for number in (30, 37):  # 37: a second that is no whole number of thousandths
        second = round((number - 0.5) / FPS, 3)
        rc, said, run, _ = make(ci_film, os.path.join(tmp, f"lime{number}"), source(f"rec-lime{number}", [(0.0, window), (second, status_line())], second))
        items = run.get("film", {}).get("items", [])
        check(f"a text dark on lime (tmux's status line) that comes at frame {number} is read in the film",
              rc == 0 and [i["start"] for i in items] == [round(number / FPS, 3)] and "(read: [rangos] 0:agent* 1:sh)" in said, said[-600:])

    exe = ci_film.find_ffmpeg()[0]
    r = subprocess.run([exe, "-hide_banner", "-skip_frame", "nokey", "-i", os.path.join(tmp, "lime37", "film.mp4"), "-vf", "showinfo", "-f", "null", "-"],
                       capture_output=True, text=True, check=False)
    got = [round(float(s) * FPS) for s in re.findall(r"pts_time:([\d.]+)", r.stderr)]
    check("a part begins with a key frame, so that a player gets there at once", got == [0, 37], str(got))

    # What is not there is still not found; the log tells the two reasons apart, in numbers.
    gone = source("rec-gone", [(0.0, window), (2.41, status_line()), (2.43, window)], 2.41)
    other = source("rec-other", [(0.0, window), (2.41, status_line("[rangos] 0:agent- 1:sh*"))], 2.41)
    summary = os.path.join(tmp, "summary")
    for name, where, words in (
        ("a text that was gone before a frame was due", gone,
         "does not have the text; the recorder read picture 1, which was gone before a frame was due and has it"),
        ("another text on the lime", other, "does not have the text; it is the one the recorder read"),
    ):
        rc, said, run, _ = make(ci_film, os.path.join(tmp, "not-" + os.path.basename(where)), where, {"GITHUB_STEP_SUMMARY": summary})
        reason = run.get("film", {}).get("error", "")
        check(f"no film: {name}: the log says so without a word of the screen",
              rc == 0 and "does not show the part 'The layout'" in reason and words in said and "agent" not in said and "rangos:" not in said, said[-600:])
        with open(summary, encoding="utf-8") as f:
            told = f.read()
        os.remove(summary)
        check("and that there is no film, with the reason, is a warning of the run and in the summary of the job",
              f"::warning title=No film of this run::{reason}\n" in said and f"**No film of this run:** {reason}\n" in told, told + said[-300:])


def test_none(tmp, ci_film):
    def none(what, reason, source, env=None):
        rc, said, run, where = make(ci_film, os.path.join(tmp, "none"), source, env)
        film = run.get("film", {})
        check(f"no film: {what}: exit 0, the reason is given, the results are kept, no file is left",
              rc == 0 and film.get("format") == 2 and set(film) == {"format", "error"} and re.search(reason, film["error"])
              and {k: v for k, v in run.items() if k != "film"} == RUN and os.listdir(where) == ["run.json"], f"{film} {said[-300:]}")
        shutil.rmtree(where)

    gave = os.path.join(tmp, "gave")
    os.makedirs(gave)
    with open(os.path.join(gave, "record.json"), "w", encoding="utf-8") as f:
        json.dump({"error": "the login did not come on the screen within 60 s"}, f)
    none("the recorder gave a reason", r"^the login did not come on the screen within 60 s$", gave)
    none("the recorder never ran", "was not recorded", os.path.join(tmp, "nowhere"))
    # The parts say that the terminal and the page were there; the film shows the question.
    stuck = [dict(STEPS[0]), {**STEPS[1], "at": 2.0}, {**STEPS[2], "at": 2.9}]
    none("it got stuck at the question", "does not show the part 'The services': its text is not in the frame at 0.8 s",
         recording(os.path.join(tmp, "stuck"), stuck))
    none("a picture of the recording is damaged", "damaged", recording(os.path.join(tmp, "damaged"), damage=True))
    none("there is no encoder", "ffmpeg", os.path.join(tmp, "rec"), {"FILM_FFMPEG": "/nonexistent/ffmpeg"})
    stub = os.path.join(tmp, "stub")
    with open(stub, "w", encoding="utf-8") as f:
        f.write("#!/bin/sh\ncase \"$*\" in *-version*) echo stub;; *-encoders*) echo libx264;;\n"
                "*) echo 'no room in /srv/a/directory/film' >&2; exit 3;; esac\n")
    os.chmod(stub, 0o755)
    none("the encoder fails (and its words name no path of the machine)", r"exit status 3: no room in \(a file\)$",
         os.path.join(tmp, "rec"), {"FILM_FFMPEG": stub})

    good = ci_film.Recording(os.path.join(tmp, "rec"))
    exe = ci_film.find_ffmpeg()[0]
    path = os.path.join(tmp, "other.mp4")
    ci_film.encode(exe, good, path, ci_film.CRF, [0])
    good.picture = lambda n: Picture(colour=(200, 60, 40)).get()
    said = ""
    try:
        with contextlib.redirect_stdout(io.StringIO()):
            ci_film.find_parts(exe, path, good, film_read.Reader(film_read.FILM_CONTRAST))
    except ci_film.FilmError as e:
        said = str(e)
    check("no film: a part without a text whose picture is another one in the film", "'The page'" in said and "another picture" in said, said)
    bound, sitefilm.FILM_MAX_BYTES = sitefilm.FILM_MAX_BYTES, 1000
    notes = []
    try:
        ci_film.render(exe, ci_film.Recording(os.path.join(tmp, "rec")), path, notes)
        said = "it was made"
    except ci_film.FilmError as e:
        said = str(e)
    finally:
        sitefilm.FILM_MAX_BYTES = bound
    check("no film: one over the bound, after two coarser tries", "more than the bound of 1000" in said and len(notes) == 3, f"{said} {notes}")


def test_reader():
    reader = film_read.Reader()
    for font in GLYPHS:
        base, chars = font.partition("-")[0], "".join(sorted(c for c in GLYPHS[font] if "!" <= c <= "~"))
        for colour, ground in ((LIGHT, NIGHT), (BLACK, GREY)):
            picture = Picture(colour=ground).text(0, 0, chars, base, colour, bold=font.endswith("bold"))
            got = reader.lines(picture.get(), base)[0]
            check(f"the reader reads the {len(chars)} characters of {font}, {'light on dark' if colour == LIGHT else 'dark on light'}",
                  len(chars) == 94 and got == chars, got)
    # As the encoder leaves it: a ground of many colours, and a letter that has only one.
    noisy = Picture(colour=LIME)
    for i in range(0, 1200 * 21):
        at = (i // 1200 * W + i % 1200) * 3
        noisy.pixels[at : at + 3] = bytes(c + (i * m) % 13 - 6 for c, m in zip(LIME, (7, 5, 3)))
    text = "".join(sorted(c for c in GLYPHS["terminal"] if "!" <= c <= "~"))
    got = film_read.Reader(film_read.FILM_CONTRAST).lines(noisy.text(0, 0, text, "terminal", INK).get(), "terminal")[0]
    check("the reader reads every character on a ground whose commonest colour is rarer than that of the letter", got == text, got)
    odd = Picture()
    odd.box(0, 0, 4, 8, LIGHT)
    odd.box(4, 8, 4, 8, LIGHT)
    lines = reader.lines(odd.get())
    check("what is no letter is not read as one, and a plain row is empty", lines[0] == film_read.UNKNOWN and lines[1] == "", str(lines[:2]))
    check("the last line is the last with something on it", film_read.last_line(["a", "b", "", " "]) == "b" and film_read.last_line([]) == "")
    secret = "Zq7-made-up-words-xy"
    check("a secret is found whole, in part and over two rows, and not where it is not",
          all(film_read.holds_secret(t, [secret]) for t in (f"a {secret} b", "..made-up-wo..", "... made-up\n-words"))
          and not film_read.holds_secret("made-up is a word", [secret]) and not film_read.holds_secret("anything", ["", secret]))
    ppm = b"P6\n4 2\n255\n" + bytes(range(24))
    refused = 0
    for bad in (ppm[:-1], ppm[:6], ppm.replace(b"P6", b"P5")):
        try:
            film_read.parse_ppm(bad)
        except ValueError:
            refused += 1
    check("a PPM picture is read; one cut short, or of another kind, is refused", film_read.parse_ppm(ppm) == (4, 2, bytes(range(24))) and refused == 3)


class FakeVm:
    def __init__(self, text=""):
        self.said = text

    def text(self):
        return self.said


def test_launcher_of_the_session():
    """The launcher sway shows at its start (T08.15): the box has what was started last from it,
    or a hint. The part of the film is found in both, by the same text."""

    class Looks(film_record.Operator):
        """An operator whose window is there at once, and gone when its key is pressed. The shell
        on its serial line is one that comes late: it answers once somebody has waited for it."""

        def __init__(self, rows):
            picture = Picture(colour=NIGHT)
            for n, row in enumerate(rows):
                picture.text(AREA[0], AREA[1] + 21 * n, row, "terminal", LIGHT)
            super().__init__(FakeVm(), None, types.SimpleNamespace(error=None, latest=(2.0, picture.get()), now=lambda: 2.0))

        def window(self, what, app_id, there=True, name="", timeout=0):
            return {"area": AREA}

        def pause(self, seconds):
            pass

        def move(self, x, y, seconds=0):
            pass

        def key(self, *keys):
            pass

    def session(op, nodes="GPU-LOOKED\n"):
        """session() on a machine whose look at the nodes of the graphics card says <nodes>: (why it stopped, or "", what it said)."""
        said, qemu, answers = io.StringIO(), film_record.qemu, []
        was = qemu.prime, qemu.run_capture
        op.primed = False
        qemu.prime = lambda vm: answers.append(True) or True
        qemu.run_capture = lambda vm, cmd, **how: (nodes if "GPU-LOOKED" in cmd else "", 0) if answers else (None, None)
        try:
            with contextlib.redirect_stdout(said):
                film_record.session(op)
        except film_record.Stuck as e:
            return str(e), said.getvalue()
        finally:
            qemu.prime, qemu.run_capture = was
        return "", said.getvalue()

    recent = "   sway          A tiling Wayland compositor                     program"
    for what, row, enter in (("a program started before", recent, "Enter  run /usr/bin/sway"), ("nothing started yet", "   Type the name of a program.", "")):
        op = Looks([" >", "", row, "", f" {enter:<54}Tab  M-Enter shell"])
        stuck, _ = session(op)
        check(f"sway is up, its launcher with {what} in the box: the part is found", [s["id"] for s in op.steps] == ["session"] and not stuck, stuck)
    # F107: the order of the looks. The shell on the serial line comes late, and the card has its node.
    stuck, _ = session(op)
    check("a shell on the serial line that comes late is waited for before the nodes of the graphics card are looked at", not stuck, stuck)
    stuck, _ = session(op, "GPU: /dev/dri/card0: it should be 226:0, it is none\nGPU-LOOKED\n")
    check("a graphics card without its node: the film stops and names it",
          stuck == "no desktop can start on the graphics card (F107): /dev/dri/card0: it should be 226:0, it is none", stuck)

    def window(*_, **__):
        raise film_record.Stuck("the launcher did not come on the screen")

    op.window = window
    stuck, said = session(op)
    check("no launcher: the film says so, and what runs is in the log", stuck == "the launcher did not come on the screen" and "FILM: the windows of sway: none" in said,
          stuck + said)


def test_recorder(tmp):
    sent = []
    op = film_record.Operator(FakeVm(), lambda command, events: sent.extend(events), None)
    op.type("Ab-2/|\n", pace=0)
    down = [e["data"]["key"]["data"] for e in sent if e["data"]["down"]]
    check("what is typed goes to the machine key by key", down == ["shift", "a", "b", "minus", "2", "slash", "shift", "backslash", "ret"]
          and len(sent) == 2 * len(down), str(down))

    with contextlib.redirect_stdout(io.StringIO()):
        op.found("login", 87.41549, "login:")
    check("a part is kept with the very second of the picture that shows it", op.steps[0]["at"] == round(87.41549, 3), str(op.steps))

    bar = Picture(colour=NIGHT)
    bar.box(0, 768, W, 2, ACCENT)
    for x, w in ((1131, 64), (1207, 56)):
        bar.box(x, 774, w, 20, ACCENT)
        bar.box(x + 2, 776, w - 4, 16, NIGHT)
    found = film_record.find_button(bar.get())
    check("the first button of the question before leaving is found, on no other picture",
          found and 1131 < found[0] < 1195 and 774 < found[1] < 794
          and all(film_record.find_button(p.get()) is None for _, p in pictures() if p.width == W), str(found))

    secret = "k9x2-made-up-words-41"
    shown, typed = Picture().text(0, 0, f"login: {secret}").get(), Picture().text(0, 0, "login: user").get()

    def kept(picture=typed, console="login: user", serial="a boot", secrets=(secret, "another-secret-of-it"), steps=()):
        """What kept_secret says of a recording of one picture: "" if nothing shows."""
        path = os.path.join(tmp, "one.bin")
        with open(path, "wb") as f:
            f.write(zlib.compress(picture[2]))
        op = film_record.Operator(FakeVm(serial), None, None)
        op.steps = list(steps)
        with open(path, "rb") as f:
            op.camera = type("Camera", (), {"file": f, "frames": [[0.0, 0, os.path.getsize(path), W, H]]})
            capture, film_record.qemu.run_capture = film_record.qemu.run_capture, lambda *a, **k: (console, 0)
            try:
                with contextlib.redirect_stdout(io.StringIO()):
                    film_record.kept_secret(op, list(secrets))
            except film_record.Stuck as e:
                return str(e)
            finally:
                film_record.qemu.run_capture = capture
        return ""

    check("a recording without a secret passes", kept() == "", kept())
    said = [kept(picture=shown), kept(console=f"x {secret}"), kept(serial=f"x {secret}")]
    check("a secret on a picture, on the console or on the serial line stops the recording, in words without it",
          all("a secret of the disk is in" in s and not film_read.holds_secret(s, [secret]) for s in said), str(len([s for s in said if s])))
    window = Picture(colour=NIGHT).text(AREA[0], AREA[1], f"~ $ {secret}", "terminal", LIGHT).get()
    part = {"at": 0.5, "font": "terminal", "area": AREA}
    check("nor does one pass that a window of the session shows at a part of the film, which may become the poster",
          kept(picture=window, steps=[part]) and not kept(steps=[part]))
    check("no recording either when the secrets are not known or the console cannot be read", kept(secrets=("", "x")) and kept(console=None))

    # The login after the passphrase (T08.1): the launcher (T08.15), and no question before it.
    def login(*pictures):
        """What login() makes of these pictures, one at each look: (parts, keys, reason)."""
        keys, at = [], [0]
        op = film_record.Operator(FakeVm(), None, None)
        op.pause, op.prime, op.type = lambda seconds: None, lambda: None, lambda text, pace=0: keys.append(text)

        def lines():
            at[0] += 1
            if at[0] > len(pictures) + 5:
                raise film_record.Stuck("no more pictures")
            return at[0], film_read.Reader().lines(pictures[min(at[0], len(pictures)) - 1])

        op.lines = lines
        capture, film_record.qemu.run_capture = film_record.qemu.run_capture, lambda *a, **k: ("what the console has", 0)
        try:
            with contextlib.redirect_stdout(io.StringIO()):
                film_record.login(op)
        except film_record.Stuck as e:
            return [s["id"] for s in op.steps], keys, str(e)
        finally:
            film_record.qemu.run_capture = capture
        return [s["id"] for s in op.steps], keys, ""

    boot = Picture().text(0, 0, "Please enter passphrase for /dev/vda2: ").get()

    def box(over="", clock="10:41", left=""):
        return (Picture(colour=NIGHT).text(0, 0, over, colour=LIGHT).text(200, 160, "> _", colour=LIGHT)
                .text(200, 320, left + "                              Tab  M-Enter shell", colour=LIGHT)
                .text(400, 784, f"agent:off  net:off  bat:n/a  {clock}", colour=LIGHT).get())

    shell = box()
    got = login(boot, shell, shell, box(clock="10:42"))
    check("the launcher that comes after the passphrase is the login, also when the minute changes, and sway is typed into it",
          got == (["login"], ["sway\n"], ""), str(got))
    greeter = Picture(colour=NIGHT).text(560, 304, "Rang OS", colour=LIGHT).text(440, 336, "Username: user", colour=LIGHT).get()
    asked = [login(boot, Picture().text(0, 0, text).get(), shell) for text in ("rangos login: ", "Password: ")] + [login(boot, greeter, shell)]
    check("a question for a name or a password before the launcher stops the recording: nothing is typed and the login is no part of it",
          all(parts == keys == [] and "came on the screen before the launcher" in reason for parts, keys, reason in asked), str(asked))

    # The cursor of a field with a frame around it: there in one picture, gone in the next.
    field = [Picture(colour=NIGHT).text(400, 320, "|  Username: user" + cursor, colour=LIGHT).text(800, 320, "|", colour=LIGHT) for cursor in ("", "_")]
    field.append(Picture(colour=NIGHT).text(400, 320, "|  Username: user", colour=LIGHT).text(800, 320, "|", colour=LIGHT))
    field[2].box(536, 334, 8, 2, LIGHT)
    op, seen = film_record.Operator(FakeVm(), None, None), []
    for picture in field:
        op.lines = lambda picture=picture: (0, film_read.Reader().lines(picture.get()))
        seen.append((op.lines()[1], film_record.rows(op)))
    check("a cursor that blinks inside a row is no change of the screen", seen[0][0] != seen[1][0] and seen[0][0] != seen[2][0]
          and seen[0][1] == seen[1][1] == seen[2][1], str([s for _, s in seen]))

    # F97: a service that writes after the box, over it or beside it.
    late = [box(over=" * a word of a service"), box(left=" [ ok ]")]
    said = [login(boot, shell, shell, picture) for picture in late]
    check("something that comes on the screen after the launcher stops the recording: nothing is typed",
          all(keys == [] and "after the launcher" in reason for _, keys, reason in said), str(said))

    with open(film_record.__file__, encoding="utf-8") as f:
        source = f.read()
    order = re.findall(r'op\.found\("([a-z-]+)"', source)
    check("the recorder looks for each part of the film once, in the order of the list", order == [s for s, _ in film_record.STEPS], str(order))


PASSPHRASE, PASSWORD = "Wq3-made-up-lamp-Il1", "j6X-other-tree-lIO0l"


class Console:
    """A machine that asks for two secrets on its text console, and the connection to it that
    film_record.Qmp is: "screendump" and "input-send-event". echo: what it does with the
    characters of a secret: "" (nothing), "all", "odd" (each a little changed, as a font the
    reader does not know would), "one" (only the third), "late" (all, once Enter is pressed),
    "kernel" (no echo, but a message comes after the question). hang: "passphrase" (nothing
    follows it) or "login" (the launcher does not come). After the passphrase it gives the
    launcher, as the installed system does; the first line typed there asks for the second secret, which the
    film never does: the rule is for every question on the console (answer_password).
    late: the stage ("passphrase", "password") in which a message comes a moment after the
    question, "flicker" for a screen that is black for a moment instead."""

    def __init__(self, echo="", hang="", late=""):
        self.echo, self.hang, self.late, self.looks = echo, hang, late, 0
        self.lock = threading.Lock()
        self.screen, self.row, self.column = Picture(), 49, 0
        self.shift, self.typed, self.stage, self.begun = False, "", "passphrase", time.monotonic()
        self.say("[    1.0] a line of the boot\nPlease enter passphrase for /dev/vda2: ")

    def say(self, text, colour=GREY, odd=False):
        for c in text:
            if c == "\n":
                line = 16 * W * 3
                self.screen.pixels = self.screen.pixels[line:] + bytes(line)
                self.column = 0
                continue
            x, y = self.column * 8, self.row * 16
            self.screen.text(x, y, c, colour=colour)
            if odd and c != " ":  # another letter, or none, to the reader; still ink to an eye
                self.screen.box(x, y + 2, 8, 5, colour)
            self.column += 1

    def pressed(self, c):
        secret = self.stage in ("passphrase", "password")
        if c != "\n":
            self.typed += c
            if not secret:
                self.say(c)
            elif self.echo in ("all", "odd") or (self.echo == "one" and len(self.typed) == 3):
                self.say(c, odd=self.echo == "odd")
            elif self.echo == "kernel" and len(self.typed) == 3:
                self.say("[    2.0] usb")
            return
        typed, self.typed = self.typed, ""
        if secret and self.echo == "late":
            self.say(typed)
        if self.stage == "passphrase" and self.hang != "passphrase":
            assert typed == PASSPHRASE
            self.say("\nmounted\nstarting\n" + ("" if self.hang == "login" else "Tab  M-Enter shell\n> "))
            self.stage = "command"
        elif self.stage == "command":
            self.say("\nPassword: ")
            self.stage = "password"
        elif self.stage == "password":
            assert typed == PASSWORD
            self.say("\nWelcome\nrangos:~$ ")
            self.stage = "shell"

    def __call__(self, command, filename="", events=()):
        with self.lock:
            if command == "screendump":
                shown = Picture()
                self.looks += self.stage == ("passphrase" if self.late == "flicker" else self.late)
                if self.looks == 3 and self.late != "flicker":
                    self.late, self.looks = "", 0
                    self.say("[    2.0] usb 1-2: a new device\n")
                if self.looks != 3 or self.late != "flicker":
                    shown.pixels[:] = self.screen.pixels
                if int((time.monotonic() - self.begun) * 5) % 2:  # the cursor blinks
                    shown.box(self.column * 8, self.row * 16 + 14, 8, 2, GREY)
                with open(filename, "wb") as f:
                    f.write(b"P6\n%d %d\n255\n" % (W, H) + shown.pixels)
            for event in events:
                key, down = event["data"]["key"]["data"], event["data"]["down"]
                if key == "shift":
                    self.shift = down
                elif down:
                    names = film_record.SHIFTED if self.shift else film_record.NAMED
                    self.pressed(next((c for c, name in names.items() if name == key), key))


def answer_password(op):
    """The first part after the login: the question for the password of the user."""
    question = r"^Password:"
    _, asked = op.asked("the question for the password", question, "the password of the user")
    op.secret(asked, question, PASSWORD)
    op.wait("the prompt of the shell", r"[$#]" + film_record.REST, last=True)


def record(tmp, machine, parts=answer_password, takes=1):
    """main of the recorder with that machine (or what makes one for each start of it, takes at
    most), up to the shell: (exit status, what it printed,
    record.json, every picture that was put into frames.bin). The parts after the login are
    taken as done, but for the first: that is what `parts` does."""
    out = tempfile.mkdtemp(dir=tmp)
    kept, real = [], zlib.compress
    names = {"session": parts, "terminal": lambda op: None, "layout": lambda op: None,
             "launcher": lambda op: None, "browser": lambda op: None, "leave": lambda op, user: op.pause(0.3)}
    before = {name: getattr(film_record, name, None) for name in names}
    # Every picture that goes into frames.bin is compressed first, by nothing else.
    fake = type("zlib", (), {"compress": staticmethod(lambda data, level: kept.append(bytes(data)) or real(data, level)),
                             "decompress": staticmethod(zlib.decompress)})
    vm = type("Vm", (), {"text": lambda self: "a boot", "close": lambda self: None})
    qemu = type("qemu", (), {"Vm": staticmethod(lambda *a, **k: vm()), "run_capture": staticmethod(lambda *a, **k: ("what the console has", 0)),
                             "prime": staticmethod(lambda vm: True),
                             "secret_from": staticmethod({"PASSPHRASE_FILE": PASSPHRASE, "LOGIN_PASS_FILE": PASSWORD}.get)})
    modules = {"zlib": fake, "qemu": qemu, "Qmp": lambda path: machine if isinstance(machine, Console) else machine(),
               "SLOW": 0.05, "STILL": 6, "SETTLE": 40, "TAKES": takes}
    before |= {name: getattr(film_record, name) for name in modules}
    said = io.StringIO()
    os.environ["LOGIN_USER"] = "user"
    try:
        for name, value in {**names, **modules}.items():
            setattr(film_record, name, value)
        with contextlib.redirect_stdout(said):
            rc = film_record.main("none", out)
    finally:
        for name, value in before.items():
            setattr(film_record, name, value)
    with open(os.path.join(out, "record.json"), encoding="utf-8") as f:
        made = json.load(f)
    return rc, said.getvalue(), made, kept, os.listdir(out)


def beside(picture, text):
    """Whether a picture has anything after a question but its cursor (a line of one colour
    in the cell after the blank). None if the question is not on the picture."""
    want, end = Picture(len(text) * 8, 16).text(0, 0, text).pixels, len(text) * 24
    for row in range(H // 16):
        lines = [picture[y * W * 3 : (y + 1) * W * 3] for y in range(row * 16, row * 16 + 16)]
        if b"".join(line[:end] for line in lines) == want:
            return any(any(line[end : end + 24]) or any(line[end + 48 :]) or line[end + 24 : end + 48] != line[end + 24 : end + 27] * 8
                       for line in lines)
    return None


def test_secrets(tmp):
    questions = ("Please enter passphrase for /dev/vda2:", "Password:")
    rc, said, made, kept, _ = record(tmp, Console())
    check("the secrets: without an echo there is a recording", rc == 0 and "error" not in made, said)
    if "error" not in made:
        ends = [f[0] for f in made["frames"]] + [made["seconds"]]
        still = []
        for question in questions:
            # For how long the last picture with nothing below the question stands.
            alone = [n for n, p in enumerate(kept) if beside(p[-16 * W * 3 :].rjust(len(p), b"\1"), question) is False]
            still.append(ends[alone[-1] + 1] - ends[alone[-1]] if alone else 0)
        # 20 characters, each held for 0.02 s and followed by at least as much.
        check("the film stands still on each question while its secret is typed, and its time goes on",
              all(s > 0.8 for s in still) and made["seconds"] > sum(still) and ends == sorted(ends), f"{still} {made['seconds']}")
        check("no recorded picture has anything after a question", all(not beside(p, q) for p in kept for q in questions))

    off = "it could not be shown that the passphrase of the disk stays off the screen"
    for echo, what in (("all", "every character"), ("odd", "characters the reader takes for others"), ("one", "one character"),
                       ("late", "every character, once Enter is pressed"), ("kernel", "a message of the kernel, which may be an echo")):
        rc, said, made, kept, files = record(tmp, Console(echo=echo))
        check(f"an echo of the passphrase ({what}): no film, and the reason says only that",
              rc == 1 and made == {"error": off} and files == ["record.json"], str(made)[:300])
        check(f"an echo of the passphrase ({what}): no such picture was put into frames.bin",
              kept and not any(beside(p, questions[0]) for p in kept), str(sum(bool(beside(p, questions[0])) for p in kept)))
        check(f"an echo of the passphrase ({what}): nothing of the screen is printed",
              "enter passphrase" not in said and "a line of the boot" not in said, said)

    machine = Console()
    machine.pressed = lambda c, real=machine.pressed: (setattr(machine, "echo", "odd" if machine.stage == "password" else ""), real(c))
    rc, said, made, kept, files = record(tmp, machine)
    check("an echo of the password: no film, no such picture, nothing of the screen printed",
          rc == 1 and made == {"error": off.replace("passphrase of the disk", "password of the user")} and files == ["record.json"]
          and not any(beside(p, questions[1]) for p in kept) and "rangos" not in said, f"{str(made)[:300]} {said}")

    for late, what in (("passphrase", "the passphrase of the disk"), ("password", "the password of the user")):
        starts = [Console(late=late), Console()]
        rc, said, made, kept, files = record(tmp, lambda: starts.pop(0), takes=3)
        check(f"a message after the question for {what}: the machine is started once more, and there is a film",
              rc == 0 and starts == [] and "error" not in made and len(made["steps"]) == 2 and "take 2 of 3" in said
              and sorted(files) == ["frames.bin", "record.json"], f"{str(made)[:200]} {said}")
        numbers = re.search(r"in numbers: (.*)", said)
        check("and the log says in numbers what differed, without the text", numbers and "scrolled by 1 rows" in numbers[1]
              and re.search(r"now on row 48, with \d\d cells after it that are not empty", numbers[1]) and "usb" not in said, said)
    starts = [Console(late="passphrase") for _ in range(4)]
    rc, said, made, _, files = record(tmp, lambda: starts.pop(0), takes=3)
    check("a message at every start: no film after three", rc == 1 and len(starts) == 1 and made == {"error": off} and files == ["record.json"], said)
    rc, said, made, _, _ = record(tmp, Console(late="flicker"))
    check("a screen that is black for a moment after the question is waited for", rc == 0 and "error" not in made
          and "changed" in said, said)
    starts = [Console(), Console(late="passphrase"), Console()]
    os.environ["FILM_MORE_STARTS"] = "2"
    try:
        rc, said, made, _, files = record(tmp, lambda: starts.pop(0))
    finally:
        del os.environ["FILM_MORE_STARTS"]
    check("more starts after the film are counted, and change nothing in it", rc == 0 and starts == [] and len(made.get("steps", [])) == 2
          and sorted(files) == ["frames.bin", "record.json"] and "1 of 2 more starts came to the login" in said, said)
    check("the machine is started three times at most", film_record.TAKES == 3)

    op = film_record.Operator(FakeVm(), None, type("Camera", (), {"now": lambda self: 100.0})())
    op.asked_at, op.primed = (4.5, 8.0), True
    # The clock of the kernel began at 3.0 s of the film: its question came at 1.5 s.
    texts = {"cat /proc/uptime": "97.00 12.0\n", "dmesg -r": "<6>[    1.000000] a\n<6>[    1.700000] b\n<4>[    2.500000] c\n<6>[    5.100000] d\n"}
    capture, film_record.qemu.run_capture = film_record.qemu.run_capture, lambda vm, cmd, timeout: (texts[cmd], 0)
    said = io.StringIO()
    try:
        with contextlib.redirect_stdout(said):
            film_record.beside_the_question(op)
    finally:
        film_record.qemu.run_capture = capture
    check("the log says how many lines of the kernel the question was spared", "4 lines to say, 2 of them while the question for the "
          "passphrase stood (0.2 to 1.0 s after it came), 0 of them important" in said.getvalue(), said.getvalue())

    rc, said, made, _, _ = record(tmp, Console(hang="passphrase"))
    check("a failure during the entry says which step it was, and prints nothing of the screen",
          rc == 1 and "the passphrase of the disk" in made["error"] and "asks for its passphrase" in said and "a line of the boot" not in said, said)
    rc, said, made, _, _ = record(tmp, Console(hang="login"))
    check("nor does a later one while the console of the entry is on the screen",
          rc == 1 and "the launcher of the user did not come" in made["error"] and "a line of the boot" not in said and "mounted" not in said, said)

    def later(op):
        op.area = [0, 0, W, H]  # it believes to look at a window, but the session has ended
        raise film_record.Stuck("the terminal did not come")

    rc, said, made, _, _ = record(tmp, Console(), later)
    check("nor one after the login that finds that console again", rc == 1 and made == {"error": "the terminal did not come"}
          and "what the screen shows" not in said, said)
    bad = Console()
    bad.pressed = lambda c: (_ for _ in ()).throw(RuntimeError(f"no such key: {c}"))
    rc, said, made, _, _ = record(tmp, bad)
    check("an error of the machine during the entry does not name the key", made == {"error": "the passphrase of the disk could not be typed"}
          and "no such key" not in said, said)


def test_wrapper(tmp):
    place = os.path.join(tmp, "place")
    os.makedirs(os.path.join(place, "test"))
    shutil.copy(os.path.join(HERE, "film-record.sh"), os.path.join(place, "test"))
    r = subprocess.run([os.path.join(place, "test", "film-record.sh")], capture_output=True, text=True, check=False)
    try:
        with open(os.path.join(place, "out", "film", "record.json"), encoding="utf-8") as f:
            said = json.load(f)
    except (OSError, ValueError) as e:
        said = {"none": str(e)}
    check("test/film-record.sh without the installed disk: exit 1, and the reason for the page",
          r.returncode == 1 and "was not built in this run" in said.get("error", ""), f"{said} {r.stderr[-200:]}")


def main():
    if len(sys.argv) != 1:
        print(f"usage: {sys.argv[0]}", file=sys.stderr)
        return 2
    r = subprocess.run([os.path.join(HERE, "film-setup.sh")], check=False)
    check("test/film-setup.sh installs the encoder", r.returncode == 0)
    spec = importlib.util.spec_from_file_location("ci_film", os.path.join(HERE, "ci-film.py"))
    ci_film = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(ci_film)
    with tempfile.TemporaryDirectory(prefix="film-test") as tmp:
        test_film(tmp, ci_film)
        test_poster(tmp, ci_film)
        test_stills(tmp, ci_film)
        test_strong_ground(tmp, ci_film)
        test_none(tmp, ci_film)
        test_reader()
        test_launcher_of_the_session()
        test_recorder(tmp)
        test_secrets(tmp)
        test_wrapper(tmp)
    print(f"film-test: {fails} failure(s)" if fails else "film-test: all checks passed")
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
