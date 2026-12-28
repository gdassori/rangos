#!/usr/bin/env python3
"""Test of the judgement of test/boot-times.py (T03.2), without a VM: ./test/boot-times-test.py

It runs whole, on a directory made up here in place of /work, and with a stand-in for test/qemu.py:
a boot is a file of marks, and what is run in the guest runs here, on a made-up /run and /var, with
a stand-in for OpenRC's rc-depend. Prints one `ok`/`FAIL` line per check; exits 1 if any failed.
Another file to test in place of test/boot-times.py can be given as the argument.
"""
import contextlib, io, json, os, subprocess, sys, tempfile, types

HERE = os.path.dirname(os.path.abspath(__file__))
SOURCE = sys.argv[1] if len(sys.argv) > 1 else HERE + "/boot-times.py"
ENABLED = {"core-vm": ["modules", "os-ready"],
           "core-hw": ["udev", "udev-trigger", "dbus", "elogind", "networkmanager", "os-ready"]}
ENABLED["desktop"] = ENABLED["core-hw"]
BUDGETS = "[tolerance]\ntimes = 1.15\n[boot]\ncore-vm = 2.0\n"
SAME = 'printf new >"$ROOT/run/openrc/deptree"'  # what rc-depend does; the image brings the same
failed = 0


def marks(variant, ready="1.80"):
    """The marks of a good boot: each service takes 0.02 s. The first line is there in every boot:
    OpenRC reads its configuration once for no service."""
    lines = ["depend 0.45"]
    for i, s in enumerate(ENABLED[variant][:-1]):
        lines += [f"start {s} {0.5 + i / 10:.2f}", f"end {s} {0.52 + i / 10:.2f}"]
    return "\n".join(lines + [f"start os-ready {ready}", "end os-ready 9.99"]) + "\n"


def write(path, text, mode=0o644):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        f.write(text)
    os.chmod(path, mode)


def judge(variant="core-vm", readies=("1.80",) * 3, change=lambda text: text, depend=SAME,
          kernel="[    0.400000] Run /init as init process\n[    0.300000] Freeing initrd memory: 1K\n", answer=None,
          budgets=BUDGETS):
    """(exit, what is printed, the numbers left for the report) of test/boot-times.py."""
    with tempfile.TemporaryDirectory() as root:
        write(root + "/recipe.conf", f'PRODUCT_ID=x\nVARIANTS="{variant}"\nVARIANT={variant}\n')
        write(root + "/test/budgets.toml", budgets)
        for level in ("sysinit", "boot"):
            os.makedirs(f"{root}/out/rootfs/etc/runlevels/{level}")
        for s in ENABLED[variant]:
            write(f"{root}/out/rootfs/etc/runlevels/default/{s}", "")
        write(root + "/bin/dmesg", f"#!/bin/sh\ncat <<'END'\n{kernel}END\n", 0o755)
        write(root + "/usr/libexec/rc/bin/rc-depend", f"#!/bin/sh\n{depend}\n", 0o755)
        left = iter(readies)

        def start_vm(image, more_cmdline):
            write(root + "/run/boot-times", change(marks(variant, next(left))))
            for d in ("/var/cache/rc", "/run/openrc"):  # OpenRC starts with a copy of the image's
                write(f"{root}{d}/deptree", "new")
            return types.SimpleNamespace(t0=0, wait_for=lambda *_: True, close=lambda: None)

        def run_capture(vm, cmd):
            for d in ("/run/", "/var/", "/usr/"):
                cmd = cmd.replace(d, root + d)
            got = subprocess.run(["sh", "-c", cmd], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
                                 env={"ROOT": root, "PATH": root + "/bin:" + os.environ["PATH"]})
            return answer(got.stdout) if answer else (got.stdout, got.returncode)

        q = types.SimpleNamespace(Vm=start_vm, run_capture=run_capture, prime=lambda vm: True, BOOT_TIMEOUT=1,
                                  time=types.SimpleNamespace(time=lambda: 3.0), fail=lambda vm, why: print("why:", why))
        with open(SOURCE, encoding="utf-8") as f:
            source = f.read().replace("/work", root)
        module, out = {"__name__": "boot_times"}, io.StringIO()
        with contextlib.redirect_stdout(out):
            exec(compile(source, SOURCE, "exec"), module)
            rc = module["main"](q, "")
        path = root + "/out/ci/boot-times.json"
        text = open(path, encoding="utf-8").read() if os.path.exists(path) else ""
        return rc, out.getvalue(), text


def check(what, rc, says, **how):
    global failed
    got, out, report = judge(**how)
    good = got == rc and says in out and "NaN" not in report and '": -' not in report
    failed |= not good
    print(f"ok   - {what}" if good else f"FAIL - {what}: exit {got}, wanted {rc} and '{says}':\n{out}")
    return report


