#!/bin/sh
# The repositories of test/update.sh (T11.17), made in a container: build.sh <arch> <new directory>.
# Two keys of this run alone, which stay in the container: "main" stands for Alpine's repository,
# "stable" for the branch of the project's own. A directory is one state of one of them; what is in
# it is below. The packages are made as in test/fixtures/apk-repo/drill.sh.
set -eu
set -o pipefail
arch=$1 out=$2
apk add -q --no-cache abuild openssl tar python3
umask 022
work=$(mktemp -d)
cd "$work"
mkdir "$out/keys"
for k in main stable; do
	openssl genrsa -out "$k.rsa" 2048 2>/dev/null
	openssl rsa -in "$k.rsa" -pubout -out "$k.rsa.pub" 2>/dev/null
	cp "$k.rsa.pub" "$out/keys/"
done

# pkg <repository> <key> <name> <version> <dependencies> <file=content>...; $script: of its upgrade;
# $gives: what it provides
script=''
gives=''
pkg() {
	repo=$1 key=$2 name=$3 version=$4 needs=$5
	shift 5
	rm -rf c d
	mkdir -p c d "apks/$repo"
	for f in "$@"; do
		mkdir -p "d/$(dirname "${f%%=*}")"
		echo "${f#*=}" > "d/${f%%=*}"
	done
	# 1 of abuild-tar --hash is no error here, as in drill.sh.
	(cd d && tar --format=pax --owner=0 --group=0 --numeric-owner -cf - -- *) | { rc=0; abuild-tar --hash || rc=$?; [ "$rc" -le 1 ]; } | gzip -n > data.tar.gz
	cat > c/.PKGINFO <<PKG
pkgname = $name
pkgver = $version-r0
pkgdesc = Test of an update
url = https://example.org
builddate = 1766620800
size = 100
arch = noarch
origin = $name
license = MIT
$(for d in $needs; do echo "depend = $d"; done)
${gives:+provides = $gives}
datahash = $(sha256sum data.tar.gz | cut -d' ' -f1)
PKG
	sed -i '/^$/d' c/.PKGINFO
	set -- .PKGINFO
	if [ -n "$script" ]; then
		printf '#!/bin/sh\n%s\n' "$script" > c/.post-upgrade
		chmod 755 c/.post-upgrade
		set -- .PKGINFO .post-upgrade
	fi
	(cd c && tar --format=ustar --owner=0 --group=0 --numeric-owner -cf - "$@") | abuild-tar --cut | gzip -n > control.tar.gz
	abuild-sign -q -k "$work/$key.rsa" control.tar.gz > /dev/null
	cat control.tar.gz data.tar.gz > "apks/$repo/$name-$version-r0.apk"
}
repo() { sh /apk-repo "$work/$2.rsa" "$arch" "$out/$1" "apks/$1"/*.apk > /dev/null; }

pkg main1 main t-base 1.0 "" usr/share/t/base=1
pkg stable1 stable t-tool 1.0 t-old usr/share/t/tool=1 etc/t-tool.conf=1
pkg stable1 stable t-old 1.0 "" usr/share/t/old=1
# An upgrade, a package that comes and one that goes; and the boot image is made again.
# t-tool needs what two packages provide, of which one is installed.
script=/usr/libexec/os/boot-image gives=t-virtual
pkg main2 main t-base 1.1 "" usr/share/t/base=2
script=''
pkg main2 main t-other 1.0 "" usr/share/t/other=1
gives=''
pkg stable2 stable t-tool 1.1 "t-new t-virtual" usr/share/t/tool=2 etc/t-tool.conf=2
pkg stable2 stable t-new 1.0 "" usr/share/t/new=1
# apk cannot write t-new as long as a directory is in the place of its file; and an upgrade besides.
pkg stable3 stable t-tool 1.2 t-new usr/share/t/tool=3 etc/t-tool.conf=3
pkg stable3 stable t-new 1.1 "" usr/share/t/wall=1 etc/t-new.conf=1
pkg main6 main t-base 1.2 "" usr/share/t/base=6
# Time enough to stop it.
pkg stable4 stable t-tool 1.3 t-new usr/share/t/tool=4 etc/t-tool.conf=4
script='[ ! -e /run/t-slow ] || sleep 600'
pkg stable4 stable t-new 1.2 "" usr/share/t/new=2 etc/t-new.conf=2
script=''
# One package with a file in /etc is replaced, another one goes.
pkg stable5 stable t-tool 1.4 "" usr/share/t/tool=5 etc/t-tool.conf=5
# A kernel that no boot image can be made of.
cp -R apks/main6 apks/main5
pkg main5 main linux-lts 999.0.0 "" usr/share/kernel/lts/kernel.release=999.0.0-0-lts boot/vmlinuz-lts=none lib/modules/999.0.0-0-lts/modules.dep= lib/modules/999.0.0-0-lts/modules.builtin=
for r in main1 main2 main5 main6; do repo "$r" main; done
for r in stable1 stable2 stable3 stable4 stable5; do repo "$r" stable; done

# One bit of the signed part of the index, as in drill.sh.
for r in main stable; do
	cp -R "$out/${r}2" "$out/$r-bad"
	python3 - "$out/$r-bad/$arch/APKINDEX.tar.gz" <<'PY'
import sys
import zlib
with open(sys.argv[1], "r+b") as f:
    whole = f.read()
    signature = zlib.decompressobj(31)
    signature.decompress(whole)
    at = len(whole) - len(signature.unused_data) + 4  # the time in the head of the second member
    f.seek(at)
    f.write(bytes([whole[at] ^ 1]))
PY
done
# gone <repository> <package>: the index still has it.
gone() { cp -R "$out/$1" "$out/$1-gone"; rm "$out/$1-gone/$arch/$2"-*.apk; }
gone stable2 t-new
gone stable3 t-new
gone main6 t-base
chmod -R a+rX "$out"
echo "ok   - the repositories are made and signed"
