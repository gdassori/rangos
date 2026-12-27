#!/usr/bin/env python3
"""F66: checks the views of the graphical smoke test from the terminal's side.

Usage: test/smoke-views.py <report dir>

test/smoke-desktop.sh runs it on out/report after test/qemu.py desktopboot. The driver
(test/smoke-views-guest.sh) ran `vw run` in a terminal window in sway, took a picture of
each view and left the screen of that terminal as text next to it (<picture>.txt), read
right after the picture and holding the same data as right before it. run.json names the
pictures of views (images.<picture>.view). For each one: its step is ok, the text is
there, the view is not an empty frame (site/lib.py view_frame_problems, as the showcase
and the site checker test it) and it shows the data of its source, by the checks
test/showcase.py makes of the same view. At least two views must be there, and the
terminal must have been wide and tall enough to draw them (run.json view_window): without that
no view was shown, and it is the only thing said.
Prints one `ok`/`FAIL` line per check; exits 1 if any failed.
"""
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.path.insert(0, os.path.join(os.path.dirname(HERE), "site"))
import lib  # noqa: E402  (site/lib.py)
import showcase  # noqa: E402  (test/showcase.py: what each view must show)

# The checks of a view, by its file.
CHECKS = {"services.view": showcase.services, "processes.view": showcase.processes, "disk.view": showcase.confirm}
MIN_COLUMNS, MIN_LINES = 80, 20

fails = 0


def check(desc, cond):
    global fails
    if cond:
        print(f"ok   - {desc}")
    else:
        print(f"FAIL - {desc}")
        fails += 1
    return cond


def main():
    if len(sys.argv) != 2:
        print(f"usage: {sys.argv[0]} <report dir>", file=sys.stderr)
        return 2
    report = sys.argv[1]
    try:
        with open(os.path.join(report, "run.json"), encoding="utf-8") as f:
            run = json.load(f)
    except (OSError, ValueError) as e:
        print(f"FAIL - {report}/run.json can be read ({e})")
        return 1
    # First, and alone if it fails: in another size no view was tried (F108).
    window = re.fullmatch(r"(\d+)x(\d+)", str(run.get("view_window", "")))
    step = run["steps"].get("terminal") if isinstance(run.get("steps"), dict) else None
    if not check(f"the terminal window of the views is at least {MIN_COLUMNS}x{MIN_LINES} characters and stays so "
                 f"(it is {run.get('view_window') or 'unknown'}, step terminal: {step or 'not there'})",
                 step == "ok" and bool(window) and int(window.group(1)) >= MIN_COLUMNS and int(window.group(2)) >= MIN_LINES):
        print("smoke-views: the terminal had the wrong size, so no view was shown", file=sys.stderr)
        return 1
    images = run.get("images") if isinstance(run.get("images"), dict) else {}
    steps = run.get("steps") if isinstance(run.get("steps"), dict) else {}
    views = sorted((png, info) for png, info in images.items() if isinstance(info, dict) and info.get("view"))
    check(f"run.json lists the pictures of at least two views ({len(views)}: "
          f"{', '.join(png for png, _ in views) or 'none'})", len(views) >= 2)
    failed = sorted(name for name, result in steps.items() if name.startswith("view-") and result != "ok")
    check("every view step of the driver is ok" + (f" (not ok: {', '.join(failed)})" if failed else ""),
          not failed and any(name.startswith("view-") for name in steps))
    for png, info in views:
        name = png[: -len(".png")]
        checks = CHECKS.get(info["view"])
        if not check(f"{name}: {info['view']} is a view this test knows how to check", checks is not None):
            continue
        try:
            with open(os.path.join(report, name + ".txt"), encoding="utf-8", errors="replace") as f:
                text = f.read()
        except OSError:
            text = ""
        if not check(f"{name}: the screen of the terminal was kept as text", bool(text.strip())):
            continue
        lines = lib.view_lines(text)
        problems = lib.view_frame_problems(text)
        check(f"{name}: when the picture was taken the terminal showed a view with its data, not an "
              "empty frame" + (f" ({'; '.join(problems)})" if problems else ""), not problems)
        check(f"{name}: no source of the view failed (nothing is marked stale or ended)",
              not re.search(r"stale \(|ended \(", text))
        for desc, cond in checks(lines):
            check(f"{name}: {desc}", cond)
    if fails:
        print(f"smoke-views: {fails} check(s) FAILED above", file=sys.stderr)
        return 1
    print(f"smoke-views: all checks passed, {len(views)} view(s)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
