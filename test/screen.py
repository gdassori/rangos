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
          passphrase, typed on the keyboard, starts the system.
  failed  a wrong passphrase is typed until the system gives up: what it says stays on the
          screen.

Secrets: the passphrase is read from the file $PASSPHRASE_FILE names and typed only when the
question, which does not echo, is the last line of the screen. Every picture is a file on a
RAM file system for the time it takes to read it. The text read off a picture is printed only
if no part of the passphrase is in it.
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
# The firmware writes on every console it finds, the serial line too; its last words are that
# it starts the disk. An escape sequence says nothing to anybody.
FIRMWARE = re.compile(r"BdsDxe: starting [^\n]*")
ESCAPE = re.compile(r"\x1b\[[0-9;=?]*[A-Za-z]")


class Eyes:
    """What film_record.Operator looks through: a new picture for each look, none kept."""

    def __init__(self, qmp, shot):
        self.qmp, self.shot, self.error = qmp, shot, ""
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
        _, lines = self.op.lines()
        if film_read.holds_secret("\n".join(lines), [self.secret]):
            print("  (the screen holds a part of the passphrase: not shown)")
            return
        print("\n".join("  | " + line for line in lines if line.strip()) or "  | (nothing on the screen)")

    def comes(self, what, pattern, last=False, timeout=60):
        try:
            self.op.wait(what, pattern, timeout=timeout * SLOW, last=last)
        except film_record.Stuck as e:
            return self.check(what, False, str(e))
        return self.check(what, True)

    def last(self):
        return film_read.last_line(self.op.lines()[1])

    def silent(self, what):
        text = self.vm.text()
        started = list(FIRMWARE.finditer(text))
        said = ESCAPE.sub("", text[started[-1].end():]).split() if started else ["(no firmware)"]
        self.check(what, not said, f"{len(said)} words, the first: {' '.join(said[:8])!r}")


def boot(case):
    op = case.op
    if not case.comes("the question for the disk's passphrase is on the screen, on its last line",
                      QUESTION + film_record.REST, last=True):
        return
    # The drivers of the machine are still being loaded: nothing may push the question away.
    op.pause(5 * SLOW)
    case.check("five seconds later it is still the last line", re.search(QUESTION + film_record.REST, case.last()))
    case.vm.send("\n\n")
    op.pause(2 * SLOW)
    case.check("the serial line does not answer it: two Enters there change nothing",
               sum(bool(re.search(QUESTION, line)) for line in op.lines()[1]) == 1)
    op.type(case.secret + "\n", pace=0.07)
    case.comes("the passphrase typed on the keyboard starts the system: the login is on the screen", r"\blogin:")
    case.check("no part of the passphrase is on the screen",
               not film_read.holds_secret("\n".join(op.lines()[1]), [case.secret]))
    case.silent("the serial line asked nothing and said nothing")


def failed(case):
    op = case.op
    if not case.comes("the question is on the screen", QUESTION + film_record.REST, last=True):
        return
    gave_up = r"Launching initramfs emergency recovery shell"
    for tries in range(1, 9):
        op.type("not the passphrase\n", pace=0.05)
        op.pause(2 * SLOW)
        end = time.monotonic() + 60 * SLOW
        while time.monotonic() < end:
            _, lines = op.lines()
            if any(re.search(gave_up, line) for line in lines) or re.search(QUESTION + film_record.REST, film_read.last_line(lines)):
                break
            time.sleep(0.2)
        if any(re.search(gave_up, line) for line in lines):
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
        vm = qemu.Vm(image, rawdisk=True, screen=os.path.join(scratch, "qmp"), smbios_cmdline="")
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
