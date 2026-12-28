#!/usr/bin/env python3
"""D10.8 core-vm performance gate. Collect in the existing KVM harness, judge on host.

The first boot of each kind and first command batch are discarded. The boot
clock is T03.2's measurement, not a new definition of boot time. Raw samples
are retained; missing, malformed, non-finite, or incomplete inputs fail closed.
"""
import argparse
import importlib.util
import json
import math
from pathlib import Path
import re
import statistics
import sys
import tomllib

HERE = Path(__file__).resolve().parent
METRICS = (
    ("uki_bytes", "Live UKI", "bytes", 1, "none"),
    ("iso_bytes", "Live ISO", "bytes", 1, "size"),
    ("boot_s", "Kernel start to OS-READY", "s", 3, "time"),
    ("ram_mib", "RAM used (free -m, 2G)", "MiB", 3, "none"),
    ("vw_once_ms", "vw run --once (shipped user.view)", "ms", 5, "time"),
    ("ao_which_ms", "ao which htop (offline)", "ms", 5, "time"),
    ("vw_check_ms_per_file", "vw check (shipped installer views, no agent)", "ms/file", 5, "time"),
)
COMMANDS = {k for k, _, _, n, _ in METRICS if n == 5}
SAMPLE_RE = re.compile(r"PERF (\w+) (\d+\.\d{2}) (\d+\.\d{2}) ([1-9]\d*)")
PENDING = (
    "core-hw and desktop (live): start judged by test/boot-times.sh (T03.2); no other budget.",
    "Installed system: login judged by test/installed-network.sh (T03.2); disk usage: no budget yet; packs retired (X21.4).",
)


def positive(value, name):
    if type(value) not in (int, float) or not math.isfinite(value) or value <= 0:
        raise ValueError(f"{name}: expected a positive finite number")
    return value


def command_samples(output):
    found = {key: [] for key in COMMANDS}
    counts = {}
    for line in output.splitlines():
        if not line.startswith("PERF "):
            continue
        match = SAMPLE_RE.fullmatch(line)
        if not match or match[1] not in found:
            raise ValueError("bad guest sample record")
        label, start, end, count = match.groups()
        count = int(count)
        if count % 40 or (label != "vw_check_ms_per_file" and count != 40):
            raise ValueError(f"bad batch count for {label}")
        if counts.setdefault(label, count) != count:
            raise ValueError(f"batch count changed for {label}")
        # Convert the quantized guest clock to integer centiseconds first.
        elapsed = (int(end.replace(".", "")) - int(start.replace(".", ""))) * 10
        found[label].append(positive(elapsed / count, label))
    if any(len(values) != 6 for values in found.values()):
        counts = ", ".join(f"{key}={len(found[key])}" for key in sorted(found))
        raise ValueError(f"expected six batches of each command (one warmup, five samples); got {counts}")
    return {key: values[1:] for key, values in found.items()}


def evaluate(samples, budgets):
    if not isinstance(samples, dict) or set(samples) != {key for key, *_ in METRICS}:
        raise ValueError("missing or unexpected performance measurements")
    limits = budgets["core-vm"]
    times = positive(budgets["tolerance"]["times"], "timing tolerance")
    sizes = positive(budgets["tolerance"]["sizes"]["factor"], "size tolerance")
    if times < 1 or sizes < 1:
        raise ValueError("tolerance factors must be at least one")
    factors = {"time": times, "size": sizes, "none": 1}
    rows = []
    for key, label, unit, count, kind in METRICS:
        values = samples[key]
        if not isinstance(values, list) or len(values) != count:
            raise ValueError(f"{key}: expected {count} samples")
        got = statistics.median(positive(value, key) for value in values)
        if key in ("uki_bytes", "iso_bytes", "ram_mib") and any(type(v) is not int for v in values):
            raise ValueError(f"{key}: expected integer samples")
        limit = positive(budgets["boot"]["core-vm"] if key == "boot_s" else limits[key], key)
        maximum = limit * factors[kind]
        if not math.isfinite(maximum):
            raise ValueError(f"{key}: invalid effective limit")
        rows.append((key, label, unit, got, limit, maximum, got <= maximum))
    return rows


def table(rows):
    lines = ["### Performance budgets (D10.8, core-vm)", "",
             "| Metric | Median | Budget | With tolerance | Result |",
             "|---|---:|---:|---:|---|"]
    for _, label, unit, got, limit, maximum, ok in rows:
        lines.append(f"| {label} | {got:.12g} {unit} | {limit:.12g} | {maximum:.12g} | {'PASS' if ok else 'FAIL'} |")
    return "\n".join(lines + ["", *("- " + item for item in PENDING), ""])


def read_log(path):
    lines = [line.removeprefix("PERF-SAMPLES ") for line in path.read_text().splitlines()
             if line.startswith("PERF-SAMPLES ")]
    if len(lines) != 1:
        raise ValueError("expected exactly one guest sample record")
    return json.loads(lines[0])


