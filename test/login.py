"""T08.1, D08.1: the login on the first console of an installed disk. Run by test/greetd.sh
in the QEMU container (test/qemu.py drive /image/<disk> /work/test/login.py).

Three machines, one after the other, the first of them four times:
  1. the installed disk, its root encrypted: the passphrase is typed on the serial line, and
     then nothing else; the launcher on the first console (T08.15), a shell from it and back,
     `rang session` started from it, a notice above it, a launcher that is killed or fails, a
     logout, the login screen, a wrong and the right password, greetd killed and restarted,
     what the rule answers when one of its conditions does not hold; then started again, with a boot
     image that has a key file in it, of which /etc no longer tells; then twice with the
     console on its screen and two more services, one that fails and one that is slow (F97):
     what the screen shows from the passphrase to the login, and that nothing comes after it;
  2. a disk with the same system on an unencrypted root, copied by machine 1 onto
     $EXTRA_DISK: the login screen at boot, and what somebody could fake there;
  3. the live image without os.test=1 on its kernel command line: no shell on the serial line.

Keys go to the guest's own keyboard and the pictures come from its own screen (QMP). What
runs on the console and what it shows is read over a login on the serial line, where the
user types the password (the shell of that login is not part of what is tested).
Secrets come from files ($PASSPHRASE_FILE, $LOGIN_PASS_FILE) and are never printed; the
output of every machine is searched for them at the end.
"""
import base64
import json
import os
import re
import shutil
import socket
import struct
import tempfile
import time
import zlib

SLOW = float(os.environ.get("CMD_TIMEOUT", "60")) / 60  # the limits below, for a slower machine
QMP = "/tmp/qmp.sock"
OUT = "/work/out/test"
# What the login screen may show: printable ASCII and the six pieces of a plain box, which
# every console font has (D03.7).
GLYPHS = set(range(0x20, 0x7F)) | {0x2500, 0x2502, 0x250C, 0x2510, 0x2514, 0x2518}
BACKGROUND = (0x14, 0x16, 0x1B)  # D08.7

fails = 0


def recipe(name):
    with open("/work/recipe.conf", encoding="utf-8") as f:
        return re.search(rf'^{name}="?([^"\n#]*)"?', f.read(), re.M).group(1).strip()


def check(desc, cond, why=""):
    global fails
    print(("ok   - " if cond else "FAIL - ") + desc, flush=True)
    if not cond:
        fails += 1
        if why:
            print("\n".join("  | " + line for line in str(why).split("\n")), flush=True)
    return bool(cond)


# Shell functions for root in the guest.
HELPERS = r"""
export HOME=/root GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
PRODUCT_ID=@ID@
# on_tty1: "<pid> <user> <command line>" of every process whose terminal is tty1 (4:1).
on_tty1() {
	for d in /proc/[0-9]*; do
		stat=$(cat "$d/stat" 2>/dev/null) || continue
		set -- ${stat##*) }
		[ "${5:-}" = 1025 ] || continue
		echo "${d#/proc/} $(stat -c %U "$d" 2>/dev/null) $(tr '\0' ' ' < "$d/cmdline" 2>/dev/null)"
	done
}
# now: what the first console has: session (tmux), shell (a login bash of the account, with or
# without the launcher behind it), launcher, login (the login screen), or nothing of these.
now() {
	list=$(on_tty1)
	if echo "$list" | grep -q "^[0-9]* @USER@ .*tmux"; then echo session
	elif echo "$list" | grep -q '^[0-9]* greetd tuigreet '; then
		if echo "$list" | grep -q '^[0-9]* @USER@ '; then echo both; else echo login; fi
	elif echo "$list" | grep -q '^[0-9]* @USER@ /bin/bash -l $'; then echo shell
	elif echo "$list" | grep -q '^[0-9]* @USER@ /usr/libexec/os/os-launcher --home '; then echo launcher
	else echo none; fi
}
# await <state> <seconds>: until the console has it, and still has it a second later.
await() {
	n=0
	while [ "$n" -lt "$2" ]; do
		if [ "$(now)" = "$1" ]; then sleep 1; [ "$(now)" != "$1" ] || break; fi
		n=$((n + 1)); sleep 1
	done
	echo "STATE: $(now)"
}
# named <name>: the pids of the processes on tty1 with that name (pgrep -t tty1 -x <name>).
named() { on_tty1 | while read -r p _; do [ "$(cat "/proc/$p/comm" 2>/dev/null)" != "$1" ] || echo "$p"; done; }
# front: the program that has the terminal: the first of its foreground process group.
front() {
	for p in $(on_tty1 | cut -d' ' -f1); do
		group=$(sed 's/.*) //' "/proc/$p/stat" 2>/dev/null | cut -d' ' -f6)
		[ -z "$group" ] || break
	done
	echo "FRONT: $(cat "/proc/$group/comm" 2>/dev/null)"
}
# started: the launcher on tty1: its variables, and the directory of its session.
started() {
	p=$(named os-launcher | head -n 1)
	[ -n "$p" ] || { echo "RUNS: none"; return; }
	dir=$(tr '\0' '\n' < "/proc/$p/environ" | sed -n 's/^XDG_RUNTIME_DIR=//p')
	echo "RUNS: $(readlink "/proc/$p/exe") in $(readlink "/proc/$p/cwd")"
	echo "SET: $(tr '\0' '\n' < "/proc/$p/environ" | grep -c '^MISE_ALL_COMPILE=false$')"
	echo "RUNTIME: [$dir] $(stat -c '%F %a %U' "$dir" 2>&1)"
	mounted=$(dmesg | sed -n 's/^\[ *\([0-9]*\.[0-9][0-9]\)[0-9]*\] EXT4-fs (dm-0): re-mounted .* r\/w.*/\1/p' | head -n 1)
	came=$(sed 's/.*) //' "/proc/$p/stat" | cut -d' ' -f20) # in hundredths of a second
	echo "CAME: $(awk -v m="$mounted" -v c="$came" 'BEGIN { if (m != "") printf "%.2f", c / 100 - m }')"
}
# again: greetd is ended, and init has started it anew.
again() {
	old=$(pidof greetd); kill $old; n=0
	for p in $old; do while [ -d "/proc/$p" ] && [ "$n" -lt 30 ]; do n=$((n + 1)); sleep 1; done; done
	until pidof greetd >/dev/null || [ "$n" -ge 60 ]; do n=$((n + 1)); sleep 1; done
}
screen() { echo "SCREEN: $(stty -F /dev/tty1 size) $(base64 < /dev/vcsu1 | tr -d '\n')"; }
decision() { sed -n '2s/^# /DECISION: /p' /run/os-greetd/greetd.toml; }
"""


