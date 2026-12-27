#!/usr/bin/env python3
"""Host checks of staging/cleanup using real RSA keys and stub apk/abuild.

The companion container test is the actual apk cryptographic trust check.
"""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
STAGE = ROOT / "scripts/apk-repo"
APK = '''#!/usr/bin/env python3
import io, pathlib, sys, tarfile
args=sys.argv[1:]
keys=pathlib.Path(args[args.index('--keys-dir')+1])
assert sorted(p.name for p in keys.iterdir()) == ['release.rsa.pub']
assert '--allow-untrusted' not in args
if 'verify' in args:
    data=pathlib.Path(args[-1]).read_text()
    sys.exit(0 if data.startswith('signed:') else 1)
assert 'index' in args and '--no-network' in args
entries=[]
for arg in args[args.index('-o')+2:]:
    p=pathlib.Path(arg)
    entries.append('P:'+p.stem+'\\nA:'+p.read_text().split(':')[1]+'\\n\\n')
body=''.join(entries).encode()
with tarfile.open(args[args.index('-o')+1], 'w:gz') as f:
    info=tarfile.TarInfo('APKINDEX'); info.size=len(body)
    f.addfile(info, io.BytesIO(body))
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
            good = d / "good.apk"
            good.write_text("signed:noarch")
            foreign = d / "foreign.apk"
            foreign.write_text("foreign:noarch")
            bad_arch = d / "wrong-arch.apk"
            bad_arch.write_text("signed:aarch64")
            dest = d / "repo"
            env = dict(os.environ, PATH=f"{bin_dir}:{os.environ['PATH']}")

            def run(target, *packages, fail_sign=False):
                out = subprocess.run(["sh", str(STAGE), str(key), "x86_64", str(target),
                                      *(str(p) for p in packages)], text=True, capture_output=True,
                                     env=dict(env, FAIL_SIGN="1" if fail_sign else "0"))
                self.assertEqual(list(d.glob(".apk-repo.*")), [])
                return out

            result = run(dest, good)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual({str(p.relative_to(dest)) for p in dest.rglob("*") if p.is_file()},
                             {"keys/release.rsa.pub", "x86_64/good.apk", "x86_64/APKINDEX.tar.gz"})
            self.assertEqual((dest / "keys/release.rsa.pub").read_bytes(), pub.read_bytes())
            self.assertEqual((dest / "x86_64/good.apk").read_bytes(), good.read_bytes())
            self.assertTrue((dest / "x86_64/APKINDEX.tar.gz").read_bytes().endswith(b"signed"))
            old = (dest / "x86_64/APKINDEX.tar.gz").read_bytes()
            for name, target, packages, fail_sign, diagnostic in (
                ("wrong key", d / "foreign", (foreign,), False, "not signed by repository key"),
                ("wrong architecture", d / "arch", (bad_arch,), False, "wrong package architecture"),
                ("duplicate", d / "duplicate", (good, good), False, "duplicate package filename"),
                ("no overwrite", dest, (good,), False, "destination already exists"),
                ("signing error", d / "sign-error", (good,), True, "cannot sign repository index"),
            ):
                with self.subTest(name=name):
                    result = run(target, *packages, fail_sign=fail_sign)
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn(diagnostic, result.stderr)
                    if target != dest:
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
