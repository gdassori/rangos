#!/bin/sh
# F89: the licences next to the firmware of the live medium, in the root filesystem and in the
# network pack of every variant that has one. Needs the images (./build.sh all). Compiles
# test/firmware_licences.rs, which has every check, and runs its unit tests first.
set -eu
cd "$(dirname "$0")/.."
mkdir -p out/test
rustc --edition 2021 --test test/firmware_licences.rs -o out/test/firmware_licences_tests
out/test/firmware_licences_tests
rustc --edition 2021 test/firmware_licences.rs -o out/test/firmware_licences
. ./recipe.conf
fail=0
for v in $VARIANTS; do
  eval "pack=\${NET_PACK_LOCK_$(echo "$v" | tr - _):-}"
  [ -n "$pack" ] || continue
  d=out/$v; [ "$v" != "$VARIANT" ] || d=out
  for l in "$d/rootfs/usr/share/licenses/linux-firmware" "$d/net-pack/licences"; do
    out/test/firmware_licences recipe/firmware-licences "$l" || fail=1
  done
done
exit "$fail"
