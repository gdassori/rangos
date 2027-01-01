#!/usr/bin/env python3
"""Checks the generated gh-pages site; the publish job fails on any finding.

Usage: check.py [--only-run <id>] <site_root>

With --only-run (a branch, which publishes nothing; F101) only what that run adds decides:
its own page and files, and that index.html and history.html are made as they should be:
the branch made those two, also when the run index.html shows is not its own. What is
wrong with the other runs, there too, is said in notes: they were published by main, and
a branch may be older than the form they have there. Without it, everything decides.

  - every local href="..."/src="..."/poster="..." of every *.html resolves to a file (external
    http(s)://, mailto: and anchor-only references are skipped for this);
  - no page loads anything from elsewhere or runs a script: no <script>, <link>, <iframe>,
    <object>, <embed>, no src= or poster= pointing at another site, no @import or url() in the styles.
    The one exception is the script of site/film.py, byte for byte, on a page that shows
    a film: it moves the film to the entry of its list that was clicked;
  - index.html, history.html and one page per run exist and carry their sections
    (the run, its tests, its showcase, the desktop smoke test, the build; the history
    table and the trends, with one chart per trend);
  - the history table lists exactly the published runs, newest first;
  - a run whose test table records a passing test/showcase.sh has its showcase manifest
    with at least one capture (a run without a test table, or whose showcase test did
    not pass, need not have one);
  - no capture is empty: every <pre class="term"> has text, and every capture a run's
    showcase/index.json names has a non-empty file and its own figure on the run's page
    (and on index.html for the latest run);
  - no drawn view is an empty frame: a terminal screen of `vw run` says what it shows,
    "data" or "empty" (the capture's "shows"). One that shows "data" must hold some: no
    `loading`, no `no data yet`, no table with `0 rows`, at least one line that is neither
    a heading nor a row of buttons (lib.view_frame_problems). Only a capture declared
    "empty" may be a view without data. A manifest older than "format": 2 does not say
    what its views show: its `vw run` captures are counted and named in a note, not
    refused (those runs are already published and stay in the history as they were).
  - the views in sway (F66): a run whose graphical smoke test says "smoke_format": 2 or
    more shows the views `vw run` drew in a terminal window. Each picture run.json lists
    as a view is a PNG file of the run, is not the very file of the bare desktop
    (01-desktop.png), has a caption, and has its own figure with that caption on the
    run's page (and on index.html for the latest run); there is one for every view step
    the run records as ok, and at least two if the run passed. A run with screenshots but
    without "smoke_format" predates the views: it is named in a note, not refused.
  - the film of a run (F69, F80; site/film.py has the details): a run whose run.json has
    "film" either has film.mp4 or says why not. The file is an MP4 with one H.264 video
    track that a browser plays from a static site (the boxes of the file are read here;
    no ffprobe), of the size, checksum, duration and frame size the run recorded, within
    film.FILM_MAX_BYTES; the entries of its list are in order and start inside the film (in
    a film of the tests, of an older run, every test of the table has its own); the run's
    page (and index.html for the latest run) shows the film and lists the entries. A
    film that has a poster (F100) has it as a PNG of its own size, and the page names it; one
    that has none is shown without. Only the
    latest film.FILM_RUNS runs keep their film. A run without "film" was made before there were films: named in a note.
  - a link to a place of its own page (a section, the row of a failed test) finds it.
  - the thumbnails (T10.19; site/pages makes them): every picture a page loads from a
    thumb/ directory is there, is a whole PNG of at most THUMB_MAX_SIDE pixels a side and
    THUMB_MAX_BYTES bytes, and stands in a link to the picture it was made of, or, where it
    stands for a run, to the page of that run. A page may show a picture itself instead.
    Every image says with alt what it is, or that it says nothing (alt="").
"""
import collections
import glob
import html
import json
import os
import re
import struct
import sys
import zlib

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import lib  # noqa: E402
import film  # noqa: E402

