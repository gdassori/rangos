#!/usr/bin/env python3
"""Host regressions for the T09.4 harness (not EFI execution)."""
import importlib.util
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
            (d / f"SecureBoot-{sb.EFI_GLOBAL}").write_bytes(b"\x00\x00\x00\x00\x01")
            (d / f"SetupMode-{sb.EFI_GLOBAL}").write_bytes(b"\x01\x00\x00\x00\x00")
            (d / f"T094UnsignedRejected-{sb.PROBE_GUID}").write_bytes(b"\x00\x00\x00\x00\x01")
            mounts = d / "mounts"
            mounts.write_text("efivarfs fixture efivarfs rw 0 0\n")
            script = sb.PROBE_STATE.replace("/sys/firmware/efi/efivars", tmp).replace(
                "/proc/mounts", str(mounts))
            out = subprocess.check_output(["sh", "-c", script], text=True)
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


if __name__ == "__main__":
    unittest.main(buffer=True)
