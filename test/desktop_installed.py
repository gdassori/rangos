"""T08.22, D08.1: the login of an installation with the desktop. Run by
test/desktop-installed.sh in the QEMU container (test/qemu.py drive /image/<disk> ...).

Two starts of the same disk. The first machine has a plain screen: the desktop after the
passphrase, a logout and a login; a desktop that dies in the middle of work, and one that does not
start; the packages taken away and given back with `ao`. The second has no graphics card at all.

The keys are those of the machine's keyboard. What runs is looked at over a login on the serial
line (test/login.py), as root or as the user; the desktop itself as test/desktop.py does.
"""
import re
import sys
import time

import desktop
import film_record
import login
from desktop import SLOW, check

ID = desktop.recipe("PRODUCT_ID")
# since <process>: how many seconds after the start of session-tty that process started.
SINCE = r"""
age() { sed 's/.*) //' "/proc/$1/stat" | cut -d' ' -f20; }
since() { echo "SINCE: $(awk -v a="$(age "$(named session-tty | head -n 1)")" -v b="$(age "$(named "$1" | head -n 1)")" 'BEGIN { printf "%.1f", (b - a) / 100 }')"; }
"""


class Installed(desktop.Desktop):
    """The installed disk, booted, with a login of the user on its serial line."""

    def __init__(self, q, disk, more=()):
        self.m = login.Machine(q, disk, net=True, more=more)
        self.q, self.vm, self.user = q, self.m.vm, self.m.user
        self.log = f"/home/{self.user}/.local/state/{ID}/sway.log"

    def boot(self):
        if not self.vm.wait_for(r"[Pp]assphrase.*:", self.q.BOOT_TIMEOUT):
            return False
        self.vm.send(self.q.secret_from("PASSPHRASE_FILE") + "\n")
        if not self.vm.wait_for(r"ROOT-READY", 90 * SLOW) or not self.m.login():
            return False
        self.qmp = film_record.Qmp(login.QMP)
        return True

    def root(self, script, timeout=60):
        return self.m.root(SINCE + script, timeout).strip()

    def as_user(self, script, timeout=60):
        """<script> in the shell of the user on the serial line: `ao` asks for the password there."""
        out, rc = self.q.run_capture(self.vm, script, timeout=timeout * SLOW, doas_secret=self.m.password)
        return out or "(no answer in time)", rc

    def up(self, seconds=60):
        """The desktop is there: sway answers, and has the launcher on the screen."""
        if not self.until("swaymsg -t get_version >/dev/null 2>&1", seconds):
            return None
        return self.window(rf"^{ID}\.launcher$", 30)

    def password(self):
        """The login screen has the name of the account already."""
        self.type("\n")
        time.sleep(1 * SLOW)
        self.type(self.m.password + "\n")

    def text(self, seconds=40):
        """The text session: (whether it came, the lines of its screen, all that was said)."""
        good, out = self.m.await_state("launcher", seconds, "sleep 1; screen; echo \"SWAY: $(pgrep -x sway | wc -l) $(pgrep -x session-sway | wc -l)\"")
        lines, _ = login.screen_of(out)
        return good and login.is_the_box(lines), [x.strip() for x in login.beside_the_box(lines)], re.sub(r"SCREEN: .*", "", out) + "\n".join(lines)

    def why(self):
        return self.root(f"tail -n 30 {self.log}; cat /run/user/1000/os-login.notice; on_tty1; tail -n 5 /var/log/messages")


def a_change_of_console(d):
    """F149: the keys pressed after it reach the window, from the first one on. The terminal writes
    when it loses the keyboard and when it has it again (focus reports) beside what is typed."""
    d.in_session("setsid foot --app-id=keys sh -c 'stty -icanon -echo; printf \"\\033[?1004h\"; exec cat > /tmp/keys' >/dev/null 2>&1 & sleep 1")
    d.window("^keys$")
    d.key("spc")
    ready = d.until("grep -q ' ' /tmp/keys")
    d.root("chvt 12")
    lost = d.until("tail -c 3 /tmp/keys | grep -qF '[O'")
    d.root("chvt 1")
    back = d.until("tail -c 3 /tmp/keys | grep -qF '[I'")
    inputs = d.in_session("swaymsg -r -t get_inputs | grep -c '\"identifier\"'")
    check("after a change of console the window has the keyboard again, before a key is pressed", ready and lost and back,
          f"ready {ready}, lost {lost}, back {back}, input devices of sway: {inputs}")
    d.type("hello")
    d.until("tail -c 1 /tmp/keys | grep -q o")
    came = d.in_session("tr -d '\\033' < /tmp/keys")
    check("and every key that is typed then arrives, the first one too", came.endswith("[Ihello"), came)
    check("test/guest-check desktop ran to its end with every check passing (F161)",
          d.q.guest_check(d.vm, "desktop", d.user, 300, d.m.password))
    check("test/guest-check lock ran to its end with every check passing (T08.25)",
          d.q.guest_check(d.vm, "lock", d.user, 400, d.m.password))
    d.in_session("swaymsg '[app_id=\"^keys$\"] kill'; rm /tmp/keys")


