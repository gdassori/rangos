"""T09.18, D09.16: the vault in the launcher, on an installed system with the desktop. Run by
test/vault-launcher.sh in the QEMU container (test/qemu.py drive /image/<disk> ...).

One start. On the desktop: an entry is found by its name, the question on console 12 and the way
back from it, after a no and after a yes; the clipboard while it has the secret, when its time is
over, when something else is copied and when the command is killed. Then the desktop ends (its
compositor is killed), and the same login goes on with the launcher on the console.

The keys are those of the machine's keyboard, as with test/desktop_installed.py; the questions are
answered as in test/priv.py and test/vault.py. The secrets are made in the machine and are never
printed: they are compared there.
"""
import re
import sys
import time

import desktop
import login
import power
import priv
import vault
from desktop import SLOW, check
from desktop_installed import ID, Installed
from power import field

ROW = "bank/card"
EMPTY = r"^ *\u2502 > +\u2502"  # the box of the launcher on the console, with nothing typed
# For scripts of the account in its session. $S has the secrets: s1 is the first line of bank/card, s2 the second one.
SH = r"""
S=/dev/shm
has() { timeout 10 wl-paste -n 2>/dev/null | cmp -s - "$S/$1"; }
# held <pid>: how many seconds it has run; nothing when it has ended (not the uptime of the machine).
held() { sed 's/.*) //' "/proc/$1/stat" 2>/dev/null | awk '{ s = $20 } END { if (s == "") exit; getline < "/proc/uptime"; printf "%d", $1 - s / 100 }'; }
wait_for() { n=0; until "$@" || [ $n -ge @LONG@ ]; do n=$((n + 1)); sleep 1; done; [ $n -lt @LONG@ ]; }
running() { pgrep -u "$(id -u)" -f '^/usr/bin/rang vault' || pgrep -x wl-copy; }
ended() { ! running > /dev/null; }
said() { grep -E '^rang vault: |^it is out of|^something else was' ~/.local/state/*/sway.log | tail -n 1; }
""".replace("@LONG@", str(int(20 * SLOW)))
# in_memory <pid>: how often a secret is in the memory of the process that it can write to.
MEMORY = r"""
in_memory() {
	grep '^[0-9a-f]*-[0-9a-f]* rw' "/proc/$1/maps" | while read -r range _; do
		a=$((0x${range%-*} / 4096)); b=$((0x${range#*-} / 4096))
		dd if="/proc/$1/mem" bs=4096 skip=$a count=$((b - a)) 2>/dev/null
	done | grep -acFf /dev/shm/find
}
"""


class Machine(Installed):
    question, written_down, type_back = priv.Machine.question, vault.Machine.written_down, vault.Machine.type_back

    def boot(self):
        good = super().boot()
        self.m._qmp = lambda command, **arguments: self.qmp(command, **arguments)  # one connection for both
        return good

    def run(self, script, timeout=90):
        return self.as_user(vault.SH.replace("@LONG@", str(int(60 * SLOW))) + script, timeout)[0]

    def screen(self, pattern, seconds=30):
        """As in test/priv.py, with one `doas` for all of it: here it asks for the password each time."""
        out = self.root(f"""n=0
while :; do
	text=$(tr '\\200-\\377' '~' < /dev/vcs12 | fold -w "$(stty -F /dev/tty12 size | cut -d' ' -f2)")
	text=$(cat /sys/class/tty/tty0/active; printf '%s\\n' "$text") # after it: the question comes after the switch
	printf '%s\\n' "$text" | grep -qF -- '{pattern}' && echo CAME && break
	[ "$n" -lt {int(seconds * SLOW)} ] || break
	n=$((n + 1)); sleep 1
done
printf '%s\\n' "$text" | sed 's/^/12: /; s/ *$//'""", seconds + 60)
        text = "\n".join(re.findall(r"^12: ?(.*)$", out, re.M))
        return "CAME" in out.split("\n"), text.split("\n")[0], text

    def yes(self):
        self.type("a")
        came, _, text = self.screen("Password of")
        check("the question asks for the password", came, text)
        self.type(self.m.password + "\n")

    def daemon(self, runs):
        return self.root(f"rc-service -q os-privd {'start' if runs else 'stop'}; n=0; "
                         f"until {'[ -S /run/os/priv.sock ]' if runs else '! pgrep -x os-privd'} || [ $n -ge {int(20 * SLOW)} ]; do n=$((n + 1)); sleep 1; done; echo DONE")

    def desk(self, script, timeout=90):
        return self.in_session(SH + script, timeout)

    def back(self, desc):
        """The person is on the console of the desktop again, and what sway draws is on the screen."""
        out = self.root(f"n=0; until [ \"$(cat /sys/class/tty/tty0/active)\" = tty1 ] || [ $n -ge {int(20 * SLOW)} ]; do n=$((n + 1)); sleep 1; done; "
                        "echo \"ACTIVE: $(cat /sys/class/tty/tty0/active)\"; echo \"LEFT: $(tr -d ' \\0' < /dev/vcs12 | wc -c)\"")
        window = self.window(r"^foot$")
        check(desc, field(out, "ACTIVE") == "tty1" and field(out, "LEFT") == "0" and window and window["focused"], f"{out}\n{window}")
        time.sleep(1 * SLOW)  # sway has its keyboard again a moment after its console
        # The first key after any change of console, `chvt` too, does not arrive in sway (1.12): one that is none.
        self.key("shift")

    def on_screen(self, pattern, seconds=20):
        """The first console, once <pattern> is on it: (whether it came, its lines). What `await` knows
        is the state of the login, which is "launcher" also while a program of its has the screen."""
        end = time.time() + seconds * SLOW
        while True:
            lines, _ = login.screen_of(self.root("screen"))
            came = bool(re.search(pattern, "\n".join(lines), re.M))
            if came or time.time() > end:
                return came, lines
            time.sleep(0.5)

    def choose(self):
        """The launcher is shown, `card` typed: its first row is the entry."""
        self.desk("rang launcher show")
        self.window(rf"^{ID}\.launcher$", 30)
        time.sleep(2 * SLOW)
        self.type("card")
        time.sleep(1 * SLOW)


