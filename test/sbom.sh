#!/bin/sh
# T09.3 end-to-end: the SBOM of the image (D09.9). Needs `./build.sh all` first (it leaves
# out/<PRODUCT_ID>.cdx.json, out/rootfs and out/local.lock), docker and python3 (3.11 or
# newer); no network. Run it without SOURCE_DATE_EPOCH in the environment (it is unset below).
#
# Checks, each printed as an "ok"/"FAIL" line:
#   - `./build.sh all` wrote out/<id>.cdx.json; `./build.sh sbom` writes it again, and so
#     does scripts/sbom on the host: all generations are byte-identical;
#   - the only timestamp is SOURCE_DATE_EPOCH, when set (also through build.sh);
#   - the product name, version and id come from the recipe (a changed copy changes them);
#   - the generator refuses a package with no SHA-256 or another version in the lock files;
#   - the document is written whole or not at all: a run that cannot write it (the path is
#     a directory, the copy or the rename fails, the copy is short, the directory cannot be
#     made) exits non-zero, does not say "wrote", leaves nothing behind and does not touch a
#     document that was already there;
#   - the document is valid against the official CycloneDX 1.5 JSON schema, and documents
#     broken on purpose are not. The schema files are in test/schema/cyclonedx-1.5 (its
#     README.md names the source and the licence), unchanged from upstream and checked here
#     against their SHA-256; nothing is fetched. The validator is test/cdx-validate.py; it
#     must take a timestamp for a date-time only if the date and the time exist (RFC 3339);
#   - content, test/sbom-check.py: every package of `apk info -v` is a component with a
#     SHA-256, the component count is that list plus the crates of the Cargo lock files,
#     the packages the recipe asks for and the kernel are there with a purl.
# `apk info -v` is the image's own apk run on out/rootfs (chroot in a container), and with
# /dev/kvm also in the booted image (test/run.sh): the two lists must be the same.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT" || exit 1
. ./recipe.conf
unset SOURCE_DATE_EPOCH

BOM=out/$PRODUCT_ID.cdx.json
work=out/test/sbom
schemad=test/schema/cyclonedx-1.5
# The upstream files' SHA-256 (CycloneDX/specification, tag 1.5; see the README.md there).
SCHEMA_FILES="bom-1.5.schema.json:067f7824b08653839ea050ae9e09ca48375eadc2652b0e2a299476e7db90335b
spdx.schema.json:4f6e2b05c05d26a4f2dc5879fbc2fca94b0a28db46289d0c51345621b71cfbfc"

fail=0
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*"; fail=1; }

[ -s "$BOM" ] || { echo "FAIL - no $BOM: run ./build.sh all first"; exit 1; }
rm -rf "$work"; mkdir -p "$work"
cp "$BOM" "$work/from-all.cdx.json"
ok "./build.sh all left $BOM"
# Whatever happens below, out/ keeps the document `./build.sh all` wrote.
trap 'cp "$work/from-all.cdx.json" "$BOM"' EXIT

# --- generations are byte-identical -------------------------------------------------------
rm -f "$BOM"
if ./build.sh sbom > "$work/build-sbom.log" 2>&1 && [ -s "$BOM" ]; then
  ok "./build.sh sbom exits 0 and writes $BOM ($(tail -n1 "$work/build-sbom.log"))"
else
  bad "./build.sh sbom did not write $BOM"; cat "$work/build-sbom.log"
fi
cmp -s "$BOM" "$work/from-all.cdx.json" && ok "./build.sh sbom and ./build.sh all: byte-identical" \
  || bad "./build.sh sbom wrote other bytes than ./build.sh all"
for n in 1 2; do
  scripts/sbom out/rootfs "$work/host-$n.cdx.json" > /dev/null || bad "scripts/sbom failed on the host (run $n)"
done
cmp -s "$work/host-1.cdx.json" "$work/host-2.cdx.json" && cmp -s "$work/host-1.cdx.json" "$work/from-all.cdx.json" \
  && ok "scripts/sbom twice on the host: byte-identical, and identical to the build's ($(sha256sum "$BOM" | cut -c1-16)...)" \
  || bad "scripts/sbom on the host wrote other bytes"

