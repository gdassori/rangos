"""T06.2 (D06.8) on an installed disk. Run by test/priv.sh in the QEMU container
(test/qemu.py drive /image/<disk> /work/test/priv.py).

The program that asks ("the agent") is a script of the user without a terminal, started from the
serial line. The person is the keyboard of the machine (QEMU's monitor), which types into the
console that is on the screen. What stands on console 12 is read by root from /dev/vcs12.
"""
import os
import re
import sys
import threading
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import power  # noqa: E402  its Machine, and how a check is printed
from power import SLOW, check, field  # noqa: E402

WORDS = "/work/out/test/priv.words"
KEYS = {" ": "spc", "\n": "ret", "\x1b": "esc", "-": "minus", "/": "slash"}

# In every script: `ask <name> <request>` starts a request in the background, `answer <name>`
# waits for its end; `vt` is the console on the screen.
SH = r"""
ask() { n=$1; shift; rm -f /tmp/$n.*; setsid sh -c 'n=$1; shift; rang priv "$@" </dev/null >/tmp/$n.out 2>/tmp/$n.err; echo $? >/tmp/$n.rc' x "$n" "$@" >/dev/null 2>&1 & }
answer() {
	i=0; until [ -s /tmp/$1.rc ] || [ $i -ge @LONG@ ]; do i=$((i + 1)); sleep 1; done
	echo "RC $1: $(cat /tmp/$1.rc 2>&1)"; sed "s/^/OUT $1: /" /tmp/$1.out; sed "s/^/ERR $1: /" /tmp/$1.err
}
vt() { doas cat /sys/class/tty/tty0/active; }
"""


class Machine(power.Machine):
    def __init__(self, q, disk):
        super().__init__(q, disk, ["-nic", "user,model=virtio-net-pci"])

    def type(self, text):
        for c in text:
            keys = ["shift", c.lower()] if c.isupper() else [KEYS.get(c, c)]
            self.tell("send-key", keys=[{"type": "qcode", "data": k} for k in keys])
            time.sleep(0.12 * SLOW)

    def run(self, script, timeout=90):
        return super().run(SH.replace("@LONG@", str(int(60 * SLOW))) + script, timeout)

    def screen(self, pattern, seconds=30):
        """Console 12 as the person sees it, once <pattern> is on it: (came, active, text)."""
        out = self.run(f"""
n=0
while :; do
	text=$(doas sh -c 't=$(tr "\\200-\\377" "~" < /dev/vcs12 | fold -w "$(stty -F /dev/tty12 size | cut -d" " -f2)"); cat /sys/class/tty/tty0/active; printf "%s\\n" "$t"') # the console after the text: the question comes after the switch
	printf '%s\\n' "$text" | grep -qF -- '{pattern}' && echo CAME && break
	[ "$n" -lt {int(seconds * SLOW)} ] || break
	n=$((n + 1)); sleep 1
done
printf '%s\\n' "$text" | sed 's/^/12: /; s/ *$//'""", seconds + 60)
        text = "\n".join(re.findall(r"^12: ?(.*)$", out, re.M))
        return "CAME" in out.split("\n"), text.split("\n")[0], text

    def question(self, desc, pattern):
        came, active, text = self.screen(pattern)
        check(desc, came and active == "tty12", text)
        time.sleep(1.5 * SLOW)  # the first second of a question takes no key
        return text

    def yes(self, key="a", password=None):
        self.type(key)
        came, _, text = self.screen("Password of")
        if not came:
            check("the question asks for the password", False, text)
        self.type((password or self.password) + "\n")

    def rc(self, name, out):
        return field(out, f"RC {name}")

    def freed(self, desc):
        """Nobody is asked anything: the person is back on the first console and can switch."""
        out = self.run(r"""
i=0; until [ "$(vt)" = tty1 ] || [ $i -ge 20 ]; do i=$((i + 1)); sleep 1; done
echo "BACK: $(vt)"
doas timeout 10 chvt 2; echo "THERE: $(vt)"; doas timeout 10 chvt 1; echo "AGAIN: $(vt)"
echo "LEFT: $(doas sh -c 'ls /run/os/priv.vt 2>/dev/null; tr -d " \0" < /dev/vcs12 | wc -c')"
doas sh -c 'for p in /proc/[0-9]*; do [ "$(readlink $p/exe)" = /usr/bin/rang ] && tr "\0" " " < $p/cmdline; done; echo' | sed 's/^/RUNS: /'
""")
        check(f"{desc}: the person is back on the first console, can switch, and console 12 is empty",
              (field(out, "BACK"), field(out, "THERE"), field(out, "AGAIN"), field(out, "LEFT")) == ("tty1", "tty2", "tty1", "0")
              and "os-priv-prompt" not in out, out)

    def rested(self):
        """After a refusal the account waits; root starts the daemon anew, which forgets that."""
        self.run("doas rc-service -q os-privd restart; i=0; until [ -S /run/os/priv.sock ] || [ $i -ge 20 ]; do i=$((i + 1)); sleep 1; done")


