"""Where the time of a boot goes, and the budget of each variant (T03.2, D10.8, X8). Runs in the
QEMU test container, as the script of the "drive" mode of test/qemu.py; see test/boot-times.sh.

Boots the live medium of every variant BOOTS times as it is, and those with udev as many times
more with `udev-settle` in the sysinit runlevel, in turn. The image is the one that was built:
a line added from outside to the kernel command line starts a shell before /init, which leaves
one file for OpenRC (/etc/rc.conf.d, read by every service) and then runs /init. That file
notes the uptime at the start and at the end of each service, and when OpenRC reads a script
for its dependencies: the image brings those (build.sh), so no boot has to.

Two clocks. "from power on" is this machine's: from the start of QEMU to OS-READY on the serial
line, as test/boot.sh counts it. "from the kernel" is the guest's uptime at that moment. The
difference is the firmware's, the boot loader's and the unpacking of the kernel.
"""
import json, os, re, statistics, tomllib

BOOTS = 3
MARKS = "/run/boot-times"
# In the kernel command line a double quote ends the word, so the shell gets along without one.
HOOK = (r"bt() { read -r bt_t _ </proc/uptime; echo $1 $RC_SVCNAME $bt_t >>" + MARKS + r"; }; "
        r"if [ -e /run/openrc/starting/$RC_SVCNAME ]; then bt start; trap bt\ end 0; else bt depend; fi")
SETTLE = "ln -s /etc/init.d/udev-settle /etc/runlevels/sysinit/udev-settle; "
READ = (f"cat {MARKS}; dmesg | sed -n 's/^\\[ *\\([0-9.]*\\)\\] Run .* as init process$/start init \\1/p; "
        r"s/^\[ *\([0-9.]*\)\] Freeing initrd memory.*/end initrd \1/p'; "
        "/usr/libexec/rc/bin/rc-depend -u >/dev/null; cmp /var/cache/rc/deptree /run/openrc/deptree && echo same dependencies")
# The services whose cost X10 asks for; "between" is OpenRC itself, between two services.
GROUPS = (("udev", ("udev", "udev-trigger", "udev-settle")),
          ("dbus, elogind, NetworkManager", ("dbus", "elogind", "networkmanager")))
UNKNOWN = float("nan")


def cmdline(settle):
    """What is added to the kernel command line: the words after -- are the shell's own."""
    return ("rdinit=/bin/sh -- -c \"mkdir -p /etc/rc.conf.d; echo '" + HOOK + "' >/etc/rc.conf.d/boot-times.conf; "
            "touch -d @0 /etc/rc.conf.d/boot-times.conf /etc/rc.conf.d; "  # older than OpenRC's cache
            + (SETTLE if settle else "") + "exec /init\"")


def phases(total, marks):
    """{phase: seconds} of one boot, from its seconds to OS-READY and the lines READ printed;
    None if the lines are not all there."""
    start, end = {}, {}
    for kind, name, at in re.findall(r"(?m)^(start|end) (\S+) ([0-9.]+)$", marks):
        (start if kind == "start" else end)[name] = float(at)
    if "init" not in start or "os-ready" not in start:
        return None
    ready, init = start["os-ready"], start["init"]
    took = {s: end[s] - start[s] for s in start if s in end and s not in ("init", "os-ready")}
    found = {"from power on": total, "firmware, loader": total - ready, "from the kernel": ready,
             "kernel to init": init, "initrd unpacked at": end.get("initrd", UNKNOWN)}
    for name, services in GROUPS:
        found[name] = sum(took.get(s, 0) for s in services)
    found["other services"] = sum(took.values()) - sum(found[name] for name, _ in GROUPS)
    found["between"] = ready - init - sum(took.values())
    found["services"] = took
    found["cache"] = "same dependencies" in marks and not re.search(r"(?m)^depend \S+ [0-9.]+$", marks)
    return found


