#!/usr/bin/env python3
"""Runs every command of a test list (test/ci.list and its drop-ins, test/ci.d/*.list) and
records one result per command.

Usage: test/ci-list.py <list> <out_prefix>
       test/ci-list.py --list <list>

Each non-blank, non-comment line of <list> is one shell command, run with `sh -c` from the
current directory with no stdin. Every command runs even if an earlier one failed. Its
output (stdout and stderr together) is passed through to this script's stdout as it comes,
inside a `::group::` block, and the lines a test prints for its own checks are counted:
a line starting with `ok` followed by a blank is one passed check, a line starting with
`FAIL` one failed check (the convention of test/installer.sh and the other tests here).
What Python's unittest says at its end counts too: `Ran 7 tests in 0.1s` are seven passed
checks once its own `OK` has followed, less those that `OK (skipped=2)` names; with `FAILED`
in its place none passed, and at least one check failed. Lines of others may stand between.
A command passes if it ends with exit status 0, at least one check passed and none failed: one
that ends with 0 and says of no check that it passed tested nothing, as far as anybody can see
(F121), and one that says FAIL and ends with 0 has lost its exit status on the way (F157). A test
that makes something fail on purpose prints what came of it in a line of its own.

Drop-ins: the directory next to <list> named after it with `.d` in place of `.list`
(test/ci.d for test/ci.list) holds more lists in the same format, one file per task, so
that a new test adds a file instead of a line to a file every branch edits. The commands
of <list> run first, in order, then those of the drop-ins sorted by file name in byte
order, each file's lines in order. Nothing runs, and the exit status is 2, if:
  - the same command is listed twice, in any two places (both are named);
  - a drop-in cannot be read or holds no command;
  - the directory holds anything not named `*.list`, except the file `README`.
A directory that does not exist is no drop-ins.

A command that has not ended after LIMIT seconds, output and all, has failed (F125): it is
ended with every process of its group and every container it started on a directory below
this one, and the next command runs. Of the guest's serial log no character is printed, only
which of the MARKERS came last: a console shows what is typed and what is for the user's eyes
only, and no search for the known secrets finds all of that.

`--list` runs nothing: it prints one `<file>:<line>: <command>` line per command, in the
order they would run, after the same checks.

Writes <out_prefix>.json (a list of {cmd, result, seconds, ok, fail}) and <out_prefix>.md
(the same as a table); appends the table to $GITHUB_STEP_SUMMARY when that is set. Exits 1
if any command failed, 0 otherwise, 2 on a usage error or a list error.
"""
import json
import os
import re
import signal
import stat
import subprocess
import sys
import threading
import time

OK_RE = re.compile(rb"^ok\s")
FAIL_RE = re.compile(rb"^FAIL\b")
UNITTEST_RE = re.compile(rb"^Ran (\d+) tests? in ")
VERDICT_RE = re.compile(rb"^(OK|FAILED|NO TESTS RAN)(?: \((?:.*\bskipped=(\d+))?.*\))?\s*$")
SILENT = "failed: it ended with exit status 0 and printed no line `ok   - <check>`, nor did a test of unittest pass: did it test anything?"
LOST = "failed: it ended with exit status 0, but a check of it failed (a line `FAIL`, or unittest's `FAILED`)"
# Seconds a command may take: four times the slowest one under KVM (test/ci-seconds), and
# half of what the job has (timeout-minutes of `part` in vm.yml). Longer without KVM.
LIMIT = float(os.environ.get("CI_LIST_LIMIT", "1200"))
GRACE = 10  # seconds a command has to end by itself after SIGTERM
SERIAL = "out/test/serial.log"
SERIAL_BYTES = 1 << 20  # how much of its end is looked at
# Whole lines of the serial log, and what is said of them. Colours may come before one.
MARKERS = (
    (re.compile(rb"OS-READY"), "the guest was up"),
    (re.compile(rb"@@B42@@"), "a script of the test had begun in the guest"),
    (re.compile(rb"@@E\d{1,3}@@"), "a script of the test had ended in the guest"),
)
COLOUR_RE = re.compile(rb"^(?:\x1b\[[0-9;]*m)*")


class ListError(Exception):
    """One or more errors in the list or its drop-ins; nothing may run."""


def commands(path):
    """[(line number, command), ...] of one list file."""
    found = []
    with open(path, encoding="utf-8") as f:
        for number, line in enumerate(f, 1):
            line = line.strip()
            if line and not line.startswith("#"):
                found.append((number, line))
    return found


