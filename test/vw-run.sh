#!/bin/sh
# T07.3 end-to-end: the TUI renderer `vw run` (D07.2), driven in a pseudo-terminal with
# tmux send-keys / capture-pane.
#   test/vw-run.sh          boots out/<PRODUCT_ID>.efi and runs the scenario in the guest, as
#                           the default user, with the vw of the image (what CI runs)
#   test/vw-run.sh --host   runs the same scenario here, with out/bin/vw (VW=<path>
#                           overrides it); needs tmux, no VM
# The scenario is the second half of this file: for the VM the whole file is sent to the
# guest inside one command (test/run.sh feeds it over the serial console in chunks).
# The drawing itself is unit-tested with ratatui's TestBackend (views/vw/src/tui.rs).
set -u

if [ -z "${VW_RUN_SCENARIO:-}" ]; then
  ROOT=$(cd "$(dirname "$0")/.." && pwd)
  . "$ROOT/recipe.conf"
  if [ "${1:-}" = --host ]; then
    VW=${VW:-$ROOT/out/bin/vw}
    [ -x "$VW" ] || { echo "FAIL - $VW not found: run ./build.sh views first"; exit 1; }
    VW=$VW VW_RUN_SCENARIO=1 exec sh "$0"
  fi
  [ $# -eq 0 ] || { echo "usage: $0 [--host]" >&2; exit 2; }
  # In the guest the command is run by root, from a file the harness has already unlinked
  # (test/qemu.py): the scenario is written to a file of its own from a here-document,
  # run as the default user, and removed.
  eof=VW_RUN_SCENARIO_EOF
  CMD_TIMEOUT=300 exec "$ROOT/test/run.sh" "s=\$(mktemp /tmp/vw-run-scenario.XXXXXX) || exit 1
cat > \"\$s\" <<'$eof'
$(cat "$0")
$eof
chmod 644 \"\$s\"
if [ \"\$(id -u)\" = 0 ]; then
  su -s /bin/sh $DEFAULT_USER -c \"VW_RUN_SCENARIO=1 sh \$s\"
else
  VW_RUN_SCENARIO=1 sh \"\$s\"
fi
rc=\$?
rm -f \"\$s\"
exit \$rc"
fi

# ---- the scenario (host with --host, or the guest) ----
VW=${VW:-vw}
command -v "$VW" >/dev/null || { echo "FAIL - no vw ($VW)"; exit 1; }
command -v tmux >/dev/null || { echo "FAIL - no tmux"; exit 1; }
echo "scenario as $(id -un) with $(command -v "$VW"), $(tmux -V)"

tmp=$(mktemp -d /tmp/vwrun.XXXXXX)
T="tmux -L vwrun$$"
cleanup() { $T kill-server 2>/dev/null; rm -rf "$tmp"; }
trap cleanup EXIT

fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
screen() { $T capture-pane -p -t vw; }
show() { echo "--- screen ---"; screen | sed 's/^/  | /'; echo "--------------"; }
# wait_for <seconds> <fixed string>: until the screen shows it
wait_for() {
  n=$(( $1 * 5 ))
  while [ "$n" -gt 0 ]; do
    screen | grep -qF -- "$2" && return 0
    n=$((n - 1)); sleep 0.2
  done
  return 1
}
# expect <what> <seconds> <fixed string>
expect() { if wait_for "$2" "$3"; then ok "$1"; else bad "$1: no '$3' on the screen within $2s"; show; fi; }
title() { $T display-message -p -t vw '#{pane_title}'; }
key() { $T send-keys -t vw "$@"; }
# type <command line>: run it in the shell of the pane
type_cmd() { $T send-keys -t vw -l "$1"; $T send-keys -t vw Enter; }
# The command line of a process started by the view, if it is still there.
running() {
  for p in /proc/[0-9]*; do
    { tr '\0' ' ' < "$p/cmdline"; } 2>/dev/null | grep -q "^$1" && return 0
  done
  return 1
}

mkdir "$tmp/d"
: > "$tmp/d/a b; touch pwn"
: > "$tmp/d/beta"
echo "first log line" > "$tmp/log"
# The sources: a clock that changes every second, an OSC 0 "set the title" sequence, a
# directory listing with a far-away timer (it only changes on screen when the view
# refreshes after an action), a stream. The action removes the selected file.
cat > "$tmp/main.view" <<EOF
view "Run test"
text esc "Esc" <- printf '\\033]0;x\\007'
table clock "Clock" <- date +%s | cols now  every 1s
table items "Items" <- ls -1 $tmp/d | cols name  every 60s
button "Remove" -> rm -- $tmp/d/{items.name}  confirm
log tail "Log" <- tail -f $tmp/log
EOF
printf 'view "Broken"\ntable t <- ls | cols a\nbutton "b" -> rm {t.nope}\n' > "$tmp/broken.view"
printf 'view "Fails"\ntable t <- sh -c "exit 3"\n' > "$tmp/fails.view"

$T new-session -d -s vw -x 100 -y 30 || { echo "FAIL - cannot start tmux"; exit 1; }

# 0. Control: this harness sees a title change when the sequence reaches the terminal.
type_cmd "printf '\\033]0;ctl\\007'"
n=25; while [ "$(title)" != ctl ] && [ "$n" -gt 0 ]; do n=$((n - 1)); sleep 0.2; done
if [ "$(title)" = ctl ]; then ok "control: a raw OSC 0 in the pane sets the title ('$(title)')"; else bad "control: the title is '$(title)', not 'ctl'"; fi

# 1. The view opens: title bar, both tables, the stream.
type_cmd "$VW run $tmp/main.view; echo RC1=\$?"
expect "the view opens (title bar)" 15 " Run test"
expect "the table shows its rows, first one selected" 10 "> a b; touch pwn"
expect "the stream shows its line" 10 "first log line"
echo "second log line" >> "$tmp/log"
expect "the stream follows the file" 10 "second log line"

# 2. Sanitising: the OSC 0 from a source is drawn as text and the title is unchanged.
expect "the escape sequence is drawn as text" 10 'Esc: ^[]0;x^G'
if [ "$(title)" = ctl ]; then ok "the title is still '$(title)'"; else bad "the title became '$(title)'"; fi

# 3. Refresh on a timer: the clock table shows a later second.
clock() { screen | sed -n '/Clock/{n;n;s/^> *\([0-9][0-9]*\) *$/\1/p;}'; }
c1=$(clock); sleep 2.4; c2=$(clock)
if [ -n "$c1" ] && [ -n "$c2" ] && [ "$c2" -gt "$c1" ]; then ok "the clock table refreshed ($c1 -> $c2)"; else bad "the clock table did not refresh ('$c1' -> '$c2')"; show; fi

# 4. Tab to the button, Enter: the confirm modal prints the exact argv, one element quoted.
argv="rm -- '$tmp/d/a b; touch pwn'"
key Tab; key Tab
expect "Tab moves the focus to the button" 5 ">[ Remove ]<"
key Enter
expect "Enter opens the confirm modal" 5 "Confirm: Remove"
if screen | grep -qF -- " $argv "; then ok "the modal shows the exact argv: $argv"; else bad "the modal does not show: $argv"; show; fi
expect "the default focus is on No" 5 ">[ No ]<  [ Yes ]"
show

# 4b. The terminal shrinks below 40 columns under the open modal: the view only says so,
# and y is not taken as an answer to a question that is not on screen.
$T resize-window -t vw -x 30 -y 30
expect "below 40 columns the view only says so" 5 "terminal too small"
if screen | grep -qF -e "Confirm" -e "pwn"; then bad "the modal is still drawn on a terminal that is too small"; show; else ok "nothing of the modal is drawn"; fi
key y; key Tab; key Enter
sleep 1
if [ -e "$tmp/d/a b; touch pwn" ]; then ok "y and Enter on a hidden modal ran nothing"; else bad "the file is gone: the action ran while its confirmation was hidden"; fi
$T resize-window -t vw -x 100 -y 30
expect "back at 100 columns the same modal is there" 5 "Confirm: Remove"
expect "its focus is still on No" 5 ">[ No ]<  [ Yes ]"

# 5. n cancels: nothing ran.
key n
expect "n cancels" 5 "Remove: not run: cancelled"
if [ -e "$tmp/d/a b; touch pwn" ]; then ok "the file is still there after n"; else bad "the file is gone after n"; fi

# 6. Enter, y: the action runs, the table refreshes (its own timer is 60 s away).
key Enter
expect "Enter opens the modal again" 5 "Confirm: Remove"
key y
expect "y runs the action: ok in the status bar" 10 "Remove: ok"
expect "the table refreshed after the action" 10 "Items 1 rows"
if screen | grep -qF "> beta" && ! screen | grep -qF "a b; touch pwn"; then ok "the removed row is gone, the next one is selected"; else bad "the table still shows the old rows"; fi
show
if [ ! -e "$tmp/d/a b; touch pwn" ] && [ -e "$tmp/d/beta" ]; then ok "exactly the selected file was removed"; else bad "wrong files in $tmp/d: $(ls "$tmp/d")"; fi
# No shell ran the value: `touch pwn` created nothing (the directory of the file, the
# working directory of commands, the directory of the pane).
if [ ! -e "$tmp/d/pwn" ] && [ ! -e "$tmp/pwn" ] && [ ! -e "${HOME:-/}/pwn" ] && [ ! -e pwn ]; then ok "no 'pwn' file: the value stayed one argv element"; else bad "a 'pwn' file exists"; fi

# 7. q quits with 0, and the stream's process is stopped.
if running "tail -f $tmp/log"; then ok "the stream's process runs while the view is open"; else bad "no 'tail -f $tmp/log' process"; fi
key q
expect "q quits: exit code 0" 10 "RC1=0"
n=20; while running "tail -f $tmp/log" && [ "$n" -gt 0 ]; do n=$((n - 1)); sleep 0.2; done
if running "tail -f $tmp/log"; then bad "the stream's process is still running after quit"; else ok "the stream's process was stopped on quit"; fi

# 8. Ctrl-c: 130.
type_cmd "$VW run $tmp/main.view; echo RC2=\$?"
expect "the view opens again" 15 "> beta"
key C-c
expect "Ctrl-c quits: exit code 130" 10 "RC2=130"

# 9. A file that fails check: the check lines, exit 1, the TUI never opens.
type_cmd "clear; $VW run $tmp/broken.view; echo RC3=\$?"
expect "vw run broken.view; echo \$? prints 1" 10 "RC3=1"
if screen | grep -qF "broken.view:3:18: error: field \`nope\` is not in cols of \`t\` (a)"; then ok "the check line is printed"; else bad "no check line"; show; fi
out=$("$VW" run "$tmp/broken.view" 2>&1); rc=$?
if [ "$rc" -eq 1 ] && ! printf %s "$out" | grep -q "$(printf '\033')"; then ok "exit 1 and no escape sequence in the output"; else bad "exit $rc or an escape sequence: $out"; fi

# 10. --until: the view runs until the path appears, then exits 0 (X9).
type_cmd "clear; $VW run --until $tmp/next $tmp/main.view; echo RC4=\$?"
expect "the view opens with --until" 15 "> beta"
sleep 1.5
if screen | grep -qF " Run test" && ! screen | grep -q "RC4="; then ok "it keeps running while the path is missing"; else bad "it ended before the path appeared"; show; fi
: > "$tmp/next"
expect "--until: exit code 0 once the path appears" 5 "RC4=0"

# 11. The other exit codes, and the snapshot.
code() { want=$1; what=$2; shift 2; "$@" >"$tmp/out" 2>&1 </dev/null; rc=$?
  if [ "$rc" -eq "$want" ]; then ok "$what: exit $rc"; else bad "$what: exit $rc, wanted $want: $(cat "$tmp/out")"; fi; }
code 2 "a missing file" "$VW" run "$tmp/none.view"
code 2 "bad usage" "$VW" run
code 3 "not a terminal" "$VW" run "$tmp/main.view"
code 4 "an unknown name" "$VW" run no-such-view-zz9
code 5 "--once with a failing source" "$VW" run --once "$tmp/fails.view"
code 0 "--once" "$VW" run --once "$tmp/main.view"
if grep -qF "  beta" "$tmp/out" && grep -qF '  ^[]0;x^G' "$tmp/out" && ! grep -q "$(printf '\033')" "$tmp/out"; then ok "the snapshot has the rows, sanitised"; else bad "snapshot: $(cat "$tmp/out")"; fi

[ "$fail" -eq 0 ] && echo "PASS: vw run" || echo "FAILED: vw run"
exit $fail
