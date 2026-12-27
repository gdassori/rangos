"""The keys of an Italian keyboard, pressed one by one, on the live medium and on a disk
installed with the layout `it` (F95). Runs in the QEMU test container (`qemu.py keyboard
<image> <case>`, started by test/keyboard.sh); pure python3 stdlib. QEMU sends key codes, as
a keyboard does: what character comes of one is decided in the guest, and nowhere here.

Cases:
  medium  the first screen of the installer: `it` is typed there, and the next keys give
          the characters of that layout.
  first   the installed disk: the passphrase, every character of KEYS on the console and in a
          window of sway, the account's password at the login screen; the layout in the boot
          image. The disk keeps what is written to it.
  second  the same disk again, with the boot image made in the meantime; then another layout.

The hands and eyes are those of test/screen.py, and so is what is said of the secrets there:
they are read from files, typed only at a question that does not echo, and nothing the screen
shows is printed after the first key of one.
"""
import os
import re
import shutil
import sys
import tempfile
import time

import film_read
import film_record
import qemu
import screen

SLOW = film_record.SLOW
# An Italian keyboard, as it is printed on the keys: written down here by hand, not taken
# from the table that is being tested. {key: (alone, with Shift, with AltGr, with both)}
PRINTED = {
    "grave_accent": "\\|", "minus": "'?`", "equal": "ì^~", "bracket_left": "èé[{", "bracket_right": "+*]}",
    "semicolon": "òç@", "apostrophe": "à°#", "backslash": "ù§", "less": "<>", "comma": ",;", "dot": ".:", "slash": "-_",
    "1": "1!", "2": '2"', "3": "3£", "4": "4$", "5": "5%", "6": "6&", "7": "7/", "8": "8(", "9": "9)", "0": "0=",
    "e": "eE€", "spc": " ",
    **{c: c + c.upper() for c in "abcdfghijklmnopqrstuvwxyz"},
}
# The prompt of the login shell on the console.
PROMPT = r"^\S+:~[$]"
WITH = ((), ("shift",), ("alt_r",), ("alt_r", "shift"))
KEYS = {char: (*WITH[level], key) for key, chars in PRINTED.items() for level, char in enumerate(chars)}
ALL = "".join(sorted(KEYS))
ASCII = "".join(c for c in ALL if c < "\x7f")
assert ASCII == "".join(map(chr, range(32, 127)))


def press(op, text):
    for char in text:
        if char == "\n":
            op.key("ret")
        else:
            op.key(*KEYS[char])
        time.sleep(0.03)


class Keyboard(screen.Case):
    def run(self, command, timeout=60):
        """What a command prints on the serial line of the test, where a shell of root is."""
        self.op.prime()
        out, status = qemu.run_capture(self.vm, command, timeout=timeout * SLOW)
        return (out or "").replace("\r", "").strip(), status

    # The next two are the only places that know how one gets from a login to a shell on the
    # text console, and from there out again (T08.15: the launcher is what a login starts).
    def shell(self, what, never=None):
        """Waits until the account is logged in, then for a shell of it: its prompt is the last
        thing on the screen."""
        if self.comes(what, film_record.BOX, timeout=120, never=never):
            # As a person does, not in the moment it is drawn (F110: that key can stay unread).
            self.op.pause(1 * SLOW)
            self.op.key("alt", "ret")
            if self.comes("Alt+Enter in the launcher gives a shell", PROMPT + film_record.REST, last=True):
                return True
        # Which half it was, without a word of what the screen shows.
        lines = self.op.lines()[1]
        out, _ = self.run("ps -o user,tty,args | grep -E ' 4,1 |greet|session-tty' | grep -v grep")
        there = [name for name, sign in (("the launcher", film_record.BOX), ("a prompt", PROMPT)) if any(re.search(sign, line) for line in lines)]
        print(f"  the system runs: root answers on the serial line; on the screen: {' and '.join(there) or 'neither the launcher nor a prompt'}, "
              f"{sum(line.startswith(' *') for line in lines)} lines of services; processes on the console:\n{out}", flush=True)
        return False

    def logout(self):
        press(self.op, "exit\n")
        if self.comes("`exit` brings the launcher back", film_record.BOX):
            self.op.pause(1 * SLOW)
            press(self.op, "log out\n")

    def answers(self, what, question, secret):
        """Types a secret at its question; Enter only if nothing of it is on the screen."""
        op = self.op
        try:
            _, asked = op.asked(what, question, what, timeout=120 * SLOW)
            asked = op.still(asked, question)
        except film_record.Stuck as e:
            return self.check(f"{what}: it is asked on the screen", False, str(e))
        op.typed_secret = True
        try:
            press(op, secret)
        except Exception:  # its words may name a key
            return self.check(f"{what} can be typed", False)
        op.pause(film_record.ECHO * SLOW)
        if not self.check(f"{what}: nothing typed is shown", asked.untouched(op.camera.latest[1])):
            return False
        op.key("ret")
        return True

    def written(self, where, name):
        """Every key of KEYS, typed into a file by the shell that has the keyboard."""
        press(self.op, f"cat > /tmp/{name}\n")
        self.op.pause(1 * SLOW)
        press(self.op, ALL + "\n")
        self.op.key("ctrl", "d")
        self.op.pause(1 * SLOW)
        got, _ = self.run(f"od -An -v -tx1 /tmp/{name} | tr -d ' \\n'")
        try:
            got = bytes.fromhex(got).decode("utf-8", "replace").rstrip("\n")
        except ValueError:
            got = ""
        wrong = [f"{a} gave {b}" for a, b in zip(ALL, got) if a != b] if len(got) == len(ALL) else [f"{len(got)} characters came"]
        self.check(f"{where}: {len(ALL)} characters of an Italian keyboard, all of ASCII among them, are what its keys say", got == ALL, "; ".join(wrong[:9]))


