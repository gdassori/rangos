#!/usr/bin/env python3
"""Runs every command of a test list (test/ci.list and its drop-ins, test/ci.d/*.list) and
records one result per command.

Usage: test/ci-list.py <list> <out_prefix>
       test/ci-list.py --list <list>

Each non-blank, non-comment line of <list> is one shell command, run with `sh -c` from the
current directory with no stdin. Every command runs even if an earlier one failed. Its
output (stdout and stderr together) is passed through to this script's stdout as it comes,
inside a `::group::` block, and the lines a test prints for its own checks are counted:
a line starting with `ok` followed by a blank is one passed check, a line starting with
`FAIL` one failed check (the convention of test/installer.sh and the other tests here).

The terminal (F69). Each command runs with a pseudo-terminal of TERM_COLS x TERM_ROWS
characters as its stdout and stderr, so that what it prints can be replayed as it was
drawn, with its timing (test/ci-film.py makes the film of a run from that). What a test
gets and what it does not:
  - stdin is still /dev/null, and the terminal is nobody's controlling terminal (the
    command stays in the session of this script): /dev/tty is what it was before, and no
    program finds a new place to ask a question.
  - a read from the terminal itself (a pager or a prompt reading its stdout or stderr)
    returns at once with nothing, an end of file: the terminal is not in canonical mode
    and has no minimum to wait for. Nothing is ever typed into it.
  - TERM is `dumb`, and PAGER, GIT_PAGER and SYSTEMD_PAGER are `cat`: a program that would
    colour, page or redraw its output on a terminal prints the plain text the log always
    had. NO_COLOR=1 and BUILDKIT_PROGRESS=plain say the same to the programs that do not
    read TERM. A line of the list that wants more sets it itself (`TERM=linux test/x.sh`).
  - the terminal ends every line with CR LF, as terminals do. The CR it adds is taken off
    again before the output is passed on and counted, so the log holds the bytes it held
    before; the recording keeps them, a terminal needs them.
  - programs that buffer their output in blocks when it goes to a pipe write it line by
    line here: the output arrives when it is printed, and stdout and stderr interleave as
    they were written.

The recordings. What the terminal received is written as it comes, with the time of each
piece, to <out_prefix>-casts/<NN>.cast, one file per command (NN is its place in the
order), in the asciicast v2 format: a JSON header line (version, width, height, title,
env), then one `[seconds, "o", text]` line per piece of output. A recording holds what the
log holds and nothing else. A silence longer than IDLE_LIMIT seconds is shortened to that
in the recording and marked with a `[seconds, "m", "idle <its real length>"]` line; the
last line is `[seconds, "m", "exit <status>"]`. The real duration stays in the results
(`seconds`). A recording is cut at CAST_MAX_BYTES, or at what is left of RUN_MAX_BYTES,
which the files of one run together never exceed: its last output line then says so. When
too little is left for the header and that line, the command has no recording, and the
index says why. Either way the command runs, all its output is in the log and its result
is what it would have been.

Drop-ins: the directory next to <list> named after it with `.d` in place of `.list`
(test/ci.d for test/ci.list) holds more lists in the same format, one file per task, so
that a new test adds a file instead of a line to a file every branch edits. The commands
of <list> run first, in order, then those of the drop-ins sorted by file name in byte
order, each file's lines in order. Nothing runs, and the exit status is 2, if:
  - the same command is listed twice, in any two places (both are named);
  - a drop-in cannot be read or holds no command;
  - the directory holds anything not named `*.list`, except the file `README`.
A directory that does not exist is no drop-ins.

`--list` runs nothing: it prints one `<file>:<line>: <command>` line per command, in the
order they would run, after the same checks.

Writes <out_prefix>.json (a list of {cmd, result, seconds, ok, fail}) and <out_prefix>.md
(the same as a table), and <out_prefix>-casts/index.json (the size of the terminal and,
per command in order, {cmd, file, bytes, events, seconds, real_seconds, cut} of its
recording: seconds is the length of the recording, real_seconds what the command took; a
command without a recording has file null and the reason as "missing");
appends the table to $GITHUB_STEP_SUMMARY when that is set. Exits 1
if any command failed, 0 otherwise, 2 on a usage error or a list error.
"""
import codecs
import errno
import fcntl
import json
import os
import pty
import re
import shutil
import struct
import subprocess
import sys
import termios
import time

OK_RE = re.compile(rb"^ok\s")
FAIL_RE = re.compile(rb"^FAIL\b")