class Machine:
    """One booted disk with a login of the user on its serial line."""

    def __init__(self, q, disk, extra_disk=None, net=False, more=()):
        self.q = q
        self.user = os.environ["LOGIN_USER"]
        self.password = q.secret_from("LOGIN_PASS_FILE")
        if os.path.exists(QMP):
            os.unlink(QMP)
        extra = ["-qmp", f"unix:{QMP},server=on,wait=off", *more]
        if extra_disk:
            extra += ["-drive", f"file={extra_disk},format=raw,if=none,id=second", "-device", "virtio-blk-pci,drive=second"]
        self.vm = q.Vm(disk, rawdisk=True, net=net, extra=extra)
        self.qmp = None

    def close(self):
        self.vm.close()

    def login(self):
        """The user on the serial line. The console is not touched."""
        pos = 0
        if not self.vm.wait_for(r"[Ll]ogin:", 60 * SLOW):
            return False
        pos = len(self.vm.text())
        self.vm.send(self.user + "\n")
        if not self.vm.wait_for(r"assword:", 20 * SLOW, pos):
            return False
        self.vm.send(self.password + "\n")
        return self.q.prime(self.vm)

    def root(self, script, timeout=60):
        """<script> as root, after HELPERS; its output."""
        cmd = "doas sh -s <<'@@ROOT@@'\n" + (HELPERS + script).replace("@USER@", self.user).replace("@ID@", recipe("PRODUCT_ID")) + "\n@@ROOT@@"
        out, _ = self.q.run_capture(self.vm, cmd, timeout=timeout * SLOW, doas_secret=self.password)
        if out is None:
            return "(no answer in time)"
        return re.sub(self.q.DOAS_PROMPT + r"\n?", "", out)

    def await_state(self, state, seconds=20, then=""):
        out = self.root(f"await {state} {int(seconds * SLOW)}\ndecision\n{then}", timeout=seconds * 3 + 30)
        return f"STATE: {state}" in out.split("\n"), out

    # --- the keyboard and the screen ---

    def _qmp(self, command, **arguments):
        if self.qmp is None:
            s = socket.socket(socket.AF_UNIX)
            s.connect(QMP)
            self.qmp = s.makefile("rw")
            self.qmp.readline()
            self._qmp("qmp_capabilities")
        self.qmp.write(json.dumps({"execute": command, "arguments": arguments}) + "\n")
        self.qmp.flush()
        while True:
            answer = json.loads(self.qmp.readline())
            if "error" in answer:
                raise RuntimeError(f"QMP {command}: {answer['error'].get('desc')}")
            if "return" in answer:
                return answer["return"]

    def key(self, *names):
        self._qmp("send-key", keys=[{"type": "qcode", "data": n} for n in names], **{"hold-time": 20})
        time.sleep(0.06 * SLOW)

    def type(self, text):
        special = {" ": "spc", "\n": "ret", "-": "minus"}
        for c in text:
            name = special.get(c, c.lower())
            self.key(*(["shift", name] if c.isupper() else [name]))

    def picture(self, name):
        """The screen, as out/test/<name>.png. Returns its commonest colour."""
        ppm = "/tmp/screen.ppm"
        self._qmp("screendump", filename=ppm)
        with open(ppm, "rb") as f:
            data = f.read()
        m = re.match(rb"P6\s+(\d+)\s+(\d+)\s+255\s", data)
        w, h = int(m.group(1)), int(m.group(2))
        rgb = data[m.end():]
        rows = b"".join(b"\0" + rgb[y * w * 3:(y + 1) * w * 3] for y in range(h))

        def chunk(kind, body):
            return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

        path = f"{OUT}/{name}.png"
        with open(path, "wb") as f:
            f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
                    + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))
        give(path)
        count = {}
        for i in range(0, len(rgb) - 2, 3 * 7):
            c = rgb[i:i + 3]
            count[c] = count.get(c, 0) + 1
        return tuple(max(count, key=count.get))


def give(path):
    try:
        os.chown(path, int(os.environ["HOST_UID"]), int(os.environ["HOST_GID"]))
    except (KeyError, OSError):
        pass


