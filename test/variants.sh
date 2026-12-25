#!/bin/sh
# T01.3 end-to-end: the recipe's VARIANT switch (D01.5, D02.5). Uses the default build in
# out/ (`./build.sh all`, which CI runs first; built here if it is missing), builds every
# other variant of VARIANTS from scratch into out/<variant>/ - nothing else in out/ is
# touched - and checks on the built root filesystems and UKIs what the design says a
# variant is:
#   - `./build.sh check` and a build reject an unknown VARIANT (from the environment and
#     from the recipe) and a KEY_<variant> of an unknown variant: exit 2, naming it;
#   - every variant has its UKI, with VARIANT_ID=<variant> in os-release (root and UKI);
#   - kernel: linux-virt on core-vm, linux-lts on core-hw and desktop (D02.1);
#   - sysinit: mdev and hwdrivers on core-vm only, udev and udev-trigger on the two
#     hardware variants (D03.1, finding F16);
#   - desktop has every package of core-hw plus the session programs D01.5 names, which
#     core-hw and core-vm do not have;
#   - the UKI sizes grow core-vm < core-hw < desktop; sizes and build times are printed.
# With /dev/kvm it also boots the two hardware variants once and prints what the guest
# says. That part is information, never the verdict: their boot is T02.3's Done-check.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT" || exit 1
unset VARIANT
. ./recipe.conf
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

fail=0
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*"; fail=1; }
# expect <description> <command...>: the command must succeed.
expect() {
  desc=$1; shift
  if "$@" >/dev/null 2>&1; then ok "$desc"; else bad "$desc"; fi
}
# reject <description> <text the message must contain> <command...>: exit 2 with that text.
reject() {
  desc=$1 want=$2; shift 2
  msg=$("$@" 2>&1); rc=$?
  if [ "$rc" -eq 2 ] && printf %s "$msg" | grep -qF -- "$want"; then
    ok "$desc: exit 2, '$msg'"
  else
    bad "$desc: exit $rc, wanted 2 with '$want': $msg"
  fi
}
# dir <variant>: where build.sh puts that variant.
dir() { if [ "$1" = "$VARIANT" ]; then echo out; else echo "out/$1"; fi; }
uki() { echo "$(dir "$1")/$PRODUCT_ID.efi"; }
pkgs() { sed -n 's/^P://p' "$(dir "$1")/rootfs/lib/apk/db/installed" | sort; }
has_pkg() { pkgs "$1" | grep -qx -- "$2"; }
sysinit() { [ -L "$(dir "$1")/rootfs/etc/runlevels/sysinit/$2" ]; }
no() { ! "$@"; }

echo "== the check"
# Everything below trusts VARIANTS (it names directories under out/): stop if the recipe is bad.
./build.sh check || { echo "FAIL - ./build.sh check"; exit 1; }
ok "the recipe's own variant ($VARIANT) passes ./build.sh check"
for v in $VARIANTS; do
  expect "VARIANT=$v passes ./build.sh check" env VARIANT="$v" ./build.sh check
done
reject "unknown VARIANT in the environment" 'unknown VARIANT "nosuch"' env VARIANT=nosuch ./build.sh check
sed 's/^VARIANT=.*/VARIANT=nosuch/' recipe.conf > "$tmp/variant.conf"
reject "unknown VARIANT in the recipe" 'unknown VARIANT "nosuch"' env RECIPE_CONF="$tmp/variant.conf" ./build.sh check
{ cat recipe.conf; echo 'PACKAGES_nosuch="tmux"'; } > "$tmp/key.conf"
reject "KEY_<variant> of an unknown variant" 'unknown key PACKAGES_nosuch' env RECIPE_CONF="$tmp/key.conf" ./build.sh check
reject "a build with an unknown VARIANT" 'unknown VARIANT "nosuch"' env VARIANT=nosuch ./build.sh efi
expect "that refused build left no out/nosuch" no test -e out/nosuch

echo "== the builds"
if [ ! -s "$(uki "$VARIANT")" ]; then
  echo "no $(uki "$VARIANT"): building the recipe's own variant first"
  ./build.sh efi || bad "./build.sh efi ($VARIANT)"
