#!/usr/bin/env python3
"""Makes the film of a CI run (F69): one MP4 file that shows every test of the list in the
terminal it ran in, then the graphical smoke test, then the table of the results.

Usage: test/ci-film.py <report_dir>

<report_dir> is the report of the run after test/ci-collect.py (out/report): run.json, the
recordings test/ci-list.py made (casts/index.json and casts/<NN>.cast, asciicast v2), the
screenshots of the graphical smoke test. Writes <report_dir>/film.mp4 and the object
"film" of run.json (site/film.py describes it). The film is rendered, not recorded: each
recording is replayed through a terminal emulator (pyte), each state of the screen is
drawn (Pillow, DejaVu Sans Mono; the lines of boxes and the blocks are drawn as shapes, so
that they join from cell to cell), and the frames go to an encoder (ffmpeg, H.264 in an
MP4, yuv420p, its index first). Nothing here takes the time the run took.

What is in the film, in order:
  - a card that says what it is: the run, its result, and how its time was made shorter;
  - per test, in the order they ran: a card (the command, its result, its counts, what it
    took), then the terminal as the test drew it. A bar on top says which test it is, the
    checks counted so far and the time of the run; a green or red mark stands left of each
    row that starts with `ok` or `FAIL`. A test whose recording is missing or was cut
    (test/ci-list.py bounds them) has its card all the same, which says so, and its
    entry in the list of the film is marked;
  - the graphical smoke test (test/smoke-desktop.sh): a card, then the recording of its
    session (F68, below), which begins when sway is up: the boot and the unlocking of the
    disk are on the serial console and are not shown, and the card says so. Without a
    recording its pictures, the ones run.json lists under "images" (PICTURE_SECONDS each,
    with the caption run.json gives, else the name of the file);
  - the table of the results.

The time of the film. A run is mostly waiting, and most of its output comes in bursts.
  - a silence of PAUSE_REAL seconds or more is IDLE_CAP seconds of film: long enough to
    read the lines that came last, which stay on the screen for it;
  - shorter gaps run SPEED times faster;
  - a row of the terminal takes at least 1/LINE_RATE seconds: a screen of 36 rows scrolls
    away in more than a second, however fast the test printed it. A `FAIL` line holds the
    film for FAIL_HOLD seconds, and the last screen of a test stays END_HOLD seconds;
  - a test whose part would last more than TEST_MAX seconds is made that long by running
    all of the above faster, and the tests together are held to TESTS_MAX the same way.
    The cards and the bar say the factors, so that nobody takes the film for real time.

The recording of the graphical session (F68; test/smoke-recorder-guest.sh makes it inside
the guest, test/qemu.py names it in run.json). When run.json has
    "desktop_film": {"file": "<name>.mp4", "caption": "<a sentence>"}
and that file is in <report_dir> (a plain lower-case name ending in .mp4, .webm or .mkv,
anything ffmpeg decodes), it is shown in place of the pictures: scaled to the frame,
without sound, at its own pace up to DESKTOP_FILM_MAX seconds and evenly faster beyond.
The pictures are shown instead, and "notes" of the film says why, when it cannot be
decoded to its end, when nothing moves in it (a recorder that saw a dead screen), or when
run.json has "desktop_film": {"error": "<why there is none>"}; "desktop_film" is then taken
out of run.json. All of its frames are decoded before the first of them, or its card, goes
into the film: a recording is shown whole or not at all. "desktop" of the film says which
of the two is shown: "recording" or "pictures". The log says of a recording how long it is,
how many of its frames differ from the one before, and where in it each of the pictures
is: the pictures are taken by another program during the same session, so finding them is
what shows that the recording is of that session, without anybody looking at it.

What is not in the film: the home directory of whoever ran the tests. A path
/home/<name>/ in the output of a test is shown as /home/user/.

A film that cannot be made never fails the job and never hides the result of the tests:
this script then writes "film": {"format": 1, "error": "<the reason>"} to run.json, says
the reason on stderr and still exits 0. Exit 2 is a usage error.

Needs pyte, Pillow and an ffmpeg with libx264 (test/film-setup.sh installs the pinned
ones into out/film-pkgs, where this script looks first; $FILM_PACKAGES names another
directory, $FILM_FFMPEG another ffmpeg), and the DejaVu Sans Mono fonts ($FILM_FONT_DIR,
else /usr/share/fonts/truetype/dejavu). With $GITHUB_STEP_SUMMARY set, a line about the
film is appended to it.
"""
import contextlib
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import traceback
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
sys.path.insert(0, os.path.join(ROOT, "site"))
import film as sitefilm  # noqa: E402

# Where test/film-setup.sh puts pyte, Pillow and the ffmpeg binary.
PACKAGES = os.environ.get("FILM_PACKAGES") or os.path.join(ROOT, "out", "film-pkgs")
if os.path.isdir(PACKAGES):
    sys.path.insert(0, PACKAGES)

WIDTH, HEIGHT, FPS = 1280, 720, 10
CELL_W, CELL_H, FONT_SIZE = 10, 19, 16
TERM_X, TERM_Y = 40, 34  # where the terminal starts in the frame; the bar is above it

SPEED = 8.0
LINE_RATE = 30.0
PAUSE_REAL = 2.0
IDLE_CAP = 1.0
FAIL_HOLD = 2.0
END_HOLD = 1.0  # the last screen of a test
TEST_MAX = 90.0
TESTS_MAX = 360.0
CARD_SECONDS = 1.5
CARD_ALONE_SECONDS = 3.0  # the card of a test without a recording: it is all there is of it
OPENING_SECONDS = 4.0
PICTURE_SECONDS = 3.0
RESULTS_SECONDS = 6.0
DESKTOP_FILM_MAX = 120.0
# The recording of the session is looked at in frames of this size, in grey. A picture is in
# it if a frame differs from it by SAME_PICTURE steps of 255 at most, on the average over the
# whole frame. Measured on a recording made with the driver of the smoke test: the six
# pictures are 0.05 to 0.33 from their nearest frame, and 17.5 or more from each other (but
# the browser's two, which show the same page).
LOOK_SIZE = (320, 180)
SAME_PICTURE = 1.0
# The frames of the recording wait for the film in a temporary file, compressed, of this
# many bytes at most (over it, the pictures are shown). Measured on that recording: 22 MiB
# for its 20 s, 135 MiB for DESKTOP_FILM_MAX seconds of it (2.9 GiB as they are), and 2 s
# and 10 s to decode and compress them.
HELD_MAX_BYTES = 512 * 1024 * 1024
# The most characters of what another program said that a note of the film quotes.
QUOTE_MAX = 300
CRF = 30
# What the encoder is told. A terminal that scrolls is a picture that moves up by whole
# rows: the search for motion must reach as far as a few rows (four of 19 pixels at most
# between two frames; x264 looks 16 pixels far unless told), and frames predicted from
# both sides only cost here. Measured on the film of run 51827767019: 40.7 MiB with the
# defaults, 12 with the wider search, 6.8 with both (at quality 28; 30 is what is used).
# A key frame holds a whole screen of text, and x264 puts one at every sudden change of the
# picture, which a burst of output is all the time: they were half of the file. So only
# where an entry of the film starts, and every KEY_SECONDS within one. Measured on a film
# made from the log of run 51869683585 (30 tests, 7 min 20 s): 9.9 MiB with a key frame
# every ten seconds and at every sudden change, 5.6 with this, as close to the frames drawn.
# The colours get finer steps than the encoder would give them (chroma_qp_offset): a word
# in green is a few thin strokes, and without key frames it stays as pale as it was first
# encoded.
KEY_SECONDS = 30
X264 = ["-c:v", "libx264", "-preset", "slow", "-profile:v", "high", "-pix_fmt", "yuv420p",
        "-x264-params", "me=umh:merange=96:bframes=0:scenecut=0:chroma_qp_offset=-6",
        "-g", str(FPS * KEY_SECONDS)]

