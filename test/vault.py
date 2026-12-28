"""T09.15 (D09.16) on an installed disk. Run by test/vault.sh in the QEMU container
(test/qemu.py drive /image/<disk> /work/test/vault.py).

The user works on the serial line, and in tmux where a terminal is needed; the person who answers
is the keyboard of the machine, as in test/priv.py. The second medium is a disk with a FAT
filesystem. The second machine is a second home of the user, and this machine again after root has
taken its key away: it gets it back from the copy.
"""
import os
import re
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import power  # noqa: E402  how a check is printed
import priv  # noqa: E402  its Machine: the person, and console 12
from power import SLOW, check, field  # noqa: E402

OUT = "/work/out/test/vault"
STICK = f"{OUT}-stick.img"

# In every script: `ask <name> <command>` starts `rang vault` in the background without a terminal,
# `answer <name>` waits for its end. $K is where root keeps the key, $P what is public of it, $S the secrets of this test.
SH = r"""
S=/dev/shm; K=$(echo /etc/*/priv.policy); K=${K%/*}; P=/var/lib/${K#/etc/}
ask() { n=$1; shift; rm -f /tmp/$n.*; setsid sh -c 'n=$1; shift; rang vault "$@" </dev/null >/dev/shm/$n.out 2>/tmp/$n.err; echo $? >/tmp/$n.rc' x "$n" "$@" >/dev/null 2>&1 & }
answer() {
	i=0; until [ -s /tmp/$1.rc ] || [ $i -ge @LONG@ ]; do i=$((i + 1)); sleep 1; done
	echo "RC $1: $(cat /tmp/$1.rc 2>&1)"; echo "BYTES $1: $(wc -c < /dev/shm/$1.out)"; sed "s/^/ERR $1: /" /tmp/$1.err
}
"""


class Machine(priv.Machine):
    def __init__(self, q, disk):
        power.Machine.__init__(self, q, disk, ["-drive", f"file={STICK},if=virtio,format=raw"])

    def run(self, script, timeout=90):
        return super().run(SH.replace("@LONG@", str(int(60 * SLOW))) + script, timeout)

    def written_down(self):
        """After a yes: takes the passphrase from console 12, as the person does on paper."""
        came, _, text = self.screen("Enter: it goes away")
        found = re.search(r"^ {4}([a-z2-9]{4}(?:-[a-z2-9]{4}){5})$", text, re.M)
        check("after the yes the passphrase is shown on console 12, with the words of this machine", came and found and "The words of this machine: " in text, "" if found else text)
        return found[1] if found else ""

    def type_back(self, passphrase):
        came, _, text = self.screen("as it stands on the paper")
        self.type(passphrase + "\n")
        return came, text


