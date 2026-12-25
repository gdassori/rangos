#!/bin/sh
# SPDX-License-Identifier: Apache-2.0
# T05.5 end-to-end: `vw cmd check` (the commands DSL, D05.6) and the commands generator
# tools/gen-commands/run.sh. No VM and no network: the generator runs on the small inputs
# of test/fixtures/gen-commands (plain text, packed here into the archive formats of the
# five real inputs), twice, and its output must be byte-identical both times and equal to
# test/fixtures/gen-commands/expected. The committed database (commands/) is checked as it
# is, without downloading its inputs again (about 110 MiB). Uses the vw binary `./build.sh all` (or
# `./build.sh views`) left in out/bin; VW=<path> overrides it.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
VW=${VW:-$ROOT/out/bin/vw}
export VW
[ -x "$VW" ] || { echo "FAIL - $VW not found: run ./build.sh views first"; exit 1; }
FIX=$ROOT/test/fixtures/gen-commands
RUN=$ROOT/tools/gen-commands/run.sh
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail=0
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*"; fail=1; }

# --- vw cmd check ------------------------------------------------------------------------
KEY=key=sha256:0000000000000000000000000000000000000000000000000000000000000000
# expect <name> <exit code> <text the output must contain, or ''> <file content>
expect() {
  printf '%s\n' "$4" > "$tmp/$1.cmd"
  out=$("$VW" cmd check "$tmp/$1.cmd"); rc=$?
  if [ "$rc" -eq "$2" ] && { [ -z "$3" ] || printf %s "$out" | grep -qF -- "$3"; }; then
    ok "cmd check $1: exit $rc ${out:+($out)}"
  else
    bad "cmd check $1: exit $rc, wanted $2 with '$3': $out"
  fi
}
expect good 0 '' "htop apk htop \"process monitor\"
@vendor deb https://example.org/repo stable main $KEY
code deb code @vendor \"an editor\"
node mise node@lts
fdfind alias fd
apt note \"use: ao <package>\""
expect route 1 "$tmp/route.cmd:2: unknown route \`rpm\`" "a apk a
b rpm b"
expect twice 1 "$tmp/twice.cmd:3: command \`a\` is already defined on line 1" "a apk a

a apk b"
expect norepo 1 "$tmp/norepo.cmd:1: \`code\` uses the repository \`@vendor\`" 'code deb code @vendor'
expect nokey 1 "$tmp/nokey.cmd:1: " '@vendor deb https://example.org/repo stable main'
expect long 1 "$tmp/long.cmd:1: a description is 1 to 80 characters, this one is 81" \
  "a apk a \"$(printf '%081d' 0)\""
expect quote 1 "$tmp/quote.cmd:1: unterminated" 'a apk a "process monitor'
# A directory is its *.cmd files read as one set: a repository of one file serves another.
mkdir "$tmp/set" "$tmp/empty"
printf '%s\n' "@vendor deb https://example.org/repo stable main $KEY" > "$tmp/set/a.cmd"
printf '%s\n' 'code deb code @vendor' > "$tmp/set/b.cmd"
printf '%s\n' 'not a cmd file' > "$tmp/set/notes.txt"
"$VW" cmd check "$tmp/set" && ok "cmd check on a directory: exit 0" || bad "cmd check on a directory"
"$VW" cmd check "$tmp/empty" >/dev/null; [ $? -eq 1 ] && ok "cmd check on a directory without .cmd files: exit 1" \
  || bad "cmd check on a directory without .cmd files"
"$VW" cmd check "$tmp/missing.cmd" >/dev/null; [ $? -eq 1 ] && ok "cmd check on a missing file: exit 1" \
  || bad "cmd check on a missing file"
"$VW" cmd check 2>/dev/null; [ $? -eq 2 ] && ok "cmd check without a file: exit 2" || bad "cmd check without a file"
"$VW" cmd check "$ROOT/tools/gen-commands/overrides.cmd" && ok "overrides.cmd is clean" || bad "overrides.cmd"