FONT_DIR = "/usr/share/fonts/truetype/dejavu"
# DejaVu 2.37, the files of the fonts-dejavu packages. The packages build the fonts from
# their sources, so two builds of one version are not the same bytes: the builds known
# here are 2.37-8 and 2.37-8build1 (the one the CI runner had on 2026-12-25). Other bytes
# under these names are used all the same and named in "notes": a font is not code, and a
# film with another cut of the same letters is better than none.
FONT_SHA256 = {
    "DejaVuSansMono.ttf": (
        "c805f9436dbc268644c1d9584f01a601a653e028e08fd74b9b949f6cf8304d88",
        "a54dca07c76d6289e717e75e0a58c0128f6d7269ef3faf76417c9d7d3bba37ab",
    ),
    "DejaVuSansMono-Bold.ttf": (
        "3a3c502eeff669a231549e80df9f7c49de109bafe303170409e905d0b31a38fe",
        "2d67eed9b325ee2e69f906ce4f3f6264d5105230a13352c8494daad4f17b12c8",
    ),
}
FONT_NOTE = "is not a build of DejaVu 2.37 known here: the film is drawn with it all the same"

OK_RE = re.compile(r"^ok\s")
FAIL_RE = re.compile(r"^FAIL\b")
PIECE_RE = re.compile(r"[^\n]*\n|[^\n]+")
# Strings a terminal takes and does not show (device control, application command, privacy
# message, start of string), which the emulator would print as text.
HIDDEN_RE = re.compile(r"\x1b[PX^_].*?(?:\x1b\\|\x07)", re.S)
# The home directory of whoever ran the tests (the checkout of a CI runner is under one):
# the film shows it as /home/user (the classes of scripts/privacy-check).
HOST_HOME_RE = re.compile(r"/(?:home|Users)/(?!user/)[A-Za-z0-9_][\w.-]*(?=/)", re.A)
# In the words of another program: escape sequences and control characters, and the path of a
# file (which is one of the machine the film was made on).
CONTROL_RE = re.compile(r"\x1b\[[0-?]*[ -/]*[@-~]|[\x00-\x1f\x7f-\x9f]+")
HOST_PATH_RE = re.compile(r"(?<![\w./:])/[^\s/:'\"]+(?:/[^\s/:'\"]*)*")
PLAIN_NAME_RE = re.compile(r"[0-9a-z][0-9a-z-]*\.(png|mp4|webm|mkv)")

BG = (0x15, 0x17, 0x1C)
FG = (0xE8, 0xE8, 0xE8)
MUTED = (0x8B, 0x93, 0xA1)
BAR = (0x23, 0x27, 0x2F)
GREEN = (0x6E, 0xD4, 0x86)
RED = (0xFF, 0x7B, 0x72)
# The colours of the terminal captures of the site (site/lib.py), by the names pyte gives.
COLOURS = {
    "black": (0x8B, 0x93, 0xA1), "red": RED, "green": GREEN, "brown": (0xE3, 0xB3, 0x41),
    "blue": (0x79, 0xB8, 0xFF), "magenta": (0xD7, 0xA6, 0xFF), "cyan": (0x62, 0xD6, 0xE8),
    "white": FG,
    "brightblack": (0xA4, 0xAC, 0xB9), "brightred": (0xFF, 0xA1, 0x98),
    "brightgreen": (0x8C, 0xE9, 0x9F), "brightbrown": (0xF2, 0xCC, 0x60),
    "brightblue": (0xA5, 0xD0, 0xFF), "brightmagenta": (0xE6, 0xC6, 0xFF),
    "brightcyan": (0x9F, 0xE8, 0xF5), "brightwhite": (0xFF, 0xFF, 0xFF),
}
BACKGROUNDS = {
    "black": (0, 0, 0), "red": (0x7D, 0x1F, 0x1A), "green": (0x1D, 0x5A, 0x2C),
    "brown": (0x6B, 0x52, 0x00), "blue": (0x1D, 0x4F, 0x91), "magenta": (0x5F, 0x3A, 0x8C),
    "cyan": (0x17, 0x61, 0x6D), "white": (0x4A, 0x4F, 0x58),
}


class FilmError(Exception):
    """Why the film cannot be made; the text goes to run.json and to the page."""


# --- the report -----------------------------------------------------------------------------


def load_json(path, default=None):
    try:
        with open(path, encoding="utf-8") as f:
            return json.load(f)
    except (OSError, ValueError):
        return default


def replace_json(path, data):
    """Through a new file renamed over the old one (the files a container left in the
    report belong to root, the directory does not)."""
    tmp = path + ".new"
    with open(tmp, "w", encoding="utf-8") as f:
        json.dump(data, f, indent=2, sort_keys=True)
        f.write("\n")
    os.replace(tmp, path)


def recipe_var(name):
    try:
        with open(os.path.join(ROOT, "recipe.conf"), encoding="utf-8") as f:
            m = re.search(rf'^{name}="?([^"\n#]*)"?', f.read(), re.M)
    except OSError:
        return ""
    return m.group(1).strip() if m else ""


def duration_words(seconds):
    minutes, rest = divmod(int(round(seconds)), 60)
    return f"{minutes} min {rest:02d} s" if minutes else f"{rest} s"


def clock(seconds):
    seconds = int(seconds)
    return f"{seconds // 60}:{seconds % 60:02d}"


def factor(value):
    return f"{value:.1f}".rstrip("0").rstrip(".")


def read_cast(path):
    """(header, [(seconds, kind, text)]) of an asciicast v2 file; lines that are not
    events are left out."""
    header, events = {}, []
    with open(path, encoding="utf-8", errors="replace") as f:
        for number, line in enumerate(f):
            try:
                value = json.loads(line)
            except ValueError:
                continue
            if number == 0 and isinstance(value, dict):
                header = value
            elif (isinstance(value, list) and len(value) == 3 and isinstance(value[0], (int, float))
                  and isinstance(value[1], str) and isinstance(value[2], str)):
                events.append((float(value[0]), value[1], value[2]))
    return header, events


def quoted(text, path=""):
    """What another program said, for the log and a page: one line without control characters,
    the file at `path` by its name and no other path, QUOTE_MAX characters at most."""
    if path:
        text = text.replace(path, os.path.basename(path))
    text = HOST_PATH_RE.sub("(a path)", CONTROL_RE.sub(" ", HIDDEN_RE.sub(" ", text)))
    text = " ".join(text.split())
    return text if len(text) <= QUOTE_MAX else text[: QUOTE_MAX - 1] + "\u2026"


