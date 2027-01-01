"""What the scripts of the gh-pages report site (site/add_run.py, site/check.py) and the tests
that make its captures share: how a run is read, and what makes a drawn view an empty frame.
The pages themselves are made by the crate site/pages. Pure python3 stdlib.

A run is the run.json of runs/<id>/. Its fields, all optional but "id" (an older run, or
one whose job died early, simply lacks some - every reader returns None for a missing
value and the pages show a dash):
  commit, date, pass, reason, workflow_run_url      who/when/what happened
  steps, timings_s, guest_uptime_s, images          the desktop smoke test (qemu.py desktopboot)
  images: {<name>.png: {bytes,                      its screenshots (null: not taken)
           caption    what the picture shows
           view}}     the view file, when the picture is a view that `vw run` draws in a
                      terminal window in sway
  smoke_format        2 from the day the smoke test shows views in sway and says so; a run
                      without it is an older run
  view_window         the size of that terminal window, in characters ("98x25")
  ci: {branch, event, job_seconds, boot_s,          recorded by test/ci-collect.py
       sizes: {uki, iso, initrd}, steps_s: [[name, s]..],
       tests: [{cmd, result, seconds, ok, fail}]}
       job_seconds is the time from the start of the first job to the collecting of the
       report: until T10.18 all of it was one job, since then several at the same time,
       whose name stands before each step
and next to it runs/<id>/showcase/index.json, the captures of test/showcase.sh:
  format              2 from the day the captures of `vw run` are taken with their data and
                      say so; a manifest without it is an older run
  captures: [{id, title, command, kind ("screen", "text" or "picture": a PNG), file, exit_status,
              note    a sentence on what is shown
              keys    the keys pressed after the command, in order (terminal screens)
              shows   of a drawn view (`vw run`): "data" (its sources have delivered) or
                      "empty" (it is shown without data on purpose)}]
"""
import html
import json
import os
import re


def load_runs(site_root):
    """Returns the run.json of every runs/<id>/ under site_root, newest first."""
    runs_dir = os.path.join(site_root, "runs")
    runs = []
    if os.path.isdir(runs_dir):
        for entry in sorted(os.listdir(runs_dir)):
            run_json = os.path.join(runs_dir, entry, "run.json")
            if os.path.isfile(run_json):
                with open(run_json, encoding="utf-8") as f:
                    data = json.load(f)
                if not isinstance(data, dict):
                    data = {}
                data.setdefault("id", entry)
                runs.append(data)
    runs.sort(key=sort_key, reverse=True)
    return runs


def sort_key(run):
    # Run ids are GitHub Actions run ids: monotonically increasing integers. Anything that
    # does not parse as one (a hand-made fixture, say) sorts before every real run instead
    # of raising, so a bad id cannot crash the build.
    try:
        return int(run.get("id", 0))
    except (TypeError, ValueError):
        return 0


def load_showcase(site_root, run):
    """The captures of runs/<id>/showcase/index.json, each with its "text" read from its
    file; [] when the run has none. A capture whose file is missing or unreadable is kept
    with an empty text, so that site/check.py reports it instead of it silently vanishing."""
    base = os.path.join(site_root, "runs", str(run.get("id")), "showcase")
    try:
        with open(os.path.join(base, "index.json"), encoding="utf-8") as f:
            index = json.load(f)
        captures = index.get("captures") or []
    except (OSError, ValueError, AttributeError):
        return []
    out = []
    for cap in captures:
        if not isinstance(cap, dict) or not cap.get("id"):
            continue
        cap = dict(cap)
        name = os.path.basename(str(cap.get("file", "")))
        try:
            with open(os.path.join(base, name), encoding="utf-8", errors="replace") as f:
                cap["text"] = f.read()
        except OSError:
            cap["text"] = ""
        cap["vw_mode"] = index.get("vw_mode")
        out.append(cap)
    return out


def esc(value):
    return html.escape(str(value))


# --- values of a run -------------------------------------------------------------------------


def dig(run, *keys):
    """The value under the keys, or None when the run did not record it."""
    cur = run
    for key in keys:
        if not isinstance(cur, dict):
            return None
        cur = cur.get(key)
    return cur


