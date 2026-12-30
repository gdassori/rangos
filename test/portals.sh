#!/bin/sh
# T08.4 end-to-end: portals and boxed apps (D08.6). First what the recipe and the lock say
# (no VM), then the desktop image in a VM (test/portals.py): PipeWire nodes in the
# session, the ScreenCast portal property read and CreateSession request initiation
# through the wlroots backend (with unchanged frontend PID) and its negative control,
# a host xdg-open stand-in dispatch, and audio-daemon cleanup on logout. Needs the
# desktop image (./build.sh all of that variant; built here if it is missing).
set -u
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
[ $# -eq 0 ] || { echo "usage: $0" >&2; exit 2; }
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
check() { desc=$1; shift; if "$@"; then ok "$desc"; else bad "$desc"; fi; }

# --- what the recipe, its lock and the shipped files say ---
for p in xdg-desktop-portal xdg-desktop-portal-wlr xdg-utils pipewire-pulse wireplumber pipewire-tools; do
	case " $PACKAGES_desktop " in *" $p "*) ok "the desktop variant installs $p" ;; *) bad "the desktop variant installs $p" ;; esac
done
eval "lockf=\${LOCK_FILE_desktop:-$LOCK_FILE}"
for p in xdg-desktop-portal xdg-desktop-portal-wlr xdg-utils xdg-document-portal pipewire-pulse wireplumber pipewire-tools; do
	check "the desktop lock contains $p" grep -q "^$p " "$ROOT/$lockf"
done
check "portals.conf names wlr for ScreenCast and Screenshot" \
	grep -qx 'org.freedesktop.impl.portal.ScreenCast=wlr' "$ROOT/cli/data/session/portals.conf"
check "portals.conf names wlr for Screenshot" \
	grep -qx 'org.freedesktop.impl.portal.Screenshot=wlr' "$ROOT/cli/data/session/portals.conf"
check "session-sway starts the session audio when it is there" \
	grep -q 'os-session-audio' "$ROOT/cli/data/session/session-sway"
check "session-sway sets XDG_CONFIG_DIRS before it starts the bus (the portals inherit its environment)" \
	grep -q 'XDG_CONFIG_DIRS' "$ROOT/cli/data/session/session-sway"
[ -x "$ROOT/cli/data/session/os-session-audio" ] && ok "os-session-audio is executable" || bad "os-session-audio is executable"
grep -q 'xdg-desktop-portal/portals.conf' "$ROOT/build.sh" && ok "build.sh installs portals.conf where the frontend looks" || bad "build.sh installs portals.conf where the frontend looks"
grep -q 'xdg-desktop-portal/portals.conf' "$ROOT/overlay/usr/sbin/installer" && ok "the installer copies portals.conf to an installed system" || bad "the installer copies portals.conf to an installed system"
check "the wlroots portal backend is started through the product's wrapper (the bus predates sway's socket)" \
	grep -qx 'Exec=/usr/libexec/os/os-portal-wlr' "$ROOT/cli/data/session/wlr-portal.service"

# --- the desktop image in a VM ---
. "$TESTDIR/common.sh"
cd "$ROOT" || exit 1
dir=out/desktop
[ "$VARIANT" != desktop ] || dir=out
[ -s "$dir/$PRODUCT_ID.efi" ] || VARIANT=desktop ./build.sh all || { bad "the desktop image is built"; exit 1; }
mkdir -p out/test
rm -f out/test/portals.log
(
	unset NET GUEST_FILES DIRECT EXTRA_DISK
	export MEM="${MEM:-3G}" # the root of this image is in memory
	qemu_py "$dir/$PRODUCT_ID.efi" drive /work/test/portals.py
) > out/test/portals.log 2>&1
rc=$?
cat out/test/portals.log
if [ "$rc" -eq 0 ] && grep -qx 'portals.py: the end' out/test/portals.log; then
	ok "test/portals.py ran to its end with every check passing"
else
	bad "test/portals.py ran to its end with every check passing (exit status $rc)"
fi
exit "$fail"
