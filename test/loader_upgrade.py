"""F147, F90 and F178 on an installed disk, with a firmware that has Secure Boot. Run by test/loader-upgrade.sh in the
QEMU container (test/qemu.py drive /image/<disk> /work/test/loader_upgrade.py).

Here are only the machine, its firmware and its power: every start runs one part of
test/guest-check/src/loader.rs or image.rs, whose first lines say what the parts are, and is switched off by
force right after it. The variables of the firmware outlive each start.
"""
import os
import shutil
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import power  # noqa: E402
from power import SLOW, check  # noqa: E402

FIRMWARE = "/usr/share/OVMF/OVMF_%s.secboot.fd"
VARS = "/tmp/vars.fd"


def machine(q, disk):
    return power.Machine(q, disk, [
        "-machine", "smm=on", "-global", "driver=cfi.pflash01,property=secure,value=on",
        "-drive", f"if=pflash,unit=0,format=raw,readonly=on,file={FIRMWARE % 'CODE'}",
        "-drive", f"if=pflash,unit=1,format=raw,file={VARS}",
        "-nic", "user,model=virtio-net-pci", *q.GUEST_CHECK])


def part(q, disk, name):
    m = machine(q, disk)
    try:
        return m.start(name) and m.login() and check(f"test/guest-check {name} ran to its end with every check passing",
                                                     q.guest_check(m.vm, name, m.user, 300, m.password))
    finally:
        m.vm.close()


def enrol(q, disk):
    """The loader gives the firmware the keys, and starts the machine again: that ends QEMU."""
    m = machine(q, disk)
    try:
        m.vm.p.wait(120 * SLOW)
        return check("the firmware takes the keys of this machine", m.vm.p.returncode == 0)
    except Exception as e:  # noqa: BLE001
        return check("the firmware takes the keys of this machine", False, f"{e}\n{m.vm.text()[-2000:]}")
    finally:
        m.vm.close()


def main(q, disk):
    shutil.copyfile(FIRMWARE % "VARS", VARS)
    done = part(q, disk, "loader-prepare") and enrol(q, disk) and all(
        part(q, disk, name) for name in ("loader-refused", "loader-goes-on", "loader-ends", "loader-follows", "image-follows", "image-starts"))
    print("loader_upgrade.py: the end", flush=True)
    return 0 if done and not power.fails else 1
