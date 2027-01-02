#!/bin/sh
# T01.3 end-to-end: the recipe's VARIANT switch (D01.5, D02.5). Uses the default build in
# out/ (`./build.sh all`, which CI runs first; built here if it is missing), builds every
# other variant of VARIANTS from scratch into out/<variant>/ - nothing else in out/ is
# touched - and checks on the built root filesystems and UKIs what the design says a
# variant is:
#   - `./build.sh check` and a build reject an unknown VARIANT (from the environment and
#     from the recipe) and a KEY_<variant> of an unknown variant: exit 2, naming it; every
#     build command checks the recipe it builds from, not only `check` does;
#   - every variant has its UKI, with VARIANT_ID=<variant> in os-release (root and UKI);
#   - kernel: linux-virt on core-vm, linux-lts on core-hw and desktop (D02.1);
#   - sysinit: mdev and hwdrivers on core-vm only, udev and udev-trigger on the two
#     hardware variants (D03.1, finding F16);
#   - desktop has every package of core-hw plus the session programs D01.5 names, which
#     core-hw and core-vm do not have;
#   - the UKI sizes grow core-vm < core-hw < desktop; sizes and build times are printed;
#   - `VARIANT=<variant> ./build.sh sbom` writes that variant's SBOM (T09.3) from its own
#     root filesystem and lock files into out/<variant>/: valid CycloneDX 1.5, the content
#     checks of test/sbom-check.py, the kernel marked is that variant's. Needs python3
#     (3.11 or newer), like test/sbom.sh, which checks the default variant's document.
# VARIANTS_BUILT=1 (env var, optional; the CI workflow sets it): the other variants were
# built from scratch already, by test/build-variants.sh, and are not built a second time.
# Nothing is taken on trust: `test/build-variants.sh --check` must confirm for each that its
# build is of this commit, succeeded, left everything outside out/<variant>/ alone, and that
# the outputs here are the bytes it wrote; else it is a failed check, and nothing is rebuilt.
# With /dev/kvm it also boots the two hardware variants once and prints what the guest
# says. That part is information, never the verdict: test/hw-boot.sh (T02.3) and
# test/variant-outputs.sh (T02.8) judge their boot.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT" || exit 1
unset VARIANT SOURCE_DATE_EPOCH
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
# A build command must refuse a recipe `check` refuses. A copy of build.sh next to a recipe
# with a mistyped KEY_<variant>, and a stand-in for docker that records being called: no
# command may get as far as the container.
fx=$tmp/direct
mkdir -p "$fx/bin"
cp build.sh "$fx/"
{ cat recipe.conf; echo 'PACKAGES_typo="tmux"'; } > "$fx/recipe.conf"
printf '#!/bin/sh\ntouch "%s/docker-called"\n' "$fx" > "$fx/bin/docker"
chmod +x "$fx/bin/docker"
for c in rootfs efi iso sbom all lock views cli os-verify; do
  reject "'build.sh $c' on a recipe with a mistyped KEY_<variant>" 'unknown key PACKAGES_typo' \
    env PATH="$fx/bin:$PATH" VARIANT=core-hw sh "$fx/build.sh" "$c"
done
expect "none of those commands reached the container" no test -e "$fx/docker-called"

echo "== the builds"
if [ ! -s "$(uki "$VARIANT")" ]; then
  echo "no $(uki "$VARIANT"): building the recipe's own variant first"
  ./build.sh efi || bad "./build.sh efi ($VARIANT)"
fi
before=$(sha256sum "$(uki "$VARIANT")" 2>/dev/null)
times=""
for v in $VARIANTS; do
  [ "$v" != "$VARIANT" ] || continue
  if [ -n "${VARIANTS_BUILT:-}" ]; then
    if msg=$(test/build-variants.sh --check "$v" 2>&1); then ok "VARIANT=$v ./build.sh all: $msg"; else bad "VARIANT=$v ./build.sh all: $msg"; fi
    times="$times $v=$(awk -v v="$v" '$1 == v && $2 == "seconds" { print $3 }' out/builds.txt 2>/dev/null)"
    continue
  fi
  # From scratch, and every output of the variant (T02.8): UKI, ISO and SBOM.
  rm -rf "out/$v"
  start=$(date +%s)
  if VARIANT="$v" ./build.sh all; then ok "VARIANT=$v ./build.sh all"; else bad "VARIANT=$v ./build.sh all"; fi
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
  for p in sway swaybg swaylock swayidle foot font-dejavu grim slurp wl-clipboard mako libnotify greetd pipewire bluez; do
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

