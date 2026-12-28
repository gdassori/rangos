#!/usr/bin/env python3
"""Host regressions for the budget gate, not evidence of guest performance."""
import copy
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import shlex
import tempfile
import tomllib
import unittest

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("perf_gate", HERE / "perf.py")
perf = importlib.util.module_from_spec(spec)
spec.loader.exec_module(perf)
BUDGETS = tomllib.loads((HERE / "budgets.toml").read_text())
SAMPLES = {
    "uki_bytes": [24_000_000], "iso_bytes": [29_000_000],
    "boot_s": [1.8, 1.7, 1.9], "ram_mib": [127, 123, 125],
    "vw_once_ms": [40, 35, 38, 42, 37],
    "ao_which_ms": [2, 1.9, 2.2, 2.1, 2],
    "vw_check_ms_per_file": [3, 5, 6, 4, 3],
}


class Gate(unittest.TestCase):
    def test_table(self):
        rows = perf.evaluate(SAMPLES, BUDGETS)
        self.assertTrue(all(row[-1] for row in rows))
        self.assertEqual(rows[2][3], 1.8)
        self.assertEqual(rows[3][3], 125)
        self.assertIn("disk usage: no budget yet", perf.table(rows))

    def test_budgets_judged_elsewhere(self):
        # core-hw, desktop and the installed system (T03.2) are in the same file: core-vm keeps its own.
        rows = perf.evaluate(SAMPLES, BUDGETS)
        self.assertEqual({r[0]: r[4] for r in rows}["boot_s"], 2.0)
        alone = copy.deepcopy(BUDGETS)
        del alone["installed"], alone["boot"]["core-hw"], alone["boot"]["desktop"]
        self.assertEqual(perf.evaluate(SAMPLES, alone), rows)

    def test_each_gate_can_fail(self):
        for key, _, _, count, _ in perf.METRICS:
            with self.subTest(key=key):
                samples = copy.deepcopy(SAMPLES)
                samples[key] = [100_000_000] * count
                rows = perf.evaluate(samples, BUDGETS)
                self.assertEqual([r[0] for r in rows if not r[-1]], [key])

    def test_tolerance(self):
        samples = copy.deepcopy(SAMPLES)
        samples["uki_bytes"] = [25_000_000]
        samples["iso_bytes"] = [31_500_000]
        samples["boot_s"] = [2.3] * 3
        self.assertTrue(all(r[-1] for r in perf.evaluate(samples, BUDGETS)))
        samples["uki_bytes"] = [25_000_001]
        samples["iso_bytes"] = [31_500_001]
        samples["boot_s"] = [2.301] * 3
        self.assertEqual([r[0] for r in perf.evaluate(samples, BUDGETS) if not r[-1]], ["uki_bytes", "iso_bytes", "boot_s"])

    def test_invalid_sample(self):
        for value in (0, -1, True, float("inf"), float("nan"), "1", None):
            with self.subTest(value=value):
                samples = copy.deepcopy(SAMPLES)
                samples["boot_s"][0] = value
                with self.assertRaises(ValueError):
                    perf.evaluate(samples, BUDGETS)
        for key in SAMPLES:
            samples = copy.deepcopy(SAMPLES)
            del samples[key]
            with self.assertRaises(ValueError):
                perf.evaluate(samples, BUDGETS)
        samples = copy.deepcopy(SAMPLES)
        samples["boot_s"].pop()
        with self.assertRaises(ValueError):
            perf.evaluate(samples, BUDGETS)

    def test_guest_batch_parser_and_warmup(self):
        def sample(i, k):
            return f"PERF {k} 10.00 {12 if i == 0 else 10}.40 {280 if k == 'vw_check_ms_per_file' else 40}"
        lines = [sample(i, k) for i in range(6) for k in sorted(perf.COMMANDS)]
        got = perf.command_samples("\n".join(lines))
        self.assertEqual(got["vw_once_ms"], [10] * 5)
        self.assertAlmostEqual(got["vw_check_ms_per_file"][0], 400 / 280)
        with self.assertRaisesRegex(ValueError, "ao_which_ms=1.*vw_check_ms_per_file=1.*vw_once_ms=1"):
            perf.command_samples("\n".join(lines[:3]))
        for bad in (lines[:-1], lines + [lines[0]], ["PERF junk"] + lines,
                    [line.replace(" 280", " 281") for line in lines],
                    [line.replace("10.40", "10.00") for line in lines]):
            with self.assertRaises(ValueError):
                perf.command_samples("\n".join(bad))

    def test_guest_script_exact_loop_with_standins(self):
        # The production script's only argument is an isolated root for this
        # fixture. Fake commands advance a deterministic centisecond clock;
        # no host views, network, installer or privileged process is touched.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "etc").mkdir()
            (root / "etc/os-release").write_text("ID=fixture\nVARIANT_ID=core-vm\n")
            views = root / "usr/share/fixture/installer"
            views.mkdir(parents=True)
            for name in ("user.view", "other.view"):
                (views / name).write_text("fixture\n")
            (root / "proc").mkdir()
            clock = root / "proc/uptime"
            calls = root / "calls"
            counter = root / "counter"
            clock.write_text("0.00 0.00\n")
            counter.write_text("0\n")
            bindir = root / "bin"
            bindir.mkdir()
            stub = bindir / "stub"
            stub.write_text("""#!/bin/sh
set -eu
case ${0##*/}:$1 in
    vw:run)
        [ "$#" -eq 3 ] && [ "$2" = --once ] &&
            [ "$3" = "$FIXTURE_ROOT/usr/share/fixture/installer/user.view" ]
        echo 'view Install 4/7: user'
        key=run ;;
    vw:check)
        [ "$#" -eq 3 ] &&
            [ "$2" = "$FIXTURE_ROOT/usr/share/fixture/installer/other.view" ] &&
            [ "$3" = "$FIXTURE_ROOT/usr/share/fixture/installer/user.view" ]
        key=check ;;
    ao:which)
        [ "$#" -eq 2 ] && [ "$2" = htop ]
        echo 'htop: command not found (try: ao htop)' >&2
        key=which ;;
    *) exit 99 ;;
esac
read -r ticks < "$COUNTER"
ticks=$((ticks + 1))
[ "$ticks" -ne "${FAIL_AT:-0}" ] || exit 42
printf '%s\n' "$ticks" > "$COUNTER"
printf '%d.%02d 0.00\n' "$((ticks / 100))" "$((ticks % 100))" > "$CLOCK"
printf '%s\n' "$key" >> "$CALLS"
""")
            stub.chmod(0o755)
            for name in ("vw", "ao"):
                (bindir / name).symlink_to(stub.name)
            env = dict(os.environ, PATH=f"{bindir}:{os.environ['PATH']}",
                       FIXTURE_ROOT=str(root), CLOCK=str(clock), COUNTER=str(counter), CALLS=str(calls))
            cmd = ["sh", str(HERE / "perf-guest.sh"), str(root)]
            result = subprocess.run(cmd, env=env, capture_output=True, text=True, timeout=30)
            self.assertEqual(result.returncode, 0, result.stderr)
            # One validation call plus 6 batches of 40 for each command.
            self.assertEqual(calls.read_text().splitlines().count("run"), 241)
            self.assertEqual(calls.read_text().splitlines().count("check"), 241)
            self.assertEqual(calls.read_text().splitlines().count("which"), 241)
            self.assertEqual(len(result.stdout.splitlines()), 18)
            samples = perf.command_samples(result.stdout)
            self.assertEqual(samples, {"vw_once_ms": [10] * 5, "ao_which_ms": [10] * 5,
                                       "vw_check_ms_per_file": [5] * 5})
            # A command failure during the timed batch must stop the script.
            counter.write_text("0\n")
            clock.write_text("0.00 0.00\n")
            failed = subprocess.run(cmd, env=dict(env, FAIL_AT="5"), capture_output=True, text=True, timeout=10)
            self.assertEqual(failed.returncode, 42)
            with self.assertRaises(ValueError):
                perf.command_samples(failed.stdout)

    def test_ci_runner_recognizes_each_check(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            good = root / "good.json"
            bad = root / "bad.json"
            good.write_text(json.dumps(SAMPLES))
            samples = copy.deepcopy(SAMPLES)
            samples["uki_bytes"] = [25_000_001]
            bad.write_text(json.dumps(samples))
            listing = root / "test.list"
            listing.write_text("\n".join(shlex.join([str(HERE / "perf.sh"), "--check", str(f)])
                                          for f in (good, bad)) + "\n")
            result = subprocess.run(["python3", str(HERE / "ci-list.py"), str(listing), str(root / "result")],
                                    cwd=root, env=dict(os.environ, GITHUB_STEP_SUMMARY=""),
                                    capture_output=True, text=True, timeout=30)
            self.assertEqual(result.returncode, 1, result.stdout)
            rows = json.loads((root / "result.json").read_text())
            self.assertEqual([(r["result"], r["ok"], r["fail"]) for r in rows],
                             [("pass", 7, 0), ("fail", 6, 1)])

    def test_real_cli_lowered_file_and_history(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            samples = root / "samples.json"
            samples.write_text(json.dumps(SAMPLES))
            budgets = root / "budgets.toml"
            text = (HERE / "budgets.toml").read_text()
            budgets.write_text(text.replace("uki_bytes = 25000000", "uki_bytes = 10000000"))
            cmd = [str(HERE / "perf.sh"), "--check", str(samples), "--budgets", str(budgets)]
            failed = subprocess.run(cmd, capture_output=True, text=True)
            self.assertEqual(failed.returncode, 1, failed.stderr)
            self.assertIn("| Live UKI |", failed.stdout)
            self.assertIn("| FAIL |", failed.stdout)
            budgets.write_text(text)
            self.assertEqual(subprocess.run(cmd, capture_output=True).returncode, 0)
            rows = perf.evaluate(SAMPLES, BUDGETS)
            history, report = root / "perf/history.tsv", root / "out/ci"
            for commit in ("a" * 40, "b" * 40):
                perf.write_results(rows, SAMPLES, commit, history, report)
            self.assertEqual(len(history.read_text().splitlines()), 15)
            self.assertEqual(len((report / "perf-history.tsv").read_text().splitlines()), 8)
            self.assertNotIn("a" * 40, (report / "perf-history.tsv").read_text())
            self.assertEqual(subprocess.run([str(HERE / "perf.sh"), "--check", str(report / "perf.json")],
                                            capture_output=True).returncode, 0)

    def test_missing_budget(self):
        budgets = copy.deepcopy(BUDGETS)
        del budgets["boot"]["core-vm"]
        with self.assertRaises(KeyError):
            perf.evaluate(SAMPLES, budgets)


if __name__ == "__main__":
    unittest.main(verbosity=2)
