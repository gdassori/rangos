#!/bin/sh
# Writes the image of a release over a USB stick and reads all of it back (T11.7, D11.2).
# The one implementation: it is a file of every release, for any Linux, and `rang usb write`
# is this script inside the program (cli/src/usb.rs). See usage() for what it does and needs.
#
# What holds the parts together: the disk is opened once (descriptor 3), and everything is
# written and read through that. As long as it is open the kernel gives the name to no other
# disk, so one that is plugged in after this one was pulled out is never written to. The lock
# on it keeps udev, and so the automounter of a desktop, away until the end. The image is
# opened once too (descriptor 4), and a piece of it is written only from a private copy that
# has the sum the piece had when the whole was checked (take).
set -u
LC_ALL=C
PATH=$PATH:/usr/sbin:/sbin
export LC_ALL PATH
me=${0##*/}
tmp='' disk='' begun='' # begun: a full stop once the disk is written to
# The second line of keys/release/root.pub. Empty in the repository: scripts/release and
# cli/src/usb.rs fill it in.
ROOT_KEY=

usage() {
	cat <<'USAGE'
usage: usb.sh [options] <image.iso> [<disk>]
       rang usb write [options] <image.iso> [<disk>]
Writes the image of a release over the whole of <disk> (/dev/sdb) and reads it
back. All that was on the disk is lost. Without <disk> it lists those it takes.
SHA256SUMS, trust.json and the .minisig of both, from the same release, have to
be beside the image. Nothing is written unless the root key has signed
trust.json, a key named there SHA256SUMS, and the image has the sum in that.
  --key <root.pub>   the root key, for a copy of this script that has none; one
                     that has a key takes no other
  --answer <text>    what you would type at the question; it names the disk
  --force            also a disk of more than 256 GB, or one inside the machine
  --expired          also a release whose key has expired, as an old one's has.
                     A stolen key that was revoked since is then taken too, if
                     an older trust.json is beside the image: only for a release
                     whose day you know from the project itself
Never taken: a disk that is mounted or in use in any other way, one that holds
the running system, a partition, a disk that is too small.
Linux only, as root. It needs minisign, and of the usual tools awk, base64,
blkid, blockdev, cmp, dd (with iflag=direct), flock, od, sha256sum and stat.
Exit status: 0 written, and read back without a difference; 1 nothing was
written; 2 usage error; 4 the disk was written to and is not good.
USAGE
}

say() { echo "$me: $*" >&2; }
die() { say "$*${begun:-; nothing was written}"; exit 1; }
wrong() { say "$* ($me --help)"; exit 2; }

finish() {
	status=$?
	trap '' INT TERM HUP
	[ -z "$tmp" ] || rm -rf "$tmp"
	[ -n "$begun" ] || exit "$status"
	say "$disk was written to and is NOT good: what was on it is lost, and no machine must be started from it. Plug it in again and write it anew"
	exit 4
}
trap finish EXIT
trap 'echo >&2; exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP

# size <bytes>: in the units that are printed on a stick.
size() { awk -v b="$1" 'BEGIN { n = split("B kB MB GB TB", u, " "); for (i = 1; b >= 1000 && i < n; i++) b /= 1000; printf "%.1f %s", b, u[i] }'; }
# text: what a disk says of itself goes to the terminal as plain characters.
text() { tr -cd ' -~\n' | sed 's/  */ /g; s/^ //; s/ $//'; }
read_sys() { cat "$sys/$1" 2>/dev/null; }

# look <device node>: the disk the node leads to, whatever its name is.
look() {
	numbers=$(stat -L -c '0x%t 0x%T' "$1") && sys=$(readlink -f "/sys/dev/block/$((${numbers% *})):$((${numbers#* }))") && [ -d "$sys" ] || return 1
	name=${sys##*/}
	bytes=$(($(read_sys size) * 512))
	seen=$(medium)
}
# medium: of what size it is, and the number the kernel gives to each medium anew (none before Linux 5.15).
medium() { read_sys size; read_sys diskseq || :; }

# nodes: the disk and its partitions, by the kernel's names.
nodes() { echo "$name"; find "$sys" -mindepth 2 -maxdepth 2 -name partition | sed 's|/partition$||; s|.*/||' | sort; }

# uses: who has the disk or a partition of it, a line for each. A LUKS or LVM volume, a RAID
# and the like are "holders"; a loop device is not one, it only names the file it is made of.
uses() {
	for n in $(nodes); do
		awk -v dev="$(cat "/sys/class/block/$n/dev")" -v node="/dev/$n" '{ for (i = 7; i < NF && $i != "-"; i++); if ($3 == dev || $(i + 2) == node) print node " is mounted on " $5 }' /proc/self/mountinfo
		awk -v node="/dev/$n" '$1 == node { print node " is swap space in use" }' /proc/swaps
		for h in "/sys/class/block/$n/holders"/*; do
			[ ! -e "$h" ] || echo "/dev/$n is open as $(cat "$h/dm/name" 2>/dev/null || echo "/dev/${h##*/}") (an encrypted or logical volume, or a RAID)"
		done
		for m in /sys/fs/btrfs/*/devices/"$n"; do
			[ ! -e "$m" ] || echo "/dev/$n is part of a mounted btrfs"
		done
		for l in /sys/block/loop*; do
			[ "$(cat "$l/loop/backing_file" 2>/dev/null)" != "/dev/$n" ] || echo "/dev/$n is open as /dev/${l##*/}"
		done
	done
}