ATTR_RE = re.compile(r'(?:href|src|poster)="([^"]*)"')
SRC_RE = re.compile(r'\b(?:src|poster)="([^"]*)"')
FORBIDDEN_RE = re.compile(r"<(script|link|iframe|object|embed)\b|@import|url\(", re.I)
PRE_RE = re.compile(r'<pre class="term"[^>]*>(.*?)</pre>', re.S)
TAG_RE = re.compile(r"<[^>]+>")
SITE = ""
RUN_SECTIONS = ("run", "tests", "showcase", "desktop", "build")
IMG_RE = re.compile(r"<img\b[^>]*>")
# The same numbers as in site/pages (src/thumb.rs); site/test.py compares them.
THUMB_MAX_SIDE = 480
THUMB_MAX_BYTES = 65536


def read(path):
    with open(path, encoding="utf-8") as f:
        return f.read()


def named_files(site_root, run):
    """The files of a run that its data name, and that the generator therefore shows without
    asking if they are there, as they are written in a link."""
    images = run.get("images") if isinstance(run.get("images"), dict) else {}
    names = [name for name, info in images.items() if info]
    a_film = film.film_of(run)
    if a_film is not None and not a_film.get("error"):
        names += [film.FILM_NAME] + ([film.POSTER_NAME] if "poster" in a_film else [])
    base = os.path.join(site_root, "runs", lib.esc(run.get("id")))
    return {os.path.normpath(os.path.join(base, lib.esc(name))) for name in names}


def check_links(page, content, problems, named=(), of_run=None):
    """of_run: the problems of the run the page shows, for a link to a file its data name
    (named: named_files); every other link is the generator's."""
    checked = 0
    page_dir = os.path.dirname(page)
    ids = set(re.findall(r'\bid="([^"]*)"', content))
    for target in ATTR_RE.findall(content):
        if not target:
            problems.append(f"{page}: an empty href/src")
            continue
        if target.startswith("#") and target[1:] not in ids:
            problems.append(f"{page}: a link to a place the page does not have: {target}")
        if target.startswith(("http://", "https://", "mailto:", "#")):
            continue
        target_path = target.split("#", 1)[0]
        if not target_path:
            continue
        checked += 1
        resolved = os.path.normpath(os.path.join(page_dir, target_path))
        if not os.path.isfile(resolved):
            found = of_run if resolved in named else problems
            found.append(f"{page}: broken local link/image {target} -> {resolved}")
    return checked


def check_self_contained(page, content, problems):
    content = film.without_seek_script(content)
    m = FORBIDDEN_RE.search(content)
    if m:
        problems.append(f"{page}: loads or runs something it must not: {m.group(0)!r}")
    for target in SRC_RE.findall(content):
        if "://" in target or target.startswith("//"):
            problems.append(f"{page}: src points at another site: {target}")


def png_size(data):
    """Width and height of a PNG whose chunks are whole, from the header to the end; None for
    anything else."""
    if not data.startswith(PNG_SIGNATURE):
        return None
    pos, size, kind = len(PNG_SIGNATURE), None, b""
    while pos + 12 <= len(data) and kind != b"IEND":
        length, kind = struct.unpack(">I4s", data[pos : pos + 8])
        end = pos + 8 + length
        if end + 4 > len(data) or zlib.crc32(data[pos + 4 : end]) != struct.unpack(">I", data[end : end + 4])[0]:
            return None
        if size is None:
            if kind != b"IHDR" or length != 13:
                return None
            size = struct.unpack(">II", data[pos + 8 : pos + 16])
        pos = end + 4
    return size if kind == b"IEND" and pos == len(data) else None


