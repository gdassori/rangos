"""The film of a run on the report site (F69): what site/add_run.py takes of it, what
site/build.py shows and keeps, what site/check.py requires. Pure python3 stdlib.

test/ci-film.py makes the film at the end of the test job: one MP4 file (H.264) in the
report, and the object "film" in run.json. A run without that object was made before there
were films and is only named in a note.

  film: {format      2 (F80): the installed system in use on its own screen, at real speed
         file        "film.mp4", next to run.json
         bytes, sha256, seconds, width, height, fps
                     of that file, as the maker wrote and measured it
         render_seconds, encoder, notes
         items: [{kind "step", id, title (what the list on the page calls it), start
                  (seconds from the start of the film, in order)}]
         poster      {file "film-poster.png", next to run.json; part, the id of the entry it is
                  a picture of; bytes, sha256}: what the page shows before the film is played
                  (F100). Absent: the browser shows the first frame}
or, when the film could not be made, {format: 2, error: "<the reason>"}: the run is
published without a film and its page says why.

Format 1 (F69, F68) was the film of the text tests in their terminals and of the session of
the smoke test. No run makes it any more; the runs that have one keep it, with its page and
its checks, until they are too old for a film:

  film: {format 1, file, bytes, sha256, seconds, width, height, fps, render_seconds,
         encoder, notes as above
         speed, line_rate, idle_cap_s, real_seconds
                     how the time of the run became the time of the film
         desktop     "recording" or "pictures" of the smoke test; may be absent
         items: [{kind    "title", "test", "desktop" or "results"
                  start, title as above (a test: its command)
                  index   a test: its place in ci.tests, from 0
                  result  a test: "pass" or "fail", as in ci.tests
                  recording  a test whose terminal is not shown to its end: "missing" or
                          "cut"}]}

The film is kept for the latest FILM_RUNS runs (site/build.py deletes the file of an older
run; its page then says that the film is no longer kept). The gh-pages branch keeps in its
history every film ever pushed, whatever is deleted later: see README.md.

A page that shows a film carries one script, SEEK_SCRIPT below, byte for byte: it makes a
click on an entry of the list move the film to that entry. Without it each entry is still
a link to the film file at that second. site/check.py lets through exactly this script
and no other.
"""
import hashlib
import math
import os
import re
import shutil
import struct
import sys
import zlib

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import lib  # noqa: E402

FILM_NAME = "film.mp4"
POSTER_NAME = "film-poster.png"
PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"
FORMAT = 2
# The largest film the site takes (F80). A film over it is encoded again, coarser, by
# test/ci-film.py, and if that is not enough the run has no film and says so.
FILM_MAX_BYTES = 15 * 1024 * 1024
# The largest poster: one of 1280x800 is some 100 KiB.
POSTER_MAX_BYTES = 1024 * 1024
# The most bytes its picture may inflate to: 1280x800 is 3 MiB.
POSTER_MAX_PICTURE = 8 * 1024 * 1024
# Films are kept for this many of the latest runs, each with its poster: at most FILM_RUNS *
# FILM_MAX_BYTES (180 MiB) of films in the site as it is served.
FILM_RUNS = 12
# The most characters of a reason that a page shows (a reason can quote the report).
REASON_MAX = 300
# How far the duration in the file's header may be from the one the renderer recorded.
SECONDS_TOLERANCE = 0.5
# The kinds of entry in the list of a film, by its format.
KINDS = {1: ("title", "test", "desktop", "results"), 2: ("step",)}
# What the page says under a film of format 2. The second sentence names everything of it
# that an install does not bring (test/film-disk-guest.sh, test/qemu.py).
ABOUT = (
    "The installed system on its own screen, in one take at real speed: a virtual machine with a screen, a keyboard and "
    "a mouse, used from outside as a person would, from the passphrase of its disk to the login screen after the logout. "
    "The film is not a test and decides nothing."
)
FROM_TEST_DISK = (
    "The desktop is the one the installer brings when it is chosen. What an install does not bring yet and is on this "
    "test disk: the browser, the two views."
)
# Format 1: what the page calls the part of the graphical smoke test, by the "desktop" of the film.
DESKTOP_WORDS = {
    "pictures": "pictures of the graphical smoke test",
    "recording": "recording of the session of the graphical smoke test, at its own pace,",
}
# Format 1: what the list says next to a test by its "recording".
RECORDING_WORDS = {"missing": "no recording", "cut": "recording cut"}

