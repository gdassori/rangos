#!/bin/sh
# T11.11h: fixtures for offline documentation packaging, then the actual
# rootfs of every built variant and the booted default image. The man renderer
# is the CI host's man -l, not a claim that man is installed on the medium.
set -eu
cd "$(dirname "$0")/.."
. ./recipe.conf
case "${1:-}" in
    '') [ "$#" -eq 0 ] || exit 2 ;;
    --host) [ "$#" -eq 1 ] || exit 2 ;;
    *) echo "usage: $0 [--host]" >&2; exit 2 ;;
esac
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail() { echo "FAIL - $*" >&2; exit 1; }
ok() { echo "ok   - $*"; }
measure() {
    sizes=$(du -sk "$1" "$2") || return 1
    printf '%s\n' "$sizes" | awk 'NF < 2 || $1 !~ /^[0-9]+$/ { bad=1 }
        { n++; total+=$1 } END { if (bad || n != 2 || total >= 1024) exit 1; print total }'
}
# Decode the generated synopsis for exact comparison with command output.
decode_synopsis() {
    sed -n '/^\.nf$/,/^\.fi$/p' "$1" |
        sed -e '1d;$d' -e 's/^\\&//' -e 's/\\-/-/g' -e 's/\\e/\\/g'
}
check_payload() {
    root=$1
    guide=$root/usr/share/doc/$PRODUCT_ID
    pages=$root/usr/share/man/man1
    # Compare every source and also the exact inventory: empty or extra
    # files cannot quietly satisfy the budget. The asset and example links
    # in the book are retained, and package docs are not copied.
    : > "$tmp/wanted"
    for src in docs/*.md docs/*.txt docs/assets/*.svg docs/agents/*.agent \
            docs/assets/screenshots/*.png docs/assets/screenshots/provenance.json; do
        rel=${src#docs/}
        dst=$guide/$rel
        [ -f "$dst" ] && [ ! -L "$dst" ] && cmp -s "$src" "$dst" ||
            fail "$root: missing or different $rel"
        [ "$(stat -c %a "$dst")" = 644 ] || fail "$root: wrong mode for $rel"
        printf '%s\n' "$rel" >> "$tmp/wanted"
    done
    LC_ALL=C sort "$tmp/wanted" > "$tmp/sorted"
    (cd "$guide" && find . ! -type d -print | sed 's|^./||' | LC_ALL=C sort) > "$tmp/found"
    cmp -s "$tmp/sorted" "$tmp/found" || fail "$root: book file inventory differs"
    for name in rang ao os-verify; do
        cmp -s "docs/man/$name.1" "$pages/$name.1" || fail "$root: $name.1 differs"
    done
    for name in rang ao os-verify vw; do
        [ -s "$pages/$name.1" ] && [ ! -L "$pages/$name.1" ] &&
            [ "$(stat -c %a "$pages/$name.1")" = 644 ] || fail "$root: bad $name.1"
    done
    (cd "$pages" && find . ! -type d -print | LC_ALL=C sort) > "$tmp/found"
    printf './ao.1\n./os-verify.1\n./rang.1\n./vw.1\n' > "$tmp/wanted"
    cmp -s "$tmp/wanted" "$tmp/found" || fail "$root: manual inventory differs"
    grep -q '^\.TH VW 1 ' "$pages/vw.1" || fail "$root: missing generated vw header"
    size=$(measure "$guide" "$pages") || fail "$root: documentation exceeds budget"
    printf '%s\n' "$size" > "$tmp/size"
}

# The packer and inventory both use globs. Check the independent capture
# manifest too, so losing a source image cannot shrink both lists silently.
python3 - <<'PY'
import hashlib
import json
from pathlib import Path

directory = Path("docs/assets/screenshots")
captures = json.loads((directory / "provenance.json").read_text(encoding="utf-8"))["captures"]
files = {path.name: path for path in directory.glob("*.png")}
if not files or len(files) != len(captures) or set(files) != {c["file"] for c in captures}:
    raise SystemExit("Screenshot inventory differs from provenance.json")
for capture in captures:
    path = files[capture["file"]]
    data = path.read_bytes()
    if len(data) != capture["bytes"] or hashlib.sha256(data).hexdigest() != capture["sha256"]:
        raise SystemExit(f"Screenshot differs from provenance.json: {path}")
PY
ok "capture inventory, byte counts and hashes match provenance.json"

# Host-only fixtures use tiny stand-ins for the built CLI programs. In CI
# the assertions below also inspect the pages made by the real binaries.
export DOC_SOURCE="$PWD/docs/man"
mkdir -p "$tmp/bin" "$tmp/image with spaces"
cat > "$tmp/bin/rang" <<'STUB'
#!/bin/sh
[ "$#" -eq 1 ] && [ "$1" = --man ] || exit 19
cat "$DOC_SOURCE/${0##*/}.1"
STUB
cp "$tmp/bin/rang" "$tmp/bin/ao"
cat > "$tmp/bin/vw" <<'STUB'
#!/bin/sh
[ "$#" -eq 0 ] || exit 19
printf '%s\n' 'usage: vw check <file.view>...' '       vw run [--once] <file.view>' '       vw cmd check <file.cmd>' '       vw catalog find <word>' '.example \ literal'
exit 2
STUB
chmod 755 "$tmp/bin/"*
scripts/install-docs "$tmp/image with spaces" "$tmp/bin"
check_payload "$tmp/image with spaces"
page="$tmp/image with spaces/usr/share/man/man1/vw.1"
grep -Fxq '\&       vw run [\-\-once] <file.view>' "$page" || fail "vw synopsis did not quote hyphens"
grep -Fxq '\&.example \e literal' "$page" || fail "vw synopsis did not quote roff text"
rc=0
"$tmp/bin/vw" > "$tmp/usage" 2>&1 || rc=$?
[ "$rc" -eq 2 ] || fail "fixture vw usage status"
decode_synopsis "$page" > "$tmp/synopsis"
cmp -s "$tmp/usage" "$tmp/synopsis" || fail "fixture synopsis differs from exact usage"
ok "fixture copies exactly the book and four manuals and quotes vw usage ($(cat "$tmp/size") KiB)"

