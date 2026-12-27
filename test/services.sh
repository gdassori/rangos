#!/bin/sh
# T03.9 end-to-end: the services of the hardware variants (D03.1, D03.5). Uses the builds
# test/variants.sh leaves in out/ (each built here if it is missing). For core-hw and for
# desktop, booted with a wired network card and without any (twice for the time, once for a shell):
#   - it reaches OS-READY both ways, and with the card less than 2 s later than without, or on
#     a slow runner in the usual ratio and less than 3 s (`card_in_time` in test/common.sh, F91):
#     the boot does not wait for the network (DHCP in the boot runlevel cost 3.5 s, F17).
#     core-hw also stays under the 5 s of T02.3, or on a slow runner in the usual ratio to
#     core-vm (`in_time` in test/common.sh, F88); desktop has none here (test/boot-times.sh);
#   - every service of D03.1's table that has landed is started (`rc-status -a`). Those another
#     task owns are listed as `skip` with that task, never as `ok`;
#   - the only swap is the one in memory, and the kernel has nothing to resume from (T04.4);
#   - `nmcli -t device` shows eth0:ethernet:connected, and NetworkManager is alone on the
#     interface: `networking` is not started, no DHCP client runs beside it, and the one IPv4
#     address of eth0 is the one NetworkManager gave;
#   - the unprivileged user can drive nmcli (auth-polkit=false), the installer's `net-state`
#     and the Wi-Fi list it reads answer;
#   - nothing listens on the network: twelve samples of `ss -lntup`, a second apart. The one
#     socket allowed is chronyd's while it looks up its NTP pool: the resolver binds a UDP
#     socket to a high port, new for each lookup, for 5 s at most. The same port in more than
#     eight samples is a listener, and so are a TCP socket, a low port and any other owner. A
#     listener the test plants must be found.
# And that none of it is in core-vm, which keeps mdev and ifupdown-ng (QC4 b).
# Not tested: a Wi-Fi association (T03.1), real hardware, the boot-time budget (T03.2).
set -u
unset VARIANT SOURCE_DATE_EPOCH IMAGE EXTRA_DISK DIRECT NET LIVE_FIRST DISK_BUS
. "$(dirname "$0")/common.sh"
cd "$ROOT" || exit 1

fail=0
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*"; fail=1; }
check() { desc=$1; shift; if "$@" >/dev/null 2>&1; then ok "$desc"; else bad "$desc"; fi; }
no() { ! "$@"; }
dir() { if [ "$1" = "$VARIANT" ]; then echo out; else echo "out/$1"; fi; }
# line <whole line>: the guest printed exactly that line.
line() { printf '%s\n' "$out" | grep -qxF -- "$1"; }

for v in $VARIANTS; do
  if [ ! -s "$(dir "$v")/$PRODUCT_ID.efi" ] || [ ! -d "$(dir "$v")/rootfs/etc/runlevels" ]; then
    echo "no $(dir "$v")/$PRODUCT_ID.efi: building $v first"
    VARIANT=$v ./build.sh all || bad "VARIANT=$v ./build.sh all"
  fi
done

echo "== core-vm keeps its own services"
r=$(dir core-vm)/rootfs
check "core-vm: networking (DHCP on eth0) is in the boot runlevel" test -L "$r/etc/runlevels/boot/networking"
check "core-vm: the default runlevel holds os-netstate and os-ready and nothing else" \
  test "$(ls "$r/etc/runlevels/default" | tr '\n' ' ')" = "os-netstate os-ready "
check "core-vm: no NetworkManager, no file of overlay-hw/" eval \
  'no test -e "$r/usr/sbin/NetworkManager" && no test -e "$r/etc/NetworkManager" && no cmp -s overlay-hw/etc/network/interfaces "$r/etc/network/interfaces"'

