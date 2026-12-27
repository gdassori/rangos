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
grep -q "size=18.00" "$dir/foot.ini"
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
    if key in ("DEFAULT", "CONTRAST", "SCALE", "MOTION", "LIGHT", "PERSIST", "AFTER"):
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
print("ok   - theme, contrast, scale and motion JSON, generated fragments and persisted settings")
PY
