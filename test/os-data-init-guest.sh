# F64: the cases of test/os-data-init.sh that need more than one line in the guest. Runs
# as root in the booted image; test/os-data-init.sh sends this file as the command of one VM
# run, after test/private-install.sh and prefixed with `set -- <part> [<rounds>]`. The disk
# under test is /dev/vda and the passphrase file is /tmp/p, as in the other cases.
#   busy <rounds>   lays the disk out <rounds> times while a background loop keeps opening the
#                   disk and its partitions the way something watching the disk would
#                   (`blockdev --getsize64`, `sgdisk -p`, `blkid` on each partition, a
#                   read-only mount of partition 1 when it is vfat, kept for a tenth of a
#                   second), with three tenths of a second between two passes instead of
#                   seconds: a partition is open or mounted for a third of the time. Whether
#                   a re-read is refused in a given round is a matter of timing. Prints one
#                   `ROUND <n> ok|FAIL` line per round, and under it what os-data-init said
#                   of a re-read it had to ask for.
#   held            partition 1 of the old table is held from the moment the new table is
#                   written, three times over. `released`: by a mount that goes away two
#                   seconds after the last table write - every re-read until then is refused
#                   and the layout must still complete; no timing involved. `mount`, `open`:
#                   by a mount, then by a process that keeps the partition open, neither of
#                   which goes away - the kernel cannot take the new table, and os-data-init
#                   has to say why. Prints its output between `HELD-<how>-BEGIN` and
#                   `HELD-<how>-END rc=<n>`.
#
# What is and is not real here. The table writes (sgdisk), the re-read, the wait for the
# device nodes and mkfs.vfat are the image's own, unchanged. Three commands are wrapped, from
# a directory put first on os-data-init's PATH only:
#   sgdisk      opens the "window" (busy) or takes hold of partition 1 (held), runs the real
#               sgdisk and, after the write of partition 2, starts the release (`released`).
#               os-data-init's first sgdisk call comes after its refusal of a disk that is
#               mounted or in use, which is not what these cases are about.
#   mkfs.vfat   closes the window and waits for a pass of the loop to end, then runs the real
#               mkfs.vfat: a mount held while a partition is formatted is a different
#               failure from the one under test.
#   cryptsetup  exits 97 at once. A round is over when the layout is: the LUKS and ext4 half
#               of os-data-init takes ten seconds a time and is case 3's subject. No recovery
#               key is ever generated in these cases (that happens after luksFormat).
part=${1:-}
rounds=${2:-1}
disk=/dev/vda
name=${disk##*/}
w=/tmp/f64
mkdir -p "$w/bin" "$w/probe" "$w/held"
rm -f "$w/stop" "$w/hold" "$w/holding" "$w/release" "$w/window"

real_sgdisk=$(command -v sgdisk) && real_mkfs=$(command -v mkfs.vfat) || { echo "FAIL - no sgdisk or mkfs.vfat in the image"; exit 1; }
cat > "$w/bin/sgdisk" <<EOF
#!/bin/sh
[ -e $w/hold ] && [ ! -e $w/holding ] && { : > $w/holding; sh $w/hold; }
: > $w/window
$real_sgdisk "\$@"
rc=\$?
# The release must not keep the caller's stdout open: os-data-init reads sgdisk's to its end.
case "\$1 \$2" in
	"-n 2:"*) if [ -e $w/release ]; then (sleep 2; sh $w/release) > /dev/null 2>&1 & fi ;;
esac
exit \$rc
EOF
cat > "$w/bin/mkfs.vfat" <<EOF
#!/bin/sh
rm -f $w/window
flock $w/lock true
exec $real_mkfs "\$@"
EOF
printf '#!/bin/sh\nexit 97\n' > "$w/bin/cryptsetup"
chmod +x "$w/bin/sgdisk" "$w/bin/mkfs.vfat" "$w/bin/cryptsetup"

# The set-up of each layout must not depend on the two races under test, so it goes around
# them the same way: the re-read is asked again until the kernel has the old table, and the
# node is waited for until the device manager is done. That manager runs one process per
# kernel event ("<helper> block"), in no particular order: a `remove` that is handled late
# deletes the node of a partition the kernel has already added again.
helper=$(cat /proc/sys/kernel/hotplug 2>/dev/null || true)
wait_node() {
	k=0
	good=0
	while [ "$k" -lt 100 ]; do
		k=$((k + 1))
		if [ -n "$helper" ] && pgrep -f "^$helper block" >/dev/null 2>&1; then
			good=0
		elif [ -b "$1" ]; then
			good=$((good + 1))
			[ "$good" -ge 2 ] && return 0
		else
			good=0
			# Only where mdev makes the nodes (it does in the image under test).
			case "${helper##*/}" in mdev) mdev -s >/dev/null 2>&1 ;; esac
		fi
		sleep 0.1
	done
	return 1
}

