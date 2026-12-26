#!/usr/bin/env python3
"""Splits the tests of a CI run into parts that run at the same time, and joins what the
parts report into the one report of the run (T10.18).

Usage: test/ci-parts.py plan             who runs what, as a table
       test/ci-parts.py begin <part>     in a part: writes out/ci/part.list, its commands
       test/ci-parts.py end <part|build> in a part, or in the job that built the images:
                                         collects what it hands on in out/parts/<name>/
       test/ci-parts.py join <dir>       in the last job: <dir>/<name>/ of all of them
       test/ci-parts.py seconds <file>   a new test/ci-seconds from the results of a run

Run from the repository root. The workflow is .github/workflows/vm.yml: the job `build`
builds the images, PARTS jobs `part` run the tests on them, the job `test` joins.

What is split: every line of test/ci.list and test/ci.d/*.list (as test/ci-list.py reads
them) and the graphical smoke test, SMOKE, which is no line of the list but takes the time
of one. Nobody assigns a test to a part. test/ci-seconds has how long each took in an
earlier run; a command it does not have, a new test, counts as DEFAULT_SECONDS. The longest
goes first, each to the part that has the least to do so far. The same commit gives the
same split in every job. The numbers only decide how even the parts are, never what runs:
an old or a wrong one makes one part longer than another and nothing else. Within a part
the commands keep the order of the list. A test finds in out/ what the job `build` left
there and must not count on what another test of the list leaves: it may run elsewhere.

What a part hands on, out/parts/part-<n>/: part.json (its plan, the checksums of the images
in out/ after its tests, how the smoke test ended), marks (the times of its steps), and
those of ci-tests.json, casts/, showcase/ and report/ it made. Never anything of out/test:
a console log can show what is not for the report (test/ci-collect.py). The job `build`
hands on build.json (the checksums and sizes of the images), marks and boot.log.

What join requires, each a problem that makes it exit 1 and the report of the run say
"pass": false with the reason, whatever the parts said of themselves:
  - the job `build` and the jobs of the parts ended with `success` ($BUILD_RESULT and
    $PARTS_RESULT, which the workflow sets: a part that was cancelled or timed out does not);
  - every part handed on its report;
  - every command of the list has exactly one result in all the parts together, and no
    part has a result for anything else; a command without one is in the table as failed;
  - no command failed;
  - the smoke test ran in exactly one part, and passed;
  - every part tested the images the job `build` built, byte for byte.
It writes, for test/ci-collect.py and test/ci-film.py, what one job running everything
would have left: out/ci/ci-tests.json and .md in the order of the list, out/ci/ci-tests-casts,
out/ci/showcase, out/ci/boot.log, out/report; and out/ci/parts.json, what only the parts
know (the steps and the time of the run, the sizes of the images, the problems).
"""
import hashlib
import importlib.util
import json
import os
import re
import shutil
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("ci_list", os.path.join(HERE, "ci-list.py"))
ci_list = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ci_list)

# How many jobs run the tests at the same time. Five: the tests are about 42 minutes of one
# runner (2026-12-26), so five parts take about nine each after the ten of the build, and
# the run stays under 25 minutes until there is a good third more to test. Not more: about
# twenty jobs run at once for the whole repository, and four to six branches are in CI at
# the same time; and each part costs a minute of its own to start.
PARTS = 5
LIST = os.path.join("test", "ci.list")
SECONDS = os.path.join("test", "ci-seconds")
SMOKE = "test/smoke-desktop.sh"
# What a test counts as that no run has timed yet: about what one with an installed disk
# takes. Too much rather than too little: a part that ends early costs nothing.
DEFAULT_SECONDS = 100
CI = os.path.join("out", "ci")
OUT = os.path.join("out", "parts")


def load_json(path, default=None):
    try:
        with open(path, encoding="utf-8") as f:
            return json.load(f)
    except (OSError, ValueError):
        return default


def write_json(path, value):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        json.dump(value, f, indent=2)
        f.write("\n")


# --- the split ------------------------------------------------------------------------------


def known_seconds(path=SECONDS):
    """{command: seconds} of test/ci-seconds: "<seconds> <command>" lines, comments."""
    known = {}
    for number, line in ci_list.commands(path):
        seconds, _, cmd = line.partition(" ")
        if not seconds.isdigit() or not cmd.strip():
            raise ci_list.ListError(f"{path}:{number}: not `<seconds> <command>`: {line}")
        known[cmd.strip()] = int(seconds)
    return known


