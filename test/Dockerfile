# SPDX-License-Identifier: Apache-2.0
FROM alpine:3.25
# e2fsprogs: mkfs.ext4/blkid for mkdisk.sh (T04.10), building /data test images without host sudo.
# qemu-hw-display-virtio-gpu-pci (T10.13): Alpine's qemu-system-x86_64 ships device models as
# separate loadable hw modules; -device virtio-gpu-pci (desktopboot's guest KMS/DRM node) is
# not in the base package without this one.
RUN apk add --no-cache qemu-system-x86_64 qemu-hw-display-virtio-gpu-pci ovmf python3 e2fsprogs
