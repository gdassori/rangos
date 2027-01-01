#!/bin/sh
# T03.2: where the time of a boot goes, for every variant, and the budget of each (X8, D10.8:
# test/budgets.toml): test/boot-times.py, in the QEMU container. Three boots of each variant and
# three more with udev-settle of those that have udev. The tables are printed and left in
# out/ci/boot-times.md, for the report of the run. Uses the builds test/variants.sh leaves in out/
# (each built here if it is missing).
# The installed system is measured where it is booted anyway: the lines DISKBOOT of test/qemu.py;
# test/installed-network.sh judges it.
set -u
unset VARIANT SOURCE_DATE_EPOCH IMAGE EXTRA_DISK EXTRA_DISK2 DIRECT NET LIVE_FIRST DISK_BUS
. "$(dirname "$0")/common.sh"
cd "$ROOT" || exit 1
for v in $VARIANTS; do
  if [ "$v" = "$VARIANT" ]; then d=out; else d=out/$v; fi
  [ -s "$d/$PRODUCT_ID.efi" ] && [ -d "$d/rootfs/etc/init.d" ] && continue
  echo "no $d/$PRODUCT_ID.efi: building $v first"
  VARIANT=$v ./build.sh all || { echo "FAIL - VARIANT=$v ./build.sh all"; exit 1; }
done
qemu_py "out/$PRODUCT_ID.efi" drive /work/test/boot-times.py
rc=$?
[ "$rc" -eq 0 ] && echo "PASS - boot-times" || echo "FAIL - boot-times"
exit "$rc"
