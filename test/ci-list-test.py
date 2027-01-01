#!/usr/bin/env python3
"""Tests of test/ci-list.py, the runner of test/ci.list and its drop-ins test/ci.d/*.list,
on made-up lists in a temporary directory. Needs no VM; runs in seconds.

Usage: test/ci-list-test.py

  1. Order: the commands of the list run first, in order, then those of the drop-ins in
     the byte order of their file names (so `B.list` before `a.list`, `T10.list` before
     `T9.list`), each file's lines in order; comments and blank lines are no commands; a
     `README` in the drop-in directory is no drop-in; every command is counted in the
     summary line, the JSON, the table and the job summary; a failed drop-in command
     fails the run but the commands after it still run.
  2. Errors, each with exit status 2 and nothing run: a command listed twice (in the list
     and a drop-in, in two drop-ins, twice in one file; both places are named), an empty
     drop-in, an unreadable one, a file in the drop-in directory not named `*.list`, a
     list that does not exist.
  3. A command that ends with 0 and prints no line of a check that passed is a failure, with
     the reason (F121).
  4. A list with no drop-in directory runs as before, and the lists of this repository
     are valid and hold this test.
  5. A command that hangs (F125): it is stopped at the limit with the whole of its process
     group and with its container, but with no other container; it counts as a failure, the
     commands after it run; of the serial log nothing is printed, only which known marker of
     the tests came last, and nothing of an older command's. Whatever is in the place of that log, the
     command is ended; and without a list of the containers from before, none is killed.
Prints one `ok`/`FAIL` line per check; exits 1 if any failed.
"""
import json
import os
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
RUNNER = os.path.join(HERE, "ci-list.py")

fails = 0


def check(desc, cond, detail=""):
    global fails
    if cond:
        print(f"ok   - {desc}")
    else:
        print(f"FAIL - {desc}" + (f": {detail}" if detail else ""))
        fails += 1


def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        f.write(text)


def runner(*args, cwd, summary="", limit=None, **env):
    """The runner in <cwd>. Its own output is captured, never passed on: the `ok` lines and
    the `::group::` markers of the made-up commands are not checks of this test."""
    return subprocess.run(
        [sys.executable, RUNNER, *args],
        cwd=cwd, env={**os.environ, "GITHUB_STEP_SUMMARY": summary, **env},
        capture_output=True, text=True, check=False, timeout=limit,
    )


def tree(tmp, name, files):
    """A directory <tmp>/<name> holding <files> ({relative path: text})."""
    top = os.path.join(tmp, name)
    os.makedirs(top)
    for rel, text in files.items():
        write(os.path.join(top, rel), text)
    return top


def says(word):
    """A made-up command that notes that it ran and has one check that passed."""
    return f"echo {word} >> ran; echo 'ok   - {word}'"


def ran(top):
    """What the made-up commands appended to <top>/ran, one word each."""
    try:
        with open(os.path.join(top, "ran"), encoding="utf-8") as f:
            return f.read().split()
    except OSError:
        return []


def refused(desc, top, *expected):
    """The runner refuses the lists of <top>: exit 2, nothing run, no results written, and
    every string of <expected> in its error output; the listing mode refuses them too."""
    r = runner("t/ci.list", "out/res", cwd=top)
    check(f"{desc}: exit status 2", r.returncode == 2, f"got {r.returncode}: {r.stderr.strip()}")
    check(f"{desc}: nothing was run", ran(top) == [] and not os.path.exists(os.path.join(top, "out", "res.json")),
          f"ran {ran(top)}")
    missing = [e for e in expected if e not in r.stderr]
    check(f"{desc}: the error names {', '.join(expected)}", not missing, f"missing {missing} in: {r.stderr.strip()}")
    r = runner("--list", "t/ci.list", cwd=top)
    check(f"{desc}: --list exits 2 too", r.returncode == 2 and r.stdout == "", f"got {r.returncode}: {r.stdout}")


