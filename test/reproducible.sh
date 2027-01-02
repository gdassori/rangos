#!/bin/sh
# T02.2 end-to-end: the build is reproducible and installs what the lock files say (D02.6,
# D09.9). Uses the default build in out/ (`./build.sh all`, which CI runs first; `verify`
# builds it if it is missing). Needs docker, and the network: for a package that is not in
# out/.cache/apk yet, and for the refusals, which ask the mirror for what the changed lock
# names. Run it without VARIANT and SOURCE_DATE_EPOCH in the environment (unset below).
#   - `./build.sh verify` builds the image a second time, from scratch, in its own
#     container and directory (out/.verify/), prints `UKI identical` and the SHA-256 and
#     exits 0; the ISO, the SBOM and the stub package of the two builds are the same bytes
#     too (finding F42), and no file of either root filesystem is newer than the commit;
#   - scripts/uki-diff on a UKI with one byte changed: exit 1, naming the section;
#   - `verify` refuses a recipe `check` refuses (exit 2) before any container starts;
#   - the lock decides what is installed. In a copy of the recipe and its lock files (the
#     real ones are never edited), a build stops, names the package and installs nothing
#     when the lock has: another version of one package; another SHA-256 for one package;
#     another version of one build tool; one package the recipe does not install; one
#     record less in the tools lock, for a package the container image has anyway;
#   - a lock file without a final newline says what it said with one (review of pull
#     request 27): the build installs every record of both locks, the last one too, and
#     the last record with another version or another SHA-256 is refused by name, in
#     either lock. A last line cut short is refused with the file and the line.
# Prints how long the second build and the refusals took.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT" || exit 1
unset VARIANT SOURCE_DATE_EPOCH BUILD_VERIFY BUILD_EPOCH
. ./recipe.conf
lock=${LOCK_FILE:-recipe.lock}
tools_lock=recipe/tools.lock
uki=out/$PRODUCT_ID.efi
tmp=$(mktemp -d)
# The fixture is a directory the build container mounts: under out/, like every build.
fx=out/.reproducible
# A container that was killed can leave files of root in the fixture: say so, do not fail.
cleanup() { rm -rf "$tmp"; rm -rf "$fx" 2>/dev/null || echo "note: could not remove $fx"; }
trap cleanup EXIT

fail=0
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*"; fail=1; }

command -v docker >/dev/null || { echo "FAIL - docker not found: nothing here can run"; exit 1; }
[ -f "$lock" ] && [ -f "$tools_lock" ] || { echo "FAIL - no $lock or no $tools_lock"; exit 1; }

echo "== two builds, one UKI"
start=$(date +%s)
./build.sh verify > "$tmp/verify.log" 2>&1; rc=$?
verify_s=$(($(date +%s) - start))
grep -E '^(verify:|UKI |sha256 |  )' "$tmp/verify.log"
sum=$(sed -n 's/^sha256 //p' "$tmp/verify.log")
if [ "$rc" -eq 0 ] && grep -qx 'UKI identical' "$tmp/verify.log" \
  && [ -n "$sum" ] && [ "$sum" = "$(sha256sum < "$uki" | cut -d' ' -f1)" ] \
  && [ "$sum" = "$(sha256sum < "out/.verify/$PRODUCT_ID.efi" | cut -d' ' -f1)" ]; then
  ok "./build.sh verify: UKI identical, sha256 $sum (second build and comparison: $verify_s s)"
else
  bad "./build.sh verify: exit $rc, wanted 0 with 'UKI identical' and the SHA-256 of $uki"
  tail -n 40 "$tmp/verify.log"
fi
for f in "$PRODUCT_ID.iso" "$PRODUCT_ID.cdx.json" "$PRODUCT_ID.sources.txt" local.lock initrd.img; do
  if [ -s "out/$f" ] && cmp -s "out/$f" "out/.verify/$f"; then
    ok "$f is the same in both builds (sha256 $(sha256sum < "out/$f" | cut -d' ' -f1))"
  else
    bad "$f differs between out/ and out/.verify/, or is missing"
  fi
