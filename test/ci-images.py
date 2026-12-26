#!/usr/bin/env python3
"""Hands the built images from the CI job that builds them to the jobs that test them (T10.18).

Usage: test/ci-images.py pack <archive>
       test/ci-images.py unpack <archive> <sha256>

Run from the repository root; as root in CI, because a root filesystem under out/ holds
files its owner may not read. An artifact of a workflow run keeps neither modes, owners,
times nor links, so what is uploaded is one archive, and everything is checked at the end
of the way:

pack writes out/ (without out/test, out/ci and out/report, which belong to one job) into
<archive>, with a list of every entry in it: its type, mode, owner, group and time in
nanoseconds, the size and SHA-256 of a file, the target of a link. Prints the SHA-256 of
the archive, alone on the last line; the workflow hands that on as an output of the job,
not next to the archive.

unpack refuses, before it writes anything, an archive with another SHA-256 than the given
one and a checkout that has an out/ with images in it already; then it unpacks, reads
everything back and compares it with the list. An entry that is missing, is one too many
or differs in any of the above is named.

Exit 0: done. Exit 1: not, with the reason on stderr. Exit 2: usage.
"""
import hashlib
import json
import os
import shutil
import stat
import subprocess
import sys

LIST = os.path.join("out", ".images.json")
LEFT_OUT = ("out/test", "out/ci", "out/report")
FIELDS = ("type", "mode", "owner", "group", "time", "size", "sha256 or target")


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as f:
        while piece := f.read(1 << 20):
            digest.update(piece)
    return digest.hexdigest()


def entry(path):
    """What the list says of one path: the FIELDS. The size of a directory is not kept: it
    is the affair of the filesystem it is on."""
    s = os.lstat(path)
    kind = stat.S_IFMT(s.st_mode)
    size = content = None
    if kind == stat.S_IFREG:
        size, content = s.st_size, sha256(path)
    elif kind == stat.S_IFLNK:
        content = os.readlink(path)
    elif kind in (stat.S_IFCHR, stat.S_IFBLK):
        content = f"{os.major(s.st_rdev)}:{os.minor(s.st_rdev)}"
    return [oct(kind), oct(stat.S_IMODE(s.st_mode)), s.st_uid, s.st_gid, s.st_mtime_ns, size, content]


def entries():
    """{path: entry} of everything under out/ that is handed on. Not of out/ itself."""
    found = {}

    def failed(error):
        raise error

    for base, directories, files in os.walk("out", onerror=failed):
        directories[:] = [d for d in directories if os.path.join(base, d) not in LEFT_OUT]
        for name in directories + files:
            path = os.path.join(base, name)
            if path != LIST:
                found[path] = entry(path)
    return found


def differences(wanted, found):
    """One line per entry of the two lists that is not the same."""
    lines = []
    for path in sorted(wanted.keys() | found.keys()):
        if path not in found:
            lines.append(f"{path}: missing")
        elif path not in wanted:
            lines.append(f"{path}: not in the list")
        elif wanted[path] != found[path]:
            what = [f"{name} {b}, wanted {a}" for name, a, b in zip(FIELDS, wanted[path], found[path]) if a != b]
            lines.append(f"{path}: " + "; ".join(what))
    return lines


def pack(archive):
    listed = entries()
    if not listed:
        print("ci-images: out/ holds nothing to hand on", file=sys.stderr)
        return 1
    with open(LIST, "w", encoding="utf-8") as f:
        json.dump(listed, f)
    compress = "zstd -q -T0 -3" if shutil.which("zstd") else "gzip -1"
    try:
        # posix: the format that keeps a time to the nanosecond.
        subprocess.run(
            ["tar", "--format=posix", "--numeric-owner", *(f"--exclude={p}" for p in LEFT_OUT),
             "-I", compress, "-cf", archive, "out"], check=True)
    finally:
        os.remove(LIST)
    os.chmod(archive, 0o644)
    size = sum(e[5] or 0 for e in listed.values())
    print(f"ci-images: {len(listed)} entries, {size} bytes in files, packed into {os.path.getsize(archive)} bytes ({compress})")
    print(sha256(archive))
    return 0


def unpack(archive, wanted):
    got = sha256(archive)
    if got != wanted:
        print(f"ci-images: {archive} has sha256 {got}, the job that built the images wrote '{wanted}': not unpacked", file=sys.stderr)
        return 1
    if os.path.isdir("out") and entries():
        print("ci-images: out/ is not empty here: what was built could not be told from what was there", file=sys.stderr)
        return 1
    subprocess.run(["tar", "--numeric-owner", "--same-owner", "-xpf", archive], check=True)
    with open(LIST, encoding="utf-8") as f:
        listed = json.load(f)
    os.remove(LIST)
    lines = differences(listed, entries())
    for line in lines[:20]:
        print(f"ci-images: {line}", file=sys.stderr)
    if lines:
        print(f"ci-images: {len(lines)} of {len(listed)} entries are not what was packed", file=sys.stderr)
        return 1
    print(f"ci-images: {len(listed)} entries unpacked; content, mode, owner and time of each are what was packed (archive sha256 {got})")
    return 0


def main():
    if len(sys.argv) == 3 and sys.argv[1] == "pack":
        return pack(sys.argv[2])
    if len(sys.argv) == 4 and sys.argv[1] == "unpack":
        return unpack(sys.argv[2], sys.argv[3])
    print(__doc__.split("\n\n")[1], file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main())
