"""T08.18, D08.10: the launcher on the desktop, used with the keys of the machine's keyboard. Run
by test/launcher-desktop.sh in the QEMU container (test/qemu.py drive /image/<uki> ...).

The machine and the login are those of test/desktop.py. The programs it starts are made here:
one for a terminal, one with a window of its own, and one whose `.desktop` file has an `Exec`
that a shell would take apart.
"""
import json
import re
import sys
import time

import desktop
from desktop import SLOW, check

FIXTURES = r"""
cat > /usr/local/bin/fixture-text <<'F'
#!/bin/sh
echo "the text program: $*"
exec sleep 3600
F
cat > /usr/local/bin/fixture-argv <<'F'
#!/bin/sh
tr '\0' '\n' < /proc/$$/cmdline > /tmp/fixture.new
echo "session leader: $([ "$(cut -d ' ' -f 6 /proc/$$/stat)" = $$ ] && echo yes)" >> /tmp/fixture.new
mv /tmp/fixture.new /tmp/fixture-argv
F
chmod 755 /usr/local/bin/fixture-text /usr/local/bin/fixture-argv
mkdir -p /usr/share/applications
cat > /usr/share/applications/fixture-window.desktop <<'F'
[Desktop Entry]
Type=Application
Name=Windowed
Comment=A program with a window of its own
Exec=foot --app-id=fixture.window sleep 3600
Terminal=false
F
cat > /usr/share/applications/fixture-hostile.desktop <<'F'
[Desktop Entry]
Type=Application
Name=Hostile
Comment=Words that a shell would take apart
Exec=fixture-argv "a b;touch /tmp/taken-apart" "\\$(touch /tmp/taken-apart)" "it's \\"quoted\\" \\\\ \\`id\\`" %u 100%% --end
Terminal=false
F
"""
# What the rules of the Desktop Entry Specification make of it: %u stands for no file, and goes.
ARGV = ["a b;touch /tmp/taken-apart", "$(touch /tmp/taken-apart)", "it's \"quoted\" \\ `id`", "100%", "--end"]

# How long a hidden box takes to be on the screen: from the word the key says to the resident
# process, to the first picture with the fin in it (@AT@, a few pixels of it). In milliseconds,
# five times; and what one such picture takes, which is how exact the number is.
MEASURE = r"""now() { read -r up _ < /proc/uptime; echo "${up%.*}${up#*.}0"; }
look() { grim -t ppm -g '@AT@' "$1"; }
cd "$(mktemp -d)" || exit
/usr/libexec/os/os-launcher show
sleep 5
look there
/usr/libexec/os/os-launcher hide
sleep 2
for _ in 1 2 3 4 5; do
	start=$(now)
	/usr/libexec/os/os-launcher show
	for _ in $(seq 500); do
		look after
		cmp -s there after && break
	done
	echo "box $(($(now) - start))"
	sleep 2
	/usr/libexec/os/os-launcher hide
	sleep 2
done
start=$(now)
look after
echo "picture $(($(now) - start))"
cmp -s there after || echo hidden"""


# Where it is on the screen of 1280x800 (D08.10): the field with the body, and the ring at the
# start of the field.
CARD = "290,160 700x560"
RING = "428,184 28x20"


