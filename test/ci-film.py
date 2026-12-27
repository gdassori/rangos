#!/usr/bin/env python3
"""Makes the film of a CI run (F80) from the pictures test/film-record.sh took of the screen:
one MP4 file that shows the installed system in use, from the boot to the logout, in one
take at real speed.

Usage: test/ci-film.py [--stills] <report_dir> [<recording_dir>]

<report_dir> is the report of the run after test/ci-collect.py (out/report); the recording
is out/film (frames.bin and record.json, described in test/film_record.py). Writes
<report_dir>/film.mp4 (ffmpeg: H.264, yuv420p, its index first), <report_dir>/film-poster.png
and the object "film" of run.json (site/film.py describes it). Nothing is drawn and nothing is
left out: every frame is a picture of the screen, shown for as long as the screen looked like
that. The film begins with the first picture the machine drew itself (F100): an empty screen
and QEMU's own words, that the guest has not used the display yet, are not that.

The poster is what the page shows before the film is played: the picture the recorder took at
one of the parts POSTER, the first of them that is there. test/film_record.py has looked for the
secrets on that very picture (kept_secret). Without one the film is published all the same.

The finished film is then looked at, not only the recording: at the second of each part it
is decoded again and the text the part is about is read off the frame (test/film_read.py),
or, for the parts without a text that can be read (the browser, the question before
leaving), the frame is compared with the picture the recorder took. The log says for each
part at which second it was found and what was read. A part that is not there means no film,
and the log then says in numbers, without a word of the screen, whether the picture of the
recording has the text at that frame: whether the film or its reader is at fault, or the
recording (missed).

--stills prints pictures of the finished film into the log, as base64 (STILLS: which parts, and
how large one may be), for a run whose pages are not published. The parts where a secret is
typed are not among them. To see one, take the lines "ci-film: still <part>" of the log, keep
their last word, join them and decode that.

A film that cannot be made never fails the job and never hides the result of the tests:
this script then writes "film": {"format": 2, "error": "<the reason>"} to run.json, says
the reason on stderr and still exits 0. Exit 2 is a usage error. That there is no film is
to be seen without reading the log: it is a warning of the run and stands in the summary of the
job, with the reason (F102).

Needs an ffmpeg with libx264: test/film-setup.sh installs a pinned one into out/film-pkgs,
where this script looks first ($FILM_PACKAGES names another directory, $FILM_FFMPEG another
ffmpeg). With $GITHUB_STEP_SUMMARY set, a line about the film is appended to it.
"""
import base64
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import time
import traceback
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
sys.path[:0] = [HERE, os.path.join(ROOT, "site")]
import film as sitefilm  # noqa: E402
import film_read  # noqa: E402

# Where test/film-setup.sh puts the ffmpeg binary.
PACKAGES = os.environ.get("FILM_PACKAGES") or os.path.join(ROOT, "out", "film-pkgs")
if os.path.isdir(PACKAGES):
    sys.path.insert(0, PACKAGES)

CRF = 20
# The colours are told to the player as well (BT.709, what one assumes for this size).
X264 = ["-vf", "scale=out_color_matrix=bt709:out_range=tv", "-c:v", "libx264", "-preset", "medium", "-profile:v", "high",
        "-pix_fmt", "yuv420p", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
        "-color_range", "tv"]
# A frame of the film is the picture the recorder took if they differ by this many steps of
# 255 at most, on the average over the frame, in grey. Only the encoder is between them.
SAME_PICTURE = 3.0
# The parts --stills prints, as JPEG pictures of this many characters of base64 at most.
STILLS = ("services", "confirm", "layout", "launcher", "page", "leave", "login-again")
STILL_MAX = 60000
# The part whose picture the page shows before the film is played: the first of these that the
# film has. The session in use, and none in which a secret is typed.
POSTER = ("launcher", "services", "processes")
# What QEMU shows until the machine uses its display: this and nothing else.
PLACEHOLDER = "Guest has not initialized the display"
# In the words of another program: escape sequences and control characters, and the path of a
# file (which is one of the machine the film was made on).
CONTROL_RE = re.compile(r"\x1b\[[0-?]*[ -/]*[@-~]|[\x00-\x1f\x7f-\x9f]+")
HOST_PATH_RE = re.compile(r"(?<![\w./:])/[^\s/:'\"]+(?:/[^\s/:'\"]*)*")
# The most characters of what another program said that a reason quotes.
QUOTE_MAX = 300


class FilmError(Exception):
    """Why the film cannot be made; the text goes to run.json and to the page."""


def load_json(path, default=None):
    try:
        with open(path, encoding="utf-8") as f:
            return json.load(f)
    except (OSError, ValueError):
        return default


