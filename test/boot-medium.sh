#!/bin/sh
# F141: whether a disk is the medium the system was booted from has three answers, and
# os-data-init erases a disk on one of them only: 1, it was looked at completely and is not. On
# 0, it is, and on 2, it cannot be told, nothing is written: the disk is compared before and
# after. Both ways to find out are gone through, by the EFI variable LoaderDevicePartUUID and
# by looking into the partitions, each with the disks people install on (blank, an MBR, a
# foreign or a damaged GPT, a foreign FAT: a plain 1, or nobody could) and with everything that
# can fail on the way.
#
# No virtual machine and no disk, as in test/installer-run.sh: the script runs in a container of
# the image's own Alpine branch (the same busybox) on device nodes without a driver behind them.
# dd, blockdev, blkid and mount are stand-ins that take files in place of those nodes, and
# fail where a case says so; what fails how on a real disk was looked up in a guest, with
# QEMU's blkdebug (test/usb-stick.sh has one such disk).
#
# Usage: test/boot-medium.sh [<overlay directory>]   (default: overlay/ of this checkout)
set -u

if [ -z "${BOOT_MEDIUM_FIXTURE:-}" ]; then
	set -e
	TESTDIR=$(cd "$(dirname "$0")" && pwd)
	ROOT=$(dirname "$TESTDIR")
	. "$ROOT/recipe.conf"
	src=$(cd "${1:-$ROOT/overlay}" && pwd)
	exec docker run --rm --network none -e BOOT_MEDIUM_FIXTURE=1 -v "$src":/src:ro \
		-v "$TESTDIR/boot-medium.sh":/boot-medium.sh:ro "alpine:${ALPINE_BRANCH#v}" sh /boot-medium.sh
fi

# ---- in the container ----
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
C=/fix/case # what belongs to one case; it is made anew for each
S=$C/sys/class/block/vdq
VAR=$C/sys/firmware/efi/efivars/LoaderDevicePartUUID-4a67b082-0a4c-41cf-b6c7-440b29bb8c4f
mkdir -p /fix /stub /run/p
printf 'ID=testos\nPRETTY_NAME="Test"\n' > /etc/os-release
sed -e "s#/sys/#$C/sys/#g" /src/usr/libexec/os/os-data-init > /fix/os-data-init
for n in 0 1 2; do mknod "/dev/vdq${n#0}" b 240 "$n" || exit 1; done

# In $C: vdq, vdq1, vdq2, what the nodes hold. bad: "<node> <sector>", a sector that cannot be
# read. short: a read that ends early says nothing. late: a read that has every byte fails.
# cut: a file whose name has this in it cannot be read to its end. fs/<node>: what is on a FAT
# filesystem. complaint: what the kernel says when one is looked at. stub: programs that fail.
cat > /stub/stand-in <<'STUB'
#!/bin/sh
C=/fix/case
me=${0##*/}
for last in "$@"; do :; done
file() { case $1 in /dev/vdq*) echo "$C/${1##*/}" ;; *) echo "$1" ;; esac; }
case $me in
	blockdev) if [ "$1" = --getss ]; then echo 512; else stat -c %s "$(file "$last")"; fi ;;
	blkid) exec busybox blkid "$(file "$last")" ;;
	dmesg) busybox cat $C/dmesg ;;
	dd)
		in='' out=/dev/stdout bs=512 skip=0 count=0
		for a in "$@"; do case $a in if=*) in=${a#if=} ;; of=*) out=${a#of=} ;; bs=* | skip=* | count=*) eval "$a" ;; esac; done
		start=$((skip * bs)) length=$((count * bs)) rc=0
		while read -r node sector; do
			at=$((sector * 512 - start))
			if [ "$node" = "$in" ] && [ "$at" -ge 0 ] && [ "$at" -lt "$length" ]; then length=$at rc=1; fi
		done < $C/bad
		[ ! -e $C/short ] || rc=0
		tail -c "+$((start + 1))" "$(file "$in")" 2> /dev/null | head -c "$length" > "$out"
		[ ! -e $C/late ] || rc=1
		exit $rc ;;
	cat)
		busybox cat "$@" || exit
		if [ -s $C/cut ]; then case $last in *"$(busybox cat $C/cut)"*) exit 1 ;; esac; fi ;;
	mount)
		case "$*" in
			*efivarfs*) exit 1 ;;
			*vfat*) for node; do case $node in /dev/vdq*) break ;; esac; done
				cp -R "$C/fs/${node##*/}/." "$last"; busybox cat $C/complaint >> $C/dmesg ;;
		esac ;;
	umount) rm -rf "${last:?}/EFI" ;;
	sgdisk)
		# Before F141 the table was read with it, and it ends with 0 when it cannot read one.
		case $1 in
			-p) [ -s $C/bad ] || echo "   1  2048  4095  1024.0 KiB  EF00" ;;
			-i) echo "Partition unique GUID: $(busybox cat $C/guid)" ;;
			*) printf ERASED | busybox dd of=$C/vdq conv=notrunc 2> /dev/null; exit 1 ;; # the first write, and the end
		esac ;;
