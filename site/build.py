#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Regenerates the gh-pages report site from runs/<id>/run.json + screenshots.

Usage: build.py <site_root>

Writes index.html (the latest run, with its screenshots and timings), history.html (every
kept run, newest first) and runs/<id>/index.html (one page per run). Deletes the directory
of any run beyond the latest lib.MAX_RUNS so the branch does not grow without bound. Pure
python3 stdlib: no network, no CDN, no remote fonts or scripts.
"""
import html
import os
import shutil
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import lib  # noqa: E402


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


def run_summary_row(run, repo):
    rid = html.escape(str(run.get("id", "?")))
    return (
        "<tr>"
        f'<td><a href="runs/{rid}/index.html">{rid}</a></td>'
        f"<td>{lib.status_span(bool(run.get('pass')))}</td>"
        f"<td>{lib.commit_link(run, repo)}</td>"
        f"<td>{html.escape(str(run.get('date', '')))}</td>"
        "</tr>"
    )


def timings_block(run):
    # timings_s: host-side (luks_prompt, root_ready); guest_uptime_s: from the guest's own
    # clock (sway, chromium, page). Either map, or both, may be missing on an older or a
    # synthetic failure run - timings_table tolerates that and returns "" in that case.
    body = "<h3>Timings (host)</h3>" + (lib.timings_table(run, "timings_s") or "<p>none recorded</p>")
    body += "<h3>Timings (guest uptime)</h3>" + (
        lib.timings_table(run, "guest_uptime_s") or "<p>none recorded</p>"
    )
    return body


def write_run_page(site_root, run, repo):
    rid = run.get("id", "?")
    body = (
        f"<h2>Run {html.escape(str(rid))} - {lib.status_span(bool(run.get('pass')))}</h2>"
        f"<p>commit {lib.commit_link(run, repo)} &middot; {html.escape(str(run.get('date', '')))}</p>"
    )
    if run.get("reason"):
        body += f"<p>{html.escape(str(run['reason']))}</p>"
    if run.get("workflow_run_url"):
        body += f'<p><a href="{html.escape(run["workflow_run_url"])}">workflow run</a></p>'
    body += lib.screenshots(run)
    body += "<h3>Steps</h3>" + (lib.steps_table(run) or "<p>none recorded</p>")
    body += timings_block(run)
    body += '<p><a href="../../history.html">all runs</a></p>'
    out_dir = os.path.join(site_root, "runs", str(rid))
    os.makedirs(out_dir, exist_ok=True)
    with open(os.path.join(out_dir, "index.html"), "w", encoding="utf-8") as f:
        f.write(lib.page_shell(f"Rang OS CI - run {rid}", body, base="../../"))


def write_index(site_root, runs, repo):
    if not runs:
        body = "<p>No CI runs published yet.</p>"
    else:
        latest = runs[0]
        rid = latest.get("id", "?")
        body = (
            f"<h2>Latest run: {html.escape(str(rid))} - {lib.status_span(bool(latest.get('pass')))}</h2>"
            f"<p>commit {lib.commit_link(latest, repo)} &middot; {html.escape(str(latest.get('date', '')))} "
            f'&middot; <a href="runs/{html.escape(str(rid))}/index.html">run page</a></p>'
        )
        if latest.get("reason"):
            body += f"<p>{html.escape(str(latest['reason']))}</p>"
        body += lib.screenshots(latest, rel=f"runs/{rid}/")
        body += "<h3>Steps</h3>" + (lib.steps_table(latest) or "<p>none recorded</p>")
        body += timings_block(latest)
    body += '<p><a href="history.html">history of every run</a></p>'
    with open(os.path.join(site_root, "index.html"), "w", encoding="utf-8") as f:
        f.write(lib.page_shell("Rang OS CI", body))


def write_history(site_root, runs, repo):
    rows = "".join(run_summary_row(r, repo) for r in runs) or '<tr><td colspan="4">none</td></tr>'
    body = (
        "<h2>Run history</h2>"
        f"<table><tr><th>run</th><th>status</th><th>commit</th><th>date</th></tr>{rows}</table>"
    )
    with open(os.path.join(site_root, "history.html"), "w", encoding="utf-8") as f:
        f.write(lib.page_shell("Rang OS CI - history", body))


def main():
    if len(sys.argv) != 2:
        print(f"usage: {sys.argv[0]} <site_root>", file=sys.stderr)
        return 2
    site_root = sys.argv[1]
    repo = repo_url()
    runs = prune(site_root, lib.load_runs(site_root))
    for run in runs:
        write_run_page(site_root, run, repo)
    write_index(site_root, runs, repo)
    write_history(site_root, runs, repo)
    print(f"build: wrote index.html, history.html and {len(runs)} run page(s)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
