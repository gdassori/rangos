"""Records the film of a run (F80): the installed system in use, on its own screen, as a
person uses it. Runs in the QEMU test container (`qemu.py film <disk> <outdir>`, started by
test/film-record.sh); pure python3 stdlib.

The disk is the DESKTOP=1 test disk (test/mkinstalled.sh: an installation with the desktop,
and what test/film-disk-guest.sh says the product does not bring yet), attached so that nothing written in this
boot stays on it. The machine has a plain VGA screen (`-device VGA`, the kernel's bochs
driver): sway draws on it through the kernel as on a real one, with software rendering, and
its pointer is part of the picture. The picture is taken from outside, with QEMU's
`screendump`, FPS times a second, from the moment the machine is switched on: nothing in the
guest takes part in it. Every key and every movement of the mouse is an event of QEMU's
keyboard and tablet, one at a time, at the pace of a hand; no program is started any other
way, and nothing is cut or sped up.

One thing of this boot is not as on a machine: `os.film=1` on the kernel command line, given
from outside, not on the disk (systemd's stub reads it from the machine's SMBIOS), which
tells the test disk that this is not the smoke test. The rest of the line is what the
installer writes by default (T02.19): `console=tty0` puts the question for the passphrase on
the screen, and `loglevel=4` keeps off it what the kernel says about the devices it is still
finding then. The recorder does not count on that: what the kernel writes at the question all
the same, on a disk with a higher level or because it is an error, is dealt with below.

What is on the screen is read off its pictures (film_read.py). The next key is typed when
the text a person would wait for is there, and each part of the film (STEPS) counts only
when what it is about was read on the screen at a second of the film; the guest is asked for
the place of its windows, and for the title of the browser's. A part that does not come ends
the recording, and there is no film: <outdir>/record.json then says which and why.

Secrets: the passphrase of the disk is typed only when the question for it, which does not
echo, is the last line on the screen (Operator.secret). The password of the user is not typed.
  - From before the first key of a secret until its question has been answered, no picture
    goes into the recording: the film stands still on the one with the question, taken before,
    and its time goes on.
  - The screen is looked at all that time, by its pixels (class Question). After the last
    character and before Enter it has to be, pixel for pixel, the picture that was held, and the
    line of the question empty after it, its cursor aside. After Enter the line has to be seen
    once more, still empty, before pictures are recorded again; and no picture is recorded, up
    to the end, that has the question with anything after it. What cannot be shown empty, an
    echo or a message of the kernel, ends the take, and the log says in numbers what differed.
  - Typing begins when the screen has not changed for a while. If something still comes in
    between at the question, the machine is started again and the film begins
    anew, TAKES times in all; then there is no film, and the reason says only that.
  - From the first key of a secret on, a failure prints what the screen shows only from inside
    a window of the session, never from the text console.
  - A second look, which finds much but proves nothing about a picture, because the reader can
    take one character for another (kept_secret): there is no recording if eight characters
    in a row of either secret are in what the guest wrote on the serial line or holds on its
    console (both are its own text), or are read on a picture of the console.

Writes <outdir>/frames.bin, the pictures that differ from the one before, each compressed,
and <outdir>/record.json: {width, height, fps, seconds, frames: [[second, offset, length,
width, height]], steps: [{id, title, at, font, area, text}]} or {error}. test/ci-film.py
makes the film of them. A recording never decides the result of the smoke test.
"""
import json
import os
import random
import re
import shutil
import socket
import sys
import tempfile
import threading
import time
import zlib

import film_read
import qemu

FPS = 15
WIDTH, HEIGHT = 1280, 800
# The whole recording ends here whatever happens: its parts take under two minutes on a
# machine with KVM. FILM_SLOW (a factor) is for a machine without it, where a person looks
# at a take made for that: it only stretches what is waited for.
SLOW = float(os.environ.get("FILM_SLOW", "1") or 1)
LIMIT = 240 * SLOW
WAIT = 30 * SLOW
FRAMES_MAX_BYTES = 700 * 1024 * 1024
# What may stand after a question of the console: nothing, or its cursor, which is like no letter.
REST = rf"[\s_{film_read.UNKNOWN}]*$"
BOX = r"Tab +M-Enter shell"  # the footer of the launcher's box on the console, whatever is in it
# From the last character of a secret to the picture that must not show it.
ECHO = 0.5
# A secret is typed when nothing but the cursor has changed for STILL seconds, waited for as
# long as SETTLE; and so often at most is the machine started, if a question was disturbed.
STILL, SETTLE, TAKES = 1.5, 10, 3
# The blanks foot leaves around the text of its windows, left and top (`pad` in
# cli/data/session/foot.ini).
PAD = (10, 8)
# Asked for by the browser and shown by it; the smoke test loads the same one.
PAGE, PAGE_TITLE = "github.com", "GitHub"

# The parts of the film, in order: (id, what the page of the run calls it).
STEPS = (
    ("passphrase", "The disk asks for its passphrase"),
    ("login", "Logged in, with no second question: the desktop, with the launcher"),
    ("terminal", "A terminal, with its key"),
    ("services", "vw run services"),
    ("filter", "The services, filtered"),
    ("processes", "vw run processes"),
    ("confirm", "An action asks first, and is answered no"),
    ("layout", "rang session: the agent and a shell in one terminal"),
    ("launcher", "The launcher completes a few letters"),
    ("program", "A program started by the launcher"),
    ("browser", "The browser"),
    ("page", "A page, loaded and scrolled"),
    ("switch", "Between the windows"),
    ("leave", "The way out"),
    ("login-again", "After the logout: the login screen"),
)

