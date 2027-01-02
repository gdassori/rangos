#!/bin/sh
# T08.5 end-to-end: the desktop for a program that cannot reach it (D08.5): pictures, windows and
# the clipboard after a question on console 12, the window of the agent, and the login page of a
# network, on an installation with the desktop (test/desk.py). Needs out/$PRODUCT_ID.efi
# (./build.sh) and the network.
#   out/test/desk-notification.png, out/test/desk-agent.png  what the screen shows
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
img=$ROOT/out/test/desk.img
passf=$ROOT/out/test/desk.pass
userpassf=$ROOT/out/test/desk.userpass
log=$ROOT/out/test/desk.log
cleanup() { rm -f "$img" "$passf" "$userpassf"; }
cleanup
trap cleanup EXIT INT TERM

# The image without a desktop: each verb says so, and a login page is looked for all the same.
out=$("$TESTDIR/run.sh" 'for c in "win list" "win act 3 close" "win agent" "shot --window 3" "open foot" "clip read" "clip write"; do rang $c --json </dev/null; echo "RC $?"; done | sort | uniq -c; rang net login --json; echo "NET $?"' | tr -d '\r')
if [ "$(printf '%s\n' "$out" | grep -c '^ *7 ')" = 2 ] && printf '%s\n' "$out" | grep -q '^ *7 {"available":false,"reason":"' && printf '%s\n' "$out" | grep -q '^ *7 RC 0$' &&
	printf '%s\n' "$out" | grep -q '^{"available":true,"state":"' && printf '%s\n' "$out" | grep -qx 'NET 0'; then
	ok "Done-check: on the image without a desktop each verb exits 0 with the documented fields (test/run.sh)"
else
	bad "Done-check: on the image without a desktop each verb exits 0 with the documented fields (test/run.sh): $out"
fi

WITH_DESKTOP=1 DOAS=1 USERPASS_OUT="$userpassf" "$TESTDIR/mkinstalled.sh" "$img" "$passf" > "$log" 2>&1
rc=$?
if [ "$rc" -ne 0 ]; then
	tail -n 40 "$log"
	bad "a disk is installed with the desktop"
	exit 1
fi
ok "a disk is installed with the desktop"

# In a subshell: qemu_py sets an EXIT trap of its own.
(
	unset NET GUEST_FILES DIRECT EXTRA_DISK
	export MEM="${MEM:-3G}" PASSPHRASE_FILE="$passf" LOGIN_USER="$DEFAULT_USER" LOGIN_PASS_FILE="$userpassf"
	qemu_py "$img" drive /work/test/desk.py
) > "$log" 2>&1
rc=$?
cat "$log"
if [ "$rc" -eq 0 ] && grep -qx 'desk.py: the end' "$log"; then
	ok "test/desk.py ran to its end with every check passing"
else
	bad "test/desk.py ran to its end with every check passing (exit status $rc)"
fi
rm -f "$log"
if [ "$fail" -eq 0 ]; then echo "desk.sh: all checks passed"; else echo "desk.sh: FAILURES above"; fi
exit "$fail"