def test_order(tmp):
    top = tree(tmp, "order", {
        "t/ci.list": f"# a comment\n{says('one')}\n\n  {says('two')}  \n",
        "t/ci.d/README": "not a list\n",
        "t/ci.d/a.list": f"# lower case sorts after upper case in byte order\n{says('a')}\n",
        "t/ci.d/B.list": f"{says('b1')}; echo 'a FAIL that begins no line'; echo FAILED=1\n\n{says('b2')}\n",
        "t/ci.d/T10.list": "echo t10 >> ran; exit 3\n",
        "t/ci.d/T9.list": says("t9") + "\n",
    })
    order = ["one", "two", "b1", "b2", "t10", "t9", "a"]
    summary = os.path.join(top, "summary.md")

    r = runner("--list", "t/ci.list", cwd=top)
    places = [line.split(": ", 1)[0] for line in r.stdout.splitlines()]
    check("--list: exit status 0 and nothing run", r.returncode == 0 and ran(top) == [], r.stderr.strip())
    check("--list: one line per command, the list first, then the drop-ins in byte order",
          places == ["t/ci.list:2", "t/ci.list:4", "t/ci.d/B.list:1", "t/ci.d/B.list:3",
                     "t/ci.d/T10.list:1", "t/ci.d/T9.list:1", "t/ci.d/a.list:2"], str(places))

    r = runner("t/ci.list", "out/res", cwd=top, summary=summary)
    check("run: the list first, then the drop-ins in byte order, each file in order", ran(top) == order, str(ran(top)))
    check("run: a failed drop-in command fails the run (exit status 1)", r.returncode == 1, f"got {r.returncode}")
    check("run: the summary line counts the drop-ins", "ci-list: 6 of 7 test(s) passed" in r.stdout, r.stdout[-300:])
    check("run: the failed command is named", "ci-list: FAILED: echo t10 >> ran; exit 3" in r.stdout, r.stdout[-300:])
    try:
        with open(os.path.join(top, "out", "res.json"), encoding="utf-8") as f:
            results = json.load(f)
    except (OSError, ValueError) as e:
        results = []
        check("run: the JSON results can be read", False, str(e))
    check("run: the JSON holds one result per command, in order",
          [x.get("cmd", "").split()[1] for x in results] == order, str(results))
    check("run: the JSON keeps its fields", all(sorted(x) == ["cmd", "fail", "ok", "result", "seconds"] for x in results))
    check("run: results and check counts of the drop-in commands",
          [(x["result"], x["ok"], x["fail"]) for x in results[2:5]] == [("pass", 1, 0), ("pass", 1, 0), ("fail", 0, 0)],
          str(results[2:5]))
    for path, what in ((os.path.join(top, "out", "res.md"), "table"), (summary, "job summary")):
        try:
            with open(path, encoding="utf-8") as f:
                rows = [line for line in f if line.startswith("| `")]
        except OSError:
            rows = []
        check(f"run: the {what} has one row per command", len(rows) == 7 and "echo a >> ran" in rows[-1], str(rows))


