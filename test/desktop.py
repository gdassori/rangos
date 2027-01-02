"""T08.3, D08.3: the desktop image boots to sway. Run by test/desktop.sh in the QEMU container
(test/qemu.py drive /image/<uki> /work/test/desktop.py).

The machine has no screen outside (-display none) and a virtio-gpu card. The session is the
one of the product, started the way a login starts it: greetd, on a console of its own, opens a
session of the account (PAM, elogind) and runs session-sway in it. Only the choice to do so at
once is the test's: this medium has no login of its own (D08.1). Keys are those of the
machine's keyboard, through QEMU's monitor.
"""
import json
import os
import re
import sys
import time

import film_record

SLOW = float(os.environ.get("CMD_TIMEOUT", "60")) / 60  # the limits below, for a slower machine
QMP = "/tmp/qmp.sock"
OUT = "/work/out/test"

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
            print("\n".join("  | " + line for line in str(why).split("\n")[-40:]), flush=True)
    return bool(cond)


class Desktop:
    """The desktop image, booted, with a shell of root on its serial line."""

    def __init__(self, q, image, extra=()):
        self.q, self.user = q, recipe("DEFAULT_USER")
        self.vm = q.Vm(image, gpu=True, extra=["-vga", "none", "-qmp", f"unix:{QMP},server=on,wait=off", *extra])
        self.qmp = None
        self.log = f"/home/{self.user}/.local/state/{recipe('PRODUCT_ID')}/sway.log"

    def boot(self):
        if not self.vm.wait_for(r"(?m)^OS-READY", self.q.BOOT_TIMEOUT) or not self.q.prime(self.vm):
            return False
        self.qmp = film_record.Qmp(QMP)
        return True

    def root(self, script, timeout=60):
        out, _ = self.q.run_capture(self.vm, script, timeout=timeout * SLOW)
        return "(no answer in time)" if out is None else out.strip()

    def in_session(self, script, timeout=60):
        """<script> as the account, with what a program of the session has in its environment."""
        return self.root(f"""cat > /tmp/in-session <<'@@SCRIPT@@'
export HOME=/home/{self.user} XDG_RUNTIME_DIR=/run/user/$(id -u) XDG_CURRENT_DESKTOP=sway XDG_SESSION_TYPE=wayland
sockets() {{ export SWAYSOCK=$(ls -t $XDG_RUNTIME_DIR/sway-ipc.*.sock 2>/dev/null | head -n 1) WAYLAND_DISPLAY=$(cd $XDG_RUNTIME_DIR 2>/dev/null && ls wayland-? 2>/dev/null); }}
sockets
cd
{script}
@@SCRIPT@@
su {self.user} -s /bin/sh -c 'sh /tmp/in-session' 2>&1""", timeout)

    def login(self):
        """A login to the desktop on console 7. True when sway answers."""
        # On this medium the home of the account is a directory of root's; an installer makes one.
        self.root(f"""install -d -o {self.user} -g {self.user} -m 700 /home/{self.user}
cat > /tmp/greetd.toml <<'TOML'
[terminal]
vt = 7
[default_session]
command = "/bin/cat"
user = "greetd"
[initial_session]
command = "/usr/libexec/os/session-sway"
user = "{self.user}"
TOML
rm -f /run/greetd.run # with it, greetd says that the first login of this boot is over
greetd --config /tmp/greetd.toml > /tmp/greetd.log 2>&1 &""")
        return self.until("swaymsg -t get_version >/dev/null 2>&1", 40)

    def until(self, condition, seconds=20):
        """Waits until <condition>, shell in the session, holds."""
        out = self.in_session(f"i=0; until sockets; {condition}; do i=$((i + 1)); [ $i -lt {int(seconds * SLOW)} ] || exit 0; sleep 1; done; echo HOLDS",
                              timeout=2 * seconds + 30)
        return "HOLDS" in out.split("\n")

    def windows(self):
        """The windows of sway: [{app_id, pid, floating, rect, visible, ...}]."""
        todo = []
        for _ in range(5):  # swaymsg gives up after three seconds, which a slow machine needs at times
            try:
                todo = [(json.loads(self.in_session("swaymsg -r -t get_tree")), False)]
                break
            except ValueError:
                time.sleep(1)
        found = []
        while todo:
            node, floating = todo.pop()
            todo += [(n, floating) for n in node.get("nodes", [])] + [(n, True) for n in node.get("floating_nodes", [])]
            if node.get("pid"):
                found.append({**node, "is_floating": floating})
        return found

    def window(self, app_id, seconds=20):
        """The first window with that app_id, once it is there; or None."""
        end = time.time() + seconds * SLOW
        while True:
            found = [w for w in self.windows() if re.search(app_id, w.get("app_id") or "")]
            if found or time.time() > end:
                return found[0] if found else None
            time.sleep(0.5)

    def launcher(self, shown=True, seconds=20):
        """Waits until the launcher is on the screen, or is hidden. It is no window of sway's: it
        says so itself."""
        return self.until("rang launcher shown" if shown else "rang launcher shown 2>&1 | grep -q 'it is hidden'", seconds)

    def key(self, *names):
        """One key, with the keys held down before it: key("meta_l", "ret")."""
        self.qmp("send-key", keys=[{"type": "qcode", "data": n} for n in names], **{"hold-time": 40})
        time.sleep(0.12 * SLOW)

    def type(self, text):
        for c in text:
            shift = ["shift"] if c in film_record.SHIFTED else []
            c = film_record.SHIFTED.get(c, c)
            self.key(*shift, film_record.NAMED.get(c, c))

    def shot(self, name, where="/tmp/s.png", args=""):
        """What grim draws, as out/test/<name>.png. Returns its size in bytes, or None."""
        said = self.in_session(f"rm -f {where}; grim {args} {where}")
        size = self.q.pull_file(self.vm, where, f"{OUT}/{name}.png")
        if size:
            os.chown(f"{OUT}/{name}.png", int(os.environ.get("HOST_UID", 0)), int(os.environ.get("HOST_GID", 0)))
        elif said:
            print(said)
        return size

    def why(self):
        return self.root(f"cat /tmp/greetd.log; tail -n 30 {self.log}; ps -o pid,user,args | tail -n 25")


