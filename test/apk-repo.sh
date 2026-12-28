#!/bin/sh
# T09.12: the signing key and every client live in a disposable container.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
. "$ROOT/recipe.conf"
rc=0
out=$(docker run --rm --tmpfs /work:rw,nosuid,nodev,noexec,mode=0700 \
    -e ID="$PRODUCT_ID" -e ARCH="$ARCH" \
    -v "$ROOT/scripts/apk-repo:/apk-repo:ro" \
    -v "$ROOT/test/fixtures/apk-repo/drill.sh:/drill.sh:ro" \
    "alpine:${ALPINE_BRANCH#v}" sh -eu /drill.sh) || rc=$?
printf '%s\n' "$out"
[ "$rc" -eq 0 ] || { echo "FAIL - signed repository container exited $rc" >&2; exit 1; }
[ "$(printf '%s\n' "$out" | tail -n 1)" = 'ok   - signed repository trust drill complete' ] || {
    echo 'FAIL - signed repository drill did not report completion' >&2; exit 1;
}
