#!/usr/bin/env python3
"""Runs every command of a test list (test/ci.list) and records one result per line.

Usage: test/ci-list.py <list> <out_prefix>

Each non-blank, non-comment line of <list> is one shell command, run with `sh -c` from the
current directory with no stdin. Every command runs even if an earlier one failed. Its
output (stdout and stderr together) is passed through to this script's stdout as it comes,
inside a `::group::` block, and the lines a test prints for its own checks are counted:
a line starting with `ok` followed by a blank is one passed check, a line starting with
`FAIL` one failed check (the convention of test/installer.sh and the other tests here).

Writes <out_prefix>.json (a list of {cmd, result, seconds, ok, fail}) and <out_prefix>.md
(the same as a table); appends the table to $GITHUB_STEP_SUMMARY when that is set. Exits 1
if any command failed, 0 otherwise, 2 on a usage error.
"""
import json
import os
import re
import subprocess
import sys
import time

OK_RE = re.compile(rb"^ok\s")
FAIL_RE = re.compile(rb"^FAIL\b")


def commands(path):
    with open(path, encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if line and not line.startswith("#"):
                yield line


def run_one(cmd):
    out = sys.stdout.buffer
    out.write(f"::group::{cmd}\n".encode())
    out.flush()
    start = time.monotonic()
    ok = fail = 0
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
    rc = proc.wait()
    seconds = round(time.monotonic() - start)
    out.write(b"::endgroup::\n")
    out.flush()
    return {"cmd": cmd, "result": "pass" if rc == 0 else "fail", "seconds": seconds, "ok": ok, "fail": fail}


def table(results):
    lines = ["| test | result | seconds | checks ok | checks FAIL |", "|---|---|---|---|---|"]
    for r in results:
        res = "pass" if r["result"] == "pass" else "FAIL"
        lines.append(f"| `{r['cmd']}` | {res} | {r['seconds']} | {r['ok']} | {r['fail']} |")
    return "\n".join(lines) + "\n"


def main():
    if len(sys.argv) != 3:
        print(f"usage: {sys.argv[0]} <list> <out_prefix>", file=sys.stderr)
        return 2
    list_path, prefix = sys.argv[1:3]
    os.makedirs(os.path.dirname(os.path.abspath(prefix)), exist_ok=True)
    results = []
    for cmd in commands(list_path):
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
