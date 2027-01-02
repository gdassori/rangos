#!/bin/sh
# F93: templates/esp-check, the check of the EFI system partition at boot: what it does with each
# answer of fsck.vfat and what it says. It lets fsck.vfat write only for damage that touches no
# file, and only while the partition is known not to be mounted; nothing else ever writes there.
# No virtual machine: a container of the image's own Alpine branch, in which a file is the
# partition and fsck.vfat a stand-in that answers what the real one (4.2) was seen to answer about
# real damage. The real one, a real partition and the boots are test/esp-boot.sh's.
#
# Usage: test/esp-check.sh
set -u

if [ -z "${ESP_CHECK_FIXTURE:-}" ]; then
	set -e
	TESTDIR=$(cd "$(dirname "$0")" && pwd)
	ROOT=$(dirname "$TESTDIR")
	. "$ROOT/recipe.conf"
	# A /run that cannot be written, with the word of an earlier check, and a /run/os of that kind.
	run=$(mktemp -d); trap 'rm -rf "${run:?}"' EXIT
	mkdir "$run/os"; : > "$run/esp.checked"
	docker run --rm --network none -e ESP_CHECK_FIXTURE=1 -v "$run":/run-ro:ro \
		-v "$ROOT/templates/esp-check":/esp-check:ro -v "$TESTDIR/esp-check.sh":/test.sh:ro -v "$ROOT/docs/recovery.md":/recovery.md:ro \
		"alpine:${ALPINE_BRANCH#v}" sh /test.sh && exit 0 || exit $?
fi

# ---- in the container ----
if [ ! -e /.dockerenv ] || [ "$0" != /test.sh ]; then echo "this part runs only in its container" >&2; exit 2; fi
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
is() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1: '$3', not '$2'"; fi; }
mkdir -p /fix /stub /step
NOTICE=/fix/run/os/esp.notice
CHECKED=/fix/run/esp.checked

