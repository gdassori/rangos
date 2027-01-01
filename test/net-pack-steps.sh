#!/bin/sh
# T02.17: overlay-hw/usr/libexec/os/net-pack gives back what it took, and only that. No VM: the
# script itself runs in a container of the recipe's branch with stand-ins for mount, umount,
# losetup, veritysetup, flock and modprobe, which write down their calls and fail where they
# are told to. One thing is changed in it: /sys is a directory of ours, /t/sys. Mounting that
# at /sys is not enough: Docker's AppArmor profile forbids writing below /sys by path. Checks:
#   - at each step that can fail: what is released, in which order, and the line in the log;
#   - without the lock (it cannot be opened, or not taken) nothing else is called;
#   - a second call waits while the first holds the lock, then does nothing if the first
#     succeeded and does the work if it failed; a call after `ready` does nothing;
#   - a release that fails is in the log and does not stop the others;
#   - the good way: nothing is released, and only the devices without a driver are announced;
#     the medium and the pack are mounted read-only and without device files, setuid and
#     programs, and the pack is opened with the root hash and the offset of the image.
# test/net-medium.sh does the same work with the real tools, in a VM.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT" || exit 1
. ./recipe.conf
tmp=$(mktemp -d) || exit 1
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/sys/module/firmware_class/parameters" "$tmp/sys/bus/pci/devices/driven/driver" "$tmp/sys/bus/pci/devices/bare"
script=${NET_PACK:-overlay-hw/usr/libexec/os/net-pack}
sed 's|/sys/|/t/sys/|g' "$script" > "$tmp/net-pack" || exit 1
if [ "$(grep -c '/t/sys/' "$tmp/net-pack")" -lt 2 ]; then echo "FAIL - $script names no path below /sys"; exit 1; fi
cat > "$tmp/stand-in" <<'E1'
#!/bin/sh
# FAIL names the calls that fail: "<name> <argument>...", as far as it goes, one per line.
name=${0##*/}
call="$name $*"
[ "$name" = modprobe ] || echo "$call" >> "/t/calls${WHO:-}"
if [ -n "${FAIL:-}" ]; then
	echo "$FAIL" > "/tmp/fail.$$"
	while read -r f; do case $call in "$f"*) exit 1 ;; esac; done < "/tmp/fail.$$"
fi
case $call in
	flock*) exec /bin/busybox flock "$@" ;;
	"losetup -f") echo /dev/loop7 ;;
	"mount -t iso9660"*)
		# The first of two calls stops here, with the lock, until the test lets it go on.
		if [ -n "${HOLD:-}" ]; then : > /t/holding; while [ ! -e /t/go ]; do sleep 0.1; done; fi
		[ -n "${NO_FILE:-}" ] || { mkdir -p /run/net-pack/medium/id && : > /run/net-pack/medium/id/net.img; } ;;
	"umount /run/net-pack/medium") rm -rf /run/net-pack/medium/id ;;
esac
exit 0
E1
cat > "$tmp/steps.sh" <<'E1'
fail=0
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*"; fail=1; }
for t in mount umount losetup veritysetup flock modprobe; do cp /t/stand-in "/usr/sbin/$t"; chmod 755 "/usr/sbin/$t"; done
mkdir -p /etc/os
printf 'FILE=id/net.img\nROOT_HASH=abcd\nHASH_OFFSET=4096\n' > /etc/os/net-pack.conf
RUN=/run/net-pack P=/t/sys/module/firmware_class/parameters/path
fresh() {
	rm -rf $RUN /t/calls* /t/go /t/holding $P; mkdir -p $RUN
	printf %s /old/path > $P; : > /t/sys/bus/pci/devices/bare/uevent; : > /t/sys/bus/pci/devices/driven/uevent
	: > /t/sys/bus/pci/devices/bare/modalias; : > /t/sys/bus/pci/devices/driven/modalias; : > /t/calls
}
run() { sh /t/net-pack --mount sr0 >> $RUN/log 2>&1; }
# released: the calls that give something back, in one line.
released() { grep -E '^(umount|veritysetup close|losetup -d)' /t/calls | sed 's|/run/net-pack/||; s|/dev/||' | tr '\n' ';'; }
# judge <what> <exit status> <wanted releases> <words of the log>
judge() {
	rc=$2 got=$(released)
	if [ "$rc" -ne 0 ] && [ "$got" = "$3" ] && grep -qF -- "sr0: $4" $RUN/log && [ ! -f $RUN/ready ] \
		&& [ "$(od -An -c $P 2>/dev/null)" = "$(printf %s "${PATH_AFTER-/old/path}" | od -An -c)" ]; then
		ok "$1: released: ${got:-nothing}"
	else
		bad "$1: exit $rc, released '$got', wanted '$3'; log: $(tr '\n' '|' < $RUN/log)"
	fi
}
M='umount medium;' L='losetup -d loop7;' V='veritysetup close net-pack;' F='umount fs;'

