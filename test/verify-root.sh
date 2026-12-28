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
#   - what cannot be read is never "the same": where find, stat, sha256sum or readlink fails on
#     one entry, `verify-root` and `verify` say so, end with 2 and compare nothing. In a copy
#     with two small roots, a stand-in for docker and one for the program that fails, since
#     for root no file is unreadable; the same copy with nothing failing says "the same".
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

# Two roots that differ only in what the failing program was to tell: `secret` has other content,
# and nothing else but an error says so. The stand-in for docker "builds" the second one.
c=$tmp/copy
mkdir -p "$c/bin" "$c/scripts" "$c/out/bin" "$c/out/rootfs/dir" "$c/second/dir"
cp build.sh recipe.conf "$c/"
for r in "$c/out/rootfs" "$c/second"; do echo a > "$r/dir/file"; ln -s file "$r/dir/link"; echo 1 > "$r/secret"; done
: > "$c/out/$PRODUCT_ID.efi"
printf '#!/bin/sh\necho "UKI differs"; exit 1\n' > "$c/scripts/uki-diff"
printf '#!/bin/sh\nmkdir -p "%s/out/.verify" && cp -a "%s/second" "%s/out/.verify/rootfs"\n' "$c" "$c" "$c" > "$c/bin/docker"
chmod +x "$c/bin/docker"
# compare <command>: runs it in the copy; $out is what it said of the roots, $rc how it ended.
compare() {
  rm -rf "$c/out/.verify"
  out=$(PATH="$c/bin:$PATH" VARIANT=$VARIANT sh "$c/build.sh" "$1" 2>&1); rc=$?
}
find "$c/out/rootfs" "$c/second" -exec touch -h -d @0 {} +
compare verify-root
if [ "$rc" -eq 0 ] && printf '%s\n' "$out" | grep -q 'hold the same files, modes and times$'; then
  ok "two small roots that are the same: verify-root says so, exit 0"
else
  bad "two small roots that are the same: exit $rc: $out"
fi
echo 2 > "$c/second/secret"; touch -d @0 "$c/second/secret"
compare verify-root
if [ "$rc" -eq 1 ] && printf '%s\n' "$out" | grep -q '^> ./secret sha256 '; then
  ok "one file with other content: verify-root names it, exit 1"
else
  bad "one file with other content: exit $rc: $out"
fi
for p in find stat sha256sum readlink; do
  # Does its work, but for the lines of `secret`, and ends with an error.
  printf '#!/bin/sh\n%s "$@" | grep -v secret\necho "%s: Permission denied" >&2\nexit 1\n' "$(command -v "$p")" "$p" > "$c/bin/$p"
  chmod +x "$c/bin/$p"
  for command in verify-root verify; do
    compare "$command"
    if [ "$rc" -eq 2 ] && printf '%s\n' "$out" | grep -q '^build.sh: verify: not compared: cannot read all of ' \
      && ! printf '%s\n' "$out" | grep -q 'hold the same\|differ in'; then
      ok "$command, $p fails on one entry: exit 2, nothing compared"
    else
      bad "$command, $p fails on one entry: exit $rc: $out"
    fi
  done
  rm "$c/bin/$p"
done

[ "$fail" -eq 0 ] && echo "PASS - verify-root" || echo "FAIL - verify-root"
exit "$fail"