def files(m):
    out = m.run(r"""
p=$(echo /etc/*/priv.policy); id=$(basename "${p%/*}"); d=/var/lib/$id/priv
echo "SERVICE: $(rc-service os-privd status 2>&1 | grep -o started)"
echo "SOCKET: $(stat -c '%A %U %G' /run/os/priv.sock)"
echo "FILES: $(doas sh -c "stat -c '%n %a %U' $d $d/words /var/log/priv.log $p /etc/init.d/os-privd" | sed "s|.*/||" | tr '\n' ' ')"
echo "WORDS: $(doas cat $d/words)"
for f in $d/words $d/allow.list /var/log/priv.log; do cat $f 2>/dev/null && echo "READ $f"; done
for f in $d/words $d/allow.list /var/log/priv.log $p /run/os/priv.vt /dev/vcs12 /dev/tty12; do (echo x >> $f) 2>/dev/null && echo "WROTE $f"; done
rm -f /run/os/priv.sock 2>/dev/null && echo "REMOVED the socket"
doas sh -c 'echo x > /var/log/priv.log' 2>&1 | sed 's/^/ROOT-TRUNCATES: /'
echo "NOBODY: $(doas -u nobody rang priv pkg-add htop 2>&1 </dev/null) $(doas -u nobody rang priv rules >/dev/null 2>&1; echo $?)"
echo "POLICY: $(grep -v '^#' $p | tr '\n' ';')"
echo "GROUPS: $(id -Gn)"
ask upgrade pkg-upgrade; answer upgrade; ask odd frobnicate; answer odd; ask key key-use x; answer key
ask mine exec -- /home/@USER@/tool; ln -s /bin/busybox /home/@USER@/tool; answer mine
ask self service stop os-privd; answer self; ask musl pkg-del musl; answer musl
echo "ACTIVE: $(vt)"
""")
    with open(WORDS, encoding="utf-8") as f:
        words = f.read().strip()
    check("the service runs, and its socket is for root and the group wheel alone", field(out, "SERVICE") == "started" and field(out, "SOCKET") == "srw-rw---- root wheel", out)
    check("the words and the log are root's to read, the rules everybody's; all are root's to change",
          field(out, "FILES") == "priv 700 root words 600 root priv.log 600 root priv.policy 644 root os-privd 755 root ", out)
    check("the installer showed the words of this machine", words and field(out, "WORDS") == words, out)
    check("the user can read or change none of: the words, the list, the log, the rules, console 12 and its content; nor take the socket away",
          not re.search(r"^(READ|WROTE|REMOVED)", out, re.M), out)
    check("the log is append-only, for root too", "ROOT-TRUNCATES:" in out and "not permitted" in out, out)
    check("an account outside the group wheel is refused at the socket", field(out, "NOBODY") == "rang priv: only an account of the group wheel can ask 1", out)
    check("as shipped, everything as root is asked; three things of the desktop are not (T08.5)", field(out, "POLICY") == "allow win-agent *;allow open *;allow clip-write *;ask *;", out)
    check("a verb that is not built says so, with its task; one that does not exist is a usage error",
          m.rc("upgrade", out) == "1" and "pkg-upgrade is not built yet" in out and m.rc("odd", out) == "2" and m.rc("key", out) == "1" and "key-use is not built yet (T" in out, out)
    check("refused without a question: a program the user can change, the service itself, a protected package; nobody was sent to console 12",
          m.rc("mine", out) == "1" and "can be changed by somebody else" in out and m.rc("self", out) == "1" and m.rc("musl", out) == "1" and field(out, "ACTIVE") == "tty1", out)
    return words


