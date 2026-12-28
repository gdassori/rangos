#!/usr/bin/env python3
"""Regenerates the gh-pages report site from runs/<id>/ (run.json, screenshots, showcase).

Usage: build.py <site_root>

Writes index.html (the latest run: its film, numbers, tests, showcase captures and screenshots),
history.html (every kept run, newest first, with the trend of the timings and sizes across
runs as inline SVG charts) and runs/<id>/index.html (one page per run). Deletes the
directory of any run beyond the latest lib.MAX_RUNS, and the film of any run beyond the
latest film.FILM_RUNS (site/film.py), so the site as it is served does not grow without
bound. A run that lacks a field (an older run, a job that died early) shows a dash there.
Pure python3 stdlib: no network, no CDN, no remote fonts or scripts.
"""
import os
import shutil
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import lib  # noqa: E402
import film  # noqa: E402

lib.PAGE_CSS += film.CSS


def repo_url():
    repo = os.environ.get("GITHUB_REPOSITORY")
    server = os.environ.get("GITHUB_SERVER_URL", "https://github.com")
    return f"{server}/{repo}" if repo else ""


def prune(site_root, runs):
    kept, dropped = runs[: lib.MAX_RUNS], runs[lib.MAX_RUNS :]
    for run in dropped:
        path = os.path.join(site_root, "runs", str(run["id"]))
        if os.path.isdir(path):
            shutil.rmtree(path)
            print(f"build: pruned run {run['id']} (beyond the latest {lib.MAX_RUNS})")
    return kept


def run_body(site_root, run, repo, rel, heading):
    """The sections of one run; rel is the path from the page to the run's directory."""
    rid = lib.esc(run.get("id", "?"))
    body = (
        f'<h2 id="run">{heading} {rid}: {lib.status_span(bool(run.get("pass")))}</h2>'
        f"<p>commit {lib.commit_link(run, repo)} &middot; {lib.fmt_date(run.get('date'))}"
    )
    if run.get("workflow_run_url"):
        body += f' &middot; <a href="{lib.esc(run["workflow_run_url"])}">workflow run and logs</a>'
    body += "</p>"
    if run.get("reason"):
        body += f"<p>{lib.esc(run['reason'])}</p>"
    body += film.section(site_root, run, rel)
    body += lib.run_facts(run)
    body += lib.tests_section(run)
    body += lib.showcase_section(lib.load_showcase(site_root, run), rel=rel)
    body += lib.desktop_section(run, rel=rel)
    body += lib.build_section(run)
    return body


def write_run_page(site_root, run, repo):
    rid = run.get("id", "?")
    body = run_body(site_root, run, repo, "", "Run")
    out_dir = os.path.join(site_root, "runs", str(rid))
    os.makedirs(out_dir, exist_ok=True)
    with open(os.path.join(out_dir, "index.html"), "w", encoding="utf-8") as f:
        f.write(lib.page_shell(f"Rang OS CI - run {rid}", body, base="../../"))


def write_index(site_root, runs, repo):
    if not runs:
        body = '<h2 id="run">No CI runs published yet</h2>'
    else:
        latest = runs[0]
        rid = lib.esc(latest.get("id", "?"))
        body = run_body(site_root, latest, repo, f"runs/{rid}/", "Latest run")
        body += f'<p><a href="runs/{rid}/index.html">This run on its own page</a></p>'
    body += f'<p><a href="history.html">Build history: all {len(runs)} published run(s) and the trends</a></p>'
    with open(os.path.join(site_root, "index.html"), "w", encoding="utf-8") as f:
        f.write(lib.page_shell("Rang OS CI", body))


HISTORY_COLUMNS = [
    # header, formatter, path in run.json
    ("job", lib.fmt_duration, ("ci", "job_seconds")),
    ("boot", lib.fmt_seconds, ("ci", "boot_s")),
    ("root ready", lib.fmt_seconds, ("timings_s", "root_ready")),
    ("desktop", lib.fmt_seconds, ("guest_uptime_s", "sway")),
    ("page", lib.fmt_seconds, ("guest_uptime_s", "page")),
    ("UKI", lib.fmt_mib, ("ci", "sizes", "uki")),
    ("ISO", lib.fmt_mib, ("ci", "sizes", "iso")),
]