def with_a_screen(q, disk):
    d = Installed(q, disk, more=q.GUEST_CHECK)
    try:
        if not check("the disk starts, and its passphrase is taken", d.boot(), d.vm.text()[-1500:]):
            return
        box = d.up()
        if not check("Done-check: after the disk's passphrase, and nothing else typed, the login reaches sway with the launcher shown", box and box["visible"], d.why()):
            return
        out = d.root(f"""for p in $(cat /usr/share/{ID}/desktop.packages); do apk info -e "$p" > /dev/null || echo "MISSING: $p"; grep -qx "$p" /etc/apk/world || echo "NOT ASKED FOR: $p"; done
echo "LIST: $(wc -l < /usr/share/{ID}/desktop.packages)"; pgrep tuigreet | sed 's/^/GREETER: /'; decision""")
        check("Done-check: the packages of PACKAGES_desktop are installed, each by its name", re.search(r"^LIST: [1-9]", out, re.M) and "MISSING" not in out and "NOT ASKED" not in out, out)
        check("no login screen was there before it", "GREETER" not in out and "DECISION: " in out, out)
        out = d.root(f"stat -c '%a %U:%G %n' /usr/libexec/os/session-sway /usr/share/{ID}/sway/config /usr/share/{ID}/xdg/foot/*; echo LOOKED")
        want = ["755 root:root /usr/libexec/os/session-sway"] + [f"644 root:root /usr/share/{ID}/{f}" for f in ("sway/config", "xdg/foot/foot.ini", "xdg/foot/launcher.ini")]
        check("Done-check: the session files are there, root's", out.split("\n") == want + ["LOOKED"], out)
        check("F138: the service of the desktop is enabled, and what the person sets stays (guest check)",
              d.q.guest_check(d.vm, "desktop-services", d.user, 300, d.m.password, "present"))
        # The audit of test/ownership.sh, on the disk that has the most packages (F158).
        with open("/work/test/ownership-guest.sh", encoding="utf-8") as f, open("/work/test/ownership.allow", encoding="utf-8") as g:
            audit, allowed = f.read(), {x.split("|")[0] for x in g}
        out = d.root(audit + "audit FRESH\nmkdir -m 777 /var/tmp/planted; audit PLANTED; rmdir /var/tmp/planted", 120)
        odd = {tag: [x for x in re.findall(rf"^{tag}: (.*)$", out, re.M) if x not in allowed] for tag in ("FRESH", "PLANTED")}
        check("outside /home nothing belongs to another account than root, may be written by one, or runs as root for one (test/ownership.allow aside)",
              "FRESH_RC=0" in out and not odd["FRESH"], odd["FRESH"] or out)
        check("control: a directory that everybody may write is named", odd["PLANTED"] == ["/var/tmp/planted"], out)
        out = d.root("git -C /etc status --porcelain --untracked-files=all | sed 's/^/ETC: /'")
        check("/etc has nothing uncommitted after the login but what the test itself put there",
              not [x for x in re.findall(r"^ETC: .. (.*)$", out, re.M) if x not in ("local.d/report.start", "doas.d/20-wheel.conf")], out)
        d.until("grim /tmp/s.png && [ $(wc -c < /tmp/s.png) -gt 5000 ]")
        d.shot("desktop-installed")
        log = d.root(f"cat {d.log}")
        check("sway has no error about its configuration", "Error on line" not in log, log)

        d.in_session("rang launcher hide")
        a_change_of_console(d)

        d.key("meta_l", "ret")
        foot = d.window(r"^foot$")
        check("the key of the terminal opens one", foot and foot["visible"], d.why())
        out, rc = d.as_user(f"cp /etc/apk/world /tmp/world; ao rm --yes {ID}-desktop; echo \"RC: $?\"; cmp /etc/apk/world /tmp/world && echo SAME")
        check("the packages of a desktop that runs are not removed: a refusal that says what to do", "ao rm: the desktop is running" in out and "RC: 0" not in out
              and "SAME" in out and d.windows(), out)

        d.in_session("rang lock")
        d.root("kill -SEGV $(pgrep -x sway)")
        good, out = d.m.await_state("login", 30)
        check("T08.25: sway dies with the screen locked: the login screen, which asks for the password, and no text session", good, out + d.why())
        d.password()
        check("and the next login is the desktop, open", d.up() and not d.root("pgrep -x swaylock"), d.why())
        d.in_session("swaymsg exit")
        good, out = d.m.await_state("login", 30)
        check("Done-check: a logout of the desktop shows the login screen, and no text session", good, out + d.why())
        d.password()
        check("Done-check: the password there leads to the desktop again", d.up(), d.why())

        d.root("kill -SEGV $(pgrep -x sway)")
        good, said, out = d.text()
        check("Done-check: sway dies in the middle of work: the text session in the same login, with one line that says that the desktop ended",
              good and len(said) == 1 and said[0].startswith("The desktop ended (status 139)"), out)
        out = d.root("sleep 8; now; pgrep -x sway; pgrep -x session-sway; echo LOOKED")
        check("and it is not started again", out.split("\n") == ["launcher", "LOOKED"], out)
        d.type("log out\n")
        good, out = d.m.await_state("login", 30)
        check("a logout there shows the login screen", good, out)

        d.root("printf '#!/bin/sh\\necho run >> /tmp/sway-runs; chmod 666 /tmp/sway-runs\\nexit 1\\n' > /root/no-sway; chmod 755 /root/no-sway; mount --bind /root/no-sway /usr/bin/sway")
        d.password()
        good, said, out = d.text()
        check("Done-check: a sway that fails at its start: the text session, with one line that says that the desktop did not start",
              good and len(said) == 1 and said[0].startswith("The desktop did not start (status 1)"), out)
        out = d.root("sleep 5; wc -l < /tmp/sway-runs; umount /usr/bin/sway; rm /root/no-sway /tmp/sway-runs")
        check("it was started once in this login, not in a loop", out == "1", out)

        less = "echo LESS: $(grep -vxFf /etc/apk/world /tmp/world | sort); echo MORE: $(grep -vxFf /tmp/world /etc/apk/world | sort)"
        out, rc = d.as_user(f"ao rm --yes {ID}-desktop; echo \"RC: $?\"; {less}", 300)
        listed = " ".join(sorted(d.root(f"cat /usr/share/{ID}/desktop.packages").split()))
        check(f"ao rm {ID}-desktop takes exactly these packages away", "RC: 0" in out and f"LESS: {listed}\nMORE:" in out and out.rstrip().endswith("MORE:"), out)
        check("and its plan says that packages once installed by their own name go too", "once installed by its own name" in out, out)
        check("F138: the service of the desktop went with it, recorded in /etc (guest check)",
              d.q.guest_check(d.vm, "desktop-services", d.user, 300, d.m.password, "removed"))
        check("test/guest-check lock-none ran to its end with every check passing (T08.25)", d.q.guest_check(d.vm, "lock-none", d.user, 300, d.m.password))
        d.type("log out\n")
        d.m.await_state("login", 30)
        d.password()
        good, said, out = d.text()
        check("Done-check: a system without them has the text session, and not a word of a desktop", good and not said, out)

        out, rc = d.as_user(f"ao add --yes {ID}-desktop; echo \"RC: $?\"; {less}", 900)
        check(f"ao add {ID}-desktop brings them back, from the network", "RC: 0" in out and out.rstrip().endswith("LESS:\nMORE:"), out)
        check("F138: and the service of the desktop is enabled again (guest check)",
              d.q.guest_check(d.vm, "desktop-services", d.user, 300, d.m.password, "restored"))
        d.type("log out\n")
        d.m.await_state("login", 30)
        d.password()
        check("and the next login is the desktop", d.up(), d.why())
        d.root("sync")
    finally:
        d.m.close()


def without_a_card(q, disk):
    d = Installed(q, disk, more=("-vga", "none"))
    try:
        if not check("the same disk in a machine without a graphics card starts", d.boot(), d.vm.text()[-1500:]):
            return
        good, said, out = d.text(90)
        took = d.root("ls /dev/dri 2>&1; since os-launcher")
        seconds = float((re.search(r"SINCE: ([\d.]+)", took) or [0, "999"])[1])
        check(f"Done-check: without a graphics card the login ends in the text session, with one line that says why (after {seconds:.1f} s)",
              good and len(said) == 1 and said[0].startswith("The desktop did not start (status "), out + took + d.why())
        check("it does not wait much longer than sway does for a card (10 s)", seconds < 10 + 10 * SLOW, took)
        print("INFO " + d.root(f"grep -iE 'KMS|GPU|backend' {d.log} | head -n 5").replace("\n", "\nINFO "), flush=True)
    finally:
        d.m.close()


def main(q, disk):
    with_a_screen(q, disk)
    without_a_card(q, disk)
    print("desktop_installed.py: the end", flush=True)
    return 1 if desktop.fails or login.fails else 0


if __name__ == "__main__":
    sys.exit("run by test/desktop-installed.sh")
