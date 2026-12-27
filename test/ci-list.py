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
this one, its last lines on the guest's serial line are printed, and the next command runs.
Those lines go by the rule of the tests (F30): if a secret of out/test is in them, none is.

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
# Seconds a command may take: four times the slowest one under KVM (test/ci-seconds), and
# half of what the job has (timeout-minutes of `part` in vm.yml). Longer without KVM.
LIMIT = float(os.environ.get("CI_LIST_LIMIT", "1200"))
GRACE = 10  # seconds a command has to end by itself after SIGTERM
SERIAL = "out/test/serial.log"
SERIAL_LINES = 60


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


def secrets():
    """The lines of every small file below out/test that only its owner can read: how the
    tests keep a passphrase or a password. None if one of them cannot be read."""
    found = set()
    for directory, _, names in os.walk(os.path.dirname(SERIAL)):
        for name in names:
            path = os.path.join(directory, name)
            try:
                st = os.lstat(path)
                if stat.S_ISREG(st.st_mode) and not st.st_mode & 0o077 and st.st_size <= 4096:
                    with open(path, "rb") as f:
                        found.update(line.strip() for line in f if line.strip())
            except FileNotFoundError:
                pass
            except OSError:
                return None
    return found


def serial_tail(since, hidden):
    """The last lines of the serial log, if it was written after <since>, as text to print."""
    try:
        if os.stat(SERIAL).st_mtime < since:
            return "ci-list: no serial log of this command\n"
        with open(SERIAL, "rb") as f:
            log = f.read()
    except OSError:
        return "ci-list: no serial log of this command\n"
    if hidden is None or any(h in log for h in hidden):
        return f"ci-list: a secret of out/test is in {SERIAL}, or could not be looked for: withheld\n"
    text = re.sub(r"\x1b\[[0-9;?]*[A-Za-z]", "", log.decode("utf-8", "replace"))
    lines = ["".join(c for c in line if c.isprintable())[:200] for line in re.split(r"[\r\n]+", text)]
    lines = [line for line in lines if line.strip()][-SERIAL_LINES:]
    return f"ci-list: the last {len(lines)} lines of {SERIAL}:\n" + "".join(f"serial| {line}\n" for line in lines)


def docker(*args):
    """What a docker command prints; "" if there is no docker, or it does not answer."""
    try:
        return subprocess.run(["docker", *args], stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=60, check=False).stdout
    except (OSError, subprocess.TimeoutExpired):
        return ""


def end_containers(before):
    """Kills the containers that are not in <before> and have a file or a directory below the
    current one mounted: on a machine with other work, those of others stay."""
    here = os.path.realpath(".")
    for name in set(docker("ps", "-q", "--no-trunc").split()) - before:
        mounts = docker("inspect", "--format", "{{range .Mounts}}{{println .Source}}{{end}}", name).splitlines()
        if any(m == here or m.startswith(here + "/") for m in mounts):
            docker("kill", name)


def end(proc, before):
    """Ends the command <proc>, the processes of its group and its containers. The client of
    docker does not end by a signal while its container runs: the container goes too, and
    once more after the last process that could have started another."""
    for sig in (signal.SIGTERM, signal.SIGKILL):
        try:
            os.killpg(proc.pid, sig)
        except (ProcessLookupError, PermissionError):
            pass
        end_containers(before)
        try:
            proc.wait(GRACE)
        except subprocess.TimeoutExpired:
            pass


def run_one(cmd):
    out = sys.stdout.buffer
    out.write(f"::group::{cmd}\n".encode())
    out.flush()
    before = set(docker("ps", "-q", "--no-trunc").split())
    start, since = time.monotonic(), time.time()
    count = {"ok": 0, "fail": 0}
    proc = subprocess.Popen(
        ["sh", "-c", cmd], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, start_new_session=True
    )

    def read():
        for line in proc.stdout:
            out.write(line)
            out.flush()
            if OK_RE.match(line):
                count["ok"] += 1
            elif FAIL_RE.match(line):
                count["fail"] += 1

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
            # Before the command ends: it takes its secret files with it.
            tail = serial_tail(since, secrets())
            end(proc, before)
            reader.join(GRACE)
            count["fail"] += 1
            out.write(f"\n{tail}FAIL - ci-list: `{cmd}` had not ended after {LIMIT:g} s and was stopped\n".encode())
    except KeyboardInterrupt:  # the command has a process group of its own: ^C did not reach it
        end(proc, before)
        raise
    seconds = round(time.monotonic() - start)
    out.write(b"::endgroup::\n")
    out.flush()
    return {"cmd": cmd, "result": "fail" if hung or proc.returncode else "pass", "seconds": seconds, **count}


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