def init(m):
    out = m.run(r"""
doas mkfs.vfat /dev/vdb >/dev/null 2>&1 && doas mkdir -p /mnt/stick && doas mount -o "uid=$(id -u)" /dev/vdb /mnt/stick; echo "STICK: $?"
echo "AGE: $(age --version) $(command -v passage)"
rang vault add x </dev/null 2>&1 | sed 's/^/BEFORE: /'
rang vault init ~/copy 2>&1 | sed 's/^/HERE: /'; rang vault init /dev/shm/copy 2>&1 | sed 's/^/MEMORY: /'; ls ~/copy /dev/shm/copy 2>/dev/null
ask init init /mnt/stick/copy
""")
    check("a second medium is there; age is installed", field(out, "STICK") == "0" and re.fullmatch(r"v1\.\S+ *", field(out, "AGE") or ""), out)
    check("without a vault nothing is added", "BEFORE: rang vault: there is no vault" in out, out)
    check("the copy is refused on the disk of this machine and in memory, before anybody is asked", "would be on the disk of this machine" in out and "would be in memory" in out and not re.search(r"^/.*copy$", out, re.M), out)
    m.question("rang vault init asks on console 12", "vault-init /mnt/stick/copy")
    m.yes()
    m.written_down()
    m.type("\x1b")
    out = m.run(r"""answer init; ls -A /mnt/stick; ls -d ~/.passage 2>/dev/null; doas ls $K/secrets/vault.key $P/vault.pub 2>/dev/null; echo END""")
    check("Escape at the passphrase is a no: no key, no vault, no copy", m.rc("init", out) == "3" and re.search(r"^END$", out, re.M) and "ERR init: rang vault: denied" in out and not re.search(r"^(/.*|copy)$", out, re.M), out)
    m.rested()

    m.run("ask init init /mnt/stick/copy")
    m.question("init again", "vault-init /mnt/stick/copy")
    m.yes()
    passphrase = m.written_down()
    m.type("\n")
    _, text = m.type_back("abcd")
    check("the passphrase is not on the console while it is typed back", passphrase and passphrase not in text)
    came, _, text = m.screen("That was not it")
    check("typed back wrong, it is shown again: the same", came and passphrase in text)
    out = m.run(r"""ls $P/vault.pub 2>/dev/null; doas ls $K/secrets/vault.key 2>/dev/null; cat /tmp/init.rc 2>/dev/null; echo END""")
    check("Done-check: rang vault init does not end, and there is no key, before that", re.search(r"^END$", out, re.M) and not re.search(r"vault\.(pub|key)$|^\d+$", out, re.M), out)
    m.type("\n")
    m.type_back(passphrase)
    out = m.run(r"""
answer init
doas stat -c 'MODE: %n %a %U' $K/secrets $K/secrets/vault.key $P/vault.pub | sed 's| /[^ ]*/| |'
doas ls $K/secrets | sed -n 's/^vault/IN-SECRETS: &/p'
sync; echo 1 | doas tee /proc/sys/vm/drop_caches >/dev/null
echo "COPY: $(head -n 1 /mnt/stick/copy)"
echo "RECIPIENT: $(cmp $P/vault.pub ~/.passage/store/.age-recipients && echo same)"
for f in $K/secrets/vault.key $K/secrets/vault.key.new; do cat $f >/dev/null 2>&1 && echo "READ $f"; done
rang vault init /mnt/stick/more 2>&1 | sed 's/^/AGAIN: /'
""")
    check("Done-check: rang vault init makes the key, and ends when the copy was written and read back", m.rc("init", out) == "0" and "BEGIN AGE ENCRYPTED FILE" in (field(out, "COPY") or ""), out)
    check("the key is root's alone, what is public of it everybody's, and only the key is left", re.findall(r"^MODE: (.*)$", out, re.M) == ["secrets 700 root", "vault.key 600 root", "vault.pub 644 root"]
          and re.findall(r"^IN-SECRETS: (.*)$", out, re.M) == ["vault.key"] and field(out, "RECIPIENT") == "same", out)
    check("Done-check: a program of the user cannot read the key", not re.search(r"^READ", out, re.M), out)
    check("a second key is refused", "AGAIN: rang vault: there is a vault already" in out, out)
    with open(f"{OUT}.copypass", "w", encoding="utf-8") as f:
        f.write(passphrase + "\n")
    return passphrase


