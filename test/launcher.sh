#!/bin/sh
# T08.13 end-to-end: the launcher core (D08.10) behind `rang launcher query|bench`.
#   test/launcher.sh    needs out/<PRODUCT_ID>.efi and out/views-test.log (./build.sh all)
# Three halves, each printing "ok   - ..." or "FAIL - ..." lines:
#   1. the result of the unit tests of the crate `launcher` (ranking fixtures, injection
#      table), read from the log the build keeps (build.sh views runs the tests of the
#      views/ workspace once and writes their output to out/views-test.log): the tests are
#      not run a second time here;
#   2. the shell clause: in views/launcher/src one function, and only one, builds an argv
#      for a shell;
#   3. the three commands of the Done-check, in one boot of the image: the first row for
#      `tm`, the empty line, the benchmark against its budgets (30 ms warm index, 16 ms
#      p95 keystroke, 15 000 candidates). The budgets are the design's; they are checked
#      here from the printed numbers as well as by the exit status.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
. "$ROOT/recipe.conf"
cd "$ROOT" || exit 1
[ $# -eq 0 ] || { echo "usage: $0" >&2; exit 2; }

fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }

# ---- 1. the unit tests, from the build's log ----
log=${VIEWS_TEST_LOG:-$ROOT/out/views-test.log}
if [ -f "$log" ]; then
  # The lines of the crate's own test binary (launcher-<hash>, wherever cargo puts it):
  # from its "Running" line to its result.
  unit=$(awk '/Running unittests src\/lib\.rs \(.*\/launcher-[0-9a-f]+\)/ { on = 1 } on { print } on && /^test result:/ { exit }' "$log")
  result=$(printf '%s\n' "$unit" | grep '^test result:')
  passed=$(printf '%s\n' "$result" | sed -n 's/^test result: ok\. \([0-9][0-9]*\) passed; 0 failed.*/\1/p')
  if [ -n "$passed" ] && [ "$passed" -ge 40 ]; then
    ok "cargo test -p launcher in the build: $result"
  else
    bad "cargo test -p launcher in the build: '${result:-no result line in $log}'"
  fi
  for t in rank_exact_then_prefix_then_word_start_then_subsequence \
           rank_installed_above_installable_in_the_same_class \
           rank_frecency_with_a_scripted_history \
           rank_pins_first \
           injection_a_hostile_file_name_in_path \
           injection_a_desktop_exec_with_quotes_and_field_codes \
           injection_a_view_title_with_an_escape_sequence \
           injection_the_typed_line_with_shell_syntax; do
    if printf '%s\n' "$unit" | grep -q "^test tests::$t \.\.\. ok\$"; then
      ok "unit test $t"
    else
      bad "unit test $t: no 'ok' line in $log"
    fi
  done
else
  bad "no $log: run ./build.sh views (or all) first"
fi

# ---- 2. the shell clause ----
# The Done-check's expression, as written. The one constructor hands the typed line to
# the account's login shell with `-lc` (D08.10, finding F71), which that expression does
# not match, so it must find nothing.
found=$(git grep -nE 'sh", *"-c|Command::new\("(sh|bash)"\)' -- views/launcher/src)
if [ -z "$found" ]; then
  ok "no 'sh -c' and no Command::new of a shell in views/launcher/src"
else
  bad "a shell is started in views/launcher/src:"; printf '%s\n' "$found" | sed 's/^/  | /'
fi
# The wider form that does see the constructor: a shell's name or a -c flag as a string,
# outside the test module (whose fixtures are programs named like shells). Exactly one
# line, in resolve.rs: the argv of the shell row. No shell is named: which one runs is
# read from the account database.
found=$(git grep -nE '"-l?c"|"(ba|da|a|z|k|c|fi)?sh"' -- views/launcher/src ':!views/launcher/src/tests.rs')
n=$(printf '%s\n' "$found" | grep -c .)
other=$(printf '%s\n' "$found" | grep -v '^views/launcher/src/resolve\.rs:')
if [ "$n" -eq 1 ] && [ -z "$other" ] \
   && printf '%s\n' "$found" | grep -q 'Some(q) => vec!\[shell, "-lc".to_string(), q.line.clone()\],'; then
  ok "one constructor of a shell argv: resolve.rs, the typed line as one element after -lc"
else
  bad "expected one shell argv, in resolve.rs; found:"
  printf '%s\n' "$found" | sed 's/^/  | /'
fi
# The path of a shell, or its name as a word, in a string of the crate: none (the tests'
# fixtures are scripts, which name their interpreter).
found=$(git grep -nE '"[^"]*(/bin/(ba|da|a|z|k|c|fi)?sh|\bbash)\b[^"]*"' -- views/launcher/src ':!views/launcher/src/tests.rs' | grep -v '#!/bin/sh')
if [ -z "$found" ]; then
  ok "no shell is named in views/launcher/src: the login shell comes from the account database"
else
  bad "a shell is named in views/launcher/src:"; printf '%s\n' "$found" | sed 's/^/  | /'
fi