# unfit: why the disk is not taken; nothing if it is.
unfit() {
	if [ -e "$sys/partition" ]; then echo "a partition of /dev/$(basename "${sys%/*}"), not a disk"; return; fi
	case $name in dm-* | md* | sr* | fd* | nbd* | ram* | zram*) echo "not a disk"; return ;; esac
	[ "$(medium)" = "$seen" ] || { echo "not there any more, or has another medium in it"; return; }
	[ "$bytes" -gt 0 ] || { echo "empty: there is no medium in it"; return; }
	[ "$(read_sys ro)" = 0 ] || { echo "write-protected"; return; }
	used=$(uses)
	[ -z "$used" ] || { echo "in use: $used"; return; }
	# On the live medium the system is in memory and its stick is not mounted (D04.12).
	query=/usr/libexec/os/os-data-init
	if [ -x "$query" ]; then
		rc=0
		said=$("$query" --is-boot-medium "/dev/$name" 2>&1) || rc=$?
		case $rc in
			# Every copy of an image has the same numbers in it, so nobody can tell them apart.
			0) echo "what this system was started from, or has the same image on it, whole or in part. If it is another disk, write it from another system, or overwrite the old image with zeros first"; return ;;
			1) ;;
			*) echo "perhaps what this system was started from: $said"; return ;;
		esac
	fi
	# Of a loop device that has no partitions the kernel does not say whether it is in use (free).
	[ "$(read_sys loop/partscan)" != 0 ] || { echo "a loop device made without partitions, of which nobody can tell whether it is in use: make it with losetup -P"; return; }
	# Its partition table counts in sectors of 512 bytes: no machine would start from it.
	[ "$(read_sys queue/logical_block_size)" = 512 ] || { echo "a disk whose sectors are not of 512 bytes, which the image is not made for"; return; }
	[ -z "$force" ] || return
	[ "$bytes" -le 256000000000 ] || { echo "larger than a stick usually is, $(size "$bytes"); --force takes it all the same"; return; }
	case $sys in */usb[0-9]* | */loop[0-9]*) return ;; esac
	[ "$(read_sys removable)" = 1 ] || [ "$(read_sys device/type)" = SD ] || echo "a disk inside the machine; --force takes it all the same"
}

