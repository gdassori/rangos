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
  qemu.py diskboot <disk.img> [cmd]         boot ONLY <disk.img> (a raw, GPT-partitioned
                                             installed-system disk, its own ESP included) with
                                             OVMF; no live medium, no EXTRA_DISK. Waits for the
                                             LUKS passphrase prompt, sends the passphrase read
                                             from the file $PASSPHRASE_FILE names, then
                                             waits for ROOT-READY and a login prompt (T02.15).
                                             Exit 0 on success; on a rejected passphrase
                                             (re-prompt, no ROOT-READY) exits non-zero without
                                             ever reaching login, which is the expected result
                                             for that case too. [cmd] (T11.1, optional): log in
                                             as $LOGIN_USER with the password read from the
                                             file $LOGIN_PASS_FILE names, run <cmd> on the
                                             resulting shell, print its output, exit with its
                                             own rc instead of 0. If <cmd> runs `doas`, each
                                             of its password prompts is answered with that
                                             same password; if $CONFIRM_PROMPT (a regular
                                             expression) is set, each match of it in the
                                             output is answered with "y" (T05.2: `ao` asks
                                             before it installs). --net as below (T05.2).
  qemu.py desktopboot <disk.img> <outdir>   T10.13: like diskboot, but for a DESKTOP=1 disk
                                             (test/mkinstalled.sh): after ROOT-READY, waits
                                             for sway + chromium's SMOKE-STEP/SMOKE-DONE
                                             markers, pulls the 3 PNGs + result.txt +
                                             devtools.json out over the serial shell (base64),
                                             and writes <outdir>/run.json. Exit 0 only if
                                             every step passed and the DevTools page matches
                                             github.com/"GitHub". MEM (default 2G) and
                                             SMOKE_TIMEOUT (default 120s per step) are env
                                             overrides; COMMIT_SHA/RUN_DATE are recorded in
                                             run.json verbatim if set.
  qemu.py screen <disk.img> <case>          T02.19: boot an installed disk with a screen and
                                             talk to it there: see test/screen.py.
                                             $PASSPHRASE_FILE as above.
  qemu.py drive <image> <script.py>        T08.1: a test that needs more than one command and
                                             one answer (keys typed at the guest's keyboard, a
                                             picture of its screen). main(<this module>,
                                             <image>) of the script boots what it wants with
                                             Vm and returns the exit status.
  qemu.py keyboard <image> <case>           F95: the keys of a keyboard that is not US, on the
                                             medium and on an installed disk: see
                                             test/keyboard.py.
  qemu.py film <disk.img> <outdir>          F80: boot the same disk with a screen, use it as
                                             a person does and record the screen: see
                                             test/film_record.py. $PASSPHRASE_FILE,
                                             $LOGIN_USER and $LOGIN_PASS_FILE as above.

--direct skips OVMF/UEFI: boots $KERNEL/$INITRD directly with -kernel/-initrd (T10.2, D10.1
step 2b). Needs out/kernel/vmlinuz and out/initrd.img (built by rootfs()); <image> is ignored
in that mode but still required on the command line for a uniform argv shape.

--net (T03.12) gives the guest a user-mode (slirp) virtio-net NIC instead of no NIC at all.

$LIVE_FIRST (T10.11, optional; "boot", "run" and "serve" of an .efi image): the firmware is
told to boot the live image and nothing else (bootindex 0 on its drive), whatever the extra
disk holds. Without it the firmware chooses, which is only safe while the extra disk has no
boot loader of its own: an installed disk has one. This is the person choosing the live
medium in the firmware's boot menu. The device names in the guest stay as they are.

$DISK_BUS (T02.3, optional; .efi images only): the disk the firmware boots the image from,
"virtio" (the default, /dev/vdX in the guest) or "nvme" (/dev/nvme0n1).

