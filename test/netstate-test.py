#!/usr/bin/env python3
"""Tests of the first check of test/netstate.sh (F119): on a start whose network comes up after
OS-READY it waits, says how long, and does not wait for ever. In the place of the machine
there is a stand-in for test/run.sh that runs the command here, with a file of the test's as
/run/os/net.state. Needs no VM and no image; runs in seconds.

Usage: test/netstate-test.py
Prints one `ok`/`FAIL` line per check; exits 1 if any failed.
"""
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
RUN = """#!/bin/sh
case $1 in *netstate-guest*) exit 1 ;; esac # the guest half needs a machine
sh -c "$(printf '%s' "$1" | sed "s#/run/os/net.state#$PWD/state#g")"
"""

fails = 0


def check(desc, cond, detail=""):
    global fails
    if cond:
        print(f"ok   - {desc}")
    else:
        print(f"FAIL - {desc}: {detail}")
        fails += 1


def first_check(states, limit=""):
    """The first line test/netstate.sh prints of a check, on a machine whose file has each of the
    <states> (seconds, line) from then on."""
    with tempfile.TemporaryDirectory(prefix="netstate-test") as top:
        os.makedirs(os.path.join(top, "test"))
        for name in ("netstate.sh", "common.sh", "Dockerfile", "view-wait.sh", "netstate-guest.sh"):
            shutil.copy(os.path.join(HERE, name), os.path.join(top, "test"))
        shutil.copy(os.path.join(ROOT, "recipe.conf"), top)
        script = os.path.join(top, "test", "netstate.sh")
        if limit:
            with open(script, encoding="utf-8") as f:
                text = re.sub(r"(?m)^UP_LIMIT=\d+$", f"UP_LIMIT={limit}", f.read())
            with open(script, "w", encoding="utf-8") as f:
                f.write(text)
        with open(os.path.join(top, "test", "run.sh"), "w", encoding="utf-8") as f:
            f.write(RUN)
        os.chmod(os.path.join(top, "test", "run.sh"), 0o755)
        with open(os.path.join(ROOT, "recipe.conf"), encoding="utf-8") as f:
            product = re.search(r"(?m)^PRODUCT_ID=[\"']?([\w-]+)", f.read()).group(1)
        for image in (f"out/{product}.efi", f"out/core-hw/{product}.efi"):
            os.makedirs(os.path.join(top, os.path.dirname(image)), exist_ok=True)
            with open(os.path.join(top, image), "w", encoding="utf-8") as f:
                f.write("an image\n")

        def say(line):
            with open(os.path.join(top, "state.new"), "w", encoding="utf-8") as f:
                f.write(line + "\n")
            os.replace(os.path.join(top, "state.new"), os.path.join(top, "state"))

        timers = [threading.Timer(after, say, [line]) for after, line in states if after]
        say(states[0][1])
        for timer in timers:
            timer.start()
        try:
            r = subprocess.run([script], cwd=top, capture_output=True, text=True, timeout=60, check=False)
        finally:
            for timer in timers:
                timer.cancel()
        return next((x for x in r.stdout.splitlines() if x.startswith(("ok ", "FAIL "))), r.stdout + r.stderr)


def main():
    got = first_check([(0, "eth0 up")])
    check("the network is up at OS-READY: passed, with the time", re.match(r"ok   - .*'eth0 up' after 0\.\d\d s", got), got)
    got = first_check([(0, "off"), (1.5, "eth0 up")])
    check("it comes up a moment later: passed, with the time", re.match(r"ok   - .*'eth0 up' after [1-9]\d*\.\d\d s", got), got)
    got = first_check([(0, "off")], limit="2")
    check("it never comes up: failed after the time it has, and the state is said", re.match(r"FAIL - .*'off' after 2\.\d\d s", got), got)
    print(f"netstate-test: {fails} failure(s)" if fails else "netstate-test: all checks passed")
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
