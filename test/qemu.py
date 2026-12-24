#!/usr/bin/env python3
"""Runs inside the the QEMU test container. Boots an image in QEMU, drives the serial console.

  qemu.py boot   <image> [--direct]         exit 0 if OS-READY appears within BOOT_TIMEOUT
  qemu.py run    <image> <cmd> [--direct]   boot, run <cmd> in the guest shell, print its
                                             output, exit with its rc
  qemu.py serve  <image> <sockpath> [--direct]
                                             boot once, prime the shell, print VM-READY, then
                                             serve <cmd>s arriving on a unix socket (one
                                             request/response per connection) until killed
  qemu.py client <sockpath> <cmd>           send one <cmd> to a running "serve", print its
                                             output, exit with its rc
  qemu.py diskboot <disk.img>               boot ONLY <disk.img> (a raw, GPT-partitioned
                                             installed-system disk, its own ESP included) with
                                             OVMF; no live medium, no EXTRA_DISK. Waits for the
                                             LUKS passphrase prompt, sends $PASSPHRASE, then
                                             waits for ROOT-READY and a login prompt (T02.15).
                                             Exit 0 on success; on a rejected passphrase
                                             (re-prompt, no ROOT-READY) exits non-zero without
                                             ever reaching login, which is the expected result
                                             for that case too.

--direct skips OVMF/UEFI: boots $KERNEL/$INITRD directly with -kernel/-initrd (T10.2, D10.1
step 2b). Needs out/kernel/vmlinuz and out/initrd.img (built by rootfs()); <image> is ignored
in that mode but still required on the command line for a uniform argv shape.

--net (T03.12) gives the guest a user-mode (slirp) virtio-net NIC instead of no NIC at all.
"""
import base64, os, shutil, signal, socket, subprocess, sys, threading, time, re, tempfile

BOOT_TIMEOUT = int(os.environ.get("BOOT_TIMEOUT", "60"))
CMD_TIMEOUT = int(os.environ.get("CMD_TIMEOUT", "60"))
LOG = "/work/out/test/serial.log"
FW = "/usr/share/OVMF/OVMF.fd"
KERNEL = "/work/out/kernel/vmlinuz"
INITRD = "/work/out/initrd.img"
CMDLINE = os.environ.get("CMDLINE", "console=ttyS0 console=tty0 quiet os.test=1")


class Vm:
    def __init__(self, image, direct=False, net=False, rawdisk=False):
        args = ["qemu-system-x86_64", "-machine", "q35", "-m", "2G", "-enable-kvm", "-cpu", "host",
                "-smp", "2", "-display", "none", "-monitor", "none",
                "-serial", "stdio", "-no-reboot",
                "-device", "virtio-rng-pci"]
        # NET=1 (T03.12): a user-mode (slirp) NIC, reaching the host's own network/internet
        # through the test container; without it the guest has no NIC at all (boots faster,
        # and exercises the no-network path).
        args += ["-nic", "user,model=virtio-net-pci"] if net else ["-nic", "none"]
        if direct:
            for p in (KERNEL, INITRD):
                if not os.path.isfile(p):
                    raise SystemExit(f"--direct: missing {p} (run ./build.sh rootfs first)")
            args += ["-kernel", KERNEL, "-initrd", INITRD, "-append", CMDLINE]
        elif rawdisk:
            # diskboot (T02.15): <image> is already a whole, GPT-partitioned disk with its own
            # ESP (systemd-boot at \EFI\BOOT\BOOTX64.EFI) - attach it as-is, no vvfat wrapper,
            # no live medium, no EXTRA_DISK.
            args += ["-bios", FW, "-drive", f"file={image},format=raw,if=virtio"]
        elif image.endswith(".iso") and os.environ.get("ISO_AS_DISK"):  # hybrid check: ISO as a raw USB stick
            args += ["-bios", FW, "-device", "qemu-xhci",
                     "-drive", f"file={image},format=raw,if=none,id=usb,readonly=on",
                     "-device", "usb-storage,drive=usb,bootindex=0"]
        elif image.endswith(".iso"):
            args += ["-bios", FW, "-drive", f"file={image},format=raw,media=cdrom,readonly=on"]
        else:
            esp = tempfile.mkdtemp(prefix="esp")
            os.makedirs(f"{esp}/EFI/BOOT")
            shutil.copyfile(image, f"{esp}/EFI/BOOT/BOOTX64.EFI")
            args += ["-bios", FW, "-drive", f"file=fat:rw:{esp},format=raw,if=virtio"]
        extra_disk = os.environ.get("EXTRA_DISK")
        if extra_disk and not rawdisk:  # extra virtio-blk disk (/dev/vda in the guest; the ESP shifts to vdb), e.g. a FAT test image
            args += ["-drive", f"file={extra_disk},format=raw,if=none,id=extra",
                     "-device", "virtio-blk-pci,drive=extra"]
        os.makedirs(os.path.dirname(LOG), exist_ok=True)
        self.log = open(LOG, "wb")
        self.chown()
        self.buf = b""
        self.lock = threading.Lock()
        self.t0 = time.time()
        self.p = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.STDOUT)
        threading.Thread(target=self._read, daemon=True).start()

    def chown(self):
        # /dev/kvm is only accessible to the container's root: hand the log back to the host user.
        for p in (os.path.dirname(LOG), LOG):
            try:
                os.chown(p, int(os.environ["HOST_UID"]), int(os.environ["HOST_GID"]))
            except (KeyError, OSError):
                pass

    def _read(self):
        while True:
            b = os.read(self.p.stdout.fileno(), 65536)
            if not b:
                return
            with self.lock:
                self.buf += b
                self.log.write(b)
                self.log.flush()

    def text(self):
        with self.lock:
            return self.buf.decode("utf-8", "replace").replace("\r", "")

    def wait_for(self, regex, timeout, start=0):
        """Wait for regex in the output after offset start; return its match or None."""
        end = time.time() + timeout
        rx = re.compile(regex)
        while time.time() < end:
            m = rx.search(self.text(), start)
            if m:
                return m
            if self.p.poll() is not None:
                return rx.search(self.text(), start)
            time.sleep(0.05)
        return None

    def send(self, s):
        self.p.stdin.write(s.encode())
        self.p.stdin.flush()

    def close(self):
        if self.p.poll() is None:
            self.p.kill()
        self.p.wait()