# --- SOURCE_DATE_EPOCH is the only timestamp ----------------------------------------------
grep -q '"timestamp"' "$work/from-all.cdx.json" && bad "a timestamp without SOURCE_DATE_EPOCH" \
  || ok "no timestamp without SOURCE_DATE_EPOCH"
SOURCE_DATE_EPOCH=1700000000 scripts/sbom out/rootfs "$work/epoch.cdx.json" > /dev/null \
  || bad "scripts/sbom failed with SOURCE_DATE_EPOCH"
# Exactly two lines differ: the timestamp (added) and the serial number (derived from it).
if [ "$(diff "$work/from-all.cdx.json" "$work/epoch.cdx.json" | grep -c '^[<>]')" -eq 3 ] \
  && diff "$work/from-all.cdx.json" "$work/epoch.cdx.json" | grep -q '^> *"timestamp": "2023-11-14T22:13:20Z",$' \
  && [ "$(diff "$work/from-all.cdx.json" "$work/epoch.cdx.json" | grep -c serialNumber)" -eq 2 ]; then
  ok "SOURCE_DATE_EPOCH=1700000000 adds the timestamp 2023-11-14T22:13:20Z and changes the serial number, nothing else"
else
  bad "SOURCE_DATE_EPOCH changes something else than the timestamp and the serial number"
  diff "$work/from-all.cdx.json" "$work/epoch.cdx.json" | cut -c1-200
fi
if SOURCE_DATE_EPOCH=1700000000 ./build.sh sbom > "$work/build-sbom-epoch.log" 2>&1 \
  && cmp -s "$BOM" "$work/epoch.cdx.json"; then
  ok "SOURCE_DATE_EPOCH reaches ./build.sh sbom: byte-identical to the host's"
else
  bad "SOURCE_DATE_EPOCH=1700000000 ./build.sh sbom differs from the host's"; cat "$work/build-sbom-epoch.log"
fi
cp "$work/from-all.cdx.json" "$BOM"

# --- the generator refuses inputs that do not agree ---------------------------------------
# refuse <name> <variable>=<file>: scripts/sbom must exit non-zero and write nothing.
refuse() {
  rm -f "$work/refused.cdx.json"
  if env "$2" scripts/sbom out/rootfs "$work/refused.cdx.json" > "$work/refused.log" 2>&1; then
    bad "$1: scripts/sbom exited 0"
  elif [ -e "$work/refused.cdx.json" ]; then
    bad "$1: scripts/sbom failed but wrote a document"
  else
    ok "$1: refused ($(head -n1 "$work/refused.log"))"
  fi
}
lock=${LOCK_FILE:-recipe.lock}
grep -v '^busybox ' "$lock" > "$work/missing.lock"
refuse "installed package with no SHA-256 in the lock file" "LOCK_FILE=$work/missing.lock"
sed 's/^\(busybox\) [^ ]* /\1 0.0.0-r0 /' "$lock" > "$work/version.lock"
refuse "installed version differs from the locked one" "LOCK_FILE=$work/version.lock"
{ cat "$lock"; echo "no-such-package 1.0-r0 $(printf x | sha256sum | cut -d' ' -f1)"; } > "$work/extra.lock"
refuse "locked package that is not installed" "LOCK_FILE=$work/extra.lock"
refuse "no local lock file" "LOCAL_LOCK=$work/absent.lock"

