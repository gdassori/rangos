#!/bin/sh
# F136: the ISO, written to a USB stick with dd, is a disk with a partition table, and the
# firmware finds the boot loader through that alone (D11.2). Not by the kindness of OVMF, which
# also starts a disk through its El Torito record: the starts below are of copies of the ISO
# whose record is destroyed, but for the last.
#   - The ISO of every variant: a protective MBR and a GPT that `sgdisk -v` finds no fault
#     with, the main one at the start and its backup at the end; read a second time here by its
#     bytes. It has one ESP, and that holds the UKI of the build. The El Torito entry, for a
#     CD, leads to the same bytes: the ISO has one copy of it.
#   - The default variant started as a USB disk, on a stick of the size of the ISO and on a
#     larger one, where the backup is not at the end of the stick. The installer there lists
#     another disk and not the stick, and os-data-init refuses to erase it. A disk of which
#     it cannot be told whether it is the stick is not listed and not erased (F141): here one
#     that is blank but for its sector 1, where the partition table begins, which cannot be
#     read. test/boot-medium.sh has all the other ways to fail.
# The start as a CD is in test/variant-outputs.sh. Needs out/ of every variant, docker, /dev/kvm.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT" || exit 1
unset VARIANT SOURCE_DATE_EPOCH IMAGE EXTRA_DISK EXTRA_DISK2 BAD_SECTOR DIRECT NET LIVE_FIRST DISK_BUS
. ./recipe.conf
fail=0
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*"; fail=1; }
dir() { if [ "$1" = "$VARIANT" ]; then echo out; else echo "out/$1"; fi; }
mkdir -p out/test
tmp=$(mktemp -d "$ROOT/out/test/usb-stick.XXXXXX")
trap 'rm -rf "$tmp"' EXIT

# tool <command>: sgdisk and mtools from the packages of the lock files, which the build has
# fetched and checked; $tmp is /t.
apks=$(cat recipe.lock recipe/tools.lock | awk '$1 ~ /^(sgdisk|popt|libuuid|libstdc\+\+|libgcc|mtools)$/ { print "/apk/" $1 "-" $2 ".apk" }' | sort -u)
tool() {
	docker run --rm --network none -v "$ROOT/out/.cache/apk:/apk:ro" -v "$ROOT/keys/alpine:/keys:ro" -v "$tmp:/t" -w /t \
		"alpine:${ALPINE_BRANCH#v}" sh -c 'apk add -q --no-network --no-cache --repositories-file /dev/null --keys-dir /keys '"$(echo $apks)"' > /dev/null && "$@"' sh "$@"
}

# table <iso>: the offset and the size of the ESP in bytes, from the partition table alone, and
# the offset the El Torito entry has. Fails if a header, a sum or a place is wrong.
cat > "$tmp/table.py" <<'EOP'
import struct
import sys
import uuid
import zlib

image = open(sys.argv[1], "rb").read()
last = len(image) // 512 - 1


def header(lba):
    h = image[lba * 512:lba * 512 + 512]
    assert h[:8] == b"EFI PART", f"no GPT header at sector {lba}"
    size, crc = struct.unpack_from("<II", h, 12)
    assert zlib.crc32(h[:16] + bytes(4) + h[20:size]) == crc, f"the sum of the header at {lba}"
    mine, other, first, end = struct.unpack_from("<QQQQ", h, 24)
    table, count, step, sum_ = struct.unpack_from("<QIII", h, 72)
    entries = image[table * 512:table * 512 + count * step]
    assert mine == lba and zlib.crc32(entries) == sum_, f"the place or the entries of the header at {lba}"
    return other, first, end, h[56:72], [entries[i:i + step] for i in range(0, len(entries), step)]


