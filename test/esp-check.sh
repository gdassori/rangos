#!/bin/sh
# F93: templates/esp-check, the check of the EFI system partition at boot: what it does with each
# answer of fsck.vfat, what it says, and what is on the partition afterwards. No virtual machine:
# a container of the image's own Alpine branch, in which a directory is the partition, mount and
# umount copy it, and fsck.vfat is a stand-in that answers what the real one (4.2) was seen to
# answer about real damage, and does to the directory what the real one did. The real one, a real
# partition and the boots before and after are test/esp-boot.sh's.
#
# Usage: test/esp-check.sh
set -u

if [ -z "${ESP_CHECK_FIXTURE:-}" ]; then
	set -e
	TESTDIR=$(cd "$(dirname "$0")" && pwd)
	ROOT=$(dirname "$TESTDIR")
	. "$ROOT/recipe.conf"
	exec docker run --rm --network none --tmpfs /var/lib/boot-image:size=128k -e ESP_CHECK_FIXTURE=1 \
		-v "$ROOT/templates/esp-check":/esp-check:ro -v "$TESTDIR/esp-check.sh":/test.sh:ro \
		"alpine:${ALPINE_BRANCH#v}" sh /test.sh
fi

# ---- in the container ----
# What follows empties /boot/efi and /var/lib/boot-image: never on a machine.
if [ ! -e /.dockerenv ] || [ "$0" != /test.sh ]; then echo "this part runs only in its container" >&2; exit 2; fi
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
is() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1: '$3', not '$2'"; fi; }
D=/fix/part
KEEP=/var/lib/boot-image/esp
mkdir -p /fix /stub /boot/efi /usr/libexec/os
printf 'UUID=x\t/\text4\trw\t0 1\nUUID=AB-CD\t/boot/efi\tvfat\trw,relatime\t0 0\n' > /etc/fstab