IMAGE_KEYMAPS = (
    # The microcode of the processor, if there is any, comes before the initramfs.
    "cd /tmp && objcopy -O binary --only-section=.initrd /boot/efi/Alpine/linux-lts.efi kb.initrd && "
    "u=$(cat /boot/intel-ucode.img /boot/amd-ucode.img 2>/dev/null | wc -c); tail -c +$((u + 1)) kb.initrd | zcat | cpio -t 2>/dev/null | grep '^etc/keymap' | tr '\\n' ' '; rm -f kb.initrd"
)


def unlocked(case, secret):
    question = screen.QUESTION
    if not case.comes("the question for the disk's passphrase is on the screen", question + film_record.REST, last=True, timeout=120):
        return False
    shown = any(re.search(r"Setting keymap it\.bmap\.gz", line) for line in case.op.lines()[1])
    case.check("above it the boot image says which layout it has loaded: it", shown)
    if not case.answers("the passphrase of the disk", question, secret):
        return False
    if not opened(case):
        return False
    out, _ = case.run("i=0; until rc-service -q local status || [ $i -ge 60 ]; do i=$((i + 1)); sleep 1; done; udevadm settle; rc-service -C local status")
    case.check("the start has come to its end", "started" in out, out)
    return case.shell("the account is logged in and was asked nothing more: the layout is no strange file in the boot image (T08.1)", never=screen.LOGIN)


def opened(case):
    """Whether the passphrase has opened the disk, told without the login: the shell of root
    on the serial line is on that disk. Asked again, it was another passphrase that came."""
    end = time.monotonic() + 120 * SLOW
    asked, root = 1, None
    while time.monotonic() < end and asked < 2 and not root:
        at = len(case.vm.text())
        case.vm.send("echo OPEN$((6*7))\n")
        root = case.vm.wait_for("OPEN42", 5, at)
        asked = sum(bool(re.search(screen.QUESTION, line)) for line in case.op.lines()[1])
    return case.check("typed with the keys of an Italian keyboard it opens the disk", root,
                      f"the question is on the screen {asked} times: " + ("other characters came than the passphrase has" if asked > 1 else "it was not asked again")
                      + "; the system on the disk does not answer on the serial line")


def medium(case):
    op = case.op
    ask = r"Keyboard layout, or Enter:"
    if not case.comes("the first screen of the medium asks for the keyboard layout", ask + film_record.REST, last=True, timeout=120):
        return
    op.type("it\n")
    if not case.comes("`it` is taken, and a few characters can be tried", r"Try it: type a few characters"):
        return
    op.pause(1 * SLOW)
    signs = "@#[]{}~\\|'?^+*-_/&()=;:<>"
    press(op, signs)
    op.pause(1 * SLOW)
    got = film_read.last_line(op.lines()[1]).rstrip(" _" + film_read.UNKNOWN)
    # The last sign read may be the cursor: compared are the signs, without it.
    case.check(f"the very next keys are those of an Italian keyboard: {signs}", got == signs, f"on the screen: {got}")
    op.key("ret")
    case.comes("it can be changed again, or left with Enter", ask + film_record.REST, last=True)


