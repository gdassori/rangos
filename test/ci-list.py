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
A command passes if it ends with exit status 0 and at least one check passed: one that ends
with 0 and says of no check that it passed tested nothing, as far as anybody can see (F121).

Drop-ins: the directory next to <list> named after it with `.d` in place of `.list`
(test/ci.d for test/ci.list) holds more lists in the same format, one file per task, so
that a new test adds a file instead of a line to a file every branch edits. The commands
of <list> run first, in order, then those of the drop-ins sorted by file name in byte
order, each file's lines in order. Nothing runs, and the exit status is 2, if:
  - the same command is listed twice, in any two places (both are named);
  - a drop-in cannot be read or holds no command;
  - the directory holds anything not named `*.list`, except the file `README`.
A directory that does not exist is no drop-ins.

`--list` runs nothing: it prints one `<file>:<line>: <command>` line per command, in the
order they would run, after the same checks.

Writes <out_prefix>.json (a list of {cmd, result, seconds, ok, fail}) and <out_prefix>.md
(the same as a table); appends the table to $GITHUB_STEP_SUMMARY when that is set. Exits 1
if any command failed, 0 otherwise, 2 on a usage error or a list error.
"""
import json
import os
import re
import subprocess
import sys
import time

OK_RE = re.compile(rb"^ok\s")
FAIL_RE = re.compile(rb"^FAIL\b")
UNITTEST_RE = re.compile(rb"^Ran (\d+) tests? in ")
VERDICT_RE = re.compile(rb"^(OK|FAILED|NO TESTS RAN)(?: \((?:.*\bskipped=(\d+))?.*\))?\s*$")
SILENT = "failed: it ended with exit status 0 and printed no line `ok   - <check>`, nor did a test of unittest pass: did it test anything?"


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


def run_one(cmd):
    out = sys.stdout.buffer
    out.write(f"::group::{cmd}\n".encode())
    out.flush()
    start = time.monotonic()
    ok = fail = 0
    units = None  # what a `Ran N tests` said, until its verdict comes
    proc = subprocess.Popen(
        ["sh", "-c", cmd], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT
    )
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
    rc = proc.wait()
    seconds = round(time.monotonic() - start)
    if rc == 0 and ok <= 0:
        out.write(f"ci-list: {SILENT}\n".encode())
    out.write(b"::endgroup::\n")
    out.flush()
    return {"cmd": cmd, "result": "pass" if rc == 0 and ok > 0 else "fail", "seconds": seconds, "ok": ok, "fail": fail}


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