# --- the document is written whole or not at all ------------------------------------------
# A run that cannot write its output must say so: non-zero exit, no "wrote" line, nothing
# left behind in the output directory, and a document that was already there untouched.
# scripts/sbom puts the document in place with cp and mv; a stand-in for one of them, first
# on PATH, makes that step fail (this works as root too, where file modes stop nothing).
good=$work/host-1.cdx.json
wd=$work/write
# stand_in <name> <tool> <script body>
stand_in() {
  mkdir -p "$wd/stand-in/$1"
  printf '#!/bin/sh\n%s\n' "$3" > "$wd/stand-in/$1/$2"; chmod +x "$wd/stand-in/$1/$2"
}
stand_in cp-fails cp 'exit 1'
stand_in mv-fails mv 'exit 1'
# A cp that reports success after writing the first 100 bytes only (a full disk, in effect).
stand_in cp-short cp 'for a; do case $a in -*) ;; *) [ -n "${src:-}" ] || src=$a; dst=$a ;; esac; done
head -c 100 "$src" > "$dst"'
# snap <dir>: every path below <dir> and the SHA-256 of every file.
snap() { (cd "$1" && find . | LC_ALL=C sort && find . -type f | LC_ALL=C sort | xargs sha256sum) 2>&1; }
# must_not_write <what> <dir to watch> <output path> <stand-in name, or -> [<variable>=<value>]
must_not_write() {
  mnw_before=$(snap "$2")
  mnw_path=$PATH; [ "$4" = - ] || mnw_path=$ROOT/$wd/stand-in/$4:$PATH
  env PATH="$mnw_path" "${5:-MNW_UNUSED=}" scripts/sbom out/rootfs "$3" > "$wd/run.log" 2>&1; mnw_rc=$?
  mnw_wrong=
  [ "$mnw_rc" -ne 0 ] || mnw_wrong="$mnw_wrong exit 0;"
  ! grep -q '^wrote' "$wd/run.log" || mnw_wrong="$mnw_wrong says \"$(grep '^wrote' "$wd/run.log" | cut -c1-60)\";"
  [ "$(snap "$2")" = "$mnw_before" ] || mnw_wrong="$mnw_wrong the output directory changed: $(cd "$2" && find . | LC_ALL=C sort | tr '\n' ' ');"
  if [ -z "$mnw_wrong" ]; then
    ok "$1: exit $mnw_rc, no \"wrote\", nothing changed ($(tail -n1 "$wd/run.log" | cut -c1-90))"
  else
    bad "$1:$mnw_wrong"
  fi
}
mkdir -p "$wd/dir/target.json"
must_not_write "the output path is an existing directory" "$wd/dir" "$wd/dir/target.json" -
for s in cp-fails mv-fails cp-short; do
  mkdir -p "$wd/$s"; cp "$good" "$wd/$s/target.json"
  must_not_write "write failure ($s first on PATH) over a document already there" "$wd/$s" "$wd/$s/target.json" "$s"
done
mkdir -p "$wd/below"; echo "a regular file" > "$wd/below/file"
must_not_write "the output directory cannot be created (below a regular file)" "$wd/below" "$wd/below/file/target.json" -
# What file modes stop, for a user they do stop (CI's; not root).
if [ "$(id -u)" -ne 0 ]; then
  mkdir -p "$wd/mode"; echo old > "$wd/mode/target.json.tmp"; chmod 0400 "$wd/mode/target.json.tmp"
  if scripts/sbom out/rootfs "$wd/mode/target.json" > "$wd/run.log" 2>&1 && cmp -s "$good" "$wd/mode/target.json" \
    && [ "$(cat "$wd/mode/target.json.tmp")" = old ]; then
    ok "a mode-0400 target.json.tmp left in the output directory is not in the way"
  else
    bad "with a mode-0400 target.json.tmp in the output directory: $(tail -n1 "$wd/run.log")"
  fi
  mkdir -p "$wd/readonly"; cp "$good" "$wd/readonly/target.json"; chmod 555 "$wd/readonly"
  must_not_write "the output directory is not writable, over a document already there" "$wd/readonly" "$wd/readonly/target.json" -
  chmod 755 "$wd/readonly"
  mkdir -p "$wd/ws" "$wd/unread"
  printf 'version = 4\n\n[[package]]\nname = "unreadable"\nversion = "0.1.0"\n' > "$wd/ws/Cargo.lock"
  printf '[package]\nname = "unreadable"\nversion = "0.1.0"\nlicense = "MIT"\n' > "$wd/ws/Cargo.toml"
  chmod 000 "$wd/ws/Cargo.toml"
  must_not_write "a Cargo.toml that cannot be read" "$wd/unread" "$wd/unread/target.json" - "CARGO_LOCKS=$wd/ws/Cargo.lock"
  chmod 644 "$wd/ws/Cargo.toml"
else
  echo "note - running as root: the three checks that need file modes to stop the user are not run (CI runs them)"
fi
# A good run: a leftover <output>.tmp (here a directory) is not in the way, an older
# document is replaced, and nothing but the document is left.
mkdir -p "$wd/over/target.json.tmp"; echo stale > "$wd/over/target.json"
if scripts/sbom out/rootfs "$wd/over/target.json" > "$wd/run.log" 2>&1 && grep -q '^wrote' "$wd/run.log" \
  && cmp -s "$good" "$wd/over/target.json" \
  && [ "$(cd "$wd/over" && find . | LC_ALL=C sort | tr '\n' ' ')" = ". ./target.json ./target.json.tmp " ]; then
  ok "an older document is replaced, a leftover target.json.tmp is not in the way and not touched"
