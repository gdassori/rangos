#!/usr/bin/env python3
"""Tests of the parts of a CI run (T10.18): test/ci-parts.py, test/ci-images.py and
test/build-variants.sh, on a made-up repository in a temporary directory. Needs no VM and
no image; runs in seconds.

Usage: test/ci-parts-test.py

  1. The split: every command in exactly one part, in the order of the list; the longest
     first, so that no part is longer than another by more than the longest command; a
     command nobody timed counts as a hundred seconds; the same split every time. Then the
     real lists of this repository, and the workflow: it takes the number of parts from the
     plan, ends no part because another failed, and joins whatever became of them.
  2. A whole run, part by part, with the real runner (test/ci-list.py): the joined results
     are those of one job that runs the list, and the report has the results, the
     showcase with the captures of two tests from two parts, what else a test left in
     out/ci, the pictures, the recording for the film, the boot time and the sizes. A
     recording that failed, never ended or is not whole hands on its reason and no picture;
     that does not make the run red.
  3. What must make a run red, each with its reason in the report: a failed command, one
     that ends with 0 and prints no check (F121), a part
     that handed on nothing, a part that was cancelled half-way, jobs that ended with
     `cancelled` and say nothing else, a command with two results, one that is not in the
     list, two parts that left different things under one name, other images, a smoke test that failed or did not run, a build that failed;
     something with the name of a file that is a directory or a link; a link in the place of a
     directory, of which nothing is read or copied; a pipe in the place of what a job says of
     itself, at which nothing waits; and
     whatever a job should have said and did not: the name or the file of a capture, its
     commands, its times, what was built, the pictures of the smoke test, the end of the join.
  4. The images on their way (test/ci-images.py): modes, times and links arrive as they were
     packed; an archive with another checksum, an archive whose content is not that of its
     list, and an out/ that is not empty are refused.
  5. The builds (test/build-variants.sh, with a stand-in for build.sh): all variants in
     their places; --check refuses a changed output, another commit, a missing record; a
     build that fails, and one that writes outside its directory, are errors.
Prints one `ok`/`FAIL` line per check; exits 1 if any failed.
"""
import hashlib
import importlib.util
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
spec = importlib.util.spec_from_file_location("ci_parts", os.path.join(HERE, "ci-parts.py"))
parts = importlib.util.module_from_spec(spec)
spec.loader.exec_module(parts)
sys.path.insert(0, HERE)
import film_record  # noqa: E402

PNG = b"\x89PNG\r\n\x1a\n"

fails = 0


def check(desc, cond, detail=""):
    global fails
    if cond:
        print(f"ok   - {desc}")
    else:
        print(f"FAIL - {desc}" + (f": {detail}" if detail else ""))
        fails += 1


def write(path, text, mode=None):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb" if isinstance(text, bytes) else "w") as f:
        f.write(text)
    if mode is not None:
        os.chmod(path, mode)


def read(path):
    with open(path, encoding="utf-8") as f:
        return f.read()


# Whatever is started here takes a second or two; one that waits for a pipe never ends.
LIMIT = 60


def run(*argv, cwd, **env):
    clean = {k: v for k, v in os.environ.items() if k not in ("GITHUB_OUTPUT", "VARIANT", "VARIANTS_BUILT")}
    try:
        return subprocess.run(argv, cwd=cwd, env={**clean, "GITHUB_STEP_SUMMARY": "", **env},
                              capture_output=True, text=True, check=False, timeout=LIMIT)
    except subprocess.TimeoutExpired:
        return subprocess.CompletedProcess(argv, 124, "", f"did not end in {LIMIT} s")


def py(script, *args, cwd, **env):
    return run(sys.executable, os.path.join(HERE, script), *args, cwd=cwd, **env)


# --- 1. the split ---------------------------------------------------------------------------


def test_split():
    cmds = [f"t{i}" for i in range(23)]
    known = {c: (i * 37) % 200 for i, c in enumerate(cmds) if c != "t5"}
    got = parts.split(cmds, known, 5)
    check("every command is in exactly one part", sorted(sum(got, [])) == sorted(cmds), str(got))
    check("a part keeps the order of the list", all(p == sorted(p, key=cmds.index) for p in got), str(got))
    load = [sum(known.get(c, parts.DEFAULT_SECONDS) for c in p) for p in got]
    check(f"no part is longer than another by more than the longest command ({load})", max(load) - min(load) <= max(known.values()))
    check("the same split every time", got == parts.split(cmds, known, 5))
    alone = parts.split(["short", "new", "short2"], {"short": 10, "short2": 10}, 2)
    check("a command nobody timed counts as a long one", alone == [["new"], ["short", "short2"]], str(alone))
    check("fewer commands than parts: the rest is empty", parts.split(["a"], {}, 3) == [["a"], [], []])
    none = parts.split(["a", "b", "c"], {"a": 0, "b": 0, "c": 0}, 3)
    check("commands of no time are spread too", none == [["a"], ["b"], ["c"]], str(none))

    os.chdir(ROOT)
    listed = [cmd for _, _, cmd in parts.ci_list.entries(parts.LIST)]
    plan = parts.plan()
    check(f"the lists of this repository: {len(listed)} command(s) and the smoke test, each in one of {parts.PARTS} parts",
          sorted(sum(plan, [])) == sorted(listed + [parts.SMOKE]) and len(plan) == parts.PARTS)
    check("no part is without a command of the lists", all(set(p) - {parts.SMOKE} for p in plan))
    known = parts.known_seconds()
    load = [sum(known.get(c, parts.DEFAULT_SECONDS) for c in p) for p in plan]
    longest = max(known.get(c, parts.DEFAULT_SECONDS) for c in listed + [parts.SMOKE])
    # The planning of the longest first is never worse than this.
    check(f"no part is planned much longer than the even share or the longest test ({load})",
          max(load) <= max(sum(load) / parts.PARTS + longest, longest))
    check("no command of the lists reads out/ci: it is only for the report, and another part may have made it",
          not [c for c in listed if re.search(r"out/ci/(?!part)", c)])
    workflow = read(os.path.join(ROOT, ".github", "workflows", "vm.yml"))
    uses = re.findall(r"uses:\s*(\S+)", workflow)
    check("the workflow: every action is pinned by its commit", uses and all(re.fullmatch(r"actions/[a-z-]+@[0-9a-f]{40}", u) for u in uses), str(uses))
    part, test = re.search(r"\n  part:\n(.*?)\n  test:\n(.*?)\n  publish:\n", workflow, re.S).groups()
    check("the workflow: the parts are those of the plan, and a red one ends no other",
          "part: ${{ fromJSON(needs.build.outputs.parts) }}" in part and "fail-fast: false" in part)
    check("the workflow: the joining job needs all the others and runs whatever became of them",
          "needs: [build, part]" in test and "if: ${{ always() && needs.build.result != 'skipped' }}" in test
          and "BUILD_RESULT: ${{ needs.build.result }}" in test and "PARTS_RESULT: ${{ needs.part.result }}" in test)
    steps = {m.group(1): m.group(0) for m in re.finditer(r"      - name: (.*)\n(?:(?!      - ).*\n)*", part)}
    only = "if: ${{ !cancelled() && steps.part.outputs.smoke == 'true' }}"
    order = list(steps)
    smoke = next((n for n in steps if parts.SMOKE in n), None)
    record = next((n for n in steps if "test/film-record.sh" in n), None)
    collect = next((n for n in steps if "test/ci-parts.py)" in n and "Collect" in n), None)
    check("the workflow: the film is recorded in the part of the smoke test, after it, and handed on after that",
          None not in (smoke, record, collect) and only in steps[smoke] and only in steps[record]
          and order.index(smoke) < order.index(record) < order.index(collect), str(order))
    uploads = re.findall(r"if: (.*)\n        with:\n          name: part-", workflow)
    check("the workflow: a job uploads what it hands on only if the collecting went well",
          uploads == ["${{ always() && steps.collect.outcome == 'success' }}"] * 2 and workflow.count("        id: collect\n") == 2, str(uploads))
    check("the workflow: a film that is not there does not make the part red", "continue-on-error: true" in steps.get(record, ""))
    check("the workflow: the two steps have the names test/ci-seconds counts them by",
          all(f'echo "$(date +%s) {mark}" >>' in part for mark in parts.SMOKE_STEPS), str(parts.SMOKE_STEPS))
    check("the workflow: the film is made after the join and the report",
          -1 < test.find("test/ci-parts.py join") < test.find("run: python3 test/ci-collect.py") < test.find("python3 test/ci-film.py"))
    check("the workflow: publishing needs the joining job", re.search(r"\n  publish:\n    needs: test\n", workflow) is not None)