def check_pictures(page, content, problems):
    """Every image has an alt, and every thumbnail is what it should be. A thumbnail that is
    missing is found by check_links. Returns the number of thumbnails."""
    thumbs = 0
    page_dir = os.path.dirname(page)
    for img in IMG_RE.finditer(content):
        attrs = dict(re.findall(r'([a-z]+)="([^"]*)"', img.group(0)))
        src = html.unescape(attrs.get("src", ""))
        if "alt" not in attrs:
            problems.append(f"{page}: an image without alt: {src}")
        if "thumb" not in src.split("/"):
            continue
        thumbs += 1
        path = os.path.normpath(os.path.join(page_dir, src))
        start = content.rfind("<a ", 0, img.start())
        inside = start >= 0 and "</a>" not in content[start : img.start()]
        link = re.match(r'<a [^>]*?href="([^"]*)"', content[start:]) if inside else None
        target = os.path.normpath(os.path.join(page_dir, html.unescape(link.group(1)))) if link else None
        run_dir, _, picture = path.rpartition(f"{os.sep}thumb{os.sep}")
        if target not in (os.path.join(run_dir, picture), os.path.join(run_dir, "index.html")):
            problems.append(f"{page}: the thumbnail {src} does not lead to its full picture, nor to its run")
        data = file_bytes(path)
        size = png_size(data)
        if data and (size is None or not 0 < max(size) <= THUMB_MAX_SIDE or len(data) > THUMB_MAX_BYTES):
            problems.append(
                f"{page}: the thumbnail {src} is not a whole PNG of at most {THUMB_MAX_SIDE} pixels a side and "
                f"{THUMB_MAX_BYTES} bytes ({size}, {len(data)} bytes)"
            )
    return thumbs


def check_sections(page, content, ids, problems):
    for section in ids:
        if f'id="{section}"' not in content:
            problems.append(f'{page}: section id="{section}" is missing')


def check_pres(page, content, problems, blank=(), of_run=None):
    """of_run: the problems of the run the page shows, for a capture without text in its data
    (blank: their numbers, from 1); if the data have a text, the generator lost it."""
    for i, inner in enumerate(PRE_RE.findall(content), 1):
        if not html.unescape(TAG_RE.sub("", inner)).strip():
            found = of_run if i in blank else problems
            found.append(f"{page}: capture {i} (<pre class=term>) is empty")


def showcase_passed(run):
    """True if the run's own test table (ci.tests) records a passing test/showcase.sh. An
    older run has no test table, and a run whose showcase test failed has no captures to
    show: neither is required to have a showcase."""
    tests = lib.dig(run, "ci", "tests")
    if not isinstance(tests, list):
        return False
    return any(
        isinstance(t, dict) and "test/showcase.sh" in str(t.get("cmd", "")).split() and t.get("result") == "pass"
        for t in tests
    )


def is_view(cap):
    """A terminal screen of `vw run`: a drawn view."""
    return cap.get("kind") == "screen" and str(cap.get("command", "")).split()[:2] == ["vw", "run"]


def check_showcase(site_root, run, pages, problems):
    """pages: [(path, content)] that must show every capture of this run. Returns the
    number of captures and how many drawn views of an older manifest were not checked."""
    rid = str(run.get("id"))
    base = os.path.join(site_root, "runs", rid, "showcase")
    index_path = os.path.join(base, "index.json")
    if not os.path.isfile(index_path):
        if showcase_passed(run):
            problems.append(
                f"{index_path}: missing, although run {rid} records a passing test/showcase.sh "
                "(the showcase captures did not reach the site)"
            )
        return 0, 0
    try:
        manifest = json.loads(read(index_path))
        captures = manifest.get("captures")
    except (ValueError, AttributeError):
        manifest, captures = {}, None
    if not isinstance(captures, list) or not captures:
        problems.append(f"{index_path}: the showcase manifest of run {rid} lists no captures")
        return 0, 0
    fmt = manifest.get("format")
    says_what_it_shows = isinstance(fmt, int) and not isinstance(fmt, bool) and fmt >= 2
    unchecked = 0
    for cap in captures:
        cap_id = cap.get("id") if isinstance(cap, dict) else None
        name = os.path.basename(str(cap.get("file", ""))) if isinstance(cap, dict) else ""
        if not cap_id or not name:
            problems.append(f"{index_path}: a capture without id or file")
            continue
        path = os.path.join(base, name)
        try:
            text = lib.strip_ansi(open(path, encoding="utf-8", errors="replace").read())
        except OSError:
            text = ""
        if not text.strip():
            problems.append(f"{path}: capture {cap_id} is missing or empty")
        shows = cap.get("shows")
        if shows is not None and shows not in ("data", "empty"):
            problems.append(f'{index_path}: capture {cap_id} has "shows": {shows!r}, not "data" or "empty"')
        elif shows == "data" and text.strip():
            why = lib.view_frame_problems(text)
            if why:
                problems.append(
                    f"{path}: capture {cap_id} of run {rid} is an empty frame, not a view with "
                    f"its data: {'; '.join(why)}"
                )
        elif shows is None and is_view(cap):
            if says_what_it_shows:
                problems.append(
                    f'{index_path}: capture {cap_id} is a screen of `vw run` without "shows" '
                    '("data" or "empty"): it cannot be told from an empty frame'
                )
            else:
                unchecked += 1
        for page, content in pages:
            if f'id="cap-{cap_id}"' not in content:
                problems.append(f"{page}: capture {cap_id} of run {rid} is not shown")
    return len(captures), unchecked


PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"
MIN_VIEWS = 2  # of a run that passed


def file_bytes(path):
    try:
        with open(path, "rb") as f:
            return f.read()
    except OSError:
        return b""


def check_views(site_root, run, pages, problems):
    """The views in sway of one run (see the module docstring). Returns the number of
    view pictures, or None for a run that predates them (it has screenshots, and no
    "smoke_format")."""
    rid = str(run.get("id"))
    base = os.path.join(site_root, "runs", rid)
    images = run.get("images") if isinstance(run.get("images"), dict) else {}
    fmt = run.get("smoke_format")
    if not (isinstance(fmt, int) and not isinstance(fmt, bool) and fmt >= 2):
        return None if any(images.values()) else 0
    views = lib.view_shots(run)
    steps = run.get("steps") if isinstance(run.get("steps"), dict) else {}
    ok_steps = sorted(k for k, v in steps.items() if str(k).startswith("view-") and v == "ok")
    where = os.path.join(base, "run.json")
    if len(views) < len(ok_steps):
        problems.append(
            f"{where}: run {rid} records {len(ok_steps)} view step(s) as ok "
            f"({', '.join(ok_steps)}) and lists {len(views)} picture(s) of views in sway"
        )
    if run.get("pass") and len(views) < MIN_VIEWS:
        problems.append(
            f"{where}: run {rid} passed and shows {len(views)} view(s) in sway, fewer than "
            f"{MIN_VIEWS} (the pictures of `vw run` in a terminal window did not reach the site)"
        )
    desktop = file_bytes(os.path.join(base, "01-desktop.png"))
    for name, info in views:
        path = os.path.join(base, os.path.basename(str(name)))
        data = file_bytes(path)
        caption = str(lib.shot_info(info).get("caption") or "").strip()
        if not data.startswith(PNG_SIGNATURE):
            problems.append(f"{path}: the picture of a view in sway of run {rid} is missing or is not a PNG")
        elif data == desktop:
            problems.append(f"{path}: the picture of a view in sway of run {rid} is the very file of the bare desktop")
        if not caption:
            problems.append(f"{where}: the view in sway {name} of run {rid} has no caption")
        for page, content in pages:
            if f'id="{html.escape(lib.shot_id(name))}"' not in content:
                problems.append(f"{page}: the view in sway {name} of run {rid} is not shown")
            elif caption and f"<figcaption>{lib.esc(caption)}</figcaption>" not in content:
                problems.append(f"{page}: the view in sway {name} of run {rid} is shown without its caption")
    return len(views)