def listed_commands():
    """The commands of the list, in order. The smoke test must not be one of them."""
    cmds = [cmd for _, _, cmd in ci_list.entries(LIST)]
    if SMOKE in cmds:
        raise ci_list.ListError(f"{SMOKE} is a step of its own (test/ci-parts.py): it does not belong in the list")
    return cmds


def split(cmds, known, parts):
    """[[command, ...], ...]: the commands in <parts> parts, the longest first, each to the
    part with the least to do; each part in the order of <cmds>."""
    cost = [known.get(cmd, DEFAULT_SECONDS) for cmd in cmds]
    load = [0] * parts
    chosen = [[] for _ in range(parts)]
    for i in sorted(range(len(cmds)), key=lambda i: (-cost[i], i)):
        # Also the number of its commands, so that those of no time at all are spread too.
        k = min(range(parts), key=lambda k: (load[k], len(chosen[k]), k))
        load[k] += cost[i]
        chosen[k].append(i)
    return [[cmds[i] for i in sorted(part)] for part in chosen]


def plan():
    return split(listed_commands() + [SMOKE], known_seconds(), PARTS)


def show_plan():
    known = known_seconds()
    for number, cmds in enumerate(plan(), 1):
        print(f"part {number}: {len(cmds)} command(s), about {sum(known.get(c, DEFAULT_SECONDS) for c in cmds)} s")
        for cmd in cmds:
            print(f"  {known[cmd]:>4} s  {cmd}" if cmd in known else f"  {DEFAULT_SECONDS:>4} s  {cmd}  (new: not timed yet)")
    set_output("parts", json.dumps(list(range(1, PARTS + 1))))
    return 0


def set_output(name, value):
    if os.environ.get("GITHUB_OUTPUT"):
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as f:
            f.write(f"{name}={value}\n")


def begin(number):
    cmds = plan()[number - 1]
    write_json(os.path.join(CI, "part.json"), {"part": number, "of": PARTS, "commands": cmds})
    with open(os.path.join(CI, "part.list"), "w", encoding="utf-8") as f:
        f.write(f"# Part {number} of {PARTS} of test/ci.list and its drop-ins, written by test/ci-parts.py.\n")
        f.writelines(cmd + "\n" for cmd in cmds if cmd != SMOKE)
    set_output("smoke", "true" if SMOKE in cmds else "false")
    print(f"part {number} of {PARTS}:")
    for cmd in cmds:
        print(f"  {cmd}")
    return 0


# --- what a job hands on --------------------------------------------------------------------


def image_checksums():
    """{file: SHA-256} of every UKI and ISO that ./build.sh puts in out/."""
    images = {}
    keys = recipe_keys()
    for variant in keys["VARIANTS"].split():
        directory = "out" if variant == keys["VARIANT"] else os.path.join("out", variant)
        for name in (keys["PRODUCT_ID"] + ".efi", keys["PRODUCT_ID"] + ".iso"):
            path = os.path.join(directory, name)
            images[path] = sha256(path)
    return images


def recipe_keys():
    """The keys of recipe.conf this script needs."""
    with open("recipe.conf", encoding="utf-8") as f:
        text = f.read()
    keys = {}
    for key in ("PRODUCT_ID", "VARIANT", "VARIANTS"):
        found = re.search(rf'^{key}="?([^"\n#]*)"?', text, re.M)
        keys[key] = found.group(1).strip() if found else ""
    return keys


def sha256(path):
    """The checksum of a file, or None if there is no such file."""
    digest = hashlib.sha256()
    try:
        with open(path, "rb") as f:
            for piece in iter(lambda: f.read(1 << 20), b""):
                digest.update(piece)
    except OSError:
        return None
    return digest.hexdigest()


def size(path):
    try:
        return os.path.getsize(path) or None
    except OSError:
        return None


