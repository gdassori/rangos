#!/bin/sh
# T09.18 end-to-end: the vault in the launcher, on an installed system with the desktop (D09.16,
# test/vault_launcher.py). Needs out/$PRODUCT_ID.efi (./build.sh) and the network.
#   out/test/vault-launcher-row.png       the row of an entry, on the desktop
#   out/test/vault-launcher-question.png  the question on console 12, as the screen has it
#   out/test/vault-launcher-no.png        the desktop again, after a no
#   out/test/vault-launcher-why.png       a line over the windows, when nobody could be asked
#   out/test/vault-launcher-yes.png       and after a yes
#   out/test/vault-launcher-console.png   the row on the text console
# The passphrase and the password are made for this run, in files of mode 600 (F30). The secrets of
# the vault are made in the machine and do not leave it.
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
img=$ROOT/out/test/vault-launcher.img
passf=$ROOT/out/test/vault-launcher.pass
userpassf=$ROOT/out/test/vault-launcher.userpass
log=$ROOT/out/test/vault-launcher.log
cleanup() { rm -f "$img" "$passf" "$userpassf"; }
cleanup
trap cleanup EXIT INT TERM
rm -f "$ROOT"/out/test/vault-launcher-*.png

if ! WITH_DESKTOP=1 DOAS=1 USERPASS_OUT="$userpassf" "$TESTDIR/mkinstalled.sh" "$img" "$passf" > "$log" 2>&1; then
	tail -n 40 "$log"
	bad "a disk is installed with the desktop"
	exit 1
fi
ok "a disk is installed with the desktop"

# In a subshell: qemu_py sets an EXIT trap of its own.
(
	unset NET GUEST_FILES DIRECT EXTRA_DISK
	export MEM="${MEM:-3G}" PASSPHRASE_FILE="$passf" LOGIN_USER="$DEFAULT_USER" LOGIN_PASS_FILE="$userpassf"
	qemu_py "$img" drive /work/test/vault_launcher.py
) > "$log" 2>&1
rc=$?
cat "$log"
if [ "$rc" -eq 0 ] && grep -qx 'vault_launcher.py: the end' "$log"; then
	ok "test/vault_launcher.py ran to its end with every check passing"
else
	bad "test/vault_launcher.py ran to its end with every check passing (exit status $rc)"
fi
rm -f "$log"
if [ "$fail" -eq 0 ]; then echo "vault-launcher.sh: all checks passed"; else echo "vault-launcher.sh: FAILURES above"; fi
exit "$fail"
