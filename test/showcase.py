#!/usr/bin/env python3
"""Turns the output of test/showcase-guest.sh into the showcase captures and checks them.

Usage: test/showcase.py <raw guest output> <out_dir> <blank disk bytes> <product name>

Writes one file per capture to <out_dir> (the bytes the guest produced: plain text for a
command's output, text with escape sequences for a terminal screen) and <out_dir>/index.json,
which lists them in display order: {"format": 2, "product", "vw_mode", "captures": [{"id",
"title", "note", "command", "keys", "kind" ("screen" or "text"), "shows", "file",
"exit_status"}]} (site/lib.py describes the fields). site/build.py renders them.

Every capture is checked before it is recorded: present, expected status, not empty, and
holding what its title says it shows. A view drawn by `vw run` must show the data of its
sources in the shape those sources give it (so many rows of a table, the columns of a
chart, a line of a stream), must not be an empty frame (site/lib.py view_frame_problems:
the same test site/check.py applies to the published site), and `vw run` must have ended
on Ctrl-c. A capture that fails a check is printed here and is NOT recorded: the report
never shows a frame that did not get its data. Prints one `ok`/`FAIL` line per check and
exits 1 if any failed, 0 otherwise.
"""
import base64
import json
import os
import re
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "site"))
import lib  # noqa: E402  (site/lib.py: strip_ansi, view_frame_problems)

CAP_RE = re.compile(r"^@@CAP (\S+) (\d+)@@\n(.*?)^@@END@@$", re.M | re.S)
QUIT_RE = re.compile(r"^@@QUIT (\S+) (\S+)@@$", re.M)

fails = 0


def check(desc, cond):
    global fails
    if cond:
        print(f"ok   - {desc}")
    else:
        print(f"FAIL - {desc}")
        fails += 1
    return cond


# --- what each view must show ---------------------------------------------------------------
# Each function gets the lines of the screen (plain text, right-trimmed) and returns
# [(what is checked, True/False)].

SERVICE_ROW = r"[█> ] \S+ +(· started|stopped|█ [a-z]+)"
PACKAGE_ROW = r"[█> ] \S+ +\S+ +\{\S+\} .*"
PROCESS_ROW = r"[█> ] \d+ +\S+ +\d[\d.]*[kmg]? +\S.*"
DISK_ROW = r"[█> ] \S+ +[0-9.]+[A-Za-z]* +[0-9.]+[A-Za-z]* +[0-9.]+[A-Za-z]* +\d+% +/\S*"


def matching(lines, regex):
    return [line for line in lines if re.fullmatch(regex, line)]


def rows_check(lines, regex, at_least, what):
    n = len(matching(lines, regex))
    return (f"at least {at_least} rows in the shape of {what} ({n} on the screen)", n >= at_least)


def under(lines, start_regex):
    """The lines after the first one matching start_regex, up to the first blank one."""
    for i, line in enumerate(lines):
        if re.fullmatch(start_regex, line):
            rest = lines[i + 1 :]
            return rest[: rest.index("")] if "" in rest else rest
    return []


def services(lines):
    rows = under(lines, r"  name +state")
    heading = re.search(r"^█ services (\d+) rows ", "\n".join(lines), re.M)
    return [
        rows_check(lines, SERVICE_ROW, 5, "`rc-status -s` (a name, a state)"),
        ("the heading counts the rows of the table", bool(heading) and int(heading.group(1)) >= 5),
        ("the third row is the selected one, and the only one",
         len(rows) >= 3 and rows[2].startswith("█ ") and sum(r.startswith("█ ") for r in rows) == 1),
        ("the buttons that act on the selected service are drawn",
         any("[ Start ]" in line and "[ Restart ]" in line for line in lines)),
    ]


def filtered(lines):
    heading = re.search(r"^█ Packages (\d+)/(\d+) rows  /lib_ ", "\n".join(lines), re.M)
    shown, total = (int(heading.group(1)), int(heading.group(2))) if heading else (0, 0)
    rows = [r for r in under(lines, r"  package +arch +origin +licence") if re.fullmatch(PACKAGE_ROW, r)]
    return [
        ("the heading shows the filter being typed and how many rows it keeps "
         f"({shown} of {total})", bool(heading) and 0 < shown < total),
        rows_check(lines, PACKAGE_ROW, 2, "`apk list -I` (package, architecture, {origin})"),
        (f"the rows on the screen are the {shown} the filter keeps, or a screenful of them",
         bool(rows) and (len(rows) == shown or len(rows) >= 20)),
        ("every row on the screen contains the filter text", bool(rows) and all("lib" in r.lower() for r in rows)),
        ("the keys of the filter are in the status bar", any("type to filter" in line for line in lines)),
    ]


