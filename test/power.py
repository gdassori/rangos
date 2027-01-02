"""T03.4 (D03.3, D03.4, D03.7) and T04.4 (D04.6) on an installed disk. Run by test/power.sh in
the QEMU container (test/qemu.py drive /image/<disk> /work/test/power.py).

The disk is started five times, and each start ends in another way:
  1. a machine with no battery, no backlight and no power profiles: the session of the
     login on the first console, the swap in memory, what doas gives a terminal, another
     terminal and a program without one, what `rang power` and `rang brightness` answer
     there; `rang power suspend` puts it to sleep for real (the event comes from QEMU, which
     wakes it again); `rang power reboot`, from the launcher on the first console, ends it;
  2. the same machine with mains power that is off and a battery at 20 % (two ACPI devices,
     made below), and made-up files over /sys for the profiles and the lights, which no
     virtual machine has: the kernel's event brings the profile, the user sets the
     others without a password; then the battery falls to 9 % and to 4 % (F106): cron brings the
     notice and puts the machine to sleep; `rang power off` ends it;
  3. `loginctl poweroff` ends it;
  4. the power key ends it, with nobody logged in on the serial line;
  5. the rows of the launcher on the first console, with the keyboard of the machine: `suspend` puts
     it to sleep and the box is there again afterwards, `power off` ends it.
The user is logged in on the serial line, which is a terminal of its own.
"""
import json
import os
import re
import socket
import struct
import threading
import time

SLOW = float(os.environ.get("CMD_TIMEOUT", "60")) / 60  # the limits below, for a slower machine
QMP = "/tmp/qmp.sock"
SSDT = "/tmp/power.aml"
fails = 0


def check(desc, cond, why=""):
    global fails
    print(("ok   - " if cond else "FAIL - ") + desc, flush=True)
    if not cond:
        fails += 1
        if why:
            print("\n".join("  | " + line for line in str(why).split("\n")), flush=True)
    return bool(cond)


# --- a battery and a mains adapter, as an ACPI table (AML, ACPI 6.5, chapter 20) -----------------

def sized(op, body):
    """<op> PkgLength <body>: the length counts itself."""
    n = len(body) + 2
    assert n < 4096
    return op + bytes([0x40 | n & 15, n >> 4]) + body


def value(v):
    if isinstance(v, str):
        return b"\x0d" + v.encode() + b"\0"
    if isinstance(v, int):
        return b"\x0c" + struct.pack("<I", v)
    return sized(b"\x12", bytes([len(v)]) + b"".join(value(x) for x in v))


def device(name, **names):
    return sized(b"\x5b\x82", name.encode() + b"".join(b"\x08" + k.encode() + value(v) for k, v in names.items()))


