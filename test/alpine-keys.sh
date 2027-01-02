#!/bin/sh
# T09.2 / F155: `build.sh rootfs` stops before it installs anything when a pinned Alpine key
# (keys/alpine) is not the one of SHA256SUMS. It is the real command, in the build's own
# container, on a copy of what it reads until then. The container has no network: with the keys
# as they are the build gets past them and stops at the packages it cannot fetch, the control.
set -eu
. "$(dirname "$0")/common.sh"
fail=0
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*"; fail=1; }

tmp=$(mktemp -d)
# What the build wrote there belongs to the container's root unless it is handed back.
trap 'rm -rf "$tmp"' EXIT

# build <change>: a fresh copy, <change> done in its keys/alpine, and what the build says.
build() {
  rm -rf "$tmp/src"
  mkdir "$tmp/src"
  cp -R "$ROOT/build.sh" "$ROOT/recipe.conf" "$ROOT/recipe.lock" "$ROOT/recipe" "$ROOT/keys" "$tmp/src/"
  (cd "$tmp/src/keys/alpine" && eval "$1")
  rc=0
  said=$(docker run --rm --network none -e SOURCE_DATE_EPOCH=1 -e HOST_UID="$(id -u)" -e HOST_GID="$(id -g)" \
    -v "$tmp/src":/src -w /src "alpine:${ALPINE_BRANCH#v}" sh /src/build.sh rootfs 2>&1) || rc=$?
}

# refused <what> <reason> <change>
refused() {
  build "$3"
  if [ "$rc" -eq 1 ] && printf '%s\n' "$said" | grep -q "^build.sh: .*$2" && [ ! -e "$tmp/src/out/.cache" ]; then
    ok "$1: refused, and nothing was fetched ($2)"
  else
    bad "$1: exit status $rc: $said"
  fi
}

build :
if [ "$rc" -ne 0 ] && printf '%s\n' "$said" | grep -q "^fetching .* recipe.lock"; then
  ok "control: with the keys as they are the build goes on to the packages of recipe.lock, which it cannot fetch here"
else
  bad "control: exit status $rc: $said"
fi
one='set -- *.rsa.pub; k=$1'
refused "a key with one byte more" "replaced or corrupted key file" "$one; echo >> \"\$k\""
refused "a key replaced by another good one" "replaced or corrupted key file" "$one; cp \"\$2\" \"\$k\""
refused "a key that SHA256SUMS does not list" "not listed in" "$one; cp \"\$k\" more-00000000.rsa.pub"
refused "a listed key without its file" "no key file for id" "$one; rm \"\$k\""

exit "$fail"