# ---- 3. the image ----
[ -f "${IMAGE:-$ROOT/out/$PRODUCT_ID.efi}" ] || { bad "no image: run ./build.sh all first"; exit 1; }
# One boot for the three commands (and two checks that cost nothing more). The benchmark
# is last: it takes the network down first, to show that it needs none.
out=$(CMD_TIMEOUT=300 "$ROOT/test/run.sh" '
echo "== tm"
rang launcher query --json tm | head -c 400
echo
echo "== empty"
rang launcher query --json ""; echo rc=$?
echo "== user"
su -s /bin/sh '"$DEFAULT_USER"' -c "export XDG_CACHE_HOME=\$(mktemp -d /tmp/launcher-cache.XXXXXX); rang launcher query tm | head -n 1; rang launcher query tm | head -n 1; stat -c \"cache %a %U\" \$XDG_CACHE_HOME/'"$PRODUCT_ID"'/launcher/index; echo \"unsettled \$(grep -c unsettled \$XDG_CACHE_HOME/'"$PRODUCT_ID"'/launcher/index)\""
echo "== size"
stat -c "size %s" /usr/libexec/os/os-launcher
echo "== help"
rang launcher --help; echo rc=$?
echo "== helper"
/usr/libexec/os/os-launcher --help
echo "== bench"
ip link set eth0 down 2>/dev/null; rang launcher bench; echo rc=$?
echo "== end"
' 2>&1)
rc=$?
printf '%s\n' "$out" | sed 's/^/  | /'
[ "$rc" -eq 0 ] || bad "the commands in the image: exit status $rc"
# part <name>: the lines between "== name" and the next "== "
part() { printf '%s\n' "$out" | tr -d '\r' | awk -v want="== $1" '$0 == want { on = 1; next } /^== / { on = 0 } on { print }'; }
# value <name>: the number the benchmark printed after that name
value() { part bench | awk -v name="$1" '$1 == name { print $2 }'; }
# at_most <a> <b>: both numbers, a <= b
at_most() { awk -v a="$1" -v b="$2" 'BEGIN { exit !(a ~ /^[0-9]+(\.[0-9]+)?$/ && a + 0 <= b + 0) }'; }

first=$(part tm | head -n 1)
case "$first" in
  '[{"kind":"program","name":"tmux","argv":["/'*) ok "query tm: the first row is the program tmux, argv from an absolute path" ;;
  *) bad "query tm: the first row is '$first'" ;;
esac

if [ "$(part empty | tail -n 1)" = "rc=0" ] && part empty | head -n 1 | grep -q '^\['; then
  ok "query with an empty line: a JSON array, rc=0"
else
  bad "query with an empty line: '$(part empty | tr '\n' ' ')'"
fi

# As the default user, with a cache directory of its own (in a boot without a data disk the
# home is not the user's, and then the launcher keeps no cache there): the same first row
# cold and warm, and the cache file is the user's alone. The count of "unsettled" entries
# in it (directories too new to be kept as valid) is printed above, not checked.
# (The name and what Enter runs are separated by a tab, which a terminal may print as spaces.)
want="program tmux run /usr/bin/tmux"
line() { part user | sed -n "$1p" | tr '\t' ' ' | tr -s ' '; }
if [ "$(line 1)" = "$want" ] && [ "$(line 2)" = "$want" ] && [ "$(line 3)" = "cache 600 $DEFAULT_USER" ]; then
  ok "as $DEFAULT_USER: the same row with and without the cache; the cache is mode 600, the user's"
else
  bad "as $DEFAULT_USER: '$(part user | tr '\n' '|')'"
fi

size=$(part size | awk '$1 == "size" { print $2 }')
if at_most "$size" 1572864; then ok "os-launcher is $size bytes (budget 1572864)"; else bad "os-launcher is '$size' bytes (budget 1572864)"; fi

# `rang launcher --help`: the line every verb has (the dispatcher's, with the summary), then
# the usage. rang prints both itself, without starting the helper; the usage is the text
# the helper prints for its own --help, compared here so that the two cannot drift apart.
summary=$(part help | sed -n 1p)
usage=$(part help | sed -e 1d -e '$d')
if [ "${summary#rang launcher: }" != "$summary" ] && [ -n "$usage" ] && [ "$usage" = "$(part helper)" ] \
   && [ "$(part help | tail -n 1)" = "rc=0" ]; then
  ok "rang launcher --help: '$summary', then the usage the helper prints, rc=0"
else
  bad "rang launcher --help: '$(part help | tr '\n' '|')' against the helper's '$(part helper | tr '\n' '|')'"
fi

index_ms=$(value index_ms)
p95=$(value keystroke_p95_ms)
if [ "$(value candidates)" = 15000 ]; then ok "bench: 15000 candidates"; else bad "bench: candidates '$(value candidates)', not 15000"; fi
if at_most "$index_ms" 30; then ok "bench: index_ms $index_ms <= 30 (first $(value index_first_ms), p50 $(value index_p50_ms), max $(value index_max_ms))"; else bad "bench: index_ms '$index_ms' is over 30 (first $(value index_first_ms), p50 $(value index_p50_ms), max $(value index_max_ms))"; fi
if at_most "$p95" 16; then ok "bench: keystroke_p95_ms $p95 <= 16 (p50 $(value keystroke_p50_ms), max $(value keystroke_max_ms))"; else bad "bench: keystroke_p95_ms '$p95' is over 16"; fi
if [ "$(part bench | tail -n 1)" = "rc=0" ] && [ "$(value within_budget)" = true ]; then
  ok "bench: within_budget true, exit status 0"
else
  bad "bench: '$(part bench | tail -n 2 | tr '\n' ' ')'"
fi

exit $fail
