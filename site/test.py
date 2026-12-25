#!/usr/bin/env python3
"""Tests of the report pipeline that need no VM: test/ci-collect.py -> site/add_run.py ->
site/build.py -> site/check.py, on made-up reports in a temporary directory.

Usage: site/test.py

  1. Nothing but the intended report files reaches the site. A report directory that also
     holds an unrelated file, next to a serial log (out/test/serial.log) with a marker
     string in it, is collected, added and built - once for a run that passed and once
     for a run that failed before the desktop smoke test. Afterwards the run's directory
     holds exactly the allowed files, and the marker strings are in no file of the site.
  2. site/check.py refuses a site whose run records a passing test/showcase.sh but has
     no showcase manifest, or a manifest without captures; it accepts the complete run
     and an older run that recorded no tests at all.
Prints one `ok`/`FAIL` line per check; exits 1 if any failed.
"""
import json
import os
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
SERIAL_MARK = "SERIAL-LOG-MARKER-5f1c"
EXTRA_MARK = "EXTRA-FILE-MARKER-9a2e"
# The 8-byte signature, then enough of a header for a file to be taken as a PNG.
PNG = b"\x89PNG\r\n\x1a\n" + b"\x00\x00\x00\rIHDR" + b"\x00" * 17

fails = 0


def check(desc, cond, detail=""):
    global fails
    if cond:
        print(f"ok   - {desc}")
    else:
        print(f"FAIL - {desc}" + (f": {detail}" if detail else ""))
        fails += 1


def py(script, *args, cwd=None, env=None):
    return subprocess.run(
        [sys.executable, os.path.join(ROOT, script), *args],
        cwd=cwd, env={**os.environ, **(env or {})}, capture_output=True, text=True, check=False,
    )


def make_job(tmp, name, passed):
    """A job directory as the test job leaves it before the collect step."""
    job = os.path.join(tmp, name)
    os.makedirs(os.path.join(job, "out", "test"))
    os.makedirs(os.path.join(job, "out", "ci", "showcase"))
    os.makedirs(os.path.join(job, "out", "report"))
    shutil.copy(os.path.join(ROOT, "recipe.conf"), job)
    with open(os.path.join(job, "out", "test", "serial.log"), "w", encoding="utf-8") as f:
        f.write(f"boot messages\n{SERIAL_MARK}\n")
    report = os.path.join(job, "out", "report")
    for extra in ("notes.txt", "debug.log", "extra.png.txt"):
        with open(os.path.join(report, extra), "w", encoding="utf-8") as f:
            f.write(EXTRA_MARK + "\n")
    with open(os.path.join(report, "unlisted.png"), "wb") as f:
        f.write(PNG + EXTRA_MARK.encode())
    tests = [{"cmd": "test/showcase.sh", "result": "pass", "seconds": 30, "ok": 40, "fail": 0}]
    if passed:
        with open(os.path.join(report, "01-desktop.png"), "wb") as f:
            f.write(PNG)
        run = {"commit": "0" * 40, "date": "2026-12-25T10:00:00Z", "pass": True,
               "steps": {"desktop": "ok"}, "images": {"01-desktop.png": {"bytes": len(PNG)}}}
        with open(os.path.join(report, "run.json"), "w", encoding="utf-8") as f:
            json.dump(run, f)
    else:
        tests.append({"cmd": "test/other.sh", "result": "fail", "seconds": 1, "ok": 0, "fail": 1})
    with open(os.path.join(job, "out", "ci", "ci-tests.json"), "w", encoding="utf-8") as f:
        json.dump(tests, f)
    showcase = os.path.join(job, "out", "ci", "showcase")
    with open(os.path.join(showcase, "rang-help.txt"), "w", encoding="utf-8") as f:
        f.write("usage: rang <verb>\n")
    with open(os.path.join(showcase, "stray.txt"), "w", encoding="utf-8") as f:
        f.write(EXTRA_MARK + "\n")
    index = {"vw_mode": "check", "captures": [
        {"id": "rang-help", "title": "rang", "command": "rang --help", "kind": "text",
         "file": "rang-help.txt", "exit_status": 0}]}
    with open(os.path.join(showcase, "index.json"), "w", encoding="utf-8") as f:
        json.dump(index, f)
    return job