SHIFTED = {
    **{c: c.lower() for c in "ABCDEFGHIJKLMNOPQRSTUVWXYZ"}, "!": "1", "@": "2", "#": "3", "$": "4", "%": "5", "^": "6",
    "&": "7", "*": "8", "(": "9", ")": "0", "_": "minus", "+": "equal", ":": "semicolon", '"': "apostrophe",
    "|": "backslash", "<": "comma", ">": "dot", "?": "slash", "~": "grave_accent", "{": "bracket_left", "}": "bracket_right",
}
NAMED = {
    " ": "spc", "-": "minus", "=": "equal", ".": "dot", ",": "comma", "/": "slash", ";": "semicolon", "'": "apostrophe",
    "\\": "backslash", "`": "grave_accent", "[": "bracket_left", "]": "bracket_right", "\n": "ret",
}


class Stuck(Exception):
    """A part of the film did not come. The words are for the page of the run: they name
    the part and what was waited for, never what the screen showed instead."""


class Disturbed(Stuck):
    """Something came on the screen at a question for a secret: an echo, or a message. numbers:
    what differed, for the log, without any of the text."""

    def __init__(self, what, numbers):
        super().__init__(f"it could not be shown that {what} stays off the screen")
        self.numbers = numbers


class Qmp:
    """One connection to QEMU's monitor."""

    def __init__(self, path):
        self.lock = threading.Lock()
        self.sock = socket.socket(socket.AF_UNIX)
        for _ in range(100):
            try:
                self.sock.connect(path)
                break
            except OSError:
                time.sleep(0.05)
        self.sock.settimeout(30)
        self.file = self.sock.makefile("rw")
        self.file.readline()
        self("qmp_capabilities")

    def __call__(self, command, **arguments):
        with self.lock:
            self.file.write(json.dumps({"execute": command, "arguments": arguments}) + "\n")
            self.file.flush()
            while True:
                answer = self.file.readline()
                if not answer:
                    raise Stuck("the virtual machine has ended")
                answer = json.loads(answer)
                if "error" in answer:
                    raise RuntimeError(f"{command}: {answer['error'].get('desc')}")
                if "return" in answer:
                    return answer["return"]


def ink(picture, row, start=0, ground=b"\0\0\0"):
    """The cells of a row of the text console, from the column `start` on, with a pixel that is
    not of the ground: [(column, whether it can be the cursor: each of its lines has one
    colour, which no letter has but the underscore)]."""
    width, _, pixels = picture
    cw, ch = film_read.CELLS["console"]
    size, columns = cw * 3, width // cw
    lines = [pixels[y * width * 3 : y * width * 3 + columns * size] for y in range(row * ch, (row + 1) * ch)]
    if all(line[start * size :] == ground * ((columns - start) * cw) for line in lines):
        return []
    found = []
    for column in range(start, columns):
        cell = [line[column * size : (column + 1) * size] for line in lines]
        if any(part != ground * cw for part in cell):
            found.append((column, all(part == part[:3] * cw for part in cell)))
    return found