assert len(image) % 512 == 0 and image[510:512] == b"\x55\xaa", "no MBR"
kind, start, sectors = image[450], *struct.unpack_from("<II", image, 454)
assert (kind, start, sectors) == (0xEE, 1, last) and not any(image[462:510]), "the MBR is not a protective one"
main, backup = header(1), header(last)
assert main[0] == last and backup[0] == 1 and main[1:] == backup[1:], "the two GPT headers do not agree"
system = uuid.UUID("c12a7328-f81f-11d2-ba4b-00a0c93ec93b").bytes_le
found = [struct.unpack_from("<QQ", e, 32) for e in main[4] if e[:16] == system]
assert len(found) == 1, f"{len(found)} EFI system partitions"
start, end = found[0]
assert main[1] <= start < end <= main[2], "the ESP is outside the table"
catalog = struct.unpack_from("<I", image, 17 * 2048 + 71)[0] * 2048
print(start * 512, (end - start + 1) * 512, struct.unpack_from("<I", image, catalog + 40)[0] * 2048)
EOP

for v in $VARIANTS; do
	iso=$(dir "$v")/$PRODUCT_ID.iso
	cp "$iso" "$tmp/image.iso" || { bad "$v: no ISO"; continue; }
	out=$(tool sgdisk -v image.iso 2>&1)
	if printf '%s\n' "$out" | grep -q '^No problems found' && ! printf '%s\n' "$out" | grep -qi 'creating new GPT'; then
		ok "$v: sgdisk -v finds no problem in the partition table of the ISO"
	else
		bad "$v: sgdisk -v: $out"
	fi
	if ! table=$(python3 "$tmp/table.py" "$tmp/image.iso" 2>&1); then
		bad "$v: the partition table: $(printf '%s\n' "$table" | tail -n 1)"
		continue
	fi
	set -- $table
	ok "$v: a protective MBR, a GPT at the start and its backup at the end, their sums and entries agree"
	tail -c "+$(($1 + 1))" "$tmp/image.iso" | head -c "$2" > "$tmp/esp.img"
	rm -f "$tmp/found.efi"
	tool mcopy -i esp.img ::EFI/BOOT/BOOTX64.EFI found.efi
	if cmp "$tmp/found.efi" "$(dir "$v")/$PRODUCT_ID.efi"; then
		ok "$v: its one ESP ($2 bytes at $1) has the UKI of the build as EFI/BOOT/BOOTX64.EFI"
	else
		bad "$v: what the ESP of the table holds is not the UKI"
	fi
	if [ "$1" = "$3" ]; then ok "$v: the El Torito entry leads to the same place"; else bad "$v: the El Torito entry leads to $3, the table to $1"; fi
done

# Sector 17 of a CD is the record that leads to the El Torito catalog.
iso=out/$PRODUCT_ID.iso
mkdir "$tmp/same" "$tmp/larger" "$tmp/whole"
cp "$iso" "$tmp/same/stick.iso"
dd if=/dev/zero of="$tmp/same/stick.iso" bs=2048 seek=17 count=1 conv=notrunc 2> /dev/null
cp "$tmp/same/stick.iso" "$tmp/larger/stick.iso"
cp "$iso" "$tmp/whole/stick.iso"
truncate -s +64M "$tmp/larger/stick.iso" "$tmp/whole/stick.iso"
truncate -s 1G "$tmp/disk.img"
truncate -s 64M "$tmp/bad.img"
bad_sum=$(sha256sum < "$tmp/bad.img")
cp "$tmp/larger/stick.iso" "$tmp/image.iso"
out=$(tool sgdisk -v image.iso 2>&1)
if printf '%s\n' "$out" | grep -q '^Identified 1 problems' && printf '%s\n' "$out" | grep -q '^Problem: The secondary header'; then
	ok "on a stick 64 MiB larger sgdisk -v has one complaint: the backup is not at the end of the stick"
else
	bad "sgdisk -v on a stick 64 MiB larger: $out"
fi

