#!/bin/sh
# T08.18 end-to-end: the launcher on the desktop (D08.10), used with keys on a machine with a
# virtio-gpu card. Needs the desktop image (./build.sh all of that variant; built here if it is
# missing). test/launcher_desktop.py drives the machine; this looks at its pictures:
#   out/test/launcher-desktop.png               the desktop as a login finds it, and
#   out/test/launcher-desktop-{dark,light}.png  with a line typed, in each theme (in the report)
#   out/test/launcher-card{,-light}.png         the launcher alone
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
[ -s "$dir/$PRODUCT_ID.efi" ] || VARIANT=desktop ./build.sh all || { bad "the desktop image is built"; exit 1; }
mkdir -p out/test
log=out/test/launcher-desktop.log
rm -f out/test/launcher-*.png "$log"

# In a subshell: qemu_py sets an EXIT trap of its own.
(
	unset NET GUEST_FILES DIRECT EXTRA_DISK
	export MEM="${MEM:-3G}" # the root of this image is in memory
	qemu_py "$dir/$PRODUCT_ID.efi" drive /work/test/launcher_desktop.py
) > "$log" 2>&1
rc=$?
cat "$log"
if [ "$rc" -eq 0 ] && grep -qx 'launcher_desktop.py: the end' "$log"; then
	ok "test/launcher_desktop.py ran to its end with every check passing"
else
	bad "test/launcher_desktop.py ran to its end with every check passing (exit status $rc)"
fi

# picture <name> <what> [<another>]: the card alone, with the size sway gave it; not one colour,
# and not the picture <another>.
picture() {
	size=$(sed -n "s/^card $1 \([0-9]*\)x\([0-9]*\)$/\1 \2/p" "$log")
	# shellcheck disable=SC2086 # two words, and none or two
	if said=$(python3 test/check-png.py "out/test/$1.png" ${size:-0 0} ${3:+--differs-from "out/test/$3.png"} 2>&1); then
		ok "$2: $said"
	else
		bad "$2: $said"
	fi
}
picture launcher-card "Done-check: the picture of grim shows the launcher at its place"
picture launcher-card-light "and in the light theme it is another picture" launcher-card

if [ "$fail" -eq 0 ]; then
	if python3 - "$PRODUCT_NAME" <<'PY'; then
import json, os, shutil, sys
out = "out/ci/showcase"
os.makedirs(out, exist_ok=True)
index = {"format": 2, "product": sys.argv[1], "captures": []}
if os.path.exists(out + "/index.json"):
    with open(out + "/index.json", encoding="utf-8") as f:
        index = json.load(f)
for name, what in (("launcher-desktop", "as a login finds it"), ("launcher-desktop-dark", "two letters typed"), ("launcher-desktop-light", "the light theme")):
    index["captures"] = [c for c in index["captures"] if c["id"] != name] + [{
        "id": name, "title": f"The launcher on the desktop: {what}", "command": "rang launcher show",
        "note": "Taken by test/launcher-desktop.sh with grim. The launcher is there when the session starts, and Mod+Space hides it and brings it back.",
        "kind": "picture", "file": f"{name}.png", "exit_status": 0}]
    shutil.copyfile(f"out/test/{name}.png", f"{out}/{name}.png")
with open(out + "/index.json", "w", encoding="utf-8") as f:
    json.dump(index, f, indent=2)
    f.write("\n")
PY
		ok "Done-check: the pictures of the desktop are among the captures of the report"
	else
		bad "Done-check: the pictures of the desktop are among the captures of the report"
	fi
fi
exit "$fail"