done
# The epoch is the commit time: nothing in either image is newer.
if epoch=$(git log -1 --format=%ct 2>/dev/null) && [ -n "$epoch" ] && touch -d "@$epoch" "$tmp/epoch"; then
  for d in out/rootfs out/.verify/rootfs; do
    newer=$(find "$d" -newer "$tmp/epoch" 2>/dev/null | wc -l)
    if [ -d "$d" ] && [ "$newer" -eq 0 ]; then
      ok "$d: no file is newer than the commit ($epoch)"
    else
      bad "$d: $newer file(s) newer than the commit ($epoch), or no such directory"
    fi
  done
  # What it says it was built from (T11.5): that commit, marked if this tree has changes.
  id=$(sed -n 's/^BUILD_ID=//p' out/.verify/rootfs/etc/os-release); head=$(git rev-parse HEAD)
  case $id in
    "$head" | "$head-dirty") ok "BUILD_ID of its os-release is the commit: $id" ;;
    *) bad "BUILD_ID of its os-release is '$id', not the commit $head" ;;
  esac
else
  bad "NOT VERIFIED: no commit time to compare the file times with (not a git checkout?)"
fi

echo "== a UKI that differs"
if [ -s "$uki" ]; then
  cp "$uki" "$tmp/changed.efi"
  # The last section of a UKI is .initrd and its data ends the file: change the last byte.
  printf '\377' | dd of="$tmp/changed.efi" bs=1 seek=$(($(wc -c < "$uki") - 1)) conv=notrunc 2>/dev/null
  out=$(scripts/uki-diff "$uki" "$tmp/changed.efi" 2>&1); rc=$?
  if [ "$rc" -eq 1 ] && [ "$(printf '%s\n' "$out" | head -n 1)" = "UKI differs: section .initrd" ]; then
    ok "scripts/uki-diff, one byte changed in .initrd: exit 1, '$(printf '%s\n' "$out" | head -n 1)'"
  else
    bad "scripts/uki-diff, one byte changed in .initrd: exit $rc: $out"
  fi
  out=$(scripts/uki-diff "$uki" "$tmp/epoch" 2>&1); rc=$?
  [ "$rc" -eq 2 ] && ok "scripts/uki-diff on a file that is not a UKI: exit 2, '$out'" \
    || bad "scripts/uki-diff on a file that is not a UKI: exit $rc: $out"
else
  bad "NOT VERIFIED: no $uki to change"
fi

echo "== verify checks the recipe first"
mkdir -p "$tmp/typo/bin"
cp build.sh "$tmp/typo/"
{ cat recipe.conf; echo 'PACKAGES_typo="tmux"'; } > "$tmp/typo/recipe.conf"
printf '#!/bin/sh\ntouch "%s/docker-called"\n' "$tmp/typo" > "$tmp/typo/bin/docker"
chmod +x "$tmp/typo/bin/docker"
out=$(PATH="$tmp/typo/bin:$PATH" sh "$tmp/typo/build.sh" verify 2>&1); rc=$?
if [ "$rc" -eq 2 ] && printf %s "$out" | grep -qF 'unknown key PACKAGES_typo' && [ ! -e "$tmp/typo/docker-called" ]; then
  ok "'build.sh verify' on a recipe with a mistyped key: exit 2, '$out', no container started"
else
  bad "'build.sh verify' on a recipe with a mistyped key: exit $rc: $out"
fi