# --- the generator on the fixtures -------------------------------------------------------
# has <dir> <line>: <line> is, alone, a line of one of the generated .cmd files.
has() {
  if cat "$1"/generated/*.cmd | grep -qxF -- "$2"; then ok "$2"; else bad "no line '$2' in $1/generated"; fi
}
# checksums <dir>: one sha256 line per output file.
checksums() { (cd "$1" && find . -type f | LC_ALL=C sort | xargs sha256sum); }

python3 -I - "$FIX" "$tmp/cache" <<'PY' || bad "packing the fixtures"
import gzip, io, os, sys, tarfile, zipfile
fix, cache = sys.argv[1:]
os.makedirs(cache)
def tar(path, members):
    with tarfile.open(path, "w:gz") as t:
        for name, src in members:
            data = open(src, "rb").read()
            info = tarfile.TarInfo(name)
            info.size = len(data)
            t.addfile(info, io.BytesIO(data))
with zipfile.ZipFile(cache + "/tldr.zip", "w") as z:
    for d, _, files in os.walk(fix + "/tldr"):
        for f in files:
            z.write(os.path.join(d, f), os.path.relpath(os.path.join(d, f), fix + "/tldr"))
    z.writestr("pages/common/[.md", "# [\n\n> A page whose name cannot be a command name here.\n")
    z.writestr("LICENSE.md", "fixture\n")
open(cache + "/popcon-by_inst", "wb").write(open(fix + "/popcon-by_inst", "rb").read())
with gzip.open(cache + "/Contents-amd64.gz", "wb") as g:
    g.write(open(fix + "/Contents-amd64", "rb").read())
for repo in ("main", "community"):
    tar(f"{cache}/APKINDEX-{repo}.tar.gz", [("DESCRIPTION", fix + "/popcon-by_inst"), ("APKINDEX", f"{fix}/APKINDEX-{repo}")])
reg = fix + "/mise/registry"
tar(cache + "/mise.tar.gz", [("mise-main/README.md", fix + "/popcon-by_inst")] + [("mise-main/registry/" + f, f"{reg}/{f}") for f in sorted(os.listdir(reg))])
PY

gen() { "$RUN" --offline --cache "$tmp/cache" --min-entries 20 --out "$@"; }
if gen "$tmp/a" --alpine-idx "$tmp/a/alpine.idx" > "$tmp/a.log" && gen "$tmp/b" --alpine-idx "$tmp/b/alpine.idx" > /dev/null; then
  ok "run.sh on the fixtures: $(tail -n 2 "$tmp/a.log" | head -n 1)"
else
  bad "run.sh on the fixtures: $(cat "$tmp/a.log")"
fi
checksums "$tmp/a" > "$tmp/a.sums"; checksums "$tmp/b" > "$tmp/b.sums"
if [ -s "$tmp/a.sums" ] && cmp -s "$tmp/a.sums" "$tmp/b.sums"; then
  ok "two runs on the same inputs: identical sha256sum of $(wc -l < "$tmp/a.sums") files"
else
  bad "two runs differ: $(diff "$tmp/a.sums" "$tmp/b.sums")"
fi
diff -u "$FIX/expected/alpine.idx" "$tmp/a/alpine.idx" && ok "alpine.idx is the expected one" || bad "alpine.idx differs from $FIX/expected/alpine.idx"
for f in apk.cmd deb.cmd mise.cmd; do
  diff -u "$FIX/expected/$f" "$tmp/a/generated/$f" && ok "$f is the expected one" || bad "$f differs from $FIX/expected/$f"
done
cmp -s "$ROOT/tools/gen-commands/overrides.cmd" "$tmp/a/generated/overrides.cmd" \
  && ok "overrides.cmd is shipped as written" || bad "generated/overrides.cmd is not tools/gen-commands/overrides.cmd"
"$VW" cmd check "$tmp/a/generated" && ok "cmd check on the generated directory: exit 0" || bad "cmd check on the generated directory"
has "$tmp/a" 'htop apk htop "Display dynamic real-time information about running processes"'
has "$tmp/a" 'fdfind alias fd'
has "$tmp/a" 'code deb code @microsoft "VS Code"'
has "$tmp/a" 'node mise node@lts "JavaScript runtime"'
# deb-exclude: `halt` has only excluded Debian providers (the most popular one within the
# rank limit), so it has no line; `hostnamectl` has an excluded one and an allowed one.
if cat "$tmp/a"/generated/*.cmd | grep -q '^halt '; then bad "halt has a line although its Debian providers are in deb-exclude"
else ok "a command whose Debian providers are all in deb-exclude has no line"; fi
has "$tmp/a" 'hostnamectl deb hostname-tools "Get or set the hostname of the computer"'
n=$(grep -cE '^[a-z]+ sha256:[0-9a-f]{64} https://' "$tmp/a/SOURCES.lock")
[ "$n" -eq 5 ] && ok "SOURCES.lock has five sha256 lines" || bad "SOURCES.lock has $n sha256 lines"
grep -q 'tldr-pages' "$tmp/a/ATTRIBUTION" && grep -q 'CC BY 4.0' "$tmp/a/ATTRIBUTION" \
  && ok "ATTRIBUTION credits tldr-pages under CC BY 4.0" || bad "ATTRIBUTION"

# The floor, the lock and a missing input stop the run before anything is written.
"$RUN" --offline --cache "$tmp/cache" --out "$tmp/c" > "$tmp/c.log" 2>&1; rc=$?
[ $rc -eq 1 ] && grep -q 'below the floor of 900' "$tmp/c.log" && [ ! -e "$tmp/c/generated" ] \
  && ok "below the floor of 900 entries: exit 1, nothing written" || bad "floor: exit $rc: $(cat "$tmp/c.log")"
gen "$tmp/a" --locked > /dev/null 2>&1 && ok "--locked with unchanged inputs: exit 0" || bad "--locked with unchanged inputs"
echo '9999  late-package  1 1 0 0 0 (Maintainers)' >> "$tmp/cache/popcon-by_inst"
gen "$tmp/a" --locked > "$tmp/l.log" 2>&1; rc=$?
checksums "$tmp/a" > "$tmp/a2.sums"
[ $rc -eq 3 ] && grep -q 'popcon' "$tmp/l.log" && cmp -s "$tmp/a.sums" "$tmp/a2.sums" \
  && ok "--locked with a changed input: exit 3, names it, nothing written" || bad "--locked drift: exit $rc: $(cat "$tmp/l.log")"
rm "$tmp/cache/popcon-by_inst"
gen "$tmp/a" > "$tmp/m.log" 2>&1; rc=$?
[ $rc -eq 1 ] && grep -q 'popcon: not in' "$tmp/m.log" \
  && ok "a missing input: exit 1, names it" || bad "missing input: exit $rc: $(cat "$tmp/m.log")"

# --- the committed database --------------------------------------------------------------
DB=$ROOT/commands
cmp -s "$tmp/b/ATTRIBUTION" "$DB/ATTRIBUTION" && ok "commands/ATTRIBUTION is the generator's text" \
  || bad "commands/ATTRIBUTION is missing or not what run.sh writes"
if [ -d "$DB/generated" ]; then
  "$VW" cmd check "$DB/generated" && ok "cmd check commands/generated: exit 0" || bad "cmd check commands/generated"
  n=$(cat "$DB"/generated/*.cmd | wc -l)
  [ "$n" -ge 900 ] && ok "commands/generated/*.cmd: $n lines" || bad "commands/generated/*.cmd: $n lines, fewer than 900"
  for want in '^htop apk htop( |$)' '^fdfind alias fd$' '^code deb code @microsoft( |$)' '^node mise node@lts( |$)'; do
    cat "$DB"/generated/*.cmd | grep -qE -- "$want" && ok "commands/generated has $want" || bad "commands/generated has no $want"
  done
  n=$(grep -cE '^[a-z]+ sha256:[0-9a-f]{64} https://' "$DB/SOURCES.lock")
  [ "$n" -eq 5 ] && ok "commands/SOURCES.lock has five sha256 lines" || bad "commands/SOURCES.lock has $n sha256 lines"
  # A change of overrides.cmd needs a new run of the generator.
  cmp -s "$ROOT/tools/gen-commands/overrides.cmd" "$DB/generated/overrides.cmd" \
    && ok "commands/generated/overrides.cmd is tools/gen-commands/overrides.cmd" \
    || bad "commands/generated/overrides.cmd is stale: run tools/gen-commands/run.sh"
  dup=$(cat "$DB"/generated/*.cmd | awk '$1 !~ /^[#@]/ && NF { print $1 }' | LC_ALL=C sort | uniq -d | head -n 3)
  [ -z "$dup" ] && ok "no command is defined twice in commands/generated" || bad "defined twice in commands/generated: $dup"
else
  bad "commands/generated is not in the tree: run tools/gen-commands/run.sh"
fi
exit $fail