else
  bad "replacing a document next to a leftover target.json.tmp: $(tail -n1 "$wd/run.log"); $(cd "$wd/over" && find . | LC_ALL=C sort | tr '\n' ' ')"
fi
# A new output directory is created; the document has the mode of any new file there.
if scripts/sbom out/rootfs "$wd/new/sub/target.json" > "$wd/run.log" 2>&1 && cmp -s "$good" "$wd/new/sub/target.json" \
  && [ "$(ls -A "$wd/new/sub")" = target.json ] && : > "$wd/new/plain" \
  && [ "$(stat -c %a "$wd/new/sub/target.json")" = "$(stat -c %a "$wd/new/plain")" ]; then
  ok "a new output directory is created, with the document alone in it, mode $(stat -c %a "$wd/new/sub/target.json")"
else
  bad "writing into a new directory: $(tail -n1 "$wd/run.log"); $(ls -lA "$wd/new/sub" 2>&1 | tr '\n' ' ')"
fi

# --- a fixture: what the image does not have today ------------------------------------------
# A package name and a crate version that need percent-encoding in a purl, text that needs
# escaping in JSON, a firmware package, a registry crate with a checksum, and one crate
# locked by two workspaces. Validated against the schema further down.
fx=$work/fixture
mkdir -p "$fx/rootfs/lib/apk/db" "$fx/ws1" "$fx/ws2"
sum_a=$(printf a | sha256sum | cut -d' ' -f1); sum_b=$(printf b | sha256sum | cut -d' ' -f1)
printf 'C:Q1x=\nP:libfoo++\nV:1.2_rc3-r0\nA:x86_64\nT:A "quoted" back\\slash\tand a tab\nU:https://example.org/foo\nL:MIT AND (BSD-2-Clause OR ISC)\no:foo\nF:usr\nR:x\n\nC:Q1y=\nP:linux-firmware-other\nV:20260101-r0\nA:noarch\nT:firmware\nL:custom\no:linux-firmware\n' \
  > "$fx/rootfs/lib/apk/db/installed"
echo "libfoo++ 1.2_rc3-r0 $sum_a" > "$fx/alpine.lock"
echo "linux-firmware-other 20260101-r0 $sum_b" > "$fx/local.lock"
cat > "$fx/ws1/Cargo.lock" <<EOF
version = 4

[[package]]
name = "fixture-app"
version = "0.1.0"
dependencies = [
 "wasi",
]

[[package]]
name = "wasi"
version = "0.11.0+wasi-snapshot-preview1"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "$sum_a"
EOF
printf '[package]\nname = "fixture-app"\nversion = "0.1.0"\nlicense = "MIT OR Apache-2.0"\n' > "$fx/ws1/Cargo.toml"
{ echo '[[package]]'; sed -n '/^name = "wasi"/,$p' "$fx/ws1/Cargo.lock"; } > "$fx/ws2/Cargo.lock"
if LOCK_FILE=$fx/alpine.lock LOCAL_LOCK=$fx/local.lock CARGO_LOCKS="$fx/ws1/Cargo.lock $fx/ws2/Cargo.lock" \
  scripts/sbom "$fx/rootfs" "$fx/fixture.cdx.json" > "$fx/sbom.log" 2>&1 \
  && python3 - "$fx/fixture.cdx.json" "$PRODUCT_ID" "$sum_a" "$sum_b" "${ALPINE_BRANCH#v}" <<'EOF'
