#!/bin/sh
# Test only: no production keys, host apk state or credentials.
set -eu
set -o pipefail
apk add --no-cache abuild openssl tar python3 >/dev/null
cd /work
umask 077
die() { echo "FAIL - $*" >&2; exit 1; }
ok() { echo "ok   - $*"; }
[ "$ARCH" = "$(apk --print-arch)" ] || die 'test architecture mismatch'
mkdir release-home foreign-home signing unrelated
for k in release foreign; do
    HOME="/work/$k-home" abuild-keygen -n >/dev/null
    src=$(find "$k-home" -type f -name '*.rsa')
    [ -f "$src" ] && [ -f "$src.pub" ] || die 'test key generation failed'
    if [ "$k" = release ]; then dir=signing; else dir=unrelated; fi
    mv "$src" "$dir/$k.rsa"
    mv "$src.pub" "$dir/$k.rsa.pub"
done
! cmp -s signing/release.rsa.pub unrelated/foreign.rsa.pub || die 'test keys must differ'
# An actual v2 package with a payload, produced like build.sh's stub and
# signed by abuild-sign at build time (control stream, then data stream).
pkg=$ID-repo-proof
version=1.0.0-r0
mkdir -p control "data/usr/share/$ID" signed wrong unsigned
printf 'signed repository payload\n' > "data/usr/share/$ID/repo-proof"
# apk 3 also requires the data archive's per-file checksum metadata.
# abuild-tar --hash can return 1 after successfully writing the hashed tar
# stream. Accept that status only here; real apk verify/install below must
# still accept the exact stream, including its payload.
tar --format=pax --mtime=@1766620800 --owner=0 --group=0 --numeric-owner -C data -cf - usr |
    { rc=0; abuild-tar --hash || rc=$?; [ "$rc" -le 1 ]; } | gzip -n > data.tar.gz
datahash=$(sha256sum data.tar.gz | cut -d' ' -f1)
size=$(wc -c < "data/usr/share/$ID/repo-proof" | tr -d ' ')
cat > control/.PKGINFO <<PKG
pkgname = $pkg
pkgver = $version
pkgdesc = Disposable signed repository fixture
url = https://example.org
builddate = 1766620800
size = $size
arch = noarch
origin = $pkg
license = MIT
datahash = $datahash
PKG
(cd control && tar --format=ustar --mtime=@1766620800 --owner=0 --group=0 --numeric-owner -cf - .PKGINFO) | abuild-tar --cut | gzip -n > control.tar.gz
file=$pkg-$version.apk
cat control.tar.gz data.tar.gz > "unsigned/$file"
for k in release foreign; do
    cp control.tar.gz "$k.control.tar.gz"
    if [ "$k" = release ]; then key=/work/signing/release.rsa; dir=signed; else key=/work/unrelated/foreign.rsa; dir=wrong; fi
    abuild-sign -k "$key" "$k.control.tar.gz" >/dev/null
    cat "$k.control.tar.gz" data.tar.gz > "$dir/$file"
done
hash=$(sha256sum "signed/$file")
sh /apk-repo signing/release.rsa "$ARCH" repo "signed/$file"
[ "$hash" = "$(sha256sum "signed/$file")" ] || die 'staging modified the input'
[ "$(find repo -type f | wc -l)" -eq 3 ] || die 'unexpected repository output files'
[ -f "repo/$ARCH/APKINDEX.tar.gz" ] && [ -f "repo/$ARCH/$file" ] && [ -f repo/keys/release.rsa.pub ] || die 'incomplete staging tree'
cmp -s signing/release.rsa.pub repo/keys/release.rsa.pub || die 'wrong public pin'
# Every apk carries the project signature, not just the index. Refuse both
# unsigned and differently-signed input, with no partially staged destination.
for dir in wrong unsigned; do
    if sh /apk-repo signing/release.rsa "$ARCH" "bad-$dir" "$dir/$file" > refuse.out 2>&1; then die "accepted $dir package"; fi
    grep -q 'not signed by repository key' refuse.out || die "wrong refusal for $dir package"
    [ ! -e "bad-$dir" ] || die 'partial repository after refusal'
done
ok 'foreign and unsigned packages refused before publication'
# A signed package stored under a different basename is still unusable:
# apk downloads P-V.apk. Refuse it instead of signing a broken index.
cp "signed/$file" signed/renamed.apk
for inputs in renamed duplicate; do
    set -- signed/renamed.apk
    [ "$inputs" != duplicate ] || set -- "signed/$file" "$@"
    if sh /apk-repo signing/release.rsa "$ARCH" "bad-$inputs" "$@" > refuse.out 2>&1; then die "accepted $inputs package"; fi
    grep -Eq 'filename does not match|incomplete index|cannot build repository index' refuse.out || die "wrong refusal for $inputs package"
    [ ! -e "bad-$inputs" ] || die 'partial repository after filename refusal'