class Question:
    """A question for a secret on the text console, and what its line shows after it: told by
    the pixels, all of them. Only its place is read with the reader."""

    def __init__(self, picture, row, end, what):
        """row, end: its row on the picture, and the first column after it."""
        self.what, self.held, self.row, self.end = what, picture, row, end
        strip = self.strip(picture, self.row)
        points = [strip[i : i + 3] for i in range(0, len(strip), 3)]
        self.ground = max(set(points), key=points.count)
        self.entered = False  # Enter has been pressed

    @classmethod
    def last_on(cls, picture, pattern, reader, what):
        """The question, if it is the last line of the picture with nothing after it; or None."""
        lines = reader.lines(picture)
        row = max((n for n, line in enumerate(lines) if line.strip()), default=0)
        match = re.search(pattern, lines[row]) if lines else None
        question = match and cls(picture, row, match.end(), what)
        return question if question and question.empty(picture, row) else None

    def disturbed(self, picture):
        return Disturbed(self.what, self.numbers(picture))

    def numbers(self, picture):
        """How a picture differs from the held one, without a word of what is on it."""
        (w, h, now), (w0, h0, was) = picture, self.held
        ch = film_read.CELLS["console"][1]
        line = w0 * ch * 3
        said = [f"the picture is {w}x{h}, was {w0}x{h0}", f"the question was on row {self.row} of {h0 // ch}"]
        if (w, h) == (w0, h0):
            changed = [n for n in range(h // ch) if n != self.row and now[n * line : (n + 1) * line] != was[n * line : (n + 1) * line]]
            said.append(f"{len(changed)} other rows changed" + (f" ({changed[0]} to {changed[-1]})" if changed else ""))
            up = next((n for n in range(1, self.row) if any(was[n * line : self.row * line])
                       and now[: (self.row - n) * line] == was[n * line : self.row * line]), 0) if changed else 0
            said.append(f"scrolled by {up} rows" if up else "not scrolled by whole rows")
            rows = self.rows(picture)
            cells = [column - self.end for column, _ in ink(picture, rows[-1], self.end, self.ground)] if rows else []
            said.append(f"the question is now on row {rows[-1]}, with {len(cells)} cells after it that are not empty"
                        + (f" (the {cells[0] + 1}. to the {cells[-1] + 1}.)" if cells else "") if rows else "the question is on no row")
        return "; ".join(said)

    def strip(self, picture, row):
        """The pixels of a row from its first column to the end of the question."""
        width, _, pixels = picture
        cw, ch = film_read.CELLS["console"]
        return b"".join(pixels[y * width * 3 : (y * width + self.end * cw) * 3] for y in range(row * ch, (row + 1) * ch))

    def empty(self, picture, row):
        """Nothing after the question but its cursor, next to it or a blank further."""
        rest = ink(picture, row, self.end, self.ground)
        return not rest or (len(rest) == 1 and rest[0][1] and rest[0][0] <= self.end + 1)

    def rows(self, picture):
        """The rows of a picture that have the question."""
        if picture[0] != self.held[0]:
            return []
        want = self.strip(self.held, self.row)
        return [row for row in range(picture[1] // film_read.CELLS["console"][1]) if self.strip(picture, row) == want]

    def untouched(self, picture):
        """The picture is the held one, but for the cursor after the question."""
        if picture[:2] != self.held[:2]:
            return False
        line = picture[0] * film_read.CELLS["console"][1] * 3
        start, end = self.row * line, (self.row + 1) * line
        return (picture[2][:start] == self.held[2][:start] and picture[2][end:] == self.held[2][end:]
                and self.strip(picture, self.row) == self.strip(self.held, self.row) and self.empty(picture, self.row))

    def answered(self, picture):
        """The question is on the screen, and something has come below it."""
        rows = self.rows(picture)
        if not rows:
            return False
        below = (ink(picture, row, 0, self.ground) for row in range(rows[-1] + 1, picture[1] // film_read.CELLS["console"][1]))
        return any(len(cells) > 1 or (cells and not cells[0][1]) for cells in below)


class Camera(threading.Thread):
    """Takes the picture of the screen FPS times a second and keeps each new one, except while
    a secret is typed (hold): then it only looks, and refuses to go on if one may show."""

    def __init__(self, qmp, path, shot):
        super().__init__(daemon=True)
        self.qmp, self.shot = qmp, shot
        self.file = open(path, "wb")
        self.bytes = 0
        self.frames = []  # [second, offset, length, width, height]
        self.latest = None  # (second, picture): of the screen, recorded or not
        self.before = None  # the picture before, as it came
        self.taken = 0
        self.lock = threading.Lock()
        self.entry = None  # the Question that is being answered: nothing is recorded
        self.questions = []  # all that were answered
        self.error = None  # a Stuck
        self.stopping = threading.Event()
        self.began = time.monotonic()

    def now(self):
        return time.monotonic() - self.began

    def hold(self, question):
        """From here on nothing is recorded, until the question has been answered (look)."""
        with self.lock:
            if not question.untouched(self.latest[1]):
                raise question.disturbed(self.latest[1])
            self.entry = question
            self.questions.append(question)

    def look(self, picture):
        """Whether this picture may be recorded. Raises Stuck if a secret may be on it."""
        entry = self.entry
        if entry and not entry.entered:
            if not entry.untouched(picture):
                raise entry.disturbed(picture)
            return False
        for question in self.questions:
            if not all(question.empty(picture, row) for row in question.rows(picture)):
                raise question.disturbed(picture)
        if entry and not entry.answered(picture):
            return False
        self.entry = None
        return True

    def run(self):
        due = self.began
        try:
            while not self.stopping.is_set():
                at = self.now()
                self.qmp("screendump", filename=self.shot)
                with open(self.shot, "rb") as f:
                    data = f.read()
                if data != self.before:
                    with self.lock:
                        self.keep(at, film_read.parse_ppm(data))
                    self.before = data
                self.taken += 1
                due = max(due + 1 / FPS, time.monotonic())
                self.stopping.wait(due - time.monotonic())
        except Stuck as e:  # raised by the next look at the screen
            self.error = e
        except Exception as e:
            self.error = Stuck(f"the screen can no longer be recorded: {type(e).__name__}: {e}")
        finally:
            self.file.close()

    def keep(self, at, picture):
        if self.look(picture):
            packed = zlib.compress(picture[2], 1)
            if self.bytes + len(packed) > FRAMES_MAX_BYTES:
                raise RuntimeError("the pictures need too much room")
            self.file.write(packed)
            self.frames.append([round(at, 3), self.bytes, len(packed), picture[0], picture[1]])
            self.bytes += len(packed)
        self.latest = (at, picture)

    def stop(self):
        self.stopping.set()
        self.join(30)


class Operator:
    """The person at the keyboard: looks at the screen, types, moves the mouse."""

    def __init__(self, vm, qmp, camera):
        self.vm, self.qmp, self.camera = vm, qmp, camera
        self.reader = film_read.Reader()
        self.steps = []
        self.look(None)
        self.pointer = (WIDTH // 2, HEIGHT // 2)
        self.random = random.Random(80)  # the same uneven hand in every run
        self.primed = False
        self.typed_secret = False
        self.asked_at = 0, 0  # when the question for the passphrase came, and when it was answered

    # --- looking ---

    def alive(self):
        """Raises Stuck if the recording cannot go on."""
        if self.camera.error:
            raise self.camera.error
        if self.camera.now() > LIMIT:
            raise Stuck(f"the recording took longer than {LIMIT:.0f} s")

    def look(self, window):
        """At the text of that window from here on; None: of the console."""
        self.font, self.area = (window["font"], window["area"]) if window else ("console", None)

    def lines(self):
        """(the second of the newest picture, the text on it)"""
        self.alive()
        if not self.camera.latest:
            return 0.0, []
        at, picture = self.camera.latest
        return at, self.reader.lines(picture, self.font, self.area)

    def wait(self, what, pattern, timeout=WAIT, last=False, never=None):
        """Waits until the pattern is on a row of the screen (last: on the last row with
        anything on it); returns the second it was there. what: for the reader of the page.
        never: (what, pattern) of a row that must not come before it."""
        end = time.monotonic() + timeout
        rx = re.compile(pattern)
        while True:
            at, lines = self.lines()
            if never and any(re.search(never[1], line) for line in lines):
                raise Stuck(f"{never[0]} came on the screen before {what}")
            if any(rx.search(line) for line in ([film_read.last_line(lines)] if last else lines)):
                return at
            if time.monotonic() > end:
                raise Stuck(f"{what} did not come on the screen within {timeout:.0f} s")
            time.sleep(0.05)

    def found(self, step, at, text="", note=""):
        """A part of the film is on the screen. text: what ci-film.py looks for in the film."""
        title = dict(STEPS)[step]
        self.steps.append({"id": step, "title": title, "at": round(at, 3), "font": self.font,
                           "area": self.area, "text": text})
        print(f"FILM: {at:6.1f} s  {title}" + (f": {note or text}" if note or text else ""), flush=True)

    def prime(self):
        """The shell on the serial line answers from here on."""
        if not self.primed:
            if not qemu.prime(self.vm):
                raise Stuck("the serial line of the test disk does not answer")
            self.primed = True

    def windows(self):
        """The windows of sway: [{id, app_id, name, area and font of the text}]."""
        self.prime()
        out, _ = qemu.run_capture(self.vm, "SWAYSOCK=$(ls /run/user/1000/sway-ipc.* 2>/dev/null) swaymsg -r -t get_tree 2>/dev/null",
                                  timeout=20 * SLOW)
        try:
            todo = [json.loads(out[out.index("{") : out.rindex("}") + 1])]
        except (AttributeError, ValueError):
            return []  # sway is not there yet, or not any more
        found = []
        while todo:
            node = todo.pop()
            todo += node.get("nodes", []) + node.get("floating_nodes", [])
            if node.get("pid"):
                r, w = node["rect"], node["window_rect"]
                x, y = PAD
                found.append({"id": node["id"], "app_id": node.get("app_id") or "", "name": node.get("name") or "", "visible": node.get("visible"), "font": "terminal",
                              "area": [r["x"] + w["x"] + x, r["y"] + w["y"] + y, w["width"] - 2 * x, w["height"] - 2 * y]})
        return found

    def window(self, what, app_id, there=True, name="", other=None, timeout=WAIT):
        """Waits until sway has a window of that program on the screen (there=False: until
        it has none), another one than the window `other`; returns it, once two looks agree
        on its place."""
        end = time.monotonic() + timeout
        before = None
        while True:
            self.lines()  # the recording is alive
            got = [w for w in self.windows() if re.search(app_id, w["app_id"]) and name in w["name"] and w["visible"]
                   and not (other and w["id"] == other["id"])]
            if bool(got) == there and (not there or got[0]["area"] == before):
                return got[0] if got else None
            before = got[0]["area"] if got else None
            if time.monotonic() > end:
                raise Stuck(f"{what} did not {'come on' if there else 'leave'} the screen within {timeout:.0f} s")
            time.sleep(0.1)

    def launcher(self, there=True, timeout=WAIT):
        """Waits until the launcher of the desktop is on the screen (there=False: is hidden);
        returns the second. It is a surface and no window, and its letters have no cells that
        could be read: it says itself whether it is shown."""
        end = time.monotonic() + timeout
        while True:
            self.lines()  # the recording is alive
            self.prime()
            out, _ = qemu.run_capture(self.vm, "XDG_RUNTIME_DIR=/run/user/1000 /usr/libexec/os/os-launcher shown 2>&1; echo \"SHOWN: $?\"", timeout=20 * SLOW)
            if ("SHOWN: 0" if there else "it is hidden") in (out or ""):
                return self.settled()
            if time.monotonic() > end:
                raise Stuck(f"the launcher did not {'come on' if there else 'leave'} the screen within {timeout:.0f} s")
            time.sleep(0.1)

    def settled(self, still=0.5):
        """Waits until the picture has not changed for a moment; returns the second of it."""
        end, seen, since = time.monotonic() + SETTLE * SLOW, None, time.monotonic()
        while time.monotonic() - since < still and time.monotonic() < end:
            self.alive()
            at, picture = self.camera.latest
            if picture is not seen:
                seen, since = picture, time.monotonic()
            time.sleep(0.05)
        return self.camera.latest[0]

    # --- the hands ---

    def pause(self, seconds):
        time.sleep(seconds)

    def _event(self, *events):
        self.qmp("input-send-event", events=list(events))

    def key(self, *keys):
        """Presses the keys together, as a chord."""
        for down in (True, False):
            for k in keys if down else reversed(keys):
                self._event({"type": "key", "data": {"down": down, "key": {"type": "qcode", "data": k}}})
                time.sleep(0.02)

    def type(self, text, pace=0.10):
        for c in text:
            if c in SHIFTED:
                self.key("shift", SHIFTED[c])
            else:
                self.key(NAMED.get(c, c))
            time.sleep(max(0.0, pace * self.random.uniform(0.6, 1.4) - 0.04))

    def asked(self, what, question, secret, timeout=WAIT):
        """Waits until a question is the last line on the screen, with nothing after it: (the
        second it was there, the Question). what: for the reader of the page; secret: what it
        is about."""
        end, pushed = time.monotonic() + timeout, None
        while True:
            at, lines = self.lines()
            if re.search(question + REST, film_read.last_line(lines)):
                at, picture = self.camera.latest
                asked = Question.last_on(picture, question, self.reader, secret)
                if asked:
                    return at, asked
            if any(re.search(question, line) for line in lines):
                pushed = pushed or time.monotonic()
                if time.monotonic() - pushed > SETTLE * SLOW:
                    raise Disturbed(secret, "the question is on the screen, but something came after it before it was seen alone")
            if time.monotonic() > end:
                raise Stuck(f"{what} did not come on the screen within {timeout:.0f} s")
            time.sleep(0.05)

    def still(self, asked, question):
        """Waits until nothing but the cursor has changed for STILL seconds; returns the Question
        as it stands then."""
        began = since = time.monotonic()
        changes, seen = 0, None
        while time.monotonic() - since < STILL * SLOW or not asked.untouched(self.camera.latest[1]):
            self.alive()
            picture = self.camera.latest[1]
            if picture is not seen and not asked.untouched(picture):
                changes, since = changes + 1, time.monotonic()
                asked = Question.last_on(picture, question, self.reader, asked.what) or asked
            seen = picture
            if time.monotonic() - began > SETTLE * SLOW:
                raise asked.disturbed(picture)
            time.sleep(0.02)
        if changes:
            print(f"FILM: the screen changed {changes} times after the question for {asked.what} had come")
        return asked

    def secret(self, asked, question, secret):
        """Answers the question that is the last line on the screen with a secret; returns the
        second of Enter. Nothing is recorded meanwhile, and there is no film unless the screen is
        seen not to show it."""
        what = asked.what
        asked = self.still(asked, question)
        self.typed_secret = True
        self.camera.hold(asked)
        began, looked = self.camera.now(), self.camera.taken
        try:
            self.type(secret, pace=0.07)
            # Two more pictures: the first may have been begun before.
            self.pause(ECHO * SLOW)
            seen = self.camera.taken
            while self.camera.taken < seen + 2:
                self.alive()
                time.sleep(0.02)
            self.alive()
            entered = self.camera.now()
            self.camera.entry.entered = True
            self.key("ret")
            end = time.monotonic() + 60 * SLOW
            while self.camera.entry:
                self.alive()
                if time.monotonic() > end:
                    raise Stuck(f"nothing was seen to follow the question for {what} within {60 * SLOW:.0f} s")
                time.sleep(0.02)
        except Stuck:
            raise
        except Exception:  # its words may name a key
            raise Stuck(f"{what} could not be typed") from None
        print(f"FILM: {began:6.1f} s  the film stands still for {self.camera.now() - began:.1f} s while {what} is typed: nothing was "
              f"after the question in any of the {self.camera.taken - looked} pictures looked at", flush=True)
        return entered

    def screen_text(self):
        """The text on the screen, for the log; "" where it must not be told: on the text console
        once a secret has been typed there."""
        picture = self.camera.latest[1] if self.camera.latest else None
        if not picture or (self.typed_secret and (not self.area or self.camera.entry
                                                  or any(q.rows(picture) for q in self.camera.questions))):
            return ""
        return "\n".join(self.reader.lines(picture, self.font, self.area))

    def move(self, x, y, seconds=0.6):
        """The mouse goes to (x, y) of the screen, slower at both ends."""
        (x0, y0), n = self.pointer, max(1, int(seconds * 40))
        for i in range(1, n + 1):
            s = i / n
            s = s * s * (3 - 2 * s)
            px, py = x0 + (x - x0) * s, y0 + (y - y0) * s
            self._event({"type": "abs", "data": {"axis": "x", "value": int(px * 32767 / WIDTH)}},
                        {"type": "abs", "data": {"axis": "y", "value": int(py * 32767 / HEIGHT)}})
            time.sleep(seconds / n)
        self.pointer = (x, y)

    def button(self, name):
        for down in (True, False):
            self._event({"type": "btn", "data": {"down": down, "button": name}})
            time.sleep(0.04)


def find_button(picture, colour=(0x6F, 0xB1, 0xFF)):
    """The middle of the first button of the bar at the bottom of the screen (swaynag, its
    buttons framed in the accent colour): (x, y), or None."""
    width, height, pixels = picture
    for y in range(height - 34, height - 2):
        row = pixels[y * width * 3 : (y + 1) * width * 3]
        x = 0
        while x < width:
            end = x
            while end < width and max(abs(row[end * 3 + i] - colour[i]) for i in range(3)) < 24:
                end += 1
            if 30 <= end - x <= 200:  # the upper side of a frame, not the line along the bar
                return (x + end) // 2, y + 11
            x = end + 1
    return None


# --- the film -------------------------------------------------------------------------------


def unlock(op, passphrase):
    question = r"[Ee]nter passphrase for \S+:"
    at, asked = op.asked("the question for the passphrase of the disk", question, "the passphrase of the disk", timeout=60 * SLOW)
    op.found("passphrase", at, question, "the question for it is the last line")
    op.asked_at = at, op.secret(asked, question, passphrase)


def rows(op):
    """What is on the screen, row by row, without the cursor, which blinks: at the end of a row,
    or inside one, as in the login screen, where a frame follows it. A row with nothing else
    on it is none."""
    lines = (re.sub(rf"[_{film_read.UNKNOWN}]", " ", line).rstrip() for line in op.lines()[1])
    return [line for line in lines if line]


def no_launcher(op):
    """Says in the log why the session may have no launcher: no title of a window, no text of
    the screen but the lines of sway's own log, nothing that was typed."""
    print("FILM: the windows of sway: " + ("; ".join(
        f"{w['app_id'] or 'no app_id'} {w['area']}{'' if w['visible'] else ', not on the screen'}" for w in op.windows()) or "none"))
    out, _ = qemu.run_capture(op.vm, r"""
for p in session-tty session-sway sway os-launcher foot; do
	echo "$p: $(ps -o pid,user,stat,args | awk -v p="$p" 'NR > 1 && $4 !~ /awk/ && $0 ~ "(^|[ /])" p "( |$)" { print $1, $2, $3 }' | tr '\n' ';')"
done
for s in elogind dbus udev; do rc-service "$s" status 2>&1 | sed "s/^/$s:/"; done
loginctl --no-legend list-sessions 2>&1 | sed 's/^/session: /'
loginctl show-seat seat0 -p ActiveSession -p CanGraphical 2>&1 | sed 's/^/seat0: /'
ls -lR /dev/dri 2>&1 | sed 's/^/nodes: /'
echo "the log of the session:"
tail -n 25 /home/*/.local/state/*/sway.log""", timeout=30 * SLOW)
    print("\n".join("    " + line for line in (out or "(the shell on the serial line did not answer)").splitlines()))


def login(op):
    """The login of the installed system (T08.1, T08.22): the passphrase was the only question.
    Nothing is typed after it, and the desktop comes, with the launcher shown (D08.3)."""
    op.prime()  # nothing before this has asked the serial line for anything
    fault = qemu.gpu_fault(op.vm, timeout=20 * SLOW)
    if fault:
        raise Stuck(f"no desktop can start on the graphics card (F107): {fault}")
    try:
        op.look(None)
        at = op.launcher(timeout=60 * SLOW)
    except Stuck:
        no_launcher(op)
        raise
    op.found("login", at, "", "the launcher on the desktop; nothing was typed after the passphrase")
    op.move(1180, 690)
    op.pause(1.2)
    op.key("esc")
    op.launcher(there=False)
    op.pause(0.6)


def terminal(op):
    # A row with nothing after the prompt but the cursor. Not "the last row": the mouse stands
    # somewhere on the screen and reads as signs of its own.
    prompt = r"^\S+:\S+[$] ?\S?$"
    op.key("meta_l", "ret")
    op.look(op.window("the terminal", r"^foot$"))
    op.found("terminal", op.wait("the prompt in the terminal", prompt), prompt, "its prompt")
    op.pause(0.8)

    op.type("vw run services\n", pace=0.12)
    # The side of the frame, the mark of a state: signs the reader takes for others, or for
    # none in the finished film.
    row = r"^\S? +\S+ +(\S )?(started|stopped)( |$)"
    at = op.wait("the services", row)
    op.found("services", at, row, "a row of the table")
    op.pause(1.6)
    for _ in range(4):
        op.key("j")
        op.pause(0.3)
    op.pause(0.5)
    op.type("/net", pace=0.2)
    text = r"services \d+/\d+ rows +/net"
    op.found("filter", op.wait("the filtered services", text), text)
    op.pause(1.0)
    op.key("ret")
    op.pause(1.0)
    op.type("q")
    op.wait("the prompt after the view", prompt)
    op.pause(0.7)

    op.type("vw run processes\n", pace=0.12)
    row = r"^\S? +(> )?\d+ +[a-z]\S* +[0-9][0-9.]*[kmg]? +\S"
    op.found("processes", op.wait("the processes", row), row, "a row of the table")
    op.pause(2.5)
    op.type("/foot\n", pace=0.2)
    op.wait("the filtered processes", r"Processes \d+/\d+ rows +/foot")
    op.pause(0.8)
    op.key("tab")
    op.pause(0.8)
    op.key("ret")
    text = r"Run this command\?"
    op.found("confirm", op.wait("the question before an action", text), text)
    op.pause(2.2)
    op.type("n")
    op.wait("the answer no", r"not run: cancelled")
    op.pause(1.2)
    op.type("q")
    op.wait("the prompt after the view", prompt)
    op.pause(0.7)


def layout(op):
    """The tmux layout (D08.2). Its first window offers to install the agent: that is left
    unanswered here, the other window is looked at, and the terminal detaches."""
    prompt = r"^\S+:\S+[$] ?\S?$"
    op.type("rang session\n", pace=0.12)
    windows = r"^\[\S+\] +0:agent\* +1:sh"
    op.found("layout", op.wait("the layout of rang session", windows), windows)
    op.pause(3.0)
    op.key("ctrl", "spc")
    op.pause(0.2)
    op.type("1")
    op.wait("the second window of the layout", r" 0:agent- +1:sh\*")
    op.pause(1.2)
    op.key("ctrl", "spc")
    op.pause(0.2)
    op.type("d")
    op.wait("the end of rang session", r"^\[detached \(from session \S+\)\]")
    op.wait("the prompt after it", prompt)
    op.pause(1.0)


def launcher(op, text):
    """The box, with its key, and the first letters of what is started."""
    op.key("meta_l", "d")
    op.look(None)
    op.launcher()
    op.pause(0.6)
    op.type(text, pace=0.25)
    return op.settled()


def program(op):
    here = op.window("the terminal", r"^foot$")
    op.found("launcher", launcher(op, "to"), "", "its rows; the program it starts is the next part")
    op.pause(1.2)
    op.key("tab")
    op.pause(1.0)
    op.key("ret")
    # In a window of its own, next to the terminal.
    op.launcher(there=False)
    op.look(op.window("the program the launcher started", r"^foot$", other=here))
    text = r"^Load average:"
    op.found("program", op.wait("the program the launcher started", text), text)
    op.pause(2.5)
    op.type("q")
    op.window("the window of the program", r"^foot$", there=False, other=here)
    op.look(op.window("the terminal", r"^foot$"))  # over the whole screen again
    op.wait("the terminal", r"vw run processes")
    op.pause(0.8)


def browser(op):
    here = op.window("the terminal", r"^foot$")
    op.key("meta_l", "2")
    op.pause(0.5)
    launcher(op, "chrom")
    op.pause(0.8)
    op.key("ret")
    op.window("the browser", "chromium", timeout=60 * SLOW)
    op.look(None)
    op.pause(1.5 * SLOW)
    op.found("browser", op.lines()[0], "", "its window")
    op.type(PAGE, pace=0.14)
    op.pause(0.4)
    op.key("ret")
    op.window("the page", "chromium", name=PAGE_TITLE, timeout=60 * SLOW)
    op.pause(2.0 * SLOW)
    op.found("page", op.lines()[0], "", f"its title, {PAGE_TITLE}, is on the window")
    op.move(640, 460)
    # Not far: further down the page has a live feed with the names of people's accounts.
    for name, notches in (("wheel-down", 4), ("wheel-up", 2)):
        for _ in range(notches):
            op.button(name)
            op.pause(0.35)
        op.pause(1.0)

    op.key("meta_l", "1")
    op.look(here)
    text = r"vw run processes"
    op.found("switch", op.wait("the terminal", text), text, "the terminal is back")
    op.pause(1.3)
    op.key("meta_l", "2")
    op.look(None)
    op.window("the browser", "chromium")
    op.pause(1.3)


def leave(op, user):
    op.key("meta_l", "shift", "e")
    end = time.monotonic() + WAIT
    while not (button := find_button(op.camera.latest[1])):
        op.lines()
        if time.monotonic() > end:
            raise Stuck(f"the question before leaving did not come on the screen within {WAIT:.0f} s")
        time.sleep(0.1)
    op.found("leave", op.lines()[0], "", "the question and its buttons")
    op.pause(0.8)
    op.move(*button, seconds=0.9)
    op.pause(0.5)
    op.button("left")
    # The login screen, with the name of the account and the question for its password: from the
    # logout on it is asked for. It is not answered here (test/greetd.sh does that).
    name = rf"Username: +{re.escape(user)}\b"
    op.found("login-again", op.wait("the login screen after the logout", name), name)
    op.pause(3.5)


def kept_secret(op, secrets):
    """The second look: raises Stuck if a secret is in the text of the serial line or of the
    console, or if the reader finds one on a picture of the console. The reader may take one
    character for another, so that it finds none proves nothing about the pictures: what does
    is that none was recorded while a secret was typed (Operator.secret)."""
    if not all(secrets):
        raise Stuck("the secrets of the disk are not known here: whether one shows cannot be told")
    texts = [op.vm.text()]
    out, _ = qemu.run_capture(op.vm, "cat /dev/vcs1", timeout=20 * SLOW)
    if not out:
        raise Stuck("the text of the console could not be read back")
    texts.append(out)
    reader = op.reader
    with open(op.camera.file.name, "rb") as f:
        for _, offset, length, width, height in op.camera.frames:
            f.seek(offset)
            texts.append("\n".join(reader.lines((width, height, zlib.decompress(f.read(length))))))
        # The picture of each part once more, as the windows of the session write: one of them
        # is the poster of the film (test/ci-film.py).
        for step in op.steps:
            _, offset, length, width, height = max(frame for frame in op.camera.frames if frame[0] <= step["at"])
            f.seek(offset)
            texts.append("\n".join(reader.lines((width, height, zlib.decompress(f.read(length))), step["font"], step["area"])))
    if any(film_read.holds_secret(text, secrets) for text in texts):
        raise Stuck("a secret of the disk is in what was recorded")
    print(f"FILM: second look: neither secret is in the text of the console or of the serial line, and the reader finds none "
          f"on the {len(op.camera.frames)} pictures ({sum(map(len, texts))} characters)")


def beside_the_question(op):
    """Says in the log how many lines the kernel had to say from the moment the question for the
    passphrase came until Enter: without loglevel=4 each would have been written over it."""
    op.prime()
    before = op.camera.now()
    up, _ = qemu.run_capture(op.vm, "cat /proc/uptime", timeout=20 * SLOW)
    after = op.camera.now()
    log, _ = qemu.run_capture(op.vm, "dmesg -r", timeout=20 * SLOW)
    lines = [(int(m[1]) & 7, float(m[2])) for m in re.finditer(r"(?m)^<(\d+)>\[ *(\d+\.\d+)\]", log or "")]
    if not lines or not re.match(r"\d+\.\d+ ", up or ""):
        print("FILM: the log of the kernel could not be read")
        return
    start = (before + after) / 2 - float(up.split()[0])  # of the kernel's clock, on that of the film
    asked, answered = op.asked_at
    late = [(level, start + at - asked) for level, at in lines if asked <= start + at < answered]
    print(f"FILM: the kernel had {len(lines)} lines to say, {len(late)} of them while the question for the passphrase stood"
          + (f" ({late[0][1]:.1f} to {late[-1][1]:.1f} s after it came), {sum(level < 4 for level, _ in late)} of them important "
             "enough to be shown" if late else ""))


def take(image, frames, scratch, secrets, number, whole=True):
    """One start of the machine, from the firmware to the last part (whole=False: to the shell
    after the login): (its record, whether it is worth another start: a question for a secret was
    disturbed)."""
    vm = camera = op = None
    place = os.path.join(scratch, str(number))
    os.makedirs(place)
    try:
        vm = qemu.Vm(image, rawdisk=True, net=True, screen=os.path.join(place, "qmp"), more_cmdline="os.film=1")
        qmp = Qmp(os.path.join(place, "qmp"))
        camera = Camera(qmp, frames, os.path.join(place, "shot.ppm"))
        camera.start()
        op = Operator(vm, qmp, camera)
        user = os.environ.get("LOGIN_USER", "")
        try:
            unlock(op, secrets[0])
            login(op)
            if not whole:
                beside_the_question(op)
                return {}, False
            terminal(op)
            layout(op)
            program(op)
            browser(op)
            leave(op, user)
        except Exception as e:
            print("FILM: the last part that came: " + (op.steps[-1]["title"] if op.steps else "none"))
            text = "" if isinstance(e, Disturbed) else op.screen_text()  # for that there are numbers
            if text and not film_read.holds_secret(text, secrets):
                print("FILM: what the screen shows:\n" + "\n".join("    " + line for line in text.split("\n") if line.strip()))
            raise
        end = camera.now()
        camera.stop()
        if camera.error:
            raise camera.error
        kept_secret(op, secrets)
        beside_the_question(op)
        print(f"FILM: {end:.1f} s recorded, {camera.taken} pictures taken ({camera.taken / end:.1f} a second), "
              f"{len(camera.frames)} of them new, {camera.bytes / 1048576:.0f} MiB")
        return {"width": WIDTH, "height": HEIGHT, "fps": FPS, "seconds": round(end, 3), "steps": op.steps,
                "frames": camera.frames}, False
    except Exception as e:
        reason = str(e) if isinstance(e, Stuck) else f"{type(e).__name__}: {e}"
        if any(film_read.holds_secret(reason, [s]) for s in secrets if s):
            reason = "an error whose words cannot be shown"
        print(f"FILM: take {number} failed: {reason}")
        if isinstance(e, Disturbed):
            print(f"FILM: in numbers: {e.numbers}")
        return {"error": reason}, isinstance(e, Disturbed) and len(op.steps) <= 2  # the login is the second part
    finally:
        if camera:
            camera.stop()
        if vm:
            vm.close()


def main(image, outdir):
    os.makedirs(outdir, exist_ok=True)
    frames = os.path.join(outdir, "frames.bin")
    secrets = [qemu.secret_from("PASSPHRASE_FILE"), qemu.secret_from("LOGIN_PASS_FILE")]
    scratch = tempfile.mkdtemp(prefix="film", dir="/dev/shm" if os.path.isdir("/dev/shm") else None)
    for number in range(1, TAKES + 1):
        record, again = take(image, frames, scratch, secrets, number)
        if not again or number == TAKES:
            break
        print(f"FILM: the machine is started again, take {number + 1} of {TAKES}", flush=True)
    if "error" in record:
        print(f"FILM: none: {record['error']}")
        if os.path.exists(frames):
            os.remove(frames)
    with open(os.path.join(outdir, "record.json"), "w", encoding="utf-8") as f:
        json.dump(record, f)
        f.write("\n")
    # A film that comes says little of the next one, if what spoils it is a matter of timing.
    # Where it is worth the time (vm.yml: a run that publishes nothing) the machine is started
    # some more times, up to the login, and the log says how many of these were not disturbed.
    more, good = int(os.environ.get("FILM_MORE_STARTS") or 0) if "error" not in record else 0, 0
    for n in range(more):
        print(f"FILM: start {n + 1} of {more} up to the login, not for the film", flush=True)
        good += "error" not in take(image, os.path.join(scratch, "more.bin"), scratch, secrets, f"more{n}", whole=False)[0]
    if more:
        print(f"FILM: {good} of {more} more starts came to the login with nothing at the questions for the secrets")
    shutil.rmtree(scratch, ignore_errors=True)
    sys.stdout.flush()
    return 1 if "error" in record else 0
