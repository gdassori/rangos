#!/bin/sh
# T09.4: Setup Mode enrollment, signed UKI boot and actual firmware refusal
# in one disposable OVMF machine. Nothing touches host EFI variables or keys.
set -eu
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
if [ "${SECURE_BOOT_TEST:-}" != container ]; then
    image="$ROOT/out/core-hw/$PRODUCT_ID.efi"
    [ "$VARIANT" != core-hw ] || image="$ROOT/out/$PRODUCT_ID.efi"
    if [ ! -s "$image" ]; then
        (cd "$ROOT" && VARIANT=core-hw ./build.sh all)
    fi
    [ -s "$image" ] || { echo "FAIL - no core-hw UKI: $image"; exit 1; }
    # Bind read-only test code, the installer source and unsigned UKI only. No host ESP, keys,
    # credentials, Docker socket or /dev other than KVM enter the container.
    exec docker run --rm --device /dev/kvm -e SECURE_BOOT_TEST=container \
        -v "$ROOT/test:/tests:ro" -v "$ROOT/recipe.conf:/recipe.conf:ro" \
        -v "$ROOT/overlay/usr/sbin/installer:/installer-source:ro" \
        -v "$image:/unsigned.efi:ro" \
        "alpine:${ALPINE_BRANCH#v}" sh /tests/secure-boot.sh
fi

[ "$TESTDIR" = /tests ] && [ -s /unsigned.efi ] && [ -s /installer-source ] || {
    echo "FAIL - fixture container inputs missing"; exit 1;
}
# All the packages here belong to the test builder, never to the product image.
i=0
until apk add --no-cache qemu-system-x86_64 ovmf python3 systemd-boot \
    openssl efitools sbsigntool gnu-efi-dev gcc binutils musl-dev \
    dosfstools mtools sgdisk uuidgen >/dev/null; do
    i=$((i + 1)); [ "$i" -lt 3 ] || exit 1; sleep 2
done
# All private material and the mutable flash belong only to this container.
umask 077
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
for role in PK KEK release machine; do
    openssl req -new -x509 -newkey rsa:3072 -nodes -sha256 -days 1 \
        -subj "/CN=T09.4 disposable $role/" -keyout "$role.key" \
        -out "$role.crt" >/dev/null 2>&1
    cert-to-efi-sig-list -g "$(uuidgen)" "$role.crt" "$role.esl"
done
# PK self-signs; PK authorizes KEK; KEK authorizes the release and local db certs.
cat release.esl machine.esl > db.esl
sign-efi-sig-list -k PK.key -c PK.crt PK PK.esl PK.auth >/dev/null
sign-efi-sig-list -k PK.key -c PK.crt KEK KEK.esl KEK.auth >/dev/null
sign-efi-sig-list -k KEK.key -c KEK.crt db db.esl db.auth >/dev/null
# Exercise the exact installer signing/config block with disposable machine keys
# inside this test container. It never uses the real installer's disk/NVRAM path.
# /boot/efi and /etc/<id>/secrets here are solely container-local.
sed -n '/^install_boot_loader() {$/,/^}$/p' /installer-source > "$work/loader-function"
. "$work/loader-function"
# The extracted installer function reads these variables.
# shellcheck disable=SC2034
{
    target=""
    BOOT_IMAGE=/boot/efi/EFI/test/signed.efi
    PRETTY_NAME="T02.7 machine-signed loader, release UKI"
}
log() { echo "$*"; }
die() { echo "FAIL - $*"; exit 1; }
in_target() { "$@"; }
mkdir -p "/etc/$PRODUCT_ID/secrets"
cp machine.key "/etc/$PRODUCT_ID/secrets/db.key"
cp machine.crt "/etc/$PRODUCT_ID/secrets/db.crt"
install_boot_loader
cmp /boot/efi/EFI/BOOT/BOOTX64.EFI /boot/efi/EFI/systemd/systemd-bootx64.efi
sbverify --cert machine.crt /boot/efi/EFI/BOOT/BOOTX64.EFI
sbverify --cert machine.crt /boot/efi/EFI/systemd/systemd-bootx64.efi
sbsign --key release.key --cert release.crt --output signed.efi /unsigned.efi
sbverify --cert release.crt signed.efi
if sbverify --cert release.crt /unsigned.efi > unsigned.verify 2>&1; then
    echo "FAIL - the original UKI already verifies with the new disposable release key"; exit 1
