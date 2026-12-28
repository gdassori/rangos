#!/usr/bin/env python3
"""Recipe and static publication guard tests (no production key or apk)."""
from pathlib import Path
import gzip
import io
import json
import os
import runpy
import shutil
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
from apk_identity import body_digest

build = runpy.run_path(str(ROOT / "scripts/apk-build-channels"))
site = runpy.run_path(str(ROOT / "scripts/apk-site-stage"))


class RecipeTest(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name) / "packaging"
        shutil.copytree(ROOT / "packaging", self.root)
        self.package = self.root / "stable/@PRODUCT_ID@-repository-info"
        self.payload = self.package / "payload/usr/share/@PRODUCT_ID@/repository-info/channel"
        self.manifest = self.package / "package.json"

    def test_inventory(self):
        inv = build["inventory"](self.root, "fixture")
        self.assertEqual(set(inv), {"stable", "beta"})
        self.assertEqual(inv["stable"][0][0]["name"], "fixture-repository-info")
        self.assertEqual(str(inv["stable"][0][1][0][1]), "usr/share/fixture/repository-info/channel")
        self.assertNotEqual(inv["stable"][0][0]["version"], inv["beta"][0][0]["version"])
        self.assertEqual(self.payload.read_text().strip(), "stable")

    def test_tar_filter_pipe_and_deterministic_pax(self):
        d = Path(self.temp.name)
        bin_dir = d / "bin"
        bin_dir.mkdir()
        tool = bin_dir / "abuild-tar"
        tool.write_text("#!/bin/sh\nif [ \"$1\" = --cut ]; then [ -p /dev/stdin ] || exit 3; fi\ncat\n")
        tool.chmod(0o755)
        inp = d / "archive"
        inp.mkdir()
        (inp / "file").write_bytes(b"fixture")
        with patch.dict(os.environ, {"PATH": str(bin_dir) + ":" + os.environ["PATH"]}):
            control = d / "control.tar.gz"
            build["stream_tar"](inp, ["file"], 1766620800, control, "cut")
            self.assertEqual(tarfile.open(control).extractfile("file").read(), b"fixture")
            package_data = d / "data.tar.gz"
            build["stream_tar"](inp, ["file"], 1766620800, package_data, "hash")
            with tarfile.open(package_data) as archive:
                m = archive.getmember("file")
                self.assertEqual(m.pax_headers.get("atime"), "0")
                self.assertEqual(m.pax_headers.get("ctime"), "0")
            before = package_data.read_bytes()
            (inp / "file").touch()
            build["stream_tar"](inp, ["file"], 1766620800, package_data, "hash")
            self.assertEqual(package_data.read_bytes(), before)

    def test_exec(self):
        self.payload.chmod(0o755)
        with self.assertRaises(ValueError):
            build["inventory"](self.root, "fixture")

    def test_symlink(self):
        self.payload.unlink()
        self.payload.symlink_to("/dev/null")
        with self.assertRaises(ValueError):
            build["inventory"](self.root, "fixture")

    def test_duplicate_metadata(self):
        self.manifest.write_text(self.manifest.read_text().strip()[:-1] + ', "name":"duplicate"}')
        with self.assertRaises(ValueError):
            build["inventory"](self.root, "fixture")

    def test_wrong_path(self):
        bad = self.package / "payload/etc"
        bad.mkdir()
        (bad / "configuration").write_text("wrong")
        with self.assertRaises(ValueError):
            build["inventory"](self.root, "fixture")

    def test_empty_channel(self):
        shutil.rmtree(self.root / "beta/@PRODUCT_ID@-repository-info")
        with self.assertRaises(ValueError):
            build["inventory"](self.root, "fixture")

    def test_duplicate_payload(self):
        other = self.package.parent / "other"
        shutil.copytree(self.package, other)
        manifest = other / "package.json"
        data = json.loads(manifest.read_text())
        data["name"] = "other"
        manifest.write_text(json.dumps(data))
        with self.assertRaises(ValueError):
            build["inventory"](self.root, "fixture")


def stream(name, data):
    archive = io.BytesIO()
    with tarfile.open(fileobj=archive, mode="w") as tar:
        entry = tarfile.TarInfo(name)
        entry.size = len(data)
        tar.addfile(entry, io.BytesIO(data))
    return gzip.compress(archive.getvalue(), mtime=0)


def package(path, body=b"payload", signature=b"test signature"):
    path.write_bytes(stream(".SIGN.RSA.proof.rsa.pub", signature) +
                     stream(".PKGINFO", b"name = proof") +
                     stream("usr/share/proof/file", body))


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
            package(d / (channel + "-1.0-r0.apk"))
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
        package(old, b"remove old channel package")
        self.stage()
        self.assertFalse(old.exists())
        self.assertEqual((self.snapshot / "package.apk").read_bytes(), b"immutable snapshot")
        self.assertEqual((self.site / "index.html").read_text(), "report")
        self.assertEqual((self.site / "apk/source.sha256").read_text(), self.digest + "\n")

    def test_version_change_refused_before_replacement(self):
        self.stage()
        old = self.site / "apk/stable/x86_64/stable-1.0-r0.apk"
        original = old.read_bytes()
        package(self.public / "stable/x86_64/stable-1.0-r0.apk", b"changed")
        with self.assertRaisesRegex(ValueError, "published version changed"):
            self.stage()
        self.assertEqual(old.read_bytes(), original)
        self.assertEqual((self.snapshot / "package.apk").read_bytes(), b"immutable snapshot")

    def test_signature_only_identity_and_reuse_guard(self):
        old = self.public / "stable/x86_64/stable-1.0-r0.apk"
        identity = body_digest(old)
        self.stage()
        package(old, signature=b"another signature")
        self.assertEqual(body_digest(old), identity)
        with self.assertRaisesRegex(ValueError, "published bytes not reused"):
            self.stage()
        # A reviewed key rotation may re-sign the same body, not change it.
        self.pin.write_text("next public pin")
        shutil.copyfile(self.pin, self.public / "keys" / self.pin.name)
        self.stage()
        self.assertEqual(body_digest(self.site / "apk/stable/x86_64/stable-1.0-r0.apk"), identity)

    def test_conflicting_cross_channel_identity_rejected(self):
        package(self.public / "beta/x86_64/stable-1.0-r0.apk", b"other body")
        with self.assertRaisesRegex(ValueError, "published version changed"):
            self.stage()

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