# The guest's side, as root on the serial console. Each verdict is a line of its own.
guest=$(cat <<'GUEST'
export EINFO_COLOR=NO NO_COLOR=1 TERM=dumb
i=0
while [ -e /sys/class/net/eth0 ] && [ "$i" -lt 20 ] \
	&& ! nmcli -t device | grep -q '^eth0:ethernet:connected:'; do sleep 1; i=$((i + 1)); done
echo "waited $i s for eth0 after the shell"
echo '$ rc-status -a'
rc-status -a | cat
echo '$ nmcli -t device'
nmcli -t device | cat
# listeners <samples>: the sockets that are not one of chronyd's lookups, one per line.
listeners() {
	: > /tmp/ss
	n=0
	while [ "$n" -lt "$1" ]; do
		[ "$n" -eq 0 ] || sleep 1
		ss -H -lntup >> /tmp/ss
		n=$((n + 1))
	done
	awk '{ port = $5; sub(/.*:/, "", port); k = $1 " " $5 " " $7; seen[k]++
		if ($1 != "udp" || port + 0 < 32768 || $7 !~ /^users:\(\("chronyd",[^()]*\)\)$/) bad[k] = 1 }
		END { for (k in seen) if (k in bad || seen[k] > 8) print k }' /tmp/ss
}
echo '$ ss -lntup, twelve times (samples, socket)'
found=$(listeners 12)
sort /tmp/ss | uniq -c
echo "listeners: ${found:-none}"
echo "LISTENING=$(printf '%s' "$found" | grep -c .)"
nc -l -p 40000 > /dev/null 2>&1 &
sleep 1
echo "PLANTED=$(listeners 1 | grep -c '^tcp .*:40000 ')"
kill $! 2>/dev/null
echo "DHCP_CLIENTS=$(ps -o args | grep -c -E '^[^ ]*(udhcpc|dhcpcd|dhclient)( |$)')"
echo "KERNEL_ADDR=$(ip -4 -o addr show dev eth0 2>/dev/null | awk '{ print $4 }' | tr '\n' ' ')"
echo "NM_ADDR=$(nmcli -g IP4.ADDRESS device show eth0 2>/dev/null | tr '\n' ' ')"
echo "NET_STATE=$(installer net-state)"
nmcli -t -f signal,ssid device wifi list > /tmp/wifi.list 2>&1; echo "WIFI_LIST=$? $(wc -c < /tmp/wifi.list)"
echo "SWAPS=$(awk 'NR > 1 { print $1, $5 }' /proc/swaps | tr '\n' ' ')"
echo "RESUME=$(grep -c resume /proc/cmdline) SWAPPINESS=$(cat /proc/sys/vm/swappiness)"
echo "SYSLOG=$(logread | grep -c 'syslogd started')"
if [ -e /sys/class/net/eth0 ]; then
	su -s /bin/sh @USER@ -c 'nmcli device disconnect eth0 && nmcli device connect eth0'
	echo "USER_NMCLI=$?"
fi
echo GUEST_END=1
GUEST
)
guest=$(printf '%s\n' "$guest" | sed "s/@USER@/$DEFAULT_USER/")

# started <service>: rc-status, as the guest printed it, has it as started.
started() { printf '%s\n' "$out" | grep -qE "^ $1 +\[ +started( [^]]*)? *\]$"; }