def use(m):
    """add, show; and a watch over every argv and every environment meanwhile."""
    out = m.run(r"""
(umask 077; for n in 1 2 3; do head -c 15 /dev/urandom | base64 | tr '/+' 'xy' > $S/s$n; done; printf 'line one\n\n%s\n' "$(cat $S/s2)" > $S/file; cat $S/s1 $S/s2 $S/s3 > $S/find; doas sed -n '$p' $K/secrets/vault.key >> $S/find)
echo "TO-FIND: $(wc -l < $S/find)"
doas sh -c 'while [ -e /dev/shm/find ]; do cat /proc/[0-9]*/cmdline /proc/[0-9]*/environ 2>/dev/null | tr "\0" "\n" | grep -cFf /dev/shm/find; done >/dev/shm/seen 2>/dev/null </dev/null &'
log() { git -C ~/.passage/store log --format=%h | wc -l; }
n=$(log); rang vault add mail/me < $S/file; echo "ADD: $? $(($(log) - n))"
tmux new-session -d -s t -x 100 -y 30 'rang vault add bank/card; echo "ENDS $?"; exec sh'
pane() { i=0; until tmux capture-pane -p -t t | grep -q "$1" || [ $i -ge 20 ]; do i=$((i + 1)); sleep 1; done; [ $i -lt 20 ]; }
pane 'The secret'; tmux load-buffer $S/s1; tmux paste-buffer -t t; pane 'Once more'; tmux paste-buffer -t t; pane 'ENDS'
tmux capture-pane -p -t t | sed 's/^/TYPED: /' | grep -vFf $S/s1; echo "SHOWN: $(tmux capture-pane -p -t t | grep -cFf $S/s1)"
# The question of the entry before has to be off the screen first: Ctrl+C for that one would stop the clear (F142).
# A screen that does not come to that gets no keys, and the check below fails.
tmux send-keys -t t clear Enter; i=0; while tmux capture-pane -p -t t | grep -q 'The secret' && [ $i -lt 20 ]; do i=$((i + 1)); sleep 1; done
[ $i -lt 20 ] && tmux send-keys -t t 'rang vault add half; echo "STOPS $?"; stty | sed "s/^/TTY /"' Enter && pane '^The secret' && tmux send-keys -t t abc C-c && pane '^STOPS' || echo "SCREEN: not as expected"; sleep 1
echo "STOPPED: $(tmux capture-pane -p -t t | grep '^STOPS') $(tmux capture-pane -p -t t | grep -c -- '-echo')"
echo "ACTIVE: $(doas cat /sys/class/tty/tty0/active)"
rang vault add bank/card < $S/s2 2>&1 | sed 's/^/TWICE: /'
rang vault list | sed 's/^/LIST: /'
rang vault show bank/card >/tmp/none 2>&1; echo "NO-TERMINAL: $? $(cat /tmp/none)"
ask no show --pipe bank/card
""")
    check("Done-check: rang vault add asks no question, and git log of the vault has one more commit", field(out, "ADD") == "0 1" and field(out, "ACTIVE") == "tty1", out)
    check("a secret that is typed is asked for twice and never shown", "TYPED: ENDS 0" in out and field(out, "SHOWN") == "0", out)
    check("Ctrl+C at that keeps nothing, and the terminal shows again what is typed", field(out, "STOPPED") == "STOPS 1 0" and "SCREEN: not" not in out, out)
    check("an entry that is there is not replaced", "TWICE: rang vault: there is an entry bank/card already" in out and re.findall(r"^LIST: (.*)$", out, re.M) == ["bank/card", "mail/me"], out)
    check("show refuses an output that is no terminal", (field(out, "NO-TERMINAL") or "").startswith("2 rang vault: the output is no terminal"), out)
    text = m.question("Done-check: rang vault show bank/card asks on console 12, and the question names the entry", "gets the secret of bank/card, in clear")
    print("\n".join("  | " + line for line in re.sub(r"(words of this machine: ).*", r"\1<the three words>", text).rstrip().split("\n")))
    out = m.run(r"""for f in /dev/tty12 /dev/vcs12; do (echo a > $f) 2>/dev/null && echo "WROTE $f"; cat $f >/dev/null 2>&1 </dev/null && echo "READ $f"; done; echo "SO-FAR: $(cat /tmp/no.rc 2>/dev/null) $(wc -c < /dev/shm/no.out)" """)
    check("Done-check: a program of the user can neither answer the question nor read it, and has nothing so far", field(out, "SO-FAR") == " 0" and not re.search(r"^(WROTE|READ)", out, re.M), out)
    m.type("d")
    out = m.run("answer no")
    check("Done-check: denied, it exits 3 and prints nothing", m.rc("no", out) == "3" and field(out, "BYTES no") == "0", out)
    m.rested()
    m.run("tmux kill-server; tmux new-session -d -s t -x 100 -y 30 'rang vault show bank/card; echo \"ENDS $?\"; exec sh'")
    m.question("asked again", "gets the secret of bank/card")
    m.yes()
    out = m.run(r"""
pane() { i=0; until tmux capture-pane -p -t t | grep -q "$1" || [ $i -ge 60 ]; do i=$((i + 1)); sleep 1; done; }
pane ENDS; echo "SHOWN: $(tmux capture-pane -p -t t | grep -cxFf $S/s1) $(tmux capture-pane -p -t t | grep -c vault-entry) $(tmux capture-pane -p -t t | grep ENDS)"
tmux kill-server; ask file show --pipe mail/me
""")
    check("Done-check: after the yes the terminal shows the secret, and not the line with the name", field(out, "SHOWN") == "1 0 ENDS 0", out)
    m.question("the entry that is a file", "gets the secret of mail/me")
    m.yes()
    out = m.run(r"""
answer file; echo "SAME: $(cmp $S/file $S/file.out && echo yes)"
cp ~/.passage/store/bank/card.age ~/.passage/store/wifi.age; ask swap show --pipe wifi
""")
    check("a file comes out as it went in, byte for byte", m.rc("file", out) == "0" and field(out, "SAME") == "yes", out)
    text = m.question("an entry copied over another name", "vault-show wifi")
    check("is asked about under its own name", "CAREFUL: IT IS THE SECRET OF bank/card" in text, text)
    m.type("d")
    m.run("answer swap; rm ~/.passage/store/wifi.age")
    m.rested()