cat > /stub/findfs <<'STUB'
#!/bin/sh
[ "$1" = UUID=AB-CD ] && [ ! -e /fix/no-disk ] && echo /fix/by-uuid/AB-CD
STUB
# -n: the answer of /fix/before, or of /fix/after once it has written; status 0 if that is empty.
# With -p it writes: the partition, a file, is another one afterwards.
cat > /stub/fsck.vfat <<'STUB'
#!/bin/sh
printf '%s\n' "$1" >> /fix/calls
[ "$2" = /fix/by-uuid/AB-CD ] || exit 2
if [ "$1" = -p ]; then echo repaired > /fix/vda1; exit 1; fi
if grep -q repaired /fix/vda1; then a=/fix/after; else a=/fix/before; fi
echo "fsck.fat 4.2 (2021-01-31)"
[ ! -s $a ] || { cat $a; echo; echo "Leaving filesystem unchanged."; }
echo "/fix/vda1: 10 files, 18367/130811 clusters"
[ ! -e /fix/killed ] || kill -9 $$
[ ! -e /fix/status ] || exit "$(cat /fix/status)"
[ ! -s $a ]
STUB
# Between the program and each tool: $FAIL is "<tool> <number of the call>", or "<tool> all", which
# fails without an answer.
cat > /step/step <<'STUB'
#!/bin/sh
me=${0##*/}
echo "$me" >> /fix/steps
n=$(busybox grep -cx "$me" /fix/steps)
if [ "${FAIL:-}" = "$me $n" ] || [ "${FAIL:-}" = "$me all" ]; then echo x > /fix/hit; exit 2; fi
if [ -x "/stub/$me" ]; then PATH=/usr/sbin:/usr/bin:/sbin:/bin exec "/stub/$me" "$@"; fi
exec busybox "$me" "$@"
STUB
chmod 755 /step/step /stub/*
TOOLS="awk basename cat findfs fsck.vfat grep mkdir readlink rm"
for t in $TOOLS; do ln -s step /step/$t; done
sed -e 's#^LOG=.*#LOG=/fix/log#' -e 's#^MOUNTS=.*#MOUNTS=/fix/mountinfo#' -e 's#^FSTAB=.*#FSTAB=/fix/fstab#' \
	-e 's#^BLOCK=.*#BLOCK=/fix/block#' -e "s#^NOTICE=.*#NOTICE=$NOTICE#" \
	-e "s#^CHECKED=.*#CHECKED=$CHECKED#" /esp-check > /ec

ROOT_MOUNT="25 1 253:0 / / rw - ext4 /dev/mapper/x rw"
fresh() {
	find /fix -mindepth 1 -delete
	mkdir -p /fix/by-uuid /fix/block/vda1 /fix/run
	echo "as it was" > /fix/vda1; ln -s ../vda1 /fix/by-uuid/AB-CD; echo 254:1 > /fix/block/vda1/dev
	printf 'UUID=x\t/\text4\trw\t0 1\nUUID=AB-CD\t/boot/efi\tvfat\trw,relatime\t0 0\n' > /fix/fstab
	echo "$ROOT_MOUNT" > /fix/mountinfo
	: > /fix/before; : > /fix/after; : > /fix/calls; : > /fix/steps
}
run() { : > /fix/steps; out=$(PATH=/step:$PATH sh /ec 2>&1 < /dev/null); rc=$?; }
calls() { tr '\n' ' ' < /fix/calls; }
said() { printf '%s\n' "$out" | grep -qxF -- "esp-check: $1" && grep -qxF -- "<5>esp-check: $1" /fix/log; }
tells() { if said "$2"; then ok "$1"; else bad "$1; it said: $out"; fi; }
# What it has left: the word that the partition is in order, a notice, or nothing.
noticed() { if [ -e $CHECKED ] && [ -e $NOTICE ]; then echo both; elif [ -f $CHECKED ]; then echo checked; elif [ -s $NOTICE ]; then echo notice; else echo none; fi; }

fresh; run
is "a clean partition: status 0, not a word, one look, and the word for boot-image" "0||-n |checked" "$rc|$out|$(calls)|$(noticed)"

dirty='There are differences between boot sector and its backup.
This is mostly harmless. Differences: (offset:original/backup)
  65:01/00
  Not automatically fixing this.
Dirty bit is set. Fs was not properly unmounted and some data may be corrupt.
 Automatically removing dirty bit.'
fresh; echo "$dirty" > /fix/before; run
is "the mark of a power cut: repaired, looked at again" "0 -n -p -n checked" "$rc $(calls)$(noticed)"
tells "and one line says so, on the console and in the kernel's log" \
	"the EFI system partition (/boot/efi) was still in use when the machine last stopped: checked and repaired, no file was touched"
is "nothing else is said" 1 "$(printf '%s\n' "$out" | wc -l)"
fresh; printf '%s\nFATs differ but appear to be intact.\n  Using first FAT.\nReclaimed 18067 unused clusters (74002432 bytes).\nFree cluster summary wrong (94377 vs. really 112444)\n  Auto-correcting.\n' "$dirty" > /fix/before; run
is "an unfinished write as well, which left no name: the same" "0 -n -p -n " "$rc $(calls)"
fresh; echo "$dirty" | tee /fix/before > /fix/after; run
is "what is still there after that is told as damage" "1 -n -p -n notice" "$rc $(calls)$(noticed)"

shared='/Alpine/linux-lts.efi.bak  and
/Alpine/linux-lts.efi
  share clusters.
  Truncating second to 0 bytes.'
fresh; echo "$shared" > /fix/before; run
is "two names with one content: nothing is written, status 1, a notice" "1 -n notice as it was" "$rc $(calls)$(noticed) $(cat /fix/vda1)"
tells "it says that the partition is damaged" "the EFI system partition (/boot/efi) is damaged. fsck.vfat says:"
tells "and what fsck.vfat found" "    share clusters."
tells "and where the way out is" 'What to do: rang repair --guide, "The partition the machine starts from".'
is "the notice for the login says the same" 0 "$(while IFS= read -r l; do said "$l" || echo x; done < $NOTICE | wc -l)"
# The box on the first console is 76 columns wide, and breaks a longer line anywhere. The first line
# of "not checked" has the reason in it, and can be longer.
fits() { [ -z "$(sed 1d $NOTICE | grep '.\{77\}')" ]; }
is "in lines that the first console has room for" 1 "$(fits && head -n 1 $NOTICE | grep -vc '.\{77\}')"
is "the page has that part" 1 "$(grep -c '^## The partition the machine starts from$' /recovery.md)"
: > /fix/before; run
is "found in order later: the notice goes" "0 checked" "$rc $(noticed)"

# Each line of the harmless kind with one more, which is not known to be one.
fresh; printf '%s\n  Something new.\n' "$dirty" > /fix/before; run
is "a line that is not known here is not taken for harmless" "1 -n notice" "$rc $(calls)$(noticed)"

# The word of an earlier check, and one that fails: it goes first.
old() { : > $CHECKED; }
fresh; old; echo "$shared" > /fix/before; run
is "an old word, and damage: only the notice is left" "1 notice" "$rc $(noticed)"
fresh; old; unlink /fix/fstab; run
is "an old word, and no fstab: the same" "1 notice" "$rc $(noticed)"
fresh; old; sed 's#^look$#kill -9 $$#' /ec > /ec.killed; PATH=/step:$PATH sh /ec.killed > /dev/null 2>&1 < /dev/null; rc=$?
is "an old word, and a check that is killed half way: nothing is left" "137 none" "$rc $(noticed)"
unwritten() { printf '%s\n' "$out" | grep -c "ERROR: cannot write $NOTICE"; }
fresh; old; : > /fix/run/os; echo "$shared" > /fix/before; run
is "/run/os is no directory: the old word goes all the same, and it says that there is no notice" "1 none 1" "$rc $(noticed) $(unwritten)"
fresh; old; ln -s /run-ro/os /fix/run/os; echo "$shared" > /fix/before; run
is "/run/os cannot be written: the same" "1 none 1" "$rc $(noticed) $(unwritten)"

# An old word that cannot be removed: a failure, before anything is looked at.
damage() { echo "$shared" > /fix/before; }
elsewhere() { echo "$dirty" > /fix/before; echo "30 25 254:1 / /mnt rw - vfat /dev/vda1 rw" >> /fix/mountinfo; }
no_line() { sed -i '/efi/d' /fix/fstab; }
STAYS="The partition this machine starts from (/boot/efi) was not checked: $CHECKED, of an earlier check, cannot be removed."
for s in 0 1; do
	printf '#!/bin/sh\nexit %s\n' $s > /stub/rm; chmod 755 /stub/rm
	for c in damage elsewhere no_line; do
		fresh; old; $c; run
		is "rm ends with status $s and the old word stays, $c: status 1, no look, a notice" "1 both $STAYS" "$rc $(calls)$(noticed) $(head -n 1 $NOTICE)"
	done
done
unlink /stub/rm
for c in damage elsewhere no_line; do
	fresh; rmdir /fix/run; ln -s /run-ro /fix/run; $c; run
	is "/run cannot be written, $c: status 1, no look, it says both (boot-image ends at its lock)" "1 checked 1 1" "$rc $(calls)$(noticed) $(unwritten) $(printf '%s\n' "$out" | grep -cxF "esp-check: $STAYS")"
done

# Which notice stays: that of damage.
fresh; damage; run; elsewhere; run
is "damage, then a run by hand while it is mounted: the notice of the damage stays" "1 notice The partition this machine starts from (/boot/efi) is damaged." "$rc $(noticed) $(head -n 1 $NOTICE)"
is "and that run says its own reason alone" "esp-check: The partition this machine starts from (/boot/efi) was not checked: it is mounted, or that cannot be told." "$out"
fresh; : > /fix/no-disk; run; unlink /fix/no-disk; damage; run
is "not checked, then damage: the notice is that of the damage" "1 notice The partition this machine starts from (/boot/efi) is damaged." "$rc $(noticed) $(head -n 1 $NOTICE)"

# The state cannot be told: nothing is written, and there is a notice, which says why, what to do,
# and nothing of damage.
untold() {
	if [ "$rc $(noticed)$(calls)" = "1 notice${3:-}" ] && ! grep -q damaged $NOTICE &&
		said "The partition this machine starts from (/boot/efi) was not checked: $2." &&
		[ "$(head -n 1 $NOTICE)" = "The partition this machine starts from (/boot/efi) was not checked: $2." ] &&
		grep -q '^What to do: ' $NOTICE && grep -q '^rang repair --guide, ' $NOTICE && fits && [ "$(cat /fix/vda1)" = "as it was" ]; then ok "$1"; else bad "$1: $rc $(noticed) $(calls) $out"; fi
}
# The lines of the harmless kind, and another status than the one for errors that can be repaired.
for s in 2 6 127; do
	fresh; echo "$dirty" > /fix/before; echo $s > /fix/status; run
	untold "fsck.vfat ends with status $s: no answer, whatever it wrote" "fsck.vfat gave no answer (status $s)" "-n "
done
fresh; echo "$dirty" > /fix/before; : > /fix/killed; run
untold "it was killed: no answer" "fsck.vfat gave no answer (status 137)" "-n "

# Mounted: by the place, or by the number of the partition whatever it is called there; or not known.
WHY="it is mounted, or that cannot be told"
at() { echo "$1" >> /fix/mountinfo; }
garble() { echo garbled > "$1"; }
mounted() { fresh; old; echo "$dirty" > /fix/before; "$@"; run; }
mounted at "30 25 8:1 / /boot/efi rw - vfat /dev/sdx1 rw"; untold "something is mounted at /boot/efi" "$WHY"
mounted at "30 25 254:1 / /mnt rw - vfat /dev/disk/by-uuid/AB-CD rw"; untold "the partition is mounted somewhere else, under another name" "$WHY"
mounted unlink /fix/mountinfo; untold "no table of the mounts" "$WHY"
mounted cp /dev/null /fix/mountinfo; untold "an empty one" "$WHY"
mounted garble /fix/mountinfo; untold "one that is something else" "$WHY"
mounted at "garbled"; untold "one with a line that is something else" "$WHY"
mounted sed -i 's# / / # / /mnt #' /fix/mountinfo; untold "one without the root" "$WHY"
mounted unlink /fix/block/vda1/dev; untold "the number of the partition is not known" "$WHY"
mounted garble /fix/block/vda1/dev; untold "it is no number" "$WHY"
# A number that was read in part: it looks like one, and cat says that it failed.
printf '#!/bin/sh\nbusybox cat "$@"\nexit 2\n' > /stub/cat; chmod 755 /stub/cat
mounted :; unlink /stub/cat; untold "the reading of it failed" "$WHY"

fresh; : > /fix/no-disk; run; untold "a partition that is not there" "no partition is what /fix/fstab says"
fresh; unlink /fix/fstab; run; untold "no /etc/fstab" "/fix/fstab cannot be read"
fresh; unlink /step/fsck.vfat; run; ln -s step /step/fsck.vfat
untold "no fsck.vfat" "there is no fsck.vfat (package dosfstools)"
run; is "with it, the next look is clean, and the notice goes" "0 checked" "$rc $(noticed)"
fresh; old; sed -i '/efi/d' /fix/fstab; run; is "no line for the partition: status 0, nothing is said, and nothing left" "0||none" "$rc|$out|$(noticed)"

# --- each call of each tool fails once, and each tool always ---
# What has to hold, whatever fails: damage is never written to, and what is harmless only after the
# look at the mounts; the word for boot-image is there alone exactly when the status is 0, which it
# is never with damage or a mount; and otherwise something is said.
# sweep <kind> <what may be on the partition afterwards>
sweep() {
	tried=0; wrong=
	for t in $TOOLS; do
		for n in all 1 2 3 4 5 6 7 8 9; do
			fresh; old
			case $1 in
				harmless) echo "$dirty" > /fix/before ;;
				damaged) echo "$shared" > /fix/before ;;
				mounted) echo "$dirty" > /fix/before; at "30 25 254:1 / /mnt rw - vfat /dev/vda1 rw" ;;
			esac
			FAIL="$t $n" run
			[ -e /fix/hit ] || continue
			tried=$((tried + 1))
			now=$(cat /fix/vda1)
			case $1:$now:$rc in
				*:"as it was":1 | harmless:repaired:[01]) ;;
				*) wrong="$wrong [$t $n: $now, status $rc]" ;;
			esac
			if [ $rc -ne 0 ] && [ -z "$out" ]; then wrong="$wrong [$t $n: not a word]"; fi
			case $t:$rc:$(noticed) in *:0:checked | *:1:notice | *:1:none | rm:1:both) ;; *) wrong="$wrong [$t $n: status $rc, left $(noticed)]" ;; esac
		done
	done
	if [ -z "$wrong" ] && [ $tried -gt 8 ]; then ok "$2 ($tried places)"; else bad "$2 ($tried places):$wrong"; fi
}
sweep damaged "whatever fails, a damaged partition is not written to, and something is said"
sweep mounted "nor a mounted one, whatever is wrong with it"
sweep harmless "one with harmless damage is repaired, or the status is 1 and something is said"

if [ $fail -eq 0 ]; then echo "esp-check.sh: all checks passed"; else echo "esp-check.sh: FAILURES above"; fi
exit $fail