def end(name, marks):
    """Collects what this job hands on; whatever is missing is not there, and join says so."""
    dest = os.path.join(OUT, name if name == "build" else f"part-{name}")
    shutil.rmtree(dest, ignore_errors=True)
    os.makedirs(dest)
    # The end of the last step: the time from here on is the collecting.
    now = int(time.time())
    if marks and os.path.isfile(marks):
        shutil.copyfile(marks, os.path.join(dest, "marks"))
        with open(os.path.join(dest, "marks"), "a", encoding="utf-8") as f:
            f.write(f"{now} end\n")
    if name == "build":
        product = recipe_keys()["PRODUCT_ID"]
        sizes = {"uki": size(f"out/{product}.efi"), "iso": size(f"out/{product}.iso"), "initrd": size("out/initrd.img")}
        write_json(os.path.join(dest, "build.json"), {"images": image_checksums(), "sizes": sizes})
        copied = copy(os.path.join(CI, "boot.log"), os.path.join(dest, "boot.log"))
    else:
        part = load_json(os.path.join(CI, "part.json"))
        if part is None:
            print(f"ci-parts: part {name} never got its commands: nothing to hand on", file=sys.stderr)
            return 1
        part["images"] = image_checksums()
        part["smoke"] = os.environ.get("SMOKE_OUTCOME") or None
        write_json(os.path.join(dest, "part.json"), part)
        copied = [
            *copy(os.path.join(CI, "ci-tests.json"), os.path.join(dest, "ci-tests.json")),
            *copy(os.path.join(CI, "ci-tests-casts"), os.path.join(dest, "casts")),
            *copy(os.path.join(CI, "showcase"), os.path.join(dest, "showcase")),
            *copy(os.path.join("out", "report"), os.path.join(dest, "report")),
        ]
    print(f"ci-parts: {dest}: {', '.join(['its own facts', *copied])}")
    return 0


def copy(src, dest):
    """Copies a file or a directory if it is there; returns [src] then, else []."""
    if os.path.isdir(src):
        shutil.rmtree(dest, ignore_errors=True)
        shutil.copytree(src, dest)
    elif os.path.isfile(src):
        os.makedirs(os.path.dirname(dest), exist_ok=True)
        shutil.copyfile(src, dest)
    else:
        return []
    return [src]


# --- the joining ----------------------------------------------------------------------------


def read_marks(path):
    """[(epoch, step), ...]; the last one is "end"."""
    marks = []
    try:
        with open(path, encoding="utf-8") as f:
            for line in f:
                epoch, _, name = line.strip().partition(" ")
                if epoch.isdigit() and name:
                    marks.append((int(epoch), name))
    except OSError:
        pass
    return marks


def no_result(cmd):
    return {"cmd": cmd, "result": "fail", "seconds": 0, "ok": 0, "fail": 0}


def results_of(part_dir, name, problems):
    """[(result, recording or None), ...] of one part."""
    tests = load_json(os.path.join(part_dir, "ci-tests.json"), [])
    casts = load_json(os.path.join(part_dir, "casts", "index.json"), {})
    casts = casts.get("casts") if isinstance(casts, dict) else None
    by_cmd = {c.get("cmd"): c for c in casts or [] if isinstance(c, dict)}
    good = []
    for t in tests if isinstance(tests, list) else [None]:
        if not isinstance(t, dict) or not isinstance(t.get("cmd"), str) or t.get("result") not in ("pass", "fail"):
            problems.append(f"{name} handed on a result that is none: {json.dumps(t)[:200]}")
            continue
        good.append((t, by_cmd.get(t["cmd"])))
    return good