Secrets (F30) never travel on an argv or in an environment variable, only as files:
$PASSPHRASE_FILE and $LOGIN_PASS_FILE name files whose content is typed at the guest's own
no-echo prompts (in "run" mode too, T10.11: when <cmd> runs `cryptsetup` and it asks for the
passphrase of a device, the content of $PASSPHRASE_FILE is typed there; with diskboot, when
<cmd> runs `passwd`, the content of $NEW_PASS_FILE is the new password), and $GUEST_FILES
("<path here>:<path in the guest>", blank-separated; "run" mode only) names small files
copied into the guest before <cmd> runs, over the serial line with the tty's echo off - so
that neither the serial log nor a process list ever shows them.
"""
import base64, importlib.util, json, os, shutil, signal, socket, subprocess, sys, threading, time, re, tempfile

BOOT_TIMEOUT = int(os.environ.get("BOOT_TIMEOUT", "60"))
CMD_TIMEOUT = int(os.environ.get("CMD_TIMEOUT", "60"))
SMOKE_TIMEOUT = int(os.environ.get("SMOKE_TIMEOUT", "120"))
MEM = os.environ.get("MEM", "2G")
LOG = "/work/out/test/serial.log"
FW = "/usr/share/OVMF/OVMF.fd"
KERNEL = "/work/out/kernel/vmlinuz"
INITRD = "/work/out/initrd.img"
CMDLINE = os.environ.get("CMDLINE", "console=ttyS0 console=tty0 quiet os.test=1")


class Vm:
    def __init__(self, image, direct=False, net=False, rawdisk=False, gpu=False, extra=(), screen="", more_cmdline="", serial_log=True,
                 keep=False):
        args = ["qemu-system-x86_64", "-machine", "q35", "-m", MEM, "-enable-kvm", "-cpu", "host",
                "-smp", "2", "-display", "none", "-monitor", "none",
                "-serial", "stdio", "-no-reboot",
                "-device", "virtio-rng-pci"]
        if os.environ.get("RTC"):  # what the hardware clock says at the start (T03.5)
            args += ["-rtc", "base=" + os.environ["RTC"]]
        # gpu=True (T10.13 desktopboot): a virtio-gpu-pci device gives the guest a KMS/DRM
        # node (/dev/dri/cardN) even with -display none on the host side - sway's DRM backend
        # needs that node to come up at all; it renders into it with pixman (no virgl/3D here).
        if gpu:
            args += ["-device", "virtio-gpu-pci"]
        # screen=<path of a socket> (F80, test/film_record.py; T02.19, test/screen.py): a plain
        # VGA screen of 1280x800 and a USB tablet, driven and photographed from outside through
        # a QMP monitor on that socket.
        if screen:
            args += ["-vga", "none", "-device", "VGA,edid=on,xres=1280,yres=800",
                     "-device", "qemu-xhci", "-device", "usb-tablet",
                     "-qmp", f"unix:{screen},server=on,wait=off"]
        # more_cmdline: words added from outside to the kernel command line an installed disk
        # has of its own, through SMBIOS (systemd's stub appends them). In a value of QEMU's a
        # comma is written twice.
        if more_cmdline:
            args += ["-smbios", "type=11,value=io.systemd.stub.kernel-cmdline-extra=" + more_cmdline.replace(",", ",,")]
        # NET=1 (T03.12): a user-mode (slirp) NIC, reaching the host's own network/internet
        # through the test container; without it the guest has no NIC at all (boots faster,
        # and exercises the no-network path).
        # $NET_MODEL (T02.17): that card instead of the virtio one.
        nic = os.environ.get("NET_MODEL") or "virtio-net-pci"
        if net and nic == "usb-net":  # a USB adapter, on a controller of its own
            args += ["-device", "qemu-xhci,id=netusb", "-netdev", "user,id=net0",
                     "-device", "usb-net,netdev=net0,bus=netusb.0"]
        else:
            args += ["-nic", f"user,model={nic}"] if net else ["-nic", "none"]
        live_device = []  # $LIVE_FIRST: the live medium's own device, with a boot index
        if direct:
            for p in (KERNEL, INITRD):
                if not os.path.isfile(p):
                    raise SystemExit(f"--direct: missing {p} (run ./build.sh rootfs first)")
            args += ["-kernel", KERNEL, "-initrd", INITRD, "-append", CMDLINE]
        elif rawdisk:
            # diskboot (T02.15): <image> is already a whole, GPT-partitioned disk with its own
            # ESP (systemd-boot at \EFI\BOOT\BOOTX64.EFI) - attach it as-is, no vvfat wrapper,
            # no live medium, no EXTRA_DISK.
            # With a screen nothing of this boot is written to it (snapshot), unless the test
            # goes on with the same disk (keep).
            args += ["-bios", FW, "-drive", f"file={image},format=raw,if=virtio" + (",snapshot=on" if screen and not keep else "")]
        elif image.endswith(".iso") and os.environ.get("ISO_AS_DISK"):  # the ISO on a USB stick, which can be written to (F136)
            args += ["-bios", FW, "-device", "qemu-xhci",
                     "-drive", f"file={image},format=raw,if=none,id=usb,snapshot=on",
                     "-device", "usb-storage,drive=usb,bootindex=0"]
        elif image.endswith(".iso"):
            args += ["-bios", FW, "-drive", f"file={image},format=raw,media=cdrom,readonly=on"]
        else:
            esp = tempfile.mkdtemp(prefix="esp")
            os.makedirs(f"{esp}/EFI/BOOT")
            shutil.copyfile(image, f"{esp}/EFI/BOOT/BOOTX64.EFI")
            if os.environ.get("DISK_BUS") == "nvme":
                args += ["-bios", FW, "-drive", f"file=fat:rw:{esp},format=raw,if=none,id=live"]
                live_device = ["-device", "nvme,drive=live,serial=live"
                               + (",bootindex=0" if os.environ.get("LIVE_FIRST") else "")]
            elif os.environ.get("LIVE_FIRST"):
                # Its device is added below, after the extra disk's: the same order as the
                # device `if=virtio` creates by itself, so the guest's names do not change.
                args += ["-bios", FW, "-drive", f"file=fat:rw:{esp},format=raw,if=none,id=live"]
                live_device = ["-device", "virtio-blk-pci,drive=live,bootindex=0"]
            else:
                args += ["-bios", FW, "-drive", f"file=fat:rw:{esp},format=raw,if=virtio"]
        extra_disk = os.environ.get("EXTRA_DISK")
        if extra_disk and not rawdisk:  # extra virtio-blk disk (/dev/vda in the guest; the ESP shifts to vdb), e.g. a FAT test image
            args += ["-drive", f"file={extra_disk},format=raw,if=none,id=extra"]
            if os.environ.get("EXTRA_BUS") == "usb":  # F120: the kernel finds it a second or more after its controller
                args += ["-device", "qemu-xhci,id=extrausb", "-device", "usb-storage,drive=extra,bus=extrausb.0"]
            else:
                args += ["-device", "virtio-blk-pci,drive=extra"]
            # A second one (T11.3: the disk an install must leave alone).
            extra_disk2 = os.environ.get("EXTRA_DISK2")
            if extra_disk2:
                drive = f"file={extra_disk2},format=raw"
                if os.environ.get("BAD_SECTOR"):  # its reads end with EIO (F141)
                    drive = (f"driver=raw,file.driver=blkdebug,file.image.driver=file,file.image.filename={extra_disk2}"
                             ",file.inject-error.0.event=none,file.inject-error.0.iotype=read,file.inject-error.0.errno=5"
                             f",file.inject-error.0.sector={os.environ['BAD_SECTOR']}")
                args += ["-drive", f"{drive},if=none,id=extra2",
                         "-device", "virtio-blk-pci,drive=extra2"]
        args += live_device
        args += extra  # more arguments of QEMU, for a script of the "drive" mode (T08.1)
        # serial_log=False (T02.19, test/screen.py): what comes on the serial line is held in
        # memory (text()) and written nowhere. The log of an earlier machine goes, as it does
        # when a new one is written: it would pass for this one's.
        self.log = None
        if serial_log:
            os.makedirs(os.path.dirname(LOG), exist_ok=True)
            self.log = open(LOG, "wb")
            self.chown()
        elif os.path.exists(LOG):
            os.remove(LOG)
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
                if self.log:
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


def sync(vm, tag, timeout=20):
    """Send an echo whose output differs from its echoed input; wait for it."""
    pos = len(vm.text())
    vm.send(f"echo {tag}$((6*7))\n")
    return vm.wait_for(rf"{tag}42", timeout, pos)


def prime(vm, stop_at_login=False):
    """Wait for a shell on the serial console and silence local echo. Returns True/False."""
    for _ in range(10):  # the getty may still be starting: retry until a shell answers
        if sync(vm, "SYNC"):
            break
        # run.sh is for an already open test shell. A real login prompt is
        # not a slow shell: stop rather than repeatedly typing commands as usernames.
        if stop_at_login and re.search(r"(?m)^[\w.-]+ login:[ \t]*", vm.text()):
            return False
    else:
        return False
    vm.send("stty -echo\n")
    return bool(sync(vm, "QUIET"))


# The prompt `doas` writes on the tty when it asks for the caller's password.
DOAS_PROMPT = r"doas \([^)\n]*\) password: "
# The prompt `cryptsetup` writes on the tty when it asks for the passphrase of a device.
LUKS_PROMPT = r"Enter passphrase for [^:\n]+: "
# A <cmd> gets at most this many prompts answered: a loop of prompts must end in a timeout.
MAX_ANSWERS = 40


# What is sent to the guest over the serial line can lose characters (F123): the kernel of a
# machine that wakes sets the serial port up again, and what arrives meanwhile is gone, up to
# eleven characters in a row, without a word in its log (it is no overrun). So nothing sent is
# run before the guest has said what arrived, and it is sent this many times at most.
SENDS = 3
# The seconds an answer that says what arrived may take, at least.
ANSWER = 20.0
# What is sent becomes this file in the guest, with .b64 and .sh after it.
CMD = "/tmp/cmd"


def cksum(data):
    """What `cksum` prints for these bytes (POSIX): "<CRC> <size>"."""
    crc, n = 0, len(data)
    for byte in data + n.to_bytes((n.bit_length() + 7) // 8, "little"):
        crc ^= byte << 24
        for _ in range(8):
            crc = (crc << 1 ^ (0x04C11DB7 if crc & 0x80000000 else 0)) & 0xFFFFFFFF
    return f"{crc ^ 0xFFFFFFFF} {n}"


def patience(end, timeout):
    """The seconds to wait for one answer that says what arrived, for a command that has <timeout>
    seconds until <end>: never more than half of what is left, so that another attempt fits."""
    return max(0.0, min(max(ANSWER, timeout / 10), (end - time.time()) / 2))


def damaged(vm, what, n, answered, end):
    """Says that attempt <n> of sending <what> went wrong. Without an answer the shell may still
    wait for the end of a line that came damaged (an open quote, say): Ctrl-C ends that, and with
    it what the shell has read by then; so a moment later it is asked until it answers, or
    until <end> comes near."""
    sys.stderr.write(f"qemu.py: {what} did not arrive in the guest as it was sent (attempt {n} of {SENDS})\n")
    if not answered:
        vm.send("\x03")
        time.sleep(0.3)
        any(sync(vm, "AGAIN", min(ANSWER, (end - time.time()) / 4)) for _ in range(3))


def deliver(vm, script, end, timeout):
    """Writes <script> (bytes) to CMD.sh in the guest; True once it is there, whole."""
    b64 = base64.b64encode(script).decode()
    for n in range(1, SENDS + 1):
        pos = len(vm.text())
        # A single serial line is capped by the guest tty's canonical line discipline (Linux
        # N_TTY, ~4096 bytes): a long <cmd> (e.g. T02.15's mkinstalled.sh) must be fed to the
        # guest in chunks, appended into one file, never sent as one oversized line.
        vm.send(f"rm -f {CMD}.b64\n")
        chunk = 2048
        for i in range(0, len(b64), chunk):
            vm.send(f"printf %s {b64[i:i + chunk]} >> {CMD}.b64\n")
        vm.send(f"base64 -d {CMD}.b64 > {CMD}.sh; rm -f {CMD}.b64; echo @@C$((6*7)) {n} $(cksum < {CMD}.sh)@@\n")
        m = vm.wait_for(rf"@@C42 {n} (.*)@@", patience(end, timeout), pos)
        if m and m.group(1) == cksum(script):
            return True
        damaged(vm, "a command", n, m, end)
    return False


def run_capture(vm, cmd, timeout=CMD_TIMEOUT, doas_secret="", confirm="", luks_secret="", new_secret="", data=None):
    """Run <cmd> on an already-primed shell. Returns (output, rc) or (None, None) on timeout, or
    if <cmd> did not reach the guest whole (F123): then nothing of it was run, and stderr says so.
    It is never run twice. <timeout> is for all of it, from the first character sent: what a damaged
    line costs comes off the time <cmd> has, and is next to nothing unless the guest does not
    answer at all. The answers to prompts are typed as a person does, unchecked: a wrong
    one is refused by whoever asked.

    doas_secret (diskboot only): the logged-in user's password. Whenever <cmd> makes `doas`
    ask for it, it is typed at that no-echo prompt.
    confirm (diskboot only): a regular expression; whenever the output of <cmd> matches it
    (a yes/no question on the tty), "y" is typed.
    luks_secret (run only, T10.11): the passphrase of a LUKS volume. Whenever <cmd> makes
    `cryptsetup` ask for one, it is typed at that no-echo prompt.
    new_secret (diskboot only, T05.13): the password the logged-in user changes to. When
    <cmd> runs `passwd`, the one of now and this one are typed at its no-echo prompts; from
    then on it is the one `doas` gets.
    data: a line that is typed whenever <cmd> prints @@P42@@ (push_file)."""
    # The first line of the script is for the shell on the serial line, which reads it with `.`:
    # so what starts <cmd> and marks its output has arrived whole too, and a damaged line that
    # should start it does nothing. Then `sh` runs the script, which unlinks itself before the
    # first command: it cannot run a second time, and a logged-in user's script does not appear
    # in the ownership audit or survive a failed run.
    script = (f"[ \"${{1:-}}\" = run ] || {{ echo @@B42@@; sh {CMD}.sh run 2>&1; printf '\\n@@E%s@@\\n' $?; return; }}; "
              'shift; rm -f "$0" || exit 125\n' + cmd)
    end = time.time() + timeout
    if not deliver(vm, script.encode(), end, timeout):
        sys.stderr.write(f"FAIL: a command did not reach the guest whole in {SENDS} attempts: it was not run\n")
        return None, None
    pos = len(vm.text())
    for n in range(1, SENDS + 1):
        vm.send(f". {CMD}.sh\n")
        if vm.wait_for(r"@@B42@@\n", patience(end, timeout), pos):
            break
        damaged(vm, "the start of a command", n, None, end)
    else:
        sys.stderr.write(f"FAIL: a command did not start in the guest in {SENDS} attempts\n")
        return None, None
    pattern = r"@@E(?P<rc>\d+)@@"
    if doas_secret:
        pattern += "|(?P<doas>" + DOAS_PROMPT + ")"
    if confirm:
        pattern += "|(?P<confirm>" + confirm + ")"
    if luks_secret:
        pattern += "|(?P<luks>" + LUKS_PROMPT + ")"
    if new_secret:  # the prompts of `passwd`, in this order: busybox's, or shadow's through PAM
        pattern += ("|(?P<passwd_old>(?:Old|Current) password: )|(?P<passwd_new>New password: )"
                    "|(?P<passwd_again>Retype (?:new )?password: )")
    if data is not None:
        pattern += "|(?P<data>@@P42@@)"
    seen = pos
    answers = 0
    while True:
        m = vm.wait_for(pattern, max(0.0, end - time.time()), seen)
        if not m or m.group("rc") is not None:
            break
        if answers >= MAX_ANSWERS:
            m = None
            break
        answers += 1
        asked = m.groupdict()
        if asked.get("doas"):
            reply = doas_secret
        elif asked.get("luks"):
            reply = luks_secret
        elif asked.get("passwd_old"):
            reply = doas_secret
        elif asked.get("passwd_new"):
            reply = new_secret
        elif asked.get("passwd_again"):
            reply = doas_secret = new_secret
        elif asked.get("data"):
            reply = data
        else:
            reply = "y"
        vm.send(reply + "\n")
        seen = m.end()
    if not m:
        return None, None
    t = vm.text()
    out = t[t.index("@@B42@@\n", pos) + len("@@B42@@\n"):m.start() - 1]
    out = out if out.endswith("\n") or not out else out + "\n"
    return out, int(m.group("rc"))


# More arguments of QEMU for a machine that runs test/guest-check: the program is its last disk,
# and it presses the keys of the machine through a monitor of its own.
GUEST_CHECK = ["-drive", "file=/work/out/test/guest-check,format=raw,if=virtio,readonly=on",
               "-qmp", "tcp:127.0.0.1:4445,server=on,wait=off"]
# After these, for a machine without a network card: that monitor on its second serial port.
KEYS_BY_SERIAL = ["-chardev", "socket,id=keys,host=127.0.0.1,port=4445", "-device", "isa-serial,chardev=keys"]


def guest_check(vm, what, user, timeout, secret="", more=""):
    """Runs test/guest-check <what> in the guest: the work and the checks are all its own. Prints
    what it says. True if it came to its end with every check passing. With a secret, the password
    of the logged-in user, it is started through doas."""
    slow, doas = max(CMD_TIMEOUT / 60, 1), "doas " if secret else ""
    out, _ = run_capture(vm, f"""for d in /dev/vd?; do {doas}head -c 4 "$d" | grep -q ELF && break; done
{doas}install -m 755 "$d" /tmp/guest-check && {doas}/tmp/guest-check {what} {user} {slow} {more}""",
                         timeout=timeout * slow, doas_secret=secret)
    print(out or "(no answer in time)\n" + vm.text()[-3000:], flush=True)
    return "guest-check: the end, every check passed" in (out or "").split("\n")


def gpu_fault(vm, timeout=CMD_TIMEOUT):
    """What is wrong with the nodes of the graphics card, "" if nothing is: each device of
    /sys/class/drm has its node in /dev, and it is that device's (F107: the initramfs took the
    node of the card away, for good). For a machine that has a card; <vm> has an answering shell."""
    out, _ = run_capture(vm, r"""
