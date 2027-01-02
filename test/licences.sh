#!/bin/sh
# F183: the licence texts of the crates in every image, sources.txt next to it, and a licence field
# in every package. Needs the images (./build.sh all), and cargo, which fetches the crates it has not
# got. Runs the unit tests of scripts/licences.rs, which the build writes both files with, then
# compiles test/licences.rs, which has every check.
set -eu
cd "$(dirname "$0")/.."
mkdir -p out/test
for p in scripts/licences.rs test/licences.rs; do
  rustc --edition 2021 --test "$p" -o out/test/licences_tests
  out/test/licences_tests
done
rustc --edition 2021 test/licences.rs -o out/test/licences
. ./recipe.conf
fail=0
for v in $VARIANTS; do
  d=out/$v; [ "$v" != "$VARIANT" ] || d=out
  out/test/licences . "$d" "$PRODUCT_ID" "$v" || fail=1
done
exit "$fail"
