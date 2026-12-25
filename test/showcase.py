#!/usr/bin/env python3
"""Turns the output of test/showcase-guest.sh into the showcase captures and checks them.

Usage: test/showcase.py <raw guest output> <out_dir> <blank disk bytes> <product name>

Writes one file per capture to <out_dir> (the bytes the guest produced: plain text for a
command's output, text with escape sequences for a terminal screen) and <out_dir>/index.json,
which lists them in display order: {"vw_mode", "captures": [{"id", "title", "command",
"kind" ("screen" or "text"), "file", "exit_status"}]}. site/build.py renders them.

Every capture is checked: present, expected exit status, not empty, and containing the
text that proves it shows what its title says. Prints one `ok`/`FAIL` line per check and
exits 1 if any failed, 0 otherwise.
"""
import base64
import json
import os
import re
import sys

CAP_RE = re.compile(r"^@@CAP (\S+) (\d+)@@\n(.*?)^@@END@@$", re.M | re.S)
ANSI_RE = re.compile(r"\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b[@-_]")

fails = 0


def check(desc, cond):
    global fails
    if cond:
        print(f"ok   - {desc}")
    else:
        print(f"FAIL - {desc}")
        fails += 1
    return cond


def plain(data):
    return ANSI_RE.sub("", data.decode("utf-8", "replace"))


def specs(vw_mode, disk_bytes):
    """(id, title, command, kind, exit status, [text that must be there])."""
    if vw_mode == "run":
        vw = [
            ("vw-disk", "vw: the Disk view", "vw run disk.view", "screen", 0, ["Disk", "Unmount", "Sync"]),
            ("vw-wifi", "vw: the Wi-Fi view", "vw run wifi.view", "screen", 0, ["Wi-Fi", "Connect", "Turn off"]),
        ]
    else:
        vw = [
            ("vw-disk", "vw: the Disk example view passes the check", "vw check disk.view", "screen", 0,
             ['view "Disk"', "table fs", "exit status 0"]),
            ("vw-wifi", "vw: the Wi-Fi example view passes the check", "vw check wifi.view", "screen", 0,
             ['view "Wi-Fi"', "table networks", "exit status 0"]),
        ]
    return vw + [
        ("vw-broken", "vw: a view with a mistake is refused, with the place of the mistake",
         "vw check unknown-field.view", "screen", 0,
         ["/tmp/unknown-field.view:3:", ": error: ", "exit status 1"]),
        ("rang-help", "rang: the system command", "rang --help", "text", 0, ["usage: rang <verb>", "status", "update"]),
        ("ao-help", "ao: the package command", "ao --help", "text", 0, ["usage: ao <verb>", "add", "search"]),
        ("installer-help", "installer: usage", "installer help", "text", 0, ["installer plan --disk", "installer run"]),
        ("installer-plan", "installer: the plan for a blank disk (nothing is changed)",
         "installer plan --disk /dev/vda --dry-run", "text", 0,
         ["plan for /dev/vda (nothing is changed)", f"size:  {disk_bytes} bytes", "EFI System Partition", "LUKS2"]),
    ]


def main():
    if len(sys.argv) != 5:
        print(f"usage: {sys.argv[0]} <raw> <out_dir> <disk_bytes> <product name>", file=sys.stderr)
        return 2
    raw_path, out_dir, disk_bytes, product = sys.argv[1:5]
    with open(raw_path, encoding="utf-8", errors="replace") as f:
        raw = f.read().replace("\r", "")

    check("the guest capture script ran to its end", "@@SHOWCASE-DONE@@" in raw)
    m = re.search(r"^@@VWMODE (run|check)@@$", raw, re.M)
    vw_mode = m.group(1) if m else "check"
    check("the guest reported which vw mode it captured", bool(m))

    got = {}
    for cap_id, rc, body in CAP_RE.findall(raw):
        try:
            got[cap_id] = (int(rc), base64.b64decode(body, validate=False))
        except ValueError:
            got[cap_id] = (int(rc), b"")

    os.makedirs(out_dir, exist_ok=True)
    captures = []
    for cap_id, title, command, kind, want_rc, needles in specs(vw_mode, disk_bytes):
        if not check(f"{cap_id}: captured", cap_id in got):
            continue
        rc, data = got[cap_id]
        text = plain(data)
        check(f"{cap_id}: exit status {want_rc} (got {rc})", rc == want_rc)
        check(f"{cap_id}: not empty", bool(text.strip()))
        for needle in needles:
            check(f"{cap_id}: shows {needle!r}", needle in text)
        name = cap_id + (".ansi" if kind == "screen" else ".txt")
        with open(os.path.join(out_dir, name), "wb") as f:
            f.write(data)
        # In the log too, so that a capture can be read where the test ran.
        print(f"--- {cap_id} ({kind}): $ {command}")
        print("\n".join("    " + line for line in text.rstrip().split("\n")))
        captures.append(
            {"id": cap_id, "title": title, "command": command, "kind": kind, "file": name, "exit_status": rc}
        )

    index = {"product": product, "vw_mode": vw_mode, "captures": captures}
    with open(os.path.join(out_dir, "index.json"), "w", encoding="utf-8") as f:
        json.dump(index, f, indent=2)
        f.write("\n")
    if fails:
        print(f"showcase: {fails} check(s) FAILED above", file=sys.stderr)
        return 1
    print(f"showcase: all checks passed, {len(captures)} capture(s) in {out_dir} (vw mode: {vw_mode})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
