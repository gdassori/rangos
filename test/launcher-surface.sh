#!/bin/sh
# T08.19 end-to-end: the layer surface skin over a fullscreen foot (D08.10). Substantive
# fixed-point checks are in Rust (test/launcher_surface_check.rs); this script boots the image,
# invokes the driver and publishes the dark and light screenshots to the report.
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
img=$dir/$PRODUCT_ID.efi
[ -n "${DIRECT:-}" ] && img=$ROOT/out/initrd.img
[ -s "$img" ] || VARIANT=desktop ./build.sh all || { bad "the desktop image is built"; exit 1; }
mkdir -p out/test out/ci/showcase
check_bin=out/test/launcher_surface_check
rustc -O "$TESTDIR/launcher_surface_check.rs" -o "$check_bin" || { bad "the Rust checker compiles"; exit 1; }

log=out/test/launcher-surface.log
rm -f out/test/launcher-surface*.png out/test/launcher-surface*.ppm out/test/launcher-surface*.tree out/test/launcher-surface.bench "$log"
(
	unset NET GUEST_FILES DIRECT EXTRA_DISK
	export MEM="${MEM:-3G}" # the root of this image is in memory
	qemu_py "$img" drive /work/test/launcher_surface.py
) > "$log" 2>&1
rc=$?
cat "$log"
if [ "$rc" -eq 0 ] && grep -qx 'launcher_surface.py: the end' "$log"; then
	ok "test/launcher_surface.py ran to its end with every check passing"
else
	bad "test/launcher_surface.py ran to its end with every check passing (exit status $rc)"
fi

card() {
	name=$1 rgb=$2
	r=$(($rgb >> 16 & 255)); g=$(($rgb >> 8 & 255)); b=$(($rgb & 255))
	if said=$("$check_bin" card "out/test/$name.ppm" "$r" "$g" "$b" 1000 2>&1); then
		ok "$name card pixels: $said"
	else
		bad "$name card pixels: $said"
	fi
}
card launcher-surface-dark 0x1b1e25
card launcher-surface-light 0xffffff
if said=$("$check_bin" card out/test/launcher-surface-typed.ppm 216 222 233 30 2>&1); then
	ok "typed row text reached the surface over fullscreen foot: $said"
else
	bad "typed row text reached the surface over fullscreen foot: $said"
fi

for name in launcher-surface-dark launcher-surface-light; do
	if said=$("$check_bin" tree "out/test/$name.tree" 2>&1); then
		ok "Done-check: no new window node in sway's tree ($name): $said"
	else
		bad "Done-check: no new window node in sway's tree ($name): $said"
	fi
done

if said=$("$check_bin" bench out/test/launcher-surface.bench 2>&1); then
	ok "Done-check: $said"
else
	bad "Done-check: $said"
fi

sizes=$(sed -n '/^launcher-surface-dark measured:/,+3p' "$log" | tail -n +2 | tr '\n' ' ')
set -- $sizes
if [ "$#" -eq 3 ] && "$check_bin" budgets "$1" "$2" && "$check_bin" budgets "$1" "$3"; then
	ok "Done-check: binary size and RSS (ps -o rss and statm) within budget"
else
	bad "Done-check: binary size and RSS within budget ($sizes)"
fi

if "$check_bin" budgets $(stat -c %s out/bin/os-launcher) 0 >/dev/null; then
	ok "Done-check: skin binary $(stat -c %s out/bin/os-launcher) bytes <= 6291456"
else
	bad "Done-check: skin binary size"
fi

if python3 - "$PRODUCT_NAME" <<'PY'
import json, os, shutil, sys
out = "out/ci/showcase"
os.makedirs(out, exist_ok=True)
index = {"format": 2, "product": sys.argv[1], "captures": []}
if os.path.exists(out + "/index.json"):
    with open(out + "/index.json", encoding="utf-8") as f:
        index = json.load(f)
for name, what in (("launcher-surface-dark", "in os-dark"), ("launcher-surface-light", "in os-light")):
    index["captures"] = [c for c in index["captures"] if c["id"] != name] + [{
        "id": name, "title": "The launcher layer surface: " + what, "command": "rang launcher show",
        "note": "Captured by test/launcher-surface.sh with grim over a fullscreen foot (T08.19, D08.10).",
        "kind": "picture", "file": f"{name}.png", "exit_status": 0}]
    shutil.copyfile(f"out/test/{name}.png", f"{out}/{name}.png")
with open(out + "/index.json", "w", encoding="utf-8") as f:
    json.dump(index, f, indent=2)
    f.write("\n")
PY
then
	ok "Done-check: the two screenshots are added to the published report (out/ci/showcase)"
else
	bad "Done-check: the two screenshots are added to the published report"
fi
exit "$fail"
