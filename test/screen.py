"""The installed system on a machine with a screen and a keyboard (T02.19). Runs in the QEMU
test container (`qemu.py screen <disk> <case>`, started by test/screen.sh); pure python3
stdlib. The disk is one installed with the defaults (test/mkinstalled.sh, SCREEN_ONLY=1).

What the screen shows is read off a picture QEMU takes of it, and every key is an event of
QEMU's keyboard: the hands and eyes are those of the film (film_record.py, film_read.py).
Nothing is added to the kernel command line from outside, and nothing of the boot is written
to the disk. The serial line is attached, as on a machine that has a port, and must stay
silent after the firmware.

Cases:
  boot    the question for the passphrase is on the screen and stays there; the right
          passphrase, typed on the keyboard, starts the system, and no other question comes.
  failed  a wrong passphrase is typed until the system gives up: what it says stays on the
          screen.

Secrets: the passphrase is read from the file $PASSPHRASE_FILE names and typed only when the
question, which does not echo, is the last line of the screen; Enter follows only if the
screen is then still, pixel for pixel, what it was before. Every picture is a file on a RAM
file system for the time it takes to read it, and is removed whatever happens. From the first
key of the passphrase on nothing the screen shows is printed any more, nor the words of an
error of the keyboard, which may name a key. What comes on the serial line is held in memory
only, in both cases and however they end: it is in no file (out/test/serial.log is not
written), and of what it should not have said only the amount is told. test/screen-test.py
checks this without a VM.
"""
import os
import re
import shutil
import sys
import tempfile
import time

import film_read
import film_record
import qemu

SLOW = film_record.SLOW
QUESTION = r"[Ee]nter passphrase for \S+:"
# After it the user is logged in (T08.1): the prompt of the shell, with no question before it.
PROMPT = r"^\S+:~[$]"
LOGIN = ("a question for a name or a password", r"\blogin:|[Pp]assword:|Username:")
# The firmware writes on every console it finds, the serial line too; its last words are that
# it starts the disk. An escape sequence says nothing to anybody.
FIRMWARE = re.compile(r"BdsDxe: starting [^\n]*")
ESCAPE = re.compile(r"\x1b\[[0-9;=?]*[A-Za-z]")


class Eyes:
    """What film_record.Operator looks through: a new picture for each look, none kept."""

    def __init__(self, qmp, shot):
        self.qmp, self.shot, self.error = qmp, shot, None
        self.began = time.monotonic()

    def now(self):
        return time.monotonic() - self.began

    @property
    def latest(self):
        self.qmp("screendump", filename=self.shot)
        try:
            with open(self.shot, "rb") as f:
                return self.now(), film_read.parse_ppm(f.read())
        finally:
            if os.path.exists(self.shot):
                os.remove(self.shot)


class Case:
    def __init__(self, vm, op, secret):
        self.vm, self.op, self.secret, self.failed = vm, op, secret, False

    def check(self, what, good, why=""):
        print(f"ok   - {what}" if good else f"FAIL - {what}" + (f" ({why})" if why else ""), flush=True)
        self.failed |= not good
        if not good:
            self.show()
        return good

    def show(self):
        if self.op.typed_secret:
            print("  (the passphrase has been typed: what the screen shows is not printed)")
            return
        _, lines = self.op.lines()
        print("\n".join("  | " + line for line in lines if line.strip()) or "  | (nothing on the screen)")

    def comes(self, what, pattern, last=False, timeout=60, never=None):
        try:
            self.op.wait(what, pattern, timeout=timeout * SLOW, last=last, never=never)
        except film_record.Stuck as e:
            return self.check(what, False, str(e))
        return self.check(what, True)

    def last(self):
        return film_read.last_line(self.op.lines()[1])

    def silent(self, what):
        text = self.vm.text()
        started = list(FIRMWARE.finditer(text))
        if not started:
            self.check(what, False, "the firmware did not say that it starts the disk")
            return
        said = ESCAPE.sub("", text[started[-1].end():])
        self.check(what, not said.split(), f"{len(said.split())} words, {len(said)} characters: not printed, not kept")