def replace_json(path, data):
    """Through a new file renamed over the old one (the files a container left in the
    report belong to root, the directory does not)."""
    tmp = path + ".new"
    with open(tmp, "w", encoding="utf-8") as f:
        json.dump(data, f, indent=2, sort_keys=True)
        f.write("\n")
    os.replace(tmp, path)


def quoted(text):
    """What another program said, fit for a page: one line, no paths of this machine."""
    text = " ".join(HOST_PATH_RE.sub("(a file)", CONTROL_RE.sub(" ", str(text))).split())
    return text if len(text) <= QUOTE_MAX else text[:QUOTE_MAX] + "..."


def find_ffmpeg():
    exe = os.environ.get("FILM_FFMPEG")
    if not exe:
        try:
            import imageio_ffmpeg

            exe = imageio_ffmpeg.get_ffmpeg_exe()
        except Exception:  # not installed, or it has no binary for this machine
            exe = shutil.which("ffmpeg")
    if not exe:
        raise FilmError("no ffmpeg (test/film-setup.sh installs the pinned one)")
    try:
        r = subprocess.run([exe, "-hide_banner", "-version"], capture_output=True, text=True, check=False)
        encoders = subprocess.run([exe, "-hide_banner", "-encoders"], capture_output=True, text=True, check=False)
    except OSError as e:
        raise FilmError(f"ffmpeg cannot be run: {e.strerror}") from e
    if "libx264" not in encoders.stdout:
        raise FilmError("this ffmpeg has no libx264 encoder")
    return exe, (r.stdout.split("\n")[0].split(" Copyright")[0] or "ffmpeg")


# --- the recording --------------------------------------------------------------------------


def whole_record(directory):
    """The record.json of a recording that came to its end, or FilmError. test/film_record.py
    writes one only then, after its second look for the secrets, or one with an error: so
    whatever is missing or does not fit here is no recording. Its pictures lie in frames.bin
    one after the other, from the first byte to the last."""
    record = load_json(os.path.join(directory, "record.json"))
    if not isinstance(record, dict):
        raise FilmError("the screen was not recorded (test/film-record.sh did not run to its end)")
    if "error" in record:
        raise FilmError(quoted(record["error"] or "the recorder gave no reason"))

    def need(what, good):
        if not good:
            raise FilmError(f"the recording is not whole: {what}")

    def is_count(value, least=0):
        return isinstance(value, int) and not isinstance(value, bool) and value >= least

    def is_second(value):
        return sitefilm.is_number(value) and value >= 0

    for name in ("width", "height", "fps"):
        need(f"no {name}", is_count(record.get(name), 1))
    need("no seconds", is_second(record.get("seconds")) and record["seconds"] > 0)
    frames, steps = record.get("frames"), record.get("steps")
    need("no pictures", isinstance(frames, list) and frames)
    need("no parts", isinstance(steps, list) and steps)
    end = at = 0
    for n, frame in enumerate(frames, 1):
        need(f"what it says of picture {n}", isinstance(frame, list) and len(frame) == 5 and is_second(frame[0]) and frame[0] >= at
             and all(is_count(v, 1) for v in frame[2:]) and is_count(frame[1]) and frame[1] == end)
        at, end = frame[0], end + frame[2]
    for n, step in enumerate(steps, 1):
        need(f"what it says of part {n}", isinstance(step, dict) and all(sitefilm.is_text(step.get(k)) for k in ("id", "title", "font"))
             and is_second(step.get("at")) and isinstance(step.get("text"), str) and "area" in step)
    try:
        size = os.path.getsize(os.path.join(directory, "frames.bin"))
    except OSError:
        size = None
    need(f"its {len(frames)} pictures are {end} bytes, and there are {size or 'none'}", size == end)
    return record


