#!/usr/bin/env python3
"""Tests of the terminal test/ci-list.py runs each command in, and of the recordings it
makes (F69), on made-up lists in a temporary directory. Needs no VM; runs in seconds.

Usage: test/ci-term-test.py

  1. What a command finds: its stdout and stderr are a terminal of 120x36, its stdin is
     not one and is at its end, TERM is dumb and the pagers are cat, and it is still in
     the session of the runner (the terminal is nobody's controlling terminal). A read
     from the terminal itself returns at once with nothing; a command that asks a
     question on every stream it has ends instead of waiting.
  2. What the log gets: the bytes a pipe carried. The CR the terminal adds before each
     LF is gone, a CR or a CR LF the command printed itself is still there, a last line
     without its end is passed on and counted, stdout and stderr come in the order they
     were written, the escape sequences of a command that draws are untouched, and
     20000 lines all arrive. `ok` and `FAIL` lines are counted as before, the results
     keep their fields, the exit statuses are what they were.
  3. The recordings: one asciicast v2 file per command, named after its place, with a
     header (version 2, the size, the command, no timestamp) and events whose times
     start at zero and never go back; put together, the output events are what the
     terminal received (the log's bytes, each LF with its CR); the last event is the
     exit status; index.json lists them with their sizes. A new run replaces the
     recordings of the one before.
  4. The bounds, on the recorder itself with a clock of the test: a silence longer than
     the limit is that long in the recording and marked with its real length; a
     recording that reaches its bound ends with a line that says so, stays within the
     bound, and what is written afterwards is dropped. A command that prints more than
     its bound allows still passes with all its output in the log. The files of one run
     together never exceed the bound of the run, headers included: with 6000 bytes for
     seven commands, with none at all, and with every bound up to 2600 for three; every
     command still runs, its output is in the log byte for byte and its result is kept,
     and a command without a recording has the reason in the index.
Prints one `ok`/`FAIL` line per check; exits 1 if any failed.
"""
import importlib.util
import json
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
RUNNER = os.path.join(HERE, "ci-list.py")

fails = 0


def check(desc, cond, detail=""):
    global fails
    if cond:
        print(f"ok   - {desc}")
    else:
        print(f"FAIL - {desc}" + (f": {detail}" if detail else ""))
        fails += 1


def load_runner():
    spec = importlib.util.spec_from_file_location("ci_list", RUNNER)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def run_list(tmp, name, lines, timeout=120):
    """The runner on a list of <lines> in <tmp>/<name>: (the completed process with its
    output as bytes, the results, the directory of the recordings)."""
    top = os.path.join(tmp, name)
    os.makedirs(os.path.join(top, "t"), exist_ok=True)
    with open(os.path.join(top, "t", "ci.list"), "w", encoding="utf-8") as f:
        f.write("\n".join(lines) + "\n")
    r = subprocess.run(
        [sys.executable, RUNNER, "t/ci.list", "out/res"], cwd=top, capture_output=True, check=False,
        timeout=timeout, env={**os.environ, "GITHUB_STEP_SUMMARY": "", "TERM": "xterm-256color", "PAGER": "less"},
    )
    try:
        with open(os.path.join(top, "out", "res.json"), encoding="utf-8") as f:
            results = json.load(f)
    except (OSError, ValueError):
        results = []
    return r, results, os.path.join(top, "out", "res-casts")


def group(output, cmd):
    """What the runner passed on of one command: the bytes between its markers."""
    start = output.index(f"::group::{cmd}\n".encode()) + len(f"::group::{cmd}\n".encode())
    return output[start : output.index(b"::endgroup::\n", start)]


def read_cast(path):
    with open(path, encoding="utf-8") as f:
        lines = [json.loads(line) for line in f]
    return lines[0], lines[1:]


