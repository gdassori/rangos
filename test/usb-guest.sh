#!/bin/sh
# T11.7: `rang usb write` in the live system, started from a USB stick, for what the loop
# devices of test/usb-write.sh cannot show:
#   - the stick the system runs from is refused, though nothing of it is mounted, and is not
#     listed; so is a disk inside the machine without --force;
#   - a disk with an open LUKS volume is refused, mounted or not. What the kernel says of LVM
#     and RAID is the same;
#   - it writes the ISO of the build, which is then on the disk byte for byte;
#   - a disk that is pulled out in the middle and plugged in again gets another name, nothing
#     more is written to it, and the run ends with "NOT good" and status 4. Here the driver is
#     taken off the disk and given back; a real stick is for a person to try.
# Needs out/ (./build.sh all), docker, /dev/kvm.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT" || exit 1
unset VARIANT IMAGE EXTRA_DISK EXTRA_DISK2 BAD_SECTOR DIRECT NET LIVE_FIRST DISK_BUS
. ./recipe.conf
fail=0
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*"; fail=1; }
mkdir -p out/test
tmp=$(mktemp -d "$ROOT/out/test/usb-guest.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
iso=out/$PRODUCT_ID.iso name=$PRODUCT_ID-$VARIANT-$PRODUCT_VERSION.iso

# A release with keys of its own, minisign for the guest, and what the guest runs, on a disk.
mkdir "$tmp/r" "$tmp/r/stub"
cp "$iso" "$tmp/r/$name" && cp out/bin/rang "$tmp/r/" || exit 1
project=$(sed -n 2p keys/release/root.pub 2> /dev/null)
cat > "$tmp/r/guest.sh" << 'GUEST'
usb() { ./rang usb write --key root.pub *.iso "$@" 2>&1 < /dev/null; }
write() { what=$1; shift; said=$(usb "$@"); echo "$what: $?: $(printf '%s\n' "$said" | tail -n 1)"; }
i=0; until [ -b /dev/sda3 ] || [ "$i" -ge 300 ]; do i=$((i + 1)); sleep 0.1; done
apk add -q --no-progress --no-network --force-non-repository --repositories-file /dev/null ./*.apk 2>&1
yes="erase vdb 4.3 GB"
write "the stick" /dev/sda --force --answer "$yes"
echo "the list:" $(usb --force | grep -o '^/dev/[^:]*')
write "inside" /dev/vdb --answer "$yes"
printf drill > /tmp/p
sgdisk -n 1:2048:+64M /dev/vdb > /dev/null
cryptsetup luksFormat -q --type luks2 --pbkdf pbkdf2 --pbkdf-force-iterations 1000 /dev/vdb1 /tmp/p &&
	cryptsetup open --key-file /tmp/p /dev/vdb1 drill
write "LUKS, open" /dev/vdb --force --answer "$yes"
mkfs.ext4 -q /dev/mapper/drill && mkdir /tmp/m && mount /dev/mapper/drill /tmp/m
write "LUKS, mounted" /dev/vdb --force --answer "$yes"
umount /tmp/m; cryptsetup close drill
dd if=/dev/zero of=/dev/vdb bs=1M count=64 conv=fsync 2> /dev/null
PATH=$PWD/stub:$PATH
said=$(usb /dev/vdb --force --answer "$yes"); echo "pulled out: $?: $(printf '%s\n' "$said" | tail -n 2 | tr '\n' ' ')"
PATH=${PATH#*:}
now=$(ls /sys/block | grep vd | tail -n 1)
echo "it is now $now, of its first 16 MiB $(head -c 16777216 "/dev/$now" | cmp - *.iso 2>&1 | grep -c differ) differ, and after them $(tail -c +16777217 "/dev/$now" | head -c 33554432 | tr -d '\0' | wc -c) bytes are written"
write "the same image" "/dev/$now" --force --answer "erase $now 4.3 GB"
dd if=/dev/zero of="/dev/$now" bs=1M count=64 conv=fsync 2> /dev/null
write "written" "/dev/$now" --force --answer "erase $now 4.3 GB"
GUEST
# The dd of the disk that is pulled out: before the second part is written the driver lets go of it, and takes it again.
cat > "$tmp/r/stub/dd" << 'STUB'
#!/bin/sh
case "$*" in *conv=fsync*)
	if [ -e /tmp/first ]; then
		device=$(basename "$(readlink -f /sys/block/vdb/device)")
		for f in unbind bind; do echo "$device" > /sys/bus/virtio/drivers/virtio_blk/$f; done
	fi
	: > /tmp/first ;;
esac
exec busybox dd "$@"
STUB
chmod 755 "$tmp/r/stub/dd"
apks=$(cat recipe.lock recipe/tools.lock | awk '$1 ~ /^(minisign|libsodium|e2fsprogs|e2fsprogs-libs|libcom_err|libuuid|libblkid|libeconf)$/ { print $1 "-" $2 ".apk" }' | sort -u)
for f in $apks; do case $f in minisign* | libsodium*) cp "out/.cache/apk/$f" "$tmp/r/" ;; esac; done
docker run --rm -i --network none -v "$ROOT/out/.cache/apk:/apk:ro" -v "$ROOT/keys/alpine:/keys:ro" -v "$tmp:/t" -w /t/r "alpine:${ALPINE_BRANCH#v}" sh -eu -s "$name" "$PRODUCT_ID" "${project:-there is no key in it}" $apks << 'MAKE' || exit 1
name=$1 id=$2 project=$3; shift 3
for f; do set -- "$@" "/apk/$f"; shift; done
apk add -q --no-network --no-cache --repositories-file /dev/null --keys-dir /keys "$@" > /dev/null
for k in root key; do minisign -G -W -p "$k.pub" -s "/tmp/$k.key" > /dev/null; done
printf '{"schema":1,"product":"%s","epoch":1,"valid_until":"2999-01-01T00:00:00Z","keys":[{"id":"%s","public_key":"%s","not_after":"2999-01-01T00:00:00Z"}],"revoked":[]}\n' \
	"$id" "$(sed -n '1s/.* //p' key.pub)" "$(sed -n 2p key.pub)" > trust.json
minisign -S -s /tmp/root.key -m trust.json > /dev/null
sha256sum "$name" trust.json > SHA256SUMS
# The rang of the build. If it has the key of the project in it, that is replaced: it takes no other.
sed -i "s|$project|$(sed -n 2p root.pub)|g" rang
minisign -S -s /tmp/key.key -m SHA256SUMS > /dev/null
mkfs.ext4 -q -d /t/r /t/release.img 160M
MAKE
truncate -s 4G "$tmp/disk.img"

out=$(IMAGE=$iso ISO_AS_DISK=1 EXTRA_DISK=$tmp/release.img EXTRA_DISK2=$tmp/disk.img CMD_TIMEOUT=${CMD_TIMEOUT:-300} \
	test/run.sh 'mkdir /tmp/r && mount /dev/vda /tmp/r && cd /tmp/r && sh guest.sh' < /dev/null) || bad "test/run.sh: $out"
# said <what> <line>: did the guest say that?
said() { if printf '%s\n' "$out" | grep -qxE -- "$2"; then ok "$1: $(printf '%s\n' "$out" | grep -xE -m 1 -- "$2")"; else bad "$1: no line '$2'"; fi; }
me="rang usb write: /dev"
said "the stick it runs from" "the stick: 1: $me/sda is what this system was started from, or has the same image on it, .*; nothing was written"
said "the list has the other disk, not the stick and not the mounted one" "the list: /dev/vdb"
said "a disk inside the machine" "inside: 1: $me/vdb is a disk inside the machine; --force takes it all the same; nothing was written"
said "an open LUKS volume" "LUKS, open: 1: $me/vdb is in use: /dev/vdb1 is open as drill \(.*\); nothing was written"
said "a mounted one" "LUKS, mounted: 1: $me/vdb is in use: /dev/vdb1 is open as drill \(.*\); nothing was written"
said "a disk pulled out while it is written" "pulled out: 4: .*writing failed after 16 of [0-9]+ MiB: it was pulled out: .*NOT good.*"
said "the same disk, plugged in again" "it is now vdc, of its first 16 MiB 0 differ, and after them 0 bytes are written"
said "with half of that image on it a disk cannot be told from the stick" "the same image: 1: $me/vdc is what this system was started from, or has the same image on it, .*; nothing was written"
said "the ISO of the build, once that half is overwritten" "written: 0: /dev/vdc has the image, all $(($(wc -c < "$iso"))) bytes of it, .*"
if cmp -n "$(($(wc -c < "$iso")))" "$tmp/disk.img" "$iso"; then ok "cmp: the disk has the ISO, byte for byte"; else bad "cmp of the disk and the ISO"; fi
[ "$fail" -eq 0 ] || printf 'the guest said:\n%s\n' "$out"
exit "$fail"
