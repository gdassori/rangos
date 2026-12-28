#!/bin/sh
# F132: the root filesystem of the desktop, which holds the packages of the other variants (but
# for core-vm's kernel and mdev), is the same in two builds. test/reproducible.sh builds only
# the recipe's own variant twice, so a package that is only here could differ from build to
# build and nothing said so. No VM. Uses the desktop build in out/ (built here if missing).
#   - `VARIANT=desktop ./build.sh verify-root` makes that root a second time and compares:
#     content, modes, times and links of every file;
#   - fontconfig takes the font caches of the image as they are: a program that looks for
#     fonts, with a home it may write to, makes no caches of its own there. (It would if the
#     time in a cache were not that of its font directory, the cause of F132.)
# TEST_IMAGE does not matter: it changes the kernel command line, which is not in the root.
# Prints how long the second root and the comparison took.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT" || exit 1
unset VARIANT SOURCE_DATE_EPOCH BUILD_VERIFY BUILD_EPOCH
. ./recipe.conf
v=desktop
d=out/$v; [ "$v" != "$VARIANT" ] || d=out
tmp=$(mktemp -d) || exit 1
trap 'rm -rf "$tmp"' EXIT
fail=0
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*"; fail=1; }

if [ ! -d "$d/rootfs" ] || [ ! -s "$d/bin/vw" ]; then
  echo "no $d/rootfs: building $v first"
  VARIANT=$v ./build.sh all || { bad "VARIANT=$v ./build.sh all"; exit 1; }
fi

start=$(date +%s)
VARIANT=$v ./build.sh verify-root > "$tmp/log" 2>&1; rc=$?
took=$(($(date +%s) - start))
if [ "$rc" -eq 0 ] && grep -q '^verify: .* hold the same files, modes and times$' "$tmp/log"; then
  ok "$v: two builds have the same root filesystem ($(find "$d/rootfs" -mindepth 1 | wc -l) files and directories, second root and comparison: $took s)"
else
  bad "$v: two builds have the same root filesystem (exit $rc after $took s)"
  # Indented: the build has lines of its own that start with `ok`.
  tail -n 40 "$tmp/log" | sed 's/^/  /'
fi

# The root is read-only here, so whatever fontconfig wants to keep goes to HOME.
fonts=$(docker run --rm --network none -v "$ROOT/$d/rootfs":/r:ro --tmpfs /r/tmp "alpine:${ALPINE_BRANCH#v}" \
  sh -c 'mkdir /r/tmp/home && HOME=/tmp/home chroot /r /usr/bin/fc-list && echo "made: $(find /r/tmp/home -type f -name "*.cache-*" | wc -l)"' 2>"$tmp/err")
n=$(printf '%s\n' "$fonts" | grep -c '^/usr/share/fonts/')
if [ "$n" -gt 0 ] && printf '%s\n' "$fonts" | grep -qx 'made: 0'; then
  ok "$v: fontconfig finds $n fonts in the caches of the image and makes none of its own"
else
  bad "$v: fontconfig does not use the caches of the image: $n fonts, caches $(printf '%s\n' "$fonts" | grep '^made'), $(head -n 3 "$tmp/err" | tr '\n' ' ')"
fi

[ "$fail" -eq 0 ] && echo "PASS - verify-root" || echo "FAIL - verify-root"
exit "$fail"