PROBE = (
    "python3 -c \"import os, sys; s = os.get_terminal_size(1); "
    "print('PROBE', os.isatty(1), os.isatty(2), os.isatty(0), s.columns, s.lines, "
    "repr(sys.stdin.read()), os.environ.get('TERM'), os.environ.get('PAGER'), os.environ.get('GIT_PAGER'), "
    "os.getsid(0), repr(os.read(1, 9)), repr(os.read(2, 9)))\""
)
ASK = "sh -c 'printf \"password: \"; read answer; printf \"continue? \" >&2; read again <&2; cat <&1; echo \"asked rc=$?\"'"
MIXED = "printf 'ok - one\\nplain\\r\\nok - crlf\\r\\nbar 1\\rbar 2\\nFAIL - planted\\nok\\tnot counted? it is\\nokay\\nlast'"
ORDER = "python3 -c \"import sys; print('out 1'); print('err 1', file=sys.stderr); print('out 2'); print('err 2', file=sys.stderr)\""
DRAW = "printf '\\033[2J\\033[H\\033[1;32mgreen\\033[0m \\342\\224\\214\\342\\224\\200\\342\\224\\220\\n'; exit 7"
MANY = "seq 1 20000"


def test_terminal(tmp):
    r, results, casts = run_list(tmp, "one", [PROBE, ASK, MIXED, ORDER, DRAW, MANY], timeout=60)
    out = r.stdout
    check("the runner ends, with status 1 for the one command that failed", r.returncode == 1, str(r.returncode))
    probe = group(out, PROBE).decode().split()
    check("stdout and stderr are a terminal, stdin is not", probe[1:4] == ["True", "True", "False"], str(probe))
    check("the terminal is 120 columns by 36 rows", probe[4:6] == ["120", "36"], str(probe))
    check("stdin is at its end", probe[6:7] == ["''"], str(probe))
    check("TERM is dumb and the pagers are cat, whatever the runner was given",
          probe[7:10] == ["dumb", "cat", "cat"], str(probe))
    check("the command is in the session of the runner (the terminal controls nobody)",
          probe[10:11] == [str(os.getsid(0))], f"{probe[10:11]} here {os.getsid(0)}")
    check("a read from the terminal returns at once with nothing", probe[11:13] == ["b''", "b''"], str(probe))
    asked = group(out, ASK)
    check("a command that asks on stdin, stderr and stdout ends instead of waiting",
          asked == b"password: continue? asked rc=0\n" and results[1]["result"] == "pass", repr(asked))

    mixed = group(out, MIXED)
    check("the log gets the bytes a pipe carried (no CR added, the command's own CRs kept, a last line without its end)",
          mixed == b"ok - one\nplain\r\nok - crlf\r\nbar 1\rbar 2\nFAIL - planted\nok\tnot counted? it is\nokay\nlast",
          repr(mixed))
    check("ok and FAIL lines are counted as before", (results[2]["ok"], results[2]["fail"]) == (3, 1), str(results[2]))
    check("stdout and stderr come in the order they were written",
          group(out, ORDER) == b"out 1\nerr 1\nout 2\nerr 2\n", repr(group(out, ORDER)))
    check("the escape sequences of a command that draws are passed on untouched",
          group(out, DRAW) == b"\x1b[2J\x1b[H\x1b[1;32mgreen\x1b[0m \xe2\x94\x8c\xe2\x94\x80\xe2\x94\x90\n", repr(group(out, DRAW)))
    check("its exit status is its result", [x["result"] for x in results] == ["pass"] * 4 + ["fail", "pass"], str(results))
    check("20000 lines all arrive, in order",
          group(out, MANY) == "".join(f"{n}\n" for n in range(1, 20001)).encode())
    check("the results keep their fields", all(sorted(x) == ["cmd", "fail", "ok", "result", "seconds"] for x in results))
    check("the summary lines: the recordings, then the count",
          b"ci-list: 6 recording(s) in out/res-casts, " in out and b"ci-list: 5 of 6 test(s) passed\n" in out
          and b"ci-list: FAILED: printf" in out, repr(out[-400:]))

    names = sorted(os.listdir(casts)) if os.path.isdir(casts) else []
    check("one recording per command, named after its place, and their index",
          names == [f"{n:02d}.cast" for n in range(1, 7)] + ["index.json"], str(names))
    try:
        with open(os.path.join(casts, "index.json"), encoding="utf-8") as f:
            index = json.load(f)
    except (OSError, ValueError):
        index = {}
    listed = index.get("casts") or []
    check("the index names the terminal and every recording with its size",
          (index.get("width"), index.get("height")) == (120, 36)
          and [c.get("cmd") for c in listed] == [PROBE, ASK, MIXED, ORDER, DRAW, MANY]
          and all(c.get("bytes") == os.path.getsize(os.path.join(casts, c.get("file", "?"))) for c in listed),
          str(index)[:300])
    good = True
    for number, cmd in enumerate([PROBE, ASK, MIXED, ORDER, DRAW, MANY], 1):
        header, events = read_cast(os.path.join(casts, f"{number:02d}.cast"))
        times = [e[0] for e in events]
        text = "".join(e[2] for e in events if e[1] == "o")
        # What the terminal received: the bytes of the log, each LF with its CR in front.
        expected = group(out, cmd).replace(b"\r\n", b"\n").replace(b"\n", b"\r\n")
        if cmd == MIXED:
            expected = b"ok - one\r\nplain\r\r\nok - crlf\r\r\nbar 1\rbar 2\r\nFAIL - planted\r\nok\tnot counted? it is\r\nokay\r\nlast"
        status = 7 if cmd == DRAW else 0
        if not (header.get("version") == 2 and (header.get("width"), header.get("height")) == (120, 36)
                and header.get("title") == cmd and "timestamp" not in header
                and times == sorted(times) and times[0] >= 0
                and text.encode() == expected and events[-1][1:] == ["m", f"exit {status}"]):
            good = False
            check(f"recording {number} is the asciicast of its command", False,
                  f"{header} {events[-1]} {text[:80]!r}")
    check("every recording: asciicast v2 header without a timestamp, times in order from zero, "
          "the output the terminal received, the exit status last", good)

    r, results, casts = run_list(tmp, "one", ["echo ok - alone"])
    check("a new run replaces the recordings of the one before",
          sorted(os.listdir(casts)) == ["01.cast", "index.json"] and r.returncode == 0, str(os.listdir(casts)))


