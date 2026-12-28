#!/usr/bin/env python3
"""Host fixtures for T09.9 comparison and reference manifest validation.

The signature check is a stand-in here; test/release.sh exercises real
minisign with a throw-away key. These files are not ISO images.
"""
import contextlib
import hashlib
import io
from pathlib import Path
import runpy
import tempfile
import unittest

release = runpy.run_path(str(Path(__file__).resolve().parents[1] / "scripts/release"))
Refused = release["Refused"]
compare = release["compare_isos"]
manifest = release["verified_manifest"]

class RebuildTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.out = self.root / "out"
        self.ref = self.root / "reference"
        self.ref.mkdir()
        self.recipe = {
            "PRODUCT_ID": "fixture",
            "PRODUCT_VERSION": "1.2.3",
            "CHANNEL": "stable",
            "VARIANTS": ["core-vm", "core-hw", "desktop"],
            "VARIANT": "core-vm",
        }
        self.commit = "1" * 40
        self.comment = f"fixture 1.2.3 stable {self.commit}"
        self.sums = {}
        for variant in self.recipe["VARIANTS"]:
            path = self.output(variant)
            path.parent.mkdir(parents=True, exist_ok=True)
            data = variant.encode()
            path.write_bytes(data)
            self.reference(f"fixture-{variant}-1.2.3.iso", data)
            self.reference(f"fixture-{variant}-1.2.3.cdx.json", b"fixture sbom")
        self.reference("trust.json", b"fixture trust")
        self.reference("trust.json.minisig", b"fixture signature")
        self.write_manifest()

    def output(self, variant):
        return self.out / ("" if variant == "core-vm" else variant) / "fixture.iso"

    def reference(self, name, data):
        (self.ref / name).write_bytes(data)
        self.sums[name] = hashlib.sha256(data).hexdigest()

    def write_manifest(self):
        (self.ref / "SHA256SUMS").write_text(
            "".join(f"{digest}  {name}\n" for name, digest in sorted(self.sums.items())),
            encoding="ascii",
        )
        (self.ref / "SHA256SUMS.minisig").write_text("stand-in only", encoding="ascii")

    def checked(self, comment=None, sums=None):
        with contextlib.redirect_stdout(io.StringIO()) as out:
            compare(self.recipe, self.commit, self.comment if comment is None else comment,
                    self.sums if sums is None else sums, self.out)
        return out.getvalue()

    def test_all_variants_match(self):
        result = self.checked()
        self.assertEqual(3, result.count("ok   -"))
        for variant in self.recipe["VARIANTS"]:
            self.assertIn(f"{variant}: independently rebuilt ISO SHA-256", result)

    def test_mismatch_in_last_variant_fails(self):
        self.output("desktop").write_bytes(b"changed")
        with self.assertRaisesRegex(Refused, "desktop:.*SHA-256 mismatch"):
            self.checked()

    def test_missing_and_empty_outputs_fail(self):
        path = self.output("core-hw")
        path.unlink()
        with self.assertRaisesRegex(Refused, "core-hw: missing or empty"):
            self.checked()
        path.touch()
        with self.assertRaisesRegex(Refused, "core-hw: missing or empty"):
            self.checked()

    def test_wrong_signed_identity_fails(self):
        for comment in (
            self.comment.replace("fixture", "another"),
            self.comment.replace("1.2.3", "1.2.4"),
            self.comment.replace("stable", "beta"),
            self.comment.replace(self.commit, "2" * 40),
        ):
            with self.subTest(comment=comment), self.assertRaisesRegex(Refused, "not of this"):
                self.checked(comment=comment)

    def test_reference_must_name_all_and_only_release_files(self):
        incomplete = dict(self.sums)
        del incomplete["fixture-desktop-1.2.3.iso"]
        with self.assertRaisesRegex(Refused, "all variants"):
            self.checked(sums=incomplete)
        extra = dict(self.sums, extra="1" * 64)
        with self.assertRaisesRegex(Refused, "all variants"):
            self.checked(sums=extra)

    def tools(self, valid=True):
        comment = self.comment
        class StandIn:
            def signed(self, public, path):
                if not valid:
                    raise Refused("signature rejected")
                return comment
        return StandIn()

    def test_reference_bytes_and_signature_boundary(self):
        self.assertEqual((self.comment, self.sums), manifest(self.ref, self.tools()))
        with self.assertRaisesRegex(Refused, "signature rejected"):
            manifest(self.ref, self.tools(False))
        (self.ref / "fixture-desktop-1.2.3.iso").write_bytes(b"changed")
        with self.assertRaisesRegex(Refused, "not the file SHA256SUMS names"):
            manifest(self.ref, self.tools())

    def test_duplicate_reference_entries_rejected(self):
        path = self.ref / "SHA256SUMS"
        text = path.read_text()
        path.write_text(text + text.splitlines()[0] + "\n")
        with self.assertRaisesRegex(Refused, "duplicate"):
            manifest(self.ref, self.tools())

    def test_non_plain_reference_file_rejected(self):
        path = self.ref / "fixture-desktop-1.2.3.iso"
        path.unlink()
        path.symlink_to(self.output("desktop"))
        with self.assertRaisesRegex(Refused, "not a plain file"):
            manifest(self.ref, self.tools())

    def test_malformed_reference_digest_rejected(self):
        path = self.ref / "SHA256SUMS"
        path.write_text("invalid digest  fixture-core-vm-1.2.3.iso\n")
        with self.assertRaisesRegex(Refused, "invalid SHA256SUMS entry"):
            manifest(self.ref, self.tools())

if __name__ == "__main__":
    unittest.main()