CSS = """
.film video { width: 100%; height: auto; max-width: 1280px; display: block; background: #15171c;
  border: 1px solid var(--line); border-radius: 6px; }
.film ol { margin: 0.6rem 0 0; padding: 0; list-style: none; columns: 22rem auto; column-gap: 1.5rem;
  font-size: 0.92rem; }
.film li { break-inside: avoid; padding: 0.15rem 0; display: flex; gap: 0.5rem; align-items: baseline; }
.film li .at { font-variant-numeric: tabular-nums; color: var(--muted); min-width: 2.6rem; text-align: right; }
.film li a { overflow-wrap: anywhere; }
"""

SEEK_SCRIPT = """<script>
document.addEventListener("click", function (event) {
  var link = event.target.closest ? event.target.closest("a[data-film-t]") : null;
  var film = document.getElementById("film-video");
  if (!link || !film) { return; }
  event.preventDefault();
  film.currentTime = parseFloat(link.getAttribute("data-film-t"));
  film.play();
  film.scrollIntoView({ block: "nearest" });
});
</script>"""


def without_seek_script(content):
    """A page without the one script it may carry, for the check that forbids scripts."""
    return content.replace(SEEK_SCRIPT, "")


def is_number(value):
    """A number a page can show: no truth value, no infinity, no "not a number" (all of
    which the JSON of Python can hold), nothing beyond the range of a float."""
    try:
        return isinstance(value, (int, float)) and not isinstance(value, bool) and math.isfinite(value)
    except OverflowError:
        return False


def is_text(value):
    """A string with something in it that can be written to a page."""
    try:
        return isinstance(value, str) and bool(value.strip()) and bool(value.encode("utf-8"))
    except UnicodeEncodeError:  # half of a surrogate pair, which JSON can hold
        return False


def film_of(run):
    """The "film" object of a run, or None for a run made before there were films."""
    film = run.get("film")
    return film if isinstance(film, dict) else None


def items_of(film):
    items = film.get("items")
    return [i for i in items if isinstance(i, dict)] if isinstance(items, list) else []


# --- the MP4 file ---------------------------------------------------------------------------


def _boxes(data, start, end):
    """The boxes of data[start:end]: (type, start of the content, end of the box)."""
    pos = start
    while pos + 8 <= end:
        size, kind = struct.unpack(">I4s", data[pos : pos + 8])
        head = 8
        if size == 1:
            if pos + 16 > end:
                raise ValueError("a box header is cut short")
            size = struct.unpack(">Q", data[pos + 8 : pos + 16])[0]
            head = 16
        elif size == 0:
            size = end - pos
        if size < head or pos + size > end:
            raise ValueError(f"the box {kind!r} does not fit in its parent")
        yield kind, pos + head, pos + size
        pos += size


def _first(data, start, end, kind):
    for found, a, b in _boxes(data, start, end):
        if found == kind:
            return a, b
    return None


