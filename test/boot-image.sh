#!/bin/sh
# T02.18 (review of pull request 57): templates/boot-image, one run at a time, and what it
# says and leaves on the ESP when a step fails; and T08.1, for which initramfs it puts its
# word, os.unlock=ask, on the kernel command line of the image. No virtual machine: it runs in a container of
# the image's own Alpine branch (the same busybox), with a tmpfs as the ESP and stand-ins for
# mkinitfs, efi-mkuki and objcopy; mv, sync and cp are the real ones behind a stand-in that
# fails where a check asks for it. The real packages, a real ESP and a boot of what is made
# are test/kernel-upgrade.sh's.
#
# Usage: test/boot-image.sh [<boot-image>]   (default: templates/boot-image of this checkout;
# another one shows how an older version does)
set -u

if [ -z "${BOOT_IMAGE_FIXTURE:-}" ]; then
	set -e
	TESTDIR=$(cd "$(dirname "$0")" && pwd)
	ROOT=$(dirname "$TESTDIR")
	. "$ROOT/recipe.conf"
	src=$(realpath "${1:-$ROOT/templates/boot-image}")
	# A /run that cannot be written, as an earlier check and an earlier run have left it.
	run=$(mktemp -d); trap 'rm -rf "${run:?}"' EXIT
	: > "$run/esp.checked"; : > "$run/boot-image.lock"
	docker run --rm --network none --tmpfs /boot/efi:size=1m -e BOOT_IMAGE_FIXTURE=1 \
		-v "$run":/run-ro:ro -v "$src":/boot-image:ro -v "$TESTDIR/boot-image.sh":/test.sh:ro "alpine:${ALPINE_BRANCH#v}" sh /test.sh && exit 0 || exit $?
fi

# ---- in the container ----
# What follows empties /boot/efi and /lib/modules: never on a machine.
if [ ! -e /.dockerenv ] || [ "$0" != /test.sh ]; then echo "this part runs only in its container" >&2; exit 2; fi
F=/fix
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
A=1.1.1-0-lts B=2.2.2-0-lts C=3.3.3-0-lts E=4.4.4-0-lts
D=/boot/efi/Alpine
N=linux-lts.efi
KEEP=/var/lib/boot-image/modules
LOCK=/run/boot-image.lock
mkdir -p $F /stub /etc/kernel /etc/mkinitfs /usr/share/kernel/lts /lib/modules $D
echo 'cryptroot=UUID=x root=/dev/mapper/x' > /etc/kernel/cmdline
: > /etc/mkinitfs/mkinitfs.conf
mkdir -p /usr/share/mkinitfs; echo init > /usr/share/mkinitfs/initramfs-init; echo findfs > /sbin/nlplug-findfs
# The script as it is, but for the time it waits: seconds, not minutes.
sed -e 's/^LOCK_WAIT=.*/LOCK_WAIT=3/' -e 's/@PRODUCT_ID@/testos/g' /boot-image > /bi && chmod 755 /bi

