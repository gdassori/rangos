"""T08.4, D08.6: portals and boxed apps. Run by test/portals.sh in the QEMU container
(test/qemu.py drive /image/<uki> /work/test/portals.py).

The desktop image boots, a login of the account reaches sway (as in test/desktop.py), and
then, in that session: PipeWire is up (`pw-cli ls Node`), the wlroots portal exposes the
ScreenCast interface through the product's portals.conf and answers a property read and a
CreateSession request on it (request initiation plus unchanged frontend PID liveness, not
the asynchronous Response/session creation; the frontend registers ScreenCast from the
wlroots backend; Screenshot is configured in portals.conf but is not registered by the
frontend without an Access impl backend, which D08.6 does not install), and xdg-open on the
host opens a link with a Chromium stand-in handler (Chromium itself is not in the image,
D02.5; a real box reaches this same host xdg-open through distrobox's host shim). The
negative control takes the wlr backend registration away: the ScreenCast property read then
finds no backend and fails; putting it back restores the answer. The audio daemons stop when
the session ends. This test does not drive SelectSources/Start/OpenPipeWireRemote or a
Screenshot request, and does not run a real box or Chromium; see the Linear/PR notes for
those owner-gated items.
"""
import os
import re
import sys
import time

SLOW = float(os.environ.get("CMD_TIMEOUT", "60")) / 60
QMP = "/tmp/qmp.sock"
AUDIO_DAEMONS = ("pipewire", "wireplumber", "pipewire-pulse")

# Exact frontend identity: bare binary cmdline (never the -wlr backend or a wrapper),
# /proc/<pid>/exe resolving to that binary, and the 15-char truncated comm.
FRONTEND_PIDS = """frontend_pids() {
  for p in $(pgrep -f '^/usr/libexec/xdg-desktop-portal$'); do
    [ "$(readlink /proc/$p/exe 2>/dev/null)" = /usr/libexec/xdg-desktop-portal ] || continue
    case "$(cat /proc/$p/comm 2>/dev/null)" in xdg-desktop-por*) echo "$p" ;; esac
  done
}"""

fails = 0


def logout_check(seconds):
    """One logout predicate for both the real assertion and the negative fixture:
    wait for all three audio daemons, printing TIMEOUT with survivors or LOOKED."""
    alive = " || ".join(f"pgrep -x {name} >/dev/null" for name in AUDIO_DAEMONS)
    survivors = "; ".join(f"pgrep -l -x {name}" for name in AUDIO_DAEMONS)
    return (f"i=0; while {alive}; do i=$((i + 1)); [ $i -lt {int(seconds * SLOW)} ] || break; sleep 1; done; "
            f"if {alive}; then echo TIMEOUT; {survivors}; else echo LOOKED; fi")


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

    def __init__(self, q, image):
        self.q, self.user = q, recipe("DEFAULT_USER")
        self.pid_id = recipe("PRODUCT_ID")
        self.vm = q.Vm(image, gpu=True, extra=["-vga", "none", "-qmp", f"unix:{QMP},server=on,wait=off"])
        self.log = f"/home/{self.user}/.local/state/{self.pid_id}/sway.log"

    def boot(self):
        if not self.vm.wait_for(r"(?m)^OS-READY", self.q.BOOT_TIMEOUT) or not self.q.prime(self.vm):
            return False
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
rm -f /run/greetd.run
greetd --config /tmp/greetd.toml > /tmp/greetd.log 2>&1 &""")
        end = time.time() + 40 * SLOW
        while time.time() < end:
            if "ok" in self.in_session("swaymsg -t get_version >/dev/null 2>&1 && echo ok", 30):
                return True
            time.sleep(1)
        return False

    def until(self, condition, seconds=20):
        out = self.in_session(f"i=0; until {condition}; do i=$((i + 1)); [ $i -lt {int(seconds * SLOW)} ] || exit 0; sleep 1; done; echo HOLDS",
                              timeout=2 * seconds + 30)
        return "HOLDS" in out.split("\n")

    def cast_call(self, timeout=30):
        """The ScreenCast properties of the frontend, in the session: the frontend only
        offers them from the proxy it creates to the wlroots backend at its start, so this
        is the read that proves the backend registration and our wrapper line up."""
        return self.in_session("""
