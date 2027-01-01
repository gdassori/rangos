"""T11.17 (D11.4) on an installed disk. Run by test/update.sh in the QEMU container
(test/qemu.py drive /image/<disk> /work/test/update.py).

The machine has two repositories, /main and /stable of an HTTP server that runs here, in this
process: which of the directories that test/fixtures/update/build.sh made is behind each of the two
names is changed from one part to the next (`serve`), as a repository changes. Every other
directory has its own name. The user is logged in on the serial line, which is a terminal.
"""
import http.server
import json
import os
import re
import sys
import threading

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import power  # noqa: E402  the machine, and how a check is printed
from power import SLOW, check, field  # noqa: E402

REPOS = "/work/out/test/update-repos"
PORT = 8000
HOST = f"10.0.2.2:{PORT}"  # this container, as the machine sees it

# `try_ <name> <command>...`: its output, each line after the name, and "<name>-RC: <status>".
# `state`: the packages, the last commit of /etc and what differs from it, in one line.
SH = r"""
try_() { n=$1; shift; "$@" > /tmp/try.out 2>&1; r=$?; sed "s/^/$n| /" /tmp/try.out; echo "$n-RC: $r"; }
alone() { setsid "$@" < /dev/null; }
state() { { apk info -v 2>/dev/null | sort; doas git -C /etc rev-parse HEAD; doas git -C /etc status --porcelain; } | sha256sum | cut -d' ' -f1; }
"""


class Server(http.server.SimpleHTTPRequestHandler):
    behind = {}

    def translate_path(self, path):
        first, _, rest = path.lstrip("/").partition("/")
        return super().translate_path(f"/{self.behind.get(first, first)}/{rest}")

    def log_message(self, *_):
        pass


def serve(main, stable):
    Server.behind = {"main": main, "stable": stable}


class Machine(power.Machine):
    def __init__(self, q, disk):
        super().__init__(q, disk, ["-nic", "user,model=virtio-net-pci"])

    def run(self, script, timeout=120):
        return super().run(SH + script, timeout)

    def yes(self, script, timeout=900):
        """As `run`, and the question of apply is answered with y, at the terminal."""
        out, _ = self.q.run_capture(self.vm, SH + script, timeout=timeout * SLOW, doas_secret=self.password, confirm=r"proceed\? \[y/N\] ")
        return out if out is not None else "(no answer in time)\n" + self.vm.text()[-3000:]


def said(out, name):
    """What `try_ <name>` printed."""
    return "\n".join(re.findall(rf"^{name}\| (.*)$", out, re.M))


def rc(out, name):
    return field(out, f"{name}-RC")


def setup(m):
    serve("main1", "stable1")
    out = m.run(f"""
i=0; until wget -q -O /tmp/m.pub http://{HOST}/keys/main.rsa.pub || [ $i -ge 60 ]; do i=$((i + 1)); sleep 1; done
wget -q -O /tmp/s.pub http://{HOST}/keys/stable.rsa.pub
doas install -m 644 /tmp/m.pub /etc/apk/keys/main.rsa.pub; doas install -m 644 /tmp/s.pub /etc/apk/keys/stable.rsa.pub
printf 'http://{HOST}/main\\nhttp://{HOST}/stable\\n' | doas tee /etc/apk/repositories > /dev/null
printf '#!/bin/sh\\n[ "$1" != post-commit ] || [ ! -e /run/t-cut ] || sleep 600\\n' > /tmp/t-cut
doas install -D -m 755 /tmp/t-cut /etc/apk/commit_hooks.d/t-cut
doas git -C /etc add apk local.d; doas git -C /etc commit -qm 'the repositories of the test'
try_ ADD ao --yes t-base t-tool
try_ CHECK alone rang update check
try_ STATUS rang update status
echo "LEFT: $(doas git -C /etc status --porcelain | tr '\\n' ' ')"
""", 300)
    return check("two repositories, a package of each is installed; check says up to date (0), status that there was no update",
                 rc(out, "ADD") == "0" and rc(out, "CHECK") == "0" and "up to date" in said(out, "CHECK") and "last update: none" in said(out, "STATUS") and field(out, "LEFT") == "", out)


WANT = {"Upgrading t-base (1.0-r0 -> 1.1-r0)", "Upgrading t-tool (1.0-r0 -> 1.1-r0)", "Installing t-new (1.0-r0)", "Purging t-old (1.0-r0)"}


