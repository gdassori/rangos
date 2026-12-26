#!/bin/sh
# T02.8 end-to-end: what `./build.sh all` leaves for each variant of the recipe. Uses the
# builds of test/variants.sh (a variant that is missing an output is built here). Checks,
# for every variant of VARIANTS:
#   - the UKI, the ISO and the SBOM are there: in out/ for the recipe's own variant, in
#     out/<variant>/ for another;
#   - the ISO, booted as a CD-ROM, reaches a shell in a system that says it is that variant
#     and runs that variant's kernel (test/variants.sh boots the UKIs of core-hw and desktop).
# It prints the size of each output. The size of the core-vm UKI against the 22 MB of the
# Done-check is printed and not judged: it is over since T01.3 (finding F47), and what the
# budget is to be is an open decision.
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

size=$(stat -c %s "$(dir core-vm)/$PRODUCT_ID.efi" 2>/dev/null || echo 0)
echo "not judged: core-vm UKI $size bytes, $((size - 22000000)) over 22 MB (22,000,000 bytes), $((size - 23068672)) over 22 MiB (F47)"

[ "$fail" -eq 0 ] && echo "PASS - variant-outputs" || echo "FAIL - variant-outputs"
exit $fail