def main(q, image):
    d = desktop.Desktop(q, image)
    app_id = desktop.recipe("PRODUCT_ID") + ".launcher"

    there = d.launcher

    def boxes():
        """The windows the launcher has: none, unless it is the one in foot."""
        return [w for w in d.windows() if w.get("app_id") == app_id]

    def drawn(name):
        """A picture of its field and its body alone, once they are on the screen."""
        d.until(f"grim -g '{CARD}' /tmp/c.png && [ $(wc -c < /tmp/c.png) -gt 6000 ]")
        time.sleep(SLOW)
        return d.shot(name, args=f"-g '{CARD}'") if name else None

    def open_box(line):
        """The box, brought back with its key, with a line typed into it."""
        d.key("meta_l", "spc")
        if there(True):
            drawn("")
            d.type(line)
            time.sleep(SLOW)

    try:
        if not check("the desktop image boots", d.boot(), d.vm.text()[-1500:]):
            return 1
        d.root(FIXTURES)
        if not check("a login of the account reaches sway", d.login(), d.why()):
            return 1
        good = there(True, 30)
        d.in_session("swaymsg 'input type:keyboard repeat_delay 5000'")  # a slow machine is no held key
        if not check("Done-check: the session starts with the launcher on the screen; it is a surface of its own, and no window", good and not boxes(), f"{boxes()}\n{d.why()}"):
            return 1
        check("grim takes a picture of it", drawn("launcher-card"))
        d.shot("launcher-desktop")

        said = d.in_session("rang launcher toggle; echo \"status $?\"")
        check("Done-check: rang launcher toggle hides it", said == "status 0" and there(False), said)
        said = d.in_session("rang launcher toggle; echo \"status $?\"")
        check("Done-check: a second call brings it back", said == "status 0" and there(True), f"{said}\n{d.why()}")
        said = d.in_session("rang launcher show; rang launcher show; echo \"status $?\"")
        check("rang launcher show leaves the one that is there", said == "status 0" and there(True), said)

        # `swaymsg -t get_binding_state` names the mode, not the bindings: the keys are pressed,
        # and counted where they are made and where they are told.
        d.key("meta_l", "spc")
        gone = there(False)
        d.key("meta_l", "d")
        check("Done-check: Mod+Space and Mod+d are the launcher's keys", gone and there(True), d.why())
        d.key("esc")
        check("Esc in an empty box hides it", there(False), d.why())
        time.sleep(SLOW)
        said = d.in_session(MEASURE.replace("@AT@", RING), timeout=120)
        took = sorted(int(n) for n in re.findall(r"^box (\d+)$", said, re.M))
        picture = re.findall(r"^picture (\d+)$", said, re.M)
        good = len(took) == 5 and picture and said.endswith("hidden")
        check(f"a hidden box is on the screen {took[2] if good else '?'} ms after it is asked for (median of {took}; one look takes {picture[0] if good else '?'} ms)", good, said)
        config = d.root(f"cat /usr/share/{desktop.recipe('PRODUCT_ID')}/sway/config").split("\n")
        keys = d.in_session("rang keys")
        told = [line for line in keys.split("\n") if line.split("  ")[-1].strip() == "Launcher"]
        bound = [sum(line.split()[:2] == ["bindsym", key] for line in config) for key in ("$mod+space", "$mod+d")]
        check("Done-check: each of the two is bound once, and rang keys tells them once",
              bound == [1, 1] and len(told) == 1 and "Mod+Space, Mod+d" in told[0] and keys.count("Mod+Space") == 1, f"{bound}\n{keys}")
        try:
            table = json.loads(d.in_session("rang keys --json"))
        except ValueError:
            table = {}
        check("rang keys --json is JSON, with the desktop's keys and the launcher's", table.get("desktop") and table.get("launcher"), table)

        open_box("di")
        check("what is typed changes it", d.shot("launcher-desktop-dark"))
        d.key("esc")
        d.key("esc")
        there(False)

        open_box("fixture-text 'a b'")
        d.key("ret")
        foot = d.window(r"^foot$")
        args = d.root("pgrep -a -f '^/usr/bin/foot -- '")
        want = "/usr/bin/foot -- /usr/libexec/os/os-launcher run -- /usr/local/bin/fixture-text a b"
        check("Done-check: a text program opens in a window of foot, with its argv after -- and no shell",
              foot and want in args and " sh -c" not in args, f"{foot}\n{args}\n{d.why()}")
        check("and it runs in it, with the words that were typed", d.until("pgrep -x sleep >/dev/null"), d.why())
        check("the launcher is gone with the launch", there(False), d.why())

        open_box("windowed")
        d.key("ret")
        window = d.window(r"^fixture\.window$")
        parent = d.root(f"tr '\\0' ' ' < /proc/{window['pid']}/cmdline") if window else ""
        check("Done-check: an application (Terminal=false) opens its own window, with its own app_id and no terminal around it",
              window and parent == "/usr/bin/foot --app-id=fixture.window sleep 3600", f"{parent}\n{d.windows()}\n{d.why()}")

        open_box("hostile")
        d.key("ret")
        d.until("[ -e /tmp/fixture-argv ]")
        got = d.root("cat /tmp/fixture-argv").split("\n")
        check("Done-check: a hostile Exec (quotes, $( ), %u) starts with the argv of the Desktop Entry rules",
              got[:-1] == ["/bin/sh", "/usr/local/bin/fixture-argv", *ARGV], f"{got}\n{d.why()}")
        check("in a session of its own, and nothing of it was run by a shell",
              got[-1] == "session leader: yes" and d.root("ls /tmp/taken-apart 2>/dev/null; echo LOOKED") == "LOOKED", got)

        # In the light theme, as a user changes it. The box takes it the next time it opens.
        resident = "pgrep -f '^/usr/libexec/os/os-launcher --resident'"
        before = d.root(resident)
        said = d.in_session("rang theme os-light && swaymsg reload; swaymsg '[app_id=\"^(foot|fixture.window)$\"] kill'")
        after = d.root(resident)
        check("a reload of sway keeps the resident process, and starts no other", before.isdigit() and after == before, f"{before}\n{after}")
        open_box("di")
        check("the launcher opens in the light theme too", d.shot("launcher-desktop-light"), said)
        d.key("esc")
        time.sleep(SLOW)
        drawn("launcher-card-light")
        d.key("esc")
        there(False)

        # Where it cannot draw a surface it is a window of foot, with the same words and keys.
        d.root("pkill -x os-launcher; sleep 1")
        d.in_session("(RANG_SURFACE=0 /usr/libexec/os/os-launcher --resident --show > /tmp/fallback.log 2>&1 &); sleep 1")
        shown = there(True, 30)
        found = d.window(re.escape(app_id) + "$")
        good = shown and found and found["is_floating"] and found["sticky"] and found["focused"]
        check("without the surface it is one floating window of foot, with the keyboard, on every workspace", good, f"{found}\n{d.root('cat /tmp/fallback.log')}")
        said = d.in_session("rang launcher hide; echo \"status $?\"")
        check("rang launcher hide ends that window", said == "status 0" and there(False) and not boxes(), f"{said}\n{boxes()}")
        d.root("pkill -x os-launcher; sleep 1")
        d.key("meta_l", "spc")
        check("the key starts the resident process again if it is gone", there(True, 30) and not boxes(), f"{boxes()}\n{d.why()}")
        d.type("log out")
        time.sleep(SLOW)
        d.key("ret")
        d.key("y")
        gone = d.root("i=0; while pgrep -x sway >/dev/null || pgrep -x os-launcher >/dev/null; do i=$((i + 1)); "
                      f"[ $i -lt {int(20 * SLOW)} ] || break; sleep 1; done; pgrep -l -x sway; pgrep -a -x os-launcher; echo LOOKED")
        check("the row `log out`, answered with y, ends the desktop, and the launcher ends with it", gone == "LOOKED", f"{gone}\n{d.why()}")
        print("launcher_desktop.py: the end", flush=True)
        return 1 if desktop.fails else 0
    finally:
        d.vm.close()


if __name__ == "__main__":
    sys.exit("run by test/launcher-desktop.sh")