def mp4_info(path):
    """What the header of an MP4 file says: {seconds, width, height, codec, profile,
    faststart, bytes}. Raises ValueError with the reason when the file is not an MP4 a
    browser plays from a static site: no `ftyp`, no `moov`, no `mdat`, no video track, or
    a box that does not fit. Reads the boxes itself; ffprobe is not needed (the publish
    job has none)."""
    size = os.path.getsize(path)
    top = {}
    with open(path, "rb") as f:
        pos = 0
        first = None
        while pos + 8 <= size:
            f.seek(pos)
            head = f.read(16)
            length, kind = struct.unpack(">I4s", head[:8])
            if length == 1:
                if len(head) < 16:
                    raise ValueError("a box header is cut short")
                length = struct.unpack(">Q", head[8:16])[0]
            elif length == 0:
                length = size - pos
            if length < 8 or pos + length > size:
                raise ValueError(f"the box {kind!r} at byte {pos} does not fit in the file (cut short?)")
            first = first or kind
            top.setdefault(kind, (pos, length))
            pos += length
        if first != b"ftyp":
            raise ValueError("it does not start with an ftyp box: not an MP4 file")
        for kind in (b"moov", b"mdat"):
            if kind not in top:
                raise ValueError(f"it has no {kind.decode()} box")
        f.seek(top[b"moov"][0])
        moov = f.read(top[b"moov"][1])
    info = {"bytes": size, "faststart": top[b"moov"][0] < top[b"mdat"][0]}
    body = (8, len(moov))
    mvhd = _first(moov, *body, b"mvhd")
    if not mvhd:
        raise ValueError("its moov box has no mvhd")
    a = mvhd[0]
    if moov[a] == 1:
        timescale, duration = struct.unpack(">IQ", moov[a + 20 : a + 32])
    else:
        timescale, duration = struct.unpack(">II", moov[a + 12 : a + 20])
    if not timescale:
        raise ValueError("its time scale is zero")
    info["seconds"] = duration / timescale
    for kind, a, b in _boxes(moov, *body):
        if kind != b"trak":
            continue
        mdia = _first(moov, a, b, b"mdia")
        hdlr = mdia and _first(moov, *mdia, b"hdlr")
        if not hdlr or moov[hdlr[0] + 8 : hdlr[0] + 12] != b"vide":
            continue
        tkhd = _first(moov, a, b, b"tkhd")
        if tkhd:
            width, height = struct.unpack(">II", moov[tkhd[1] - 8 : tkhd[1]])
            info["width"], info["height"] = width >> 16, height >> 16
        minf = _first(moov, *mdia, b"minf")
        stbl = minf and _first(moov, *minf, b"stbl")
        stsd = stbl and _first(moov, *stbl, b"stsd")
        if stsd:
            for codec, ca, cb in _boxes(moov, stsd[0] + 8, stsd[1]):
                info["codec"] = codec.decode("latin-1")
                # A visual sample entry: 78 bytes of fields, then its own boxes.
                avcc = _first(moov, ca + 78, cb, b"avcC")
                if avcc:
                    info["profile"] = moov[avcc[0] + 1]
                break
        break
    if "codec" not in info:
        raise ValueError("it has no video track")
    return info


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def file_problems(path, film):
    """Why the file at path is not the film that `film` describes; [] when it is: an MP4
    with one H.264 video track of 8 bits and 4:2:0 (a profile up to High: every browser
    plays it), its index before its data (it starts to play before it is all there), of
    the recorded size, checksum, duration and frame size, within the bound."""
    try:
        info = mp4_info(path)
    except OSError as e:
        return [f"cannot be read: {e.strerror}"]
    except (ValueError, struct.error, IndexError) as e:
        return [f"is not a playable MP4: {e}"]
    problems = []
    if info["bytes"] > FILM_MAX_BYTES:
        problems.append(f"is {info['bytes']} bytes, more than the bound of {FILM_MAX_BYTES}")
    if info.get("codec") != "avc1" or info.get("profile", 255) > 100:
        problems.append(
            f"is not H.264 of a profile up to High (codec {info.get('codec')!r}, profile {info.get('profile')!r})"
        )
    if not info["faststart"]:
        problems.append("has its index after its data (no faststart)")
    if not info["seconds"] > 0:
        problems.append("has no duration")
    if film.get("bytes") != info["bytes"]:
        problems.append(f"is {info['bytes']} bytes, the run recorded {film.get('bytes')!r}")
    elif film.get("sha256") != sha256(path):
        problems.append("does not have the checksum the run recorded")
    stated = film.get("seconds")
    if not is_number(stated) or abs(stated - info["seconds"]) > SECONDS_TOLERANCE:
        problems.append(f"lasts {info['seconds']:.2f} s by its header, the run recorded {stated!r}")
    if (film.get("width"), film.get("height")) != (info.get("width"), info.get("height")):
        problems.append(
            f"is {info.get('width')}x{info.get('height')} by its header, the run recorded "
            f"{film.get('width')!r}x{film.get('height')!r}"
        )
    return problems


