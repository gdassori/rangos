#!/bin/sh
# T03.3 end-to-end: nothing listens on the network. What may have a socket, with its port and
# the reason, is the list in test/sockets-guest.sh. Four systems, each with a network card:
#   - core-vm: here;
#   - core-hw and desktop, also without a card: test/services.sh, which boots them;
#   - the installed system: test/installed-network.sh, which installs one.
# All three run the same function, with two listeners of the test's own, which must be found.
# Here also, without a machine: what the list lets through and what it does not.
set -u
unset VARIANT IMAGE EXTRA_DISK DIRECT NET LIVE_FIRST DISK_BUS RTC
. "$(dirname "$0")/common.sh"
cd "$ROOT" || exit 1

fail=0
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*"; fail=1; }
check() { desc=$1; shift; if "$@" >/dev/null 2>&1; then ok "$desc"; else bad "$desc"; fi; }
line() { printf '%s\n' "$out" | grep -qxF -- "$1"; }

echo "== the list"
. test/sockets-guest.sh
check "every socket on it has a protocol, a program, ports, a number of samples and a reason" eval \
  '! printf "%s\n" "$ALLOWED" | grep . | grep -vqE "^(tcp|udp) [^ ]+ [0-9]+ [0-9]+ [0-9]+ .+"'
# judged <samples> <socket>: what not_allowed says of a socket seen in so many samples.
judged() { i=0; while [ "$i" -lt "$1" ]; do echo "$2"; i=$((i + 1)); done | not_allowed; }
check "chronyd on a high UDP port in five samples: allowed" [ -z "$(judged 5 'udp 0.0.0.0:45000 chronyd')" ]
while read -r samples socket; do
  check "$socket in $samples of 12 samples: a listener" [ "$(judged "$samples" "$socket")" = "$socket" ]
done <<'LIST'
9 udp 0.0.0.0:45000 chronyd
1 udp 127.0.0.1:323 chronyd
1 udp 0.0.0.0:123 chronyd
1 tcp 0.0.0.0:45000 chronyd
1 udp 0.0.0.0:45000 chronyd+
1 udp 0.0.0.0:45000 iwd
1 tcp 127.0.0.1:45000 dbus-daemon
1 tcp [::]:22 sshd
1 udp 0.0.0.0:5353 ?
LIST

echo "== core-vm"
uki=out/core-vm/$PRODUCT_ID.efi
[ "$VARIANT" != core-vm ] || uki=out/$PRODUCT_ID.efi
[ -s "$uki" ] || VARIANT=core-vm ./build.sh all || bad "VARIANT=core-vm ./build.sh all"
out=$(NET=1 IMAGE=$uki test/run.sh "$(cat test/sockets-guest.sh)
echo \"ADDRESS=\$(ip -4 -o addr show dev eth0 | grep -c inet)\"
sockets_report" </dev/null)
printf '%s\n' "$out"
check "core-vm: it is on a network" line ADDRESS=1
check "core-vm: nothing listens on the network" line LISTENING=0
check "core-vm: the two listeners of the test are found" line PLANTED=2

[ "$fail" -eq 0 ] && echo "PASS - sockets" || echo "FAIL - sockets"
exit $fail
