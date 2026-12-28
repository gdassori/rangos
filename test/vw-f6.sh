#!/bin/sh
# T07.2 end-to-end: `vw check` and finding F6 (D07.3), and the modifier `root` (T07.9, D07.9). Uses the vw binary `./build.sh all`
# (or `./build.sh views`) left in out/bin; VW=<path> overrides it. No VM: vw is static.
# The table-driven unit tests of the runtime rule run inside `./build.sh views` (cargo test).
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
VW=${VW:-$ROOT/out/bin/vw}
[ -x "$VW" ] || { echo "FAIL - $VW not found: run ./build.sh views first"; exit 1; }
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

fail=0
# expect <name> <exit code> <text the output must contain, or ''> <action>
expect() {
  printf 'view "t"\ntable t <- ls | cols a\nbutton "b" -> %s confirm\n' "$4" > "$tmp/$1.view"
  out=$("$VW" check "$tmp/$1.view"); rc=$?
  if [ "$rc" -eq "$2" ] && { [ -z "$3" ] || printf %s "$out" | grep -qF -- "$3"; }; then
    echo "ok   - '$4': exit $rc ${out:+($out)}"
  else
    echo "FAIL - '$4': exit $rc, wanted $2 with '$3': $out"; fail=1
  fi
}

expect unsafe 1 'error: F6' 'rm {t.a}'
expect raw 0 '' 'rm -- {t.a!}'
expect prefix 0 '' 'rm /data/x/{t.a}'
expect noescape 1 'error: F6' 'rm {t.a!}'
expect warn 0 'warning: F6' 'ls {t.a}'
expect sudo 1 'error: `sudo` in a view' 'sudo id'
expect doas 1 'error: `doas` in a view' '/usr/bin/doas id'
expect root 0 '' 'umount -- {t.a!} root'
for f in "$ROOT"/views/examples/*.view; do
  "$VW" check "$f" || { echo "FAIL - $f has errors"; fail=1; }
done
exit $fail
