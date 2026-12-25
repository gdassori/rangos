#!/bin/sh
# Usage: test/showcase.sh
# T10.17, F60: the showcase of the CI report. Boots out/$PRODUCT_ID.efi (build it first)
# once, with a blank sparse disk attached (per common.sh it is /dev/vda in the guest), and
# captures in the guest (test/showcase-guest.sh):
#   - what `vw run` draws for five views, as terminal screens: typed into a tmux terminal
#     in the guest, driven with keys, and captured with colours once the data of the view
#     is on the screen (rows in the shape of the source, never a label). Three are example
#     views (views/examples: services, syslog, disk), two are written for the showcase
#     (test/fixtures/showcase: packages, processes) with the tools of the base image.
#     Together: a table and its selection, the filter, text + chart + table in one view,
#     a stream and a form, the confirmation of an action with its argv;
#   - `vw check` on a broken view, as a terminal screen;
#   - `installer plan --disk /dev/vda --dry-run` and the help of `rang`, `ao` and
#     `installer`, as plain text.
# Not shown: views/examples/wifi.view (the virtual machine has no wireless device and the
# image no `nmcli`: the view would be its empty state), views/examples/processes.view (it
# asks `ps` for `pcpu`, which the `ps` of the base image does not have).
# test/showcase.py then checks every capture (expected status, not empty, the content it
# is meant to show; a view must not be an empty frame) and writes those that pass, with
# their index.json, to $SHOWCASE_OUT (default out/ci/showcase; the workflow copies it to
# out/report/showcase). One `ok`/`FAIL` line per check; exits non-zero if any failed, so a
# view without its data fails CI instead of being published as an empty box.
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
own="$TESTDIR/fixtures/showcase"
GUEST_FILES=""
for view in "$examples/services.view" "$examples/syslog.view" "$examples/disk.view" \
	"$own/packages.view" "$own/processes.view" "$examples/broken/unknown-field.view"; do
	GUEST_FILES="$GUEST_FILES $view:/tmp/$(basename "$view")"
done
export GUEST_FILES
# The guest script waits for 12 conditions, each for 30 s at least (see `await` there).
# Met at once they take well under a minute in all, the eight columns of the chart most
# of it; a view whose data never comes gives up at its first condition.
export CMD_TIMEOUT=${CMD_TIMEOUT:-600}

# The guest script travels as the command itself (qemu.py feeds it base64-encoded).
guest="set -- /dev/vda
$(cat "$TESTDIR/view-wait.sh")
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