def main(q, image):
    d = Desktop(q, image)
    try:
        if not check("the desktop image boots", d.boot(), d.vm.text()[-1500:]):
            return 1
        card = d.root("cat /sys/class/drm/card*/device/uevent")
        check("its one graphics card is a virtio-gpu, with its nodes in /dev",
              card.count("DRIVER=") == 1 and "DRIVER=virtio" in card and not q.gpu_fault(d.vm), f"{card}\n{q.gpu_fault(d.vm)}")
        if not check("Done-check: a login of the account reaches sway (greetd, session-sway)", d.login(), d.why()):
            return 1

        out = d.in_session("swaymsg -r -t get_version")
        version = re.search(r'"human_readable": "([^"]+)"', out)
        check(f"Done-check: swaymsg -t get_version works: sway {version.group(1) if version else '?'}", version, out)
        out = d.in_session("swaymsg -p -t get_outputs | head -n 3")
        check("sway draws on the card, not on a headless output: Virtual-1", "Output Virtual-1 " in out, out + "\n" + d.why())
        # The launcher is there when the session starts (test/launcher-desktop.sh).
        check("the launcher is there when the session starts", d.launcher(), d.why())
        d.in_session("rang launcher hide")
        # The wallpaper comes a moment after sway: one colour is a picture of a few kilobytes.
        check("the wallpaper is drawn", d.until("grim /tmp/s.png && [ $(wc -c < /tmp/s.png) -gt 20000 ]"), d.why())
        d.shot("desktop-empty")

        d.key("meta_l", "ret")
        foot = d.window(r"^foot$")
        check("Done-check: a foot window opens, with its key (Mod+Return)", foot and foot["visible"], d.windows() or d.why())
        time.sleep(2 * SLOW)
        n = d.shot("desktop")
        check(f"Done-check: grim /tmp/s.png writes a PNG that is not empty ({n} bytes)", n)
        # A cache that does not have the time of its font directory is made again, in the home (F132).
        out = d.in_session("fc-list | wc -l; find ~ -name '*.cache-*'; echo LOOKED")
        check("foot takes the font caches of the image: none is made in the home", re.fullmatch(r"[1-9]\d*\s+LOOKED", out), out)
        out = d.in_session("dbus-send --bus=unix:path=$XDG_RUNTIME_DIR/bus --print-reply --dest=org.freedesktop.DBus / "
                           "org.freedesktop.DBus.GetId && echo ANSWERS")
        check("the bus of the session answers at its fixed address", "ANSWERS" in out, out)
        log = d.root(f"cat {d.log}")
        check("sway has no error about its configuration", "Error on line" not in log, log)

        # The directory of the login outlives it, as with the boxes (D05.3): the next login is below.
        d.root(f"loginctl enable-linger {d.user}")
        before = d.root("cat /dev/vcs7 | tr -s ' \\0' ' '")
        d.in_session("swaymsg exit")
        gone = d.root("i=0; while pgrep -x sway >/dev/null || pgrep -f 'dbus-daemon --session' >/dev/null; do i=$((i + 1)); "
                      f"[ $i -lt {int(20 * SLOW)} ] || break; sleep 1; done; pgrep -l -x sway; pgrep -a -f 'dbus-daemon --session'; echo LOOKED")
        check("swaymsg exit ends the session, and its bus with it", gone == "LOOKED", gone)
        out = d.root("cat /dev/vcs7 | tr -s ' \\0' ' '")
        check("sway leaves no line of its log on the console", not out.strip(), f"before: [{before}]\nafter: [{out}]")

        # Another configuration directory, which only the login shell knows: rang theme, sway,
        # foot and swaynag have to mean the same one. Nothing is left in ~/.config.
        settings = f"/home/{d.user}/my settings"
        theme = f"{settings}/{recipe('PRODUCT_ID')}/theme"
        out = d.in_session(f"rm -rf ~/.config; echo \"export XDG_CONFIG_HOME='{settings}'\" > ~/.profile; . ~/.profile; "
                           "rang theme os-light && rang ui scale 1.25; ls $XDG_RUNTIME_DIR/bus")
        d.root("pkill -x greetd; i=0; while pgrep -x greetd >/dev/null && [ $i -lt 20 ]; do i=$((i + 1)); sleep 1; done")
        check("a second login reaches sway", d.login(), f"{out}\n{d.why()}")
        check("sway takes its settings from the directory that the login shell sets",
              d.until("swaymsg -r -t get_outputs | tr -d ' ' | grep -q '\"scale\":1.25'"), d.in_session("swaymsg -r -t get_outputs | grep scale") + d.why())
        d.key("meta_l", "ret")
        foot = d.window(r"^foot$")
        time.sleep(2 * SLOW)
        at = foot["rect"] if foot else {"x": 0, "y": 0}
        out = d.in_session(f"grim -s 1 -t ppm -g '{at['x'] + 5},{at['y'] + 5} 1x1' - | tail -c 3 | od -An -tx1")
        check("foot has the colours from there: the light ground", foot and out.split("\n")[-1].split() == ["f6", "f7", "f9"], f"{foot}\n{out}\n{d.why()}")
        # How wide a column of it is, test/desktop_check.rs looks at (F133).
        size = d.root(f"stty size < /proc/$(pgrep -P {foot['pid']} | head -n 1)/fd/0") if foot else ""
        print(f"OBSERVED foot: {size} in {foot['rect']['width'] if foot else 0}", flush=True)
        d.key("meta_l", "shift", "e")
        d.until("pgrep -x swaynag >/dev/null")
        out = d.root("tr '\\0' '\\n' < /proc/$(pgrep -x swaynag)/cmdline")
        check("and swaynag gets its file there", f"-c\n{theme}/swaynag.conf\n" in out and d.in_session(f"test -s '{theme}/swaynag.conf' && echo THERE") == "THERE", out)
        out = d.in_session("ls -A ~/.config 2>&1")
        check("nothing of it is in ~/.config", recipe("PRODUCT_ID") not in out, out)
        print("desktop.py: the end", flush=True)
        return 1 if fails else 0
    finally:
        d.vm.close()


if __name__ == "__main__":
    sys.exit("run by test/desktop.sh")