def without(line):
    return lambda text: "".join(x for x in text.splitlines(True) if not x.startswith(line))


hw = {"variant": "core-hw"}
check("three good boots", 0, "ok   - core-vm: OS-READY 1.80 s")
report = check("three good boots of a variant without a budget", 0, "no budget yet", **hw)
if json.loads(report)["core-hw"][0]["dbus, elogind, NetworkManager"] < 0.05:
    failed = 1
    print("FAIL - the time of the three services is their sum")

for what, depend in (("rc-depend fails, and the copy of the image's dependencies is still there", "exit 1"),
                     ("rc-depend fails after it wrote the same dependencies", SAME + "; exit 1"),
                     ("rc-depend says it is done and writes nothing", "exit 0")):
    check(what, 1, "FAIL - core-vm: 3 boots", depend=depend)
check("OpenRC finds other dependencies than the image brings", 1, "or the image brings others",
      depend='printf other >"$ROOT/run/openrc/deptree"')
check("OpenRC reads a script at boot", 1, "reads the dependencies", change=lambda text: "depend modules 0.45\n" + text)
check("the command in the guest fails, with all the marks", 1, "FAIL - core-vm: 3 boots", answer=lambda out: (out, 17))
check("the command in the guest does not end", 1, "FAIL - core-vm: 3 boots", answer=lambda out: (None, None))

broken = "FAIL - core-hw: 3 boots"
check("a service without an end", 1, broken, change=without("end networkmanager"), **hw)
check("a service without a start", 1, broken, change=without("start udev "), **hw)
check("an enabled service without any mark", 1, broken, change=lambda t: without("start dbus")(without("end dbus")(t)), **hw)
check("a service that is not enabled, without an end", 1, broken, change=lambda t: "start cgroups 0.45\n" + t, **hw)
check("no start of os-ready", 1, broken, change=without("start os-ready"), **hw)
check("a service that ends before it starts", 1, broken, change=lambda t: t.replace("end dbus 0.72", "end dbus 0.69"), **hw)
check("a service that ends after OS-READY", 1, broken, change=lambda t: t.replace("end dbus 0.72", "end dbus 1.95"), **hw)
check("two services at the same time", 1, broken,
      change=lambda t: t.replace("end udev 0.52", "end udev 1.70").replace("end dbus 0.72", "end dbus 1.70"), **hw)
# udev from 0.50 to 0.60 s, and dbus from <begin> on; init at 0.40, OS-READY at 1.80.
together = "at the same time: udev and dbus"
for begin, rc, says, what in (("0.55", 1, together, "two services that overlap, with time to spare before OS-READY"),
                              ("0.58", 1, together, "two that overlap by two hundredths"),
                              ("0.59", 0, "ok   - core-hw: 3 boots", "two that overlap by a hundredth, the last digit of a mark"),
                              ("0.60", 0, "ok   - core-hw: 3 boots", "two that touch")):
    others = "".join(f"start {s} 0.{i}0\nend {s} 0.{i}2\n" for i, s in ((7, "udev-trigger"), (8, "elogind"), (9, "networkmanager")))
    text = f"start udev 0.50\nend udev 0.60\nstart dbus {begin}\nend dbus 0.65\n{others}start os-ready 1.80\n"
    check(what, rc, says, change=lambda _, text=text: text, **hw)
# F131: the boot of core-vm in run 52202885966. The kernel started init at 1.020054 s, and
# /proc/uptime, cut off to a hundredth, said 1.02 when the first service started.
F131 = """depend 1.02
start devfs 1.02\nend devfs 1.03\nstart dmesg 1.04\nend dmesg 1.04\nstart sysfs 1.04\nend sysfs 1.06
start mdev 1.06\nend mdev 1.08\nstart hwdrivers 1.08\nend hwdrivers 1.18\nstart modules 1.19\nend modules 1.25
start fsck 1.25\nend fsck 1.26\nstart root 1.26\nend root 1.26\nstart localmount 1.27\nend localmount 1.27
start bootmisc 1.28\nend bootmisc 1.29\nstart hostname 1.29\nend hostname 1.29\nstart networking 1.30\nend networking 1.32
start os-agent-state 1.32\nend os-agent-state 1.33\nstart os-data 1.33\nend os-data 1.36
start os-netstate 1.37\nend os-netstate 1.38\nstart os-ready 1.38\nend os-ready 1.39
"""
log = "[    1.012499] Freeing initrd memory: 1K\n[    1.020054] Run /init as init process\n"
check("init and the first service in the same hundredth of a second", 0,
      "| 1.38 | 1.02 | 1.01 | - | - | 0.30 | 0.06 |", change=lambda _: F131, kernel=log)