def ssdt(percent):
    full = 60000  # mWh
    body = sized(b"\x10", b"\\_SB_"
                 + device("TAC0", _HID="ACPI0003", _PSR=0)
                 # _BIF: unit, design and last full capacity, technology, voltage, two warnings,
                 # two steps, model, serial number, type, maker. _BST: 1 = discharging, rate,
                 # what is left, voltage.
                 + device("TBA0", _HID="PNP0C0A", _STA=0x1F,
                          _BIF=[0, full, full, 1, 12000, 3000, 1000, 100, 100, "TEST", "1", "LION", "TEST"],
                          _BST=[1, 10000, full * percent // 100, 12000]))
    head = b"SSDT" + struct.pack("<IBB6s8sI4sI", 36 + len(body), 2, 0, b"TEST  ", b"TESTPOWR", 1, b"TEST", 1)
    table = head + body
    return table[:9] + bytes([-sum(table) & 255]) + table[10:]


# --- the machine -----------------------------------------------------------------------------------

class Machine:
    def __init__(self, q, disk, extra=()):
        self.q = q
        self.user = os.environ["LOGIN_USER"]
        self.password = q.secret_from("LOGIN_PASS_FILE")
        if os.path.exists(QMP):
            os.unlink(QMP)
        self.vm = q.Vm(disk, rawdisk=True, extra=["-qmp", f"unix:{QMP},server=on,wait=off", *extra])
        self.events = []
        self.new = threading.Condition()
        self.qmp = None

    def monitor(self):
        s = socket.socket(socket.AF_UNIX)
        s.connect(QMP)
        self.qmp = s.makefile("rw")
        threading.Thread(target=self._read, daemon=True).start()
        self.tell("qmp_capabilities")

    def _read(self):
        try:
            for line in self.qmp:
                e = json.loads(line)
                with self.new:
                    self.events.append((e.get("event"), e.get("data", {}).get("reason")) if "event" in e else ("error" in e and "error", str(e)))
                    self.new.notify_all()
        except (OSError, ValueError):
            pass  # the machine is gone

    def tell(self, command, **arguments):
        self.qmp.write(json.dumps({"execute": command, "arguments": arguments}) + "\n")
        self.qmp.flush()

    def type(self, text):
        """On the keyboard of the machine, not on the serial line."""
        for c in text:
            self.tell("send-key", keys=[{"type": "qcode", "data": {" ": "spc", "\n": "ret"}.get(c, c)}])
            time.sleep(0.1 * SLOW)

    def shows(self, pattern, seconds=20):
        """The text of the first console, once <pattern> is in it: (whether it came, the text)."""
        out = self.run(f"""
n=0
while :; do
	text=$(doas sh -c 'tr "\\200-\\377" "?" < /dev/vcs1 | fold -w "$(stty -F /dev/tty1 size | cut -d" " -f2)"')
	printf '%s\\n' "$text" | grep -qE '{pattern}' && echo CAME && break
	[ "$n" -lt {int(seconds * SLOW)} ] || break
	n=$((n + 1)); sleep 1
done
printf '%s\\n' "$text" | sed 's/^/CONSOLE: /'""", seconds + 30)
        return "CAME" in out.split("\n"), out

    def event(self, name, seconds):
        """The first event of that name, or None."""
        def found():
            return next((e for e in self.events if e[0] == name), None)
        with self.new:
            self.new.wait_for(found, seconds * SLOW)
            return found()

    def start(self, name):
        if not check(f"{name}: it asks for the passphrase", self.vm.wait_for(r"[Pp]assphrase.*:", 60 * SLOW)):
            return False
        self.monitor()
        self.vm.send(self.q.secret_from("PASSPHRASE_FILE") + "\n")
        return check(f"{name}: it starts", self.vm.wait_for(r"ROOT-READY", 60 * SLOW) and self.vm.wait_for(r"[Ll]ogin:", 60 * SLOW), self.vm.text()[-3000:])

    def login(self):
        pos = len(self.vm.text())
        self.vm.send(self.user + "\n")
        if self.vm.wait_for(r"assword:", 20 * SLOW, pos):
            self.vm.send(self.password + "\n")
            if self.q.prime(self.vm):
                return True
        return check("the user logs in on the serial line", False, self.vm.text()[-1500:])

    def run(self, script, timeout=60):
        """<script>, by sh in the shell of the user. Its output."""
        out, _ = self.q.run_capture(self.vm, script.replace("@USER@", self.user), timeout=timeout * SLOW, doas_secret=self.password)
        return out if out is not None else "(no answer in time)\n" + self.vm.text()[-3000:]

    def ends(self, desc, reason):
        """The machine goes down, and in that way: `guest-shutdown` or `guest-reset`."""
        e = self.event("SHUTDOWN", 60)
        check(desc, e == ("SHUTDOWN", reason), f"{e}\n{self.vm.text()[-1500:]}")
        text = self.vm.text()
        check("no secret in what this start wrote", not any(s in text for s in (self.password, self.q.secret_from("PASSPHRASE_FILE"))))


def field(out, name):
    m = re.search(rf"^{re.escape(name)}: (.*)$", out, re.M)
    return m[1] if m else None


# ask <words>: `rang <words> --json`, as a program without a terminal runs it.
ASK = r"""
ask() { answer=$(setsid rang "$@" --json </dev/null 2>/tmp/err); echo "ASK $*: $? $answer$(cat /tmp/err)"; }
"""


def answers(out):
    """{words: (status, the object, or the text if it is none)}"""
    found = {}
    for words, rc, text in re.findall(r"^ASK (.*?): (\d+) (.*)$", out, re.M):
        try:
            found[words] = (int(rc), json.loads(text))
        except ValueError:
            found[words] = (int(rc), text)
    return found


def bare(q, disk):
    m = Machine(q, disk)
    try:
        if not m.start("start 1, a machine with no battery and no screen of its own") or not m.login():
            return
        out = m.run(r"""
i=0; until loginctl --no-pager --no-legend list-sessions | grep -q tty1 || [ $i -ge 30 ]; do i=$((i + 1)); sleep 1; done
loginctl --no-pager list-sessions | sed 's/^/SESSIONS: /'
s=$(loginctl --no-pager --no-legend list-sessions | awk '/tty1/ { print $1; exit }')
echo "SESSION: $(loginctl --no-pager show-session "$s" -p Name -p TTY -p Service -p State | sort | tr '\n' ' ')"
# What runs on tty1: device 4:1, the fifth field after the name in /proc/<pid>/stat.
for p in $(for d in /proc/[0-9]*; do sed -n "s|^\([0-9]*\) (.*) [A-Z] [0-9]* [0-9]* [0-9]* 1025 .*|\1|p" $d/stat 2>/dev/null; done); do
	[ -r /proc/$p/environ ] || continue
	tr '\0' '\n' < /proc/$p/environ | grep '^XDG_\(RUNTIME_DIR\|SESSION_ID\)=' | sort | tr '\n' ' ' | sed "s/^/ENV: /"; echo
done | sort -u | head -n 1
echo "ID: $s"
stat -c 'RUNTIME: %n %F %a %U' "/run/user/$(id -u)"
echo "SWAPS: $(awk 'NR > 1 { print $1 }' /proc/swaps | tr '\n' ' ')"
echo "RESUME: $(grep -c resume /proc/cmdline)"
read -r _ kib _ < /proc/meminfo
echo "ZRAM: $(cat /sys/block/zram0/disksize) $((kib / 2048 * 1048576)) $(sed 's/.*\[\(.*\)\].*/\1/' /sys/block/zram0/comp_algorithm)"
echo "SYSCTL: $(cat /proc/sys/vm/swappiness) $(cat /proc/sys/dev/tty/legacy_tiocsti)"
echo "FSTAB-SWAP: $(grep -cw swap /etc/fstab)"
""")
        print("\n".join(re.findall(r"^SESSIONS: .*$", out, re.M)))
        check("Done-check T03.4: loginctl list-sessions shows the session greetd opened, on tty1",
              field(out, "SESSION") == f"Name={m.user} Service=greetd State=active TTY=tty1 ", out)
        check("Done-check T03.4: with XDG_RUNTIME_DIR set in it, a directory of the user, mode 700",
              re.fullmatch(rf"XDG_RUNTIME_DIR=(/run/user/\d+) XDG_SESSION_ID={field(out, 'ID')} ", field(out, "ENV") or "")
              and re.fullmatch(rf"/run/user/\d+ directory 700 {m.user}", field(out, "RUNTIME") or ""), out)
        check("Done-check T04.4: cat /proc/swaps lists only /dev/zram0", field(out, "SWAPS") == "/dev/zram0 ", out)
        check("Done-check T04.4: grep -c resume /proc/cmdline is 0", field(out, "RESUME") == "0", out)
        size = (field(out, "ZRAM") or "0 1 -").split()
        check("the swap is half as large as the memory, with zstd (%s bytes); no swap in /etc/fstab" % size[0],
              size[0] == size[1] and size[2] == "zstd" and field(out, "FSTAB-SWAP") == "0", out)
        check("vm.swappiness is 100, and no program can type into its own terminal (dev.tty.legacy_tiocsti is 0)", field(out, "SYSCTL") == "100 0", out)

        out = m.run(r"""
echo "NO-TTY-N: $(setsid doas -n true </dev/null 2>&1) $(setsid doas -n true </dev/null 2>/dev/null; echo $?)"
echo "NO-TTY: $(setsid doas true </dev/null 2>&1)"
echo TWICE
doas true; echo "FIRST: $?"
doas true; echo "SECOND: $?"
doas true </dev/null; echo "THIRD: $?"
echo "ASKED: until here"
sudo id -u > /tmp/sudo; echo "SUDO: $(cat /tmp/sudo)"
echo "AFTER-NO-TTY: $(setsid doas true </dev/null 2>&1)"
tmux -L doas-test new-session -d 'doas true; echo "RC=$?"; sleep 60'
sleep 3
echo "OTHER-TTY: $(tmux -L doas-test capture-pane -p | grep . | tr '\n' ' ' | sed 's/password:/pass word:/')"
tmux -L doas-test kill-server
for w in 'sh -c id' 'suspend now' 'auto now' '' 'profile ../../etc/passwd'; do
	doas -n /usr/libexec/os/power-priv $w >/dev/null 2>&1; echo "PRIV [$w]: $?"
done
echo "PRIV-USER: $(/usr/libexec/os/power-priv off 2>&1) $(/usr/libexec/os/power-priv off 2>/dev/null; echo $?)"
doas /usr/libexec/os/priv-run -- sh -c 'exit 7' 'two words'; echo "PRIV-RUN: $?"
sleep 1; doas grep -o "priv-run: .*" /var/log/messages
""", 90)
        check("Done-check T03.4: without a terminal `doas -n true` fails", field(out, "NO-TTY-N") == "doas: Authentication required 1", out)
        check("without a terminal and without -n too: nobody can be asked", field(out, "NO-TTY") == "doas: a tty is required", out)
        twice = out[out.find("TWICE"):out.find("ASKED: ")]
        check("Done-check T03.4: on a terminal `doas true` asks for the password once: not the second time, nor with its input elsewhere",
              len(re.findall(q.DOAS_PROMPT, twice)) == 1 and all(field(twice, n) == "0" for n in ("FIRST", "SECOND", "THIRD")), twice)
        check("sudo is doas under the name scripts use", field(out, "SUDO") == "0", out)
        check("that password is no help to a program of the user without a terminal, or on another one (tmux), where it is asked for again",
              field(out, "AFTER-NO-TTY") == "doas: a tty is required" and re.fullmatch(r"doas \([^)]*\) pass word: ?", field(out, "OTHER-TTY") or ""), out)
        check("the root half that needs no password takes its own words and nothing else",
              re.findall(r"^PRIV \[(.*)\]: (\d+)$", out, re.M) == [("sh -c id", "2"), ("suspend now", "2"), ("auto now", "2"), ("", "0"), ("profile ../../etc/passwd", "2")]
              and (field(out, "PRIV-USER") or "").startswith("power-priv: must be run as root") and field(out, "PRIV-USER").endswith(" 3"), out)
        check("priv-run gives the status of the program back, and the log of the system has the program and the status",
              field(out, "PRIV-RUN") == "7" and "priv-run: run: 'sh' '-c' 'exit 7' 'two words'" in out and "priv-run: exit 7: 'sh' '-c' 'exit 7' 'two words'" in out, out)

        out = m.run(ASK + "ask power; ask power profile saver; ask brightness; ask brightness 50%; ask brightness --keyboard; rang power; rang power profile saver; rang brightness")
        a = answers(out)
        for words, (rc, answer) in a.items():
            print(f"  rang {words} --json: {rc} {json.dumps(answer)}")
        power = {"profile": None, "profiles": [], "ac": None, "battery": None, "suspend": True}
        check("rang power --json on this machine: exit 0, no profile, no battery, mains power not known, and it can sleep", a.get("power") == (0, power), out)
        rc, answer = a.get("power profile saver", (None, {}))
        check("Done-check T03.4: rang power profile saver --json exits 0 with the documented fields: not available here, and why",
              rc == 0 and isinstance(answer, dict) and answer.pop("reason", "") and answer == {"action": "profile", "available": False, "done": False, "profile": "saver"}, out)
        rc, answer = a.get("brightness", (None, {}))
        check("Done-check T03.4: rang brightness --json exits 0 with the documented fields: not available here, and why",
              rc == 0 and isinstance(answer, dict) and answer.pop("reason", "") and answer == {"available": False, "device": None, "percent": None}, out)
        check("the same for a change of it, and for the keyboard", all(a.get(w, (1, {}))[0] == 0 and a[w][1]["available"] is False for w in ("brightness 50%", "brightness --keyboard")), out)

        # Asleep: QEMU says so. It is woken from there, as by the key of a real one.
        def wake():
            if m.event("SUSPEND", 40):
                time.sleep(3)
                m.tell("system_wakeup")
        waker = threading.Thread(target=wake, daemon=True)
        waker.start()
        out = m.run(ASK + r"""
slept() { cat /sys/power/suspend_stats/success; }
echo "BEFORE: $(slept)"
ask power suspend
i=0; until [ "$(slept)" -gt 0 ] || [ $i -ge 60 ]; do i=$((i + 1)); sleep 1; done
echo "SLEPT: $(slept)"
""", 120)
        check("Done-check T03.4: rang power suspend --json, by the user, without a terminal and without a password, exits 0 with the documented fields",
              answers(out).get("power suspend") == (0, {"action": "suspend", "available": True, "done": True}), out)
        check("the machine was asleep (QEMU's event), was woken, and the shell goes on",
              m.event("SUSPEND", 1) and m.event("WAKEUP", 1) and field(out, "BEFORE") == "0" and field(out, "SLEPT") == "1", f"{m.events}\n{out}")
        check("the launcher is on the first console", *m.shows("Tab +M-Enter shell"))
        m.type("reboot\n")
        check("`reboot`, typed in the launcher, is the row of the system and not the program: it asks first",
              *m.shows("rang power reboot[?] .y/N"))
        m.type("y")
        m.ends("y: rang power reboot, by the user: the machine restarts", "guest-reset")
    finally:
        m.vm.close()


def low_battery(m):
    """F106: the battery's numbers are files of the test, bound over those of the kernel; cron, the udev
    rule, the notices and the sleep are the system's."""
    out = m.run(r"""
doas sh -s <<'ROOT'
b=$(dirname "$(ls /sys/class/power_supply/*/capacity)")
echo 9 > /run/fake/capacity; echo Discharging > /run/fake/status; echo 0 > /run/fake/online
echo "BEFORE: $(ls /run/os/battery.notice 2>&1)"
mount --bind /run/fake/capacity "$b/capacity" && mount --bind /run/fake/status "$b/status"
n=0; until [ -s /run/os/battery.notice ] || [ $n -ge 100 ]; do n=$((n + 1)); sleep 1; done
echo "AT-9: $(stat -c '%a %U' /run/os/battery.notice) $(cat /run/os/battery.notice)"
ROOT
echo "LOGIN: $(sh -ic '. /etc/profile.d/diskwatch.sh' 2>/dev/null </dev/null)"
""", 130)
    said = "The battery is at 9 %: connect the charger. At 4 % the machine goes to sleep."
    check("F106: a battery at 9 %: cron brings the notice within a minute, and everybody can read it",
          "No such file" in (field(out, "BEFORE") or "") and field(out, "AT-9") == "644 root " + said, out)
    check("F106: a login shell shows it", field(out, "LOGIN") == said, out)
    check("F106: the launcher that is open on the first console shows it", *m.shows("The battery is at 9 %: connect the charger"))

    def wake():
        if m.event("SUSPEND", 150):
            time.sleep(3)
            m.tell("system_wakeup")
    threading.Thread(target=wake, daemon=True).start()
    out = m.run(r"""
doas sh -s <<'ROOT'
slept() { cat /sys/power/suspend_stats/success; }
echo Charging > /run/fake/status; echo 1 > /run/fake/online
udevadm trigger --action=change --subsystem-match=power_supply && udevadm settle
echo "CHARGER: $(ls /run/os/battery.notice 2>&1)"
echo 4 > /run/fake/capacity; /usr/libexec/os/os-battery
echo "CHARGING-AT-4: $(slept) $(ls /run/os/battery.notice 2>&1)"
echo 0 > /run/fake/online; echo Discharging > /run/fake/status
n=0; until [ "$(slept)" -gt 0 ] || [ $n -ge 100 ]; do n=$((n + 1)); sleep 1; done
echo "AT-4: $(slept) $(cat /run/os/battery.notice)"
/usr/libexec/os/os-battery; echo "AWAKE: $? $(cat /run/os/battery.slept)"; sleep 5
echo "STAYS-AWAKE: $(slept)"
echo "LOG: $(grep -c 'os-battery: The battery is at' /var/log/messages)"
ROOT
""", 200)
    gone = lambda name: "No such file" in (field(out, name) or "")
    check("F106: with the charger in, the notice goes at once (the udev rule), and a battery at 4 % that charges is left alone",
          gone("CHARGER") and gone("CHARGING-AT-4") and field(out, "CHARGING-AT-4").startswith("0 "), out)
    check("F106: a battery at 4 %: cron puts the machine to sleep within a minute (QEMU's event), with a notice that says why",
          m.event("SUSPEND", 1) and m.event("WAKEUP", 1)
          and field(out, "AT-4") == "1 The battery is at 4 %: connect the charger. The machine goes to sleep to keep your work, and again at 3 %.", f"{m.events}\n{out}")
    check("F106: woken without a charger it is not put to sleep again at the same percentage",
          field(out, "AWAKE") == "0 4" and field(out, "STAYS-AWAKE") == "1", out)
    check("F106: the log has one line for each of the two, not one every minute", field(out, "LOG") == "2", out)


def laptop(q, disk):
    with open(SSDT, "wb") as f:
        f.write(ssdt(20))
    m = Machine(q, disk, ["-acpitable", f"file={SSDT}"])
    try:
        if not m.start("start 2, a machine on a battery with 20 %") or not m.login():
            return
        out = m.run(ASK + r"""
ask power
doas sh -s <<'ROOT'
echo "SUPPLIES: $(ls /sys/class/power_supply | tr '\n' ' ')"
echo "BEFORE: $(cat /run/os/power.source 2>&1)"
f=/run/fake; mkdir -p $f/acpi $f/light/panel $f/leds/x::kbd_backlight
echo balanced > $f/acpi/platform_profile; echo 'low-power balanced performance' > $f/acpi/platform_profile_choices
echo 600 > $f/light/panel/brightness; echo 1200 > $f/light/panel/max_brightness; echo raw > $f/light/panel/type
echo 0 > $f/leds/x::kbd_backlight/brightness; echo 2 > $f/leds/x::kbd_backlight/max_brightness
mount --bind $f/acpi /sys/firmware/acpi && mount --bind $f/light /sys/class/backlight && mount --bind $f/leds /sys/class/leds
event() { udevadm trigger --action=change --subsystem-match=power_supply && udevadm settle; cat /sys/firmware/acpi/platform_profile; }
# A firmware that refuses for a moment: nothing is written, and the same event later does it.
mount -o remount,bind,ro /sys/firmware/acpi
rang power profile performance --json; echo "REFUSED-RC: $?"
echo "REFUSED: $(event) $(cat /run/os/power.source 2>&1)"
mount -o remount,bind,rw /sys/firmware/acpi
echo "LOW: $(event)"
ROOT
ask power profile performance
ask brightness; ask brightness 25%; ask brightness +10%; ask brightness 0%; ask brightness --keyboard +5%
rang brightness 40%; echo "PANEL: $(cat /sys/class/backlight/panel/brightness)"
doas sh -s <<'ROOT'
event() { udevadm trigger --action=change --subsystem-match=power_supply && udevadm settle; cat /sys/firmware/acpi/platform_profile; }
echo "STAYS: $(event)"
echo 1 > /run/fake/online
for a in /sys/class/power_supply/*/online; do mount --bind /run/fake/online "$a"; done
echo "MAINS: $(event)"
ROOT
ask power profile saver
""", 120)
        a = answers(out)
        for words, (rc, answer) in a.items():
            print(f"  rang {words} --json: {rc} {json.dumps(answer)}")
        check("rang power --json reads the battery and the mains power of the kernel: 20 %, discharging, no mains",
              a.get("power") == (0, {"profile": None, "profiles": [], "ac": False, "battery": {"percent": 20, "status": "discharging"}, "suspend": True}), out)
        check("a firmware that refuses the profile (read-only): exit 1, done is false, the file is named, and nothing is remembered",
              field(out, "REFUSED-RC") == "1" and '{"action":"profile","available":true,"done":false,"profile":"performance"}' in out
              and "the profile was not changed: /sys/firmware/acpi/platform_profile" in out
              and (field(out, "REFUSED") or "").startswith("balanced ") and "No such file" in field(out, "REFUSED"), out)
        check("the kernel's event for a power supply brings the profile (the udev rule), also after that refusal: saver below 30 %", field(out, "LOW") == "low-power", out)
        check("rang power profile performance --json, by the user, without a terminal and without a password, sets it",
              a.get("power profile performance") == (0, {"action": "profile", "available": True, "done": True, "profile": "performance"}), out)
        check("the next event leaves it alone; mains power brings balanced", field(out, "STAYS") == "performance" and field(out, "MAINS") == "balanced", out)
        light = {w: v[1].get("percent") for w, v in a.items() if w.startswith("brightness") and v[0] == 0 and isinstance(v[1], dict)}
        check("rang brightness, by the user, without a password: 50 % shown, 25 % set, 10 % more, and 0 % is the lowest step; the light of the keyboard",
              light == {"brightness": 50, "brightness 25%": 25, "brightness +10%": 35, "brightness 0%": 1, "brightness --keyboard +5%": 50}
              and re.search(r"^40 %$", out, re.M) and field(out, "PANEL") == "480", out)
        low_battery(m)
        m.vm.send("rang power off\n")
        m.ends("rang power off, by the user: the machine is off", "guest-shutdown")
    finally:
        m.vm.close()


def poweroff(q, disk):
    m = Machine(q, disk)
    try:
        if not m.start("start 3") or not m.login():
            return
        pos = len(m.vm.text())
        m.vm.send("doas loginctl poweroff\n")
        if m.vm.wait_for(q.DOAS_PROMPT, 20 * SLOW, pos):
            m.vm.send(m.password + "\n")
        m.ends("Done-check T03.4: loginctl poweroff ends the machine", "guest-shutdown")
    finally:
        m.vm.close()


def key(q, disk):
    m = Machine(q, disk)
    try:
        if m.start("start 4"):
            m.tell("system_powerdown")
            m.ends("the power key, nobody logged in on the serial line: elogind turns the machine off (no acpid is there)", "guest-shutdown")
    finally:
        m.vm.close()


def rows(q, disk):
    m = Machine(q, disk)
    try:
        if not m.start("start 5") or not m.login():
            return
        box = "Tab +M-Enter shell"
        check("start 5: the launcher is on the first console", *m.shows(box, 40))
        m.type("suspend\n")
        check("the row `suspend` of the launcher asks first", *m.shows("rang power suspend[?] .y/N"))
        m.type("y")
        asleep = m.event("SUSPEND", 40)
        time.sleep(3)
        m.tell("system_wakeup")
        check("y: the machine sleeps, and wakes (QEMU's events)", asleep and m.event("WAKEUP", 20), m.events)
        check("awake, the console has what was said, and waits for a key", *m.shows("The machine goes to sleep[.]"))
        m.type(" ")
        check("a key brings the box back", *m.shows(box))
        m.type("power off\n")
        check("the row `power off` asks first", *m.shows("rang power off[?] .y/N"))
        m.type("y")
        m.ends("y: the machine is off", "guest-shutdown")
    finally:
        m.vm.close()


def main(q, image):
    for start in (bare, laptop, poweroff, key, rows):
        start(q, image)
    print("power.py: the end", flush=True)
    return 1 if fails else 0