# --- 2. and 3. a run ------------------------------------------------------------------------

COMMANDS = [
    "echo 'ok   - one'; echo 'ok   - two'",
    "test/showcase.sh",
    "echo 'ok   - three'",
    "test ! -e plant-failure || { echo 'FAIL - planted'; exit 1; }; test -e plant-silence || echo 'ok   - nothing planted'",
    "test/login-screen.sh",
    "mkdir -p out/ci && echo times > out/ci/times.md && echo 'ok   - times'",
    *(f"echo 'ok   - more {i}'" for i in range(2 * parts.PARTS)),  # so that every part has some
]


# As test/showcase.sh and test/greetd.sh: the second adds its capture to those of the first, or
# writes an index of its own where the first did not run.
MAKES_SHOWCASE = """#!/bin/sh
rm -rf out/ci/showcase && mkdir -p out/ci/showcase && echo view > out/ci/showcase/x.txt &&
echo '{"format": 2, "product": "Some OS", "captures": [{"id": "x", "file": "x.txt"}]}' > out/ci/showcase/index.json
echo 'ok   - shown'
"""
ADDS_CAPTURE = """#!/usr/bin/env python3
import json, os
os.makedirs("out/ci/showcase", exist_ok=True)
index = {"format": 2, "captures": []}
if os.path.exists("out/ci/showcase/index.json"):
    index = json.load(open("out/ci/showcase/index.json"))
index["captures"].append({"id": "login", "file": "login.txt"})
json.dump(index, open("out/ci/showcase/index.json", "w"))
open("out/ci/showcase/login.txt", "w").write("Username:\\n")
print("ok   - a login")
"""


def make_repository(top):
    write(os.path.join(top, "recipe.conf"), 'PRODUCT_ID=someos\nVARIANTS="small big"\nVARIANT=small\n')
    write(os.path.join(top, "test", "ci.list"), "# the list\n" + "\n".join(COMMANDS[:4]) + "\n")
    write(os.path.join(top, "test", "ci.d", "T1.list"), "\n".join(COMMANDS[4:]) + "\n")
    write(os.path.join(top, "test", "ci-seconds"), f"# head\n50 {COMMANDS[2]}\n3 {COMMANDS[0]}\n9 test/smoke-desktop.sh\n7 a test that is gone\n")
    write(os.path.join(top, "test", "showcase.sh"), MAKES_SHOWCASE, 0o755)
    write(os.path.join(top, "test", "login-screen.sh"), ADDS_CAPTURE, 0o755)
    for name in ("someos.efi", "someos.iso", "initrd.img", "big/someos.efi", "big/someos.iso"):
        write(os.path.join(top, "out", name), f"built {name}\n")


# What test/film_record.py leaves at its end: every part of the film, the pictures one after
# the other.
SHOTS = [zlib.compress(bytes((shade,)) * 6) for shade in (10, 200)]
FRAMES = b"".join(SHOTS)
RECORDED = {"width": 2, "height": 1, "fps": 15, "seconds": 2.5,
            "frames": [[0.0, 0, len(SHOTS[0]), 2, 1], [1.2, len(SHOTS[0]), len(SHOTS[1]), 2, 1]],
            "steps": [{"id": step, "title": title, "at": 1.0, "font": "console", "area": None, "text": ""}
                      for step, title in film_record.STEPS]}


def run_parts(tmp, name, plant="", smoke="success", record=RECORDED):
    """Every job of a run but the last, each in a directory of its own; returns the
    directory with what they handed on."""
    handed = os.path.join(tmp, name, "handed")
    for job in ["build"] + [str(k) for k in range(1, parts.PARTS + 1)]:
        top = os.path.join(tmp, name, f"job-{job}")
        make_repository(top)
        env = {"RUNNER_TEMP": os.path.join(top, "temp")}
        start = 1000 if job == "build" else 1600 + int(job)
        write(os.path.join(top, "temp", "ci-marks"), f"{start} setup\n{start + 10} work\n")
        if job == "build":
            write(os.path.join(top, "out", "ci", "boot.log"), "OS-READY after 3.5s\n")
        else:
            if plant:
                write(os.path.join(top, f"plant-{plant}"), "")
            r = py("ci-parts.py", "begin", job, cwd=top, GITHUB_OUTPUT=os.path.join(top, "output"), **env)
            if r.returncode != 0:
                check(f"{name}: part {job} gets its commands", False, r.stderr)
            py("ci-list.py", "out/ci/part.list", "out/ci/ci-tests", cwd=top)
            env["SMOKE_OUTCOME"] = "skipped"
            if "smoke=true" in read(os.path.join(top, "output")):
                env["SMOKE_OUTCOME"] = smoke
                write(os.path.join(top, "out", "report", "01-desktop.png"), PNG)
                write(os.path.join(top, "out", "report", "run.json"), json.dumps(
                    {"commit": "0" * 40, "date": "2026-12-26T10:00:00Z", "pass": True, "steps": {"desktop": "ok"},
                     "images": {"01-desktop.png": {"bytes": len(PNG)}}}))
                write(os.path.join(top, "out", "smoke-desktop.img.pass"), "secret\n")
                write(os.path.join(top, "out", "film", "frames.bin"), FRAMES)
                if record is not None:
                    write(os.path.join(top, "out", "film", "record.json"), json.dumps(record))
            write(os.path.join(top, "out", "test", "serial.log"), "not for the report\n")
        r = py("ci-parts.py", "end", job, cwd=top, **env)
        if r.returncode != 0:
            check(f"{name}: job {job} hands on its report", False, r.stderr)
        shutil.copytree(os.path.join(top, "out", "parts"), handed, dirs_exist_ok=True)
    return handed