def shot_info(value):
    """What run.json says of one screenshot: a dict (older runs: only its size)."""
    return value if isinstance(value, dict) else {}


def view_shots(run):
    """The screenshots of a run that are views drawn in sway: [(name, info)], in order."""
    images = run.get("images") if isinstance(run.get("images"), dict) else {}
    return [(name, images[name]) for name in sorted(images) if images[name] and shot_info(images[name]).get("view")]


def shot_id(name):
    """The id of a screenshot's figure on a page."""
    return "shot-" + re.sub(r"\.png$", "", str(name))


# --- a drawn view (`vw run`): is it an empty frame? ----------------------------------------

# The heading of a table, list, chart or log: `█ label [what it holds] ────` when the
# widget has the focus, `─ ... ────` when it does not. Runs before F98 have `==` and `--`.
_VIEW_HEADING_RE = re.compile(r"^(?:(?:==|--) (.*?) ?[=-]*|[█─] (.*?) ─+)$")
_VIEW_ROWS_RE = re.compile(r"(?:^| )(\d+)(?:/\d+)? rows(?: |$)")
# A row of buttons: `[ X ]`, and the one with the focus `█ X `, or `>[ X ]<` before F98.
_VIEW_BUTTONS_RE = re.compile(r"^(?:(?: *>?\[ [^\]]+ \]<?)+| +(?:\[ [^\]]+ \] +)*█ [^\[]+(?:\[ [^\]]+ \] *)*) *$")
_VIEW_RULE_RE = re.compile(r"^[├└]─+[┤┘]$")


def view_lines(text):
    """The lines of a screen of `vw run` without the frame around the view: the title, what
    the view shows (its headings start in the first column), the keys. A screen without a
    frame (a small one, or one of a run before F98) comes back as it is."""
    lines = [line.rstrip() for line in strip_ansi(text).split("\n")]
    if not lines[0].startswith("┌ "):
        return lines
    out = []
    for line in lines:
        if _VIEW_RULE_RE.match(line):
            continue
        for left, right in (("│ ", "│"), ("├─", "┤"), ("┌", "┐")):
            if line.startswith(left) and line.endswith(right):
                line = line[len(left) : -len(right)].rstrip()
                break
        out.append(line)
    return out


def view_frame_problems(text):
    """Why a terminal screen of `vw run` is an empty frame rather than a view with its data;
    [] when it is not one. text is the capture, with or without its escape sequences. The
    renderer says itself when a source has not delivered: `no data yet` beside the title,
    `loading` at the end of a widget's heading or as `[loading]` after a line of text,
    `0 rows` in the heading of a table or list. Besides that, a view with data has at least
    one line between its title and its keys that is neither a heading nor a row
    of buttons."""
    lines = view_lines(text)
    while lines and not lines[-1]:
        lines.pop()
    problems = []
    if any("no data yet" in line for line in lines):
        problems.append('it says "no data yet"')
    rows = 0
    for line in lines[1:-1]:
        if not line.strip():
            continue
        heading = _VIEW_HEADING_RE.match(line)
        if heading:
            what = heading.group(1) or heading.group(2) or ""
            if what == "loading" or what.endswith(" loading"):
                problems.append(f'a widget is still loading ("{what}")')
            count = _VIEW_ROWS_RE.search(what)
            if count and int(count.group(1)) == 0:
                problems.append(f'a table or list has no rows ("{what}")')
            continue
        if "[loading]" in line:
            problems.append(f'a line of text is still loading ("{line.strip()}")')
        if _VIEW_BUTTONS_RE.match(line):
            continue
        rows += 1
    if not rows:
        problems.append("no line of data between the title bar and the status bar")
    return problems


# --- terminal captures ---------------------------------------------------------------------

_ESC_RE = re.compile(r"\x1b\[([0-9;?]*)[ -/]*([@-~])|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b[@-_]|[\x00-\x08\x0b-\x1f\x7f]")


def strip_ansi(text):
    return _ESC_RE.sub("", text.replace("\r", ""))