def item_problems(run, film):
    """Why the list of the film does not go with the run: a format that is not known; an
    entry that is not of a kind of its format or has no title; a start that is not a number,
    is negative, goes back or lies outside the film. In a film of format 1 also a test of the
    table without its entry, entries of the tests out of their order, or one with another
    name or result than its test."""
    kinds = KINDS.get(film.get("format") if is_number(film.get("format")) else None)
    if not kinds:
        return [f"the film is of a format that is not known: {film.get('format')!r}"]
    items = film.get("items")
    if not isinstance(items, list) or not items or not all(isinstance(i, dict) for i in items):
        return ["the film has no list of entries"]
    problems = []
    seconds = film.get("seconds") if is_number(film.get("seconds")) else 0
    tests = lib.dig(run, "ci", "tests")
    tests = [t for t in tests if isinstance(t, dict)] if isinstance(tests, list) else []
    last = 0.0
    for n, item in enumerate(items, 1):
        start = item.get("start")
        if item.get("kind") not in kinds or not is_text(item.get("title")):
            problems.append(f"entry {n} of the film has no kind or no title")
        if not is_number(start) or start < last or start >= seconds:
            problems.append(
                f"entry {n} of the film starts at {start!r}: not in order, or outside its {seconds} seconds"
            )
        else:
            last = start
        if "recording" in item and (item["recording"] not in tuple(RECORDING_WORDS) or item.get("kind") != "test"):
            problems.append(f"entry {n} of the film says of a recording {item['recording']!r}")
        if item.get("kind") != "test" and ("result" in item or "index" in item):
            problems.append(f"entry {n} of the film has a result or an index and is not a test")
    if "test" not in kinds:
        return problems
    entries = [i for i in items if i.get("kind") == "test"]
    shown = [i.get("index") for i in entries]
    if shown != list(range(len(tests))):
        problems.append(
            f"the film has entries for the tests {shown}, the table of the run has "
            f"{len(tests)} test(s): every test must have its entry, in order"
        )
        return problems
    for n, (item, test) in enumerate(zip(entries, tests), 1):
        if item.get("title") != test.get("cmd"):
            problems.append(f"the entry of test {n} in the film is not named after its test")
        result = "pass" if test.get("result") == "pass" else "fail"
        if item.get("result") != result:
            problems.append(
                f"the film says {item.get('result')!r} of test {n}, the table of the run says {result!r}"
            )
    return problems


def film_problems(run, film, path):
    """Everything that is wrong with the film of a run: what run.json says of it, then the
    file at path; [] for a film the site takes. The one judge of a film: test/ci-film.py
    asks it of the film it made, site/add_run.py before it takes one from a report, and
    site/check.py of the films in the site, so that what the checker would refuse never
    gets there."""
    problems = []
    if film.get("file") != FILM_NAME:
        problems.append(f"the run names a film file {film.get('file')!r}, not {FILM_NAME}")
    return problems + item_problems(run, film) + [f"{FILM_NAME} {p}" for p in file_problems(path, film)]


def png_problem(data, width, height):
    """Why `data` is not a whole PNG of that size as test/ci-film.py writes one (three colours
    of 8 bits, not interlaced), which every reader shows; "" when it is: each chunk is of its
    length and has its checksum, the header is the first and the end the last, and the data
    between them inflates to exactly the rows of the picture."""
    if not data.startswith(PNG_SIGNATURE):
        return "is not a PNG"
    pos, chunks = len(PNG_SIGNATURE), []
    while pos < len(data):
        if pos + 12 > len(data):
            return "is not a whole PNG: a chunk is cut short"
        length, kind = struct.unpack(">I4s", data[pos : pos + 8])
        end = pos + 8 + length
        if end + 4 > len(data):
            return f"is not a whole PNG: the chunk {kind!r} is cut short"
        if zlib.crc32(data[pos + 4 : end]) != struct.unpack(">I", data[end : end + 4])[0]:
            return f"is not a whole PNG: the chunk {kind!r} does not have its checksum"
        chunks.append((kind, data[pos + 8 : end]))
        pos = end + 4
    kinds = [kind for kind, _ in chunks]
    if len(kinds) < 3 or kinds != [b"IHDR"] + [b"IDAT"] * (len(kinds) - 2) + [b"IEND"] or len(chunks[0][1]) != 13 or chunks[-1][1]:
        return f"is not a PNG of a header, a picture and an end: {b' '.join(kinds[:8]).decode('latin-1')!r}"
    if chunks[0][1][:8] != struct.pack(">II", width, height):
        return "is not of the size of the film"
    if chunks[0][1][8:] != bytes([8, 2, 0, 0, 0]):
        return "is not a PNG of three colours of 8 bits, not interlaced"
    row = 1 + width * 3
    if height * row > POSTER_MAX_PICTURE:
        return f"has a picture of {height * row} bytes, more than the bound of {POSTER_MAX_PICTURE}"
    inflate = zlib.decompressobj()
    try:
        rows = inflate.decompress(b"".join(content for _, content in chunks[1:-1]), height * row + 1)
    except zlib.error:
        return "is not a whole PNG: its picture does not inflate"
    if len(rows) != height * row or not inflate.eof or inflate.unused_data or max(rows[::row]) > 4:
        return "is not a whole PNG: its picture is not that of its size"
    return ""