# The size of the terminal. 120 columns: nine lines in ten of a run are shorter (measured on
# run 51827767019: 4822 lines, 244 longer than 120, 117 longer than 160), and 120 columns
# of a 10 pixel wide cell are the 1280 pixels of the film with a margin. 36 rows of 19
# pixels are its 720 pixels less the bar on top.
TERM_COLS = 120
TERM_ROWS = 36
# What a command finds in its environment besides what this script was given.
TERM_ENV = {
    "TERM": "dumb",
    "NO_COLOR": "1",
    "PAGER": "cat",
    "GIT_PAGER": "cat",
    "SYSTEMD_PAGER": "cat",
    "BUILDKIT_PROGRESS": "plain",
}
# A silence longer than this is this long in the recording.
IDLE_LIMIT = 5.0
# Bounds of the recordings, in bytes of the files. Measured on run 51827767019 (24
# commands): 240 KiB of output in all, 56 KiB for the largest command; a recording is that
# plus about 30 bytes per piece. The bounds leave room for a command that prints fifty
# times as much, and stop one that prints without end from filling the report.
CAST_MAX_BYTES = 4 * 1024 * 1024
RUN_MAX_BYTES = 16 * 1024 * 1024
# Kept free in a recording for its end: the mark of a silence and the exit status, which
# with the longest times and numbers they can have are less than 150 bytes.
END_ROOM = 200


class ListError(Exception):
    """One or more errors in the list or its drop-ins; nothing may run."""


def commands(path):
    """[(line number, command), ...] of one list file."""
    found = []
    with open(path, encoding="utf-8") as f:
        for number, line in enumerate(f, 1):
            line = line.strip()
            if line and not line.startswith("#"):
                found.append((number, line))
    return found


def dropin_dir(list_path):
    """test/ci.d for test/ci.list."""
    return (list_path[: -len(".list")] if list_path.endswith(".list") else list_path) + ".d"


def entries(list_path):
    """[(file, line number, command), ...] in the order the commands run: the list, then
    its drop-ins in the byte order of their file names. Raises ListError naming every
    error found."""
    errors = []
    files = [list_path]
    directory = dropin_dir(list_path)
    if os.path.isdir(directory):
        for name in sorted(os.listdir(directory), key=os.fsencode):
            path = os.path.join(directory, name)
            if name.endswith(".list") and name != ".list":
                files.append(path)
            elif name != "README":
                errors.append(f"{path}: not a drop-in (only *.list files and README belong in {directory})")
    found = []
    first = {}
    for path in files:
        try:
            lines = commands(path)
        except (OSError, UnicodeDecodeError) as e:
            errors.append(f"{path}: cannot be read: {e.strerror if isinstance(e, OSError) else e}")
            continue
        if not lines and path != list_path:
            errors.append(f"{path}: an empty drop-in (no command)")
        for number, cmd in lines:
            place = f"{path}:{number}"
            if cmd in first:
                errors.append(f"{place}: `{cmd}` is already listed at {first[cmd]}")
            else:
                first[cmd] = place
                found.append((path, number, cmd))
    if errors:
        raise ListError("\n".join(errors))
    return found


