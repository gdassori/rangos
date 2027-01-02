#!/bin/sh
# T11.3 (review of pull request 44): what `installer run` and os-data-init refuse before any
# disk operation, that one install runs at a time, and who releases what. No virtual machine
# and no disk: both scripts run in a container of the image's own Alpine branch (the same
# busybox), where every program that could touch a disk is a stand-in that records its call.
# The "disk" is a device node without a driver behind it, in a container without privileges.
#
#   - a passphrase or password file that is missing, unreadable, empty or cannot work is
#     refused in both modes, with no stand-in called; os-data-init refuses it again by
#     itself, from a file and from stdin;
#   - while one inert install waits (its `apk` is a stand-in that waits), a second one is
#     refused in both modes and the first one's status, log, recovery key and mounts are as
#     they were; the verbs that only read answer at once; when the first one is killed the
#     lock is gone and a new install is accepted;
#   - a run releases what it has mounted or opened, and nothing that somebody else has;
#   - a disk that may not be erased is refused with that reason, whatever its size (T05.12).
#
# Usage: test/installer-run.sh [<overlay directory>]   (default: overlay/ of this checkout;
# another one shows how an older version of the two scripts does)
set -u

if [ -z "${INSTALLER_RUN_FIXTURE:-}" ]; then
	set -e
	TESTDIR=$(cd "$(dirname "$0")" && pwd)
	ROOT=$(dirname "$TESTDIR")
	. "$ROOT/recipe.conf"
	src=$(cd "${1:-$ROOT/overlay}" && pwd)
	# Without the two capabilities that let root read any file: "unreadable" is then real.
	exec docker run --rm --network none --cap-drop DAC_OVERRIDE --cap-drop DAC_READ_SEARCH \
		-e INSTALLER_RUN_FIXTURE=1 -e ALPINE_MIRROR="$ALPINE_MIRROR" -e ALPINE_BRANCH="$ALPINE_BRANCH" \
		-v "$src":/src:ro -v "$TESTDIR/installer-run.sh":/installer-run.sh:ro \
		"alpine:${ALPINE_BRANCH#v}" sh /installer-run.sh
fi

# ---- in the container ----
F=/fix
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
has() { case "$1" in *"$2"*) return 0 ;; *) return 1 ;; esac; }

mkdir -p $F /stub /usr/libexec/os /dev/mapper /etc/os
printf 'ID=testos\nPRETTY_NAME="Test"\n' > /etc/os-release
mkdir -p /etc/os; printf 'ALPINE_MIRROR=%s\nALPINE_BRANCH=%s\n' "$ALPINE_MIRROR" "$ALPINE_BRANCH" > /etc/os/apps-sysroot.conf
# The two scripts as they are, except that they read a made-up /sys, and a made-up processor
# without a name (T11.20: the installer picks its microcode, whatever machine this runs on).
: > $F/cpuinfo
fixture() { sed -e 's#/sys/#/fix/sys/#g' -e 's#/proc/cpuinfo#/fix/cpuinfo#g' -e 's|#/sys}|#/fix/sys}|g' "$1" > "$2" && chmod 755 "$2"; }
fixture /src/usr/sbin/installer /usr/sbin/installer
fixture /src/usr/libexec/os/os-data-init /usr/libexec/os/os-data-init.real

# The disk vdq: 2097152 sectors, with the partitions os-data-init makes.
mknod /dev/vdq b 240 0 && mknod /dev/vdq1 b 240 1 && mknod /dev/vdq2 b 240 2 || exit 1
S=$F/sys/block/vdq
mkdir -p $S/queue $S/vdq1 $S/vdq2/holders $S/holders $F/sys/class/block $F/sys/class/net
echo 2097152 > $S/size; echo 0 > $S/ro; echo 7 > $S/diskseq; echo 512 > $S/queue/logical_block_size
echo 1 > $S/vdq1/partition; echo 2048 > $S/vdq1/start; echo 1048576 > $S/vdq1/size; echo 240:1 > $S/vdq1/dev
echo 2 > $S/vdq2/partition; echo 1050624 > $S/vdq2/start; echo 1046488 > $S/vdq2/size; echo 240:2 > $S/vdq2/dev
ln -s ../../block/vdq $F/sys/class/block/vdq
for p in 1 2; do ln -s ../../block/vdq/vdq$p $F/sys/class/block/vdq$p; done

