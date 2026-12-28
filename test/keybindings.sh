#!/bin/sh
# T08.7: the vendor config and the actual installed rang keys output match the
# documented currently shipped D08.9/D08.10 bindings. No personal config read.
set -eu
cd "$(dirname "$0")/.."
. ./recipe.conf
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

python3 test/keybindings.py --self-test
python3 test/keybindings.py cli/data/session/sway.config
# Prove the actual checker refuses a duplicated shipped binding, not only a
# synthetic grammar fixture.
cp cli/data/session/sway.config "$tmp/duplicate"
printf '\n#: duplicate fixture\nbindsym Mod4+space nop\n' >> "$tmp/duplicate"
rc=0
python3 test/keybindings.py "$tmp/duplicate" > "$tmp/negative" 2>&1 || rc=$?
test "$rc" -eq 1
grep -q 'duplicate key' "$tmp/negative"
echo "ok   - the shipped configuration with a duplicate is refused"

dir=out/desktop
[ "$VARIANT" != desktop ] || dir=out
# Serial command, not a second graphical desktop/launcher smoke test.
MEM=3G IMAGE="$dir/$PRODUCT_ID.efi" test/run.sh '
set -eu
rang keys
echo ===VENDOR-CONFIG===
. /etc/os-release
cat "/usr/share/$ID/sway/config"
' > "$tmp/guest"
test "$(grep -xc '===VENDOR-CONFIG===' "$tmp/guest")" -eq 1
sed '/^===VENDOR-CONFIG===$/,$d' "$tmp/guest" > "$tmp/desktop"
sed '1,/^===VENDOR-CONFIG===$/d' "$tmp/guest" > "$tmp/config"
diff -u docs/keys-desktop.txt "$tmp/desktop"
echo "ok   - desktop rang keys matches the documented table"
python3 test/keybindings.py "$tmp/config"

# The same CLI on the console has the launcher's Alt keys in tmux notation.
# Use the core-vm image irrespective of the selected build variant.
dir=out/core-vm
[ "$VARIANT" != core-vm ] || dir=out
IMAGE="$dir/$PRODUCT_ID.efi" test/run.sh 'rang keys' > "$tmp/tty"
diff -u docs/keys-tty.txt "$tmp/tty"
echo "ok   - console rang keys matches the documented launcher table"