class Recording:
    """The asciicast v2 file of one command, written as its output comes.

    limit is the most bytes the file may hold; clock returns seconds (a test passes its
    own). Times in the file start at zero and never go back; a silence longer than
    IDLE_LIMIT is shortened to it and marked."""

    def __init__(self, path, title, limit, clock=time.monotonic):
        self.path = path
        self.limit = limit
        self.clock = clock
        self.decoder = codecs.getincrementaldecoder("utf-8")("replace")
        self.start = self.last = clock()
        self.removed = 0.0  # seconds of silence taken out so far
        self.events = 0
        self.cut = False
        self.file = open(path, "wb")
        self.size = self.file.write(self.header(title))

    @staticmethod
    def header(title):
        """The first line of the file."""
        header = {"version": 2, "width": TERM_COLS, "height": TERM_ROWS, "title": title,
                  "idle_time_limit": IDLE_LIMIT, "env": {"TERM": TERM_ENV["TERM"]}}
        return json.dumps(header).encode() + b"\n"

    @staticmethod
    def note(limit):
        """The last output of a recording that was cut."""
        return (
            f"\r\n[the recording stops here: it reached its bound of {limit} bytes. "
            "The test went on; its result and the log are not affected.]\r\n"
        )

    @classmethod
    def end_size(cls, limit):
        """The bytes a recording needs to say that it was cut, and to end."""
        return len(json.dumps([0, "o", cls.note(limit)]).encode()) + 1 + END_ROOM

    @classmethod
    def fits(cls, title, limit):
        """Whether limit bytes hold the shortest recording there can be."""
        return len(cls.header(title)) + cls.end_size(limit) <= limit

    def _line(self, kind, text):
        """One event, at the time of the clock now. Returns the encoded line."""
        now = self.clock()
        gap = now - self.last
        self.last = now
        mark = b""
        if gap > IDLE_LIMIT:
            self.removed += gap - IDLE_LIMIT
            at = round(max(0.0, now - self.start - self.removed), 6)
            mark = json.dumps([at, "m", f"idle {gap:.1f}"]).encode() + b"\n"
        at = round(max(0.0, now - self.start - self.removed), 6)
        return mark + json.dumps([at, kind, text], ensure_ascii=False).encode() + b"\n"

    def _put(self, line):
        if self.size + len(line) > self.limit:  # never, by END_ROOM; the bound holds anyway
            self.cut = True
            return
        self.size += self.file.write(line)
        self.events += line.count(b"\n")
        self.file.flush()

    def write(self, data):
        """Records what the terminal received (bytes, as they came)."""
        text = self.decoder.decode(data)
        if self.cut or not text:
            return
        before = self.last, self.removed
        line = self._line("o", text)
        if self.size + len(line) + self.end_size(self.limit) > self.limit:
            self.cut = True
            self.last, self.removed = before  # the note comes when this output came
            line = self._line("o", self.note(self.limit))
        self._put(line)

    def close(self, status):
        """Ends the recording; returns what the results say of it."""
        self._put(self._line("m", f"exit {status}"))
        self.file.close()
        seconds = round(max(0.0, self.last - self.start - self.removed), 3)
        return {"file": os.path.basename(self.path), "bytes": self.size, "events": self.events,
                "seconds": seconds, "cut": self.cut}


def open_terminal():
    """A pseudo-terminal of TERM_COLS x TERM_ROWS: (the side this script reads, the side a
    command writes to). Output is processed as on any terminal (a line feed becomes
    CR LF); input is not canonical and has no minimum, so that a read from it returns at
    once with nothing instead of waiting for a key nobody will press."""
    reader, writer = pty.openpty()
    fcntl.ioctl(writer, termios.TIOCSWINSZ, struct.pack("HHHH", TERM_ROWS, TERM_COLS, 0, 0))
    attrs = termios.tcgetattr(writer)
    attrs[1] = termios.OPOST | termios.ONLCR
    attrs[3] &= ~(termios.ICANON | termios.ECHO | termios.ECHOE | termios.ECHOK | termios.ECHONL)
    attrs[6][termios.VMIN] = 0
    attrs[6][termios.VTIME] = 0
    termios.tcsetattr(writer, termios.TCSANOW, attrs)
    return reader, writer


def run_one(cmd, cast_path=None, cast_limit=CAST_MAX_BYTES):
    """Runs one command in the terminal; returns its result and what there is to say of
    its recording. With cast_path, what the terminal received is recorded there, up to
    cast_limit bytes; when they do not hold a recording at all there is no file and the
    second value says so ("missing"). Without cast_path nothing is recorded and the
    second value is None."""
    out = sys.stdout.buffer
    out.write(f"::group::{cmd}\n".encode())
    out.flush()
    start = time.monotonic()
    ok = fail = 0
    reader, writer = open_terminal()
    recording = Recording(cast_path, cmd, cast_limit) if cast_path and Recording.fits(cmd, cast_limit) else None
    try:
        proc = subprocess.Popen(
            ["sh", "-c", cmd], stdin=subprocess.DEVNULL, stdout=writer, stderr=writer,
            env={**os.environ, **TERM_ENV},
        )
    finally:
        os.close(writer)
    held_cr = False  # a CR at the end of a piece: the LF it belongs to may come next
    partial = b""  # the line that has not ended yet

    def count(line):
        nonlocal ok, fail
        if OK_RE.match(line):
            ok += 1
        elif FAIL_RE.match(line):
            fail += 1

    while True:
        try:
            data = os.read(reader, 65536)
        except OSError as e:
            # EIO: every process that held the terminal has closed it (the end of the
            # output, as the end of file of a pipe was).
            if e.errno != errno.EIO:
                raise
            data = b""
        if not data:
            break
        if recording:
            recording.write(data)
        # The log gets what a pipe would have carried: the CR the terminal put before
        # each LF is taken off again.
        if held_cr:
            data = b"\r" + data
        held_cr = data.endswith(b"\r")
        if held_cr:
            data = data[:-1]
        data = data.replace(b"\r\n", b"\n")
        out.write(data)
        out.flush()
        lines = (partial + data).split(b"\n")
        partial = lines.pop()
        for line in lines:
            count(line + b"\n")
    os.close(reader)
    if held_cr:
        partial += b"\r"
        out.write(b"\r")
    if partial:
        count(partial)
        # As before, a last line without its end is followed by the marker on the same
        # line; nothing is added.
    rc = proc.wait()
    seconds = round(time.monotonic() - start)
    out.write(b"::endgroup::\n")
    out.flush()
    result = {"cmd": cmd, "result": "pass" if rc == 0 else "fail", "seconds": seconds, "ok": ok, "fail": fail}
    cast = None
    if cast_path:
        cast = {"cmd": cmd, **(recording.close(rc) if recording else {
            "file": None, "bytes": 0, "events": 0, "seconds": 0.0, "cut": False,
            "missing": f"the recordings of the run reached their bound, {cast_limit} bytes were left for this one",
        }), "real_seconds": round(time.monotonic() - start, 3)}
    return result, cast


