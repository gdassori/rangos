#!/bin/sh
# T06.2 end-to-end, on an installed disk: `rang priv`, its daemon and the question on console 12
# (D06.8).
#   test/priv.sh    needs out/<PRODUCT_ID>.efi, out/kernel and out/initrd.img (./build.sh all),
#                   and the network (it installs htop)
#
# test/mkinstalled.sh builds a disk through `installer run`; test/priv.py starts it once and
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
img="$ROOT/out/test/priv-disk.img"
passf="$ROOT/out/test/priv.pass"
userpassf="$ROOT/out/test/priv.userpass"
wordsf="$ROOT/out/test/priv.words" # priv.py reads it at this place
log="$ROOT/out/test/priv.log"
cleanup() { rm -f "$img" "$passf" "$userpassf" "$wordsf" "$log"; }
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
# As the person has them who noted what the installer showed.
words=$(tr -d '\r' < "$log" | sed -n 's/^installer: note these three words, they are not shown again: \([a-z]* [a-z]* [a-z]*\)$/\1/p')
if [ -n "$words" ]; then ok "the installer shows the three words of this machine at its end"; else bad "the installer shows the three words of this machine at its end"; fi
(umask 077 && printf '%s\n' "$words" > "$wordsf")

# In a subshell: qemu_py sets an EXIT trap of its own.
(
	export PASSPHRASE_FILE="$passf" LOGIN_USER="$DEFAULT_USER" LOGIN_PASS_FILE="$userpassf"
	unset NET EXTRA_DISK GUEST_FILES DIRECT
	qemu_py "$img" drive /work/test/priv.py
) > "$log" 2>&1
rc=$?
cat "$log"
if [ "$rc" -eq 0 ] && grep -qx 'priv.py: the end' "$log"; then
	ok "test/priv.py ran to its end with every check passing"
else
	bad "test/priv.py ran to its end with every check passing (exit status $rc)"
fi
if [ "$fail" -eq 0 ]; then echo "priv.sh: all checks passed"; else echo "priv.sh: FAILURES above" >&2; fi
exit $fail
