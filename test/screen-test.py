#!/usr/bin/env python3
"""Test of what test/screen.py leaves behind (T02.19), without a VM: ./test/screen-test.py

A stand-in for QEMU writes the passphrase on the serial line, which the installed system must
never do, and the made-up console of test/film-test.py is the screen. However the boot ends (to its
end, a check that fails before the passphrase is typed, one that fails after it, an error of the
program) the passphrase is in no file, and what is printed has the number of the words only.
With the same reader every other mode of test/qemu.py keeps its serial log: that shows that the
stand-in does reach a file where there is one. Prints one `ok`/`FAIL` line per check; exits 1 if
any failed.
"""
import contextlib
import glob
import importlib.util
import io
import os
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import film_record  # noqa: E402
import qemu  # noqa: E402
import screen  # noqa: E402

spec = importlib.util.spec_from_file_location("film_test", os.path.join(HERE, "film-test.py"))
film_test = importlib.util.module_from_spec(spec)
spec.loader.exec_module(film_test)
Console, PASSPHRASE, check = film_test.Console, film_test.PASSPHRASE, film_test.check

# In the place of QEMU: the last words of the firmware, then those of $SAYS, then nothing until
# it is stopped.
STAND_IN = r"""#!/bin/sh
printf 'BdsDxe: starting Boot0002 "a disk"\r\n%s' "$SAYS"
exec cat > /dev/null
"""


def holding(place):
    """The files under a directory that have the passphrase in them."""
    found = []
    for path in (os.path.join(d, name) for d, _, names in os.walk(place) for name in names):
        with open(path, "rb") as f:
            if PASSPHRASE.encode() in f.read():
                found.append(os.path.relpath(path, place))
    return found


def run(tmp, machine, case="boot", says=PASSPHRASE + "\r\n"):
    """main of test/screen.py with that console: (exit status or the error, what it printed,
    the files that are left with the passphrase in them, whether there is a serial log)."""
    os.environ["SAYS"] = says
    with open(qemu.LOG, "w", encoding="utf-8") as f:
        f.write("an earlier machine\n")
    film_record.Qmp = lambda path: machine
    shm, said = set(glob.glob("/dev/shm/screen*")), io.StringIO()
    with contextlib.redirect_stdout(said), contextlib.redirect_stderr(said):
        try:
            rc = screen.main("a disk", case)
        except Exception as e:
            rc = type(e).__name__
    left = holding(tmp) + sorted(set(glob.glob("/dev/shm/screen*")) - shm)
    return rc, said.getvalue(), left, os.path.exists(qemu.LOG)


def main():
    if len(sys.argv) != 1:
        print(f"usage: {sys.argv[0]}", file=sys.stderr)
        return 2
    screen.SLOW = film_record.SLOW = 0.1
    with tempfile.TemporaryDirectory(prefix="screen-test") as tmp:
        tempfile.tempdir = tmp
        qemu.LOG = os.path.join(tmp, "serial.log")
        os.mkdir(os.path.join(tmp, "bin"))
        with open(os.path.join(tmp, "bin", "qemu-system-x86_64"), "w", encoding="utf-8") as f:
            f.write(STAND_IN)
        os.chmod(f.name, 0o755)
        os.environ["PATH"] = os.path.dirname(f.name) + ":" + os.environ["PATH"]
        qemu.secret_from = {"PASSPHRASE_FILE": PASSPHRASE}.get

        rc, said, left, log = run(tmp, Console(), says="")
        check("a serial line that says nothing: every check of the boot passes", rc == 0 and "FAIL" not in said
              and "ok   - the serial line asked nothing and said nothing" in said, f"{rc} {said}")
        check("there is no serial log, not even that of an earlier machine", not log and not left)

        rc, said, left, log = run(tmp, Console())
        check("the passphrase on the serial line: the check that it said nothing fails, and only that", rc == 1 and said.count("FAIL") == 1
              and "FAIL - the serial line asked nothing and said nothing" in said, f"{rc} {said.replace(PASSPHRASE, '(the passphrase)')}")
        words = len(PASSPHRASE.split())
        check("it is in no file, and what is printed is how much there was", not left and not log and PASSPHRASE not in said
              and f"({words} words, " in said, str(left))

        for what, machine, case, failed in (
            ("before the passphrase is typed", Console(late="passphrase"), "boot", "FAIL - five seconds later"),
            ("after the passphrase is typed", Console(echo="all"), "boot", "FAIL - the passphrase, typed on the keyboard"),
            # This console knows no wrong passphrase, and stops the program at the first.
            ("an error of the program", Console(), "failed", "ok   - the question is on the screen"),
        ):
            rc, said, left, log = run(tmp, machine, case)
            check(f"the same when the boot ends early: {what}", rc == ("AssertionError" if case == "failed" else 1) and failed in said
                  and not left and not log and PASSPHRASE not in said, f"{rc} {left} {said.replace(PASSPHRASE, '(the passphrase)')}")

        os.environ["SAYS"] = PASSPHRASE + "\r\n"
        for what, options in (("an installed disk", {}), ("the film", {"screen": os.path.join(tmp, "qmp")})):
            vm = qemu.Vm("a disk", rawdisk=True, **options)
            end = time.monotonic() + 10
            while PASSPHRASE not in vm.text() and time.monotonic() < end:
                time.sleep(0.05)
            vm.close()
            check(f"the other modes keep their serial log, and it has what came on the line ({what})", holding(tmp) == ["serial.log"], str(holding(tmp)))
            os.remove(qemu.LOG)
    print("RESULT " + ("FAILED" if film_test.fails else "OK"))
    return 1 if film_test.fails else 0


if __name__ == "__main__":
    sys.exit(main())