def join(tmp, name, handed, build="success", result="success", stop=False):
    """The last job on a copy of <handed>; returns (the join, run.json, its directory)."""
    top = os.path.join(tmp, "joined-" + name)
    make_repository(top)
    shutil.rmtree(os.path.join(top, "out"))
    # stop: the summary of the job cannot be written, after everything was copied.
    r = py("ci-parts.py", "join", handed, cwd=top, BUILD_RESULT=build, PARTS_RESULT=result, **({"GITHUB_STEP_SUMMARY": top} if stop else {}))
    c = py("ci-collect.py", cwd=top)
    if c.returncode != 0:
        check(f"{name}: the report is collected", False, c.stderr)
    return r, json.loads(read(os.path.join(top, "out", "report", "run.json"))), top


def test_run(tmp):
    handed = run_parts(tmp, "good")
    r, report, top = join(tmp, "good", handed)
    check("a good run: the joining job is green", r.returncode == 0 and "0 problem(s)" in r.stdout, r.stdout + r.stderr)
    check("a good run: the report says pass, without a reason", report["pass"] is True and "reason" not in report, str(report))
    single = os.path.join(tmp, "single")
    make_repository(single)
    py("ci-list.py", "test/ci.list", "out/ci/ci-tests", cwd=single)
    def without_seconds(top):
        return [{k: v for k, v in t.items() if k != "seconds"} for t in json.loads(read(os.path.join(top, "out/ci/ci-tests.json")))]
    check("the joined results are those of one job that runs the list, in its order", without_seconds(top) == without_seconds(single),
          str(without_seconds(top)))
    check("each part ran something", all(json.loads(read(os.path.join(handed, f"part-{k}", "part.json")))["commands"] for k in range(1, parts.PARTS + 1)))
    ci = report["ci"]
    check("the report has the boot time and the sizes of the build", ci["boot_s"] == 3.5 and ci["sizes"]["uki"] == len("built someos.efi\n"), str(ci))
    check("the report has the steps of every job", ["build: setup", 10] in ci["steps_s"] and ["part 5: setup", 10] in ci["steps_s"], str(ci["steps_s"]))
    out = os.path.join(top, "out", "report")
    part_of = {cmd: k for k, cmds in enumerate(parts_plan(top), 1) for cmd in cmds}
    check("the report has the picture", os.path.isfile(os.path.join(out, "01-desktop.png")))
    check("the two tests that make the showcase ran in two parts", part_of[COMMANDS[1]] != part_of[COMMANDS[4]], str(part_of))
    py("ci-collect.py", cwd=single)
    show, whole = os.path.join(out, "showcase"), os.path.join(single, "out", "report", "showcase")
    check("the showcase of the report is that of one job, in its order: the captures of both",
          sorted(os.listdir(show)) == sorted(os.listdir(whole)) == ["index.json", "login.txt", "x.txt"]
          and json.loads(read(os.path.join(show, "index.json"))) == json.loads(read(os.path.join(whole, "index.json"))),
          str(os.listdir(show)) + read(os.path.join(show, "index.json")))
    check("what else a test left in out/ci arrives there", read(os.path.join(top, "out/ci/times.md")) == "times\n")
    check("the recording for the film arrives as it was made", parts.sha256(os.path.join(top, "out/film/frames.bin")) == hashlib.sha256(FRAMES).hexdigest()
          and json.loads(read(os.path.join(top, "out/film/record.json"))) == RECORDED)
    names = [n for _, _, files in os.walk(handed) for n in files]
    check("no console log is handed on, and no secret of the smoke test's disk", names and not {"serial.log", "smoke-desktop.img.pass"} & set(names), str(names))

    for name, record in (("a recording that failed", {"error": "the screen went dark"}), ("a recording that was cut off", None)):
        handed_on = run_parts(tmp, name, record=record)
        r, report, joined = join(tmp, name, handed_on)
        names = [n for _, _, files in os.walk(handed_on) for n in files]
        check(f"{name}: no picture leaves the part, and the run is not red for it",
              r.returncode == 0 and report["pass"] is True and "frames.bin" not in names, r.stdout + str(names))
        py("ci-film.py", os.path.join(joined, "out", "report"), os.path.join(joined, "out", "film"), cwd=joined)
        said = json.loads(read(os.path.join(joined, "out", "report", "run.json")))["film"].get("error") or ""
        check(f"{name}: the report says why there is no film", (record["error"] if record else "the screen was not recorded") in said, said)

    test_recordings(tmp)

    def red(name, want, change=None, source=handed, **results):
        """A run with one thing wrong: the join must fail, and the report must say so."""
        copy = os.path.join(tmp, "handed-" + name)
        shutil.copytree(source, copy)
        if change:
            change(copy)
        r, report, top = join(tmp, name, copy, **results)
        check(f"{name}: red, the report says why",
              r.returncode == 1 and report["pass"] is False and want in report["reason"], f"exit {r.returncode}, {report.get('reason')!r}")
        return r, report, top

    first = part_of[COMMANDS[0]]
    smoke = part_of[parts.SMOKE]

    r, report, _ = red("a failed command", "failed in test/ci.list: " + COMMANDS[3], source=run_parts(tmp, "failed", plant="failure"), result="failure")
    check("a failed command: its own checks are in the table", [t["fail"] for t in report["ci"]["tests"]] == [int(c == COMMANDS[3]) for c in COMMANDS], str(report["ci"]))
    red("a failed command in a part that calls itself good", "failed in test/ci.list: " + COMMANDS[3], source=os.path.join(tmp, "failed", "handed"))
    red("a command that ends with 0 and prints no check", "failed in test/ci.list: " + COMMANDS[3], source=run_parts(tmp, "silent", plant="silence"), result="failure")

    def silent(d):
        path = os.path.join(d, f"part-{first}", "ci-tests.json")
        write(path, json.dumps([{**t, "ok": 0} if t["cmd"] == COMMANDS[0] else t for t in json.loads(read(path))]))
    red("a part that calls a command without a check good", f"`{COMMANDS[0]}` is said to have passed, and no check of it did (part {first})", silent)
    r, report, _ = red("a part without a report", f"part {first} handed on no report", lambda d: shutil.rmtree(os.path.join(d, f"part-{first}")))
    check("a part without a report: its commands are in the table, as failed",
          len(report["ci"]["tests"]) == len(COMMANDS) and report["ci"]["tests"][0]["result"] == "fail", str(report["ci"]["tests"]))
    red("no part at all", "handed on no report", lambda d: [shutil.rmtree(os.path.join(d, f"part-{k}")) for k in range(1, parts.PARTS + 1)])

    def half_way(d):
        path = os.path.join(d, f"part-{first}", "ci-tests.json")
        tests = [t for t in json.loads(read(path)) if t["cmd"] != COMMANDS[0]]
        write(path, json.dumps(tests))
    red("a part cancelled half-way", f"`{COMMANDS[0]}` has no result (part {first} was to run it)", half_way, result="cancelled")
    red("a part that lost a result and ended green", f"`{COMMANDS[0]}` has no result", half_way)
    red("parts that ended with cancelled and say nothing", "ended with 'cancelled'", result="cancelled")
    red("parts that were skipped", "ended with 'skipped'", result="skipped")
    red("no word from the workflow on the parts", "ended with ''", result="")

    def twice(d):
        other = os.path.join(d, f"part-{first % parts.PARTS + 1}", "ci-tests.json")
        failed = {"cmd": COMMANDS[0], "result": "fail", "seconds": 1, "ok": 0, "fail": 1}
        write(other, json.dumps(json.loads(read(other)) + [failed]))
    r, report, _ = red("a command with two results", f"`{COMMANDS[0]}` ran 2 times", twice)
    check("a command with two results: the failed one is in the table", report["ci"]["tests"][0]["result"] == "fail")

    def stranger(d):
        path = os.path.join(d, "part-1", "ci-tests.json")
        write(path, json.dumps(json.loads(read(path)) + [{"cmd": "echo stranger", "result": "pass", "seconds": 1, "ok": 0, "fail": 0}]))
    red("a command that is not in the list", "ran `echo stranger`, which is not in the list", stranger)

    def left(d, name, text):
        write(os.path.join(d, f"part-{part_of[COMMANDS[0]]}", "ci", name), text)
    red("two parts with the same capture", "have the same capture in the showcase", lambda d: [
        left(d, "showcase/index.json", json.dumps({"captures": [{"id": "x", "file": "y.txt"}]})), left(d, "showcase/y.txt", "y\n")])
    red("two parts with another file under one name", "left another out/ci/times.md each", lambda d: left(d, "times.md", "other times\n"))

    # The showcase, in the regular two parts and with one index alone: every capture has a
    # name and a file that is there.
    login = part_of[COMMANDS[4]]

    def capture(d, entry, number=login, files=None):
        place = os.path.join(d, f"part-{number}", "ci", "showcase")
        write(os.path.join(place, "index.json"), json.dumps({"format": 2, "captures": entry if isinstance(entry, list) else [entry]}))
        for name, text in (files or {}).items():
            write(os.path.join(place, name), text)

    def alone(d, entry):
        shutil.rmtree(os.path.join(d, f"part-{login}", "ci", "showcase"))
        capture(d, entry, part_of[COMMANDS[1]])
    for name, entry, want in (
        ("without a name", {"file": "login.txt"}, "has no name"),
        ("with an empty name", {"id": "", "file": "login.txt"}, "has no name"),
        ("with a name of blanks", {"id": "  ", "file": "login.txt"}, "has no name"),
        ("that is no entry", "login", "has no name"),
        ("without a file", {"id": "login"}, "(login) has no file the report can take: null"),
        ("with a file of a name the site leaves out", {"id": "login", "file": "../login.txt"}, "(login) has no file the report can take"),
        ("whose file was not handed on", {"id": "login", "file": "gone.txt"}, "(login) has a file that was not handed on, or is empty: gone.txt"),
    ):
        _, _, top_ = red(f"one capture {name}", f"part {login}: capture 1 of its showcase {want}", lambda d, entry=entry: capture(d, entry))
        kept = json.loads(read(os.path.join(top_, "out/report/showcase/index.json")))["captures"]
        check(f"one capture {name}: it does not reach the report, the good one does", [c.get("id") if isinstance(c, dict) else c for c in kept] == ["x"], str(kept))
        red(f"an index alone, one capture {name}", f"part {part_of[COMMANDS[1]]}: capture 1 of its showcase {want}", lambda d, entry=entry: alone(d, entry))
    red("a capture whose file is empty", "is empty: login.txt", lambda d: capture(d, {"id": "login", "file": "login.txt"}, files={"login.txt": ""}))
    red("a picture that is none", "has a file that is no picture: login.png", lambda d: capture(d, {"id": "login", "file": "login.png"}, files={"login.png": "no\n"}))
    red("an index without captures", f"part {login} handed on a showcase whose index lists no captures", lambda d: capture(d, []))
    red("captures without an index", f"part {login} handed on a showcase whose index lists no captures",
        lambda d: os.remove(os.path.join(d, f"part-{login}", "ci", "showcase", "index.json")))
    red("a showcase test that passed and left nothing", "passed and its part handed on no captures",
        lambda d: shutil.rmtree(os.path.join(d, f"part-{part_of[COMMANDS[1]]}", "ci", "showcase")))

    def change(d, job, file, **values):
        """Sets these keys of a file a job handed on; None takes one away."""
        path = os.path.join(d, job, file)
        data = {k: v for k, v in {**json.loads(read(path)), **values}.items() if v is not None}
        write(path, json.dumps(data))

    # Something with the name of a file that is none, on its way (the reviewer's way to it:
    # unlink, then mkdir) and where a part leaves it.
    login_file, picture = f"part-{login}/ci/showcase/login.txt", f"part-{smoke}/report/01-desktop.png"
    planted = {"an empty directory": os.mkdir, "a directory with a file": lambda p: write(os.path.join(p, "inside"), "x\n"),
               "a link to a file": lambda p: os.symlink(os.path.join(ROOT, "README.md"), p),
               "a link to nothing": lambda p: os.symlink("gone", p), "a pipe": os.mkfifo}

    fresh = run_parts(tmp, "fresh")

    def instead(d, path, make):
        os.unlink(os.path.join(d, path))
        make(os.path.join(d, path))
    for what, make in planted.items():
        # What makes it red is asked of the two functions themselves too, not only of the join.
        _, _, top_ = red(f"{what} in the place of a capture", "(login) has a file that was not handed on, or is empty: login.txt",
                         lambda d: instead(d, login_file, make), source=fresh)
        kept = json.loads(read(os.path.join(top_, "out/report/showcase/index.json")))["captures"]
        check(f"{what} in the place of a capture: the report does not name it", [c["id"] for c in kept] == ["x"], str(kept))
        place = os.path.join(tmp, f"handed-{what} in the place of a capture", os.path.dirname(login_file))
        check(f"{what}: capture_problem refuses it", "was not handed on" in parts.capture_problem({"id": "login", "file": "login.txt"}, place))
        red(f"{what} in the place of a picture of the smoke test", "the graphical smoke test passed, and handed on no 01-desktop.png",
            lambda d: instead(d, picture, make), source=fresh)
        place = os.path.join(tmp, f"handed-{what} in the place of a picture of the smoke test", os.path.dirname(picture))
        check(f"{what}: smoke_report_problem refuses it", "handed on no 01-desktop.png" in parts.smoke_report_problem(place))
        check(f"{what} has no size and no checksum", (parts.size(os.path.join(place, "01-desktop.png")), parts.sha256(os.path.join(place, "01-desktop.png"))) == (None, None))
    red("a picture of the smoke test that is none", "handed on no 01-desktop.png", lambda d: write(os.path.join(d, picture), "text\n"))
    red("a directory in the place of any file a test left", "times.md (an empty directory)", lambda d: instead(d, f"part-{part_of[COMMANDS[5]]}/ci/times.md", os.mkdir))
    red("a job nobody planned", f"part-{parts.PARTS + 1} is of no job of the plan", lambda d: shutil.copytree(os.path.join(d, "part-1"), os.path.join(d, f"part-{parts.PARTS + 1}")))
    red("a part that does not say what it left behind", "part 2 could not hand on everything", lambda d: change(d, "part-2", "part.json", left_behind=None))
    test_left_behind(tmp, planted)
    test_linked_directories(tmp)
    test_pipes(tmp)

    # A directory on the way to the join that is a link to one somewhere else: whole and good,
    # and with one file more, which must not arrive.
    for what, place in (("the directory of a part", f"part-{smoke}"), ("the directory of the build", "build"), ("out/ci of a part", f"part-{login}/ci"),
                        ("the showcase of a part", f"part-{login}/ci/showcase"), ("the report of a part", f"part-{smoke}/report"),
                        ("the recording of a part", f"part-{smoke}/film")):
        def linked(d, place=place):
            outside = os.path.join(tmp, "outside", place.replace("/", "-"))
            shutil.copytree(os.path.join(d, place), outside)
            for inside in ("", "ci", "report", "film"):
                if not inside or os.path.isdir(os.path.join(outside, inside)):
                    write(os.path.join(outside, inside, "sentinel.txt"), SENTINEL)
            shutil.rmtree(os.path.join(d, place))
            os.symlink(outside, os.path.join(d, place))
        _, _, top_ = red(f"a link in the place of {what}", f"handed on, and no file: {place} (no regular file)", linked, source=fresh)
        check(f"a link in the place of {what}: nothing behind it arrives", not with_sentinel(top_), str(with_sentinel(top_)))
    os.symlink(fresh, os.path.join(tmp, "all-linked"))
    r, report, top_ = join(tmp, "all linked", os.path.join(tmp, "all-linked"))
    check("a link in the place of all that was handed on: red, and nothing of it is read", r.returncode == 1 and report["pass"] is False
          and "part 1 handed on no report" in r.stdout and not os.path.exists(os.path.join(top_, "out/ci/times.md")), r.stdout[-500:])

    # A pipe in the place of what a job says of itself: the join must not wait for it.
    for file, want in ((f"part-{first}/part.json", f"part {first} handed on no report"), (f"part-{first}/ci-tests.json", f"`{COMMANDS[0]}` has no result"),
                       (f"part-{first}/marks", f"part {first} handed on no times"), (f"part-{smoke}/report/run.json", "its report does not say so"),
                       (f"part-{login}/ci/showcase/index.json", "whose index lists no captures"), ("build/build.json", "did not say what it built"),
                       ("build/marks", "the job build handed on no times"), ("build/boot.log", "did not say how long the boot took")):
        r, _, _ = red(f"a pipe in the place of {file}", f"handed on, and no file: {file} (no regular file)", lambda d: instead(d, file, os.mkfifo), source=fresh)
        check(f"a pipe in the place of {file}: what it would say is missing", want in r.stdout, r.stdout[-500:] + r.stderr)

    # What else a job must say.
    red("a part that does not name its commands", "part 2 does not say that it was given the commands of the plan", lambda d: change(d, "part-2", "part.json", commands=None))
    red("a part that names no images", "part 2 did not test the images that were built", lambda d: change(d, "part-2", "part.json", images=None))
    red("a part without its times", "part 2 handed on no times", lambda d: os.remove(os.path.join(d, "part-2", "marks")))
    red("a part whose times stop", "part 2 handed on no times of its steps, or not all", lambda d: write(os.path.join(d, "part-2", "marks"), "1600 setup\n1610 work\n"))
    red("a build without its times", "the job build handed on no times", lambda d: os.remove(os.path.join(d, "build", "marks")))

    def nothing_built(d, images):
        for job in ["build"] + [f"part-{k}" for k in range(1, parts.PARTS + 1)]:
            change(d, job, "build.json" if job == "build" else "part.json", images=images)
    red("no images, and all agree", "did not say what it built", lambda d: nothing_built(d, None))
    red("an image that has no name, and all agree", "did not say what it built", lambda d: nothing_built(d, {"out/someos.efi": "0" * 64}))
    red("checksums that are none, and all agree", "did not say what it built",
        lambda d: nothing_built(d, {f: "none" for f in json.loads(read(os.path.join(d, "build", "build.json")))["images"]}))
    red("a build that does not say its sizes", "did not say how large they are", lambda d: change(d, "build", "build.json", sizes=None))
    red("a build without the time of the boot", "did not say how long the boot took", lambda d: os.remove(os.path.join(d, "build", "boot.log")))

    def without_count(d):
        path = os.path.join(d, f"part-{first}", "ci-tests.json")
        write(path, json.dumps([{k: v for k, v in t.items() if k != "seconds"} for t in json.loads(read(path))]))
    red("results without their seconds", f"part {first} handed on a result that is none", without_count)
    red("a smoke test that passed without a report", "the graphical smoke test passed, and its report does not say so",
        lambda d: shutil.rmtree(os.path.join(d, f"part-{smoke}", "report")))
    red("a smoke test that passed with a report that says nothing", "the graphical smoke test passed, and its report does not say so",
        lambda d: change(d, f"part-{smoke}", "report/run.json", **{"pass": None}))
    red("a smoke test that passed without its picture", "the graphical smoke test passed, and handed on no 01-desktop.png",
        lambda d: os.remove(os.path.join(d, f"part-{smoke}", "report", "01-desktop.png")))
    _, _, broken = join(tmp, "facts", handed)
    for name, text, want in (("nothing in it", "{}", "does not say whether"), ("half of it", '{"probl', "does not say whether")):
        write(os.path.join(broken, "out", "ci", "parts.json"), text)
        py("ci-collect.py", cwd=broken)
        report = json.loads(read(os.path.join(broken, "out", "report", "run.json")))
        check(f"the facts of the join with {name}: the report does not say pass", report["pass"] is False and want in report["reason"], str(report.get("reason")))
    r, report, _ = join(tmp, "stops", handed, stop=True)
    check("a join that stops half-way: red, and the report does not say pass", r.returncode != 0 and report["pass"] is False
          and "did not come to its end" in report["reason"], f"exit {r.returncode}, {report.get('reason')!r}")

    def other_images(d):
        path = os.path.join(d, "part-2", "part.json")
        part = json.loads(read(path))
        part["images"]["out/big/someos.iso"] = "0" * 64
        write(path, json.dumps(part))
    red("other images", "part 2 did not test the images that were built: out/big/someos.iso", other_images)
    red("a smoke test that failed", "the graphical smoke test ended with 'failure'", source=run_parts(tmp, "smoke", smoke="failure"), result="failure")
    red("a smoke test nobody ran", "smoke test", lambda d: shutil.rmtree(os.path.join(d, f"part-{smoke}")))
    red("a build that failed", "the job that builds the images ended with 'failure'",
        lambda d: [shutil.rmtree(os.path.join(d, f"part-{k}")) for k in range(1, parts.PARTS + 1)], build="failure", result="skipped")

    duplicate = os.path.join(tmp, "duplicate")
    make_repository(duplicate)
    write(os.path.join(duplicate, "test", "ci.d", "T2.list"), COMMANDS[0] + "\n")
    r = py("ci-parts.py", "plan", cwd=duplicate)
    check("a command listed twice: there is no plan, and both places are named",
          r.returncode == 2 and "T2.list:1" in r.stderr and "ci.list:2" in r.stderr, r.stderr)
    ran = os.path.join(top, "out", "report", "run.json")
    timed = json.loads(read(ran))
    for branch, want in (("task/T1", 45), ("main", 45 + parts.MORE_STARTS_SECONDS)):
        timed["ci"].update(branch=branch, steps_s=[["part 2: desktop smoke test", 40], ["part 2: recording of the film", 5]])
        write(ran, json.dumps(timed))
        r = py("ci-parts.py", "seconds", ran, cwd=top)
        check(f"the smoke test counts with the recording of the film, as long as on a branch (a run of {branch})", f"\n{want} {parts.SMOKE}\n" in r.stdout, r.stdout)
    check("new durations from a report: every command of the list, no other, the head kept",
          r.stdout.startswith("# head\n") and sorted(line.partition(" ")[2] for line in r.stdout.splitlines()[1:]) == sorted(COMMANDS + [parts.SMOKE]),
          r.stdout + r.stderr)


