#!/bin/sh
# F147 end-to-end: the two copies of the boot loader on the ESP of an installed disk follow the
# package systemd-boot, with Secure Boot on. F90 and F178, on the same disk: the boot image follows
# the packages that go into it, without a new kernel, and is written to no other file system.
#   test/loader-upgrade.sh   needs out/<PRODUCT_ID>.efi (./build.sh all with TEST_IMAGE=1) and the
#                            network: the other version is that of Alpine's branch before this one
#
# test/mkinstalled.sh builds a disk through `installer run`; test/loader_upgrade.py starts it eight
# times and switches it off by force, twice in the middle of the work. What is done in the machine,
# and every check, is test/guest-check (src/loader.rs, src/image.rs), built here. A stop at every other step is in
# the unit tests of cli/src/pkg/loader.rs.
#
# Secrets (F30) are only ever in mode-600 files under out/test, removed at the end.
set -u
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
[ $# -eq 0 ] || { echo "usage: $0" >&2; exit 2; }
. "$TESTDIR/common.sh"

img="$ROOT/out/test/loader-upgrade-disk.img"
passf="$ROOT/out/test/loader-upgrade.pass"
userpassf="$ROOT/out/test/loader-upgrade.userpass"
log="$ROOT/out/test/loader-upgrade.log"
mkdir -p "$ROOT/out/test"
cleanup() { rm -f "$img" "$passf" "$userpassf" "$log"; }
cleanup
trap cleanup EXIT INT TERM
if guest_check; then echo "ok   - test/guest-check is built, and its unit tests pass"; else echo "FAIL - test/guest-check is built, and its unit tests pass"; exit 1; fi
if USERPASS_OUT="$userpassf" "$TESTDIR/mkinstalled.sh" "$img" "$passf" > "$log" 2>&1; then
	echo "ok   - a disk is installed through the installer"
else
	tail -n 40 "$log"
	echo "FAIL - a disk is installed through the installer"
	exit 1
fi

# In a subshell: qemu_py sets an EXIT trap of its own.
(
	export PASSPHRASE_FILE="$passf" LOGIN_USER="$DEFAULT_USER" LOGIN_PASS_FILE="$userpassf"
	unset NET EXTRA_DISK GUEST_FILES DIRECT
	qemu_py "$img" drive /work/test/loader_upgrade.py
) > "$log" 2>&1
rc=$?
cat "$log"
if [ "$rc" -eq 0 ] && grep -qx 'loader_upgrade.py: the end' "$log"; then
	echo "ok   - test/loader_upgrade.py ran to its end with every check passing"
	exit 0
fi
echo "FAIL - test/loader_upgrade.py ran to its end with every check passing (exit status $rc)"
exit 1