def boot(q, image, settle):
    vm = q.Vm(image, more_cmdline=cmdline(settle))
    try:
        if not vm.wait_for(r"(?m)^OS-READY", q.BOOT_TIMEOUT):
            q.fail(vm, f"no OS-READY within {q.BOOT_TIMEOUT}s")
            return None
        total = q.time.time() - vm.t0
        if not q.prime(vm):
            q.fail(vm, "no shell on the serial console")
            return None
        marks, _ = q.run_capture(vm, READ)
        found = phases(total, marks or "")
        if not found or settle != ("udev-settle" in found["services"]):
            q.fail(vm, f"the times of the services are not all there:\n{marks}")
            return None
        return found
    finally:
        vm.close()


def median(boots, phase):
    return statistics.median(b[phase] for b in boots)


def tables(runs):
    """The markdown of the report: `runs` is [(variant and case, [the boots])]."""
    head = [k for k in runs[0][1][0] if k not in ("services", "cache")]
    lines = ["### Boot times of the live medium (T03.2)", "",
             f"Seconds, the median of {BOOTS} boots, without a network card.", "",
             "| image | each boot, from power on | each boot, from the kernel | " + " | ".join(head) + " |",
             "|---" * (len(head) + 3) + "|"]
    for name, boots in runs:
        each = [" ".join(f"{b[k]:.2f}" for b in boots) for k in ("from power on", "from the kernel")]
        lines.append(f"| {name} | " + " | ".join(each + [f"{median(boots, k):.2f}" for k in head]) + " |")
    lines += ["", "The services that take longest, seconds (median):", ""]
    for name, boots in runs:
        took = {s: statistics.median(b["services"].get(s, 0) for b in boots) for s in boots[0]["services"]}
        longest = sorted(took.items(), key=lambda item: -item[1])[:8]
        lines.append(f"- {name}: " + ", ".join(f"{s} {t:.2f}" for s, t in longest))
    return "\n".join(lines) + "\n"


def main(q, image):
    with open("/work/recipe.conf", encoding="utf-8") as f:
        recipe = dict(re.findall(r'(?m)^(PRODUCT_ID|VARIANTS?)="?([^"\n]*)"?$', f.read()))
    with open("/work/test/budgets.toml", "rb") as f:
        budgets = tomllib.load(f)
    fail = 0
    runs = []
    for variant in recipe["VARIANTS"].split():
        where = "/work/out" if variant == recipe["VARIANT"] else f"/work/out/{variant}"
        cases = {variant: False}
        if os.path.exists(f"{where}/rootfs/etc/init.d/udev-settle"):
            cases[f"{variant}, with udev-settle"] = True
        boots = {name: [] for name in cases}
        for _ in range(BOOTS):
            for name, settle in cases.items():
                boots[name].append(boot(q, f"{where}/{recipe['PRODUCT_ID']}.efi", settle))
        for name in cases:
            if None in boots[name]:
                fail = 1
                print(f"FAIL - {name}: {BOOTS} boots to OS-READY with the times of their services")
                continue
            runs.append((name, boots[name]))
            print(f"ok   - {name}: {BOOTS} boots to OS-READY with the times of their services")
        if None in boots[variant]:
            continue
        if all(b["cache"] for b in boots[variant]):
            print(f"ok   - {variant}: OpenRC starts with the dependencies the image brings, and they are the ones it finds itself")
        else:
            fail = 1
            print(f"FAIL - {variant}: OpenRC reads the dependencies of its services at boot, or the image brings others")
        got, limit = median(boots[variant], "from the kernel"), budgets["boot"].get(variant)
        said = f"{variant}: OS-READY {got:.2f} s after the start of the kernel, the median of {BOOTS} boots"
        if limit is None:
            print(f"{said}: no budget yet")
        elif got <= limit:
            print(f"ok   - {said}: within the budget of {limit} s")
        elif got <= limit * budgets["tolerance"]["times"]:
            print(f"ok   - {said}: over the budget of {limit} s by no more than a shared runner may differ")
        else:
            fail = 1
            print(f"FAIL - {said}: over the budget of {limit} s and its tolerance")
    if runs:
        text = tables(runs)
        print("\n" + text)
        os.makedirs("/work/out/ci", exist_ok=True)
        with open("/work/out/ci/boot-times.md", "w", encoding="utf-8") as f:
            f.write(text)
        with open("/work/out/ci/boot-times.json", "w", encoding="utf-8") as f:
            json.dump(dict(runs), f, indent=1)
    return fail