check("the first service a hundredth before init", 1, "out of order: devfs", kernel=log,
      change=lambda _: F131.replace("start devfs 1.02", "start devfs 1.01"))
check("os-ready a hundredth before the end of the last service", 1, "out of order: os-netstate", kernel=log,
      change=lambda _: F131.replace("start os-ready 1.38", "start os-ready 1.37"))
check("init before the initramfs was unpacked", 1, "out of order: the phases", change=lambda _: F131,
      kernel=log.replace("1.012499", "1.030001"))
check("init 45 microseconds before the initramfs was unpacked: one clock, so that is an order", 1, "out of order: the phases",
      change=lambda _: F131, kernel=log.replace("1.012499", "1.020099"))
check("init 53 microseconds after it", 0, "| 1.38 | 1.02 | 1.02 | - | - | 0.30 | 0.06 |",
      change=lambda _: F131, kernel=log.replace("1.012499", "1.020001"))
check("services that fill all the time, two of them a hundredth over each other: nothing between, not less", 0,
      "| 0.80 | 0.79 | - | - | 1.01 | 0.00 |",
      kernel=log.replace("1.012499", "0.792499").replace("1.020054", "0.800054"),
      change=lambda _: "start modules 0.80\nend modules 1.31\nstart os-data 1.30\nend os-data 1.80\nstart os-ready 1.80\n")
check("a time that is not a number", 1, broken, change=lambda t: t.replace("end dbus 0.72", "end dbus nan"), **hw)
check("the same start twice", 1, broken, change=lambda t: t + "start dbus 0.71\n", **hw)
check("OS-READY before init", 1, broken, readies=("0.10",) * 3, **hw)
check("the kernel does not say when it started init", 1, broken, kernel="[    0.300000] Freeing initrd memory: 1K\n", **hw)
report = check("the kernel does not say when it had unpacked the initramfs: said, no number", 0, "| 0.40 | - |",
               kernel="[    0.400000] Run /init as init process\n")
if report and json.loads(report)["core-vm"][0]["initrd unpacked at"] is not None:
    failed = 1
    print("FAIL - the report has no number for it either")
check("a variant without udev has no time of udev", 0, "| 0.30 | - | - | 0.02 |")

check("the median at the budget", 0, "within the budget", readies=("1.90", "2.00", "2.90"))
check("the median at 2.30 s, the end of the tolerance", 0, "by no more than a shared runner", readies=("1.90", "2.30", "2.90"))
check("the median just above", 1, "FAIL - core-vm: OS-READY 2.31 s", readies=("1.90", "2.31", "2.90"))

# The repository's own budgets (D10.8): the slowest of the five runs they come from, the last time
# the tolerance accepts and the first it does not.
with open(HERE + "/budgets.toml", encoding="utf-8") as f:
    REAL = f.read()
WITHIN, SHARED, OVER = ("within the budget of {} s", "over the budget of {} s by no more than a shared runner may differ",
                        "over the budget of {} s and its tolerance")
for variant, limit, times in (("core-hw", "1.7", (("1.52", WITHIN), ("1.95", SHARED), ("1.96", OVER))),
                              ("desktop", "2.6", (("2.25", WITHIN), ("2.99", SHARED), ("3.00", OVER)))):
    for ready, words in times:
        words = words.format(limit)
        check(f"{variant} in {ready} s is {words}", int("tolerance" in words),
              f"{'FAIL' if 'tolerance' in words else 'ok  '} - {variant}: OS-READY {ready} s after the start of the kernel, "
              f"the median of 3 boots: {words}\n", variant=variant, readies=("1.00", ready, "3.00"), budgets=REAL)

# The installed system, as test/installed-network.sh asks: the same, and no number.
for prompt, words in (("4.8", WITHIN), ("5.4", WITHIN), ("6.5", WITHIN), ("7.4", SHARED), ("7.5", OVER), ("15.0", OVER),
                      ("0.0", None), ("-1.2", None), (None, None)):
    measured = f"login prompt {prompt}s, first console 4.8s" if prompt else ""
    says = (f"the installed system: login prompt {prompt} s after the start of the kernel, one boot: {words.format('6.5')}\n"
            if words else f"the installed system: no time to the login prompt in '{measured}'\n")
    got = subprocess.run([sys.executable, SOURCE, measured], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    good = got.returncode == int(words in (OVER, None)) and got.stdout == says
    failed |= not good
    print(f"{'ok  ' if good else 'FAIL'} - '{measured}': exit {got.returncode}, {got.stdout.strip()}")
sys.exit(failed)
