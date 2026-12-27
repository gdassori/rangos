#!/bin/sh
# T02.19 (finding F92): the installed system speaks on the screen. One disk installed with
# the defaults, booted twice on a machine with a screen, a keyboard and a serial port
# (test/screen.py): the question for the passphrase is read off a picture of the screen, the
# passphrase typed on QEMU's keyboard starts the system, the serial line stays silent, and a
# boot that fails leaves its messages on the screen. That an install with serial_console =
# "yes" asks on the serial line as before is what every other test of an installed disk
# relies on; test/installer.sh checks its command line.
# Builds nothing: out/$PRODUCT_ID.efi first (./build.sh). Needs /dev/kvm and the network.
set -u
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
. "$TESTDIR/common.sh"

img="$ROOT/out/test/screen-disk.img"
passf="$ROOT/out/test/screen.pass"
cleanup() { rm -f "$img" "$passf"; }
trap cleanup EXIT
mkdir -p "$ROOT/out/test"

fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
says() { printf '%s\n' "$out" | grep -qE -- "$1"; }

out=$(SCREEN_ONLY=1 "$TESTDIR/mkinstalled.sh" "$img" "$passf" 2>&1)
rc=$?
printf '%s\n' "$out"
if [ "$rc" -ne 0 ] || [ ! -s "$passf" ]; then bad "a disk is installed with the defaults"; exit 1; fi
ok "a disk is installed with the defaults"
if says '^mkinstalled: cmdline: console=tty0 loglevel=4 cryptroot=' && ! says '^mkinstalled: cmdline: .*(ttyS|quiet)'; then
	ok "its kernel command line names the screen, no serial line and no quiet"
else
	bad "its kernel command line names the screen, no serial line and no quiet"
fi
if says '^mkinstalled: keyboard: \[\] \[\]$'; then ok "it has no keyboard layout set: that of the kernel, US (F95)"; else bad "it has no keyboard layout set: that of the kernel, US (F95)"; fi
if says '^mkinstalled: login on the serial line: 0$'; then ok "it starts no login on a serial line"; else bad "it starts no login on a serial line"; fi
if says '^installer: NOTE: this command runs on the serial line /dev/ttyS0, and the installed system will not use it'; then
	ok "the installer, itself run on a serial line, says that the installed system will not use it"
else
	bad "the installer, itself run on a serial line, says that the installed system will not use it"
fi

export PASSPHRASE_FILE="$passf"
for case in boot failed; do
	echo "--- $case"
	(qemu_py "$img" screen "$case") || fail=1
done

if [ "$fail" -eq 0 ]; then echo "screen.sh: all checks passed"; else echo "screen.sh: FAILURES above"; fi
exit "$fail"
