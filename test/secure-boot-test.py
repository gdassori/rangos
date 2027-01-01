#!/usr/bin/env python3
"""Host regressions for the T09.4 harness (not EFI execution)."""
import importlib.util
import gzip
import os
import shutil
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import Mock, patch

spec = importlib.util.spec_from_file_location("secure_boot", Path(__file__).with_name("secure-boot.py"))
sb = importlib.util.module_from_spec(spec)
spec.loader.exec_module(sb)


class StateChecks(unittest.TestCase):
    def guest(self, output, rc=0, probe=False, expected=(1, 0), ready=True, prime=True):
        vm = Mock()
        vm.wait_for.return_value = ready
        with patch.object(sb.qemu, "prime", return_value=prime), patch.object(
            sb.qemu, "run_capture", return_value=(output, rc)
        ):
            sb.check_guest(vm, expected, probe=probe)

    def test_setup_and_active(self):
        self.guest("SecureBoot=0\nSetupMode=1\n", expected=(0, 1))
        self.guest("SecureBoot=1\nSetupMode=0\n")
        self.guest("SecureBoot=1\nSetupMode=0\nUnsignedRejected=1\n", probe=True)

    def test_no_negative_proof_or_wrong_value(self):
        for line in ("", "UnsignedRejected=0\n"):
            with self.subTest(line=line), self.assertRaises(RuntimeError):
                self.guest("SecureBoot=1\nSetupMode=0\n" + line, probe=True)

    def test_wrong_efi_state(self):
        for state in ("SecureBoot=0\nSetupMode=0\n", "SecureBoot=1\nSetupMode=1\n"):
            with self.subTest(state=state), self.assertRaises(RuntimeError):
                self.guest(state)

    def test_timeout_and_bad_guest_exit(self):
        with self.assertRaises(RuntimeError):
            self.guest(None, ready=False)
        with self.assertRaises(RuntimeError):
            self.guest(None, prime=False)
        with self.assertRaises(RuntimeError):
            self.guest("SecureBoot=1\nSetupMode=0\n", rc=1)

    def test_variable_reader_uses_payload_after_attributes(self):
        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp)
            (d / f"SecureBoot-{sb.EFI_GLOBAL}").write_bytes(b"\x06\x00\x00\x00\x01")
            (d / f"SetupMode-{sb.EFI_GLOBAL}").write_bytes(b"\x06\x00\x00\x00\x00")
            (d / f"T094UnsignedRejected-{sb.PROBE_GUID}").write_bytes(b"\x06\x00\x00\x00\x01")
            mounts = d / "mounts"
            mounts.write_text("efivarfs fixture efivarfs rw 0 0\n")
            script = sb.PROBE_STATE.replace("/sys/firmware/efi/efivars", tmp).replace(
                "/proc/mounts", str(mounts))
            # Reproduce the image od's treatment of -j4 (ignored): the old
            # command reads 6, the attributes, rather than the payload.
            real_od = shutil.which("od")
            self.assertIsNotNone(real_od)
            bin_dir = d / "bin"
            bin_dir.mkdir()
            stub = bin_dir / "od"
            stub.write_text("#!/bin/sh\nif [ \"$3\" = -j4 ]; then\n"
                            "    shift 3; exec \"$REAL_OD\" -An -tu1 \"$@\"\n"
                            "fi\nexec \"$REAL_OD\" \"$@\"\n")
            stub.chmod(0o755)
            env = dict(os.environ, PATH=f"{bin_dir}:{os.environ['PATH']}", REAL_OD=real_od)
            old = script.replace('tail -c 1 "$d/$2" | od -An -tu1', 'od -An -tu1 -j4 -N1 "$d/$2"')
            wrong = subprocess.check_output(["sh", "-c", old], text=True, env=env)
            self.assertEqual(wrong, "SecureBoot=6\nSetupMode=6\nUnsignedRejected=6\n")
            out = subprocess.check_output(["sh", "-c", script], text=True, env=env)
            self.assertEqual(out, "SecureBoot=1\nSetupMode=0\nUnsignedRejected=1\n")
            (d / f"T094UnsignedRejected-{sb.PROBE_GUID}").write_bytes(b"\x00\x00\x00\x00")
            bad = subprocess.run(["sh", "-c", script], stdout=subprocess.PIPE)
            self.assertNotEqual(bad.returncode, 0)