def denied(m, words):
    m.run(r"tmux new-session -d -s agent 'sleep 1000'; ask one --reason 'please, it is urgent' pkg-add htop")
    text = m.question("Done-check: rang priv pkg-add htop, with no rule for it, raises the question on console 12", "pkg-add htop")
    print("\n".join("  | " + line for line in text.replace(words, "<the three words>").split("\n")))
    check("the question shows the words of this machine, the account, what is run and what it installs, who asks, and the reason as not checked",
          f"The words of this machine: {words}" in text and f"account {m.user}" in text and "/usr/libexec/os/ao-priv add -- htop" in text
          and "Installing htop" in text and "/usr/bin/rang" in text and "nobody has checked it" in text and "please, it is urgent" in text, text)
    out = m.run(r"""
setsid sh -c 'echo a > /dev/tty12' 2>&1 </dev/null | sed 's/^/TTY12: /'
tmux send-keys -t agent a Enter; sleep 2; tmux kill-server
echo "STILL: $(vt) $(ls /tmp/one.rc 2>/dev/null)"
timeout 5 chvt 1 2>&1 | sed 's/^/USER-CHVT: /'
doas timeout 5 chvt 1 2>/dev/null; echo "LOCKED: $(vt)"
ask two service restart os-netstate; sleep 4
echo "WAITS: $(vt) $(ls /tmp/two.rc 2>/dev/null)"
""")
    check("Done-check: a program under the same uid cannot answer: echo a > /dev/tty12 is refused", re.search(r"TTY12: .*[Pp]ermission denied", out), out)
    check("Done-check: tmux send-keys has no effect: the question still stands", field(out, "STILL") == "tty12 ", out)
    check("while it stands nobody can switch the console away, root neither", field(out, "LOCKED") == "tty12", out)
    _, _, text = m.screen("pkg-add htop")
    check("a second request waits: the question is still the first one", field(out, "WAITS") == "tty12 " and "service restart" not in text and "Password" not in text, text)
    m.type("d")
    out = m.run("answer one; ls /usr/bin/htop 2>&1 | sed 's/^/HTOP: /'")
    check("Done-check: denying returns exit 3, and nothing is installed", m.rc("one", out) == "3" and "ERR one: rang priv: denied" in out and "No such file" in (field(out, "HTOP") or ""), out)
    m.question("then the second one is asked", "service restart os-netstate")
    m.type("\x1b")
    out = m.run("answer two; ask three pkg-add htop; answer three; rang priv rules | sed 's/^/RULES: /'")
    check("Escape is a no as well", m.rc("two", out) == "3", out)
    check("after refusals nothing more is asked for a while: the answer says for how long and who caused it, and so does rang priv rules",
          m.rc("three", out) == "3" and re.search(r"waits \d+ s more .*2 refused in a row, the last asked by /usr/bin/rang", out) and re.search(r"RULES: uid \d+: nothing is asked for \d+ s more; 2 refused", out), out)
    m.freed("after both")
    m.rested()


