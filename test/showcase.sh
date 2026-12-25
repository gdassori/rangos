#!/bin/sh
# Usage: test/showcase.sh
# T10.17: the showcase of the CI report. Boots out/$PRODUCT_ID.efi (build it first) once,
# with a blank sparse disk attached (per common.sh it is /dev/vda in the guest), and
# captures in the guest (test/showcase-guest.sh):
#   - `vw` on two of the example views (views/examples) and on a broken one, as terminal
#     screens: typed into a tmux terminal in the guest and captured with colours;
#   - the help of `rang`, `ao` and `installer`, and `installer plan --disk /dev/vda
#     --dry-run`, as plain text.
# test/showcase.py then writes the captures and their index.json to $SHOWCASE_OUT (default
# out/ci/showcase; the workflow copies it to out/report/showcase) and checks every one of
# them: not empty, expected exit status, expected text. One `ok`/`FAIL` line per check;
# exits non-zero if any failed, so a broken `vw` fails CI instead of publishing an empty box.
# Nothing here is secret: the captures are the output of the commands listed above only.
set -eu
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
. "$TESTDIR/common.sh"

out=${SHOWCASE_OUT:-$ROOT/out/ci/showcase}
disk="$ROOT/out/test/showcase-disk.img"
raw="$ROOT/out/test/showcase.raw"
disk_bytes=$((64 * 1024 * 1024))
mkdir -p "$ROOT/out/test"
rm -rf "$out"
rm -f "$disk" "$raw"
dd if=/dev/zero of="$disk" bs=1M count=0 seek=64 2>/dev/null

examples="$ROOT/views/examples"
export EXTRA_DISK="$disk"
export GUEST_FILES="$examples/disk.view:/tmp/disk.view $examples/wifi.view:/tmp/wifi.view $examples/broken/unknown-field.view:/tmp/unknown-field.view"
export CMD_TIMEOUT=${CMD_TIMEOUT:-180}

# The guest script travels as the command itself (qemu.py feeds it base64-encoded).
guest="set -- /dev/vda
$(cat "$TESTDIR/showcase-guest.sh")"
rc=0
qemu_py "$ROOT/out/$PRODUCT_ID.efi" run "$guest" > "$raw" || rc=$?
rm -f "$disk" # here, not in an EXIT trap: qemu_py sets its own
if [ "$rc" != 0 ]; then
	echo "FAIL - the guest capture script ran to its end (qemu.py exit status $rc)"
	tail -n 30 "$raw"
	exit 1
fi
python3 "$TESTDIR/showcase.py" "$raw" "$out" "$disk_bytes" "$PRODUCT_NAME"