for d in /sys/class/drm/*/dev; do
	[ -e "$d" ] || { echo "GPU: the kernel has no graphics card"; break; }
	n=$(sed -n 's/^DEVNAME=//p' "${d%dev}uevent"); want=$(cat "$d")
	if have=$(stat -c '%t 0x%T' "/dev/$n" 2>/dev/null); then have=$((0x${have% *})):$((${have#* })); else have=none; fi
	[ "$have" = "$want" ] || echo "GPU: /dev/$n: it should be $want, it is $have"
done
echo GPU-LOOKED""", timeout=timeout)
    if "GPU-LOOKED" not in (out or ""):
        return "the nodes of the graphics card could not be looked at"
    return "; ".join(re.findall(r"(?m)^GPU: (.*?)\r?$", out))


def secret_from(var):
    """The content of the file the environment variable <var> names, without a trailing
    newline; "" if the variable is unset or empty. Only the path is ever in the environment."""
    path = os.environ.get(var, "")
    if not path:
        return ""
    with open(path, encoding="utf-8") as f:
        return f.read().rstrip("\n")


# One canonical-mode tty line (Linux N_TTY) holds at most 4095 bytes: push_file sends a whole
# file as one base64 line, so the file must stay well below that.
PUSH_MAX = 2048


def push_file(vm, src, dst):
    """Copy the small file <src> (here) to <dst> in the guest, mode 600, over the
    already-primed serial shell, without its content ever reaching the serial log: the guest
    turns the tty's echo off and only then asks for the data (the @@P marker), which a
    foreground `head` reads straight from the tty - nothing echoes it and no command line
    carries it. The guest compares its checksum; if it came damaged it is sent again (F123).
    Returns True/False."""
    with open(src, "rb") as f:
        data = f.read()
    if len(data) > PUSH_MAX:
        sys.stderr.write(f"FAIL: {src} is larger than {PUSH_MAX} bytes\n")
        return False
    # The checksum and not the content is in the command: whatever happens to the line with the
    # data, only `head` reads it.
    take = (f"stty -echo; umask 077; rm -f '{dst}'; echo @@P$((6*7))@@; head -n 1 | base64 -d > '{dst}'; "
            f"[ \"$(cksum < '{dst}')\" = '{cksum(data)}' ]")
    for n in range(1, SENDS + 1):
        _, rc = run_capture(vm, take, timeout=2 * ANSWER, data=base64.b64encode(data).decode())
        if rc == 0:
            return True
        damaged(vm, f"a file for {dst}", n, rc is not None, time.time() + ANSWER)
    return False


def push_guest_files(vm):
    """$GUEST_FILES: "<src>:<dst>" pairs, blank-separated. Returns True/False."""
    for pair in os.environ.get("GUEST_FILES", "").split():
        src, _, dst = pair.partition(":")
        if not src or not dst or "'" in dst:
            sys.stderr.write(f"FAIL: bad GUEST_FILES entry: {pair}\n")
            return False
        if not push_file(vm, src, dst):
            sys.stderr.write(f"FAIL: could not copy {src} to {dst} in the guest\n")
            return False
    return True


def run(vm, cmd):
    """Fresh-VM mode (run.sh): prime, run once, print, return rc."""
    if not prime(vm, stop_at_login=True):
        return fail(vm, "no shell on the serial console")
    if not push_guest_files(vm):
        return fail(vm, "could not copy $GUEST_FILES into the guest")
    out, rc = run_capture(vm, cmd, luks_secret=secret_from("PASSPHRASE_FILE"))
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


# Until there is a default route, 30 s at most.
NET_WAIT = "i=0; until ip route 2>/dev/null | grep -q '^default ' || [ $i -ge 30 ]; do i=$((i + 1)); sleep 1; done"


def diskboot(image, cmd=None, net=False):
    """T02.15: boot an installed disk alone, unlock LUKS over the serial console with
    the passphrase in the file $PASSPHRASE_FILE names, then wait for the ROOT-READY test marker and a login prompt. A wrong
    passphrase is expected to re-prompt (or fail) and never reach ROOT-READY; that is
    reported as a plain, non-crashing failure (rc 1), not a harness error.

    cmd (T11.1, optional, backward compatible: omitted keeps the plain T02.15 behaviour
    above): once the login prompt appears, log in as $LOGIN_USER with the password in the
    file $LOGIN_PASS_FILE names (both required), prime the resulting shell, run <cmd> on it, print its output, and return its
    exit code instead of 0 - the installer tests need to check what the created user's own
    login session actually sees (findmnt, id, ...), not just that a login prompt exists."""
    passphrase = secret_from("PASSPHRASE_FILE")
    vm = Vm(image, rawdisk=True, net=net)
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
        if cmd is None:
            return 0
        user = os.environ.get("LOGIN_USER")
        passwd = secret_from("LOGIN_PASS_FILE")
        if not user or not passwd:
            return fail(vm, "diskboot with a command needs LOGIN_USER and LOGIN_PASS_FILE")
        pos = len(vm.text())
        vm.send(user + "\n")
        if not vm.wait_for(r"assword:", 20, pos):
            return fail(vm, "no password prompt after the login name")
        vm.send(passwd + "\n")
        if not prime(vm):
            return fail(vm, "no shell after login")
        # What the start took by itself (T03.2, D10.8): since the kernel's start, by the guest's
        # own clock. The passphrase is typed at once, so no wait for a person is in it. The
        # console comes after the last service: it is waited for, its time is when it started.
        out, _ = run_capture(vm, "! grep -q os-greetd /etc/inittab || for i in $(seq 30); do awk '$2 ~ /^.(os-launcher|tuigreet).$/ "
                                 "{ print $22 / 100 }' /proc/[0-9]*/stat 2>/dev/null | grep . && break; sleep 1; done; cat /proc/uptime")
        up = [float(t) for t in re.findall(r"(?m)^[0-9.]+", out or "")]
        if len(up) > 1:
            prompt = vm.t0 + elapsed - (time.time() - up[-1])
            print(f"DISKBOOT: since the kernel's start: login prompt {prompt:.1f}s, first console {min(up[:-1]):.1f}s")
        # No start waits for the network (T11.21): the login prompt can be there before the
        # address is. <cmd> starts with it, or after 30 s, and finds out for itself.
        if net:
            run_capture(vm, NET_WAIT)
        out, rc = run_capture(vm, cmd, doas_secret=passwd, confirm=os.environ.get("CONFIRM_PROMPT", ""),
                              new_secret=secret_from("NEW_PASS_FILE"))
        if out is None:
            return fail(vm, f"command did not finish within {CMD_TIMEOUT}s")
        sys.stdout.write(out)
        return rc
    finally:
        vm.close()


