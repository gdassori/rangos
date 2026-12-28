#!/bin/sh
# T02.7 host fixture. No device, key, mount, EFI variable or network access:
# execute only the installer functions with recorded stand-ins.
set -eu
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
sed -n '/^install_boot_loader() {$/,/^}$/p; /^esp_partuuid() {$/,/^}$/p; /^boot_entries_for_esp() {$/,/^}$/p; /^register_boot_loader() {$/,/^}$/p' overlay/usr/sbin/installer > "$tmp/functions"
. "$tmp/functions"
# The extracted installer functions read these globals.
# shellcheck disable=SC2034
{
	target=$tmp/root
	PRODUCT_ID=fixture
	NAME="Fixture OS"
	PRETTY_NAME="Fixture OS 1.0"
	BOOT_IMAGE=/boot/efi/Alpine/linux-lts.efi
	disk=/dev/fixture
	old_esp_partuuid=
}
old_guid=04030201-0605-0807-090a-0b0c0d0e0f10
new_guid=55555555-5555-4444-aaaa-bbbbbbbbbbbb
other_guid=11111111-2222-3333-4444-555555555555
esp_type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B
cat > "$tmp/entries" <<ENTRIES
BootCurrent: 0001
BootOrder: 0001,0007,0008,0009
Boot0001* Fixture OS HD(1,GPT,$other_guid,0x800,0x100000)/\EFI\systemd\systemd-bootx64.efi
Boot0007* Fixture OS HD(1,GPT,$old_guid,0x800,0x100000)/\EFI\systemd\systemd-bootx64.efi
Boot0008  Fixture OS HD(1,GPT,04030201-0605-0807-090A-0B0C0D0E0F10,0x800,0x100000)/File(\EFI\SYSTEMD\SYSTEMD-BOOTX64.EFI)
Boot0009* Foreign OS HD(1,GPT,$old_guid,0x800,0x100000)/File(\EFI\systemd\systemd-bootx64.efi)
Boot0010* Fixture OS Backup HD(1,GPT,$old_guid,0x800,0x100000)/\EFI\systemd\systemd-bootx64.efi
Boot0011* Fixture OS HD(1,GPT,$old_guid,0x800,0x100000)/\EFI\other\loader.efi
Boot0012* Fixture OS HD(1,GPT,$old_guid,0x800,0x100000)/\EFI\systemd\systemd-bootx64.efi.bak
Boot0013* Fixture OS HD(2,GPT,$old_guid,0x800,0x100000)/\EFI\systemd\systemd-bootx64.efi
ENTRIES
# Read-only GPT stand-in. Never invoke the system's sgdisk.
sgdisk() {
	[ "$*" = "-i 1 /dev/fixture" ] || return 1
	[ "${gpt_fail:-no}" = no ] || return 1
	printf 'Partition GUID code: %s (fixture)\nPartition unique GUID: %s\n' "${gpt_type:-$esp_type}" "${gpt_guid:-$new_guid}"
}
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
		efibootmgr)
			case "$2" in
			    -v) [ "${list_fail:-no}" = no ] && cat "$tmp/entries" ;;
			    --bootnum) [ "${delete_fail:-no}" = no ] ;;
			    --create) [ "${entry_fail:-no}" = no ] ;;
			    *) return 1 ;;
			esac ;;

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


# GPT identity from the chosen disk, not a filesystem UUID. Missing/wrong or
# unreadable GPT metadata must not select an entry for removal.
[ "$(esp_partuuid "$disk")" = "$new_guid" ] || fail "valid ESP GUID"
[ "$(gpt_type=0FC63DAF-8483-4772-8E79-3D69D8477DE4 esp_partuuid "$disk")" = "" ] || fail "non-ESP"
[ "$(gpt_guid=not-a-guid esp_partuuid "$disk")" = "" ] || fail "malformed GUID"
[ "$(gpt_guid=00000000-0000-0000-0000-000000000000 esp_partuuid "$disk")" = "" ] || fail "zero GUID"
[ "$(gpt_fail=yes esp_partuuid "$disk")" = "" ] || fail "GPT read error"
ok "read only a valid ESP GUID; non-ESP, malformed, zero and unreadable tables are ignored"
[ "$(boot_entries_for_esp "$old_guid" "$NAME" < "$tmp/entries")" = "$(printf '0007\n0008')" ] || fail "exact GUID/label/loader matching"
ok "bare and File(...) formats match exactly; another disk, label, partition or loader do not"
: > "$tmp/calls"
old_esp_partuuid=$old_guid register_boot_loader > "$tmp/out"
[ "$(grep -F 'target: efibootmgr --bootnum' "$tmp/calls")" = "$(printf 'target: efibootmgr --bootnum 0007 --delete-bootnum\ntarget: efibootmgr --bootnum 0008 --delete-bootnum')" ] || fail "only obsolete entries removed"
[ "$(tail -n1 "$tmp/calls")" = 'target: efibootmgr --create --disk /dev/fixture --part 1 --label Fixture OS --loader \EFI\systemd\systemd-bootx64.efi' ] || fail "create after cleanup"
ok "reinstall removes only obsolete matching entries, then registers the new one"
for condition in same-guid unreadable-gpt unreadable-entries; do
	: > "$tmp/calls"
	case $condition in
		same-guid) old_esp_partuuid=$new_guid register_boot_loader > "$tmp/out" ;;
		unreadable-gpt) old_esp_partuuid=$old_guid gpt_fail=yes register_boot_loader > "$tmp/out" ;;
		unreadable-entries) old_esp_partuuid=$old_guid list_fail=yes register_boot_loader > "$tmp/out" ;;
	esac
	if grep -q '^target: efibootmgr --bootnum' "$tmp/calls"; then fail "$condition deleted an entry"; fi
	grep -q '^target: efibootmgr --create ' "$tmp/calls" || fail "$condition did not register"
done
ok "same GUID and unreadable GPT/list fail closed for deletion"
: > "$tmp/calls"
old_esp_partuuid=$old_guid delete_fail=yes register_boot_loader > "$tmp/out"
grep -q 'firmware refused removal' "$tmp/out"
grep -q '^target: efibootmgr --create ' "$tmp/calls"
cmp "$esp/EFI/BOOT/BOOTX64.EFI" "$esp/EFI/systemd/systemd-bootx64.efi"
ok "firmware removal refusal is reported; new entry and signed fallback remain available"
