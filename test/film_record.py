"""Records the film of a run (F80): the installed system in use, on its own screen, as a
person uses it. Runs in the QEMU test container (`qemu.py film <disk> <outdir>`, started by
test/film-record.sh); pure python3 stdlib.

The disk is the DESKTOP=1 test disk (test/mkinstalled.sh, with test/film-disk-guest.sh for
what the desktop of the product does not bring yet), attached so that nothing written in this
boot stays on it. The machine has a plain VGA screen (`-device VGA`, the kernel's bochs
driver): sway draws on it through the kernel as on a real one, with software rendering, and
its pointer is part of the picture. The picture is taken from outside, with QEMU's
`screendump`, FPS times a second, from the moment the machine is switched on: nothing in the
guest takes part in it. Every key and every movement of the mouse is an event of QEMU's
keyboard and tablet, one at a time, at the pace of a hand; no program is started any other
way, and nothing is cut or sped up.

Two things of this boot are not as on a machine, both given from outside, not on the disk
(systemd's stub reads them from the machine's SMBIOS): `console=tty0`, because the installed
system talks on the serial line only and its question for the passphrase would not be on the
screen, and `os.film=1`, which tells the test disk that this is not the smoke test.

What is on the screen is read off its pictures (film_read.py). The next key is typed when
the text a person would wait for is there, and each part of the film (STEPS) counts only
when what it is about was read on the screen at a second of the film; the guest is asked for
the place of its windows, and for the title of the browser's. A part that does not come ends
the recording, and there is no film: <outdir>/record.json then says which and why.

Secrets: the passphrase of the disk is typed only when the question for it, which does not
echo, is the last line on the screen; the password of the user is not typed at all. At the end every
picture of the console that was recorded is read, and what the guest wrote on the serial line
and holds on its console, and there is no recording if eight characters in a row of either
secret are in any of them.

Writes <outdir>/frames.bin, the pictures that differ from the one before, each compressed,
and <outdir>/record.json: {width, height, fps, seconds, frames: [[second, offset, length,
width, height]], steps: [{id, title, at, font, area, text}]} or {error}. test/ci-film.py
makes the film of them. A recording never decides the result of the smoke test.
"""
import json
import os
import random
import re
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
# Asked for by the browser and shown by it; the smoke test loads the same one.
PAGE, PAGE_TITLE = "github.com", "GitHub"

