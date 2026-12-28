#!/bin/sh
# T09.14: real APK v2 signing, lock checksum and offline rebuild, disposable keys only.
set -eu
set -o pipefail
apk add --no-cache abuild openssl tar python3 >/dev/null
cd /work
umask 077
die() { echo "FAIL - $*" >&2; exit 1; }
ok() { echo "ok   - $*"; }
[ "$ARCH" = "$(apk --print-arch)" ] || die 'wrong architecture'
mkdir vendor project trusted mirror repository
for k in vendor project; do
    mkdir "$k-home"
    HOME="/work/$k-home" abuild-keygen -n >/dev/null
    src=$(find "$k-home" -type f -name '*.rsa')
    [ -f "$src" ] && [ -f "$src.pub" ] || die 'test key generation failed'
    mv "$src" "$k/$k.rsa"
    mv "$src.pub" "$k/$k.rsa.pub"
done
cp vendor/vendor.rsa.pub trusted/
package() {
    name=$1 version=$2 payload=$3
    rm -rf control data
    mkdir -p control "data/usr/share/$ID"
    printf '%s\n' "$payload" > "data/usr/share/$ID/$name"
    tar --format=pax --mtime=@1766620800 --owner=0 --group=0 --numeric-owner -C data -cf - usr |
        { rc=0; abuild-tar --hash || rc=$?; [ "$rc" -le 1 ]; } | gzip -n > data.tar.gz
    datahash=$(sha256sum data.tar.gz | cut -d' ' -f1)
    size=$(wc -c < "data/usr/share/$ID/$name" | tr -d ' ')
    cat > control/.PKGINFO <<PKG
pkgname = $name
pkgver = $version
pkgdesc = Disposable snapshot fixture
url = https://example.org
builddate = 1766620800
size = $size
arch = noarch
origin = $name
license = MIT
datahash = $datahash
PKG
    (cd control && tar --format=ustar --mtime=@1766620800 --owner=0 --group=0 --numeric-owner -cf - .PKGINFO) | abuild-tar --cut | gzip -n > control.tar.gz
    abuild-sign -k /work/vendor/vendor.rsa control.tar.gz >/dev/null
    cat control.tar.gz data.tar.gz > "mirror/$name-$version.apk"
}
one=$ID-snapshot-a two=$ID-snapshot-b
package "$one" 1.0-r0 old
package "$two" 2.0-r0 dependency
lock() {
    apk --no-network --keys-dir /work/trusted index -o mirror-index.tar.gz mirror/*.apk >/dev/null
    {
        printf '# world: %s %s\n' "$one" "$two"
        tar -xOzf mirror-index.tar.gz APKINDEX |
            awk '/^P:/{p=substr($0,3)} /^V:/{v=substr($0,3)} /^C:/{c=substr($0,3)} /^$/{if(p&&v&&c)print p "=" v " " c;p=v=c=""} END{if(p&&v&&c)print p "=" v " " c}' | LC_ALL=C sort
    } > "$1"
    [ "$(wc -l < "$1")" -eq 3 ] || die 'lock fixture incomplete'
}
lock old.lock
snapshot() { /scripts/apk-snapshot project/project.rsa trusted mirror "$1" repository "$ARCH" "$2"; }
sha256sum mirror/*.apk > original.sha
snapshot old.lock 2026-12-25
sha256sum -c original.sha >/dev/null || die 'changed source package bytes'
old=/work/repository/snapshots/2026-12-25
[ "$(find "$old" -type f | wc -l)" -eq 4 ] || die 'unexpected snapshot content'
! cmp -s "$old/$ARCH/$one-1.0-r0.apk" "mirror/$one-1.0-r0.apk" || die 'package not re-signed'
ok 'trusted vendor package re-signed, source unchanged, exact lock'
# A forged checksum for a real, signed version is refused.
sed '2s/ .*/ Q1bad=/' old.lock > bad.lock
if snapshot bad.lock 2026-12-26; then die 'accepted wrong lock checksum'; fi
[ ! -e repository/snapshots/2026-12-26 ] || die 'partial failed snapshot'
if snapshot old.lock 2026-12-25; then die 'replaced immutable date'; fi
ok 'wrong checksum and existing date refused'
# Simulate a rolling Alpine mirror: old file is no longer present.
rm "mirror/$one-1.0-r0.apk"
package "$one" 1.1-r0 new
lock new.lock
if snapshot old.lock 2026-12-26; then die 'substituted a newer version'; fi
snapshot new.lock 2026-12-26
new=/work/repository/snapshots/2026-12-26
client() {
    dest=/work/client-$1 store=$2 ver=$3 content=$4
    mkdir -p "$dest/etc/apk/keys"
    cp project/project.rsa.pub "$dest/etc/apk/keys/"
    apk --root "$dest" --initdb --arch "$ARCH" --repositories-file /dev/null \
        --keys-dir "$dest/etc/apk/keys" --repository "$store" --no-network --no-cache add --no-scripts "$one=$ver" "$two=2.0-r0" >/dev/null ||
        die "offline pinned install at $store failed"
    [ "$(cat "$dest/usr/share/$ID/$one")" = "$content" ] &&
        [ "$(cat "$dest/usr/share/$ID/$two")" = dependency ] || die 'wrong package payload'
    db=$dest/lib/apk/db/installed
    [ -f "$db" ] || db=$dest/usr/lib/apk/db/installed
    [ -f "$db" ] || die 'installed db missing'
    awk '/^P:/{p=substr($0,3)} /^V:/{v=substr($0,3)} /^C:/{c=substr($0,3)} /^$/{if(p&&v&&c)print p "=" v " " c;p=v=c=""} END{if(p&&v&&c)print p "=" v " " c}' "$db" |
        LC_ALL=C sort > installed.lock
    tail -n +2 "$1.lock" > expected.lock
    cmp -s installed.lock expected.lock || die 'installed identity differs from original lock'
}
client old "$old" 1.0-r0 old
client new "$new" 1.1-r0 new
ok 'both dates retained; old and new exact checksum locks install offline with only the project pin'
ok 'snapshot drill complete'
