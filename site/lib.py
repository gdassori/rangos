"""Shared helpers for the gh-pages report site generator (site/build.py, site/check.py).

Pure python3 stdlib: no network, no CDN, no remote fonts or scripts - the generated pages
must render the same with the network off, since they describe a project that cares about
exactly that kind of independence.

A run is the run.json of runs/<id>/. Its fields, all optional but "id" (an older run, or
one whose job died early, simply lacks some - every reader here returns None for a missing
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

# site/build.py keeps at most this many runs; adding a newer one past this count deletes
# the oldest run directory. Documented here and in README.md.
MAX_RUNS = 50

NUM = ' class="num"'
DASH = '<span class="na" title="not recorded by this run">&ndash;</span>'

# Colours: text and surfaces are plain neutrals; every text/background pair below is at
# least 4.5:1 in its own scheme. The chart line is one blue per scheme (#257de0 on white,
# #338ced on #191919: both above 3:1 against their surface). A terminal capture keeps a
# dark terminal in both schemes: it is a picture of a screen, not page text.
PAGE_CSS = """
:root { color-scheme: light dark;
  --bg: #ffffff; --fg: #191919; --muted: #5c5c5c; --line: #d9d9d9; --soft: #f3f3f3;
  --link: #0a55ad; --pass: #0f6b2b; --fail: #b3201d; --series: #257de0; --grid: #e4e4e4; }
@media (prefers-color-scheme: dark) { :root {
  --bg: #191919; --fg: #efefef; --muted: #ababab; --line: #3d3d3d; --soft: #262626;
  --link: #8ab8f5; --pass: #5fd07c; --fail: #ff8a85; --series: #338ced; --grid: #333333; } }
* { box-sizing: border-box; }
body { font-family: system-ui, -apple-system, "Segoe UI", Helvetica, Arial, sans-serif; margin: 0;
  color: var(--fg); background: var(--bg); line-height: 1.45; }
header, main, footer { max-width: 68rem; margin: 0 auto; padding: 1rem; }
header { border-bottom: 1px solid var(--line); display: flex; flex-wrap: wrap; gap: 0.5rem 1.5rem;
  align-items: baseline; }
header h1 { font-size: 1.25rem; margin: 0; }
nav { display: flex; gap: 1rem; }
h1, h2, h3 { font-weight: 600; line-height: 1.25; }
h2 { font-size: 1.3rem; margin: 2rem 0 0.5rem; }
h3 { font-size: 1.05rem; margin: 1.25rem 0 0.4rem; }
a { color: var(--link); }
.scroll { overflow-x: auto; margin: 0.5rem 0 1rem; }
table { border-collapse: collapse; font-size: 0.92rem; }
td, th { padding: 0.35rem 0.55rem; border-bottom: 1px solid var(--line); text-align: left;
  vertical-align: top; }
th { font-weight: 600; color: var(--muted); white-space: nowrap; }
td.num, th.num { text-align: right; font-variant-numeric: tabular-nums; white-space: nowrap; }
td.nowrap { white-space: nowrap; }
.pass { color: var(--pass); font-weight: 600; }
.fail { color: var(--fail); font-weight: 600; }
.na, .muted { color: var(--muted); }
.facts { display: grid; grid-template-columns: repeat(auto-fit, minmax(9rem, 1fr)); gap: 0.5rem;
  margin: 1rem 0; padding: 0; }
.facts div { background: var(--soft); border-radius: 6px; padding: 0.6rem 0.75rem; }
.facts dt { font-size: 0.8rem; color: var(--muted); }
.facts dd { margin: 0; font-size: 1.15rem; font-weight: 600; font-variant-numeric: tabular-nums; }
.shots { display: grid; grid-template-columns: repeat(auto-fit, minmax(15rem, 1fr)); gap: 0.75rem;
  margin: 0.75rem 0; }
.shots img { width: 100%; height: auto; border: 1px solid var(--line); border-radius: 4px;
  display: block; }
.shots figure { margin: 0; }
.shots figcaption { font-size: 0.85rem; color: var(--muted); margin-top: 0.3rem; }
.shots.views { grid-template-columns: 1fr; gap: 1.25rem; }
.shots.views figcaption { font-size: 0.92rem; color: var(--fg); margin: 0 0 0.35rem; }
code { background: var(--soft); padding: 0.1rem 0.3rem; border-radius: 3px; font-size: 0.9em;
  font-family: ui-monospace, "SF Mono", Menlo, Consolas, "Liberation Mono", monospace; }
figure.cap { margin: 1rem 0 1.5rem; }
figure.cap img { max-width: 100%; height: auto; border-radius: 4px; }
figure.cap figcaption { margin-bottom: 0.35rem; }
figure.cap figcaption code { display: inline-block; margin-top: 0.2rem; }
pre.term { margin: 0; padding: 0.75rem 0.9rem; overflow-x: auto; border-radius: 6px;
  background: #15171c; color: #e8e8e8; border: 1px solid var(--line); font-size: 0.8rem;
  line-height: 1.3; font-family: ui-monospace, "SF Mono", Menlo, Consolas, "Liberation Mono", monospace; }
pre.term .b { font-weight: 700; } pre.term .d { opacity: 0.75; } pre.term .i { font-style: italic; }
pre.term .u { text-decoration: underline; } pre.term .rv { background: #e8e8e8; color: #15171c; }
pre.term .f0 { color: #8b93a1; } pre.term .f1 { color: #ff7b72; } pre.term .f2 { color: #6ed486; }
pre.term .f3 { color: #e3b341; } pre.term .f4 { color: #79b8ff; } pre.term .f5 { color: #d7a6ff; }
pre.term .f6 { color: #62d6e8; } pre.term .f7 { color: #e8e8e8; } pre.term .f8 { color: #a4acb9; }
pre.term .f9 { color: #ffa198; } pre.term .f10 { color: #8ce99f; } pre.term .f11 { color: #f2cc60; }
pre.term .f12 { color: #a5d0ff; } pre.term .f13 { color: #e6c6ff; } pre.term .f14 { color: #9fe8f5; }
pre.term .f15 { color: #ffffff; }
pre.term .g0 { background: #000000; } pre.term .g1 { background: #7d1f1a; } pre.term .g2 { background: #1d5a2c; }
pre.term .g3 { background: #6b5200; } pre.term .g4 { background: #1d4f91; } pre.term .g5 { background: #5f3a8c; }
pre.term .g6 { background: #17616d; } pre.term .g7 { background: #4a4f58; }
.charts { display: grid; grid-template-columns: repeat(auto-fit, minmax(17rem, 1fr)); gap: 1rem;
  margin: 1rem 0; }
.chart { border: 1px solid var(--line); border-radius: 6px; padding: 0.75rem; margin: 0; }
.chart figcaption { font-weight: 600; font-size: 0.95rem; }
.chart .latest { font-size: 0.85rem; color: var(--muted); margin: 0.1rem 0 0.4rem; }
.chart svg { width: 100%; height: auto; display: block; }
.chart .grid { stroke: var(--grid); stroke-width: 1; }
.chart .axis { fill: var(--muted); font-size: 11px; font-family: inherit; }
.chart .ln { fill: none; stroke: var(--series); stroke-width: 2; stroke-linejoin: round;
  stroke-linecap: round; }
.chart .pt { fill: var(--series); stroke: var(--bg); stroke-width: 2; }
.chart .pt.bad { fill: var(--bg); stroke: var(--fail); }
.chart .val { fill: var(--fg); font-size: 12px; font-weight: 600; font-family: inherit; }
footer { color: var(--muted); font-size: 0.85rem; border-top: 1px solid var(--line); margin-top: 2rem; }
"""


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


def page_shell(title, body, base=""):
    return f"""<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{html.escape(title)}</title>
<style>{PAGE_CSS}</style>
</head>
<body>
<header><h1><a href="{base}index.html">Rang OS CI reports</a></h1>
<nav><a href="{base}index.html">Latest run</a> <a href="{base}history.html">Build history</a></nav></header>
<main>
{body}
</main>
<footer>Generated by site/build.py from the reports of the CI workflow (test/ci.list,
test/showcase.sh, test/smoke-desktop.sh). At most the latest {MAX_RUNS} runs are kept. This
page loads nothing from any other site.</footer>
</body>
</html>
"""


def esc(value):
    return html.escape(str(value))


def status_span(ok):
    return '<span class="pass">pass</span>' if ok else '<span class="fail">fail</span>'


def commit_link(run, repo_url):
    commit = run.get("commit") or "unknown"
    short = commit[:10] if commit != "unknown" else "unknown"
    if repo_url and commit != "unknown":
        return f'<a href="{repo_url}/commit/{esc(commit)}"><code>{esc(short)}</code></a>'
    return f"<code>{esc(short)}</code>"


# --- values of a run; None when the run did not record them -------------------------------


def num(value):
    """value as a float if it is a real number (not a bool, not a string), else None."""
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return None
    return float(value)


def dig(run, *keys):
    cur = run
    for key in keys:
        if not isinstance(cur, dict):
            return None
        cur = cur.get(key)
    return cur


def fmt_seconds(value):
    value = num(value)
    return DASH if value is None else f"{value:.1f}&nbsp;s"


def fmt_duration(value):
    value = num(value)
    if value is None:
        return DASH
    minutes, seconds = divmod(int(round(value)), 60)
    return f"{minutes}&nbsp;min&nbsp;{seconds:02d}&nbsp;s" if minutes else f"{seconds}&nbsp;s"


def fmt_mib(value):
    value = num(value)
    return DASH if value is None else f"{value / 1048576:.1f}&nbsp;MiB"


def fmt_text(value):
    return esc(value) if isinstance(value, str) and value else DASH


def fmt_date(value):
    """2026-12-25T10:32:13Z -> 2026-12-25 10:32 UTC; anything else as it is."""
    if isinstance(value, str) and re.fullmatch(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ", value):
        return f"{value[:10]} {value[11:16]}&nbsp;UTC"
    return fmt_text(value)


# --- sections of a run --------------------------------------------------------------------


def table(headers, rows, numeric=()):
    """headers: list of str; rows: list of lists of already-escaped HTML cells."""
    head = "".join(
        f'<th scope="col"{NUM if i in numeric else ""}>{esc(h)}</th>' for i, h in enumerate(headers)
    )
    body = "".join(
        "<tr>" + "".join(f'<td{NUM if i in numeric else ""}>{c}</td>' for i, c in enumerate(r)) + "</tr>"
        for r in rows
    )
    return f'<div class="scroll"><table><thead><tr>{head}</tr></thead><tbody>{body}</tbody></table></div>'


def facts(pairs):
    return '<dl class="facts">' + "".join(f"<div><dt>{esc(k)}</dt><dd>{v}</dd></div>" for k, v in pairs) + "</dl>"


def run_facts(run):
    return facts(
        [
            ("Branch", fmt_text(dig(run, "ci", "branch"))),
            ("Test job duration", fmt_duration(dig(run, "ci", "job_seconds"))),
            ("Boot to OS-READY", fmt_seconds(dig(run, "ci", "boot_s"))),
            ("Desktop up (sway)", fmt_seconds(dig(run, "guest_uptime_s", "sway"))),
            ("Web page loaded", fmt_seconds(dig(run, "guest_uptime_s", "page"))),
            ("UKI size", fmt_mib(dig(run, "ci", "sizes", "uki"))),
            ("ISO size", fmt_mib(dig(run, "ci", "sizes", "iso"))),
        ]
    )


def tests_section(run):
    tests = dig(run, "ci", "tests")
    body = '<h3 id="tests">Tests (test/ci.list)</h3>'
    if not isinstance(tests, list) or not tests:
        return body + '<p class="muted">Not recorded by this run.</p>'
    rows = []
    for t in tests:
        if not isinstance(t, dict):
            continue
        rows.append(
            [
                f"<code>{esc(t.get('cmd', '?'))}</code>",
                status_span(t.get("result") == "pass"),
                fmt_duration(t.get("seconds")),
                DASH if num(t.get("ok")) is None else str(int(t["ok"])),
                DASH if num(t.get("fail")) is None else str(int(t["fail"])),
            ]
        )
    return (
        body
        + "<p>One line of <code>test/ci.list</code> per row; the last two columns count the "
        "<code>ok</code> and <code>FAIL</code> lines the test printed for its own checks.</p>"
        + table(["test", "result", "duration", "checks ok", "checks FAIL"], rows, numeric=(2, 3, 4))
    )


def build_section(run):
    body = '<h3 id="build">Build and job steps</h3>'
    steps = dig(run, "ci", "steps_s")
    sizes = dig(run, "ci", "sizes")
    steps = [s for s in steps if isinstance(s, list) and len(s) == 2] if isinstance(steps, list) else []
    if not steps and not isinstance(sizes, dict):
        return body + '<p class="muted">Not recorded by this run.</p>'
    if isinstance(sizes, dict) and sizes:
        names = {"uki": "UKI (.efi)", "iso": "ISO", "initrd": "initrd"}
        body += table(
            ["artifact", "size"],
            [[esc(names.get(k, k)), fmt_mib(v)] for k, v in sorted(sizes.items())],
            numeric=(1,),
        )
    if steps:
        body += table(["job step", "duration"], [[esc(k), fmt_duration(v)] for k, v in steps], numeric=(1,))
    return body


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


def shot_figure(name, info, rel, caption_first=False):
    caption = str(shot_info(info).get("caption") or "")
    alt = caption or f"screenshot {name}"
    img = (
        f'<a href="{rel}{esc(name)}"><img src="{rel}{esc(name)}" alt="{esc(alt)}" '
        'width="1280" height="720" loading="lazy"></a>'
    )
    cap = f"<figcaption>{esc(caption)}</figcaption>" if caption else ""
    inner = cap + img if caption_first else img + cap
    return f'<figure id="{esc(shot_id(name))}">{inner}</figure>'


def desktop_section(run, rel=""):
    """The screenshots of the graphical smoke test, small and side by side; then the views
    `vw run` drew in a terminal window in sway, one to a row at the width of the page, so
    that their text can be read without opening the picture; then the steps."""
    body = '<h3 id="desktop">Desktop smoke test</h3>'
    images = run.get("images") if isinstance(run.get("images"), dict) else {}
    views = view_shots(run)
    view_names = {name for name, _ in views}
    shots = "".join(
        shot_figure(name, images[name], rel)
        for name in sorted(images)
        if images[name] and name not in view_names
    )
    if shots:
        body += f'<div class="shots">{shots}</div>'
    if views:
        window = str(run.get("view_window") or "")
        body += (
            '<p id="views-in-sway">Views in sway: <code>vw run</code> in a terminal window'
            + (f" of {esc(window)} characters" if re.fullmatch(r"\d+x\d+", window) else "")
            + " in the graphical session of this run. Each picture was taken once the data of "
            "the view was on the screen of that terminal.</p>"
        )
        body += '<div class="shots views">' + "".join(
            shot_figure(name, info, rel, caption_first=True) for name, info in views
        ) + "</div>"
        shots = True
    steps = run.get("steps") if isinstance(run.get("steps"), dict) else {}
    rows = [[esc(k), status_span(v == "ok"), DASH] for k, v in sorted(steps.items())]
    for key, label in (("timings_s", "since power-on, host clock"), ("guest_uptime_s", "guest uptime")):
        timings = run.get(key) if isinstance(run.get(key), dict) else {}
        rows += [[f'{esc(k)} <span class="muted">({label})</span>', DASH, fmt_seconds(v)] for k, v in sorted(timings.items())]
    if not rows and not shots:
        return body + '<p class="muted">Not recorded by this run.</p>'
    if rows:
        body += table(["step", "status", "reached after"], rows, numeric=(2,))
    return body


def showcase_section(captures, rel=""):
    body = '<h3 id="showcase">Showcase: captured in the booted image</h3>'
    if not captures:
        return body + '<p class="muted">Not recorded by this run.</p>'
    body += "<p>Taken by <code>test/showcase.sh</code> in the virtual machine of this run"
    if captures[0].get("vw_mode") == "check":
        body += (
            ". When this run was taken <code>vw</code> could check a view and not yet draw "
            "it: its captures here are the check of two example views, not the views "
            "themselves.</p>"
        )
    elif any(cap.get("shows") for cap in captures):
        body += (
            ": first the views that <code>vw run</code> draws in a terminal, each with the "
            "data of that machine and captured once its sources had delivered, then what "
            "the commands of the system print.</p>"
        )
    else:
        body += ".</p>"
    for cap in captures:
        kind = {"screen": "terminal screen", "picture": "picture"}.get(cap.get("kind"), "output")
        text = cap.get("text", "")
        rendered = ansi_to_html(text) if cap.get("kind") == "screen" else esc(strip_ansi(text).rstrip("\n"))
        caption = f'{esc(cap.get("title", cap["id"]))} <span class="muted">({kind})</span>'
        if isinstance(cap.get("note"), str) and cap["note"]:
            caption += f"<br>{esc(cap['note'])}"
        caption += f'<br><code>$ {esc(cap.get("command", ""))}</code>'
        keys = cap.get("keys")
        if isinstance(keys, list) and keys:
            caption += " then the keys " + " ".join(f"<code>{esc(k)}</code>" for k in keys)
        shown = f'<pre class="term" tabindex="0">{rendered}</pre>'
        if kind == "picture":
            src = f"{rel}showcase/{esc(os.path.basename(str(cap.get('file', ''))))}"
            shown = f'<a href="{src}"><img src="{src}" alt="{esc(cap.get("title", cap["id"]))}" loading="lazy"></a>'
        body += f'<figure class="cap" id="cap-{esc(cap["id"])}"><figcaption>{caption}</figcaption>{shown}</figure>'
    return body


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


# --- terminal captures: escape sequences -> HTML ------------------------------------------

_ESC_RE = re.compile(r"\x1b\[([0-9;?]*)[ -/]*([@-~])|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b[@-_]|[\x00-\x08\x0b-\x1f\x7f]")


def strip_ansi(text):
    return _ESC_RE.sub("", text.replace("\r", ""))


def _xterm_colour(n):
    """#rrggbb of colour n (16..255) of the 256-colour palette."""
    if n >= 232:
        v = 8 + 10 * (n - 232)
        return f"#{v:02x}{v:02x}{v:02x}"
    n -= 16
    levels = (0, 95, 135, 175, 215, 255)
    return f"#{levels[n // 36]:02x}{levels[n // 6 % 6]:02x}{levels[n % 6]:02x}"


def _apply_sgr(state, params):
    codes = [int(p) if p.isdigit() else 0 for p in params.split(";")] if params else [0]
    i = 0
    while i < len(codes):
        c = codes[i]
        if c == 0:
            state.clear()
        elif c in (1, 2, 3, 4, 7):
            state[{1: "b", 2: "d", 3: "i", 4: "u", 7: "rv"}[c]] = True
        elif c == 22:
            state.pop("b", None)
            state.pop("d", None)
        elif c in (23, 24, 27):
            state.pop({23: "i", 24: "u", 27: "rv"}[c], None)
        elif 30 <= c <= 37:
            state["fg"] = c - 30
        elif 90 <= c <= 97:
            state["fg"] = c - 90 + 8
        elif c == 39:
            state.pop("fg", None)
        elif 40 <= c <= 47:
            state["bg"] = c - 40
        elif 100 <= c <= 107:
            state["bg"] = c - 100
        elif c == 49:
            state.pop("bg", None)
        elif c in (38, 48):
            key = "fg" if c == 38 else "bg"
            if codes[i + 1 : i + 2] == [5] and i + 2 < len(codes):
                n = codes[i + 2]
                state[key] = n if n < (16 if key == "fg" else 8) else _xterm_colour(max(16, min(n, 255)))
                i += 2
            elif codes[i + 1 : i + 2] == [2] and i + 4 < len(codes):
                r, g, b = (max(0, min(v, 255)) for v in codes[i + 2 : i + 5])
                state[key] = f"#{r:02x}{g:02x}{b:02x}"
                i += 4
        i += 1


def _span_open(state):
    classes = [k for k in ("b", "d", "i", "u", "rv") if state.get(k)]
    styles = []
    for key, prefix, prop in (("fg", "f", "color"), ("bg", "g", "background")):
        v = state.get(key)
        if isinstance(v, int):
            classes.append(f"{prefix}{v}")
        elif isinstance(v, str):
            styles.append(f"{prop}:{v}")
    if not classes and not styles:
        return ""
    attrs = (f' class="{" ".join(classes)}"' if classes else "") + (f' style="{";".join(styles)}"' if styles else "")
    return f"<span{attrs}>"


def ansi_to_html(text):
    """A terminal screen captured with its escape sequences (tmux capture-pane -e) as HTML
    for a <pre>: colours and bold/dim/italic/underline/reverse become spans, every other
    escape sequence is dropped, trailing blank lines of the screen are cut."""
    text = text.replace("\r", "").rstrip("\n ")
    out = []
    state = {}
    pos = 0
    for m in _ESC_RE.finditer(text):
        if m.start() > pos:
            opened = _span_open(state)
            out.append(opened + html.escape(text[pos : m.start()]) + ("</span>" if opened else ""))
        if m.group(2) == "m":
            _apply_sgr(state, m.group(1))
        pos = m.end()
    if pos < len(text):
        opened = _span_open(state)
        out.append(opened + html.escape(text[pos:]) + ("</span>" if opened else ""))
    return "".join(out)


# --- trend charts -------------------------------------------------------------------------


def _nice_max(value):
    """The smallest of 1, 2, 2.5, 5, 10 x 10^n that is >= value."""
    if value <= 0:
        return 1.0
    exp = 0
    while value > 10:
        value /= 10
        exp += 1
    while value <= 1:
        value *= 10
        exp -= 1
    for step in (1, 2, 2.5, 5, 10):
        if value <= step:
            return step * 10**exp
    return 10.0 * 10**exp


def _fmt_axis(value):
    return f"{value:.0f}" if value == int(value) else f"{value:g}"


def trend_chart(title, unit, points, digits=1):
    """One small line chart as inline SVG. points: oldest first, one per run:
    (label, value or None, passed). The y axis starts at zero; a run without a value leaves
    a gap in the line; a run that failed is drawn as a hollow red ring. Every point carries
    a <title> (the browser's own tooltip) and the history table below has the same numbers."""
    values = [v for _, v, _ in points if v is not None]
    cap = f"<figcaption>{esc(title)}</figcaption>"
    if not values:
        return f'<figure class="chart">{cap}<p class="latest">No run has recorded this yet.</p></figure>'
    width, height, left, right, top, bottom = 320, 150, 36, 14, 12, 20
    ymax = _nice_max(max(values))
    n = len(points)

    def x(i):
        return left + (width - left - right) * (i / (n - 1) if n > 1 else 0.5)

    def y(v):
        return top + (height - top - bottom) * (1 - v / ymax)

    parts = [
        f'<svg viewBox="0 0 {width} {height}" role="img" aria-label="{esc(title)}: {len(values)} run(s), '
        f'latest {values[-1]:.{digits}f} {esc(unit)}, highest {max(values):.{digits}f} {esc(unit)}">'
    ]
    for frac in (0, 0.5, 1):
        gy = y(ymax * frac)
        parts.append(f'<line class="grid" x1="{left}" y1="{gy:.1f}" x2="{width - right}" y2="{gy:.1f}"/>')
        parts.append(f'<text class="axis" x="{left - 5}" y="{gy + 4:.1f}" text-anchor="end">{_fmt_axis(ymax * frac)}</text>')
    parts.append(f'<text class="axis" x="{left}" y="{height - 4}">oldest</text>')
    parts.append(f'<text class="axis" x="{width - right}" y="{height - 4}" text-anchor="end">newest</text>')
    segment = []
    for i, (_, v, _) in enumerate(points + [(None, None, True)]):
        if v is None:
            if len(segment) > 1:
                parts.append(f'<polyline class="ln" points="{" ".join(segment)}"/>')
            segment = []
        else:
            segment.append(f"{x(i):.1f},{y(v):.1f}")
    for i, (label, v, passed) in enumerate(points):
        if v is not None:
            note = "" if passed else " (failed run)"
            parts.append(
                f'<circle class="pt{"" if passed else " bad"}" cx="{x(i):.1f}" cy="{y(v):.1f}" r="4">'
                f"<title>{esc(label)}: {v:.{digits}f} {esc(unit)}{note}</title></circle>"
            )
    parts.append("</svg>")
    latest = f'<p class="latest">latest {values[-1]:.{digits}f} {esc(unit)} &middot; {len(values)} run(s) with a value</p>'
    return f'<figure class="chart">{cap}{latest}{"".join(parts)}</figure>'
