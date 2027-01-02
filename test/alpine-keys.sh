#!/bin/sh
# T09.2 / F155: `build.sh rootfs` stops before it installs anything when a pinned Alpine key
# (keys/alpine) is not the one of SHA256SUMS. It is the real command, in the build's own
# container, on a copy of what it reads until then. The container has no network: with the keys
# as they are the build gets past them and stops at the packages it cannot fetch, the control.
# What it says there is looked at too: the mirror is what is missing, and the lock file is not
# called stale (F130). And it does not start at all next to another build (F124).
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
if printf '%s\n' "$said" | grep -q "^build.sh: the package index of the mirror $ALPINE_MIRROR could not be fetched, in 3 tries" \
  && [ "$(printf '%s\n' "$said" | grep -c ", retrying (")" -eq 2 ] && ! printf '%s\n' "$said" | grep -q "stale\|is not in"; then
  ok "a mirror that cannot be reached is tried three times and named as the reason, not the lock file"
else
  bad "what the build says of a mirror that cannot be reached: $said"
fi

# Another container has the lock of the checkout, as a build has it, for as long as it runs.
before=$(ls -ldn "$tmp/src/out" "$tmp/src/out/.cache")
other=$(docker run -d --rm --network none -v "$tmp/src":/src -w /src "alpine:${ALPINE_BRANCH#v}" sh -c 'exec 9< .; flock 9; touch locked; chown 7:7 out; sleep 60')
until [ -e "$tmp/src/locked" ]; do sleep 0.1; done
second() {
  rc=0
  said=$(docker run --rm --network none -e SOURCE_DATE_EPOCH=1 -e HOST_UID="$(id -u)" -e HOST_GID="$(id -g)" \
    -v "$tmp/src":/src -w /src "alpine:${ALPINE_BRANCH#v}" sh /src/build.sh rootfs 2>&1) || rc=$?
}
second
if [ "$rc" -eq 1 ] && [ "$said" = "build.sh: another build is running in this checkout, and two at once damage each other: wait for its end, or build in a copy of the checkout" ] \
  && [ "$(stat -c %u:%g "$tmp/src/out")" = 7:7 ]; then
  ok "a second build in the same checkout is refused, and changes no owner in out/"
else
  bad "a second build in the same checkout: exit status $rc: $said; $(ls -ldn "$tmp/src/out"), before: $before"
fi
docker kill "$other" > /dev/null
second
if printf '%s\n' "$said" | grep -q "^fetching .* recipe.lock"; then
  ok "control: when the other one is gone, even killed, the next build starts"
else
  bad "after the other build: exit status $rc: $said"
fi

one='set -- *.rsa.pub; k=$1'
refused "a key with one byte more" "replaced or corrupted key file" "$one; echo >> \"\$k\""
refused "a key replaced by another good one" "replaced or corrupted key file" "$one; cp \"\$2\" \"\$k\""
refused "a key that SHA256SUMS does not list" "not listed in" "$one; cp \"\$k\" more-00000000.rsa.pub"
refused "a listed key without its file" "no key file for id" "$one; rm \"\$k\""

exit "$fail"
