"""T08.19 acceptance driver: the layer surface over a fullscreen foot. Glue for QEMU/KVM and
grim; every fixed-point decision is made by test/launcher_surface_check.rs (Rust).
Run by test/launcher-surface.sh through test/qemu.py drive.
"""
import re
import sys
import time

import desktop
from desktop import check

SURFACE = "/work/out/test"


class DirectDesktop(desktop.Desktop):
    """The same desktop, booted from /work/out/kernel/vmlinuz + /work/out/initrd.img (DIRECT=1)."""

    def __init__(self, q, image, extra=()):
        self.q, self.user = q, desktop.recipe("DEFAULT_USER")
        self.vm = q.Vm(image, direct=True, gpu=True, extra=["-vga", "none", "-qmp", f"unix:{desktop.QMP},server=on,wait=off", *extra])
        self.qmp = None
        self.log = f"/home/{self.user}/.local/state/{desktop.recipe('PRODUCT_ID')}/sway.log"


def main(q, image):
    d = DirectDesktop(q, image)
    try:
        if not check("the desktop image boots", d.boot(), d.vm.text()[-1000:]):
            return 1
        if not check("a login of the account reaches sway", d.login(), d.why()):
            return 1
        # The foot-hosted resident of T08.18 starts with sway; end it (and its foot window)
        # before starting the surface resident on the same socket and lock.
        d.root("pkill -f '^/usr/libexec/os/os-launcher --resident' || true")
        time.sleep(2)
        started = d.in_session("(RANG_SURFACE=1 /usr/libexec/os/os-launcher --resident --show > /tmp/surface-resident.log 2>&1 &); sleep 3; pgrep -f 'os-launcher --resident'; cat /tmp/surface-resident.log")
        pid = re.search(r"^(\d+)$", started, re.M)
        if not check("the layer-surface resident is running", pid is not None, started):
            return 1
        pid = pid.group(1)
        print("surface resident pid: " + pid, flush=True)

        def show_theme(name, screenshot):
            d.in_session("rang launcher show")
            time.sleep(1.5)
            # A crop inside the card's text field, clear of the typed line and the fin.
            d.in_session("grim -t ppm -g '600,190 64x20' /tmp/launcher-surface.ppm")
            q.pull_file(d.vm, "/tmp/launcher-surface.ppm", f"{SURFACE}/{name}.ppm")
            d.in_session("swaymsg -t get_tree > /tmp/launcher-surface.tree")
            q.pull_file(d.vm, "/tmp/launcher-surface.tree", f"{SURFACE}/{name}.tree")
            shot = d.shot(screenshot, where=f"/tmp/{screenshot}.png")
            stat = d.root(f"stat -c %s /usr/libexec/os/os-launcher; ps -o pid,rss,args | awk -v p={pid} '$1==p {{v=$2; if (v ~ /m$/) {{sub(/m$/, \"\", v); print v*1024}} else print v+0}}'; awk '{{print $2 * 4}}' /proc/{pid}/statm")
            print(f"{name} measured:\n{stat}", flush=True)
            print(f"{name} screenshot: {shot}", flush=True)
            return stat

        d.in_session("(setsid foot --app-id=fullscreen.foot -f </dev/null >/dev/null 2>&1 -- sleep 3600 &); sleep 2; swaymsg '[app_id=\"^fullscreen\\.foot$\"] fullscreen'")
        foot = d.window(r"^fullscreen\.foot$")
        if not check("a fullscreen foot is open", foot is not None and foot.get("fullscreen_mode") == 1, str(d.windows())):
            return 1

        show_theme("launcher-surface-dark", "launcher-surface-dark")
        # Keys go to the layer surface, not to the fullscreen foot beneath it.
        d.type("di")
        time.sleep(1)
        typed = d.shot("launcher-surface-typed", where="/tmp/launcher-surface-typed.png")
        d.in_session("grim -t ppm -g '315,200 60x25' /tmp/launcher-surface-typed.ppm")
        q.pull_file(d.vm, "/tmp/launcher-surface-typed.ppm", f"{SURFACE}/launcher-surface-typed.ppm")
        check("typing reaches the layer surface over fullscreen foot", typed is not None and typed > 10000, str(typed))
        d.key("esc")
        d.key("esc")
        time.sleep(1)

        d.in_session("rang theme os-light")
        time.sleep(1)
        show_theme("launcher-surface-light", "launcher-surface-light")
        d.in_session("rang launcher bench --show > /tmp/launcher-surface.bench; echo status=$?")
        q.pull_file(d.vm, "/tmp/launcher-surface.bench", f"{SURFACE}/launcher-surface.bench")
        bench = d.root("cat /tmp/launcher-surface.bench")
        print("bench:\n" + bench, flush=True)
        d.in_session("rang launcher hide")
        print("launcher_surface.py: the end", flush=True)
        return 1 if desktop.fails else 0
    finally:
        d.vm.close()


if __name__ == "__main__":
    sys.exit("run by test/launcher-surface.sh")