class Recording:
    """The pictures of the recorder as the frames of the film; FilmError if they are not all
    there (whole_record), or if one is not a picture of the size it says."""

    def __init__(self, directory):
        record = whole_record(directory)
        self.width, self.height, self.fps = record["width"], record["height"], record["fps"]
        self.shots, self.steps, end = record["frames"], record["steps"], record["seconds"]
        self.data = open(os.path.join(directory, "frames.bin"), "rb")
        for n in range(len(self.shots)):
            self.picture(n)
        first = 0
        while first < len(self.shots) - 1 and self._undrawn(first):
            first += 1
        self.shots = self.shots[first:]
        self.begin = self.shots[0][0]
        # The film shows, at each of its frames, the newest picture there was.
        starts = [self.frame_at(shot[0]) for shot in self.shots]
        self.lengths = [b - a for a, b in zip(starts, starts[1:] + [max(self.frame_at(end), starts[-1] + 1)])]
        self.starts = starts

    def frame_at(self, second):
        """The number of the first frame of the film at or after a second of the recording."""
        return max(0, -int(-round((second - self.begin) * self.fps, 6) // 1))

    def picture(self, n):
        """Picture n as (width, height, pixels) of the size of the film, on black."""
        _, offset, length, w, h = self.shots[n]
        self.data.seek(offset)
        packed = zlib.decompressobj()
        try:
            pixels = packed.decompress(self.data.read(length), w * h * 3 + 1)
        except zlib.error as e:
            raise FilmError("a picture of the recording is damaged") from e
        if not packed.eof or packed.unused_data:
            raise FilmError("a picture of the recording is damaged: it is not the bytes the record gives it")
        if len(pixels) != w * h * 3 or w > self.width or h > self.height:
            raise FilmError(f"a picture of the recording is not of the size it says ({w}x{h})")
        if (w, h) != (self.width, self.height):  # a text mode, before the kernel sets its own
            left, top = (self.width - w) // 2, (self.height - h) // 2
            row = self.width * 3
            wide = [bytes(left * 3) + pixels[y * w * 3 : (y + 1) * w * 3] + bytes((self.width - w - left) * 3) for y in range(h)]
            pixels = bytes(top * row) + b"".join(wide) + bytes((self.height - h - top) * row)
        return self.width, self.height, pixels

    def _undrawn(self, n):
        """The machine has drawn nothing yet: one colour, or the words QEMU puts there."""
        picture = self.picture(n)
        if picture[2] == picture[2][:3] * (len(picture[2]) // 3):
            return True
        said = [line.strip() for line in film_read.Reader().lines(picture) if line.strip()]
        return len(said) == 1 and said[0].startswith(PLACEHOLDER)

    def shown(self, second):
        """(the picture that was on the screen at a second of the recording, the first frame
        of the film that shows it)"""
        n = max((i for i, shot in enumerate(self.shots) if shot[0] <= second), default=0)
        # A picture that was gone before the next frame was due has no frame of its own.
        while n + 1 < len(self.shots) and not self.lengths[n]:
            n += 1
        return n, self.starts[n]


def encode(exe, recording, path, crf, keys):
    """Writes the film; keys: the frames where a part starts, so that a player gets there at once."""
    args = [
        exe, "-hide_banner", "-loglevel", "error", "-y",
        "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{recording.width}x{recording.height}", "-r", str(recording.fps), "-i", "-",
        "-an", *X264, "-crf", str(crf), "-g", str(recording.fps * 20),
        # The first frame at or after a second is one: half a frame early, or the rounding makes it the next.
        "-force_key_frames", ",".join(f"{max(0.0, (k - 0.5) / recording.fps):.3f}" for k in keys),
        "-movflags", "+faststart", "-map_metadata", "-1", "-fflags", "+bitexact", "-f", "mp4", path,
    ]
    with tempfile.TemporaryFile() as log:
        proc = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=log, stderr=log)
        try:
            for n, length in enumerate(recording.lengths):
                if length:
                    pixels = recording.picture(n)[2]
                    for _ in range(length):
                        proc.stdin.write(pixels)
            proc.stdin.close()
        except BrokenPipeError:  # it says why below
            pass
        except BaseException:
            proc.kill()
            proc.wait()
            raise
        status = proc.wait()
        if status:
            log.seek(0)
            said = log.read().decode("utf-8", "replace").strip().split("\n")[-1]
            raise FilmError(f"ffmpeg failed, exit status {status}: {quoted(said)}")
    return sum(recording.lengths)


# --- looking at the film --------------------------------------------------------------------


def film_frame(exe, path, number, fps, size):
    """Frame <number> of a film, from 0, as (width, height, pixels)."""
    width, height = size
    # ffmpeg gives the first frame that starts at the second it is told or after it.
    second = max(0.0, (number - 0.25) / fps)
    r = subprocess.run(
        [exe, "-hide_banner", "-loglevel", "error", "-ss", f"{second:.3f}", "-i", path, "-frames:v", "1",
         "-f", "rawvideo", "-pix_fmt", "rgb24", "-"],
        capture_output=True, check=False,
    )
    if r.returncode or len(r.stdout) != width * height * 3:
        raise FilmError(f"the film cannot be decoded at {second:.1f} s")
    return width, height, r.stdout


def apart(one, other):
    """How far two pictures of one size are apart: the mean difference of their green
    channels (most of what is seen as light), 0 to 255, on every seventh pixel."""
    a, b = one[2][1::21], other[2][1::21]
    return sum(abs(x - y) for x, y in zip(a, b)) / len(a)


def missed(recording, step, n, frame, seen):
    """Why a text was not read, for the log, in numbers: a frame may show more than the text."""
    area, font = step.get("area"), step["font"]
    first = max((i for i, shot in enumerate(recording.shots) if shot[0] <= step["at"]), default=0)
    exact = film_read.Reader()

    def has(picture):
        return any(re.search(step["text"], line) for line in exact.lines(picture, font, area))

    signs = [sum(line.count(film_read.UNKNOWN) for line in lines) for lines in (seen, exact.lines(recording.picture(n), font, area))]
    return (f"frame {frame} of the film is picture {n} of the recording, which {'has' if has(recording.picture(n)) else 'does not have'} the text; "
            + ("it is the one the recorder read" if n == first else
               f"the recorder read picture {first}, which was gone before a frame was due and {'has' if has(recording.picture(first)) else 'does not have'} it")
            + f"; signs that are no letter: {signs[0]} in the frame, {signs[1]} in the picture")


def find_parts(exe, path, recording, reader):
    """Finds each part of the recording in the film: [{kind, id, title, start}]. FilmError
    for the first that is not there."""
    items = []
    for step in recording.steps:
        n, frame = recording.shown(step["at"])
        start = frame / recording.fps
        seen = film_frame(exe, path, frame, recording.fps, (recording.width, recording.height))
        if step.get("text"):
            lines = reader.lines(seen, step["font"], step.get("area"))
            read = next(filter(None, (re.search(step["text"], line) for line in lines)), None)
            if read is None:
                print(f"ci-film: {step['id']}: {missed(recording, step, n, frame, lines)}")
                raise FilmError(f"the film does not show the part {step['title']!r}: its text is not in the frame at {start:.1f} s")
            evidence = "read: " + " ".join(read.group().split())
        else:
            differs = apart(seen, recording.picture(n))
            if differs > SAME_PICTURE:
                raise FilmError(f"the film does not show the part {step['title']!r}: the frame at {start:.1f} s is another picture")
            evidence = f"the picture of the recorder, {differs:.2f} of 255 apart"
        items.append({"kind": "step", "id": step["id"], "title": step["title"], "start": round(start, 3)})
        print(f"ci-film: {start:6.1f} s  {step['title']}  ({evidence})")
    return items


def render(exe, recording, path, notes):
    """Writes the film to path, within the bound of the site; returns what is found in it."""
    reader = film_read.Reader(film_read.FILM_CONTRAST)
    keys = sorted({recording.shown(step["at"])[1] for step in recording.steps})
    for crf in (CRF, CRF + 6, CRF + 12):
        count = encode(exe, recording, path, crf, keys)
        size = os.path.getsize(path)
        if size <= sitefilm.FILM_MAX_BYTES:
            break
        notes.append(f"at quality {crf} it was {size} bytes, over the bound of {sitefilm.FILM_MAX_BYTES}")
    else:
        raise FilmError(f"the film is {size} bytes, more than the bound of {sitefilm.FILM_MAX_BYTES}, even encoded coarser")
    return count, find_parts(exe, path, recording, reader)


def print_stills(exe, path, film):
    """Prints pictures of the film as base64: a reader of the log can look at them."""
    for item in film["items"]:
        if item["id"] not in STILLS:
            continue
        # From fine to coarse, then smaller: the first that is small enough.
        for width, quality in ((film["width"], 3), (film["width"], 7), (960, 5), (960, 12), (640, 12)):
            r = subprocess.run(
                [exe, "-hide_banner", "-loglevel", "error", "-ss", f"{item['start']:.3f}", "-i", path, "-frames:v", "1",
                 "-vf", f"scale={width}:-2", "-q:v", str(quality), "-f", "image2pipe", "-c:v", "mjpeg", "-"],
                capture_output=True, check=False,
            )
            text = base64.b64encode(r.stdout).decode()
            if 0 < len(text) <= STILL_MAX:
                for i in range(0, len(text), 4000):
                    print(f"ci-film: still {item['id']} {text[i : i + 4000]}")
                break


def png(picture):
    """A picture as a PNG file."""
    width, height, pixels = picture

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    rows = b"".join(b"\0" + pixels[y * width * 3 : (y + 1) * width * 3] for y in range(height))
    return (sitefilm.PNG_SIGNATURE + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows, 9)) + chunk(b"IEND", b""))


