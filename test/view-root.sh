#!/bin/sh
# T07.9 end-to-end, on an installed disk: an action of a view with the modifier `root`, from `vw run`
# to the question on console 12 and back (D07.9).
#   test/view-root.sh   needs out/<PRODUCT_ID>.efi, out/kernel and out/initrd.img (./build.sh all)
#
# test/mkinstalled.sh builds a disk through `installer run`; test/view-root.py starts it once and
# says what each part is for. The clauses of the Done-check start "Done-check".
#
# Secrets (F30) are only ever in mode-600 files under out/test, removed at the end.
set -u
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
[ $# -eq 0 ] || { echo "usage: $0" >&2; exit 2; }
. "$TESTDIR/common.sh"

mkdir -p "$ROOT/out/test"
img="$ROOT/out/test/view-root-disk.img"
passf="$ROOT/out/test/view-root.pass"
userpassf="$ROOT/out/test/view-root.userpass"
log="$ROOT/out/test/view-root.log"
cleanup() { rm -f "$img" "$passf" "$userpassf" "$log"; }
cleanup
trap cleanup EXIT INT TERM

if guest_check; then ok "test/guest-check is built, and its unit tests pass"; else bad "test/guest-check is built, and its unit tests pass"; exit 1; fi
if USERPASS_OUT="$userpassf" SIZE_MIB=1536 "$TESTDIR/mkinstalled.sh" "$img" "$passf" > "$log" 2>&1; then
	ok "a disk is installed through the installer"
else
	tail -n 40 "$log"
	bad "a disk is installed through the installer"
	exit 1
fi
# In a subshell: qemu_py sets an EXIT trap of its own.
(
	export PASSPHRASE_FILE="$passf" LOGIN_USER="$DEFAULT_USER" LOGIN_PASS_FILE="$userpassf"
	unset NET EXTRA_DISK GUEST_FILES DIRECT
	qemu_py "$img" drive /work/test/view-root.py
) > "$log" 2>&1
rc=$?
cat "$log"
if [ "$rc" -eq 0 ] && grep -qx 'view-root.py: the end' "$log"; then
	ok "test/view-root.py ran to its end with every check passing"
else
	bad "test/view-root.py ran to its end with every check passing (exit status $rc)"
fi
if [ "$fail" -eq 0 ]; then echo "view-root.sh: all checks passed"; else echo "view-root.sh: FAILURES above" >&2; fi
exit $fail
