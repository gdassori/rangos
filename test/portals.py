"""T08.4, D08.6: thin VM driver for the portals and boxed-apps test.

test/portals.sh runs this through test/qemu.py's drive mode in the QEMU container:
it boots the desktop image with its GPU, sends test/portals-guest.sh to the guest shell,
and prints the guest transcript (PORTALS|key=value lines). All assertions are made by the
Rust checker test/portals-check.rs; this file only boots and runs the guest script.
"""
import os
import re
import sys


def recipe(name):
    with open("/work/recipe.conf", encoding="utf-8") as f:
        return re.search(rf'^{name}="?([^"\n#]*)"?', f.read(), re.M).group(1).strip()


def main(q, image):
    user, product = recipe("DEFAULT_USER"), recipe("PRODUCT_ID")
    vm = q.Vm(image, gpu=True, extra=["-vga", "none"])
    try:
        if not vm.wait_for(r"(?m)^OS-READY", q.BOOT_TIMEOUT) or not q.prime(vm):
            print("PORTALS|boot=no", flush=True)
            return 1
        print("PORTALS|boot=yes", flush=True)
        with open("/work/test/portals-guest.sh", encoding="utf-8") as f:
            guest = f.read().replace("@USER@", user).replace("@ID@", product)
        timeout = int(os.environ.get("PORTALS_TIMEOUT", "600"))
        out, rc = q.run_capture(vm, guest, timeout=timeout)
        if out is None:
            print("PORTALS|timeout=yes", flush=True)
            return 1
        sys.stdout.write(out)
        print("PORTALS|guest_rc=%s" % rc, flush=True)
        return 0
    finally:
        vm.close()


if __name__ == "__main__":
    sys.exit("run by test/portals.sh")