def test_bounds(tmp):
    runner = load_runner()
    now = [100.0]
    path = os.path.join(tmp, "idle.cast")
    rec = runner.Recording(path, "idle", 100000, clock=lambda: now[0])
    for wait, data in ((0.5, b"a\r\n"), (4.0, b"b\r\n"), (63.0, b"c\r\n"), (1.0, b"\xe2\x94"), (0.0, b"\x80\r\n")):
        now[0] += wait
        rec.write(data)
    now[0] += 30.0
    said = rec.close(0)
    _, events = read_cast(path)
    check("a silence longer than the limit is the limit in the recording, marked with its real length",
          events == [[0.5, "o", "a\r\n"], [4.5, "o", "b\r\n"], [9.5, "m", "idle 63.0"], [9.5, "o", "c\r\n"],
                     [10.5, "o", "\u2500\r\n"], [15.5, "m", "idle 30.0"], [15.5, "m", "exit 0"]],
          str(events))
    check("what the recorder says of it: its length, its size, not cut",
          said == {"file": "idle.cast", "bytes": os.path.getsize(path), "events": 7, "seconds": 15.5, "cut": False},
          str(said))

    path = os.path.join(tmp, "cut.cast")
    rec = runner.Recording(path, "cut", 2000, clock=lambda: now[0])
    for n in range(200):
        rec.write(f"line {n} of a command that prints without end\r\n".encode())
    said = rec.close(0)
    _, events = read_cast(path)
    outputs = [e[2] for e in events if e[1] == "o"]
    check("a recording that reaches its bound stays within it and is marked as cut",
          said["cut"] and said["bytes"] == os.path.getsize(path) <= 2000, str(said))
    check("its last output line says that the recording stops there, and nothing follows but the exit status",
          "the recording stops here" in outputs[-1] and "2000 bytes" in outputs[-1]
          and outputs[-2].startswith("line ") and events[-1][1:] == ["m", "exit 0"], str(events[-3:]))

    code = (
        "import importlib.util, json, sys\n"
        f"spec = importlib.util.spec_from_file_location('ci_list', {RUNNER!r})\n"
        "m = importlib.util.module_from_spec(spec); spec.loader.exec_module(m)\n"
        f"result, cast = m.run_one('seq 1 5000; echo ok - done', {os.path.join(tmp, 'small.cast')!r}, 3000)\n"
        "sys.stderr.write(json.dumps([result, cast]))\n"
    )
    r = subprocess.run([sys.executable, "-c", code], capture_output=True, check=False, timeout=60)
    try:
        result, cast = json.loads(r.stderr)
    except ValueError:
        result, cast = {}, {}
    check("a command that prints more than its bound allows: it passes, its checks are counted, the log has it all",
          result.get("result") == "pass" and result.get("ok") == 1 and r.stdout.count(b"\n") == 5003
          and b"\n5000\nok - done\n" in r.stdout, str(result) + r.stderr.decode()[-300:])
    check("and its recording is cut within the bound",
          cast.get("cut") is True and cast.get("bytes", 9999) <= 3000, str(cast))
    check("the bounds of a run: 4 MiB a recording, 16 MiB together, silences cut to 5 s",
          (runner.CAST_MAX_BYTES, runner.RUN_MAX_BYTES, runner.IDLE_LIMIT) == (4 << 20, 16 << 20, 5.0))


