#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Commands generator (D05.6, T05.5). Started by run.sh, which passes the recipe values.

Five inputs, each pinned by checksum in <out>/SOURCES.lock:

  tldr      candidate command names and their one-line descriptions (pages/common, pages/linux)
  popcon    how many machines installed each Debian package (the popularity weight)
  contents  which Debian package ships which executable
  alpine    which Alpine package provides which command (the `cmd:` provides)
  mise      the mise registry: tool names, aliases, bins, descriptions

Outputs, all deterministic for the same inputs (sorted, no dates):

  <out>/generated/{apk,deb,mise}.cmd   generated lines, one route per file
  <out>/generated/overrides.cmd        a copy of the hand-written overrides.cmd, read last
                                       (deb-exclude, also hand-written, lists the Debian
                                       packages that are never a deb route)
  <out>/ATTRIBUTION                    where the data comes from, and under which terms
  <out>/SOURCES.lock                   one checksum line per input
  --alpine-idx FILE                    on request: command<TAB>package for every Alpine
                                       `cmd:` provide. Not kept in the repository: real
                                       command names trip scripts/privacy-check.

Only the Python standard library; archives are read in memory, never unpacked to disk.
"""
import argparse
import gzip
import hashlib
import os
import re
import shutil
import subprocess
import sys
import tarfile
import time
import urllib.request
import zipfile
from collections import defaultdict

try:
    import tomllib
except ImportError:  # Python < 3.11
    sys.exit("gen-commands: python3 >= 3.11 is needed (tomllib)")

DEBIAN_SUITE = "trixie"  # Q05.2: the suite of the default box
DEBIAN_ARCH = {"x86_64": "amd64"}
KEEP_TOP = 1000  # step 2: candidates kept by popularity
DEB_RANK_MAX = 5000  # step 3: a deb route needs a package this popular
DESCRIPTION_MAX = 80
NAME = re.compile(r"[A-Za-z0-9._+-]+")
PACKAGE = re.compile(r"[A-Za-z0-9][A-Za-z0-9._+-]*")
LOCK_ROW = re.compile(r"[a-z]+ sha256:[0-9a-f]{64}( \S+)+")
ALIAS_PAGE = re.compile(r"\s*This command is an alias of `([^` ]+)")
BIN_DIRS = (b"usr/bin", b"usr/sbin", b"bin", b"sbin")
LOCK_HEADER = """\
# SOURCES.lock: the inputs of generated/, written by tools/gen-commands/run.sh. Do not edit.
# One line per input: <name> sha256:<hex> <url>... For an input made of several files
# the checksum is the one of the files concatenated in the order of the URLs.
"""


def die(msg, code=1):
    print(f"gen-commands: {msg}", file=sys.stderr)
    sys.exit(code)


def sources(mirror, branch, arch):
    """(name, [(file name in the cache, URL)]) for the five inputs, in lock order."""
    deb_arch = DEBIAN_ARCH.get(arch) or die(f"no Debian architecture known for ARCH={arch}")
    alpine = f"{mirror}/{branch}"
    return [
        ("tldr", [("tldr.zip", "https://github.com/tldr-pages/tldr/releases/latest/download/tldr.zip")]),
        ("popcon", [("popcon-by_inst", "https://popcon.debian.org/by_inst")]),
        ("contents", [(f"Contents-{deb_arch}.gz", f"https://deb.debian.org/debian/dists/{DEBIAN_SUITE}/main/Contents-{deb_arch}.gz")]),
        ("alpine", [(f"APKINDEX-{repo}.tar.gz", f"{alpine}/{repo}/{arch}/APKINDEX.tar.gz") for repo in ("main", "community")]),
        ("mise", [("mise.tar.gz", "https://github.com/jdx/mise/archive/refs/heads/main.tar.gz")]),
    ]


# --- inputs: cache, download, checksum -------------------------------------------------


def digest(paths):
    h = hashlib.sha256()
    for p in paths:
        with open(p, "rb") as f:
            while chunk := f.read(1 << 20):
                h.update(chunk)
    return h.hexdigest()


def download(url, dest):
    """Fetch url into dest (through a .part file); three tries, like build.sh (F13)."""
    err = None
    for attempt in range(3):
        try:
            req = urllib.request.Request(url, headers={"User-Agent": "gen-commands"})
            with urllib.request.urlopen(req, timeout=120) as r, open(dest + ".part", "wb") as f:
                shutil.copyfileobj(r, f, 1 << 20)
            os.replace(dest + ".part", dest)
            return None
        except OSError as e:  # URLError, HTTPError, timeouts, disk errors
            err = e
            time.sleep(2 * attempt)
    return err


def read_lock(path):
    """{name: (checksum, [url])} from SOURCES.lock, {} if there is none.

    A row that is not `<name> sha256:<64 hex digits> <url>...`, or a second row for a
    name, refuses the run (exit 3) in every mode: a lock that can be read in two ways pins
    nothing, and a row that is skipped in silence is an input that nobody pinned.
    """
    lock = {}
    if os.path.exists(path):
        with open(path) as f:
            for n, line in enumerate(f, 1):
                row = line.split()
                if not row or row[0].startswith("#"):
                    continue
                if not LOCK_ROW.fullmatch(" ".join(row)):
                    die(f"{path}:{n}: not `<name> sha256:<64 hex digits> <url>...`; fix or delete the lock, nothing written", 3)
                if row[0] in lock:
                    die(f"{path}:{n}: a second row for `{row[0]}`; fix or delete the lock, nothing written", 3)
                lock[row[0]] = (row[1][7:], row[2:])
    return lock


def pins(srcs, lock, locked):
    """{name: checksum} for the inputs of this run that the lock pins, before any input is
    read or downloaded.

    The lock pins a run when it has exactly one row per input of the run, for the URLs of
    the run: the names are compared as sets, not counted. Anything else (an input without
    a row, a row for no input, a row for other URLs, as after an Alpine branch bump)
    refuses a --locked run (exit 3); in the other modes it is said, the input is read
    again and the lock is written again.
    """
    urls = {name: [u for _, u in files] for name, files in srcs}
    problems = [f"no row for `{name}`" for name in urls if name not in lock]
    problems += [f"unexpected row `{name}`" for name in lock if name not in urls]
    problems += [f"`{name}` is pinned for other URLs" for name in urls if name in lock and lock[name][1] != urls[name]]
    if problems and locked:
        die("--locked: SOURCES.lock does not pin exactly the inputs of this run (" + "; ".join(problems) + "), nothing written", 3)
    for problem in problems:
        print(f"gen-commands: SOURCES.lock: {problem}")
    return {name: lock[name][0] for name in urls if name in lock and lock[name][1] == urls[name]}


def obtain(srcs, cache, pinned, mode, offline):
    """Make every input present in the cache; return {name: checksum}.

    default  a cached input is used when it matches its pin, otherwise it is downloaded
             and, if upstream has moved, re-pinned (the new lock shows in `git diff`)
    locked   as default, but an input that does not match its pin is an error (exit 3);
             `pins` has already refused a lock that does not pin every input
    update   download everything again
    offline  use the cache as it is, never download (with default or locked)
    """
    os.makedirs(cache, exist_ok=True)
    sums, failed, drift = {}, [], []
    for name, files in srcs:
        paths = [os.path.join(cache, f) for f, _ in files]
        have = all(os.path.exists(p) for p in paths)
        if offline:
            if not have:
                failed.append(f"{name}: not in {cache} ({', '.join(f for f, _ in files)})")
                continue
        elif mode == "update" or not have or digest(paths) != pinned.get(name):
            errs = [f"{name}: cannot fetch {url}: {e}" for (_, url), p in zip(files, paths) if (e := download(url, p))]
            if errs:
                failed += errs
                continue
            print(f"gen-commands: downloaded {name}")
        sums[name] = digest(paths)
        if name in pinned and sums[name] != pinned[name]:
            drift.append(name)
            print(f"gen-commands: {name} differs from the lock: was {pinned[name][:16]}, is {sums[name][:16]}")
    if failed:
        die("inputs missing, nothing written:\n  " + "\n  ".join(failed))
    if mode == "locked" and sums != pinned:
        die("--locked: the inputs do not match SOURCES.lock (" + ", ".join(drift or sorted(sums.keys() ^ pinned.keys())) + "), nothing written", 3)
    return sums


# --- parsers -------------------------------------------------------------------------


def shorten(text):
    """One line of plain text, at most DESCRIPTION_MAX characters."""
    text = " ".join(text.replace("`", "").split()).rstrip(".")
    if len(text) > DESCRIPTION_MAX:
        text = text[: DESCRIPTION_MAX - 2].rsplit(" ", 1)[0].rstrip(" ,;:.(-") + "..."
    return text


def read_tldr(path):
    """{command: description} from pages/common and pages/linux (linux wins).

    The page file name is the command in lower case; the title keeps the real case
    (`# Xephyr` in xephyr.md), so the title is used when it differs only by case. The
    description is the first line of the summary (step 4).
    """
    pages = {}
    with zipfile.ZipFile(path) as z:
        members = z.namelist()
        for platform in ("common", "linux"):
            prefix = f"pages/{platform}/"
            for m in sorted(members):
                name = m[len(prefix) : -3]
                if not (m.startswith(prefix) and m.endswith(".md")) or "/" in name:
                    continue
                lines = z.read(m).decode("utf-8", "replace").splitlines()
                title = lines[0][2:].strip() if lines and lines[0].startswith("# ") else ""
                if title.lower() == name:
                    name = title
                if NAME.fullmatch(name):
                    pages[name] = next((ln[1:] for ln in lines if ln.startswith(">")), "")
    # A page that only says "This command is an alias of `x ...`." takes the summary of x.
    alias = {name: m.group(1) for name, text in pages.items() if (m := ALIAS_PAGE.match(text))}
    for name, original in alias.items():
        if original in pages and original not in alias:
            pages[name] = pages[original]
    return {name: shorten(text) for name, text in pages.items()} or die(f"{path}: no pages/common or pages/linux pages")


def read_popcon(path):
    """({package: installations}, {package: rank}) from the by_inst table."""
    inst, rank = {}, {}
    with open(path, "rb") as f:
        for line in f:
            p = line.split(None, 3)
            # "<rank> <name> <inst> ..."; comments start with '#', the last line is a total.
            if len(p) >= 3 and p[0].isdigit() and p[2].isdigit():
                name = p[1].decode("ascii", "replace")
                if PACKAGE.fullmatch(name) and name != "Total":
                    inst[name], rank[name] = int(p[2]), int(p[0])
    return (inst, rank) if inst else die(f"{path}: no package lines, not a by_inst table")


def read_contents(path, wanted):
    """{command: {package}} for the wanted commands found in a bin directory."""
    owners, lines = defaultdict(set), 0
    with gzip.open(path, "rb") as f:
        for line in f:
            lines += 1
            if not line.startswith(BIN_DIRS):
                continue
            p = line.rsplit(None, 1)  # "<path>  <section/package>[,<section/package>...]"
            if len(p) != 2:
                continue
            where, _, base = p[0].rstrip().rpartition(b"/")
            name = base.decode("utf-8", "replace")
            if where in BIN_DIRS and name in wanted:
                owners[name].update(pkg.rsplit(b"/", 1)[-1].decode("ascii", "replace") for pkg in p[1].split(b","))
    return owners if lines else die(f"{path}: empty Contents index")


def read_apkindex(paths):
    """{command: package}: the provider of every `cmd:` in main then community.

    Several packages can provide one command. The pick, in order: the package named like
    the command, the highest provider priority (`k:`), main before community, the shortest
    package name, the alphabetically first.
    """
    providers = defaultdict(list)
    for order, path in enumerate(paths):
        with tarfile.open(path) as t:
            index = t.extractfile("APKINDEX").read().decode("utf-8", "replace")
        for stanza in index.split("\n\n"):
            field = {ln[0]: ln[2:] for ln in stanza.split("\n") if ln[1:2] == ":"}
            pkg = field.get("P")
            if not pkg:
                continue
            prio = int(field["k"]) if field.get("k", "").isdigit() else 0
            for token in field.get("p", "").split():
                if token.startswith("cmd:"):
                    cmd = token[4:].split("=")[0]
                    providers[cmd].append((pkg != cmd, -prio, order, len(pkg), pkg))
    return {cmd: min(p)[-1] for cmd, p in providers.items()} or die("no cmd: provides in the Alpine index")


def read_mise(path):
    """({command: tool}, {tool: description}) from registry/<tool>.toml in the archive.

    A command maps to the tool of that name first, then to a tool with that alias, then to a
    tool that lists it in `bins`.
    """
    names, descriptions = {}, {}
    with tarfile.open(path) as t:
        for m in t:
            parts = m.name.split("/")
            if len(parts) != 3 or parts[1] != "registry" or not parts[2].endswith(".toml") or not m.isfile():
                continue
            tool = parts[2][:-5]
            entry = tomllib.loads(t.extractfile(m).read().decode("utf-8"))
            descriptions[tool] = shorten(str(entry.get("description", "")))
            for prio, cmds in enumerate(([tool], entry.get("aliases", []), entry.get("bins", []))):
                for cmd in cmds:
                    names[cmd] = min(names.get(cmd, (prio, tool)), (prio, tool))
    return ({cmd: tool for cmd, (_, tool) in names.items()}, descriptions) if names else die(f"{path}: no registry/*.toml")


def read_exclude(path):
    """The Debian packages of deb-exclude: one per line, `#` starts a comment."""
    with open(path) as f:
        return {word for line in f for word in line.split("#")[0].split()}


def override_names(path):
    """The command names overrides.cmd defines (the first word of each command line)."""
    names = set()
    with open(path) as f:
        for line in f:
            word = line.split()[:1]
            if word and not word[0].startswith(("#", "@")):
                names.add(word[0])
    return names


# --- the pipeline ----------------------------------------------------------------------


def generate(cache, srcs, overrides, excluded):
    """Steps 1 to 5 of D05.6. Returns ({route: [line]}, {command: package}, report lines)."""
    path = {name: [os.path.join(cache, f) for f, _ in files] for name, files in srcs}
    tldr = read_tldr(path["tldr"][0])  # 1: candidates
    inst, rank = read_popcon(path["popcon"][0])
    found = read_contents(path["contents"][0], tldr)
    # A package of deb-exclude is not a provider: its commands cannot work in a box.
    owners = {cmd: pkgs - excluded for cmd, pkgs in found.items() if pkgs - excluded}
    alpine = read_apkindex(path["alpine"])
    mise, mise_desc = read_mise(path["mise"][0])

    # 2: the Debian package of each candidate is its most installed owner; keep the
    # KEEP_TOP most installed candidates, plus every candidate Alpine provides.
    debian = {cmd: min(pkgs, key=lambda p: (-inst.get(p, 0), p)) for cmd, pkgs in owners.items()}
    top = sorted(debian, key=lambda cmd: (-inst.get(debian[cmd], 0), cmd))[:KEEP_TOP]
    kept = set(top) | (tldr.keys() & alpine.keys())

    # 3 and 4: route and description. 5: a name defined in overrides.cmd is left to it.
    lines, dropped = {"apk": [], "deb": [], "mise": []}, 0
    for cmd in sorted(kept - overrides):
        if cmd in alpine:
            route, target = "apk", alpine[cmd]
        elif cmd in mise:
            route, target = "mise", mise[cmd]
        elif rank.get(debian[cmd], DEB_RANK_MAX + 1) <= DEB_RANK_MAX:
            route, target = "deb", debian[cmd]
        else:
            dropped += 1
            continue
        if not PACKAGE.fullmatch(target):
            dropped += 1
            continue
        text = tldr[cmd] or (mise_desc.get(mise[cmd], "") if cmd in mise else "")
        quoted = ' "' + text.replace("\\", "\\\\").replace('"', '\\"') + '"' if text else ""
        lines[route].append(f"{cmd} {route} {target}{quoted}")
    report = [
        f"candidates (tldr pages, common + linux): {len(tldr)}",
        f"with a Debian package: {len(debian)} (and {len(found) - len(owners)} only in packages of deb-exclude), kept by popularity: {len(top)}; provided by Alpine: {len(tldr.keys() & alpine.keys())}",
        f"kept: {len(kept)}, left to overrides.cmd: {len(kept & overrides)}, dropped (no route): {dropped}",
    ]
    return lines, alpine, report


def attribution(srcs):
    url = {name: " ".join(u for _, u in files) for name, files in srcs}
    return f"""\