esac
STUB
chmod 755 /stub/stand-in
for n in blockdev blkid dmesg dd cat mount umount sgdisk modprobe; do ln -s stand-in "/stub/$n"; done
export PATH=$C/stub:/stub:/usr/sbin:/usr/bin:/sbin:/bin TMPDIR=$C/tmp

G=71214627-bf75-4242-88c2-b6a7c8b99dcf
OTHER=0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f9
hex() { printf "$(printf %s "$1" | sed 's/../\\x&/g')"; }
put() { busybox dd of="$1" bs=512 seek="$2" conv=notrunc 2> /dev/null; }
# gpt <GUID>: a GPT on the disk (4096 sectors) whose one partition has it. The sums are left 0.
gpt() {
	echo "$1" > $C/guid
	guid=$(printf %s "$1" | sed 's/^\(..\)\(..\)\(..\)\(..\)-\(..\)\(..\)-\(..\)\(..\)-/\4\3\2\1\6\5\8\7/; s/-//')
	for t in "1 0200" "4095 df0f"; do # the header, and where the entries are: 2 and 4063
		hex "4546492050415254000001005c000000$(printf '%0112d' 0)${t#* }0000000000008000000080000000" | put $C/vdq "${t% *}"
	done
	for at in 2 4063; do hex "28732ac11ff8d211ba4b00a0c93ec93b$guid" | put $C/vdq "$at"; done
}
zero() { head -c 512 /dev/zero | put $C/vdq "$1"; }
noise() { head -c 512 /dev/urandom | put $C/vdq "$1"; }
variable() { mkdir -p "${VAR%/*}"; { printf '\006\000\000\000'; printf %s "$1" | tr 'a-f' 'A-F' | sed 's/./&\n/g' | tr '\n' '\000'; printf '\000\000'; } > "$VAR"; }
fat() { mkfs.vfat "$C/vdq$1" > /dev/null 2>&1 || bad "mkfs.vfat"; }
loader() { mkdir -p "$C/fs/vdq$1/EFI/BOOT"; printf 'MZ\nID=%s\n' "$2" > "$C/fs/vdq$1/EFI/BOOT/BOOTX64.EFI"; }
broken() { printf '#!/bin/sh\nexit 1\n' > "$C/stub/$1"; chmod 755 "$C/stub/$1"; }
# A disk with two partitions with nothing on them, and a system started without the variable.
fresh() {
	rm -rf /fix/case
	mkdir -p $S/vdq1 $S/vdq2 $C/fs/vdq1 $C/fs/vdq2 $C/tmp $C/stub
	echo 1 > $S/vdq1/partition; echo 2 > $S/vdq2/partition
	for n in bad dmesg complaint guid; do : > $C/$n; done
	for n in vdq vdq1 vdq2; do head -c 2097152 /dev/zero > $C/$n; done
}
start() { fresh; variable $G; }