def join(directory):
    problems = []
    cmds = listed_commands()
    planned = split(cmds + [SMOKE], known_seconds(), PARTS)
    jobs = {"build": os.environ.get("BUILD_RESULT", ""), "part": os.environ.get("PARTS_RESULT", "")}
    build_dir = os.path.join(directory, "build")
    build = load_json(os.path.join(build_dir, "build.json"))
    built = build.get("images") if isinstance(build, dict) and isinstance(build.get("images"), dict) else {}
    if jobs["build"] != "success":
        problems.append(f"the job that builds the images ended with '{jobs['build']}'")
    elif not built or not all(built.values()):
        problems.append("the job that builds the images did not say what it built")

    # Everything the parts have, whoever was to run it.
    found = {}  # command -> [(part number, result, recording, directory of the recordings)]
    smoke = []
    showcases = []
    present = 0
    for number in range(1, PARTS + 1):
        name = f"part {number}"
        part_dir = os.path.join(directory, f"part-{number}")
        part = load_json(os.path.join(part_dir, "part.json"))
        if not isinstance(part, dict):
            if jobs["build"] == "success":
                problems.append(f"{name} handed on no report")
            continue
        present += 1
        for result, cast in results_of(part_dir, name, problems):
            found.setdefault(result["cmd"], []).append((number, result, cast, os.path.join(part_dir, "casts")))
        if part.get("images") != built:
            other = sorted(p for p in {**built, **(part.get("images") or {})} if built.get(p) != (part.get("images") or {}).get(p))
            problems.append(f"{name} did not test the images that were built: {', '.join(other)}")
        if SMOKE in (part.get("commands") or []) or part.get("smoke") in ("success", "failure"):
            smoke.append((number, part.get("smoke"), os.path.join(part_dir, "report")))
        if os.path.isfile(os.path.join(part_dir, "showcase", "index.json")):
            showcases.append(os.path.join(part_dir, "showcase"))

    # Each command of the list once, in the order of the list.
    results, recordings = [], []
    if present or jobs["build"] == "success":
        for cmd in cmds:
            runs = found.pop(cmd, [])
            if not runs:
                number = next(k for k, part in enumerate(planned, 1) if cmd in part)
                problems.append(f"`{cmd}` has no result (part {number} was to run it)")
                results.append(no_result(cmd))
                recordings.append((None, None))
                continue
            if len(runs) > 1:
                problems.append(f"`{cmd}` ran {len(runs)} times (in part {', '.join(str(r[0]) for r in runs)})")
            # Of several, a failed one: it must not hide behind another that passed.
            _, result, cast, casts_dir = next((r for r in runs if r[1]["result"] != "pass"), runs[0])
            results.append(result)
            recordings.append((cast, casts_dir))
        for cmd, runs in found.items():
            problems.append(f"part {', '.join(str(r[0]) for r in runs)} ran `{cmd}`, which is not in the list")
        if len(smoke) != 1:
            problems.append(f"the graphical smoke test ran in {len(smoke)} parts, not in one")
        elif smoke[0][1] != "success":
            problems.append(f"the graphical smoke test ended with '{smoke[0][1]}' (part {smoke[0][0]})")
        if len(showcases) > 1:
            problems.append(f"{len(showcases)} parts have a showcase")
    failed = [r["cmd"] for r in results if r["result"] != "pass"]
    # Last: a part that ended red says why above, if it could.
    if jobs["build"] == "success" and jobs["part"] != "success" and not problems and not failed:
        problems.append(f"the jobs of the parts ended with '{jobs['part']}', and no part says why")

    # What one job would have left.
    shutil.rmtree(CI, ignore_errors=True)
    os.makedirs(CI)
    if results:
        write_json(os.path.join(CI, "ci-tests.json"), results)
        md = ci_list.table(results)
        with open(os.path.join(CI, "ci-tests.md"), "w", encoding="utf-8") as f:
            f.write(md)
        join_recordings(results, recordings)
    copy(os.path.join(build_dir, "boot.log"), os.path.join(CI, "boot.log"))
    for showcase in showcases[:1]:
        copy(showcase, os.path.join(CI, "showcase"))
    for _, _, report in smoke[:1]:
        copy(report, os.path.join("out", "report"))

    times = [("build", read_marks(os.path.join(build_dir, "marks")))]
    times += [(f"part {k}", read_marks(os.path.join(directory, f"part-{k}", "marks"))) for k in range(1, PARTS + 1)]
    steps = [[f"{job}: {marks[i][1]}", marks[i + 1][0] - marks[i][0]] for job, marks in times for i in range(len(marks) - 1)]
    begun = [marks[0][0] for _, marks in times if marks]
    write_json(os.path.join(CI, "parts.json"), {
        "start": min(begun) if begun else None,
        "steps": steps,
        "sizes": build.get("sizes") if isinstance(build, dict) else None,
        "problems": problems,
    })

    lines = ["### Tests of this run, all parts", ""]
    if results:
        lines += [md]
    lines += ["| job | commands | seconds planned | seconds from its first step to its last |", "|---|---|---|---|"]
    known = known_seconds()
    for number, (job, marks) in enumerate(times):
        took = marks[-1][0] - marks[0][0] if marks else None
        part = planned[number - 1] if number else []
        lines.append(f"| {job} | {len(part) or '-'} | {sum(known.get(c, DEFAULT_SECONDS) for c in part) or '-'} | {'none reported' if took is None else took} |")
    if begun:
        last = max(marks[-1][0] for _, marks in times if marks)
        lines += ["", f"From the first step of the first job to the end of the last test: {(last - min(begun)) / 60:.1f} minutes."]
    lines += [""] + [f"- PROBLEM: {p}" for p in problems]
    text = "\n".join(lines) + "\n"
    print(text)
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as f:
            f.write(text + "\n")
    print(f"ci-parts: {len(cmds)} command(s) in the list, {len(results) - len(failed)} passed, {len(problems)} problem(s)")
    for cmd in failed:
        print(f"ci-parts: FAILED: {cmd}")
    for problem in problems:
        print(f"::error::{problem}")
    return 1 if failed or problems else 0