def files_under(path):
    out = []
    for base, _, names in os.walk(path):
        out += [os.path.relpath(os.path.join(base, n), path) for n in names]
    return sorted(out)


def marker_hits(site):
    hits = []
    for rel in files_under(site):
        with open(os.path.join(site, rel), "rb") as f:
            data = f.read()
        hits += [f"{rel} ({m})" for m in (SERIAL_MARK, EXTRA_MARK) if m.encode() in data]
    return hits


def test_allow_list(tmp):
    for name, passed, run_id in (("passed", True, "200"), ("failed", False, "100")):
        job = make_job(tmp, name, passed)
        site = os.path.join(tmp, f"site-{name}")
        os.makedirs(site)
        r = py("test/ci-collect.py", cwd=job, env={"GITHUB_STEP_SUMMARY": ""})
        check(f"{name} run: ci-collect.py succeeds", r.returncode == 0, r.stderr.strip())
        report = os.path.join(job, "out", "report")
        check(f"{name} run: no serial log in the report directory",
              not os.path.exists(os.path.join(report, "serial.log")))
        r = py("site/add_run.py", site, run_id, report)
        check(f"{name} run: add_run.py succeeds", r.returncode == 0, r.stderr.strip())
        r = py("site/build.py", site)
        check(f"{name} run: build.py succeeds", r.returncode == 0, r.stderr.strip())
        r = py("site/check.py", site)
        check(f"{name} run: check.py accepts the site", r.returncode == 0, r.stderr.strip())
        want = ["index.html", "run.json", "showcase/index.json", "showcase/rang-help.txt"]
        if passed:
            want.append("01-desktop.png")
        got = files_under(os.path.join(site, "runs", run_id))
        check(f"{name} run: runs/{run_id}/ holds exactly the allowed files", got == sorted(want), f"got {got}")
        hits = marker_hits(site)
        check(f"{name} run: neither marker string is anywhere in the site", not hits, ", ".join(hits))


def test_showcase_required(tmp):
    job = make_job(tmp, "showcase", True)
    site = os.path.join(tmp, "site-showcase")
    os.makedirs(os.path.join(site, "runs", "50"))
    # An older run: no ci object, no showcase. Must stay valid.
    with open(os.path.join(site, "runs", "50", "run.json"), "w", encoding="utf-8") as f:
        json.dump({"commit": "1" * 40, "date": "2026-12-24T10:00:00Z", "pass": True}, f)
    py("test/ci-collect.py", cwd=job, env={"GITHUB_STEP_SUMMARY": ""})
    py("site/add_run.py", site, "300", os.path.join(job, "out", "report"))
    py("site/build.py", site)
    r = py("site/check.py", site)
    check("complete run plus an older run without tests: check.py accepts", r.returncode == 0, r.stderr.strip())

    manifest = os.path.join(site, "runs", "300", "showcase", "index.json")
    with open(manifest, "w", encoding="utf-8") as f:
        json.dump({"vw_mode": "check", "captures": []}, f)
    py("site/build.py", site)
    r = py("site/check.py", site)
    check("passing test/showcase.sh, manifest without captures: check.py refuses",
          r.returncode == 1 and "showcase" in r.stderr, r.stdout.strip() + r.stderr.strip())

    shutil.rmtree(os.path.join(site, "runs", "300", "showcase"))
    py("site/build.py", site)
    r = py("site/check.py", site)
    check("passing test/showcase.sh, no manifest: check.py refuses, naming the run",
          r.returncode == 1 and "300" in r.stderr and "showcase" in r.stderr, r.stdout.strip() + r.stderr.strip())

    # The same run with a failed showcase test may lack the captures.
    run_path = os.path.join(site, "runs", "300", "run.json")
    with open(run_path, encoding="utf-8") as f:
        run = json.load(f)
    run["ci"]["tests"][0]["result"] = "fail"
    with open(run_path, "w", encoding="utf-8") as f:
        json.dump(run, f)
    py("site/build.py", site)
    r = py("site/check.py", site)
    check("failed test/showcase.sh, no manifest: check.py accepts", r.returncode == 0, r.stderr.strip())


def main():
    with tempfile.TemporaryDirectory() as tmp:
        test_allow_list(tmp)
        test_showcase_required(tmp)
    if fails:
        print(f"site/test.py: {fails} check(s) FAILED above", file=sys.stderr)
        return 1
    print("site/test.py: all checks passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
