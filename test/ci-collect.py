#!/usr/bin/env python3
"""Completes the report of a CI run (out/report) in the last job of its tests.

Usage: test/ci-collect.py [<marks file>]

Run from the repository root, whether the earlier steps passed or not:
  - if test/smoke-desktop.sh never wrote out/report/run.json (an earlier step failed), a
    minimal one with pass: false is written, so that a red run is published too;
  - adds the "ci" object to run.json: branch, event, job_seconds, boot_s (the OS-READY
    time test/boot.sh printed into out/ci/boot.log), sizes (bytes of the UKI, the ISO and
    the initrd, whichever exist), steps_s (a list of [step name, seconds] in job order,
    from the marks file: one "<epoch> <step name>" line written at the start of each step) and tests (the results
    test/ci-list.py wrote to out/ci/ci-tests.json); a failed test forces pass: false;
  - copies into out/report the test table (ci-tests.md/.json), the boot times of the
    variants (boot-times.md/.json, test/boot-times.py), D10.8 core-vm performance
    results (perf.md/.json, perf-history.tsv) and the showcase captures
    (out/ci/showcase). Sets "film" in run.json to the state "not made", with the reason
    that the step that makes it did not finish; test/ci-film.py, run after it, replaces
    that. Nothing of out/test is copied, in particular no serial log: a
    console log is raw output of a VM and can show what a test typed or what the guest
    printed for the user's eyes only, and out/report is uploaded and published.
  - appends a summary to $GITHUB_STEP_SUMMARY when that is set.
The tests of a run are spread over several jobs (T10.18). `test/ci-parts.py join`, run before
this, puts what they handed on where one job would have left it, and out/ci/parts.json next
to it: "start" (when the first job began; job_seconds is the time from then to now), "steps"
(taken as steps_s; the marks file is not needed then), "sizes" (the images are not here) and
"problems" (what keeps the run from being a good one whatever its tests say, for instance a
part that handed on nothing): any of them forces pass: false and is the reason given.
A missing input is a missing field, never an error: the site shows a dash for it.
"""
import json
import os
import re
import shutil
import subprocess
import sys
import time


def recipe_var(name):
    with open("recipe.conf", encoding="utf-8") as f:
        m = re.search(rf'^{name}="?([^"\n#]*)"?', f.read(), re.M)
    return m.group(1).strip() if m else ""


def load_json(path, default):
    try:
        with open(path, encoding="utf-8") as f:
            return json.load(f)
    except (OSError, ValueError):
        return default


def minimal_run():
    commit = subprocess.run(["git", "rev-parse", "HEAD"], capture_output=True, text=True, check=False).stdout.strip()
    return {
        "commit": commit or "unknown",
        "date": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "pass": False,
        "steps": {},
        "timings_s": {},
        "guest_uptime_s": {},
        "images": {},
        "title": "",
        "url": "",
        "reason": "the desktop smoke test produced no report of its own (it, or what comes before it, failed); see the workflow run logs",
    }


def boot_seconds(path):
    try:
        with open(path, encoding="utf-8", errors="replace") as f:
            m = re.search(r"OS-READY after ([0-9]+(?:\.[0-9]+)?)s", f.read())
    except OSError:
        return None
    return float(m.group(1)) if m else None


def step_seconds(path, now):
    """[[step name, seconds], ...] from "<epoch> <name>" lines (the last step ends now),
    and the seconds since the first mark."""
    marks = []
    try:
        with open(path, encoding="utf-8") as f:
            for line in f:
                epoch, _, name = line.strip().partition(" ")
                if epoch.isdigit() and name:
                    marks.append((int(epoch), name))
    except OSError:
        return [], None
    steps = []
    for i, (epoch, name) in enumerate(marks):
        end = marks[i + 1][0] if i + 1 < len(marks) else now
        steps.append([name, max(0, end - epoch)])
    return steps, (max(0, now - marks[0][0]) if marks else None)


def size(path):
    try:
        n = os.path.getsize(path)
    except OSError:
        return None
    return n or None


def replace_file(path, data):
    """Writes <path> through a new file renamed over it: the files the test container left
    in out/report belong to root, the directory to the runner's user, so an existing file
    can be replaced but not opened for writing."""
    tmp = path + ".new"
    with open(tmp, "wb") as f:
        f.write(data)
    os.replace(tmp, path)


def fmt(value, unit):
    return "-" if value is None else f"{value:g} {unit}"


