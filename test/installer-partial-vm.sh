#!/bin/sh
# T11.15: a disposable virtual disk simulates two interruption boundaries. The
# installer never gets explicit wipe permission here; none of its runs may write.
set -eu
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
. "$TESTDIR/common.sh"
mkdir -p "$ROOT/out/test"
img=$(mktemp "$ROOT/out/test/partial-disk.XXXXXX")
trap 'rm -f "$img"' EXIT
dd if=/dev/zero of="$img" bs=1M count=0 seek=768 2>/dev/null
export EXTRA_DISK=$img
export CMD_TIMEOUT=${CMD_TIMEOUT:-180}
out=$("$TESTDIR/run.sh" "$(cat <<'GUEST'
set -eu
. /etc/os-release
disk=/dev/vda
[ -b "$disk" ] && [ ! -b /dev/vda1 ] || exit 1
if /usr/libexec/os/os-data-init --is-boot-medium "$disk"; then exit 1; fi
check_plan() {
	before=$(sha256sum < "$disk")
	text=$(installer plan --disk "$disk" --dry-run)
	[ "$(sha256sum < "$disk")" = "$before" ] || exit 1
	case "$1:$text" in
	partial:*'partial install found'*) ;;
	clean:*'partial install found'*) exit 1 ;;
	clean:*) ;;
	*) exit 1 ;;
	esac
	echo "PLAN_$2=ok"
}
check_plan clean BLANK
sgdisk -n 1:0:+512MiB -t 1:ef00 -c "1:$ID-esp" "$disk" >/dev/null
mdev -s
check_plan partial ESP_ONLY
sgdisk -n 2:0:0 -t 2:8309 -c "2:$ID-root" "$disk" >/dev/null
mdev -s
for i in 1 2 3 4 5; do
	[ -b /dev/vda1 ] && [ -b /dev/vda2 ] && break
	sleep 1
	mdev -s
done
[ -b /dev/vda1 ] && [ -b /dev/vda2 ]
mkfs.vfat -F32 /dev/vda1 >/dev/null
umask 077
head -c 48 /dev/urandom | base64 | tr -d '\n' > /tmp/partial.pass
head -c 48 /dev/urandom | base64 | tr -d '\n' > /tmp/partial.user
cryptsetup luksFormat --batch-mode --type luks2 --key-file /tmp/partial.pass /dev/vda2
check_plan partial ENCRYPTED_ROOT
before=$(sha256sum < "$disk")
if installer run --disk "$disk" --confirm-name vda --passphrase-file /tmp/partial.pass --user user --user-password-file /tmp/partial.user > /tmp/partial.out 2>&1; then exit 1; fi
grep -q 'refusing without wipe-and-restart confirmation' /tmp/partial.out
[ "$(sha256sum < "$disk")" = "$before" ]
echo REFUSED=ok
export INSTALLER_STATE_DIR=/tmp/partial-wizard
if installer disk --disk "$disk" --confirm-name vda > /tmp/partial.out 2>&1; then exit 1; fi
grep -q 'type wipe-and-restart:vda' /tmp/partial.out
installer disk --disk "$disk" --confirm-name wipe-and-restart:vda >/dev/null
[ "$(installer get confirm_name)" = vda ]
[ "$(sha256sum < "$disk")" = "$before" ]
echo WIZARD_CONFIRMED=ok
# An earlier confirmation cannot apply to the different partition layout produced
# by a failed install (or a disk swapped/changed since selection). Change only GPT
# GUIDs on this disposable fixture; Step 7 must refuse, preserving every byte.
sgdisk -u 1:R -u 2:R "$disk" >/dev/null
before=$(sha256sum < "$disk")
if installer run --disk "$disk" --confirm-name vda --background --passphrase-file /tmp/partial.pass --user user --user-password-file /tmp/partial.user > /tmp/partial.out 2>&1; then exit 1; fi
grep -q 'back to disk selection: type wipe-and-restart:vda again' /tmp/partial.out
installer said | grep -q 'back to disk selection'
[ "$(sha256sum < "$disk")" = "$before" ]
installer step disk >/dev/null
[ "$(installer next)" = disk ]
installer disk --disk "$disk" --confirm-name wipe-and-restart:vda >/dev/null
[ "$(sha256sum < "$disk")" = "$before" ]
echo WIZARD_RECONFIRMED=ok
# A marker copied from the previous partition layout must not suppress the warning.
mkdir /tmp/partial-esp
mount /dev/vda1 /tmp/partial-esp
printf '11111111-1111-1111-1111-111111111111\n' > "/tmp/partial-esp/$ID-install-complete"
umount /tmp/partial-esp
check_plan partial STALE_MARKER
rm -f /tmp/partial.pass /tmp/partial.user /tmp/partial.out
GUEST
)")
for name in PLAN_BLANK PLAN_ESP_ONLY PLAN_ENCRYPTED_ROOT REFUSED WIZARD_CONFIRMED WIZARD_RECONFIRMED PLAN_STALE_MARKER; do
	printf '%s\n' "$out" | grep -qx "$name=ok" ||
		{ echo "FAIL - missing $name=ok"; exit 1; }
	echo "ok   - $name"
done
