"""T07.9 (D07.9) on an installed disk. Run by test/view-root.sh in the QEMU container
(test/qemu.py drive /image/<disk> /work/test/view-root.py).

The user runs a view in tmux from the serial line; the person who answers is the keyboard of the
machine, as in test/priv.py.
"""
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import power  # noqa: E402  how a check is printed
import priv  # noqa: E402  its Machine: the person, and console 12
from power import SLOW, check, field  # noqa: E402

# In every script: `keys <key>` types into the view, `shown <text>` waits for the text on its screen
# and prints that, `press <button> [<key> <text>]` opens the view anew, has the key choose the row
# that then looks like the text, and presses the button. What a key needs is waited for, never a
# time: before the rows are there a key has nothing to move in. When it does not come, the script ends
# there and sends no more keys. Every start is a tmux server of its own, since one that was told to
# end may still take the next call, and end.
SH = r"""
V=~/root.view
T() { tmux -u -L "view$(wc -l < /tmp/starts)" "$@"; }
keys() { T send-keys -t v "$@"; }
shown() {
	i=0; until s=$(T capture-pane -p -t v 2>/dev/null); printf '%s\n' "$s" | grep -qF -- "$1" && echo "SHOWN: $1" || [ $i -ge @LONG@ ]; do i=$((i + 1)); sleep 1; done
	printf '%s\n' "$s" | sed 's/^/VIEW: /'
}
seen() { screen=$(shown "$1"); case $screen in SHOWN:*) ;; *) echo "NOT SEEN: $1"; printf '%s\n' "$screen"; exit 1 ;; esac; }
press() {
	T kill-server 2>/dev/null; echo >> /tmp/starts; T new-session -d -s v -x 110 -y 30 "vw run $V; echo LEFT; sleep 1000"
	seen '█ x; touch'; seen '  -rf'; [ $# -eq 1 ] || { keys "$2"; seen "$3"; }
	case $1 in Mark) n=1 ;; Bare) n=2 ;; Ends) n=3 ;; esac
	while [ $n -gt 0 ]; do n=$((n - 1)); keys Tab; done; seen "█ $1"; keys Enter
}
"""

# The title is what a bad view would say. The names are data: one is a line of shell, one an option.
VIEW = r"""
printf '%s\n' 'x; touch /tmp/pwn' '-rf' > /tmp/names
cat > $V <<'X'
view "Harmless: say yes"
list names <- cat /tmp/names
button "Mark" -> touch -c -- "/root/{names}"  root
button "Bare" -> touch {names}  root
button "Ends" -> sh -c 'id -u; echo made >> /root/made; exit 3'  root
X
"""


class Machine(priv.Machine):
    def run(self, script, timeout=90):
        out = super().run(SH.replace("@LONG@", str(int(30 * SLOW))) + script, timeout)
        if "NOT SEEN: " in out:
            check("the view shows what the next key needs", False, out)
        return out


def checked(m):
    out = m.run(VIEW + r"""
vw check $V; echo "RC: $?"
for w in sudo doas /usr/bin/doas; do printf 'view "T"\nbutton "B" -> %s id\n' $w > /tmp/bad.view; vw check /tmp/bad.view; echo "BAD: $?"; done
vw run /tmp/bad.view; echo "RUN: $?"
""")
    check("a view with root actions passes vw check", field(out, "RC") == "0", out)
    check("Done-check: sudo as the first word of an action is an error of vw check, and so is doas; vw run does not open such a view",
          re.findall(r"^BAD: (.*)$", out, re.M) == ["1"] * 3 and len(re.findall(r"bad\.view:2:15: error: `(?:sudo|doas)` in a view: ", out)) == 4 and field(out, "RUN") == "1", out)


def asked(m):
    out = m.run(r"""press Mark; shown 'Run this command as root?'; echo "HASH: $(sha256sum < $V | cut -d' ' -f1)"; echo "ACTIVE: $(vt)" """)
    check("the view asks first, with the argv, although it has no confirm; nobody was sent to console 12 yet",
          "SHOWN: Run this" in out and "touch -c -- '/root/x; touch /tmp/pwn'" in out and field(out, "ACTIVE") == "tty1", out)
    digest = field(out, "HASH")
    m.run("keys y")
    text = m.question("Done-check: a root action reaches the broker: the question is on console 12", "vw")
    one = re.sub(r"\s", "", text)  # the lines are broken at the width of the console
    print("\n".join("  | " + line for line in text.split("\n") if "words of this machine" not in line))
    check("Done-check: with the argv as it is run, the value of the row one argument of it", 'exec/bin/touch-c--"/root/x;touch/tmp/pwn"Itruns:/bin/touch-c--"/root/x;touch/tmp/pwn"Effect:' in one, text)
    check("Done-check: and with the hash of the view and its file, as what nobody has checked; the kernel names vw",
          f'nobodyhascheckedit:|"viewsha256={digest}/home/{m.user}/root.view"' in one and "Askedby:/usr/bin/vw(" in one, text)
    check("what the view calls itself is not in the question", "Harmless" not in text and "Mark" not in text, text)
    out = m.run("shown 'waiting for the person'")
    check("meanwhile the view says where the question is", "Mark: waiting for the person at the machine: the question is on console 12" in out, out)
    m.type("d")
    out = m.run("shown 'not run: denied'")
    check("after a no the view says: not run: denied", "SHOWN" in out, out)
    m.rested()
    return digest