# old_table: what the disk holds before a layout - somebody else's small ESP (64 MiB, vfat)
# and nothing else, so that the kernel's old table and the new one differ: partition 1 has
# another size and there is no partition 2.
old_table() {
	"$real_sgdisk" -o -n 1:0:+64M -t 1:ef00 "$disk" >/dev/null 2>&1 || return 1
	k=0
	until [ "$(cat "/sys/class/block/${name}1/size" 2>/dev/null)" = 131072 ] && [ ! -e "/sys/class/block/${name}2" ]; do
		k=$((k + 1))
		[ "$k" -le 50 ] || return 1
		partprobe "$disk" >/dev/null 2>&1
		sleep 0.1
	done
	wait_node "${disk}1" || return 1
	"$real_mkfs" "${disk}1" >/dev/null 2>&1
}

# state: what the kernel and /dev know of the disk, for the transcript of a failed round.
state() {
	echo "  kernel: $(cd "/sys/block/$name" && for p in "$name"[0-9]*; do [ -e "$p/start" ] && printf '%s(start %s, size %s) ' "$p" "$(cat "$p/start")" "$(cat "$p/size")"; done)"
	echo "  /dev:   $(echo "$disk"[0-9]*)"
	echo "  mounts: $(grep "^$disk" /proc/mounts | tr '\n' ';')"
	echo "  re-read now: $(partprobe "$disk" 2>&1 && echo accepted)"
}

case "$part" in
busy)
	# One pass of the loop holds the lock; the layout's mkfs.vfat and the set-up of the next
	# round take it to keep the loop out of their way.
	opener() {
		while [ ! -e "$w/stop" ]; do
			(
				flock 9
				blockdev --getsize64 "$disk" >/dev/null 2>&1
				"$real_sgdisk" -p "$disk" >/dev/null 2>&1
				for p in "$disk"[0-9]*; do
					[ -b "$p" ] || continue
					info=$(blkid "$p" 2>/dev/null)
					[ "$p" = "${disk}1" ] && [ -e "$w/window" ] || continue
					case "$info" in *'TYPE="vfat"'*) ;; *) continue ;; esac
					if mount -t vfat -o ro,noatime "$p" "$w/probe" 2>/dev/null; then
						printf . >> "$w/mounted"
						sleep 0.1
						umount "$w/probe"
					fi
				done
				printf . >> "$w/passes"
			) 9> "$w/lock"
			# The pause decides how often a re-read is refused. Measured under KVM: 0.02 s,
			# the unchanged script fails 9 rounds of 12; 0.1 s, the fixed one needs 5 to 7
			# re-reads a round, of the 50 it may ask for. 0.3 s leaves that bound far away.
			sleep 0.3
		done
	}
	: > "$w/mounted"; : > "$w/passes"
	opener &
	n=0
	while [ "$n" -lt "$rounds" ]; do
		n=$((n + 1))
		rm -f "$w/window"
		if ! (flock 9; old_table) 9> "$w/lock"; then
			echo "ROUND $n FAIL (set-up: could not write the old table)"; state; continue
		fi
		rc=0
		PATH="$w/bin:$PATH" private_install /usr/libexec/os/os-data-init --yes --passphrase-file /tmp/p "$disk" > "$w/out" 2>&1 || rc=$?
		rm -f "$w/window"
		if [ "$rc" -eq 97 ] && [ -b "${disk}1" ] && [ -b "${disk}2" ] \
			&& [ "$(cat "/sys/class/block/${name}1/size" 2>/dev/null)" = 1048576 ] \
			&& [ -e "/sys/class/block/${name}2/start" ]; then
			echo "ROUND $n ok"
			sed -n 's/^os-data-init: \(the kernel kept .*\)$/  note: \1/p' "$w/out"
		else
			echo "ROUND $n FAIL (os-data-init exit status $rc; 97 is the end of the layout)"
			sed 's/^/  | /' "$w/out"
			state
		fi
	done
	: > "$w/stop"
	wait
	echo "OPENER passes=$(wc -c < "$w/passes") mounts=$(wc -c < "$w/mounted")"
	;;
held)
	for how in released mount open; do
		rm -f "$w/hold" "$w/holding" "$w/release" "$w/window"
		old_table || { echo "FAIL - set-up: could not write the old table"; state; exit 1; }
		case "$how" in
			released)
				echo "mount -t vfat -o ro,noatime ${disk}1 $w/held" > "$w/hold"
				echo "umount $w/held" > "$w/release" ;;
			mount) echo "mount -t vfat -o ro,noatime ${disk}1 $w/held" > "$w/hold" ;;
			open) echo "sleep 300 < ${disk}1 > /dev/null 2>&1 & echo \$! > $w/holder" > "$w/hold" ;;
		esac
		rc=0
		PATH="$w/bin:$PATH" private_install /usr/libexec/os/os-data-init --yes --passphrase-file /tmp/p "$disk" > "$w/out" 2>&1 || rc=$?
		echo "HELD-$how-BEGIN"
		cat "$w/out"
		echo "HELD-$how-END rc=$rc"
		case "$how" in
			released) [ "$rc" -eq 97 ] || state ;;
			mount) umount "$w/held" 2>/dev/null ;;
			open) echo "HELD-open-PID $(cat "$w/holder" 2>/dev/null)"; kill "$(cat "$w/holder" 2>/dev/null)" 2>/dev/null ;;
		esac
	done
	;;
*) echo "FAIL - unknown part: $part"; exit 1 ;;
esac