def processes(lines):
    text = "\n".join(lines)
    chart = re.search(r"^─ Memory available ([0-9.]+) (KiB|MiB|GiB)  last (\d+) values ─", text, re.M)
    return [
        ("the line of text from `uname -sr`", bool(re.search(r"^  Kernel: \S+ \S+$", text, re.M))),
        ("the line of text from /proc/loadavg", bool(re.search(r"^  Load: \d+\.\d+ +\d+\.\d+ +\d+\.\d+ ", text, re.M))),
        ("the heading of the chart shows its latest value", bool(chart) and float(chart.group(1)) > 0),
        ("the chart has at least 8 values, one a second", bool(chart) and int(chart.group(3)) >= 8),
        ("the chart is a line on a scale with both its ends",
         len(matching(lines, r" +[0-9.]+ [KMG]iB ┤.*")) == 2 and bool(matching(lines, r" +(│|[0-9.]+ [KMG]iB ┤).*─{8,}.*"))),
        rows_check(lines, PROCESS_ROW, 5, "`ps -o pid,user,vsz,comm`"),
        ("the first process is the selected row", bool(under(lines, r"  pid +user +vsz +command")[:1])
         and under(lines, r"  pid +user +vsz +command")[0].startswith("█ ")),
    ]


def form(lines):
    log = [line for line in lines if re.match(r"  [A-Z][a-z]{2} [ \d]\d \d\d:\d\d:\d\d \S+ \S+\.\S+ ", line)]
    sent = [i for i, line in enumerate(log) if line.endswith(" view: sent from the form of this view")]
    started = [i for i, line in enumerate(log)
               if re.search(r" showcase: the (showcase started the system logger|system logger was already running)$", line)]
    return [
        (f"the stream shows the lines of the system log ({len(log)} on the screen)", len(log) >= 2),
        ("among them the line the showcase logged before the view was opened", bool(started)),
        ("the note sent with Enter went through `logger` and came back in the stream, after that line",
         bool(sent) and bool(started) and sent[-1] > started[0]),
        ("the form is drawn under the stream", "  Add a note:" in lines),
        ("its field holds the second note, typed and not sent",
         any(re.fullmatch(r"█   Message: typed, not sent_?", line) for line in lines)),
        ("the second note is not in the log", not any("typed, not sent" in line for line in log)),
    ]


def confirm(lines):
    text = "\n".join(lines)
    argv = re.search(r"│ umount -- (/\S*) *│", text)
    selected = [line for line in matching(lines, DISK_ROW) if line.startswith("> ")]
    return [
        rows_check(lines, DISK_ROW, 1, "`df -P -h` (device, three sizes, a percentage, a mount point)"),
        ("the confirmation is open, named after the button", "┌ Confirm: Unmount ─" in text),
        ("it asks before running", "Run this command as root?" in text),
        ("it shows the command as it would run, one argument per word", bool(argv)),
        ("the argument is the mount point of the selected row",
         bool(argv) and len(selected) == 1 and selected[0].endswith(" " + argv.group(1))),
        ("the answer in focus is No", "█ No    [ Yes ]" in text),
        ("the Unmount button under it has the focus", "  █ Unmount " in text),
    ]


def specs(disk_bytes):
    """The captures, in the order the report shows them: the drawn views first."""
    examples = "views/examples"
    return [
        {"id": "vw-services", "title": "vw: a table and its selection", "command": "vw run services.view",
         "keys": ["j", "j"], "shows": "data", "checks": services,
         "note": f"The services of this machine ({examples}/services.view: the output of rc-status -s, "
                 "read again every 5 s). j moves the selection down: the third row is the selected one, "
                 "and the buttons under the table act on it."},
        {"id": "vw-filter", "title": "vw: the filter of a table", "command": "vw run packages.view",
         "keys": ["/", "l", "i", "b"], "shows": "data", "checks": filtered,
         "note": "The installed packages (a view written for the showcase: the output of apk list -I). "
                 "/ opens the filter; the rows that contain the text typed after it stay, and the heading "
                 "counts them against all the rows."},
        {"id": "vw-processes", "title": "vw: text, a chart, a table and buttons in one view",
         "command": "vw run processes.view", "keys": [], "shows": "data", "checks": processes,
         "note": "Two lines of text (uname -sr, /proc/loadavg), a chart that gains one value a second "
                 "(the memory available, flat on an idle machine), the processes, two buttons (a view "
                 "written for the showcase, with the tools of the base image). No key was pressed."},
        {"id": "vw-form", "title": "vw: a stream and a form", "command": "vw run syslog.view",
         "keys": ["Tab", "sent from the form of this view", "Enter", "typed, not sent"],
         "shows": "data", "checks": form,
         "note": f"{examples}/syslog.view: the system log followed as it grows, and a form whose field "
                 "becomes the argument of logger. The first note was typed and sent with Enter: it is the "
                 "last line of the log. The second is typed and not sent. The system logger does not run "
                 "in the live image: the showcase starts it before opening the view, and says so in the log."},
        {"id": "vw-confirm", "title": "vw: an action asks before it runs", "command": "vw run disk.view",
         "keys": ["j", "Tab", "Enter"], "shows": "data", "checks": confirm,
         "note": f"{examples}/disk.view: j selects the next file system, Tab goes to the Unmount button, "
                 "Enter presses it. The confirmation shows the command exactly as it would run, for the "
                 "selected row, with No in focus. It was left unanswered: nothing was unmounted."},
        {"id": "vw-broken", "title": "vw: a view with a mistake is refused, with the place of the mistake",
         "command": "vw check unknown-field.view", "kind": "screen",
         "note": "The file, then its check: the line and column of the mistake, exit status 1. No view is drawn.",
         "needles": ["/tmp/unknown-field.view:3:", ": error: ", "exit status 1"]},
        {"id": "installer-plan", "title": "installer: the plan for a blank disk (nothing is changed)",
         "command": "installer plan --disk /dev/vda --dry-run",
         "needles": ["plan for /dev/vda (nothing is changed)", f"size:  {disk_bytes} bytes",
                     "EFI System Partition", "LUKS2"]},
        {"id": "rang-help", "title": "rang: the system command", "command": "rang --help",
         "needles": ["usage: rang <verb>", "status", "update"]},
        {"id": "ao-help", "title": "ao: the package command", "command": "ao --help",
         "needles": ["usage: ao <verb>", "add", "search"]},
        {"id": "installer-help", "title": "installer: usage", "command": "installer help",
         "needles": ["installer plan --disk", "installer run"]},
    ]