def test_errors(tmp):
    base = {"t/ci.list": "echo one >> ran\n"}

    top = tree(tmp, "dup-list", {**base, "t/ci.d/x.list": "# again\necho one >> ran\n"})
    refused("a command of the list repeated in a drop-in", top, "t/ci.list:1", "t/ci.d/x.list:2")

    top = tree(tmp, "dup-dropins", {**base, "t/ci.d/x.list": "echo x >> ran\n", "t/ci.d/y.list": "echo x >> ran\n"})
    refused("a command in two drop-ins", top, "t/ci.d/x.list:1", "t/ci.d/y.list:1")

    top = tree(tmp, "dup-same", {**base, "t/ci.d/x.list": "echo x >> ran\n\necho x >> ran\n"})
    refused("a command twice in one drop-in", top, "t/ci.d/x.list:1", "t/ci.d/x.list:3")

    top = tree(tmp, "empty", {**base, "t/ci.d/x.list": ""})
    refused("an empty drop-in", top, "t/ci.d/x.list", "empty")

    top = tree(tmp, "comments", {**base, "t/ci.d/x.list": "# only a comment\n\n"})
    refused("a drop-in of comments only", top, "t/ci.d/x.list", "empty")

    # Not by its mode: root, which a container runs as, reads a file of mode 000.
    top = tree(tmp, "unreadable", base)
    os.makedirs(os.path.join(top, "t", "ci.d", "x.list"))
    refused("a drop-in that is a directory", top, "t/ci.d/x.list", "cannot be read")

    top = tree(tmp, "dangling", {**base, "t/ci.d/y.list": "echo y >> ran\n"})
    os.symlink("nowhere", os.path.join(top, "t", "ci.d", "x.list"))
    refused("a drop-in that is a dangling link", top, "t/ci.d/x.list", "cannot be read")

    top = tree(tmp, "binary", base)
    with open(os.path.join(top, "t", "ci.d-tmp"), "wb") as f:
        f.write(b"echo \xff\xfe >> ran\n")
    os.makedirs(os.path.join(top, "t", "ci.d"))
    os.rename(os.path.join(top, "t", "ci.d-tmp"), os.path.join(top, "t", "ci.d", "x.list"))
    refused("a drop-in that is not UTF-8", top, "t/ci.d/x.list", "cannot be read")

    for name in ("T09.1.lst", "T09.1.list.orig", "T09.1", "readme", ".list", ".T09.1.list.swp"):
        top = tree(tmp, "suffix-" + name, {**base, "t/ci.d/ok.list": "echo x >> ran\n", "t/ci.d/" + name: "echo y >> ran\n"})
        refused(f"a file named {name} in the drop-in directory", top, "t/ci.d/" + name, "not a drop-in")

    top = tree(tmp, "two-errors", {**base, "t/ci.d/x.list": "", "t/ci.d/y.txt": "echo y >> ran\n"})
    refused("two errors at once are both reported", top, "t/ci.d/x.list", "t/ci.d/y.txt")

    top = tree(tmp, "no-list", {"t/ci.d/x.list": "echo x >> ran\n"})
    refused("a list that does not exist", top, "t/ci.list", "cannot be read")


def test_silent(tmp):
    """A command that ends with 0 and has no check that passed, or one that failed, is a failure (F121, F157)."""
    silent = {"nothing": "true", "text and no check": "echo 'all is well'; echo 'okay - then'",
              "that unittest ran nothing": "echo 'Ran 0 tests in 0.000s'; echo; echo OK",
              "that unittest skipped all": "echo 'Ran 2 tests in 0.000s'; echo; echo 'OK (skipped=2)'",
              "Ran, and no verdict": "echo 'Ran 1 test in 0.000s'",
              "Ran twice, and one verdict of nothing": "echo 'Ran 5 tests in 0.000s'; echo 'Ran 0 tests in 0.000s'; echo OK",
              "a verdict, and no Ran": "echo 'OK (skipped=1)'; echo OK",
              "more tests skipped than run": "echo 'Ran 1 test in 0.000s'; echo; echo 'OK (skipped=2)'"}
    # And so is one with a check that failed, whatever else it says (F157).
    lost = {"one FAIL line": "echo 'FAIL - a check'", "a FAIL line between two that passed": "echo 'ok   - a'; echo 'FAIL - b' >&2; echo 'ok   - c'",
            "that unittest failed, behind `|| true`": f"{sys.executable} -c 'import unittest; unittest.main(argv=[\"x\", \"no_such_test\"])' || true"}
    for what, cmd in (silent | lost).items():
        top = tree(tmp, "silent-" + what.replace(" ", "-"), {"t/ci.list": f"{cmd}\n{says('two')}\n"})
        r = runner("t/ci.list", "out/res", cwd=top)
        with open(os.path.join(top, "out", "res.json"), encoding="utf-8") as f:
            results = [x["result"] for x in json.load(f)]
        check(f"a command that ends with 0 and prints {what}: it failed, the next one runs and passes",
              r.returncode == 1 and results == ["fail", "pass"] and f"ci-list: FAILED: {cmd}" in r.stdout and ran(top) == ["two"],
              f"{r.returncode}: {results} {r.stdout[-300:]}")
        reason = "it ended with exit status 0, but a check of it failed" if what in lost else "it ended with exit status 0 and printed no line `ok   - <check>`"
        check(f"a command that ends with 0 and prints {what}: the reason is said with its output",
              reason in r.stdout.split("::endgroup::")[0], r.stdout[-300:])


