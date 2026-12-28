"""T08.5, D08.5: the desktop for a program that cannot reach it. Run by test/desk.sh in the QEMU
container (test/qemu.py drive /image/<disk> /work/test/desk.py).

The agent is a program of the user in a sandbox: nothing of /run but the socket of os-privd, and
nothing of the session in its environment. The person is the keyboard of the machine. What stands
on console 12 is read by root.
"""
import importlib.util
import json
import re
import secrets
import sys
import time

import desktop
import login
from desktop import SLOW, check
from desktop_installed import ID, Installed

spec = importlib.util.spec_from_file_location("check_png", "/work/test/check-png.py")
check_png = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check_png)

SHOTS = "~/Pictures/Screenshots/agent"
RED, BLUE = (0xA0, 0x20, 0x20), (0x20, 0x20, 0xA0)
# A pointer that is told where to be, as test/film_record.py has one. The kernel reads QEMU's own
# mouse in another way under KVM than without it: there it takes no relative movement, only buttons.
TABLET = ("-device", "qemu-xhci", "-device", "usb-tablet")
# `agent <name> <shell>` runs it in the sandbox and leaves its output, errors and status in
# /tmp/d.<name>.*; `answer <name>` waits for that.
SH = r"""
agent() {
	n=$1; rm -f /tmp/d.$n.*
	setsid sh -c 'env -i PATH=/usr/bin:/bin HOME="$HOME" bwrap --unshare-user --unshare-pid --ro-bind / / --dev /dev --proc /proc \
		--tmpfs /run --bind /run/os/priv.sock /run/os/priv.sock --bind "$HOME" "$HOME" sh -c "$2" </dev/null >/tmp/d.$1.out 2>/tmp/d.$1.err; echo $? >/tmp/d.$1.rc' x "$n" "$2" >/dev/null 2>&1 &
}
answer() {
	i=0; until [ -s /tmp/d.$1.rc ] || [ $i -ge @LONG@ ]; do i=$((i + 1)); sleep 1; done
	echo "RC: $(cat /tmp/d.$1.rc 2>&1)"; sed 's/^/OUT: /' /tmp/d.$1.out; sed 's/^/ERR: /' /tmp/d.$1.err
}
""".replace("@LONG@", str(int(60 * SLOW)))
calls = {}


class Said:
    """What a request came to: its exit status, its output, its errors."""

    def __init__(self, out):
        self.all = out
        self.rc = (re.findall(r"^RC: (.*)$", out, re.M) or ["none"])[0]
        self.out, self.err = ("\n".join(re.findall(rf"^{k}: (.*)$", out, re.M)) for k in ("OUT", "ERR"))
        try:
            self.json = json.loads(self.out)
        except ValueError:
            self.json = {}


