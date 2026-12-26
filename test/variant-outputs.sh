#!/bin/sh
# T02.8 end-to-end: what `./build.sh all` leaves for each variant of the recipe. Uses the
# builds of test/variants.sh (a variant that is missing an output is built here). Checks,
# for every variant of VARIANTS:
#   - the UKI, the ISO and the SBOM are there: in out/ for the recipe's own variant, in
#     out/<variant>/ for another;
#   - the ISO, booted as a CD-ROM, reaches a shell in a system that says it is that variant
#     and runs that variant's kernel (test/variants.sh boots the UKIs of core-hw and desktop).
# It prints the size of each output, and fails if the core-vm UKI is larger than the bound
# of the base image, 25 MB (25,000,000 bytes, ruling 1.43). The other variants have no bound.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT" || exit 1
unset VARIANT SOURCE_DATE_EPOCH IMAGE EXTRA_DISK DIRECT NET LIVE_FIRST DISK_BUS ISO_AS_DISK
. ./recipe.conf

fail=0
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*"; fail=1; }
dir() { if [ "$1" = "$VARIANT" ]; then echo out; else echo "out/$1"; fi; }

for v in $VARIANTS; do
  d=$(dir "$v")
  have=1
  for f in efi iso cdx.json; do [ -s "$d/$PRODUCT_ID.$f" ] || have=0; done
  if [ "$have" -eq 0 ]; then
    echo "$v: an output is missing: building it"
    VARIANT=$v ./build.sh all || bad "VARIANT=$v ./build.sh all"
  fi
  for f in efi iso cdx.json; do
    if [ -s "$d/$PRODUCT_ID.$f" ]; then
      ok "$v: $d/$PRODUCT_ID.$f, $(stat -c %s "$d/$PRODUCT_ID.$f") bytes"
    else
      bad "$v: no $d/$PRODUCT_ID.$f"
    fi
  done
  out=$(IMAGE=$d/$PRODUCT_ID.iso test/run.sh 'grep ^VARIANT_ID= /etc/os-release; uname -r' </dev/null)
  if [ "$out" = "VARIANT_ID=$v
$(cat "$d/kernel/version")" ]; then
    ok "$v: the ISO boots a system that says: $(echo $out)"
  else
    bad "$v: the ISO does not boot into $v: '$out'"
  fi
done

MAX_CORE_VM=25000000
size=$(stat -c %s "$(dir core-vm)/$PRODUCT_ID.efi" 2>/dev/null || echo 0)
if [ "$size" -gt 0 ] && [ "$size" -le "$MAX_CORE_VM" ]; then
  ok "core-vm: the UKI is $size bytes, $((MAX_CORE_VM - size)) under the bound of $MAX_CORE_VM (ruling 1.43)"
else
  bad "core-vm: the UKI is $size bytes, the bound is $MAX_CORE_VM (ruling 1.43)"
fi

[ "$fail" -eq 0 ] && echo "PASS - variant-outputs" || echo "FAIL - variant-outputs"
exit $fail