def make_poster(recording, film, path):
    """Writes the poster to path: (what run.json says of it, "") or (None, why there is none)."""
    try:
        for part in POSTER:
            step = next((s for s in recording.steps if s["id"] == part), None)
            if step is None:
                continue
            # The picture the recorder looked at for this part, if the film shows it.
            n = max((i for i, shot in enumerate(recording.shots) if shot[0] <= step["at"]), default=0)
            if not recording.lengths[n]:
                continue
            with open(path, "wb") as f:
                f.write(png(recording.picture(n)))
            poster = {"file": sitefilm.POSTER_NAME, "part": part, "bytes": os.path.getsize(path), "sha256": sitefilm.sha256(path)}
            problems = sitefilm.poster_problems({**film, "poster": poster}, path)
            return (None, problems[0]) if problems else (poster, "")
        return None, f"the film has none of the parts {', '.join(POSTER)}"
    except Exception as e:  # the film does not need it
        return None, quoted(f"{type(e).__name__}: {e}")


def summarise(text):
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as f:
            f.write(f"### Film of the run\n\n{text}\n\n")


def say_none(reason):
    """That there is no film, where a person sees it who does not read the log."""
    print("::warning title=No film of this run::" + reason.replace("%", "%25").replace("\r", " ").replace("\n", " "))
    summarise(f"**No film of this run:** {reason}")


