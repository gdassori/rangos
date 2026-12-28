#!/bin/sh
# T09.17 end-to-end, on two installed disks: `rang remote` (D09.17).
#   test/remote.sh  needs out/<PRODUCT_ID>.efi, out/kernel and out/initrd.img (./build.sh all),
#                   and the network (the container of the machines installs a git server)
#
# test/mkinstalled.sh builds a disk through `installer run`, and the second disk is a copy of it from
# before its first start. test/remote.py runs the git server, starts one after the other, and says
# what each part is for. The clauses of the Done-check start "Done-check".
#
# Secrets (F30) are only ever in mode-600 files under out/test, removed at the end; the login of the
# server is made in the container, and is there, on the stick and in the two homes alone.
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
img="$ROOT/out/test/remote-disk.img"
second="$ROOT/out/test/remote-disk2.img"  # remote.py attaches these two from this place
stick="$ROOT/out/test/remote-stick.img"
passf="$ROOT/out/test/remote.pass"
userpassf="$ROOT/out/test/remote.userpass"
log="$ROOT/out/test/remote.log"
cleanup() { rm -f "$img" "$second" "$stick" "$passf" "$userpassf" "$log"; }
cleanup
trap cleanup EXIT INT TERM

# ssh is not part of the system: a person who wants a remote by ssh adds it. The server is for this test.
if PACKAGES_EXTRA="openssh-client-default openssh-server" USERPASS_OUT="$userpassf" SIZE_MIB=1536 "$TESTDIR/mkinstalled.sh" "$img" "$passf" > "$log" 2>&1 && cp --sparse=always "$img" "$second"; then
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
	qemu_py "$img" drive /work/test/remote.py
) > "$log" 2>&1
rc=$?
cat "$log"
if [ "$rc" -eq 0 ] && grep -qx 'remote.py: the end' "$log"; then
	ok "test/remote.py ran to its end with every check passing"
else
	bad "test/remote.py ran to its end with every check passing (exit status $rc)"
fi
if [ "$fail" -eq 0 ]; then echo "remote.sh: all checks passed"; else echo "remote.sh: FAILURES above" >&2; fi
exit $fail