def without_host_homes(events):
    """The events with every /home/<name>/ of their output as /home/user/. A path may
    begin in one event and end in a later one: the whole output is searched, and what
    replaces a path goes where the path begins."""
    output = "".join(text for _, kind, text in events if kind == "o")
    found = [m.span() for m in HOST_HOME_RE.finditer(output)]
    if not found:
        return events
    changed = []
    start = 0  # of the text of this event in the output
    for seconds, kind, text in events:
        if kind == "o":
            end = start + len(text)
            kept, at = "", start
            for a, b in found:
                if b <= start or a >= end:
                    continue
                kept += output[at : max(at, a)] + ("/home/user" if a >= start else "")
                at = min(b, end)
            text = kept + output[at:end]
            start = end
        changed.append((seconds, kind, text))
    return changed


# --- the time of the film -------------------------------------------------------------------


def timeline(events, idle_limit, columns):
    """The steps of one recording: [film seconds, text, real seconds, ok so far, FAIL so
    far], and the film seconds of its end, at the base pace. One step per row of the
    terminal: a line of output, cut every `columns` characters where it is longer (the
    terminal wraps it there; the count takes an escape sequence for text, which only
    makes a step shorter). So the screen never moves by more than a few rows from one
    frame to the next, which is what the eye and the encoder can follow."""
    steps = []
    at = 0.0  # film time
    earliest = 0.0  # of the next step: the row before it must have had its time
    last = 0.0  # recording time of the last event
    removed = 0.0  # real seconds of silence the recording left out so far
    line = ""
    ok = fail = 0
    for seconds, kind, text in events:
        if kind == "m":
            m = re.fullmatch(r"idle ([0-9.]+)", text)
            if m:
                removed += max(0.0, float(m.group(1)) - idle_limit)
            continue
        if kind != "o":
            continue
        gap = max(0.0, seconds - last)
        last = seconds
        at = max(at + (IDLE_CAP if gap >= PAUSE_REAL else gap / SPEED), earliest)
        for piece in PIECE_RE.findall(HIDDEN_RE.sub("", text)):
            line += piece
            hold = 0.0
            if piece.endswith("\n"):
                plain = line.replace("\r", "")
                if OK_RE.match(plain):
                    ok += 1
                elif FAIL_RE.match(plain):
                    fail += 1
                    hold = FAIL_HOLD
                line = ""
            for start in range(0, len(piece), columns):
                row = piece[start : start + columns]
                at = max(at, earliest)
                steps.append([at, row, seconds + removed, ok, fail])
                if row.endswith("\n") or len(row) == columns:
                    earliest = at + 1.0 / LINE_RATE
            earliest = max(earliest, at + hold)
    return steps, max(at, earliest) + END_HOLD


def pace(parts):
    """Holds the parts of the tests (each {"steps", "end"}, at the base pace) to their
    bounds: a test that would last more than TEST_MAX seconds runs faster, and so do all
    of them if together they would last more than TESTS_MAX. Sets "by" (how many times
    faster than the base pace the part runs) and the new "end" of each, moves its steps,
    and returns the factor that applies to all."""
    for p in parts:
        p["by"] = max(1.0, p["end"] / TEST_MAX)
    overall = max(1.0, sum(p["end"] / p["by"] for p in parts) / TESTS_MAX)
    for p in parts:
        p["by"] *= overall
        for step in p["steps"] or []:
            step[0] /= p["by"]
        p["end"] /= p["by"]
    return overall


# --- drawing --------------------------------------------------------------------------------


