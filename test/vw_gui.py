"""T07.7, F162, D07.4: the shipped views in windows of their own on the desktop. Run by test/vw-gui.sh in
the QEMU container (test/qemu.py drive /image/<uki> ...); the machine, which has no GPU, and the
login are those of test/desktop.py.

A picture is looked at in two ways: the colours of the theme at places that follow from D07.4, and
what is written there, as the number of lines with letters in them against what the command of the
view prints at that moment.
"""
import importlib.util
import os
import re
import shutil
import sys
import time

import desktop
from desktop import SLOW, check

spec = importlib.util.spec_from_file_location("check_png", "/work/test/check-png.py")
check_png = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check_png)

VIEWS = ("disk", "processes", "services", "syslog", "wifi")
TEXTS_FIRST = ("processes", "wifi")  # their table is not the first card
# Of views/vw-gui/src/draw.rs, in points; the output has a scale of 1.
TITLE, GAP, HEAD, ROW, COLS, LINE, FOOT, WIDEST = 48, 12, 40, 27, 26, 19, 40, 1100

# What the views show on a machine that has none of it, and a process to end.
# This machine has no radio. The networks are of this list; what is done is written down.
PREPARE = r"""cat > /usr/local/bin/nmcli <<'F'
#!/bin/sh
case "$*" in
"-t -e no -f in-use,signal,security,ssid dev wifi") printf '*:82:WPA2:Blue house 5G\n :77::Guest: ask inside\n :64:WPA2 WPA3:printer-setup\n :40::\033]0;pwn\007$(id); x\n' ;;
"-g WIFI-HW radio" | "radio wifi") echo enabled ;;
*) for a in "$@"; do echo "[$a]"; done > /tmp/nmcli-asked ;;
esac
F
chmod 755 /usr/local/bin/nmcli
cat > /usr/local/bin/victim <<'F'
#!/bin/sh
while :; do sleep 1; done
F
chmod 755 /usr/local/bin/victim
# On this medium the log is in memory; from here on it is the file of an installed system.
# (Not the lines of `su`, one for each thing that this test asks.)
rc-service -q syslog stop
syslogd -O /tmp/all-messages
tail -F /tmp/all-messages 2>/dev/null | while read -r line; do case $line in *' su: '*) ;; *) echo "$line" ;; esac; done >> /var/log/messages &
for m in 'supervise-daemon: started' 'dbus: 14 names on the bus' 'networkmanager: device eth0 is up' 'chronyd: selected source 192.0.2.7' 'elogind: new session 1' 'sway: output Virtual-1' 'os-zram: 1.4 GiB'; do
	logger -t "${m%%: *}" -- "${m#*: }"
done
sleep 1
chmod 644 /var/log/messages"""


def palette(theme):
    with open("/work/cli/data/theme.palette", encoding="utf-8") as f:
        text = f.read().split(f"[{theme}]")[1].split("[")[0]
    return {k: tuple(bytes.fromhex(v)) for k, v in re.findall(r"^(\w+)=#(\w{6})$", text, re.M)}


