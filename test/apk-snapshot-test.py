#!/usr/bin/env python3
"""Host regressions: real tar/gzip and lock parsing, stand-in apk/abuild.

test/apk-snapshot.sh separately exercises actual package signatures, apk's
checksum identity and offline installs. These stand-ins are not crypto proof.
"""
import gzip
import hashlib
import io
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile
import unittest
import zlib

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts/apk-snapshot"

TOOLS = r'''
import gzip, hashlib, io, pathlib, sys, tarfile, zlib
args=sys.argv[1:]
def parts(path):
    rest=path.read_bytes()
    out=[]
    while rest:
        d=zlib.decompressobj(31)
        plain=d.decompress(rest)
        assert d.eof
        out.append((rest[:len(rest)-len(d.unused_data)], plain))
        rest=d.unused_data
    return out
def tar_member(name, content):
    out=io.BytesIO()
    with tarfile.open(fileobj=out, mode='w') as archive:
        info=tarfile.TarInfo(name); info.size=len(content)
        archive.addfile(info, io.BytesIO(content))
    return gzip.compress(out.getvalue(), mtime=0)
def identity(path, keys):
    sig, control, data=parts(path)
    with tarfile.open(fileobj=io.BytesIO(sig[1])) as a:
        sign=a.next()
        assert sign.name.startswith('.SIGN.RSA.')
        assert (keys/sign.name.removeprefix('.SIGN.RSA.')).is_file()
        assert a.extractfile(sign).read()==hashlib.sha256(control[0]).digest()
    with tarfile.open(fileobj=io.BytesIO(control[1])) as a:
        meta=a.extractfile('.PKGINFO').read().decode().split(':')
    assert hashlib.sha256(data[0]).hexdigest()==meta[3]
    return meta[:3], hashlib.sha256(control[0]).hexdigest()
if pathlib.Path(sys.argv[0]).name=='abuild-sign':
    key=pathlib.Path(args[1]); f=pathlib.Path(args[2])
    raw=f.read_bytes()
    signature=tar_member('.SIGN.RSA.'+key.name+'.pub',hashlib.sha256(raw).digest())
    signature=gzip.compress(gzip.decompress(signature)[:1024],mtime=0)
    f.write_bytes(signature+raw)
else:
    keys=pathlib.Path(args[args.index('--keys-dir')+1])
    assert '--allow-untrusted' not in args
    if 'verify' in args:
        identity(pathlib.Path(args[-1]),keys)
    else:
        o=args.index('-o')
        rewrite=args[args.index('--rewrite-arch')+1] if '--rewrite-arch' in args else None
        out=[]
        for path in args[o+2:]:
            (p,v,a), c=identity(pathlib.Path(path),keys)
            out.append(f'P:{p}\nV:{v}\nA:{rewrite or a}\nC:{c}\n\n')
        pathlib.Path(args[o+1]).write_bytes(tar_member('APKINDEX',''.join(out).encode()))
'''


def member(name, content):
    out = io.BytesIO()
    with tarfile.open(fileobj=out, mode="w") as archive:
        info = tarfile.TarInfo(name)
        info.size = len(content)
        archive.addfile(info, io.BytesIO(content))
    return gzip.compress(out.getvalue(), mtime=0)