# The parts of the film, in order: (id, what the page of the run calls it).
STEPS = (
    ("passphrase", "The disk asks for its passphrase"),
    ("login", "Logged in, with no second question"),
    ("session", "sway is up, with the launcher"),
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


class Camera(threading.Thread):
    """Takes the picture of the screen FPS times a second and keeps each new one."""

    def __init__(self, qmp, path, shot):
        super().__init__(daemon=True)
        self.qmp, self.shot = qmp, shot
        self.file = open(path, "wb")
        self.bytes = 0
        self.frames = []  # [second, offset, length, width, height]
        self.latest = None  # (second, picture)
        self.taken = 0
        self.error = ""
        self.stopping = threading.Event()
        self.began = time.monotonic()

    def now(self):
        return time.monotonic() - self.began

    def run(self):
        before = None
        due = self.began
        try:
            while not self.stopping.is_set():
                at = self.now()
                self.qmp("screendump", filename=self.shot)
                with open(self.shot, "rb") as f:
                    data = f.read()
                self.taken += 1
                if data != before:
                    before = data
                    picture = film_read.parse_ppm(data)
                    packed = zlib.compress(picture[2], 1)
                    if self.bytes + len(packed) > FRAMES_MAX_BYTES:
                        raise RuntimeError("the pictures need too much room")
                    self.file.write(packed)
                    self.frames.append([round(at, 3), self.bytes, len(packed), picture[0], picture[1]])
                    self.bytes += len(packed)
                    self.latest = (at, picture)
                due = max(due + 1 / FPS, time.monotonic())
                self.stopping.wait(due - time.monotonic())
        except Exception as e:  # said by the next look at the screen
            self.error = f"{type(e).__name__}: {e}"
        finally:
            self.file.close()

    def stop(self):
        self.stopping.set()
        self.join(30)


class Operator:
    """The person at the keyboard: looks at the screen, types, moves the mouse."""

    def __init__(self, vm, qmp, camera):
        self.vm, self.qmp, self.camera = vm, qmp, camera
        self.reader = film_read.Reader()
        self.steps = []
        self.area = None  # of the text of the terminal window looked at; None: the console
        self.pointer = (WIDTH // 2, HEIGHT // 2)
        self.random = random.Random(80)  # the same uneven hand in every run
        self.primed = False

    # --- looking ---

    def lines(self):
        """(the second of the newest picture, the text on it)"""
        if self.camera.error:
            raise Stuck(f"the screen can no longer be recorded: {self.camera.error}")
        if self.camera.now() > LIMIT:
            raise Stuck(f"the recording took longer than {LIMIT:.0f} s")
        if not self.camera.latest:
            return 0.0, []
        at, picture = self.camera.latest
        return at, self.reader.lines(picture, "terminal" if self.area else "console", self.area)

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
        self.steps.append({"id": step, "title": title, "at": round(at, 3), "font": "terminal" if self.area else "console",
                           "area": self.area, "text": text})
        print(f"FILM: {at:6.1f} s  {title}" + (f": {note or text}" if note or text else ""), flush=True)

    def prime(self):
        """The shell on the serial line answers from here on."""
        if not self.primed:
            if not qemu.prime(self.vm):
                raise Stuck("the serial line of the test disk does not answer")
            self.primed = True

    def windows(self):
        """The windows of sway: [{app_id, name, area of the text}]."""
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
                # 10 and 8: the `pad` of foot.ini (test/film-disk-guest.sh).
                found.append({"app_id": node.get("app_id") or "", "name": node.get("name") or "", "visible": node.get("visible"),
                              "area": [r["x"] + w["x"] + 10, r["y"] + w["y"] + 8, w["width"] - 20, w["height"] - 16]})
        return found

    def window(self, what, app_id, there=True, name="", timeout=WAIT):
        """Waits until sway has a window of that program on the screen (there=False: until
        it has none); returns it, once two looks agree on its place."""
        end = time.monotonic() + timeout
        before = None
        while True:
            self.lines()  # the recording is alive
            got = [w for w in self.windows() if re.search(app_id, w["app_id"]) and name in w["name"] and w["visible"]]
            if bool(got) == there and (not there or got[0]["area"] == before):
                return got[0] if got else None
            before = got[0]["area"] if got else None
            if time.monotonic() > end:
                raise Stuck(f"{what} did not {'come on' if there else 'leave'} the screen within {timeout:.0f} s")
            time.sleep(0.1)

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
    at = op.wait("the question for the passphrase of the disk", question + REST, timeout=60 * SLOW, last=True)
    op.found("passphrase", at, question, "the question for it is the last line")
    op.pause(1.2)
    op.type(passphrase + "\n", pace=0.07)


def ready(op):
    """Waits until the test disk has its keyboard and mouse set up (test/film-disk-guest.sh):
    the login does not wait for that, and sway looks for them when it starts."""
    op.prime()
    end = time.monotonic() + WAIT
    while "film-ready" not in (qemu.run_capture(op.vm, "ls /run/film-ready 2>/dev/null", timeout=20 * SLOW)[0] or ""):
        op.lines()
        if time.monotonic() > end:
            raise Stuck(f"the devices of the test disk were not set up within {WAIT:.0f} s")
        time.sleep(0.2)


def login(op):
    """The login of the installed system (T08.1): the passphrase was the only question, the
    user is in a shell. Then `sway`, typed. When the login starts the session itself, this
    function is what changes."""
    prompt = r"^\S+:~[$]"
    question = ("a question for a name or a password", r"\blogin:|[Pp]assword:|Username:")
    at = op.wait("the shell of the user", prompt + REST, timeout=60 * SLOW, last=True, never=question)
    op.found("login", at, prompt, "the prompt of the shell; no question came before it")
    op.pause(2.0)
    ready(op)
    # What sway says while it runs would come out on the console, over the prompt, when it ends.
    op.type("sway 2>sway.log\n", pace=0.15)


def session(op):
    # D08.3: the session starts with the launcher shown.
    launcher = op.window("the launcher", r"^os\.launcher$", timeout=60 * SLOW)
    op.area = launcher["area"]
    text = r"Type the name of a program"
    op.found("session", op.wait("the launcher", text), text)
    op.move(1180, 690)
    op.pause(1.2)
    op.key("esc")
    op.window("the launcher", r"^os\.launcher$", there=False)
    op.area = None
    op.pause(0.6)


def terminal(op):
    # A row with nothing after the prompt but the cursor. Not "the last row": the mouse stands
    # somewhere on the screen and reads as signs of its own.
    prompt = r"^\S+:\S+[$] ?\S?$"
    op.key("meta_l", "ret")
    op.area = op.window("the terminal", r"^foot$")["area"]
    op.found("terminal", op.wait("the prompt in the terminal", prompt), prompt, "its prompt")
    op.pause(0.8)

    op.type("vw run services\n", pace=0.12)
    row = r"^[> ] \S+ +\[ +(started|stopped) +\]"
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
    row = r"^[> ] \d+ +\S+ +[0-9][0-9.]*[kmg]? +\S"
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


def launcher(op):
    here = op.area
    op.key("meta_l", "d")
    op.area = op.window("the launcher", r"^os\.launcher$")["area"]
    op.wait("the launcher", r"Tab +M-Enter shell")
    op.pause(0.6)
    op.type("to", pace=0.25)
    text = r"Enter +run /usr/bin/top"
    op.found("launcher", op.wait("the rows of the launcher", text), text)
    op.pause(1.2)
    op.key("tab")
    op.pause(1.0)
    op.key("ret")
    text = r"^Load average:"
    op.found("program", op.wait("the program the launcher started", text), text)
    op.pause(2.5)
    op.type("q")
    op.wait("the launcher after its program", r"Tab +M-Enter shell")
    op.pause(0.8)
    op.key("esc")
    op.window("the launcher", r"^os\.launcher$", there=False)
    op.area = here
    op.pause(0.5)


def browser(op):
    here = op.area
    op.key("meta_l", "2")
    op.pause(0.5)
    op.key("meta_l", "i")
    op.window("the browser", "chromium", timeout=60 * SLOW)
    op.area = None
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
    op.area = here
    text = r"vw run processes"
    op.found("switch", op.wait("the terminal", text), text, "the terminal is back")
    op.pause(1.3)
    op.key("meta_l", "2")
    op.area = None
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
    op.wait("the console after the session", r"[$] sway 2>sway\.log$")
    op.pause(1.5)
    op.type("exit\n", pace=0.15)
    # The login screen, with the name of the account and the question for its password: from the
    # logout on it is asked for. It is not answered here (test/greetd.sh does that).
    name = rf"Username: +{re.escape(user)}\b"
    op.found("login-again", op.wait("the login screen after the logout", name), name)
    op.pause(3.5)


def kept_secret(op, secrets):
    """Raises Stuck if a secret can be read in what was recorded or printed. Every picture of
    the text console is read: the passphrase is typed there and nowhere else."""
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
    if any(film_read.holds_secret(text, secrets) for text in texts):
        raise Stuck("a secret of the disk is in what was recorded")
    print(f"FILM: neither the passphrase of the disk nor the password of the user is on any of the {len(op.camera.frames)} "
          f"pictures, on the console or on the serial line ({sum(map(len, texts))} characters read)")


def main(image, outdir):
    os.makedirs(outdir, exist_ok=True)
    record = {"error": "the recording did not start"}
    frames = os.path.join(outdir, "frames.bin")
    secrets = [qemu.secret_from("PASSPHRASE_FILE"), qemu.secret_from("LOGIN_PASS_FILE")]
    scratch = tempfile.mkdtemp(prefix="film", dir="/dev/shm" if os.path.isdir("/dev/shm") else None)
    vm = camera = None
    try:
        vm = qemu.Vm(image, rawdisk=True, net=True, screen=os.path.join(scratch, "qmp"))
        qmp = Qmp(os.path.join(scratch, "qmp"))
        camera = Camera(qmp, frames, os.path.join(scratch, "shot.ppm"))
        camera.start()
        op = Operator(vm, qmp, camera)
        user = os.environ.get("LOGIN_USER", "")
        try:
            unlock(op, secrets[0])
            login(op)
            session(op)
            terminal(op)
            layout(op)
            launcher(op)
            browser(op)
            leave(op, user)
        except Exception:
            try:
                _, lines = op.lines()
                if not film_read.holds_secret("\n".join(lines), secrets):
                    print("FILM: what the screen shows:\n" + "\n".join("    " + line for line in lines if line.strip()))
            except Stuck:
                pass
            raise
        end = camera.now()
        camera.stop()
        if camera.error:
            raise Stuck(f"the screen could not be recorded: {camera.error}")
        kept_secret(op, secrets)
        print(f"FILM: {end:.1f} s recorded, {camera.taken} pictures taken ({camera.taken / end:.1f} a second), "
              f"{len(camera.frames)} of them new, {camera.bytes / 1048576:.0f} MiB")
        record = {"width": WIDTH, "height": HEIGHT, "fps": FPS, "seconds": round(end, 3), "steps": op.steps,
                  "frames": camera.frames}
    except Exception as e:
        reason = str(e) if isinstance(e, Stuck) else f"{type(e).__name__}: {e}"
        if any(film_read.holds_secret(reason, [s]) for s in secrets if s):
            reason = "an error whose words cannot be shown"
        print(f"FILM: none: {reason}")
        record = {"error": reason}
    finally:
        if camera:
            camera.stop()
        if vm:
            vm.close()
    if "error" in record and os.path.exists(frames):
        os.remove(frames)
    with open(os.path.join(outdir, "record.json"), "w", encoding="utf-8") as f:
        json.dump(record, f)
        f.write("\n")
    sys.stdout.flush()
    return 1 if "error" in record else 0