export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
busctl --user get-property org.freedesktop.portal.Desktop /org/freedesktop/portal/desktop org.freedesktop.portal.ScreenCast AvailableCursorModes 2>&1
echo "CALLRC=$?"
""", timeout + 30)

    def why(self):
        return self.root(f"cat /tmp/greetd.log; tail -n 30 {self.log}; ps -o pid,user,args | tail -n 25")


def main(q, image):
    d = Desktop(q, image)
    try:
        if not check("the desktop image boots", d.boot(), d.vm.text()[-1500:]):
            return 1
        if not check("a login of the account reaches sway", d.login(), d.why()):
            return 1

        conf = d.root(f"cat /usr/share/{d.pid_id}/xdg/xdg-desktop-portal/portals.conf")
        check("Done-check: the product's portals.conf names wlr for ScreenCast and Screenshot",
              "org.freedesktop.impl.portal.ScreenCast=wlr" in conf and "org.freedesktop.impl.portal.Screenshot=wlr" in conf, conf)

        # Done-check: pw-cli ls Node lists the PipeWire nodes of the session.
        out = d.in_session("pw-cli ls Node")
        check("Done-check: pw-cli ls Node lists the PipeWire nodes (PipeWire runs in the session)",
              "PipeWire:Interface:Node" in out and "Dummy-Driver" in out, out)
        out = d.in_session("test -S $XDG_RUNTIME_DIR/pulse/native && echo THERE")
        check("the PulseAudio socket of pipewire-pulse is in the runtime directory", out == "THERE", out)

        # Diagnostics for the portal calls below: what runs, what the bus was given, what sway said.
        diag = d.root(f"ps -o pid,user,args | grep -i portal | grep -v grep; ls -l /run/user/$(id -u user 2>/dev/null || echo 1000)/wayland-* 2>/dev/null; tail -n 25 {d.log}")
        print("portal diagnostics:\n" + diag, flush=True)
        diag = d.in_session("export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus; busctl --user list 2>/dev/null | head -n 30; gdbus introspect --session --dest org.freedesktop.portal.Desktop --object-path /org/freedesktop/portal/desktop 2>&1 | grep -E 'interface|Screenshot|ScreenCast' | head -n 20")
        print("portal names/interfaces:\n" + diag, flush=True)
        diag = d.root(f"grep -i -E 'portal|wlr' {d.log} | tail -n 30")
        print("sway log portal lines:\n" + diag, flush=True)

        # The ScreenCast portal through the wlroots backend (it needs sway + PipeWire).
        # The Screenshot portal is configured the same way in portals.conf, but the frontend
        # does not register it without an Access impl backend; the gtk portal that provides
        # one is not installed (D08.6), so ScreenCast is the portal path this image ships.
        out = d.in_session("export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus; gdbus introspect --session --dest org.freedesktop.portal.Desktop --object-path /org/freedesktop/portal/desktop 2>&1 | grep -E '^  interface org.freedesktop.portal.(ScreenCast|Screenshot)'")
        check("the frontend offers ScreenCast and (without an Access backend) not Screenshot",
              "org.freedesktop.portal.ScreenCast" in out and "org.freedesktop.portal.Screenshot" not in out, out)
        out = d.cast_call()
        check("Done-check: the ScreenCast portal answers through the wlroots backend (its properties)",
              "CALLRC=0" in out, out)
        diag = d.root(f"ps -o pid,args | grep -i portal | grep -v grep; grep -i -E 'portal|wlr|pipewire|segfault|core' {d.log} | tail -n 25; dmesg 2>/dev/null | tail -n 5")
        print("after the ScreenCast read:\n" + out + "\n" + diag, flush=True)

        # The portal processes the bus started have the product's configuration directory:
        # they inherit the bus's environment, which session-sway sets before the bus.
        env = d.root(f"{FRONTEND_PIDS}\nfor p in $(frontend_pids); do tr '\\0' '\\n' < /proc/$p/environ; done | grep -E '^XDG_CONFIG_DIRS=' | head -n 1")
        check("the portal frontend runs with the product's directory first in XDG_CONFIG_DIRS",
              env.startswith(f"XDG_CONFIG_DIRS=/usr/share/{d.pid_id}/xdg:"), env)

        # Negative control: without the wlr backend registration the portal has no backend
        # for ScreenCast and the call fails. (Removing portals.conf alone is not one: the
        # frontend falls back to the only backend that implements the interface.)
        d.root("mv /usr/share/xdg-desktop-portal/portals/wlr.portal /tmp/wlr.portal.held; pkill -f xdg-desktop-portal; sleep 1")
        out = d.cast_call(timeout=20)
        check("negative control: without the wlr portal the ScreenCast read finds no backend",
              "CALLRC=0" not in out, out)
        d.root("mv /tmp/wlr.portal.held /usr/share/xdg-desktop-portal/portals/wlr.portal; pkill -f xdg-desktop-portal; sleep 1")
        out = d.cast_call(timeout=20)
        check("and with the wlr portal back the ScreenCast read answers again",
              "CALLRC=0" in out, out)

        # Done-check: a link opens in the host Chromium. Chromium is not in the image
        # (D02.5), so a stand-in named chromium is registered as the default http handler;
        # xdg-open is the host command a box reaches through distrobox's host shim, and the
        # portal OpenURI is the second path to the same handler.
        d.root("""cat > /usr/local/bin/chromium <<'EOS'
