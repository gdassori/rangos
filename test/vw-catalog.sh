#!/bin/sh
# T07.4 end-to-end: the CLI catalogue (D07.5), `vw catalog build|find|show|sandbox`.
#   test/vw-catalog.sh    needs the image of `./build.sh all` (out/<PRODUCT_ID>.efi, out/rootfs)
# Two halves. Here, without a VM: what the catalogue costs each built variant in bytes, and
# the token ceiling of the seed, by its offline bound (tools/catalog-tokens.py --bytes) and,
# where the Python package tiktoken and its encoding are at hand, by the real count. Then
# test/vw-catalog-guest.sh in the booted image, as root: the four clauses of the Done-check
# (coverage of the PATH, the token bound, the second build against the first, `find wifi
# list`), the sandbox `--help` is run in, and the seed against the booted files.
# The format, the ranking and the builder on a fixture root are unit-tested in views/
# (view-core/src/catalog.rs, vw/tests/catalog.rs).
set -u
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }

# --- the seed of every variant that is built here ---------------------------------------------
# The recipe's own variant is in out/, the others in out/<variant>/ (test/variants.sh
# builds them in CI before this test).
for v in $VARIANTS; do
  if [ "$v" = "$VARIANT" ]; then dir=$ROOT/out; else dir=$ROOT/out/$v; fi
  cat_dir=$dir/rootfs/usr/share/$PRODUCT_ID/catalog
  if [ ! -d "$dir/rootfs" ]; then
    echo "$v: not built here ($dir/rootfs), nothing measured"
    continue
  fi
  if [ ! -s "$cat_dir/built.cat" ]; then
    bad "$v: the image has no catalogue seed ($cat_dir/built.cat)"
    continue
  fi
  # Bytes on the medium: the files as they are, and what they add to the compressed archive
  # (the same compressor on the catalogue alone: an upper bound of its share of the initrd).
  raw=$(cat "$cat_dir"/built.cat "$cat_dir"/built.stamps "$cat_dir"/ATTRIBUTION "$cat_dir"/reviewed/*.cat | wc -c)
  packed=$(tar -C "$cat_dir/.." -cf - catalog 2>/dev/null | xz -9e --check=crc32 2>/dev/null | wc -c)
  initrd=$(stat -c %s "$dir/initrd.img" 2>/dev/null || echo 0)
  echo "$v: catalogue $raw bytes in the rootfs (built.cat $(stat -c %s "$cat_dir/built.cat"), built.stamps $(stat -c %s "$cat_dir/built.stamps"), ATTRIBUTION $(stat -c %s "$cat_dir/ATTRIBUTION"), reviewed $(cat "$cat_dir"/reviewed/*.cat | wc -c)); $packed bytes xz-compressed; initrd.img $initrd bytes"
  if out=$(python3 "$ROOT/tools/catalog-tokens.py" --bytes "$cat_dir/built.cat" 2>&1); then
    ok "$v, token bound of the seed: $out"
  else
    bad "$v, token bound of the seed: $out"
  fi
  # The real count needs tiktoken and its encoding file, which this test never downloads.
  out=$(python3 "$ROOT/tools/catalog-tokens.py" "$cat_dir/built.cat" 2>&1); rc=$?
  case $rc in
    0) ok "$v, tiktoken count of the seed: $out" ;;
    3) echo "$v, tiktoken count of the seed: not verified here ($out)" ;;
    *) bad "$v, tiktoken count of the seed: $out" ;;
  esac
done

# --- the booted image -----------------------------------------------------------------------
# The guest script travels as the command itself (qemu.py feeds it base64-encoded).
guest=$(cat "$TESTDIR/vw-catalog-guest.sh")
rc=0
CMD_TIMEOUT=${CMD_TIMEOUT:-600} "$TESTDIR/run.sh" "set -- $DEFAULT_USER
$guest" || rc=$?
if [ "$rc" != 0 ]; then
  echo "FAIL - the guest half ran to its end with every check passing (exit status $rc)"
  fail=1
fi
exit $fail