def looks(m):
    serve("main2", "stable2")
    out = m.run("""
echo "BEFORE: $(state)"; doas touch /run/mark; sleep 2
try_ CHECK alone rang update check
try_ JSON alone rang update check --json
echo "TOUCHED: $(doas find /etc /usr /lib /bin /sbin /boot /var/cache /var/lib/apk /tmp ! -path /tmp ! -name 'try.out' ! -type s -newer /run/mark 2>/dev/null | tr '\\n' ' ')"
echo "AFTER: $(state)"
echo "NEW: $(apk info -e t-new)"
try_ UPDATE doas apk update; try_ APK apk upgrade --simulate
""")
    text = said(out, "CHECK")
    check("Done-check: rang update check, by a user without a terminal, reports the packages of the two repositories (1)",
          rc(out, "CHECK") == "1" and all(w in text for w in ("t-base 1.0-r0 -> 1.1-r0", "t-tool 1.0-r0 -> 1.1-r0", "  t-new 1.0-r0", "  t-old 1.0-r0")), out)
    check("Done-check: and installs nothing: packages, /etc and the cache of apk are as they were, and nothing is left behind",
          field(out, "NEW") == "" and field(out, "BEFORE") == field(out, "AFTER") and field(out, "TOUCHED") == "", out)
    try:
        steps = json.loads(next(line for line in said(out, "JSON").split("\n") if line.startswith("{")))["steps"]
    except (StopIteration, ValueError, KeyError):
        steps = []
    verbs = {"upgrade": "Upgrading", "install": "Installing", "remove": "Purging"}
    ours = {f"{verbs.get(s['do'])} {s['package']} ({' -> '.join(v for v in (s['from'], s['to']) if v)})" for s in steps}
    apk = set(re.findall(r"^\(\d+/\d+\) (.*)$", said(out, "APK"), re.M))
    check("Done-check: it is the list of apk upgrade --simulate", ours == apk == WANT, out)
    check("it says how old the index of each repository is", len(re.findall(rf"^http://{re.escape(HOST)}/(?:main|stable): index of \d{{4}}-\d\d-\d\d \d\d:\d\d UTC, .* old$", text, re.M)) == 2, out)


def tampered(m):
    # The second time the name stays, and what is behind it changes: apk has the last good index of
    # that name in its cache then, and by itself goes on with it.
    for name, repo in (("Alpine's", "main"), ("the project's", "stable")):
        for how, url in (("a repository with a tampered index in the place of", f"{repo}-bad"), ("the index tampered with behind the name of", repo)):
            if url == repo:
                serve("main-bad" if repo == "main" else "main2", "stable-bad" if repo == "stable" else "stable2")
            out = m.run(f"""
echo "BEFORE: $(apk info -v 2>/dev/null | sort | sha256sum)"
doas sed -i 's|/{repo}$|/{url}|' /etc/apk/repositories
try_ CHECK alone rang update check; try_ APPLY rang update apply --yes
try_ UPDATE doas apk update; try_ APK doas apk upgrade --simulate
doas git -C /etc restore apk/repositories
echo "AFTER: $(apk info -v 2>/dev/null | sort | sha256sum)"
""")
            serve("main2", "stable2")
            for verb in ("CHECK", "APPLY"):
                text = said(out, verb)
                check(f"Done-check: {how} {name} alone: rang update {verb.lower()} fails with a signature error (4)",
                      rc(out, verb) == "4" and "signature error" in text and f"/{url}/" in text and "BAD signature" in text and "up to date" not in text, out)
            check("Done-check: and nothing was installed", field(out, "BEFORE") == field(out, "AFTER"), out)
            print(f"  (apk by itself: apk update ends with {rc(out, 'UPDATE')}, the apk upgrade --simulate after it with {rc(out, 'APK')})", flush=True)
    serve("main2", "nothing-there")
    out = m.run("try_ CHECK alone rang update check; try_ APPLY rang update apply --yes")
    check("a repository that is not there is an error too, and not taken for up to date (4)",
          all(rc(out, v) == "4" and "could not be had" in said(out, v) and "signature" not in said(out, v) for v in ("CHECK", "APPLY")), out)


