#!/bin/sh
# Usage: test/smoke.sh <variant> <efi|iso> [--pending net=<task>]
# The smoke suite of the test matrix (T10.4; plan/design/10-quality.md, D10.2) on a live
# medium: the content of the QEMU efi and iso cells of test/matrix.toml. Boots the image
# `./build.sh` left for that variant (out/ for the recipe's own variant, out/<variant>/ for
# another; nothing is built here) once, with a user-mode NIC, and checks in that one boot:
#   - it reaches OS-READY and a root shell on the serial console, and it is the image of
#     that variant (VARIANT_ID in /etc/os-release, the kernel flavour of the recipe);
#   - `ip addr` and `ip route` work;
#   - the network is up: an IPv4 address from the DHCP server of QEMU's user network on
#     the Ethernet NIC, and a default route;
#   - `rang status` exits 0;
#   - no tmux runs after the boot, and `rang session`, as the user account, starts the
#     layout: one session with the windows agent and sh (T08.10; more in test/session.sh);
#   - `vw check` works in the guest (a sound view passes, a view with an F6 error is
#     refused) and passes on every view the image ships.
# Items of the suite a later task owns are printed as `skip - <item> (<task>)`, never as
# `ok`: the Wi-Fi emulation (T10.5), and the shipped views while the image ships none
# (T11.3). Not here, because they belong to the installed cells: the update dry-run, `ao htop` / `apk del htop` across a reboot and the ownership audit.
#
# --pending net=<task>: the cell declares (in test/matrix.toml) that the network of this
# image is not there yet and which task owns it. The network checks are still made: while
# they fail the item is a `skip` naming that task, and once they pass it is a FAIL that
# asks for the declaration to be removed, so that it cannot outlive the gap.
#
# Exit 0 if every check passed, 1 if one failed, 2 on a usage error, 77 if the suite
# cannot run here (no docker, no /dev/kvm, no image), after a line "cannot run: <why>".
set -u
TESTDIR=$(cd "$(dirname "$0")" && pwd)
. "$TESTDIR/common.sh"
usage() { echo "usage: $0 <variant: $VARIANTS> <efi|iso> [--pending net=<task>]" >&2; exit 2; }
[ $# -eq 2 ] || [ $# -eq 4 ] || usage
variant=$1 medium=$2
pending_net=
if [ $# -eq 4 ]; then
	case "$3 $4" in "--pending net="?*) pending_net=${4#net=} ;; *) usage ;; esac
fi
case " $VARIANTS " in *" $variant "*) ;; *) usage ;; esac
case $medium in efi | iso) ;; *) usage ;; esac
sfx=$(printf %s "$variant" | tr - _)
eval "flavor=\${KERNEL_FLAVOR_$sfx-\$KERNEL_FLAVOR}"
if [ "$variant" = "$VARIANT" ]; then dir=out; else dir=out/$variant; fi
img=$dir/$PRODUCT_ID.$medium
cd "$ROOT" || exit 1

why=
missing() { why="${why:+$why; }$1"; }
[ -s "$img" ] || missing "no $img (VARIANT=$variant ./build.sh $medium builds it)"
[ -e /dev/kvm ] || missing "no /dev/kvm"
docker info >/dev/null 2>&1 || missing "docker is not usable"
[ -z "$why" ] || { echo "cannot run: $why"; exit 77; }

fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
skip() { echo "skip - $1"; }
check() { desc=$1; shift; if "$@"; then ok "$desc"; else bad "$desc"; fi; }
# line <whole line>: the guest printed exactly that line (F29: tags are whole lines).
line() { printf '%s\n' "$out" | grep -qxF -- "$1"; }
# tagval <TAG>: the value of the last whole line "TAG=<value>".
tagval() { printf '%s\n' "$out" | sed -n "s/^$1=//p" | tail -n1; }