def pull_file(vm, remote, local):
    """Pull <remote> out of the guest as base64 over the already-primed serial shell
    (T10.13: same trick run_capture already uses the other way, to feed a long command in).
    Returns the number of bytes written, or None if the remote file is missing/unreadable."""
    out, rc = run_capture(vm, f"base64 '{remote}' 2>/dev/null || echo __NOFILE__")
    if out is None or rc is None:
        return None
    data = "".join(out.split())
    if not data or data == "__NOFILE__":
        return None
    try:
        raw = base64.b64decode(data)
    except Exception:
        return None
    with open(local, "wb") as f:
        f.write(raw)
    return len(raw)


# The screenshots of the graphical smoke test, in the order the driver takes them:
# (picture, what it shows). The report prints the caption under the picture.
DESKTOP_SHOTS = (
    ("01-desktop.png", "sway is up: a terminal window (foot) under the bar of the smoke test"),
    ("02-browser.png", "the browser has just been started"),
    ("03-github.png", "the browser has loaded a page from the network"),
)
# F66: the views `vw run` draws in a terminal window in sway (test/smoke-views-guest.sh):
# (step, picture, view file, what it shows). The driver takes a picture only once the data
# of the view is on the screen, and leaves that screen as text next to it (<picture>.txt).
VIEW_SHOTS = (
    ("view-services", "04-vw-services.png", "services.view",
     "vw run services.view in a terminal window in sway: the services of the machine as a table, "
     "the third one selected with j j"),
    ("view-processes", "05-vw-processes.png", "processes.view",
     "vw run processes.view in a terminal window in sway: two lines of text, a chart that gains a "
     "value every two seconds (the memory available), the process table, two buttons"),
    ("view-confirm", "06-vw-confirm.png", "disk.view",
     "vw run disk.view in a terminal window in sway: a file system selected, the Unmount button "
     "pressed, and the confirmation with the command as it would run (left unanswered)"),
)


