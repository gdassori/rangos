#!/bin/sh
# T07.8 end-to-end: `vw install`, its provenance header, `vw trust`, and `vw lint --policy`
# (D07.11, D07.10). Uses the vw binary `./build.sh all` (or `./build.sh views`) leaves in
# out/bin; VW=<path> overrides it. No VM needed: vw is static; the Rust tests cover the same
# paths in views/vw/tests/install.rs.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
VW=${VW:-$ROOT/out/bin/vw}
[ -x "$VW" ] || { echo "FAIL - $VW not found: run ./build.sh views first"; exit 1; }
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
home=$tmp/home
installed() { find "$home" -type f -name "$1.view" 2>/dev/null | head -n 1; }

# --- install a local file: source shown, check, ask, header, sha256 ---
cat > "$tmp/hello.view" <<'EOF'
view "Hello"
table t <- printf 'a\n' | cols x
button "Go" -> printf ok
EOF
sha=$(sha256sum "$tmp/hello.view" | awk '{print $1}')

printf 'n\n' | HOME="$home" "$VW" install "$tmp/hello.view" >"$tmp/out" 2>"$tmp/err"; rc=$?
if [ "$rc" -eq 1 ] && ! grep -q '^#! from ' "$tmp/out" && grep -qF 'view "Hello"' "$tmp/out" \
  && [ -z "$(installed hello)" ] && grep -qF "install 'hello'" "$tmp/err"; then
  ok "install prints the whole source and refuses on n (exit 1, nothing stored)"
else
  bad "install on n: exit $rc, out=$(cat "$tmp/out"), err=$(cat "$tmp/err")"
fi

printf 'y\n' | HOME="$home" "$VW" install "$tmp/hello.view" >"$tmp/out" 2>"$tmp/err"; rc=$?
f=$(installed hello)
if [ "$rc" -eq 0 ] && [ -n "$f" ] && grep -qF 'installed '\''hello'\''' "$tmp/out"; then
  ok "install with y stores the view at $f"
else
  bad "install with y: exit $rc, out=$(cat "$tmp/out"), err=$(cat "$tmp/err")"
fi
if [ -f "$f" ] && head -n 1 "$f" | grep -qE "^#! from file://.*/hello\.view sha256=$sha$"; then
  ok "the stored view starts with '#! from <url> sha256=<hex>' ($sha)"
else
  bad "stored header: $(head -n 1 "$f" 2>/dev/null)"
fi
if [ -f "$f" ] && tail -n +2 "$f" | cmp -s - "$tmp/hello.view"; then
  ok "the stored source is the installed file after the header"
else
  bad "the stored source differs from the file"
fi

# --- vw trust removes the header, leaving exactly the source ---
HOME="$home" "$VW" trust hello >"$tmp/out" 2>"$tmp/err"; rc=$?
if [ "$rc" -eq 0 ] && ! head -n 1 "$f" | grep -q '^#! from ' && cmp -s "$f" "$tmp/hello.view"; then
  ok "vw trust removes the provenance header and keeps the source"
else
  bad "vw trust: exit $rc, out=$(cat "$tmp/out"), err=$(cat "$tmp/err")"
fi
HOME="$home" "$VW" trust no-such-view >"$tmp/out" 2>"$tmp/err"; rc=$?
if [ "$rc" -eq 4 ] && grep -qF "no view named 'no-such-view'" "$tmp/err"; then
  ok "vw trust of an unknown name exits 4"
else
  bad "vw trust unknown: exit $rc, err=$(cat "$tmp/err")"
fi

# --- an existing saved view is refused without a prompt; its bytes stay intact ---
keepdir=$(dirname "$f")
keep="$keepdir/keep.view"
printf 'view "Old keep"\ntext "keep"\n' > "$tmp/keep.old"
cp "$tmp/keep.old" "$keep"
printf 'view "New keep"\ntext "new"\n' > "$tmp/keep.view"
printf 'y\n' | HOME="$home" "$VW" install "$tmp/keep.view" >"$tmp/out" 2>"$tmp/err"; rc=$?
if [ "$rc" -eq 1 ] && grep -qF 'already exists' "$tmp/err" && grep -qF 'not installed' "$tmp/err" \
  && ! grep -qF '[y/N]' "$tmp/err" && cmp -s "$keep" "$tmp/keep.old"; then
  ok "an existing saved view is refused without a prompt and its bytes stay intact"
else
  bad "install over existing: exit $rc, err=$(cat "$tmp/err")"
fi

# --- check errors refuse installation; warnings do not ---
printf 'view "Bad"\nbutton "B" -> rm {nope}\n' > "$tmp/bad.view"
printf 'y\n' | HOME="$home" "$VW" install "$tmp/bad.view" >"$tmp/out" 2>"$tmp/err"; rc=$?
if [ "$rc" -eq 1 ] && grep -q 'error:' "$tmp/out" && grep -qF 'check failed' "$tmp/err" && [ -z "$(installed bad)" ]; then
  ok "a view that fails check is printed and not installed (exit 1)"