#!/bin/sh
echo "$@" >> /tmp/chromium.opened
EOS
chmod 755 /usr/local/bin/chromium
mkdir -p /usr/local/share/applications
cat > /usr/local/share/applications/chromium.desktop <<'EOD'
[Desktop Entry]
Type=Application
Name=Chromium
Exec=/usr/local/bin/chromium %u
MimeType=x-scheme-handler/http;x-scheme-handler/https;
EOD
rm -f /tmp/chromium.opened""")
        out = d.in_session("xdg-mime default chromium.desktop x-scheme-handler/http x-scheme-handler/https; xdg-open https://portal.example.test/; echo OPENED=$?")
        holds = d.until("grep -q 'https://portal.example.test/' /tmp/chromium.opened 2>/dev/null", 15)
        seen = d.root("cat /tmp/chromium.opened 2>/dev/null")
        check("Done-check: xdg-open on the host opens a link with Chromium (stand-in handler)",
              holds and "https://portal.example.test/" in seen, f"{out}\n{seen}")

        # A real ScreenCast.CreateSession with both tokens that 1.22.1 requires:
        # xdp_session_initable_init asserts on a missing session_handle_token, so a bare
        # handle_token crashes the frontend. This is the last frontend-dependent check: it
        # verifies request initiation (CREATERC=0 and a request object path) plus the
        # unchanged frontend PID still alive afterwards, not a successful asynchronous
        # session creation/Response 0. A full
        # SelectSources->Start->OpenPipeWireRemote flow needs a persistent D-Bus client to
        # receive the Response signals and a non-interactive wlroots chooser; see the
        # Linear/PR notes for the separate end-to-end probe.
        create = d.in_session(f"""export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
{FRONTEND_PIDS}
PRE=$(frontend_pids)
echo "PRE_FRONTEND=$PRE"
[ -n "$PRE" ] && echo "PRE_EXE=$(readlink /proc/$PRE/exe) PRE_COMM=$(cat /proc/$PRE/comm)" 2>/dev/null
gdbus call --session --dest org.freedesktop.portal.Desktop --object-path /org/freedesktop/portal/desktop --method org.freedesktop.portal.ScreenCast.CreateSession "{{'handle_token': <'t084'>, 'session_handle_token': <'s084'>}}" 2>&1
echo "CREATERC=$?"
i=0; until [ "$(frontend_pids)" = "$PRE" ]; do i=$((i + 1)); [ $i -lt 5 ] || break; sleep 1; done
POST=$(frontend_pids)
echo "POST_FRONTEND=$POST"
[ -n "$POST" ] && echo "POST_EXE=$(readlink /proc/$POST/exe) POST_COMM=$(cat /proc/$POST/comm)" 2>/dev/null
""", 90)
        print("ScreenCast.CreateSession evidence:\n" + create, flush=True)
        pre = re.search(r"^PRE_FRONTEND=(\d[\d ]*)$", create, re.M)
        post = re.search(r"^POST_FRONTEND=(\d[\d ]*)$", create, re.M)
        check("ScreenCast.CreateSession initiates a request (CREATERC=0, request path) with the unchanged frontend PID alive",
              "CREATERC=0" in create and "/org/freedesktop/portal/desktop/request/" in create
              and pre is not None and post is not None
              and pre.group(1).strip() == post.group(1).strip(), create)

        # The session ends its audio daemons with it. The final marker must be LOOKED only
        # when all three daemons are gone; a surviving pipewire-pulse (or the others)
        # prints TIMEOUT plus the survivors. logout_check() is shared with the fixture.
        d.in_session("swaymsg exit")
        gone = d.root(logout_check(20))
        check("the logout ends PipeWire, WirePlumber and pipewire-pulse with the session", gone == "LOOKED", gone)

        # Safe, deterministic fixture using the same logout_check() predicate: a harmless
        # standalone binary whose comm is pipewire-pulse must be reported as a survivor
        # (TIMEOUT), never as a clean LOOKED. /bin/sleep is a busybox symlink (copying it
        # would fail: busybox selects its applet from argv[0]), so copy the standalone
        # udevadm and run its kernel event monitor, which stays alive without touching the
        # system. Killed in finally.
        d.root("""cp /bin/udevadm /tmp/pipewire-pulse
/tmp/pipewire-pulse monitor --kernel </dev/null >/dev/null 2>&1 &
echo $! > /tmp/pipewire-pulse.pid
sleep 1
ps -o pid,comm -p $(cat /tmp/pipewire-pulse.pid)
""")
        try:
            fixture = d.root(logout_check(2))
            print("logout negative fixture output:\n" + fixture, flush=True)
            check("fixture: a surviving pipewire-pulse is detected as TIMEOUT, not LOOKED",
                  "TIMEOUT" in fixture.split() and "LOOKED" not in fixture.split()
                  and "pipewire-pulse" in fixture, fixture)
        finally:
            d.root("kill $(cat /tmp/pipewire-pulse.pid) 2>/dev/null; pkill -x pipewire-pulse 2>/dev/null; rm -f /tmp/pipewire-pulse /tmp/pipewire-pulse.pid")
        print("portals.py: the end", flush=True)
        return 1 if fails else 0
    finally:
        d.vm.close()


if __name__ == "__main__":
    sys.exit("run by test/portals.sh")
