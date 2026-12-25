#!/bin/sh
# Usage: test/smoke.sh <variant> <efi|iso>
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
#   - `vw check` works in the guest (a sound view passes, a view with an F6 error is
#     refused) and passes on every view the image ships.
# Items of the suite a later task owns are printed as `skip - <item> (<task>)`, never as
# `ok`: the Wi-Fi emulation (T10.5), `rang session` (T08.10), and the shipped views while
# the image ships none (T11.3). Not here, because they belong to the installed cells: the
# update dry-run, `ao htop` / `apk del htop` across a reboot and the ownership audit.
#
# Exit 0 if every check passed, 1 if one failed, 2 on a usage error, 77 if the suite
# cannot run here (no docker, no /dev/kvm, no image), after a line "cannot run: <why>".
set -u
TESTDIR=$(cd "$(dirname "$0")" && pwd)
. "$TESTDIR/common.sh"
usage() { echo "usage: $0 <variant: $VARIANTS> <efi|iso>" >&2; exit 2; }
[ $# -eq 2 ] || usage
variant=$1 medium=$2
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
i=0
while [ "$i" -lt 20 ] && ! ip -4 addr show 2>/dev/null | grep -q 'inet .* scope global'; do
	sleep 1
	i=$((i + 1))
done
echo "NET_WAIT=$i"
echo "INFO interfaces: $(ls /sys/class/net | tr '\n' ' ')"
ip addr > /tmp/smoke.addr 2>&1; echo "IP_ADDR_RC=$?"
grep -q '^[0-9]*: lo:' /tmp/smoke.addr; echo "IP_ADDR_LO_RC=$?"
ip route > /tmp/smoke.route 2>&1; echo "IP_ROUTE_RC=$?"
grep 'inet ' /tmp/smoke.addr | sed 's/^ */INFO ip addr: /'
sed 's/^/INFO ip route: /' /tmp/smoke.route
grep -q 'inet .* scope global' /tmp/smoke.addr; echo "NET_ADDR_RC=$?"
grep -q '^default via ' /tmp/smoke.route; echo "NET_ROUTE_RC=$?"
status=$(rang status 2>&1); echo "RANG_STATUS_RC=$?"
printf '%s\n' "$status" | sed 's/^/INFO rang status: /'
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
check "network up: an IPv4 address by DHCP on the Ethernet NIC (waited $(tagval NET_WAIT) s after the boot)" line "NET_ADDR_RC=0"
check "network up: a default route" line "NET_ROUTE_RC=0"
skip "network up over Wi-Fi, mac80211_hwsim in the guest and hostapd beside it (T10.5)"
skip "'rang session' starts the tmux layout on demand (T08.10: rang has no session verb yet)"
check "'rang status' exits 0" line "RANG_STATUS_RC=0"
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