import json, sys
bom = json.load(open(sys.argv[1], encoding="utf-8"))
pid, sum_a, sum_b = sys.argv[2:5]
c = {x["name"]: x for x in bom["components"]}
assert len(bom["components"]) == 4, [x["bom-ref"] for x in bom["components"]]
foo = c["libfoo++"]
assert foo["purl"] == "pkg:apk/alpine/libfoo%2B%2B@1.2_rc3-r0?arch=x86_64&distro=alpine-" + sys.argv[5], foo["purl"]
assert foo["description"] == 'A "quoted" back\\slash\tand a tab', foo["description"]
assert foo["licenses"] == [{"expression": "MIT AND (BSD-2-Clause OR ISC)"}], foo["licenses"]
assert foo["hashes"] == [{"alg": "SHA-256", "content": sum_a}] and foo["type"] == "library"
assert foo["properties"] == [{"name": pid + ":apk:origin", "value": "foo"}], foo["properties"]
fw = c["linux-firmware-other"]
assert fw["type"] == "firmware" and fw["purl"] == f"pkg:apk/{pid}/linux-firmware-other@20260101-r0?arch=noarch", fw
assert fw["hashes"][0]["content"] == sum_b
wasi = c["wasi"]
assert wasi["purl"] == "pkg:cargo/wasi@0.11.0%2Bwasi-snapshot-preview1", wasi["purl"]
assert wasi["hashes"] == [{"alg": "SHA-256", "content": sum_a}] and "licenses" not in wasi, wasi
assert wasi["properties"][0]["value"] == "registry+https://github.com/rust-lang/crates.io-index"
app = c["fixture-app"]
assert app["licenses"] == [{"expression": "MIT OR Apache-2.0"}] and "hashes" not in app, app
assert "kernel-release" not in json.dumps(bom)
EOF
then
  ok "fixture: purl encoding, JSON escaping, firmware type, registry crate checksum, one crate in two lock files"
else
  bad "fixture document is not what it should be"; cat "$fx/sbom.log"
fi