# What the guest says of the stick, /dev/sda: not write-protected, its partitions as the kernel
# reads them, and the two answers of the installer. Of the disks on virtio it may list the first;
# the other is named with the reason, by the command, in the view and when it is asked for (F145).
# The kernel finds a USB disk a second or more after its port, and the system does not wait for
# it: under KVM it is ready first. So it is waited for here, up to its last partition.
guest='i=0; until [ -b /dev/sda3 ] || [ "$i" -ge 300 ]; do i=$((i + 1)); sleep 0.1; done
[ -b /dev/sda3 ] || { echo "no /dev/sda3 after 30 s:"; ls /sys/block /sys/bus/usb/devices; dmesg | grep -i "usb\|scsi\|sd " | tail -n 20; }
cat /sys/block/sda/ro; ls /sys/block/sda | grep -c "^sda"; installer disks 2>/tmp/why | cut -f1 | sort | tr "\n" " "; echo; cat /tmp/why
echo drill > /tmp/p
for d in sda vdb; do /usr/libexec/os/os-data-init --yes --passphrase-file /tmp/p /dev/$d > /tmp/said 2>&1; echo "status $?: $(tail -n 1 /tmp/said)"; done
q() { /usr/libexec/os/os-data-init --is-boot-medium "$1" 2>/dev/null; echo "$1: $?"; }
mknod /tmp/gone b 8 240; q /dev/sda; q /dev/vda; q /dev/vdb; q /tmp/gone
printf "#!/bin/sh\\nexit 2\\n" > /tmp/q; chmod 755 /tmp/q; mount --bind /tmp/q /usr/libexec/os/os-data-init; echo "listed: $(installer disks 2>/dev/null | wc -l)"
umount /usr/libexec/os/os-data-init; installer show unlisted; installer step network; installer disks >/dev/null 2>&1; installer show unlisted
installer disk --disk /dev/vdb --confirm-name vdb 2>&1; installer said; installer show disk; installer disk --disk /dev/vda --confirm-name vda 2>&1; installer show disk'
want="0
3
vda 
installer: vdb (64.0 MiB) cannot be chosen: it cannot be told whether the installer runs from it: sector 1 of /dev/vdb cannot be read
status 1: os-data-init: refusing: /dev/sda looks like the boot medium
status 1: os-data-init: refusing: it cannot be told whether /dev/vdb is the boot medium: sector 1 of /dev/vdb cannot be read; nothing was changed
/dev/sda: 0
/dev/vda: 1
/dev/vdb: 2
/tmp/gone: 2
listed: 0
none
vdb (64.0 MiB): sector 1 of /dev/vdb cannot be read
installer: disk: /dev/vdb cannot be chosen: it cannot be told whether the installer runs from it: sector 1 of /dev/vdb cannot be read
refused: disk: /dev/vdb cannot be chosen: it cannot be told whether the installer runs from it: sector 1 of /dev/vdb cannot be read
none yet
/dev/vda, 1.0 GiB"
for case in "same:no El Torito record" "larger:64 MiB larger, no El Torito record" "whole:64 MiB larger, as dd leaves it"; do
	out=$(IMAGE=$tmp/${case%%:*}/stick.iso ISO_AS_DISK=1 EXTRA_DISK=$tmp/disk.img EXTRA_DISK2=$tmp/bad.img BAD_SECTOR=1 test/run.sh "$guest" < /dev/null) && rc=0 || rc=$?
	if [ "$rc" = 0 ] && [ "$out" = "$want" ] && [ "$(sha256sum < "$tmp/bad.img")" = "$bad_sum" ]; then
		ok "a stick (${case#*:}) starts; the installer offers the blank disk only, os-data-init refuses the stick and a disk whose table cannot be read, and no disk is offered when it cannot be told which one the stick is; the disk that cannot be read is named, with the reason"
	else
		bad "a stick (${case#*:}), test/run.sh ended with $rc: $(printf '%s\n' "$out" | tail -n 40)"
	fi
done
exit "$fail"
