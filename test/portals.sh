#!/bin/sh
# T08.4 end-to-end: portals and boxed apps (D08.6). The shell only builds the desktop image
# when missing, boots it through test/portals.py (the legacy VM driver, which runs
# test/portals-guest.sh in the guest and prints the PORTALS| transcript) and passes the
# transcript to the Rust checker test/portals-check.rs, which makes every assertion: the
# recipe and lock, the shipped portals.conf/session-sway/os-session-audio files, PipeWire
# nodes in the session, the ScreenCast portal property read and CreateSession request
# initiation through the wlroots backend (unchanged frontend PID) and its negative control,
# a host xdg-open stand-in dispatch, and audio-daemon cleanup on logout. Needs the desktop
# image (./build.sh all of that variant; built here if it is missing).
set -eu
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
[ $# -eq 0 ] || { echo "usage: $0" >&2; exit 2; }
mkdir -p "$ROOT/out/test"
checker="$ROOT/out/test/portals-check"
checker_tests="$ROOT/out/test/portals-check-tests"
cleanup() { rm -f "$checker" "$checker_tests"; }
trap cleanup EXIT
cleanup

# Substantive checker regressions in Rust: missing markers, failed evidence, negative
# control, unchanged frontend PID and the logout fixture predicate.
rustc --test --edition 2021 -o "$checker_tests" "$TESTDIR/portals-check.rs"
"$checker_tests" >/dev/null
echo "ok   - Rust portals checker regression fixtures pass (missing marker, negative control, frontend PID, logout fixture)"
rustc -O --edition 2021 -o "$checker" "$TESTDIR/portals-check.rs"

cd "$ROOT" || exit 1
. "$TESTDIR/common.sh"
dir=out/desktop
[ "$VARIANT" != desktop ] || dir=out
[ -s "$dir/$PRODUCT_ID.efi" ] || VARIANT=desktop ./build.sh all || { echo "FAIL - the desktop image is built"; exit 1; }
log="$ROOT/out/test/portals.log"
set +e
(
	unset NET GUEST_FILES DIRECT EXTRA_DISK
	export MEM="${MEM:-3G}" # the root of this image is in memory
	qemu_py "$dir/$PRODUCT_ID.efi" drive /work/test/portals.py
) > "$log" 2>&1
rc=$?
set -e
cat "$log"
[ "$rc" -eq 0 ] || echo "FAIL - the VM driver did not run to completion (exit status $rc)"
set +e
"$checker" "$PRODUCT_ID" "$ROOT" < "$log"
check_rc=$?
set -e
[ "$rc" -eq 0 ] || exit 1
exit "$check_rc"