# The stand-ins, one program under many names. $F/calls: every call that would change a
# disk, a mount or a mapping. $F/mounts: the mount points. $F/fail.<name>: that one fails.
# $F/fail.<name>.<first argument>: only that call of it does. $F/hold.<name>: that one
# waits until the file is gone.
cat > /stub/stand-in <<'STUB'
#!/bin/sh
F=/fix
me=${0##*/}
for last in "$@"; do :; done
case $me in
	mountpoint) grep -qxF -- "$last" $F/mounts; exit ;;
	ip) echo "default via 192.0.2.1 dev eth0"; exit 0 ;;
	# The disk is a blank one, and all of it can be read (test/boot-medium.sh has the others).
	# Its size is $F/bytes (`size`); without that file it is not known, and the installer does not
	# ask apk what the packages take.
	blockdev) case $1 in --getss) echo 512 ;; *) cat $F/bytes 2>/dev/null ;; esac; exit ;;
	blkid) cat $F/blkid 2>/dev/null; exit 0 ;;
	dd)
		case "$*" in *if=/dev/vdq*) ;; *) exec busybox dd "$@" ;; esac
		of= bs= count=
		for a; do case $a in of=* | bs=* | count=*) eval "$a" ;; esac; done
		head -c $((bs * count)) /dev/zero > "${of:-/dev/stdout}"; exit ;;
	getent | modprobe | mdev | partprobe | lsof) exit 0 ;;
esac
[ "$me $*" != "os-data-init --is-boot-medium /dev/vdq" ] || exit 1
[ "$me $*" != "os-data-init --check /dev/vdq" ] || exit 0
echo "$me $*" >> $F/calls
if [ -e $F/hold.$me ]; then
	echo $$ > $F/pid.$me; echo $PPID > $F/ppid.$me
	while [ -e $F/hold.$me ]; do sleep 0.1; done