# describe: which disk it is, and what is on it.
describe() {
	model=$(echo "$(read_sys device/vendor | grep -v '^0x') $(read_sys device/model || read_sys device/name || read_sys loop/backing_file)" | text)
	# The serial number is that of the disk or, on USB, of the device it is in.
	serial='' dir=$sys
	while [ "$dir" != /sys ] && [ -n "$dir" ]; do
		serial=$(cat "$dir/serial" "$dir/device/serial" 2>/dev/null | text)
		[ -z "$serial" ] && [ ! -e "$dir/idVendor" ] || break
		dir=${dir%/*}
	done
	echo "/dev/$name: ${model:-no model}, $(size "$bytes"), ${serial:+serial number }${serial:-no serial number known}"
	for n in $(nodes); do
		has=$(blkid "/dev/$n" 2>/dev/null | sed 's/^[^:]*: *//' | text)
		[ "$n" = "$name" ] && [ -z "$has" ] ||
			echo "    $n: $(size $(($(cat "/sys/class/block/$n/size") * 512))) ${has:-(nothing known on it)}"
	done
}

# signed <key> <file>: is <file> in $tmp signed by it? What minisign says is added to $tmp/said.
signed() { minisign -V -P "$1" -m "$tmp/$2" >> "$tmp/said" 2>&1; }
said() { sed "s|$tmp/||g" "$tmp/said" | text | tr '\n' ' '; }
digits() { printf %s "$1" | tr -cd 0-9; }

# check_release: the signatures, from the root key down to the sum of the image ($wanted).
check_release() {
	for f in SHA256SUMS SHA256SUMS.minisig trust.json trust.json.minisig; do
		cat "$(dirname "$iso")/$f" > "$tmp/$f" 2>/dev/null || die "there is no $f beside $iso: it is a file of the same release"
	done
	signed "$ROOT_KEY" trust.json || die "trust.json is not signed by the root key: $(said)"
	: > "$tmp/said"
	bundle=$(tr -d ' \t\r\n' < "$tmp/trust.json")
	case $bundle in *'"schema":1'[,\}]*) ;; *) bundle= ;; esac
	case $bundle in *'"revoked":['*']'*) ;; *) die "trust.json has another form than this script knows: it takes a newer one" ;; esac
	revoked=${bundle#*'"revoked":['}
	revoked=${revoked%%]*}
	value() { printf '%s\n' "$2" | sed -n "s/.*\"$1\":\"\([^\"]*\)\".*/\1/p"; }
	id=''
	for entry in $(printf '%s\n' "$bundle" | tr '{}' '\n' | grep '"public_key":'); do
		key=$(value public_key "$entry")
		signed "$key" SHA256SUMS || continue
		# The number of a key is in the key, its bytes in reverse.
		id=$(printf %s "$key" | base64 -d | od -An -tx1 -j2 -N8 | awk '{ for (i = NF; i > 0; i--) printf "%s", toupper($i) }')
		break
	done
	[ "${#id}" -eq 16 ] || die "SHA256SUMS is not signed by a key trust.json names: $(said)"
	case $revoked in *"$id"*) die "the key that signed this release, $id, is revoked: do not use the image" ;; esac
	now=$(date -u +%Y%m%d%H%M%S)
	for date in "$(value not_after "$entry")" "$(value valid_until "$bundle")"; do
		[ "$(digits "$date" | wc -c)" -eq 14 ] || die "trust.json has a date that is none: $date"
		[ -n "$expired" ] || [ "$(digits "$date")" -gt "$now" ] ||
			die "the key of this release was good until $date only. That is as it should be for a release published before that day, and no other: ask the project, not the place you have it from, when it was, then give --expired"
	done
	wanted=
	while read -r sum file; do [ "$file" != "${iso##*/}" ] || wanted=$sum; done < "$tmp/SHA256SUMS"
	[ -n "$wanted" ] || die "SHA256SUMS has no ${iso##*/}: the image must have the name it has in the release"
	say "SHA256SUMS is signed ($(sed -n 's/^Trusted comment: //p' "$tmp/said" | text)); the sum of ${iso##*/} ..."
	# The sum of each piece is kept, for the writing: what is in $tmp/piece is part of both sums.
	at=0
	: > "$tmp/pieces"
	whole=$(while [ "$at" -lt "$mib" ]; do
		take "$at" >> "$tmp/pieces" && cat "$tmp/piece" || exit
		at=$((at + 16))
	done | sha256sum | cut -d' ' -f1)
	[ "$(wc -l < "$tmp/pieces")" -eq $(((mib + 15) / 16)) ] || die "${iso##*/} cannot be read, or there is no room for 16 MiB of it in $tmp: $(said)"
	[ "$whole" = "$wanted" ] && [ "$(awk '{ n += $2 } END { printf "%.0f", n }' "$tmp/pieces")" = "$length" ] ||
		die "${iso##*/} is not the file SHA256SUMS names: it is damaged, or not whole, or another"
}

