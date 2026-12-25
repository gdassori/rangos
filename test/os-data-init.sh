#!/bin/sh
# T04.12 end-to-end: os-data-init creates the classic installed-system disk layout (D04.12)
# on a blank disk. Boots out/$PRODUCT_ID.efi (build it first) with a blank EXTRA_DISK image
# attached; per common.sh, that disk is /dev/vda and the ESP of the booted image itself
# becomes /dev/vdb.
# Each check below is its own test/run.sh call (its own fresh VM boot): nothing persists in
# the guest between them except the disk image file itself, which is exactly what is under
# test. A fresh, random passphrase is generated for this run only.
set -eu
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"

sh "$TESTDIR/private-install-check.sh"
private=$(cat "$TESTDIR/private-install.sh")

fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
has() { case "$1" in *"$2"*) return 0 ;; *) return 1 ;; esac; }

img="$ROOT/out/test/os-data-init-disk.img"
mkdir -p "$ROOT/out/test"
rm -f "$img"
dd if=/dev/zero of="$img" bs=1M count=0 seek=2048 2>/dev/null
cleanup() { rm -f "$img" "$ROOT/out/test/os-data-init.pass"; }
trap cleanup EXIT

export EXTRA_DISK=$img
# The passphrase never becomes a string on an argv (F30): it is generated straight into a
# mode-600 file under out/test, and qemu.py copies that file into each guest as /tmp/p
# (GUEST_FILES, test/common.sh).
passf="$ROOT/out/test/os-data-init.pass"
(umask 077 && head -c 32 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 24 > "$passf")
[ -s "$passf" ] || { echo "could not generate a test passphrase" >&2; exit 1; }
export GUEST_FILES="$passf:/tmp/p"

sum_first_mib() { dd if="$img" bs=1M count=1 2>/dev/null | sha256sum | cut -d' ' -f1; }

