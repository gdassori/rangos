#!/bin/sh
# T02.3 end-to-end: the early module set of the hardware variants (D02.4) and the boot of
# core-hw in OVMF from a virtio disk and from an NVMe disk, without a pack. Uses the builds
# test/variants.sh leaves in out/ (each built here if it is missing). Checks:
#   - every module D02.4 names is in the core-hw and the desktop image or built into their
#     kernel, and so is virtio_pci, without which linux-lts sees no virtio disk;
#   - the recipe's own variant has none of what recipe/modules-hw.list adds;
#   - on each bus test/boot.sh reaches OS-READY in under 5 s; on a slow runner, in the usual
#     ratio to the time of core-vm on it (`in_time` in test/common.sh, F88);
#   - on each bus the running system has found, by itself, the disk it was booted from, and
#     reads the boot file on it back byte for byte. OS-READY alone does not say that: the
#     root file system is in RAM, and the image boots just as well when no driver loads.
# The disk is all there is: an ESP that holds one file, the UKI. Real hardware is not tested.
set -u
unset VARIANT SOURCE_DATE_EPOCH IMAGE EXTRA_DISK DIRECT NET LIVE_FIRST DISK_BUS
. "$(dirname "$0")/common.sh"
cd "$ROOT" || exit 1

fail=0
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*"; fail=1; }
dir() { if [ "$1" = "$VARIANT" ]; then echo out; else echo "out/$1"; fi; }

for v in $VARIANTS; do
  uki=$(dir "$v")/$PRODUCT_ID.efi
  if [ ! -s "$uki" ] || [ ! -d "$(dir "$v")/rootfs/lib/modules" ]; then
    echo "no $uki: building $v first"
    VARIANT=$v ./build.sh all || bad "VARIANT=$v ./build.sh all"
  fi
done

# names <modules.dep or modules.builtin>: the module names in it, '-' written '_'.
names() { sed -e 's/:.*//' -e 's|.*/||' -e 's/[.]ko.*//' "$1" | tr - _ | LC_ALL=C sort -u; }

echo "== the early module set (D02.4)"
EARLY="nvme ahci libata xhci_pci usb_storage uas sdhci_pci mmc_block virtio_blk vfat nls_cp437
  nls_iso8859_1 nls_ascii nls_utf8 loop squashfs dm_mod dm_verity dm_crypt efivarfs atkbd i8042
  usbhid hid_generic simpledrm virtio_pci"
for v in core-hw desktop; do
  md=$(echo "$(dir "$v")"/rootfs/lib/modules/*)
  mods=$(names "$md/modules.dep") builtin=$(names "$md/modules.builtin")
  missing='' inside=''
  for m in $EARLY; do
    if echo "$mods" | grep -qx "$m"; then :
    elif echo "$builtin" | grep -qx "$m"; then inside="$inside $m"
    else missing="$missing $m"
    fi
  done
  if [ -n "$mods" ] && [ -z "$missing" ]; then
    ok "$v: the $(echo $EARLY | wc -w) modules of the early set are there (built into the kernel:$inside)"
  else
    bad "$v: missing from the early set:$missing"
  fi
  echo "$v: $(echo "$mods" | wc -l) modules, $(du -sk "$md/kernel" | cut -f1) KiB unpacked"
done
md=$(echo "$(dir "$VARIANT")"/rootfs/lib/modules/*)
extra=$(names "$md/modules.dep" | grep -E '^(vmd|sdhci.*|mmc_.*|rtsx_.*|dm_verity|i2c_hid.*|pinctrl_.*|hid_multitouch)$' | tr '\n' ' ')
if [ -s "$md/modules.dep" ] && [ -z "$extra" ]; then
  ok "$VARIANT: nothing of recipe/modules-hw.list is in it"
else
  bad "$VARIANT: has modules of the hardware list: $extra"
fi

echo "== core-hw boots from a virtio and from an NVMe disk"
uki=$(dir core-hw)/$PRODUCT_ID.efi
sum=$(sha256sum < "$uki" | cut -d' ' -f1)
machine=$(machine_secs)
echo "core-vm, the measure of this runner: OS-READY after ${machine:-?} s, the faster of two boots"
for bus in virtio nvme; do
  case $bus in virtio) disk=vda ;; nvme) disk=nvme0n1 ;; esac
  case $disk in *[0-9]) part=${disk}p1 ;; *) part=${disk}1 ;; esac
  out=$(DISK_BUS=$bus test/boot.sh "$uki")
  rc=$?
  echo "$bus: $out"
  secs=$(printf '%s\n' "$out" | sed -n 's/^OS-READY after \([0-9.]*\)s$/\1/p')
  if verdict=$(in_time "$secs" "$machine") && [ "$rc" -eq 0 ]; then
    ok "$bus: test/boot.sh $uki: $verdict"
  else
    bad "$bus: test/boot.sh $uki: exit $rc, $verdict"
  fi
  # udev loads the drivers while the boot goes on: the disk may appear just after OS-READY.
  out=$(DISK_BUS=$bus IMAGE=$uki test/run.sh "
    grep '^VARIANT_ID=' /etc/os-release
    n=0; while [ ! -b /dev/$part ] && [ \$n -lt 20 ]; do sleep 0.5; n=\$((n + 1)); done
    echo \"disks: \$(cd /sys/block && ls -d vd* nvme* sd* 2>/dev/null | tr '\\n' ' ')\"
    mkdir -p /mnt/esp && mount -t vfat -o ro /dev/$part /mnt/esp || exit 3
    echo \"files: \$(cd /mnt/esp && find . -type f | tr '\\n' ' ')\"
    sha256sum < /mnt/esp/EFI/BOOT/BOOTX64.EFI
    umount /mnt/esp" </dev/null)
  rc=$?
  printf '%s\n' "$out" | sed "s/^/$bus: /"
  if [ "$rc" -eq 0 ] && printf '%s\n' "$out" | grep -qx 'VARIANT_ID=core-hw' \
    && printf '%s\n' "$out" | grep -qx "disks: $disk "; then
    ok "$bus: the running core-hw found its disk by itself: $disk, and no other"
  else
    bad "$bus: the running system does not show $disk as its one disk (exit $rc)"
  fi
  if [ -n "$sum" ] && printf '%s\n' "$out" | grep -q "^$sum "; then
    ok "$bus: the UKI read from /dev/$part in the guest is the one that was built"
  else
    bad "$bus: /dev/$part does not give back the UKI that was built"
  fi
done

[ "$fail" -eq 0 ] && echo "PASS - hw-boot" || echo "FAIL - hw-boot"
exit $fail