echo "== the SBOM of the other variants"
own_bom=$(dir "$VARIANT")/$PRODUCT_ID.cdx.json
before=$(sha256sum "$own_bom" 2>/dev/null)
for v in $VARIANTS; do
  [ "$v" != "$VARIANT" ] || continue
  d=$(dir "$v"); bom=$d/$PRODUCT_ID.cdx.json; sfx=$(printf %s "$v" | tr - _)
  # This variant's lock file and packages, as the recipe gives them (KEY_<variant> lines).
  eval "lockf=\${LOCK_FILE_$sfx-\${LOCK_FILE:-recipe.lock}} added=\${PACKAGES_$sfx-} packf=\${NET_PACK_LOCK_$sfx-}"
  case $v in core-vm) flavor=virt ;; *) flavor=lts ;; esac
  rm -f "$bom"
  if VARIANT="$v" ./build.sh sbom && [ -s "$bom" ]; then
    ok "VARIANT=$v ./build.sh sbom wrote $bom"
  else
    bad "VARIANT=$v ./build.sh sbom did not write $bom"; continue
  fi
  expect "$v: $bom is valid CycloneDX 1.5" python3 test/cdx-validate.py test/schema/cyclonedx-1.5 "$bom"
  # The image's package list, read here from its apk database ("name-version" lines).
  awk '/^P:/ { n = substr($0, 3) } /^V:/ { print n "-" substr($0, 3) }' "$d/rootfs/lib/apk/db/installed" \
    | LC_ALL=C sort > "$tmp/$v.apk-info"
  set -- --bom "$bom" --apk-info "$tmp/$v.apk-info" --lock "$lockf" --own-lock "$d/local.lock" \
    --product-id "$PRODUCT_ID" --product-name "$PRODUCT_NAME" --product-version "$PRODUCT_VERSION" \
    --kernel-package "linux-$flavor" --kernel-release "$(cat "$d/kernel/version")" \
    --cargo-lock cli/Cargo.lock --cargo-lock views/Cargo.lock --expect-package "$PRODUCT_ID-initramfs-stub"
  [ -z "$packf" ] || set -- "$@" --pack-lock "$packf"
  for p in $PACKAGES $added; do set -- "$@" --expect-package "$p"; done
  if python3 test/sbom-check.py "$@" > "$tmp/$v.sbom-check" 2>&1; then
    ok "$v: content of the SBOM ($(grep -c '^ok' "$tmp/$v.sbom-check") checks against $lockf, $d/local.lock, linux-$flavor)"
  else
    bad "$v: content of the SBOM"; grep -v '^ok' "$tmp/$v.sbom-check"
  fi
  # The generator keeps the inputs it is given: the same ones by hand, the same bytes.
  if LOCK_FILE=$lockf LOCAL_LOCK=$d/local.lock KERNEL_FLAVOR=$flavor \
    NET_PACK_LOCK=$packf NET_PACK_DB=${packf:+$d/net-pack.installed} scripts/sbom "$d/rootfs" "$tmp/$v.cdx.json" > /dev/null \
    && cmp -s "$tmp/$v.cdx.json" "$bom"; then
    ok "$v: scripts/sbom given the same inputs writes the same bytes"
  else
    bad "$v: scripts/sbom given the same inputs does not write the same bytes"
  fi
done
expect "the SBOM of the recipe's own variant ($own_bom) is as it was" test "$before" = "$(sha256sum "$own_bom" 2>/dev/null)"

echo "== sizes"
prev=0
for v in core-vm core-hw desktop; do
  size=$(stat -c %s "$(uki "$v")" 2>/dev/null || echo 0)
  echo "$v: $(uki "$v") $size bytes ($(awk -v b="$size" 'BEGIN { printf "%.1f", b / 1048576 }') MiB), kernel $(cat "$(dir "$v")/kernel/version" 2>/dev/null), $(pkgs "$v" | wc -l) packages"
  if [ "$size" -gt "$prev" ]; then ok "$v is larger than the variant before it"; else bad "$v ($size bytes) is not larger than the variant before it ($prev bytes)"; fi
  prev=$size
done
echo "build time in seconds:$times${VARIANTS_BUILT:+ (all variants built at the same time)}"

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