def sway_tree_text(raw):
    """The outputs, workspaces and windows of `swaymsg -r -t get_tree`, a line each: what it is,
    its program, its place and size in pixels, on the screen or not. No title of a window: that
    is the text of whoever wrote the page or typed the command. "(no tree)" for anything else."""
    try:
        root = json.loads(raw)
    except (ValueError, RecursionError):
        root = None
    lines = []

    def children(node, key):
        found = node.get(key)
        return [child for child in found if isinstance(child, dict)] if isinstance(found, list) else []

    def add(node, depth, floating):
        if node.get("type") in ("output", "workspace") or node.get("pid"):
            r = node.get("rect") if isinstance(node.get("rect"), dict) else {}
            what = "window" if node.get("pid") else node["type"]
            name = node.get("app_id") if node.get("pid") else node.get("name")
            lines.append("  " * depth + f"{what} {name} {r.get('width')}x{r.get('height')} at {r.get('x')},{r.get('y')}"
                         + (" floating" if floating else "") + (" not on the screen" if node.get("visible") is False else ""))
            depth += 1
        for child in children(node, "nodes"):
            add(child, depth, False)
        for child in children(node, "floating_nodes"):
            add(child, depth, True)

    if isinstance(root, dict):
        add(root, 0, False)
    return "\n".join(lines) or "(no tree)"