# answer <status> <what> [<text of the reason>]: what the query says, and what the way that erases does.
head -c 12 /dev/urandom | base64 | tr -d '\n' > /fix/pass
answer() {
	want=$1 what=$2 why=${3:-}
	rc=0; said=$(sh /fix/os-data-init --is-boot-medium /dev/vdq 2>&1) || rc=$?
	before=$(sha256sum < $C/vdq)
	erc=0; esaid=$(sh /fix/os-data-init --yes --passphrase-file /fix/pass /dev/vdq 2>&1) || erc=$?
	if [ "$before" = "$(sha256sum < $C/vdq)" ]; then written=no; else written=yes; fi
	good=1
	[ "$rc" -eq "$want" ] && [ "$erc" -eq 1 ] || good=
	case $want in
		0) case $written$esaid in no*"refusing: /dev/vdq looks like the boot medium") ;; *) good= ;; esac ;;
		1) [ "$written" = yes ] || good= ;;
		2) case $said in *"cannot be told"*"$why"*) ;; *) good= ;; esac
			case $written$esaid in no*"refusing: "*"cannot be told"*"$why"*"; nothing was changed") ;; *) good= ;; esac ;;
	esac
	# A refusal leaves nothing behind; the run that went on was stopped at its first write.
	left=$(find $C/tmp -type d | tail -n +2 | wc -l)
	[ "$left" -eq 0 ] || good=
	case $want in 0) text="it is, refused" ;; 1) text="it is not, goes on" ;; *) text="cannot be told, refused" ;; esac
	if [ -n "$good" ]; then ok "$what: $want, $text${why:+ ($why)}"
	else bad "$what: wanted $want, got $rc ($said); erasing: written $written, status $erc ($(printf '%s\n' "$esaid" | tail -n 1)); directories left: $left"; fi
}

echo "== the variable names the partition"
start; answer 1 "a blank disk"
start; gpt $G; answer 0 "the partition is in the GPT"
start; gpt $G; zero 1; answer 0 "only the backup of the GPT is left, and has it"
start; gpt $G; noise 3; noise 4095; answer 0 "the GPT is damaged, and has it"
start; gpt $OTHER; answer 1 "a foreign GPT"
start; gpt $OTHER; noise 1; answer 1 "a foreign GPT, its main header overwritten"
start; gpt $OTHER; noise 2; noise 4063; answer 1 "a foreign GPT, its entries overwritten"
start; gpt $OTHER; { printf 'EFI PART'; head -c 504 /dev/urandom; } | put $C/vdq 1; answer 1 "a foreign GPT, its header full of noise"
start; for n in 0 1 2 4095; do noise $n; done; answer 1 "noise"
start; { head -c 510 /dev/urandom; printf '\125\252'; } | put $C/vdq 0; answer 1 "an MBR"
start; gpt $OTHER; echo "/dev/vdq1 0" > $C/bad; answer 1 "a foreign GPT, a partition cannot be read (it does not matter here)"
for sector in 1 2 33 4063 4094 4095; do
	start; gpt $OTHER; echo "/dev/vdq $sector" > $C/bad; answer 2 "a foreign GPT, sector $sector cannot be read" "/dev/vdq cannot be read"
done
start; gpt $OTHER; echo "/dev/vdq 2" > $C/bad; : > $C/short; answer 2 "a read that ends early and says nothing" "cannot be read"
start; gpt $OTHER; : > $C/late; answer 2 "a read that has every byte and ends with an error" "cannot be read"
start; gpt $G; echo "/dev/vdq 1" > $C/bad; answer 0 "the main table cannot be read, the backup has the partition"
start; gpt $G; echo "/dev/vdq 4095" > $C/bad; answer 0 "the backup cannot be read, the main table has the partition"
start; gpt $OTHER; broken blockdev; answer 2 "blockdev fails" "size"
start; gpt $OTHER; broken od; answer 2 "od fails" "cannot be read"
start; gpt $OTHER; echo LoaderDevice > $C/cut; answer 2 "the variable cannot be read" "LoaderDevicePartUUID"
start; gpt $OTHER; : > "$VAR"; answer 2 "the variable is empty" "LoaderDevicePartUUID"
start; gpt $OTHER; variable "${G%??}"; answer 2 "the variable is cut short" "LoaderDevicePartUUID"