# The stand-ins. An image is its kernel's version on the first line, then its initrd.
# $F/calls: each call of mv, sync and cp that concerns the ESP. $F/fail: those to fail, one
# per line, "<name> <number of the call>". $F/hold: mkinitfs waits until it is gone, 20 seconds
# at most. $F/extra: paths of more files in the initramfs, one per line; $F/init and $F/findfs:
# others in place of its init and its nlplug-findfs. $F/second: a second archive with a key file
# after the first one. $F/cmdline: the kernel command line of the last image; $F/osrel: what it
# says of itself. $F/fail.esp: what is mounted is not the ESP; $F/fail.inputs: which question about
# what goes into the image has no answer.
cat > /stub/mkinitfs <<'STUB'
#!/bin/sh
echo "$PPID" >> /fix/mkinitfs.runs
n=0
while [ -e /fix/hold ] && [ $n -lt 200 ]; do sleep 0.1; n=$((n + 1)); done
[ ! -e /fix/fail.mkinitfs ] || exit 1
for v in "$@"; do :; done
t=$(mktemp -d) || exit 1
mkdir -p "$t/lib/modules/$v" "$t/sbin"; cd "$t" || exit 1
for f in $(cat /fix/extra 2>/dev/null); do mkdir -p "./${f%/*}" && echo extra > "./$f"; done
cp /usr/share/mkinitfs/initramfs-init init; cp /sbin/nlplug-findfs sbin/nlplug-findfs
[ ! -e /fix/init ] || cp /fix/init init
[ ! -e /fix/findfs ] || cp /fix/findfs sbin/nlplug-findfs
touch sbin/cryptsetup "lib/modules/$v/modules.dep" "lib/modules/$v/ext4.ko" "lib/modules/$v/dm-crypt.ko"
{
	find . | cpio -o -H newc 2>/dev/null
	if [ -e /fix/second ]; then mkdir second; cd second; echo key > crypto_keyfile.bin; find . | cpio -o -H newc 2>/dev/null; fi
} | gzip > "$3"
rm -rf "${t:?}"
if [ "$5" = -t ]; then echo "of $v" > "$6/made"; fi
STUB
# The answer about a tree is what is in it: it was asked when the initramfs was there, and not yet gone.
mkdir -p /usr/libexec/os; cat > /usr/libexec/os/ao-priv <<'STUB'
#!/bin/sh
case "$*" in
	boot-esp) if [ -e /fix/fail.esp ]; then echo "the partition of this machine (/dev/x1) is not mounted at /boot/efi" >&2; exit 1; fi ;;
	boot-inputs) ! grep -qx before /fix/fail.inputs 2>/dev/null || exit 1; if [ -s /fix/mkinitfs.runs ]; then echo late; else echo with; fi ;;
	"boot-inputs "*) ! grep -qx after /fix/fail.inputs 2>/dev/null || exit 1; cat "$2/made" ;;
	*) exit 2 ;;
esac
STUB
chmod 755 /usr/libexec/os/ao-priv
cat > /stub/efi-mkuki <<'STUB'
#!/bin/sh
[ ! -e /fix/fail.efi-mkuki ] || exit 1
while getopts c:r:S:o: o; do case $o in o) out=$OPTARG ;; c) cp "$OPTARG" /fix/cmdline ;; r) cp "$OPTARG" /fix/osrel ;; esac; done
shift $((OPTIND - 1))
cat "$@" > "$out"
STUB
cat > /stub/objcopy <<'STUB'
#!/bin/sh
case $3 in
	*.uname) head -n1 "$4" > "$5" ;;
	*.initrd) [ ! -e /fix/fail.initrd ] || exit 1; tail -n +2 "$4" > "$5" ;;
esac
STUB
# A signature stand-in: the signed output has a marker, and verification checks it.
# Real PE signing and verification are tested on the installed disk by kernel-upgrade.sh.
cat > /stub/sbsign <<'STUB'
#!/bin/sh
[ ! -e /fix/fail.sbsign ] || exit 1
[ "$1" = --key ] && [ -s "$2" ] && [ "$3" = --cert ] && [ -s "$4" ] && [ "$5" = --output ] || exit 1
cat "$7" > "$6" && printf '\nsigned\n' >> "$6"
STUB
cat > /stub/sbverify <<'STUB'
#!/bin/sh
[ ! -e /fix/fail.sbverify ] && [ "$1" = --cert ] && [ -s "$2" ] && [ "$(tail -n1 "$3")" = signed ]
STUB
cat > /stub/step <<'STUB'
#!/bin/sh
me=${0##*/}
case "$me $*" in
	"sync -f /lib/modules")
		echo modules >> /fix/calls
		if [ -e /fix/fail.modules ]; then echo "sync: stand-in: fails" >&2; exit 1; fi ;;
	*/boot/efi*)
		echo "$me" >> /fix/calls
		n=$(grep -c "^$me$" /fix/calls)
		if grep -qx "$me $n" /fix/fail 2>/dev/null; then echo "$me: stand-in: call $n fails" >&2; exit 1; fi ;;
