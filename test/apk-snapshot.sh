#!/bin/sh
# Run only disposable test keys and roots in the container.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
. "$ROOT/recipe.conf"
rc=0
out=$(docker run --rm --tmpfs /work:rw,nosuid,nodev,noexec,mode=0700 \
    -e ID="$PRODUCT_ID" -e ARCH="$ARCH" \
    -v "$ROOT/scripts:/scripts:ro" \
    -v "$ROOT/test/fixtures/apk-snapshot/drill.sh:/drill.sh:ro" \
    "alpine:${ALPINE_BRANCH#v}" sh -eu /drill.sh) || rc=$?
printf '%s\n' "$out"
[ "$rc" -eq 0 ] && [ "$(printf '%s\n' "$out" | tail -n 1)" = 'ok   - snapshot drill complete' ] || {
    echo 'FAIL - snapshot container failed or incomplete' >&2
    exit 1
}