# --- schema ---------------------------------------------------------------------------------
# The schema files in the repository are the upstream ones, byte for byte: nothing is fetched.
schema_ok=1
for entry in $SCHEMA_FILES; do
  name=${entry%%:*}; want=${entry#*:}
  if [ "$(sha256sum "$schemad/$name" 2>/dev/null | cut -d' ' -f1)" != "$want" ]; then
    schema_ok=0; bad "$schemad/$name does not have the pinned SHA-256 $want"
  fi
done
if [ "$schema_ok" = 1 ]; then
  ok "CycloneDX 1.5 schema files in $schemad match their pinned SHA-256"
  for doc in "$BOM" "$work/epoch.cdx.json" "$fx/fixture.cdx.json"; do
    out=$(python3 test/cdx-validate.py "$schemad" "$doc" 2>&1) && ok "$out" || { bad "$doc is not valid:"; echo "$out" | head -n 20; }
  done
  # The validator must reject broken documents (exit 1: invalid; 2 would be a validator
  # problem). Each sed expression breaks one rule of the schema.
  n=0
  while IFS='|' read -r what expr; do
    n=$((n + 1))
    sed "$expr" "$BOM" > "$work/broken-$n.json"
    if cmp -s "$BOM" "$work/broken-$n.json"; then bad "broken document $n ($what): the edit changed nothing"; continue; fi
    python3 test/cdx-validate.py "$schemad" "$work/broken-$n.json" > "$work/broken-$n.log" 2>&1; rc=$?
    if [ "$rc" -eq 1 ]; then ok "rejected by the schema: $what ($(head -n1 "$work/broken-$n.log" | cut -c15-110))"
    else bad "not rejected by the schema (exit $rc): $what"; fi
  done <<'EOF'
bomFormat is not CycloneDX|s#"bomFormat": "CycloneDX"#"bomFormat": "Other"#
document version 0|s#^  "version": 1,#  "version": 0,#
unknown top-level property|s#^  "version": 1,#  "version": 1, "extra": true,#
serial number is not a UUID|s#"urn:uuid:#"urn:uuid:x#
component without a type|s#{"type": "library", "bom-ref": "pkg:apk/#{"bom-ref": "pkg:apk/#
component type outside the enumeration|s#{"type": "library", "bom-ref": "pkg:cargo/#{"type": "crate", "bom-ref": "pkg:cargo/#
hash algorithm outside the enumeration|s#"alg": "SHA-256"#"alg": "SHA-257"#
hash content that is not a digest|s#"content": "[0-9a-f]*"#"content": "abc"#
two licence expressions on one component|s#"licenses": \[{"expression": "MIT"}\]#"licenses": [{"expression": "MIT"}, {"expression": "ISC"}]#
external reference without a url|s#{"type": "website", "url": "[^"]*"}#{"type": "website"}#
property value that is not a string|s#\("name": "[^"]*:apk:origin", "value": \)"[^"]*"#\17#
metadata.component without a name|s#\("bom-ref": "[^"]*", \)"name": \("[^"]*", "version": "[^"]*"},\)$#\1"title": \2#
EOF
  # The same component twice (uniqueItems), which sed cannot write in one expression.
  awk '/"bom-ref": "pkg:cargo\// && !done { l = $0; sub(/,?$/, ",", l); print l; done = 1 } { print }' "$BOM" \
    > "$work/broken-dup.json"
  dupline=$(grep -n '"bom-ref": "pkg:cargo/' "$work/broken-dup.json" | head -n1 | cut -d: -f1)
  python3 test/cdx-validate.py "$schemad" "$work/broken-dup.json" > "$work/broken-dup.log" 2>&1; rc=$?
  if [ "$rc" -eq 1 ] && grep -q 'duplicate item' "$work/broken-dup.log"; then
    ok "rejected by the schema: the same component twice (line $dupline)"
  else
    bad "not rejected by the schema (exit $rc): the same component twice"; head -n 5 "$work/broken-dup.log"
  fi
  # A signature is described by a third schema file that is not in the repository: such a
  # document must be refused (exit 2), not passed without its signature being looked at.
  sed 's#^  "version": 1,#  "version": 1, "signature": {"algorithm": "ES256", "value": "x"},#' "$BOM" > "$work/signed.json"
  python3 test/cdx-validate.py "$schemad" "$work/signed.json" > "$work/signed.log" 2>&1; rc=$?
  if [ "$rc" -eq 2 ] && grep -q 'jsf-0.82.schema.json' "$work/signed.log"; then
    ok "a document with a signature is refused, not passed (exit 2: no signature schema here)"
  else
    bad "a document with a signature: exit $rc, wanted 2"; head -n 5 "$work/signed.log"
  fi
  # metadata.timestamp is a date-time (RFC 3339): the validator must accept every form the
  # RFC allows and reject dates and times that do not exist, not only wrong shapes.
  while read -r verdict value; do
    sed "s#\"timestamp\": \"[^\"]*\"#\"timestamp\": \"$value\"#" "$work/epoch.cdx.json" > "$work/timestamp.json"
    python3 test/cdx-validate.py "$schemad" "$work/timestamp.json" > "$work/timestamp.log" 2>&1; rc=$?
    if [ "$verdict" = valid ] && [ "$rc" -eq 0 ] && grep -qF "\"$value\"" "$work/timestamp.json"; then
      ok "date-time accepted: $value"
    elif [ "$verdict" = invalid ] && [ "$rc" -eq 1 ] \
      && [ "$(cat "$work/timestamp.log")" = "cdx-validate: /metadata/timestamp: not a date-time" ]; then
      ok "date-time rejected: $value"
    else
      bad "date-time $value: exit $rc, must be $verdict"
    fi
  done <<'EOF'
valid 2023-11-14T22:13:20Z
valid 2024-02-29T23:59:59Z
valid 2000-02-29T00:00:00Z
valid 2026-01-31T00:00:00.5Z
valid 2026-04-30T12:30:45.123456789Z
valid 2026-01-01T00:00:00+05:30
valid 2026-01-01T00:00:00-08:00
valid 2026-01-01T00:00:00-00:00
valid 2026-01-01T00:00:00+23:59
valid 2026-01-01t00:00:00z
valid 2016-12-31T23:59:60Z
valid 2016-12-31T15:59:60-08:00
valid 2017-01-01T05:29:60.25+05:30
invalid 2026-02-31T27:65:00Z
invalid 2026-13-01T00:00:00Z
invalid 2026-00-10T00:00:00Z
invalid 2026-01-00T00:00:00Z
invalid 2026-04-31T00:00:00Z
invalid 2025-02-29T12:00:00Z
invalid 1900-02-29T12:00:00Z
invalid 2026-01-01T24:00:00Z
invalid 2026-01-01T12:60:00Z
invalid 2026-01-01T12:00:61Z
invalid 2026-01-01T12:00:60Z
invalid 2026-06-15T23:59:60Z
invalid 2016-12-31T23:59:60-08:00
invalid 2026-01-01T00:00:00+24:00
invalid 2026-01-01T00:00:00+01:60
invalid 2026-01-01T00:00:00+0100
invalid 2026-01-01T00:00:00
invalid 2026-01-01T00:00:00.Z
invalid 2026-01-01 00:00:00Z
invalid 2026-01-01
EOF
fi

# --- the image's own package list ---------------------------------------------------------
if docker run --rm -v "$ROOT/out/rootfs":/r:ro "alpine:${ALPINE_BRANCH#v}" chroot /r /sbin/apk info -v \
  2>/dev/null | LC_ALL=C sort > "$work/apk-info.rootfs" && [ -s "$work/apk-info.rootfs" ]; then
  ok "\`apk info -v\` of out/rootfs (the image's own apk): $(wc -l < "$work/apk-info.rootfs") packages"
else
  bad "cannot run the image's apk on out/rootfs"
fi
if [ -e /dev/kvm ]; then
  test/run.sh 'apk info -v 2>/dev/null' | tr -d '\r' | sed '/^$/d' | LC_ALL=C sort > "$work/apk-info.booted"
  if [ -s "$work/apk-info.booted" ] && cmp -s "$work/apk-info.rootfs" "$work/apk-info.booted"; then
    ok "\`apk info -v\` in the booted image: the same $(wc -l < "$work/apk-info.booted") packages"
  else
    bad "\`apk info -v\` in the booted image differs from out/rootfs"
    diff "$work/apk-info.rootfs" "$work/apk-info.booted" | head -n 20
  fi
else
  echo "note - no /dev/kvm here: \`apk info -v\` in the booted image not compared (CI does it)"
fi

# --- content ----------------------------------------------------------------------------------
# check_content <bom> <id> <name> <version> [extra sbom-check.py arguments]
check_content() {
  cc_bom=$1 cc_id=$2 cc_name=$3 cc_version=$4; shift 4
  set -- "$@" --bom "$cc_bom" --apk-info "$work/apk-info.rootfs" --lock "$lock" --own-lock out/local.lock \
    --product-id "$cc_id" --product-name "$cc_name" --product-version "$cc_version" \
    --kernel-package "linux-$KERNEL_FLAVOR" --kernel-release "$(cat out/kernel/version)" \
    --cargo-lock cli/Cargo.lock --cargo-lock views/Cargo.lock \
    --expect-package "$PRODUCT_ID-initramfs-stub"
  for p in $PACKAGES; do set -- "$@" --expect-package "$p"; done
  python3 test/sbom-check.py "$@" || { fail=1; return 1; }
}
check_content "$BOM" "$PRODUCT_ID" "$PRODUCT_NAME" "$PRODUCT_VERSION"
if check_content "$work/epoch.cdx.json" "$PRODUCT_ID" "$PRODUCT_NAME" "$PRODUCT_VERSION" \
  --timestamp 2023-11-14T22:13:20Z > "$work/epoch-check.log"; then
  ok "the SOURCE_DATE_EPOCH document passes the same content checks ($(grep -c '^ok' "$work/epoch-check.log"))"
else
  bad "content of the SOURCE_DATE_EPOCH document"; grep '^FAIL' "$work/epoch-check.log"
fi

# --- nothing about the product is hard-coded -----------------------------------------------
# A copy of the recipe with another name, id and version: the document follows it.
sed -e 's/^PRODUCT_NAME=.*/PRODUCT_NAME="Other Name"/' -e 's/^PRODUCT_ID=.*/PRODUCT_ID=otherid/' \
  -e 's/^PRODUCT_VERSION=.*/PRODUCT_VERSION=9.9.0/' recipe.conf > "$work/other.conf"
if RECIPE_CONF=$work/other.conf scripts/sbom out/rootfs "$work/other.cdx.json" > /dev/null; then
  if check_content "$work/other.cdx.json" otherid "Other Name" 9.9.0 > "$work/other-check.log" \
    && ! grep -q "\"$PRODUCT_ID:" "$work/other.cdx.json" && ! grep -q "pkg:apk/$PRODUCT_ID/" "$work/other.cdx.json"; then
    ok "another recipe (Other Name 9.9.0, id otherid) gives a document with that name, version and namespace"
  else
    bad "the document does not follow the recipe"; grep '^FAIL' "$work/other-check.log"
  fi
else
  bad "scripts/sbom failed with another recipe"
fi

[ "$fail" = 0 ] && echo "PASS - test/sbom.sh" || echo "FAIL - test/sbom.sh"
exit $fail