refused() {
    desc=$1
    expected=$2
    shift 2
    if "$@" > "$tmp/refusal" 2>&1 || ! grep -Fq "$expected" "$tmp/refusal"; then
        cat "$tmp/refusal" >&2
        fail "$desc"
    fi
    ok "$desc"
}
refused "pre-existing payload rejected" "destinations must be empty" scripts/install-docs "$tmp/image with spaces" "$tmp/bin"
mkdir "$tmp/wrong-status" "$tmp/missing-usage" "$tmp/stale"
cp "$tmp/bin/vw" "$tmp/vw.good"
printf '#!/bin/sh\nexit 0\n' > "$tmp/bin/vw"
refused "incorrect vw usage status rejected" "vw usage returned 0" scripts/install-docs "$tmp/wrong-status" "$tmp/bin"
printf '#!/bin/sh\nprintf "usage: vw check x\\n"\nexit 2\n' > "$tmp/bin/vw"
refused "incomplete vw usage rejected" "missing vw run usage" scripts/install-docs "$tmp/missing-usage" "$tmp/bin"
cp "$tmp/vw.good" "$tmp/bin/vw"
cp "$tmp/bin/rang" "$tmp/rang.good"
printf '#!/bin/sh\necho stale\n' > "$tmp/bin/rang"
refused "CLI manual differing from reviewed source rejected" "rang --man does not match" scripts/install-docs "$tmp/stale" "$tmp/bin"
cp "$tmp/rang.good" "$tmp/bin/rang"

# An oversized payload must fail even when source files and CLI outputs exist.
# Use a private copy of the input, never modify the repository's docs.
mkdir -p "$tmp/large-source/scripts" "$tmp/large-root"
cp -R docs "$tmp/large-source/"
cp recipe.conf "$tmp/large-source/"
cp scripts/install-docs "$tmp/large-source/scripts/"
dd if=/dev/zero of="$tmp/large-source/docs/large.md" bs=1024 count=1024 2>/dev/null
refused "actual allocated oversize payload rejected" "offline documentation must use less than 1024 KiB" \
    "$tmp/large-source/scripts/install-docs" "$tmp/large-root" "$tmp/bin"