def join_recordings(results, recordings):
    """out/ci/ci-tests-casts from those of the parts, numbered in the order of the list. The
    bound test/ci-list.py keeps for the recordings of one run holds for them together."""
    if not any(cast for cast, _ in recordings):
        return
    casts_dir = os.path.join(CI, "ci-tests-casts")
    os.makedirs(casts_dir)
    index = []
    total = 0
    for number, (result, (cast, source)) in enumerate(zip(results, recordings), 1):
        cast = dict(cast) if cast else {
            "cmd": result["cmd"], "file": None, "bytes": 0, "events": 0, "seconds": 0.0, "cut": False,
            "missing": "no part of the run handed one on", "real_seconds": result["seconds"]}
        if cast.get("file"):
            path = os.path.join(source, os.path.basename(str(cast["file"])))
            if not size(path):
                cast.update(file=None, missing="the part of the run it was made in did not hand it on")
            elif total + size(path) > ci_list.RUN_MAX_BYTES:
                cast.update(file=None, missing=f"the recordings of the run reached their bound of {ci_list.RUN_MAX_BYTES} bytes")
            else:
                total += size(path)
                cast["file"] = f"{number:02d}.cast"
                shutil.copyfile(path, os.path.join(casts_dir, cast["file"]))
        index.append(cast)
    write_json(os.path.join(casts_dir, "index.json"), {
        "format": 1, "width": ci_list.TERM_COLS, "height": ci_list.TERM_ROWS, "idle_limit": ci_list.IDLE_LIMIT, "casts": index})


# --- test/ci-seconds ------------------------------------------------------------------------


def new_seconds(path):
    """Prints a new test/ci-seconds: the head of the present one, then the seconds of <path>,
    the ci-tests.json or run.json of a run (the published page of a run links its run.json),
    for every command of the list. What <path> does not have keeps the number it had."""
    data = load_json(path)
    run = data if isinstance(data, dict) else {}
    tests = data if isinstance(data, list) else (run.get("ci") or {}).get("tests")
    if not isinstance(tests, list):
        print(f"ci-parts: {path} has no results of tests", file=sys.stderr)
        return 1
    known = known_seconds()
    known.update({t["cmd"]: t["seconds"] for t in tests if t.get("result") == "pass"})
    for name, seconds in (run.get("ci") or {}).get("steps_s") or []:
        if name.endswith(": desktop smoke test") or name == "desktop smoke test":
            known[SMOKE] = seconds
    with open(SECONDS, encoding="utf-8") as f:
        for line in f:
            if not line.startswith("#"):
                break
            print(line, end="")
    for cmd in sorted((c for c in listed_commands() + [SMOKE] if c in known), key=lambda c: (-known[c], c)):
        print(f"{known[cmd]} {cmd}")
    return 0


def main():
    args = sys.argv[1:]
    try:
        if args == ["plan"]:
            return show_plan()
        if len(args) == 2 and args[0] == "begin" and args[1].isdigit() and 1 <= int(args[1]) <= PARTS:
            return begin(int(args[1]))
        if len(args) == 2 and args[0] == "end" and (args[1] == "build" or args[1].isdigit()):
            return end(args[1], os.path.join(os.environ["RUNNER_TEMP"], "ci-marks") if os.environ.get("RUNNER_TEMP") else "")
        if len(args) == 2 and args[0] == "join":
            return join(args[1])
        if len(args) == 2 and args[0] == "seconds":
            return new_seconds(args[1])
    except (ci_list.ListError, OSError) as e:
        for line in str(e).split("\n"):
            print(f"ci-parts: error: {line}", file=sys.stderr)
        return 2
    print(__doc__.split("\n\n")[1], file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main())
