#!/bin/sh
# Usage: test/console.sh
# F49: after a normal boot vt1 is on a frame buffer console (rulings 1.36, 1.38: a TTY
# after login is a product surface; the console font of D03.7 and the 16-colour palette
# need a console that draws). Boots the UKI of every variant that is built, through the
# firmware as a machine does (test/run.sh), loads nothing, changes nothing, and reads in
# the guest:
#   - the console driver bound to the virtual terminals (/sys/class/vtconsole);
#   - /dev/fb0 and the driver of its device;
#   - the cells of vt1, which must be the frame buffer divided by a font of the kernel;
#   - the line of the boot log that names the frame buffer;
#   - the kernel's consoles, which must still be the ones of the command line (the serial
#     console the harness drives comes first there).
# It also prints why nothing loads the driver by itself where it is a module: the modalias
# of the firmware's frame buffer device and the aliases the module has.
# The recipe's own variant (out/) must be built. Another variant is checked when its UKI is
# there (test/variants.sh, earlier in test/ci.list, builds them into out/<variant>/), else
# it is named as not checked. A direct kernel boot (DIRECT=1) has no firmware frame buffer
# and is not what this test is about.
set -u
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
unset VARIANT DIRECT
. "$ROOT/recipe.conf"

# The guest part: `set -- <variant>` is put before it. busybox sh, as root.
guest=$(cat <<'GUEST'
v=$1
fail=0
ok() { echo "ok   - $v: $1"; }
bad() { echo "FAIL - $v: $1"; fail=1; }
kver=$(uname -r)
echo "$v: kernel $kver, active virtual terminal $(cat /sys/class/tty/tty0/active 2>/dev/null)"

bound=""
for c in /sys/class/vtconsole/vtcon*; do
	[ "$(cat "$c/bind" 2>/dev/null)" = 1 ] && bound="$bound, $(sed 's/^([A-Z]) //' "$c/name")"
done
bound=${bound#, }
if [ "$bound" = "frame buffer device" ]; then
	ok "the virtual terminals are bound to the console driver '$bound'"
else
	bad "the virtual terminals are bound to the console driver '${bound:-none}', not 'frame buffer device'"
fi

fb=/sys/class/graphics/fb0
w=0 h=0 name=""
if [ -c /dev/fb0 ] && [ -r $fb/virtual_size ]; then
	IFS=, read -r w h < $fb/virtual_size
	name=$(cat $fb/name)
	dev=$(readlink -f $fb/device)
	ok "/dev/fb0 is '$name', ${w}x$h pixels, $(cat $fb/bits_per_pixel) bits per pixel, on the device ${dev##*/} (driver $(basename "$(readlink -f "$dev/driver")"))"
else
	bad "there is a frame buffer (/dev/fb0)"
fi

set -- $(stty -F /dev/tty1 size 2>/dev/null)
rows=${1:-0} cols=${2:-0}
font=""
for f in 8x16 16x32 8x8; do
	if [ "$cols" -gt 0 ] && [ "$cols" = $((w / ${f%x*})) ] && [ "$rows" = $((h / ${f#*x})) ]; then
		font=$f
		break
	fi
done
if [ -n "$font" ]; then
	ok "vt1 is ${cols}x$rows cells: the ${w}x$h frame buffer in cells of $font pixels"
else
	bad "vt1 is ${cols}x$rows cells, which is not the ${w}x$h frame buffer divided by a font of the kernel (8x16, 16x32, 8x8)"
fi

echo "$v: the boot log on the frame buffer and its console:"
dmesg | grep -E 'fb0: |Initialized [^ ]+ [0-9.]+ for |fbcon: |Console: switching to .*frame buffer' | sed 's/^/  /'
line=$(dmesg | grep -E 'fb0: .+ frame buffer device' | head -n 1)
logged=${line##*fb0: }
logged=${logged% frame buffer device*}
if [ -n "$line" ] && [ "$logged" = "$name" ]; then
	ok "the boot log names the frame buffer: '$logged'"
else
	bad "the boot log names the frame buffer ('$logged' logged, /dev/fb0 is '$name')"
fi

want=$(tr ' ' '\n' < /proc/cmdline | sed -n 's/^console=//p' | sed 's/,.*//' | sort | tr '\n' ' ')
have=$(tr ' ' '\n' < /sys/class/tty/console/active | sort | tr '\n' ' ')
if [ -n "$have" ] && [ "$have" = "$want" ]; then
	ok "the kernel's consoles are those of the command line: $(cat /sys/class/tty/console/active)"
else
	bad "the kernel's consoles are '${have% }', the command line names '${want% }'"
fi

# Why the driver needs a line in /etc/modules-load.d where it is a module.
if grep -q '/simpledrm\.ko' "/lib/modules/$kver/modules.builtin" 2>/dev/null; then
	echo "$v: simpledrm is built into the kernel"
else
	echo "$v: simpledrm is a module, $(grep -q '^simpledrm ' /proc/modules && echo loaded || echo 'NOT loaded'); its aliases: $(sed -n 's/^alias \(.*\) simpledrm$/\1/p' "/lib/modules/$kver/modules.alias" | tr '\n' ' ')"
fi
for m in /sys/bus/platform/devices/simple-framebuffer.*/modalias; do
	d=${m%/modalias}
	[ -r "$m" ] && echo "$v: modalias of the device ${d##*/}: $(cat "$m")"
done
mods=$(awk '$1 ~ /drm|^fb|^sys(copyarea|fillrect|imgblt)$/ { printf "%s %s, ", $1, $2 }' /proc/modules)
echo "$v: modules loaded for it (name, bytes): ${mods:-none, }" | sed 's/, $//'
exit $fail
GUEST
)

fail=0
for v in $VARIANTS; do
	if [ "$v" = "$VARIANT" ]; then img=$ROOT/out/$PRODUCT_ID.efi; else img=$ROOT/out/$v/$PRODUCT_ID.efi; fi
	if [ ! -s "$img" ]; then
		if [ "$v" = "$VARIANT" ]; then
			echo "FAIL - $v: ${img#"$ROOT"/} is built (run ./build.sh efi first)"
			fail=1
		else
			echo "$v: ${img#"$ROOT"/} is not built (test/variants.sh builds it): not checked"
		fi
		continue
	fi
	echo "== $v (${img#"$ROOT"/})"
	rc=0
	out=$(IMAGE=$img "$TESTDIR/run.sh" "set -- $v
$guest" < /dev/null) || rc=$?
	[ -z "$out" ] || printf '%s\n' "$out"
	if ! printf '%s\n' "$out" | grep -q "^ok   - $v: the kernel's consoles"; then
		echo "FAIL - $v: the image booted and the checks ran to their end (test/run.sh exit status $rc)"
		fail=1
	elif [ "$rc" != 0 ]; then
		fail=1
	fi
done
[ "$fail" -eq 0 ] && echo "PASS - console" || echo "FAIL - console"
exit $fail