def machines(m, passphrase):
    out = m.run(r"""
git init -q --bare ~/remote; git -C ~/.passage/store remote add origin ~/remote; rang vault sync; echo "FIRST: $?"
doas mv $K/secrets/vault.key /root/; doas mv $P/vault.pub /root/
rang vault add z < $S/s3 2>&1 | sed 's/^/NO-KEY: /'
ask import import /mnt/stick/copy
""")
    check("rang vault sync sends the vault to its remote", field(out, "FIRST") == "0" and "NO-KEY: rang vault: this machine has no key" in out, out)
    m.question("a machine without the key: rang vault import asks", "vault-import")
    m.yes()
    m.type_back(passphrase)
    out = m.run(r"""
answer import; echo "SAME-KEY: $(doas cmp $K/secrets/vault.key /root/vault.key && doas cmp $P/vault.pub /root/vault.pub && echo yes)"
doas rm $P/vault.pub; HOME=~/three rang vault init 2>&1 | sed 's/^/HALF: /'; echo "PUBLIC: $(doas cmp $P/vault.pub /root/vault.pub && echo same)"
doas rm $P/vault.pub; doas rc-service os-privd restart >/dev/null 2>&1; i=0; until [ -e $P/vault.pub ] || [ $i -ge 30 ]; do i=$((i + 1)); sleep 1; done
echo "STARTED: $(doas cmp $P/vault.pub /root/vault.pub && echo same)"; rm -rf ~/three; doas rm /root/vault.key /root/vault.pub
mkdir -p ~/two/.passage; git clone -q -b main ~/remote ~/two/.passage/store
HOME=~/two rang vault add --replace bank/card < $S/s2; HOME=~/two rang vault sync; echo "TWO: $?"
rang vault add --replace bank/card < $S/s3; echo "REPLACED: $?"
rang vault sync > /tmp/sync 2>&1; echo "SYNC: $?"; sed 's/^/SAID: /' /tmp/sync
rang vault list | sed 's/^/LIST: /'; echo "OLD: $(git -C ~/.passage/store log --format=%h -- bank/card.age | wc -l)"
echo "OTHER: $(rang vault list | grep '^bank/card\.')"
ask mine show --pipe bank/card
""", 180)
    check("the copy and its passphrase give a machine the key", m.rc("import", out) == "0" and field(out, "SAME-KEY") == "yes", out)
    check("a key without its public half, as a power cut leaves it: init finds it, and so does the daemon at its start", "HALF: the vault is there; the key was" in out and (field(out, "PUBLIC"), field(out, "STARTED")) == ("same", "same"), out)
    other = field(out, "OTHER") or "none"
    check("Done-check: after a second machine changed the same entry, rang vault sync keeps both and says so", (field(out, "TWO"), field(out, "SYNC")) == ("0", "0")
          and f"BOTH ARE KEPT: bank/card is the one of this machine, {other} the other one" in out and re.findall(r"^LIST: (.*)$", out, re.M) == ["bank/card", other, "mail/me"], out)
    m.question("the entry of this machine", "vault-show bank/card")
    m.yes()
    m.run(f"answer mine; ask other show --pipe {other}")
    m.question("the entry of the other machine", f"vault-show {other}")
    m.yes()
    out = m.run(r"""
answer other
echo "BOTH: $(cmp $S/s3 $S/mine.out && cmp $S/s2 $S/other.out && echo yes)"
echo "SUM mine: $(sha256sum < $S/s3 | cut -d' ' -f1)"; echo "SUM other: $(sha256sum < $S/s2 | cut -d' ' -f1)"; echo "SUM file: $(sha256sum < $S/file | cut -d' ' -f1)"
tar -cf /mnt/stick/vault.tar -C ~/.passage/store .; echo "TAR: $?"
""")
    check("both open, each with its own secret", field(out, "BOTH") == "yes" and field(out, "TAR") == "0", out)
    with open(f"{OUT}.sums", "w", encoding="utf-8") as f:
        for name, inside, which in (("bank/card", "bank/card", "mine"), (other, "bank/card", "other"), ("mail/me", "mail/me", "file")):
            f.write(f"{field(out, 'SUM ' + which)} {name} {inside}\n")


