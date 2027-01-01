"""The checks of site/test.py on the film of a run (F69, F80): site/add_run.py -> site/pages
-> site/check.py on made-up reports. Run by site/test.py (run(tmp, check, py, build)); needs no
VM, no encoder and no player: the films here are MP4 files written box by box, as large
as their headers, which is all the site reads of a film.

Checks 1 to 5 run on a film of format 1, which the site has of older runs and has the longer
list; what it is made of besides that list is the same in both.

  1. A report with a film: film.mp4 reaches the run's directory and a file the report has
     besides (casts/) does not; the page of the run, and index.html for the latest run,
     show the film in a <video controls preload="metadata"> served from the site, with
     the list of its entries, each a link that carries its second; site/check.py accepts
     the site and its last line names the film.
  2. site/check.py refuses: a film that is missing, cut short, not an MP4, with its index
     after its data, of another codec, of another duration, size or checksum than the run
     recorded, or over the bound; every fault of the list of its entries (WRONG_LISTS: a
     time that is no number, negative, out of order or outside the film, an entry of no
     known kind or without a name, a test without its entry, or with another name or
     result than in the table of the run); a film next to a run that says it has none, a run without
     a film that gives no reason; a page with any other script.
  3. A run whose film could not be made is published without it: the page says so with
     the reason and site/check.py accepts it. So is a run whose report names a film that
     is not in it, or is one site/check.py would refuse, by its file or by its list, each
     fault of 2 in turn: site/add_run.py records why, the rest of the report is published,
     site/check.py accepts the site, and the files of the run before it do not change.
  4. A run made before there were films is accepted and named in a note.
  5. Films are kept for the latest FILM_RUNS runs: site/pages deletes the film of an
     older run, whose page then says that it is no longer kept; site/check.py accepts
     that, names those runs, and refuses a film kept beyond them.
  6. A film of format 2, the installed system in use: it stands on the page before
     everything else of the run, with its parts as links; the page says that it is at real
     speed and what of it an install does not bring; site/check.py accepts it next to a film
     of format 1 of the run before, and refuses faults of its list and a format it does not
     know.
  7. The poster of a film (F100) is published and shown with it; one that is wrong is left
     out and the film is published all the same; site/check.py refuses a site whose poster
     is missing, is another file, comes from elsewhere or belongs to no film.
"""
import hashlib
import html
import json
import os
import shutil
import struct
import zlib

import film

RECORDING_MARK = "RECORDING-MARKER-7c3d"
# What the page must say under a film of format 2: what it is, and what of it an install does
# not bring.
ABOUT = (
    "The installed system on its own screen, in one take at real speed: a virtual machine with a screen, a keyboard and "
    "a mouse, used from outside as a person would, from the passphrase of its disk to the login screen after the logout. "
    "The film is not a test and decides nothing."
)
FROM_TEST_DISK = (
    "The desktop is the one the installer brings when it is chosen. What an install does not bring yet and is on this "
    "test disk: the browser, the two views."
)


def box(kind, *parts):
    data = b"".join(parts)
    return struct.pack(">I4s", 8 + len(data), kind) + data


def mp4(seconds=20.0, width=1280, height=720, codec=b"avc1", profile=100, faststart=True, padding=64):
    """An MP4 file of headers only: what a film says of itself, and `padding` bytes where
    its pictures would be."""
    timescale = 1000
    mvhd = box(b"mvhd", struct.pack(">IIIII", 0, 0, 0, timescale, int(seconds * timescale)), b"\0" * 80)
    tkhd = box(b"tkhd", b"\0" * 76, struct.pack(">II", width << 16, height << 16))
    hdlr = box(b"hdlr", struct.pack(">II4s", 0, 0, b"vide"), b"\0" * 13)
    avcc = box(b"avcC", bytes([1, profile, 0, 31]))
    entry = box(codec, b"\0" * 78, avcc)
    stsd = box(b"stsd", struct.pack(">II", 0, 1), entry)
    trak = box(b"trak", tkhd, box(b"mdia", hdlr, box(b"minf", box(b"stbl", stsd))))
    moov = box(b"moov", mvhd, trak)
    ftyp = box(b"ftyp", b"isom", struct.pack(">I", 512), b"isomiso2avc1mp41")
    mdat = box(b"mdat", b"\0" * padding)
    return ftyp + (moov + mdat if faststart else mdat + moov)


def chunk(kind, data=b""):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))