def write_results(rows, samples, commit, history, report):
    if not re.fullmatch(r"[0-9a-f]{40,64}", commit):
        raise ValueError("expected a full commit SHA")
    header = "commit\tvariant\tmetric\tunit\tmedian\tbudget\tmax\tpass\n"
    data = "".join(f"{commit}\tcore-vm\t{key}\t{unit}\t{got:.12g}\t{limit:.12g}\t{maximum:.12g}\t{int(ok)}\n"
                   for key, _, unit, got, limit, maximum, ok in rows)
    history.parent.mkdir(parents=True, exist_ok=True)
    with history.open("a+", encoding="utf-8") as f:
        f.seek(0)
        existing = f.readline()
        if existing and existing != header:
            raise ValueError("unexpected performance history header")
        if not existing:
            f.write(header)
        f.write(data)
    report.mkdir(parents=True, exist_ok=True)
    (report / "perf.md").write_text(table(rows), encoding="utf-8")
    (report / "perf.json").write_text(json.dumps({"commit": commit, "samples": samples}, indent=2) + "\n")
    # Only this run's record is handed to the part join; local history may contain other commits.
    (report / "perf-history.tsv").write_text(header + data, encoding="utf-8")


def main(q, image):
    spec = importlib.util.spec_from_file_location("boot_times", HERE / "boot-times.py")
    bt = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(bt)
    # The .efi path mounted by qemu_py is the core-vm artifact. Its build's
    # runlevels describe the same image, on /work.
    rootfs = Path("/work/out/rootfs/etc/runlevels")
    enabled = [s.name for level in ("sysinit", "boot", "default") for s in (rootfs / level).iterdir()]
    boot = []
    ram = []
    commands = None
    for _ in range(4):
        got = bt.boot(q, image, False, enabled)
        if got is None:
            return 1
        boot.append(got["from the kernel"])
        print(f"PERF-BOOT {len(boot)} {boot[-1]:.12g} s", flush=True)
    # The ordinary boots (without the instrumentation) measure live RAM.
    # Do not let command runs perturb the RAM samples.
    for i in range(4):
        vm = q.Vm(image)
        try:
            if not vm.wait_for(r"(?m)^OS-READY", q.BOOT_TIMEOUT) or not q.prime(vm):
                q.fail(vm, "perf: guest did not reach a shell")
                return 1
            out, rc = q.run_capture(vm, "set -e; free -m | awk '$1 == \"Mem:\" { print $3 }'")
            if rc != 0 or not re.fullmatch(r"\s*[1-9]\d*\s*", out or ""):
                q.fail(vm, "perf: free -m did not give RAM used")
                return 1
            ram.append(int(out))
            print(f"PERF-RAM {len(ram)} {ram[-1]} MiB", flush=True)
            if i == 3:
                out, rc = q.run_capture(vm, (HERE / "perf-guest.sh").read_text(), timeout=240)
                # Show validated, structured numeric records even when judging
                # later fails. Do not copy arbitrary console lines into the log.
                for line in (out or "").splitlines():
                    match = SAMPLE_RE.fullmatch(line)
                    if match and match[1] in COMMANDS:
                        print(line, flush=True)
                if rc != 0:
                    q.fail(vm, "perf: guest command measurement failed")
                    return 1
                try:
                    commands = command_samples(out)
                except ValueError as exc:
                    print(f"FAIL - perf: {exc}", flush=True)
                    return 1
        finally:
            vm.close()
    print("PERF-SAMPLES " + json.dumps({"boot_s": boot[1:], "ram_mib": ram[1:], **commands}))
    return 0


def cli():
    p = argparse.ArgumentParser(description=__doc__)
    source = p.add_mutually_exclusive_group(required=True)
    source.add_argument("--check", type=Path, help="judge an existing raw sample JSON (no history write)")
    source.add_argument("--log", type=Path, help="collect a successful guest sample record")
    p.add_argument("--budgets", type=Path, default=HERE / "budgets.toml")
    p.add_argument("--uki", type=Path)
    p.add_argument("--iso", type=Path)
    p.add_argument("--commit")
    p.add_argument("--history", type=Path)
    p.add_argument("--report", type=Path)
    a = p.parse_args()
    try:
        if a.check:
            samples = json.loads(a.check.read_text())
            if isinstance(samples, dict) and set(samples) == {"commit", "samples"}:
                samples = samples["samples"]
        else:
            if not all((a.uki, a.iso, a.commit, a.history, a.report)):
                raise ValueError("collection requires both images, commit, history and report")
            samples = read_log(a.log)
            if not a.uki.is_file() or not a.iso.is_file():
                raise ValueError("UKI and ISO must be regular files")
            if set(samples) != {key for key, _, _, count, _ in METRICS if count != 1}:
                raise ValueError("unexpected guest sample keys")
            samples.update(uki_bytes=[a.uki.stat().st_size], iso_bytes=[a.iso.stat().st_size])
        with a.budgets.open("rb") as f:
            rows = evaluate(samples, tomllib.load(f))
        # F121: CI must see explicit per-check outcomes, not just exit status.
        for _, label, unit, got, limit, maximum, ok in rows:
            print(f"{'ok   -' if ok else 'FAIL -'} {label}: {got:.12g} {unit} "
                  f"(effective limit {maximum:.12g} {unit})")
        print()
        print(table(rows))
        if a.log:
            write_results(rows, samples, a.commit, a.history, a.report)
        return int(not all(row[-1] for row in rows))
    except (OSError, ValueError, KeyError, TypeError, OverflowError) as e:
        print(f"FAIL - perf: {e}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(cli())