class EnrollmentChecks(unittest.TestCase):
    def test_reset_not_an_error_exit(self):
        vm = Mock()
        vm.p.poll.return_value = 0
        vm.p.returncode = 0
        sb.enrol(vm)
        vm.p.returncode = 2
        with self.assertRaises(RuntimeError):
            sb.enrol(vm)

    def test_main_same_flash_all_boots(self):
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            code, vars_file = work / "code", work / "vars"
            code.write_bytes(b"code")
            vars_file.write_bytes(b"blank")
            calls = []
            with patch.object(sb, "CODE", code), patch.object(sb, "VARS", vars_file), patch.object(
                sb, "with_vm", side_effect=lambda disk, flash, cb: calls.append((disk, flash, cb))
            ):
                sb.main(work)
            self.assertEqual([x[0].name for x in calls], [
                "setup.img", "enroll.img", "enroll.img", "negative.img"])
            self.assertEqual({x[1] for x in calls}, {work / "machine-vars.fd"})
            self.assertEqual((work / "machine-vars.fd").read_bytes(), b"blank")
            self.assertEqual(vars_file.read_bytes(), b"blank")


class HardeningChecks(unittest.TestCase):
    def fields(self, **overrides):
        return {
            "kernel": "1.2.3-0-lts", "securityfs": "mounted",
            "lockdown": "none [integrity] confidentiality",
            "lockdown_config": "enabled", "lockdown_arg": "integrity",
            "cmdline_flags": " ".join(sb.HARDENING_FLAGS), "boot_module": "loaded",
            **sb.HARDENING_VALUES, **overrides,
        }

    @staticmethod
    def output(fields):
        return "".join(f"{key}={value}\n" for key, value in fields.items())

    def test_exact_d09_11_overlay(self):
        config = Path(__file__).parent.parent / "overlay-hw/etc/sysctl.d/60-hardening.conf"
        lines = [line.partition("=") for line in config.read_text().splitlines()
                 if line.strip() and not line.startswith("#")]
        self.assertEqual(len(lines), 7)
        self.assertTrue(all(sep == "=" for _, sep, _ in lines))
        self.assertEqual({key.strip(): value.strip() for key, _, value in lines},
                         sb.HARDENING_VALUES)

    def test_modes_are_distinguished(self):
        cases = [
            ({}, "integrity active"),
            ({"lockdown": "[none] integrity confidentiality"}, "none active"),
            ({"lockdown": "none integrity [confidentiality]"}, "confidentiality active"),
            ({"lockdown": "unavailable", "lockdown_config": "disabled"}, "kernel configuration explicitly disables"),
            ({"lockdown": "unavailable", "lockdown_config": "unavailable"}, "unresolved"),
            ({"lockdown": "unavailable", "lockdown_config": "disabled",
              "securityfs": "unavailable"}, "unresolved"),
        ]
        for overrides, wanted in cases:
            with self.subTest(overrides=overrides):
                actual = sb.hardening_fields(self.output(self.fields(**overrides)))
                self.assertTrue(sb.lockdown_result(actual).startswith(wanted))

    def test_malformed_incomplete_inconsistent_observations(self):
        good = self.output(self.fields())
        invalid = [
            good + "lockdown=unavailable\n",
            good.replace("kernel.kptr_restrict=2\n", ""),
            good.replace("kernel=1.2.3-0-lts", "kernel=1.2.3"),
            good.replace("none [integrity] confidentiality", "[none] [integrity] confidentiality"),
            good.replace("securityfs=mounted", "securityfs=unavailable"),
            good.replace("lockdown_config=enabled", "lockdown_config=disabled"),
            good.replace("lockdown_arg=integrity", "lockdown_arg=unknown"),
            good + "unexpected=1\n",
        ]
        for output in invalid:
            with self.subTest(output=output), self.assertRaises(RuntimeError):
                sb.hardening_fields(output)

    def test_sysctls_must_be_exact_or_fail(self):
        vm = Mock()
        with patch.object(sb.qemu, "run_capture", return_value=(self.output(self.fields()), 0)):
            sb.check_hardening(vm)
        for key in sb.HARDENING_VALUES:
            with self.subTest(key=key):
                for bad in ("0", "unavailable"):
                    fields = self.fields(**{key: bad})
                    with patch.object(sb.qemu, "run_capture", return_value=(self.output(fields), 0)), \
                            self.assertRaisesRegex(RuntimeError, "D09.11 sysctl mismatch"):
                        sb.check_hardening(vm)

    def test_phase_two_requires_integrity_flags_and_module(self):
        for overrides in (
                {"lockdown": "[none] integrity confidentiality"},
                {"lockdown_arg": "absent"}, {"boot_module": "missing"},
                {"cmdline_flags": ""}, {"cmdline_flags": " ".join(sb.HARDENING_FLAGS[:-1])},
                {"cmdline_flags": " ".join(sb.HARDENING_FLAGS) + " invalid"},
                {"cmdline_flags": " ".join(sb.HARDENING_FLAGS) + " slab_nomerge"}):
            with self.subTest(overrides=overrides), patch.object(
                    sb.qemu, "run_capture", return_value=(self.output(self.fields(**overrides)), 0)), \
                    self.assertRaises(RuntimeError):
                sb.check_hardening(Mock())

    def test_probe_failure_and_firmware_order(self):
        vm = Mock()
        with patch.object(sb.qemu, "run_capture", return_value=(None, 1)), \
                self.assertRaises(RuntimeError):
            sb.check_hardening(vm)
        with patch.object(sb, "check_guest", side_effect=RuntimeError("not enrolled")), \
                patch.object(sb, "check_hardening") as hardening, self.assertRaises(RuntimeError):
            sb.check_enrolled(vm)
        hardening.assert_not_called()
        with patch.object(sb, "check_guest") as guest, patch.object(sb, "check_hardening") as hardening:
            sb.check_enrolled(vm)
        guest.assert_called_once_with(vm, (1, 0))
        hardening.assert_called_once_with(vm)

    def test_guest_reader_on_ordinary_files(self):
        # Replace every kernel path with synthetic ordinary files; neither
        # the host's mount table nor its sysctl values are consulted or changed.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            sec = root / "security"
            sec.mkdir()
            mounts = root / "mounts"
            mounts.write_text(f"securityfs {sec} securityfs ro 0 0\n")
            (sec / "lockdown").write_text("none [integrity] confidentiality\n")
            config = root / "config.gz"
            config.write_bytes(gzip.compress(b"CONFIG_SECURITY_LOCKDOWN_LSM=y\n"))
            cmdline = root / "cmdline"
            cmdline.write_text("fixture-private-value=not-reported " + " ".join(sb.HARDENING_FLAGS) + "\n")
            modules = root / "modules"
            modules.write_text("virtio_pci 123 0 - Live 0x0\n")
            script = sb.HARDENING
            for old, new in (("/proc/mounts", mounts), ("/sys/kernel/security", sec),
                             ("/proc/config.gz", config), ("/proc/cmdline", cmdline),
                             ("/proc/modules", modules)):
                script = script.replace(old, str(new))
            stubs = ("uname() { echo 1.2.3-0-lts; }\n"
                     "mount() { return 1; }\n"
                     "sysctl() { case \"$2\" in\n" +
                     "".join(f"{key}) echo {value} ;;\n"
                             for key, value in sb.HARDENING_VALUES.items()) +
                     "*) return 1 ;; esac; }\n")
            output = subprocess.check_output(["sh", "-c", stubs + script], text=True)
            self.assertNotIn("not-reported", output)
            fields = sb.hardening_fields(output)
            self.assertEqual(fields, self.fields())
            cmdline.write_text(" ".join(sb.HARDENING_FLAGS) + " init_on_alloc=0\n")
            conflicting = sb.hardening_fields(subprocess.check_output(
                ["sh", "-c", stubs + script], text=True))
            self.assertTrue(conflicting["cmdline_flags"].endswith(" invalid"))
            (sec / "lockdown").unlink()
            config.write_bytes(gzip.compress(b"# CONFIG_SECURITY_LOCKDOWN_LSM is not set\n"))
            fields = sb.hardening_fields(subprocess.check_output(
                ["sh", "-c", stubs + script], text=True))
            self.assertEqual(fields["lockdown"], "unavailable")
            self.assertEqual(fields["lockdown_config"], "disabled")
            mounts.write_text("")
            fields = sb.hardening_fields(subprocess.check_output(
                ["sh", "-c", stubs + script], text=True))
            self.assertTrue(sb.lockdown_result(fields).startswith("unresolved"))


if __name__ == "__main__":
    unittest.main(buffer=True)