cat > /stub/findfs <<'STUB'
#!/bin/sh
[ "$1" = UUID=AB-CD ] && [ ! -e /fix/no-disk ] && echo /fix/part
STUB
cat > /stub/mount <<'STUB'
#!/bin/sh
[ ! -e /fix/mounted ] && [ ! -e /fix/no-mount ] || exit 1
case "$*" in "-t vfat -o ro,tz=UTC /fix/part /boot/efi") echo ro > /fix/mounted ;; "-t vfat -o rw,tz=UTC /fix/part /boot/efi") echo rw > /fix/mounted ;; *) exit 1 ;; esac
echo "/fix/part /boot/efi vfat rw 0 0" >> /fix/mounts
cp -Rp /fix/part/. /boot/efi/
STUB
cat > /stub/umount <<'STUB'
#!/bin/sh
[ -e /fix/mounted ] || exit 1
if [ "$(cat /fix/mounted)" = rw ]; then find /fix/part -mindepth 1 -delete; cp -Rp /boot/efi/. /fix/part/; fi
find /boot/efi -mindepth 1 -delete
unlink /fix/mounted
echo "/dev/mapper/x / ext4 rw 0 0" > /fix/mounts
STUB
# What is on the disk of the system is what the last sync that worked found there.
cat > /stub/sync <<'STUB'
#!/bin/sh
case $2 in /var/lib/boot-image*) busybox rm -rf /fix/disk; busybox cp -Rp /var/lib/boot-image /fix/disk ;; esac
STUB
# A file with the word UNREADABLE in it is one the kernel cannot read to its end.
for p in cp cat; do cat > /stub/$p <<STUB
#!/bin/sh
for f in "\$@"; do case \$f in /boot/efi/*) if grep -qs UNREADABLE "\$f"; then echo "$p: read error: I/O error" >&2; exit 1; fi ;; esac; done
exec /bin/busybox $p "\$@"
STUB
done
# -n: the answer and its status, once per line of /fix/answers. -p: what the real one does.
cat > /stub/fsck.vfat <<'STUB'
#!/bin/sh
echo "$1 $2" >> /fix/calls
[ "$2" = /fix/part ] || exit 2
if [ "$1" = -p ]; then
	[ ! -e /fix/mounted ] || echo "repaired while it was mounted" >> /fix/wrong
	# Of a repair that touches a file: the copies have to be on the disk, all of them.
	if [ -s /fix/whole ]; then
		if [ ! -f /fix/disk/esp/finished ] || ! (cd /fix/disk/esp && busybox sha256sum -c /fix/whole > /dev/null 2>&1); then
			echo "repaired without copies" >> /fix/wrong
		fi
	fi
	[ ! -e /fix/repair ] || sh /fix/repair; : > /fix/repaired; exit 1; fi
if [ -e /fix/repaired ]; then a=/fix/after; else a=/fix/before; fi
echo "fsck.fat 4.2 (2021-01-31)"
[ ! -s $a ] || { cat $a; echo; echo "Leaving filesystem unchanged."; }
echo "/fix/part: 10 files, 18367/130811 clusters"
[ ! -s $a ]
STUB
cat > /usr/libexec/os/boot-image <<'STUB'
#!/bin/sh
[ -e /fix/mounted ] && [ ! -e /fix/no-image ] || { echo "boot-image: cannot"; exit 1; }
mkdir -p /boot/efi/Alpine; echo "made again" > /boot/efi/Alpine/linux-lts.efi
STUB
# Between the program and each tool: $FAIL is "<tool> <number of the call>", the one that fails
# without doing anything; $KILL the same, where the power goes instead.
cat > /fix-step <<'STUB'
#!/bin/sh
me=${0##*/}
echo "$me" >> /fix/steps
n=$(busybox grep -cx "$me" /fix/steps)
if [ "${FAIL:-}" = "$me $n" ]; then echo x > /fix/hit; exit 2; fi
if [ "${KILL:-}" = "$me $n" ]; then echo x > /fix/hit; kill -9 "$(cat /fix/pid)"; exit 9; fi
if [ -x "/stub/$me" ]; then PATH=/stub:/usr/sbin:/usr/bin:/sbin:/bin exec "/stub/$me" "$@"; fi
exec busybox "$me" "$@"
STUB
chmod 755 /fix-step /stub/* /usr/libexec/os/boot-image
TOOLS="awk cat cmp cp findfs fsck.vfat grep mkdir mount mv rm stat sync umount"
mkdir /step
for t in $TOOLS; do ln -s /fix-step /step/$t; done
sed -e 's#^LOG=.*#LOG=/fix/log#' -e 's#^MOUNTS=.*#MOUNTS=/fix/mounts#' -e 's#@PRODUCT_ID@#prod#g' -e '2i echo $$ > /fix/pid' /esp-check > /ec

# fresh: a partition with two boot images and the loader, in order.
fresh() {
	find /fix -mindepth 1 -delete
	find /var/lib/boot-image /boot/efi -mindepth 1 -delete
	mkdir -p $D/Alpine $D/EFI/BOOT $D/EFI/systemd $D/loader/entries
	echo "image of the kernel in use" > $D/Alpine/linux-lts.efi
	echo "image of the kernel before" > $D/Alpine/linux-lts.efi.bak
	echo loader | tee $D/EFI/BOOT/BOOTX64.EFI > $D/EFI/systemd/systemd-bootx64.efi
	echo conf > $D/loader/loader.conf
	echo "entry before" > $D/loader/entries/prod-previous.conf
	echo entry > $D/loader/entries/prod.conf
	find $D -exec touch -d "2026-01-01 10:00:00" {} +
	echo "/dev/mapper/x / ext4 rw 0 0" > /fix/mounts
	: > /fix/before; : > /fix/after; : > /fix/calls
}
run() { : > /fix/steps; out=$(PATH=/step:$PATH sh /ec 2>&1 < /dev/null); rc=$?; }
now() { cat $D/Alpine/linux-lts.efi 2>/dev/null; }
later() { touch -d "2026-02-02 10:00:00" "$@"; }
bak() { cat $D/Alpine/linux-lts.efi.bak 2>/dev/null; }
calls() { sed 's# /fix/part##' /fix/calls | tr '\n' ' '; }
said() { printf '%s\n' "$out" | grep -qxF -- "esp-check: $1" && grep -qxF -- "<5>esp-check: $1" /fix/log; }
tells() { if said "$2"; then ok "$1"; else bad "$1; it said: $out"; fi; }
left() { find /var/lib/boot-image -mindepth 1 | wc -l; }
sums() { (cd "${1:-$D}" && find . -type f ! -name finished -exec sha256sum {} + | sort); }

fresh; before=$(sums); run
is "a clean partition: status 0, not a word, one look, no copy" "0||-n |0" "$rc|$out|$(calls)|$(left)"
is "and no file of it is touched" "$before" "$(sums)"

dirty='There are differences between boot sector and its backup.
This is mostly harmless. Differences: (offset:original/backup)
  65:01/00
  Not automatically fixing this.
Dirty bit is set. Fs was not properly unmounted and some data may be corrupt.
 Automatically removing dirty bit.'
fresh; echo "$dirty" > /fix/before; run
is "the mark of a power cut: repaired, without a copy or a mount" "0 -n -p -n  0" "$rc $(calls) $(left)"
tells "and one line says so, on the console and in the kernel's log" \
	"the EFI system partition (/boot/efi) was still in use when the machine last stopped: checked and repaired, no file was touched"
is "nothing else is said" 1 "$(printf '%s\n' "$out" | wc -l)"
fresh; printf '%s\nFATs differ but appear to be intact.\n  Using first FAT.\nReclaimed 18067 unused clusters (74002432 bytes).\nFree cluster summary wrong (94377 vs. really 112444)\n  Auto-correcting.\n' "$dirty" > /fix/before; run
is "an unfinished write as well, which left no name: the same" "0 -n -p -n " "$rc $(calls)"
# The control: the same answer and one line more, which is not known to be harmless.
fresh; printf '%s\n  Something new.\n' "$dirty" > /fix/before; run
tells "a line that is not known here is not taken for harmless" "the EFI system partition (/boot/efi) is damaged:"

shared='/Alpine/linux-lts.efi.bak  and
/Alpine/linux-lts.efi
  share clusters.
  Truncating second to 0 bytes.
/Alpine/linux-lts.efi
  File size is 75000000 bytes, cluster chain length is 0 bytes.
  Truncating file to 0 bytes.'
# cut: two names had the content of the image in use, and the repair cuts the first name to nothing.
cut() { fresh; cp -p $D/Alpine/linux-lts.efi $D/Alpine/linux-lts.efi.bak; echo "$shared" > /fix/before; echo ": > $D/Alpine/linux-lts.efi" > /fix/repair; }
cut; before=$(sums); run
is "two names with one content, of which the repair cuts the one that is started: both are whole afterwards" "0|$before" "$rc|$(sums)"
tells "it says what fsck.vfat found" "    share clusters."
tells "and what it put back" "put back Alpine/linux-lts.efi, which the repair had cut short or removed"
is "the copies are gone" 0 "$(left)"
# The control: the repair alone.
cut; /stub/fsck.vfat -p /fix/part; is "the control: the repair alone leaves a boot image of" 0 "$(stat -c %s $D/Alpine/linux-lts.efi)"

cut; echo "unlink $D/loader/entries/prod.conf" >> /fix/repair; before=$(sums); run
is "a file the repair removes is there again" "0|$before" "$rc|$(sums)"

fresh; echo "FATs differ - using second FAT." > /fix/before; echo "image of the KERNEL in use" > $D/Alpine/linux-lts.efi
echo "echo 'image of the kernel in use' > $D/Alpine/linux-lts.efi" > /fix/repair; run
is "a file that has its length and another content after the repair stays as the repair made it" "0 image of the kernel in use" "$rc $(now)"

cut; echo mine > $D/mine.txt; before=$(sums); run
is "a file somebody else has put there is left alone" "0|$before" "$rc|$(sums)"

# --- one step fails, or the power goes at it, at each call of each tool ---
# What has to hold: a repair runs only unmounted, and with whole copies on the disk (the stand-in
# of fsck.vfat looks); whatever is not whole on the partition is whole among the copies on the
# disk, with the word that they are finished; and the next run, with nothing in its way, ends with
# every file as it was and no copy left.
all_there() {
	bad_one=
	while read -r sum f; do
		if [ "$(sha256sum < "$D/$f" 2>/dev/null)" = "$sum  -" ]; then continue; fi
		[ -f /fix/disk/esp/finished ] && [ "$(sha256sum < "/fix/disk/esp/$f" 2>/dev/null)" = "$sum  -" ] || bad_one="$bad_one $f"
	done < /fix/whole
	[ -z "$bad_one" ]
}
# sweep <FAIL or KILL> <set up>
sweep() {
	tried=0; wrong=
	for t in $TOOLS; do
		n=1
		while :; do
			$2
			if [ -f $KEEP/finished ]; then before=$(sums $KEEP); else before=$(sums); fi
			printf '%s\n' "$before" > /fix/whole
			: > /fix/steps; : > /fix/no-image
			env "$1=$t $n" PATH=/step:$PATH sh /ec > /fix/out 2>&1 < /dev/null; rc=$?
			[ -e /fix/hit ] || break
			tried=$((tried + 1))
			at="$1 $t $n"
			all_there || wrong="$wrong [$at: lost$bad_one]"
			[ ! -s /fix/wrong ] || wrong="$wrong [$at: $(cat /fix/wrong)]"
			if [ "$1" = KILL ]; then
				# The machine starts again: what had not been synced is not there.
				find /var/lib/boot-image /boot/efi -mindepth 1 -delete
				[ ! -d /fix/disk ] || cp -Rp /fix/disk/. /var/lib/boot-image/
			elif [ $rc -eq 0 ] && [ "$(sums)" != "$before" ]; then
				wrong="$wrong [$at: status 0, and not as it was]"
			fi
			# The same for a mount that a failure has left: a start has none.
			if [ -e /fix/mounted ]; then find /boot/efi -mindepth 1 -delete; unlink /fix/mounted; fi
			echo "/dev/mapper/x / ext4 rw 0 0" > /fix/mounts
			run
			[ "$rc|$(sums)|$(left)" = "0|$before|0" ] || wrong="$wrong [$at, then again: $rc, $(left) left, $out]"
			[ ! -s /fix/wrong ] || wrong="$wrong [$at, then again: $(cat /fix/wrong)]"
			n=$((n + 1))
		done
	done
	if [ -z "$wrong" ] && [ $tried -gt 30 ]; then ok "$3: $tried places, no file lost, no repair without copies or while it is mounted"; else bad "$3: $tried places:$wrong"; fi
}
# interrupted: a run that ended after the repair, with every copy finished.
interrupted() {
	cut
	(cd $D && find . -type f | while read -r f; do mkdir -p "$KEEP/${f%/*}"; cp -p "$f" "$KEEP/$f"; done); : > $KEEP/finished; /stub/sync -f $KEEP
}
resumed() { interrupted; sh /fix/repair; : > /fix/repaired; }
interrupted; before=$(sums); resumed; run
is "a run that was cut short after the repair is gone on with" "0|$before|0" "$rc|$(sums)|$(left)"

sweep FAIL cut "one step of a run fails"
sweep KILL cut "the power goes in a run"
sweep FAIL resumed "one step of a run that goes on with the copies fails"
sweep KILL resumed "the power goes in a run that goes on with the copies"

# sync never works, as in the review: a second run does not take what is there for finished.
cut; before=$(sums); mv /stub/sync /stub/away; printf '#!/bin/sh\nexit 1\n' > /stub/sync; chmod 755 /stub/sync
run; first=$rc
tells "sync never works: it says why there is no repair" "ERROR: the EFI system partition (/boot/efi) is not repaired: the copies of its files are not known to be on the disk (/var/lib/boot-image), and a repair can lose one"
run
is "no repair, in the first run nor in the second" "1 1 -n -n |$before" "$first $rc $(calls)|$(sums)"
mv /stub/away /stub/sync
# grep that never answers is not "nothing unknown".
cut; before=$(sums); printf '#!/bin/sh\nexit 2\n' > /stub/grep; chmod 755 /stub/grep; run; rm /stub/grep
is "grep never works: not taken for harmless, the files are copied first" "0|$before" "$rc|$(sums)"
# umount says it worked, and did not.
cut; before=$(sums); mv /stub/umount /stub/away; printf '#!/bin/sh\nexit 0\n' > /stub/umount; chmod 755 /stub/umount; run; mv /stub/away /stub/umount
is "umount that did nothing: no repair" "1 -n  $before" "$rc $(calls) $(sums)"
fresh; : > /fix/mounts; run
is "without a list of the mounts it is not taken for unmounted" "1 " "$rc $(calls)"
cut; mkdir -p $KEEP/Alpine; echo "half an im" > $KEEP/Alpine/linux-lts.efi; before=$(sums); run
is "copies that were not finished are not used" "0|$before|0" "$rc|$(sums)|$(left)"
fresh; mkdir -p $KEEP/Alpine; echo old > $KEEP/Alpine/linux-lts.efi; before=$(sums); run
is "and are thrown away when the partition is in order" "0||$before|0" "$rc|$out|$(sums)|$(left)"

# An image made while copies were left (the machine went on, and boot-image ran): it stays, also if
# it is shorter; the older copies of the images go, and the other files are still put back.
newer() {
	resumed; : > $D/EFI/BOOT/BOOTX64.EFI; touch -d "2026-01-01 10:00:00" $D/EFI/BOOT/BOOTX64.EFI
	echo "new" > $D/Alpine/linux-lts.efi; later $D/Alpine/linux-lts.efi; : > /fix/repair
}
newer; echo "the one before the new one" > $D/Alpine/linux-lts.efi.bak; later $D/Alpine/linux-lts.efi.bak; run
is "a newer boot image stays, and the one it replaced; the loader is put back from the copy" "0 new the one before the new one loader 0" "$rc $(now) $(bak) $(cat $D/EFI/BOOT/BOOTX64.EFI) $(left)"
newer; unlink $D/Alpine/linux-lts.efi.bak; run
is "an image older than both is not put back" "0 new  0" "$rc $(now) $(bak) $(left)"
newer; echo "$shared" > /fix/before; unlink /fix/repaired; echo ": > $D/Alpine/linux-lts.efi" > /fix/repair; run
is "a newer image that a new repair cuts is put back from a copy of itself" "0 new 0" "$rc $(now) $(left)"

# The image cannot be read and is made again; a file that could not be put back keeps its copy.
resumed; : > $D/EFI/BOOT/BOOTX64.EFI; unlink $KEEP/Alpine/linux-lts.efi
cat > /stub/cmp <<'STUB'
#!/bin/sh
case $3 in *.EFI.new) exit 1 ;; esac
exec busybox cmp "$@"
STUB
chmod 755 /stub/cmp; run; rm /stub/cmp
is "a new boot image does not take along the copy of a file that could not be put back" "1 made again loader" "$rc $(now) $(cat $KEEP/EFI/BOOT/BOOTX64.EFI)"
run
is "the next run puts it back" "0 made again loader 0" "$rc $(now) $(cat $D/EFI/BOOT/BOOTX64.EFI) $(left)"

cut; head -c 200000 /dev/zero > $D/EFI/BOOT/BOOTX64.EFI; before=$(sums); run
is "no room for the copies: not repaired, nothing changed, nothing left" "1|-n |$before|0" "$rc|$(calls)|$(sums)|$(left)"
tells "and it says so" "ERROR: the EFI system partition (/boot/efi) is not repaired: there is no room under /var/lib/boot-image for a copy of its files, and a repair can lose one"

fresh; echo UNREADABLE > $D/Alpine/linux-lts.efi; printf '/Alpine/linux-lts.efi\n  Contains a free cluster (108). Assuming EOF.\n' > /fix/before; run
is "a boot image that cannot be read any more is made again; the other files stay" "0 made again image of the kernel before loader" "$rc $(now) $(bak) $(cat $D/EFI/BOOT/BOOTX64.EFI)"
tells "and it says so" "there is no boot image that can be read: making it again, which takes a moment"
fresh; echo UNREADABLE > $D/Alpine/linux-lts.efi.bak; printf '/Alpine/linux-lts.efi.bak\n  Contains a free cluster (108). Assuming EOF.\n' > /fix/before; run
is "the older one is not: the one in use stays" "0 image of the kernel in use" "$rc $(now)"
tells "and it says so" "Alpine/linux-lts.efi.bak cannot be read any more: the repair will cut it short or remove it"

fresh; echo "Logical sector size is zero." | tee /fix/before > /fix/after; : > /fix/no-mount; run
is "a partition that cannot be mounted: not repaired, status 1" "1 -n " "$rc $(calls)"
tells "and it says so" "ERROR: the EFI system partition (/boot/efi) is not repaired: it cannot be mounted to copy its files, and a repair can lose one"

fresh; : > /fix/no-disk; run
is "a partition that is not there: status 1, and it says so" "1 esp-check: /boot/efi is not checked: no partition is what /etc/fstab says" "$rc $out"
fresh; echo "/fix/part /mnt vfat rw 0 0" >> /fix/mounts; run
is "one that is mounted somewhere else too" "1 " "$rc $(calls)"
fresh; echo "/dev/sdx1 /boot/efi vfat rw 0 0" >> /fix/mounts; run
is "a mounted partition is left alone" "1 " "$rc $(calls)"
fresh; unlink /step/fsck.vfat; mv /stub/fsck.vfat /stub/away; run; mv /stub/away /stub/fsck.vfat
is "without fsck.vfat it says which package is missing" "1 esp-check: /boot/efi is not checked: there is no fsck.vfat (package dosfstools)" "$rc $out"

if [ $fail -eq 0 ]; then echo "esp-check.sh: all checks passed"; else echo "esp-check.sh: FAILURES above"; fi
exit $fail