def prepare(d):
    d.run("ask init init --same-disk ~/copy")
    d.question("rang vault init asks on console 12, over the desktop", "vault-init")
    d.yes()
    passphrase = d.written_down()
    d.type("\n")
    d.type_back(passphrase)
    out = d.run(r"""answer init
(umask 077; cd /dev/shm; for n in 1 2; do head -c 15 /dev/urandom | base64 | tr '/+' 'xy' | tr -d '\n' > s$n; done
printf '%s\nlogin: me\n%s\n' "$(cat s1)" "$(cat s2)" > entry; printf '%s\n%s\n' "$(cat s1)" "$(cat s2)" > find)
rm ~/copy; rang vault add bank/card < /dev/shm/entry; echo "ADD: $?"
""")
    check("there is a vault with an entry bank/card", field(out, "RC init") == "0" and field(out, "ADD") == "0", out)
    # Every argv and every environment, from here to the end.
    d.root("""setsid sh -c 'while [ -s /dev/shm/find ]; do cat /proc/[0-9]*/cmdline /proc/[0-9]*/environ 2>/dev/null | tr "\\0" "\\n" | grep -cFf /dev/shm/find; sleep 0.5; done > /dev/shm/seen' > /dev/null 2>&1 < /dev/null &""")


def names(d):
    out = d.daemon(False)
    row = d.desk("rang launcher query --json card | head -n 2; echo; echo \"HOME: $(rang launcher query --json '' | grep -c vault)\"")
    d.daemon(True)
    check("Done-check: the launcher finds an entry of the vault by its name, without the key: also while the daemon that has the key does not run",
          out == "DONE" and f'"kind":"vault","name":"{ROW}","argv":["/usr/bin/rang","vault","copy","{ROW}"],"action":"run","terminal":false' in row, out + "\n" + row)
    d.key("meta_l", "ret")
    d.window(r"^foot$")
    d.choose()
    d.shot("vault-launcher-row")


def refused(d):
    d.type("\n")
    text = d.question("Done-check: Enter on it asks on console 12, and names the entry", f"gets the secret of {ROW}, in clear")
    print("\n".join("  | " + line for line in re.sub(r"(words of this machine: ).*", r"\1<the three words>", text).rstrip().split("\n")))
    out = d.root("ps -o args | grep -E '^(/usr/bin/)?(rang vault|wl-copy)'")
    check("so far nothing has the clipboard", out == f"/usr/bin/rang vault copy {ROW}", out)
    d.m.picture("vault-launcher-question")
    d.type("d")
    d.back("after a no the person is back on the desktop, in the window from before, and the launcher is gone")
    d.m.picture("vault-launcher-no")
    out = d.desk("wait_for ended; running; pgrep -x swaynag; timeout 10 wl-paste -n 2>&1; said")
    check("and the clipboard is as it was: empty", out.split("\n") == ["Nothing is copied", "rang vault: denied"], out)

    # Whatever else keeps it from the clipboard is said on the desktop: the launcher is gone by then.
    d.daemon(False)
    d.choose()
    d.type("\n")
    out = d.desk("wait_for pgrep -x swaynag > /dev/null; tr '\\0' '|' < /proc/$(pgrep -x swaynag)/cmdline; echo; said")
    time.sleep(1 * SLOW)
    d.m.picture("vault-launcher-why")
    check("when nobody can be asked, a line over the windows says why", "|-m|rang vault: os-privd does not answer" in out, out)
    d.daemon(True)  # and what it remembers of the no is gone: after one the account waits
    d.desk("pkill -x swaynag")