def dropin_dir(list_path):
    """test/ci.d for test/ci.list."""
    return (list_path[: -len(".list")] if list_path.endswith(".list") else list_path) + ".d"


def entries(list_path):
    """[(file, line number, command), ...] in the order the commands run: the list, then
    its drop-ins in the byte order of their file names. Raises ListError naming every
    error found."""
    errors = []
    files = [list_path]
    directory = dropin_dir(list_path)
    if os.path.isdir(directory):
        for name in sorted(os.listdir(directory), key=os.fsencode):
            path = os.path.join(directory, name)
            if name.endswith(".list") and name != ".list":
                files.append(path)
            elif name != "README":
                errors.append(f"{path}: not a drop-in (only *.list files and README belong in {directory})")
    found = []
    first = {}
    for path in files:
        try:
            lines = commands(path)
        except (OSError, UnicodeDecodeError) as e:
            errors.append(f"{path}: cannot be read: {e.strerror if isinstance(e, OSError) else e}")
            continue
        if not lines and path != list_path:
            errors.append(f"{path}: an empty drop-in (no command)")
        for number, cmd in lines:
            place = f"{path}:{number}"
            if cmd in first:
                errors.append(f"{place}: `{cmd}` is already listed at {first[cmd]}")
            else:
                first[cmd] = place
                found.append((path, number, cmd))
    if errors:
        raise ListError("\n".join(errors))
    return found


def serial_state():
    """What tells one serial log from another, and one that has grown; None: there is none."""
    try:
        st = os.lstat(SERIAL)
        return st.st_ino, st.st_mtime_ns, st.st_size
    except OSError:
        return None


def serial_marker(before):
    """Where the guest stood, if the serial log is not as it was <before>, as text to print."""
    if serial_state() in (None, before):
        return "no serial log of this command"
    try:
        # A fifo or a device in its place is not waited for, a link not followed.
        with open(os.open(SERIAL, os.O_RDONLY | os.O_NONBLOCK | os.O_NOFOLLOW), "rb") as f:
            st = os.fstat(f.fileno())
            if not stat.S_ISREG(st.st_mode):
                return f"{SERIAL} is not a file"
            start = f.seek(max(0, st.st_size - SERIAL_BYTES))
            # Not the piece of a line at either end: whole lines only.
            lines = f.read(SERIAL_BYTES).split(b"\n")[1 if start else 0:-1]
    except OSError as e:
        return f"{SERIAL} cannot be read: {e.strerror}"
    for line in reversed(lines):
        for marker, label in MARKERS:
            if marker.fullmatch(COLOUR_RE.sub(b"", line).rstrip(b"\r")):
                return f"the last known marker in {SERIAL}: {label}"
    return f"no known marker in {SERIAL}"


def docker(*args):
    """What a docker command prints; None if it failed, did not answer, or is not there."""
    try:
        r = subprocess.run(["docker", *args], stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=60, check=False)
    except (OSError, ValueError, subprocess.TimeoutExpired):
        return None
    return r.stdout if r.returncode == 0 else None


def containers():
    """The running containers, each with what it has mounted; None if that is not known."""
    listed = docker("ps", "--no-trunc", "--format", "{{.ID}} {{.Mounts}}")
    return None if listed is None else {name: mounts.split(",") for name, _, mounts in (x.partition(" ") for x in listed.splitlines())}


def end_containers(before):
    """Kills the containers that are not in <before> and have a file or a directory below the
    current one mounted: on a machine with other work, those of others stay. Without both
    lists none is killed. Returns whether they were there."""
    now = containers() if before is not None else None
    if now is None:
        return False
    here = os.path.realpath(".")
    for name in now.keys() - before.keys():
        if any(m == here or m.startswith(here + "/") for m in now[name]):
            docker("kill", name)
    return True


def end(proc, before):
    """Ends the command <proc>, the processes of its group and its containers. The client of
    docker does not end by a signal while its container runs: the container goes too, and
    once more after the last process that could have started another. Returns whether the
    containers could be looked for that last time."""
    for sig in (signal.SIGTERM, signal.SIGKILL):
        try:
            os.killpg(proc.pid, sig)
        except (ProcessLookupError, PermissionError):
            pass
        looked = end_containers(before)
        try:
            proc.wait(GRACE)
        except subprocess.TimeoutExpired:
            pass
    return looked