echo "== the lock decides"
# fixture: a fresh copy of what a build reads before it installs anything, with the
# downloaded packages of the real build (hard links where the filesystem allows).
fixture() {
  rm -rf "$fx"; mkdir -p "$fx/out/.cache" || return 1
  cp build.sh recipe.conf "$fx/" && cp -R keys recipe "$fx/" || return 1
  [ "$lock" = recipe.lock ] && cp recipe.lock "$fx/" || [ -f "$fx/$lock" ] || return 1
  [ ! -f user.conf ] || cp user.conf "$fx/"
  cp -Rl out/.cache/apk "$fx/out/.cache/apk" 2>/dev/null || cp -R out/.cache/apk "$fx/out/.cache/apk"
}
# refuse <description> <text the message must contain>: `build.sh rootfs` in the fixture
# must fail with that text and leave no root filesystem.
refuse() {
  desc=$1 want=$2
  start=$(date +%s)
  msg=$(SOURCE_DATE_EPOCH=1700000000 sh "$fx/build.sh" rootfs 2>&1); rc=$?
  took=$(($(date +%s) - start))
  line=$(printf '%s\n' "$msg" | grep -F -- "$want" | head -n 1)
  if [ "$rc" -ne 0 ] && [ -n "$line" ] && [ ! -e "$fx/out/rootfs/bin" ]; then
    ok "$desc: exit $rc, '$line', nothing installed ($took s)"
  else
    bad "$desc: exit $rc, wanted a failure with '$want' and no root filesystem: $(printf '%s\n' "$msg" | tail -n 5)"
  fi
}
# A package every variant installs, and a build tool; each must be in its lock.
pkg=tmux; tool=xz
pkg_ver=$(awk -v n="$pkg" '$1 == n { print $2 }' "$lock")
tool_line=$(awk -v n="$tool" '$1 == n' "$tools_lock")
if [ -z "$pkg_ver" ] || [ -z "$tool_line" ] || [ ! -d out/.cache/apk ]; then
  bad "NOT VERIFIED: $pkg is not in $lock, $tool is not in $tools_lock, or there is no out/.cache/apk"
