#!/bin/sh
# Unit checks of the actual installer detection and marker logic; no block devices or mounts.
set -eu
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export TMPDIR="$tmp"
# Load only the shared read-only probe and completion functions, not the CLI dispatcher.
sed -n '/^esp_of()/,/^mirror_branch()/p' "$ROOT/overlay/usr/sbin/installer" | sed '$d' > "$tmp/functions"
. "$tmp/functions"
g1=11111111-1111-1111-1111-111111111111
g2=22222222-2222-2222-2222-222222222222
case_name=clean
sgdisk() {
	[ "$1" = -i ] || return 1
	case "$case_name:$2" in
	clean:*|esp:2) return 1 ;;
	foreign:1) name=foreign-esp; guid=$g1 ;;
	foreign:2) name=foreign-root; guid=$g2 ;;
	*:1) name="${PRODUCT_ID}-esp"; guid=$g1 ;;
	*:2) name="${PRODUCT_ID}-root"; guid=$g2 ;;
	esac
	printf "Partition unique GUID: %s\nPartition name: '%s'\n" "$guid" "$name"
}
cryptsetup() {
	[ "$1" = isLuks ] && [ "$2" = /dev/vda2 ] && [ "$case_name" != notluks ]
}
mount() {
	[ "$*" = "-t vfat -o ro,noatime,nosuid,nodev,noexec /dev/vda1 $6" ] || return 1
	[ "$case_name" != mountfail ] || return 1
	: > "$6/.mounted"
	case "$case_name" in
	complete) printf '%s\n' "$g2" > "$(install_record "$6")" ;;
	stale) printf '%s\n' "$g1" > "$(install_record "$6")" ;;
	malformed) printf '%s\nextra\n' "$g2" > "$(install_record "$6")" ;;
	esac
}
mountpoint() { [ "$1" = -q ] && [ -f "$2/.mounted" ]; }
umount() { rm -f "$1/.mounted" "$(install_record "$1")"; }
check() {
	case_name=$1
	got=$(partial_install_id /dev/vda)
	[ "$got" = "$2" ] || { echo "FAIL - $1: expected '$2', got '$got'"; exit 1; }
	[ "$(find "$tmp" -mindepth 1 -maxdepth 1 -type d | wc -l)" -eq 0 ] ||
		{ echo "FAIL - $1 left a temporary mount directory"; exit 1; }
	echo "ok   - $1"
}
check clean ''
check foreign ''
check esp "$g1:unknown"
check notluks "$g1:$g2"
check interrupted "$g1:$g2"
check mountfail "$g1:$g2"
check stale "$g1:$g2"
check malformed "$g1:$g2"
check complete ''
# Verify the installer emits actionable, disk-specific confirmation instructions.
partial_install_notice /dev/vda | grep -q 'wipe-and-restart:vda'
echo 'ok   - explicit confirmation notice'
# The actual run guard, including the wizard's recovery instruction after a
# failed run created a new partition layout. No block device is used here.
die() { echo "$*" >&2; exit 1; }
state_get() {
    case "$1" in disk) printf '%s\n' /dev/vda ;; partial_confirmation) printf '%s\n' "$confirmed" ;; esac
}
disk=/dev/vda
want_name=vda
background=1
answers=
wipe_and_restart=
case_name=interrupted
confirmed=
if out=$(require_partial_confirmation 2>&1); then exit 1; fi
printf '%s\n' "$out" | grep -q 'back to disk selection: type wipe-and-restart:vda again'
confirmed="$g1:$g2"
require_partial_confirmation
g2=33333333-3333-3333-3333-333333333333
if out=$(require_partial_confirmation 2>&1); then exit 1; fi
printf '%s\n' "$out" | grep -q 'back to disk selection: type wipe-and-restart:vda again'
confirmed="$g1:$g2"
require_partial_confirmation
background=
if out=$(require_partial_confirmation 2>&1); then exit 1; fi
printf '%s\n' "$out" | grep -q 'refusing without wipe-and-restart confirmation'
wipe_and_restart=yes
require_partial_confirmation
echo 'ok   - stale wizard confirmation refused, renewed confirmation accepted, CLI guard intact'
# The completion marker is written only against an actual root partition GUID.
case_name=complete
target="$tmp/target"
disk=/dev/vda
mkdir -p "$target/boot/efi"
sync() { echo sync >> "$tmp/syncs"; }
mark_install_complete
[ "$(cat "$(install_record "$target/boot/efi")")" = "$g2" ]
[ "$(wc -l < "$tmp/syncs")" -eq 2 ]
echo 'ok   - completion record bound to root GUID and flushed'
