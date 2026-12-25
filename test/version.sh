#!/bin/sh
# T01.4 end-to-end: the version and channel scheme (D01.8, D02.8; docs/versions.md).
# Builds nothing: it reads the image `./build.sh all` left in out/ (CI builds it first) and
# fails if it is not there.
#   - the recipe check accepts X.Y.Z on either channel and X.Y.0-beta.N on beta, and refuses
#     with exit 2, naming the value, a malformed PRODUCT_VERSION, an unknown, empty or
#     missing CHANNEL and a beta version on the stable channel, with one line of message;
#     every build command refuses such a recipe before it reaches the build container, not
#     only `check` does;
#   - the image carries the recipe's version and channel in os-release (VERSION,
#     VERSION_ID, CHANNEL, PRETTY_NAME, each once). Read in three places, because each one
#     catches something the others do not: the root filesystem the job built
#     (out/rootfs/etc/os-release) and the os-release section of the UKI, as files, which
#     needs no /dev/kvm and covers every variant that has been built (test/variants.sh, in
#     test/ci.list, which runs before the drop-in test/ci.d/T01.4.list that lists this
#     test, builds the other two into out/<variant>/); and
#     /etc/os-release of the booted image through test/run.sh, which is what a running
#     system and its scripts read. The boot needs /dev/kvm: CI has it; without it the two
#     file reads are the verdict and a line says the image was not booted;
#   - docs/versions.md speaks of the Alpine branch the recipe pins, and README.md links it.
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
# reject <description> <text the message must contain> <command...>: exit 2 with that text,
# and nothing else: one line, the first problem found.
reject() {
  desc=$1 want=$2; shift 2
  msg=$("$@" 2>&1); rc=$?
  if [ "$rc" -eq 2 ] && printf %s "$msg" | grep -qF -- "$want" && [ "$(printf '%s\n' "$msg" | wc -l)" -eq 1 ]; then
    ok "$desc: exit 2, '$msg'"
  else
    bad "$desc: exit $rc, wanted 2 with the one line '$want': $msg"
  fi
}
no() { ! "$@"; }
# fixture <file> <version> <channel>: a copy of the recipe with that version and channel.
fixture() {
  sed -e "s|^PRODUCT_VERSION=.*|PRODUCT_VERSION=$2|" -e "s|^CHANNEL=.*|CHANNEL=$3|" recipe.conf > "$1"
}

echo "== the check"
expect "the recipe's own version and channel ($PRODUCT_VERSION, $CHANNEL) pass ./build.sh check" ./build.sh check
n=0
for vc in 1.0.0:stable 10.20.30:stable 1.0.1:beta 1.1.0-beta.2:beta 0.1.0-beta.12:beta; do
  n=$((n + 1))
  fixture "$tmp/good$n.conf" "${vc%:*}" "${vc#*:}"
  expect "PRODUCT_VERSION=${vc%:*} with CHANNEL=${vc#*:} passes" env RECIPE_CONF="$tmp/good$n.conf" ./build.sh check
done
n=0
for v in 0.1 1 1.0.0.0 v1.0.0 01.0.0 1.00.0 1.0.0-rc.1 1.0.0-beta 1.0.0-beta.0 1.0.1-beta.1 1.0.0+5 1.0.x ""; do
  n=$((n + 1))
  fixture "$tmp/version$n.conf" "$v" beta
  reject "malformed PRODUCT_VERSION '$v'" "bad value for PRODUCT_VERSION \"$v\"" \
    env RECIPE_CONF="$tmp/version$n.conf" ./build.sh check
done
n=0
for c in nightly testing Stable '"stable beta"' ""; do
  n=$((n + 1))
  fixture "$tmp/channel$n.conf" 1.0.0 "$c"
  reject "unknown CHANNEL '$c'" 'unknown CHANNEL "' env RECIPE_CONF="$tmp/channel$n.conf" ./build.sh check
done
sed '/^CHANNEL=/d' recipe.conf > "$tmp/nochannel.conf"
reject "a recipe without CHANNEL" 'missing key CHANNEL' env RECIPE_CONF="$tmp/nochannel.conf" ./build.sh check
fixture "$tmp/betastable.conf" 1.1.0-beta.2 stable
reject "a beta version on the stable channel" 'CHANNEL must be beta' env RECIPE_CONF="$tmp/betastable.conf" ./build.sh check
# A build command must refuse what `check` refuses. A copy of build.sh next to a fixture
# recipe, and a stand-in for docker that records being called: no command may get as far as
# the container.
for kind in version channel; do
  fx=$tmp/direct-$kind
  mkdir -p "$fx/bin"
  cp build.sh "$fx/"
  case $kind in
    version) fixture "$fx/recipe.conf" 0.1 stable; want='bad value for PRODUCT_VERSION "0.1"' ;;
    channel) fixture "$fx/recipe.conf" 1.0.0 nightly; want='unknown CHANNEL "nightly"' ;;
  esac
  printf '#!/bin/sh\ntouch "%s/docker-called"\n' "$fx" > "$fx/bin/docker"
  chmod +x "$fx/bin/docker"
  for c in rootfs efi iso sbom all lock views cli; do
    reject "'build.sh $c' on a recipe with a bad $kind" "$want" env PATH="$fx/bin:$PATH" sh "$fx/build.sh" "$c"
  done
  expect "none of those commands reached the container" no test -e "$fx/docker-called"
