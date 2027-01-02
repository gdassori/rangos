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
# Of views/vw-gui/src/place.rs, in points; the output has a scale of 1. HEAD: all that is over the
# names of the columns; BAR: the buttons of a tile and what is under them.
GAP, HEAD, ROW, COLS, LINE, FOOT, BAR = 8, 50, 28, 24, 20, 34, 46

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

    def at(self, x, y):
        i = (y * self.w + x) * self.bpp
        return tuple(self.px[i:i + 3])

    def is_a(self, colour, x, y):
        return self.at(x, y) == self.c[colour]

    def focused(self):
        """Where the tile with the keyboard is: x, y, width. Its edge has the colour of the accent."""
        for y in range(self.h - FOOT - HEAD):
            on = [x for x in range(0, self.w, 4) if self.is_a("accent", x, y + 1)]
            if len(on) > 40:
                left = next((x for x in range(max(on[0] - 30, 0), self.w) if self.is_a("accent", x, y + HEAD)), on[0])
                right = next((x for x in range(min(on[-1] + 30, self.w - 1), 0, -1) if self.is_a("accent", x, y + HEAD)), on[-1])
                return left, y, right + 1 - left
        return 0, 0, self.w

    def lines(self, tile, top, high, most=99):
        """How many lines of a tile have letters, from <top> on, each <high>; up to the first without."""
        ink, (x, _, w) = self.c["foreground"], tile
        for n in range(most):
            y0 = top + n * high
            if y0 + high > self.h - FOOT or not any(
                    self.at(i, y) == ink for y in range(y0 + 4, y0 + high - 3) for i in range(x + 40, x + w - 20)):
                return n
        return most

    def room(self, tile, top):
        """How many rows there is room for from <top> on, over the buttons at the end of the tile."""
        return max((self.h - FOOT - GAP - BAR - top + 1) // ROW, 0)

    def selected(self, tile, top):
        """Which row has the ground of the selected one."""
        x = tile[0] + tile[2] - 16
        rows = [n for n in range(self.room(tile, top)) if self.is_a("selected", x, top + n * ROW + ROW // 2)]
        return rows[0] if len(rows) == 1 else None

    def frame(self, tile):
        """The places every view has. The names of those that are not as they should be."""
        x, y, w = tile
        places = {"edge of the tile with the keyboard": ("accent", x + w // 2, y + 1),
                  "its surface": ("card", x + w // 2, y + 7), "line of the keys": ("card", 30, self.h - FOOT + 4)}
        return [f"{what} at {px},{py}: {self.at(px, py)}, not {self.c[colour]}"
                for what, (colour, px, py) in places.items() if not self.is_a(colour, px, py)]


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
        why = f"{looked}\nin {name}.png ({picture.w}x{picture.h}), where the tile with the keyboard (x, y, width) is {picture.focused()}"
    return check(desc, picture and good, why)


def main(q, image):
    d = desktop.Desktop(q, image, extra=["-device", "virtio-tablet-pci", *q.GUEST_CHECK, *q.KEYS_BY_SERIAL])  # the mouse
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
        # It writes down what sway tells it: what came of a click, if one is lost (F180).
        d.in_session(f"WAYLAND_DEBUG=1 setsid vw-gui {view} </dev/null >/tmp/vw-gui.log 2>&1 &")
        return d.window(rf"^{product}\.view\.{view}$")

    def click(window, x, y):
        """The left button of the mouse, at a place of the picture of a window."""
        window = next((w for w in d.windows() if w["id"] == window["id"]), window)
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
        tile = picture.focused()
        wrong = picture.frame(tile)
        if view == "syslog":
            n = picture.lines(tile, tile[1] + HEAD, LINE)
            return wrong + ([] if n >= 7 else [f"{n} lines of the log"])
        first = tile[1] + HEAD + COLS
        room = picture.room(tile, first)
        want, n = count(lists[view]), picture.lines(tile, first, ROW, room)
        if view == "processes":
            wrong += [] if n >= min(room, 5) > 0 else [f"{n} rows"]  # processes come and go
        elif n != min(want, room):
            wrong.append(f"{n} rows, not {min(want, room)}")
        return wrong + ([] if picture.selected(tile, first) == 0 else ["the first row is not the selected one"])

    def written(picture):
        """How many rows have letters, where they were when the view opened."""
        return picture.lines(tile, first, ROW, picture.room(tile, first))

    def rows(desc, picture, want, more=True):
        """A check that <want> rows have letters, the first of them where it was when the view opened."""
        n = written(picture) if picture else 0
        return shown(desc, n == want and more, picture, f"{n} rows with letters from y={first} on, {ROW} each, not {want}; the rest of the check: {bool(more)}")

    def selected(desc, picture, want):
        got = picture.selected(tile, first) if picture else None
        return shown(desc, got == want, picture, f"the selected row is {got} of those from y={first} on, {ROW} each, not {want}")

    def dimmed(desc, picture, want, more=True):
        got = asked(picture) if picture else None
        return shown(desc, got == want and more, picture, f"the line of the keys is {picture and picture.at(30, picture.h - FOOT + 4)}: dimmed {got}, not {want}; the rest of the check: {bool(more)}")

    def asked(picture):
        """A question is there: what is behind it is dimmed."""
        return not picture.is_a("card", 30, picture.h - FOOT + 4)

    def victim():
        return d.root("pgrep -f '^/bin/sh /usr/local/bin/victim' | wc -l") == "1"

    try:
        if not check("the desktop image boots", d.boot(), d.vm.text()[-1500:]):
            return 1
        check("test/guest-check views-image ran to its end with every check passing (F162)", q.guest_check(d.vm, "views-image", d.user, 180))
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
            if not check(f"Done-check: the view {view} opens in sway, found by its app_id", window, d.why() + d.root("tail -n 40 /tmp/vw-gui.log")):
                continue
            picture = settled(f"view-{view}-dark", window, lambda p, v=view: not shows(v, p))
            wrong = shows(view, picture) if picture else ["no picture"]
            shown("Done-check: grim shows it: the colours of the theme at their places, and what its command prints", not wrong, picture, "\n".join(wrong))
            if not picture:
                continue
            tile = picture.focused()
            first = tile[1] + HEAD + COLS
            if view == "disk":
                d.key("down")
                p = settled("view", window, lambda p: p.selected(tile, first) == 1)
                selected("a key: Down selects the second row", p, 1)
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
                p = settled("view", window, lambda p: written(p) == want)
                rows(f"a key: / and a word leave the rows with it ({want})", p, want, want > 0)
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
                p = settled("view", window, lambda p: p.selected(tile, first) == 3)
                selected("a click selects the row under it", p, 3)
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
                p = settled("view", window, lambda p: written(p) == 1)
                rows("the filter leaves one row, the process this is about", p, 1, victim())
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
                # The button No: left of Yes, in the lower right corner of the box, which is 560 wide.
                # It has the keyboard, and so the ground of all text; its letters are in its middle.
                left = p.w // 2 + 280 - 24 - 104 - 16 - 104
                no = [y for y in range(p.h) if all(p.is_a("foreground", left + i, y) for i in (22, 28, 76, 82))]
                shown("the button No is where a click goes", len(no) >= 30, p, f"{len(no)} lines of the button from x={left} on")
                if no:
                    click(window, left + 52, no[len(no) // 2])
                p = settled("view", window, lambda p: not asked(p))
                time.sleep(2 * SLOW)
                if not dimmed("Done-check: a click on No refuses as well", p, False, no and victim()):
                    print(d.root("grep 'wl_pointer.*\\(enter\\|leave\\|motion\\|button\\)\\|configure' /tmp/vw-gui.log | tail -n 20"))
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
        check("test/guest-check views-session ran to its end with every check passing (F65, F162)", q.guest_check(d.vm, "views-session", d.user, 180))
        check("test/guest-check lock-live ran to its end with every check passing (T08.25)", q.guest_check(d.vm, "lock-live", d.user, 180))
        check("test/guest-check views-look ran to its end with every check passing (T08.24)", q.guest_check(d.vm, "views-look", d.user, 300))
        check("test/guest-check views-tiles ran to its end with every check passing (T07.10)", q.guest_check(d.vm, "views-tiles", d.user, 420))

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
