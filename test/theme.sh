#!/bin/sh
# T08.6 checks the palette, a deliberately inadequate colour, and rang in the live VM.
set -eu
cd "$(dirname "$0")/.."
python3 test/theme-contrast.py
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
sed 's/^muted=#a9b4c6$/muted=#777777/' cli/data/theme.palette > "$tmp/bad.palette"
rc=0
python3 test/theme-contrast.py "$tmp/bad.palette" > "$tmp/negative.log" || rc=$?
test "$rc" -eq 1
grep -q '^FAIL - os-dark muted/' "$tmp/negative.log"
echo "ok   - a planted low-contrast colour is rejected"
out=$(test/run.sh '
set -eu
export XDG_CONFIG_HOME=$(mktemp -d)
export HOME="$XDG_CONFIG_HOME"
. /etc/os-release
echo "PALETTE_SUM=$(sha256sum "/usr/share/$ID/theme/palette" | cut -d " " -f 1)"
echo "DEFAULT=$(rang theme --json)"
test -z "$(ls -A "$XDG_CONFIG_HOME")"
echo "CONTRAST=$(rang theme contrast --json)"
echo "SCALE=$(rang ui scale 1.5 --json)"
echo "MOTION=$(rang ui motion off --json)"
echo "LIGHT=$(rang theme os-light --json)"
echo "PERSIST=$(rang theme --json)"
dir="$(find "$XDG_CONFIG_HOME" -type l -name theme -print)"
test -n "$dir"
grep -q "output \* scale 1.5" "$dir/sway.conf"
# The output alone carries the scale: a larger font would be drawn larger once more (F133).
grep -qx "font=DejaVu Sans Mono:size=12" "$dir/foot.ini"
grep -q "^regular7=14161b$" "$dir/foot.ini"
grep -q "^dim7=3d4656$" "$dir/foot.ini"
test -s "$dir/mako.conf"
test -s "$dir/swaylock.conf"
test -s "$dir/tmux.conf"
test -s "$dir/console.palette"
rc=0
rang ui scale NaN --json || rc=$?
test "$rc" -eq 2
echo "AFTER=$(rang theme --json)"
# A broken managed snapshot must be repairable, but inspection is read-only.
printf "scale=9\n" > "$dir/ui.conf"
rc=0
rang theme --json >/dev/null 2>"$HOME/inspect.err" || rc=$?
test "$rc" -eq 1
grep -qx "scale=9" "$dir/ui.conf"
rang theme os-light --json > "$HOME/repaired.json" 2>"$HOME/repair.err"
grep -q "damaged UI settings replaced" "$HOME/repair.err"
echo "REPAIRED=$(cat "$HOME/repaired.json")"
rm "$dir/ui.conf"
rang ui scale 1.5 --json > "$HOME/repaired.json" 2>"$HOME/repair.err"
grep -q "damaged UI settings replaced" "$HOME/repair.err"
echo "MISSING_REPAIRED=$(cat "$HOME/repaired.json")"
')
printf '%s\n' "$out" > "$tmp/guest.log"
python3 - "$tmp/guest.log" cli/data/theme.palette <<'PY'
import hashlib
import json
import sys
from pathlib import Path

rows = {}
palette_sum = None
for line in Path(sys.argv[1]).read_text().splitlines():
    key, _, value = line.partition("=")
    if key == "PALETTE_SUM":
        palette_sum = value
    if key in ("DEFAULT", "CONTRAST", "SCALE", "MOTION", "LIGHT", "PERSIST", "AFTER", "REPAIRED", "MISSING_REPAIRED"):
        rows[key] = json.loads(value)
assert palette_sum == hashlib.sha256(Path(sys.argv[2]).read_bytes()).hexdigest()
assert rows["DEFAULT"]["theme"] == "os-dark"
assert rows["CONTRAST"]["theme"] == "high-contrast"
assert rows["CONTRAST"]["high_contrast"] is True
assert rows["CONTRAST"]["gradient"] is False
assert rows["SCALE"]["scale"] == 1.5
assert rows["MOTION"]["motion_ms"] == 0
assert rows["LIGHT"]["theme"] == "os-light"
assert rows["LIGHT"]["scale"] == 1.5
assert rows["LIGHT"]["motion_ms"] == 0
assert rows["LIGHT"] == rows["PERSIST"] == rows["AFTER"]
assert rows["REPAIRED"]["theme"] == "os-light"
assert rows["REPAIRED"]["scale"] == 1.0 and rows["REPAIRED"]["motion_ms"] == 120
assert rows["MISSING_REPAIRED"]["theme"] == "os-dark"
assert rows["MISSING_REPAIRED"]["scale"] == 1.5
print("ok   - theme, contrast, scale and motion JSON, generated fragments, persistence and explicit repair")
PY

# The desktop variant is the one containing foot. Check each actual generated configuration,
# not just the keys in a text file.
. ./recipe.conf
desktop=out/desktop
[ "$VARIANT" != desktop ] || desktop=out
[ -s "$desktop/$PRODUCT_ID.efi" ] || VARIANT=desktop ./build.sh all
IMAGE="$PWD/$desktop/$PRODUCT_ID.efi" test/run.sh '
set -eu
export XDG_CONFIG_HOME=$(mktemp -d)
. /etc/os-release
for theme in os-dark os-light contrast; do
    rang theme "$theme" >/dev/null
    foot --check-config -c "$XDG_CONFIG_HOME/$ID/theme/foot.ini"
    echo "ok   - foot accepts $theme"
done
'
