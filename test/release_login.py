"""F152: nobody gets into the live medium of a release over its serial line. Run by
test/release-serial.sh in the QEMU container (test/qemu.py drive <release UKI> /work/test/release_login.py).

  1. No account of any variant's image has an empty password field.
  2. The release image: the second console on the screen is a shell of root (that is where the
     person at the machine works), and the login of the serial line refuses root and the account
     of the recipe, with every password tried.
  3. The control, which says that 2 is the image's doing and not a dead line or a slow typist: the
     same kernel, initramfs and command line with two password fields changed. There the same
     hands get in: as root with Enter alone, which is what a release did before F152, and as the
     account with its password, but not with another one.
"""
import os
import re
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import film_record  # noqa: E402  its Qmp and its map of the keys
from desktop import check, recipe  # noqa: E402  how a check is printed

SLOW = float(os.environ.get("BOOT_TIMEOUT", "60")) / 60  # the limits below, for a slower machine
QMP = "/tmp/release-login.sock"
PROMPT = r"\S+ login: "


def login(vm, pos, name, password):
    """One try at the login question that comes after offset <pos> of what the serial line said.
    Returns ("refused" | "uid <n>" | what stood there instead, the offset to go on from)."""
    asked = vm.wait_for(PROMPT, 90 * SLOW, pos)
    if not asked:
        return "no question for a login", pos
    vm.send(name + "\n")
    came = vm.wait_for(r"Password: |[#$] ", 20 * SLOW, asked.end())
    if came and came.group().startswith("Password"):
        vm.send(password + "\n")
        came = vm.wait_for(r"Login incorrect|[#$] ", 30 * SLOW, came.end())
        if came and came.group() == "Login incorrect":
            return "refused", came.end()
    if not came:
        return "no answer", asked.end()
    vm.send("echo UID$(id -u)\n")
    uid = vm.wait_for(r"UID(\d+)", 20 * SLOW, came.end())
    if not uid:
        return "no answer from a shell", came.end()
    vm.send("exit\n")
    return f"uid {uid.group(1)}", uid.end()


def last(vm):
    return "\n".join(vm.text().splitlines()[-12:])


def press(qmp, *keys):
    qmp("send-key", keys=[{"type": "qcode", "data": k} for k in keys])
    time.sleep(0.15 * SLOW)


def write(qmp, text):
    for c in text:
        press(qmp, *(["shift", film_record.SHIFTED[c]] if c in film_record.SHIFTED else [film_record.NAMED.get(c, c)]))


def accounts():
    for variant in recipe("VARIANTS").split():
        etc = "/work/out/" + ("" if variant == recipe("VARIANT") else variant + "/") + "rootfs/etc/"
        lines = [line.split(":") for name in ("passwd", "shadow") for line in open(etc + name, encoding="utf-8")]
        empty = sorted({line[0] for line in lines if line[1] == ""})
        check(f"{variant}: no account of the image has an empty password field, root's included",
              not empty and sum(line[0] == "root" for line in lines) == 2, f"empty: {empty}")


def release(q, image, user):
    vm = q.Vm(image, screen=QMP)
    try:
        if not check("the release image starts", vm.wait_for("OS-READY", q.BOOT_TIMEOUT), last(vm)):
            return
        vm.wait_for(PROMPT, 90 * SLOW)  # the consoles are started together, after OS-READY
        qmp = film_record.Qmp(QMP)
        for _ in range(3):
            press(qmp, "ctrl", "alt", "f2")
            time.sleep(1 * SLOW)
            write(qmp, "echo TTY2 $(id -u) >/dev/ttyS0\n")
            if vm.wait_for(r"TTY2 \d+\s", 5 * SLOW):
                break
        check("release: the second console on the screen is a shell of root", re.search(r"TTY2 0\s", vm.text()), last(vm))
        pos = 0
        for name, password in (("root", ""), ("root", "root"), ("root", recipe("PRODUCT_ID")), (user, ""), (user, user)):
            said, pos = login(vm, pos, name, password)
            check(f"release: the serial line refuses {name} with " + (f"the password '{password}'" if password else "Enter"),
                  said == "refused", f"{said}\n{last(vm)}")
    finally:
        vm.close()


def control(q, user, secret):
    hashed = subprocess.run(["busybox", "mkpasswd", "-m", "sha512", "-P", "0"], input=secret, capture_output=True, text=True, check=True)
    with tempfile.TemporaryDirectory() as d:
        os.makedirs(d + "/tree/etc")
        with open(d + "/tree/etc/shadow", "w", encoding="utf-8") as f:
            f.write(f"root:::0:::::\n{user}:{hashed.stdout.strip()}:20000:0:99999:7:::\n")
        # The kernel unpacks every archive of an initramfs, one over the other.
        shadow = subprocess.run(["busybox", "cpio", "-o", "-H", "newc"], input=b"etc/shadow\n", cwd=d + "/tree", capture_output=True, check=True)
        with open(q.INITRD, "rb") as first, open(d + "/initrd", "wb") as both:
            data = first.read()
            both.write(data + bytes(-len(data) % 4) + shadow.stdout)
        q.INITRD = d + "/initrd"
        q.CMDLINE = " ".join(w for w in q.CMDLINE.split() if w != "os.test=1")
        vm = q.Vm("", direct=True)
        try:
            said, pos = login(vm, 0, "root", "")
            check("control: with an empty field again, root and Enter is a shell of uid 0", said == "uid 0", f"{said}\n{last(vm)}")
            said, pos = login(vm, pos, user, "not-" + secret)
            check(f"control: {user}, who has a password there, is refused with another one", said == "refused", f"{said}\n{last(vm)}")
            said, pos = login(vm, pos, user, secret)
            check("control: and gets in with the right one", said == "uid 1000", f"{said}\n{last(vm)}")
        finally:
            vm.close()


def main(q, image):
    import desktop

    user = recipe("DEFAULT_USER")
    accounts()
    release(q, image, user)
    control(q, user, q.secret_from("LOGIN_PASS_FILE"))
    return 1 if desktop.fails else 0