def poster_problems(film, path):
    """Why the file at path is not the poster that `film` describes; [] when it is: a whole PNG
    (png_problem) of the size of the film, with the recorded size and checksum, within the bound, of a part
    the film has."""
    poster = film.get("poster")
    if not isinstance(poster, dict) or poster.get("file") != POSTER_NAME:
        return [f"the run names no poster file {POSTER_NAME}"]
    if poster.get("part") not in [i.get("id") for i in items_of(film) if is_text(i.get("id"))]:
        return [f"the poster is of a part that the film does not have: {poster.get('part')!r}"]
    if not os.path.isfile(path) or os.path.islink(path):
        return [f"{POSTER_NAME} is missing"]
    size = os.path.getsize(path)
    if size > POSTER_MAX_BYTES:
        return [f"{POSTER_NAME} is {size} bytes, more than the bound of {POSTER_MAX_BYTES}"]
    if poster.get("bytes") != size or poster.get("sha256") != sha256(path):
        return [f"{POSTER_NAME} is not the file the run recorded"]
    with open(path, "rb") as f:
        data = f.read()
    size = film.get("width"), film.get("height")
    if not all(isinstance(n, int) and 0 < n < 1 << 16 for n in size):
        return ["the film the poster is of has no size"]
    problem = png_problem(data, *size)
    return [f"{POSTER_NAME} {problem}"] if problem else []


# --- site/add_run.py ------------------------------------------------------------------------


def copy_film(run, report_dir, dest):
    """Takes the film of a report into the run's directory. Returns the files taken. A run
    whose film is not in the report, or is one that site/check.py would refuse
    (film_problems), is published without it: its "film" becomes the reason, so that the
    page says it and the checker sees it. The film is optional, the report is not; and a
    film whose poster is wrong is published without the poster."""
    film = film_of(run)
    if film is None or is_text(film.get("error")):
        return []
    src = os.path.join(report_dir, FILM_NAME)
    if film.get("error"):
        problems = ["the report says that there is none, without a reason"]
    elif not os.path.isfile(src) or os.path.islink(src):
        problems = [f"the report has no {FILM_NAME}"]
    else:
        problems = film_problems(run, film, src)
    if problems:
        for problem in problems:
            print(f"add_run: no film: {problem}", file=sys.stderr)
        reason = problems[0] if len(problems[0]) <= REASON_MAX else problems[0][:REASON_MAX] + "..."
        run["film"] = {"format": FORMAT, "error": f"it did not reach the site: {reason}"}
        return []
    shutil.copyfile(src, os.path.join(dest, FILM_NAME))
    if "poster" not in film:
        return [FILM_NAME]
    src = os.path.join(report_dir, POSTER_NAME)
    problems = poster_problems(film, src)
    if problems:
        print(f"add_run: no poster of the film: {problems[0]}", file=sys.stderr)
        del film["poster"]
        return [FILM_NAME]
    shutil.copyfile(src, os.path.join(dest, POSTER_NAME))
    return [FILM_NAME, POSTER_NAME]


# --- site/build.py --------------------------------------------------------------------------