# The guest's side: one script, run as root on the serial console. Every verdict is a
# TAG=<value> line of its own; lines starting with INFO are for the reader of the log.
guest=$(cat <<'GUEST'
echo SMOKE_START=1
echo "UPTIME=$(cut -d' ' -f1 /proc/uptime)"
echo "VARIANT_ID=$(sed -n 's/^VARIANT_ID=//p' /etc/os-release)"
echo "KERNEL=$(uname -r)"
# The address comes with the boot; a guest with a NIC and no address yet gets 20 s more.
i=0
while [ "$i" -lt 20 ] && ls /sys/class/net | grep -qvx lo \
	&& ! ip -4 addr show 2>/dev/null | grep -q 'inet .* scope global'; do
	sleep 1
	i=$((i + 1))
done
echo "NET_WAIT=$i"
echo "INTERFACES=$(echo $(ls /sys/class/net))"
if ! ls /sys/class/net | grep -qvx lo; then
	echo "INFO no network interface but lo; virtio modules loaded: $(grep -c '^virtio' /proc/modules)"
	echo "INFO virtio_net in this image: $(find /lib/modules -name 'virtio_net.ko*' 2>/dev/null | head -n 1)"
fi
ip addr > /tmp/smoke.addr 2>&1; echo "IP_ADDR_RC=$?"
grep -q '^[0-9]*: lo:' /tmp/smoke.addr; echo "IP_ADDR_LO_RC=$?"
ip route > /tmp/smoke.route 2>&1; echo "IP_ROUTE_RC=$?"
grep 'inet ' /tmp/smoke.addr | sed 's/^ */INFO ip addr: /'
sed 's/^/INFO ip route: /' /tmp/smoke.route
grep -q 'inet .* scope global' /tmp/smoke.addr; echo "NET_ADDR_RC=$?"
grep -q '^default via ' /tmp/smoke.route; echo "NET_ROUTE_RC=$?"
status=$(rang status 2>&1); echo "RANG_STATUS_RC=$?"
printf '%s\n' "$status" | sed 's/^/INFO rang status: /'
echo "TMUX_AT_BOOT=$(echo $(pgrep tmux))"
cat > /tmp/smoke-session <<'SESSION'
cd /tmp && rang session > /dev/null 2>&1 < /dev/null; echo "SESSION_RC=$?"
echo "SESSION_LS=$(echo $(tmux list-sessions -F '#S') $(tmux list-windows -a -F '#I:#W'))"
tmux kill-server
SESSION
su -s /bin/sh "$(awk -F: '$3 == 1000 { print $1 }' /etc/passwd)" -c 'sh /tmp/smoke-session'
mkdir -p /tmp/smoke-views
printf 'view "t"\ntable t <- ls | cols a\nbutton "b" -> rm -- {t.a!} confirm\n' > /tmp/smoke-views/sound.view
printf 'view "t"\ntable t <- ls | cols a\nbutton "b" -> rm {t.a} confirm\n' > /tmp/smoke-views/unsafe.view
vw check /tmp/smoke-views/sound.view > /dev/null 2>&1; echo "VW_SOUND_RC=$?"
vw check /tmp/smoke-views/unsafe.view > /dev/null 2>&1; echo "VW_UNSAFE_RC=$?"
n=0
refused=0
for f in $(find / -xdev -name '*.view' ! -path '/tmp/*' 2>/dev/null); do
	n=$((n + 1))
	if ! vw check "$f" > /tmp/smoke.vw 2>&1; then
		refused=$((refused + 1))
		sed "s|^|INFO vw check $f: |" /tmp/smoke.vw
	fi
done
echo "VW_SHIPPED=$n"
echo "VW_SHIPPED_REFUSED=$refused"
echo SMOKE_END=1
GUEST
)

echo "== smoke suite: $variant, $medium ($img)"
export NET=1
# In a subshell (the command substitution): qemu_py sets its own EXIT trap.
out=$(qemu_py "$img" run "$guest")
rc=$?
printf '%s\n' "$out"

if line "SMOKE_START=1"; then
	ok "$img reaches OS-READY and a root shell on the serial console (guest uptime $(tagval UPTIME) s)"
else
	bad "$img reaches OS-READY and a root shell on the serial console"
	echo "smoke.sh: no shell in the guest, nothing else can be checked" >&2
	exit 1
fi
check "it is the $variant image (VARIANT_ID in /etc/os-release)" line "VARIANT_ID=$variant"
kernel=$(tagval KERNEL)
case $kernel in
	*-"$flavor") ok "its kernel, $kernel, is linux-$flavor" ;;
	*) bad "its kernel, '$kernel', is not linux-$flavor" ;;
esac
check "'ip addr' works and lists the loopback interface" eval 'line IP_ADDR_RC=0 && line IP_ADDR_LO_RC=0'
check "'ip route' works" line "IP_ROUTE_RC=0"
if [ -z "$pending_net" ]; then
	check "network up: an IPv4 address by DHCP on the Ethernet NIC (waited $(tagval NET_WAIT) s after the boot)" line "NET_ADDR_RC=0"
	check "network up: a default route" line "NET_ROUTE_RC=0"
elif line "NET_ADDR_RC=0" && line "NET_ROUTE_RC=0"; then
	bad "network up: declared pending ($pending_net) for this cell, but the guest has an address and a default route: remove '--pending net=$pending_net' from the cell in test/matrix.toml"
else
	skip "network up over Ethernet: not on this image yet ($pending_net; the guest's interfaces: $(tagval INTERFACES))"
fi
skip "network up over Wi-Fi, mac80211_hwsim in the guest and hostapd beside it (T10.5)"
check "'rang status' exits 0" line "RANG_STATUS_RC=0"
check "no tmux is running after the boot" line "TMUX_AT_BOOT="
check "'rang session' starts the tmux layout on demand: $(tagval SESSION_LS)" eval 'line SESSION_RC=0 && line "SESSION_LS=$PRODUCT_ID 0:agent 1:sh"'
check "'vw check' passes a sound view and refuses one with an F6 error" eval 'line VW_SOUND_RC=0 && line VW_UNSAFE_RC=1'
shipped=$(tagval VW_SHIPPED)
case $shipped in
	'' | *[!0-9]*) bad "'vw check' on the shipped views: no count from the guest" ;;
	0) skip "'vw check' on the shipped views: this image ships none yet (T11.3)" ;;
	*) check "'vw check' passes on the $shipped shipped view(s)" line "VW_SHIPPED_REFUSED=0" ;;
esac
check "the suite ran to its end in the guest (exit 0)" eval '[ "$rc" -eq 0 ] && line SMOKE_END=1'

if [ "$fail" -eq 0 ]; then echo "smoke.sh: all checks passed ($variant, $medium)"; else echo "smoke.sh: FAILURES above ($variant, $medium)" >&2; fi
exit "$fail"
