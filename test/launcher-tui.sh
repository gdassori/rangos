#!/bin/sh
# T08.14 end-to-end: the launcher's text skin and its plain mode (D08.10), `rang launcher`.
#   test/launcher-tui.sh    needs out/<PRODUCT_ID>.efi and out/views-test.log (./build.sh all)
# Three halves, each printing "ok   - ..." or "FAIL - ..." lines:
#   1. the buffer tests of the crate `launcher` (the 76-column box, the selected row, the
#      footer's argv, sanitised names), read from the log the build keeps: they are not run
#      a second time here;
#   2. the plain mode, the command of the Done-check as it is written, in a boot of its own:
#      the numbered matches, the argv it would run, and no escape sequence in the output;
#   3. one more boot. As root: the size of the helper, the plain mode's output byte for
#      byte in a file, and the box drawn on vt1, where the cells the kernel stored are read
#      back (the mark of the selected row and the box's lines must each be a glyph of the
#      console's font, not a stand-in). Then, as the default user, test/launcher-tui-guest.sh:
#      the box in a tmux terminal, driven with keys (`tm`, Esc, a fixture that records its
#      arguments, one that exits 3, the line with shell syntax, Ctrl-Z, the time to the
#      first frame).
set -u
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
cd "$ROOT" || exit 1
[ $# -eq 0 ] || { echo "usage: $0" >&2; exit 2; }

fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }

# ---- 1. the buffer tests, from the build's log ----
log=${VIEWS_TEST_LOG:-$ROOT/out/views-test.log}
unit=
if [ -f "$log" ]; then
  unit=$(awk '/Running unittests src\/lib\.rs \(.*\/launcher-[0-9a-f]+\)/ { on = 1 } on { print } on && /^test result:/ { exit }' "$log")
fi
if [ -z "$unit" ]; then
  bad "the unit tests of the crate launcher are not in $log (./build.sh views writes it)"
else
  for t in buffer_the_box_is_76_columns_wide buffer_the_box_on_other_sizes buffer_the_selected_row \
           buffer_the_footer_is_the_argv buffer_names_are_sanitised \
           buffer_sources_that_are_not_there_draw_an_empty_box \
           plain_tab_lists_the_matches_and_enter_says_what_would_run plain_output_is_sanitised \
           keys_the_shell_is_the_login_shell_of_the_account; do
    if printf '%s\n' "$unit" | grep -q "^test skin_tests::$t \.\.\. ok\$"; then
      ok "cargo test -p launcher: skin_tests::$t"
    else
      bad "cargo test -p launcher: skin_tests::$t did not pass"
    fi
  done
  result=$(printf '%s\n' "$unit" | grep '^test result:')
  case "$result" in
    'test result: ok. '*' passed; 0 failed; 0 ignored;'*) ok "cargo test -p launcher: $result" ;;
    *) bad "cargo test -p launcher: '$result'" ;;
  esac
fi

[ -f "${IMAGE:-$ROOT/out/$PRODUCT_ID.efi}" ] || { bad "no image: run ./build.sh all first"; exit 1; }
esc=$(printf '\033')

# ---- 2. the plain mode, as the Done-check writes it ----
out=$("$TESTDIR/run.sh" 'printf "tm\t\n" | TERM=dumb rang launcher --plain --dry-run' 2>&1)
rc=$?
printf '%s\n' "$out" | sed 's/^/  | /'
plain=$(printf '%s\n' "$out" | tr -d '\r')
[ "$rc" -eq 0 ] || bad "the plain mode: exit status $rc"
if printf '%s\n' "$plain" | grep -Eq '^ *1  tmux +program +run /usr/bin/tmux$'; then
  ok "plain mode, Tab: the matches as numbered lines, the first '$(printf '%s\n' "$plain" | grep -E '^ *1  ' | head -n 1 | tr -s ' ')'"
else
  bad "plain mode, Tab: no line '1  tmux  program  run /usr/bin/tmux'"
fi
if printf '%s\n' "$plain" | grep -qx 'would run: /usr/bin/tmux'; then
  ok "plain mode, Enter with --dry-run: 'would run: /usr/bin/tmux'"
else
  bad "plain mode, Enter with --dry-run: no line 'would run: /usr/bin/tmux'"
fi
n=$(printf '%s\n' "$out" | grep -c "$esc")
if [ "$n" -eq 0 ]; then ok "plain mode: no escape sequence in the output (grep -c ESC is 0)"; else bad "plain mode: $n line(s) of the output hold an ESC"; fi

# ---- 3. the size, vt1, and the box in a terminal ----
# The user half travels inside the command, as a here-document the root half writes to a
# file (qemu.py feeds the whole command base64-encoded).
guest="set -- $DEFAULT_USER
cat > /tmp/launcher-tui-user.sh <<'@@USER-HALF@@'
$(cat "$TESTDIR/view-wait.sh")
$(cat "$TESTDIR/launcher-tui-guest.sh")
@@USER-HALF@@
$(cat "$TESTDIR/launcher-tui-root.sh")"
rc=0
CMD_TIMEOUT=${CMD_TIMEOUT:-600} "$TESTDIR/run.sh" "$guest" || rc=$?
if [ "$rc" != 0 ]; then
  bad "the guest half ran to its end with every check passing (exit status $rc)"
fi
exit $fail
