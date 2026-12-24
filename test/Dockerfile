FROM alpine:3.25
# e2fsprogs: mkfs.ext4/blkid for mkdisk.sh (T04.10), building /data test images without host sudo.
RUN apk add --no-cache qemu-system-x86_64 ovmf python3 e2fsprogs