def terminal_fault(vm):
    """Prints why the terminal of the views has no size a view fits in (F108), from what the
    driver left in the guest. None of it goes into the report, which is published: the tree of
    sway has the titles of the windows, and is only read here."""
    why = {}
    with tempfile.TemporaryDirectory() as place:
        for name in ("window.txt", "tree.json", "foot-views.log", "sway.log"):
            path = os.path.join(place, name)
            if pull_file(vm, "/tmp/sway.log" if name == "sway.log" else f"/tmp/smoke/{name}", path):
                with open(path, encoding="utf-8", errors="replace") as f:
                    why[name] = f.read()
    print("--- the terminal of the views has no size a view fits in: " + why.get("window.txt", "it did not say more").strip())
    for name, text in (("the windows of sway", sway_tree_text(why.get("tree.json", ""))),
                       ("the end of sway's log", why.get("sway.log", "")[-3000:]),
                       ("what foot said", why.get("foot-views.log", "")[-2000:])):
        print(f"--- {name}\n" + "\n".join("    " + line for line in text.strip().split("\n")))


def desktopboot(image, outdir, net=False):
    """T10.13: boot an installed DESKTOP=1 disk (T02.15 layout + sway/chromium/the
    smoke-test driver), unlock LUKS, wait for the SMOKE-STEP/SMOKE-DONE markers the driver
    prints on /dev/console, then pull the screenshots + devtools.json/result.txt back out
    over the serial shell (test/mkinstalled.sh's os-test-autologin: a bare root shell on
    ttyS0, no login prompt, same as the live image's own os.test=1 autologin) and write
    out/report/run.json next to the PNGs. Exit 0 only if every step passed.
    F66: after the browser the driver opens a terminal window (step "terminal": it has a size a
    view fits in, F108) and shows views in it (VIEW_SHOTS): their
    steps, pictures and screens-as-text are collected the same way. run.json says
    "smoke_format": 2 from then on, and each picture carries its caption (and, for a view,
    the view file)."""
    passphrase = secret_from("PASSPHRASE_FILE")
    os.makedirs(outdir, exist_ok=True)
    # The disk is installed with the defaults and speaks on its screen (T02.19), which nobody
    # looks at here: in this boot the serial line is added, last, and is /dev/console.
    vm = Vm(image, rawdisk=True, net=net, gpu=True, more_cmdline="console=ttyS0,115200")
    try:
        if not vm.wait_for(r"nter passphrase", BOOT_TIMEOUT):
            return fail(vm, "no LUKS passphrase prompt")
        t_prompt = time.time()
        vm.send(passphrase + "\n")
        m = vm.wait_for(r"ROOT-READY|nter passphrase", BOOT_TIMEOUT, start=len(vm.text()))
        if not m:
            return fail(vm, "no ROOT-READY and no re-prompt after the passphrase")
        if "ROOT-READY" not in m.group(0):
            sys.stdout.write("DESKTOPBOOT: passphrase rejected, re-prompted\n")
            return 1
        t_root = time.time()

        if not prime(vm):
            return fail(vm, "no shell on the serial console")
        fault = gpu_fault(vm)
        if fault:
            return fail(vm, f"no desktop can start on the graphics card (F107): {fault}")

        steps = {}
        # Host-side, seconds since QEMU started (includes the firmware and the typed passphrase).
        timings = {
            "luks_prompt": t_prompt - vm.t0,
            "root_ready": t_root - vm.t0,
        }
        # Guest-side, the uptime each SMOKE-STEP line carries: the host only reads those lines
        # after its serial shell is primed, so host clocks here would all read the same value.
        uptime = {}
        smoke_steps = (("desktop", "sway"), ("browser", "chromium"), ("page", "page"), ("terminal", "terminal"))
        for name, label in smoke_steps + tuple((step, step) for step, _, _, _ in VIEW_SHOTS):
            # No start= offset: each SMOKE-STEP <name> line is unique per run and the driver
            # (running independently inside the guest) can outrun these host-side waits, so
            # len(vm.text()) taken "now" can already be past it - search the whole buffer.
            m = vm.wait_for(rf"SMOKE-STEP {name} (ok|fail) ([0-9.]+)", SMOKE_TIMEOUT)
            if not m:
                diag, _ = run_capture(vm, "echo ---net-debug---; cat /tmp/smoke-net-debug.txt 2>&1; "
                                       "echo ---sway.log---; cat /tmp/sway.log 2>&1; "
                                       "echo ---chromium.log---; cat /tmp/smoke/chromium.log 2>&1; "
                                       "echo ---views---; cat /tmp/smoke/tmux.err /tmp/smoke/foot-views.log "
                                       "/tmp/smoke/swaymsg.err /tmp/smoke/vw-window.txt 2>&1; "
                                       "echo ---ps---; ps aux 2>&1", timeout=20)
                sys.stderr.write(f"--- diagnostics ---\n{diag or '(no shell response)'}\n")
                return fail(vm, f"no SMOKE-STEP {name} within {SMOKE_TIMEOUT}s")
            steps[name] = m.group(1)
            uptime[label] = float(m.group(2))

        # No start= offset here: SMOKE-DONE can arrive in the same read as the last
        # SMOKE-STEP line (both written back-to-back by the driver), so len(vm.text()) right
        # after that match can already be past it - search the whole buffer instead.
        if not vm.wait_for(r"SMOKE-DONE", 30):
            return fail(vm, "no SMOKE-DONE after the smoke steps")

        images = {}
        for png, caption in DESKTOP_SHOTS:
            n = pull_file(vm, f"/tmp/smoke/{png}", os.path.join(outdir, png))
            images[png] = {"bytes": n, "caption": caption} if n else None
        for step, png, view, caption in VIEW_SHOTS:
            n = pull_file(vm, f"/tmp/smoke/{png}", os.path.join(outdir, png))
            images[png] = {"bytes": n, "caption": caption, "view": view} if n else None
            # The screen as text, as the driver read it right after the picture: checked by
            # test/smoke-views.py, and printed here so that the log shows what the picture does.
            txt = os.path.join(outdir, png[:-len(".png")] + ".txt")
            if pull_file(vm, f"/tmp/smoke/{png[:-len('.png')]}.txt", txt):
                with open(txt, encoding="utf-8", errors="replace") as f:
                    screen = f.read().rstrip("\n")
                print(f"--- {step} ({steps.get(step)}): the terminal when {png} was taken")
                print("\n".join("    " + line for line in screen.split("\n")))
        view_window = ""
        window_path = os.path.join(outdir, "vw-window.txt")
        if pull_file(vm, "/tmp/smoke/vw-window.txt", window_path):
            with open(window_path, encoding="utf-8", errors="replace") as f:
                view_window = f.read().strip()

        if steps.get("terminal") != "ok":
            terminal_fault(vm)

        url, title = "", ""
        result_path = os.path.join(outdir, "result.txt")
        if pull_file(vm, "/tmp/smoke/result.txt", result_path):
            for line in open(result_path, encoding="utf-8", errors="replace"):
                if line.startswith("url="):
                    url = line[len("url="):].strip()
                elif line.startswith("title="):
                    title = line[len("title="):].strip()
        pull_file(vm, "/tmp/smoke/devtools.json", os.path.join(outdir, "devtools.json"))
        pull_file(vm, "/tmp/smoke/chromium.log", os.path.join(outdir, "chromium.log"))
        pull_file(vm, "/tmp/smoke-net-debug.txt", os.path.join(outdir, "net-debug.txt"))
        pull_file(vm, "/tmp/sway.log", os.path.join(outdir, "sway.log"))

        ok = (
            steps.get("desktop") == "ok"
            and steps.get("browser") == "ok"
            and steps.get("page") == "ok"
            and steps.get("terminal") == "ok"
            and all(steps.get(step) == "ok" for step, _, _, _ in VIEW_SHOTS)
            and "github.com" in url
            and "GitHub" in title
            and all(v and v.get("bytes") for v in images.values())
        )
        print("DESKTOPBOOT: guest uptime at each step, s: " + ", ".join(f"{k} {v:.2f}" for k, v in uptime.items()))
        run = {
            "commit": os.environ.get("COMMIT_SHA", ""),
            "date": os.environ.get("RUN_DATE", ""),
            "timings_s": {k: round(v, 1) for k, v in timings.items()},
            "guest_uptime_s": {k: round(v, 1) for k, v in uptime.items()},
            "steps": steps,
            "images": images,
            "smoke_format": 2,
            "view_window": view_window,
            "url": url,
            "title": title,
            "pass": ok,
        }
        with open(os.path.join(outdir, "run.json"), "w", encoding="utf-8") as f:
            json.dump(run, f, indent=2, sort_keys=True)
            f.write("\n")
        print(f"DESKTOPBOOT: steps={steps} url={url!r} title={title!r} pass={ok}")
        return 0 if ok else 1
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
            out, rc = f"FAIL: command did not finish within {CMD_TIMEOUT}s, or did not reach the guest\n", 1
        payload = f"RC{rc} " + base64.b64encode(out.encode()).decode() + "\n"
        conn.sendall(payload.encode())
    except (OSError, ValueError):
        pass
    finally:
        conn.close()


