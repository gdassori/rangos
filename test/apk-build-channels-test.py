#!/usr/bin/env python3
"""Recipe and static publication guard tests (no production key or apk)."""
from pathlib import Path
import json
import runpy
import shutil
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
build = runpy.run_path(str(ROOT / "scripts/apk-build-channels"))
site = runpy.run_path(str(ROOT / "scripts/apk-site-stage"))


class RecipeTest(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name) / "packaging"
        shutil.copytree(ROOT / "packaging", self.root)
        self.package = self.root / "stable/rangos-repository-info"
        self.payload = self.package / "payload/usr/share/rangos/repository-info/channel"
        self.manifest = self.package / "package.json"

    def test_inventory(self):
        inv = build["inventory"](self.root)
        self.assertEqual(set(inv), {"stable", "beta"})
        self.assertNotEqual(inv["stable"][0][0]["version"], inv["beta"][0][0]["version"])
        self.assertEqual(self.payload.read_text().strip(), "stable")

    def test_exec(self):
        self.payload.chmod(0o755)
        with self.assertRaises(ValueError):
            build["inventory"](self.root)

    def test_symlink(self):
        self.payload.unlink()
        self.payload.symlink_to("/dev/null")
        with self.assertRaises(ValueError):
            build["inventory"](self.root)

    def test_duplicate_metadata(self):
        self.manifest.write_text(self.manifest.read_text().strip()[:-1] + ', "name":"duplicate"}')
        with self.assertRaises(ValueError):
            build["inventory"](self.root)

    def test_wrong_path(self):
        bad = self.package / "payload/etc"
        bad.mkdir()
        (bad / "configuration").write_text("wrong")
        with self.assertRaises(ValueError):
            build["inventory"](self.root)

    def test_empty_channel(self):
        shutil.rmtree(self.root / "beta/rangos-repository-info")
        with self.assertRaises(ValueError):
            build["inventory"](self.root)

    def test_duplicate_payload(self):
        other = self.package.parent / "other"
        shutil.copytree(self.package, other)
        manifest = other / "package.json"
        data = json.loads(manifest.read_text())
        data["name"] = "other"
        manifest.write_text(json.dumps(data))
        with self.assertRaises(ValueError):
            build["inventory"](self.root)


class StageTest(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.public = self.root / "public"
        self.public.mkdir()
        self.pin = self.root / "proof.rsa.pub"
        self.pin.write_text("test public pin")
        (self.public / "keys").mkdir()
        shutil.copyfile(self.pin, self.public / "keys" / self.pin.name)
        self.digest = "a" * 64
        (self.public / "source.sha256").write_text(self.digest + "\n")
        for channel in ("stable", "beta"):
            d = self.public / channel / "x86_64"
            d.mkdir(parents=True)
            (d / "APKINDEX.tar.gz").write_bytes(b"test index")
            (d / (channel + "-1.0-r0.apk")).write_bytes(b"test apk")
        self.site = self.root / "site"
        self.site.mkdir()
        self.snapshot = self.site / "apk/snapshots/old"
        self.snapshot.mkdir(parents=True)
        (self.snapshot / "package.apk").write_bytes(b"immutable snapshot")
        (self.site / "index.html").write_text("report")

    def stage(self):
        site["stage"](self.public, self.site, "x86_64", self.pin, self.digest)

    def test_replacement_retains_snapshot_and_site(self):
        self.stage()
        old = self.site / "apk/beta/x86_64/old.apk"
        old.write_bytes(b"remove old channel package")
        self.stage()
        self.assertFalse(old.exists())
        self.assertEqual((self.snapshot / "package.apk").read_bytes(), b"immutable snapshot")
        self.assertEqual((self.site / "index.html").read_text(), "report")
        self.assertEqual((self.site / "apk/source.sha256").read_text(), self.digest + "\n")

    def test_reject_unexpected_private_file(self):
        (self.public / "keys/proof.rsa").write_text("not a real key")
        with self.assertRaises(ValueError):
            self.stage()
        self.assertFalse((self.site / "apk/stable").exists())

    def test_reject_wrong_pin(self):
        self.pin.write_text("wrong pin")
        with self.assertRaises(ValueError):
            self.stage()

    def test_reject_missing_channel_index(self):
        (self.public / "beta/x86_64/APKINDEX.tar.gz").unlink()
        with self.assertRaises(OSError):
            self.stage()
        self.assertFalse((self.site / "apk/stable").exists())

    def test_reject_symlink(self):
        f = self.public / "beta/x86_64/beta-1.0-r0.apk"
        f.unlink()
        f.symlink_to(self.pin)
        with self.assertRaises(ValueError):
            self.stage()

    def test_reject_digest_mismatch(self):
        self.digest = "b" * 64
        with self.assertRaises(ValueError):
            self.stage()

    def test_reject_existing_symlink(self):
        bad = self.site / "apk/stable"
        bad.symlink_to(self.snapshot, target_is_directory=True)
        with self.assertRaises(ValueError):
            self.stage()
        self.assertEqual((self.snapshot / "package.apk").read_bytes(), b"immutable snapshot")


if __name__ == "__main__":
    unittest.main(verbosity=2)