def allowed(d):
    d.choose()
    d.type("\n")
    d.question("asked again", f"gets the secret of {ROW}")
    d.yes()
    d.back("after a yes as well")
    out = d.desk('wait_for has s1 && echo "HAS IT"; timeout 10 wl-paste -l | sort | tr "\\n" " "')
    check("Done-check: after the yes the secret is in the clipboard: the first line of the entry, and nothing more", "HAS IT" in out, out)
    check("marked as a password, for a program that keeps what is copied", "x-kde-passwordManagerHint" in out, out)
    d.type("cat > /dev/shm/typed\n")
    d.key("ctrl", "shift", "v")
    time.sleep(1 * SLOW)  # foot reads the clipboard at its own pace, and the keys after it are not held back
    d.type("\n")
    d.key("ctrl", "d")
    d.type("clear\n")
    d.m.picture("vault-launcher-yes")
    # The launcher ends, the program of its window and the one that keeps it.
    out = d.root(MEMORY + r"""
for p in $(pgrep -x os-launcher); do echo "LAUNCHER: $(in_memory $p)"; done
echo "CONTROL: $(in_memory $(pgrep -f '^/usr/bin/rang vault copy'))"
pkill -KILL -x os-launcher; sleep 1; echo "LEFT: $(pgrep -x os-launcher | wc -l)" """)
    launchers = re.findall(r"^LAUNCHER: (.*)$", out, re.M)
    check("the launcher that runs has nothing of the secret in its memory (rang vault copy has)", launchers and set(launchers) == {"0"} and (field(out, "CONTROL") or "0") != "0", out)
    more = d.desk(r"""
[ "$(cat $S/typed)" = "$(cat $S/s1)" ] && echo PASTED
p=$(pgrep -x wl-copy); has s1 && echo "STILL: $(held $p)"
n=0; while has s1 && [ $n -lt 90 ]; do now=$(held $p); t=${now:-$t}; n=$((n + 1)); sleep 0.5; done; echo "HELD: $t"
wait_for ended; running; timeout 10 wl-paste -n 2>&1 | sed 's/^/AFTER: /'; said
find $XDG_RUNTIME_DIR /tmp -name 'wl-copy*'""", 150)
    check("it is pasted into a terminal with the keys for that", "PASTED" in more, more)
    held = int(field(more, "HELD") or 0)
    check(f"Done-check: with the launcher ended meanwhile it is still there, and 45 s after it came it is not (last seen after {held} s)",
          field(out, "LEFT") == "0" and field(more, "STILL") and 38 <= held <= 47 and field(more, "AFTER") == "Nothing is copied", out + "\n" + more)
    check("nothing of it is left: no process, no file", more.endswith("\nit is out of the clipboard again"), more)


def replaced(d):
    """What any program of the session can do, `clip-write` of `rang priv` among them."""
    d.desk("swaymsg exec '/usr/libexec/os/os-launcher --resident'; sleep 2")
    d.choose()
    d.type("\n")
    d.question("asked once more", f"gets the secret of {ROW}")
    d.yes()
    d.back("and back")
    out = d.desk(r"""
wait_for has s1 && echo "HAS IT"; p=$(pgrep -x wl-copy)
printf 'something else' | wl-copy; wait_for eval '! [ -e /proc/$p ]'; sleep 1
echo "RUNS: $(pgrep -f '^/usr/bin/rang vault' | wc -l) SAID: $(said)"
sleep 50; echo "NOW: $(timeout 10 wl-paste -n 2>&1)"; pkill -x wl-copy""", 120)
    check("when something else is copied, rang vault copy ends at once and without an error", "HAS IT" in out and field(out, "RUNS") == "0 SAID: something else was copied", out)
    check("Done-check: what was copied after it stays, also when the 45 s are over", field(out, "NOW") == "something else", out)

    d.choose()
    d.type("\n")
    d.question("and once more", f"gets the secret of {ROW}")
    d.yes()
    d.back("and back again")
    out = d.desk("wait_for has s1 && echo 'HAS IT'; pkill -KILL -f '^/usr/bin/rang vault copy'; wait_for ended; running; timeout 10 wl-paste -n 2>&1")
    check("rang vault copy killed takes it out of the clipboard with it", out.split("\n") == ["HAS IT", "Nothing is copied"], out)
    out = d.run("rang vault copy bank/card; echo \"RC: $?\"")
    check("outside the desktop rang vault copy says that there is no clipboard, and asks nobody", "there is no clipboard here" in out and "RC: 1" in out, out)