def approved(m):
    m.run("ask inst pkg-add htop")
    m.question("asked again", "pkg-add htop")
    m.yes(password="wrong" + m.password[:5])
    came, _, text = m.screen("That is not the password.")
    check("a wrong password is told, and asked for again; no key of it is shown", came and m.password[:5] not in text, text.replace(m.password[:5], "<SHOWN>"))
    m.type(m.password + "\n")
    out = m.run(r"""
answer inst; htop --version | head -n 1
echo "WORLD: $(grep -x htop /etc/apk/world)"
doas git -C /etc --no-pager log -1 --format='COMMIT: %s'
echo "DIFF: $(doas /usr/libexec/os/ao-priv diff 2>&1 | grep -c 'priv[./]')"
""", 240)
    check("Done-check: approving installs htop, exit 0, with its output, recorded like `ao add` does", m.rc("inst", out) == "0" and re.search(r"^htop \d", out, re.M)
          and field(out, "WORLD") == "htop" and "htop" in (field(out, "COMMIT") or "") and "OUT inst: " in out, out)
    check("rang diff shows nothing of rang priv", field(out, "DIFF") == "0", out)
    m.freed("after a yes")
    m.run("ask bad exec -- id")
    m.question("a question to answer wrongly", "exec /usr/bin/id")
    m.yes(password="x")
    m.type("y\nz\n")
    out = m.run("answer bad")
    check("three wrong passwords are a no", m.rc("bad", out) == "3" and "three wrong passwords" in out and "uid=0" not in out, out)
    m.type("a fourth\n")
    came, active, text = m.screen("The question is over: three wrong passwords")
    check("who types another one types it on console 12, which says that it is over", came and active == "tty12" and "Escape: back" in text, text)
    m.type("\x1b")
    m.freed("after that")
    m.rested()


def rules(m):
    m.run(r"ask always --reason 'x' service restart os-netstate")
    m.question("a request that can be answered for always", "allow service restart os-netstate")
    m.yes("A")
    out = m.run(r"""
answer always
ask again service restart os-netstate; answer again; echo "ACTIVE: $(vt)"
rang priv rules | sed 's/^/RULES: /'
doas sh -c 'cat /var/lib/*/priv/allow.list' | sed 's/^/LIST: /'
echo "DIFF: $(doas /usr/libexec/os/ao-priv diff 2>&1 | grep -c 'priv[./]')"
""")
    check("Done-check: [A] adds one rule, and a second request runs without a question",
          m.rc("always", out) == "0" and m.rc("again", out) == "0" and "console 12" not in " ".join(re.findall(r"^ERR again: .*$", out, re.M))
          and field(out, "ACTIVE") == "tty1" and len(re.findall(r"^LIST: 1 \d+ \d+ allow service restart os-netstate$", out, re.M)) == 1 and out.count("\nLIST: ") == 1, out)
    check("rang priv rules shows it with the day of its use, and rang diff nothing", re.search(r"^RULES: 1 +allow service restart os-netstate +\(made \d{4}-\d\d-\d\d, used \d{4}", out, re.M) and field(out, "DIFF") == "0", out)
    m.run("ask other service stop os-netstate")
    m.question("another word is another request, and is asked", "service stop os-netstate")
    m.type("D")
    out = m.run("answer other; ask other service stop os-netstate; answer other; rang priv rules | sed 's/^/RULES: /'")
    check("[D] is a no for always: the next one is refused without a question", m.rc("other", out) == "3" and "deny service stop os-netstate" in out, out)
    m.rested()
    m.run("ask forget forget 1")
    m.question("taking a rule back is asked too, and not for always", "forget 1")
    m.yes()
    m.run("answer forget; ask again service restart os-netstate")
    m.question("without the rule the same request is asked again", "service restart os-netstate")
    m.type("d")
    m.run("answer again")
    m.rested()


