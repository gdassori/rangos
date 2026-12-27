#!/usr/bin/env python3
"""Test of what the starts of test/login.py that are looked at on their screen leave behind (F97),
without a VM: ./test/login-screen-test.py

As in test/screen-test.py, a stand-in for QEMU writes the passphrase on the serial line, and the
made-up console of test/film-test.py is the screen. That console shows a part of the passphrase
on its last rows, shorter than what the reader of the film takes for a secret. However a start ends
(well, with a check that fails, before the login comes, with an error whose words have the
passphrase in them), the passphrase is in no file, and no part of it is printed: what is told is a
step and numbers. Prints one `ok`/`FAIL` line per check; exits 1 if any failed.
"""
import contextlib
import glob
import importlib.util
import io
import os
import re
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
os.environ.update(FILM_SLOW="0.1", CMD_TIMEOUT="6", LOGIN_USER="user")
import film_record  # noqa: E402
import login  # noqa: E402
import qemu  # noqa: E402

spec = importlib.util.spec_from_file_location("screen_test", os.path.join(HERE, "screen-test.py"))
screen_test = importlib.util.module_from_spec(spec)
spec.loader.exec_module(screen_test)
film_test, check = screen_test.film_test, screen_test.check
PASSPHRASE = film_test.PASSPHRASE
PART = PASSPHRASE[4:11]

SERVICES = ("\n * ERROR: zz-broken failed to start\n", " * zz-slow has taken its time\n")
FAILED = "Did not start: zz-broken (see /var/log/messages)\n"
# The launcher, with the lines of its box as the console's font has them, one byte per row of
# pixels; the reader has no glyph for them.
FRAME = {"\u2500": "00" * 7 + "ff" + "00" * 8, "\u2502": "18" * 16,
         "\u250c": "00" * 7 + "1f" + "18" * 8, "\u2510": "00" * 7 + "f8" + "18" * 8, "\u251c": "18" * 7 + "1f" + "18" * 8,
         "\u2524": "18" * 7 + "f8" + "18" * 8, "\u2514": "18" * 7 + "1f" + "00" * 8, "\u2518": "18" * 7 + "f8" + "00" * 8}
film_test.GLYPHS["console"].update({c: int(bits, 16) for c, bits in FRAME.items()})


def box(*entries, footer=""):
    line, side = "\u2500" * 74, "\u2502"
    text = [f"\u250c{line}\u2510", f"{side}{' >':<74}{side}", f"\u251c{line}\u2524", f"{side}{'':<74}{side}", *(f"{side}{x:<74}{side}" for x in entries),
            f"{side}{'':<74}{side}", f"\u251c{line}\u2524", f"{side} {footer:<54}Tab  M-Enter shell {side}", f"\u2514{line}\u2518"]
    return "".join(f"{'':42}{x}\n" for x in text) + f"{'':62}agent:off  net:off  bat:n/a  10:41\n"


BOX = box("   Type the name of a program.")
USED = box(*(f"   {name:<53}{kind:>15}  " for name, kind in (("sleep", "program"), ("log out", "system"))), footer="Enter  run /usr/bin/sleep")
CLEAR = object()


class Installed(film_test.Console):
    """After the passphrase it does what `then` lists, one thing at every few looks: it says a
    text, clears its screen, or breaks the connection with an error."""

    def __init__(self, *then, **kinds):
        super().__init__(**kinds)
        self.then, self.waited, self.cleared = list(then), 0, False

    def say(self, text, **how):
        super().say(text.replace("Tab  M-Enter shell\n> ", "") if text.startswith("\nmounted") else text, **how)

    def __call__(self, command, **arguments):
        with self.lock:
            self.waited += self.stage == "command"
            if self.waited >= 6 and self.then:
                self.waited, now = 0, self.then.pop(0)
                if isinstance(now, Exception):
                    raise now
                if now is CLEAR:
                    self.screen, self.row, self.column = film_test.Picture(), 0, 0
                    self.cleared = True
                else:
                    (self.top if self.cleared else self.say)(now)
        return super().__call__(command, **arguments)

    def top(self, text):
        """As say, on a screen that is not full yet."""
        for line in re.findall(r"[^\n]*\n|[^\n]+", text):
            super().say(line.rstrip("\n"))
            if line.endswith("\n"):
                self.row, self.column = self.row + 1, 0