def client(sockpath, cmd):
    # Longer than run_capture takes in the server, the delivery to the guest included.
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.settimeout(CMD_TIMEOUT + 10)
    try:
        s.connect(sockpath)
    except OSError as e:
        sys.stderr.write(f"FAIL: cannot reach {sockpath}: {e}\n")
        return 1
    data = b""
    try:
        s.sendall(base64.b64encode(cmd.encode()) + b"\n")
        while chunk := s.recv(65536):
            data += chunk
    except OSError as e:
        sys.stderr.write(f"FAIL: no answer from {sockpath} to the command: {e} (it has {CMD_TIMEOUT}s)\n")
        return 1
    finally:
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
    bus = os.environ.get("DISK_BUS") or "virtio"
    if bus not in ("virtio", "nvme") or (bus != "virtio" and (direct or not image.endswith(".efi"))):
        sys.stderr.write(f"FAIL: DISK_BUS={bus}: want virtio or nvme, and nvme only with an .efi image\n")
        return 1
    if mode != "serve" and (not os.path.isfile(image) or os.path.getsize(image) == 0) and not direct:
        sys.stderr.write(f"FAIL: {image} is not a non-empty file\n")
        return 1

    if mode == "drive":
        spec = importlib.util.spec_from_file_location("drive_script", argv[2])
        script = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(script)
        return script.main(sys.modules[__name__], image)

    if mode == "serve":
        return serve(image, argv[2], direct, net)

    if mode == "diskboot":
        return diskboot(image, argv[2] if len(argv) > 2 else None, net=net)

    if mode == "desktopboot":
        return desktopboot(image, argv[2], net=net)

    if mode == "film":
        import film_record  # imports this file in its turn, as a module

        return film_record.main(image, argv[2])

    if mode == "screen":
        import screen

        return screen.main(image, argv[2])

    if mode == "keyboard":
        import keyboard

        return keyboard.main(image, argv[2])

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


if __name__ == "__main__":
    sys.exit(main())