# take <MiB>: the piece of the image from there, 16 MiB or what is left, into $tmp/piece. Says its SHA-256 and length.
take() { dd if=/proc/self/fd/4 of="$tmp/piece" bs=1M skip="$1" count=16 2>"$tmp/said" && echo "$(sha256sum < "$tmp/piece" | cut -d' ' -f1) $(wc -c < "$tmp/piece")"; }

# free: nobody has it, as far as can be seen here, and as the kernel says, which also knows of
# other mount namespaces and of the disks of a ZFS pool. Its partition table is read
# again for that, and nothing written. Any other error than "busy" is no yes either.
free() {
	why=$(unfit)
	[ -n "$why" ] || kernel=$(blockdev --rereadpt /proc/self/fd/3 2>&1) || case $kernel in
		*busy*) why="in use: the kernel says so, not by whom" ;;
		*) why="perhaps in use: the kernel does not say ($kernel)" ;;
	esac
	[ -z "$why" ] || die "$disk is $why"
}

progress() { [ ! -t 2 ] || printf '\r%s: %s %s of %s MiB ' "$me" "$1" "$(($2 < mib ? $2 : mib))" "$mib" >&2; }
gone() { [ -e "$sys" ] || echo ": it was pulled out"; }

# read_back: the image as it is on the disk, past the memory of the kernel (O_DIRECT).
read_back() {
	at=0
	while [ "$at" -lt "$mib" ]; do
		dd if=/proc/self/fd/3 bs=1M skip="$at" count=16 iflag=direct 2>/dev/null || return
		at=$((at + 16))
		progress read "$at"
	done | head -c "$length"
}

iso='' key_file='' answer='' force='' expired=''
while [ $# -gt 0 ]; do
	case $1 in
		--help) usage; exit 0 ;;
		--force) force=1 ;;
		--expired) expired=1 ;;
		--key | --answer)
			[ $# -ge 2 ] || wrong "$1 needs a word after it"
			case $1 in --key) key_file=$2 ;; *) answer=$2 ;; esac
			shift ;;
		-*) wrong "unknown option: $1" ;;
		*) if [ -z "$iso" ]; then iso=$1; elif [ -z "$disk" ]; then disk=$1; else wrong "one image and one disk, not also $1"; fi ;;
	esac
	shift
done
[ -n "$iso" ] || wrong "which image?"
[ "$(uname -s)" = Linux ] || die "this works on Linux only. Elsewhere check the image with minisign and a SHA-256 program, and write it with dd or a program for that"
[ "$(id -u)" -eq 0 ] || die "only root can write to a disk: run it with doas or sudo"

if [ -z "$disk" ]; then
	echo "Disks that can be written to (name one after the image):"
	for n in /sys/block/*; do
		if look "/dev/${n##*/}" 2>/dev/null && [ -z "$(unfit)" ]; then describe; fi
	done
	exit 2