else
  before=$(sha256sum "$lock" "$tools_lock")

  fixture && awk -v n="$pkg" '$1 == n { $2 = "0.0.1-r0" } { print }' "$lock" > "$fx/$lock.new" \
    && mv "$fx/$lock.new" "$fx/$lock" \
    || bad "cannot make the fixture"
  refuse "one version changed in the lock ($pkg $pkg_ver -> 0.0.1-r0)" "package $pkg 0.0.1-r0 is not in"

  zeros=0000000000000000000000000000000000000000000000000000000000000000
  fixture && awk -v n="$pkg" -v z="$zeros" '$1 == n { $3 = z } { print }' "$lock" > "$fx/$lock.new" \
    && mv "$fx/$lock.new" "$fx/$lock" \
    || bad "cannot make the fixture"
  refuse "one SHA-256 changed in the lock ($pkg)" "package $pkg $pkg_ver has sha256"

  fixture && awk -v n="$tool" '$1 == n { $2 = "0.0.1-r0" } { print }' "$tools_lock" > "$fx/$tools_lock.new" \
    && mv "$fx/$tools_lock.new" "$fx/$tools_lock" \
    || bad "cannot make the fixture"
  refuse "one version changed in the tools lock ($tool)" "package $tool 0.0.1-r0 is not in"

  # A package the mirror has (it is in the tools lock, and in the cache) but the recipe
  # does not install: the build gets as far as the installation, then stops.
  if awk -v n="$tool" '$1 == n { found = 1 } END { exit !found }' "$lock"; then
    bad "NOT VERIFIED: $tool is a package of the image, cannot stand for one that is not"
  else
    fixture && echo "$tool_line" >> "$fx/$lock" || bad "cannot make the fixture"
    refuse "one package added to the lock ($tool)" "names a package that is not installed: $tool"
  fi

  echo "== a lock without a final newline"
  # unterminate <file>: drop the newline (every newline) after its last line.
  unterminate() {
    printf %s "$(cat "$1")" > "$1.new" && mv "$1.new" "$1" && [ -n "$(tail -c 1 "$1")" ]
  }
  # last_record <lock file>: the name and version of its last record.
  last_record() { awk '!/^[ \t]*(#|$)/ { n = $1; v = $2 } END { print n, v }' "$1"; }
  # change_last <lock file> <field number> <value>: another value in its last record.
  change_last() {
    awk -v k="$2" -v val="$3" '{ l[NR] = $0 } !/^[ \t]*(#|$)/ { last = NR }
      END { for (i = 1; i <= NR; i++) { if (i == last) { $0 = l[i]; $k = val; l[i] = $0 } print l[i] } }' \
      "$1" > "$1.new" && mv "$1.new" "$1"
  }
  n_lock=$(awk '!/^[ \t]*(#|$)/' "$lock" | wc -l)
  n_tools=$(awk '!/^[ \t]*(#|$)/' "$tools_lock" | wc -l)

  # Both locks unterminated and otherwise the real ones: the build goes on as with the
  # real ones, past the two comparisons of what was installed with what the lock says.
  # The fixture holds nothing to build an image from after that (no overlay): it stops.
  if fixture && unterminate "$fx/$lock" && unterminate "$fx/$tools_lock"; then
    start=$(date +%s)
    msg=$(SOURCE_DATE_EPOCH=1700000000 sh "$fx/build.sh" rootfs 2>&1); rc=$?
    took=$(($(date +%s) - start))
    t_line="tools: $n_tools package(s) in the build container, as $tools_lock says"
    r_line="rootfs: $((n_lock + 1)) package(s) installed, as $lock says (and the stub)"
    if printf '%s\n' "$msg" | grep -qxF "$t_line"; then
      ok "$tools_lock without a final newline: '$t_line'"
    else
      bad "$tools_lock without a final newline: no line '$t_line': $(printf '%s\n' "$msg" | tail -n 5)"
    fi
    if printf '%s\n' "$msg" | grep -qxF "$r_line" && printf '%s\n' "$msg" | grep -qF 'cannot list overlay/'; then
      ok "$lock without a final newline: '$r_line' ($took s; the fixture has no overlay, the build stops there, exit $rc)"
    else
      bad "$lock without a final newline: no line '$r_line': $(printf '%s\n' "$msg" | tail -n 5)"
    fi
  else
    bad "cannot make the fixture"
  fi

  for lf in "$lock" "$tools_lock"; do
    set -- $(last_record "$lf"); l_name=$1; l_ver=$2
    fixture && change_last "$fx/$lf" 2 0.0.1-r0 && unterminate "$fx/$lf" || bad "cannot make the fixture"
    refuse "$lf without a final newline, another version in its last record ($l_name $l_ver -> 0.0.1-r0)" \
      "$lf: package $l_name 0.0.1-r0 is not in"
    fixture && change_last "$fx/$lf" 3 "$zeros" && unterminate "$fx/$lf" || bad "cannot make the fixture"
    refuse "$lf without a final newline, another SHA-256 in its last record ($l_name)" \
      "$lf: package $l_name $l_ver has sha256"
  done

  # A file cut in the middle of its last record is not a lock: refused with file and line.
  fixture && change_last "$fx/$lock" 3 "$(printf %.40s "$zeros")" && unterminate "$fx/$lock" || bad "cannot make the fixture"
  set -- $(last_record "$lock")
  refuse "$lock cut short in its last record" "bad sha256 for package $1 $2"

  echo "== the build container holds what the tools lock says"
  # A record taken out of the tools lock, for a package the container image ships: apk
  # has no reason to complain (the package is there), the comparison after the install does.
  shipped=zlib
  if ! awk -v n="$shipped" '$1 == n { found = 1 } END { exit !found }' "$tools_lock"; then
    bad "NOT VERIFIED: $shipped is not in $tools_lock, cannot stand for a package of the container image"
  else
    fixture && awk -v n="$shipped" '$1 != n' "$tools_lock" > "$fx/$tools_lock.new" \
      && mv "$fx/$tools_lock.new" "$fx/$tools_lock" \
      || bad "cannot make the fixture"
    refuse "one record taken out of the tools lock ($shipped, which the container image has)" \
      "the build container has package $shipped "
  fi

  [ "$before" = "$(sha256sum "$lock" "$tools_lock")" ] && ok "the real $lock and $tools_lock were left as they are" \
    || bad "$lock or $tools_lock changed during this test"
fi

echo
if [ "$fail" -eq 0 ]; then echo "PASS - test/reproducible.sh"; else echo "FAIL - test/reproducible.sh"; fi
exit "$fail"