esac
exec busybox "$me" "$@"
STUB
# The tools that boot-image looks into the initramfs with. $F/break: "<how> <tool> <text>",
# for the call of that tool that has the text in its arguments, which end in "$" here: "late" does all of its work
# and then fails, "empty" says nothing and ends well.
cat > /stub/look <<'STUB'
#!/bin/sh
me=${0##*/}
if read -r how tool text 2>/dev/null < /fix/break && [ "$me" = "$tool" ]; then
	case " $*\$" in *"$text"*)
		if [ "$how" = empty ]; then exit 0; fi
		busybox "$me" "$@"; exit 2 ;;
	esac
fi
exec busybox "$me" "$@"
STUB
# A decompressor: $F/gzip.late: the number of the call that writes everything and then fails.
cat > /stub/gzip <<'STUB'
#!/bin/sh
[ "$1" = -dc ] || exec busybox gzip "$@"
echo x >> /fix/gzip.calls
if [ "$(wc -l < /fix/gzip.calls)" = "$(cat /fix/gzip.late 2>/dev/null)" ]; then busybox gzip "$@"; exit 1; fi
exec busybox gzip "$@"
STUB
chmod 755 /stub/*
for n in mv sync cp; do ln -s step /stub/$n; done
for n in cpio sed grep sort uniq mkdir cmp tr wc; do ln -s look /stub/$n; done
export PATH=/stub:/usr/sbin:/usr/bin:/sbin:/bin

modules() { mkdir -p "/lib/modules/$1"; echo "$1" > "/lib/modules/$1/modules.dep"; : > "/lib/modules/$1/modules.builtin"; }
# installed <version>: what apk leaves, the modules and the kernel of that version alone.
installed() {
	for i in $A $B $C $E; do rm -rf "/lib/modules/${i:?}"; done
	modules "$1"; echo "$1" > /usr/share/kernel/lts/kernel.release; echo "$1" > /boot/vmlinuz-lts
}
# system: the image of B is in use, that of A is the one before it, C has just been installed.
system() {
	mkdir -p /etc/testos/secrets
	chmod 700 /etc/testos/secrets
	(umask 077; echo key > /etc/testos/secrets/db.key; echo cert > /etc/testos/secrets/db.crt)
	rm -f /fix/fail /fix/fail.* /fix/hold /fix/mkinitfs.runs /fix/extra /fix/init /fix/findfs /fix/cmdline /fix/second /fix/break /fix/gzip.calls /fix/gzip.late /fix/osrel /run/boot-image.lock
	rm -f "/boot/efi/Alpine/$N" "/boot/efi/Alpine/$N.bak" "/boot/efi/Alpine/$N.new"
	rm -rf /var/lib/boot-image /tmp/boot-image.*
	mkdir -p $KEEP
	for i in $A $B; do modules $i; cp -a /lib/modules/$i $KEEP/$i; done
	installed $C
	printf '%s\nold\n' $B > $D/$N; printf '%s\nold\n' $A > $D/$N.bak
	# As after a boot at which the check of the ESP has found it in order (F93).
	rm -rf /run/os; mkdir -p /run/os; : > /run/esp.checked
	: > $F/calls
}
# esp: what is on the ESP, "<name>=<version>" each.
esp() { (cd $D && for f in *; do [ ! -e "$f" ] || printf '%s=%s ' "$f" "$(head -n1 "$f")"; done); }
mods() { ls "$1" | tr '\n' ' '; }
runs() { if [ -e $F/mkinitfs.runs ]; then grep -c . $F/mkinitfs.runs; else echo 0; fi; }
# To a file, not to a pipe: a mkinitfs that outlives the run would keep a pipe open.
run() { timeout 10 /bi "$@" > $F/out 2>&1; rc=$?; out=$(cat $F/out); }
# outcome <what> <status> <ESP> <line>...: the last run ended so, the ESP is so, and every
# line is in its output, whole.
outcome() {
	what=$1 want_rc=$2 want_esp=$3; shift 3
	wrong=
	[ "$rc" = "$want_rc" ] || wrong="status $rc, not $want_rc; "
	[ "$(esp)" = "$want_esp" ] || wrong="${wrong}on the ESP: $(esp); "
	for l in "$@"; do printf '%s\n' "$out" | grep -qxF -- "boot-image: $l" || wrong="${wrong}not said: $l; "; done
	if [ -z "$wrong" ]; then ok "$what"; else bad "$what ($wrong)"; printf '%s\n' "$out" | sed 's/^/  | /'; fi
}
is() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1 (it is: $2)"; fi; }
wait_until() { wu=0; until "$@" 2>/dev/null; do wu=$((wu + 1)); [ $wu -lt 50 ] || return 1; sleep 0.1; done; }

UNTOUCHED="$N=$B $N.bak=$A "
NEW="$N=$C $N.bak=$B "
NOT="ERROR: the boot image was NOT replaced: this machine still starts with the image it had, of kernel $B"
NOWHERE="ERROR: the boot image was NOT replaced, and the image it had, of kernel $B, could not get its name back: it is $D/$N.bak, which the boot loader starts as the previous kernel"
NOTHING="ERROR: this run has not changed the boot image"
GONE="the image before it, of kernel $A, is gone"
UNKNOWN="whether the disk has all this is not known"
AGAIN="ERROR: when that is put right, run as root: /usr/libexec/os/boot-image"
DONE="$D/$N starts kernel $C; the image of kernel $B is kept as $D/$N.bak"

# --- 1. Nothing fails. ---
system; run
outcome "control: the new image is in place and the one before it is kept" 0 "$NEW" "$DONE"
is "control: the published image is the signed output" "$(tail -n1 "$D/$N")" signed
is "control: the modules are synced before the image is copied, the ESP after the copy and after each rename" "$(tr '\n' ' ' < $F/calls)" "modules cp sync mv sync mv sync "
is "control: the modules of the two images are there, no others, and no temporary directory" \
	"$(mods /lib/modules)$(mods $KEEP)$(ls -d /tmp/boot-image.* 2>/dev/null)" "$B $C $B $C "
is "control: the image says what it was made from, asked before mkinitfs and of its own tree" "$(grep -c . $F/osrel) $(tail -n 1 $F/osrel)" "$(($(grep -c . /etc/os-release) + 1)) BOOT_IMAGE_INPUTS=\"with of $C\""
is "control: and in which boot it was made" "$(cat /var/lib/boot-image/boot)" "$(cat /proc/sys/kernel/random/boot_id)"
is "the lock is a file of root alone" "$(stat -c '%a %U' $LOCK 2>&1)" "600 root"

# --- 2. One run at a time. ---
SAYS="another run is making the boot image: waiting for it, 3 seconds at most"
# first: a run that is held in mkinitfs, in the background; $p1. second: another; $p2.
first() { : > $F/hold; /bi > $F/out1 2>&1 & p1=$!; wait_until test -s $F/mkinitfs.runs; }
second() { : > $F/out2; /bi > $F/out2 2>&1 & p2=$!; wait_until grep -qF "$SAYS" $F/out2; sleep 0.3; }
there() { if kill -0 "$1" 2>/dev/null; then echo there; else echo gone; fi; }

system; first; second
is "a second run while the first one works says that it waits, once, and makes nothing yet" "$(grep -cxF "boot-image: $SAYS" $F/out2) $(runs)" "1 1"
rm -f /fix/hold; wait $p1; r1=$?; wait $p2; rc=$?; out=$(cat $F/out2)
is "both end well, one after the other" "$r1 $rc $(runs)" "0 0 2"
outcome "the second one has read the versions after the first one was done: B is still the image before" 0 "$NEW" "$DONE"

# apk replaces the kernel under the first one, which then refuses to pair it with the old modules.
system; first; second; installed $E; modules $C; rm -f /fix/hold; wait $p1; r1=$?; wait $p2; rc=$?; out=$(cat $F/out2)
is "a kernel installed under the first run: that one fails" "$r1 $(grep -cxF "boot-image: ERROR: /boot/vmlinuz-lts is kernel $E, the modules are of $C" $F/out1)" "1 1"
outcome "and the second one, which waited, makes the image of the kernel that is there now" 0 "$N=$E $N.bak=$B " \
	"$D/$N starts kernel $E; the image of kernel $B is kept as $D/$N.bak"

system; first; echo half > $D/$N.new; run
outcome "a wait that is too long fails and says so, and the half-written file of the first run stays" 1 "$N=$B $N.bak=$A $N.new=half " \
	"$SAYS" "ERROR: the lock $LOCK could not be taken in 3 seconds: another run holds it" "$NOTHING" "$AGAIN"
is "the first run is still at work" "$(there $p1)" there
rm -f /fix/hold; wait $p1; is "and then ends well" "$? $(esp)" "0 $NEW"

for sig in TERM:143 KILL:137; do
	system; first; echo half > $D/$N.new; second
	kill -${sig%:*} $p2; wait $p2 2>/dev/null; rc=$?
	is "a run killed while it waits (${sig%:*}): the first one's half-written file stays, the first one works on" \
		"$rc $(esp)$(runs) $(there $p1)" "${sig#*:} $N=$B $N.bak=$A $N.new=half 1 there"
	rm -f /fix/hold; wait $p1; is "and the first run ends well" "$? $(esp)" "0 $NEW"
done

system; first; kill -KILL $p1; wait $p1 2>/dev/null; rm -f /fix/mkinitfs.runs
/bi > $F/out2 2>&1 & p2=$!
wait_until test -s $F/mkinitfs.runs
is "a run killed at work does not keep the lock, though its mkinitfs lives on: the next one does not wait" "$(grep -cF "$SAYS" $F/out2) $(runs)" "0 1"
rm -f /fix/hold; wait $p2; is "and ends well" "$? $(esp)" "0 $NEW"

system; mkdir /run/boot-image.lock; run; rmdir /run/boot-image.lock
outcome "a lock that cannot be opened: refused" 1 "$UNTOUCHED" "ERROR: the lock $LOCK cannot be opened" "$NOTHING" "$AGAIN"
is "and nothing was begun: no mkinitfs, no modules put back" "$(runs) $(mods /lib/modules)" "0 $C "
system; printf '#!/bin/sh\nexit 1\n' > /stub/flock; chmod 755 /stub/flock; run; rm -f /stub/flock
outcome "a lock that cannot be taken: refused" 1 "$UNTOUCHED" "ERROR: the lock $LOCK could not be taken in 3 seconds: another run holds it" "$NOTHING" "$AGAIN"
is "and nothing was begun: no mkinitfs, no modules put back" "$(runs) $(mods /lib/modules)" "0 $C "

# --- 3. A failure at each step: the words, and the ESP afterwards. ---
system; : > $F/fail.mkinitfs; echo other > $D/$N.new; run
outcome "mkinitfs fails; a .new that this run did not write stays" 1 "$N=$B $N.bak=$A $N.new=other " \
	"ERROR: mkinitfs could not make the initramfs of kernel $C" "$NOT" "$AGAIN"
is "the modules of the three kernels are there after a failure" "$(mods /lib/modules)" "$A $B $C "
system; : > $F/fail.efi-mkuki; run
outcome "efi-mkuki fails" 1 "$UNTOUCHED" "ERROR: efi-mkuki could not make the image of kernel $C" "$NOT" "$AGAIN"
system; : > $F/fail.initrd; run
outcome "objcopy fails: the image does not show its initramfs" 1 "$UNTOUCHED" "ERROR: the image of kernel $C does not hold its initramfs" "$NOT"
system; rm /etc/testos/secrets/db.key; run
outcome "missing key: refuses, no unsigned replacement" 1 "$UNTOUCHED" "ERROR: no machine db signing material in /etc/testos/secrets" "$NOT" "$AGAIN"
system; : > /etc/testos/secrets/db.crt; run
outcome "empty certificate: refuses, no unsigned replacement" 1 "$UNTOUCHED" "ERROR: no machine db signing material in /etc/testos/secrets" "$NOT" "$AGAIN"
system; : > $F/fail.sbsign; run
outcome "sbsign fails: refuses before publication" 1 "$UNTOUCHED" "ERROR: cannot sign the image of kernel $C" "$NOT" "$AGAIN"
is "sbsign failure did not write the ESP" "$(cat $F/calls)" ""
system; : > $F/fail.sbverify; run
outcome "sbverify fails: refuses before publication" 1 "$UNTOUCHED" "ERROR: cannot verify the signed image of kernel $C" "$NOT" "$AGAIN"
is "sbverify failure did not write the ESP" "$(cat $F/calls)" ""
system; echo "cp 1" > $F/fail; run
outcome "the copy to the ESP fails" 1 "$UNTOUCHED" "$NOT" "$AGAIN"
is "and it says how much was needed and how much is free" "$(printf '%s\n' "$out" | grep -cE '^boot-image: ERROR: cannot write the image to /boot/efi: it needs [0-9]+ KiB, [0-9]+ KiB are free$')" 1
system; : > $F/fail.modules; run
outcome "the modules cannot be synced: no image is written" 1 "$UNTOUCHED" "ERROR: cannot sync /lib/modules before the new image is written" "$NOT" "$AGAIN"
# F178: another file system in the place of the ESP.
system; : > $F/fail.esp; run
outcome "what is mounted there is not the partition of this machine: nothing is written to it" 1 "$UNTOUCHED" \
	"ERROR: nothing is written to /boot/efi: the partition of this machine (/dev/x1) is not mounted at /boot/efi" "$NOTHING" "$AGAIN"
is "and nothing was begun" "$(runs)$(cat $F/calls)" 0
run --unchecked
outcome "nor with --unchecked" 1 "$UNTOUCHED" "$NOTHING"
# F90: what the image is made of is not known. An image of the kernel is better than none.
for half in before after; do
	system; echo $half > $F/fail.inputs; run
	outcome "what it is made of cannot be told ($half mkinitfs): the image is made, and it is said" 0 "$NEW" "$DONE" \
		"WARNING: the image will not say what it was made from: the next package operation makes it again"
	is "and it says nothing that could be taken for an answer" "$(grep -cE '^BOOT_IMAGE_INPUTS="[^ ]+ [^ ]+' $F/osrel)" 0
done
# F93: the word that the ESP is in order is not there: nothing is written to it. With a notice of
# the check its first line is the reason.
UNCHECKED="ERROR: nothing is written to /boot/efi now: it was not checked at this boot. Start the machine again, which checks it"
system; rm /run/esp.checked; run
outcome "the ESP was not checked: nothing is written to it" 3 "$UNTOUCHED" "$UNCHECKED" "$NOT" "$AGAIN"
run lts $C $B
outcome "the same as a hook of apk" 3 "$UNTOUCHED" "$UNCHECKED" "$NOT" "$AGAIN"
for first in "The partition this machine starts from (/boot/efi) is damaged." "The partition this machine starts from (/boot/efi) was not checked: there is no fsck.vfat (package dosfstools)."; do
	system; rm /run/esp.checked; printf '%s\nMore of it.\n' "$first" > /run/os/esp.notice; run
	outcome "a notice: it says why" 3 "$UNTOUCHED" "ERROR: nothing is written to /boot/efi now: $first What to do is in /run/os/esp.notice" "$NOT" "$AGAIN"
done
damaged="The partition this machine starts from (/boot/efi) is damaged."
system; echo "$damaged" > /run/os/esp.notice; run
outcome "a notice beside the word: the notice counts" 3 "$UNTOUCHED" "ERROR: nothing is written to /boot/efi now: $damaged What to do is in /run/os/esp.notice" "$NOT" "$AGAIN"
# The one way in which an old word could stay without a notice: the lock is beside it.
system; mv /run /run-rw; ln -s /run-ro /run; run; left=$(ls /run | tr '\n' ' '); unlink /run; mv /run-rw /run
outcome "/run cannot be written, an old word and the file of the lock are there: it ends at the lock" 1 "$UNTOUCHED" "ERROR: the lock $LOCK cannot be opened"
is "both were there" "$left" "boot-image.lock esp.checked "
is "the run that failed leaves the mark rang apply goes by (T05.12)" "$(ls /var/lib/boot-image)" "$(printf 'modules\nowed')"
: > /run/esp.checked; run
is "and the next one that makes the image takes it away" "$rc $(ls /var/lib/boot-image | tr '\n' ' ')" "0 boot modules "
system; rm /run/esp.checked; run --unchecked
outcome "--unchecked, for the installer and the live medium: the image is made" 0 "$NEW" "$D/$N starts kernel $C; the image of kernel $B is kept as $D/$N.bak"
system; echo "sync 1" > $F/fail; run
outcome "the sync after the copy fails" 1 "$UNTOUCHED" "ERROR: cannot sync /boot/efi after the new image was written beside the old one" "$NOT" "$AGAIN"
system; echo "mv 1" > $F/fail; run
outcome "the first rename fails" 1 "$UNTOUCHED" "ERROR: cannot rename $D/$N to $D/$N.bak" "$NOT" "$AGAIN"

NOSYNC1="ERROR: cannot sync /boot/efi after $D/$N was renamed to $D/$N.bak"
system; echo "sync 2" > $F/fail; run
outcome "the sync after the first rename fails: the image has its name back, and the older one is said to be gone" 1 "$N=$B " "$NOSYNC1" "$NOT; $GONE" "$AGAIN"
system; printf 'sync 2\nsync 3\n' > $F/fail; run
outcome "... and so does the one after the way back: the disk is not vouched for" 1 "$N=$B " "$NOSYNC1" "$NOT; $GONE; /boot/efi cannot be synced: $UNKNOWN"
system; printf 'sync 2\nmv 2\n' > $F/fail; run
outcome "... and the rename back fails: it says where the image is" 1 "$N.bak=$B " "$NOSYNC1" "$NOWHERE; $GONE" "$AGAIN"

NOMV2="ERROR: cannot rename the new image to $D/$N"
system; echo "mv 2" > $F/fail; run
outcome "the second rename fails: the image has its name back" 1 "$N=$B " "$NOMV2" "$NOT; $GONE" "$AGAIN"
system; printf 'mv 2\nmv 3\n' > $F/fail; run
outcome "... and the rename back fails: it says where the image is" 1 "$N.bak=$B " "$NOMV2" "$NOWHERE; $GONE" "$AGAIN"
rm -f /fix/fail; installed $C; run
outcome "a run after that makes the image and keeps the one before it" 0 "$NEW" "$D/$N starts kernel $C; the image of kernel $B is kept as $D/$N.bak"

system; echo "sync 3" > $F/fail; run
outcome "the last sync fails: the image WAS replaced, and it says so" 1 "$NEW" "ERROR: cannot sync /boot/efi after the new image was renamed to $D/$N" \
	"ERROR: the boot image WAS replaced: $D/$N is of kernel $C, $D/$N.bak of kernel $B; $UNKNOWN" "$AGAIN"
is "and does not say that it was not" "$(printf '%s\n' "$out" | grep -c 'NOT replaced')" 0
is "the modules of every kernel the disk may start are kept" "$(mods $KEEP)" "$A $B $C "

# The same kernel again: there is one rename, and nothing to take back.
system; installed $B; echo "mv 1" > $F/fail; run
outcome "the image made again for the same kernel, the rename fails: both images are as they were" 1 "$UNTOUCHED" "$NOMV2" "$NOT" "$AGAIN"
is "and nothing else was renamed" "$(grep -c '^mv$' $F/calls)" 1
# No image under its name: an earlier run was cut off between the two renames.
system; rm -f "/boot/efi/Alpine/$N"; echo "mv 1" > $F/fail; run
outcome "no image under its name, and the rename fails: the older one stays where it is" 1 "$N.bak=$A " "$NOMV2" \
	"ERROR: no new boot image was written: there is no $D/$N, the boot loader starts $D/$N.bak, of kernel $A" "$AGAIN"

# --- 4. The word of the image, os.unlock=ask (T08.1). ---
# word <what> <kernel command line of the file> <what the image has> <line it says, or "">
word() {
	printf '# a comment with os.unlock=ask\n%s\n' "$2" > /etc/kernel/cmdline; run
	is "$1" "$rc [$(tr -s ' \n' ' ' < $F/cmdline | sed 's/^ //; s/ $//')] $(printf '%s\n' "$out" | grep -E 'os\.unlock|WARNING' | sed 's/: the first console will ask.*//')" "0 [$3] $4"
}
LINE='cryptroot=UUID=x root=/dev/mapper/x'
LEFT="boot-image: os.unlock in /etc/kernel/cmdline is left out: only this program sets it"
OTHER="boot-image: WARNING: the initramfs has a file of another feature"
system; word "an initramfs with what the installer's features bring: the image has the word, once" "$LINE" "$LINE os.unlock=ask" ""
system; word "the word written by hand, three times: the image has its own, once, and it says so" "os.unlock=ask $LINE os.unlock=yes os.unlock" "$LINE os.unlock=ask" "$LEFT"
for f in crypto_keyfile.bin etc/keys/root.key root.key usr/lib/cryptsetup/libcryptsetup-token-x.so; do
	system; echo $f > $F/extra
	n=$f; case $f in etc/*) n=etc/keys ;; usr/*) n=lib/cryptsetup ;; esac
	word "$f in the initramfs, the word written by hand: the image is made, without the word" "$LINE os.unlock=ask" "$LINE" "$LEFT
$OTHER: $n"
	is "... and is in place" "$(esp)" "$NEW"
done
system; echo mine > $F/init; word "another init: no word" "$LINE" "$LINE" "boot-image: WARNING: its init is not /usr/share/mkinitfs/initramfs-init"
system; echo mine > $F/findfs; word "another nlplug-findfs: no word" "$LINE" "$LINE" "boot-image: WARNING: its nlplug-findfs is not /sbin/nlplug-findfs"
W="boot-image: WARNING:"
system; : > $F/second; word "a second archive after the first, with a key file, which cpio does not list and the kernel unpacks: no word" "$LINE" "$LINE" \
	"$W the initramfs cannot be unpacked to look into it, or has something after its end"
# A step that fails after it has written everything: right files prove nothing then. The image
# is made all the same.
system; echo 2 > $F/gzip.late
word "the decompressor writes everything and fails, when the two files are taken out: no word" "$LINE" "$LINE" \
	"$W the initramfs cannot be unpacked to look into it, or has something after its end"
is "... and the image is in place" "$(esp)" "$NEW"
while IFS='|' read -r how why; do
	system; echo "$how" > $F/break; run; rm -f /fix/break
	is "$how: no word, and the image is in place" "$rc $(esp)[$(tr -s ' \n' ' ' < $F/cmdline)] $(printf '%s\n' "$out" | grep -F WARNING | sed 's/: the first console will ask.*//')" \
		"0 $NEW[$LINE ] $W $why"