def boot(case):
    op = case.op
    if not case.comes("the question for the disk's passphrase is on the screen, on its last line",
                      QUESTION + film_record.REST, last=True):
        return
    # The drivers of the machine are still being loaded: nothing may push the question away.
    op.pause(5 * SLOW)
    if not case.check("five seconds later it is still the last line", re.search(QUESTION + film_record.REST, case.last())):
        return
    case.vm.send("\n\n")
    op.pause(2 * SLOW)
    if not case.check("the serial line does not answer it: two Enters there change nothing",
                      re.search(QUESTION + film_record.REST, case.last())
                      and sum(bool(re.search(QUESTION, line)) for line in op.lines()[1]) == 1):
        return
    question = film_record.Question.last_on(op.camera.latest[1], QUESTION, op.reader, "the passphrase")
    if not case.check("nothing is after the question (every pixel but the cursor)", question):
        return
    op.typed_secret = True
    try:
        op.type(case.secret, pace=0.07)
        op.pause(film_record.ECHO * SLOW)
        same = question.untouched(op.camera.latest[1])
        if not case.check("the passphrase, typed on the keyboard, changes nothing on the screen (every pixel but the cursor)", same):
            return
        op.key("ret")
    except Exception:
        case.check("the passphrase can be typed on the keyboard", False)
        return
    # On the last line: the login comes after the services, which write nothing after it (F97).
    case.comes("and starts the system: the shell of the user is on the screen, and no question for a name or a password came before it",
               PROMPT + film_record.REST, last=True, never=LOGIN)
    case.silent("the serial line asked nothing and said nothing")


def failed(case):
    op = case.op
    if not case.comes("the question is on the screen", QUESTION + film_record.REST, last=True):
        return
    gave_up = r"Launching initramfs emergency recovery shell"
    # Each try is answered before the next one is typed: trying a key takes seconds, and the
    # question already answered is the last line until then.
    refused = r"No key available with this passphrase"
    for tries in range(1, 9):
        op.type("not the passphrase\n", pace=0.05)
        end = time.monotonic() + 60 * SLOW
        while time.monotonic() < end:
            _, lines = op.lines()
            over = any(re.search(gave_up, line) for line in lines)
            asked = re.search(QUESTION + film_record.REST, film_read.last_line(lines))
            if over or (asked and sum(bool(re.search(refused, line)) for line in lines) == tries):
                break
            time.sleep(0.2)
        else:
            case.check(f"wrong passphrase {tries} is answered on the screen", False)
            return
        if over:
            break
    if not case.check(f"the system gives up after {tries} wrong passphrases and says so on the screen",
                      any(re.search(gave_up, line) for line in lines)):
        return
    op.pause(5 * SLOW)
    _, lines = op.lines()
    case.check("what failed is there with it, and both stay: the root could not be mounted",
               any(re.search(r"Mounting root.*failed|mounting .* failed", line) for line in lines)
               and any(re.search(gave_up, line) for line in lines))
    print("  what the screen shows:")
    case.show()
    case.silent("the serial line said nothing of it")


def main(image, name):
    secret = qemu.secret_from("PASSPHRASE_FILE")
    if not secret:
        print("FAIL - no passphrase: $PASSPHRASE_FILE")
        return 1
    scratch = tempfile.mkdtemp(prefix="screen", dir="/dev/shm")
    vm = None
    try:
        vm = qemu.Vm(image, rawdisk=True, screen=os.path.join(scratch, "qmp"), serial_log=False)
        qmp = film_record.Qmp(os.path.join(scratch, "qmp"))
        op = film_record.Operator(vm, qmp, Eyes(qmp, os.path.join(scratch, "shot.ppm")))
        case = Case(vm, op, secret)
        try:
            {"boot": boot, "failed": failed}[name](case)
        except film_record.Stuck as e:
            case.check(f"the case {name} came to its end", False, str(e))
        return 1 if case.failed else 0
    finally:
        if vm:
            vm.close()
        shutil.rmtree(scratch, ignore_errors=True)
        sys.stdout.flush()