def screen_of(out):
    """The lines of the first console and the set of its characters, from a SCREEN: line."""
    m = re.search(r"^SCREEN: (\d+) (\d+) (\S+)$", out, re.M)
    if not m:
        return [], set()
    cols = int(m.group(2))
    raw = base64.b64decode(m.group(3))
    cells = struct.unpack(f"<{len(raw) // 4}I", raw[: len(raw) // 4 * 4])
    text = "".join(chr(c) if c >= 0x20 else " " for c in cells)
    return [text[i:i + cols].rstrip() for i in range(0, len(text), cols)], {c for c in cells if c}


FIELDS = r"^ *agent:\S+ +net:.* bat:\S+ +(disk:full +)?\d\d:\d\d$"  # the last row, under the box


def beside_the_box(lines):
    """What is on the console besides the launcher's box and the status fields."""
    return [x for x in lines if x and not re.match(r"^ *[\u2500-\u257f]", x) and not re.match(FIELDS, x)]


def is_the_box(lines):
    return any(re.match(r"^ *\u2502 > ", x) for x in lines) and bool(re.match(FIELDS, (lines or [""])[-1]))


def leaked(vm, secrets):
    """Whether a secret is in what the machine wrote, plain or in base64."""
    text = vm.text()
    return any(s in text or base64.b64encode(s.encode()).decode().rstrip("=") in text for s in secrets)


# A system on an unencrypted root, on the second disk: the first bytes of this one (its
# partition table and its ESP), a plain ext4 with a copy of the files, and a kernel command
# line that names that filesystem. It keeps the word cryptdm= and every file of /etc.
CLONE = r"""
set -e
echo "RULE-HERE: $(/usr/libexec/os/os-greetd check)"
me=$(cryptsetup status "$PRODUCT_ID-root" | sed -n 's|^ *device: */dev/\(vd[ab]\)2$|\1|p')
case $me in vda) other=vdb ;; vdb) other=vda ;; *) echo "which disk?"; exit 1 ;; esac
start=$(($(cat "/sys/class/block/${me}2/start") / 2048))
[ $((start * 2048)) = "$(cat "/sys/class/block/${me}2/start")" ]
umount /boot/efi 2>/dev/null || true
sync
dd if="/dev/$me" of="/dev/$other" bs=1M count="$start" 2>/dev/null
blockdev --rereadpt "/dev/$other"
i=0; until [ -b "/dev/${other}2" ] || [ "$i" -ge 20 ]; do i=$((i + 1)); sleep 1; done
mkfs.ext4 -q -F -L "$PRODUCT_ID-root" "/dev/${other}2"
mkdir -p /run/clone/from /run/clone/to
mount --bind / /run/clone/from
mount "/dev/${other}2" /run/clone/to
cp -a /run/clone/from/. /run/clone/to/
umount /run/clone/from
new=$(blkid "/dev/${other}2" | sed -n 's/.* UUID="\([^"]*\)".*/\1/p')
[ -n "$new" ]
sed -i "s|^UUID=[^[:space:]]*\([[:space:]]*/[[:space:]]\)|UUID=$new\1|" /run/clone/to/etc/fstab
mount "/dev/${other}1" /run/clone/to/boot/efi
mount --bind /dev /run/clone/to/dev
mount -t proc proc /run/clone/to/proc
mount -t sysfs sysfs /run/clone/to/sys
# The copy of the ESP has the UUID of the first one: boot-image is told which is meant (F178).
cp -p /run/clone/to/etc/fstab /run/clone/fstab
sed -i "s|^UUID=[^[:space:]]*\([[:space:]]*/boot/efi[[:space:]]\)|/dev/${other}1\1|" /run/clone/to/etc/fstab
echo "console=ttyS0 cryptdm=$PRODUCT_ID-root root=UUID=$new rw" > /run/clone/to/etc/kernel/cmdline
chroot /run/clone/to /usr/libexec/os/boot-image --unchecked
cp -p /run/clone/fstab /run/clone/to/etc/fstab
umount /run/clone/to/sys /run/clone/to/proc /run/clone/to/dev /run/clone/to/boot/efi /run/clone/to
sync
echo CLONED
"""

# The image of the next start has a key file in its initramfs; afterwards /etc, and the root, say
# nothing about it. section: the kernel command line in the image.
SECTION = r"""
section() { objcopy -O binary --only-section=.cmdline /boot/efi/Alpine/linux-lts.efi /run/section && tr -d '\000\n' < /run/section; }
"""
KEYED = SECTION + r"""
(umask 077; head -c 32 /dev/urandom > /crypto_keyfile.bin)
cp -p /etc/mkinitfs/mkinitfs.conf /run/mkinitfs.conf; cp -p /etc/kernel/cmdline /run/kernel-cmdline
sed -i 's/^features="/features="cryptkey /' /etc/mkinitfs/mkinitfs.conf
sed -i '/^[^#]/s/$/ os.unlock=ask/' /etc/kernel/cmdline
/usr/libexec/os/boot-image 2>&1; echo "KEYED: $?"
echo "IMAGE: $(section)"
rm /crypto_keyfile.bin
cp -p /run/mkinitfs.conf /etc/mkinitfs/mkinitfs.conf; cp -p /run/kernel-cmdline /etc/kernel/cmdline
echo "BACK: $(git -C /etc diff --name-only | wc -l) $(ls /crypto_keyfile.bin 2>/dev/null)"
sync
"""

# As after a start of the machine: no mark of an earlier login, neither ours nor greetd's.
FRESH = "rm -rf /run/os-greetd /run/greetd*.run; "
START = "again\n"

# The last two services of the runlevel (F97): one that fails, and one that takes its time and
# then says something, as a slow one does. Both stand on the screen long enough to be read.
STUBS = r"""
cat > /etc/init.d/zz-broken <<'STUB'
#!/sbin/openrc-run
depend() { after *; before zz-slow; }
start() { ebegin "Starting zz-broken"; eend 1 "zz-broken says why"; }
STUB
cat > /etc/init.d/zz-slow <<'STUB'
#!/sbin/openrc-run
depend() { after *; }
start() { ebegin "Starting zz-slow"; sleep 3; einfo "zz-slow has taken its time"; sleep 2; eend 0; }
STUB
chmod 755 /etc/init.d/zz-broken /etc/init.d/zz-slow
ln -s /etc/init.d/zz-broken /etc/init.d/zz-slow /etc/runlevels/default/ && echo STUBS
sync
"""


def fallback(m):
    """T08.15: a launcher that is killed, by itself and under a program of its, and one that fails
    at every start: each time the person has a shell and one line that says so. Begins and ends
    with the launcher on the console."""
    ended = r"The launcher ended \(status %s\)\. This is a shell: exit logs out\."

    def killed(what, status, kill, then=()):
        out = m.root(kill + "\nsleep 3; echo \"BASH: $(named bash | wc -l) LAUNCHER: $(named os-launcher | wc -l)\"; front; screen", 40)
        lines = [x for x in screen_of(out)[0] if x]
        # The keys show, and Enter ends a line: the terminal is as a shell needs it.
        m.type("tty\n")
        time.sleep(1 * SLOW)
        after = [x for x in screen_of(m.root("screen"))[0] if x]
        check(what, "BASH: 1 LAUNCHER: 0" in out and "FRONT: bash" in out and len(lines) == 2 and re.fullmatch(ended % status, lines[0])
              and re.fullmatch(r"\S+:~\$", lines[1]) and [re.sub(r"^\S+:~", "", x) for x in after[1:]] == ["$ tty", "/dev/tty1", "$"],
              re.sub(r"SCREEN: .*", "", out) + "\n".join(lines + ["-- then --"] + after))
        m.type("exit\n")
        good, out = m.await_state("login", 20)
        check("and `exit` there logs out: the login screen", good, out)
        for script in then:
            m.root(script)
        m.type("\n")
        time.sleep(1 * SLOW)
        m.type(m.password + "\n")

    killed("Done-check: the launcher killed: within 3 s there is one bash on the console, and one line that says so", 137, "kill -KILL $(named os-launcher)")
    m.await_state("launcher", 20)
    m.type("sleep 600\n")
    out = m.root("sleep 1; front")
    check("a program started from the launcher has the console", "FRONT: sleep" in out, out)
    killed("the launcher killed while a program of its has the console: the shell gets it", 137, "kill -KILL $(named os-launcher)", then=[r"""
pkill -x sleep
printf '#!/bin/sh\necho run >> /tmp/launcher-runs\nexit 3\n' > /usr/local/launcher-stub; chmod 755 /usr/local/launcher-stub
mount --bind /usr/local/launcher-stub /usr/libexec/os/os-launcher"""])
    m.await_state("shell", 20)
    out = m.root("echo \"RUNS: $(wc -l < /tmp/launcher-runs)\"; rm /tmp/launcher-runs")
    check("a launcher that fails at every start is started once in a login, never in a loop", "RUNS: 1" in out, out)
    killed("and gives the shell with the same line", 3, "true", then=["umount /usr/libexec/os/os-launcher; rm /usr/local/launcher-stub"])


def encrypted(q, disk, second):
    m = Machine(q, disk, second)
    try:
        if not check("machine 1, encrypted root: it asks for the passphrase", m.vm.wait_for(r"[Pp]assphrase.*:", 60 * SLOW)):
            return
        m.vm.send(q.secret_from("PASSPHRASE_FILE") + "\n")
        if not check("machine 1: the passphrase is taken, and the system boots", m.vm.wait_for(r"ROOT-READY", 60 * SLOW)):
            return
        if not check("machine 1: the serial line asks for a login (the test logs in there to look at the first console)", m.login()):
            return

        good, out = m.await_state("launcher", 20, "started\nfront\nscreen\necho \"PIDS: $(named os-launcher | wc -l)\"\n"
                                  "echo \"HEAD: $(head -c 4000 /dev/vcs1 | tr -d '\\0' | grep -cF '> ')\"\n"
                                  "echo \"ACCOUNT-SHELL: $(getent passwd @USER@ | cut -d: -f7)\"\ngit -C /etc status --porcelain --untracked-files=all | sed 's/^/ETC: /'\n"
                                  "pgrep tmux | sed 's/^/TMUX: /'\nps -o user,args | grep '[t]uigreet' | sed 's/^/GREETER: /'")
        first = out
        lines, _ = screen_of(out)
        shown = re.sub(r"^SCREEN: .*\n?", "", out, flags=re.M)
        good = good and "RUNS: /usr/libexec/os/os-launcher in /home/" + m.user in out and "TMUX: " not in out and "GREETER: " not in out
        check("Done-check: unlocked by passphrase, the first console shows the launcher, one of them, without a password prompt "
              "(no login screen ran, no tmux)", good and re.search(r"^PIDS: 1$", out, re.M) and "FRONT: os-launcher" in out, shown + "\n".join(lines))
        check("Done-check: the console holds the box's prompt line (`> `) and, on its last row, the status fields",
              is_the_box(lines) and re.search(r"^HEAD: [1-9]", out, re.M), "\n".join(lines))
        check("Done-check: the login shell of the account is what it was: /bin/bash", re.search(r"^ACCOUNT-SHELL: /bin/bash$", out, re.M), shown)
        check("what a login shell is given by /etc/profile.d the launcher has too, for the programs started from it", re.search(r"^SET: 1$", out, re.M), shown)
        check("the session has XDG_RUNTIME_DIR, a directory of the user, mode 700", re.search(rf"^RUNTIME: \[/run/user/\d+\] directory 700 {m.user}$", out, re.M), shown)
        check("every service of the runlevels has started, so there is nothing but the box and the status fields on the screen",
              lines and not beside_the_box(lines), "\n".join(lines))
        check("the reason is recorded: " + (re.search(r"^DECISION: (.*)$", out, re.M) or ["", "none"])[1],
              re.search(rf"^DECISION: {m.user} is logged in: the root \(LUKS2, \S+\) was opened by the boot image, which has no other way than the passphrase$", out, re.M), shown)
        check("/etc has nothing uncommitted after the login but what the test itself put there",
              not [x for x in re.findall(r"^ETC: .. (.*)$", out, re.M) if x not in ("local.d/report.start", "doas.d/20-wheel.conf", "doas.d/")], shown)

        m.key("alt", "ret")
        good, out = m.await_state("shell", 20, "front\nscreen")
        lines, _ = screen_of(out)
        check("Done-check: Alt+Enter gives a shell of the user, in the foreground of the console",
              good and "FRONT: bash" in out and re.fullmatch(r"\S+:~\$", "\n".join(x for x in lines if x)), out + "\n".join(lines))
        # The status of the last command is the shell's own: no reason to hold the screen.
        m.type("ls nothing-here\nexit\n")
        good, out = m.await_state("launcher", 10, "front\nscreen")
        lines, _ = screen_of(out)
        check("Done-check: `exit` there brings the launcher back at once", good and "FRONT: os-launcher" in out and is_the_box(lines) and not beside_the_box(lines),
              out + "\n".join(lines))
        notice = "The disk is 96 % full: 1.0 GiB left."
        # The launcher reads it again after `os-status`, a script: that takes a while on a slow machine.
        # Every five minutes cron starts os-diskwatch, which takes the notice away on a disk with room: it waits.
        shows = "{ tr -d '\\0' < /dev/vcs1 | grep -q 'The disk is'; }"
        out = m.root(f"rc-service crond stop > /dev/null 2>&1; n=0; while pgrep -x os-diskwatch > /dev/null && [ $n -lt 20 ]; do n=$((n + 1)); sleep 1; done; mkdir -p /run/os; echo '{notice}' > /run/os/disk.notice; n=0; until {shows} || [ $n -ge 20 ]; do n=$((n + 1)); sleep 1; done; sleep 1; screen; "
                     f"rm /run/os/disk.notice; n=0; while {shows} && [ $n -lt 20 ]; do n=$((n + 1)); sleep 1; done; sleep 1; echo; screen; rc-service crond start > /dev/null 2>&1", 90)
        there, gone = (screen_of(x)[0] for x in (out.split("\n\n") + [""])[:2])
        check("a notice that the disk is full, written while the launcher is on the screen, stands above its box, and goes when it is taken away",
              [x.strip() for x in beside_the_box(there)] == [notice] and is_the_box(there) and is_the_box(gone) and not beside_the_box(gone), "\n".join(there + gone))

        m.type("rang session\n")
        good, out = m.await_state("session", 20, "screen\nsu @USER@ -s /bin/sh -c 'tmux list-windows -a -F \"WINDOW: #{window_name}\"; tmux list-clients -F \"CLIENT: #{client_tty}\"' 2>&1")
        lines, _ = screen_of(out)
        check("Done-check: `rang session` typed in the launcher starts the tmux layout on the console",
              good or re.search(r"^CLIENT: /dev/tty1$", out, re.M), out)
        print("\n".join("INFO " + x for x in re.findall(r"^(?:WINDOW|CLIENT): .*$", out, re.M)))
        m.key("ctrl", "spc")
        m.key("d")
        good, out = m.await_state("launcher", 10)
        check("detached (Ctrl-Space d), the console is back in the launcher", good, out)

        m.type("log out\n")
        good, out = m.await_state("login", 20, "screen")
        lines, chars = screen_of(out)
        name = recipe("PRODUCT_NAME")
        check("Done-check: a logout shows the login screen (tuigreet)", good and any("Username:" in x for x in lines), out)
        check(f"it shows the product's name ({name}) and the name of the account, and nothing the fonts of the console lack",
              any(name in x for x in lines) and any(re.search(rf"Username: {m.user}\b", x) for x in lines) and chars <= GLYPHS,
              "\n".join(lines) + "\n" + " ".join(f"U+{c:04X}" for c in sorted(chars - GLYPHS)))
        colour = m.picture("login")
        check("its background is that of the product's palette (#%02x%02x%02x)" % BACKGROUND, colour == BACKGROUND, "#%02x%02x%02x" % colour)
        while lines and not lines[-1]:
            lines.pop()
        with open(f"{OUT}/login.txt", "w", encoding="utf-8") as f:
            f.write("\n".join(lines) + "\n")
        give(f"{OUT}/login.txt")
        print("\n".join("    " + x for x in lines))

        m.type("\n")
        time.sleep(1 * SLOW)
        m.type("wrong-password\n")
        time.sleep(4 * SLOW)
        good, out = m.await_state("login", 10, "screen")
        lines, _ = screen_of(out)
        check("a wrong password is refused, and it asks again", good and any("failed" in x.lower() for x in lines), "\n".join(lines))
        m.type(m.password + "\n")
        good, out = m.await_state("launcher", 20, "started")
        check("the password of the account logs in: the launcher, with its XDG_RUNTIME_DIR",
              good and re.search(rf"^RUNTIME: \[/run/user/\d+\] directory 700 {m.user}$", out, re.M), out)
        fallback(m)

        good, out = m.await_state("launcher", 5, "kill -9 $(pidof greetd); sleep 3; await login 20")
        check("greetd killed (a crash): the login screen comes back, nobody is logged in", out.rstrip().endswith("STATE: login"), out)
        out = m.root("again; await login %d; decision" % (20 * SLOW), 90)
        check("greetd ended and started again by init: the login screen, nobody is logged in; it says why",
              "STATE: login" in out and "DECISION: the login screen: the login screen has been started before in this boot" in out, out)

        # The rule, one condition at a time, and the control: with all of them it logs in.
        out = m.root(r"""
rule() { echo "$1: $(/usr/libexec/os/os-greetd check)"; }
line() { printf '%s\n' "$2" > /run/cmdline; mount --bind /run/cmdline /proc/cmdline; rule "$1"; umount /proc/cmdline; }
real=$(cat /proc/cmdline)
rule RULE
for w in cryptkey cryptkey=/dev/sda1:ext4:/key cryptheader=/dev/sda1 cryptdiscards cryptoffset=1 cryptnew=x rd.luks.uuid=x rd.luks.key=/k luks.name=x keyfile=/k rdinit=/x; do
	line "WORD-$w" "$real $w"
done
line OTHER-VOLUME "$(echo "$real" | sed 's/cryptroot=UUID=[^ ]*/cryptroot=UUID=00000000-0000-4000-8000-000000000000/')"
line SECOND-VOLUME "$real cryptroot=UUID=00000000-0000-4000-8000-000000000000"
line OTHER-NAME "$(echo "$real" | sed 's/cryptdm=[^ ]*/cryptdm=x/')"
line NO-CRYPTROOT "root=/dev/mapper/$PRODUCT_ID-root rw"
line NO-CMDLINE ""
bare=$(echo "$real" | sed 's/ *os\.unlock=[^ ]*//')
line SAYS-NOTHING "$bare"
line SAYS-TWICE "$real os.unlock=ask"
line SAYS-OTHER "$bare os.unlock=asks"
line SAYS-AGAIN "$bare os.unlock=ask"
""")
        words = re.findall(r"^WORD-(\S+): (yes|no): (.*)$", out, re.M)
        check("the rule, asked again: yes; and no with any other word about unlocking on the kernel command line: " + " ".join(w for w, _, _ in words),
              re.search(r"^RULE: yes: ", out, re.M) and len(words) == 11 and all(a == "no" and "another word about unlocking" in why for _, a, why in words), out)
        check("no for a cryptroot of another volume, a second cryptroot, another name, no cryptroot, no command line",
              all(re.search(rf"^{t}: no: ", out, re.M) for t in ("OTHER-VOLUME", "SECOND-VOLUME", "OTHER-NAME", "NO-CRYPTROOT", "NO-CMDLINE")), out)
        check("no when the image does not say that the passphrase is its only way (an older image, or one made by hand), says it twice or says "
              "something else; with the word again: yes",
              all(re.search(rf"^{t}: no: the boot image does not say", out, re.M) for t in ("SAYS-NOTHING", "SAYS-TWICE", "SAYS-OTHER"))
              and re.search(r"^SAYS-AGAIN: yes: ", out, re.M), out)
        out = m.root(r"""
rule() { echo "$1: $(/usr/libexec/os/os-greetd check)"; }
disk=$(cryptsetup status "$PRODUCT_ID-root" | sed -n 's/^ *device: *//p')
cryptsetup token add --token-id 7 --key-description os-test "$disk"; echo "TOKEN-ADD=$?"
rule TOKEN
cryptsetup token remove --token-id 7 "$disk"; echo "TOKEN-REMOVE=$?"
rule TOKEN-GONE
t0=$(cut -d' ' -f1 /proc/uptime | tr -d .)
for i in 1 2 3 4 5 6 7 8 9 10; do /usr/libexec/os/os-greetd check >/dev/null; done
echo "TIME: $(($(cut -d' ' -f1 /proc/uptime | tr -d .) - t0))"
""")
        check("a token in the header of the volume: no; taken out again: yes",
              re.search(r"^TOKEN-GONE: yes: ", out, re.M) and "TOKEN-ADD=0" in out and "TOKEN-REMOVE=0" in out and re.search(r"^TOKEN: no: .* has a token", out, re.M), out)
        print("INFO the first shell came %s s after the root was mounted read-write" % (re.search(r"^CAME: (\S+)$", first, re.M) or ["", "?"])[1])
        print("INFO the whole rule takes %s ms (the mean of ten)" % (re.search(r"^TIME: (\d+)$", out, re.M) or ["", "?"])[1])
        out = m.root(FRESH + "sed -i 's/^autologin=.*/autologin=no/' /etc/conf.d/os-greetd\n" + START
                     + "await login %d; decision; sed -i 's/^autologin=.*/autologin=yes/' /etc/conf.d/os-greetd" % (20 * SLOW), 90)
        check("autologin=no in /etc/conf.d/os-greetd, the marks of this boot removed: the login screen", "STATE: login" in out and "it is turned off" in out, out)
        out = m.root(FRESH + START + "await launcher %d; decision" % (20 * SLOW), 90)
        check("control: with yes, and the marks removed, the same start logs the user in (so the refusals above and on machine 2 are the rule's)",
              "STATE: launcher" in out, out)

        # Before the copy: that has an ESP with the same UUID, and /etc/fstab goes by it.
        out = m.root(KEYED, 120)
        check("an image is made with a key file in it and the word os.unlock=ask written by hand into /etc/kernel/cmdline: the word does not "
              "reach the image, and it is said why", re.search(r"^KEYED: 0$", out, re.M) and re.search(r"^IMAGE: .*cryptroot=", out, re.M)
              and not re.search(r"^IMAGE: .*os\.unlock", out, re.M) and "is left out" in out and "another feature: crypto_keyfile.bin" in out, out)
        check("then /etc is put back as it was, without a new image: nothing there tells of the key file any more",
              re.search(r"^BACK: 0 $", out, re.M), out)
        out = m.root(CLONE, 120)
        check("the system is copied to a disk with an unencrypted root", re.search(r"^CLONED$", out, re.M), out)
        check("no secret in what machine 1 wrote", not leaked(m.vm, [m.password, q.secret_from("PASSPHRASE_FILE")]))
    finally:
        m.close()


def keyed(q, disk):
    """Machine 1 started again, with the image that has a key file in it."""
    m = Machine(q, disk)
    try:
        if not check("machine 1 again, with the image that has a key file: it asks for the passphrase", m.vm.wait_for(r"[Pp]assphrase.*:", 60 * SLOW)):
            return
        m.vm.send(q.secret_from("PASSPHRASE_FILE") + "\n")
        if not check("it boots, and the serial line asks for a login", m.vm.wait_for(r"ROOT-READY", 60 * SLOW) and m.login()):
            return
        good, out = m.await_state("login", 20, "echo \"CMDLINE: $(cat /proc/cmdline)\"")
        check("a key file in the image that was started, none in /etc or on the root: the login screen, and it says why",
              good and "os.unlock" not in (re.search(r"^CMDLINE: (.*)$", out, re.M) or ["", "os.unlock"])[1] and re.search(r"^DECISION: the login screen: the boot image does not say that the passphrase is its only way", out, re.M), out)
        out = m.root(SECTION + r"""
# From here on it speaks on its screen, as an install with the defaults does (T02.19).
sed -i '/^[^#]/s/console=ttyS0,115200/loglevel=4/' /etc/kernel/cmdline
/usr/libexec/os/boot-image 2>&1; echo "AGAIN: $?"
section > /run/cmdline
echo "SPEAKS: $(tr ' ' '\n' < /run/cmdline | grep -E '^(console|loglevel)=' | tr '\n' ' ')"
mount --bind /run/cmdline /proc/cmdline; echo "RULE: $(/usr/libexec/os/os-greetd check)"; umount /proc/cmdline
""" + STUBS, 120)
        check("an image made again without the key file has the word: with its kernel command line the answer is yes",
              re.search(r"^AGAIN: 0$", out, re.M) and re.search(r"^RULE: yes: ", out, re.M), out)
        check("that image speaks on the screen and not on the serial line, for the starts that are looked at", re.search(r"^SPEAKS: console=tty0 loglevel=4 $", out, re.M), out)
        check("two services are added at the end of the runlevel, one that fails and one that is slow", re.search(r"^STUBS$", out, re.M), out)
        check("no secret in what this start wrote", not leaked(m.vm, [m.password, q.secret_from("PASSPHRASE_FILE")]))
    finally:
        m.close()


def on_screen(q, disk, what, words, end, wrong):
    """F97: machine 1 as a person at its screen sees it, by the picture alone. words: added to
    its kernel command line; end: the pattern of the login on it; wrong: the numbers of the rows
    that are not as they should be, from the rows.

    The passphrase is typed on this screen. What the serial line says and the pictures are held
    in memory only, and from the first key of it on a failure is told by the step it came at and
    by numbers: no row of the screen, no word of an error (test/login-screen-test.py)."""
    os.environ.setdefault("FILM_SLOW", str(max(1.0, SLOW)))
    import film_record as film

    passphrase = q.secret_from("PASSPHRASE_FILE")
    for _ in range(film.TAKES):
        place = tempfile.mkdtemp(prefix="screen", dir="/dev/shm")
        vm = camera = op = None
        step = "the start of the machine"
        try:
            vm = q.Vm(disk, rawdisk=True, screen=f"{place}/qmp", more_cmdline=words, serial_log=False)
            qmp = film.Qmp(f"{place}/qmp")
            camera = film.Camera(qmp, "/dev/null", f"{place}/shot.ppm")
            camera.start()
            op = film.Operator(vm, qmp, camera)
            step = "the passphrase"
            film.unlock(op, passphrase)
            for step, pattern in (("the service that fails", r"zz-broken failed to start"), ("the slow service", r"zz-slow has taken its time"),
                                  ("the login", end)):
                op.wait(step, pattern, timeout=60 * SLOW)
            time.sleep(1 * SLOW)
            step = "the look at the screen"
            first = film.rows(op)
            time.sleep(5)
            last = film.rows(op)
            check(f"{what}: what the services say, and that one failed, can be read up to the login; the login comes after the last of them",
                  not wrong(last), f"{len(last)} rows; not as they should be: rows {wrong(last)}")
            # The login screen has a clock; the launcher has one too, in its status fields, which
            # change when a service says something new.
            then, now = ([re.sub(r"\d", "0", x) for x in rows if " bat:" not in x] for rows in (first, last))
            other = [n for n in range(max(len(then), len(now))) if then[n:n + 1] != now[n:n + 1]]
            check(f"{what}: nothing is written there afterwards", not other, f"{len(then)} rows, 5 s later {len(now)}; not the same: rows {other}")
            check(f"{what}: no secret on the serial line", not leaked(vm, [passphrase]))
            return
        except film.Disturbed as e:
            print(f"INFO {what}: a message came at the question for the passphrase; started again ({e.numbers})", flush=True)
        except Exception as e:
            check(f"{what}: the machine comes to the login", False, f"it stopped at: {step} ({type(e).__name__})")
            # "" once the passphrase has been typed.
            text = op.screen_text() if op else ""
            print("\n".join("  | " + x for x in text.split("\n") if x.strip()), flush=True)
            return
        finally:
            if camera:
                camera.stop()
            if vm:
                vm.close()
            shutil.rmtree(place, ignore_errors=True)
    check(f"{what}: the passphrase could be typed", False)


# The launcher (T08.15) under what a login has to be told, as the reader of the pictures sees it: a
# line of the box is `-` and `|` to it, a corner may be a comma. In the box are the entries used
# most, or a hint.
EDGE, SIDES = r" *\S?-{74}\S?", r" *\| {74}\|"
ABOVE = [r" *Did not start: zz-broken \(see /var/log/messages\)", EDGE, r" *\| > +\|", EDGE, SIDES]
ENTRY = r" *\| .*\b(program|app|view|system|install|shell|directory)\b.* \|| *\| +Type the name of a program\. +\|"
BELOW = [SIDES, EDGE, r" *\| (Enter  .*)? +Tab  M-Enter shell \|", EDGE, r" *agent:\S+ +net:.* bat:\S+ +\d\d:\d\d"]


def wrong_logged_in(rows):
    want = ABOVE + [ENTRY] * max(1, len(rows) - len(ABOVE + BELOW)) + BELOW
    return [n for n in range(len(want)) if n >= len(rows) or not re.fullmatch(want[n], rows[n])]


def wrong_login_screen(rows):
    return [n for n, x in enumerate(rows) if re.search(r"zz-|^ \* |\[ (ok|!!) \]", x)]


def on_screens(q, disk):
    on_screen(q, disk, "the console on the screen, logged in", "", r"Tab +M-Enter shell", wrong_logged_in)
    # A word about a key file, which the boot image does not know: the login screen.
    on_screen(q, disk, "the console on the screen, the login screen", "keyfile=/none", rf"Username: +{os.environ['LOGIN_USER']}\b", wrong_login_screen)


def unencrypted(q, disk):
    m = Machine(q, disk)
    try:
        booted = m.vm.wait_for(r"ROOT-READY|[Pp]assphrase.*:", 60 * SLOW)
        if not check("machine 2, unencrypted root: it boots without asking for a passphrase", booted and booted.group(0) == "ROOT-READY"):
            return
        if not check("machine 2: the serial line asks for a login", m.login()):
            return
        good, out = m.await_state("login", 20, "echo \"ROOT-ON: $(awk '$2 == \"/\" { print $1, $3 }' /proc/mounts | tail -n 1)\"\npgrep -u @USER@ -t tty1 bash | sed 's/^/BASH: /'\nscreen")
        lines, _ = screen_of(out)
        check("Done-check: with the root unencrypted the login screen shows at boot, and nobody is logged in on the console",
              good and re.search(r"^ROOT-ON: /dev/(vda2|root) ext4$", out, re.M) and any("Username:" in x for x in lines), re.sub(r"SCREEN: .*", "", out))
        check("it says why: the root is not encrypted", re.search(r"^DECISION: the login screen: the root is not encrypted", out, re.M), out)

        # Everything a disk or a running system can carry without its root being encrypted: a
        # real LUKS2 volume, open, under the name the root of an installed system has, its
        # UUID on the kernel command line, a crypttab, no mark of an earlier login.
        out = m.root(r"""
set -e
dd if=/dev/zero of=/run/volume bs=1M count=32 2>/dev/null
head -c 32 /dev/urandom > /run/volume.key
cryptsetup luksFormat -q --type luks2 --pbkdf pbkdf2 --pbkdf-force-iterations 1000 /run/volume /run/volume.key
cryptsetup luksOpen --key-file /run/volume.key /run/volume "$PRODUCT_ID-root"
echo "FAKE: $(cryptsetup status "$PRODUCT_ID-root" | sed -n 's/^ *type: *//p') $(ls /dev/mapper | tr '\n' ' ')"
uuid=$(cryptsetup luksUUID /run/volume)
echo "$PRODUCT_ID-root UUID=$uuid none luks" > /etc/crypttab
echo "console=ttyS0 cryptroot=UUID=$uuid cryptdm=$PRODUCT_ID-root root=/dev/mapper/$PRODUCT_ID-root rw os.unlock=ask" > /run/cmdline
mount --bind /run/cmdline /proc/cmdline
set +e
echo "RULE: $(/usr/libexec/os/os-greetd check)"
""" + FRESH + START + "await login %d; decision; echo \"CMDLINE: $(cat /proc/cmdline)\"" % (20 * SLOW), 120)
        check("faked on the unencrypted system (an open LUKS2 volume with the name of an installed root, its UUID as cryptroot= and the word "
              "of an image on the kernel command line, a crypttab, the marks of this boot removed): still the login screen",
              re.search(r"^FAKE: LUKS2 .*-root", out, re.M) and re.search(r"^CMDLINE: .*cryptroot=UUID=\S+", out, re.M)
              and re.search(r"^RULE: no: the root is not encrypted", out, re.M) and "STATE: login" in out, out)
        check("no secret in what machine 2 wrote", not leaked(m.vm, [m.password]))
    finally:
        m.close()


def live(q):
    if not check("the kernel command line of the live image has os.test=1 in the tests", "os.test=1" in q.CMDLINE.split()):
        return
    q.CMDLINE = " ".join(w for w in q.CMDLINE.split() if w != "os.test=1")
    vm = q.Vm("", direct=True)
    try:
        asked = vm.wait_for(r"[Ll]ogin:", 60 * SLOW)
        check("machine 3, the live image without os.test=1: the serial line asks for a login", asked)
        # What test/run.sh does first, and up to ten times before it gives up (prime in
        # test/qemu.py): a command whose answer only a shell can give.
        answered = bool(q.sync(vm, "SYNC"))
        tail = vm.text()[asked.end() if asked else 0:]
        check("Done-check: without os.test=1 nobody is logged in on ttyS0: the command test/run.sh types gets no answer from a shell",
              asked and not answered and not re.search(r"^\S*[#$] ", tail, re.M), tail)
    finally:
        vm.close()


def main(q, image):
    encrypted(q, image, "/image/extra-disk.img")
    keyed(q, image)
    on_screens(q, image)
    unencrypted(q, "/image/extra-disk.img")
    live(q)
    print("login.py: the end", flush=True)
    return 1 if fails else 0