def applies(m):
    serve("main2", "stable2-gone")
    out = m.run("""
echo "BEFORE: $(state)"
try_ ALONE alone rang update apply
try_ OTHER doas /usr/libexec/os/ao-priv update 00
try_ GONE rang update apply --yes
echo "AFTER: $(state)"
""", 300)
    check("apply without a terminal asks for --yes (2); the root half does nothing for another list than the one shown (1)",
          rc(out, "ALONE") == "2" and "--yes" in said(out, "ALONE") and rc(out, "OTHER") == "1" and "not what was shown" in said(out, "OTHER"), out)
    check("a package that cannot be downloaded: nothing was changed, and it says so (1)",
          rc(out, "GONE") == "1" and "nothing was changed" in said(out, "GONE") and field(out, "BEFORE") == field(out, "AFTER"), out)
    serve("main2", "stable2")
    out = m.yes("""
echo 'edited by somebody' | doas tee -a /etc/motd > /dev/null
rang update apply; echo "APPLY-RC: $?"
echo "INFO: $(apk info -e t-base t-tool t-new t-old | sort | tr '\\n' ' ')"; echo "VERSIONS: $(apk info -v 2>/dev/null | grep '^t-' | sort | tr '\\n' ' ')"
echo "COMMIT: $(doas git -C /etc log -1 --format=%s)"; echo "FILES: $(doas git -C /etc show --format= --name-only | tr '\\n' ' ')"
echo "LEFT: $(doas git -C /etc status --porcelain | tr '\\n' ' ')"; echo "CACHE: $(doas ls /var/cache/*/update 2>&1 | grep -c 'No such')"
doas git -C /etc restore motd
try_ STATUS rang update status; try_ AGAIN alone rang update check
""")
    check("Done-check: rang update apply, after the list and a yes at the terminal, installs it (0), and apk info -e confirms",
          rc(out, "APPLY") == "0" and "proceed? [y/N]" in out and field(out, "INFO") == "t-base t-new t-tool " and field(out, "VERSIONS") == "t-base-1.1-r0 t-new-1.0-r0 t-tool-1.1-r0 ", out)
    check("it is one commit of /etc, with the lock file and the file of the package; an edit of somebody else is not in it",
          field(out, "COMMIT") == "update: 2 upgraded, 1 installed, 1 removed" and field(out, "FILES") == "apk/world.lock t-tool.conf " and field(out, "LEFT") == " M motd " and field(out, "CACHE") == "1", out)
    check("the boot image was made again: apply and status say that a restart is needed", "rang update apply: restart needed: the boot image" in out and "restart: needed" in said(out, "STATUS") and "2 upgraded" in said(out, "STATUS"), out)
    check("then check says up to date (0)", rc(out, "AGAIN") == "0" and "up to date" in said(out, "AGAIN"), out)


# All that a package of the test has or changes, and what apk has written down.
WHOLE = """
whole() { { state; doas sha256sum /lib/apk/db/installed; find /usr/share/t /etc/t-* -type f | sort | xargs sha256sum; } | sha256sum; }
"""
RECORDED = """
echo "VERSIONS: $(apk info -v 2>/dev/null | grep '^t-' | sort | tr '\\n' ' ')"; echo "COMMIT: $(doas git -C /etc log -1 --format=%s)"
echo "FILES: $(doas git -C /etc show --format= --name-status | tr '\\t\\n' ' ')"; echo "LEFT: $(doas git -C /etc status --porcelain | tr '\\n' ' ')"
"""


def middle(m):
    serve("main2", "stable3")
    out = m.run("""
doas mkdir /usr/share/t/wall
try_ APPLY rang update apply --yes
echo "COMMIT: $(doas git -C /etc log -1 --format=%s)"; echo "LEFT: $(doas git -C /etc status --porcelain | tr '\\n' ' ')"
try_ CHECK alone rang update check
doas rmdir /usr/share/t/wall
""", 300)
    check("apk cannot write one of two packages: it is named, what was done is recorded (1), and check has it on its list",
          rc(out, "APPLY") == "1" and "not done: 1 (t-new)" in said(out, "APPLY") and field(out, "COMMIT") == "update: 2 upgraded, 1 not done" and field(out, "LEFT") == ""
          and rc(out, "CHECK") == "1" and re.search(r"repair \(1\):\n  t-new 1\.1-r0", said(out, "CHECK")), out)
    # Now t-new could be repaired and t-base upgraded. Each of the two is missing once.
    for main, stable, missing in (("main6-gone", "stable3", "the upgrade"), ("main6", "stable3-gone", "the package to be repaired")):
        serve(main, stable)
        out = m.run(WHOLE + """
echo "BEFORE: $(whole)"
try_ APPLY rang update apply --yes
echo "AFTER: $(whole)"
""", 300)
        text = said(out, "APPLY")
        check(f"a repair and an upgrade, and {missing} cannot be downloaded: neither is done, nothing was changed (1)",
              rc(out, "APPLY") == "1" and "repair (1)" in text and "upgrade (1)" in text and "nothing was changed" in text and field(out, "BEFORE") == field(out, "AFTER") != "", out)
    serve("main6", "stable3")
    out = m.run("doas mkdir /usr/share/t/wall; try_ APPLY rang update apply --yes; doas rmdir /usr/share/t/wall" + RECORDED + "try_ AGAIN rang update apply --yes\n", 300)
    check("a repair that fails is named, and is no success (1); the upgrade with it is done and recorded",
          rc(out, "APPLY") == "1" and "not done: 1 (t-new)" in said(out, "APPLY") and field(out, "VERSIONS") == "t-base-1.2-r0 t-new-1.1-r0 t-tool-1.2-r0 "
          and field(out, "COMMIT") == "update: 1 upgraded, 1 not done" and field(out, "LEFT") == "", out)
    check("when the cause is gone, apply repairs it (0)", rc(out, "AGAIN") == "0" and "1 repaired" in said(out, "AGAIN"), out)