def fail(vm, why):
    sys.stderr.write(f"FAIL: {why}\n--- last 30 serial lines ---\n")
    sys.stderr.write("\n".join(vm.text().splitlines()[-30:]) + "\n")
    return 1


def sync(vm, tag):
    """Send an echo whose output differs from its echoed input; wait for it."""
    pos = len(vm.text())
    vm.send(f"echo {tag}$((6*7))\n")
    return vm.wait_for(rf"{tag}42", 20, pos)


def prime(vm):
    """Wait for a shell on the serial console and silence local echo. Returns True/False."""
    for _ in range(10):  # the getty may still be starting: retry until a shell answers
        if sync(vm, "SYNC"):
            break
    else:
        return False
    vm.send("stty -echo\n")
    return bool(sync(vm, "QUIET"))


def run_capture(vm, cmd, timeout=CMD_TIMEOUT):
    """Run <cmd> on an already-primed shell. Returns (output, rc) or (None, None) on timeout."""
    b64 = base64.b64encode(cmd.encode()).decode()
    pos = len(vm.text())
    # A single serial line is capped by the guest tty's canonical line discipline (Linux
    # N_TTY, ~4096 bytes): a long <cmd> (e.g. T02.15's mkinstalled.sh) must be fed to the
    # guest in chunks, appended into one file, never sent as one oversized line.
    vm.send("rm -f /tmp/cmd.b64\n")
    chunk = 2048
    for i in range(0, len(b64), chunk):
        vm.send(f"printf %s '{b64[i:i + chunk]}' >> /tmp/cmd.b64\n")
    vm.send("base64 -d /tmp/cmd.b64 > /tmp/cmd.sh; rm -f /tmp/cmd.b64; echo @@B$((6*7))@@; "
            "sh /tmp/cmd.sh 2>&1; printf '\\n@@E%s@@\\n' $?\n")
    m = vm.wait_for(r"@@E(\d+)@@", timeout, pos)
    if not m:
        return None, None
    t = vm.text()
    out = t[t.index("@@B42@@", pos) + len("@@B42@@\n"):m.start() - 1]
    out = out if out.endswith("\n") or not out else out + "\n"
    return out, int(m.group(1))


def run(vm, cmd):
    """Fresh-VM mode (run.sh): prime, run once, print, return rc."""
    if not prime(vm):
        return fail(vm, "no shell on the serial console")
    out, rc = run_capture(vm, cmd)
    if out is None:
        return fail(vm, f"command did not finish within {CMD_TIMEOUT}s")
    sys.stdout.write(out)
    return rc


def boot_vm(image, direct, net=False):
    vm = Vm(image, direct=direct, net=net)
    if not vm.wait_for(r"(?m)^OS-READY", BOOT_TIMEOUT):
        rc = fail(vm, f"no OS-READY within {BOOT_TIMEOUT}s")
        vm.close()
        return None, rc
    return vm, 0