echo "== there is no variable: the partitions are looked into"
fresh; answer 1 "a disk with nothing on it"
fresh; rm -r $S/vdq1 $S/vdq2; answer 1 "a blank disk without partitions"
fresh; gpt $OTHER; fat 1; answer 1 "a FAT without a boot loader"
fresh; gpt $OTHER; fat 1; loader 1 otheros; answer 1 "a FAT with the boot loader of another system"
fresh; gpt $OTHER; fat 1; loader 1 otheros; echo "[ 1.0] FAT-fs (vdq1): Directory bread(block 9) failed" > $C/dmesg
answer 1 "the same, and an earlier disk of that name had errors"
fresh; gpt $OTHER; fat 1; echo "[ 1.0] FAT-fs (vdq1): Volume was not properly unmounted. Some data may be corrupt. Please run fsck." > $C/complaint
answer 1 "a FAT that was not unmounted"
fresh; gpt $OTHER; fat 2; loader 2 testos; answer 0 "a FAT with this product's boot loader"
fresh; { head -c 32768 /dev/zero; printf '\001CD001\001'; } | put $C/vdq 0; answer 0 "an ISO 9660 filesystem on the disk"
fresh; echo "/dev/vdq 1" > $C/bad; answer 2 "the partition table cannot be read" "sector 1"
fresh; echo "/dev/vdq1 0" > $C/bad; answer 2 "partition 1 cannot be read" "/dev/vdq1 cannot be read"
fresh; echo "/dev/vdq2 70" > $C/bad; answer 2 "partition 2 cannot be read, from its sector 70" "/dev/vdq2 cannot be read"
fresh; fat 1; broken blkid; answer 2 "blkid fails" "cannot be read"
fresh; fat 1; broken truncate; answer 2 "truncate fails" "cannot be read"
fresh; fat 1; broken mount; answer 2 "a FAT that cannot be mounted" "cannot be mounted"
fresh; fat 1; broken dmesg; answer 2 "dmesg fails" "FAT"
fresh; fat 1; loader 1 otheros; echo BOOTX64 > $C/cut; answer 2 "a boot loader that cannot be read to its end" "to its end"
fresh; fat 1; echo "[ 9.0] FAT-fs (vdq1): Directory bread(block 9) failed" > $C/complaint
answer 2 "a directory that cannot be read, which looks empty" "damaged or cannot be read"
fresh; mkdir $S/vdq3; echo 3 > $S/vdq3/partition; answer 2 "a partition of the kernel's that is not in /dev" "/dev/vdq3 cannot be read"
fresh; echo "/dev/vdq1 0" > $C/bad; fat 2; loader 2 testos; answer 0 "partition 1 cannot be read, partition 2 has the boot loader"
fresh; echo "/dev/vdq 4095" > $C/bad; fat 2; loader 2 testos; answer 0 "the table cannot be read, partition 2 has the boot loader"
fresh; fat 1; loader 1 testos; echo BOOTX64 > $C/cut; answer 0 "this product's boot loader, not read to its end"
fresh; fat 1; loader 1 otheros; echo "/dev/vdq2 0" > $C/bad; answer 2 "another system in partition 1, partition 2 cannot be read" "/dev/vdq2 cannot be read"

if [ "$fail" -eq 0 ]; then echo "boot-medium.sh: all checks passed"; else echo "boot-medium.sh: FAILURES above" >&2; fi
exit "$fail"