else
  bad "install bad: exit $rc, out=$(cat "$tmp/out"), err=$(cat "$tmp/err")"
fi
printf 'view "Warn"\ntable t <- printf '\''a\\n'\'' | cols x\nbutton "L" -> ls {t.x}\n' > "$tmp/warn.view"
printf 'y\n' | HOME="$home" "$VW" install "$tmp/warn.view" >"$tmp/out" 2>"$tmp/err"; rc=$?
if [ "$rc" -eq 0 ] && grep -q 'warning:' "$tmp/out" && [ -n "$(installed warn)" ] && head -n 1 "$(installed warn)" | grep -q '^#! from '; then
  ok "a warning is shown and the view is installed with its header"
else
  bad "install warning: exit $rc, out=$(cat "$tmp/out"), err=$(cat "$tmp/err")"
fi

# --- a gallery name and an https URL go through wget ---
mkdir "$tmp/bin"
cat > "$tmp/bin/wget" <<'EOF'
#!/bin/sh
printf '%s\n' "$@" > "$WGET_LOG"
for last; do :; done
printf '%s\n' "$last" > "$WGET_URL"
cat "$WGET_SRC"
EOF
chmod 755 "$tmp/bin/wget"
printf 'view "Shared"\ntext "Hi"\n' > "$tmp/shared.view"
export WGET_LOG="$tmp/wget.log" WGET_URL="$tmp/wget.url" WGET_SRC="$tmp/shared.view"
printf 'y\n' | HOME="$home" PATH="$tmp/bin:$PATH" "$VW" install demo >"$tmp/out" 2>"$tmp/err"; rc=$?
f=$(installed demo)
shared_sha=$(sha256sum "$tmp/shared.view" | awk '{print $1}')
if [ "$rc" -eq 0 ] && grep -qx 'https://raw.githubusercontent.com/gdassori/views-gallery/main/demo.view' "$WGET_URL" \
  && [ -f "$f" ] && head -n 1 "$f" | grep -qF "#! from https://raw.githubusercontent.com/gdassori/views-gallery/main/demo.view sha256=$shared_sha"; then
  ok "a gallery name fetches <gallery>/demo.view and stores that URL with its sha256"
else
  bad "install demo: exit $rc, url=$(cat "$WGET_URL" 2>/dev/null), header=$(head -n 1 "$f" 2>/dev/null), err=$(cat "$tmp/err")"
fi
printf 'y\n' | HOME="$home" PATH="$tmp/bin:$PATH" "$VW" install https://example.org/views/custom.view >"$tmp/out" 2>"$tmp/err"; rc=$?
f=$(installed custom)
if [ "$rc" -eq 0 ] && grep -qx 'https://example.org/views/custom.view' "$WGET_URL" \
  && [ -f "$f" ] && head -n 1 "$f" | grep -qF "#! from https://example.org/views/custom.view sha256=$shared_sha"; then
  ok "an https URL is fetched and stored under its last path segment"
else
  bad "install URL: exit $rc, url=$(cat "$WGET_URL" 2>/dev/null), err=$(cat "$tmp/err")"
fi
printf 'y\n' | HOME="$home" "$VW" install http://example.org/x.view >"$tmp/out" 2>"$tmp/err"; rc=$?
if [ "$rc" -eq 2 ] && grep -qF 'only https' "$tmp/err"; then
  ok "a plain http URL is refused (exit 2)"
else
  bad "install http: exit $rc, err=$(cat "$tmp/err")"
fi
unset WGET_LOG WGET_URL WGET_SRC

# --- vw lint --policy: fails on sh -c, passes a clean view ---
printf 'view "Bad"\ntable t <- sh -c '\''echo x'\'' | cols line\n' > "$tmp/sh.view"
out=$("$VW" lint --policy "$tmp/sh.view"); rc=$?
if [ "$rc" -eq 1 ] && printf %s "$out" | grep -qF 'policy:' && printf %s "$out" | grep -qF -- '-c'; then
  ok "vw lint --policy fails on a sample with sh -c ($out)"
else
  bad "lint policy sh -c: exit $rc, out=$out"
fi
printf 'view "Good"\ntable t <- printf '\''a\\n'\'' | cols line every 2s\nbutton "Go" -> printf ok\n' > "$tmp/good.view"
out=$("$VW" lint --policy "$tmp/good.view"); rc=$?
if [ "$rc" -eq 0 ] && [ -z "$out" ]; then
  ok "vw lint --policy passes a clean view (exit 0)"
else
  bad "lint policy good: exit $rc, out=$out"
fi

[ "$fail" -eq 0 ] && echo "PASS: vw install" || echo "FAILED: vw install"
exit "$fail"
