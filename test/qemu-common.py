#!/usr/bin/env python3
"""F33(e): the real qemu_py function owns its cleanup, not its caller's.

Host-only fixture: substitute docker with a program recording inspect/run/kill.
No container, disk image, KVM or credentials are needed.
"""
import os
from pathlib import Path
import shutil
import signal
import subprocess
import tempfile
import time

TESTDIR = Path(__file__).resolve().parent
DOCKER = r'''#!/bin/sh
set -eu
case "$1" in
    image) [ "$2" = inspect ] || exit 98
        echo inspect >> "$TRACE" ;;
    run)
        shift
        [ "$1" = --rm ] && [ "$2" = --name ] || exit 98
        printf 'run %s\n' "$3" >> "$TRACE"
        if [ "${WAIT_FOR_SIGNAL:-}" = yes ]; then
            trap 'exit 143' TERM
            echo waiting >> "$TRACE"
            while :; do sleep 1; done
        fi
        printf 'fixture output\n'
        exit "${RUN_RC:-0}" ;;
    kill) printf 'kill %s\n' "$2" >> "$TRACE"
        # --rm already removed a completed container. Cleanup must not
        # replace the original exit status with the kill command's failure.
        exit 1 ;;
    *) exit 98 ;;
esac
'''
SETUP = r'''
set -eu
. "$COMMON"
# Source the actual recipe and helpers, but keep all fixture writes in tmp.
ROOT=$FIXTURE_ROOT
trap 'echo caller-exit >> "$TRACE"' EXIT
img=caller-img
mode=caller-mode
name=caller-name
'''


def verify_trace(trace, expected):
    lines = trace.read_text().splitlines()
    runs = [line.removeprefix("run ") for line in lines if line.startswith("run ")]
    kills = [line.removeprefix("kill ") for line in lines if line.startswith("kill ")]
    # Ignore the recipe-derived name, but require every cleanup to target its own run.
    normalized = [line.split()[0] for line in lines]
    assert normalized == expected, (normalized, expected)
    if runs:
        assert kills == runs, (runs, kills)
    assert lines.count("caller-exit") == 1, lines


def check(shell, work, case, script, expected_rc, expected, **settings):
    root = work / case
    root.mkdir()
    trace = root / "trace"
    image = root / "fixture.efi"
    image.touch()
    env = {
        "PATH": f"{work / 'bin'}:{os.defpath}",
        "LC_ALL": "C",
        "COMMON": str(TESTDIR / "common.sh"),
        "FIXTURE_ROOT": str(root),
        "TRACE": str(trace),
        **settings,
    }
    # Set argv[0] to a script in test/: common.sh locates the recipe from it.
    result = subprocess.run(
        [shell, "-c", SETUP + script, str(TESTDIR / "qemu-common.py")],
        env=env, text=True, capture_output=True, timeout=15,
    )
    assert result.returncode == expected_rc, (case, result.returncode, result.stderr)
    verify_trace(trace, expected)
    print(f"ok   - {Path(shell).name}: {case}")


def signal_case(shell, work):
    root = work / "term"
    root.mkdir()
    trace = root / "trace"
    (root / "fixture.efi").touch()
    env = {
        "PATH": f"{work / 'bin'}:{os.defpath}",
        "LC_ALL": "C", "COMMON": str(TESTDIR / "common.sh"),
        "FIXTURE_ROOT": str(root), "TRACE": str(trace),
        "WAIT_FOR_SIGNAL": "yes",
    }
    # The CI harness terminates an entire test process group. Give this
    # fixture its own group and let the caller handle TERM as an exit.
    body = SETUP + r'''
trap 'exit 143' TERM
qemu_py "$ROOT/fixture.efi" run fixture
'''
    proc = subprocess.Popen(
        [shell, "-c", body, str(TESTDIR / "qemu-common.py")],
        env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        start_new_session=True, text=True,
    )
    try:
        until = time.monotonic() + 10
        while not trace.exists() or "waiting\n" not in trace.read_text():
            if proc.poll() is not None or time.monotonic() >= until:
                raise AssertionError("fixture did not reach docker run")
            time.sleep(0.02)
        os.killpg(proc.pid, signal.SIGTERM)
        proc.communicate(timeout=10)
        lines = trace.read_text().splitlines()
        runs = [line.removeprefix("run ") for line in lines if line.startswith("run ")]
        kills = [line.removeprefix("kill ") for line in lines if line.startswith("kill ")]
        assert proc.returncode == 143, proc.returncode
        assert len(runs) == 1 and kills and set(kills) == set(runs), lines
        assert lines.count("caller-exit") == 1, lines
        print(f"ok   - {Path(shell).name}: process-group TERM preserves caller and container cleanup")
    except BaseException:
        # Even if the shell died, a mock child could still hold the pipe.
        # This is our private process group, never another test's processes.
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        proc.communicate(timeout=10)
        raise


def main():
    shells = [shutil.which("sh")]
    if shutil.which("bash"):
        shells.append(shutil.which("bash"))
    assert shells[0], "no POSIX shell"
    for shell in shells:
        with tempfile.TemporaryDirectory(prefix="qemu-common-") as directory:
            work = Path(directory)
            (work / "bin").mkdir()
            stub = work / "bin" / "docker"
            stub.write_text(DOCKER)
            stub.chmod(0o755)
            check(shell, work, "direct success", r'''
qemu_py "$ROOT/fixture.efi" run fixture
[ "$img" = caller-img ]
[ "$mode" = caller-mode ]
[ "$name" = caller-name ]
echo after >> "$TRACE"
''', 0, ["inspect", "run", "kill", "after", "caller-exit"])
            check(shell, work, "conditional failure", r'''
rc=0
qemu_py "$ROOT/fixture.efi" run fixture || rc=$?
echo after >> "$TRACE"
exit "$rc"
''', 23, ["inspect", "run", "kill", "after", "caller-exit"], RUN_RC="23")
            check(shell, work, "errexit failure", r'''
qemu_py "$ROOT/fixture.efi" run fixture
echo unexpected >> "$TRACE"
''', 37, ["inspect", "run", "kill", "caller-exit"], RUN_RC="37")
            check(shell, work, "command substitution", r'''
out=$(qemu_py "$ROOT/fixture.efi" run fixture)
[ "$out" = "fixture output" ]
echo after >> "$TRACE"
''', 0, ["inspect", "run", "kill", "after", "caller-exit"])
            check(shell, work, "post-trap validation error", r'''
rc=0
EXTRA_DISK="$ROOT/missing" qemu_py "$ROOT/fixture.efi" run fixture || rc=$?
echo after >> "$TRACE"
exit "$rc"
''', 1, ["inspect", "kill", "after", "caller-exit"])
            check(shell, work, "missing image", r'''
rc=0
qemu_py "$ROOT/missing" run fixture || rc=$?
echo after >> "$TRACE"
exit "$rc"
''', 1, ["after", "caller-exit"])
            check(shell, work, "sequential direct calls", r'''
qemu_py "$ROOT/fixture.efi" run fixture
echo after >> "$TRACE"
qemu_py "$ROOT/fixture.efi" run fixture
echo after >> "$TRACE"
''', 0, ["inspect", "run", "kill", "after", "inspect", "run", "kill", "after", "caller-exit"])
            signal_case(shell, work)


if __name__ == "__main__":
    main()
