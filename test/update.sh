#!/bin/sh
# T11.17 end-to-end, on an installed disk: `rang update check|apply|status` (D11.4).
#   test/update.sh   needs out/<PRODUCT_ID>.efi, out/kernel and out/initrd.img (./build.sh all),
#                    and the network (the container that makes the repositories installs abuild)
#
# test/fixtures/update/build.sh makes two repositories with keys of this run: one in the place of
# Alpine's, one in that of the project's own. test/mkinstalled.sh builds a disk through `installer
# run`; test/update.py starts it, serves the repositories and says what each part is for. The
# clauses of the Done-check start "Done-check". What `rang rollback` does after an update (T05.12)
# is checked by a program of its own in the guest, test/rollback-check, built here.
#
# Secrets (F30) are only ever in mode-600 files under out/test, removed at the end; the private
# keys of the repositories do not leave their container.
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
img="$ROOT/out/test/update-disk.img"
passf="$ROOT/out/test/update.pass"
userpassf="$ROOT/out/test/update.userpass"
repos="$ROOT/out/test/update-repos"  # update.py serves this one from this place
log="$ROOT/out/test/update.log"
cleanup() { rm -rf "$img" "$passf" "$userpassf" "$repos" "$log" "$ROOT/out/test/rollback-check"; }
cleanup
trap cleanup EXIT INT TERM

mkdir "$repos"
docker run --rm -v "$ROOT/scripts/apk-repo:/apk-repo:ro" -v "$TESTDIR/fixtures/update/build.sh:/build.sh:ro" -v "$repos:/repos" \
	"alpine:${ALPINE_BRANCH#v}" sh -c 'sh /build.sh "$1" /repos && chown -R "$2" /repos' sh "$ARCH" "$(id -u):$(id -g)" > "$log" 2>&1
if [ "$(tail -n 1 "$log")" = "ok   - the repositories are made and signed" ]; then
	ok "the repositories are made and signed"
else
	tail -n 40 "$log"
	bad "the repositories are made and signed"
	exit 1
fi

if "$ROOT/build.sh" rollback-check > "$log" 2>&1 && install -D -m 755 "$ROOT/out/test/rollback-check" "$repos/tools/rollback-check"; then
	ok "test/rollback-check is built, and its unit tests pass"
else
	tail -n 40 "$log"
	bad "test/rollback-check is built, and its unit tests pass"
	exit 1
fi

if USERPASS_OUT="$userpassf" "$TESTDIR/mkinstalled.sh" "$img" "$passf" > "$log" 2>&1; then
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
	qemu_py "$img" drive /work/test/update.py
) > "$log" 2>&1
rc=$?
cat "$log"
if [ "$rc" -eq 0 ] && grep -qx 'update.py: the end' "$log"; then
	ok "test/update.py ran to its end with every check passing"
else
	bad "test/update.py ran to its end with every check passing (exit status $rc)"
fi
if [ "$fail" -eq 0 ]; then echo "update.sh: all checks passed"; else echo "update.sh: FAILURES above" >&2; fi
exit $fail
