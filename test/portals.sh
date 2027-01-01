#!/bin/sh
# T08.4 end-to-end: portals and boxed apps (D08.6). The shell only builds the desktop image
# when missing, boots it through test/portals.py (the legacy VM driver, which runs
# test/portals-guest.sh in the guest and prints the PORTALS| transcript) and passes the
# transcript to the Rust checker test/portals-check.rs, which makes every assertion: the
# recipe and lock, the shipped portals.conf/session-sway/os-session-audio files, PipeWire
# nodes in the session, the ScreenCast portal property read and CreateSession request
# initiation through the wlroots backend (unchanged frontend PID) and its negative control,
# a host xdg-open stand-in dispatch, and audio-daemon cleanup on logout. The small Rust
# collector test/portals-collector.rs reads the frontend's environ on stdin and is attached
# read-only to the VM. Needs the desktop image (./build.sh all of that variant; built here
# if it is missing).
set -eu
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
[ $# -eq 0 ] || { echo "usage: $0" >&2; exit 2; }
mkdir -p "$ROOT/out/test"
checker="$ROOT/out/test/portals-check"
checker_tests="$ROOT/out/test/portals-check-tests"
collector_tests="$ROOT/out/test/portals-collector-tests"
helperdir="$ROOT/out/test/portals-helper"
cleanup() { rm -f "$checker" "$checker_tests" "$collector_tests"; rm -rf "$helperdir"; }
trap cleanup EXIT
cleanup
mkdir -p "$helperdir"

# Substantive checker and collector regressions in Rust: missing markers, failed evidence,
# negative control, unchanged frontend PID, logout fixture and synthetic NUL records
# (multiline unrelated value, missing value).
rustc --test --edition 2021 -o "$checker_tests" "$TESTDIR/portals-check.rs"
"$checker_tests" >/dev/null
echo "ok   - Rust portals checker regression fixtures pass (missing marker, negative control, frontend PID, logout fixture)"
rustc -O --edition 2021 -o "$checker" "$TESTDIR/portals-check.rs"
rustc --test --edition 2021 -o "$collector_tests" "$TESTDIR/portals-collector.rs"
"$collector_tests" >/dev/null
echo "ok   - Rust portal env collector fixtures pass (multiline unrelated value, missing value, multiple records)"
rustc -O --edition 2021 -C opt-level=z -C lto=fat -C codegen-units=1 -C panic=abort -C strip=symbols -C target-feature=+crt-static \
	-o "$helperdir/os-env-collector" "$TESTDIR/portals-collector.rs"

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