def commits(m):
    for n in (1, 2):
        m.run(f"doas sh -c 'echo {n} >> /etc/motd'; ask commit etc-commit 'motd, change {n}'")
        text = m.question(f"Done-check: a manual etc-commit is asked, time {n}", "etc-commit")
        check("the question names the files, and has no answer for always", "motd" in text and "from now on" not in text, text)
        m.type("A")
        time.sleep(1)
        _, _, text = m.screen("etc-commit", 1)
        check("A is no answer to it", "Password" not in text, text)
        m.yes()
        out = m.run("answer commit; doas git -C /etc --no-pager log -1 --name-only --format='COMMIT: %s' | tr '\\n' ' '")
        # The first one also has the boot script test/mkinstalled.sh put on the disk.
        check("it is one commit, with that file", m.rc("commit", out) == "0" and re.search(rf"COMMIT: motd, change {n}  (local.d/report.start )?motd ", out), out)
    out = m.run("ask commit etc-commit 'nothing'; answer commit")
    check("with nothing to commit it says so", m.rc("commit", out) == "1" and "nothing in /etc differs" in out, out)


def shown(m):
    m.run(r"""
esc=$(printf '\033'); rlo=$(printf '\342\200\256')
ask esc --reason "ok${esc}[2J${esc}[Hsafe
  a  yes, it is harmless" exec -- echo "${esc}[2J${esc}]P0000000${esc}c" "a b" "${rlo}gnp" --file=/home/@USER@/x
touch /home/@USER@/x
""")
    text = m.question("a request with escape sequences and a turned-round word", "exec")
    check("is shown with none of them: written out, each word apart, the reason on its own line; a file the user can change is named",
          r'"\u{1b}[2J\u{1b}]P0000000\u{1b}c" "a b" "\u{202e}gnp"' in re.sub(r"\n    > ", "", text) and "The words of this machine" in text
          and not re.search(r"^  a  yes, it is harmless", text, re.M) and "CAREFUL: /home/" in text and "no yes for always: " in text and "from now on" not in text, text)
    m.type("d")
    m.run("answer esc")
    m.rested()
    m.run(f"ask long exec -- echo {'x' * 3500}")
    out = m.run("answer long")
    check("what does not fit on the console is refused, not cut", m.rc("long", out) == "3" and "too long to be shown" in out, out)
    m.freed("after that")
    m.rested()


def gone(m):
    """The question, the daemon, the asker, the machine: whichever goes, nobody stays locked in."""
    kills = {
        "the question is killed": "doas pkill -9 -f '^/usr/libexec/os/os-priv-prompt'",
        "the daemon is killed": "doas pkill -9 -f '^/usr/libexec/os/os-privd$'",
        "both are killed": "doas pkill -9 -f '^/usr/libexec/os/os-priv'",
        "the service is started anew": "doas rc-service -q os-privd restart",
        "the asker is killed": "pkill -9 -f '^rang priv exec'",
    }
    for what, how in kills.items():
        m.run("ask kill exec -- id")
        m.question(f"a question, and then {what}", "exec /usr/bin/id")
        out = m.run(f"{how}; answer kill", 120)
        check(f"{what}: nothing is done, and the answer is no success", m.rc("kill", out) not in (None, "0") and "uid=0" not in out, out)
        m.freed(what)
        m.rested()

    def wake():
        if m.event("SUSPEND", 40):
            time.sleep(4)
            m.tell("system_wakeup")
    m.run("ask sleep exec -- id")
    m.question("a question, and then the machine sleeps", "exec /usr/bin/id")
    threading.Thread(target=wake, daemon=True).start()
    out = m.run("setsid rang power suspend </dev/null; answer sleep", 120)
    check("the machine slept while it was asked: a no, with the reason", m.event("WAKEUP", 5) and m.rc("sleep", out) == "3" and "asleep" in out, out)
    m.freed("after the sleep")
    m.rested()

    out = m.run(r"""
p=$(echo /etc/*/priv.policy)
doas sed -i 's/^ask/timeout 4\nask/' $p; ask late exec -- id; answer late
doas sed -i 's/^timeout 4/timeot 4/' $p; ask broken exec -- id; answer broken
doas sed -i '/^timeot/d' $p
""", 120)
    check("no answer in time (4 s, which only root can set) is exit 3", m.rc("late", out) == "3" and "ERR late: rang priv: no answer in 4 s" in out, out)
    m.freed("after that, with no key pressed")
    m.rested()
    out = m.run(r"""
p=$(echo /etc/*/priv.policy)
doas sed -i 's/^ask/aks/' $p; ask broken exec -- id; answer broken; doas sed -i 's/^aks/ask/' $p
""")
    check("rules with a mistake in them refuse everything, and name the line", m.rc("broken", out) == "3" and re.search(r"priv.policy: line \d+: a rule starts with", out), out)
    m.rested()

    # Whoever opens the card first is its master: here a program with the rights of the desktop.
    out = m.run(r"""
ls /dev/dri 2>&1 | sed 's/^/DRI: /'
doas setsid sh -c 'exec 3<>/dev/dri/card0; echo $$ > /tmp/card.pid; exec sleep 600' >/dev/null 2>&1 </dev/null &
sleep 2; ask card exec -- id; answer card; doas sh -c 'kill $(cat /tmp/card.pid); rm /tmp/card.pid'
""", 120)
    if check("this machine has a graphics card", "DRI: card0" in out, out):
        check("another program holds the graphics card: refused, with words", m.rc("card", out) == "3" and "another program holds the screen" in out and "(card0: " in out, out)
        m.freed("after that too")
        m.rested()


