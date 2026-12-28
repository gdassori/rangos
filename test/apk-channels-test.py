#!/usr/bin/env python3
"""Host checks of two-channel staging, using the T09.12 apk/signing stand-ins.
Real package installation, VM and protected publication are separate tests.
"""
import os
from pathlib import Path
import runpy
import subprocess
import tarfile
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
TOOLS = runpy.run_path(str(ROOT / "test/apk-repo-test.py"))


class Channels(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.d = Path(self.temp.name)
        self.bin = self.d / "bin"
        self.bin.mkdir()
        for name, body in (("apk", TOOLS["APK"]), ("abuild-sign", TOOLS["SIGN"])):
            path = self.bin / name
            path.write_text(body)
            path.chmod(0o755)
        self.key = self.d / "release.rsa"
        subprocess.run(["openssl", "genrsa", "-out", str(self.key), "2048"], check=True,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        subprocess.run(["openssl", "rsa", "-in", str(self.key), "-pubout", "-out", str(self.key)+".pub"],
                       check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.stable, self.beta = self.d / "stable-input", self.d / "beta-input"
        self.stable.mkdir(); self.beta.mkdir()
        (self.stable / "base-1.0-r0.apk").write_text("signed:noarch:base:1.0-r0")
        (self.beta / "extra-1.0-r0.apk").write_text("signed:noarch:extra:1.0-r0")
        self.dest = self.d / "publication"

    def stage(self, **kw):
        result = subprocess.run(["sh", str(ROOT / "scripts/apk-channels"), str(self.key), "x86_64",
                                 str(self.dest), str(kw.get("stable", self.stable)), str(kw.get("beta", self.beta))],
                                capture_output=True, text=True, env=dict(os.environ, PATH=f"{self.bin}:{os.environ['PATH']}"))
        self.assertEqual(list(self.d.glob(".apk-channels.*")), [])
        return result

    def test_isolation_and_no_overwrite(self):
        result = self.stage()
        self.assertEqual(result.returncode, 0, result.stderr)
        files = {str(p.relative_to(self.dest)) for p in self.dest.rglob("*") if p.is_file()}
        self.assertEqual(files, {"keys/release.rsa.pub", "stable/x86_64/base-1.0-r0.apk", "stable/x86_64/APKINDEX.tar.gz",
                                 "beta/x86_64/extra-1.0-r0.apk", "beta/x86_64/APKINDEX.tar.gz"})
        for channel, want, other in (("stable", "base", "extra"), ("beta", "extra", "base")):
            with tarfile.open(self.dest / channel / "x86_64/APKINDEX.tar.gz", "r:gz") as index:
                content = index.extractfile("APKINDEX").read().decode()
                self.assertIn(f"P:{want}\n", content)
                self.assertNotIn(f"P:{other}\n", content)
        self.assertEqual((self.dest / "keys/release.rsa.pub").read_bytes(), Path(str(self.key)+".pub").read_bytes())
        original = {p: p.read_bytes() for p in self.dest.rglob("*") if p.is_file()}
        self.assertNotEqual(self.stage().returncode, 0)
        self.assertEqual({p: p.read_bytes() for p in original}, original)

    def test_second_channel_failure_does_not_publish_first(self):
        (self.beta / "extra-1.0-r0.apk").write_text("foreign:noarch:extra:1.0-r0")
        result = self.stage()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("beta staging failed", result.stderr)
        self.assertFalse(self.dest.exists())

    def test_empty_and_same_channel_refused(self):
        (self.beta / "extra-1.0-r0.apk").unlink()
        self.assertNotEqual(self.stage().returncode, 0)
        self.assertFalse(self.dest.exists())
        result = self.stage(beta=self.stable)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("distinct", result.stderr)
        self.assertFalse(self.dest.exists())


if __name__ == "__main__":
    unittest.main(verbosity=2)