def first(case):
    op = case.op
    if not unlocked(case, case.secret):
        return
    case.written("on the text console", "vt")
    out, _ = case.run("rc-service -C loadkmap status; cmp /etc/keymap/it.bmap.gz /usr/share/*/keyboard/maps/it.bmap.gz && ls -A /etc/keymap | cat")
    case.check("the console has it from the one file in /etc/keymap, by the service loadkmap", "started" in out and out.endswith("\nit.bmap.gz"), out)

    out, _ = case.run("tr '\\0' '\\n' < /proc/$(pidof os-launcher)/environ | grep ^XKB | sort | tr '\\n' ' '")
    case.check("the launcher has the layout for the desktop, and so has what is started from it", out == "XKB_DEFAULT_LAYOUT=it XKB_DEFAULT_VARIANT=", out)

    press(op, "sway 2>/tmp/sway.log\n")
    try:
        op.window("a terminal in sway", "foot", timeout=60 * SLOW)
    except film_record.Stuck as e:
        out, _ = case.run("tail -n 15 /tmp/sway.log; ls -l /dev/dri /sys/class/drm | cat; dmesg | grep -i drm | tail -n 12")
        case.check("sway starts with a terminal", False, f"{e}\n{out}")
        return
    op.pause(2 * SLOW)
    case.written("in a terminal of sway", "foot")
    out, _ = case.run("tr '\\0' '\\n' < /proc/$(pidof sway)/environ | grep ^XKB; SWAYSOCK=$(ls /run/user/1000/sway-ipc.*) swaymsg -r -t get_inputs | grep -o '\"xkb_active_layout_name\": \"[^\"]*\"' | sort -u")
    case.check("sway has the layout from the login shell, whose configuration does not name one",
               out.split("\n") == ["XKB_DEFAULT_LAYOUT=it", "XKB_DEFAULT_VARIANT=", '"xkb_active_layout_name": "Italian"'], out)

    # Out of sway and of the shell: the login screen, which asks for the password.
    press(op, "swaymsg exit\n")
    op.pause(3 * SLOW)
    case.logout()
    if case.comes("after the logout the login screen is there, with the account", rf"Username: {os.environ['LOGIN_USER']}\b"):
        press(op, "\n")
        op.pause(1 * SLOW)
        try:
            press(op, qemu.secret_from("LOGIN_PASS_FILE") + "\n")
        except Exception:  # its words may name a key
            case.check("the password of the account can be typed", False)
        case.shell("the password of the account, typed with the same keys, logs in")

    out, _ = case.run("export HOME=/root GIT_CONFIG_GLOBAL=/dev/null; git -C /etc status --porcelain --untracked-files=all | grep -c 'keymap\\|loadkmap\\|keyboard'; "
                      "git -C /etc ls-files keymap conf.d/loadkmap runlevels/boot/loadkmap profile.d/keyboard.sh | tr '\\n' ' '")
    case.check("the first commit of /etc has the layout and what loads it",
               out == "0\nconf.d/loadkmap keymap/it.bmap.gz profile.d/keyboard.sh runlevels/boot/loadkmap", out)
    # The test's own files become a commit, so that a clean `rang diff` means just that.
    out, status = case.run("export HOME=/root GIT_CONFIG_GLOBAL=/dev/null; git -C /etc add -A && git -C /etc commit -q -m 'test: scaffolding'; rang diff")
    case.check("rang diff is clean", status == 0, out)
    out, status = case.run("s=$(stat -c %i /boot/efi/Alpine/linux-lts.efi); /etc/kernel-hooks.d/50-boot-image.hook lts >/dev/null 2>/tmp/err || cat /tmp/err; "
                           "[ $s != $(stat -c %i /boot/efi/Alpine/linux-lts.efi) ] && echo another; " + IMAGE_KEYMAPS, timeout=240)
    case.check("the hook that runs after a new kernel makes another boot image, with the same layout and no other",
               out == "another\netc/keymap etc/keymap/it.bmap.gz", out)
    case.vm.send("sync; poweroff\n")
    try:
        case.vm.p.wait(60 * SLOW)
        case.check("the system stops", True)
    except Exception as e:
        case.check("the system stops", False, type(e).__name__)


def second(case):
    if not unlocked(case, case.secret):
        return
    out, status = case.run("/usr/libexec/os/keyboard set de && /usr/libexec/os/keyboard show; " + IMAGE_KEYMAPS, timeout=240)
    case.check("another layout, set by hand: in /etc, and in the boot image instead of the first",
               out.endswith("de is set. The desktop has it from the next login on.\nde\netc/keymap etc/keymap/de.bmap.gz"), out)


def main(image, name):
    installed = name != "medium"
    secret = qemu.secret_from("PASSPHRASE_FILE") if installed else ""
    if installed and not secret:
        print("FAIL - no passphrase: $PASSPHRASE_FILE")
        return 1
    scratch = tempfile.mkdtemp(prefix="keyboard", dir="/dev/shm")
    vm = None
    try:
        vm = qemu.Vm(image, rawdisk=installed, screen=os.path.join(scratch, "qmp"), keep=True)
        qmp = film_record.Qmp(os.path.join(scratch, "qmp"))
        op = film_record.Operator(vm, qmp, screen.Eyes(qmp, os.path.join(scratch, "shot.ppm")))
        case = Keyboard(vm, op, secret)
        try:
            {"medium": medium, "first": first, "second": second}[name](case)
        except film_record.Stuck as e:
            case.check(f"the case {name} came to its end", False, str(e))
        return 1 if case.failed else 0
    finally:
        if vm:
            vm.close()
        shutil.rmtree(scratch, ignore_errors=True)
        sys.stdout.flush()