class Picture:
    """What a window shows, as its pixels."""

    def __init__(self, name, colours):
        self.name = name
        self.w, self.h, self.bpp, self.px = check_png.read_png(f"{desktop.OUT}/{name}.png")
        self.c = colours
        self.card_w = min(self.w - 32, WIDEST)
        self.x0 = (self.w - self.card_w + 1) // 2

    def at(self, x, y):
        i = (y * self.w + x) * self.bpp
        return tuple(self.px[i:i + 3])

    def is_a(self, colour, x, y):
        return self.at(x, y) == self.c[colour]

    def lines(self, top, high, most=99):
        """How many lines have letters, from <top> on, each <high>; up to the first without."""
        ink = self.c["foreground"]
        for n in range(most):
            y0 = top + n * high
            if y0 + high > self.h - FOOT or not any(
                    self.at(x, y) == ink for y in range(y0 + 4, y0 + high - 3) for x in range(self.x0 + 14, self.x0 + self.card_w - 30)):
                return n
        return most

    def selected(self, top):
        """Which row has the ground of the selected one."""
        x = self.x0 + self.card_w - 40
        rows = [n for n in range((self.h - FOOT - top) // ROW) if self.is_a("selected", x, top + n * ROW + ROW // 2)]
        return rows[0] if len(rows) == 1 else None

    def focused(self):
        """The top of the card with the keyboard: its edge goes from one side to the other."""
        right = self.x0 + self.card_w
        for y in range(TITLE, self.h - FOOT):
            if all(self.is_a("accent", x, y) for x in range(self.x0 + 20, right - 20, 20)):
                return y
        return TITLE

    def frame(self, top):
        """The places every view has. The names of those that are not as they should be."""
        middle = self.x0 + self.card_w // 2
        places = {"ground": ("background", 6, 6), "edge of the focused card": ("accent", middle, top),
                  "card": ("card", middle, top + HEAD // 2), "line over the keys": ("hairline", middle, self.h - FOOT)}
        return [f"{what} at {x},{y}: {self.at(x, y)}, not {self.c[colour]}"
                for what, (colour, x, y) in places.items() if not self.is_a(colour, x, y)]


kept = 0


def shown(desc, good, picture, looked):
    """A check of a picture. If it fails, it says where it looked and what was there, and the picture
    keeps a name of its own: the next one has the same."""
    global kept
    why = "no picture"
    if picture and not good:
        kept += 1
        name = f"view-failed-{kept}"
        shutil.copyfile(f"{desktop.OUT}/{picture.name}.png", f"{desktop.OUT}/{name}.png")
        os.chown(f"{desktop.OUT}/{name}.png", int(os.environ.get("HOST_UID", 0)), int(os.environ.get("HOST_GID", 0)))
        why = f"{looked}\nin {name}.png ({picture.w}x{picture.h}), where the card with the keyboard begins at y={picture.focused()}"
    return check(desc, picture and good, why)


def main(q, image):
    d = desktop.Desktop(q, image, extra=["-device", "virtio-tablet-pci"])  # the mouse
    product = desktop.recipe("PRODUCT_ID")
    colours = palette("os-dark")

    def look(name, window):
        """A picture of the inside of a window, where it is now."""
        window = next((w for w in d.windows() if w["id"] == window["id"]), window)
        r, i = window["rect"], window["window_rect"]
        size = d.shot(name, args=f"-g '{r['x'] + i['x']},{r['y'] + i['y']} {i['width']}x{i['height']}'")
        return Picture(name, colours) if size else None

    def settled(name, window, good, seconds=20):
        """Pictures until one is <good>, or the last."""
        end = time.time() + seconds * SLOW
        while True:
            picture = look(name, window)
            if (picture and good(picture)) or time.time() > end:
                return picture
            time.sleep(0.5 * SLOW)

    def start(view):
        d.in_session(f"setsid vw-gui {view} </dev/null >>/tmp/vw-gui.log 2>&1 &")
        return d.window(rf"^{product}\.view\.{view}$")

    def click(window, x, y):
        """The left button of the mouse, at a place of the picture of a window."""
        r, i = window["rect"], window["window_rect"]
        at = {"x": (r["x"] + i["x"] + x, 1280), "y": (r["y"] + i["y"] + y, 800)}  # of the screen
        d.qmp("input-send-event", events=[{"type": "abs", "data": {"axis": k, "value": n * 32767 // of}} for k, (n, of) in at.items()])
        for down in (True, False):
            time.sleep(0.5 * SLOW)
            d.qmp("input-send-event", events=[{"type": "btn", "data": {"down": down, "button": "left"}}])
        d.qmp("input-send-event", events=[{"type": "abs", "data": {"axis": k, "value": 32767}} for k in at])  # away again

    def closed(seconds=20):
        end = time.time() + seconds * SLOW
        while any(".view." in (w.get("app_id") or "") for w in d.windows()):
            if time.time() > end:
                return False
            time.sleep(0.5)
        return True

    def keys(*names):
        for n in names:
            d.key(*n) if isinstance(n, tuple) else d.key(n)

    def count(command):
        out = d.in_session(command + " | wc -l")
        return int(out) if out.isdigit() else -1

    # The rows a view should show: at most what the picture has room for.
    lists = {"disk": "df -P -h | tail -n +2", "services": "rc-status -s", "wifi": "nmcli -t -e no -f in-use,signal,security,ssid dev wifi", "processes": "ps -e -o pid | tail -n +2"}

    def shows(view, picture):
        """What is wrong with the picture of a view that was just opened, or nothing."""
        at = picture.focused() if view in TEXTS_FIRST else TITLE
        wrong = picture.frame(at)
        if view == "syslog":
            n = picture.lines(at + HEAD, LINE)
            return wrong + ([] if n >= 7 else [f"{n} lines of the log"])
        first = at + HEAD + COLS
        want, n = count(lists[view]), picture.lines(first, ROW)
        # The buttons are under the card; it ends 10 points after its last row.
        room = (picture.h - FOOT - GAP - 34 - GAP - 10 - first + 1) // ROW
        if view == "processes":
            wrong += [] if n >= min(room, 5) > 0 else [f"{n} rows"]  # processes come and go
        elif n != min(want, room):
            wrong.append(f"{n} rows, not {min(want, room)}")
        return wrong + ([] if picture.selected(first) == 0 else ["the first row is not the selected one"])

    def rows(desc, picture, first, want, more=True):
        """A check that <want> rows have letters, the first of them where it was when the view opened."""
        n = picture.lines(first, ROW) if picture else 0
        return shown(desc, n == want and more, picture, f"{n} rows with letters from y={first} on, {ROW} each, not {want}; the rest of the check: {bool(more)}")

    def selected(desc, picture, first, want):
        got = picture.selected(first) if picture else None
        return shown(desc, got == want, picture, f"the selected row is {got} of those from y={first} on, {ROW} each, not {want}")

    def dimmed(desc, picture, want, more=True):
        got = asked(picture) if picture else None
        return shown(desc, got == want and more, picture, f"the corner at 6,6 is {picture and picture.at(6, 6)}: dimmed {got}, not {want}; the rest of the check: {bool(more)}")

    def asked(picture):
        """A question is there: what is behind it is dimmed."""
        return not picture.is_a("background", 6, 6)

    def victim():
        return d.root("pgrep -f '^/bin/sh /usr/local/bin/victim' | wc -l") == "1"

    try:
        if not check("the desktop image boots", d.boot(), d.vm.text()[-1500:]):
            return 1
        # F162: the views are in the image, root's, and the account reads with them what this machine
        # has: the log in memory, and no radio.
        out = d.root(f"cd /usr/share/{product}/views && stat -c '%a %U:%G %n' * && sha256sum *")
        with open("/work/out/views.sha256", encoding="utf-8") as f:
            want = [f"644 root:root {v}.view" for v in VIEWS] + f.read().split("\n")[:-1]
        check("F162: the five views are in the image, as they are in the source, and root's", out.split("\n") == want, out)
        out = d.in_session("logger -t f162 'a line in memory'; for v in " + " ".join(VIEWS) + "; do vw run --once $v; echo \"RC $v: $?\"; done")
        check("F162: each of them has its data here, for the account without root", re.findall(r"^RC (\w+): 0$", out, re.M) == list(VIEWS), out)
        check("syslog reads the log that is in memory", "f162: a line in memory" in out, out)
        check("wifi says that there is no card", re.search(r"^text Card\n  missing$", out, re.M), out[-1500:])
        d.root(PREPARE)
        if not check("a login of the account reaches sway", d.login(), d.why()):
            return 1
        d.window(r"\.launcher$")
        d.in_session("rang launcher hide; swaymsg 'input type:keyboard repeat_delay 5000'")  # a slow machine is no held key
        size = d.root("stat -c %s /usr/bin/vw-gui")
        check(f"Done-check: vw-gui is {size} bytes (at most 15 MB)", size.isdigit() and int(size) <= 15_000_000, size)

        # From the launcher, as a user opens a view.
        d.key("meta_l", "spc")
        d.window(r"\.launcher$")
        time.sleep(3 * SLOW)
        d.type("disk")
        time.sleep(2 * SLOW)
        d.key("ret")
        window = d.window(rf"^{product}\.view\.disk$")
        args = d.root(f"tr '\\0' ' ' < /proc/{window['pid']}/cmdline") if window else ""
        if not check(f"Enter on the row of a view opens a window of its own, app_id {product}.view.disk, with no terminal around it",
                     window and args == "/usr/bin/vw-gui disk" and window["name"] == "Disk", f"{args}\n{window}\n{d.why()}"):
            return 1

        for view in VIEWS:
            if view != "disk":
                window = start(view)
            if not check(f"Done-check: the view {view} opens in sway, found by its app_id", window, d.why() + d.root("cat /tmp/vw-gui.log")):
                continue
            picture = settled(f"view-{view}-dark", window, lambda p, v=view: not shows(v, p))
            wrong = shows(view, picture) if picture else ["no picture"]
            shown("Done-check: grim shows it: the colours of the theme at their places, and what its command prints", not wrong, picture, "\n".join(wrong))
            if not picture:
                continue
            first = (picture.focused() if view in TEXTS_FIRST else TITLE) + HEAD + COLS
            if view == "disk":
                d.key("down")
                p = settled("view", window, lambda p: p.selected(first) == 1)
                selected("a key: Down selects the second row", p, first, 1)
                # The one that does more than look: asked as root, with the command, and refused.
                keys("tab", "ret")
                p = settled("view", window, asked)
                dimmed("Unmount asks first: the view is dimmed behind the question", p, True)
                mounts = count("cat /proc/mounts")
                d.key("esc")
                p = settled("view", window, lambda p: not asked(p))
                dimmed("Esc takes the question away, and nothing is unmounted", p, False, count("cat /proc/mounts") == mounts)
            elif view == "services":
                d.type("/dbus")
                want = count("rc-status -s | grep dbus")
                p = settled("view", window, lambda p: p.lines(first, ROW) == want)
                rows(f"a key: / and a word leave the rows with it ({want})", p, first, want, want > 0)
                d.key("esc")
            elif view == "syslog":
                d.key("tab")
                d.type("a note from the window")
                d.key("ret")
                check("keys: a text typed into the form and Enter: the command of the form gets it as one argument",
                      d.until("grep -q 'a note from the window' /var/log/messages"), d.root("tail -n 5 /var/log/messages"))
                d.key("tab")
            elif view == "wifi":
                click(window, 400, first + 3 * ROW + ROW // 2)
                p = settled("view", window, lambda p: p.selected(first) == 3)
                selected("a click selects the row under it", p, first, 3)
                keys("tab", "ret")
                d.until("[ -s /tmp/nmcli-asked ]")
                got = d.root("cat -v /tmp/nmcli-asked")
                check("keys: Connect gets the name of the network as it came, one argument that no shell saw",
                      got == "[dev]\n[wifi]\n[connect]\n[^[]0;pwn^G$(id); x]", got)
                title = d.window(rf"^{product}\.view\.wifi$")["name"]
                check("and that name is only text to the window: its title is that of the view", title == "Wi-Fi", title)
            else:
                # The confirmation, on a process of this test. The filter leaves its row alone.
                kb = d.root(f"grep -E '^(VmRSS|RssAnon|RssShmem)' /proc/{window['pid']}/status | tr -s '\\t ' ' ' | tr '\\n' ' '")
                rss = re.search(r"VmRSS: (\d+)", kb)
                check(f"Done-check: with a table view open it has {int(rss.group(1)) // 1024 if rss else '?'} MB of memory (at most 80): {kb}",
                      rss and int(rss.group(1)) <= 80 * 1024, kb)
                d.in_session("setsid victim >/dev/null 2>&1 &")
                d.until("pgrep -f '^/bin/sh /usr/local/bin/victim'")
                d.key("r")
                d.type("/victim")
                p = settled("view", window, lambda p: p.lines(first, ROW) == 1)
                rows("the filter leaves one row, the process this is about", p, first, 1, victim())
                keys("ret", "tab", "ret")
                p = settled("view-confirm-dark", window, asked)
                dimmed("Terminate asks before it does anything", p, True, victim())
                d.key("n")
                p = settled("view", window, lambda p: not asked(p))
                time.sleep(2 * SLOW)
                dimmed("Done-check: refused with n, nothing runs", p, False, victim())
                d.key("ret")
                settled("view", window, asked)
                d.key("ret")
                settled("view", window, lambda p: not asked(p))
                time.sleep(2 * SLOW)
                check("Done-check: Enter by itself is a no too", victim())
                d.key("ret")
                p = settled("view", window, asked)
                # The button No: left of Yes, in the lower right corner of the box.
                right = (p.w + 664) // 2 - 20 - 92 - 8
                no = [y for y in range(p.h) if p.is_a("selected", right - 85, y) and p.is_a("accent", right - 92, y)]
                r, i = window["rect"], window["window_rect"]
                shown("the button No is where a click goes", no, p, f"no line of the button at x={right - 92} and x={right - 85}")
                if no:
                    click(window, right - 40, no[len(no) // 2])
                p = settled("view", window, lambda p: not asked(p))
                time.sleep(2 * SLOW)
                dimmed("Done-check: a click on No refuses as well", p, False, no and victim())
                d.key("ret")
                settled("view", window, asked)
                d.key("y")
                check("and y runs exactly that command: the process is gone", d.until("! pgrep -f '^/bin/sh /usr/local/bin/victim'"), d.why())
            d.key("q")
            if not check(f"q closes {view}, and its commands end with it", closed(), d.windows()):
                d.root("pkill -x vw-gui")
        left = d.root("pgrep -x vw-gui; pgrep -a -x tail | grep /var/log/messages; echo LOOKED")
        check("no process of a view is left", left == "LOOKED", left)

        # The time from the start of the program to its window, which comes with its first picture.
        # The word of sway for it is read by a program that is there before.
        out = d.in_session(r"""now() { read -r up _ < /proc/uptime; echo "${up%.*}${up#*.}0"; }
for _ in 1 2 3 4 5; do
	swaymsg -t subscribe '["window"]' > /tmp/event & said=$!
	sleep 3
	start=$(now)
	setsid vw-gui processes </dev/null >>/tmp/vw-gui.log 2>&1 & gui=$!
	wait $said
	echo "first $(($(now) - start))"
	sleep 2
	pkill -x vw-gui
	wait $gui
	sleep 2
done""", timeout=120)
        took = sorted(int(n) for n in re.findall(r"^first (\d+)$", out, re.M))
        check(f"Done-check: the first picture is there {took[2] if len(took) == 5 else '?'} ms after the start (median of {took}, on this machine)", len(took) == 5, out)

        # It cannot have a window of its own: a font is missing. The view opens as text.
        d.root("mv /usr/share/fonts/dejavu/DejaVuSans-Bold.ttf /tmp/")
        d.in_session("setsid vw-gui disk </dev/null >>/tmp/vw-gui.log 2>&1 &")
        foot = d.window(r"^foot$")
        running = d.until("pgrep -f '^/usr/bin/vw run -- disk$'")
        check("a vw-gui that cannot start opens the view in a window of foot", foot and running, f"{d.windows()}\n{d.root('cat /tmp/vw-gui.log')}")
        d.root("mv /tmp/DejaVuSans-Bold.ttf /usr/share/fonts/dejavu/")
        d.in_session("swaymsg '[app_id=\"^foot$\"] kill'")
        gone = d.until("! pgrep -x vw >/dev/null", 10)
        check("F65: the window of a terminal is closed: the view in it ends", gone, d.root("top -b -n 1 | head -n 12"))
        d.in_session("tmux -L f65 new-session -d 'vw run processes'; sleep 3")
        there = d.until("pgrep -x vw >/dev/null")
        d.in_session("tmux -L f65 kill-pane")
        gone = d.until("! pgrep -x vw >/dev/null", 10)
        check("F65: and so does one whose pane of tmux is killed", there and gone, d.root("top -b -n 1 | head -n 12"))

        # The account's own view of the same name is the one that opens.
        own = f"/home/{d.user}/.local/share/{product}/views"
        d.in_session(f"mkdir -p {own}; echo 'view \"My disks\"' > {own}/disk.view")
        window = start("disk")
        check("F162: a view of the account wins over the one of the image with its name", window and window["name"] == "My disks", window)
        d.key("q")
        closed()
        d.in_session(f"rm {own}/disk.view")

        # The light theme: what is opened after the change has it.
        said = d.in_session("rang theme os-light && swaymsg reload")
        colours = palette("os-light")
        for view in VIEWS:
            window = start(view)
            if not check(f"{view} opens in the light theme", window, f"{said}\n{d.why()}"):
                continue
            picture = settled(f"view-{view}-light", window, lambda p, v=view: not shows(v, p))
            wrong = shows(view, picture) if picture else ["no picture"]
            shown("with its colours", not wrong, picture, "\n".join(wrong))
            d.key("q")
            closed()
        print("vw_gui.py: the end", flush=True)
        return 1 if desktop.fails else 0
    finally:
        d.vm.close()


if __name__ == "__main__":
    sys.exit("run by test/vw-gui.sh")