def diskboot(image):
    """T02.15: boot an installed disk alone, unlock LUKS over the serial console with
    $PASSPHRASE, then wait for the ROOT-READY test marker and a login prompt. A wrong
    passphrase is expected to re-prompt (or fail) and never reach ROOT-READY; that is
    reported as a plain, non-crashing failure (rc 1), not a harness error."""
    passphrase = os.environ.get("PASSPHRASE", "")
    vm = Vm(image, rawdisk=True)
    try:
        if not vm.wait_for(r"nter passphrase", BOOT_TIMEOUT):
            return fail(vm, "no LUKS passphrase prompt")
        t_prompt = time.time()
        vm.send(passphrase + "\n")
        m = vm.wait_for(r"ROOT-READY|nter passphrase", BOOT_TIMEOUT, start=len(vm.text()))
        if not m:
            return fail(vm, "no ROOT-READY and no re-prompt after the passphrase")
        if "ROOT-READY" not in m.group(0):
            sys.stdout.write("DISKBOOT: passphrase rejected, re-prompted\n")
            return 1
        if not vm.wait_for(r"[Ll]ogin:", 30):
            return fail(vm, "ROOT-READY but no login prompt")
        elapsed = time.time() - vm.t0
        to_root_ready = time.time() - t_prompt
        print(f"DISKBOOT: ROOT-READY {to_root_ready:.1f}s after the passphrase, "
              f"login prompt {elapsed:.1f}s after boot")
        return 0
    finally:
        vm.close()


def serve(image, sockpath, direct, net=False):
    vm, rc = boot_vm(image, direct, net)
    if vm is None:
        return rc
    try:
        elapsed = time.time() - vm.t0
        if not prime(vm):
            return fail(vm, "no shell on the serial console")
        if os.path.exists(sockpath):
            os.remove(sockpath)
        srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        srv.bind(sockpath)
        srv.listen(8)
        os.chmod(sockpath, 0o666)
        run_lock = threading.Lock()
        stop = threading.Event()

        def on_signal(sig, frame):
            stop.set()
            try:
                srv.close()
            except OSError:
                pass

        signal.signal(signal.SIGTERM, on_signal)
        signal.signal(signal.SIGINT, on_signal)

        print(f"VM-READY after {elapsed:.1f}s, socket {sockpath}", flush=True)
        while not stop.is_set():
            try:
                conn, _ = srv.accept()
            except OSError:
                break
            threading.Thread(target=_handle, args=(vm, conn, run_lock), daemon=True).start()
        return 0
    finally:
        vm.close()


def _handle(vm, conn, run_lock):
    try:
        data = b""
        conn.settimeout(CMD_TIMEOUT + 5)
        while not data.endswith(b"\n"):
            chunk = conn.recv(65536)
            if not chunk:
                return
            data += chunk
        cmd = base64.b64decode(data.strip()).decode("utf-8", "replace")
        with run_lock:
            out, rc = run_capture(vm, cmd)
        if out is None:
            out, rc = f"FAIL: command did not finish within {CMD_TIMEOUT}s\n", 1
        payload = f"RC{rc} " + base64.b64encode(out.encode()).decode() + "\n"
        conn.sendall(payload.encode())
    except (OSError, ValueError):
        pass
    finally:
        conn.close()


def client(sockpath, cmd):
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.settimeout(CMD_TIMEOUT + 10)
    try:
        s.connect(sockpath)
    except OSError as e:
        sys.stderr.write(f"FAIL: cannot reach {sockpath}: {e}\n")
        return 1
    s.sendall(base64.b64encode(cmd.encode()) + b"\n")
    data = b""
    while True:
        chunk = s.recv(65536)
        if not chunk:
            break
        data += chunk
    s.close()
    line = data.decode("utf-8", "replace").rstrip("\n")
    m = re.match(r"^RC(\d+) (.*)$", line, re.S)
    if not m:
        sys.stderr.write(f"FAIL: malformed response from serve: {line!r}\n")
        return 1
    rc, out_b64 = m.group(1), m.group(2)
    out = base64.b64decode(out_b64).decode("utf-8", "replace") if out_b64 else ""
    sys.stdout.write(out)
    return int(rc)


def main():
    argv = sys.argv[1:]
    direct = "--direct" in argv
    net = "--net" in argv
    argv = [a for a in argv if a not in ("--direct", "--net")]
    mode = argv[0]

    if mode == "client":
        return client(argv[1], argv[2])

    image = argv[1]
    if mode != "serve" and (not os.path.isfile(image) or os.path.getsize(image) == 0) and not direct:
        sys.stderr.write(f"FAIL: {image} is not a non-empty file\n")
        return 1

    if mode == "serve":
        return serve(image, argv[2], direct, net)

    if mode == "diskboot":
        return diskboot(image)

    vm, rc = boot_vm(image, direct, net)
    if vm is None:
        return rc
    try:
        if mode == "boot":
            print(f"OS-READY after {time.time() - vm.t0:.1f}s")
            return 0
        return run(vm, argv[2])
    finally:
        vm.close()


sys.exit(main())
