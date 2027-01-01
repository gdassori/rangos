#!/bin/sh
# T04.10 / F155: a disk labelled <PRODUCT_ID>-data (test/mkdisk.sh) holds the home of the live
# medium's account over a restart: what one boot writes there the next one reads, and a boot
# without the disk does not have it. Three machines, one after the other.
set -u
. "$(dirname "$0")/common.sh"
unset NET LIVE_FIRST EXTRA_DISK2 GUEST_FILES
export DIRECT=1
fail=0
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*"; fail=1; }

img=$ROOT/out/test/data-disk.img
mkdir -p "$ROOT/out/test"
trap 'rm -f "$img"' EXIT INT TERM
"$TESTDIR/mkdisk.sh" "$img" || exit 1

word=$(od -An -N8 -tx1 /dev/urandom | tr -d ' \n')
# The machine is not shut down but killed: what is to stay has to be on the disk by then.
out=$(EXTRA_DISK=$img "$TESTDIR/run.sh" "echo $word > ~/p && sync && awk '\$2 == \"/data\" { print \$3 }' /proc/mounts")
rc=$?
if [ "$rc" -eq 0 ] && [ "$out" = ext4 ]; then ok "the first boot mounts the disk at /data and writes a file into the home"; else bad "the first boot ($rc): $out"; fi
out=$(EXTRA_DISK=$img "$TESTDIR/run.sh" 'cat ~/p')
rc=$?
if [ "$rc" -eq 0 ] && [ "$out" = "$word" ]; then ok "the second boot reads it there"; else bad "the second boot ($rc): $out"; fi
out=$("$TESTDIR/run.sh" 'm=$(cat /proc/mounts) && [ -n "$m" ] || exit 2
[ ! -e ~/p ] || { echo "the file is there"; exit 1; }
case $m in *" /data "*) echo "/data is mounted"; exit 1 ;; esac
echo neither')
rc=$?
if [ "$rc" -eq 0 ] && [ "$out" = neither ]; then ok "control: a boot without the disk comes up and has neither the file nor /data"; else bad "a boot without the disk ($rc): $out"; fi

exit "$fail"