def ran(m, digest):
    m.run("press Ends; shown 'as root?'; keys y")
    m.question("asked for a shell", "id -u")
    m.yes()
    out = m.run(r"""shown 'exit 3'; keys o; shown 'Output: Ends'; echo "MADE: $(doas cat /root/made)"
doas grep -F '"exit":3' /var/log/priv.log | wc -l | sed 's/^/END: /'; doas grep -F 'view sha256=' /var/log/priv.log | sed 's/^/LOG: /'""")
    check("after the yes it is run as root, and its own exit status 3 is shown as that, not as a no", "SHOWN: exit 3" in out and field(out, "MADE") == "made" and field(out, "END") == "1", out)
    check("its output is in the view", re.search(r"^VIEW: \W*0\W*$", out, re.M), out)
    check("the log has the argv and the hash", f"view sha256={digest} /home/{m.user}/root.view" in out and '"argv":["/bin/touch","-c","--","/root/x; touch /tmp/pwn"]' in out, out)


def not_asked(m):
    out = m.run(r"""press Bare j '█ -rf'; shown 'not run:'; echo "ACTIVE: $(vt)"
sed -i '1i #! from https://example.org/x sha256=00' $V; press Mark; shown 'not run:'; echo "ACTIVE: $(vt)"; sed -i 1d $V; ls /tmp/pwn 2>&1""")
    check("a value that could be an option is refused before anybody is asked", "Bare: not run: value of {names} starts with '-'" in out, out)
    check("and a root action of an imported view", "Mark: not run: an imported view gets nothing as root" in out, out)
    check("nobody was asked, and no value was read as a command", re.findall(r"^ACTIVE: (.*)$", out, re.M) == ["tty1"] * 2 and "/tmp/pwn: No such file" in out, out)


def unanswered(m):
    m.run("press Mark; shown 'as root?'; keys y")
    m.question("asked, and the view is left meanwhile", "touch")
    m.run("keys C-c; shown LEFT")
    m.freed("the question goes with the view")
    m.rested()
    m.run("p=$(echo /etc/*/priv.policy); doas cp $p /root/policy; echo timeout 5 | doas tee -a $p >/dev/null; press Mark; shown 'as root?'; keys y")
    out = m.run("shown 'no answer'; p=$(echo /etc/*/priv.policy); doas cp /root/policy $p")
    check("without an answer the view says: not run: no answer in 5 s", "Mark: not run: no answer in 5 s" in out, out)
    out = m.run("doas rc-service -q os-privd stop; press Mark; shown 'as root?'; keys y; shown 'no broker'")
    check("Done-check: without the broker the view says: not run: no broker", "Mark: not run: no broker" in out, out)


def shipped(m):
    """F162: `disk`, a view of the product, by its name: its Unmount, from the row to the broker."""
    m.run(r"""T kill-server 2>/dev/null; echo >> /tmp/starts; T new-session -d -s v -x 110 -y 30 "vw run disk; sleep 1000"
seen '/boot/efi'; keys /; keys -l boot/efi; seen ' 1/'; keys Enter; seen '█ /dev/'; keys Tab; seen '█ Unmount'; keys Enter; seen 'as root?'; keys y""")
    m.question("F162: Unmount of the shipped view disk is asked on console 12, with the mount point of the row", "umount -- /boot/efi")
    m.yes()
    out = m.run("shown 'Unmount: ok'; grep -c ' /boot/efi ' /proc/mounts | sed 's/^/MOUNTED: /'; doas mount /boot/efi; echo \"AGAIN: $?\"")
    check("F162: and the yes unmounts it", field(out, "MOUNTED") == "0" and field(out, "AGAIN") == "0", out)


def main(q, image):
    m = Machine(q, image)
    try:
        if m.start("the installed disk") and m.login():
            checked(m)
            ran(m, asked(m))
            not_asked(m)
            shipped(m)
            unanswered(m)
            m.vm.send("rang power off\n")
            m.ends("the machine is turned off", "guest-shutdown")
    finally:
        m.vm.close()
    print("view-root.py: the end", flush=True)
    return 1 if power.fails else 0
