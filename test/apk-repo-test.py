#!/usr/bin/env python3
"""Host checks of staging/cleanup using real RSA keys and stub apk/abuild.

The companion container test is the actual apk cryptographic trust check.
"""
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
STAGE = ROOT / "scripts/apk-repo"
APK = '''#!/usr/bin/env python3
import io, os, pathlib, sys, tarfile
args=sys.argv[1:]
keys=pathlib.Path(args[args.index('--keys-dir')+1])
assert sorted(p.name for p in keys.iterdir()) == ['release.rsa.pub']
assert '--allow-untrusted' not in args
if 'verify' in args:
    data=pathlib.Path(args[-1]).read_text()
    sys.exit(0 if data.startswith('signed:') else 1)
assert 'index' in args and '--no-network' in args
entries=[]
rewrite=args[args.index('--rewrite-arch')+1] if '--rewrite-arch' in args else None
for arg in args[args.index('-o')+2:]:
    p=pathlib.Path(arg)
    _, arch, name, ver = p.read_text().split(':')
    if rewrite and os.environ.get('BAD_REWRITE') == '1':
        rewrite=None
    entries.append('P:'+name+'\\nV:'+ver+'\\nA:'+(rewrite or arch)+'\\n\\n')
if os.environ.get('BAD_RECORD') == '1':
    entries[0] = entries[0].replace('P:', 'P:extra\\nP:', 1)
body=''.join(entries).encode()
with tarfile.open(args[args.index('-o')+1], 'w:gz') as f:
    info=tarfile.TarInfo('APKINDEX'); info.size=len(body)
    f.addfile(info, io.BytesIO(body))
if os.environ.get('FAIL_INDEX') == '1' or rewrite and os.environ.get('FAIL_REWRITE') == '1':
    sys.exit(7)  # a nonempty index does not mean apk succeeded
'''
SIGN = '''#!/bin/sh
[ "$1" = -k ] && [ -f "$2" ] && [ "$3" = APKINDEX.tar.gz ] || exit 2
[ "${FAIL_SIGN:-0}" = 0 ] || exit 3
printf 'signed' >> "$3"
'''


class Stage(unittest.TestCase):
    def test_validate_and_commit(self):
        if shutil.which("openssl") is None:
            self.fail("openssl required for staging guard test")
        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp)
            bin_dir = d / "bin"
            bin_dir.mkdir()
            for name, body in (("apk", APK), ("abuild-sign", SIGN)):
                file = bin_dir / name
                file.write_text(body)
                file.chmod(0o755)
            key = d / "release.rsa"
            pub = d / "release.rsa.pub"
            subprocess.run(["openssl", "genrsa", "-out", str(key), "2048"], check=True,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            subprocess.run(["openssl", "rsa", "-in", str(key), "-pubout", "-out", str(pub)],
                           check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            good = d / "good-1.0-r0.apk"
            good.write_text("signed:noarch:good:1.0-r0")
            native = d / "native-1.1-r1.apk"
            native.write_text("signed:x86_64:native:1.1-r1")
            renamed = d / "renamed.apk"
            renamed.write_bytes(good.read_bytes())
            foreign = d / "foreign-1.0-r0.apk"
            foreign.write_text("foreign:noarch:foreign:1.0-r0")
            bad_arch = d / "wrong-arch-1.0-r0.apk"
            bad_arch.write_text("signed:aarch64:wrong-arch:1.0-r0")
            dest = d / "repo"
            env = dict(os.environ, PATH=f"{bin_dir}:{os.environ['PATH']}")

            def run(target, *packages, fail_sign=False, **fault):
                out = subprocess.run(["sh", str(STAGE), str(key), "x86_64", str(target),
                                      *(str(p) for p in packages)], text=True, capture_output=True,
                                     env=dict(env, FAIL_SIGN="1" if fail_sign else "0", **fault))
                self.assertEqual(list(d.glob(".apk-repo.*")), [])
                return out

            result = run(dest, good, native)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual({str(p.relative_to(dest)) for p in dest.rglob("*") if p.is_file()},
                             {"keys/release.rsa.pub", "x86_64/good-1.0-r0.apk", "x86_64/native-1.1-r1.apk", "x86_64/APKINDEX.tar.gz"})
            self.assertEqual((dest / "keys/release.rsa.pub").read_bytes(), pub.read_bytes())
            self.assertEqual((dest / "x86_64/good-1.0-r0.apk").read_bytes(), good.read_bytes())
            self.assertTrue((dest / "x86_64/APKINDEX.tar.gz").read_bytes().endswith(b"signed"))
            old = (dest / "x86_64/APKINDEX.tar.gz").read_bytes()
            self.assertEqual((dest / "x86_64/native-1.1-r1.apk").read_bytes(), native.read_bytes())
            with tarfile.open(dest / "x86_64/APKINDEX.tar.gz", "r:gz") as index:
                entries = index.extractfile("APKINDEX").read().decode()
                self.assertEqual(entries.count("A:x86_64\n"), 2)
                self.assertNotIn("A:noarch", entries)
            for name, target, packages, fail_sign, diagnostic in (
                ("wrong key", d / "foreign", (foreign,), False, "not signed by repository key"),
                ("wrong architecture", d / "arch", (bad_arch,), False, "wrong package architecture"),
                ("duplicate", d / "duplicate", (good, good), False, "duplicate package filename"),
                ("renamed", d / "renamed", (renamed,), False, "filename does not match"),
                ("duplicate identity", d / "duplicate-identity", (good, renamed), False, "filename does not match"),
                ("no overwrite", dest, (good,), False, "destination already exists"),
                ("signing error", d / "sign-error", (good,), True, "cannot sign repository index"),
            ):
                with self.subTest(name=name):
                    result = run(target, *packages, fail_sign=fail_sign)
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn(diagnostic, result.stderr)
                    if target != dest:
                        self.assertFalse(target.exists())
            for fault, diagnostic in (
                ("BAD_RECORD", "filename does not match"),
                ("BAD_REWRITE", "rewritten index does not match"),
                ("FAIL_INDEX", "cannot build repository index"),
                ("FAIL_REWRITE", "cannot rewrite index architecture"),
            ):
                with self.subTest(fault=fault):
                    target = d / fault
                    result = run(target, good, **{fault: "1"})
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn(diagnostic, result.stderr)
                    self.assertFalse(target.exists())
            self.assertEqual((dest / "x86_64/APKINDEX.tar.gz").read_bytes(), old)
            # A different valid RSA public key is rejected before the apk stub.
            other = d / "other.rsa"
            subprocess.run(["openssl", "genrsa", "-out", str(other), "2048"], check=True,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            subprocess.run(["openssl", "rsa", "-in", str(other), "-pubout", "-out", str(pub)],
                           check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            result = run(d / "mismatch", good)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("key pair does not match", result.stderr)
            self.assertFalse((d / "mismatch").exists())


if __name__ == "__main__":
    unittest.main()
