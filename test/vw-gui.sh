#!/bin/sh
# T07.7 end-to-end: the shipped views in windows of their own on the desktop (vw-gui, D07.4), on a
# machine without a GPU. Needs the desktop image (./build.sh all of that variant; built here if it
# is missing). test/vw_gui.py drives the machine and looks at its pictures:
#   out/test/view-{disk,processes,services,syslog,wifi}-{dark,light}.png   (in the report)
#   out/test/view-confirm-dark.png                                         (in the report)
#   out/test/view-failed-<n>.png    what a failed check looked at, also in out/ci/vw-gui, which the
#                                   job of the CI hands on
set -u
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
. "$TESTDIR/common.sh"
cd "$ROOT" || exit 1
[ $# -eq 0 ] || { echo "usage: $0" >&2; exit 2; }
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }

dir=out/desktop
[ "$VARIANT" != desktop ] || dir=out
[ -s "$dir/$PRODUCT_ID.efi" ] || TEST_IMAGE=1 VARIANT=desktop ./build.sh all || { bad "the desktop image is built"; exit 1; }
mkdir -p out/test
log=out/test/vw-gui.log
rm -rf out/test/view-*.png out/ci/vw-gui "$log"

for test in a_confirmation_shows_the_command_as_it_is_and_no_is_no a_long_command_is_read_to_its_end_before_yes_counts; do
	if grep -qx "test draw::tests::$test ... ok" "$dir/views-test.log"; then
		ok "the unit test $test passed in the build"
	else
		bad "the unit test $test passed in the build"
	fi
done
# Only this variant has it. (Another variant is looked at if it has been built.)
for other in $VARIANTS; do
	d=out/$other
	[ "$other" != "$VARIANT" ] || d=out
	if [ "$other" = desktop ] || [ ! -d "$d/rootfs/usr/bin" ]; then continue; fi
	if [ -e "$d/rootfs/usr/bin/vw-gui" ]; then bad "vw-gui is not in $other"; else ok "vw-gui is not in $other"; fi
done

if guest_check; then ok "test/guest-check is built, and its unit tests pass"; else bad "test/guest-check is built, and its unit tests pass"; exit 1; fi
# In a subshell: qemu_py sets an EXIT trap of its own.
(
	unset NET GUEST_FILES DIRECT EXTRA_DISK
	export MEM="${MEM:-3G}" # the root of this image is in memory
	qemu_py "$dir/$PRODUCT_ID.efi" drive /work/test/vw_gui.py
) > "$log" 2>&1
rc=$?
cat "$log"
if [ "$rc" -eq 0 ] && grep -qx 'vw_gui.py: the end' "$log"; then
	ok "test/vw_gui.py ran to its end with every check passing"
else
	bad "test/vw_gui.py ran to its end with every check passing (exit status $rc)"
fi
for f in out/test/view-failed-*.png; do [ ! -e "$f" ] || { mkdir -p out/ci/vw-gui && cp "$f" out/ci/vw-gui/; }; done

if [ "$fail" -eq 0 ]; then
	if python3 - "$PRODUCT_NAME" <<'PY'; then
import json, os, shutil, sys
out = "out/ci/showcase"
os.makedirs(out, exist_ok=True)
index = {"format": 2, "product": sys.argv[1], "captures": []}
if os.path.exists(out + "/index.json"):
    with open(out + "/index.json", encoding="utf-8") as f:
        index = json.load(f)
shots = [(f"view-{v}-{t}", v, f"The view {v} in a window, {t}") for t in ("dark", "light") for v in ("disk", "processes", "services", "syslog", "wifi")]
for name, view, title in [*shots, ("view-confirm-dark", "processes", "A view asks before it runs a command")]:
    index["captures"] = [c for c in index["captures"] if c["id"] != name] + [{
        "id": name, "title": title, "command": f"vw-gui {view}",
        "note": "Taken by test/vw-gui.sh with grim, on a machine without a GPU. That machine has no radio: the networks, and most lines of the log, are the test's own.",
        "kind": "picture", "file": f"{name}.png", "exit_status": 0}]
    shutil.copyfile(f"out/test/{name}.png", f"{out}/{name}.png")
with open(out + "/index.json", "w", encoding="utf-8") as f:
    json.dump(index, f, indent=2)
    f.write("\n")
PY
		ok "Done-check: the pictures are among the captures of the report"
	else
		bad "Done-check: the pictures are among the captures of the report"
	fi
fi
exit "$fail"