done
ok 'renamed and duplicate package identities refused before publication'
if sh /apk-repo signing/release.rsa "$ARCH" repo "signed/$file" > refuse.out 2>&1; then die 'replaced existing destination'; fi
grep -q 'destination already exists' refuse.out || die 'missing no-overwrite diagnostic'
ok 'existing repository untouched'
# No system keys, network access, vendor repository, or package cache in any
# client. The client receives only the explicitly pinned public key.
client() {
    root=/work/client-$1; pin=$2; store=$3; expect=$4
    mkdir -p "$root/etc/apk/keys"
    : > "$root/etc/apk/repositories"
    cp "$pin" "$root/etc/apk/keys/"
    rc=0
    apk --root "$root" --initdb --arch "$ARCH" --repositories-file /dev/null \
        --keys-dir "$root/etc/apk/keys" --repository "$store" --no-network --no-cache add --no-scripts "$pkg" > apk.out 2>&1 || rc=$?
    if [ "$expect" = yes ]; then
        [ "$rc" -eq 0 ] || { cat apk.out >&2; die "$1: expected install"; }
        apk --root "$root" --no-network --repositories-file /dev/null info -e "$pkg" >/dev/null || die 'package not recorded'
        [ "$(cat "$root/usr/share/$ID/repo-proof")" = 'signed repository payload' ] || die 'payload not installed'
    else
        [ "$rc" -ne 0 ] || die "$1: expected nonzero status"
        # An absent package or a network failure is not proof of trust refusal.
        grep -Eiq 'untrusted|signature|not trusted' apk.out || { cat apk.out >&2; die "$1: no signature diagnostic"; }
        if apk --root "$root" --no-network --repositories-file /dev/null info -e "$pkg" >/dev/null 2>&1; then die "$1: rejected package installed"; fi
        [ ! -e "$root/usr/share/$ID/repo-proof" ] || die "$1: rejected payload installed"
    fi
    ok "$1: install=$expect (exit $rc)"
}
client pinned /work/repo/keys/release.rsa.pub /work/repo yes
client unrelated /work/unrelated/foreign.rsa.pub /work/repo no
# One byte in the signed index gzip member (its timestamp, not its data or
# framing) makes the signed bytes differ, but leaves exactly the same intact
# decompressed tar. A second negative control changes the actual signed index
# contents while keeping valid gzip/tar framing and the original signature.
cp -r repo tampered
cp -r repo altered
python3 - "$ARCH" <<'PY'
import gzip
import io
from pathlib import Path
import subprocess
import sys
import tarfile
import zlib
arch = sys.argv[1]
path = Path('repo') / arch / 'APKINDEX.tar.gz'
original = path.read_bytes()
part = zlib.decompressobj(31)
assert part.decompress(original) and part.eof and part.unused_data
signature, rest = original[:-len(part.unused_data)], part.unused_data
# abuild-sign signs the raw compressed index bytes. Change one byte of the
# mtime in that member's gzip header; reject unexpected header CRCs. The
# decoded tar must still be identical, so malformed archives cannot pass as
# evidence of a signature refusal.
assert rest[:3] == b"\x1f\x8b\x08" and not rest[3] & 2
where = len(signature) + 4
mutated = original[:where] + bytes([original[where] ^ 1]) + original[where + 1:]
assert len(mutated) == len(original) and sum(a != b for a, b in zip(original, mutated)) == 1
assert gzip.decompress(mutated) == gzip.decompress(original)
# Independently verify the signature member really binds the original
# compressed index. This proves that the planted one-byte change is not
# merely a broken gzip or the wrong package name.
with tarfile.open(fileobj=io.BytesIO(gzip.decompress(signature)), mode="r:") as signed:
    member = signed.next()
    assert member is not None and member.isfile()
    name = member.name.removeprefix("./")
    if name.startswith(".SIGN.RSA256."):
        digest = "-sha256"
    else:
        assert name.startswith(".SIGN.RSA.")
        digest = "-sha1"
    sig = signed.extractfile(member).read()
Path("index.signature").write_bytes(sig)
check = ["openssl", "dgst", digest, "-verify", "repo/keys/release.rsa.pub",
         "-signature", "index.signature"]
assert subprocess.run(check, input=rest, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0
assert subprocess.run(check, input=mutated[len(signature):], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode != 0
(Path('tampered') / arch / path.name).write_bytes(mutated)
# Change the description of the existing package without altering length or
# field syntax; rebuild only the index gzip member (signature is unchanged).
body = gzip.decompress(rest)
old = b"T:Disposable signed repository fixture"
new = b"T:disposable signed repository fixture"
assert old in body
# Tar header and member length unchanged, so the tar checksum is unaffected.
(Path('altered') / arch / path.name).write_bytes(signature + gzip.compress(body.replace(old, new, 1), mtime=0))
PY
client tampered /work/repo/keys/release.rsa.pub /work/tampered no
client altered /work/repo/keys/release.rsa.pub /work/altered no
ok 'signed repository trust drill complete'