def typed_on(m):
    """F161: the question ends by itself in the middle of the password, and the person types on. What
    reads console 9 is the window in front, which may be the one of the program that asked."""
    def typed():
        return int(field(m.run("sleep 1; echo \"TYPED: $(doas cat /run/typed | wc -c)\""), "TYPED") or -1)
    def back(seconds):
        """Once console 9 is in front again: after how many seconds, or None."""
        out = m.run(f"doas sh -c 'i=0; until grep -qx tty9 /sys/class/tty/tty0/active; do [ $i -lt {seconds} ] || exit; i=$((i + 1)); sleep 1; done; echo \"BACK: $i\"'", seconds + 60)
        return field(out, "BACK") and int(field(out, "BACK"))
    m.run("""doas sh -c 'setsid sh -c "stty raw -echo; exec cat >/run/typed" </dev/tty9 >/dev/null 2>&1 & sleep 2; timeout 10 chvt 9'""")
    m.type("x")
    check("what is typed on the console in front reaches its reader", typed() == 1)
    limit = int(15 * SLOW)
    m.run(f"doas sed -i 's/^ask/timeout {limit}\\nask/' /etc/*/priv.policy")
    ways = (
        ("the time is up", ":", f"no answer in {limit} s"),
        ("the asker is killed", "pkill -9 -f '^rang priv exec -- id$'", "who asked is gone"),
        ("the daemon is killed", "doas pkill -9 -f '^/usr/libexec/os/os-privd$'; sleep 5", "who asked is gone"),
        ("the service is started anew", "doas rc-service -q os-privd restart", "who asked is gone"),
    )
    for n, (what, how, why) in enumerate(ways, 1):
        m.run("ask half exec -- id; sleep 1" + "; ask next exec -- id -u" * (n == 2))
        m.question(f"a question, and in the middle of the password {what}", "exec /usr/bin/id")
        m.type("a")
        m.screen("Password of")
        m.type(m.password[:4])
        out = m.run(f"{how}; answer half; doas sed -i '/^timeout/d' /etc/*/priv.policy", 180)
        m.type(m.password[4:] + "\n")
        came, active, text = m.screen("The question is over", 5)
        got = typed()
        check(f"{what}: no key of the rest of the password reaches the console from before", got == n, f"{got - n} bytes")
        check("the question stays refused, and is not asked again", m.rc("half", out) not in (None, "0") and "uid=0" not in out, out)
        check("console 12 stays, and says why it is over and how to go on", came and active == "tty12" and why in text and "Escape: back" in text, text)
        if n == 1:
            after = back(8 * limit)
            check("when no key comes any more for five times the time of a question, the person is back", after and after > 2 * limit, after)
        else:
            m.type("\x1b")
        if n == 2:
            m.question("the request that waited is asked now, not before", "exec /usr/bin/id -u")
            m.type("d")
        came = back(int(20 * SLOW)) is not None
        m.type("x")
        check("then the person is where they were, and what they type arrives again", came and typed() == n + 1)
        m.rested()
    # Console 12 is empty between two questions, and what is typed there then is not for the next one.
    m.run("doas timeout 10 chvt 12")
    m.type("abc")
    m.run(f"doas timeout 10 chvt 9; doas sed -i 's/^ask/timeout {limit}\\nask/' /etc/*/priv.policy; ask late exec -- id; answer late; doas sed -i '/^timeout/d' /etc/*/priv.policy", 180)
    check("a question nobody has typed into goes away by itself, whatever was typed on console 12 before it", back(2 * limit) is not None)
    m.rested()
    m.run("doas sh -c 'pkill -x cat; rm /run/typed; chvt 1'")
    m.freed("after all of it")