# 1. Without --yes, nothing changes (compare the disk's first MiB before/after).
before=$(sum_first_mib)
out1=$("$TESTDIR/run.sh" "$private
private_install /usr/libexec/os/os-data-init --passphrase-file /tmp/p /dev/vda; echo RC=\$?")
after=$(sum_first_mib)
if has "$out1" "RC=0"; then bad "refuses to run without --yes"; else ok "refuses to run without --yes"; fi
if [ "$before" = "$after" ]; then ok "changes nothing without --yes (first MiB unchanged)"; else bad "changes nothing without --yes (first MiB unchanged)"; fi

# 2. Refuses the boot medium (the booted image's own ESP, /dev/vdb here).
out2=$("$TESTDIR/run.sh" "$private
private_install /usr/libexec/os/os-data-init --yes --passphrase-file /tmp/p /dev/vdb; echo RC=\$?")
if has "$out2" "boot medium" && ! has "$out2" "RC=0"; then ok "refuses the boot device"; else bad "refuses the boot device"; fi

# 2b. A disk carrying ANOTHER OS's ESP (a foreign \EFI\BOOT\BOOTX64.EFI) is not the boot
# medium: the installer must be able to overwrite it.
out2b=$("$TESTDIR/run.sh" "sgdisk -Z /dev/vda >/dev/null 2>&1; sgdisk -n 1:0:+64M -t 1:ef00 /dev/vda >/dev/null
mkfs.vfat /dev/vda1 >/dev/null; mkdir -p /tmp/e; mount -t vfat /dev/vda1 /tmp/e
mkdir -p /tmp/e/EFI/BOOT; echo 'ID=otheros' > /tmp/e/EFI/BOOT/BOOTX64.EFI; umount /tmp/e
$private
private_install /usr/libexec/os/os-data-init --yes --passphrase-file /tmp/p /dev/vda; echo RC=\$?")
if has "$out2b" "RC=0"; then ok "accepts a disk with a foreign EFI loader"; else bad "accepts a disk with a foreign EFI loader"; fi

# 3. The real run: GPT + LUKS2 (D04.3) + ext4 + D04.14's top-level tree, left mounted at
# /mnt via --target.
out3=$("$TESTDIR/run.sh" "$private
private_install /usr/libexec/os/os-data-init --yes --passphrase-file /tmp/p --target /mnt /dev/vda
echo RC=\$?
echo ---DUMP---; cryptsetup luksDump /dev/vda2
echo ---BLKID---; blkid /dev/mapper/root
echo ---PARTNAME---; sgdisk -i 2 /dev/vda | grep 'Partition name'
echo ---TREE---; find /mnt -maxdepth 1 | sort")
echo "$out3"
if has "$out3" "private_install: recovery key captured in guest"; then
    ok "recovery key kept off the serial console"
else
    bad "recovery key was not captured"
fi

keyslots=$(printf '%s\n' "$out3" | grep -c '^  [0-9]: luks2')

if has "$out3" "RC=0"; then ok "os-data-init exits 0"; else bad "os-data-init exits 0"; fi
if has "$out3" "PBKDF:      argon2id"; then ok "luksDump: argon2id"; else bad "luksDump: argon2id"; fi
[ "$keyslots" -eq 2 ] && ok "luksDump: 2 keyslots" || bad "luksDump: 2 keyslots (got $keyslots)"
if has "$out3" 'TYPE="ext4"'; then ok "blkid: TYPE=ext4"; else bad "blkid: TYPE=ext4"; fi
if has "$out3" "LABEL=\"${PRODUCT_ID}-root\""; then ok "blkid: LABEL=${PRODUCT_ID}-root"; else bad "blkid: LABEL=${PRODUCT_ID}-root"; fi
if has "$out3" "Partition name: '${PRODUCT_ID}-root'"; then ok "GPT PARTNAME ${PRODUCT_ID}-root"; else bad "GPT PARTNAME ${PRODUCT_ID}-root"; fi
if has "$out3" "/mnt/home" && has "$out3" "/mnt/etc" && has "$out3" "/mnt/var"; then
	ok "top-level tree has home, etc, var"
else
	bad "top-level tree has home, etc, var"
fi

# 4. F64: the layout while something keeps opening the disk and its partitions. The kernel
# refuses to re-read a partition table for as long as a partition of the old one is open or
# mounted, and the device manager may delete the node of a partition the kernel has just
# added again; neither may fail the layout. One boot, $rounds layouts one after the other
# (test/os-data-init-guest.sh says what is wrapped and why), each over an old table that
# differs from the new one.
guest=$(cat "$TESTDIR/os-data-init-guest.sh")
rounds=6
out4=$(CMD_TIMEOUT=240 "$TESTDIR/run.sh" "$private
set -- busy $rounds
$guest") || true
echo "$out4"
okrounds=$(printf '%s\n' "$out4" | grep -c '^ROUND [0-9]* ok$') || true
mounts=$(printf '%s\n' "$out4" | sed -n 's/^OPENER passes=[0-9]* mounts=\([0-9]*\)$/\1/p')
if [ "$okrounds" -eq "$rounds" ]; then
	ok "lays the disk out while it is being opened: $okrounds of $rounds rounds"
else
	bad "lays the disk out while it is being opened: $okrounds of $rounds rounds"
fi
if [ "${mounts:-0}" -gt 0 ]; then
	ok "partition 1 was mounted $mounts times while the tables were written"
else
	bad "partition 1 was never mounted while the tables were written (the rounds prove nothing)"
fi

# 5. F64: partition 1 of the old table is held from the moment the new table is written.
# released: by a mount that goes away two seconds after the last table write; the kernel
# refuses every re-read until then, and the layout must complete all the same (exit status
# 97: the end of the layout in these cases). mount, open: by a mount, then by a process that
# keeps it open, for good; the layout must stop before it formats anything and name what
# holds the disk, with the answer the re-read got.
# Then the device manager and the nodes (test/os-data-init-guest.sh says how each is made).
# helper: a helper process of the device manager never ends its work on an event of the
# disk, with both nodes there; the layout must stop at its bound, name the process, and
# format nothing. other: the same for another device; the layout completes. decoy: the node
# of partition 2 has another device number from the last table write on; the layout must
# stop at its bound and say both numbers. late: the node is swapped only while partition 1
# is formatted; the layout must stop before it formats partition 2.
# Nothing formatted: the first MiB of each partition of the new table is what it was.
out5=$(CMD_TIMEOUT=300 "$TESTDIR/run.sh" "$private
set -- held
$guest") || true
echo "$out5"
between() { printf '%s\n' "$out5" | sed -n "/^HELD-$1-BEGIN\$/,/^HELD-$1-END /p"; }
part5=$(between released)
took=$(printf '%s\n' "$part5" | sed -n 's/^os-data-init: the kernel kept the old partition table .* at re-read \([0-9]*\) (\([0-9]*\) refused.*$/\1 \2/p')
if has "$part5" "HELD-released-END rc=97"; then
	ok "held, then released: the layout completes"
else
	bad "held, then released: the layout completes"
fi
if [ "${took#* }" -gt 0 ] 2>/dev/null; then
	ok "held, then released: ${took#* } re-reads were refused, re-read ${took% *} was taken"
else
	bad "held, then released: no re-read was refused (the case proves nothing)"
fi
for how in mount open; do
	part5=$(between "$how")
	case "$how" in
		mount) by="held by a mount"; cause="/dev/vda1 is mounted on /tmp/f64/held (vfat)" ;;
		open)
			by="held open by a process"
			cause="/dev/vda1 is open in process $(printf '%s\n' "$out5" | sed -n 's/^HELD-open-PID //p') (sleep)" ;;
	esac
	if has "$part5" "HELD-$how-END rc=1"; then
		ok "$by: stops (exit status 1) before formatting"
	else
		bad "$by: stops (exit status 1) before formatting"
	fi
	if has "$part5" "the kernel did not take the new partition table of /dev/vda" && has "$part5" "busy"; then
		ok "$by: says the kernel refused the re-read, with the tool's own answer"
	else
		bad "$by: says the kernel refused the re-read, with the tool's own answer"
	fi
	if has "$part5" "os-data-init:   $cause"; then
		ok "$by: names the cause: $cause"
	else
		bad "$by: names the cause: $cause"
	fi
done

# tag <name>: what the guest printed after "HELD-<name> ".
tag() { printf '%s\n' "$out5" | sed -n "s/^HELD-$1 //p"; }
for how in mount open helper decoy; do
	if [ "$(tag "$how-AREAS")" = "esp=same root=same" ]; then
		ok "$how: nothing was formatted (the first MiB of each partition is what it was)"
	else
		bad "$how: nothing was formatted (the first MiB of each partition is what it was): $(tag "$how-AREAS")"
	fi
done

part5=$(between helper)
hpid=$(tag helper-HELPER | sed -n 's/^alive pid=\([0-9]*\) DEVPATH=.*$/\1/p')
hpath=$(tag helper-HELPER | sed -n 's/^alive pid=[0-9]* DEVPATH=//p')
if has "$part5" "HELD-helper-END rc=1" && ! has "$part5" " is not there" \
	&& has "$part5" "os-data-init: /dev/vda is not ready to be formatted after 10s of waiting for it"; then
	ok "a helper at work on the disk, both nodes there: stops at the bound (exit status 1)"
else
	bad "a helper at work on the disk, both nodes there: stops at the bound (exit status 1)"
fi
cause="the device manager is still at work on /dev/vda: process $hpid (/sbin/mdev, DEVPATH $hpath)"
if [ -n "$hpid" ] && has "$part5" "os-data-init:   $cause"; then
	ok "a helper at work on the disk: names it: $cause"
else
	bad "a helper at work on the disk: names it: $cause"
fi

part5=$(between other)
if has "$part5" "HELD-other-END rc=97" && has "$(tag other-HELPER)" "alive pid="; then
	ok "a helper at work on another device ($(tag other-HELPER | sed 's/^alive pid=[0-9]* //')): the layout completes"
else
	bad "a helper at work on another device: the layout completes: $(tag other-HELPER)"
fi

for how in decoy late; do
	part5=$(between "$how")
	found=$(tag "$how-NODE" | sed -n 's/^found=\([0-9:]*\) wanted=.*$/\1/p')
	wanted=$(tag "$how-NODE" | sed -n 's/^found=[0-9:]* wanted=//p')
	cause="/dev/vda2 is device $found; the kernel has vda2 as device $wanted"
	case "$how" in
		decoy) what="/dev/vda is not ready to be formatted after 10s of waiting for it"; when="from the last table write on" ;;
		late) what="not formatting /dev/vda2: it is not, or no longer, the partition the new table of /dev/vda means"; when="while partition 1 is formatted" ;;
	esac
	if has "$part5" "HELD-$how-END rc=1" && has "$part5" "os-data-init: $what"; then
		ok "the node of partition 2 swapped $when: stops (exit status 1): $what"
	else
		bad "the node of partition 2 swapped $when: stops (exit status 1): $what"
	fi
	if [ -n "$found" ] && [ -n "$wanted" ] && [ "$found" != "$wanted" ] && has "$part5" "os-data-init:   $cause"; then
		ok "the node of partition 2 swapped $when: says both numbers: $cause"
	else
		bad "the node of partition 2 swapped $when: says both numbers: $cause"
	fi
done
if [ "$(tag late-AREAS)" = "esp=changed root=same" ] && has "$(between late)" "only /dev/vda1 is formatted"; then
	ok "late: partition 2 was not formatted, and the message says only /dev/vda1 is"
else
	bad "late: partition 2 was not formatted, and the message says only /dev/vda1 is: $(tag late-AREAS)"
fi

if [ "$fail" -eq 0 ]; then echo "os-data-init.sh: all checks passed"; else echo "os-data-init.sh: FAILURES above" >&2; fi
exit "$fail"
