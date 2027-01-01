"""Where the time of a boot goes, and the budget of each variant (T03.2, D10.8, X8). Runs in the
QEMU test container, as the script of the "drive" mode of test/qemu.py; see test/boot-times.sh.
On the host, test/installed-network.sh: boot-times.py <what diskboot of test/qemu.py measured>
judges the start of an installed system. Prints the verdict; exits 1 if it is too slow.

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
import json, os, re, statistics, sys, tomllib

BOOTS = 3
MARKS = "/run/boot-times"
# In the kernel command line a double quote ends the word, so the shell gets along without one.
HOOK = (r"bt() { read -r bt_t _ </proc/uptime; echo $1 $RC_SVCNAME $bt_t >>" + MARKS + r"; }; "
        r"if [ -e /run/openrc/starting/$RC_SVCNAME ]; then bt start; trap bt\ end 0; else bt depend; fi")
SETTLE = "ln -s /etc/init.d/udev-settle /etc/runlevels/sysinit/udev-settle; "
# The last lines make the dependencies anew and compare. OpenRC's copy of what the image brought is
# removed first, so what is compared is new or is not there; with set -e a failure is the status.
READ = (f"set -e; cat {MARKS}; dmesg | sed -n 's/^\\[ *\\([0-9.]*\\)\\] Run .* as init process$/start init \\1/p; "
        r"s/^\[ *\([0-9.]*\)\] Freeing initrd memory.*/end initrd \1/p'; "
        "rm -f /run/openrc/deptree /run/openrc/depconfig; /usr/libexec/rc/bin/rc-depend -u >/dev/null; [ -s /run/openrc/deptree ]; "
        "if cmp -s /var/cache/rc/deptree /run/openrc/deptree; then echo same dependencies; else echo other dependencies; fi")
# The services whose cost X10 asks for; "between" is OpenRC itself, between two services.
GROUPS = (("udev", ("udev", "udev-trigger", "udev-settle")),
          ("dbus, elogind, NetworkManager", ("dbus", "elogind", "networkmanager")))


def cmdline(settle):
    """What is added to the kernel command line: the words after -- are the shell's own."""
    return ("rdinit=/bin/sh -- -c \"mkdir -p /etc/rc.conf.d; echo '" + HOOK + "' >/etc/rc.conf.d/boot-times.conf; "
            "touch -d @0 /etc/rc.conf.d/boot-times.conf /etc/rc.conf.d; "  # older than OpenRC's cache
            + (SETTLE if settle else "") + "exec /init\"")


def phases(total, marks, enabled):
    """{phase: seconds} of one boot, from its seconds to OS-READY, the lines READ printed and the
    services the image enables. None is a phase this boot does not have. ValueError if a time that
    has to be there is not, or if the times are in no possible order.

    The services are timed by /proc/uptime, which is cut off to a hundredth of a second, and init
    and the initramfs by the kernel's log, in microseconds. All of them are cut off alike here and
    compared and subtracted in whole hundredths: init at 1.020054 and a service at 1.02 are at the
    same time (F131). Only the two of the kernel's log are compared with each other as they are."""
    start, end, exact = {}, {}, {}
    for line in re.findall(r"(?m)^(?:start|end) .*$", marks):
        m = re.fullmatch(r"(start|end) (\S+) ((\d+)\.(\d\d)\d*)\s*", line)
        if not m:
            raise ValueError(f"not a time: {line}")
        at = start if m[1] == "start" else end
        if m[2] in at:
            raise ValueError(f"twice: {line}")
        at[m[2]] = int(m[4] + m[5])
        exact[m[1], m[2]] = float(m[3])
    if "init" not in start or "os-ready" not in start:
        raise ValueError("no start of init or of os-ready")
    init, ready = start.pop("init"), start.pop("os-ready")
    end.pop("os-ready", None)
    unpacked = end.pop("initrd", None)  # the kernel's word, which it need not say
    lost = sorted((set(enabled) - {"os-ready"} | start.keys() | end.keys()) - (start.keys() & end.keys()))
    if lost:
        raise ValueError("no start or no end of " + ", ".join(lost))
    took = {s: end[s] - start[s] for s in start}
    wrong = [s for s in start if not init <= start[s] <= end[s] <= ready]
    if wrong or exact.get(("end", "initrd"), 0) > exact["start", "init"] or not init <= ready <= total * 100:
        raise ValueError("out of order: " + (", ".join(wrong) or "the phases"))
    # OpenRC starts one service after the other (rc_parallel is off).
    order = sorted(start, key=lambda s: (start[s], end[s]))
    for before, after in zip(order, order[1:]):
        if end[before] - start[after] > 1:
            raise ValueError(f"at the same time: {before} and {after}")
    found = {"from power on": total, "firmware, loader": total - ready / 100, "from the kernel": ready / 100,
             "kernel to init": init / 100, "initrd unpacked at": None if unpacked is None else unpacked / 100}
    grouped = 0
    for name, services in GROUPS:
        ran = [took[s] for s in services if s in took]
        found[name] = sum(ran) / 100 if ran else None
        grouped += sum(ran)
    found["other services"] = (sum(took.values()) - grouped) / 100
    # Not below 0, where services overlap by the hundredth that is let pass.
    found["between"] = max(0, ready - init - sum(took.values())) / 100
    found["services"] = {s: t / 100 for s, t in took.items()}
    found["cache"] = bool(re.search(r"(?m)^same dependencies$", marks)) and not re.search(r"(?m)^depend \S+ \d", marks)
    return found