# `cut_off`: starts an update as root, and kills it when a script of the test has begun to wait.
CUT = """
cut_off() { doas sh -c 'rang update apply --yes > /run/cut 2>&1 &
i=0; until pgrep -f "^sleep 600" > /dev/null || [ $i -ge 300 ]; do i=$((i + 1)); sleep 1; done; sleep 1
pkill -9 -x rang; pkill -9 -x apk; pkill -9 -f "^sleep 600"'; doas sed 's/^/CUT| /' /run/cut; }
"""


def cut(m):
    serve("main6", "stable4")
    out = m.run(CUT + """
doas touch /run/t-slow; cut_off; doas rm /run/t-slow
try_ STATUS rang update status; try_ CHECK alone rang update check
try_ APPLY rang update apply --yes; try_ AFTER rang update status
""" + RECORDED, 600)
    check("an update that is killed in the middle: status and check say that it was cut off",
          "was cut off" in said(out, "STATUS") and "was cut off" in said(out, "CHECK") and rc(out, "CHECK") == "1", out)
    check("apply again finishes and records it (0)",
          rc(out, "APPLY") == "0" and field(out, "VERSIONS") == "t-base-1.2-r0 t-new-1.2-r0 t-tool-1.3-r0 " and field(out, "COMMIT") == "update: 2 upgraded" and field(out, "LEFT") == "" and "cut off" not in said(out, "AFTER"), out)
    # Killed when apk's database has the new state already, and nothing of what the packages had before.
    serve("main6", "stable5")
    out = m.run(CUT + WHOLE + """
doas touch /run/t-cut; cut_off; doas rm /run/t-cut
echo "THERE: $(apk info -v 2>/dev/null | grep '^t-' | sort | tr '\\n' ' ')"; echo "DIRTY: $(doas git -C /etc status --porcelain | tr '\\n' ' ')"
echo "BEFORE: $(whole)"; try_ CHECK alone rang update check; try_ JSON alone rang update check --json; echo "AFTER: $(whole)"
try_ APPLY rang update apply --yes
""" + RECORDED, 600)
    check("killed after apk replaced one package with a file in /etc and removed another, before that was recorded",
          field(out, "THERE") == "t-base-1.2-r0 t-tool-1.4-r0 " and "D t-new.conf" in field(out, "DIRTY") and "M t-tool.conf" in field(out, "DIRTY"), out)
    check("then there is no package to change, and check still says that something is to be done (1), in words and in JSON",
          rc(out, "CHECK") == "1" and "was cut off" in said(out, "CHECK") and "nothing newer" in said(out, "CHECK") and "up to date" not in said(out, "CHECK")
          and rc(out, "JSON") == "1" and '"cut_off":true' in said(out, "JSON"), out)
    check("and check finishes nothing by itself: packages and /etc are as they were", field(out, "BEFORE") == field(out, "AFTER") != "", out)
    check("apply again records it (0): the commit has the changes of both packages in /etc, and nothing is left over",
          rc(out, "APPLY") == "0" and field(out, "COMMIT") == "update: 1 upgraded, 1 removed" and field(out, "FILES") == "M apk/world.lock D t-new.conf M t-tool.conf " and field(out, "LEFT") == "", out)