def run(tmp, machine):
    """on_screen with that console, logged in: (what it printed, how many checks failed, the files
    that are left with the passphrase in them or in /dev/shm, whether there is a serial log)."""
    with open(qemu.LOG, "w", encoding="utf-8") as f:
        f.write("an earlier machine\n")
    film_record.Qmp = lambda path: machine
    shm, said, login.fails = set(glob.glob("/dev/shm/screen*")), io.StringIO(), 0
    with contextlib.redirect_stdout(said), contextlib.redirect_stderr(said):
        try:
            login.on_screen(qemu, "a disk", "the console", "", r"Tab +M-Enter shell", login.wrong_logged_in)
        except Exception as e:
            print(f"it raised {type(e).__name__}: {e}")
            login.fails += 100
    left = screen_test.holding(tmp) + sorted(set(glob.glob("/dev/shm/screen*")) - shm)
    return said.getvalue(), login.fails, left, os.path.exists(qemu.LOG)


def main():
    if len(sys.argv) != 1:
        print(f"usage: {sys.argv[0]}", file=sys.stderr)
        return 2
    with tempfile.TemporaryDirectory(prefix="login-screen-test") as tmp:
        tempfile.tempdir = tmp
        qemu.LOG = os.path.join(tmp, "serial.log")
        os.mkdir(os.path.join(tmp, "bin"))
        with open(os.path.join(tmp, "bin", "qemu-system-x86_64"), "w", encoding="utf-8") as f:
            f.write(screen_test.STAND_IN)
        os.chmod(f.name, 0o755)
        os.environ["PATH"] = os.path.dirname(f.name) + ":" + os.environ["PATH"]
        qemu.secret_from = {"PASSPHRASE_FILE": PASSPHRASE}.get
        # Shorter than what the reader of the film takes for a secret: only words that are not
        # printed at all are safe.
        check("the part of the passphrase is one the reader lets pass", not film_record.film_read.holds_secret(PART, [PASSPHRASE]))

        os.environ["SAYS"] = ""
        said, fails, left, log = run(tmp, Installed(*SERVICES, CLEAR, FAILED + BOX))
        check("a start as it should be: every check passes", fails == 0 and said.count("ok   - ") == 3, said)
        check("nothing is left of it, no serial log either", not left and not log, str(left))

        said, fails, left, log = run(tmp, Installed(*SERVICES, CLEAR, FAILED + USED))
        check("the same with entries in the box, those used most", fails == 0 and said.count("ok   - ") == 3, said)

        os.environ["SAYS"] = PASSPHRASE + "\r\n"
        said, fails, left, log = run(tmp, Installed(*SERVICES, CLEAR, FAILED + BOX))
        check("the passphrase on the serial line: that check fails, and only that",
              fails == 1 and "FAIL - the console: no secret on the serial line" in said, said.replace(PASSPHRASE, "(the passphrase)"))

        for what, machine, failed, told in (
            ("a row that should not be there", Installed(*SERVICES, CLEAR, PART + "\n" + FAILED + BOX),
             "FAIL - the console: what the services say", "12 rows; not as they should be: rows [0, 1, 2, 3, 4, 5]"),
            ("a service that writes into the box", Installed(*SERVICES, CLEAR, FAILED + USED.replace("sleep ", "* " + PART + " ", 1).replace("program", "       ", 1)),
             "FAIL - the console: what the services say", "12 rows; not as they should be: rows [5]"),
            ("something written after the login", Installed(*SERVICES, CLEAR, FAILED + BOX, *[" "] * 4, *[PART] * 40),
             "FAIL - the console: nothing is written there afterwards", "not the same: rows [10]"),
            ("the login does not come", Installed(*SERVICES, PART + "\n" + PASSPHRASE + "\n"), "FAIL - the console: the machine comes to the login",
             "it stopped at: the login (Stuck)"),
            ("the service does not come", Installed(PART + "\n"), "FAIL - the console: the machine comes to the login",
             "it stopped at: the service that fails (Stuck)"),
            ("an error with the passphrase in its words", Installed(SERVICES[0], RuntimeError(f"cannot type {PASSPHRASE}")),
             "FAIL - the console: the machine comes to the login", "it stopped at: the slow service (Stuck)"),
            ("the passphrase shows while it is typed", Installed(echo="all"), "FAIL - the console: the passphrase could be typed", ""),
        ):
            said, fails, left, log = run(tmp, machine)
            check(f"{what}: it fails, and it is told by numbers and labels", 1 <= fails < 100 and failed in said and told in said
                  and PART not in said, f"{fails} " + said.replace(PASSPHRASE, "(the passphrase)").replace(PART, "(the part)"))
            check(f"{what}: neither the passphrase nor a picture is in a file", not left and not log, str(left))
    print("RESULT " + ("FAILED" if film_test.fails else "OK"))
    return 1 if film_test.fails else 0


if __name__ == "__main__":
    sys.exit(main())