def test_unittest(tmp):
    write(os.path.join(tmp, "units", "u.py"), "import unittest\nclass T(unittest.TestCase):\n    def test_a(self): pass\n    def test_b(self): pass\n"
          "    @unittest.skip('not here')\n    def test_c(self): pass\nunittest.main()\n")
    write(os.path.join(tmp, "units", "bad.py"), "import unittest\nclass T(unittest.TestCase):\n    def test_a(self): pass\n    def test_b(self): self.fail()\n"
          "    def test_c(self): raise OSError\nunittest.main()\n")
    write(os.path.join(tmp, "units", "t", "ci.list"),
          f"{sys.executable} u.py\n{sys.executable} bad.py || true\n{sys.executable} bad.py; {sys.executable} u.py\n"
          "echo 'Ran 3 tests in 0.1s'; echo 'a child: still here'; echo; echo 'OK (expected failures=1, skipped=1)'\n")
    r = runner("t/ci.list", "out/res", cwd=os.path.join(tmp, "units"))
    with open(os.path.join(tmp, "units", "out", "res.json"), encoding="utf-8") as f:
        result, masked, mixed, between = json.load(f)
    check("a test of Python's unittest passes, and the tests it ran are its checks, without a skipped one",
          (result["result"], result["ok"], result["fail"]) == ("pass", 2, 0), r.stdout[-400:])
    check("a unittest that failed behind `|| true`: none of its tests passed, one failed, and so did the command",
          r.returncode == 1 and (masked["result"], masked["ok"], masked["fail"]) == ("fail", 0, 1), str(masked))
    check("a unittest that failed and then one that passed: each with its own verdict", (mixed["ok"], mixed["fail"]) == (2, 1), str(mixed))
    check("a line of another process between `Ran` and `OK` breaks nothing", (between["result"], between["ok"]) == ("pass", 2), str(between))


def test_plain(tmp):
    top = tree(tmp, "plain", {"t/ci.list": f"{says('one')}\n{says('two')}\n"})
    r = runner("t/ci.list", "out/res", cwd=top)
    check("a list with no drop-in directory runs as before",
          r.returncode == 0 and ran(top) == ["one", "two"] and "ci-list: 2 of 2 test(s) passed" in r.stdout,
          f"{r.returncode}: {r.stdout[-200:]}{r.stderr.strip()}")

    top = tree(tmp, "empty-dir", {"t/ci.list": says("one") + "\n", "t/ci.d/README": "no drop-in yet\n"})
    r = runner("t/ci.list", "out/res", cwd=top)
    check("a drop-in directory with only a README adds nothing",
          r.returncode == 0 and ran(top) == ["one"] and "ci-list: 1 of 1 test(s) passed" in r.stdout,
          f"{r.returncode}: {r.stdout[-200:]}{r.stderr.strip()}")

    r = runner(cwd=top)
    check("no argument is a usage error", r.returncode == 2 and "usage:" in r.stderr, f"{r.returncode}: {r.stderr.strip()}")
    r = runner("--dry", "t/ci.list", cwd=top)
    check("an unknown option is a usage error", r.returncode == 2 and "usage:" in r.stderr and ran(top) == ["one"],
          f"{r.returncode}: {r.stderr.strip()}")

    r = runner("--list", "test/ci.list", cwd=ROOT)
    lines = r.stdout.splitlines()
    check("the lists of this repository are valid", r.returncode == 0 and lines, r.stderr.strip())
    check("the lists of this repository hold this test, in a drop-in",
          any(line.startswith("test/ci.d/") and line.endswith(": test/ci-list-test.py") for line in lines), r.stdout)
    firsts = [i for i, line in enumerate(lines) if line.startswith("test/ci.d/")]
    check("in this repository every command of test/ci.list comes before the drop-ins",
          firsts and firsts == list(range(firsts[0], len(lines))), r.stdout)


# Stands in for docker: a container is a file in $BOXES with its mount; `run` waits until it
# is gone, whatever signal comes, as the client does while the container runs. `ps` fails the
# first time if the command said so.
DOCKER = """#!/bin/sh
case $1 in
  run) trap '' TERM; echo "$PWD/out" > "$BOXES/mine"; while [ -e "$BOXES/mine" ]; do sleep 0.1; done; exit 137 ;;
  ps) ! rm "$BOXES.fail" 2>/dev/null || exit 1; cd "$BOXES" && for c in *; do echo "$c $(cat "$c")"; done ;;
  kill) rm "$BOXES/$2" ;;
esac
"""