fi
before=$(sha256sum "$(uki "$VARIANT")" 2>/dev/null)
times=""
for v in $VARIANTS; do
  [ "$v" != "$VARIANT" ] || continue
  # From scratch: `efi` alone would reuse a root filesystem left by an earlier run.
  rm -rf "out/$v"
  start=$(date +%s)
  if VARIANT="$v" ./build.sh efi; then ok "VARIANT=$v ./build.sh efi"; else bad "VARIANT=$v ./build.sh efi"; fi
  times="$times $v=$(($(date +%s) - start))"
done
expect "building the other variants left $(uki "$VARIANT") as it was" test "$before" = "$(sha256sum "$(uki "$VARIANT")" 2>/dev/null)"

echo "== what each variant is"
for v in $VARIANTS; do
  d=$(dir "$v")
  expect "$v: $(uki "$v") exists" test -s "$(uki "$v")"
  expect "$v: VARIANT_ID=$v in the root's os-release" grep -qx "VARIANT_ID=$v" "$d/rootfs/etc/os-release"
  expect "$v: VARIANT_ID=$v in the UKI's os-release" grep -aqx "VARIANT_ID=$v" "$(uki "$v")"
  case $v in core-vm) flavor=virt ;; *) flavor=lts ;; esac
  kver=$(cat "$d/kernel/version" 2>/dev/null)
  case $kver in
    *-"$flavor") ok "$v: kernel $kver is linux-$flavor" ;;
    *) bad "$v: kernel '$kver' is not linux-$flavor" ;;
  esac
  if [ "$v" = core-vm ]; then
    expect "$v: mdev and hwdrivers in sysinit" eval 'sysinit "$v" mdev && sysinit "$v" hwdrivers'
    expect "$v: no udev in sysinit, no eudev package" eval 'no sysinit "$v" udev && no has_pkg "$v" eudev'
  else
    expect "$v: udev and udev-trigger in sysinit" eval 'sysinit "$v" udev && sysinit "$v" udev-trigger'
    expect "$v: neither mdev nor hwdrivers in sysinit (F16)" eval 'no sysinit "$v" mdev && no sysinit "$v" hwdrivers'
  fi
  for p in sway foot grim slurp greetd pipewire bluez; do
    if [ "$v" = desktop ]; then expect "$v: has $p" has_pkg "$v" "$p"; else expect "$v: has no $p" no has_pkg "$v" "$p"; fi
  done
done
pkgs core-hw > "$tmp/core-hw.pkgs"; pkgs desktop > "$tmp/desktop.pkgs"
missing=$(comm -23 "$tmp/core-hw.pkgs" "$tmp/desktop.pkgs" | tr '\n' ' ')
if [ -s "$tmp/core-hw.pkgs" ] && [ -z "$missing" ]; then
  ok "desktop has every package of core-hw"
else
  bad "desktop lacks packages of core-hw: $missing"
fi

echo "== sizes"
prev=0
for v in core-vm core-hw desktop; do
  size=$(stat -c %s "$(uki "$v")" 2>/dev/null || echo 0)
  echo "$v: $(uki "$v") $size bytes ($(awk -v b="$size" 'BEGIN { printf "%.1f", b / 1048576 }') MiB), kernel $(cat "$(dir "$v")/kernel/version" 2>/dev/null), $(pkgs "$v" | wc -l) packages"
  if [ "$size" -gt "$prev" ]; then ok "$v is larger than the variant before it"; else bad "$v ($size bytes) is not larger than the variant before it ($prev bytes)"; fi
  prev=$size
done
echo "build time in seconds:$times"

echo "== boot of the hardware variants (information only: T02.3 owns that check)"
if [ -e /dev/kvm ]; then
  for v in core-hw desktop; do
    if IMAGE="$(uki "$v")" test/run.sh 'grep VARIANT_ID /etc/os-release; uname -r; rc-status sysinit' </dev/null; then
      echo "boot of $v: reached OS-READY and a shell, output above"
    else
      echo "boot of $v: NOT reached (no verdict here; see the serial lines above)"
    fi
  done
else
  echo "no /dev/kvm here: the variants were built and inspected, not booted"
fi

[ "$fail" -eq 0 ] && echo "PASS - variants" || echo "FAIL - variants"
exit $fail
