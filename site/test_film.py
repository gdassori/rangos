"""The checks of site/test.py on the film of a run (F69): site/add_run.py -> site/build.py
-> site/check.py on made-up reports. Run by site/test.py (run(tmp, check, py)); needs no
VM, no encoder and no player: the films here are MP4 files written box by box, as large
as their headers, which is all the site reads of a film.

  1. A report with a film: film.mp4 reaches the run's directory and the recordings it was
     made from (casts/) do not; the page of the run, and index.html for the latest run,
     show the film in a <video controls preload="metadata"> served from the site, with
     the list of its entries, each a link that carries its second; site/check.py accepts
     the site and its last line names the film.
  2. site/check.py refuses: a film that is missing, cut short, not an MP4, with its index
     after its data, of another codec, of another duration, size or checksum than the run
     recorded, or over the bound; a test of the table without its entry, entries out of
     order or outside the film; a film next to a run that says it has none, a run without
     a film that gives no reason; a page with any other script.
  3. A run whose film could not be made is published without it: the page says so with
     the reason and site/check.py accepts it. So is a run whose report names a film that
     is not in it, or is not a film: site/add_run.py records why.
  4. A run made before there were films is accepted and named in a note.
  5. Films are kept for the latest FILM_RUNS runs: site/build.py deletes the film of an
     older run, whose page then says that it is no longer kept; site/check.py accepts
     that, names those runs, and refuses a film kept beyond them.
"""
import json
import os
import shutil
import struct

import film

RECORDING_MARK = "RECORDING-MARKER-7c3d"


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


def run(tmp, check, py):
    def site_of(name, reports, after=None):
        """A site with the runs [(id, report)], built and checked. after(site) alters the
        site between the build and the check. Returns (site, the add_run results, the
        check result)."""
        site = os.path.join(tmp, f"film-site-{name}")
        shutil.rmtree(site, ignore_errors=True)
        os.makedirs(site)
        added = [py("site/add_run.py", site, run_id, report) for run_id, report in reports]
        py("site/build.py", site)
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
          and "film.mp4" in added[0].stdout and "not published: the 3 file(s) of casts/" in added[0].stdout,
          str(files_under(run_dir)) + added[0].stdout)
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

    def no_entry(run, report):
        del run["film"]["items"][2]

    refused("a test of the table without its entry", "every test must have its entry", change=no_entry)

    def out_of_order(run, report):
        run["film"]["items"][2]["start"] = 3.0

    refused("entries out of order", "entry 3 of the film starts at 3.0", change=out_of_order)

    def outside(run, report):
        run["film"]["items"][4]["start"] = 20.0

    refused("an entry that starts outside the film", "entry 5 of the film starts at 20.0", change=outside)

    def renamed(run, report):
        run["film"]["items"][1]["title"] = "test/another.sh"

    refused("an entry not named after its test", "not named after its test", change=renamed)

    def says_none(site):
        path = os.path.join(site, "runs", "600", "run.json")
        with open(path, encoding="utf-8") as f:
            run = json.load(f)
        run["film"] = {"format": 1, "error": "REASON"}
        with open(path, "w", encoding="utf-8") as f:
            json.dump(run, f)
        py("site/build.py", site)

    refused("a film next to a run that says it has none", "a film of a run that says it has none", after=says_none)

    def no_reason(run, report):
        run["film"] = {"format": 1, "error": " "}
        os.remove(os.path.join(report, "film.mp4"))

    refused("a run without a film that gives no reason", "gives no reason", change=no_reason)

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

    for what, change in (
        ("is not in the report", lambda run, report: os.remove(os.path.join(report, "film.mp4"))),
        ("is not a film", lambda run, report: open(os.path.join(report, "film.mp4"), "wb").write(b"no film\n" * 9)),
    ):
        site, added, r = site_of("lost", [("600", make_report(tmp, "lost", change=change))])
        shutil.rmtree(os.path.join(tmp, "report-lost"))
        with open(os.path.join(site, "runs", "600", "run.json"), encoding="utf-8") as f:
            published = json.load(f)
        check(f"film: a report whose film {what}: add_run.py publishes the run without it and records why, check.py accepts",
              r.returncode == 0 and not os.path.exists(os.path.join(site, "runs", "600", "film.mp4"))
              and "it did not reach the site" in published["film"].get("error", "") and "add_run: no film" in added[0].stderr,
              str(published.get("film")) + r.stderr.strip())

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
    check("film: the bounds: 10 MiB a film, the latest 12 runs",
          (film.FILM_MAX_BYTES, film.FILM_RUNS) == (10 * 1024 * 1024, 12))