def png(width=1280, height=720, rows=None, form=(8, 2, 0, 0, 0), parts=1):
    """A whole PNG file, dark all over; rows: other data in place of its picture; parts: in so
    many chunks."""
    data = zlib.compress(b"\0" * (height * (1 + width * 3)) if rows is None else rows)
    step = -(-len(data) // parts)
    return (film.PNG_SIGNATURE + chunk(b"IHDR", struct.pack(">II", width, height) + bytes(form))
            + b"".join(chunk(b"IDAT", data[i : i + step]) for i in range(0, len(data), step)) + chunk(b"IEND"))


TESTS = [
    {"cmd": "test/showcase.sh", "result": "pass", "seconds": 30, "ok": 40, "fail": 0},
    {"cmd": "test/other.sh --with <an option>", "result": "fail", "seconds": 1, "ok": 0, "fail": 1},
]


def meta(data, seconds=20.0):
    """The "film" of run.json for the file `data`."""
    import hashlib

    return {
        "format": 1, "file": "film.mp4", "bytes": len(data), "sha256": hashlib.sha256(data).hexdigest(),
        "seconds": seconds, "width": 1280, "height": 720, "fps": 10, "speed": 8.0, "line_rate": 30.0,
        "idle_cap_s": 1.0, "real_seconds": 1284.0, "render_seconds": 40.0, "encoder": "an encoder", "notes": [],
        "items": [
            {"kind": "title", "title": "What this film is", "start": 0.0},
            {"kind": "test", "index": 0, "title": TESTS[0]["cmd"], "result": "pass", "start": 4.0},
            {"kind": "test", "index": 1, "title": TESTS[1]["cmd"], "result": "fail", "start": 9.5},
            {"kind": "desktop", "title": "Graphical smoke test (test/smoke-desktop.sh)", "start": 12.25},
            {"kind": "results", "title": "Results", "start": 14.0},
        ],
    }


def entry(n, **fields):
    """A change of run["film"]: these fields of the entry in place n."""
    def change(film):
        film["items"][n].update(fields)
    return change


def without(n, field):
    def change(film):
        del film["items"][n][field]
    return change


def put(field, value):
    def change(film):
        film[field] = value
    return change


# What can be wrong with the list of a film whose file is right: (what, the words of the
# reason, the change of "film" in run.json). The film is 20 seconds long.
WRONG_LISTS = [
    ("one time after the end of the film", "entry 5 of the film starts at 20.25: not in order, or outside its 20.0 seconds",
     entry(4, start=20.25)),
    ("an entry that starts where the film ends", "entry 5 of the film starts at 20.0", entry(4, start=20.0)),
    ("entries out of order", "entry 3 of the film starts at 3.0", entry(2, start=3.0)),
    ("a negative time", "entry 1 of the film starts at -1.0", entry(0, start=-1.0)),
    ("a time that is text", "entry 2 of the film starts at '4.0'", entry(1, start="4.0")),
    ("a time that is a truth value", "entry 2 of the film starts at True", entry(1, start=True)),
    ("a time that is not a number (NaN)", "entry 2 of the film starts at nan", entry(1, start=float("nan"))),
    ("an entry without a time", "entry 2 of the film starts at None", without(1, "start")),
    ("an entry of an unknown kind", "entry 4 of the film has no kind or no title", entry(3, kind="advert")),
    ("an entry whose kind is a list", "entry 4 of the film has no kind or no title", entry(3, kind=["desktop"])),
    ("an entry without a name", "entry 5 of the film has no kind or no title", entry(4, title=" ")),
    ("an entry whose name no page can hold", "entry 5 of the film has no kind or no title", entry(4, title="\ud800")),
    ("a test under another name", "the entry of test 1 in the film is not named after its test",
     entry(1, title="test/another.sh")),
    ("a test with another result than in the run", "the film says 'pass' of test 2, the table of the run says 'fail'",
     entry(2, result="pass")),
    ("a test without a result", "the film says None of test 1", without(1, "result")),
    ("a test of the table without its entry", "every test must have its entry", lambda film: film["items"].pop(2)),
    ("two tests in each other's place", "entries for the tests [1, 0]", lambda film: (
        film["items"][1].update(index=1), film["items"][2].update(index=0))),
    ("a result on an entry that is no test", "has a result or an index and is not a test", entry(4, result="pass")),
    ("an unknown word on a recording", "says of a recording ['cut']", entry(1, recording=["cut"])),
    ("no list at all", "has no list of entries", put("items", None)),
    ("a list that holds something else than entries", "has no list of entries", lambda film: film["items"].append("Results")),
    ("another file name", "names a film file '../film.mp4'", put("file", "../film.mp4")),
]


def make_report(tmp, name, data=None, change=None):
    """A report as the test job uploads it: run.json with a film, film.mp4, the
    recordings, a showcase. change(run, report) alters it."""
    report = os.path.join(tmp, f"report-{name}")
    os.makedirs(os.path.join(report, "casts"))
    os.makedirs(os.path.join(report, "showcase"))
    data = mp4() if data is None else data
    with open(os.path.join(report, "film.mp4"), "wb") as f:
        f.write(data)
    for cast in ("index.json", "01.cast", "02.cast"):
        with open(os.path.join(report, "casts", cast), "w", encoding="utf-8") as f:
            f.write(RECORDING_MARK + "\n")
    with open(os.path.join(report, "showcase", "rang-help.txt"), "w", encoding="utf-8") as f:
        f.write("usage: rang <verb>\n")
    with open(os.path.join(report, "showcase", "index.json"), "w", encoding="utf-8") as f:
        json.dump({"captures": [{"id": "rang-help", "title": "rang", "command": "rang --help", "kind": "text",
                                 "file": "rang-help.txt", "exit_status": 0}]}, f)
    run = {"commit": "0" * 40, "date": "2026-12-25T10:00:00Z", "pass": False, "steps": {}, "images": {},
           "ci": {"branch": "main", "tests": TESTS}, "film": meta(data)}
    if change:
        change(run, report)
    with open(os.path.join(report, "run.json"), "w", encoding="utf-8") as f:
        json.dump(run, f)
    return report


def files_under(path):
    out = []
    for base, _, names in os.walk(path):
        out += [os.path.relpath(os.path.join(base, n), path) for n in names]
    return sorted(out)


def run(tmp, check, py, build):
    def site_of(name, reports, after=None):
        """A site with the runs [(id, report)], built and checked. after(site) alters the
        site between the build and the check. Returns (site, the add_run results, the
        check result)."""
        site = os.path.join(tmp, f"film-site-{name}")
        shutil.rmtree(site, ignore_errors=True)
        os.makedirs(site)
        added = [py("site/add_run.py", site, run_id, report) for run_id, report in reports]
        build(site)
        if after:
            after(site)
        return site, added, py("site/check.py", site)

    def refused(desc, *words, data=None, change=None, after=None):
        """check.py refuses the site of one run made with data/change/after, naming <words>."""
        _, _, r = site_of("bad", [("600", make_report(tmp, "bad", data, change))], after)
        shutil.rmtree(os.path.join(tmp, "report-bad"))
        check(f"film: {desc}: check.py refuses", r.returncode == 1 and all(w in r.stderr for w in words),
              r.stdout.strip()[-200:] + r.stderr.strip()[-400:])

    # 1. A report with a film.
    report = make_report(tmp, "good")
    site, added, r = site_of("good", [("600", report)])
    run_dir = os.path.join(site, "runs", "600")
    check("film: film.mp4 reaches the run's directory, the recordings do not",
          files_under(run_dir) == ["film.mp4", "index.html", "run.json", "showcase/index.json", "showcase/rang-help.txt"]
          and "film.mp4" in added[0].stdout and "not published (not in the list of report files): casts/01.cast" in added[0].stderr,
          str(files_under(run_dir)) + added[0].stdout + added[0].stderr)
    hits = [rel for rel in files_under(site) if RECORDING_MARK.encode() in open(os.path.join(site, rel), "rb").read()]
    check("film: nothing of a recording is in any file of the site", hits == [], str(hits))
    with open(os.path.join(run_dir, "index.html"), encoding="utf-8") as f:
        page = f.read()
    with open(os.path.join(site, "index.html"), encoding="utf-8") as f:
        index = f.read()
    video = '<video id="film-video" controls preload="metadata" width="1280" height="720" src="{}film.mp4"></video>'
    check("film: the page of the run shows it in a video element served from the site, above the numbers of the run",
          video.format("") in page and page.index('id="film"') < page.index('class="facts"') and "://" not in video)
    check("film: index.html shows the film of the latest run", video.format("runs/600/") in index)
    check("film: every entry is listed with its time, as a link that carries its second",
          all(f'<a href="film.mp4#t={t}" data-film-t="{t}">' in page for t in ("0", "4", "9.5", "12.25", "14"))
          and '<span class="at">0:09</span>' in page
          and "<code>test/other.sh --with &lt;an option&gt;</code></a> <span class=\"fail\">fail</span>" in page
          and '<a href="runs/600/film.mp4#t=9.5" data-film-t="9.5">' in index, page[page.find("<ol>"):][:600])
    check("film: the page says that it is not in real time, and how",
          "Not in real time" in page and "20&nbsp;s of film" in page and "21&nbsp;min&nbsp;24&nbsp;s of tests" in page
          and "cut to 1&nbsp;s" in page and "8 times faster" in page and "30 lines" in page)
    check("film: the page carries the one script that moves the film, once", page.count("<script") == 1
          and film.SEEK_SCRIPT in page)
    check("film: check.py accepts the site, and its last line names the film",
          r.returncode == 0 and "1 film(s); film of run 600: 20.0 s, " in r.stdout
          and f"{len(mp4())} bytes, 1280x720, 5 entries, sha256 " in r.stdout, r.stdout.strip() + r.stderr.strip())

    shown = {}
    for what in ("recording", "pictures"):
        def session(run, report, what=what):
            run["film"]["desktop"] = what
            with open(os.path.join(report, "desktop.mkv"), "w", encoding="utf-8") as f:
                f.write(RECORDING_MARK + "\n")

        site, added, r = site_of(what, [("600", make_report(tmp, what, change=session))])
        with open(os.path.join(site, "runs", "600", "index.html"), encoding="utf-8") as f:
            shown[what] = (r.returncode, "desktop.mkv" in files_under(os.path.join(site, "runs", "600")), f.read())
    check("film: the page says whether the graphical session is shown as its recording or as its pictures; the recording "
          "itself is not published",
          all(rc == 0 and not published for rc, published, _ in shown.values())
          and "recording of the session of the graphical smoke test" in shown["recording"][2]
          and "pictures of the graphical smoke test" in shown["pictures"][2]
          and "pictures of the graphical smoke test" not in shown["recording"][2]
          and "pictures of the graphical smoke test" in page, str([v[:2] for v in shown.values()]))

    # 2. What check.py refuses.
    def gone(site):
        os.remove(os.path.join(site, "runs", "600", "film.mp4"))

    refused("a film that is missing", "film.mp4: missing", "must give the reason", after=gone)

    def cut_short(site):
        path = os.path.join(site, "runs", "600", "film.mp4")
        with open(path, "rb") as f:
            data = f.read()
        with open(path, "wb") as f:
            f.write(data[: len(data) - 40])

    refused("a film cut short", "not a playable MP4", "does not fit in the file", after=cut_short)

    def not_a_film(site):
        with open(os.path.join(site, "runs", "600", "film.mp4"), "wb") as f:
            f.write(b"<html>not found</html>\n" * 20)

    refused("a file that is not an MP4", "not a playable MP4", after=not_a_film)

    refused("a film of another size than the run recorded", "the run recorded", after=lambda s: open(
        os.path.join(s, "runs", "600", "film.mp4"), "ab").write(b"\0\0\0\x08free"))
    refused("a film with other bytes than the run recorded", "does not have the checksum", after=lambda s: open(
        os.path.join(s, "runs", "600", "film.mp4"), "wb").write(mp4()[:-1] + b"\1"))

    def into_site(data):
        """Puts the file `data` in place of the film with the run's own description of it
        (size and checksum right): what is wrong is in the file."""
        def after(site):
            path = os.path.join(site, "runs", "600")
            with open(os.path.join(path, "film.mp4"), "wb") as f:
                f.write(data)
            with open(os.path.join(path, "run.json"), encoding="utf-8") as f:
                run = json.load(f)
            run["film"] = meta(data)
            with open(os.path.join(path, "run.json"), "w", encoding="utf-8") as f:
                json.dump(run, f)
        return after

    refused("a film with its index after its data", "no faststart", after=into_site(mp4(faststart=False)))
    refused("a film of another codec", "not H.264", after=into_site(mp4(codec=b"hvc1")))
    refused("a film of a profile browsers do not all play", "not H.264 of a profile up to High",
            after=into_site(mp4(profile=244)))
    refused("a film that lasts another time than the run recorded", "lasts 31.00 s by its header",
            after=into_site(mp4(seconds=31.0)))
    refused("a film of another frame size than the run recorded", "640x360 by its header",
            after=into_site(mp4(width=640, height=360)))
    refused("a film over the bound", "more than the bound", after=into_site(mp4(padding=film.FILM_MAX_BYTES)))

    def change_film(change):
        """Changes "film" of the published run.json: what is wrong is only in the site."""
        def after(site):
            path = os.path.join(site, "runs", "600", "run.json")
            with open(path, encoding="utf-8") as f:
                run = json.load(f)
            change(run["film"])
            with open(path, "w", encoding="utf-8") as f:
                json.dump(run, f)
        return after

    for what, words, change in WRONG_LISTS:
        refused(what, words, after=change_film(change))

    def says_none(site):
        path = os.path.join(site, "runs", "600", "run.json")
        with open(path, encoding="utf-8") as f:
            run = json.load(f)
        run["film"] = {"format": 1, "error": "REASON"}
        with open(path, "w", encoding="utf-8") as f:
            json.dump(run, f)
        build(site)

    refused("a film next to a run that says it has none", "a film of a run that says it has none", after=says_none)

    def no_reason(site):
        os.remove(os.path.join(site, "runs", "600", "film.mp4"))
        path = os.path.join(site, "runs", "600", "run.json")
        with open(path, encoding="utf-8") as f:
            run = json.load(f)
        run["film"] = {"format": 1, "error": " "}
        with open(path, "w", encoding="utf-8") as f:
            json.dump(run, f)

    refused("a run without a film that gives no reason", "gives no reason", after=no_reason)

    def other_script(site):
        path = os.path.join(site, "runs", "600", "index.html")
        with open(path, encoding="utf-8") as f:
            page = f.read()
        with open(path, "w", encoding="utf-8") as f:
            f.write(page.replace("film.play();", "film.play(); fetch('https://elsewhere.invalid/');"))

    refused("a page whose script is not the one of the site, byte for byte", "<script", after=other_script)

    # 3. A run without a film, with the reason.
    def could_not(run, report):
        run["film"] = {"format": 1, "error": "REASON-OF-THE-RENDERER <no fonts>"}
        os.remove(os.path.join(report, "film.mp4"))

    site, added, r = site_of("none", [("600", make_report(tmp, "none", change=could_not))])
    with open(os.path.join(site, "runs", "600", "index.html"), encoding="utf-8") as f:
        page = f.read()
    check("film: a run whose film could not be made is published without it, and its page says why",
          not os.path.exists(os.path.join(site, "runs", "600", "film.mp4")) and "<video" not in page
          and "The film of this run could not be made: REASON-OF-THE-RENDERER &lt;no fonts&gt;" in page)
    check("film: check.py accepts it and names the run and the reason",
          r.returncode == 0 and "0 film(s); run 600 has no film (REASON-OF-THE-RENDERER <no fonts>)" in r.stdout
          and "note: runs published without a film, with the reason: 600" in r.stdout, r.stdout.strip() + r.stderr.strip())

    def in_list(change):
        return lambda run, report: change(run["film"])

    def in_file(data):
        """The file `data` in the report, with its own size and checksum in run.json."""
        def change(run, report):
            run["film"] = meta(data)
            with open(os.path.join(report, "film.mp4"), "wb") as f:
                f.write(data)
        return change

    def no_words(run, report):
        run["film"] = {"format": 1, "error": " "}

    def longer(run, report):
        with open(os.path.join(report, "film.mp4"), "ab") as f:
            f.write(b"\0\0\0\x08free")

    def other_bytes(run, report):
        with open(os.path.join(report, "film.mp4"), "wb") as f:
            f.write(mp4()[:-1] + b"\1")

    def snapshot(path):
        found = {}
        for rel in files_under(path):
            with open(os.path.join(path, rel), "rb") as f:
                found[rel] = f.read()
        return found

    lost = [
        ("a film that is not in the report", "the report has no film.mp4",
         lambda run, report: os.remove(os.path.join(report, "film.mp4"))),
        ("a film that is not an MP4", "not a playable MP4",
         lambda run, report: open(os.path.join(report, "film.mp4"), "wb").write(b"no film\n" * 9)),
        ("a film of another size than the run recorded", "the run recorded", longer),
        ("a film with other bytes than the run recorded", "does not have the checksum", other_bytes),
        ("a film that lasts another time than the run recorded", "lasts 31.00 s by its header", in_file(mp4(seconds=31.0))),
        ("a film of another codec", "is not H.264", in_file(mp4(codec=b"hvc1"))),
        ("a film over the bound", "more than the bound", in_file(mp4(padding=film.FILM_MAX_BYTES))),
        ("a report that says that it has none and not why", "without a reason", no_words),
    ] + [(what, words, in_list(change)) for what, words, change in WRONG_LISTS]
    for what, words, change in lost:
        site, added, r = site_of("lost", [("599", report)])
        before = snapshot(os.path.join(site, "runs", "599"))
        bad = make_report(tmp, "lost", change=change)
        add = py("site/add_run.py", site, "600", bad)
        built = build(site)
        r = py("site/check.py", site)
        shutil.rmtree(bad)
        run_dir = os.path.join(site, "runs", "600")
        with open(os.path.join(run_dir, "run.json"), encoding="utf-8") as f:
            published = json.load(f)
        with open(os.path.join(run_dir, "index.html"), encoding="utf-8") as f:
            page = f.read()
        reason = published["film"].get("error", "")
        problems = [
            name for name, good in (
                ("add_run.py", add.returncode == 0 and "add_run: no film: " in add.stderr),
                ("site/pages", built.returncode == 0),
                ("check.py", r.returncode == 0 and "1 film(s); run 600 has no film" in r.stdout),
                ("the reason", reason.startswith("it did not reach the site: ") and words in reason),
                ("the page", "<video" not in page and "The film of this run could not be made: "
                 + html.escape(reason) in page),
                ("the rest of the report", files_under(run_dir)
                 == ["index.html", "run.json", "showcase/index.json", "showcase/rang-help.txt"]
                 and published["ci"]["tests"] == TESTS and "test/showcase.sh" in page),
                ("the run before it", before == snapshot(os.path.join(site, "runs", "599")) and "film.mp4" in before),
            ) if not good
        ]
        check(f"film: a report with {what}: published without its film, the page says why, check.py accepts, "
              "the run before it is untouched", not problems,
              f"wrong: {', '.join(problems)}; {published.get('film')} {add.stderr.strip()[-300:]} {r.stderr.strip()[-300:]}")

    # A test whose recording is missing or was cut keeps its entry, marked.
    def marked(run, report):
        run["film"]["items"][1]["recording"] = "missing"
        run["film"]["items"][2]["recording"] = "cut"

    site, added, r = site_of("marked", [("600", make_report(tmp, "marked", change=marked))])
    with open(os.path.join(site, "runs", "600", "index.html"), encoding="utf-8") as f:
        page = f.read()
    check("film: a test without a recording and one whose recording was cut keep their entries, marked in the list",
          r.returncode == 0 and page.count("data-film-t=") == 5
          and page.index("test/showcase.sh</code></a>") < page.index('<span class="muted">(no recording)</span>')
          < page.index('<span class="muted">(recording cut)</span>'), r.stderr.strip()[-300:])

    # 4. A run made before there were films.
    def before_films(run, report):
        del run["film"]
        os.remove(os.path.join(report, "film.mp4"))

    site, added, r = site_of("old", [("500", make_report(tmp, "old", change=before_films)), ("600", report)])
    with open(os.path.join(site, "runs", "500", "index.html"), encoding="utf-8") as f:
        page = f.read()
    check("film: a run made before there were films: no film section on its page, check.py accepts and names it in a note",
          r.returncode == 0 and 'id="film"' not in page
          and "note: runs made before there were films (none expected): 500" in r.stdout, r.stdout.strip() + r.stderr.strip())

    # 5. Films are kept for the latest FILM_RUNS runs.
    ids = [str(700 + n) for n in range(film.FILM_RUNS + 2)]
    site, added, r = site_of("many", [(run_id, report) for run_id in ids])
    kept = [run_id for run_id in ids if os.path.isfile(os.path.join(site, "runs", run_id, "film.mp4"))]
    with open(os.path.join(site, "runs", ids[0], "index.html"), encoding="utf-8") as f:
        oldest = f.read()
    check(f"film: of {len(ids)} runs with a film the latest {film.FILM_RUNS} keep theirs",
          kept == ids[2:], str(kept))
    check("film: the page of an older run says that its film is no longer kept, and shows none",
          f"no longer kept: films are kept for the latest {film.FILM_RUNS} runs" in oldest and "<video" not in oldest)
    check("film: check.py accepts the site and names the runs whose film is gone",
          r.returncode == 0 and f"{film.FILM_RUNS} film(s); film of run {ids[-1]}" in r.stdout
          and f"(the latest {film.FILM_RUNS} keep theirs): {ids[1]}, {ids[0]}" in r.stdout, r.stdout.strip() + r.stderr.strip())
    shutil.copyfile(os.path.join(report, "film.mp4"), os.path.join(site, "runs", ids[0], "film.mp4"))
    r = py("site/check.py", site)
    check("film: a film kept beyond them: check.py refuses",
          r.returncode == 1 and f"a film kept beyond the latest {film.FILM_RUNS} runs" in r.stderr, r.stderr.strip()[-300:])
    check("film: the bounds: 15 MiB a film, the latest 12 runs",
          (film.FILM_MAX_BYTES, film.FILM_RUNS) == (15 * 1024 * 1024, 12))

    # The poster (F100): what the page shows before the film is played.
    def with_poster(data=None, **fields):
        def change(run, report):
            still = png() if data is None else data
            run["film"]["items"][3]["id"] = "launcher"
            run["film"]["poster"] = {"file": "film-poster.png", "part": "launcher", "bytes": len(still),
                                     "sha256": hashlib.sha256(still).hexdigest(), **fields}
            with open(os.path.join(report, "film-poster.png"), "wb") as f:
                f.write(still)
        return change

    good = make_report(tmp, "poster", change=with_poster())
    site, added, r = site_of("poster", [("600", good)])
    shown = []
    for page in ("index.html", os.path.join("runs", "600", "index.html")):
        with open(os.path.join(site, page), encoding="utf-8") as f:
            shown.append(f.read())
    check("film: its poster is published next to it, and the video names it on the page of the run and on index.html",
          "film-poster.png" in files_under(os.path.join(site, "runs", "600")) and ' poster="runs/600/film-poster.png"></video>' in shown[0]
          and ' poster="film-poster.png"></video>' in shown[1] and r.returncode == 0, r.stderr.strip()[-300:])
    check("film: a film without a poster is shown without one", " poster=" not in index and " poster=" not in oldest)

    def no_file(run, report):
        with_poster()(run, report)
        os.remove(os.path.join(report, "film-poster.png"))

    for what, words, change in (
        ("is not in the report", "is missing", no_file),
        ("is no PNG", "is not a PNG", with_poster(b"a picture\n" * 9)),
        ("is cut short", "is cut short", with_poster(png()[:-6])),
        ("has a header and an end and nothing between them", "not a PNG of a header, a picture and an end",
         with_poster(film.PNG_SIGNATURE + chunk(b"IHDR", struct.pack(">IIBBBBB", 1280, 720, 8, 2, 0, 0, 0)) + chunk(b"IEND"))),
        ("is of another size than the film", "not of the size", with_poster(png(640, 400))),
        ("is not the file the run recorded", "not the file the run recorded", with_poster(sha256="0" * 64)),
        ("has another name", "names no poster file", with_poster(file="../film-poster.png")),
        ("is of a part the film does not have", "a part that the film does not have", with_poster(part="a part")),
        ("is over the bound", "more than the bound", with_poster(png() + b"\0" * film.POSTER_MAX_BYTES)),
        ("is only a word", "names no poster file", lambda run, report: put("poster", "yes")(run["film"])),
    ):
        site, added, r = site_of("poster-bad", [("600", make_report(tmp, "poster-bad", change=change))])
        shutil.rmtree(os.path.join(tmp, "report-poster-bad"))
        with open(os.path.join(site, "runs", "600", "index.html"), encoding="utf-8") as f:
            page = f.read()
        check(f"film: a poster that {what}: the film is published without it, check.py accepts",
              "add_run: no poster of the film: " in added[0].stderr and words in added[0].stderr and "<video" in page and " poster=" not in page
              and "film-poster.png" not in files_under(os.path.join(site, "runs", "600")) and r.returncode == 0,
              added[0].stderr.strip()[-300:] + r.stderr.strip()[-300:])

    # The data of a PNG, on a small one: 3 x 2, two rows of 1 + 3 * 3 bytes.
    whole = png(3, 2)
    start = whole.index(b"IDAT")
    wrong = {
        "a byte of its picture changed": whole[: start + 9] + bytes([whole[start + 9] ^ 1]) + whole[start + 10 :],
        "a chunk longer than the file": whole[: start - 4] + struct.pack(">I", 1 << 30) + whole[start:],
        "nothing after its picture": whole[: -12],
        "something after its end": whole + b"\0",
        "another chunk after its end": whole + chunk(b"IDAT", b"x"),
        "text in it": whole[:-12] + chunk(b"tEXt", b"Comment\0words") + whole[-12:],
        "a row too few": png(3, 2, rows=b"\0" * 10),
        "a byte too many": png(3, 2, rows=b"\0" * 21),
        "far more than its picture": png(3, 2, rows=b"\0" * 50_000_000),
        "rows of no known filter": png(3, 2, rows=b"\0" * 10 + b"\5" + b"\0" * 9),
        "data that does not inflate": film.PNG_SIGNATURE + chunk(b"IHDR", struct.pack(">IIBBBBB", 3, 2, 8, 2, 0, 0, 0)) + chunk(b"IDAT", b"not deflate")
        + chunk(b"IEND"),
        "its data without the end": film.PNG_SIGNATURE + chunk(b"IHDR", struct.pack(">IIBBBBB", 3, 2, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(b"\0" * 20)[:-3]) + chunk(b"IEND"),
        "16 bits a colour": png(3, 2, form=(16, 2, 0, 0, 0)),
        "its columns and rows exchanged": png(2, 3),
    }
    passed = [what for what, data in wrong.items() if not film.png_problem(data, 3, 2)]
    check("film: a whole PNG is taken for a poster, also in several chunks",
          film.png_problem(whole, 3, 2) == film.png_problem(png(3, 2, parts=3), 3, 2) == "")
    check(f"film: and none with any of {len(wrong)} faults of its chunks or of its data", passed == [], str(passed))
    check("film: nor one whose picture is over the bound, whatever the file weighs",
          "more than the bound" in film.png_problem(png(8000, 1000), 8000, 1000))

    def poster_gone(site):
        os.remove(os.path.join(site, "runs", "600", "film-poster.png"))

    def poster_other(site):
        with open(os.path.join(site, "runs", "600", "film-poster.png"), "ab") as f:
            f.write(b"\0")

    def poster_elsewhere(site):
        path = os.path.join(site, "runs", "600", "index.html")
        with open(path, encoding="utf-8") as f:
            page = f.read()
        with open(path, "w", encoding="utf-8") as f:
            f.write(page.replace(' poster="', ' poster="https://elsewhere.invalid/'))

    def poster_alone(site):
        with open(os.path.join(site, "runs", "600", "film-poster.png"), "wb") as f:
            f.write(png())

    refused("a poster that is missing", "film-poster.png is missing", "broken local link", change=with_poster(), after=poster_gone)
    refused("a poster with other bytes than the run recorded", "not the file the run recorded", change=with_poster(), after=poster_other)
    refused("a poster from another site", "src points at another site: https://elsewhere.invalid/", change=with_poster(), after=poster_elsewhere)
    refused("a poster the run does not record", "a poster of a film that is not there", after=poster_alone)
    site, added, r = site_of("poster-many", [(run_id, good) for run_id in ids])
    kept = [run_id for run_id in ids if os.path.isfile(os.path.join(site, "runs", run_id, "film-poster.png"))]
    check("film: a poster is kept as long as its film", kept == ids[2:] and r.returncode == 0, str(kept) + r.stderr.strip()[-300:])

    # 6. The installed system in use.
    def in_use(run, report):
        run["film"] = {
            **{k: v for k, v in run["film"].items() if k not in ("speed", "line_rate", "idle_cap_s", "real_seconds")},
            "format": 2, "fps": 15, "items": [
                {"kind": "step", "id": "login", "title": "The login", "start": 3.2},
                {"kind": "step", "id": "services", "title": "vw run services <all>", "start": 7.933},
                {"kind": "step", "id": "leave", "title": "The way out", "start": 18.0}]}

    site, added, r = site_of("use", [("600", report), ("601", make_report(tmp, "use", change=in_use))])
    with open(os.path.join(site, "runs", "601", "index.html"), encoding="utf-8") as f:
        page = f.read()
    with open(os.path.join(site, "index.html"), encoding="utf-8") as f:
        index = f.read()
    with open(os.path.join(site, "runs", "600", "index.html"), encoding="utf-8") as f:
        older = f.read()
    check("film: the installed system in use: the film stands before everything else of the run, on its page and on index.html",
          all(0 < p.index("<video") < min(p.index(x) for x in ('class="facts"', "<table", "<div id=\"showcase")) and
              p.index("<h2 id=") == p.index('<h2 id="film"') for p in (page, index)), page[:1500])
    check("film: its parts are listed with their times, as links that carry their seconds",
          'src="film.mp4#t=' not in page and '<a href="film.mp4#t=7.933" data-film-t="7.933">vw run services &lt;all&gt;</a>' in page
          and page.count("data-film-t=") == 3 and '<span class="at">0:07</span>' in page, page[page.find("<ol>"):][:500])
    check("film: the page says that it is at real speed and names what of it an install does not bring; the page of a film of the "
          "tests says what it said", ABOUT in page and FROM_TEST_DISK in page and "Not in real time" not in page
          and "Not in real time" in older and ABOUT not in older)
    check("film: check.py accepts both, and its last line names the film of the latest",
          r.returncode == 0 and "2 film(s); film of run 601: 20.0 s, " in r.stdout and "3 entries" in r.stdout,
          r.stdout.strip()[-300:] + r.stderr.strip()[-300:])

    def then(change):
        def both(run, report):
            in_use(run, report)
            change(run["film"])
        return both

    for what, words, change in (
        ("an entry of the film of the tests", "entry 2 of the film has no kind or no title", entry(1, kind="test")),
        ("entries out of order", "entry 3 of the film starts at 1.0", entry(2, start=1.0)),
        ("an entry after its end", "entry 3 of the film starts at 21.0", entry(2, start=21.0)),
        ("a format that is not known", "the film is of a format that is not known: 3", put("format", 3)),
        ("no format", "the film is of a format that is not known: None", put("format", None)),
        ("a format that is a list", "the film is of a format that is not known: [2]", put("format", [2])),
    ):
        bad = make_report(tmp, "use-bad", change=then(change))
        with open(os.path.join(bad, "run.json"), encoding="utf-8") as f:
            stated = json.load(f)
        add = py("site/add_run.py", os.path.join(tmp, "film-site-use"), "602", bad)
        with open(os.path.join(tmp, "film-site-use", "runs", "602", "run.json"), encoding="utf-8") as f:
            published = json.load(f)
        check(f"film: the installed system in use, with {what}: refused, and published without it",
              any(words in p for p in film.film_problems(stated, stated["film"], os.path.join(bad, "film.mp4")))
              and add.returncode == 0 and words in published["film"].get("error", ""), str(published.get("film")))
        shutil.rmtree(bad)