def run_bounded(tmp, name, lines, bound):
    """The runner on a list with another bound for the recordings of a run: (the process,
    the results, the index of the recordings, {file: size} of the recordings)."""
    top = os.path.join(tmp, name)
    os.makedirs(top)
    with open(os.path.join(top, "ci.list"), "w", encoding="utf-8") as f:
        f.write("\n".join(lines) + "\n")
    code = (
        "import importlib.util, sys\n"
        f"spec = importlib.util.spec_from_file_location('ci_list', {RUNNER!r})\n"
        "m = importlib.util.module_from_spec(spec); spec.loader.exec_module(m)\n"
        f"m.RUN_MAX_BYTES = {bound}\n"
        "sys.argv = ['ci-list.py', 'ci.list', 'res']\n"
        "sys.exit(m.main())\n"
    )
    r = subprocess.run([sys.executable, "-c", code], cwd=top, capture_output=True, check=False, timeout=60,
                       env={**os.environ, "GITHUB_STEP_SUMMARY": ""})
    casts = os.path.join(top, "res-casts")
    with open(os.path.join(top, "res.json"), encoding="utf-8") as f:
        results = json.load(f)
    with open(os.path.join(casts, "index.json"), encoding="utf-8") as f:
        index = json.load(f)["casts"]
    return r, results, index, {n: os.path.getsize(os.path.join(casts, n)) for n in os.listdir(casts) if n != "index.json"}