def test_left_behind(tmp, planted):
    """A part does not hand on what a link in out/ci or out/report points to, and says so."""
    for what, make in planted.items():
        top = os.path.join(tmp, "left", what)
        make_repository(top)
        write(os.path.join(top, "out", "ci", "part.json"), json.dumps({"part": 1, "commands": []}))
        write(os.path.join(top, "out", "ci", "showcase", "good.txt"), "good\n")
        write(os.path.join(top, "out", "report", "run.json"), "{}")
        for place in ("ci/showcase/odd.txt", "report/odd.png"):
            make(os.path.join(top, "out", place))
        r = py("ci-parts.py", "end", "1", cwd=top)
        dest = os.path.join(top, "out", "parts", "part-1")
        said = parts.load_json(os.path.join(dest, "part.json"), {}).get("left_behind") or []
        arrived = [os.path.join(b, n) for b, _, names in os.walk(dest) for n in names if n in ("odd.txt", "odd.png")]
        want = [] if what == "a directory with a file" else ["out/ci/showcase/odd.txt", "out/report/odd.png"]
        check(f"{what} that a test left: named, not handed on, and the files beside it are",
              r.returncode == 0 and [s.split(" (")[0] for s in said] == want and not arrived
              and os.path.isfile(os.path.join(dest, "ci", "showcase", "good.txt")), f"{said} {arrived} {r.stderr[-300:]}")


