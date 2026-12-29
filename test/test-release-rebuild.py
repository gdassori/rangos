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
from unittest import mock
from types import SimpleNamespace

release = runpy.run_path(str(Path(__file__).resolve().parents[1] / "scripts/release"))
Refused = release["Refused"]
compare = release["compare_isos"]
manifest = release["verified_manifest"]
sign = release["sign"]
rebuild_hashes = release["rebuild_hashes"]
read_proof = release["read_rebuild_proof"]

class ReleaseCmdlineTest(unittest.TestCase):
    def test_recipe_resolves_each_variant_not_the_environment(self):
        # Exercise the actual shell recipe reader with distinct overrides,
        # including a default variant with no override.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "recipe.conf").write_text(
                'PRODUCT_ID=fixture\nPRODUCT_VERSION=1.2.3\nCHANNEL=stable\n'
                'VARIANT=core-vm\nVARIANTS="core-vm core-hw desktop"\n'
                'ALPINE_BRANCH=v3.23\nALPINE_MIRROR=fixture\nARCH=x86_64\n'
                'LOCK_FILE=base.lock\nLOCK_FILE_core_hw=hardware.lock\n'
                'CMDLINE="console=tty0 quiet"\nCMDLINE_core_hw="$CMDLINE hardening"\n'
                'CMDLINE_desktop="$CMDLINE_core_hw desktop"\n'
            )
            with mock.patch.dict(release["recipe"].__globals__, {"ROOT": tmp}), \
                    mock.patch.dict("os.environ", {"CMDLINE": "not the recipe", "VARIANT": "desktop"}):
                result = release["recipe"]()
        self.assertEqual(result["locks"], {
            "core-vm": "base.lock", "core-hw": "hardware.lock", "desktop": "base.lock"})
        self.assertEqual(result["cmdlines"], {
            "core-vm": "console=tty0 quiet", "core-hw": "console=tty0 quiet hardening",
            "desktop": "console=tty0 quiet hardening desktop"})

    def test_iso_gate_requires_exact_variant_cmdline(self):
        r = release["recipe"]()
        check_iso = release["check_iso"]
        epoch, commit = "123", "1" * 40
        for variant in r["VARIANTS"]:
            expected = r["cmdlines"][variant]
            osrel = ("\n".join(f"{key}={value}" for key, value in {
                "BUILD_ID": commit, "BUILD_DATE": epoch, "ID": r["PRODUCT_ID"],
                "VARIANT_ID": variant, "VERSION_ID": r["PRODUCT_VERSION"],
                "CHANNEL": r["CHANNEL"],
            }.items()) + "\n").encode()
            def check(cmdlines):
                with mock.patch.dict(check_iso.__globals__, {
                        "booted": mock.Mock(return_value=b"fixture"),
                        "sections": lambda uki, section: {
                            b".cmdline": cmdlines, b".osrel": [osrel], b".initrd": [b"fixture"],
                        }[section],
                        "root_os_release": mock.Mock(return_value=osrel),
                }):
                    check_iso("fixture.iso", variant, r, epoch, commit, None)
            with self.subTest(variant=variant):
                check([expected.encode() + b"\0"])
                for wrong in ([], [expected.encode(), expected.encode()],
                              [(expected + " os.test=1").encode()]):
                    with self.assertRaisesRegex(Refused, "not a release image"):
                        check(wrong)
                if variant in ("core-hw", "desktop"):
                    self.assertNotEqual(expected, r["CMDLINE"])
                    with self.assertRaisesRegex(Refused, "not a release image"):
                        check([r["CMDLINE"].encode()])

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
        self.reference("usb.sh", b"fixture script")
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
        incomplete = dict(self.sums)
        del incomplete["usb.sh"]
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

    def proof_text(self):
        return self.comment + "\n" + "".join(
            f"{digest}  {name}\n" for name, digest in sorted(self.sums.items())
            if name.endswith(".iso")
        )

    def test_generated_proof_is_exact_and_cannot_overwrite(self):
        proof = self.root / "rebuild.proof"
        with mock.patch.dict(rebuild_hashes.__globals__, {
                "ROOT": str(self.root), "check": mock.Mock(return_value=self.commit)
        }), contextlib.redirect_stdout(io.StringIO()):
            rebuild_hashes(self.recipe, "v1.2.3", proof, None)
            self.assertEqual(self.proof_text(), proof.read_text())
            self.assertEqual({n: h for n, h in self.sums.items() if n.endswith(".iso")},
                             read_proof(self.recipe, self.commit, proof))
            with self.assertRaises(FileExistsError):
                rebuild_hashes(self.recipe, "v1.2.3", proof, None)

    def test_invalid_proof_metadata_and_entries(self):
        proof = self.root / "rebuild.proof"
        lines = self.proof_text().splitlines(keepends=True)
        for data, why in (
            ("".join(lines[1:]), "not of this"),
            (self.proof_text().replace(self.commit, "2" * 40), "not of this"),
            ("".join(lines[:-1]), "every ISO variant"),
            (self.proof_text() + lines[1], "duplicate"),
            (self.proof_text().replace("fixture-desktop", "fixture-extra"), "unexpected"),
            (self.proof_text().replace(lines[1][:64], "invalid"), "invalid"),
        ):
            with self.subTest(why=why), self.assertRaisesRegex(Refused, why):
                proof.write_text(data)
                read_proof(self.recipe, self.commit, proof)

    def test_missing_rebuilt_variant_prevents_proof(self):
        proof = self.root / "rebuild.proof"
        self.output("desktop").unlink()
        with mock.patch.dict(rebuild_hashes.__globals__, {
                "ROOT": str(self.root), "check": mock.Mock(return_value=self.commit)
        }), self.assertRaisesRegex(Refused, "desktop: missing or empty"):
            rebuild_hashes(self.recipe, "v1.2.3", proof, None)
        self.assertFalse(proof.exists())

    def test_signing_requires_proof_for_staged_copies(self):
        # Stand-ins for ISO/SBOM parsing, trust check and minisign. The real
        # staging, proof/manifest checks and cleanup execute in this fixture.
        for variant in self.recipe["VARIANTS"]:
            self.output(variant).with_suffix(".cdx.json").write_bytes(b"fixture sbom")
        script = self.root / "cli/data/usb.sh"
        script.parent.mkdir(parents=True)
        script.write_text("#!/bin/sh\nROOT_KEY=\n")
        (self.ref / "root.pub").write_text("comment\nfixture-root\n")
        key = self.root / "fixture.key"
        key.write_bytes(b"stand-in, not a real key")
        proof = self.root / "rebuild.proof"
        new = self.root / "signed"
        tools = mock.Mock()
        def fake_sign(mounts, *args):
            self.assertEqual("minisign", args[0])
            self.assertEqual("-S", args[1])
            sums = Path(mounts["/sums"]).read_text()
            for line in self.proof_text().splitlines()[1:]:
                self.assertIn(line, sums.splitlines())
            (Path(mounts["/new"]) / "sig").write_bytes(b"stand-in")
            return SimpleNamespace(returncode=0)
        tools.run.side_effect = fake_sign
        with mock.patch.dict(sign.__globals__, {
                "ROOT": str(self.root), "KEYS": str(self.ref),
                "check": mock.Mock(return_value=self.commit), "output": mock.Mock(return_value="123"),
                "check_iso": mock.Mock(), "check_sbom": mock.Mock(), "verify": mock.Mock(return_value="verified"),
        }), contextlib.redirect_stdout(io.StringIO()):
            for data, why in (
                (None, "proof is missing"),
                (self.proof_text().rsplit("\n", 2)[0] + "\n", "every ISO variant"),
                (self.proof_text().replace(self.commit, "2" * 40), "not of this"),
                (self.proof_text().replace(hashlib.sha256(b"desktop").hexdigest(), "0" * 64), "SHA-256 mismatch"),
            ):
                if data is not None:
                    proof.write_text(data)
                with self.subTest(why=why), self.assertRaisesRegex(Refused, why):
                    sign(self.recipe, "v1.2.3", str(key), str(new), str(proof), tools)
                tools.run.assert_not_called()
                self.assertFalse(new.exists())
                self.assertFalse(list(self.root.glob(".release.*")))
            proof.write_text(self.proof_text())
            sign(self.recipe, "v1.2.3", str(key), str(new), str(proof), tools)
            tools.run.assert_called_once()
            self.assertTrue((new / "SHA256SUMS.minisig").is_file())
            # T11.7: the script has the root key in it, and its sum is of the file with the key.
            data = (new / "usb.sh").read_bytes()
            self.assertEqual(b"#!/bin/sh\nROOT_KEY=fixture-root\n", data)
            self.assertIn(f"{hashlib.sha256(data).hexdigest()}  usb.sh", (new / "SHA256SUMS").read_text().splitlines())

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
