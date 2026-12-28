#!/bin/sh
# T11.18: real signed disposable package sets on a static repository disk,
# and a fresh KVM guest as the client. No release key or production website.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
. "$ROOT/recipe.conf"
mkdir -p "$ROOT/out/test"
tmp=$(mktemp -d "$ROOT/out/test/apk-channels.XXXXXX")
trap 'rm -rf "$tmp"' EXIT HUP INT TERM
docker run --rm --tmpfs /work:rw,nosuid,nodev,noexec,mode=0700 \
    -e ID="$PRODUCT_ID" -e ARCH="$ARCH" -v "$ROOT/scripts:/scripts:ro" -v "$ROOT/packaging:/packaging:ro" \
    -v "$ROOT/test/fixtures/apk-channels/build.sh:/build.sh:ro" -v "$tmp:/out" \
    "alpine:${ALPINE_BRANCH#v}" sh -eu /build.sh
# The extra disk is /dev/vda in test/run.sh. The repository files are static
# and the guest trusts only the disposable pin. Test stable's own working
# index before rejecting the beta-only package (not merely a broken repo).
rc=0
out=$(EXTRA_DISK="$tmp/channels.img" NET= DIRECT= LIVE_FIRST=1 GUEST_FILES= "$ROOT/test/run.sh" '
    set -eu
    mkdir -p /mnt/channel-fixture /tmp/channel-keys
    mount -t vfat -o ro /dev/vda /mnt/channel-fixture
    cp /mnt/channel-fixture/keys/proof.rsa.pub /tmp/channel-keys/
    printf "%s\n" /mnt/channel-fixture/stable > /etc/apk/repositories
    apk --keys-dir /tmp/channel-keys --no-network --no-cache add --no-scripts '"$PRODUCT_ID"'-stable-proof
    test "$(cat /usr/share/'"$PRODUCT_ID"'/stable-proof)" = "stable channel package"
    echo "ok   - stable package installed with the disposable pin"
    if apk --keys-dir /tmp/channel-keys --no-network --no-cache add --no-scripts '"$PRODUCT_ID"'-beta-proof > /tmp/absent 2>&1; then exit 1; fi
    grep -F '"$PRODUCT_ID"'-beta-proof /tmp/absent
    grep -F "no such package" /tmp/absent
    test ! -e /usr/share/'"$PRODUCT_ID"'/beta-proof
    echo "ok   - beta-only package is absent from the valid stable channel"
    printf "%s\n" /mnt/channel-fixture/beta > /etc/apk/repositories
    apk --keys-dir /tmp/channel-keys --no-network --no-cache add --no-scripts '"$PRODUCT_ID"'-beta-proof
    test "$(cat /usr/share/'"$PRODUCT_ID"'/beta-proof)" = "beta channel package"
    echo "ok   - beta-only package installed from beta"
') || rc=$?
printf '%s\n' "$out"
[ "$rc" -eq 0 ] && [ "$(printf '%s\n' "$out" | grep -c '^ok   - ')" -eq 3 ] || { echo 'FAIL - channel VM drill' >&2; exit 1; }