Attribution for the commands database (commands/generated/)

The files in commands/generated/ are produced by tools/gen-commands/run.sh from the five
inputs below. commands/SOURCES.lock records the checksum of each input.

tldr-pages
  Project: https://github.com/tldr-pages/tldr
  Input:   {url["tldr"]} (pages/common, pages/linux)
  Terms:   Copyright (c) the tldr-pages team and contributors. Licensed under the Creative
           Commons Attribution 4.0 International License (CC BY 4.0):
           https://creativecommons.org/licenses/by/4.0/
  Used:    the command names and the one-line descriptions.
  Changes: a description is the first line of the page summary (for a page that is only
           an alias, of the page it names), with the markup removed, shortened to
           {DESCRIPTION_MAX} characters.

mise registry
  Project: https://github.com/jdx/mise (registry/*.toml)
  Input:   {url["mise"]}
  Terms:   MIT License (https://github.com/jdx/mise/blob/main/LICENSE):

           Copyright (c) 2025 Jeff Dickey

           Permission is hereby granted, free of charge, to any person obtaining a copy
           of this software and associated documentation files (the "Software"), to deal
           in the Software without restriction, including without limitation the rights
           to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
           copies of the Software, and to permit persons to whom the Software is
           furnished to do so, subject to the following conditions:

           The above copyright notice and this permission notice shall be included in all
           copies or substantial portions of the Software.

           THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
           IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
           FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
           AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
           LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
           OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
           SOFTWARE.

  Used:    tool names, aliases and bins for the mise route; a description where tldr-pages
           has none.
  Changes: a description is shortened to {DESCRIPTION_MAX} characters.

Debian Popularity Contest
  Input:   {url["popcon"]}
  Terms:   public statistics; no text is copied.
  Used:    how many machines installed a package, to pick which commands are listed.

Debian archive, Contents index ({DEBIAN_SUITE}, main)
  Input:   {url["contents"]}
  Terms:   facts about the archive (which package ships which file); no text is copied.
  Used:    the package behind a command, for the deb route.

Alpine Linux package index
  Input:   {url["alpine"]}
  Terms:   facts about the repositories (which package provides which command); no text
           is copied.
  Used:    the package behind a command, for the apk route and for alpine.idx.
"""


def write(path, text):
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)


def main():
    ap = argparse.ArgumentParser(prog="tools/gen-commands/run.sh", description="Generate the commands database (D05.6).")
    mode = ap.add_mutually_exclusive_group()
    mode.add_argument("--update", dest="mode", action="store_const", const="update", help="download every input again and re-pin it")
    mode.add_argument("--locked", dest="mode", action="store_const", const="locked", help="fail (exit 3) if an input differs from SOURCES.lock")
    ap.add_argument("--offline", action="store_true", help="use the inputs in the cache as they are, never download")
    ap.add_argument("--cache", help="where the inputs are kept (default: out/gen-commands)")
    ap.add_argument("--out", help="where the outputs go (default: commands)")
    ap.add_argument("--min-entries", type=int, default=900, help="fail below this many entries (default: 900)")
    ap.add_argument("--alpine-idx", metavar="FILE", help="also write command<TAB>package for every Alpine command to FILE")
    for recipe_value in ("root", "vw", "alpine-mirror", "alpine-branch", "arch"):
        ap.add_argument("--" + recipe_value, required=True, help=argparse.SUPPRESS)
    a = ap.parse_args()
    here = os.path.dirname(os.path.abspath(__file__))
    cache = a.cache or os.path.join(a.root, "out", "gen-commands")
    out = a.out or os.path.join(a.root, "commands")
    overrides = os.path.join(here, "overrides.cmd")
    srcs = sources(a.alpine_mirror, a.alpine_branch, a.arch)

    def check(path, scratch=None):
        r = subprocess.run([a.vw, "cmd", "check", path], stdout=subprocess.PIPE, text=True)
        if r.returncode:
            if scratch:
                shutil.rmtree(scratch)
            die(f"cmd check {path} failed, nothing written:\n{r.stdout}")

    check(overrides)
    lock_path = os.path.join(out, "SOURCES.lock")
    if a.offline and a.mode == "update":
        ap.error("--update needs the network: not allowed with --offline")
    locked = a.mode == "locked"
    sums = obtain(srcs, cache, pins(srcs, read_lock(lock_path), locked), a.mode or "default", a.offline)
    lines, alpine, report = generate(cache, srcs, override_names(overrides), read_exclude(os.path.join(here, "deb-exclude")))

    # Write next to the destination, check, then swap: a failed run leaves the old files.
    os.makedirs(out, exist_ok=True)
    new, dest = os.path.join(out, "generated.new"), os.path.join(out, "generated")
    shutil.rmtree(new, ignore_errors=True)
    os.mkdir(new)
    head = "# Generated by tools/gen-commands/run.sh from the inputs in SOURCES.lock. Do not edit:\n# hand-written entries go to tools/gen-commands/overrides.cmd. Credits: ATTRIBUTION.\n"
    for route, body in lines.items():
        write(os.path.join(new, route + ".cmd"), head + "".join(ln + "\n" for ln in body))
    shutil.copyfile(overrides, os.path.join(new, "overrides.cmd"))

    # 6: check the result, then the coverage report and the floor.
    check(new, scratch=new)
    counts = {route: len(body) for route, body in lines.items()}
    with open(overrides) as f:
        for line in f:
            w = line.split()
            if len(w) > 1 and not w[0].startswith(("#", "@")):
                counts[w[1]] = counts.get(w[1], 0) + 1
    total = sum(counts.values())
    report.append("entries: " + ", ".join(f"{r} {n}" for r, n in sorted(counts.items())) + f"; total {total}; Alpine commands {len(alpine)}")
    print("\n".join(report))
    if total < a.min_entries:
        shutil.rmtree(new)
        die(f"{total} entries, below the floor of {a.min_entries}: nothing written")
    shutil.rmtree(dest, ignore_errors=True)
    os.replace(new, dest)
    write(os.path.join(out, "ATTRIBUTION"), attribution(srcs))
    if a.alpine_idx:
        write(a.alpine_idx, "".join(f"{cmd}\t{pkg}\n" for cmd, pkg in sorted(alpine.items())))
    if locked:
        # The lock was the condition of this run, not a result of it: never written.
        print(f"wrote {dest} and ATTRIBUTION in {out}; SOURCES.lock is unchanged")
        return
    write(lock_path, LOCK_HEADER + "".join(f"{name} sha256:{sums[name]} {' '.join(u for _, u in files)}\n" for name, files in srcs))
    print(f"wrote {dest}, ATTRIBUTION and SOURCES.lock in {out}")


if __name__ == "__main__":
    main()