def main():
    args = sys.argv[1:]
    stills = args[:1] == ["--stills"]
    args = args[1:] if stills else args
    if len(args) not in (1, 2) or args[0].startswith("-"):
        print(f"usage: {sys.argv[0]} [--stills] <report_dir> [<recording_dir>]", file=sys.stderr)
        return 2
    report = args[0]
    source = args[1] if len(args) > 1 else os.path.join(ROOT, "out", "film")
    run_path = os.path.join(report, "run.json")
    run = load_json(run_path)
    if not isinstance(run, dict):
        print(f"ci-film: no run.json in {report}: nothing to add a film to", file=sys.stderr)
        say_none("the report has no run.json to add it to")
        return 0
    started = time.monotonic()
    final = os.path.join(report, sitefilm.FILM_NAME)
    work = os.path.join(report, "film.new.mp4")
    still = os.path.join(report, sitefilm.POSTER_NAME)
    notes = []
    try:
        recording = Recording(source)
        exe, encoder_name = find_ffmpeg()
        count, items = render(exe, recording, work, notes)
        info = sitefilm.mp4_info(work)
        film = {
            "format": sitefilm.FORMAT, "file": sitefilm.FILM_NAME, "fps": recording.fps, "frames": count, "items": items,
            "encoder": encoder_name, "bytes": info["bytes"], "sha256": sitefilm.sha256(work), "seconds": round(info["seconds"], 3),
            "width": info.get("width"), "height": info.get("height"),
            "render_seconds": round(time.monotonic() - started, 1), "notes": notes,
        }
        problems = sitefilm.film_problems(run, film, work)
        if problems:
            raise FilmError(f"the site would not take the film that was made: {problems[0]}")
        poster, why = make_poster(recording, film, still)
        if poster:
            film["poster"] = poster
            print(f"ci-film: {sitefilm.POSTER_NAME}: the part {poster['part']}, {poster['bytes']} bytes")
        else:
            notes.append(f"no poster: {why}")
            if os.path.exists(still):
                os.remove(still)
        os.replace(work, final)
    except Exception as e:  # whatever it is, the run is published without a film
        if not isinstance(e, FilmError):
            traceback.print_exc()
        reason = str(e) if isinstance(e, FilmError) else quoted(f"{type(e).__name__}: {e}")
        for leftover in (work, final, still):
            if os.path.exists(leftover):
                os.remove(leftover)
        run["film"] = {"format": sitefilm.FORMAT, "error": reason}
        replace_json(run_path, run)
        print(f"ci-film: no film: {reason}", file=sys.stderr)
        say_none(reason)
        return 0
    run["film"] = film
    replace_json(run_path, run)
    for note in notes:
        print(f"ci-film: note: {note}")
    print(
        f"ci-film: {sitefilm.FILM_NAME}: {film['seconds']} s, {count} frames at {film['fps']} per second "
        f"({sum(1 for n in recording.lengths if n)} different pictures), {film['width']}x{film['height']}, {film['bytes']} bytes "
        f"({film['bytes'] / 1048576:.2f} MiB), sha256 {film['sha256']}, made in {film['render_seconds']} s with {encoder_name}"
    )
    if stills:
        print_stills(exe, final, film)
    summarise(f"{film['seconds']:.0f} s, {film['bytes'] / 1048576:.2f} MiB, {len(items)} parts, made in {film['render_seconds']} s")
    return 0


if __name__ == "__main__":
    sys.exit(main())