machine=$(machine_secs)
echo "core-vm, the measure of this runner: OS-READY after ${machine:-?} s, the faster of two boots"
for v in core-hw desktop; do
  uki=$(dir "$v")/$PRODUCT_ID.efi
  # The table of D03.1; iwd and klogd are in its notes and in D03.8.
  want="devfs dmesg udev udev-trigger modules hostname bootmisc seedrng sysctl os-zram os-data
    dbus networkmanager iwd chronyd syslog klogd elogind os-netstate os-ready"
  [ "$v" != desktop ] || want="$want bluetooth"
  for net in '' 1; do
    if [ -n "$net" ]; then with="with a network card"; else with="without a network card"; fi
    echo "== $v, $with"
    out=$(NET=$net test/boot.sh "$uki"; NET=$net test/boot.sh "$uki")
    echo "$v, $with: ${out:-no output of test/boot.sh}"
    # The faster of the two; none if one of them did not get there.
    secs=$(printf '%s\n' "$out" | sed -n 's/^OS-READY after \([0-9.]*\)s$/\1/p' | sort -n |
      awk 'NR == 1 { s = $1 } END { if (NR == 2) print s }')
    if [ -z "$secs" ]; then
      bad "$v, $with: did not reach OS-READY twice"
    elif [ "$v" = core-hw ]; then
      if verdict=$(in_time "$secs" "$machine"); then ok "$v, $with: $verdict"; else bad "$v, $with: $verdict"; fi
    else
      ok "$v, $with: OS-READY in $secs s"
    fi
    if [ -z "$net" ]; then
      alone=$secs
    elif [ -n "$secs" ] && [ -n "$alone" ]; then
      desc="$v: the network card does not hold the boot"
      if verdict=$(card_in_time "$secs" "$alone"); then ok "$desc: $verdict"; else bad "$desc: $verdict"; fi
    fi
    out=$(NET=$net IMAGE=$uki test/run.sh "$guest" </dev/null)
    printf '%s\n' "$out"
    check "$v, $with: the checks in the guest ran to their end" line GUEST_END=1
    missing=
    for s in $want; do started "$s" || missing="$missing $s"; done
    if [ -z "$missing" ]; then
      ok "$v, $with: rc-status -a has these as started: $(echo $want)"
    else
      bad "$v, $with: not started:$missing"
    fi
    check "$v, $with: no service crashed or stopped" no eval 'printf "%s\n" "$out" | grep -qE "\[ +(crashed|stopped|unsupervised|inactive) "'
    check "$v, $with: networking (ifupdown-ng) is not started, no other DHCP client runs" \
      eval 'no started networking && line DHCP_CLIENTS=0'
    check "$v, $with: nothing listens on the network" line LISTENING=0
    check "$v, $with: a planted listener is found" line PLANTED=1
    check "$v, $with: Done-check T04.4: /proc/swaps lists only /dev/zram0, grep -c resume /proc/cmdline is 0" \
      eval 'line "SWAPS=/dev/zram0 100 " && line "RESUME=0 SWAPPINESS=100"'
    check "$v, $with: the log is in memory (logread)" line SYSLOG=1
    check "$v, $with: the list of Wi-Fi networks the installer reads is empty, no error" line "WIFI_LIST=0 0"
    if [ -n "$net" ]; then
      check "$v: nmcli -t device shows eth0:ethernet:connected" eval 'printf "%s\n" "$out" | grep -q "^eth0:ethernet:connected:"'
      addr=$(printf '%s\n' "$out" | sed -n 's/^KERNEL_ADDR=//p')
      check "$v: eth0 has one IPv4 address, NetworkManager's: $addr" eval '[ "$(echo $addr | wc -w)" -eq 1 ] && line "NM_ADDR=$addr"'
      check "$v: installer net-state says online" line NET_STATE=online
      check "$v: $DEFAULT_USER, not root, can take eth0 down and up with nmcli" line USER_NMCLI=0
    else
      check "$v, $with: nmcli shows no Ethernet device" no eval 'printf "%s\n" "$out" | grep -q "^[^:]*:ethernet:"'
      check "$v, $with: installer net-state says offline" line NET_STATE=offline
    fi
  done
  echo "$v: $uki $(stat -c %s "$uki") bytes"
done

echo "== in the table of D03.1 and not in the image"
echo "skip - greetd is not started (T08.1: login)"
echo "skip - os-fwtrace (T03.7 decides whether it can work)"
echo "skip - os-state (D03.9: no task yet)"
echo "skip - os-locale: time zone and regulatory domain (no task yet; T04.11 reads the regulatory domain)"

[ "$fail" -eq 0 ] && echo "PASS - services" || echo "FAIL - services"
exit $fail