def test_run_bound(tmp):
    def printed(n):
        return "".join(f"ok   - check {k} of command {n}\n" for k in range(1, 31)).encode()

    seven = [
        f"for k in $(seq 1 30); do echo \"ok   - check $k of command {n}\"; done" + ("; exit 3" if n == 7 else "")
        for n in range(1, 8)
    ]

    def whole(r, results):
        """Every command ran: its result, its counts, its output in the log."""
        return (r.returncode == 1 and [x["result"] for x in results] == ["pass"] * 6 + ["fail"]
                and all(x["ok"] == 30 for x in results)
                and all(group(r.stdout, cmd) == printed(n) for n, cmd in enumerate(seven, 1)))

    def valid(casts, index):
        """Every recording there is reads as one, to its exit status."""
        for c in index:
            if c["file"]:
                header, events = read_cast(os.path.join(casts, c["file"]))
                if header.get("title") != c["cmd"] or not events[-1][2].startswith("exit "):
                    return False
                if c["cut"] != any("the recording stops here" in e[2] for e in events):
                    return False
        return True

    r, results, index, sizes = run_bounded(tmp, "seven", seven, 6000)
    # How the bytes of a recording add up depends on the pieces its output came in, so which
    # commands go without one does too: the rule is checked, not a count.
    runner = load_runner()
    left, by_rule = 6000, True
    for c in index:
        by_rule = by_rule and bool(c.get("missing")) == (not runner.Recording.fits(c["cmd"], left))
        left -= c["bytes"]
    absent = [c for c in index if c.get("missing")]
    check("a bound of 6000 bytes for the recordings of seven commands: the files together stay within it, headers included",
          0 < sum(sizes.values()) <= 6000 and sum(c["bytes"] for c in index) == sum(sizes.values()),
          f"{sum(sizes.values())} {sizes}")
    check("all seven ran: seven results with their counts, every output in the log byte for byte", whole(r, results),
          str(results))
    check("the index has seven entries: the first is whole, not all are; one has no recording exactly when the bytes left "
          "cannot hold one, and then has the reason and no file",
          len(index) == 7 and not index[0]["cut"] and not index[0].get("missing")
          and any(c["cut"] or c.get("missing") for c in index) and by_rule
          and all(c["file"] is None and c["bytes"] == 0 and "reached their bound" in c["missing"] for c in absent)
          and sorted(sizes) == [c["file"] for c in index if c["file"]], str(index))
    check("every recording that is there is a valid file, also the cut one",
          valid(os.path.join(tmp, "seven", "res-casts"), index))
    r, results, index, sizes = run_bounded(tmp, "none", seven, 0)
    check("a bound of 0: no recording at all, which the runner says; seven results, every output in the log",
          sizes == {} and whole(r, results) and all(c.get("missing") and c["file"] is None for c in index)
          and b"ci-list: 0 recording(s) in res-casts, 0 bytes, 7 test(s) without one (the bound of the run, 0 bytes, was reached)\n" in r.stdout,
          f"{sizes} {results} {r.stdout[-300:]!r}")

    # Every bound, on the recorder itself: silences before the output and before the end
    # make the longest lines there can be.
    runner_now = [0.0]
    over, broken, cut, none = [], [], 0, 0
    for bound in range(0, 2601):
        left, total = bound, 0
        for n in range(3):
            if not runner.Recording.fits("a command", left):
                none += 1
                continue
            path = os.path.join(tmp, "sweep.cast")
            rec = runner.Recording(path, "a command", left, clock=lambda: runner_now[0])
            for wait, size in ((0.1, 10), (98765.4, 300), (0.0, 200), (98765.4, 400)):
                runner_now[0] += wait
                rec.write(b"x" * size + b"\r\n")
            runner_now[0] += 98765.4
            said = rec.close(-15)
            _, events = read_cast(path)
            if events[-1][1:] != ["m", "exit -15"] or said["bytes"] != os.path.getsize(path):
                broken.append((bound, n))
            cut += said["cut"]
            left -= said["bytes"]
            total += said["bytes"]
        if total > bound:
            over.append((bound, total))
    check("every bound from 0 to 2600 bytes for three recordings: never exceeded, and each file ends with its exit status",
          not over and not broken and cut > 100 and none > 100, f"over {over[:3]} broken {broken[:3]} {cut} {none}")


def main():
    with tempfile.TemporaryDirectory() as tmp:
        test_terminal(tmp)
        test_bounds(tmp)
        test_run_bound(tmp)
    if fails:
        print(f"ci-term-test: {fails} check(s) FAILED", file=sys.stderr)
        return 1
    print("ci-term-test: all checks passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