class Snapshot(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.d = Path(self.temp.name)
        self.mirror = self.d / "mirror"
        self.repo = self.d / "repo"
        self.keys = self.d / "trusted"
        self.bin = self.d / "bin"
        for path in (self.mirror, self.repo, self.keys, self.bin):
            path.mkdir()
        (self.keys / "vendor.rsa.pub").write_text("trusted fixture")
        self.key = self.d / "project.rsa"
        subprocess.run(["openssl", "genrsa", "-out", str(self.key), "2048"], check=True,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        subprocess.run(["openssl", "rsa", "-in", str(self.key), "-pubout", "-out", str(self.key)+".pub"],
                       check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        for name in ("apk", "abuild-sign"):
            path = self.bin / name
            path.write_text("#!/usr/bin/env python3\n" + TOOLS)
            path.chmod(0o755)
        self.env = dict(os.environ, PATH=f"{self.bin}:{os.environ['PATH']}")
        self.lock = self.d / "world.lock"
        self.a, self.b = self.package("a", "1-r0"), self.package("b", "2-r0")
        self.write_lock([self.a, self.b])

    def package(self, name, version, arch="noarch", signer="vendor"):
        data = member("payload", f"{name}-{version}".encode())
        control = member(".PKGINFO", f"{name}:{version}:{arch}:{hashlib.sha256(data).hexdigest()}".encode())
        sig = member(f".SIGN.RSA.{signer}.rsa.pub", hashlib.sha256(control).digest())
        p = self.mirror / f"{name}-{version}.apk"
        p.write_bytes(sig+control+data)
        return p, f"{name}={version} {hashlib.sha256(control).hexdigest()}"

    def write_lock(self, packages):
        self.lock.write_text("# world: a b\n" + "\n".join(sorted(line for _, line in packages)) + "\n")

    def snapshot(self, date="2026-12-25", *, success=True, arch="x86_64"):
        p = subprocess.run([str(SCRIPT), str(self.key), str(self.keys), str(self.mirror), str(self.lock),
                            str(self.repo), arch, date], env=self.env, stdout=subprocess.PIPE,
                           stderr=subprocess.PIPE, text=True)
        self.assertEqual(p.returncode == 0, success, p.stdout + p.stderr)
        self.assertEqual(list((self.repo / "snapshots").glob(".snapshot-*")), [])
        return self.repo / "snapshots" / date

    def test_exact_snapshot_retained_after_mirror_moves(self):
        original = self.a[0].read_bytes()
        old = self.snapshot()
        package = old / "x86_64" / self.a[0].name
        self.assertNotEqual(package.read_bytes(), original)
        self.assertEqual(self.a[0].read_bytes(), original)
        self.assertEqual(sorted(p.name for p in (old / "x86_64").iterdir()),
                         ["APKINDEX.tar.gz", self.a[0].name, self.b[0].name])
        old_bytes = package.read_bytes()
        self.a[0].unlink()
        self.assertFalse(self.snapshot("2026-12-26", success=False).exists())
        self.a = self.package("a", "2-r0")
        self.write_lock([self.a, self.b])
        self.assertTrue(self.snapshot("2026-12-26").is_dir())
        self.assertEqual(package.read_bytes(), old_bytes)
        self.snapshot(success=False)
        self.assertEqual(package.read_bytes(), old_bytes)

    def test_wrong_checksum_no_output(self):
        self.lock.write_text(self.lock.read_text().replace(self.a[1].split()[1], "Q1wrong="))
        self.assertFalse(self.snapshot(success=False).exists())

    def test_untrusted_and_modified_inputs(self):
        self.a = self.package("a", "1-r0", signer="untrusted")
        self.write_lock([self.a, self.b])
        self.assertFalse(self.snapshot(success=False).exists())
        self.a = self.package("a", "1-r0")
        self.a[0].write_bytes(self.a[0].read_bytes()[:-3])
        self.write_lock([self.a, self.b])
        self.assertFalse(self.snapshot(success=False).exists())

    def test_wrong_architecture(self):
        self.a = self.package("a", "1-r0", arch="aarch64")
        self.write_lock([self.a, self.b])
        self.assertFalse(self.snapshot(success=False).exists())

    def test_path_and_lock_guards(self):
        for text in ("# world: a b\n", "# world: b a\n"+self.a[1]+"\n",
                     "# world: a\n../bad=1 Q1foo\n",
                     "# world: a\n"+self.a[1]+"\n"+self.a[1]+"\n", self.a[1]):
            self.lock.write_text(text)
            self.assertFalse(self.snapshot(success=False).exists())
        self.write_lock([self.a, self.b])
        copy = self.d / "copy.apk"
        self.a[0].rename(copy)
        self.a[0].symlink_to(copy)
        self.assertFalse(self.snapshot(success=False).exists())
        self.snapshot("../unsafe", success=False)


if __name__ == "__main__":
    unittest.main()