fi
# Require the negative control to be the original unsigned PE, not corruption
# or a differently signed image. sbverify lists no signature table for it.
if sbverify --list /unsigned.efi > unsigned.list 2>&1; then :; fi
grep -qi 'no signature table present' unsigned.list || {
    echo 'FAIL - input is not the expected unsigned UKI'; exit 1;
}
echo 'ok   - signed loader and release UKI verify; the original UKI has no signature table'

# The signed EFI probe uses GNU-EFI's normal application ABI.
crt=$(find /usr/lib -name crt0-efi-x86_64.o -print -quit)
lds=$(find /usr/lib -name elf_x86_64_efi.lds -print -quit)
lib=$(find /usr/lib -name libgnuefi.a -print -quit)
[ -f "$crt" ] && [ -f "$lds" ] && [ -f "$lib" ] || {
    echo 'FAIL - GNU-EFI development files missing'; exit 1;
}
gcc -I/usr/include/efi -I/usr/include/efi/x86_64 -ffreestanding -fpic \
    -fshort-wchar -fno-stack-protector -mno-red-zone -DEFI_FUNCTION_WRAPPER \
    -Wall -Wextra -Werror -c /tests/fixtures/secure-boot/probe.c -o probe.o
ld -nostdlib -znocombreloc -T "$lds" -shared -Bsymbolic "$crt" probe.o \
    -L "$(dirname "$lib")" -lefi -lgnuefi -o probe.so
# Keep the wide-string paths and variable name in .rodata as well.
objcopy -j .text -j .sdata -j .data -j .rodata -j .dynamic -j .dynsym -j .rel \
    -j .rela -j .reloc --target=efi-app-x86_64 probe.so probe.efi
sbsign --key release.key --cert release.crt --output probe-signed.efi probe.efi
sbverify --cert release.crt probe-signed.efi

# Each boot has the same disk/partition identity, but the contents are explicit.
# No loop device, mount, privileged container or writable host storage is needed.
disk_guid=$(uuidgen)
part_guid=$(uuidgen)
make_disk() {
    rm -f disk.img fat.img
    truncate -s 260M disk.img
    sgdisk -U "$disk_guid" -n 1:2048:+256M -t 1:ef00 -u "1:$part_guid" disk.img >/dev/null
    mkfs.vfat -F 32 -C fat.img 262144 >/dev/null
    mcopy -i fat.img -s esp/* ::/
    dd if=fat.img of=disk.img bs=1M seek=1 conv=notrunc status=none
    rm -f fat.img
}
# The setup control boots the unsigned UKI before any keys are enrolled.
mkdir -p esp/EFI/BOOT
cp /unsigned.efi esp/EFI/BOOT/BOOTX64.EFI
make_disk
mv disk.img setup.img

# The named key set is kept as specified. systemd-boot automatically enrolls
# only the special "auto" set with force, so give it the very same auth bytes.
cp -R /boot/efi/. esp/
mkdir -p "esp/loader/keys/$PRODUCT_ID" esp/loader/keys/auto esp/loader/entries esp/EFI/test
for name in PK KEK db; do
    cp "$name.auth" "esp/loader/keys/$PRODUCT_ID/$name.auth"
    cp "$name.auth" "esp/loader/keys/auto/$name.auth"
done
cp signed.efi esp/EFI/test/signed.efi
# Enrolment belongs to T09.4, not the installer loader block under test.
printf 'secure-boot-enroll force\n' >> esp/loader/loader.conf
make_disk
mv disk.img enroll.img

# After enrollment, directly boot the signed probe, containing the genuine
# unsigned input and the signed counterpart on the same filesystem.
rm -rf esp/loader
cp probe-signed.efi esp/EFI/BOOT/BOOTX64.EFI
cp /unsigned.efi esp/EFI/test/unsigned.efi
make_disk
mv disk.img negative.img

python3 /tests/secure-boot.py "$work"
