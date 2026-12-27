#!/usr/bin/env python3
"""T09.4 isolated OVMF pflash test; actual runtime variable evidence, not timeouts."""
import os
from pathlib import Path
import shutil
import subprocess
import sys
import threading
import time

# Reuse the repository's tested serial REPL framing without altering its
# QEMU command or shared log. Only this fixture uses persistent pflash.
import qemu

FIRMWARE = Path("/usr/share/OVMF")
CODE = FIRMWARE / "OVMF_CODE.secboot.fd"
VARS = FIRMWARE / "OVMF_VARS.secboot.fd"
EFI_GLOBAL = "8be4df61-93ca-11d2-aa0d-00e098032b8c"
PROBE_GUID = "084b331e-93d2-45e6-b913-a2922d6a1ed4"
BOOT_TIMEOUT = 120
STATE = f"""
set -eu
d=/sys/firmware/efi/efivars
grep -q ' efivarfs ' /proc/mounts || mount -t efivarfs efivarfs "$d"
value() {{
    [ "$(wc -c < "$d/$2")" -eq 5 ]
    printf '%s=' "$1"
    # BusyBox od in the image does not honor -j; the five-byte check
    # above makes the last byte unambiguously the variable payload.
    tail -c 1 "$d/$2" | od -An -tu1 | tr -d ' '
}}
value SecureBoot SecureBoot-{EFI_GLOBAL}
value SetupMode SetupMode-{EFI_GLOBAL}
"""
PROBE_STATE = STATE + f"value UnsignedRejected T094UnsignedRejected-{PROBE_GUID}\n"


class FirmwareVM(qemu.Vm):
    def __init__(self, disk: Path, vars_file: Path):
        args = [
            "qemu-system-x86_64", "-machine", "q35,smm=on",
            "-global", "driver=cfi.pflash01,property=secure,value=on",
            "-enable-kvm", "-cpu", "host", "-smp", "2", "-m", "2G",
            "-display", "none", "-monitor", "none", "-serial", "stdio",
            "-no-reboot", "-nic", "none",
            "-device", "virtio-rng-pci",
            "-drive", f"if=pflash,unit=0,format=raw,readonly=on,file={CODE}",
            "-drive", f"if=pflash,unit=1,format=raw,file={vars_file}",
            "-drive", f"file={disk},format=raw,if=none,id=esp",
            "-device", "virtio-blk-pci,drive=esp,bootindex=0",
        ]
        self.log = None
        self.buf = b""
        self.lock = threading.Lock()
        self.t0 = time.time()
        self.p = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.STDOUT)
        self.reader = threading.Thread(target=self._read, daemon=True)
        self.reader.start()

    def close(self):
        super().close()
        self.reader.join(timeout=2)
        self.p.stdin.close()
        self.p.stdout.close()


def check_guest(vm, expected, probe=False):
    if not vm.wait_for(r"(?m)^OS-READY", BOOT_TIMEOUT):
        raise RuntimeError("no OS-READY")
    if not qemu.prime(vm):
        raise RuntimeError("serial test shell unavailable")
    output, rc = qemu.run_capture(vm, PROBE_STATE if probe else STATE, timeout=30)
    if rc != 0 or output is None:
        raise RuntimeError("could not read EFI runtime variables")
    wanted = {f"SecureBoot={expected[0]}", f"SetupMode={expected[1]}"}
    if probe:
        wanted.add("UnsignedRejected=1")
    if set(output.splitlines()) != wanted:
        raise RuntimeError(f"EFI state differs: expected {sorted(wanted)}, got {output!r}")
    print("ok   - " + ", ".join(sorted(wanted)), flush=True)


def with_vm(disk, vars_file, callback):
    vm = FirmwareVM(disk, vars_file)
    try:
        callback(vm)
    except (RuntimeError, OSError) as exc:
        # The test guest holds no private keys, passwords or credentials.
        qemu.fail(vm, str(exc))
        raise
    finally:
        vm.close()


def enrol(vm):
    # systemd-boot normally resets on successful enrollment. -no-reboot
    # makes this a clean exit. The next boot is the real assertion: it
    # must reach the signed UKI with SecureBoot=1 and SetupMode=0.
    end = time.monotonic() + BOOT_TIMEOUT
    while time.monotonic() < end:
        if vm.p.poll() is not None:
            if vm.p.returncode != 0:
                raise RuntimeError(f"enrollment QEMU exited {vm.p.returncode}")
            print("ok   - enrollment returned to firmware reset", flush=True)
            return
        if vm.wait_for(r"(?m)^OS-READY", 0.1):
            # Some firmware may move directly into the UKI. Require enrolled
            # state first, then perform the explicit reboot boundary.
            check_guest(vm, (1, 0))
            vm.send("reboot -f\n")
            try:
                if vm.p.wait(timeout=30) != 0:
                    raise RuntimeError("post-enrollment reboot failed")
            except subprocess.TimeoutExpired as exc:
                raise RuntimeError("post-enrollment reboot did not exit") from exc
            print("ok   - explicit post-enrollment reset", flush=True)
            return
    raise RuntimeError("systemd-boot did not complete enrollment")


def main(work):
    if not CODE.is_file() or not VARS.is_file():
        raise RuntimeError("Secure Boot-capable OVMF split firmware missing")
    flash = work / "machine-vars.fd"
    shutil.copyfile(VARS, flash)
    if not os.access(flash, os.W_OK):
        raise RuntimeError("scratch variable store is not writable")
    with_vm(work / "setup.img", flash, lambda vm: check_guest(vm, (0, 1)))
    with_vm(work / "enroll.img", flash, enrol)
    with_vm(work / "enroll.img", flash, lambda vm: check_guest(vm, (1, 0)))
    # Reuse the same enrolled VARS, with a different ESP payload whose
    # signed probe invokes firmware LoadImage for both copies.
    with_vm(work / "negative.img", flash, lambda vm: check_guest(vm, (1, 0), probe=True))
    print("ok   - firmware LoadImage rejected unsigned UKI with EFI_ACCESS_DENIED; signed UKI started")


if __name__ == "__main__":
    try:
        main(Path(sys.argv[1]))
    except (RuntimeError, OSError, subprocess.SubprocessError) as exc:
        print(f"FAIL - {exc}", file=sys.stderr)
        sys.exit(1)
