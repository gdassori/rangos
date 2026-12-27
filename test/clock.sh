#!/bin/sh
# T03.5 end-to-end: the time of a machine whose hardware clock starts at 2000-01-01 (D03.6).
#   1. core-vm: the date is BUILD_DATE or later before anything is started. It has no chronyd.
#   2. core-hw and desktop, with a network card: the same, and chronyd finds a source
#      (`chronyc tracking`) and sets the clock right;
#   3. an install on such a machine, over https, which a clock at 2000 would refuse, and the
#      installed system started there: the same as 2.
# chronyd's configuration is left as it is, and its pool on the Internet has 45 s to answer.
# If it does not, a time server of the test (test/ntp.py) is named to chronyd as well. That
# passes only where the pool does not answer the runner either; what was seen is printed.
# Uses the builds test/variants.sh leaves in out/ (each built here if it is missing).
set -u
unset VARIANT SOURCE_DATE_EPOCH IMAGE EXTRA_DISK DIRECT NET LIVE_FIRST DISK_BUS
. "$(dirname "$0")/common.sh"
cd "$ROOT" || exit 1
export RTC=2000-01-01

fail=0
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*"; fail=1; }
check() { desc=$1; shift; if "$@" >/dev/null 2>&1; then ok "$desc"; else bad "$desc"; fi; }
dir() { if [ "$1" = "$VARIANT" ]; then echo out; else echo "out/$1"; fi; }
line() { printf '%s\n' "$out" | grep -qxF -- "$1"; }
# value <NAME>: what the guest printed as NAME=<value>.
value() { printf '%s\n' "$out" | sed -n "s/^$1=//p" | tail -n 1; }
number() { case $1 in '' | *[!0-9]*) return 1 ;; esac; }
# from_build <seconds>: not before the build, and not after now.
from_build() { number "$1" && [ "$1" -ge "$build" ] && [ "$1" -le $(($(date +%s) + 5)) ]; }

d=$ROOT/out/test
img=$d/clock-disk.img passf=$d/clock.pass userpassf=$d/clock.userpass
ntp=$PRODUCT_ID-ntp-$$
cleanup() { docker kill "$ntp" >/dev/null 2>&1; rm -f "$img" "$passf" "$userpassf"; }
trap cleanup EXIT
mkdir -p "$d"
cleanup

for v in $VARIANTS; do
  if [ ! -s "$(dir "$v")/$PRODUCT_ID.efi" ] || [ ! -d "$(dir "$v")/rootfs/etc/runlevels" ]; then
    echo "no $(dir "$v")/$PRODUCT_ID.efi: building $v first"
    VARIANT=$v ./build.sh all || bad "VARIANT=$v ./build.sh all"
  fi
done

# ---- 1. core-vm ----
echo "== core-vm"
build=$(sed -n 's/^BUILD_DATE=//p' "$(dir core-vm)/rootfs/etc/os-release")
check "os-release has the time of the build: BUILD_DATE=$build, $(date -u -d "@$build")" number "$build"
out=$(IMAGE=$(dir core-vm)/$PRODUCT_ID.efi test/run.sh '
	echo "RTC=$(cat /sys/class/rtc/rtc0/date)"
	echo "DATE=$(date +%s)"
	echo "FIRST=$(stat -c %Y /run/openrc/started/devfs)"
	echo "CHRONYD=$(command -v chronyd)"' </dev/null)
printf '%s\n' "$out"
check "core-vm: the hardware clock is at $RTC" line "RTC=$RTC"
check "core-vm: Done-check: the date is at or after BUILD_DATE" from_build "$(value DATE)"
check "core-vm: so is the time stamp of the first service" from_build "$(value FIRST)"
check "core-vm: no chronyd: nothing sets the clock after that" line CHRONYD=

# ---- 2 and 3: the systems with chronyd ----
docker image inspect "$QEMU_IMAGE" >/dev/null 2>&1 || docker build -q -t "$QEMU_IMAGE" "$TESTDIR" >/dev/null
docker run -d --rm --name "$ntp" -v "$TESTDIR/ntp.py":/ntp.py:ro "$QEMU_IMAGE" python3 /ntp.py serve >/dev/null
server=$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' "$ntp")

# As root in the guest.
guest=$(cat <<'GUEST'
echo "RTC_START=$(dmesg | sed -n 's/.*setting system clock to \([0-9-]*\)T.*/\1/p')"
echo "FLOOR=$(sed -n 's/^build_date=//p' /etc/conf.d/hwclock)"
# When the services that come after the clock were started: the earliest of them.
echo "FIRST=$(cd /run/openrc/started && stat -c '%Y %n' hostname bootmisc sysctl syslog dbus | sort -n | head -n 1 | cut -d' ' -f1)"
echo "OLDER=$(find /run -xdev -exec stat -c %Y {} + | awk -v b="$(sed -n 's/^build_date=//p' /etc/conf.d/hwclock)" '$1 < b' | wc -l)"
# source <seconds>: waits until chronyd follows a server; prints its address, or nothing.
source() {
	n=0
	while [ "$n" -lt "$1" ]; do
		s=$(chronyc -n tracking | sed -n 's/^Reference ID .*(\(.*\))$/\1/p')
		case $s in '' | 127.127.1.1) ;; *) echo "$s"; return ;; esac
		n=$((n + 1)); sleep 1
	done
}
s=$(source 45)
if [ -z "$s" ]; then
	echo "no source after 45 s:"; chronyc -n activity; chronyc -n sources
	echo "server @SERVER@ iburst" > /etc/chrony/sources.d/test.sources
	chronyc reload sources
	s=$(source 45)
	rm /etc/chrony/sources.d/test.sources