def prune(site_root, runs):
    """Deletes the film, and its poster, of every run beyond the latest FILM_RUNS (runs: newest
    first)."""
    for run in runs[FILM_RUNS:]:
        for name, what in ((FILM_NAME, "film"), (POSTER_NAME, "poster of the film")):
            path = os.path.join(site_root, "runs", str(run.get("id")), name)
            if os.path.isfile(path):
                os.remove(path)
                print(f"build: removed the {what} of run {run.get('id')} (beyond the latest {FILM_RUNS})")


def clock(seconds):
    seconds = int(seconds)
    return f"{seconds // 60}:{seconds % 60:02d}"


def about_tests(film):
    """What the page says under a film of format 1."""
    facts = []
    if is_number(film.get("seconds")):
        facts.append(f"{lib.fmt_duration(film['seconds'])} of film")
    if is_number(film.get("real_seconds")):
        facts.append(f"for {lib.fmt_duration(film['real_seconds'])} of tests")
    how = []
    if is_number(film.get("idle_cap_s")):
        how.append(f"every silence is cut to {film['idle_cap_s']:g}&nbsp;s")
    if is_number(film.get("speed")):
        how.append(f"the rest runs {film['speed']:g} times faster")
    if is_number(film.get("line_rate")):
        how.append(f"at most {film['line_rate']:g} lines of output appear per second")
    return (
        "Every test of the list in the terminal it ran in, as it drew it, then the "
        f"{DESKTOP_WORDS.get(str(film.get('desktop')), DESKTOP_WORDS['pictures'])} and the table of the results. "
        f"Not in real time: {' '.join(facts)}{'; ' if facts and how else ''}{', '.join(how)}. "
        "An entry of the list moves the film to its start."
    )


def section(site_root, run, rel=""):
    """The film of a run for a page; rel is the path from the page to the run's directory.
    "" for a run made before there were films."""
    film = film_of(run)
    if film is None:
        return ""
    body = '<section class="film"><h3 id="film">Film of the run</h3>'
    if film.get("error"):
        return body + f'<p>The film of this run could not be made: {lib.esc(film["error"])}</p></section>'
    path = os.path.join(site_root, "runs", str(run.get("id")), FILM_NAME)
    if not os.path.isfile(path):
        return body + (
            f'<p class="muted">The film of this run is no longer kept: films are kept for the '
            f"latest {FILM_RUNS} runs.</p></section>"
        )
    src = f"{rel}{FILM_NAME}"
    width = film.get("width") if isinstance(film.get("width"), int) else 1280
    height = film.get("height") if isinstance(film.get("height"), int) else 720
    poster = f' poster="{lib.esc(rel + POSTER_NAME)}"' if "poster" in film else ""
    body += (
        f'<video id="film-video" controls preload="metadata" width="{width}" height="{height}" '
        f'src="{lib.esc(src)}"{poster}></video>'
    )
    body += f"<p>{about_tests(film)}</p>" if film.get("format") == 1 else f"<p>{ABOUT} {FROM_TEST_DISK}</p>"
    entries = ""
    for item in items_of(film):
        if not is_number(item.get("start")):
            continue
        title = lib.esc(item.get("title", "?"))
        if item.get("kind") == "test":
            title = f"<code>{title}</code>"
        result = ""
        if item.get("result") in ("pass", "fail"):
            result = " " + lib.status_span(item["result"] == "pass")
        if item.get("recording") in tuple(RECORDING_WORDS):
            result += f' <span class="muted">({RECORDING_WORDS[item["recording"]]})</span>'
        entries += (
            f'<li><span class="at">{clock(item["start"])}</span><span>'
            f'<a href="{lib.esc(src)}#t={item["start"]:g}" data-film-t="{item["start"]:g}">{title}</a>'
            f"{result}</span></li>"
        )
    return body + f"<ol>{entries}</ol>{SEEK_SCRIPT}</section>"


# --- site/check.py --------------------------------------------------------------------------