SENTINEL = "of another directory, not for the report\n"


def with_sentinel(top):
    """The files under a directory that have the SENTINEL; as an upload sees them, through links."""
    paths = [os.path.join(base, name) for base, _, names in os.walk(top, followlinks=True) for name in names]
    return [p for p in paths if os.path.isfile(p) and SENTINEL.encode() in open(p, "rb").read()]


def job_with(top):
    """A repository with what a part has at its end."""
    make_repository(top)
    write(os.path.join(top, "out", "ci", "part.json"), json.dumps({"part": 1, "commands": []}))
    write(os.path.join(top, "out", "ci", "showcase", "good.txt"), "good\n")
    write(os.path.join(top, "out", "report", "run.json"), "{}")
    write(os.path.join(top, "out", "film", "record.json"), json.dumps(RECORDED))
    write(os.path.join(top, "out", "film", "frames.bin"), FRAMES)


def test_linked_directories(tmp):
    """A link in the place of a directory: `end` reads, copies, writes and removes nothing
    behind it, before anything is uploaded."""
    # Where the link is, and whether the part hands on the rest (what the join then says is
    # wrong with it, or why there is no film) or nothing.
    for place, rest in (("out", False), ("out/ci", False), ("out/parts", False), ("out/parts/part-1", False),
                        ("out/ci/showcase", True), ("out/report", True), ("out/film", True)):
        top, outside = (os.path.join(tmp, "linked", place, d) for d in ("job", "outside"))
        job_with(top)
        place_ = os.path.join(top, place)
        if os.path.isdir(place_):
            shutil.move(place_, outside)
        os.makedirs(outside, exist_ok=True)
        os.makedirs(os.path.dirname(place_), exist_ok=True)
        write(os.path.join(outside, "sentinel.txt"), SENTINEL)
        os.symlink(outside, place_)
        before = {os.path.join(b, n): parts.sha256(os.path.join(b, n)) for b, _, names in os.walk(outside) for n in names}
        r = py("ci-parts.py", "end", "1", cwd=top)
        check(f"a link in the place of {place}: nothing behind it changes",
              before == {os.path.join(b, n): parts.sha256(os.path.join(b, n)) for b, _, names in os.walk(outside) for n in names})
        dest = os.path.join(top, "out", "parts", "part-1")
        if not rest:
            check(f"a link in the place of {place}: the part hands on nothing, and says why", r.returncode == 1 and f"{place} is not a directory" in r.stdout
                  and (place in ("out", "out/parts", "out/parts/part-1") or not os.path.lexists(dest)), f"exit {r.returncode} {r.stdout}{r.stderr[-300:]}")
            continue
        check(f"a link in the place of {place}: nothing behind it is handed on, the rest is",
              r.returncode == 0 and not with_sentinel(dest) and os.path.isfile(os.path.join(dest, "part.json"))
              and not os.path.exists(os.path.join(dest, "film", "frames.bin")) == (place == "out/film"), f"exit {r.returncode} {with_sentinel(dest)} {r.stderr[-300:]}")
        said = parts.load_json(os.path.join(dest, "part.json"), {}).get("left_behind")
        if place == "out/film":
            reason = parts.load_json(os.path.join(dest, "film", "record.json"), {}).get("error") or ""
            check(f"a link in the place of {place}: the reason is handed on", "not two regular files in a directory" in reason, reason)
        else:
            check(f"a link in the place of {place}: it is named", said == [f"{place} (no regular file)"], str(said))
    top = os.path.join(tmp, "linked", "other")
    job_with(top)
    write(os.path.join(top, "out", "parts", "part-2", "part.json"), "{}")
    r = py("ci-parts.py", "end", "1", cwd=top)
    check("something in out/parts that is not from this job: the part hands on nothing, and says why",
          r.returncode == 1 and "out/parts/part-2 is not from this job" in r.stdout, r.stdout + r.stderr[-300:])


