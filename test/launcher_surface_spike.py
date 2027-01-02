"""T08.19 spike driver: boots sway under QEMU (direct kernel/initrd), starts the layer-surface
spike binary, photographs it with grim, checks its keyboard focus, and pulls the evidence out.
Glue only: the fixed-point pixel check is in Rust (test/launcher_surface_check.rs).
"""
import os
import re
import sys
import time

import desktop
from desktop import check

app_id = desktop.recipe("PRODUCT_ID") + ".launcher"


class DirectDesktop(desktop.Desktop):
    """The same desktop, booted from /work/out/kernel/vmlinuz + /work/out/initrd.img."""

    def __init__(self, q, image, extra=()):
        self.q, self.user = q, desktop.recipe("DEFAULT_USER")
        self.vm = q.Vm(image, direct=True, gpu=True, extra=["-vga", "none", "-qmp", f"unix:{desktop.QMP},server=on,wait=off", *extra])
        self.qmp = None
        self.log = f"/home/{self.user}/.local/state/{desktop.recipe('PRODUCT_ID')}/sway.log"


def main(q, image):
    d = DirectDesktop(q, image)
    try:
        if not check("desktop boots", d.boot(), d.vm.text()[-1000:]):
            return 1
        if not check("login reaches sway", d.login(), d.why()):
            return 1
        d.in_session("rang launcher hide")
        time.sleep(1)
        # Start the spike binary as the session's user, with the session's Wayland socket.
        started = d.in_session("(/usr/libexec/os/os-launcher --surface-spike > /tmp/spike.log 2>&1 &) ; sleep 3; pgrep -f os-launcher.*surface-spike; cat /tmp/spike.log")
        print("spike log:\n" + started, flush=True)
        pid = re.search(r"^(\d+)$", started, re.M)
        if not check("spike process is running", pid is not None, started):
            return 1
        pid = pid.group(1)
        d.type("di")
        time.sleep(1)
        shot = d.shot("surface-spike", where="/tmp/spike.png")
        ppm = d.in_session("grim -t ppm -g '640,400 32x16' /tmp/spike.ppm; echo status=$?; wc -c /tmp/spike.ppm")
        print("ppm:\n" + ppm, flush=True)
        print("pulled: " + str(q.pull_file(d.vm, "/tmp/spike.ppm", f"{desktop.OUT}/surface-spike.ppm")), flush=True)
        stat = d.root(f"stat -c %s /usr/libexec/os/os-launcher; ps -o pid,rss,args | awk '$1=={pid} {{print $2}}'; awk '{{print $2 * 4}}' /proc/{pid}/statm")
        print("measured:\n" + stat, flush=True)
        d.key("esc")
        time.sleep(2)
        end = d.root("cat /tmp/spike.log; pgrep -f os-launcher.*surface-spike || echo GONE")
        print("after Esc:\n" + end, flush=True)
        check("Esc reached the layer surface (exclusive keyboard)", "GONE" in end, end)
        check("grim wrote a PNG", shot is not None and shot > 5000, str(shot))
        return 1 if desktop.fails else 0
    finally:
        d.vm.close()


if __name__ == "__main__":
    sys.exit("run by test/launcher-surface-spike.sh")
