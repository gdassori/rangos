#!/bin/sh
# Usage: test/net-ways.sh [<boots per way>]
# T02.17, a measurement and not a check: what the network drivers and firmware of the live
# medium cost in each way they could be carried (the table in D02.4). Takes the core-hw build
# in out/core-hw apart and makes a UKI and an ISO for each way:
#   none      neither (the medium before T02.17)
#   uki       everything in the UKI
#   firmware  every driver in the UKI, the firmware in a file of the medium
#   file      drivers and firmware in a file of the medium
#   wired     the wired drivers and their firmware in the UKI, the wireless ones in a file
# and prints bytes, seconds to OS-READY and memory in use there, booted from the ISO. The
# ways that are not built by build.sh are for measuring: only their sizes are right.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"
unset VARIANT SOURCE_DATE_EPOCH IMAGE EXTRA_DISK DIRECT NET NET_MODEL LIVE_FIRST DISK_BUS ISO_AS_DISK
. ./recipe.conf
boots=${1:-3}
src=out/core-hw out=out/test/net-ways
if [ ! -s "$src/$PRODUCT_ID.iso" ]; then VARIANT=core-hw ./build.sh all; fi
rm -rf "$out"; mkdir -p "$out"
cat > "$out/make.sh" <<'IN'
set -eu
apk add -q busybox cpio xz ukify systemd-efistub squashfs-tools dosfstools mtools xorriso
. ./recipe.conf
src=$PWD/out/core-hw out=$PWD/out/test/net-ways w=/tmp/w
kver=$(cat "$src/kernel/version")
# The wired modules are what recipe/modules-net.list adds; by their place in the tree and by
# name, which is close enough for a size.
wired() { (cd "$1/lib/modules/$kver" && find kernel/drivers/net kernel/net/core -name '*.ko' ! -path '*/e1000/*' ! -name virtio_net.ko ! -name net_failover.ko ! -name failover.ko); }
pack() { mksquashfs "$1" "$2" -noappend -no-progress -quiet -comp xz -b 1M -all-time 0 -mkfs-time 0 >/dev/null; }
make() { # make <way> <root> [<pack>]
  (cd "$2" && find . -mindepth 1 | sed 's|^\./||' | LC_ALL=C sort | cpio -o -H newc --quiet --reproducible) | $INITRD_COMPRESS > "$w.img"
  ukify build --linux "$src/kernel/vmlinuz" --initrd "$w.img" --cmdline "$CMDLINE" \
    --os-release "@$src/os-release" --output "$out/$1.efi" >/dev/null 2>&1
  kb=$(( ($(stat -c %s "$out/$1.efi") / 1024 / 1024 + 5) * 1024 ))
  rm -rf /tmp/tree /tmp/esp; mkdir -p /tmp/tree/EFI
  mkfs.vfat -C /tmp/esp "$kb" >/dev/null; mmd -i /tmp/esp ::EFI ::EFI/BOOT
  mcopy -i /tmp/esp "$out/$1.efi" ::EFI/BOOT/BOOTX64.EFI
  mv /tmp/esp /tmp/tree/EFI/esp.img; [ -z "${3:-}" ] || cp "$3" /tmp/tree/net.img
  xorriso -as mkisofs -o "$out/$1.iso" -eltorito-platform efi -e EFI/esp.img -no-emul-boot \
    -isohybrid-gpt-basdat /tmp/tree >/dev/null 2>&1
}
fresh() { rm -rf "$w"; cp -a "$src/rootfs" "$w"; }
bare() { rm -rf "$w/lib/firmware" "$w/etc/os/net-pack.conf" "$w/etc/udev/rules.d/90-net-pack.rules"; }
drivers() { rm "$w/lib/modules/$kver/pack"; cp -a "$src/net-pack/modules" "$w/lib/modules/$kver/pack"; }

fresh; bare; (cd "$w/lib/modules/$kver" && wired "$w" | xargs rm -f); rm "$w/lib/modules/$kver/pack"
make none "$w"
mkdir -p /tmp/p; cp -a "$src/net-pack/." /tmp/p; mkdir -p /tmp/p/wired
(cd "$src/rootfs/lib/modules/$kver" && wired "$src/rootfs" | cpio -pdm --quiet /tmp/p/wired)
cp -a "$src/rootfs/lib/firmware/." /tmp/p/firmware/
pack /tmp/p /tmp/file.img; make file "$w" /tmp/file.img
fresh; bare; drivers; mkdir -p "$w/lib"; cp -a "$src/net-pack/firmware" "$w/lib/firmware"
cp -a "$src/rootfs/lib/firmware/." "$w/lib/firmware/"; make uki "$w"
rm -rf "$w/lib/firmware"; rm -rf /tmp/p/wired /tmp/p/modules
pack /tmp/p /tmp/fw.img; make firmware "$w" /tmp/fw.img
cp "$src/$PRODUCT_ID.efi" "$out/wired.efi"; cp "$src/$PRODUCT_ID.iso" "$out/wired.iso"
IN
docker run --rm -v "$PWD":/src -w /src "alpine:${ALPINE_BRANCH#v}" sh /src/out/test/net-ways/make.sh
echo "way UKI-bytes ISO-bytes seconds-to-OS-READY(ISO)... memory-in-use-kB"
for w in none uki firmware file wired; do
  secs=
  for i in $(seq "$boots"); do
    secs="$secs $(test/boot.sh "$out/$w.iso" 2>/dev/null | sed -n 's/^OS-READY after \([0-9.]*\)s$/\1/p')"
  done
  mem=$(IMAGE=$out/$w.iso test/run.sh 'sleep 3; awk "/^MemTotal/ { t = \$2 } /^MemAvailable/ { print t - \$2 }" /proc/meminfo' </dev/null)
  echo "WAY $w $(stat -c %s "$out/$w.efi") $(stat -c %s "$out/$w.iso")$secs $mem"
done
docker run --rm -v "$PWD/out/test":/o "alpine:${ALPINE_BRANCH#v}" rm -rf /o/net-ways
