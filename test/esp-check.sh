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
	exec docker run --rm --network none --tmpfs /var/lib/boot-image:size=64k -e ESP_CHECK_FIXTURE=1 \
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
cat > /stub/mountpoint <<'STUB'
#!/bin/sh
[ -e /fix/mounted ]
STUB
cat > /stub/mount <<'STUB'
#!/bin/sh
[ ! -e /fix/mounted ] && [ ! -e /fix/no-mount ] || exit 1
case "$*" in "-t vfat -o ro /fix/part /boot/efi") echo ro > /fix/mounted ;; "-t vfat /fix/part /boot/efi") echo rw > /fix/mounted ;; *) exit 1 ;; esac
cp -R /fix/part/. /boot/efi/
STUB
cat > /stub/umount <<'STUB'
#!/bin/sh
[ -e /fix/mounted ] || exit 1
if [ "$(cat /fix/mounted)" = rw ]; then find /fix/part -mindepth 1 -delete; cp -R /boot/efi/. /fix/part/; fi
find /boot/efi -mindepth 1 -delete
unlink /fix/mounted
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
if [ "$1" = -p ]; then [ ! -e /fix/repair ] || sh /fix/repair; : > /fix/repaired; exit 1; fi
if [ -e /fix/repaired ]; then a=/fix/after; else a=/fix/before; fi
echo "fsck.fat 4.2 (2021-01-31)"
[ ! -s $a ] || { cat $a; echo; echo "Leaving filesystem unchanged."; }
echo "/fix/part: 10 files, 18367/130811 clusters"
[ ! -s $a ]
STUB
cat > /usr/libexec/os/boot-image <<'STUB'
#!/bin/sh
[ -e /fix/mounted ] || { echo "boot-image: not mounted"; exit 1; }
mkdir -p /boot/efi/Alpine; echo "made again" > /boot/efi/Alpine/linux-lts.efi
STUB
chmod 755 /stub/* /usr/libexec/os/boot-image
export PATH=/stub:$PATH
sed 's#^LOG=.*#LOG=/fix/log#' /esp-check > /ec

# fresh: a partition with two boot images and the loader, in order.
fresh() {
	find /fix -mindepth 1 -delete
	find /var/lib/boot-image /boot/efi -mindepth 1 -delete
	mkdir -p $D/Alpine $D/EFI/BOOT "$D/loader/entries"
	echo "image of the kernel in use" > $D/Alpine/linux-lts.efi
	echo "image of the kernel before" > $D/Alpine/linux-lts.efi.bak
	echo loader > $D/EFI/BOOT/BOOTX64.EFI
	echo entry > "$D/loader/entries/a b.conf"
	: > /fix/before; : > /fix/after; : > /fix/calls
}
run() { out=$(sh /ec 2>&1 < /dev/null); rc=$?; }
now() { cat $D/Alpine/linux-lts.efi 2>/dev/null; }
bak() { cat $D/Alpine/linux-lts.efi.bak 2>/dev/null; }
calls() { sed 's# /fix/part##' /fix/calls | tr '\n' ' '; }
said() { printf '%s\n' "$out" | grep -qxF -- "esp-check: $1" && grep -qxF -- "<5>esp-check: $1" /fix/log; }
tells() { if said "$2"; then ok "$1"; else bad "$1; it said: $out"; fi; }
left() { find /var/lib/boot-image -mindepth 1 | wc -l; }
sums() { (cd $D && find . -type f -exec sha256sum {} + | sort); }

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
cut() { fresh; cp $D/Alpine/linux-lts.efi $D/Alpine/linux-lts.efi.bak; echo "$shared" > /fix/before; echo ": > $D/Alpine/linux-lts.efi" > /fix/repair; }
cut; before=$(sums); run
is "two names with one content, of which the repair cuts the one that is started: both are whole afterwards" "0|$before" "$rc|$(sums)"
tells "it says what fsck.vfat found" "    share clusters."
tells "and what it put back" "put back Alpine/linux-lts.efi, which the repair had cut short or removed"
is "the copies are gone" 0 "$(left)"
# The control: the repair alone.
cut; fsck.vfat -p /fix/part; is "the control: the repair alone leaves a boot image of" 0 "$(stat -c %s $D/Alpine/linux-lts.efi)"

cut; echo "unlink '$D/loader/entries/a b.conf'" >> /fix/repair; before=$(sums); run
is "a file the repair removes, with a blank in its name, is there again" "0|$before" "$rc|$(sums)"

fresh; echo "FATs differ - using second FAT." > /fix/before; echo "image of the KERNEL in use" > $D/Alpine/linux-lts.efi
echo "echo 'image of the kernel in use' > $D/Alpine/linux-lts.efi" > /fix/repair; run
is "a file that has its length and another content after the repair stays as the repair made it" "0 image of the kernel in use" "$rc $(now)"

# The power goes after the repair and before the files are put back: the next start finds a clean
# partition and the copies.
cut; before=$(sums)
sed 's#^put_back ||.*#kill -9 $$#' /ec > /ec.killed; sh /ec.killed > /dev/null 2>&1 < /dev/null
is "cut short after the repair: the image is not there yet, its copy is" "0 1" "$(stat -c %s $D/Alpine/linux-lts.efi) $(find $KEEP -name linux-lts.efi | wc -l)"
run
is "and the next start puts it back" "0|$before|0" "$rc|$(sums)|$(left)"
# ... and while the copies are made: they are not taken for whole ones.
cut; before=$(sums); mkdir -p $KEEP.new/Alpine; echo "half an im" > $KEEP.new/Alpine/linux-lts.efi; run
is "copies that were not finished are not used" "0|$before|0" "$rc|$(sums)|$(left)"

cut; head -c 100000 /dev/zero > $D/big; before=$(sums); run
is "no room for the copies: not repaired, nothing changed, nothing left" "1|-n |$before|0" "$rc|$(calls)|$(sums)|$(left)"
tells "and it says so" "ERROR: not repaired: there is no room under /var/lib/boot-image for a copy of its files, and a repair can lose one"

fresh; echo UNREADABLE > $D/Alpine/linux-lts.efi; printf '/Alpine/linux-lts.efi\n  Contains a free cluster (108). Assuming EOF.\n' > /fix/before; run
is "a boot image that cannot be read any more is made again; the other files stay" "0 made again image of the kernel before loader" "$rc $(now) $(bak) $(cat $D/EFI/BOOT/BOOTX64.EFI)"
tells "and it says so" "there is no boot image that can be read: making it again, which takes a moment"
fresh; echo UNREADABLE > $D/Alpine/linux-lts.efi.bak; printf '/Alpine/linux-lts.efi.bak\n  Contains a free cluster (108). Assuming EOF.\n' > /fix/before; run
is "the older one is not: the one in use stays" "0 image of the kernel in use" "$rc $(now)"
tells "and it says so" "Alpine/linux-lts.efi.bak could not be read any more, and is lost or cut short"

fresh; echo "Logical sector size is zero." | tee /fix/before > /fix/after; : > /fix/no-mount; run
is "a partition that is no file system any more: it says so, status 1, and it ends" "1 1" "$rc $(printf '%s\n' "$out" | grep -c 'this machine may not start again')"

fresh; : > /fix/no-disk; run
is "a partition that is not there: status 1, and it says so" "1 esp-check: /boot/efi is not checked: no partition is what /etc/fstab says" "$rc $out"
fresh; : > /fix/mounted; run
is "a mounted partition is left alone" "1 " "$rc $(calls)"
fresh; mv /stub/fsck.vfat /stub/away; run; mv /stub/away /stub/fsck.vfat
is "without fsck.vfat it says which package is missing" "1 esp-check: /boot/efi is not checked: there is no fsck.vfat (package dosfstools)" "$rc $out"

if [ $fail -eq 0 ]; then echo "esp-check.sh: all checks passed"; else echo "esp-check.sh: FAILURES above"; fi
exit $fail
