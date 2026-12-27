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
there and must not count on what another test of the list leaves: it may run elsewhere. What
a test leaves for the report goes to out/ci: it arrives there in the last job, whichever part
it was made in.

What a part hands on, out/parts/part-<n>/: part.json (its plan, the checksums of the images
in out/ after its tests, how the smoke test ended), marks (the times of its steps), and what
it has of ci-tests.json, ci/ (whatever its tests left in out/ci, the showcase for one),
report/ and film/ (the smoke test's pictures and the recording of its installed disk; of a
recording that failed, was cut off or is not whole only the reason, never a picture: nobody
has looked at those for a secret). Never anything of out/test: a console log can show what is not for the
report (test/ci-collect.py). The job `build` hands on build.json (the checksums and sizes of
the images), marks and boot.log.

What join requires, each a problem that makes it exit 1 and the report of the run say
"pass": false with the reason, whatever the parts said of themselves:
  - the job `build` and the jobs of the parts ended with `success` ($BUILD_RESULT and
    $PARTS_RESULT, which the workflow sets: a part that was cancelled or timed out does not);
  - every part handed on its report, with the commands the plan gives it and its times, and
    the job `build` the images of the recipe, their sizes and the time of the boot;
  - every command of the list has exactly one result in all the parts together, and no
    part has a result for anything else; a command without one is in the table as failed;
  - no command failed;
  - the smoke test ran in exactly one part, and passed, and its report says so and is there
    with its pictures;
  - every part tested the images the job `build` built, byte for byte;
  - no two parts left something different under one name in out/ci;
  - everything they left there and in the report of the smoke test is a regular file: a
    directory in the place of one, or a link, does not arrive;
  - every capture of the showcase, whose captures come from more than one test, has a name no
    other has and a file that is there, and test/showcase.sh left some if it passed.
