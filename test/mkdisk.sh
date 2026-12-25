#!/bin/sh
# SPDX-License-Identifier: Apache-2.0
# Usage: test/mkdisk.sh <out.img> [size_mb] [label]
# Builds a raw ext4 image labelled "<PRODUCT_ID>-data" (default) for use as EXTRA_DISK, so
# os-data (T04.10) finds and mounts it. Runs mkfs.ext4 inside the qemu test container (no
# sudo, no loop devices: mkfs.ext4 writes straight to the regular file).
set -eu
[ $# -ge 1 ] || { echo "usage: $0 <out.img> [size_mb] [label]" >&2; exit 2; }
out=$1; size=${2:-64}
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
label=${3:-$PRODUCT_ID-data}
QEMU_IMAGE=$PRODUCT_ID-qemu:$(sha256sum "$ROOT/test/Dockerfile" | cut -c1-12) # same tag as test/common.sh

docker image inspect "$QEMU_IMAGE" >/dev/null 2>&1 || docker build -q -t "$QEMU_IMAGE" "$TESTDIR" >/dev/null

dir=$(cd "$(dirname "$out")" && pwd)
base=$(basename "$out")
docker run --rm -v "$dir":/out "$QEMU_IMAGE" sh -c "
	dd if=/dev/zero of=/out/$base bs=1M count=$size status=none &&
	mkfs.ext4 -q -L '$label' /out/$base
"
echo "built $out (label=$label, ${size}MiB)"