def boot(q, image, settle, enabled):
    vm = q.Vm(image, more_cmdline=cmdline(settle))
    try:
        if not vm.wait_for(r"(?m)^OS-READY", q.BOOT_TIMEOUT):
            q.fail(vm, f"no OS-READY within {q.BOOT_TIMEOUT}s")
            return None
        total = q.time.time() - vm.t0
        if not q.prime(vm):
            q.fail(vm, "no shell on the serial console")
            return None
        marks, rc = q.run_capture(vm, READ)
        if rc != 0:
            q.fail(vm, f"the times or the dependencies of the services cannot be read (exit {rc}):\n{marks}")
            return None
        try:
            found = phases(total, marks, enabled + ["udev-settle"] * settle)
        except ValueError as e:
            q.fail(vm, f"the times of the services: {e}\n{marks}")
            return None
        if not settle and "udev-settle" in found["services"]:
            q.fail(vm, "udev-settle ran, and the image does not enable it")
            return None
        return found
    finally:
        vm.close()


def median(boots, phase):
    """None if a boot does not have the phase."""
    took = [b[phase] for b in boots]
    return None if None in took else statistics.median(took)


def verdict(got, limit, tolerance):
    """(whether the time is accepted, what is said of it)"""
    if limit is None:
        return True, "no budget yet"
    if got <= limit:
        return True, f"within the budget of {limit} s"
    if got <= round(limit * tolerance, 3):
        return True, f"over the budget of {limit} s by no more than a shared runner may differ"
    return False, f"over the budget of {limit} s and its tolerance"


def installed(measured, budgets):
    """(whether the time is accepted, the sentence), from the words after "since the kernel's
    start: " of the line DISKBOOT."""
    m = re.fullmatch(r"login prompt (\d+\.\d)s, first console \d+\.\ds", measured)
    if not m or float(m[1]) == 0:
        return False, f"the installed system: no time to the login prompt in '{measured}'"
    good, words = verdict(float(m[1]), budgets["installed"]["login_prompt"], budgets["tolerance"]["times"])
    return good, f"the installed system: login prompt {m[1]} s after the start of the kernel, one boot: {words}"


def tables(runs):
    """The markdown of the report: `runs` is [(variant and case, [the boots])]."""
    head = [k for k in runs[0][1][0] if k not in ("services", "cache")]
    lines = ["### Boot times of the live medium (T03.2)", "",
             f"Seconds, the median of {BOOTS} boots, without a network card. `-`: the image has no such service, "
             "or the kernel did not say it.", "",
             "| image | each boot, from power on | each boot, from the kernel | " + " | ".join(head) + " |",
             "|---" * (len(head) + 3) + "|"]
    for name, boots in runs:
        each = [" ".join(f"{b[k]:.2f}" for b in boots) for k in ("from power on", "from the kernel")]
        lines.append(f"| {name} | " + " | ".join(each + ["-" if (t := median(boots, k)) is None else f"{t:.2f}" for k in head]) + " |")
    lines += ["", "The services that take longest, seconds (median):", ""]
    for name, boots in runs:
        took = {s: statistics.median(b["services"][s] for b in boots)
                for s in boots[0]["services"] if all(s in b["services"] for b in boots)}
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
        enabled = [s for level in ("sysinit", "boot", "default") for s in os.listdir(f"{where}/rootfs/etc/runlevels/{level}")]
        cases = {variant: False}
        if os.path.exists(f"{where}/rootfs/etc/init.d/udev-settle"):
            cases[f"{variant}, with udev-settle"] = True
        boots = {name: [] for name in cases}
        for _ in range(BOOTS):
            for name, settle in cases.items():
                boots[name].append(boot(q, f"{where}/{recipe['PRODUCT_ID']}.efi", settle, enabled))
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
        good, words = verdict(got, limit, budgets["tolerance"]["times"])
        said = f"{variant}: OS-READY {got:.2f} s after the start of the kernel, the median of {BOOTS} boots: {words}"
        print(said if limit is None else f"{'ok  ' if good else 'FAIL'} - {said}")
        fail = fail or not good
    if runs:
        text = tables(runs)
        print("\n" + text)
        os.makedirs("/work/out/ci", exist_ok=True)
        with open("/work/out/ci/boot-times.md", "w", encoding="utf-8") as f:
            f.write(text)
        with open("/work/out/ci/boot-times.json", "w", encoding="utf-8") as f:
            json.dump(dict(runs), f, indent=1, allow_nan=False)
    return int(fail)


if __name__ == "__main__":
    with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "budgets.toml"), "rb") as f:
        good, said = installed(sys.argv[1], tomllib.load(f))
    print(said)
    sys.exit(not good)
