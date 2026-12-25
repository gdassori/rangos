#!/bin/sh
# T09.1 end-to-end: the Done-check of os-verify, run through the built binary on files
# signed by the real `minisign` (an implementation independent of the verifier), with
# hashes from `sha256sum`.
#
# Builds out/bin/os-verify with `./build.sh os-verify`, which runs the unit tests first;
# OS_VERIFY=<path> uses that binary instead and says that the unit tests did not run.
# Needs docker: the build and minisign both run in alpine:$ALPINE_BRANCH, nothing is
# installed on the host. The keys are made here on every run, without a password, in a
# temporary directory that is removed at the end; no key is ever on a command line.
#
# The time and the stored anti-rollback state are given to os-verify (--now, --state-dir),
# so the result does not depend on the clock or on the machine.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
. "$ROOT/recipe.conf"
IMAGE=alpine:${ALPINE_BRANCH#v}
NOW=2026-12-25T00:00:00Z

fail=0
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*"; fail=1; }
command -v docker >/dev/null || { echo "FAIL - docker not found: os-verify cannot be built or tested here"; exit 1; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

if [ -n "${OS_VERIFY:-}" ]; then
  echo "NOT VERIFIED - the unit tests: OS_VERIFY=$OS_VERIFY was given, ./build.sh os-verify did not run"
else
  if ! (cd "$ROOT" && ./build.sh os-verify) > "$work/build.log" 2>&1; then
    cat "$work/build.log"
    echo "FAIL - ./build.sh os-verify (unit tests or build)"
    exit 1
  fi
  passed=$(sed -n 's/^test result: ok\. \([0-9][0-9]*\) passed; 0 failed.*/\1/p' "$work/build.log" | head -n 1)
  if [ "${passed:-0}" -ge 7 ]; then
    ok "./build.sh os-verify: $passed unit tests passed, out/bin/os-verify built"
  else
    cat "$work/build.log"
    bad "./build.sh os-verify: could not read a count of at least 7 passed unit tests from its output"
  fi
  OS_VERIFY=$ROOT/out/bin/os-verify
fi
[ -x "$OS_VERIFY" ] || { echo "FAIL - $OS_VERIFY not found"; exit 1; }
cp "$OS_VERIFY" "$work/os-verify"

# alpine <script>: run <script> in the work directory inside the container, with minisign.
alpine() {
  docker run --rm -e ID="$PRODUCT_ID" -e NOW="$NOW" -v "$work":/w -w /w "$IMAGE" sh -c "
    apk add --no-cache minisign >/dev/null 2>&1 || { echo 'apk add minisign failed'; exit 1; }
    $1
    rc=\$?; chown -R $(id -u):$(id -g) /w; exit \$rc"
}

# Three key pairs: the root, a release key the trust bundle lists, and a stranger.
alpine 'for k in root release stranger; do minisign -G -W -p $k.pub -s $k.key >/dev/null || exit 1; done' \
  || { echo "FAIL - minisign could not make the test keys"; exit 1; }
key_id() { sed -n '1s/.*minisign public key //p' "$work/$1.pub"; }
key_b64() { sed -n 2p "$work/$1.pub"; }

iso=$PRODUCT_ID-base-1.2.3.iso
head -c 100000 /dev/urandom > "$work/$iso"
iso_sha=$(sha256sum "$work/$iso" | cut -d' ' -f1)
iso_size=$(wc -c < "$work/$iso" | tr -d ' ')

# bundle <file> <epoch>
bundle() {
  cat > "$work/$1" <<EOF
{ "schema": 1, "product": "$PRODUCT_ID", "epoch": $2, "valid_until": "2027-12-01T00:00:00Z",
  "keys": [ { "id": "$(key_id release)", "public_key": "$(key_b64 release)", "not_after": "2027-03-01T00:00:00Z" } ],
  "revoked": [] }
EOF
}
# manifest <file> <rollback_index> <valid_until> <trust_epoch>
manifest() {
  cat > "$work/$1" <<EOF
{ "schema": 1, "product": "$PRODUCT_ID", "channel": "stable", "version": "1.2.3",
  "released": "2026-12-20T00:00:00Z", "rollback_index": $2, "min_rollback_index": 4,
  "valid_until": "$3", "trust_epoch": $4,
  "variants": [ { "name": "base",
    "iso": { "name": "$iso", "size": $iso_size, "sha256": "$iso_sha", "urls": ["https://example.org/$iso"] } } ] }
EOF
}
bundle trust.json 3
manifest good.json 7 2027-01-25T00:00:00Z 3
manifest expired.json 7 2026-12-24T00:00:00Z 3
manifest rollback-low.json 4 2027-01-25T00:00:00Z 3
manifest epoch-high.json 7 2027-01-25T00:00:00Z 4
mkdir "$work/state" "$work/state-epoch4" "$work/edited"
echo 5 > "$work/state/rollback-floor"
echo 3 > "$work/state/trust-epoch"
echo 4 > "$work/state-epoch4/trust-epoch"

# Sign. Then, still in the container, the command exactly as the Done-check writes it, with
# every path a default: the product id comes from /etc/os-release, the key and the bundle
# from /etc/<id>/trust, the state from /var/lib/<id>/os-verify. Only the time is given.
alpine '
  minisign -S -s root.key -m trust.json >/dev/null || exit 1
  for m in good expired rollback-low epoch-high; do minisign -S -s release.key -m $m.json >/dev/null || exit 1; done
  minisign -S -s stranger.key -m good.json -x good.stranger.minisig >/dev/null || exit 1
  printf "NAME=test\nID=%s\n" "$ID" > /etc/os-release
  mkdir -p "/etc/$ID/trust" && cp root.pub trust.json trust.json.minisig "/etc/$ID/trust/" || exit 1
  ./os-verify --now "$NOW" --record good.json good.json.minisig > default.out 2>&1; echo $? > default.rc
  cat "/var/lib/$ID/os-verify/rollback-floor" "/var/lib/$ID/os-verify/trust-epoch" > default.state 2>&1
  ./os-verify --now "$NOW" rollback-low.json rollback-low.json.minisig > default-low.out 2>&1; echo $? > default-low.rc
  exit 0' || { echo "FAIL - minisign could not sign the test files"; exit 1; }
rm -f "$work"/*.key

# The edited file: the good manifest with one digit changed, under the good signature.
sed 's/"rollback_index": 7/"rollback_index": 9/' "$work/good.json" > "$work/edited/good.json"
cmp -s "$work/good.json" "$work/edited/good.json" && bad "the edited manifest is identical to the good one"
# The hash mismatch: the artifact with its first byte changed, same name and size.
{ printf X; tail -c +2 "$work/$iso"; } > "$work/edited/$iso"
[ "$(head -c 1 "$work/$iso")" = X ] && { printf Y; tail -c +2 "$work/$iso"; } > "$work/edited/$iso"

# check <name> <wanted exit status> <text the output must contain> <os-verify arguments...>
check() {
  name=$1 want_rc=$2 want=$3
  shift 3
  out=$("$OS_VERIFY" --root-key "${ROOTKEY:-$work/root.pub}" --trust "$work/trust.json" --state-dir "${STATE:-$work/state}" \
    --product "$PRODUCT_ID" --now "$NOW" "$@" 2>&1)
  rc=$?
  if [ "$rc" -eq "$want_rc" ] && printf '%s\n' "$out" | grep -qF -- "$want"; then
    ok "$name: exit $rc: $(printf '%s\n' "$out" | head -n 1)"
  else
    bad "$name: exit $rc, wanted $want_rc with '$want': $out"
  fi
}
cd "$work" || exit 1

check "good file" 0 "ok: $PRODUCT_ID stable 1.2.3: rollback_index 7, signed by key $(key_id release)" \
  --channel stable --file "$iso" good.json good.json.minisig
check "wrong key (signed by a key the trust bundle does not list)" 1 "FAIL: untrusted-key: manifest is signed by key $(key_id stranger)" \
  good.json good.stranger.minisig
ROOTKEY=$work/stranger.pub check "wrong key (another root key)" 1 "FAIL: untrusted-key: trust bundle is signed by key $(key_id root)" \
  good.json good.json.minisig
check "edited file" 1 "FAIL: bad-signature: manifest" edited/good.json good.json.minisig
check "expired valid_until" 1 "FAIL: expired: manifest valid_until 2026-12-24T00:00:00Z" expired.json expired.json.minisig
check "lower rollback_index" 1 "FAIL: rollback: manifest rollback_index 4 is below the floor recorded here, 5" \
  rollback-low.json rollback-low.json.minisig
STATE=$work/state-epoch4 check "lower trust_epoch (bundle older than the epoch recorded here)" 1 \
  "FAIL: trust-epoch: trust bundle epoch 3 is below the highest epoch recorded here, 4" good.json good.json.minisig
check "lower trust_epoch (bundle older than the manifest needs)" 1 "FAIL: trust-epoch: manifest needs trust_epoch 4" \
  epoch-high.json epoch-high.json.minisig
check "hash mismatch" 1 "FAIL: hash-mismatch: $iso: sha256 is $(sha256sum "edited/$iso" | cut -d' ' -f1), the manifest says $iso_sha" \
  --file "edited/$iso" good.json good.json.minisig
check "trust bundle alone" 0 "ok: trust bundle of $PRODUCT_ID: epoch 3, 1 key(s)" --bundle-only
check "line form (--print) carries the size and hash sha256sum gave" 0 "artifact=base iso $iso $iso_size $iso_sha -" \
  --print good.json good.json.minisig

# The run with default paths made inside the container above.
if [ "$(cat default.rc 2>/dev/null)" = 0 ] && grep -q "^ok: $PRODUCT_ID stable 1.2.3: " default.out \
  && [ "$(tr '\n' ' ' < default.state)" = "4 3 " ]; then
  ok "default paths from the ID of /etc/os-release, --record: exit 0, floor 4 and epoch 3 stored: $(head -n 1 default.out)"
else
  bad "default paths: exit $(cat default.rc 2>&1), state '$(tr '\n' ' ' < default.state 2>&1)': $(cat default.out 2>&1)"
fi
if [ "$(cat default-low.rc 2>/dev/null)" = 0 ] && grep -q "rollback_index 4" default-low.out; then
  ok "the recorded floor (4) still accepts rollback_index 4: $(head -n 1 default-low.out)"
else
  bad "after --record: exit $(cat default-low.rc 2>&1): $(cat default-low.out 2>&1)"
fi
exit $fail