class Painter:
    """The fonts, the shapes of the characters, and the frames."""

    def __init__(self, notes):
        try:
            import pyte  # noqa: F401 (needed later; a missing package is said here, once)
            from PIL import Image, ImageDraw, ImageFont
        except ImportError as e:
            raise FilmError(f"{e} (test/film-setup.sh installs what the film needs)") from e

        self.Image, self.ImageDraw = Image, ImageDraw
        font_dir = os.environ.get("FILM_FONT_DIR") or FONT_DIR
        self.fonts = {}

        def load(name, size):
            path = os.path.join(font_dir, name)
            if not os.path.isfile(path):
                raise FilmError(f"the font {name} is not in {font_dir} (the package fonts-dejavu-core has it)")
            if size == FONT_SIZE and name in FONT_SHA256 and sitefilm.sha256(path) not in FONT_SHA256[name]:
                notes.append(f"{name} {FONT_NOTE}")
            return ImageFont.truetype(path, size)

        for size in (FONT_SIZE, 15, 20, 30):
            self.fonts[(size, False)] = load("DejaVuSansMono.ttf", size)
            self.fonts[(size, True)] = load("DejaVuSansMono-Bold.ttf", size)
        self.glyphs = {}

    # ... the cells of the terminal

    def glyph(self, ch, bold):
        """The shape of one character in a cell: an image of its coverage."""
        key = (ch, bold)
        mask = self.glyphs.get(key)
        if mask is None:
            mask = self.Image.new("L", (CELL_W, CELL_H), 0)
            draw = self.ImageDraw.Draw(mask)
            if not shape(draw, ch):
                draw.text((0, 0), ch, font=self.fonts[(FONT_SIZE, bold)], fill=255)
            self.glyphs[key] = mask
        return mask

    def row(self, image, draw, y, cells, columns):
        """Draws one row of the terminal: cells is {column: pyte character}."""
        top = TERM_Y + y * CELL_H
        draw.rectangle([0, top, WIDTH - 1, top + CELL_H - 1], fill=BG)
        text = ""
        for x in range(columns):
            char = cells[x]
            data = char.data
            text += data or " "
            fg = colour(char.fg, COLOURS, FG)
            bg = colour(char.bg, {**COLOURS, **BACKGROUNDS}, BG)
            if char.reverse:
                fg, bg = bg, fg
            left = TERM_X + x * CELL_W
            if bg != BG:
                draw.rectangle([left, top, left + CELL_W - 1, top + CELL_H - 1], fill=bg)
            if data and data != " ":
                image.paste(fg, (left, top), self.glyph(data[0], bool(char.bold)))
            if char.underscore:
                draw.line([left, top + CELL_H - 3, left + CELL_W - 1, top + CELL_H - 3], fill=fg)
        if OK_RE.match(text) or FAIL_RE.match(text):
            mark = RED if FAIL_RE.match(text) else GREEN
            draw.rectangle([TERM_X - 20, top + 5, TERM_X - 12, top + CELL_H - 6], fill=mark)

    def bar(self, draw, left, right, right_colour=MUTED):
        """The bar above the terminal."""
        draw.rectangle([0, 0, WIDTH - 1, TERM_Y - 5], fill=BAR)
        font = self.fonts[(15, False)]
        room = WIDTH - 2 * TERM_X - draw.textlength(right, font=font) - 30
        while left and draw.textlength(left, font=self.fonts[(15, True)]) > room:
            left = left[:-2] + "\u2026"
        draw.text((TERM_X, 6), left, font=self.fonts[(15, True)], fill=FG)
        draw.text((WIDTH - TERM_X - draw.textlength(right, font=font), 6), right, font=font, fill=right_colour)

    # ... the cards

    def card(self, lines):
        """A frame of text: lines is [(text, size, bold, colour)], drawn from the left
        margin, the block centred in the height. An empty text is half a line of space."""
        image = self.Image.new("RGB", (WIDTH, HEIGHT), BG)
        draw = self.ImageDraw.Draw(image)
        heights = [int(size * (0.8 if not text else 1.55)) for text, size, _, _ in lines]
        y = max(24, (HEIGHT - sum(heights)) // 2)
        for (text, size, bold, fill), height in zip(lines, heights):
            if text:
                draw.text((96, y), text, font=self.fonts[(size, bold)], fill=fill)
            y += height
        return image

    def picture(self, path, caption):
        """A screenshot, as large as the frame allows above its caption."""
        image = self.Image.new("RGB", (WIDTH, HEIGHT), BG)
        draw = self.ImageDraw.Draw(image)
        with self.Image.open(path) as shot:
            shot = shot.convert("RGB")
            shot.thumbnail((WIDTH - 80, HEIGHT - 80), self.Image.LANCZOS)
            left = (WIDTH - shot.width) // 2
            image.paste(shot, (left, 16))
            draw.rectangle([left - 1, 15, left + shot.width, 16 + shot.height], outline=(0x3D, 0x3D, 0x3D))
        self.caption(draw, caption)
        return image

    def caption(self, draw, text, top=HEIGHT - 52):
        font = self.fonts[(15, False)]
        while text and draw.textlength(text, font=font) > WIDTH - 80:
            text = text[:-2] + "\u2026"
        draw.text(((WIDTH - draw.textlength(text, font=font)) // 2, top + 14), text, font=font, fill=FG)


def colour(name, table, default):
    """The colour pyte names: one of the sixteen, or six hexadecimal digits."""
    if name in table:
        return table[name]
    if isinstance(name, str) and re.fullmatch(r"[0-9a-fA-F]{6}", name):
        return tuple(int(name[i : i + 2], 16) for i in (0, 2, 4))
    return default


# The lines of boxes: per character, the weight of its four arms (left, right, up, down):
# 0 none, 1 light, 2 heavy, 3 double. Rounded corners and dashed lines are drawn as their
# plain forms.
BOX = {}
for _chars, _arms in (
    ("\u2500\u2504\u2508\u254c", (1, 1, 0, 0)), ("\u2501\u2505\u2509\u254d", (2, 2, 0, 0)),
    ("\u2502\u2506\u250a\u254e", (0, 0, 1, 1)), ("\u2503\u2507\u250b\u254f", (0, 0, 2, 2)),
    ("\u250c\u256d", (0, 1, 0, 1)), ("\u2510\u256e", (1, 0, 0, 1)),
    ("\u2514\u2570", (0, 1, 1, 0)), ("\u2518\u256f", (1, 0, 1, 0)),
    ("\u250f", (0, 2, 0, 2)), ("\u2513", (2, 0, 0, 2)), ("\u2517", (0, 2, 2, 0)), ("\u251b", (2, 0, 2, 0)),
    ("\u251c", (0, 1, 1, 1)), ("\u2524", (1, 0, 1, 1)), ("\u252c", (1, 1, 0, 1)), ("\u2534", (1, 1, 1, 0)),
    ("\u253c", (1, 1, 1, 1)),
    ("\u2523", (0, 2, 2, 2)), ("\u252b", (2, 0, 2, 2)), ("\u2533", (2, 2, 0, 2)), ("\u253b", (2, 2, 2, 0)),
    ("\u254b", (2, 2, 2, 2)),
    ("\u2550", (3, 3, 0, 0)), ("\u2551", (0, 0, 3, 3)),
    ("\u2554", (0, 3, 0, 3)), ("\u2557", (3, 0, 0, 3)), ("\u255a", (0, 3, 3, 0)), ("\u255d", (3, 0, 3, 0)),
    ("\u2560", (0, 3, 3, 3)), ("\u2563", (3, 0, 3, 3)), ("\u2566", (3, 3, 0, 3)), ("\u2569", (3, 3, 3, 0)),
    ("\u256c", (3, 3, 3, 3)),
    ("\u2574", (1, 0, 0, 0)), ("\u2575", (0, 0, 1, 0)), ("\u2576", (0, 1, 0, 0)), ("\u2577", (0, 0, 0, 1)),
    ("\u2578", (2, 0, 0, 0)), ("\u2579", (0, 0, 2, 0)), ("\u257a", (0, 2, 0, 0)), ("\u257b", (0, 0, 0, 2)),
):
    for _ch in _chars:
        BOX[_ch] = _arms


def shape(draw, ch):
    """Draws a character that must fill its cell exactly (a line of a box, a block, a
    braille pattern) as a shape; returns False for any other character."""
    code = ord(ch)
    w, h = CELL_W, CELL_H
    cx, cy = w // 2, h // 2
    if ch in BOX:
        for direction, weight in enumerate(BOX[ch]):
            if not weight:
                continue
            # The strokes of an arm, as offsets from the middle, and how far past the
            # middle it goes so that a corner closes.
            strokes, reach = {1: ([(0, 0)], 0), 2: ([(-1, 1)], 1), 3: ([(-2, -2), (2, 2)], 2)}[weight]
            for a, b in strokes:
                draw.rectangle(
                    (
                        [0, cy + a, cx + reach, cy + b],  # left
                        [cx - reach, cy + a, w - 1, cy + b],  # right
                        [cx + a, 0, cx + b, cy + reach],  # up
                        [cx + a, cy - reach, cx + b, h - 1],  # down
                    )[direction],
                    fill=255,
                )
        return True
    if 0x2581 <= code <= 0x2588:  # lower one eighth ... full block
        draw.rectangle([0, h - round(h * (code - 0x2580) / 8), w - 1, h - 1], fill=255)
        return True
    if 0x2589 <= code <= 0x258F:  # left seven eighths ... left one eighth
        draw.rectangle([0, 0, max(0, round(w * (0x2590 - code) / 8) - 1), h - 1], fill=255)
        return True
    if code == 0x2580:
        draw.rectangle([0, 0, w - 1, cy - 1], fill=255)
        return True
    if code == 0x2590:
        draw.rectangle([cx, 0, w - 1, h - 1], fill=255)
        return True
    if 0x2591 <= code <= 0x2593:  # shades
        draw.rectangle([0, 0, w - 1, h - 1], fill=(64, 128, 192)[code - 0x2591])
        return True
    quadrants = {0x2596: 4, 0x2597: 8, 0x2598: 1, 0x2599: 13, 0x259A: 9, 0x259B: 7, 0x259C: 11,
                 0x259D: 2, 0x259E: 6, 0x259F: 14}
    if code in quadrants:  # bits: 1 upper left, 2 upper right, 4 lower left, 8 lower right
        for bit, box in ((1, (0, 0, cx - 1, cy - 1)), (2, (cx, 0, w - 1, cy - 1)),
                         (4, (0, cy, cx - 1, h - 1)), (8, (cx, cy, w - 1, h - 1))):
            if quadrants[code] & bit:
                draw.rectangle(box, fill=255)
        return True
    if 0x2800 <= code <= 0x28FF:  # braille: dots 1-3 and 7 left, 4-6 and 8 right
        for bit, (col, line) in enumerate(((0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2), (0, 3), (1, 3))):
            if (code - 0x2800) & (1 << bit):
                x, y = 2 + col * 5, 2 + line * 4
                draw.rectangle([x, y, x + 1, y + 2], fill=255)
        return True
    return False


# --- the encoder ----------------------------------------------------------------------------


def find_ffmpeg():
    exe = os.environ.get("FILM_FFMPEG")
    if not exe:
        try:
            import imageio_ffmpeg

            exe = imageio_ffmpeg.get_ffmpeg_exe()
        except Exception:  # not installed, or it has no binary for this machine
            exe = shutil.which("ffmpeg")
    if not exe:
        raise FilmError("no ffmpeg (test/film-setup.sh installs the pinned one)")
    try:
        r = subprocess.run([exe, "-hide_banner", "-version"], capture_output=True, text=True, check=False)
        encoders = subprocess.run([exe, "-hide_banner", "-encoders"], capture_output=True, text=True, check=False)
    except OSError as e:
        raise FilmError(f"ffmpeg cannot be run ({exe}): {e.strerror}") from e
    if "libx264" not in encoders.stdout:
        raise FilmError(f"this ffmpeg has no libx264 encoder ({exe})")
    return exe, (r.stdout.split("\n")[0].split(" Copyright")[0] or "ffmpeg")


class Encoder:
    """ffmpeg, fed raw frames; counts them."""

    def __init__(self, exe, path, key_seconds):
        self.frames = 0
        self.log = tempfile.TemporaryFile()
        args = [
            exe, "-hide_banner", "-loglevel", "error", "-y",
            "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{WIDTH}x{HEIGHT}", "-r", str(FPS), "-i", "-",
            "-an", *X264, "-crf", str(CRF),
        ]
        if key_seconds:  # a key frame where each entry starts: the film moves there at once
            args += ["-force_key_frames", ",".join(f"{s:.3f}" for s in key_seconds)]
        args += ["-movflags", "+faststart", "-map_metadata", "-1", "-fflags", "+bitexact", "-f", "mp4", path]
        self.proc = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=self.log, stderr=self.log)

    def write(self, frame, count=1):
        try:
            for _ in range(count):
                self.proc.stdin.write(frame)
        except (BrokenPipeError, OSError):
            raise FilmError(f"ffmpeg stopped: {self.close()}") from None
        self.frames += count

    def abort(self):
        """Stops ffmpeg at once: the film is given up."""
        if self.proc.poll() is None:
            self.proc.kill()
        self.proc.wait()

    def close(self):
        """Ends the file; returns what ffmpeg said if it failed, else ""."""
        try:
            self.proc.stdin.close()
        except OSError:
            pass
        status = self.proc.wait()
        self.log.seek(0)
        said = self.log.read().decode("utf-8", "replace").strip().split("\n")[-1]
        self.log.close()
        return f"exit status {status}: {said}" if status else ""


def frames_of(seconds):
    return max(1, round(seconds * FPS))


# --- the parts of the film ------------------------------------------------------------------


def wrap(text, width, most):
    """text in at most `most` lines of `width` characters, the last one ending in an
    ellipsis if it was cut."""
    lines = [text[i : i + width] for i in range(0, len(text), width)] or [""]
    if len(lines) > most:
        lines = lines[:most]
        lines[-1] = lines[-1][: width - 1] + "\u2026"
    return lines


def play_test(painter, encoder, number, total, test, cast, steps, end, by, size):
    """The terminal of one test, frame by frame."""
    import pyte

    columns, rows = size
    screen = pyte.Screen(columns, rows)
    stream = pyte.Stream(screen)
    image = painter.Image.new("RGB", (WIDTH, HEIGHT), BG)
    draw = painter.ImageDraw.Draw(image)
    real = cast.get("real_seconds") or test.get("seconds") or 0
    pace = f"{factor(SPEED * by)}x, silences cut to {factor(IDLE_CAP / by)} s"
    left = f"{number}/{total}  {test.get('cmd', '?')}"
    shown = None  # what the bar says now
    frame = None
    broken = 0
    position = 0
    ok = fail = 0
    now_real = 0.0
    for n in range(frames_of(end)):
        at = (n + 1) / FPS
        changed = False
        while position < len(steps) and steps[position][0] <= at:
            _, text, now_real, ok, fail = steps[position]
            position += 1
            try:
                stream.feed(text)
            except Exception:  # an escape sequence the emulator trips over: the frame stays
                broken += 1
            changed = True
        if changed or frame is None:
            for y in sorted(screen.dirty):
                if y < rows:
                    painter.row(image, draw, y, screen.buffer[y], columns)
            screen.dirty.clear()
        says = (ok, fail, int(min(now_real, real)))
        if says != shown or frame is None:
            shown = says
            counts = f"ok {ok}" + (f"  FAIL {fail}" if fail else "")
            painter.bar(draw, left, f"{counts}   {clock(says[2])} of {clock(real)}   {pace}",
                        RED if fail else MUTED)
            changed = True
        if changed or frame is None:
            frame = image.tobytes()
        encoder.write(frame)
    return broken


def card_seconds(part):
    return CARD_SECONDS if part["steps"] is not None else CARD_ALONE_SECONDS


def test_card(painter, number, total, test, cast, by, missing=""):
    passed = test.get("result") == "pass"
    lines = [(f"Test {number} of {total}", 15, False, MUTED), ("", 15, False, FG)]
    lines += [(line, 20, True, FG) for line in wrap(str(test.get("cmd", "?")), 84, 4)]
    lines.append(("", 15, False, FG))
    lines.append(("pass" if passed else "FAIL", 30, True, GREEN if passed else RED))
    counts = f"{test.get('ok', 0)} check(s) ok, {test.get('fail', 0)} FAIL"
    took = f"took {duration_words(test.get('seconds') or 0)} in the run"
    lines.append((f"{counts}  \u00b7  {took}", 15, False, FG))
    if by > 1.001:
        lines.append((f"shown {factor(by)} times faster than the other tests: it printed a lot", 15, False, MUTED))
    if missing:
        lines += [("", 15, False, FG), ("Its terminal is not shown: the recording is missing", 20, True, FG)]
        lines += [(line, 15, False, MUTED) for line in wrap(missing, 110, 2)]
        lines.append(("the log of the run has its output", 15, False, MUTED))
    elif cast.get("cut"):
        lines.append(("its recording was cut at the bound; the log has the rest", 15, False, MUTED))
    return painter.card(lines)


def decode_desktop_film(exe, path, seconds, scale, pixels, size):
    """The frames of a video of the graphical session, as raw bytes (`size` per frame, of
    the format `pixels`, after the filter `scale`), at FPS, at its own pace up to
    DESKTOP_FILM_MAX seconds and evenly faster beyond. FilmError after the last of them if
    ffmpeg failed or its output ends inside a frame: only a caller that took them all knows
    that they are whole. One that stops earlier stops ffmpeg, which is no error."""
    by = max(1.0, seconds / DESKTOP_FILM_MAX)
    name = os.path.basename(path)
    with tempfile.TemporaryFile() as log:  # a file: a pipe nobody reads would fill and block ffmpeg
        proc = subprocess.Popen(
            [exe, "-hide_banner", "-loglevel", "error", "-i", path, "-an",
             "-vf", f"setpts=PTS/{by:.6f},fps={FPS},{scale}", "-f", "rawvideo", "-pix_fmt", pixels, "-"],
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=log,
        )
        try:
            frame = proc.stdout.read(size)
            while len(frame) == size:
                yield frame
                frame = proc.stdout.read(size)
            status = proc.wait()
        finally:
            proc.stdout.close()
            if proc.poll() is None:
                proc.kill()
                proc.wait()
        if status:
            log.seek(max(0, log.seek(0, os.SEEK_END) - 4096))
            said = log.read().decode("utf-8", "replace").strip().split("\n")[-1]
            raise FilmError(f"ffmpeg failed while decoding {name}, exit status {status}: {quoted(said, path) or 'no words'}")
        if frame:
            raise FilmError(f"ffmpeg ended inside a frame of {name}: {len(frame)} of {size} bytes")


class HeldFrames:
    """All the frames of a decoder, taken to its end, in a temporary file (HELD_MAX_BYTES).
    Making it raises what the decoder raises, so whoever has one has a whole recording."""

    def __init__(self, frames, name):
        self.lengths = []
        self.bytes = 0
        self.file = tempfile.TemporaryFile()
        try:
            with contextlib.closing(frames):
                for frame in frames:
                    packed = zlib.compress(frame, 1)
                    self.bytes += len(packed)
                    if self.bytes > HELD_MAX_BYTES:
                        raise FilmError(f"the frames of {name} need more than {HELD_MAX_BYTES} bytes")
                    self.file.write(packed)
                    self.lengths.append(len(packed))
            self.file.flush()
        except OSError as e:
            self.close()
            raise FilmError(f"the frames of {name} cannot be kept: {e.strerror}") from e
        except BaseException:
            self.close()
            raise

    def __len__(self):
        return len(self.lengths)

    def __iter__(self):
        self.file.seek(0)
        for length in self.lengths:
            yield zlib.decompress(self.file.read(length))

    def close(self):
        self.file.close()


def open_desktop_film(painter, exe, report, video, pictures, shown_height):
    """Judges the recording of the session before a frame of it goes into the film; returns
    (all of its frames as the film shows them, WIDTH x shown_height; its seconds). FilmError
    with the reason when it is not to be shown."""
    if video.get("error"):
        raise FilmError(quoted(str(video["error"])))
    name = str(video.get("file", ""))
    path = os.path.join(report, name)
    if not PLAIN_NAME_RE.fullmatch(name) or name.endswith(".png") or not os.path.isfile(path):
        raise FilmError(f"desktop_film names {name!r}: not a plain video file name of the report")
    probe = subprocess.run([exe, "-hide_banner", "-i", path], capture_output=True, text=True, check=False)
    m = re.search(r"Duration: (\d+):(\d\d):(\d\d(?:\.\d+)?)", probe.stderr)
    if not m:
        raise FilmError(f"ffmpeg finds no duration in {name}")
    seconds = int(m.group(1)) * 3600 + int(m.group(2)) * 60 + float(m.group(3))
    width, height = LOOK_SIZE
    looks = list(decode_desktop_film(exe, path, seconds, f"scale={width}:{height}:flags=area", "gray", width * height))
    if not looks:
        raise FilmError(f"ffmpeg decodes no frame of {name}")
    moves = sum(1 for before, after in zip(looks, looks[1:]) if before != after)
    print(f"ci-film: recording {name}: {seconds:.1f} s, {os.path.getsize(path)} bytes, {len(looks)} frames at "
          f"{FPS} per second, {moves} of them differ from the one before")
    if not moves:
        raise FilmError(f"nothing moves in {name}: all of its {len(looks)} frame(s) are the same")
    from PIL import ImageChops, ImageStat

    frames_seen = [painter.Image.frombytes("L", LOOK_SIZE, look) for look in looks]
    for picture, _ in pictures:
        try:
            with painter.Image.open(picture) as shot:
                shot = shot.convert("L").resize(LOOK_SIZE, painter.Image.BOX)
        except Exception:  # not a picture: said where the pictures are shown
            continue
        apart, at = min((ImageStat.Stat(ImageChops.difference(shot, seen)).mean[0], n) for n, seen in enumerate(frames_seen))
        print(f"ci-film: recording {name}: {os.path.basename(picture)} is "
              + (f"in it at {at / FPS:.1f} s" if apart <= SAME_PICTURE else "NOT in it")
              + f" (nearest frame {apart:.2f} of 255 apart)")

    started = time.monotonic()
    scale = (
        f"scale={WIDTH}:{shown_height}:force_original_aspect_ratio=decrease,"
        f"pad={WIDTH}:{shown_height}:(ow-iw)/2:(oh-ih)/2:color=0x{BG[0]:02x}{BG[1]:02x}{BG[2]:02x}"
    )
    held = HeldFrames(decode_desktop_film(exe, path, seconds, scale, "rgb24", WIDTH * shown_height * 3), name)
    if len(held) != len(looks):
        held.close()
        raise FilmError(f"ffmpeg gave {len(looks)} frames of {name} the first time and {len(held)} the second")
    print(f"ci-film: recording {name}: all {len(held)} frames decoded for the film in {time.monotonic() - started:.1f} s, "
          f"held in {held.bytes / 1048576:.1f} MiB")
    return held, seconds


def desktop_part(painter, encoder, exe, report, run, notes):
    """The graphical smoke test: a card, then the recording of its session (F68) or its
    pictures. Returns which of the two, "recording" or "pictures", or "" when the run has
    nothing of it."""
    images = run.get("images") if isinstance(run.get("images"), dict) else {}
    pictures = []
    for name in sorted(images):
        path = os.path.join(report, str(name))
        if images[name] and PLAIN_NAME_RE.fullmatch(str(name)) and name.endswith(".png") and os.path.isfile(path):
            info = images[name] if isinstance(images[name], dict) else {}
            pictures.append((path, str(info.get("caption") or name[:-4])))
    video = run.get("desktop_film") if isinstance(run.get("desktop_film"), dict) else None
    steps = run.get("steps") if isinstance(run.get("steps"), dict) else {}
    if not pictures and not video and not steps:
        return ""
    recording = None
    band_height = 52  # of the caption under the recording
    if video:
        try:
            recording, seconds = open_desktop_film(painter, exe, report, video, pictures, HEIGHT - band_height)
        except FilmError as e:
            notes.append(f"the video of the graphical session was not used: {e}")
            del run["desktop_film"]
    failed = sorted(k for k, v in steps.items() if v != "ok")
    lines = [
        ("Graphical smoke test", 15, False, MUTED), ("", 15, False, FG),
        ("test/smoke-desktop.sh", 20, True, FG), ("", 15, False, FG),
    ]
    if steps:
        lines.append(("FAIL" if failed else "pass", 30, True, RED if failed else GREEN))
        lines.append((f"{len(steps) - len(failed)} of {len(steps)} step(s) ok"
                      + (f"  \u00b7  not ok: {', '.join(failed)}" if failed else ""), 15, False, FG))
    else:
        lines.append(("its steps were not recorded", 15, False, MUTED))
    if recording:
        pace_words = "in real time" if seconds <= DESKTOP_FILM_MAX else f"{factor(seconds / DESKTOP_FILM_MAX)} times faster"
        lines += [("", 15, False, FG),
                  (f"Its session as it was recorded, {duration_words(seconds)}, {pace_words}.", 15, False, FG),
                  ("Not shown: the boot and the unlocking of the disk, on the serial console before it.", 15, False, MUTED)]
    encoder.write(painter.card(lines).tobytes(), frames_of(CARD_SECONDS))
    if recording:
        band = painter.Image.new("RGB", (WIDTH, band_height), BG)
        caption = str(video.get("caption") or "The graphical session")
        if seconds > DESKTOP_FILM_MAX:
            caption += f" ({factor(seconds / DESKTOP_FILM_MAX)} times faster)"
        painter.caption(painter.ImageDraw.Draw(band), caption, top=0)
        band = band.tobytes()
        with contextlib.closing(recording):
            for frame in recording:
                encoder.write(frame + band)
        return "recording"
    for path, caption in pictures:
        try:
            frame = painter.picture(path, caption).tobytes()
        except Exception as e:  # not a picture after all
            notes.append(f"the picture {os.path.basename(path)} was not shown: {e}")
            continue
        encoder.write(frame, frames_of(PICTURE_SECONDS))
    return "pictures"


def results_cards(painter, tests, run):
    """The table of the results: one card per 26 tests."""
    cards = []
    passed = sum(1 for t in tests if t.get("result") == "pass")
    steps = run.get("steps") if isinstance(run.get("steps"), dict) else {}
    smoke = ""
    if steps:
        smoke = "  \u00b7  graphical smoke test: " + ("pass" if all(v == "ok" for v in steps.values()) else "FAIL")
    summary = f"{passed} of {len(tests)} test(s) passed{smoke}"
    for first in range(0, max(1, len(tests)), 26):
        page = tests[first : first + 26]
        image = painter.Image.new("RGB", (WIDTH, HEIGHT), BG)
        draw = painter.ImageDraw.Draw(image)
        bold, plain = painter.fonts[(15, True)], painter.fonts[(15, False)]
        draw.text((60, 22), "Results", font=painter.fonts[(20, True)], fill=FG)
        draw.text((60, 52), summary, font=plain, fill=FG if passed == len(tests) else RED)
        y = 88
        columns = ((60, "#"), (100, "test"), (860, "result"), (950, "duration"), (1080, "ok"), (1150, "FAIL"))
        for x, head in columns:
            draw.text((x, y), head, font=bold, fill=MUTED)
        for offset, test in enumerate(page):
            y += 22
            good = test.get("result") == "pass"
            cmd = str(test.get("cmd", "?"))
            cells = (
                str(first + offset + 1), cmd if len(cmd) <= 82 else cmd[:81] + "\u2026",
                "pass" if good else "FAIL", duration_words(test.get("seconds") or 0),
                str(test.get("ok", "")), str(test.get("fail", "")),
            )
            for (x, _), cell, fill in zip(columns, cells, (MUTED, FG, GREEN if good else RED, FG, FG,
                                                              RED if test.get("fail") else FG)):
                draw.text((x, y), cell, font=bold if fill in (GREEN, RED) else plain, fill=fill)
        cards.append(image)
    return cards


# --- the film -------------------------------------------------------------------------------


def render(report, run, path, notes):
    """Writes the film to path; returns what run.json says of it (without the file's own
    size, checksum and measured duration)."""
    tests = run.get("ci", {}).get("tests") if isinstance(run.get("ci"), dict) else None
    tests = [t for t in tests if isinstance(t, dict)] if isinstance(tests, list) else []
    index = load_json(os.path.join(report, "casts", "index.json"), {})
    casts = index.get("casts") if isinstance(index, dict) and isinstance(index.get("casts"), list) else []
    size = (index.get("width") or 120, index.get("height") or 36) if isinstance(index, dict) else (120, 36)
    if not (isinstance(size[0], int) and isinstance(size[1], int) and 0 < size[0] <= 120 and 0 < size[1] <= 36):
        raise FilmError(f"the recordings are of a terminal of {size[0]}x{size[1]}: the frame holds 120x36 at most")
    idle_limit = index.get("idle_limit", 5.0) if isinstance(index, dict) else 5.0
    images = run.get("images") if isinstance(run.get("images"), dict) else {}
    if not tests and not any(images.values()):
        raise FilmError("the run recorded no test and no picture: there is nothing to show")

    # The time of every test first: the opening card says what the film does with it.
    parts = []
    for i, test in enumerate(tests):
        cast = casts[i] if i < len(casts) and isinstance(casts[i], dict) and casts[i].get("cmd") == test.get("cmd") else None
        steps, end, missing = None, 0.0, ""
        if cast and cast.get("missing"):
            missing = str(cast["missing"])
        elif cast:
            try:
                _, events = read_cast(os.path.join(report, "casts", os.path.basename(str(cast.get("file")))))
                steps, end = timeline(without_host_homes(events), idle_limit, size[0])
            except OSError as e:
                missing = f"it cannot be read: {e.strerror}"
        else:
            missing = "the report does not have it"
        if missing:
            notes.append(f"test {i + 1} has no recording: {missing}")
        parts.append({"test": test, "cast": cast or {}, "steps": steps, "end": end, "missing": missing})
    overall = pace(parts)
    real = sum((p["cast"].get("real_seconds") or p["test"].get("seconds") or 0) for p in parts)

    # Where every entry starts, before a frame is made: the encoder puts a key frame there.
    items = [{"kind": "title", "title": "What this film is", "start": 0.0}]
    at = frames_of(OPENING_SECONDS)
    for i, p in enumerate(parts):
        items.append({"kind": "test", "index": i, "title": str(p["test"].get("cmd", "?")),
                      "result": "pass" if p["test"].get("result") == "pass" else "fail", "start": at / FPS})
        if p["missing"] or p["cast"].get("cut"):
            items[-1]["recording"] = "missing" if p["missing"] else "cut"
        at += frames_of(card_seconds(p)) + (frames_of(p["end"]) if p["steps"] is not None else 0)

    exe, encoder_name = find_ffmpeg()
    painter = Painter(notes)
    encoder = Encoder(exe, path, [item["start"] for item in items[1:]])
    try:
        return frames(report, run, notes, tests, parts, overall, real, items, size, exe, encoder_name, painter, encoder)
    except BaseException:
        encoder.abort()
        raise


def frames(report, run, notes, tests, parts, overall, real, items, size, exe, encoder_name, painter, encoder):
    """The frames of the film, in order, into the encoder; returns what render returns."""
    passed = sum(1 for t in tests if t.get("result") == "pass")
    good = bool(run.get("pass"))
    product = recipe_var("PRODUCT_NAME") or "CI"
    run_id = os.environ.get("GITHUB_RUN_ID")
    opening = [
        (f"{product}: the film of a CI run", 30, True, FG),
        ("", 15, False, FG),
        ("  \u00b7  ".join(x for x in (
            f"run {run_id}" if run_id else "", f"commit {str(run.get('commit', ''))[:10]}",
            str(run.get("date", "")).replace("T", " ").replace("Z", " UTC"),
            str(run.get("ci", {}).get("branch") or "") if isinstance(run.get("ci"), dict) else "",
        ) if x), 15, False, FG),
        ("", 15, False, FG),
        ("pass" if good else "FAIL", 30, True, GREEN if good else RED),
        (f"{passed} of {len(tests)} test(s) of the list passed", 15, False, FG),
        ("", 15, False, FG),
        ("This film is not in real time.", 20, True, FG),
        (f"The tests took {duration_words(real)}; here they take {duration_words(sum(p['end'] for p in parts))}.", 15, False, FG),
        (f"Every silence of {factor(PAUSE_REAL)} s or more is cut to {factor(IDLE_CAP / overall)} s, "
         f"the rest runs {factor(SPEED * overall)} times faster,", 15, False, FG),
        (f"and at most {factor(LINE_RATE * overall)} lines of output appear per second.", 15, False, FG),
        ("Each test: a card with its result, then its terminal as it drew it.", 15, False, MUTED),
    ]
    encoder.write(painter.card(opening).tobytes(), frames_of(OPENING_SECONDS))

    broken = 0
    for i, p in enumerate(parts):
        if encoder.frames != round(items[i + 1]["start"] * FPS):
            raise FilmError("the entries of the film do not start where they were planned")
        card = test_card(painter, i + 1, len(parts), p["test"], p["cast"], p["by"] / overall, p["missing"])
        encoder.write(card.tobytes(), frames_of(card_seconds(p)))
        if p["steps"] is not None:
            broken += play_test(painter, encoder, i + 1, len(parts), p["test"], p["cast"], p["steps"],
                                p["end"], p["by"], size)
    if broken:
        notes.append(f"{broken} piece(s) of output the terminal emulator could not take were left out")

    start = encoder.frames / FPS
    desktop = desktop_part(painter, encoder, exe, report, run, notes)
    if desktop:
        items.append({"kind": "desktop", "title": "Graphical smoke test (test/smoke-desktop.sh)", "start": start})
    if tests:
        items.append({"kind": "results", "title": "Results", "start": encoder.frames / FPS})
        for card in results_cards(painter, tests, run):
            encoder.write(card.tobytes(), frames_of(RESULTS_SECONDS))
    said = encoder.close()
    if said:
        raise FilmError(f"ffmpeg failed: {said}")
    return {
        **({"desktop": desktop} if desktop else {}),
        "format": sitefilm.FORMAT, "file": sitefilm.FILM_NAME, "fps": FPS, "frames": encoder.frames,
        "speed": round(SPEED * overall, 2), "line_rate": round(LINE_RATE * overall, 2),
        "idle_cap_s": round(IDLE_CAP / overall, 3), "real_seconds": round(real, 1),
        "encoder": encoder_name, "items": [{**item, "start": round(item["start"], 3)} for item in items],
    }


def shrink(exe, path, notes):
    """Encodes a film that is over the bound again, coarser, up to twice."""
    for crf in (CRF + 5, CRF + 10):
        if os.path.getsize(path) <= sitefilm.FILM_MAX_BYTES:
            return
        smaller = path + ".smaller.mp4"
        r = subprocess.run(
            [exe, "-hide_banner", "-loglevel", "error", "-y", "-i", path, "-an", *X264, "-crf", str(crf),
             "-force_key_frames", "source", "-movflags", "+faststart", "-map_metadata", "-1",
             "-fflags", "+bitexact", "-f", "mp4", smaller],
            capture_output=True, text=True, check=False,
        )
        if r.returncode:
            raise FilmError(f"ffmpeg failed to make the film smaller: {r.stderr.strip().split(chr(10))[-1]}")
        notes.append(f"encoded again at quality {crf} to stay within {sitefilm.FILM_MAX_BYTES} bytes")
        os.replace(smaller, path)
    if os.path.getsize(path) > sitefilm.FILM_MAX_BYTES:
        raise FilmError(
            f"the film is {os.path.getsize(path)} bytes, more than the bound of "
            f"{sitefilm.FILM_MAX_BYTES}, even encoded coarser"
        )


def summarise(text):
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as f:
            f.write(f"### Film of the run\n\n{text}\n\n")


def main():
    if len(sys.argv) != 2 or sys.argv[1].startswith("-"):
        print(f"usage: {sys.argv[0]} <report_dir>", file=sys.stderr)
        return 2
    report = sys.argv[1]
    run_path = os.path.join(report, "run.json")
    run = load_json(run_path)
    if not isinstance(run, dict):
        print(f"ci-film: no run.json in {report}: nothing to add a film to", file=sys.stderr)
        return 0
    started = time.monotonic()
    final = os.path.join(report, sitefilm.FILM_NAME)
    work = os.path.join(report, "film.new.mp4")
    notes = []
    try:
        film = render(report, run, work, notes)
        shrink(find_ffmpeg()[0], work, notes)
        info = sitefilm.mp4_info(work)
        film.update(
            bytes=info["bytes"], sha256=sitefilm.sha256(work), seconds=round(info["seconds"], 3),
            width=info.get("width"), height=info.get("height"),
            render_seconds=round(time.monotonic() - started, 1), notes=notes,
        )
        problems = sitefilm.film_problems(run, film, work)
        if problems:
            raise FilmError(f"the site would not take the film that was made: {problems[0]}")
        os.replace(work, final)
    except Exception as e:  # whatever it is, the run is published without a film
        if not isinstance(e, FilmError):
            traceback.print_exc()
        reason = str(e) if isinstance(e, FilmError) else f"{type(e).__name__}: {e}"
        for leftover in (work, work + ".smaller.mp4", final):
            if os.path.exists(leftover):
                os.remove(leftover)
        run["film"] = {"format": sitefilm.FORMAT, "error": reason}
        replace_json(run_path, run)
        print(f"ci-film: no film: {reason}", file=sys.stderr)
        summarise(f"none: {reason}")
        return 0
    run["film"] = film
    replace_json(run_path, run)
    for item in film["items"]:
        print(f"ci-film: entry {clock(item['start']):>5} ({item['start']:8.3f} s)  {item['kind']:8} {item['title']}"
              + (f"  ({sitefilm.RECORDING_WORDS[item['recording']]})" if "recording" in item else ""))
    for note in notes:
        print(f"ci-film: note: {note}")
    print(
        f"ci-film: pace: silences of {factor(PAUSE_REAL)} s or more cut to {film['idle_cap_s']} s, the rest "
        f"{film['speed']}x, at most {film['line_rate']} lines per second; {film['real_seconds']} s of tests"
    )
    print(
        f"ci-film: {sitefilm.FILM_NAME}: {film['seconds']} s, {film['frames']} frames at {FPS} per second, "
        f"{film['width']}x{film['height']}, {film['bytes']} bytes ({film['bytes'] / 1048576:.2f} MiB), "
        f"sha256 {film['sha256']}, rendered in {film['render_seconds']} s with {film['encoder']}"
    )
    summarise(f"{duration_words(film['seconds'])}, {film['bytes'] / 1048576:.2f} MiB, {len(film['items'])} entries, "
              f"rendered in {film['render_seconds']} s")
    return 0


if __name__ == "__main__":
    sys.exit(main())
