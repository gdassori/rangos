#!/bin/sh
# T02.7 host fixture. No device, key, mount, EFI variable or network access:
# execute only the two installer functions with recorded stand-ins.
set -eu
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
sed -n '/^install_boot_loader() {$/,/^}$/p; /^register_boot_loader() {$/,/^}$/p' overlay/usr/sbin/installer > "$tmp/functions"
. "$tmp/functions"
target=$tmp/root
PRODUCT_ID=fixture
NAME="Fixture OS"
PRETTY_NAME="Fixture OS 1.0"
BOOT_IMAGE=/boot/efi/Alpine/linux-lts.efi
disk=/dev/fixture
mkdir -p "$target/tmp" "$target/sys/firmware/efi/efivars"
die() { echo "$*"; exit 1; }
log() { echo "$*"; }
mountpoint() { [ "${mounted:-no}" = yes ]; }
own_mount() {
    printf 'mount: %s\n' "$*" >> "$tmp/calls"
    [ "${mount_fail:-no}" = no ]
}
in_target() {
    printf 'target: %s\n' "$*" >> "$tmp/calls"
    case "$1" in
        sbsign)
            [ "${sign_fail:-no}" = no ] || return 1
            [ "$2 $3 $4 $5 $6" = "--key /etc/fixture/secrets/db.key --cert /etc/fixture/secrets/db.crt --output" ] || return 1
            printf 'fixture signed loader\n' > "$target$7"
            ;;
        sbverify)
            [ "$2 $3" = "--cert /etc/fixture/secrets/db.crt" ] || return 1
            [ "${verify_fail:-no}" = no ] || return 1
            grep -qxF 'fixture signed loader' "$target$4"
            ;;
        efibootmgr) [ "${entry_fail:-no}" = no ] ;;
        *) return 1 ;;
    esac
}
ok() { echo "ok   - $*"; }
fail() { echo "FAIL - $*"; exit 1; }
: > "$tmp/calls"
if (sign_fail=yes; install_boot_loader) > "$tmp/out" 2>&1; then fail "signing refusal"; fi
grep -q 'cannot sign or verify' "$tmp/out"
[ ! -e "$target/boot/efi/EFI/BOOT/BOOTX64.EFI" ] && [ -z "$(ls -A "$target/tmp")" ] || fail "staging cleanup"
ok "failed signing leaves no loader or staging file"
if (verify_fail=yes; install_boot_loader) > "$tmp/out" 2>&1; then fail "verification refusal"; fi
[ ! -e "$target/boot/efi/EFI/systemd/systemd-bootx64.efi" ] && [ -z "$(ls -A "$target/tmp")" ] || fail "verification staging cleanup"
ok "failed verification never installs the unsigned loader"
install_boot_loader
esp=$target/boot/efi
cmp "$esp/EFI/BOOT/BOOTX64.EFI" "$esp/EFI/systemd/systemd-bootx64.efi"
grep -qx 'fixture signed loader' "$esp/EFI/BOOT/BOOTX64.EFI"
[ "$(find "$esp" -type f | wc -l)" -eq 5 ]
grep -qx 'editor no' "$esp/loader/loader.conf"
grep -qx 'default fixture.conf' "$esp/loader/loader.conf"
grep -qx 'efi /Alpine/linux-lts.efi' "$esp/loader/entries/fixture.conf"
grep -qx 'efi /Alpine/linux-lts.efi.bak' "$esp/loader/entries/fixture-previous.conf"
grep -qxF 'target: sbverify --cert /etc/fixture/secrets/db.crt /boot/efi/EFI/BOOT/BOOTX64.EFI' "$tmp/calls"
grep -qxF 'target: sbverify --cert /etc/fixture/secrets/db.crt /boot/efi/EFI/systemd/systemd-bootx64.efi' "$tmp/calls"
ok "both verified paths are identical; loader default, previous image and editor config preserved"
: > "$tmp/calls"
register_boot_loader
grep -qxF 'target: efibootmgr --create --disk /dev/fixture --part 1 --label Fixture OS --loader \EFI\systemd\systemd-bootx64.efi' "$tmp/calls"
[ "$(grep -c 'target: efibootmgr' "$tmp/calls")" -eq 1 ]
ok "one named entry, partition one, canonical loader; no deletion of other entries"
: > "$tmp/calls"
mount_fail=yes register_boot_loader > "$tmp/out"
grep -q 'UEFI variables unavailable' "$tmp/out"
! grep -q 'target: efibootmgr' "$tmp/calls"
ok "unavailable variable filesystem does not attempt entry creation"
entry_fail=yes mounted=yes register_boot_loader > "$tmp/out"
grep -q 'UEFI boot entry refused by firmware' "$tmp/out"
cmp "$esp/EFI/BOOT/BOOTX64.EFI" "$esp/EFI/systemd/systemd-bootx64.efi"
ok "firmware refusal leaves the signed fallback available"