fresh; FAIL='mount -t iso9660' run; judge "the medium does not mount" $? "" "cannot mount it"
fresh; NO_FILE=1 run; judge "no pack on the medium" $? "$M" "no id/net.img on it"
fresh; FAIL='losetup -f' run; judge "no free loop device" $? "$M" "no loop device"
fresh; FAIL='losetup -r' run; judge "the loop device is taken by another" $? "$M" "no loop device"
fresh; FAIL='veritysetup open' run; judge "the hash does not fit" $? "$L$M" "id/net.img is not the pack"
fresh; FAIL='mount -t squashfs' run; judge "the pack does not mount" $? "$V$L$M" "id/net.img is damaged"
fresh; rm $P; PATH_AFTER=; run; judge "no firmware path to read" $? "$F$V$L$M" "no firmware path"
fresh; ln -s /nowhere/x $RUN/ready
unset PATH_AFTER; run; judge "ready cannot be made, the firmware path is set back" $? "$F$V$L$M" "cannot make $RUN/ready"
# The kernel takes a write of no byte as no write: an empty path goes back as one zero byte.
fresh; : > $P; ln -s /nowhere/x $RUN/ready; run; rc=$?
if [ "$rc" -ne 0 ] && [ "$(od -An -tx1 $P | tr -d ' ')" = 00 ]; then ok "the firmware path was empty: it is set back with a zero byte"
else bad "the firmware path was empty: exit $rc, in it now: $(od -An -c $P)"; fi
fresh; FAIL='mount -t squashfs
veritysetup close' run; judge "a release fails" $? "$V$L$M" "cannot close net-pack"

# nothing <what> <exit status> <calls> <words of the log>
nothing() {
	if [ "$2" -ne 0 ] && [ "$(cat /t/calls)" = "$3" ] && grep -qF -- "sr0: $4" $RUN/log; then
		ok "$1: called: ${3:-nothing}, log: $(grep -F "sr0: " $RUN/log)"
	else
		bad "$1: exit $2, calls: $(tr '\n' ';' < /t/calls), log: $(tr '\n' '|' < $RUN/log)"
	fi
}
fresh; mkdir $RUN/lock; run; nothing "the lock file cannot be opened" $? "" "cannot open $RUN/lock: nothing done"
fresh; FAIL=flock run; nothing "the lock cannot be taken" $? "flock 9" "cannot take the lock $RUN/lock: nothing done"

fresh; run; rc=$?
if [ "$rc" -eq 0 ] && [ -z "$(released)" ] && [ -f $RUN/ready ] && [ "$(od -An -c $P)" = "$(printf %s $RUN/fs/firmware | od -An -c)" ] \
	&& [ "$(cat /t/sys/bus/pci/devices/bare/uevent)" = add ] && [ ! -s /t/sys/bus/pci/devices/driven/uevent ]; then
	ok "the good way: released: nothing; the device without a driver is announced, the other is not"
else
	bad "the good way: exit $rc, released '$(released)', log: $(cat $RUN/log)"
fi
want='losetup -r /dev/loop7 /run/net-pack/medium/id/net.img
mount -t iso9660 -o ro,nodev,nosuid,noexec /dev/sr0 /run/net-pack/medium
mount -t squashfs -o ro,nodev,nosuid,noexec /dev/mapper/net-pack /run/net-pack/fs
veritysetup open /dev/loop7 net-pack /dev/loop7 abcd --hash-offset=4096'
got=$(grep -E '^(mount|losetup -r|veritysetup)' /t/calls | LC_ALL=C sort)
if [ "$got" = "$want" ]; then ok "the good way: read-only, nodev, nosuid, noexec, and the hash and offset of the image"
else bad "the good way: the calls are: $(printf '%s' "$got" | tr '\n' ';')"; fi
: > /t/calls; run; rc=$?
if [ "$rc" -eq 0 ] && [ "$(cat /t/calls)" = "flock 9" ] && [ -f $RUN/ready ]; then ok "a call after ready: called: flock 9, nothing else"
else bad "a call after ready: exit $rc, calls: $(tr '\n' ';' < /t/calls)"; fi

# two <what the first fails at> : the first call stops with the lock, the second comes.
two() {
	fresh
	HOLD=1 WHO=1 FAIL=$1 sh /t/net-pack --mount sr0 >> $RUN/log 2>&1 & one=$!
	n=0; while [ ! -e /t/holding ] && [ $n -lt 100 ]; do sleep 0.1; n=$((n + 1)); done
	WHO=2 sh /t/net-pack --mount sr1 >> $RUN/log 2>&1 & two=$!
	n=0; while [ ! -s /t/calls2 ] && [ $n -lt 100 ]; do sleep 0.1; n=$((n + 1)); done
	sleep 1; while_held=$(tr '\n' ';' < /t/calls2)
	: > /t/go
	wait $one; rc1=$?; wait $two; rc2=$?
}
two ''
if [ "$while_held" = "flock 9;" ] && [ $rc1 -eq 0 ] && [ $rc2 -eq 0 ] && [ "$(cat /t/calls2)" = "flock 9" ]; then
	ok "a second call while the first holds the lock: waits, then finds ready: called: flock 9, nothing else"
else
	bad "a second call: while held '$while_held', exits $rc1 $rc2, calls: $(tr '\n' ';' < /t/calls2)"
fi
two 'veritysetup open'
if [ "$while_held" = "flock 9;" ] && [ $rc1 -eq 1 ] && [ $rc2 -eq 0 ] && [ -f $RUN/ready ] \
	&& grep -q '^mount -t squashfs' /t/calls2 && ! grep -qE '^(umount|losetup -d|veritysetup close)' /t/calls2; then
	ok "a second call after the first failed: takes the lock then, and mounts its own medium"
else
	bad "a second call after a failed first: while held '$while_held', exits $rc1 $rc2, calls: $(tr '\n' ';' < /t/calls2)"
fi
echo "STEPS_END=$fail"
E1
out=$(docker run --rm --network none -v "$tmp":/t \
  "alpine:${ALPINE_BRANCH#v}" sh -c 'sh /t/steps.sh; chown -R '"$(id -u):$(id -g)"' /t' 2>&1)
printf '%s\n' "$out"
if printf '%s\n' "$out" | grep -qx 'STEPS_END=0'; then echo "PASS - net-pack-steps"; exit 0; fi
echo "FAIL - net-pack-steps"
exit 1