done <<'STEPS'
late cpio -id|the initramfs cannot be unpacked to look into it, or has something after its end
late tr -d \000$|the initramfs cannot be unpacked to look into it, or has something after its end
empty wc -c|the initramfs cannot be unpacked to look into it, or has something after its end
late sed ^usr/|the list of the initramfs cannot be read
late sort /files|the list of the initramfs cannot be read
late grep -vE|the list of the initramfs cannot be read
late uniq -d|the list of the initramfs cannot be read
empty grep -xE (\./)?init|the initramfs does not have one init and one nlplug-findfs
empty grep nlplug-findfs|the initramfs does not have one init and one nlplug-findfs
late grep nlplug-findfs|the initramfs does not have one init and one nlplug-findfs
late mkdir /look|no temporary directory
late cmp /initramfs-init|its init is not /usr/share/mkinitfs/initramfs-init
late cmp nlplug-findfs|its nlplug-findfs is not /sbin/nlplug-findfs
STEPS
# The list itself: the whole initramfs counts as damaged then, and there is no new image.
for how in "1:the decompressor" ":cpio -t"; do
	system; rm -f /fix/gzip.late
	if [ -n "${how%%:*}" ]; then echo "${how%%:*}" > $F/gzip.late; else echo "late ${how#*:}" > $F/break; fi
	run; rm -f /fix/break
	outcome "the list is written whole and then ${how#*:} fails: no image, the one in use stays" 1 "$UNTOUCHED" \
		"ERROR: the initramfs of kernel $C is damaged" "$NOT"
done
system; word "control, after all that: the word" "$LINE" "$LINE os.unlock=ask" ""
system; word "no encrypted root to open: no word" "root=UUID=y os.unlock=ask" "root=UUID=y" "$LEFT"

if [ $fail -eq 0 ]; then echo "boot-image.sh: all checks passed"; else echo "boot-image.sh: FAILURES above"; fi
exit $fail