def test_pipes(tmp):
    """A pipe in the place of a file `end` reads: it does not wait for it."""
    for file, rc in (("out/ci/part.json", 1), ("out/ci/ci-tests.json", 0), ("out/film/record.json", 0), ("out/film/frames.bin", 0), ("temp/ci-marks", 0)):
        top = os.path.join(tmp, "pipes", file.replace("/", "-"))
        job_with(top)
        write(os.path.join(top, file), "")
        os.unlink(os.path.join(top, file))
        os.mkfifo(os.path.join(top, file))
        r = py("ci-parts.py", "end", "1", cwd=top, RUNNER_TEMP=os.path.join(top, "temp"))
        dest = os.path.join(top, "out", "parts", "part-1")
        arrived = file.partition("/")[2].replace("ci/", "").replace("ci-marks", "marks")
        got = parts.load_json(os.path.join(dest, arrived), {}) if arrived == "film/record.json" else None
        check(f"a pipe in the place of {file}: the part comes to its end without it", r.returncode == rc
              and (not os.path.lexists(os.path.join(dest, arrived)) or got is not None and set(got) == {"error"}), f"exit {r.returncode} {r.stderr[-300:]}")


def test_recordings(tmp):
    """What a part hands on of the film: the pictures only of a recording that is whole."""
    def without(key):
        return {k: v for k, v in RECORDED.items() if k != key}

    def handed_on(name, record, frames=FRAMES):
        top = os.path.join(tmp, "recording", name)
        make_repository(top)
        write(os.path.join(top, "out", "ci", "part.json"), json.dumps({"part": 1, "commands": []}))
        if frames == "link":
            write(os.path.join(top, "elsewhere"), FRAMES)
            os.makedirs(os.path.join(top, "out", "film"))
            os.symlink(os.path.join(top, "elsewhere"), os.path.join(top, "out", "film", "frames.bin"))
        elif callable(frames):
            os.makedirs(os.path.join(top, "out", "film"))
            frames(os.path.join(top, "out", "film", "frames.bin"))
        elif frames is not None:
            write(os.path.join(top, "out", "film", "frames.bin"), frames)
        if record is not None:
            write(os.path.join(top, "out", "film", "record.json"), record if isinstance(record, str) else json.dumps(record))
        r = py("ci-parts.py", "end", "1", cwd=top)
        place = os.path.join(top, "out", "parts", "part-1", "film")
        files = sorted(os.listdir(place)) if os.path.isdir(place) else []
        return r.returncode, files, parts.load_json(os.path.join(place, "record.json"), {})
    check("a whole recording is handed on, pictures and all", handed_on("whole", RECORDED) == (0, ["frames.bin", "record.json"], RECORDED))
    first, second = RECORDED["frames"]
    for name, record, frames, want in (
        ("an empty record", {}, FRAMES, "is not whole: no width"),
        ("no record", None, FRAMES, "the screen was not recorded"),
        ("half a record", json.dumps(RECORDED)[:90], FRAMES, "the screen was not recorded"),
        ("a record that is a list", [RECORDED], FRAMES, "the screen was not recorded"),
        ("a directory in the place of the pictures", RECORDED, os.mkdir, "the recording is not whole"),
        ("a link in the place of the pictures", RECORDED, "link", "it is not two regular files"),
        ("an error without words", {**RECORDED, "error": ""}, FRAMES, "the recorder gave no reason"),
        *((f"a record without its {key}", without(key), FRAMES, "is not whole: no ") for key in RECORDED),
        ("a record without pictures", {**RECORDED, "frames": []}, FRAMES, "is not whole: no pictures"),
        ("one picture more than the record has", {**RECORDED, "frames": [first]}, FRAMES, "its 1 pictures are"),
        ("one picture less than the record has", RECORDED, SHOTS[0], "its 2 pictures are"),
        ("a picture cut off", RECORDED, FRAMES[:-1], "its 2 pictures are"),
        ("no pictures at all", RECORDED, None, "and there are none"),
        ("a gap between the pictures", {**RECORDED, "frames": [first, [1.2, second[1] + 1, second[2] - 1, 2, 1]]}, FRAMES, "what it says of picture 2"),
        ("a picture of another size", {**RECORDED, "frames": [first, [*second[:3], 1, 1]]}, FRAMES, "picture of the recording"),
        ("other bytes than a picture", RECORDED, SHOTS[0] + bytes(len(SHOTS[1])), "is damaged"),
        ("the first parts only", {**RECORDED, "steps": RECORDED["steps"][:-1]}, FRAMES, "not the parts of the film in their order (login-again)"),
        ("a part without its second", {**RECORDED, "steps": [{**RECORDED["steps"][0], "at": None}, *RECORDED["steps"][1:]]}, FRAMES, "what it says of part 1"),
    ):
        rc, files, got = handed_on(name, record, frames)
        check(f"{name}: no picture leaves the part, only the reason", rc == 0 and files == ["record.json"] and set(got) == {"error"} and want in got["error"], f"{files} {got}")
    check("a part that recorded nothing hands on nothing of it", handed_on("none", None, None) == (0, [], {}))


