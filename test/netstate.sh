#!/bin/sh
# T08.2 end-to-end: the status line and os-netstate (D08.2).
#   test/netstate.sh    needs the images of core-vm and core-hw (./build.sh all, test/variants.sh)
# Three boots, each with a network card:
#   1. core-vm, the file of the Done-check, `cat /run/os/net.state`. OS-READY does not wait for the
#      network, so a slow start says `off` for a moment (F119): it has UP_LIMIT seconds to come up;
#   2. core-vm, where the kernel is the only source: test/netstate-guest.sh, with the status line, a
#      battery from a directory of the test's, Wi-Fi and a captive portal from a stand-in for
#      NetworkManager, and a network whose name attacks tmux;
#   3. core-hw, where NetworkManager is the second source: the same script, with NetworkManager
#      restarted, stopped, and told to disconnect.
# In both the link is killed and comes back, and the CPU time of the service is measured for 60 s.
# Not tested: a real Wi-Fi card (T10.5), a real captive portal, a cable that is pulled (the
# carrier alone; the kernel reports it the same way, and the card is taken away instead).
set -u
unset VARIANT IMAGE EXTRA_DISK DIRECT NET LIVE_FIRST DISK_BUS
. "$(dirname "$0")/common.sh"
cd "$ROOT" || exit 1
[ $# -eq 0 ] || { echo "usage: $0" >&2; exit 2; }
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
uki() { if [ "$1" = "$VARIANT" ]; then echo "out/$PRODUCT_ID.efi"; else echo "out/$1/$PRODUCT_ID.efi"; fi; }

for v in core-vm core-hw; do
	[ -s "$(uki "$v")" ] || { bad "no $(uki "$v"): run ./build.sh all and test/variants.sh first"; exit 1; }
done

UP_LIMIT=30
# Prints the line of the file, then how long it took and the time since the boot, in hundredths.
watch='now() { read -r up _ < /proc/uptime; echo "${up%.*}${up#*.}"; }
from=$(now)
until state=$(cat /run/os/net.state) && [ "$state" = "eth0 up" ] || [ $(($(now) - from)) -ge "$LIMIT" ]; do sleep 0.05; done
echo "$state"
echo "$(($(now) - from)) $(now)"'
out=$(NET=1 IMAGE=$(uki core-vm) test/run.sh "LIMIT=${UP_LIMIT}00
$watch")
rc=$?
out=$(printf '%s\n' "$out" | tr -d '\r')
state=$(printf '%s\n' "$out" | sed '$d')
took=$(printf '%s\n' "$out" | awk 'END { printf "%.2f s, %.2f s after the boot", $1 / 100, $2 / 100 }')
if [ "$rc" -eq 0 ] && [ "$state" = "eth0 up" ]; then
	ok "cat /run/os/net.state prints '$state' after $took (at most $UP_LIMIT s)"
else
	bad "cat /run/os/net.state prints '$state' after $took (exit status $rc), not 'eth0 up' within $UP_LIMIT s"
fi

fields=$(sed -n 's/^const NM_FIELDS: &str = "\(.*\)";$/\1/p' cli/src/netstate.rs)
[ -n "$fields" ] || bad "cli/src/netstate.rs has no NM_FIELDS"
for v in core-vm core-hw; do
	case $v in core-vm) mode=kernel ;; *) mode=networkmanager ;; esac
	echo "== $v"
	guest="cat > /tmp/view-wait.sh <<'@@VIEW-WAIT@@'
$(cat test/view-wait.sh)
@@VIEW-WAIT@@
MODE=$mode
FIELDS='$fields'
DEFAULT_USER=$DEFAULT_USER
$(cat test/netstate-guest.sh)"
	out=$(NET=1 IMAGE=$(uki "$v") CMD_TIMEOUT=${CMD_TIMEOUT:-600} test/run.sh "$guest" 2>&1)
	rc=$?
	printf '%s\n' "$out"
	if [ "$rc" -eq 0 ] && printf '%s\n' "$out" | tr -d '\r' | grep -qx 'netstate-guest: the end'; then
		ok "$v: the guest half ran to its end with every check passing"
	else
		bad "$v: the guest half ran to its end with every check passing (exit status $rc)"
	fi
done
if [ "$fail" -eq 0 ]; then echo "netstate.sh: all checks passed"; else echo "netstate.sh: FAILURES above" >&2; fi
exit $fail