def main():
    marks_path = sys.argv[1] if len(sys.argv) > 1 else ""
    now = int(time.time())
    product_id = recipe_var("PRODUCT_ID")
    report = os.path.join("out", "report")
    os.makedirs(report, exist_ok=True)

    run_path = os.path.join(report, "run.json")
    run = load_json(run_path, None)
    if not isinstance(run, dict):
        run = minimal_run()

    tests = load_json(os.path.join("out", "ci", "ci-tests.json"), None)
    steps, job_seconds = step_seconds(marks_path, now)
    parts_path = os.path.join("out", "ci", "parts.json")
    parts = {}
    if os.path.lexists(parts_path):
        parts = load_json(parts_path, None)
        if not isinstance(parts, dict) or not isinstance(parts.get("problems"), list):
            parts = {"problems": ["out/ci/parts.json does not say whether the parts were joined"]}
    if parts:
        steps = parts.get("steps") or []
        job_seconds = max(0, now - parts["start"]) if parts.get("start") else None
    sizes = {
        "uki": size(os.path.join("out", f"{product_id}.efi")),
        "iso": size(os.path.join("out", f"{product_id}.iso")),
        "initrd": size(os.path.join("out", "initrd.img")),
    }
    if parts.get("sizes"):
        sizes = parts["sizes"]
    ci = {
        # A pull request's own branch name, not the synthetic refs/pull/N/merge.
        "branch": os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME") or None,
        "event": os.environ.get("GITHUB_EVENT_NAME") or None,
        "job_seconds": job_seconds,
        "boot_s": boot_seconds(os.path.join("out", "ci", "boot.log")),
        "sizes": {k: v for k, v in sizes.items() if v is not None},
        "steps_s": steps,
        "tests": tests if isinstance(tests, list) else None,
    }
    run["ci"] = {k: v for k, v in ci.items() if v not in (None, {}, [])}
    failed = [t.get("cmd", "?") for t in ci["tests"] or [] if isinstance(t, dict) and t.get("result") != "pass"]
    if failed:
        run["pass"] = False
        run.setdefault("reason", "failed in test/ci.list: " + ", ".join(failed))
    problems = parts.get("problems") or []
    if problems:
        run["pass"] = False
        more = [f"and {len(problems) - 3} more, see the workflow run"] if len(problems) > 3 else []
        why = problems[:3] + more + (["failed in test/ci.list: " + ", ".join(failed)] if failed else [])
        run["reason"] = "; ".join(why)

    # A run of this format always says what became of its film (site/film.py).
    run["film"] = {"format": 2, "error": "the step that makes the film (test/ci-film.py) did not run to its end"}

    replace_file(run_path, json.dumps(run, indent=2, sort_keys=True).encode() + b"\n")

    for src, name in (
        (os.path.join("out", "ci", "ci-tests.md"), "ci-tests.md"),
        (os.path.join("out", "ci", "ci-tests.json"), "ci-tests.json"),
        (os.path.join("out", "ci", "boot-times.md"), "boot-times.md"),
        (os.path.join("out", "ci", "boot-times.json"), "boot-times.json"),
        (os.path.join("out", "ci", "perf.md"), "perf.md"),
        (os.path.join("out", "ci", "perf.json"), "perf.json"),
        (os.path.join("out", "ci", "perf-history.tsv"), "perf-history.tsv"),
    ):
        if os.path.isfile(src) and os.path.getsize(src):
            with open(src, "rb") as f:
                replace_file(os.path.join(report, name), f.read())
    showcase = os.path.join("out", "ci", "showcase")
    if os.path.isfile(os.path.join(showcase, "index.json")):
        dest = os.path.join(report, "showcase")
        shutil.rmtree(dest, ignore_errors=True)
        shutil.copytree(showcase, dest)

    mib = {k: round(v / 1048576, 1) for k, v in ci["sizes"].items()}
    lines = [
        "### Report of this run",
        "",
        f"Result recorded in the report: **{'pass' if run.get('pass') else 'FAIL'}**"
        + (f" ({run['reason']})" if run.get("reason") else ""),
        "",
        "| what | value |",
        "|---|---|",
        f"| boot to OS-READY | {fmt(ci['boot_s'], 's')} |",
        f"| desktop up (sway, guest uptime) | {fmt((run.get('guest_uptime_s') or {}).get('sway'), 's')} |",
        f"| web page loaded (guest uptime) | {fmt((run.get('guest_uptime_s') or {}).get('page'), 's')} |",
        f"| UKI | {fmt(mib.get('uki'), 'MiB')} |",
        f"| ISO | {fmt(mib.get('iso'), 'MiB')} |",
        f"| initrd | {fmt(mib.get('initrd'), 'MiB')} |",
        f"| showcase captures | {'yes' if os.path.isdir(os.path.join(report, 'showcase')) else 'none'} |",
        "",
        "| job step | seconds |",
        "|---|---|",
    ]
    lines += [f"| {name} | {seconds} |" for name, seconds in steps]
    try:
        with open(os.path.join("out", "ci", "boot-times.md"), encoding="utf-8") as f:
            lines += ["", f.read().rstrip()]
    except OSError:
        pass  # test/boot-times.sh did not get that far
    try:
        with open(os.path.join("out", "ci", "perf.md"), encoding="utf-8") as f:
            lines += ["", f.read().rstrip()]
    except OSError:
        pass  # test/perf.sh did not get as far as a valid sample set
    text = "\n".join(lines) + "\n"
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as f:
            f.write(text + "\n")
    print(text)
    return 0


if __name__ == "__main__":
    sys.exit(main())