def console(d):
    d.root("kill -SEGV $(pgrep -x sway)")
    good, _, out = d.text()
    check("the desktop has ended: the launcher is on the console", good, out)

    def typed():
        d.on_screen(EMPTY)
        d.type("card")
        return "\n".join(d.on_screen(rf"{ROW} +a secret")[1])

    shown = typed()
    check("Done-check: on the text console, which has no clipboard, the launcher says what it does instead: the secret is shown there, for 45 s at most",
          re.search(rf"{ROW} +a secret: shown .* vault", shown) and f"rang vault show --briefly {ROW}" in shown, shown)
    d.m.picture("vault-launcher-console")
    # there <n>: the secret is on the first console, within n seconds; gone <n>: it is not any more.
    there = f"""text() {{ tr -d '\\0' < /dev/vcs1; }}
there() {{ n=0; until text | grep -qFf /dev/shm/find || [ $n -ge $1 ]; do n=$((n + 1)); sleep 1; done; [ $n -lt $1 ] && echo THERE; }}
gone() {{ n=0; s=$(cut -d. -f1 /proc/uptime); while text | grep -qFf /dev/shm/find && [ $n -lt $1 ]; do n=$((n + 1)); sleep 1; done; [ $n -lt $1 ] && echo "GONE after $(($(cut -d. -f1 /proc/uptime) - s)) s"; }}
"""
    for key in (True, False):
        if not key:
            typed()
        d.type("\n")
        d.question("Enter asks on console 12 there too", f"gets the secret of {ROW}")
        d.yes()
        if key:
            out = d.root(there + f"there {int(30 * SLOW)}")
            check("after the yes the secret is on the console, in the place of the box", out == "THERE", out)
            d.type("x")
            out = d.root(there + f"gone {int(10 * SLOW)}")
            good, lines = d.on_screen(EMPTY)
            check("a key takes it away, and the launcher is there again", out.startswith("GONE") and good and login.is_the_box(lines), out + "\n" + "\n".join(lines))
        else:
            out = d.root(there + f"there {int(30 * SLOW)}; gone 60", 120)
            after = re.match(r"THERE\nGONE after (\d+) s$", out)
            check("without a key it is gone after 45 s", after and 35 <= int(after[1]) <= 50, out)
    typed()
    d.type("\n")
    d.question("a no there", f"gets the secret of {ROW}")
    d.type("d")
    good, lines = d.on_screen(r"\[exit 3\] press a key")
    check("says so, until a key is pressed", good and "rang vault: denied" in lines, "\n".join(lines))
    d.type("x")


def nowhere(d):
    """Not in an argv, not in a history, not in a log: not in any file there is."""
    d.on_screen(EMPTY)
    d.type("true\n")
    d.on_screen(r"\[exit 0\] press a key")
    d.type("x")
    out = d.root(rf"""sync
h=$(ls /home/{d.user}/.local/state/*/launcher/history.tsv); echo "HISTORY: $(cut -f 2-4 "$h" | sort -u | tr '\t\n' ' ,')"
echo "FILES: $(find /home /root /etc /var /tmp /run /dev/shm/entry -type f -exec grep -laFf /dev/shm/find {{}} + 2>/dev/null | tr '\n' ' ')"
echo "NAMED: $(grep -cF '"verb":"vault-show","argv":["{ROW}"]' /var/log/priv.log)"
echo "LOOKS: $(wc -l < /dev/shm/seen) $(grep -vc '^0$' /dev/shm/seen)"
rm /dev/shm/find""", 180)
    looks = (field(out, "LOOKS") or "0 1").split()
    check(f"Done-check: the secret was in no argv and no environment, in {looks[0]} looks at every process", int(looks[0]) > 50 and looks[1] == "0", out)
    check("Done-check: the history of the launcher has what else was started, and nothing of the vault", "program true true," in (field(out, "HISTORY") or "") and "vault" not in field(out, "HISTORY") and "card" not in field(out, "HISTORY"), out)
    check("Done-check: the secret is in no log, and in no file but the one it was made in; the log of the questions has the name", field(out, "FILES") == "/dev/shm/entry " and int(field(out, "NAMED") or 0) > 0, out)


def main(q, disk):
    d = Machine(q, disk)
    try:
        if check("the disk starts, and its passphrase is taken", d.boot(), d.vm.text()[-1500:]) and check("the desktop is there, with the launcher", d.up(), d.why()):
            for part in (prepare, names, refused, allowed, replaced, console, nowhere):
                part(d)
    finally:
        d.m.close()
    print("vault_launcher.py: the end", flush=True)
    return 1 if desktop.fails or login.fails or power.fails else 0


if __name__ == "__main__":
    sys.exit("run by test/vault-launcher.sh")