def back(m):
    """`rang rollback` (T05.12) after an update: the packages of both sides are on the disk."""
    nowhere = ("nothing-there", "nothing-there")
    serve("main2", "stable2")
    out = m.run("""
echo "NETWORK: $(rang generations > /tmp/generations && grep -c 'needs the network: ' /tmp/generations)"
echo "KEPT: $(ls /var/cache/apk | grep '^t-' | sed 's/\\.[0-9a-f]*\\.apk$//' | sort | tr '\\n' ' ')"
""")
    check("after an update, the packages it brought and the ones it replaced are kept: no generation needs the network",
          field(out, "NETWORK") == "0" and all(p in field(out, "KEPT").split() for p in ("t-base-1.0-r0", "t-base-1.1-r0", "t-tool-1.0-r0", "t-tool-1.1-r0", "t-new-1.0-r0")), out)
    serve(*nowhere)
    out = m.run("""
last=$(doas git -C /etc rev-parse HEAD); before=$(doas git -C /etc rev-parse HEAD^)
try_ BACK rang rollback $before
echo "OLD: $(apk info -v 2>/dev/null | grep '^t-' | sort | tr '\\n' ' ')"
try_ FORTH rang rollback $last
echo "NEW: $(apk info -v 2>/dev/null | grep '^t-' | sort | tr '\\n' ' ')"; echo "LEFT: $(doas git -C /etc status --porcelain | tr '\\n' ' ')"
""", 900)
    check("with no repository there, rang rollback goes back to the versions before the update, and to those of the update again (0)",
          rc(out, "BACK") == "0" and field(out, "OLD") == "t-base-1.0-r0 t-old-1.0-r0 t-tool-1.0-r0 " and rc(out, "FORTH") == "0"
          and field(out, "NEW") == "t-base-1.1-r0 t-new-1.0-r0 t-tool-1.1-r0 " and field(out, "LEFT") == "", out)


def notes(m):
    out = m.run(WHOLE + """
d=$(ls -d /var/lib/*/update.done); d=${d%/*}
doas mkdir $d/update.begun
echo "BEFORE: $(whole)"; try_ UNREAD rang update apply --yes; echo "AFTER: $(whole)"
doas rmdir $d/update.begun
echo damaged | doas tee $d/update.begun > /dev/null; echo 'edited by somebody' | doas tee -a /etc/motd > /dev/null
try_ DAMAGED rang update apply --yes
doas git -C /etc restore motd
echo damaged | doas tee $d/update.begun > /dev/null; doas rm $d/update.done; doas mkdir $d/update.done
try_ UNWRITTEN rang update apply --yes; try_ CUT rang update status
doas rmdir $d/update.done
try_ LAST rang update apply --yes; try_ STATUS rang update status
""", 600)
    check("the note of an update that was cut off cannot be read: apply stops and changes nothing (1)",
          rc(out, "UNREAD") == "1" and "cannot be read" in said(out, "UNREAD") and "nothing was changed" in said(out, "UNREAD") and field(out, "BEFORE") == field(out, "AFTER") != "", out)
    check("it is damaged: the paths that nobody can account for are named, and the record is not called complete (1)",
          rc(out, "DAMAGED") == "1" and re.search(r"record is incomplete: .*: motd$", said(out, "DAMAGED"), re.M), out)
    check("the end of an update cannot be written down: no success (1), and it still counts as cut off; when the cause is gone, apply ends it (0)",
          rc(out, "UNWRITTEN") == "1" and "could not be written down" in said(out, "UNWRITTEN") and "was cut off" in said(out, "CUT")
          and rc(out, "LAST") == "0" and "cut off" not in said(out, "STATUS"), out)


def kernel(m):
    serve("main5", "stable5")
    out = m.run("""
image() { doas sha256sum /boot/efi/Alpine/linux-lts.efi | cut -d' ' -f1; }
echo "BEFORE: $(image)"
try_ APPLY rang update apply --yes
echo "AFTER: $(image)"
try_ STATUS rang update status
""", 900)
    check("a kernel of which no boot image can be made: apply says so (5), with the old image in place, and that a restart is needed",
          rc(out, "APPLY") == "5" and "no boot image was made of the new kernel 999.0.0-0-lts" in said(out, "APPLY") and field(out, "BEFORE") == field(out, "AFTER")
          and "restart: needed: kernel 999.0.0-0-lts is installed" in said(out, "STATUS"), out)


def main(q, image):
    server = http.server.ThreadingHTTPServer(("0.0.0.0", PORT), lambda *a: Server(*a, directory=REPOS))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    m = Machine(q, image)
    try:
        if m.start("the installed disk") and m.login() and setup(m):
            for part in (looks, tampered, applies, back, middle, cut, notes, kernel):
                part(m)
            m.vm.send("rang power off\n")
            m.ends("it is turned off", "guest-shutdown")
    finally:
        m.vm.close()
    print("update.py: the end", flush=True)
    return 1 if power.fails else 0