def test_hang(tmp):
    hang = "echo hang >> ran; echo 'ok   - one'; {} sleep 300 & echo $! > pid; docker run; echo after >> ran; sleep 300"
    top = tree(tmp, "hang", {
        "t/ci.list": hang.format("") + "\nmkdir -p out/test; echo old-line > out/test/serial.log; " + says("two") + "\n",
        # A secret with a colour in it, in base64, and one that is in no file; then one in the clear.
        "t/ci.d/a.list": hang.format("umask 077; mkdir -p out/test; echo hunter22 > out/test/a.pass; printf 'OS-READY\\r\\n\\033[0m@@B42@@\\r\\nhun\\033[1mter22\\r\\naHVudGVyMjI=\\r\\nKEY: 4711\\r\\nX-RC=0 more\\r\\n' > out/test/serial.log;") + "\n",
        "t/ci.d/b.list": hang.format("umask 077; echo hunter22 > out/test/b.pass; echo 'typed hunter22' > out/test/serial.log;") + "\n",
        "t/ci.d/c.list": hang.format(":;") + "\n" + says("three") + "\n",
        "bin/docker": DOCKER, "boxes/other": "/somewhere/else\n", "boxes/near": f"{tmp}/hang-not\n",
    })
    os.chmod(os.path.join(top, "bin/docker"), 0o755)
    start = time.monotonic()
    r = runner("t/ci.list", "out/res", cwd=top, CI_LIST_LIMIT="1", BOXES=os.path.join(top, "boxes"),
               PATH=os.path.join(top, "bin") + ":" + os.environ["PATH"])
    took = time.monotonic() - start
    parts = r.stdout.split("::group::")[1:]
    check("a hang: the commands after it run, and nothing of it goes on", ran(top) == ["hang", "two", "hang", "hang", "hang", "three"], str(ran(top)))
    check("a hang: each is stopped at the limit", took < 60 and r.returncode == 1, f"{took:.0f} s, exit {r.returncode}: {r.stderr[-300:]}")
    try:
        with open(os.path.join(top, "out", "res.json"), encoding="utf-8") as f:
            results = [(x["result"], x["ok"], x["fail"]) for x in json.load(f)]
    except (OSError, ValueError) as e:
        results = str(e)
    check("a hang: it counts as a failure, with a check of its own", results == [("fail", 1, 1), ("pass", 1, 0), ("fail", 1, 1), ("fail", 1, 1), ("fail", 1, 1), ("pass", 1, 0)], str(results))
    with open(os.path.join(top, "pid"), encoding="utf-8") as f:
        pid = int(f.read())
    try:
        with open(f"/proc/{pid}/stat", encoding="utf-8") as f:
            alive = f.read().rsplit(")", 1)[1].split()[0] != "Z"
    except OSError:
        alive = False
    check("a hang: a process it left in the background is ended too", not alive, str(pid))
    left = sorted(os.listdir(os.path.join(top, "boxes")))
    check("a hang: its container is ended, one that is not on this directory stays", left == ["near", "other"], str(left))
    if len(parts) != 6:
        check("a hang: one block per command", False, r.stdout)
        return
    check("a hang: without a serial log it says so", "ci-list: no serial log of this command" in parts[0], parts[0])
    check("a hang: the last marker of the tests in the serial log is said", "ci-list: the last known marker in out/test/serial.log: a script of the test had begun in the guest\n" in parts[2], parts[2])
    said = [x for part in parts[2:4] for x in part.split("\n", 1)[1].splitlines() if "FAIL - ci-list" not in x]
    check("a hang: no other line of the serial log is printed, plain, coloured or encoded",
          not [x for x in said if any(w in x for w in ("hun", "ter22", "aHVu", "4711", "more"))], str(said))
    check("a hang: a serial log without a marker", "ci-list: no known marker in out/test/serial.log\n" in parts[3], parts[3])
    check("a hang: the log of an earlier command is not taken for its own", "no serial log" in parts[4], parts[4])


