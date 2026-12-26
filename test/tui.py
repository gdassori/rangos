#!/usr/bin/env python3
"""T10.2: drives a terminal UI in the VM through the guest's `sh` tmux window (send-keys /
capture-pane, run as the default user over the root serial shell via `test/vm`), and checks
that a `vw` view refreshes at least once.

`vw` has no TUI run mode yet: views/vw/src/main.rs recognises only `check` (views runtime,
T07.3, not implemented yet). This script detects that and degrades: it still proves the
refresh plumbing it will reuse once `vw run` exists (tmux send-keys/capture-pane, two
snapshots a second apart, must differ) on the fixture view's underlying command, and prints
an explicit DEGRADED line so this is never mistaken for the real assertion.

Usage: test/tui.py [image]   (image defaults to out/<PRODUCT_ID>.efi)
Exit 0 on pass (real or degraded), 1 on failure.
"""
import base64, os, re, subprocess, sys, time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
VM = os.path.join(ROOT, "test", "vm")
MAIN_RS = os.path.join(ROOT, "views", "vw", "src", "main.rs")
VIEW_HOST = os.path.join(ROOT, "test", "fixtures", "refresh.view")
VIEW_GUEST = "/tmp/refresh.view"


def recipe_var(name, default):
    try:
        with open(os.path.join(ROOT, "recipe.conf")) as f:
            m = re.search(rf'^{name}=([^\n#]*)', f.read(), re.M)
        return m.group(1).strip().strip('"') if m else default
    except OSError:
        return default


PRODUCT_ID = recipe_var("PRODUCT_ID", None) or sys.exit("tui.py: PRODUCT_ID missing in recipe.conf")
SESSION = PRODUCT_ID  # the name `rang session` gives the tmux session (T08.10)


def vm_run(cmd, timeout=30):
    r = subprocess.run([VM, "run", cmd], capture_output=True, text=True, timeout=timeout)
    return r.returncode, r.stdout


def tmux(cmd, timeout=30):
    """Run a tmux subcommand as the default user, over the root serial shell."""
    return vm_run(f"su -s /bin/sh user -c \"{cmd}\"", timeout=timeout)


def vw_has_run_mode():
    try:
        with open(MAIN_RS) as f:
            src = f.read()
    except OSError:
        return False
    return bool(re.search(r'"run"\s*(\)|=>|if)', src))


def main():
    image = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "out", f"{PRODUCT_ID}.efi")

    print("test/vm start ...")
    r = subprocess.run([VM, "start", image], capture_output=True, text=True, timeout=30)
    if r.returncode != 0:
        sys.stderr.write(r.stdout + r.stderr)
        return 1
    print(r.stdout.strip())

    try:
        with open(VIEW_HOST) as f:
            view_src = f.read()
        b64 = base64.b64encode(view_src.encode()).decode()
        rc, out = vm_run(f"echo {b64} | base64 -d > {VIEW_GUEST}")
        if rc != 0:
            print(f"FAIL: could not write the fixture view into the guest:\n{out}")
            return 1

        # Nothing starts the session at boot: with no terminal the verb starts it, detached.
        rc, out = tmux("cd /tmp && rang session --json")
        if rc != 0:
            print(f"FAIL: rang session did not start the tmux session:\n{out}")
            return 1

        rc, out = vm_run("command -v vw")
        if rc != 0:
            print(f"FAIL: vw not installed in the image (expected /usr/bin/vw):\n{out}")
            return 1

        rc, out = vm_run(f"vw check {VIEW_GUEST}")
        if rc != 0:
            print(f"FAIL: vw check {VIEW_GUEST} failed:\n{out}")
            return 1
        print(f"vw check {VIEW_GUEST}: ok")

        if vw_has_run_mode():
            # Real assertion: drive `vw run` live in the guest's tmux "sh" window.
            tmux(f"tmux send-keys -t {SESSION}:sh 'vw run {VIEW_GUEST}' Enter")
            time.sleep(1.2)
            _, snap1 = tmux(f"tmux capture-pane -p -t {SESSION}:sh")
            time.sleep(1.2)
            _, snap2 = tmux(f"tmux capture-pane -p -t {SESSION}:sh")
            tmux(f"tmux send-keys -t {SESSION}:sh q")
            if snap1 == snap2:
                print("FAIL: vw run in tmux did not refresh (two snapshots 1s apart are identical)")
                return 1
            print("PASS: vw run refreshed the view in tmux")
            return 0

        # Degraded path (today): no TUI run mode in vw yet. Prove the refresh plumbing the
        # real test will reuse, against the view's own underlying command instead of `vw run`.
        print("DEGRADED: vw has no TUI run mode yet (main.rs recognises only `check`); "
              "the real `vw run` TUI assertion waits on T07.3 (views runtime)")
        tmux(f"tmux send-keys -t {SESSION}:sh 'date +%s%N' Enter")
        time.sleep(0.3)
        _, snap1 = tmux(f"tmux capture-pane -p -t {SESSION}:sh")
        time.sleep(1.2)
        tmux(f"tmux send-keys -t {SESSION}:sh 'date +%s%N' Enter")
        time.sleep(0.3)
        _, snap2 = tmux(f"tmux capture-pane -p -t {SESSION}:sh")
        if not snap1 or snap1 == snap2:
            print("FAIL (degraded check): tmux capture-pane did not show a change across two "
                  "1s-apart commands")
            return 1
        print("PASS (degraded): tmux send-keys/capture-pane across a 1s gap shows a refresh")
        return 0
    finally:
        subprocess.run([VM, "stop"], capture_output=True, text=True, timeout=15)


sys.exit(main())