def table(results):
    lines = ["| test | result | seconds | checks ok | checks FAIL |", "|---|---|---|---|---|"]
    for r in results:
        res = "pass" if r["result"] == "pass" else "FAIL"
        lines.append(f"| `{r['cmd']}` | {res} | {r['seconds']} | {r['ok']} | {r['fail']} |")
    return "\n".join(lines) + "\n"


def main():
    listing = len(sys.argv) == 3 and sys.argv[1] == "--list"
    if len(sys.argv) != 3 or (sys.argv[1].startswith("-") and not listing):
        print(f"usage: {sys.argv[0]} <list> <out_prefix>\n       {sys.argv[0]} --list <list>", file=sys.stderr)
        return 2
    list_path = sys.argv[2] if listing else sys.argv[1]
    try:
        todo = entries(list_path)
    except ListError as e:
        for line in str(e).split("\n"):
            print(f"ci-list: error: {line}", file=sys.stderr)
        print("ci-list: nothing was run", file=sys.stderr)
        return 2
    if listing:
        for path, number, cmd in todo:
            print(f"{path}:{number}: {cmd}")
        return 0
    prefix = sys.argv[2]
    os.makedirs(os.path.dirname(os.path.abspath(prefix)), exist_ok=True)
    casts = prefix + "-casts"
    shutil.rmtree(casts, ignore_errors=True)
    os.makedirs(casts)
    results = []
    recordings = []
    recorded = 0
    for number, (_, _, cmd) in enumerate(todo, 1):
        limit = min(CAST_MAX_BYTES, RUN_MAX_BYTES - recorded)  # what is left of the bound of the run
        result, cast = run_one(cmd, os.path.join(casts, f"{number:02d}.cast"), limit)
        results.append(result)
        recordings.append(cast)
        recorded += cast["bytes"]
        with open(os.path.join(casts, "index.json"), "w", encoding="utf-8") as f:
            json.dump({"format": 1, "width": TERM_COLS, "height": TERM_ROWS, "idle_limit": IDLE_LIMIT,
                       "casts": recordings}, f, indent=2)
            f.write("\n")
        # Rewritten after every command: a job cancelled or timed out half-way still leaves
        # the results so far for the report.
        with open(prefix + ".json", "w", encoding="utf-8") as f:
            json.dump(results, f, indent=2)
            f.write("\n")
    md = table(results)
    with open(prefix + ".md", "w", encoding="utf-8") as f:
        f.write(md)
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as f:
            f.write("### Task tests (test/ci.list)\n\n" + md + "\n")
    failed = [r["cmd"] for r in results if r["result"] != "pass"]
    cut = sum(1 for c in recordings if c["cut"])
    missing = sum(1 for c in recordings if c.get("missing"))
    print(
        f"ci-list: {len(recordings) - missing} recording(s) in {casts}, {recorded} bytes"
        + (f", {cut} cut at the bound" if cut else "")
        + (f", {missing} test(s) without one (the bound of the run, {RUN_MAX_BYTES} bytes, was reached)" if missing else "")
    )
    print(f"ci-list: {len(results) - len(failed)} of {len(results)} test(s) passed")
    for cmd in failed:
        print(f"ci-list: FAILED: {cmd}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