def nowhere(m):
    """No secret in clear on the disk, in a log, on an argv; no key in a commit of /etc."""
    m.run("ask same export --same-disk /home/@USER@/copy")
    text = m.question("another copy, on the disk of this machine", "vault-export")
    check("the question says that this copy is lost with the disk", "THE COPY IS LOST WITH THE DISK" in text, text)
    m.yes()
    second = m.written_down()
    m.type("\n")
    m.type_back(second)
    out = m.run(r"""
answer same; rang vault list 2>&1 >/dev/null | sed 's/^/STILL: /'; mv ~/copy /mnt/stick/copy2; rang vault list 2>&1 >/dev/null | sed 's/^/CARRIED: /'
mv $S/find $S/look; sleep 2; echo "WATCHED: $(wc -l < $S/seen) $(sort -u $S/seen | tr '\n' ' ')"
sync; echo "FOUND: $(doas find /etc /var /home /root /tmp /run /mnt -type f -exec grep -lFf $S/look {} + 2>/dev/null | sed "s|$K/||" | tr '\n' ' ')"
echo ab2d-ab2d-ab2d-ab2d-ab2d-ab2d > /tmp/control; echo "GROUPED: $(doas find /var /etc /home /root /tmp /run -type f -exec grep -lE '\b[a-z2-9]{4}(-[a-z2-9]{4}){5}\b' {} + 2>/dev/null | tr '\n' ' ')"
doas grep -h vault /var/log/priv.log | grep -oE '"(verb|argv|decision|event)":("[^"]*"|\[[^]]*\])' | sort | uniq -c | sed 's/^/LOGGED: /'
g() { doas git -C /etc "$@"; }
echo "ETC-CLEAN: [$(g status --porcelain | grep -v " local.d/report.start$")]" # that one is of test/mkinstalled.sh
g add -f "${K#/etc/}/secrets/vault.key"; doas /usr/libexec/os/ao-priv diff 2>&1 | sed 's/^/DIFF: /'
rang apply 2>&1 </dev/null | sed 's/^/APPLY: /'
""", 240)
    check("a copy on this disk is named by every command until it is carried away", "STILL: rang vault: the copy of the key is still on the disk" in out and "CARRIED:" not in out, out)
    seen = (field(out, "WATCHED") or "0").split()
    check("Done-check: no secret and no key was on an argv or in an environment, in any of many looks", int(seen[0]) > 20 and seen[1:] == ["0"], out)
    check("Done-check: no secret is in a log or in a file that is not encrypted; the key is in one file, root's", (field(out, "FOUND") or "").split() == ["secrets/vault.key"], out)
    check("nor is a passphrase, or anything written like one but the one put there to be found", field(out, "GROUPED") == "/tmp/control ", out)
    check("the log has the requests, by name", re.search(r'LOGGED: +\d+ "verb":"vault-show"', out) and '"argv":["bank/card"]' in out, out)
    check("/etc has nothing of it to commit", field(out, "ETC-CLEAN") == "[]", out)
    check("the key added to the /etc repository by force: rang diff names it, and rang apply commits nothing", re.search(r"^DIFF: .*secrets/vault\.key", out, re.M) and re.search(r"^APPLY: .*must not be.*secrets/vault\.key", out, re.M), out)
    out = m.run(r"""
g() { doas git -C /etc "$@"; }
g rm -q --cached "${K#/etc/}/secrets/vault.key"; echo "OBJECTS: $(g log --all --format= --name-only | grep -c vault)"
doas umount /mnt/stick; echo "UMOUNT: $?" """)
    check("no commit of /etc ever had it", field(out, "OBJECTS") == "0" and field(out, "UMOUNT") == "0", out)


def main(q, image):
    m = Machine(q, image)
    try:
        if m.start("the installed disk") and m.login():
            passphrase = init(m)
            use(m)
            machines(m, passphrase)
            nowhere(m)
            m.vm.send("rang power off\n")
            m.ends("the machine is turned off", "guest-shutdown")
    finally:
        m.vm.close()
    print("vault.py: the end", flush=True)
    return 1 if power.fails else 0