# title, unit, path in run.json, divisor, digits
TRENDS = [
    ("Boot to OS-READY", "s", ("ci", "boot_s"), 1, 1),
    ("Installed disk: root ready after unlock", "s", ("timings_s", "root_ready"), 1, 1),
    ("Desktop up (sway), guest uptime", "s", ("guest_uptime_s", "sway"), 1, 1),
    ("Web page loaded, guest uptime", "s", ("guest_uptime_s", "page"), 1, 1),
    ("Test job duration", "min", ("ci", "job_seconds"), 60, 1),
    ("UKI size", "MiB", ("ci", "sizes", "uki"), 1048576, 1),
    ("ISO size", "MiB", ("ci", "sizes", "iso"), 1048576, 1),
]


def history_row(run, repo):
    rid = lib.esc(run.get("id", "?"))
    cells = [
        f'<td class="nowrap"><a href="runs/{rid}/index.html">{rid}</a></td>',
        f'<td class="nowrap">{lib.fmt_date(run.get("date"))}</td>',
        f"<td>{lib.commit_link(run, repo)}</td>",
        f"<td>{lib.fmt_text(lib.dig(run, 'ci', 'branch'))}</td>",
        f"<td>{lib.status_span(bool(run.get('pass')))}</td>",
    ]
    cells += [f'<td class="num">{fmt(lib.dig(run, *path))}</td>' for _, fmt, path in HISTORY_COLUMNS]
    return f'<tr data-run="{rid}">{"".join(cells)}</tr>'


def write_history(site_root, runs, repo):
    oldest_first = list(reversed(runs))
    charts = ""
    for title, unit, path, divisor, digits in TRENDS:
        points = []
        for run in oldest_first:
            value = lib.num(lib.dig(run, *path))
            label = f"run {run.get('id', '?')}, {str(run.get('date', ''))[:10]}"
            points.append((label, None if value is None else value / divisor, bool(run.get("pass"))))
        charts += lib.trend_chart(title, unit, points, digits)
    head = "".join(f'<th scope="col">{h}</th>' for h in ("run", "date", "commit", "branch", "result"))
    head += "".join(f'<th scope="col" class="num">{h}</th>' for h, _, _ in HISTORY_COLUMNS)
    rows = "".join(history_row(r, repo) for r in runs)
    if not rows:
        rows = f'<tr><td colspan="{5 + len(HISTORY_COLUMNS)}">No CI runs published yet.</td></tr>'
    body = (
        '<h2 id="history">Build history</h2>'
        f"<p>{len(runs)} published run(s), newest first. A dash is a value that run did not "
        "record (older runs recorded less; a run that failed early never got there).</p>"
        '<h3 id="trends">Trends across runs</h3>'
        "<p>Oldest run on the left, newest on the right, one point per run, every axis from "
        "zero. A hollow red ring is a run that failed. The table below has the same numbers.</p>"
        f'<div class="charts">{charts}</div>'
        '<h3 id="all-runs">All runs</h3>'
        "<p>boot: live image to OS-READY. root ready, desktop, page: the installed disk of "
        "the desktop smoke test (unlock, sway up, web page loaded).</p>"
        f'<div class="scroll"><table id="runs"><thead><tr>{head}</tr></thead><tbody>{rows}</tbody></table></div>'
    )
    with open(os.path.join(site_root, "history.html"), "w", encoding="utf-8") as f:
        f.write(lib.page_shell("Rang OS CI - build history", body))


def main():
    if len(sys.argv) != 2:
        print(f"usage: {sys.argv[0]} <site_root>", file=sys.stderr)
        return 2
    site_root = sys.argv[1]
    repo = repo_url()
    runs = prune(site_root, lib.load_runs(site_root))
    film.prune(site_root, runs)
    for run in runs:
        write_run_page(site_root, run, repo)
    write_index(site_root, runs, repo)
    write_history(site_root, runs, repo)
    print(f"build: wrote index.html, history.html and {len(runs)} run page(s)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
