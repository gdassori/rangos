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
#
# Also here: the build step of build.sh fails cleanly and never leaves an earlier binary
# (checked first, with stand-ins, before the build is relied on); --record prints nothing
# when the state cannot be stored; two processes that record at once keep the higher floor.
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

# The build step itself, before it is relied on: `os_verify` of build.sh runs where the
# shell's errexit is off (`os_verify || rc=$?`), so a failing step must stop it by hand, and
# no failure may leave the binary of an earlier build for the checks below to pass on. The
# function is taken out of build.sh and run here with stand-ins for its commands; <failing>
# is the one that fails.
# build_step <failing command, or none> <wanted: fail|pass>
build_step() {
  fx=$work/step-$1
  mkdir -p "$fx/bin" "$fx/verify" "$fx/out/bin"
  sed -n '/^os_verify() {$/,/^}$/p' "$ROOT/build.sh" > "$fx/fn.sh"
  [ -s "$fx/fn.sh" ] || { bad "build step: no os_verify() found in build.sh"; return; }
  # install_tools is a function of build.sh (the toolchain of recipe/tools.lock, T02.2):
  # here it is a command like the others, so that it can fail too.
  for c in install_tools cargo install; do printf '#!/bin/sh\nexit 0\n' > "$fx/bin/$c"; done
  # The stand-in for install writes its last argument, as the real one does.
  printf '#!/bin/sh\nfor a; do :; done\necho new > "$a"\n' > "$fx/bin/install"
  [ "$1" = none ] || printf '#!/bin/sh\nexit 1\n' > "$fx/bin/$1"
  chmod +x "$fx/bin"/*
  echo stale > "$fx/out/bin/os-verify"
  out=$(cd "$fx" && PATH="$fx/bin:$PATH" sh -c '. ./fn.sh; rc=0; os_verify || rc=$?; exit $rc' 2>&1)
  rc=$?
  have=$(cat "$fx/out/bin/os-verify" 2>/dev/null || echo none)
  if [ "$2" = pass ]; then
    if [ "$rc" -eq 0 ] && [ "$have" = new ] && [ ! -e "$fx/out/bin/os-verify.new" ] && printf %s "$out" | grep -q '^built '; then
      ok "build step, every command works: exit 0, the new binary is in place"
    else
      bad "build step, every command works: exit $rc, out/bin/os-verify is '$have': $out"
    fi
  elif [ "$rc" -ne 0 ] && [ "$have" = none ] && [ ! -e "$fx/out/bin/os-verify.new" ] && ! printf %s "$out" | grep -q built; then
    ok "build step, '$1' fails: exit $rc, no 'built' line, the earlier binary is gone and nothing replaces it"
  else
    bad "build step, '$1' fails: exit $rc, out/bin/os-verify is '$have': $out"
  fi
}
build_step none pass
for c in install_tools cargo mkdir install mv; do build_step "$c" fail; done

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
# manifest <file> <rollback_index> <valid_until> <trust_epoch> [<min_rollback_index>, default 4]
manifest() {
  cat > "$work/$1" <<EOF
{ "schema": 1, "product": "$PRODUCT_ID", "channel": "stable", "version": "1.2.3",
  "released": "2026-12-20T00:00:00Z", "rollback_index": $2, "min_rollback_index": ${5:-4},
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
manifest floor-low.json 7 2027-01-25T00:00:00Z 3 2
mkdir "$work/state" "$work/state-epoch4" "$work/edited"
echo 5 > "$work/state/rollback-floor"
echo 3 > "$work/state/trust-epoch"
echo 4 > "$work/state-epoch4/trust-epoch"

# Sign. Then, still in the container, the command exactly as the Done-check writes it, with
# every path a default: the product id comes from /etc/os-release, the key and the bundle
# from /etc/<id>/trust, the state from /var/lib/<id>/os-verify. Only the time is given.
alpine '
  minisign -S -s root.key -m trust.json >/dev/null || exit 1
  for m in good expired rollback-low epoch-high floor-low; do minisign -S -s release.key -m $m.json >/dev/null || exit 1; done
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

# --record: nothing on standard output before the state is stored. A state directory whose
# lock file cannot be opened for writing (it is a directory, which stops root too), then,
# where the mode stops this user, a read-only one.
mkdir -p blocked/lock readonly
chmod 555 readonly
record_fails() {
  out=$("$OS_VERIFY" --root-key root.pub --trust trust.json --state-dir "$1" --product "$PRODUCT_ID" --now "$NOW" \
    --record $2 good.json good.json.minisig 2> record.err)
  rc=$?
  if [ "$rc" -eq 2 ] && [ -z "$out" ] && grep -q '^os-verify: cannot record the state: ' record.err; then
    ok "--record $2 with $1 state directory: exit 2, nothing on standard output: $(head -n 1 record.err)"
  else
    bad "--record $2 with $1 state directory: exit $rc, standard output '$out': $(cat record.err)"
  fi
}
record_fails blocked ""
record_fails blocked --print
if touch readonly/probe 2>/dev/null; then
  echo "NOT VERIFIED - --record with a read-only state directory: this user can write to it anyway (root)"
else
  record_fails readonly ""
  record_fails readonly --print
fi

# Two os-verify processes that record at once, one manifest with a floor of 4 and one with
# a floor of 2, on a fresh state directory each round: the higher floor must be what is
# stored, whichever process finishes last. (The unit tests force the overlap with threads
# and a barrier; here the processes are real and the overlap is up to the scheduler.)
rounds=25 lost=0
for i in $(seq 1 $rounds); do
  for m in good floor-low; do
    "$OS_VERIFY" --root-key root.pub --trust trust.json --state-dir "race-$i" --product "$PRODUCT_ID" --now "$NOW" \
      --record "$m.json" "$m.json.minisig" > "race-$i-$m.out" 2>&1 &
  done
  wait
  [ "$(cat "race-$i/rollback-floor" 2>&1)" = 4 ] && [ "$(cat "race-$i/trust-epoch" 2>&1)" = 3 ] \
    && grep -q '^ok: ' "race-$i-good.out" && grep -q '^ok: ' "race-$i-floor-low.out" || lost=$((lost + 1))
done
if [ "$lost" -eq 0 ]; then
  ok "$rounds rounds of two --record processes started together: both exit ok, floor 4 and epoch 3 stored every time"
else
  bad "$lost of $rounds rounds of two --record processes: the stored state is not floor 4, epoch 3 (see race-*/)"
fi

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