def run_one(cmd):
    out = sys.stdout.buffer
    out.write(f"::group::{cmd}\n".encode())
    out.flush()
    before = containers()
    serial = serial_state()
    start = time.monotonic()
    ok = fail = 0
    units = None  # what a `Ran N tests` said, until its verdict comes
    proc = subprocess.Popen(
        ["sh", "-c", cmd], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, start_new_session=True
    )

    def read():
        nonlocal ok, fail, units
        for line in proc.stdout:
            out.write(line)
            out.flush()
            if OK_RE.match(line):
                ok += 1
            elif FAIL_RE.match(line):
                fail += 1
            elif m := UNITTEST_RE.match(line):
                units = int(m.group(1))
            elif units is not None and (m := VERDICT_RE.match(line)):
                if m.group(1) == b"OK":
                    ok += max(0, units - int(m.group(2) or 0))
                elif m.group(1) == b"FAILED":
                    fail = max(1, fail)  # unittest has a `FAIL: ` line for a failure, none for an error
                units = None

    reader = threading.Thread(target=read, daemon=True)
    try:
        reader.start()
        reader.join(LIMIT)
        hung = reader.is_alive()
        if not hung:
            try:
                proc.wait(max(1, start + LIMIT - time.monotonic()))
            except subprocess.TimeoutExpired:
                hung = True
        if hung:
            looked = end(proc, before)
            reader.join(GRACE)
            fail += 1
            if not looked:
                out.write(b"\nci-list: docker did not say which containers run, or ran before: none was killed\n")
            # After the end, which nothing here can keep from happening.
            out.write(f"\nci-list: {serial_marker(serial)}\nFAIL - ci-list: `{cmd}` had not ended after {LIMIT:g} s and was stopped\n".encode())
    except KeyboardInterrupt:  # the command has a process group of its own: ^C did not reach it
        end(proc, before)
        raise
    rc = proc.returncode or int(hung)
    seconds = round(time.monotonic() - start)
    passed = rc == 0 and ok > 0 and not fail
    if rc == 0 and not passed:
        out.write(f"ci-list: {LOST if fail else SILENT}\n".encode())
    out.write(b"::endgroup::\n")
    out.flush()
    return {"cmd": cmd, "result": "pass" if passed else "fail", "seconds": seconds, "ok": ok, "fail": fail}


def table(results):
    lines = ["| test | result | seconds | checks ok | checks FAIL |", "|---|---|---|---|---|"]
    for r in results:
        res = "pass" if r["result"] == "pass" else "FAIL"
        lines.append(f"| `{r['cmd']}` | {res} | {r['seconds']} | {r['ok']} | {r['fail']} |")
    return "\n".join(lines) + "\n"


def main():
    listing = len(sys.argv) == 3 and sys.argv[1] == "--list"
    if len(sys.argv) != 3 or (sys.argv[1].startswith("-") and not listing):
        print(f"usage: {sys.argv[0]} <list> <out_prefix>\n       {sys.argv[0]} --list <list>", file=sys.stderr)
        return 2
    list_path = sys.argv[2] if listing else sys.argv[1]
    try:
        todo = entries(list_path)
    except ListError as e:
        for line in str(e).split("\n"):
            print(f"ci-list: error: {line}", file=sys.stderr)
        print("ci-list: nothing was run", file=sys.stderr)
        return 2
    if listing:
        for path, number, cmd in todo:
            print(f"{path}:{number}: {cmd}")
        return 0
    prefix = sys.argv[2]
    os.makedirs(os.path.dirname(os.path.abspath(prefix)), exist_ok=True)
    results = []
    for _, _, cmd in todo:
        results.append(run_one(cmd))
        # Rewritten after every command: a job cancelled or timed out half-way still leaves
        # the results so far for the report.
        with open(prefix + ".json", "w", encoding="utf-8") as f:
            json.dump(results, f, indent=2)
            f.write("\n")
    md = table(results)
    with open(prefix + ".md", "w", encoding="utf-8") as f:
        f.write(md)
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as f:
            f.write("### Task tests (test/ci.list)\n\n" + md + "\n")
    failed = [r["cmd"] for r in results if r["result"] != "pass"]
    print(f"ci-list: {len(results) - len(failed)} of {len(results)} test(s) passed")
    for cmd in failed:
        print(f"ci-list: FAILED: {cmd}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
