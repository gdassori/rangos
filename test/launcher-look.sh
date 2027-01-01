#!/bin/sh
# T08.20. No graphical boot or layer surface is required for these policy checks.
set -eu
cd "$(dirname "$0")/.."
. ./recipe.conf
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
# Every theme must reject a deficient muted colour and a deficient box boundary.
python3 test/theme-contrast.py
for theme in os-dark os-light high-contrast; do
    python3 - "$theme" "$tmp" <<'PY'
from pathlib import Path
import configparser
import sys
p = configparser.ConfigParser(interpolation=None)
p.read('cli/data/theme.palette')
theme, directory = sys.argv[1:]
for token, value in (("muted", "#777777"), ("box_line", p[theme]["background"])):
    old = p[theme][token]
    p[theme][token] = value
    with (Path(directory) / (token + '.palette')).open('w') as f:
        p.write(f, space_around_delimiters=False)
    p[theme][token] = old
PY
    for token in muted box_line; do
        rc=0
        python3 test/theme-contrast.py "$tmp/$token.palette" > "$tmp/negative" || rc=$?
        test "$rc" -eq 1
        grep -q "^FAIL - $theme $token/" "$tmp/negative"
    done
    echo "ok   - $theme: muted text and box boundary negative controls"
done

dir=out/desktop
[ "$VARIANT" != desktop ] || dir=out
MEM=3G IMAGE="$dir/$PRODUCT_ID.efi" test/run.sh '
set -eu
export HOME=$(mktemp -d)
export XDG_CONFIG_HOME="$HOME/.config"
export XDG_RUNTIME_DIR="$HOME/run"
export WAYLAND_DISPLAY=wayland-fixture
. /etc/os-release
state() { rang launcher query --json --state; }
echo "DEFAULT: $(state)"
test ! -e "$XDG_CONFIG_HOME"
rc=0
rang launcher query --state >/dev/null 2>&1 || rc=$?
echo "BAD-ARGS: $rc"
rang ui motion off --json >/dev/null
echo "MOTION: $(state)"
for theme in os-dark os-light high-contrast; do
    if [ "$theme" = high-contrast ]; then rang theme contrast --json >/dev/null; else rang theme "$theme" --json >/dev/null; fi
    echo "STATE $theme: $(state)"
    echo "THEME $theme: $(rang theme --json)"
    file="$XDG_CONFIG_HOME/$ID/theme/launcher.ini"
    foot --check-config -c "$file" >/dev/null
    sed "s/^/FOOT $theme: /" "$file"
done
rang keys | sed "s/^/KEY: /"
# Inspection of broken state must fail instead of inventing a default or repairing it.
file="$XDG_CONFIG_HOME/$ID/theme/ui.conf"
printf "scale=9\n" > "$file"
rc=0
state > "$HOME/bad.out" 2>/dev/null || rc=$?
echo "BAD-STATE: $rc"
test ! -s "$HOME/bad.out"
grep -qx "scale=9" "$file"
' > "$tmp/guest.log"
python3 test/launcher-look.py "$tmp/guest.log"