def check_run(site_root, run, kept, pages, problems):
    """Checks the film of one run. kept: the run is one of the latest FILM_RUNS. pages:
    [(path, content)] that show the run. Returns what there is to say of it: "old" (a run
    made before there were films), "none" (no film, with its reason), "gone" (no longer
    kept) or "film"."""
    rid = str(run.get("id"))
    where = os.path.join(site_root, "runs", rid, "run.json")
    path = os.path.join(site_root, "runs", rid, FILM_NAME)
    film = film_of(run)
    poster = os.path.join(site_root, "runs", rid, POSTER_NAME)
    if os.path.exists(poster) and not (film and "poster" in film and os.path.isfile(path)):
        problems.append(f"{poster}: a poster of a film that is not there, or that says it has none")
    if film is None:
        if os.path.exists(path):
            problems.append(f"{path}: a film of a run whose run.json has no \"film\"")
        return "old"
    for page, content in pages:
        if 'id="film"' not in content:
            problems.append(f"{page}: the film of run {rid} has no section")
    if film.get("error"):
        if not is_text(film["error"]):
            problems.append(f"{where}: run {rid} has no film and gives no reason")
        if os.path.exists(path):
            problems.append(f"{path}: a film of a run that says it has none ({film['error']!r})")
        for page, content in pages:
            if "could not be made" not in content:
                problems.append(f"{page}: does not say that the film of run {rid} could not be made")
        return "none"
    if not os.path.isfile(path):
        if kept:
            problems.append(
                f"{path}: missing, although run {rid} records a film and is one of the latest "
                f"{FILM_RUNS} runs (a run without a film must give the reason)"
            )
        return "gone"
    if not kept:
        problems.append(f"{path}: a film kept beyond the latest {FILM_RUNS} runs")
    problems += [f"{where}: run {rid}: {p}" for p in film_problems(run, film, path)]
    if "poster" in film:
        problems += [f"{where}: run {rid}: {p}" for p in poster_problems(film, poster)]
    for page, content in pages:
        if '<video id="film-video" controls preload="metadata"' not in content:
            problems.append(f"{page}: the film of run {rid} is not shown")
        if ("poster" in film) != (f'{POSTER_NAME}"></video>' in content):
            problems.append(f"{page}: the film of run {rid} is shown without its poster, or with one it does not have")
        if SEEK_SCRIPT not in content:
            problems.append(f"{page}: the list of the film of run {rid} has no way to move the film")
        for item in items_of(film):
            if is_number(item.get("start")) and f'data-film-t="{item["start"]:g}"' not in content:
                problems.append(f"{page}: the entry {item.get('title')!r} of the film of run {rid} is not listed")
    return "film"


def check_site(site_root, runs, contents, problems):
    """Checks the films of every run (runs: newest first; contents: {page path: html};
    problems: {run id: what is wrong with it}, which has a list for every id asked for).
    Returns (the words for the last line of the check, notes to print)."""
    index = os.path.join(site_root, "index.html")
    counts = {"old": [], "none": [], "gone": [], "film": []}
    latest = ""
    for i, run in enumerate(runs):
        rid = str(run.get("id"))
        page = os.path.join(site_root, "runs", rid, "index.html")
        pages = [(p, contents[p]) for p in ([page] + ([index] if i == 0 else [])) if p in contents]
        state = check_run(site_root, run, i < FILM_RUNS, pages, problems[rid])
        counts[state].append(rid)
        film = film_of(run)
        if i == 0 and state == "film":
            latest = (
                f"; film of run {rid}: {film.get('seconds')} s, {film.get('bytes')} bytes, "
                f"{film.get('width')}x{film.get('height')}, {len(items_of(film))} entries, "
                f"sha256 {str(film.get('sha256'))[:16]}"
            )
        elif i == 0 and state == "none":
            latest = f"; run {rid} has no film ({film['error']})"
    notes = []
    if counts["old"]:
        notes.append(f"runs made before there were films (none expected): {', '.join(counts['old'])}")
    if counts["gone"]:
        notes.append(f"runs whose film is no longer kept (the latest {FILM_RUNS} keep theirs): {', '.join(counts['gone'])}")
    if counts["none"]:
        notes.append(f"runs published without a film, with the reason: {', '.join(counts['none'])}")
    return f", {len(counts['film'])} film(s)" + latest, notes
