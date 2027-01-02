#!/bin/sh
# T08.3 end-to-end: the desktop image boots to sway (D08.3), on a machine without a screen of its
# own and with a virtio-gpu card. Needs the desktop image (./build.sh all of that variant; built
# here if it is missing). test/desktop.py drives the machine; test/desktop_check.rs judges what it
# observed there, and this looks at its pictures.
#   out/test/desktop-empty.png  sway as it comes up
#   out/test/desktop.png        with a terminal
set -u
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
. "$TESTDIR/common.sh"
cd "$ROOT" || exit 1
[ $# -eq 0 ] || { echo "usage: $0" >&2; exit 2; }
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }

dir=out/desktop
[ "$VARIANT" != desktop ] || dir=out
[ -s "$dir/$PRODUCT_ID.efi" ] || VARIANT=desktop ./build.sh all || { bad "the desktop image is built"; exit 1; }
mkdir -p out/test
rm -f out/test/desktop.png out/test/desktop-empty.png out/test/desktop.log

# In a subshell: qemu_py sets an EXIT trap of its own.
(
	unset NET GUEST_FILES DIRECT EXTRA_DISK
	export MEM="${MEM:-3G}" # the root of this image is in memory
	qemu_py "$dir/$PRODUCT_ID.efi" drive /work/test/desktop.py
) > out/test/desktop.log 2>&1
rc=$?
cat out/test/desktop.log
if [ "$rc" -eq 0 ] && grep -qx 'desktop.py: the end' out/test/desktop.log; then
	ok "test/desktop.py ran to its end with every check passing"
else
	bad "test/desktop.py ran to its end with every check passing (exit status $rc)"
fi

if rustc --edition 2021 --test test/desktop_check.rs -o out/test/desktop_check_tests && ./out/test/desktop_check_tests \
	&& rustc --edition 2021 test/desktop_check.rs -o out/test/desktop_check; then
	./out/test/desktop_check out/test/desktop.log || fail=1
else
	bad "test/desktop_check.rs compiles and its unit tests pass"
fi
if said=$(python3 test/check-png.py out/test/desktop-empty.png 1280 800 2>&1); then
	ok "sway comes up with its wallpaper: $said"
else
	bad "sway comes up with its wallpaper: $said"
fi
if said=$(python3 test/check-png.py out/test/desktop.png 1280 800 --differs-from out/test/desktop-empty.png 2>&1); then
	ok "Done-check: the picture of grim shows the terminal: $said"
else
	bad "Done-check: the picture of grim shows the terminal: $said"
fi
exit "$fail"