def check_capture(spec, status, data, quit_status):
    """Runs every check of one capture; True if all passed."""
    cap_id = spec["id"]
    text = lib.strip_ansi(data.decode("utf-8", "replace"))
    view = spec.get("shows") == "data"
    lines = lib.view_lines(text) if view else [line.rstrip() for line in text.split("\n")]
    if view or spec.get("kind") == "screen":
        good = check(f"{cap_id}: every step in the terminal was met in time"
                     + ("" if status == 0 else " (no terminal)" if status == 127 else f" (step {status} was not)"),
                     status == 0)
    else:
        good = check(f"{cap_id}: exit status 0 (got {status})", status == 0)
    good &= check(f"{cap_id}: not empty", bool(text.strip()))
    for needle in spec.get("needles", []):
        good &= check(f"{cap_id}: shows {needle!r}", needle in text)
    if view:
        problems = lib.view_frame_problems(text)
        good &= check(f"{cap_id}: a view with its data, not an empty frame"
                      + (f" ({'; '.join(problems)})" if problems else ""), not problems)
        good &= check(f"{cap_id}: no source of the view failed (nothing is marked stale or ended)",
                      not re.search(r"stale \(|ended \(", text))
        for desc, cond in spec["checks"](lines):
            good &= check(f"{cap_id}: {desc}", cond)
        good &= check(f"{cap_id}: Ctrl-c ended vw run with status 130 (got {quit_status})", quit_status == "130")
    return good, text


def main():
    if len(sys.argv) != 5:
        print(f"usage: {sys.argv[0]} <raw> <out_dir> <disk_bytes> <product name>", file=sys.stderr)
        return 2
    raw_path, out_dir, disk_bytes, product = sys.argv[1:5]
    with open(raw_path, encoding="utf-8", errors="replace") as f:
        raw = f.read().replace("\r", "")

    check("the guest capture script ran to its end", "@@SHOWCASE-DONE@@" in raw)

    got = {}
    for cap_id, status, body in CAP_RE.findall(raw):
        try:
            got[cap_id] = (int(status), base64.b64decode(body, validate=False))
        except ValueError:
            got[cap_id] = (int(status), b"")
    quits = dict(QUIT_RE.findall(raw))

    os.makedirs(out_dir, exist_ok=True)
    captures = []
    for spec in specs(disk_bytes):
        cap_id = spec["id"]
        if not check(f"{cap_id}: captured", cap_id in got):
            continue
        status, data = got[cap_id]
        kind = "screen" if spec.get("shows") or spec.get("kind") == "screen" else "text"
        good, text = check_capture(spec, status, data, quits.get(cap_id, "none"))
        # In the log too, so that a capture can be read where the test ran.
        print(f"--- {cap_id} ({kind}{'' if good else ', NOT recorded'}): $ {spec['command']}")
        print("\n".join("    " + line for line in text.rstrip().split("\n")))
        if not good:
            continue
        name = cap_id + (".ansi" if kind == "screen" else ".txt")
        with open(os.path.join(out_dir, name), "wb") as f:
            f.write(data)
        cap = {"id": cap_id, "title": spec["title"], "command": spec["command"], "kind": kind,
               "file": name, "exit_status": status}
        cap.update({k: spec[k] for k in ("note", "keys", "shows") if spec.get(k)})
        captures.append(cap)

    index = {"format": 2, "product": product, "vw_mode": "run", "captures": captures}
    with open(os.path.join(out_dir, "index.json"), "w", encoding="utf-8") as f:
        json.dump(index, f, indent=2)
        f.write("\n")
    if fails:
        print(f"showcase: {fails} check(s) FAILED above", file=sys.stderr)
        return 1
    print(f"showcase: all checks passed, {len(captures)} capture(s) in {out_dir}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
