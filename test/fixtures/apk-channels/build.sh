#!/bin/sh
# Real proof package builds via the same ordinary-user host runner script as
# production. The disposable private key is in host tmpfs, never the artifact.
set -eu
ROOT=$(cd "$(dirname "$0")/../../.." && pwd)
. "$ROOT/recipe.conf"
[ "$#" -eq 1 ] || exit 2
out=$(realpath "$1")
keydir=$(mktemp -d /dev/shm/apk-proof.XXXXXX)
trap 'rm -rf "$keydir"' EXIT
umask 077
key=$keydir/proof.rsa
openssl genrsa -out "$key" 2048 >/dev/null 2>&1
openssl rsa -in "$key" -pubout -out "$key.pub" >/dev/null 2>&1
pin=$(sha256sum "$key.pub" | cut -d' ' -f1)
digest=$(printf '%064d' 0)
cp -R "$ROOT/packaging" "$out/packaging"
for channel in stable beta; do
    pkg=$PRODUCT_ID-$channel-proof
    recipe=$out/packaging/$channel/$pkg
    mkdir -p "$recipe/payload/usr/share/$PRODUCT_ID"
    printf '%s channel package\n' "$channel" > "$recipe/payload/usr/share/$PRODUCT_ID/$channel-proof"
    cat > "$recipe/package.json" <<JSON
{"name":"$pkg","version":"1.0.0-r0","description":"Disposable channel fixture","license":"MIT","epoch":1766620800}
JSON
done
"$ROOT/scripts/apk-release-stage" --prepare
build() {
    "$ROOT/scripts/apk-release-stage" "$out/packaging" "$key" "$pin" "$digest" https://example.invalid/fixture "$@"
}
build "$out/public"
mkdir -p "$out/site/apk/snapshots/old"
echo preserved > "$out/site/apk/snapshots/old/marker"
python3 "$ROOT/scripts/apk-site-stage" "$out/public" "$out/site" "$ARCH" "$key.pub" "$digest"
# A second independently signed build must retain existing bytes before indexing.
build "$out/second" "$out/site/apk"
for ch in stable beta; do
    for p in "$out/site/apk/$ch/$ARCH/"*.apk; do cmp "$p" "$out/second/$ch/$ARCH/$(basename "$p")"; done
done
python3 "$ROOT/scripts/apk-site-stage" "$out/second" "$out/site" "$ARCH" "$key.pub" "$digest"
test "$(cat "$out/site/apk/snapshots/old/marker")" = preserved
printf 'changed without a version bump\n' > "$out/packaging/stable/$PRODUCT_ID-stable-proof/payload/usr/share/$PRODUCT_ID/stable-proof"
if build "$out/bad" "$out/site/apk" > "$out/refused.log" 2>&1; then
    echo 'FAIL - changed package accepted under published version' >&2
    exit 1
fi
grep -F 'published version changed' "$out/refused.log"
test ! -e "$out/bad"
# The sole exported guest disk holds public static paths only, no key.
docker run --rm --network none --user "$(id -u):$(id -g)" -e HOME=/tmp -v "$out:/out" \
    "$PRODUCT_ID-apk-release-tools" sh -ec '
    truncate -s 16M /out/channels.img
    mkfs.vfat /out/channels.img >/dev/null
    mcopy -i /out/channels.img -s /out/site/apk/keys /out/site/apk/stable /out/site/apk/beta ::/
    chmod 644 /out/channels.img
'
