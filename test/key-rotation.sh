#!/bin/sh
# T09.7: disposable ISO and APK signing-key rotation. No real key, repository,
# host client state or credentials enter this drill. Run after build.sh os-verify.
set -eu
if [ "$#" -ne 0 ]; then
    echo "usage: test/key-rotation.sh" >&2
    exit 2
fi
ROOT=$(cd "$(dirname "$0")/.." && pwd)
. "$ROOT/recipe.conf"
command -v docker >/dev/null || { echo "FAIL - docker required for key rotation drill" >&2; exit 1; }
bin=$ROOT/out/bin/os-verify
if [ ! -x "$bin" ]; then
    # The split CI may place T09.1 in a different job. Build in that case.
    "$ROOT/build.sh" os-verify
fi
[ -x "$bin" ] || { echo "FAIL - os-verify build left no executable" >&2; exit 1; }
# The signing drill itself runs in a mount-private, ephemeral filesystem. No
# checkout write access, private key copied to host, or Build/CI secret mounted.
# Keep stdin attached: without -i, sh -s receives no script and exits zero.
# Require both the exit status and the exact final marker from the drill.
rc=0
out=$(docker run --rm -i --tmpfs /drill:rw,nosuid,nodev,noexec,mode=0700 \
    -e ID="$PRODUCT_ID" -v "$bin:/os-verify:ro" \
    "alpine:${ALPINE_BRANCH#v}" sh -eu -s <<'DRILL'
set -o pipefail
apk add --no-cache minisign abuild openssl tar >/dev/null
cd /drill
umask 077
die() { echo "FAIL - $*" >&2; exit 1; }
ok() { echo "ok   - $*"; }

# A fixed clock is supplied to the verifier so no test expires on a later CI run.
NOW=2026-12-25T00:00:00Z
for k in root old new; do
    minisign -G -W -p "$k.pub" -s "$k.key" >/dev/null
done
key_id() { sed -n '1s/.*minisign public key //p' "$1.pub"; }
key_b64() { sed -n '2p' "$1.pub"; }
entry() {
    printf '{"id":"%s","public_key":"%s","not_after":"2027-03-01T00:00:00Z"}' \
        "$(key_id "$1")" "$(key_b64 "$1")"
}
bundle() {
    file=$1 epoch=$2 active=$3 revoked=$4
    printf '{"schema":1,"product":"%s","epoch":%s,"valid_until":"2027-12-01T00:00:00Z","keys":[%s],"revoked":[%s]}\n' \
        "$ID" "$epoch" "$active" "$revoked" > "$file"
    minisign -S -s root.key -m "$file" -x "$file.minisig" >/dev/null
}
[ "$(key_id old)" != "$(key_id new)" ] || die "release key IDs not distinct"
bundle trust-1.json 1 "$(entry old)" ""
bundle trust-2.json 2 "$(entry old),$(entry new)" ""
bundle trust-3.json 3 "$(entry new)" "\"$(key_id old)\""

# The same harmless artifact, version and rollback index make rejection depend
# on KEY policy, not expiry, version, file hash or rollback policy.
iso=$ID-drill.iso
printf 'disposable ISO signing fixture\n' > "$iso"
sha=$(sha256sum "$iso" | cut -d' ' -f1)
size=$(wc -c < "$iso" | tr -d ' ')
manifest() {
    file=$1 epoch=$2 key=$3
    cat > "$file" <<JSON
{"schema":1,"product":"$ID","channel":"stable","version":"1.0.0","released":"2026-12-20T00:00:00Z","rollback_index":7,"min_rollback_index":4,"valid_until":"2027-01-25T00:00:00Z","trust_epoch":$epoch,"variants":[{"name":"base","iso":{"name":"$iso","size":$size,"sha256":"$sha","urls":["https://example.org/$iso"]}}]}
JSON
    minisign -S -s "$key.key" -m "$file" -x "$file.minisig" >/dev/null
}
manifest old.json 1 old
manifest new.json 2 new
# Explicitly prove the old signature is valid but no longer authorised.
minisign -V -p old.pub -m old.json -x old.json.minisig >/dev/null
rm -f root.key old.key new.key

# Verify exit status AND exact reason, including empty stdout when rejected.
expect() {
    label=$1 wanted=$2 reason=$3 state=$4 trust=$5
    shift 5
    rc=0
    /os-verify --product "$ID" --now "$NOW" --state-dir "$state" \
        --root-key root.pub --trust "$trust" "$@" >verify.out 2>verify.err || rc=$?
    [ "$rc" -eq "$wanted" ] || {
        cat verify.out verify.err >&2; die "$label: exit $rc, expected $wanted"
    }
    if [ "$wanted" -eq 0 ]; then
        grep -q '^ok:' verify.out && [ ! -s verify.err ] || die "$label: no success"
    else
        [ ! -s verify.out ] && grep -qF "FAIL: $reason:" verify.err || {
            cat verify.out verify.err >&2; die "$label: expected $reason"
        }
    fi
    ok "$label: exit $rc${reason:+ ($reason)}"
}
release() {
    label=$1 want=$2 reason=$3 state=$4 trust=$5 file=$6
    expect "$label" "$want" "$reason" "$state" "$trust" \
        --record --channel stable --file "$iso" "$file" "$file.minisig"
}
release "old client accepts original manifest" 0 "" client-old trust-1.json old.json
release "stale client fixture starts at epoch 1" 0 "" client-stale trust-1.json old.json
release "offline client fixture starts at epoch 1" 0 "" client-offline trust-1.json old.json
release "original trust will not accept new signer" 1 untrusted-key client-old trust-1.json new.json
release "grace: original signer still accepted" 0 "" client-old trust-2.json old.json
release "grace: new signer accepted" 0 "" client-old trust-2.json new.json
[ "$(cat client-old/trust-epoch)" = 2 ] || die "overlap epoch not recorded"
expect "old client records revocation bundle" 0 "" client-stale trust-3.json --bundle-only --record
[ "$(cat client-stale/trust-epoch)" = 3 ] || die "revocation epoch not recorded"
[ "$(cat client-stale/rollback-floor)" = 4 ] || die "bundle refresh lowered rollback floor"
release "revoked signer rejected" 1 revoked-key client-stale trust-3.json old.json
release "previous signed bundle replay rejected" 1 trust-epoch client-stale trust-1.json old.json
release "grace bundle replay rejected" 1 trust-epoch client-stale trust-2.json new.json
release "new signer works after revocation" 0 "" client-stale trust-3.json new.json
release "never-refreshed client still accepts old signature (documented limit)" 0 "" client-offline trust-1.json old.json

# Deliberately separate key family and state: make two disposable abuild-style
# RSA keys, sign both the APK control stream and the repository index. Use
# empty, dependency-free packages, like build.sh's stub construction.
mkdir -p apk-keys old-home new-home
for k in old new; do
    HOME="/drill/$k-home" abuild-keygen -n >/dev/null
    src=$(find "$k-home" -type f -name '*.rsa')
    [ -n "$src" ] && [ -f "$src" ] && [ -f "$src.pub" ] || die "no generated APK key"
    mv "$src" "apk-keys/$k.rsa"
    mv "$src.pub" "apk-keys/$k.rsa.pub"
done
! cmp -s apk-keys/old.rsa.pub apk-keys/new.rsa.pub || die "APK keys not distinct"
mkdir -p pins-old pins-both pins-new
cp apk-keys/old.rsa.pub pins-old/
cp apk-keys/new.rsa.pub pins-new/
cp apk-keys/*.rsa.pub pins-both/

arch=$(apk --print-arch)
pkg=rotation-drill
mkdir control
# A valid two-stream APK v2 fixture; nothing is installed outside client roots.
drill_tar() { tar --format=ustar --mtime=@1766620800 --owner=0 --group=0 --numeric-owner -cf "$@"; }
drill_tar - -T /dev/null | gzip -n > data.tar.gz
datahash=$(sha256sum data.tar.gz | cut -d' ' -f1)
cat > control/.PKGINFO <<PKG
pkgname = $pkg
pkgver = 1.0.0-r0
pkgdesc = Disposable rotation drill
url = https://example.org
builddate = 1766620800
size = 0
arch = noarch
origin = $pkg
license = MIT
datahash = $datahash
PKG
for k in old new; do
    repo="/drill/repo-$k"
    mkdir -p "$repo/$arch"
    (cd control && drill_tar /drill/control.tar .PKGINFO)
    abuild-tar --cut < control.tar | gzip -n > control.tar.gz
    # abuild-sign prepends the signature stream to the control archive, not
    # to the data stream. The datahash binds the second archive.
    abuild-sign -k "/drill/apk-keys/$k.rsa" control.tar.gz >/dev/null
    apkfile="$repo/$arch/$pkg-1.0.0-r0.apk"
    cat control.tar.gz data.tar.gz > "$apkfile"
    apk --keys-dir "/drill/pins-$k" verify "$apkfile" >/dev/null
    apk --keys-dir "/drill/pins-$k" index --rewrite-arch "$arch" \
        -o "$repo/$arch/APKINDEX.tar.gz" "$apkfile" >/dev/null
    abuild-sign -k "/drill/apk-keys/$k.rsa" "$repo/$arch/APKINDEX.tar.gz" >/dev/null
done
rm -f apk-keys/*.rsa

# No Alpine keys, other repository, network or cache in these disposable
# clients. A failed operation is not success merely because the package is
# absent: require an explicit signature/trust diagnostic.
apk_case() {
    pins=$1 signer=$2 expected=$3
    label="APK $pins pins, $signer repository"
    root="/drill/client-$pins-$signer"
    mkdir -p "$root/etc/apk"
    : > "$root/etc/apk/repositories"
    rc=0
    apk --root "$root" --initdb --arch "$arch" --keys-dir "/drill/pins-$pins" \
        --repositories-file /dev/null --repository "/drill/repo-$signer" \
        --no-network --no-cache add --no-scripts "$pkg" >apk.out 2>&1 || rc=$?
    if [ "$expected" = yes ]; then
        [ "$rc" -eq 0 ] && apk --root "$root" --no-network --repositories-file /dev/null \
            info -e "$pkg" >/dev/null 2>&1 || { cat apk.out >&2; die "$label: expected install"; }
        apk --keys-dir "/drill/pins-$pins" verify "/drill/repo-$signer/$arch/$pkg-1.0.0-r0.apk" >/dev/null || die "$label: expected trusted package signature"
    else
        [ "$rc" -ne 0 ] && grep -Eiq 'untrusted|signature|not trusted' apk.out || {
            cat apk.out >&2; die "$label: expected signature rejection"
        }
        if apk --root "$root" --no-network --repositories-file /dev/null info -e "$pkg" >/dev/null 2>&1; then
            die "$label: rejected package was installed"
        fi
        if apk --keys-dir "/drill/pins-$pins" verify "/drill/repo-$signer/$arch/$pkg-1.0.0-r0.apk" >apk.out 2>&1; then
            die "$label: wrong-key package signature accepted"
        fi
        grep -Eiq 'untrusted|signature|not trusted' apk.out || { cat apk.out >&2; die "$label: not a signature rejection"; }
    fi
    ok "$label: ${expected}"
}
apk_case old old yes
apk_case old new no
apk_case both old yes
apk_case both new yes
apk_case new old no
apk_case new new yes
ok "disposable ISO and APK rotation drill complete"
DRILL
) || rc=$?
printf '%s\n' "$out"
if [ "$rc" -ne 0 ]; then
    echo "FAIL - key rotation container exited $rc" >&2
    exit 1
fi
[ "$(printf '%s\n' "$out" | tail -n 1)" = 'ok   - disposable ISO and APK rotation drill complete' ] || {
    echo 'FAIL - key rotation drill did not report completion' >&2
    exit 1
}