class Desk(Installed):
    def shell(self, script, timeout=90):
        """<script> in the shell of the user on the serial line, with nobody at its terminal."""
        return self.as_user(SH + script, timeout)[0]

    def ask(self, name, command):
        """Starts a request of the agent and does not wait for it."""
        verb = re.search(r"\brang (?:(win|clip|net) )?(\w+)", command)
        calls[verb[0]] = calls.get(verb[0], 0) + 1
        self.shell(f"agent {name} '{command}'")

    def answer(self, name):
        return Said(self.shell(f"answer {name}"))

    def free(self, command):
        self.ask("free", command)
        return self.answer("free")

    def console(self, pattern, seconds=30):
        """Console 12 once <pattern> is on it and it is on the screen; (came, its text)."""
        out = self.root(f"""n=0
while :; do
	text=$(cat /sys/class/tty/tty0/active; tr '\\200-\\377' '~' < /dev/vcs12 | fold -w "$(stty -F /dev/tty12 size | cut -d' ' -f2)")
	printf '%s\\n' "$text" | grep -qF -- '{pattern}' && [ "$(printf '%s\\n' "$text" | head -n 1)" = tty12 ] && echo CAME && break
	[ "$n" -lt {int(seconds * SLOW)} ] || break
	n=$((n + 1)); sleep 1
done
printf '%s\\n' "$text" | sed 's/ *$//'""", seconds + 60)
        time.sleep(1.5 * SLOW)  # the first second of a question takes no key
        return out.startswith("CAME"), out

    def yes(self, key="a"):
        if key.isupper():
            self.key("shift", key.lower())
        else:
            self.key(key)
        self.console("Password of")
        self.type(self.m.password + "\n")

    def back(self):
        """The desktop is on the screen again."""
        return self.root(f"i=0; while [ \"$(cat /sys/class/tty/tty0/active)\" = tty12 ] && [ $i -lt {int(20 * SLOW)} ]; do i=$((i + 1)); sleep 1; done; cat /sys/class/tty/tty0/active") != "tty12"

    def rested(self):
        """After a no the account waits, and 20 requests in a minute are the most; root starts the
        daemon anew, which forgets both, and what was answered for the session. The file of the
        last daemon's socket is there until the new one listens."""
        self.root("rc-service -q os-privd restart; i=0; until grep -q ' 00010000 .* /run/os/priv.sock$' /proc/net/unix || [ $i -ge 20 ]; do i=$((i + 1)); sleep 1; done")

    def paint(self, name, colour):
        """A window of one colour, which a line in /tmp/<name>.colour changes; its title is bait."""
        rgb = "%02x%02x%02x" % colour
        self.root(f"""cat > /tmp/paint <<'PAINT'
printf '\\033[?25l'
while :; do [ -s /tmp/$1.colour ] && printf '\\033]11;#%s\\007' "$(cat /tmp/$1.colour)" && rm -f /tmp/$1.colour && : > /tmp/$1.painted; sleep 0.3; done
PAINT
rm -f /tmp/{name}.*""")
        self.in_session(f"setsid foot --app-id={name} -o colors-dark.background={rgb} -T 'Bank <b>\"{name}\"' sh /tmp/paint {name} >/dev/null 2>&1 & sleep 1")
        return self.window(rf"^{name}$", 30)

    def repaint(self, name, colour):
        self.in_session("echo %02x%02x%02x > /tmp/%s.colour; i=0; until [ -e /tmp/%s.painted ] || [ $i -gt 60 ]; do i=$((i + 1)); sleep 1; done" % (*colour, name, name))

    def picture(self, path):
        """(width, height, the colour in its middle) of a picture of the guest."""
        local = "/tmp/desk.png"
        if not self.q.pull_file(self.vm, path, local):
            return None
        w, h, bpp, pixels = check_png.read_png(local)
        at = ((h * 3 // 4) * w + w // 2) * bpp
        return w, h, tuple(pixels[at:at + 3])

    def point(self, *events):
        """The mouse: a place on the screen to go to, or True and False for its left button."""
        for e in events:
            e = [("btn", {"button": "left", "down": e})] if isinstance(e, bool) else [("abs", {"axis": a, "value": -(-v * 0x8000 // size)}) for a, v, size in (("x", e[0], 1280), ("y", e[1], 800))]
            self.qmp("input-send-event", events=[{"type": t, "data": data} for t, data in e])

    def on_screen(self, at, test):
        """Waits until the colours of the 8 x 8 points at <at>, pointer included, are as <test> says."""
        return self.until(f"""c=" $(grim -c -g '{at} 8x8' -t ppm - 2>/dev/null | tail -c 192 | od -An -v -tx1 -w3 | tr -d ' ' | sort -u | tr '\\n' ' ')"; {test}""")

    def choosing(self, x, y):
        """slurp waits for the person: the screen, BLUE in its middle, is lighter; then the mouse
        goes to <x>, <y>, and is seen there. After a question sway has no mouse and no keyboard until
        the first of them says something, and slurp gets both from it only then."""
        light = self.on_screen("350,400", '[ "$c" = " 5858b8 " ]')
        self.point((x, y))
        return light and self.on_screen(f"{x},{y}", '[ "$(echo $c | wc -w)" -gt 1 ]')

    def seen(self, app_id, visible):
        """The window with that app_id once it is on the screen, or is not; or what it is by then."""
        end = time.time() + 20 * SLOW
        while True:
            found = self.window(app_id)
            if not found or found["visible"] == visible or time.time() > end:
                return found
            time.sleep(0.5)

    def logs(self):
        return self.root("cat /var/log/messages* /var/log/priv.log")


def near(colour, other):
    return all(abs(a - b) < 12 for a, b in zip(colour, other))


def windows_of(d):
    out = d.shell("""export XDG_RUNTIME_DIR=/run/user/$(id -u); export SWAYSOCK=$(ls $XDG_RUNTIME_DIR/sway-ipc.*.sock) WAYLAND_DISPLAY=$(cd $XDG_RUNTIME_DIR; ls wayland-?)
swaymsg -t get_version >/dev/null 2>&1 && grim /tmp/d.own.png && echo OUTSIDE: both work
agent plain 'grim /tmp/x.png; echo "GRIM $?"; swaymsg -t get_tree; echo "SWAYMSG $?"; ls -a /run /run/user 2>&1; env | grep -E "WAYLAND|SWAY|DBUS"; echo END'
answer plain""")
    check("grim and swaymsg work for the account in the session", "OUTSIDE: both work" in out, out)
    said = Said(out)
    check("Done-check: from the sandbox grim and swaymsg fail: there is no socket",
          re.search(r"^GRIM [1-9]", said.out, re.M) and re.search(r"^SWAYMSG [1-9]", said.out, re.M) and "failed to create display" in said.err
          and "Unable to retrieve socket path" in said.err and "wayland" not in said.out.lower() and "SWAYSOCK" not in said.out, out)

    d.ask("list", "rang win list --json")
    came, text = d.console("win-list")
    check("a list of the windows is asked about on console 12", came and "not their titles" in text and "Asked by: /usr/bin/rang" in text, text)
    d.yes("A")
    said = d.answer("list")
    check("Done-check: rang win list --json: exit status 0 and the documented fields, no title in it",
          said.rc == "0" and said.json.get("available") is True and {w["app"] for w in said.json["windows"]} >= {"red"}
          and all(set(w) == {"id", "app", "title", "workspace", "focused", "visible", "floating", "x", "y", "width", "height"} and w["title"] is None for w in said.json["windows"]), said.all)
    check("the desktop is on the screen again after the answer", d.back(), d.why())
    said = d.free("rang win list --json")
    check("the same list again: a yes until the session ends (A) asks nothing", said.rc == "0" and "console 12" not in said.err and said.json.get("windows"), said.all)
    d.ask("titles", "rang win list --titles --json")
    came, text = d.console("AND THEIR TITLES")
    check("the titles are a question of their own", came, text)
    d.key("d")
    said = d.answer("titles")
    check("a no: exit status 3, no window", said.rc == "3" and "error" in said.json and "windows" not in said.json, said.all)
    d.back()
    d.rested()


def pictures(d, red):
    d.ask("shot", f"rang shot --window {red['id']} --json")
    came, text = d.console("shot-window")
    check("Done-check: rang shot --window asks the person, on console 12", came and "/usr/bin/foot" in text and "a picture of it" in text, text)
    check("the title is in quotes, as the program gave it", '"Bank <b>\\"red\\""' in re.sub(r"\n\s*", "", text) or '"Bank <b>\\"red\\""' in text, text)
    # What was agreed to is what is handed out: the window shows something else by now.
    d.repaint("red", BLUE)
    out = d.shell(f"cat /tmp/d.shot.rc 2>/dev/null; cat /tmp/d.shot.out; ls {SHOTS} 2>/dev/null; echo LOOKED")
    check("Done-check: before the yes there is no picture and no answer", out.strip() == "LOOKED", out)
    d.yes()
    said = d.answer("shot")
    path = said.json.get("file", "")
    size = d.picture(path) if path else None
    check(f"Done-check: after the yes it returns a PNG: {size}", said.rc == "0" and size and size[:2] == (said.json["width"], said.json["height"]), said.all)
    check("the picture is what the window showed before the question", size and near(size[2], RED), size)
    out = d.shell(f"stat -c '%a %n' {SHOTS} {SHOTS}/*")
    check("only its owner reads it", "700 " in out and "600 " in out and "644 " not in out, out)
    d.back()

    d.ask("again", f"rang shot --window {red['id']} --to - | wc -c")
    came, text = d.console("shot-window")
    check("a yes for once was for once: it is asked again", came, text)
    d.yes("A")
    d.answer("again")
    d.back()
    said = d.free(f"rang shot --window {red['id']} --json")
    size = d.picture(said.json.get("file", "/none"))
    check("a yes until the window is closed (A): no question, and the picture is of now", said.rc == "0" and "console 12" not in said.err and size and near(size[2], BLUE), f"{said.all} {size}")
    check("and the desktop says so", d.until("{ makoctl list; makoctl history; } | grep -q 'got a picture of window'"), d.in_session("makoctl list; makoctl history; pgrep -a mako"))
    d.shot("desk-notification")
    other = d.paint("blue", BLUE)
    d.ask("other", f"rang shot --window {other['id']} --json")
    came, text = d.console("shot-window")
    check("the yes for one window is none for another", came and f"window {other['id']} " in text, text)
    d.key("d")
    said = d.answer("other")
    check("a no: exit status 3 and no picture", said.rc == "3" and "file" not in said.json, said.all)
    d.back()
    d.rested()

    d.ask("region", "rang shot --region --json")
    told = d.until("{ makoctl list; makoctl history; } | grep -q 'a part of the screen'")
    ready = d.choosing(200, 300)
    d.point(True, (500, 500))
    # What is drawn has its own colour again.
    drawn = d.on_screen("350,400", '[ "$c" = " 2020a0 " ]')
    d.point(False)
    came, text = d.console("shot-region")
    check("a part of the screen: the person draws it with the mouse, and is asked then", told and ready and drawn and came and "that was drawn just now" in text,
          f"told {told}, ready {ready}, drawn {drawn}\n{text}")
    d.yes()
    said = d.answer("region")
    size = d.picture(said.json.get("file", "/none"))
    check(f"and its picture is that part: {size}", said.rc == "0" and size and abs(size[0] - 300) < 4 and abs(size[1] - 200) < 4 and near(size[2], BLUE), said.all)
    d.back()
    began = time.time()
    d.ask("escape", "rang shot --region --json")
    ready = d.choosing(250, 300)
    d.key("esc")
    ended = d.until("! pgrep -x slurp >/dev/null", 10)
    took = time.time() - began
    said = d.answer("escape")
    check("Escape there is a no, before the time for it is over (60 s)", ready and ended and took < 60 and said.rc == "3" and "no part of the screen" in said.json.get("error", ""), f"ready {ready}, ended {ended}, {took:.0f} s\n{said.all}")
    d.rested()

    count = f"ls {SHOTS} | wc -l"
    before = d.shell(count)
    d.ask("gone", "exec timeout 600 rang shot --output")
    came, text = d.console("WHOLE SCREEN")
    check("the whole screen is asked about each time", came and "no yes for always" in text, text)
    d.root("pkill -x rang; pkill -x timeout")
    back = d.back()
    log = d.root(f"i=0; until grep shot-output /var/log/priv.log | grep -q 'who asked is gone' || [ $i -ge {int(20 * SLOW)} ]; do i=$((i + 1)); sleep 1; done; "
                 "grep shot-output /var/log/priv.log | tail -n 1; ls /run/os/priv.vt 2>/dev/null; pgrep -f os-priv-prompt")
    check("the program that asked is gone while the question stands: the question ends, and nothing is handed out",
          back and "who asked is gone" in log and "priv-prompt" not in log and d.shell(count) == before, log)
    d.rested()


def clipboard(d):
    secret = secrets.token_hex(12)
    d.root(f"install -m 600 -o {d.user} /dev/null /home/{d.user}/clip")
    d.shell(f"cat > ~/clip <<'X'\n{secret}\nX")
    said = d.free("rang clip write --json < ~/clip")
    check("Done-check: rang clip write --json: exit status 0 and the documented fields, no question", said.rc == "0" and said.json == {"available": True, "bytes": 25} and "console 12" not in said.err, said.all)
    check("a notification says so, without the text", d.until("{ makoctl list; makoctl history; } | grep -q 'on the clipboard'") and secret not in d.in_session("makoctl list; makoctl history"), d.in_session("makoctl list; makoctl history; pgrep -a mako"))
    check("the text is on the clipboard of the session", secret in d.in_session("wl-paste"), "")
    d.ask("clip", "rang clip read --json")
    came, text = d.console("clip-read")
    check("the clipboard is asked about; the question has its length, not its text", came and "25 characters" in text and secret not in text, text.replace(secret, "(the text)"))
    d.yes()
    said = d.answer("clip")
    check("Done-check: rang clip read --json: exit status 0 and the documented fields", said.rc == "0" and said.json == {"available": True, "text": secret + "\n"}, said.all.replace(secret, "(the text)"))
    d.back()
    log = d.logs()
    check("no log has the text; that it was read is there", secret not in log and "asks clip-read" in log and '"verb":"clip-read"' in log, "")
    d.root(f"rm -f /home/{d.user}/clip /tmp/d.clip.*")


def acting(d, red):
    d.ask("act", f"rang win act {red['id']} move 4 --json")
    came, text = d.console("win-act")
    check("to move a window is asked about, each time", came and "goes to workspace 4" in text and "no yes for always" in text, text)
    d.yes()
    said = d.answer("act")
    d.back()
    said_tree = {w["app_id"]: w for w in d.windows()}
    check("Done-check: rang win act --json: exit status 0 and the documented fields; the window is moved", said.rc == "0" and said.json == {"available": True, "done": True} and not said_tree["red"]["visible"], f"{said.all}\n{said_tree}")

    # The window of the agent itself: a terminal that is not in front.
    d.root("cat > /tmp/own <<'OWN'\nuntil [ -e /tmp/own.go ]; do sleep 0.2; done; for a in '' attention 'move 5'; do rang win agent $a --json; echo \"RC $?\"; done > /tmp/own.new 2>&1; mv /tmp/own.new /tmp/own.out; sleep 1000\nOWN\nrm -f /tmp/own.out /tmp/own.go")
    calls["rang win agent"] = calls.get("rang win agent", 0) + 3
    d.in_session("setsid foot --app-id=own sh /tmp/own >/dev/null 2>&1 & sleep 1")
    own = d.window("^own$", 30)
    d.in_session("swaymsg '[app_id=\"^blue$\"] focus' && : > /tmp/own.go")
    out = d.in_session(f"i=0; until [ -e /tmp/own.out ] || [ $i -gt {int(40 * SLOW)} ]; do i=$((i + 1)); sleep 1; done; cat /tmp/own.out")
    lines = out.split("\n")
    first = json.loads(lines[0]) if lines[0].startswith("{") else {}
    check("Done-check: rang win agent --json: exit status 0 and the documented fields, of its own window, no question",
          own and first.get("window", {}).get("id") == own["id"] and first["window"]["app"] == "own" and lines[1:] == ["RC 0", '{"available":true,"done":true}', "RC 0", '{"available":true,"done":true}', "RC 0"], out)
    now = {w["app_id"]: w for w in d.windows()}
    check("it was moved, and neither the focus nor the view went with it", now["blue"]["focused"] and now["blue"]["visible"] and not now["own"]["visible"], now)

    said = d.free("rang open foot --json")
    new = d.window("^foot$", 30)
    check("rang open starts an application of the system, as the account, without a question",
          said.rc == "0" and said.json == {"available": True, "done": True} and new and d.root(f"stat -c %U /proc/{new['pid']}") == d.user, said.all)
    out = d.root(f"sed -n 's/^Groups:[[:space:]]*//p' /proc/{new['pid']}/status | tr ' ' '\\n' | sort -n | tr '\\n' ' '; echo; id -G {d.user} | tr ' ' '\\n' | sort -n | tr '\\n' ' '").split("\n") if new else []
    check("with the groups of the account, and with none of root's", len(out) == 2 and out[0].split() == out[1].split() != [], out)
    said = d.free("rang open ../../../tmp/x --json")
    check("and nothing else", said.rc == "1" and "there is no application" in said.json.get("error", ""), said.all)


def network(d):
    said = d.free("rang net login --json")
    check(f"Done-check: rang net login --json: exit status 0 and the documented fields ({said.json.get('state')})",
          said.rc == "0" and said.json.get("available") is True and set(said.json) == {"available", "state", "host", "url", "opened", "reason"} and said.json["state"] in ("open", "portal", "offline", "unclear"), said.all)
    host = said.json.get("host")
    d.root(f"""cp /etc/hosts /tmp/hosts; echo '127.0.0.1 {host}' > /etc/hosts; cat /tmp/hosts >> /etc/hosts
printf 'HTTP/1.0 302 Found\\r\\nLocation: http://192.0.2.1/login?a=1\\r\\n\\r\\n' > /tmp/portal
(nc -l -p 80 < /tmp/portal > /tmp/asked 2>&1 &)
i=0; until netstat -ltn | grep -q ':80 ' || [ $i -ge 20 ]; do i=$((i + 1)); sleep 1; done""")
    said = d.free("rang net login --json")
    asked = d.root("cat /tmp/hosts > /etc/hosts; cat /tmp/asked; pkill -x nc; rm -f /tmp/portal /tmp/asked /tmp/hosts")
    check("a network that answers with a page of its own: portal, and its address", said.rc == "0" and said.json.get("state") == "portal" and said.json.get("url") == "http://192.0.2.1/login?a=1" and asked.startswith("GET /"), f"{said.all}\n{asked}")


def the_agents_window(d):
    agent = rf"^{ID}\.agent$"
    d.in_session("rang launcher hide; swaymsg '[app_id=\"^blue$\"] focus'")
    d.key("meta_l", "a")
    d.window(agent, 30)
    first = d.seen(agent, True)
    check("Mod+a opens the window of the agent, floating, in front", first and first["visible"] and first["is_floating"], d.windows())
    time.sleep(2 * SLOW)  # for the picture, which nothing here judges
    d.shot("desk-agent")
    d.key("meta_l", "a")
    hidden = d.seen(agent, False)
    check("the same key hides it, and it goes on", hidden and not hidden["visible"] and hidden["pid"] == first["pid"], d.windows())
    d.key("meta_l", "a")
    d.seen(agent, True)
    again = [w for w in d.windows() if re.search(agent, w.get("app_id") or "")]
    check("and shows the same one again", len(again) == 1 and again[0]["visible"] and again[0]["pid"] == first["pid"], again)
    d.key("meta_l", "a")


def logged(d):
    log = d.root("cat /var/log/messages*")
    wants = {"rang win list": "win-list", "rang shot": "shot-", "rang win act": "win-act", "rang win agent": "win-agent", "rang open": "open", "rang clip read": "clip-read", "rang clip write": "clip-write"}
    seen = {k: len(re.findall(rf"os-privd: desktop: uid \d+ asks {v}", log)) for k, v in wants.items()}
    made = {k: sum(n for c, n in calls.items() if c.startswith(k)) for k in wants}
    check(f"Done-check: every call is in syslog: {sum(made.values())} of them", seen == made, f"made {made}\nseen {seen}")
    check("the log of rang priv is whole", "each one follows" in d.shell("rang priv audit"), "")


def without_a_desktop(d):
    d.in_session("swaymsg exit")
    d.m.await_state("login", 30)
    d.rested()
    bad = []
    for command in ("rang win list", "rang win act 3 close", "rang win agent", "rang shot --output", "rang open foot", "rang clip read", "rang clip write"):
        said = d.free(command + " --json")
        if said.rc != "0" or said.json.get("available") is not False or not said.json.get("reason"):
            bad.append(said.all)
    check("without a desktop each says so: exit status 0, available false and why", not bad, "\n".join(bad))


def main(q, disk):
    d = Desk(q, disk, more=TABLET)
    try:
        if not check("the disk starts, and its passphrase is taken", d.boot(), d.vm.text()[-1500:]) or not check("the desktop is there", d.up(), d.why()):
            return 1
        d.in_session("rang launcher hide")
        check("mako runs, in the colours of the theme", d.until("pgrep -f 'mako .*theme/mako.conf'"), d.why())
        red = d.paint("red", RED)
        if check("a window of one colour is there", red, d.why()):
            windows_of(d)
            pictures(d, red)
            clipboard(d)
            d.rested()
            acting(d, red)
            network(d)
            the_agents_window(d)
            without_a_desktop(d)
            logged(d)
    finally:
        d.m.close()
    print("desk.py: the end", flush=True)
    return 1 if desktop.fails or login.fails else 0


if __name__ == "__main__":
    sys.exit("run by test/desk.sh")
