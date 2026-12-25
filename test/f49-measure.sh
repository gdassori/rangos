#!/bin/sh
# TEMPORARY (F49, scratch branch only, never merged): what the frame buffer console costs
# at boot. Builds the same tree without /etc/modules-load.d/console.conf and boots both
# UKIs in turn on this runner: the harness's "OS-READY after", and in the guest the time
# since the kernel started at which each OpenRC service was marked started.
set -u
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
unset VARIANT DIRECT
. "$ROOT/recipe.conf"
cd "$ROOT" || exit 1
mkdir -p out/test
base=$(mktemp -d)
git archive HEAD | tar -x -C "$base" || { echo "FAIL - the tree was copied"; exit 1; }
rm "$base/overlay/etc/modules-load.d/console.conf" || { echo "FAIL - the copy had the file"; exit 1; }
if (cd "$base" && ./build.sh efi) > out/test/f49-base-build.log 2>&1; then
	echo "ok   - the tree without console.conf was built"
else
	tail -n 30 out/test/f49-base-build.log
	echo "FAIL - the tree without console.conf was built"
	exit 1
fi
cp "$base/out/$PRODUCT_ID.efi" out/test/f49-base.efi
cp "$base/out/initrd.img" out/test/f49-base-initrd.img
for f in out/$PRODUCT_ID.efi out/test/f49-base.efi out/initrd.img out/test/f49-base-initrd.img; do
	echo "size: $f $(stat -c %s "$f") bytes"
done

guest=$(cat <<'GUEST'
v=$1
touch /run/f49-now
up=$(cut -d' ' -f1 /proc/uptime)
ts() {
	y=$(stat -c %y "$1")
	s=$(date -d "${y%%.*}" +%s)
	f=${y#*.}
	echo "$s.${f%% *}"
}
now=$(ts /run/f49-now)
echo "$v: bound console: $(for c in /sys/class/vtconsole/vtcon*; do [ "$(cat $c/bind)" = 1 ] && cat $c/name; done | tr '\n' ' ')"
echo "$v: services, seconds since the kernel started when each was marked started:"
for f in /run/openrc/started/*; do echo "$(ts "$f") ${f##*/}"; done | sort -n \
	| awk -v now="$now" -v up="$up" -v v="$v" '{ t = $1 - (now - up); printf "  %s %7.3f (+%.3f) %s\n", v, t, t - p, $2; p = t }'
for p in $(pidof getty) $(pidof autologin); do
	echo "  $v $(awk '{ printf "%7.2f", $22 / 100 }' /proc/$p/stat) process start: $(tr '\0' ' ' < /proc/$p/cmdline)"
done
dmesg | grep -E 'Run /init|simpledrm|Console: switching|fb0:|Freeing unused kernel' | sed "s/^/  $v dmesg /"
GUEST
)

for i in 1 2 3 4 5; do
	for v in base fixed; do
		if [ "$v" = base ]; then img=out/test/f49-base.efi; else img=out/$PRODUCT_ID.efi; fi
		echo "boot $i $v: $(test/boot.sh "$img" 2>&1 < /dev/null | grep 'OS-READY after' || echo 'no OS-READY')"
	done
done
for i in 1 2 3 4; do
	for v in base fixed; do
		if [ "$v" = base ]; then img=out/test/f49-base.efi; else img=out/$PRODUCT_ID.efi; fi
		echo "== timeline $i $v"
		IMAGE=$img test/run.sh "set -- $v
$guest" < /dev/null
	done
done
echo "ok   - measured"
