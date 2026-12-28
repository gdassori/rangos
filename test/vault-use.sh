#!/bin/sh
# T09.16 end-to-end, on two installed disks: the vault in use, by git and for Wi-Fi (D09.16).
#   test/vault-use.sh   needs out/<PRODUCT_ID>.efi, out/kernel and out/initrd.img (./build.sh all),
#                       and the network (the container of QEMU installs git and openssl)
#
# test/mkinstalled.sh builds a disk through `installer run`; the second is a copy of it, made before
# its first start: it knows no network and has no key. test/vault-use.py starts one after the other
# and says what each part is for. The clauses of the Done-check start "Done-check".
#
# Secrets (F30) are only ever in mode-600 files under out/test, removed at the end. Those of the
# vault are made in the machine and do not leave it: what comes out is their SHA-256.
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
img="$ROOT/out/test/vault-use-disk.img"
passf="$ROOT/out/test/vault-use.pass"
userpassf="$ROOT/out/test/vault-use.userpass"
two="$ROOT/out/test/vault-use-two.img"     # vault-use.py starts this one from this place,
stick="$ROOT/out/test/vault-use-stick.img" # and gives both machines this one
log="$ROOT/out/test/vault-use.log"
cleanup() { rm -f "$img" "$passf" "$userpassf" "$two" "$stick" "$log"; }
cleanup
trap cleanup EXIT INT TERM

if USERPASS_OUT="$userpassf" SIZE_MIB=1536 "$TESTDIR/mkinstalled.sh" "$img" "$passf" > "$log" 2>&1 && cp --sparse=always "$img" "$two"; then
	ok "a disk is installed through the installer"
else
	tail -n 40 "$log"
	bad "a disk is installed through the installer"
	exit 1
fi
(umask 077 && truncate -s 64M "$stick")

# In a subshell: qemu_py sets an EXIT trap of its own.
(
	export PASSPHRASE_FILE="$passf" LOGIN_USER="$DEFAULT_USER" LOGIN_PASS_FILE="$userpassf"
	unset NET EXTRA_DISK GUEST_FILES DIRECT
	qemu_py "$img" drive /work/test/vault-use.py
) > "$log" 2>&1
rc=$?
cat "$log"
if [ "$rc" -eq 0 ] && grep -qx 'vault-use.py: the end' "$log"; then
	ok "test/vault-use.py ran to its end with every check passing"
else
	bad "test/vault-use.py ran to its end with every check passing (exit status $rc)"
fi
if [ "$fail" -eq 0 ]; then echo "vault-use.sh: all checks passed"; else echo "vault-use.sh: FAILURES above" >&2; fi
exit $fail
