#!/bin/sh
# T04.10 / F155: a disk labelled <PRODUCT_ID>-data (test/mkdisk.sh) holds the home of the live
# medium's account over a restart: what one boot writes there the next one reads, and a boot
# without the disk does not have it; the home is the account's then too (F129). F120: a data disk
# on USB, which the kernel gets ready only while the boot goes on, is waited for: on this
# medium with a disk that takes four seconds more than its driver, and on the core-hw one, where
# udev loads the drivers in the background, with one that takes the usual second.
set -u
. "$(dirname "$0")/common.sh"
unset NET LIVE_FIRST EXTRA_DISK2 EXTRA_BUS CMDLINE_MORE GUEST_FILES IMAGE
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
echo neither; stat -c "%U:%G %a" ~')
rc=$?
if [ "$rc" -eq 0 ] && [ "$(echo "$out" | head -n 1)" = neither ]; then ok "control: a boot without the disk comes up and has neither the file nor /data"; else bad "a boot without the disk ($rc): $out"; fi
if [ "$(echo "$out" | tail -n 1)" = "$DEFAULT_USER:$DEFAULT_USER 700" ]; then ok "its home is the account's, and nobody else's"; else bad "the home of a boot without the disk: $(echo "$out" | tail -n 1)"; fi

late='cat ~/p; awk '"'"'$2 == "/data" { print $1 }'"'"' /proc/mounts; dmesg | grep "USB Mass Storage device detected\|Attached SCSI disk"'
# on_usb <name>: the file is read there on a boot with the disk on USB. Under it, for who reads
# this, when the kernel had the driver and when the disk.
on_usb() {
	out=$(EXTRA_BUS=usb EXTRA_DISK=$img "$TESTDIR/run.sh" "$late")
	rc=$?
	if [ "$rc" -eq 0 ] && [ "$(echo "$out" | head -n 2 | tr '\n' ' ')" = "$word /dev/sda " ]; then ok "$1: the home is that of the disk on USB"; else bad "$1 ($rc): $out"; fi
	echo "$out" | sed 's/^/     /'
}
CMDLINE_MORE=usb_storage.delay_use=4
export CMDLINE_MORE
on_usb "a disk that takes four seconds more"
unset CMDLINE_MORE DIRECT
IMAGE=$ROOT/out/core-hw/$PRODUCT_ID.efi
export IMAGE
on_usb "the medium with udev"

exit "$fail"
