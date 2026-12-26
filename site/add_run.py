#!/usr/bin/env python3
"""Adds one CI run to a gh-pages site tree (does not regenerate the HTML pages).

Usage: add_run.py <site_root> <run_id> <report_dir>

<report_dir> is the report of a run (out/report of the test job, or a synthetic failure
report when the job produced none). Everything under <site_root> is published, so only an
explicit list of files is taken from it, whether the run passed or failed:

  run.json                     rewritten here, stamped with the run id and, when
                               GITHUB_REPOSITORY/GITHUB_SERVER_URL are set, a link to the
                               workflow run
  <name>.png                   the screenshots run.json lists under "images", if the name
                               is a plain lower-case name and the file starts as a PNG
  showcase/index.json          rewritten here with the known fields only (site/lib.py
                               lists them)
  showcase/<id>.txt|.ansi      the captures that manifest lists
  film.mp4                     the film of the run, if run.json records one and the file is
                               that film (site/film.py); the recordings it was made from
                               (casts/, and desktop.mkv, the graphical session) stay in
                               the report

Anything else in <report_dir> (logs of any kind, files a later change of a test or of the
workflow may leave there) is ignored and named on stderr. Run site/build.py afterwards to
regenerate index.html/history.html/runs/<id>/index.html.
"""
import json
import os
import re
import shutil
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import film  # noqa: E402


PNG_NAME_RE = re.compile(r"[0-9a-z][0-9a-z-]*\.png")
CAPTURE_NAME_RE = re.compile(r"[0-9a-z][0-9a-z-]*\.(txt|ansi)")
PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"
CAPTURE_FIELDS = ("id", "title", "command", "kind", "file", "exit_status", "note", "keys", "shows")


def regular_file(path):
    return os.path.isfile(path) and not os.path.islink(path)


def copy_screenshots(run, report_dir, dest):
    """Copies the PNGs run.json lists under "images"; returns the names copied."""
    images = run.get("images") if isinstance(run.get("images"), dict) else {}
    copied = []
    for name in sorted(images):
        src = os.path.join(report_dir, str(name))
        if not PNG_NAME_RE.fullmatch(str(name)) or not regular_file(src):
            continue
        with open(src, "rb") as f:
            if f.read(len(PNG_SIGNATURE)) != PNG_SIGNATURE:
                continue
        shutil.copyfile(src, os.path.join(dest, name))
        copied.append(name)
    return copied


def copy_showcase(src, dest):
    """Copies the showcase: a manifest rewritten with the known fields only, and exactly
    the capture files it names. Returns the paths copied, relative to the run."""
    index_path = os.path.join(src, "index.json")
    if not regular_file(index_path):
        return []
    try:
        with open(index_path, encoding="utf-8") as f:
            index = json.load(f)
        listed = index.get("captures") or []
    except (ValueError, AttributeError) as e:
        print(f"add_run: {index_path} is not a showcase index ({e}), showcase skipped", file=sys.stderr)
        return []
    captures = []
    for cap in listed:
        name = str(cap.get("file", "")) if isinstance(cap, dict) else ""
        if CAPTURE_NAME_RE.fullmatch(name) and regular_file(os.path.join(src, name)):
            captures.append({k: cap[k] for k in CAPTURE_FIELDS if k in cap})
    if not captures:
        return []
    os.makedirs(dest)
    for cap in captures:
        shutil.copyfile(os.path.join(src, cap["file"]), os.path.join(dest, cap["file"]))
    manifest = {k: index[k] for k in ("product", "vw_mode") if isinstance(index.get(k), str)}
    if isinstance(index.get("format"), int) and not isinstance(index["format"], bool):
        manifest["format"] = index["format"]
    manifest["captures"] = captures
    with open(os.path.join(dest, "index.json"), "w", encoding="utf-8") as f:
        json.dump(manifest, f, indent=2)
        f.write("\n")
    return ["showcase/index.json"] + ["showcase/" + cap["file"] for cap in captures]


def ignored_files(report_dir, taken):
    out = []
    for base, _, names in os.walk(report_dir):
        for name in names:
            rel = os.path.relpath(os.path.join(base, name), report_dir).replace(os.sep, "/")
            if rel not in taken:
                out.append(rel)
    return sorted(out)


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

    taken = ["run.json"]
    taken += copy_screenshots(run, report_dir, dest)
    taken += copy_showcase(os.path.join(report_dir, "showcase"), os.path.join(dest, "showcase"))
    taken += film.copy_film(run, report_dir, dest)

    with open(os.path.join(dest, "run.json"), "w", encoding="utf-8") as f:
        json.dump(run, f, indent=2, sort_keys=True)
        f.write("\n")

    print(f"add_run: added run {run_id} to {dest}: {', '.join(taken)}")
    ignored = ignored_files(report_dir, taken)
    recordings = [rel for rel in ignored if rel.startswith("casts/")]
    if recordings:
        print(f"add_run: not published: the {len(recordings)} file(s) of casts/ (the recordings the film is made from)")
    for rel in ignored:
        if rel not in recordings:
            print(f"add_run: not published (not in the list of report files): {rel}", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
