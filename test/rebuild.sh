#!/bin/sh
# T11.19 end-to-end: a machine installed from the /etc repository of another one (D11.10).
#   test/rebuild.sh [repeat]  needs out/<PRODUCT_ID>.efi (./build.sh all with TEST_IMAGE=1) and the network
#
# test/rebuild.py starts the live medium once with two blank disks; what is done there, and every
# check, is test/guest-check (src/rebuild.rs), built here: it installs the first machine, changes it,
# tries what must be refused with the second disk, and installs that one from the repository of the
# first on a git server. Then the first disk is made blank and installed from the bundle of its own
# repository. Both new machines are started. The clauses of the Done-check start
# "Done-check".
#
# `repeat` (T10.15, X22): machine A, changed three times by ao, and machine B made from its
# repository are compared file by file; then A, rolled back to its first generation without a
# network, and machine C made from that generation (src/repeat.rs). Six starts.
#
# Secrets (F30) are in mode-600 files under out/test, removed at the end; the login of the git
# server is made in the container.
set -u
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
case "$*" in '' | repeat) ;; *) echo "usage: $0 [repeat]" >&2; exit 2 ;; esac
. "$TESTDIR/common.sh"

mkdir -p "$ROOT/out/test"
old="$ROOT/out/test/rebuild-old.img"
new="$ROOT/out/test/rebuild-new.img"
passf="$ROOT/out/test/rebuild.pass"
userpassf="$ROOT/out/test/rebuild.userpass"
log="$ROOT/out/test/rebuild.log"
notes="$ROOT/out/test/rebuild-notes.img"
cleanup() { rm -f "$old" "$new" "$passf" "$userpassf" "$log" "$notes"; }
cleanup
trap cleanup EXIT INT TERM
if guest_check; then echo "ok   - test/guest-check is built, and its unit tests pass"; else echo "FAIL - test/guest-check is built, and its unit tests pass"; exit 1; fi
truncate -s 1536M "$old" "$new"
for f in "$passf" "$userpassf"; do
	(umask 077 && head -c 32 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 24 > "$f")
done
# What goes from one machine to the next: /etc with its hashes of passwords is in it.
[ "$*" != repeat ] || (umask 077 && truncate -s 256M "$notes")

# In a subshell: qemu_py sets an EXIT trap of its own.
(
	export PASSPHRASE_FILE="$passf" LOGIN_USER="$DEFAULT_USER" LOGIN_PASS_FILE="$userpassf" EXTRA_DISK="$old" EXTRA_DISK2="$new"
	unset NET GUEST_FILES DIRECT
	qemu_py "$ROOT/out/$PRODUCT_ID.efi" drive /work/test/rebuild.py
) > "$log" 2>&1
rc=$?
cat "$log"
if [ "$rc" -eq 0 ] && grep -qx 'rebuild.py: the end' "$log"; then
	echo "ok   - test/rebuild.py ran to its end with every check passing"
	[ "$*" = repeat ] || exit 0
	"$ROOT/out/test/guest-check" repeat-report - 1 "$ROOT/out/ci/showcase" "$log" "$PRODUCT_NAME"
	exit
fi
echo "FAIL - test/rebuild.py ran to its end with every check passing (exit status $rc)"
exit 1