Whatever a job does not say counts as wrong, never as good. That there is no film is not one of them (F80): the report then says why.
It writes, for test/ci-collect.py and test/ci-film.py, what one job running everything
would have left: out/ci/ci-tests.json and .md in the order of the list, what the tests left in
out/ci, out/ci/boot.log, out/report, out/film; and out/ci/parts.json, what only the parts
know (the steps and the time of the run, the sizes of the images, the problems).
"""
import hashlib
import importlib.util
import json
import os
import re
import shutil
import stat
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("ci_list", os.path.join(HERE, "ci-list.py"))
ci_list = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ci_list)

# How many jobs run the tests at the same time (T10.18: less than 25 minutes from the start of
# the first job to the end of the last test). The tests are about 82 minutes of one runner
# (2026-12-27), the build 9 to 13 and what a part needs before its first test 1 to 2 and a
# half. On a slow day (tests 15 % slower) eight parts take about 27 minutes, nine 26, ten 25;
# ten took 21 in run 52137985131. No number of parts gets below 15 to 20: the build, and then
# the longest test. Not more than ten: twenty jobs run at once for the whole repository, so that the parts
# of two runs still do not wait for each other, and five branches are often in CI at the same
# time; and each part costs more than a minute of its own.
PARTS = 10
LIST = os.path.join("test", "ci.list")
SECONDS = os.path.join("test", "ci-seconds")
SMOKE = "test/smoke-desktop.sh"
# The steps of the workflow that run in the part of SMOKE and nowhere else, as they are called
# in the marks; its seconds in test/ci-seconds are those of all of them. A run on main starts
# the recorded machine less often than one on a branch (FILM_MORE_STARTS in vm.yml), by about
# this many seconds; planned is the longer one.
SMOKE_STEPS = ("desktop smoke test", "recording of the film")
MORE_STARTS_SECONDS = 80
# The test that makes the showcase. Another may add a capture to it (test/greetd.sh).
SHOWCASE = "test/showcase.sh"
# The files of captures and the pictures that site/add_run.py takes; it leaves out any other
# without a word.
CAPTURE_FILE = re.compile(r"[0-9a-z][0-9a-z-]*\.(txt|ansi)")
PICTURE_FILE = re.compile(r"[0-9a-z][0-9a-z-]*\.png")
PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"
# What a test counts as that no run has timed yet: about what one with an installed disk
# takes. Too much rather than too little: a part that ends early costs nothing.
DEFAULT_SECONDS = 100
CI = os.path.join("out", "ci")
OUT = os.path.join("out", "parts")
FILM = os.path.join("out", "film")
# What is in out/ci of a part and is not from a test: join writes its own.
# (The showcase is joined capture by capture: join_showcase.)
OWN = ("part.json", "part.list", "ci-tests.json", "ci-tests.md", "parts.json", "boot.log")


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


def is_count(value, least=0):
    return isinstance(value, int) and not isinstance(value, bool) and value >= least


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


def image_files():
    """Every UKI and ISO that ./build.sh puts in out/."""
    keys = recipe_keys()
    return [os.path.join("out" if variant == keys["VARIANT"] else os.path.join("out", variant), keys["PRODUCT_ID"] + end)
            for variant in keys["VARIANTS"].split() for end in (".efi", ".iso")]


def image_checksums():
    """{file: SHA-256, or None if it is not there} of the image_files."""
    return {path: sha256(path) for path in image_files()}


def recipe_keys():
    """The keys of recipe.conf this script needs."""
    with open("recipe.conf", encoding="utf-8") as f:
        text = f.read()
    keys = {}
    for key in ("PRODUCT_ID", "VARIANT", "VARIANTS"):
        found = re.search(rf'^{key}="?([^"\n#]*)"?', text, re.M)
        keys[key] = found.group(1).strip() if found else ""
    return keys


def plain(path):
    """Whether this is a regular file. Not a directory, which exists and has a size too; and
    not a symbolic link: no job makes one, an artifact has the file it points to in its place
    (one that is not for the report, for all we know), and site/add_run.py leaves it out."""
    try:
        return stat.S_ISREG(os.lstat(path).st_mode)
    except OSError:
        return False


def not_plain(top):
    """What is under a directory (or is there in its place) and will not arrive: a line each
    for everything but regular files and the directories that have some."""
    if not os.path.lexists(top) or plain(top):
        return []
    if os.path.islink(top) or not os.path.isdir(top):
        return [f"{top} (no regular file)"]
    names = sorted(os.listdir(top))
    return [line for name in names for line in not_plain(os.path.join(top, name))] if names else [f"{top} (an empty directory)"]


def sha256(path):
    """The checksum of a regular file, or None if there is no such file."""
    if not plain(path):
        return None
    digest = hashlib.sha256()
    try:
        with open(path, "rb") as f:
            for piece in iter(lambda: f.read(1 << 20), b""):
                digest.update(piece)
    except OSError:
        return None
    return digest.hexdigest()


def size(path):
    """The size of a regular file with something in it, else None."""
    return os.lstat(path).st_size or None if plain(path) else None


def end(name, marks):
    """Collects what this job hands on; whatever is missing is not there, and join says so."""
    dest = os.path.join(OUT, name if name == "build" else f"part-{name}")
    shutil.rmtree(dest, ignore_errors=True)
    os.makedirs(dest)
    # The end of the last step: the time from here on is the collecting.
    now = int(time.time())
    if marks and plain(marks):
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
        part["left_behind"] = not_plain(CI) + not_plain(os.path.join("out", "report"))
        write_json(os.path.join(dest, "part.json"), part)
        copied = [
            *copy(os.path.join(CI, "ci-tests.json"), os.path.join(dest, "ci-tests.json")),
            *(src for name in sorted(os.listdir(CI)) if name not in OWN
              for src in copy(os.path.join(CI, name), os.path.join(dest, "ci", name))),
            *copy(os.path.join("out", "report"), os.path.join(dest, "report")),
            *film(os.path.join(dest, "film")),
        ]
    print(f"ci-parts: {dest}: {', '.join(['its own facts', *copied])}")
    return 0


def film(dest):
    """Copies the recording of the installed system if it is whole: the pictures as the record
    has them (test/ci-film.py) and every part of the film, which is what test/film_record.py
    has at its end, after it looked for the secrets. Else a record with the reason only."""
    if not os.path.isdir(FILM):
        return []
    try:
        missing = missing_steps(ci_film().Recording(FILM).steps)
        reason = f"the recording is not whole: it is not the parts of the film in their order ({missing})" if missing else ""
    except Exception as e:  # whatever it is, no picture leaves this machine
        reason = str(e) if type(e).__name__ == "FilmError" else f"the recording cannot be checked: {type(e).__name__}"
    if not reason and not all(plain(os.path.join(FILM, name)) for name in ("record.json", "frames.bin")):
        reason = "the recording is not whole: it is not two regular files"
    if reason:
        write_json(os.path.join(dest, "record.json"), {"error": reason})
        print(f"ci-parts: no picture of the recording is handed on: {reason}")
        return ["why there is no recording"]
    return [src for name in ("record.json", "frames.bin") for src in copy(os.path.join(FILM, name), os.path.join(dest, name))]


def ci_film():
    """test/ci-film.py; here and not above, so that nothing but the film needs it."""
    spec = importlib.util.spec_from_file_location("ci_film", os.path.join(HERE, "ci-film.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def missing_steps(steps):
    """What the parts of a recording lack of those of test/film_record.py, "" if nothing."""
    sys.path.insert(0, HERE)
    import film_record

    wanted, got = [step for step, _ in film_record.STEPS], [step["id"] for step in steps]
    return "" if got == wanted else ", ".join(s for s in wanted if s not in got) or f"{len(got)} of {len(wanted)}"


def copy(src, dest):
    """Copies a file, or the regular files of a directory (not_plain names the rest), if it is
    there; returns [src] then, else []."""
    if os.path.isdir(src) and not os.path.islink(src):
        shutil.rmtree(dest, ignore_errors=True)
        shutil.copytree(src, dest, ignore=lambda base, names: [
            n for n in names if not plain(p := os.path.join(base, n)) and (os.path.islink(p) or not os.path.isdir(p))])
    elif plain(src):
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
    """The results of one part."""
    tests = load_json(os.path.join(part_dir, "ci-tests.json"), [])
    good = []
    for t in tests if isinstance(tests, list) else [None]:
        if (not isinstance(t, dict) or not isinstance(t.get("cmd"), str) or t.get("result") not in ("pass", "fail")
                or not all(is_count(t.get(k)) for k in ("seconds", "ok", "fail"))):
            problems.append(f"{name} handed on a result that is none: {json.dumps(t)[:200]}")
            continue
        good.append(t)
    return good


def join_left(places, problems):
    """out/ci from what the tests of each part left there: places is [(part number, directory),
    ...], the part of the showcase first."""
    came_from = {}
    for number, place in places:
        for base, _, files in os.walk(place):
            for name in sorted(files):
                path = os.path.join(base, name)
                rel = os.path.relpath(path, place)
                dest = os.path.join(CI, rel)
                if rel == os.path.join("showcase", "index.json"):
                    continue
                if rel not in came_from:
                    came_from[rel] = number
                    if not copy(path, dest):
                        problems.append(f"part {number} handed on out/ci/{rel}, which is no file")
                elif not plain(path) or sha256(dest) != sha256(path):
                    problems.append(f"part {came_from[rel]} and part {number} left another out/ci/{rel} each")


def join_showcase(places, problems):
    """out/ci/showcase/index.json from those of the parts, with the captures that are whole.
    Returns the parts that have any."""
    joined, seen = None, {}
    for number, place in places:
        directory = os.path.join(place, "showcase")
        if not os.path.isdir(directory):
            continue
        index = load_json(os.path.join(directory, "index.json"))
        captures = index.get("captures") if isinstance(index, dict) else None
        if not isinstance(captures, list) or not captures:
            problems.append(f"part {number} handed on a showcase whose index lists no captures")
            continue
        joined = joined or {**index, "captures": []}
        for place_in_index, cap in enumerate(captures, 1):
            why = capture_problem(cap, directory)
            if why:
                problems.append(f"part {number}: capture {place_in_index} of its showcase {why}")
            elif cap["id"] in seen:
                problems.append(f"part {seen[cap['id']]} and part {number} have the same capture in the showcase: {cap['id']}")
            else:
                seen[cap["id"]] = number
                joined["captures"].append(cap)
    if seen:
        write_json(os.path.join(CI, "showcase", "index.json"), joined)
    return set(seen.values())


def capture_problem(cap, directory):
    """What is wrong with one entry of an index of the showcase, "" if nothing."""
    if not isinstance(cap, dict) or not isinstance(cap.get("id"), str) or not cap["id"].strip():
        return "has no name"
    if not isinstance(cap.get("file"), str) or not CAPTURE_FILE.fullmatch(cap["file"]):
        return f"({cap['id']}) has no file the report can take: {json.dumps(cap.get('file'))[:80]}"
    if not size(os.path.join(directory, cap["file"])):
        return f"({cap['id']}) has a file that was not handed on, or is empty: {cap['file']}"
    return ""


def build_problems(build, build_dir):
    """What the job `build`, which ended well, did not say."""
    build = build if isinstance(build, dict) else {}
    images, sizes = build.get("images"), build.get("sizes")
    who, problems = "the job that builds the images", []
    if (not isinstance(images, dict) or not images or sorted(images) != sorted(image_files())
            or not all(isinstance(v, str) and re.fullmatch(r"[0-9a-f]{64}", v) for v in images.values())):
        problems.append(f"{who} did not say what it built")
    if not isinstance(sizes, dict) or not all(is_count(sizes.get(k), 1) for k in ("uki", "iso", "initrd")):
        problems.append(f"{who} did not say how large they are")
    try:
        with open(os.path.join(build_dir, "boot.log"), encoding="utf-8", errors="replace") as f:
            booted = re.search(r"OS-READY after [0-9.]+s", f.read())
    except OSError:
        booted = None
    if not booted:
        problems.append(f"{who} did not say how long the boot took")
    return problems


def times_problem(marks):
    """The times of a job begin with its first step, and end with "end"."""
    good = len(marks) > 1 and marks[-1][1] == "end" and all(a[0] <= b[0] for a, b in zip(marks, marks[1:]))
    return "" if good else "handed on no times of its steps, or not all"


def smoke_report_problem(report):
    """What is wrong with the report of a smoke test that passed, "" if nothing."""
    run = load_json(os.path.join(report, "run.json"))
    if not isinstance(run, dict) or run.get("pass") is not True:
        return "passed, and its report does not say so"
    images = run.get("images")
    if not isinstance(images, dict) or not images:
        return "passed, and its report has no picture"
    missing = [name for name in sorted(images) if not PICTURE_FILE.fullmatch(name) or not is_png(os.path.join(report, name))]
    return f"passed, and handed on no {', '.join(missing)}" if missing else ""


def is_png(path):
    if not plain(path):
        return False
    with open(path, "rb") as f:
        return f.read(len(PNG_SIGNATURE)) == PNG_SIGNATURE


def join(directory):
    # If this script does not come to its end, the report of the run must not look good.
    shutil.rmtree(CI, ignore_errors=True)
    os.makedirs(CI)
    write_json(os.path.join(CI, "parts.json"), {"problems": ["the joining of the parts did not come to its end"]})
    problems = []
    cmds = listed_commands()
    planned = split(cmds + [SMOKE], known_seconds(), PARTS)
    jobs = {"build": os.environ.get("BUILD_RESULT", ""), "part": os.environ.get("PARTS_RESULT", "")}
    build_dir = os.path.join(directory, "build")
    build = load_json(os.path.join(build_dir, "build.json"))
    built = build.get("images") if isinstance(build, dict) and isinstance(build.get("images"), dict) else {}
    if jobs["build"] != "success":
        problems.append(f"the job that builds the images ended with '{jobs['build']}'")
    else:
        problems += build_problems(build, build_dir)

    jobs_of_the_plan = ["build", *(f"part-{k}" for k in range(1, PARTS + 1))]
    if os.path.isdir(directory):
        problems += [f"{name} is of no job of the plan" for name in sorted(os.listdir(directory)) if name not in jobs_of_the_plan]
    for name in jobs_of_the_plan:
        problems += [f"handed on, and no file: {os.path.relpath(line, directory)}" for line in not_plain(os.path.join(directory, name))]

    # Everything the parts have, whoever was to run it.
    found = {}  # command -> [(part number, result)]
    smoke = []
    left = []  # (0 for the part of the showcase, part number, directory)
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
        if part.get("part") != number or part.get("commands") != planned[number - 1]:
            problems.append(f"{name} does not say that it was given the commands of the plan")
        for result in results_of(part_dir, name, problems):
            found.setdefault(result["cmd"], []).append((number, result))
        if part.get("left_behind") != []:
            problems.append(f"{name} could not hand on everything its tests left: {json.dumps(part.get('left_behind'))[:300]}")
        images = part.get("images") if isinstance(part.get("images"), dict) else {}
        if images != built or not images:
            other = sorted(p for p in {**built, **images} if built.get(p) != images.get(p))
            problems.append(f"{name} did not test the images that were built: {', '.join(other) or 'it names none'}")
        if SMOKE in (part.get("commands") or []) or part.get("smoke") in ("success", "failure"):
            smoke.append((number, part.get("smoke"), part_dir))
        left.append((0 if SHOWCASE in (part.get("commands") or []) else 1, number, os.path.join(part_dir, "ci")))

    # Each command of the list once, in the order of the list.
    results = []
    if present or jobs["build"] == "success":
        if len(smoke) != 1:
            problems.append(f"the graphical smoke test ran in {len(smoke)} parts, not in one")
        elif smoke[0][1] != "success":
            problems.append(f"the graphical smoke test ended with '{smoke[0][1]}' (part {smoke[0][0]})")
        elif why := smoke_report_problem(os.path.join(smoke[0][2], "report")):
            problems.append(f"the graphical smoke test {why} (part {smoke[0][0]})")
        for cmd in cmds:
            runs = found.pop(cmd, [])
            if not runs:
                number = next(k for k, part in enumerate(planned, 1) if cmd in part)
                problems.append(f"`{cmd}` has no result (part {number} was to run it)")
                results.append(no_result(cmd))
                continue
            if len(runs) > 1:
                problems.append(f"`{cmd}` ran {len(runs)} times (in part {', '.join(str(r[0]) for r in runs)})")
            # Of several, a failed one: it must not hide behind another that passed.
            results.append(next((r for r in runs if r[1]["result"] != "pass"), runs[0])[1])
        for cmd, runs in found.items():
            problems.append(f"part {', '.join(str(r[0]) for r in runs)} ran `{cmd}`, which is not in the list")
    # What one job would have left; the problems of it count too.
    places = [(number, place) for _, number, place in sorted(left)]
    join_left(places, problems)
    shown = join_showcase(places, problems)
    if any(r["cmd"] == SHOWCASE and r["result"] == "pass" for r in results) and not shown & {n for first, n, _ in left if first == 0}:
        problems.append(f"`{SHOWCASE}` passed and its part handed on no captures")
    times = [("build", read_marks(os.path.join(build_dir, "marks")))]
    times += [(f"part {k}", read_marks(os.path.join(directory, f"part-{k}", "marks"))) for k in range(1, PARTS + 1)]
    reported = {"build"} if jobs["build"] == "success" else set()
    reported |= {f"part {number}" for number, _ in places}
    problems += [f"{'the job ' if job == 'build' else ''}{job} {times_problem(marks)}" for job, marks in times if job in reported and times_problem(marks)]
    failed = [r["cmd"] for r in results if r["result"] != "pass"]
    # Last: a part that ended red says why above, if it could.
    if jobs["build"] == "success" and jobs["part"] != "success" and not problems and not failed:
        problems.append(f"the jobs of the parts ended with '{jobs['part']}', and no part says why")

    if results:
        write_json(os.path.join(CI, "ci-tests.json"), results)
        md = ci_list.table(results)
        with open(os.path.join(CI, "ci-tests.md"), "w", encoding="utf-8") as f:
            f.write(md)
    copy(os.path.join(build_dir, "boot.log"), os.path.join(CI, "boot.log"))
    for _, _, part_dir in smoke[:1]:
        copy(os.path.join(part_dir, "report"), os.path.join("out", "report"))
        copy(os.path.join(part_dir, "film"), FILM)

    steps = [[f"{job}: {marks[i][1]}", marks[i + 1][0] - marks[i][0]] for job, marks in times for i in range(len(marks) - 1)]
    begun = [marks[0][0] for _, marks in times if marks]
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
    # Last: until here the file says that the join did not come to its end.
    write_json(os.path.join(CI, "parts.json"), {
        "start": min(begun) if begun else None,
        "steps": steps,
        "sizes": build.get("sizes") if isinstance(build, dict) else None,
        "problems": problems,
    })
    return 1 if failed or problems else 0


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
    ci = run.get("ci") or {}
    steps = {name.rpartition(": ")[2]: seconds for name, seconds in ci.get("steps_s") or []}
    if SMOKE_STEPS[0] in steps:
        known[SMOKE] = sum(steps.get(name, 0) for name in SMOKE_STEPS) + (MORE_STARTS_SECONDS if ci.get("branch") == "main" else 0)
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
