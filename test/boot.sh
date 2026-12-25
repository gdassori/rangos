#!/bin/sh
# SPDX-License-Identifier: Apache-2.0
# Usage: test/boot.sh <image.efi|image.iso>
# Boots the image in QEMU (q35, KVM, OVMF, serial log in out/test/serial.log).
# Exit 0 if OS-READY shows on serial within 60 s, else non-zero + last 30 serial lines.
# .efi: copied to EFI/BOOT/BOOTX64.EFI on a vvfat ESP built by QEMU from a directory
# (no mtools/loop mounts, no root needed). .iso: attached as CD-ROM; with ISO_AS_DISK=1 as a raw USB disk.
set -u
[ $# -eq 1 ] || { echo "usage: $0 <image.efi|image.iso>" >&2; exit 2; }
. "$(dirname "$0")/common.sh"
qemu_py "$1" boot
