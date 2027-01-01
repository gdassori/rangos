#!/bin/sh
# Usage: test/smoke-desktop.sh [--no-net] [--rebuild]
# T10.13: graphical boot smoke test. Builds (if missing, or --rebuild) a DESKTOP=1
# installed disk (test/mkinstalled.sh: an installation with the desktop (T08.22) plus chromium
# and the smoke-test driver), boots it alone (test/qemu.py desktopboot - LUKS unlock, sway,
# chromium on https://github.com, 3 grim screenshots, a DevTools poll), and writes
# out/report/{run.json,01-desktop.png,02-browser.png,03-github.png}. Exits 0 only if
# every step passed.
# F66: the same session then shows three views in a terminal window (`vw run` in foot,
# test/smoke-views-guest.sh): out/report/{04-vw-services,05-vw-processes,06-vw-confirm}.png,
# each taken once the data of the view is on the screen, with that screen as text next to
# it (.txt). Checked here: each picture has the size of the output, is not one colour, is
# not the picture of the bare desktop nor of the view before it (test/check-png.py), and
# the text shows the view with its rows (test/smoke-views.py).
# F80: the disk stays in out/ with the passphrase and the password of its user (files next to
# it): test/film-record.sh boots it once more, after this test, to film the system in use.
# --no-net: the negative control, by hand (no test starts it): boots the VM with no guest NIC
# at all. The browser can then never reach github.com, so the "page" step has to fail: exit
# status 0 if it did, 1 if the page was called good all the same.
# --rebuild: rebuilds out/smoke-desktop.img even if it already exists.
set -eu
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
cd "$ROOT"
. "$ROOT/recipe.conf"

net=1
rebuild=
for a in "$@"; do
	case "$a" in
	--no-net) net=0 ;;
	--rebuild) rebuild=1 ;;
	*)
		echo "usage: $0 [--no-net] [--rebuild]" >&2
		exit 2
		;;
	esac
done

img="$ROOT/out/smoke-desktop.img"
passfile="$img.pass"
userpassfile="$img.userpass"
if [ -n "$rebuild" ] || [ ! -s "$img" ] || [ ! -s "$passfile" ] || [ ! -s "$userpassfile" ]; then
	echo "smoke-desktop: building $img (DESKTOP=1, this downloads ~450 MiB of packages)..." >&2
	# From the medium for a real machine: the wallpapers are not on the small one (core-vm).
	medium="$ROOT/out/core-hw/$PRODUCT_ID.efi"
	[ "$VARIANT" != core-hw ] || medium="$ROOT/out/$PRODUCT_ID.efi"
	[ -s "$medium" ] || VARIANT=core-hw ./build.sh all
	IMAGE="$medium" DESKTOP=1 USERPASS_OUT="$userpassfile" "$TESTDIR/mkinstalled.sh" "$img" "$passfile"
fi

rm -rf "$ROOT/out/report"
mkdir -p "$ROOT/out/report"

# By file, never as a string (F30): $passfile is under out/, which the test container sees.
export PASSPHRASE_FILE="$passfile"
COMMIT_SHA=$(git rev-parse HEAD 2>/dev/null || echo unknown)
export COMMIT_SHA
# LC_ALL=C: a locale with a non-Gregorian calendar would change the year.
RUN_DATE=$(LC_ALL=C date -u +%Y-%m-%dT%H:%M:%SZ)
export RUN_DATE
export MEM=${MEM:-3G}
export SMOKE_TIMEOUT=${SMOKE_TIMEOUT:-120}
export BOOT_TIMEOUT=${BOOT_TIMEOUT:-90}
if [ "$net" = 1 ]; then
	export NET=1
else
	unset NET || true
fi

. "$TESTDIR/common.sh"
rc=0
qemu_py "$img" desktopboot "/work/out/report" || rc=$?

if [ ! -f "$ROOT/out/report/run.json" ]; then
	echo "smoke-desktop: FAIL: no run.json written" >&2
	exit 1
fi

check_fail=0
for shot in 01-desktop.png 02-browser.png 03-github.png; do
	if [ -s "$ROOT/out/report/$shot" ]; then
		python3 "$TESTDIR/check-png.py" "$ROOT/out/report/$shot" 1280 720 || check_fail=1
	else
		echo "smoke-desktop: FAIL: $shot missing or empty" >&2
		check_fail=1
	fi
done

# The views (F66). A view whose data did not come has no picture: that is a failure here.
# Their checker first: it says whether it was the terminal that failed (F108).
python3 "$TESTDIR/smoke-views.py" "$ROOT/out/report" || check_fail=1
before=01-desktop.png
for shot in 04-vw-services.png 05-vw-processes.png 06-vw-confirm.png; do
	if [ -s "$ROOT/out/report/$shot" ]; then
		python3 "$TESTDIR/check-png.py" "$ROOT/out/report/$shot" 1280 720 \
			--differs-from "$ROOT/out/report/01-desktop.png" || check_fail=1
		if [ "$before" != 01-desktop.png ]; then
			python3 "$TESTDIR/check-png.py" "$ROOT/out/report/$shot" 1280 720 \
				--differs-from "$ROOT/out/report/$before" || check_fail=1
		fi
		before=$shot
	else
		echo "smoke-desktop: FAIL: $shot missing or empty (the view did not get its data, or was not opened)" >&2
		check_fail=1
	fi
done

if [ "$net" = 0 ]; then
	page_step=$(python3 -c "import json; print(json.load(open('$ROOT/out/report/run.json'))['steps'].get('page', ''))")
	if [ "$page_step" = fail ]; then
		echo "smoke-desktop: --no-net negative control: the github step failed as expected (no network)" >&2
		exit 0
	fi
	echo "smoke-desktop: --no-net but the github step did NOT fail - negative control did not trigger" >&2
	exit 1
fi

if [ "$rc" != 0 ] || [ "$check_fail" != 0 ]; then
	echo "smoke-desktop: FAIL (desktopboot rc=$rc, png-check-fail=$check_fail)" >&2
	exit 1
fi
echo "smoke-desktop: PASS - out/report/ written"