def test_hang_odd(tmp):
    """What is in the way of the diagnosis is not in the way of the end (F125)."""
    odd = {
        "a fifo": ("mkfifo out/test/serial.log", "is not a file"),
        "a link": ("echo OS-READY > other; ln -s ../../other out/test/serial.log", "cannot be read"),
        "a directory": ("mkdir out/test/serial.log", "cannot be read"),
    }
    for what, (cmd, says_so) in odd.items():
        top = tree(tmp, "odd-" + what.replace(" ", "-"), {"t/ci.list": f"mkdir -p out/test; {cmd}; sleep 300\n{says('two')}\n"})
        try:
            r = runner("t/ci.list", "out/res", cwd=top, limit=30, CI_LIST_LIMIT="1").stdout
        except subprocess.TimeoutExpired:
            r = "the runner itself hangs"
        check(f"a hang with {what} in the place of the serial log: it is stopped, and the next command runs",
              ran(top) == ["two"] and says_so in r and "marker" not in r, r)

    # <n> bytes of filling put the start of the last MiB between `x` and the word after it.
    cut = "(printf 'OS-READY\\n%s'; head -c {} /dev/zero | tr '\\0' '\\n') > out/test/serial.log"
    none, up = "ci-list: no known marker in ", "ci-list: the last known marker in out/test/serial.log: the guest was up\n"
    for what, cmd, expected in (
        ("PIN=123", "echo PIN=123 > out/test/serial.log", none),
        ("PIN=123 where the tail begins", cut.replace("%s", "xPIN=123\\n").format((1 << 20) - len("PIN=123\n")), none),
        ("a marker where the tail begins, in the middle of a line", cut.replace("%s", "xOS-READY\\n").format((1 << 20) - len("OS-READY\n")), none),
        ("PIN=123 without a line end", "printf 'OS-READY\\nPIN=123' > out/test/serial.log", up),
        ("a marker without a line end", "printf 'OS-READY\\n@@B42@@' > out/test/serial.log", up),
        ("something behind a marker", "printf 'OS-READY\\n@@B42@@ 123\\n@@E123@@4\\n' > out/test/serial.log", up),
        ("the exit status of a script", "echo @@E123@@ > out/test/serial.log", "the last known marker in out/test/serial.log: a script of the test had ended in the guest\n"),
    ):
        top = tree(tmp, "tail-" + what.replace(" ", "-"), {"t/ci.list": f"mkdir -p out/test; {cmd}; sleep 300\n"})
        r = runner("t/ci.list", "out/res", cwd=top, limit=60, CI_LIST_LIMIT="1").stdout
        said = "\n".join(x for x in r.split("\n", 1)[1].splitlines() if "sleep 300" not in x) + "\n"
        check(f"a hang with {what} in the serial log: only what is known is said, in words of the runner",
              expected in said and "123" not in said and "PIN" not in said, said)

    for when, before in (("before the command", True), ("when it is to be ended", False)):
        top = tree(tmp, "no-list-" + when.split()[0], {
            "t/ci.list": ("" if before else "touch boxes.fail; ") + "sleep 300\n",
            "bin/docker": DOCKER, "boxes/old": "", **({"boxes.fail": ""} if before else {}),
        })
        write(os.path.join(top, "boxes", "old"), os.path.realpath(top) + "/out\n")
        os.chmod(os.path.join(top, "bin/docker"), 0o755)
        r = runner("t/ci.list", "out/res", cwd=top, limit=60, CI_LIST_LIMIT="1", BOXES=os.path.join(top, "boxes"),
                   PATH=os.path.join(top, "bin") + ":" + os.environ["PATH"])
        check(f"a hang where docker does not list the containers {when}: one that was there stays",
              os.listdir(os.path.join(top, "boxes")) == ["old"] and "had not ended" in r.stdout, r.stdout)
        if before:
            check("a hang without a list of the containers from before: that none was killed is said", "none was killed" in r.stdout, r.stdout)


def main():
    with tempfile.TemporaryDirectory(prefix="ci-list-test-") as tmp:
        test_order(tmp)
        test_errors(tmp)
        test_silent(tmp)
        test_unittest(tmp)
        test_plain(tmp)
        test_hang(tmp)
        test_hang_odd(tmp)
    print(f"ci-list-test: {'all checks passed' if not fails else f'{fails} check(s) FAILED'}")
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