def parts_plan(top):
    os.chdir(top)
    try:
        return parts.plan()
    finally:
        os.chdir(ROOT)


# --- 4. the images --------------------------------------------------------------------------


def test_images(tmp):
    here, there = os.path.join(tmp, "packed"), os.path.join(tmp, "unpacked")
    os.makedirs(there)
    write(os.path.join(here, "out", "rootfs", "etc", "shadow"), "secret\n", 0o600)
    write(os.path.join(here, "out", "rootfs", "bin", "tool"), "#!/bin/sh\n", 0o4711)
    os.symlink("tool", os.path.join(here, "out", "rootfs", "bin", "link"))
    os.makedirs(os.path.join(here, "out", "rootfs", "tmp"))
    os.chmod(os.path.join(here, "out", "rootfs", "tmp"), 0o1777)
    os.utime(os.path.join(here, "out", "rootfs", "etc", "shadow"), ns=(10**18, 10**18 + 123456789))
    os.utime(os.path.join(here, "out", "rootfs", "etc"), ns=(10**18, 10**18))
    write(os.path.join(here, "out", "test", "serial.log"), "a console\n")
    archive = os.path.join(tmp, "images.tar")
    r = py("ci-images.py", "pack", archive, cwd=here)
    checksum = r.stdout.strip().split("\n")[-1]
    check("the images are packed, and the last line is the checksum of the archive",
          r.returncode == 0 and checksum == parts.sha256(archive), r.stdout + r.stderr)
    r = py("ci-images.py", "unpack", archive, "0" * 64, cwd=there)
    check("an archive with another checksum is refused, and nothing is unpacked", r.returncode == 1 and not os.listdir(there), r.stderr)
    r = py("ci-images.py", "unpack", archive, "", cwd=there)
    check("so is one nobody gave a checksum for", r.returncode == 1 and not os.listdir(there), r.stderr)
    r = py("ci-images.py", "unpack", archive, checksum, cwd=there)
    s = os.lstat(os.path.join(there, "out", "rootfs", "etc", "shadow"))
    check("modes, times and links arrive as they were packed",
          r.returncode == 0 and s.st_mode & 0o7777 == 0o600 and s.st_mtime_ns == 10**18 + 123456789
          and os.lstat(os.path.join(there, "out", "rootfs", "bin", "tool")).st_mode & 0o7777 == 0o4711
          and os.lstat(os.path.join(there, "out", "rootfs", "tmp")).st_mode & 0o7777 == 0o1777
          and os.lstat(os.path.join(there, "out", "rootfs", "etc")).st_mtime_ns == 10**18
          and os.readlink(os.path.join(there, "out", "rootfs", "bin", "link")) == "tool", r.stdout + r.stderr)
    check("the console log of the job that packed is not in it", not os.path.exists(os.path.join(there, "out", "test")))
    r = py("ci-images.py", "unpack", archive, checksum, cwd=there)
    check("an out/ that is not empty is refused", r.returncode == 1 and "not empty" in r.stderr, r.stderr)

    # An archive that is what it says and holds other things than its list: made by hand.
    bad, target = os.path.join(tmp, "bad"), os.path.join(tmp, "bad-target")
    os.makedirs(target)
    subprocess.run(["mkdir", bad], check=True)
    subprocess.run(["tar", "-xpf", archive], cwd=bad, check=True)
    os.chmod(os.path.join(bad, "out", "rootfs", "etc", "shadow"), 0o644)
    os.remove(os.path.join(bad, "out", "rootfs", "bin", "link"))
    write(os.path.join(bad, "out", "extra"), "")
    subprocess.run(["tar", "--format=posix", "-cf", archive, "out"], cwd=bad, check=True)
    r = py("ci-images.py", "unpack", archive, parts.sha256(archive), cwd=target)
    check("a changed mode, a missing link and a file too many are each named",
          r.returncode == 1 and "shadow: mode 0o644, wanted 0o600" in r.stderr and "bin/link: missing" in r.stderr
          and "out/extra: not in the list" in r.stderr, r.stderr)


