#!/bin/sh
# Real APKs with the production builder, a disposable RSA key on tmpfs,
# and only the static publication tree on the guest disk.
set -eu
set -o pipefail
apk add --no-cache abuild openssl tar python3 mtools dosfstools >/dev/null
cd /work
umask 077
mkdir home signing
HOME=/work/home abuild-keygen -n >/dev/null
key=$(find home -type f -name '*.rsa')
[ -f "$key" ] && [ -f "$key.pub" ]
mv "$key" signing/proof.rsa
mv "$key.pub" signing/proof.rsa.pub
cp -R /packaging /work/packaging
for channel in stable beta; do
    pkg=$ID-$channel-proof
    recipe=/work/packaging/$channel/$pkg
    mkdir -p "$recipe/payload/usr/share/$ID"
    printf '%s channel package\n' "$channel" > "$recipe/payload/usr/share/$ID/$channel-proof"
    cat > "$recipe/package.json" <<JSON
{"name":"$pkg","version":"1.0.0-r0","description":"Disposable channel fixture","license":"MIT","epoch":1766620800}
JSON
done
python3 /scripts/apk-build-channels /work/packaging /work/signing/proof.rsa "$ARCH" /work/public
# Use the same publication validator and site layout as protected CI.
printf '%064d\n' 0 > /work/public/source.sha256
mkdir -p /work/site/apk/snapshots/old
echo preserved > /work/site/apk/snapshots/old/marker
python3 /scripts/apk-site-stage /work/public /work/site "$ARCH" /work/signing/proof.rsa.pub "$(cat /work/public/source.sha256)"
test "$(cat /work/site/apk/snapshots/old/marker)" = preserved
truncate -s 16M /out/channels.img
mkfs.vfat /out/channels.img >/dev/null
mcopy -i /out/channels.img -s /work/site/apk/keys /work/site/apk/stable /work/site/apk/beta ::/
chmod 644 /out/channels.img