fi
echo "SOURCE=$s"
echo '$ chronyc tracking'; chronyc -n tracking
echo "DATE=$(date +%s)"
# rtcsync: the kernel writes the right time into the hardware clock.
n=0; until [ "$(cat /sys/class/rtc/rtc0/date)" = "$(date -u +%Y-%m-%d)" ] || [ "$n" -ge 30 ]; do n=$((n + 1)); sleep 1; done
echo "RTC=$(cat /sys/class/rtc/rtc0/date) after $n s"
GUEST
)
guest=$(printf '%s\n' "$guest" | sed "s/@SERVER@/$server/")

pool=
# judge <system>: what the guest printed, in $out; $now is the time it ended.
judge() {
  printf '%s\n' "$out"
  check "$1: the hardware clock was at $RTC when the kernel read it" line "RTC_START=$RTC"
  check "$1: it knows the time of the build (/etc/conf.d/hwclock)" line "FLOOR=$build"
  check "$1: Done-check: what is started after the clock has a time at or after BUILD_DATE" from_build "$(value FIRST)"
  s=$(value SOURCE)
  if [ -z "$s" ]; then
    bad "$1: Done-check: chronyc tracking shows no source, not even the test's own server"
  elif [ "$s" != "$server" ]; then
    ok "$1: Done-check: chronyc tracking shows a source: $s, of its pool on the Internet"
  else
    [ -n "$pool" ] || if docker exec "$ntp" python3 /ntp.py ask pool.ntp.org; then pool=answers; else pool=silent; fi
    desc="$1: Done-check: chronyc tracking shows a source: the test's own server"
    if [ "$pool" = silent ]; then ok "$desc; the pool does not answer this runner either"
    else bad "$desc; but the pool answers this runner, and did not answer the guest"; fi
  fi
  t=$(value DATE)
  check "$1: the clock is right, to $((now - ${t:-0})) s" eval 'number "$t" && [ "$t" -ge $((now - 60)) ] && [ "$t" -le $((now + 2)) ]'
}

for v in core-hw desktop; do
  echo "== $v"
  out=$(NET=1 CMD_TIMEOUT=180 IMAGE=$(dir "$v")/$PRODUCT_ID.efi test/run.sh "$guest" </dev/null)
  now=$(date +%s)
  judge "$v"
  check "$v: nothing in /run is older than the build: the clock never went back" line OLDER=0
done

echo "== an installed system"
DOAS=1 USERPASS_OUT="$userpassf" test/mkinstalled.sh "$img" "$passf"
if [ -s "$img" ] && [ -s "$passf" ] && [ -s "$userpassf" ]; then
  ok "installed from core-vm over https, with the hardware clock at $RTC"
  out=$(NET=1 CMD_TIMEOUT=180 PASSPHRASE_FILE=$passf LOGIN_USER=$DEFAULT_USER LOGIN_PASS_FILE=$userpassf \
    qemu_py "$img" diskboot "doas sh -s <<'ROOTSH'
$guest
echo \"COMMIT=\$(git -C /etc log -1 --format=%ct)\"
ROOTSH")
  now=$(date +%s)
  judge "installed"
  check "installed: the install itself is dated at or after BUILD_DATE" from_build "$(value COMMIT)"
else
  bad "installed from core-vm over https, with the hardware clock at $RTC"
fi

[ "$fail" -eq 0 ] && echo "PASS - clock" || echo "FAIL - clock"
exit $fail