fi

for t in awk base64 blkid blockdev cmp dd flock od sha256sum stat; do
	command -v "$t" >/dev/null || die "there is no $t here"
done
command -v minisign >/dev/null || die "there is no minisign here, and without it nobody can tell whose image this is. The package has that name (ao add minisign, or your own package manager)"
if [ -n "$key_file" ]; then
	key=$(sed -n 2p "$key_file") || die "cannot read $key_file"
	[ -z "$ROOT_KEY" ] || [ "$key" = "$ROOT_KEY" ] || die "$key_file is another root key than the one in this script, which takes no other"
	ROOT_KEY=$key
fi
[ -n "$ROOT_KEY" ] || die "this copy of the script has no root key in it: give --key <root.pub>, the file keys/release/root.pub of the project's repository"
[ -f "$iso" ] || die "there is no file $iso"
command exec 4<"$iso" || die "$iso cannot be read"
length=$(($(wc -c < /proc/self/fd/4)))
mib=$(((length + 1048575) / 1048576))

[ -b "$disk" ] || die "$disk is not a disk"
command exec 3<>"$disk" || die "$disk cannot be opened"
look /proc/self/fd/3 && [ "$(stat -L -c %t:%T "/dev/$name")" = "$(stat -L -c %t:%T /proc/self/fd/3)" ] || die "the kernel has no disk of this name: $disk"
i=0
until flock -n 3; do
	i=$((i + 1))
	[ "$i" -lt 10 ] || die "$disk is locked by another program"
	sleep 1
done
free
[ "$bytes" -ge "$length" ] || die "$disk is too small: $(size "$bytes"), and the image has $(size "$length")"
dd if=/proc/self/fd/3 of=/dev/null bs=1M count=1 iflag=direct 2>/dev/null || die "$disk cannot be read, or this dd has no iflag=direct"

tmp=$(mktemp -d) || die "no temporary directory"
check_release
echo "The image is right. This is the disk that will be written over:"
describe
phrase="erase $name $(size "$bytes")"
if [ -z "$answer" ]; then
	[ -t 0 ] || die "there is no terminal to ask on: --answer \"$phrase\" is the yes to this disk"
	printf 'Everything on it will be lost. To go on, type the words "%s": ' "$phrase"
	read -r answer || echo
fi
[ "$answer" = "$phrase" ] || die "that was not \"$phrase\""

free
at=0
while [ "$at" -lt "$mib" ]; do
	[ "$(take "$at")" = "$(sed -n $((at / 16 + 1))p "$tmp/pieces")" ] ||
		die "${iso##*/} is not what it was when it was checked: the piece from MiB $at on is another now, or cannot be read, and was not written"
	begun=.
	dd bs=1M conv=fsync <"$tmp/piece" >&3 2>"$tmp/said" || die "writing failed after $at of $mib MiB$(gone): $(said)"
	at=$((at + 16))
	progress written "$at"
done
if [ "$(read_back | sha256sum | cut -d' ' -f1)" != "$wanted" ]; then
	[ ! -t 2 ] || echo >&2
	place=$(read_back 2>/dev/null | cmp -n "$length" - /proc/self/fd/4 2>&1)
	byte=$(printf '%s\n' "$place" | sed -n 's/.*differ: [a-z]* \([0-9]*\).*/\1/p')
	if [ -n "$byte" ]; then die "$disk has not what was written to it: the first difference is at byte $byte, in MiB $(((byte - 1) / 1048576 + 1)) of $mib"
	elif [ -n "$place" ]; then die "$disk cannot be read to the end of the image$(gone): $place"
	else die "$disk gives other bytes each time it is read, or the image was changed meanwhile"; fi
fi
begun=
progress read "$mib"
[ ! -t 2 ] || echo >&2
echo "$disk has the image, all $length bytes of it, read back and compared with the signed sum. It can be pulled out now."