# --- 5. the builds --------------------------------------------------------------------------

BUILD_SH = """#!/bin/sh
# A stand-in for build.sh: writes what a build of $VARIANT leaves.
[ "$1" = check ] && exit 0
VARIANT=${VARIANT:-small}
[ "$VARIANT" = small ] && d=out || d=out/$VARIANT
mkdir -p "$d/rootfs" out/.cache/apk
for x in efi iso cdx.json; do echo "$VARIANT $x" > "$d/someos.$x"; done
echo package > "out/.cache/apk/$VARIANT.apk"
[ "$VARIANT" = big ] && [ -e plant-outside ] && echo changed > out/someos.efi
[ "$VARIANT" = big ] && [ -e plant-failure ] && exit 3
exit 0
"""


def test_builds(tmp):
    def repository(name, *planted):
        top = os.path.join(tmp, name)
        write(os.path.join(top, "recipe.conf"), 'PRODUCT_ID=someos\nVARIANTS="small big"\nVARIANT=small\n')
        write(os.path.join(top, ".gitignore"), "out/\n")
        write(os.path.join(top, "build.sh"), BUILD_SH, 0o755)
        os.makedirs(os.path.join(top, "test"))
        shutil.copy(os.path.join(HERE, "build-variants.sh"), os.path.join(top, "test"))
        for plant in planted:
            write(os.path.join(top, plant), "")
        commit(top, "init", "-q")
        commit(top, "add", "-A")
        commit(top, "commit", "-q", "-m", "one")
        return top, run("test/build-variants.sh", cwd=top, RUNNER_TEMP="", TMPDIR=tmp)

    def commit(top, *args):
        subprocess.run(["git", "-c", "user.name=test", "-c", "user.email=test@example.com", "-c", "core.hooksPath=/dev/null", *args], cwd=top, check=True)

    def asked(top, variant="big"):
        return run("test/build-variants.sh", "--check", variant, cwd=top)

    top, r = repository("builds")
    check("every variant is built and in its place, with its packages",
          r.returncode == 0 and read(os.path.join(top, "out/someos.efi")) == "small efi\n"
          and read(os.path.join(top, "out/big/someos.iso")) == "big iso\n"
          and sorted(os.listdir(os.path.join(top, "out/.cache/apk"))) == ["big.apk", "small.apk"], r.stdout + r.stderr)
    check("--check confirms each of them", asked(top).returncode == 0 and asked(top, "small").returncode == 0, asked(top).stdout)
    r = asked(top, "nosuch")
    check("--check has no word for a variant that was not built", r.returncode == 1, r.stdout)
    r = run("test/build-variants.sh", cwd=top)
    check("a build over an earlier one is refused: it would not be from scratch", r.returncode == 1 and "from scratch" in r.stderr, r.stderr)
    commit(top, "commit", "-q", "--allow-empty", "-m", "two")
    r = asked(top)
    check("--check refuses the builds of another commit", r.returncode == 1 and "is not of the commit" in r.stdout, r.stdout)
    commit(top, "reset", "-q", "--soft", "HEAD~1")
    write(os.path.join(top, "out/big/someos.iso"), "another\n")
    r = asked(top)
    check("--check refuses an output that is not the one built", r.returncode == 1 and "someos.iso is not the file that was built" in r.stdout, r.stdout)
    os.remove(os.path.join(top, "out/builds.txt"))
    check("--check refuses when there is no record", asked(top).returncode == 1)
    top, r = repository("build-fails", "plant-failure")
    check("a build that fails is an error, named", r.returncode == 1 and "big: ./build.sh all failed" in r.stderr and asked(top).returncode == 1, r.stderr)
    top, r = repository("build-outside", "plant-outside")
    check("a build that changes something outside its directory is an error, named",
          r.returncode == 1 and "big: its build changed something outside out/big/" in r.stderr and "alone 'no'" in asked(top).stdout, r.stderr)
    check("and what it changed there is not taken over", read(os.path.join(top, "out/someos.efi")) == "small efi\n")


def main():
    with tempfile.TemporaryDirectory() as tmp:
        tmp = os.path.realpath(tmp)
        test_split()
        test_run(tmp)
        test_images(tmp)
        test_builds(tmp)
    print("ci-parts-test.py: " + ("all checks passed" if not fails else f"{fails} check(s) FAILED"))
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