def main():
    args = sys.argv[1:]
    only = args[1] if args[:1] == ["--only-run"] and len(args) == 3 else None
    if len(args) != (1 if only is None else 3) or args[0] == "--only-run" and not only:
        print(f"usage: {sys.argv[0]} [--only-run <id>] <site_root>", file=sys.stderr)
        return 2
    site_root = args[-1]
    html_files = sorted(glob.glob(os.path.join(site_root, "**", "*.html"), recursive=True))
    if not html_files:
        print(f"check: no *.html files found under {site_root}", file=sys.stderr)
        return 1

    # What is wrong, by the run it is about; SITE: what no run but the generator answers for.
    problems = collections.defaultdict(list)
    try:
        runs = lib.load_runs(site_root)
    except ValueError as e:
        print(f"check: a run.json is not valid JSON: {e}", file=sys.stderr)
        return 1

    index = os.path.join(site_root, "index.html")
    history = os.path.join(site_root, "history.html")
    # Who answers for a page: the run it is of, and the generator for the two shared ones. A
    # page nobody here knows is a problem of its own.
    about = {os.path.join(site_root, "runs", str(run.get("id")), "index.html"): str(run.get("id")) for run in runs}
    about |= {index: SITE, history: SITE}
    if only is not None and only not in about.values():
        problems[only].append(f"{site_root}: run {only} is not in the site")

    contents = {}
    links = 0
    thumbs = 0
    for page in html_files:
        contents[page] = read(page)
        found = problems[about.get(page, page)]
        check_self_contained(page, contents[page], found)
        # index.html shows the latest run: a file its data name and do not have, or a capture
        # without text, is that run's; everything else there is the generator's.
        named, blank, of_run = (), (), None
        if page == index and runs:
            named, of_run = named_files(site_root, runs[0]), problems[str(runs[0].get("id"))]
            captures = lib.load_showcase(site_root, runs[0])
            blank = [i for i, cap in enumerate(captures, 1) if not lib.strip_ansi(cap.get("text", "")).strip()]
        links += check_links(page, contents[page], found, named, of_run)
        check_pres(page, contents[page], found, blank, of_run)
        thumbs += check_pictures(page, contents[page], found)

    for page in (index, history):
        if page not in contents:
            problems[SITE].append(f"{page}: missing")
    films, film_notes = film.check_site(site_root, runs, contents, problems)
    for note in film_notes:
        print(f"check: note: {note}")
    if index in contents:
        check_sections(index, contents[index], RUN_SECTIONS if runs else ("run",), problems[SITE])
    if history in contents:
        check_sections(history, contents[history], ("history", "trends", "all-runs", "runs"), problems[SITE])
        listed = re.findall(r'<tr data-run="([^"]*)">', contents[history])
        expected = [str(r.get("id")) for r in runs]
        if listed != expected:
            problems[SITE].append(f"{history}: lists runs {listed}, expected (newest first) {expected}")
        charts = contents[history].count('<figure class="chart">')
        if charts < 5:
            problems[SITE].append(f"{history}: {charts} trend chart(s), expected at least 5")

    captures = 0
    views = 0
    older = []
    before_views = []
    for i, run in enumerate(runs):
        page = os.path.join(site_root, "runs", str(run.get("id")), "index.html")
        found = problems[str(run.get("id"))]
        if page not in contents:
            found.append(f"{page}: missing (run {run.get('id')} has no page)")
            continue
        check_sections(page, contents[page], RUN_SECTIONS, found)
        pages = [(page, contents[page])]
        if i == 0 and index in contents:
            pages.append((index, contents[index]))
        count, unchecked = check_showcase(site_root, run, pages, found)
        captures += count
        if unchecked:
            older.append(f"{run.get('id')} ({unchecked})")
        count = check_views(site_root, run, pages, found)
        if count is None:
            before_views.append(str(run.get("id")))
        else:
            views += count

    if older:
        print(
            "check: note: `vw run` captures taken before the captures said what they show "
            f"(not checked for data), by run: {', '.join(older)}"
        )
    if before_views:
        print(
            "check: note: graphical smoke tests run before they showed views in sway "
            f"(no such picture expected), by run: {', '.join(before_views)}"
        )
    judged = [p for who, found in problems.items() if only is None or who in (SITE, only) for p in found]
    others = [p for who, found in problems.items() if only is not None and who not in (SITE, only) for p in found]
    if others:
        print(f"check: note: {len(others)} problem(s) of what other runs published, not judged for run {only}:")
        for p in others:
            print(f"check: note:   {p}")
    if judged:
        print(f"check: {len(judged)} problem(s):", file=sys.stderr)
        for p in judged:
            print(f"  {p}", file=sys.stderr)
        return 1
    print(
        f"check: ok, {len(html_files)} page(s), {links} local link(s)/image(s), "
        f"{len(runs)} run(s) in the history, {captures} showcase capture(s), "
        f"{views} view(s) in sway, {thumbs} thumbnail(s) shown" + films
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