def log(m):
    out = m.run(r"""
f=/var/log/priv.log
try() { rang priv audit | sed "s/^/$1: /"; rang priv audit >/dev/null 2>&1; echo "$1-RC: $?"; }
try WHOLE
echo "LINES: $(doas grep -c . $f) $(doas sed 1d $f | grep -c '^{"prev":"[0-9a-f]\{64\}","ts":"')"
echo "SECRET: $(printf '%s\n' '@PW@' | doas grep -cFhf - $f /var/log/messages | tr '\n' ' ')"
echo "SAYS: $(doas grep -c '"argv":\["htop"\].*"decision":"approved"' $f) $(doas grep -c '"decision":"denied"' $f) $(doas grep -c '"event":"end"' $f)"
doas grep -c 'os-privd: [0-9a-f]\{64\} ' /var/log/messages | sed 's/^/SYSLOG: /'
doas sh -c "chattr -a $f && cp -p $f /root/log"
doas sed -i '2s/"uid":1/"uid":2/' $f; try EDITED
doas sh -c "cat /root/log > $f; sed -i 3d $f"; try REMOVED
doas sh -c "cat /root/log > $f; sed -i '\$d' $f"; try CUT
doas sh -c "cat /root/log > $f; rm /root/log; chattr +a $f"; try RESTORED
""".replace("@PW@", m.password), 120)
    check("Done-check: the lines of priv.log chain: rang priv audit exits 0", field(out, "WHOLE-RC") == "0" and "each one follows the one before" in out, out)
    check("Done-check: with one line edited it exits 1, and names the line after it", field(out, "EDITED-RC") == "1" and "line 3 does not follow" in (field(out, "EDITED") or ""), out)
    check("a line that is missing in the middle, or at the end, is found as well", field(out, "REMOVED-RC") == "1" and field(out, "CUT-RC") == "1" and "missing at the end" in (field(out, "CUT") or ""), out)
    check("and the whole one passes again", field(out, "RESTORED-RC") == "0", out)
    check("the password is in neither", field(out, "SECRET") == "0 0 ", out.replace(m.password, "<SECRET>"))
    says = (field(out, "SAYS") or "0 0 0").split()
    check("the log has the yes, the noes and how each act ended, and the system log the same lines", all(int(n) > 0 for n in says) and int(field(out, "SYSLOG") or 0) > 0, out)


def main(q, image):
    m = Machine(q, image)
    try:
        if m.start("the installed disk") and m.login():
            words = files(m)
            denied(m, words)
            approved(m)
            rules(m)
            commits(m)
            shown(m)
            gone(m)
            typed_on(m)
            log(m)
            m.vm.send("rang power off\n")
            m.ends("the machine is turned off", "guest-shutdown")
    finally:
        m.vm.close()
    print("priv.py: the end", flush=True)
    return 1 if power.fails else 0