[ "${1:-}" != --host ] || exit 0
command -v man >/dev/null 2>&1 || fail "host man required for real manual rendering"
unset MANOPT MAN_KEEP_FORMATTING MANROFFSEQ
export LC_ALL=C MANPAGER=cat MANWIDTH=80
for variant in $VARIANTS; do
    out=out
    [ "$variant" = "$VARIANT" ] || out=out/$variant
    test/build-variants.sh --check "$variant" || fail "$variant: exact built image required"
    check_payload "$out/rootfs"
    ok "$variant: actual built rootfs contains offline book and four manuals ($(cat "$tmp/size") KiB)"
    rc=0
    "$out/bin/vw" > "$tmp/usage" 2>&1 || rc=$?
    [ "$rc" -eq 2 ] || fail "$variant: unexpected built vw usage status"
    decode_synopsis "$out/rootfs/usr/share/man/man1/vw.1" > "$tmp/synopsis"
    cmp -s "$tmp/usage" "$tmp/synopsis" || fail "$variant: generated vw synopsis differs"
    ok "$variant: generated vw synopsis matches the actual command usage"
    for name in rang ao vw os-verify; do
        page=$out/rootfs/usr/share/man/man1/$name.1
        man -l "$page" > "$tmp/rendered" 2> "$tmp/man.err" || {
            cat "$tmp/man.err" >&2; fail "$variant: man -l $name.1"
        }
        heading=$(printf '%s' "$name" | tr '[:lower:]' '[:upper:]')
        grep -Fqi "$heading(1)" "$tmp/rendered" || fail "$variant: rendered $name.1 header missing"
        case $name in
            vw) grep -Fq 'vw check' "$tmp/rendered" || fail "$variant: rendered vw synopsis missing" ;;
            rang) grep -Fq 'VERBS' "$tmp/rendered" || fail "$variant: rendered rang verbs missing" ;;
        esac
        ok "$variant: host man -l rendered $name.1"
    done
done

# Prove that the default booted image actually contains the payload, not
# only the rootfs artifact. Compare digests of the summary, captures, provenance and manuals
# against the rootfs and measure the guest allocation too.
output=$(test/run.sh '
set -eu
. /etc/os-release
guide=/usr/share/doc/$ID
pages=/usr/share/man/man1
sizes=$(du -sk "$guide" "$pages")
size=$(printf "%s\n" "$sizes" | awk "NF < 2 || \$1 !~ /^[0-9]+$/ {bad=1} {n++; s+=\$1} END{if (bad || n!=2 || s>=1024) exit 1; print s}")
[ "$size" -gt 0 ]
echo "DOCS_KIB=$size"
for f in "$guide/SUMMARY.md" "$guide"/assets/screenshots/*.png \
        "$guide/assets/screenshots/provenance.json" "$pages/rang.1" "$pages/ao.1" "$pages/vw.1" "$pages/os-verify.1"; do
    test -s "$f"
    test "$(stat -c "%u:%g %a" "$f")" = "0:0 644"
    sha256sum "$f"
done
') || fail "booted image documentation check"
printf '%s\n' "$output"
printf '%s\n' "$output" | grep -Eq '^DOCS_KIB=[1-9][0-9]*$' || fail "guest size result missing"
for src in docs/SUMMARY.md docs/assets/screenshots/*.png docs/assets/screenshots/provenance.json; do
    f="/usr/share/doc/$PRODUCT_ID/${src#docs/}"
    digest=$(sha256sum "$src" | cut -d ' ' -f1)
    printf '%s\n' "$output" | grep -Fxq "$digest  $f" || fail "booted image digest differs: $f"
done
for f in /usr/share/man/man1/rang.1 /usr/share/man/man1/ao.1 /usr/share/man/man1/vw.1 /usr/share/man/man1/os-verify.1; do
    digest=$(sha256sum "out/rootfs$f" | cut -d ' ' -f1)
    printf '%s\n' "$output" | grep -Fxq "$digest  $f" || fail "booted image digest differs: $f"
done
ok "booted default image contains the measured book and unchanged manuals"
