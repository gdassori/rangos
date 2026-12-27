#!/usr/bin/env python3
"""Test of what the graphical smoke test leaves and says when the terminal of its views has no
size a view fits in (F108), without a VM: ./test/smoke-terminal-test.py

A stand-in for the machine answers test/qemu.py desktopboot with a failed step `terminal`, and
holds a tree of sway in which a window has a made-up title. The title is in no file of the report,
which is published, and not in the log; the log has the windows with their sizes. A tree of
another shape is said to be none, and the run still ends with its report. And a graphics card
without its node ends the run at once, with a word of its own (F107).
Prints one `ok`/`FAIL` line per check; exits 1 if any failed.
"""
import contextlib
import io
import json
import os
import re
import sys
import tempfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import qemu  # noqa: E402

TITLE = "a made-up title 7c1e"
RECT = {"x": 0, "y": 58, "width": 640, "height": 662}
TREE = {"type": "root", "name": "root", "nodes": [{"type": "output", "name": "HEADLESS-1", "rect": RECT, "nodes": [
    {"type": "workspace", "name": "2", "rect": RECT, "nodes": [
        {"type": "con", "pid": 7, "app_id": "chromium", "name": TITLE, "window_title": TITLE, "rect": RECT, "visible": True}],
     "floating_nodes": [{"type": "floating_con", "pid": 8, "app_id": "foot", "name": TITLE, "rect": RECT, "visible": False}]}]}]}
fails = 0


def check(desc, cond, why=""):
    global fails
    print(f"ok   - {desc}" if cond else f"FAIL - {desc}{': ' + why if why else ''}")
    fails += not cond


class Machine:
    """The serial line of a disk whose driver found no good size for the terminal."""
    LINES = ["ROOT-READY", "Enter passphrase", "SMOKE-DONE"] + [
        f"SMOKE-STEP {step} {'ok' if step in ('desktop', 'browser', 'page') else 'fail'} 1.00"
        for step in ("desktop", "browser", "page", "terminal", *(shot[0] for shot in qemu.VIEW_SHOTS))]

    def __init__(self, *_, **__):
        self.t0 = 0.0

    def wait_for(self, pattern, *_, **__):
        return re.search(pattern, "\n".join(self.LINES))

    def text(self):
        return ""

    def send(self, _):
        pass

    def close(self):
        pass


def run(tree, nodes="GPU-LOOKED\n"):
    """desktopboot on that machine, on which a look at the nodes of the graphics card says <nodes>: (what it said, {file of the report: its bytes})."""
    files = {"/tmp/smoke/tree.json": tree, "/tmp/smoke/window.txt": "tmux says 47x24", "/tmp/smoke/vw-window.txt": "47x24",
             "/tmp/smoke/foot-views.log": "a warning of foot", "/tmp/sway.log": "a line of sway"}

    def pull_file(_, remote, local):
        if remote not in files:
            return None
        with open(local, "w", encoding="utf-8") as f:
            return f.write(files[remote])

    qemu.Vm, qemu.prime, qemu.pull_file = Machine, lambda vm: True, pull_file
    qemu.run_capture = lambda *_, **__: (nodes, 0)
    said = io.StringIO()
    with tempfile.TemporaryDirectory() as report:
        with contextlib.redirect_stdout(said), contextlib.redirect_stderr(said):
            rc = qemu.desktopboot("", report)
        kept = {}
        for name in os.listdir(report):
            with open(os.path.join(report, name), "rb") as f:
                kept[name] = f.read()
    return rc, said.getvalue(), kept


def main():
    with tempfile.NamedTemporaryFile("w") as secret:
        secret.write("made-up")
        secret.flush()
        os.environ["PASSPHRASE_FILE"] = secret.name
        rc, said, kept = run(json.dumps(TREE))
        check("the run fails, and its report is written", rc == 1 and b'"terminal": "fail"' in kept.get("run.json", b""), said[-300:])
        holds = [name for name, content in kept.items() if TITLE.encode() in content]
        check("the title of a window is in no file of the report", bool(kept) and not holds, ", ".join(holds))
        check("nor is it in the log", TITLE not in said)
        check("the log has the windows, their places and what the terminal said", all(x in said for x in (
            "window chromium 640x662 at 0,58\n", "window foot 640x662 at 0,58 floating not on the screen", "tmux says 47x24",
            "a warning of foot", "a line of sway")), said)
        for tree in ("", "no json", "[]", "null", "3", '"x"', "{}", '{"nodes": 3}', '{"nodes": [1, [], null], "floating_nodes": {}}'):
            rc, said, kept = run(tree)
            check(f"a tree that is {tree or 'empty'}: said to be none, and the report is written",
                  rc == 1 and "    (no tree)\n" in said and "run.json" in kept, said[-300:])
        check("a window without a place is still named", "window foot NonexNone" in qemu.sway_tree_text('{"pid": 1, "app_id": "foot", "rect": []}'))
        rc, said, kept = run("", "GPU: /dev/dri/card0: it should be 226:0, it is none\r\nGPU-LOOKED\r\n")
        check("a graphics card without its node: the run ends there and says it", rc == 1 and not kept
              and "no desktop can start on the graphics card (F107): /dev/dri/card0: it should be 226:0, it is none\n" in said, said[-300:])
        rc, said, kept = run("", None)
        check("a serial line that does not answer is not taken for a good card", rc == 1 and "could not be looked at" in said, said[-300:])
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
