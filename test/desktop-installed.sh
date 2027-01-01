#!/bin/sh
# T08.22 end-to-end: an installation with the desktop (D08.1): what the installer says of it,
# what is on the disk, and what a login leads to, on a machine with a screen and on one without a
# graphics card (test/desktop_installed.py). Needs out/$PRODUCT_ID.efi (./build.sh) and the
# network. The choice itself, and an installation without the desktop: test/installer-desktop.sh.
#   out/test/desktop-installed.png  the desktop after the passphrase, as grim draws it
# The passphrase and the password are made for this run, in files of mode 600 (F30).
set -u
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
. "$TESTDIR/common.sh"
[ $# -eq 0 ] || { echo "usage: $0" >&2; exit 2; }
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }

mkdir -p "$ROOT/out/test"
img=$ROOT/out/test/desktop-installed.img
passf=$ROOT/out/test/desktop-installed.pass
userpassf=$ROOT/out/test/desktop-installed.userpass
log=$ROOT/out/test/desktop-installed.log
picture=$ROOT/out/test/desktop-installed.png
cleanup() { rm -f "$img" "$passf" "$userpassf"; }
cleanup
trap cleanup EXIT INT TERM
rm -f "$picture"

if guest_check; then ok "test/guest-check is built, and its unit tests pass"; else bad "test/guest-check is built, and its unit tests pass"; exit 1; fi
setup="${MEDIUM_SETUP:-:}
/usr/sbin/installer plan --disk /dev/vda --desktop yes"
WITH_DESKTOP=1 DOAS=1 MEDIUM_SETUP="$setup" USERPASS_OUT="$userpassf" "$TESTDIR/mkinstalled.sh" "$img" "$passf" > "$log" 2>&1
rc=$?
if [ "$rc" -ne 0 ]; then
	tail -n 40 "$log"
	bad "a disk is installed with the desktop"
	exit 1
fi
ok "a disk is installed with the desktop: $(sed -n 's/^mkinstalled: \(installed root size.*\)/\1/p' "$log" | tr -d '\r')"
said=$(tr -d '\r' < "$log" | sed -n 's/^  desktop: //p')
if printf '%s\n' "$said" | grep -qE '^yes, [1-9][0-9]* MiB more on the disk, in [1-9][0-9]* packages$'; then
	ok "Done-check: the plan of the installer says so with its size: $said"
else
	bad "Done-check: the plan of the installer says so with its size: $said"
fi

# In a subshell: qemu_py sets an EXIT trap of its own.
(
	unset NET GUEST_FILES DIRECT EXTRA_DISK
	export MEM="${MEM:-3G}" PASSPHRASE_FILE="$passf" LOGIN_USER="$DEFAULT_USER" LOGIN_PASS_FILE="$userpassf"
	qemu_py "$img" drive /work/test/desktop_installed.py
) > "$log" 2>&1
rc=$?
cat "$log"
if [ "$rc" -eq 0 ] && grep -qx 'desktop_installed.py: the end' "$log"; then
	ok "test/desktop_installed.py ran to its end with every check passing"
else
	bad "test/desktop_installed.py ran to its end with every check passing (exit status $rc)"
fi
rm -f "$log"
if said=$(python3 "$TESTDIR/check-png.py" "$picture" 1280 800 2>&1); then
	ok "Done-check: the picture of grim shows the desktop after the passphrase: $said"
else
	bad "Done-check: the picture of grim shows the desktop after the passphrase: $said"
fi
if [ "$fail" -eq 0 ]; then echo "desktop-installed.sh: all checks passed"; else echo "desktop-installed.sh: FAILURES above"; fi
exit "$fail"