done

echo "== the image"
cap=$(printf %s "$PRODUCT_CODENAME" | cut -c1 | tr a-z A-Z)$(printf %s "$PRODUCT_CODENAME" | cut -c2-)
cat > "$tmp/want" <<EOF
PRETTY_NAME="$PRODUCT_NAME $PRODUCT_VERSION ($cap)"
VERSION="$PRODUCT_VERSION ($cap)"
VERSION_ID=$PRODUCT_VERSION
CHANNEL=$CHANNEL
EOF
# has_lines <file>: every wanted line is a whole line of <file> (-a: the UKI is binary).
has_lines() {
  while IFS= read -r l; do grep -aqxF -- "$l" "$1" || return 1; done < "$tmp/want"
}
# once <file>: each of the four keys is set exactly once.
once() {
  for k in PRETTY_NAME VERSION VERSION_ID CHANNEL; do
    [ "$(grep -c "^$k=" "$1")" -eq 1 ] || return 1
  done
}
built=0
for v in $VARIANTS; do
  if [ "$v" = "$VARIANT" ]; then d=out; else d=out/$v; fi
  if [ ! -s "$d/$PRODUCT_ID.efi" ] || [ ! -f "$d/rootfs/etc/os-release" ]; then
    if [ "$v" = "$VARIANT" ]; then
      bad "no $d/$PRODUCT_ID.efi or no $d/rootfs/etc/os-release: run ./build.sh all first (this test builds nothing)"
    else
      echo "variant $v is not built in $d: not read"
    fi
    continue
  fi
  built=$((built + 1))
  expect "$v: $d/rootfs/etc/os-release carries the recipe's version and channel" has_lines "$d/rootfs/etc/os-release"
  expect "$v: VERSION, VERSION_ID, CHANNEL and PRETTY_NAME are set once each there" once "$d/rootfs/etc/os-release"
  expect "$v: the os-release of $d/$PRODUCT_ID.efi carries them too" has_lines "$d/$PRODUCT_ID.efi"
done
echo "variants read: $built of $(echo $VARIANTS | wc -w)"
if [ -f out/rootfs/etc/os-release ]; then
  echo "out/rootfs/etc/os-release:"
  sed 's/^/    /' out/rootfs/etc/os-release
fi
# os-release(5): VERSION_ID is lower case, of 0-9 a-z . _ - only.
case $PRODUCT_VERSION in
  *[!0-9a-z._-]* | "") bad "VERSION_ID '$PRODUCT_VERSION' has a character os-release does not allow" ;;
  *) ok "VERSION_ID '$PRODUCT_VERSION' is made of the characters os-release allows" ;;
esac

if [ ! -e /dev/kvm ]; then
  echo "no /dev/kvm here: the image was read as files, not booted"
elif [ -s "out/$PRODUCT_ID.efi" ]; then
  # The file as the guest has it, then the three values as a script that sources it gets them.
  guest='cat /etc/os-release; . /etc/os-release; echo "SOURCED=$VERSION_ID|$CHANNEL|$VERSION"'
  if test/run.sh "$guest" < /dev/null > "$tmp/guest.raw" 2>&1; then
    tr -d '\r' < "$tmp/guest.raw" > "$tmp/guest"
    expect "booted: /etc/os-release carries the recipe's version and channel" has_lines "$tmp/guest"
    expect "booted: a script that sources /etc/os-release gets VERSION_ID, CHANNEL and VERSION" \
      grep -qxF -- "SOURCED=$PRODUCT_VERSION|$CHANNEL|$PRODUCT_VERSION ($cap)" "$tmp/guest"
  else
    bad "booted: test/run.sh could not read /etc/os-release"
    tail -n 20 "$tmp/guest.raw"
  fi
fi

echo "== the documentation"
expect "docs/versions.md speaks of the pinned Alpine branch ($ALPINE_BRANCH)" grep -qF -- "$ALPINE_BRANCH" docs/versions.md
expect "README.md links docs/versions.md" grep -qF -- '(docs/versions.md)' README.md

[ "$fail" -eq 0 ] && echo "PASS - version" || echo "FAIL - version"
exit $fail