fi
if [ -e $F/fail.$me ] || [ -e "$F/fail.$me.${1##*/}" ]; then exit 1; fi
H=$F/sys/block/vdq/vdq2/holders/dm-0
case "$me $1" in
	"mount "*) echo "$last" >> $F/mounts ;;
	"umount "*) grep -vxF -- "$last" $F/mounts > $F/mounts.new; mv $F/mounts.new $F/mounts
		rm -rf "$last"/* ;; # what was written there went to the file system that is gone
	"cryptsetup luksOpen")
		mknod /dev/mapper/root b 240 9
		mkdir -p $H/dm; echo root > $H/dm/name; echo 240:9 > $H/dev ;;
	"cryptsetup luksClose") rm -rf /dev/mapper/root $H ;;
	"sgdisk -f") echo 1050624 ;;
	"sgdisk -E") echo 2097118 ;;
	"sgdisk -i")
		if [ "$2" = 1 ]; then echo "First sector: 2048 (at 1 MiB)"; echo "Partition size: 1048576 sectors"
		else echo "First sector: 1050624 (at 513 MiB)"; echo "Partition size: 1046488 sectors"; fi ;;
	"os-data-init "*)
		while [ $# -gt 1 ]; do
			if [ "$1" = --recovery-key-file ]; then echo made-by-the-stand-in > "$2"; fi
			shift
		done
		echo /mnt >> $F/mounts; mknod /dev/mapper/root b 240 9 ;;
	"apk "*) exit 1 ;;
esac
exit 0
STUB
chmod 755 /stub/stand-in
for n in mountpoint blockdev dd ip getent modprobe mdev partprobe blkid lsof mount umount cryptsetup sgdisk \
	mkfs.vfat mkfs.ext4 apk chroot; do ln -s stand-in /stub/$n; done
export PATH=/stub:/usr/sbin:/usr/bin:/sbin:/bin
stub_layout() { ln -sf /stub/stand-in /usr/libexec/os/os-data-init; }
real_layout() { ln -sf os-data-init.real /usr/libexec/os/os-data-init; }

fresh() {
	rm -rf /run/installer /mnt/* $F/calls $F/mounts $F/blkid $F/bytes $S/holders/* $F/fail.* $F/hold.* $F/pid.* $F/ppid.* /dev/mapper/root $S/vdq2/holders/dm-0
	: > $F/calls; : > $F/mounts
}
P=$F/secret.pass
U=$F/secret.user
secret() { head -c 18 /dev/urandom | base64 | tr -d '\n'; }
good() { rm -f $P $U; secret > $P; secret > $U; }
# run_it <mode> [<passphrase file>]: `installer run` in that mode; $out, $rc.
bg() { [ "$1" = background ] && echo --background; }
run_it() {
	# KILL after TERM, and a file, not a pipe: an install that should have been refused and
	# waits in a stand-in instead must fail its check, not hang the test.
	o=$(mktemp -p $F)
	timeout -k 2 40 installer run --disk /dev/vdq --confirm-name vdq --user tester \
		--passphrase-file "${2:-$P}" --user-password-file $U $(bg "$1") > "$o" 2>&1 < /dev/null
	rc=$?
	out=$(cat "$o"); rm -f "$o"
}
# wait_until <command...>: up to 20 s
wait_until() { wu=0; until "$@"; do wu=$((wu + 1)); [ $wu -lt 200 ] || return 1; sleep 0.1; done; }
status() { sed -n 1p /run/installer/install.status 2>/dev/null; }
ended() { case $(status) in failed* | done) return 0 ;; esac; return 1; }
lock_free() { [ ! -e /run/installer.lock ] || flock -n /run/installer.lock true; }
calls() { cat $F/calls; }
released() { [ ! -s $F/mounts ] && [ ! -e /dev/mapper/root ]; }

# --- 1. The secrets, refused before any disk operation. ---
stub_layout
# refused <mode> <what> <text of the refusal> [<passphrase file>]
refused() {
	run_it "$1" "${4:-$P}"
	if [ $rc -eq 1 ] && has "$out" "$3" && [ ! -s $F/calls ] && [ ! -e /run/installer/install.status ]; then
		ok "$1: $2: refused, no program that touches a disk was called"
	else
		wait_until ended
		bad "$1: $2: refused, no program that touches a disk was called (exit status $rc; called: $(calls | cut -d' ' -f1 | sort -u | tr '\n' ' '))"
		printf '%s\n' "$out" | sed 's/^/  | /'
	fi
	wait_until lock_free
}
for mode in synchronous background; do
	fresh; good; rm $P; refused $mode "a missing passphrase file" "no such passphrase_file"
	fresh; good; chmod 000 $P; refused $mode "an unreadable passphrase file" "it cannot be read"
	fresh; good; : > $P; refused $mode "an empty passphrase file" "it is empty"
	fresh; good; echo > $P; refused $mode "a passphrase file with one line break and nothing else" "only a line break"
	fresh; good; echo >> $P; refused $mode "a passphrase file with a line break at its end" "cannot be typed"
	fresh; good; { cat $P $P $P $P $P $P $P $P $P $P $P $P $P $P $P $P $P $P $P $P $P $P $P $P > $P.long; }; mv $P.long $P
	refused $mode "a passphrase of 576 bytes" "longer than the 512"
	fresh; good; rm $U; refused $mode "a missing password file" "no such user_password_file"
	fresh; good; chmod 000 $U; refused $mode "an unreadable password file" "it cannot be read"
	fresh; good; : > $U; refused $mode "an empty password file" "it is empty"
	fresh; good; echo > $U; refused $mode "a password file with one line break and nothing else" "only a line break"
	fresh; good; { echo; echo root:x; } >> $U; refused $mode "a password file with a second line" "more than one line"
	fresh; good; printf '\r\n' >> $U; refused $mode "a password file with a carriage return" "carriage return"
done
fresh; good; refused background "the passphrase from stdin (--passphrase-file -)" "cannot read the passphrase from stdin" -
fresh; good; echo >> $U; run_it synchronous
if grep -q "^os-data-init " $F/calls; then ok "control: a good passphrase and a password line that ends with a line break are accepted"; else bad "control: good secrets are accepted: $out"; fi

# --- 1b. A disk that may not be erased: refused with that reason, by the real os-data-init,
# before its size is looked at. Of two sizes: too small for the system, and large enough. ---
real_layout
size() { echo $(($1 * 1048576)) > $F/bytes; } # in MiB
medium() { echo '/dev/vdq: LABEL="live" TYPE="iso9660"' > $F/blkid; }
for mib in 504 16384; do
	for mode in synchronous background; do
		fresh; good; medium; size $mib
		refused $mode "the boot medium, of $mib MiB" "installer: run: /dev/vdq looks like the boot medium; refusing before touching the disk"
		fresh; good; mkdir -p $S/holders/dm-5; size $mib
		refused $mode "a disk in use, of $mib MiB" "installer: run: /dev/vdq (or a partition of it) is mounted or in use; refusing before touching the disk"
	done
done
# asked <what> <exit status> [<text>]: os-data-init --check, which needs no passphrase.
asked() {
	out=$(/usr/libexec/os/os-data-init --check /dev/vdq 2>&1); rc=$?
	if [ $rc -eq "$2" ] && has "$out" "${3:-}" && [ -n "$out" -o $rc -eq 0 ] && [ ! -s $F/calls ]; then ok "os-data-init --check: $1: exit status $rc, nothing is changed"; else bad "os-data-init --check: $1 (exit status $rc: $out; called: $(calls))"; fi
}
fresh; size 1024; asked "a disk that may be erased" 0
fresh; size 1024; medium; asked "the boot medium" 1 "refusing: /dev/vdq looks like the boot medium"
fresh; mkdir -p $S/holders/dm-5; size 1024; asked "a disk in use" 1 "is mounted or in use"
fresh; asked "a disk that cannot be looked at (F141)" 1 "it cannot be told whether /dev/vdq is the boot medium"
stub_layout

# --- 2. os-data-init by itself: the same refusal at the boundary. ---
layout() { size 1024; out=$(/usr/libexec/os/os-data-init.real --yes --recovery-key-file $F/key "$@" /dev/vdq 2>&1); rc=$?; }
boundary() {
	if [ $rc -eq 1 ] && has "$out" "$2" && [ ! -s $F/calls ]; then
		ok "os-data-init: $1: refused, no sgdisk, no cryptsetup, no mkfs"
	else
		bad "os-data-init: $1: refused, no sgdisk, no cryptsetup, no mkfs (exit status $rc; called: $(calls | cut -d' ' -f1 | sort -u | tr '\n' ' '))"
	fi
}
fresh; good; : > $P; layout --passphrase-file $P; boundary "an empty file" "is empty"
fresh; good; chmod 000 $P; layout --passphrase-file $P; boundary "an unreadable file" "cannot be read"
fresh; good; echo >> $P; layout --passphrase-file $P; boundary "a file with a line break at its end" "line break"
fresh; layout --passphrase-file - < /dev/null; boundary "nothing on stdin" "is empty"
fresh; good; echo > $P; layout --passphrase-file - < $P; boundary "one line break on stdin" "line break"
left=$(ls /tmp | wc -l)
if [ "$left" -eq 0 ]; then ok "os-data-init: no temporary file is left after the refusals"; else bad "os-data-init: $left temporary files are left after the refusals"; fi

# --- 3. os-data-init releases what it has opened when it fails, and hands over when not. ---
count() { grep -c "^$1" $F/calls; }
fresh; good; layout --passphrase-file $P --target /mnt
if [ $rc -eq 0 ] && [ "$(cat $F/mounts)" = /mnt ] && [ -e /dev/mapper/root ] && [ "$(count umount)$(count 'cryptsetup luksClose')" = 00 ]; then
	ok "os-data-init --target: exit status 0, the mount and the mapping are handed over"
else
	bad "os-data-init --target: exit status 0, the mount and the mapping are handed over (exit status $rc)"
	printf '%s\n' "$out" | sed 's/^/  | /'
fi
fresh; good; layout --passphrase-file $P
if [ $rc -eq 0 ] && released && [ "$(count 'umount')$(count 'cryptsetup luksClose')" = 11 ]; then ok "os-data-init without --target: both released, once"; else bad "os-data-init without --target: both released, once (exit status $rc)"; fi
fresh; good; : > $F/fail.mkfs.ext4; layout --passphrase-file $P --target /mnt
if [ $rc -ne 0 ] && released && [ "$(count 'umount')$(count 'cryptsetup luksClose')" = 01 ]; then ok "os-data-init, mkfs.ext4 fails: the mapping it opened is closed, nothing is unmounted"; else bad "os-data-init, mkfs.ext4 fails: the mapping it opened is closed, nothing is unmounted (exit status $rc, $(count umount) umount, $(count 'cryptsetup luksClose') luksClose)"; fi
fresh; good; : > $F/fail.mount; layout --passphrase-file $P --target /mnt
if [ $rc -ne 0 ] && released && [ "$(count 'umount')$(count 'cryptsetup luksClose')" = 01 ]; then ok "os-data-init, the mount fails: the mapping it opened is closed, nothing is unmounted"; else bad "os-data-init, the mount fails: the mapping it opened is closed, nothing is unmounted (exit status $rc, $(count umount) umount, $(count 'cryptsetup luksClose') luksClose)"; fi
fresh; good; : > /mnt/home; layout --passphrase-file $P --target /mnt
if [ $rc -ne 0 ] && released && [ "$(count 'umount /mnt')$(count 'cryptsetup luksClose')" = 11 ]; then ok "os-data-init, a failure after the mount: unmounted and closed"; else bad "os-data-init, a failure after the mount: unmounted and closed (exit status $rc, $(count umount) umount, $(count 'cryptsetup luksClose') luksClose)"; fi
fresh; good; mknod /dev/mapper/root b 240 9; : > $F/fail.cryptsetup.luksOpen; layout --passphrase-file $P --target /mnt
if [ $rc -ne 0 ] && [ -e /dev/mapper/root ] && [ "$(count 'cryptsetup luksOpen')$(count 'cryptsetup luksClose')" = 10 ]; then ok "os-data-init, luksOpen fails: a mapping it did not open is left alone"; else bad "os-data-init, luksOpen fails: a mapping it did not open is left alone"; fi
fresh; good; size 1024; : > $F/hold.mkfs.ext4
/usr/libexec/os/os-data-init.real --yes --recovery-key-file $F/key --passphrase-file $P --target /mnt /dev/vdq > /dev/null 2>&1 &
pid=$!
wait_until [ -s $F/ppid.mkfs.ext4 ]; kill -TERM $pid; rm -f $F/hold.mkfs.ext4; wait $pid; rc=$?
if [ $rc -eq 143 ] && released && [ "$(count 'cryptsetup luksClose')" = 1 ]; then ok "os-data-init, stopped with TERM: the mapping it opened is closed (exit status 143)"; else bad "os-data-init, stopped with TERM: the mapping it opened is closed (exit status $rc, $(count 'cryptsetup luksClose') luksClose)"; fi

# --- 3b. Screen or serial line (T02.19): said before the disk is touched. ---
# consoles <what> <regular expression> <descriptor 0> [<option>]: the first lines of a run.
consoles() {
	fresh; good
	out=$(timeout -k 2 40 installer run --disk /dev/vdq --confirm-name vdq --user tester \
		--passphrase-file $P --user-password-file $U $4 2>&1 < "$3"); rc=$?
	if [ "$(printf '%s\n' "$out" | grep -cE "$2")" = "$5" ]; then ok "$1"; else bad "$1"; printf '%s\n' "$out" | head -n 5 | sed 's/^/  | /'; fi
}
ONSCREEN='^installer: (the installed system will ask for the passphrase of the disk on its screen$|NOTE: this command runs on the serial line )'
ONSERIAL='^installer: the installed system will ask for the passphrase of the disk on its serial line ttyS0, not on its screen$'
# A file of that name is enough: it is the name of the descriptor that is looked at.
[ -e /dev/ttyS9 ] || : > /dev/ttyS9
consoles "by default the installed system asks on its screen" "$ONSCREEN" /dev/null "" 1
consoles "the same install started on a serial line: the default stays, and a note says so" "$ONSCREEN" /dev/ttyS9 "" 2
consoles "with --serial-console it asks on its serial line" "$ONSERIAL" /dev/ttyS9 --serial-console 1
consoles "and there is no note" "$ONSCREEN" /dev/ttyS9 --serial-console 0
fresh; installer set serial_console yes; good; keep=$(cat /run/installer/state)
out=$(installer set serial_console ttyS0 2>&1); rc=$?
if [ $rc -eq 1 ] && has "$out" "yes or no, not 'ttyS0'" && [ "$(cat /run/installer/state)" = "$keep" ]; then ok "set serial_console: yes or no, nothing else"; else bad "set serial_console: yes or no, nothing else ($out)"; fi
run_it synchronous
if printf '%s\n' "$out" | grep -qE "$ONSERIAL"; then ok "what the wizard recorded counts for the install"; else bad "what the wizard recorded counts for the install"; fi
fresh; good
printf '%s\n' 'disk = "/dev/vdq"' 'confirm_name = "vdq"' "passphrase_file = \"$P\"" 'user = "tester"' "user_password_file = \"$U\"" 'serial_console = "maybe"' > $F/answers
out=$(installer run --answers $F/answers 2>&1 < /dev/null); rc=$?
if [ $rc -eq 1 ] && has "$out" "serial_console is yes or no, not 'maybe'" && [ ! -s $F/calls ]; then ok "an answers file with another value is refused before the disk is touched"; else bad "an answers file with another value is refused before the disk is touched ($out)"; fi

# --- 4. The installer releases what this run has acquired, and only that. ---
fresh; good; run_it synchronous
want='umount /mnt/boot/efi
umount /mnt
cryptsetup luksClose root'
if [ $rc -eq 1 ] && released && [ "$(grep -E '^umount|luksClose' $F/calls)" = "$want" ]; then
	ok "installer, apk fails: the ESP, the root and the mapping are released, in that order, and nothing else is tried"
else
	bad "installer, apk fails: the ESP, the root and the mapping are released, in that order, and nothing else is tried (exit status $rc)"
fi
fresh; good; : > $F/fail.mount; run_it synchronous
if [ $rc -eq 1 ] && released && [ "$(count 'umount')$(count 'umount /mnt$')$(count 'cryptsetup luksClose')" = 111 ]; then ok "installer, the mount of the ESP fails: only the root and the mapping are released"; else bad "installer, the mount of the ESP fails: only the root and the mapping are released (exit status $rc)"; fi
# A layout that fails while somebody else has mounted /mnt and opened the mapping.
fresh; good; : > $F/fail.os-data-init; : > $F/hold.os-data-init
( run_it synchronous; echo $rc > $F/rc ) &
wait_until [ -s $F/pid.os-data-init ]
echo /mnt >> $F/mounts; mknod /dev/mapper/root b 240 9
rm -f $F/hold.os-data-init; wait
if [ "$(cat $F/rc)" = 1 ] && [ "$(cat $F/mounts)" = /mnt ] && [ -e /dev/mapper/root ] && [ "$(count umount)$(count cryptsetup)" = 00 ]; then
	ok "installer, os-data-init fails: a mount and a mapping of somebody else are left alone"
else
	bad "installer, os-data-init fails: a mount and a mapping of somebody else are left alone ($(count umount) umount, $(count cryptsetup) cryptsetup)"
fi
# TERM while os-data-init works: acted on when it has ended, with what it handed over known.
fresh; good; : > $F/hold.os-data-init
( run_it synchronous; echo $rc > $F/rc ) &
wait_until [ -s $F/ppid.os-data-init ]; kill -TERM "$(cat $F/ppid.os-data-init)"; rm -f $F/hold.os-data-init; wait
if [ "$(cat $F/rc)" = 143 ] && released && [ "$(count apk)" = 0 ]; then ok "installer, TERM during the layout: what os-data-init handed over is released (exit status 143), nothing is installed"; else bad "installer, TERM during the layout: what os-data-init handed over is released (exit status $(cat $F/rc), $(count apk) apk)"; fi
real_layout
fresh; good; size 1024; : > $F/fail.mkfs.ext4; run_it synchronous
if [ $rc -eq 1 ] && released && [ "$(count umount)$(count 'cryptsetup luksClose')" = 01 ]; then ok "installer with the real os-data-init, mkfs.ext4 fails: closed once, by os-data-init"; else bad "installer with the real os-data-init, mkfs.ext4 fails: closed once, by os-data-init (exit status $rc, $(count umount) umount, $(count 'cryptsetup luksClose') luksClose)"; fi
stub_layout

# --- 5. One install at a time. ---
snapshot() {
	cat /run/installer/install.status /run/installer/install.log /run/installer/recovery-key $F/mounts 2>/dev/null
	ls -l /dev/mapper; ls /run/installer
}
# first <mode>: an inert install that waits in its `apk`; $first is its process.
first() {
	fresh; good; installer set nothing none; : > $F/hold.apk
	if [ "$1" = background ]; then
		run_it background
	else
		( run_it synchronous; echo $rc > $F/rc ) &
	fi
	wait_until [ -s $F/ppid.apk ] || bad "the first install ($1) did not start: $out"
	first=$(cat $F/ppid.apk)
}
second() {
	before=$(snapshot); n=$(wc -l < $F/calls)
	run_it "$2"
	sleep 0.5
	if [ $rc -eq 1 ] && has "$out" "another install is running" && [ "$(snapshot)" = "$before" ] && [ "$(wc -l < $F/calls)" = "$n" ] && kill -0 "$first" 2>/dev/null; then
		ok "a $1 install runs, a $2 one is refused: status, log, recovery key, mounts and mapping of the first are as they were, nothing was called"
	else
		bad "a $1 install runs, a $2 one is refused: status, log, recovery key, mounts and mapping of the first are as they were, nothing was called (exit status $rc: $out)"
	fi
}
stop_first() { rm -f $F/hold.apk; wait_until lock_free; wait_until released; }

# While the first one lays the disk out there is no mount and no mapping yet: only the lock
# can refuse the second.
fresh; good; installer set nothing none; : > $F/hold.os-data-init
( run_it synchronous; echo $rc > $F/rc ) &
wait_until [ -s $F/ppid.os-data-init ]; first=$(cat $F/ppid.os-data-init)
second "synchronous (in its layout)" synchronous
second "synchronous (in its layout)" background
rm -f $F/hold.os-data-init; stop_first; wait

first background
second background background
second background synchronous
slow=
for v in "plan --disk /dev/vdq" "show install" "disks" "summary" "said" "recovery-key" "priv-words" "get user"; do
	timeout 3 installer $v > $F/verb 2>&1 || slow="$slow '$v'"
	if [ "$v" = "show install" ] && ! grep -q '^running' $F/verb; then slow="$slow '$v': $(cat $F/verb)"; fi
done
timeout 1 installer log > $F/verb 2>/dev/null; grep -q "install onto" $F/verb || slow="$slow 'log'"
if [ -z "$slow" ]; then ok "the verbs that only read answer while the install runs (plan, show, disks, summary, said, recovery-key, priv-words, get, log)"; else bad "verbs that failed or waited while the install runs:$slow"; fi
holds() { ls -l "/proc/$1/fd" 2>/dev/null | grep -c installer.lock; }
if [ "$(holds "$first")" -ge 1 ] && [ "$(holds "$(cat $F/pid.apk)")" = 0 ]; then ok "the install holds the lock's descriptor, the program it runs does not"; else bad "the install holds the lock's descriptor ($(holds "$first")), the program it runs does not ($(holds "$(cat $F/pid.apk)"))"; fi

# TERM: the first one cleans up, says how it ended, and the next one is accepted.
kill -TERM "$first"; stop_first; wait_until ended
if [ "$(status)" = "failed 143" ] && released && [ "$(count 'umount /mnt$')$(count 'cryptsetup luksClose')" = 11 ]; then ok "the first one stopped with TERM: released by itself, status 'failed 143'"; else bad "the first one stopped with TERM: released by itself, status 'failed 143' (it is '$(status)')"; fi
: > $F/calls; rm -f $F/ppid.apk; : > $F/hold.apk; run_it background
if [ $rc -eq 0 ] && wait_until [ -s $F/ppid.apk ] && [ "$(status)" = running ]; then ok "and a new install is accepted"; else bad "and a new install is accepted (exit status $rc: $out)"; fi

# KILL: no cleanup is possible; the lock goes with the process although its child lives on.
first=$(cat $F/ppid.apk); child=$(cat $F/pid.apk)
kill -KILL "$first"
if wait_until lock_free && kill -0 "$child" 2>/dev/null; then ok "killed with KILL: the lock is free at once, while the program it had started still runs"; else bad "killed with KILL: the lock is free at once, while the program it had started still runs"; fi
out=$(installer show install)
if has "$out" "its process was killed"; then ok "show install says so: $out"; else bad "show install says that it was killed: $out"; fi
n=$(wc -l < $F/calls); run_it background
if [ $rc -eq 1 ] && has "$out" "already exists" && [ "$(wc -l < $F/calls)" = "$n" ]; then ok "what it left open refuses the next install before the disk is touched"; else bad "what it left open refuses the next install before the disk is touched (exit status $rc: $out)"; fi
kill -KILL "$child"; : > $F/mounts; rm -f /dev/mapper/root $F/ppid.apk; run_it background
if [ $rc -eq 0 ] && wait_until [ -s $F/ppid.apk ]; then ok "with that given back a new install is accepted, whatever the old status says"; else bad "with that given back a new install is accepted, whatever the old status says (exit status $rc: $out)"; fi
stop_first

first synchronous
second synchronous synchronous
second synchronous background
stop_first; wait

# Five at the same moment, and the verbs that look at the lock all the while.
fresh; good; : > $F/hold.apk
(while [ -e $F/hold.apk ]; do installer show install; installer disks; done) > /dev/null 2>&1 &
for i in 1 2 3 4 5; do ( run_it synchronous; echo $rc > $F/rc.$i ) & done
wait_until [ -s $F/ppid.apk ]; sleep 3
n=$(count os-data-init)
stop_first; wait
if [ "$n" = 1 ]; then ok "five installs started at the same moment: one laid the disk out"; else bad "five installs started at the same moment: $n laid the disk out"; fi

if [ $fail -eq 0 ]; then echo "installer-run.sh: all checks passed"; else echo "installer-run.sh: FAILURES above"; fi
exit $fail
