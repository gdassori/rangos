#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Adds one CI run to a gh-pages site tree (does not regenerate the HTML pages).

Usage: add_run.py <site_root> <run_id> <report_dir>

<report_dir> holds run.json and the screenshot PNGs written by test/smoke-desktop.sh, or a
synthetic failure report when an earlier CI step (build.sh, test/boot.sh, test/run.sh) never
reached the smoke test. Copies them to <site_root>/runs/<run_id>/, stamping the run with its
id and, when GITHUB_REPOSITORY/GITHUB_SERVER_URL are set, a link to the workflow run. Run
site/build.py afterwards to regenerate index.html/history.html/runs/<id>/index.html.
"""
import json
import os
import shutil
import sys


def main():
    if len(sys.argv) != 4:
        print(f"usage: {sys.argv[0]} <site_root> <run_id> <report_dir>", file=sys.stderr)
        return 2
    site_root, run_id, report_dir = sys.argv[1:4]

    run_json_path = os.path.join(report_dir, "run.json")
    if not os.path.isfile(run_json_path):
        print(f"add_run: no run.json in {report_dir}", file=sys.stderr)
        return 1
    with open(run_json_path, encoding="utf-8") as f:
        run = json.load(f)

    run["id"] = run_id
    repo = os.environ.get("GITHUB_REPOSITORY")
    server = os.environ.get("GITHUB_SERVER_URL", "https://github.com")
    if repo:
        run["workflow_run_url"] = f"{server}/{repo}/actions/runs/{run_id}"

    dest = os.path.join(site_root, "runs", run_id)
    if os.path.exists(dest):
        print(f"add_run: {dest} already exists, overwriting its contents", file=sys.stderr)
        shutil.rmtree(dest)
    os.makedirs(dest)

    for name in sorted(os.listdir(report_dir)):
        src = os.path.join(report_dir, name)
        if os.path.isfile(src):
            shutil.copy2(src, os.path.join(dest, name))

    with open(os.path.join(dest, "run.json"), "w", encoding="utf-8") as f:
        json.dump(run, f, indent=2, sort_keys=True)
        f.write("\n")

    print(f"add_run: added run {run_id} to {dest}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
