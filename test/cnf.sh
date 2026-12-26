#!/bin/sh
# T05.6: the lookup for a command that is not found (`ao which`, `rang cnf`; D05.6) and the
# function that makes the shell call it, in the booted live image, as the default user.
#
# Usage: test/cnf.sh        boots out/<product id>.efi under QEMU, twice (see below)
#
# The shell. No variant ships bash: the account's shell is /bin/sh, busybox ash, and that
# is the shell a person gets. The clauses of the Done-check that say "typing" are shown by
# typing into that shell, started as a login shell in a tmux pane, with tmux send-keys and
# capture-pane (the way test/vw-run.sh drives a view). What bash does is the second boot.
#
# First boot, no network interface. The Done-check, one line each, starting "Done-check":
#   1. typing `htop` prints the install line and asks; nothing is installed by an answer of
#      nothing, and an answer of `a` runs `ao`, which says its own no here;
#   2. typing `fdfind` suggests `fd`;
#   3. typing `htpo` suggests `htop`;
#   4. typing `xyzzy` with no agent prints one line on stderr;
#   5. `time rang cnf htop`: what `time` of the image prints, for the first run after the
#      caches were dropped (cold) and for ten more (warm); every reading is under 50 ms,
#      and so is each of 100 runs on average. The same for `rang cnf xyzzy`, which goes
#      through every local step and finds nothing. `time` here counts hundredths of a
#      second, so "under 50 ms" is a reading of 0.04 s or less;
#   6. `learned.cmd` gains a line after an accepted answer of an agent: the file before and
#      after, exactly one line more; a refused answer adds nothing.
# and the open clause of T06.8, its line starting "T06.8": a stub agent `echo-agent` with
# `ask echo {prompt}` is used by `rang cnf`.
# Around them: the database is in the image at the path the lookup and `vw catalog build`
# both read, root's, mode 644, and `vw cmd check` accepts it; the one line where no person
# is asked; what an agent says reaches the terminal with its control characters made
# harmless (a sequence that would set the title of the terminal does not); an agent that
# needs the network is never asked by the lookup; the install line does what it says (an
# entry of the sandbox has none, a package named `which` gets `ao add -- which`, the one
# named `mise` `ao --core mise`, the word `mise` itself `ao mise`, a command of a toolchain
# `ao mise <tool>`, with no mise started by the lookup); the PATH
# is read as the shell reads it, and a near name is suggested only if it is a command.
# The scenario runs with a home directory of its own under /tmp: in this boot, which has no
# data disk, the account cannot write its own home. That a line of learned.cmd in the real
# home is read is shown on the installed system (test/cnf-installed.sh).
#
# Second boot, with a network interface, for one question only: does bash, once it is
# installed, read /etc/bash/cnf.sh? bash is installed there by root with apk, from the
# branch of the recipe (test scaffolding: nothing of this is in the image), and the same
# word is typed into `bash --norc` (bash's own message), into `bash` with the file moved
# away (bash's own message), into `bash` (the lookup), and into `bash -l` (the lookup).
set -u

if [ -z "${CNF_SCENARIO:-}" ]; then
  ROOT=$(cd "$(dirname "$0")/.." && pwd)
  . "$ROOT/recipe.conf"
  [ $# -eq 0 ] || { echo "usage: $0" >&2; exit 2; }
  # In the guest the command is run by root, from a file the harness has already unlinked
  # (test/qemu.py): the scenario is written to a file of its own from a here-document and
  # run as the default user. The end mark is spelled through a variable, so that it is not
  # a line of this file.
  eof=CNF_EOF
  # boot <commands of root, after the scenario is written to $s/scenario.sh>
  boot() {
    "$ROOT/test/run.sh" "s=\$(mktemp -d /tmp/cnf.XXXXXX) || exit 1
cat > \"\$s/scenario.sh\" <<'SCENARIO_$eof'
$(cat "$0")
SCENARIO_$eof
chmod -R a+rX \"\$s\"
as_user() { su -s /bin/sh $DEFAULT_USER -c \"PRODUCT_ID=$PRODUCT_ID \$1 sh \$s/scenario.sh\"; }
$1
rm -rf \"\$s\"
exit \$rc"
  }
  rc=0
  echo "== boot 1: no network interface =="
  ( unset NET; export CMD_TIMEOUT=600; boot "sync; echo 3 > /proc/sys/vm/drop_caches
as_user CNF_SCENARIO=lookup; rc=\$?" ) || rc=1
  echo "== boot 2: with a network interface, bash installed by the test =="
  ( export NET=1 CMD_TIMEOUT=600; boot "rc=0
n=30; while ! ip route show default 2>/dev/null | grep -q default && [ \$n -gt 0 ]; do n=\$((n - 1)); sleep 1; done
echo \"address: [\$(ip -4 addr show eth0 2>/dev/null | awk '/inet / {print \$2}')]\"
got=1; n=3
while [ \$got -ne 0 ] && [ \$n -gt 0 ]; do
  apk add -q --no-progress -X $ALPINE_MIRROR/$ALPINE_BRANCH/main bash; got=\$?
  n=\$((n - 1)); [ \$got -eq 0 ] || sleep 5
done
if [ \$got -eq 0 ]; then
  echo \"ok   - scaffolding: root installed bash in the guest with apk (\$(apk info -e bash 2>/dev/null) is there now; nothing of this is in the image)\"
else
  echo \"FAIL - scaffolding: root could not install bash in the guest\"; rc=1
fi
mv /etc/bash/cnf.sh /etc/bash/cnf.sh.away || rc=1
as_user 'CNF_SCENARIO=bash CNF_FILE=away' || rc=1
mv /etc/bash/cnf.sh.away /etc/bash/cnf.sh || rc=1
as_user 'CNF_SCENARIO=bash CNF_FILE=there' || rc=1" ) || rc=1
  if [ "$rc" -eq 0 ]; then echo "cnf.sh: both boots passed"; else echo "cnf.sh: FAILURES above"; fi
  exit "$rc"
fi

# ---- in the guest, as the default user ----
ID=$PRODUCT_ID
command -v tmux >/dev/null || { echo "FAIL - no tmux"; exit 1; }
tmp=$(mktemp -d /tmp/cnfrun.XXXXXX) || exit 1
# The scenario has a home of its own, as test/agent-plugin.sh has: without a data disk the
# home of the live session is root's and the account cannot write there (see the report of
# T05.6), and what the lookup keeps for a person (learned.cmd, the cache) and the agents
# of the person are files of the home.
real_home=$HOME
mkdir "$tmp/home" || exit 1
export HOME="$tmp/home"
cd "$HOME" || { echo "FAIL - no home directory ($HOME)"; exit 1; }
T="tmux -L cnf$$"
cfg=$HOME/.config/$ID
mine=$HOME/.local/share/$ID/commands
learned=$mine/learned.cmd
cache=$HOME/.cache/$ID/cnf.tsv
cleanup() {
  $T kill-server 2>/dev/null
  rm -f "$cfg/agents.d/echo-agent.agent" "$cfg/agents.d/stand-in.agent" "$cfg/agents.d/far-agent.agent" "$learned" "$cache"
  [ -z "${had_choice:-}" ] || { if [ "$had_choice" = none ]; then rm -f "$cfg/agent"; else printf '%s\n' "$had_choice" > "$cfg/agent"; fi; }
  rm -rf "$tmp"
}
trap cleanup EXIT

fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
screen() { $T capture-pane -p -J -t cnf; }
show() { echo "--- screen ---"; screen | grep -v '^$' | sed 's/^/  | /'; echo "--------------"; }
# wait_for <seconds> <fixed string>: until the screen shows it
wait_for() {
  n=$(( $1 * 5 ))
  while [ "$n" -gt 0 ]; do
    screen | grep -qF -- "$2" && return 0
    n=$((n - 1)); sleep 0.2
  done
  return 1
}
title() { $T display-message -p -t cnf '#{pane_title}'; }
key() { $T send-keys -t cnf "$@"; }
# say <text>: typed into the pane, without Enter
say() { $T send-keys -t cnf -l "$1"; }
# typed <tag> <command line>: on a cleared screen, the line is typed into the shell of the
# pane, followed by an echo of its exit status as "RC-<tag>=<status>".
typed() {
  say "clear"; key Enter
  c=25; while [ "$(screen | grep -c .)" -gt 1 ] && [ "$c" -gt 0 ]; do c=$((c - 1)); sleep 0.2; done
  $T clear-history -t cnf
  say "$2; echo \"RC-$1=\$?\""; key Enter
}
# ended <tag> <status>: within 20 s the screen shows that the line ended with the status.
ended() { wait_for 20 "RC-$1=$2"; }
# printed <tag>: what the line printed, the lines between the one that was typed and the
# one with its status.
printed() { screen | awk -v typed="echo \"RC-$1=" -v end="RC-$1=" 'index($0, end) == 1 { exit } found { print } index($0, typed) { found = 1 }'; }
# on_screen <fixed string>...: every one is a whole line of the screen.
on_screen() { for l in "$@"; do screen | grep -qxF -- "$l" || return 1; done; }
# asked <fixed string>: the screen shows a line that starts with it (a question: what is
# typed as the answer follows on the same line).
asked() { screen | grep -qF -- "$1"; }
packages() { apk info 2>/dev/null | sort | sha256sum | cut -d' ' -f1; }
lines_of() { if [ -e "$1" ]; then wc -l < "$1"; else echo "no file"; fi; }

if [ "$CNF_SCENARIO" = bash ]; then
  # ---- boot 2: what bash reads ----
  $T new-session -d -s cnf -x 200 -y 50 || { echo "FAIL - cannot start tmux"; exit 1; }
  sleep 0.5
  own="bash: htop: command not found"
  # in_bash <tag> <bash command line>: bash is started in the pane, `htop` is typed into
  # it, an answer of nothing is given if the lookup asks, and bash is left.
  in_bash() {
    typed "$1" "$2"
    sleep 1
    say "PS1='bash-is-up> '"; key Enter
    wait_for 10 'bash-is-up> ' || return 1
    say "htop"; key Enter
    n=50
    while [ "$n" -gt 0 ]; do
      if asked "[N] nothing:"; then key Enter; break; fi
      if screen | grep -qxF -- "$own"; then break; fi
      n=$((n - 1)); sleep 0.2
    done
    sleep 0.5
    got=$(screen)
    say "exit"; key Enter
    ended "$1" 127 || ended "$1" 0
  }
  lookup_lines() {
    printf '%s\n' "$got" | grep -qxF "htop: command not found." && printf '%s\n' "$got" | grep -qxF "Install with: ao htop" && ! printf '%s\n' "$got" | grep -qxF "$own"
  }
  if [ "$CNF_FILE" = away ]; then
    echo "scenario as $(id -un): $(bash --version | head -n 1)"
    in_bash norc "bash --norc"
    if printf '%s\n' "$got" | grep -qxF "$own" && ! printf '%s\n' "$got" | grep -qF "Install with"; then
      ok "control: in \`bash --norc\`, which reads no file, htop gets bash's own line: $own"
    else
      bad "control: in \`bash --norc\`, which reads no file, htop gets bash's own line"; printf '%s\n' "$got" | grep -v '^$' | sed 's/^/  | /'
    fi
    in_bash away "bash"
    if [ ! -e /etc/bash/cnf.sh ] && printf '%s\n' "$got" | grep -qxF "$own" && ! printf '%s\n' "$got" | grep -qF "Install with"; then
      ok "control: with /etc/bash/cnf.sh moved away, htop in an interactive bash gets bash's own line too"
    else
      bad "control: with /etc/bash/cnf.sh moved away, htop in an interactive bash gets bash's own line too"; printf '%s\n' "$got" | grep -v '^$' | sed 's/^/  | /'
    fi
  else
    in_bash there "bash"
    if [ "$(stat -c '%a %U:%G' /etc/bash/cnf.sh)" = "644 root:root" ] && lookup_lines; then
      ok "bash, once installed, reads /etc/bash/cnf.sh (root's, mode 644): htop typed into an interactive bash that is no login shell gets the lookup, 'Install with: ao htop', and the question"
    else
      bad "bash, once installed, reads /etc/bash/cnf.sh: htop typed into an interactive bash that is no login shell gets the lookup"; printf '%s\n' "$got" | grep -v '^$' | sed 's/^/  | /'
    fi
    in_bash login "bash -l"
    if lookup_lines; then
      ok "a login bash (bash -l) gets the lookup as well"
    else
      bad "a login bash (bash -l) gets the lookup as well"; printf '%s\n' "$got" | grep -v '^$' | sed 's/^/  | /'
    fi
  fi
  exit "$fail"
fi

# ---- boot 1: the lookup ----
echo "scenario as $(id -un) with the home $HOME, $(tmux -V)"
if [ -w "$real_home" ]; then echo "note: the account's own home, $real_home, can be written in this boot"; else echo "note: the account's own home, $real_home, cannot be written by $(id -un) in this boot ($(stat -c '%U:%G %a' "$real_home" 2>/dev/null)); the scenario's home is used"; fi

# --- Done-check 5 comes first: the first run is the cold one. ---
# cs <file>: the `real` line of `time` in the file, as hundredths of a second.
cs() { awk '$1 == "real" { m = $2; sub(/m$/, "", m); s = $3; sub(/s$/, "", s); printf "%d\n", m * 6000 + s * 100 + 0.5 }' "$1"; }
# timed <name>: sets $first (the first run), $worst (of ten more), $each (the mean of 100
# runs, in tenths of a millisecond) and $slow (1 if any reading is 5 hundredths or more).
timed() {
  slow=0
  time rang cnf "$1" 2> "$tmp/time.first"
  first=$(cs "$tmp/time.first")
  echo "time rang cnf $1, the first run:"; sed 's/^/  | /' "$tmp/time.first"
  worst=0; i=0
  while [ "$i" -lt 10 ]; do
    time rang cnf "$1" 2> "$tmp/time.warm"
    c=$(cs "$tmp/time.warm")
    [ -n "$c" ] || c=999
    [ "$c" -le "$worst" ] || worst=$c
    i=$((i + 1))
  done
  echo "time rang cnf $1, the last of ten more runs:"; sed 's/^/  | /' "$tmp/time.warm"
  time sh -c 'i=0; while [ "$i" -lt 100 ]; do rang cnf "$0" 2>/dev/null; i=$((i + 1)); done' "$1" 2> "$tmp/time.hundred"
  each=$(cs "$tmp/time.hundred")
  [ -n "$first" ] && [ "$first" -lt 5 ] && [ "$worst" -lt 5 ] && [ -n "$each" ] && [ "$each" -lt 500 ] || slow=1
}
# ms <hundredths of a second>
ms() { echo "$(( $1 * 10 )) ms"; }
timed htop
if [ "$slow" -eq 0 ]; then
  ok "Done-check 5: time rang cnf htop is under 50 ms: \`real\` reads $(ms "$first") for the first run after the caches were dropped (cold), at most $(ms "$worst") for each of ten more (warm), and 100 runs take $(ms "$each"), $((each / 10)).$((each % 10)) ms each"
else
  bad "Done-check 5: time rang cnf htop is under 50 ms (first ${first:-?}, worst of ten ${worst:-?}, 100 runs ${each:-?}, in hundredths of a second)"; cat "$tmp/time.first" "$tmp/time.warm" "$tmp/time.hundred"
fi
timed xyzzy
if [ "$slow" -eq 0 ]; then
  ok "and for a name that goes through every local step and finds nothing, time rang cnf xyzzy: $(ms "$first") the first run, at most $(ms "$worst") for each of ten more, 100 runs take $(ms "$each"), $((each / 10)).$((each % 10)) ms each"
else
  bad "time rang cnf xyzzy is under 50 ms (first ${first:-?}, worst of ten ${worst:-?}, 100 runs ${each:-?}, in hundredths of a second)"; cat "$tmp/time.first" "$tmp/time.warm" "$tmp/time.hundred"
fi

# --- The shell a person gets, and what the image holds. ---
shell=$(awk -F: -v u="$(id -un)" '$1 == u { print $7 }' /etc/passwd)
if [ "$shell" = /bin/sh ] && [ "$(readlink -f /bin/sh)" = /bin/busybox ] && ! command -v bash >/dev/null; then
  ok "the shell of the account $(id -un) is $shell, which is busybox ash ($(busybox | head -n 1 | cut -d' ' -f1-2)); there is no bash in the image"
else
  bad "the shell of the account $(id -un) is /bin/sh, busybox ash, and there is no bash in the image (shell: $shell -> $(readlink -f "$shell"); bash: $(command -v bash))"
fi
db=/usr/share/$ID/commands
wrong=$(find "$db" -mindepth 1 \( ! -type f -o ! -user 0 -o ! -group 0 -o ! -perm 644 \) 2>/dev/null | head -n 3)
if [ "$(stat -c '%a %U:%G' "$db" 2>/dev/null)" = "755 root:root" ] && [ -z "$wrong" ] && [ -s "$db/apk.cmd" ] && [ -s "$db/ATTRIBUTION" ] &&
  grep -q '^htop apk htop ' "$db/apk.cmd"; then
  ok "the commands database is in the image: $db, root's, mode 755, $(ls "$db"/*.cmd | wc -l) files of commands and ATTRIBUTION, each root's, mode 644, $(cat "$db"/*.cmd | grep -c .) lines, $(cat "$db"/* | wc -c) bytes"
else
  bad "the commands database is in the image: $db, root's, each file mode 644"; ls -lan "$db"; echo "$wrong"
fi
if command -v vw >/dev/null && vw cmd check "$db" > "$tmp/check" 2>&1; then
  ok "vw cmd check accepts it as it is in the image"
else
  bad "vw cmd check accepts it as it is in the image"; head -n 5 "$tmp/check"
fi
# The catalogue builder looks for the database at the same path when it is given none
# (F67). Built in full with no seed, its entry for tmux has the text of the database's
# line; with an empty directory named as the database it has another text.
mkdir "$tmp/none" "$tmp/cat" "$tmp/cat.without"
vw catalog build --full --seed "$tmp/none" --no-help --path /usr/bin --out "$tmp/cat" > "$tmp/catalog.out" 2>&1
vw catalog build --full --seed "$tmp/none" --no-help --path /usr/bin --out "$tmp/cat.without" --commands "$tmp/none" >> "$tmp/catalog.out" 2>&1
with=$(grep '^tmux ' "$tmp/cat/built.cat" 2>/dev/null)
without=$(grep '^tmux ' "$tmp/cat.without/built.cat" 2>/dev/null)
if grep -qxF 'tmux apk tmux "Terminal multiplexer"' "$db/apk.cmd" && [ "${with#tmux \"Terminal multiplexer\" }" != "$with" ] &&
  [ -n "$without" ] && [ "${without#tmux \"Terminal multiplexer\" }" = "$without" ]; then
  ok "vw catalog build, given no --commands, reads the same directory: its entry for tmux has the database's text ($with); with an empty directory named instead it has not ($without)"
else
  bad "vw catalog build, given no --commands, reads the same directory (with: $with; without: $without)"; cat "$tmp/catalog.out"
fi
if [ "$(stat -c '%a %U:%G' /etc/profile.d/cnf.sh 2>/dev/null)" = "644 root:root" ] && grep -q '^command_not_found_handle() {$' /etc/profile.d/cnf.sh; then
  ok "/etc/profile.d/cnf.sh, root's, mode 644, defines command_not_found_handle, the function busybox ash calls for a command it does not find"
else
  bad "/etc/profile.d/cnf.sh, root's, mode 644, defines command_not_found_handle"; ls -lan /etc/profile.d
fi

# --- Where no person is asked: one line on stderr, nothing on stdout. ---
# one <name> <exit status> <line> <program...>
one() {
  o_name=$1; o_rc=$2; o_line=$3; shift 3
  "$@" "$o_name" < /dev/null > "$tmp/out" 2> "$tmp/err"
  o_got=$?
  if [ "$o_got" -eq "$o_rc" ] && [ ! -s "$tmp/out" ] && [ "$(cat "$tmp/err")" = "$o_line" ]; then
    ok "$* $o_name, no terminal: exit $o_rc, nothing on stdout, one line on stderr: $o_line"
  else
    bad "$* $o_name, no terminal: exit $o_rc, nothing on stdout, one line on stderr: $o_line (exit $o_got)"; cat "$tmp/out" "$tmp/err"
  fi
}
one htop 0 "htop: command not found (try: ao htop)" rang cnf
one htop 0 "htop: command not found (try: ao htop)" ao which
one fdfind 0 "fdfind: command not found (it is called fd here; try: ao fd)" rang cnf
one htpo 0 "htpo: command not found (did you mean htop? try: ao htop)" rang cnf
one xyzzy 1 "xyzzy: command not found" rang cnf
one tmux 0 "tmux: installed, /usr/bin/tmux" rang cnf
rang cnf --json htop > "$tmp/out" 2> "$tmp/err"
if [ $? -eq 0 ] && [ ! -s "$tmp/err" ] &&
  [ "$(cat "$tmp/out")" = '{"command":"htop","status":"known","route":"apk","target":"htop","install":"ao htop","install_argv":["/usr/bin/ao","add","--","htop"],"try_argv":["/usr/bin/ao","try","--","htop"],"description":"Display dynamic real-time information about running processes"}' ]; then
  ok "rang cnf --json htop prints one object: $(cat "$tmp/out")"
else
  bad "rang cnf --json htop prints one object"; cat "$tmp/out" "$tmp/err"
fi
# Both names are rows of their tables. ao prints one line per verb; rang, with 25 verbs,
# prints them by group, and `rang cnf --help` starts with the row.
if ao --help | grep -q '^  which  *say what a command that was not found is and how to get it$' &&
  rang --help | grep -qE '^  software: (.* )?cnf( |$)' &&
  [ "$(rang cnf --help 2>&1 | sed -n 1p)" = "rang cnf: the same as ao which: what a command that was not found is" ] &&
  [ "$(ao which --help 2>&1 | sed -n 2p)" = "usage: ao which [--json] <command>" ]; then
  ok "ao --help has the row \`which\`, rang --help names cnf in its group software, and rang cnf --help says it is the same as ao which"
else
  bad "ao --help has the row \`which\`, rang --help names cnf in its group software, and rang cnf --help says it is the same as ao which"; rang --help; rang cnf --help; ao --help | grep which
fi
# A shell that runs a script: the function is there in a login shell and asks nothing.
sh -lc 'htop' < /dev/null > "$tmp/out" 2> "$tmp/err"; got=$?
if [ "$got" -eq 127 ] && [ ! -s "$tmp/out" ] && [ "$(cat "$tmp/err")" = "htop: command not found (try: ao htop)" ]; then
  ok "sh -lc htop, a login shell that runs one line: the same one line, and the status of the command is 127"
else
  bad "sh -lc htop, a login shell that runs one line: the same one line, and the status of the command is 127 (exit $got)"; cat "$tmp/out" "$tmp/err"
fi

# --- Typing into the login shell of the account. ---
world=$(cat /etc/apk/world 2>/dev/null | sha256sum | cut -d' ' -f1)
before=$(packages)
SHELL=$shell $T new-session -d -s cnf -x 200 -y 50 || { echo "FAIL - cannot start tmux"; exit 1; }
sleep 0.5
typed shell 'echo "shell: $0 $-"'
ended shell 0
case "$(printed shell)" in
  "shell: -sh "*i*) ok "the pane runs the account's shell as an interactive login shell ($(printed shell))" ;;
  *) bad "the pane runs the account's shell as an interactive login shell"; show ;;
esac
# Control: this harness sees a title change when the sequence reaches the terminal.
typed ctl "printf '\\033]0;ctl\\007'"
ended ctl 0
n=25; while [ "$(title)" != ctl ] && [ "$n" -gt 0 ]; do n=$((n - 1)); sleep 0.2; done
if [ "$(title)" = ctl ]; then ok "control: a raw OSC 0 in the pane sets its title ('$(title)')"; else bad "control: the title is '$(title)', not 'ctl'"; fi

question="[a] ao htop   [t] ao try htop (gone when the session ends)   [N] nothing:"
typed htop htop
if wait_for 20 "$question" && on_screen "htop: command not found." \
  "htop is in the package htop: Display dynamic real-time information about running processes" "Install with: ao htop"; then
  ok "Done-check 1: typing htop, which the image does not have, prints the install line, 'Install with: ao htop', and asks: $question"
else
  bad "Done-check 1: typing htop prints the install line and asks"
fi
show
waiting=$(ps -o args | grep -c '^/usr/bin/ao which -- htop$')
key Enter
if ended htop 127 && [ "$waiting" -eq 1 ] && [ "$(packages)" = "$before" ] && ! command -v htop >/dev/null; then
  ok "while it asks, the lookup is the one program waiting (/usr/bin/ao which -- htop); an answer of nothing ends it, the typed command has status 127, and the installed packages are what they were"
else
  bad "an answer of nothing ends the lookup with status 127 and installs nothing (waiting: $waiting)"; show
fi
typed htopa htop
wait_for 20 "$question" || bad "typing htop a second time asks again"
say a; key Enter
if ended htopa 127 && printed htopa | grep -q '^ao: route core: htop$' && printed htopa | grep -q '^ao: .*; nothing was changed$' &&
  [ "$(packages)" = "$before" ] && [ "$(cat /etc/apk/world 2>/dev/null | sha256sum | cut -d' ' -f1)" = "$world" ]; then
  ok "an answer of a runs ao, and no other installer: '$(printed htopa | grep '^ao: route')', then ao's own refusal on this medium, '$(printed htopa | grep '^ao: .*nothing was changed$')'; the packages and /etc/apk/world are what they were"
else
  bad "an answer of a runs ao, which says its own no on this medium, and nothing is installed"; show
fi

typed fdfind fdfind
if wait_for 20 "[a] ao fd   [t] ao try fd (gone when the session ends)   [N] nothing:" &&
  on_screen "fdfind: command not found. The same program is called fd here, and fd is not installed." "fd is in the package fd: Find entries in the filesystem" "Install with: ao fd"; then
  ok "Done-check 2: typing fdfind suggests fd: 'The same program is called fd here', and 'Install with: ao fd'"
else
  bad "Done-check 2: typing fdfind suggests fd"
fi
show
key Enter
ended fdfind 127 || bad "an answer of nothing ends the lookup for fdfind with status 127"

typed htpo htpo
if ended htpo 127 && [ "$(printed htpo | sed -n 1p)" = "htpo: command not found. Did you mean htop?" ] &&
  [ "$(printed htpo | sed -n 2p)" = "htop is not installed: it is in the package htop: Display dynamic real-time information about running processes. Install with: ao htop" ] &&
  [ "$(printed htpo | wc -l)" -eq 2 ]; then
  ok "Done-check 3: typing the typo htpo suggests htop: 'Did you mean htop?', with its install line, and asks nothing"
else
  bad "Done-check 3: typing the typo htpo suggests htop"
fi
show

# No agent: none is chosen, and the shipped one is not installed.
had_choice=$(cat "$cfg/agent" 2>/dev/null || echo none)
nobody="xyzzy: command not found (not in the commands database; no agent that could be asked is installed: rang agent list)"
typed xyzzy xyzzy
if ended xyzzy 127 && [ "$(printed xyzzy)" = "$nobody" ]; then
  ok "Done-check 4: typing xyzzy with no agent prints one line: $nobody"
else
  bad "Done-check 4: typing xyzzy with no agent prints one line"
fi
show
typed xyzzy2 "xyzzy 2> $tmp/typed.err"
if ended xyzzy2 127 && [ -z "$(printed xyzzy2)" ] && [ "$(cat "$tmp/typed.err")" = "xyzzy: command not found" ]; then
  ok "and that line is on stderr: typed with 2> a file, the screen shows nothing and the file has one line, 'xyzzy: command not found'; status 127"
else
  bad "and that line is on stderr: typed with 2> a file, the screen shows nothing and the file has one line"; show; cat "$tmp/typed.err"
fi

# --- The install line is a command that does what it says (the person's layer has three
# entries for it: one of the sandbox, one for the package `which`, a verb of ao, and one for
# the package `mise`, a route of ao). ---
sandbox="the package chromium belongs in the sandbox, and ao has no sandbox route yet (T05.9)"
mkdir -p "$mine"
printf '%s\n' 'boxdemo apk chromium @box "A browser kept in the sandbox"' 'whichdemo apk which "Locate a program"' 'misedemo apk mise "Runtimes"' > "$mine/demo.cmd"
typed box boxdemo
if ended box 127 && vw cmd check "$mine/demo.cmd" > "$tmp/check" 2>&1 &&
  [ "$(printed box)" = "boxdemo: command not found.
boxdemo is in the package chromium: A browser kept in the sandbox
There is no install line: $sandbox." ]; then
  ok "typing a name whose entry is of the sandbox (@box) shows no line that installs into the core and asks nothing: 'There is no install line: $sandbox.'"
else
  bad "typing a name whose entry is of the sandbox (@box) shows no line that installs into the core and asks nothing"; cat "$tmp/check"
fi
show
rang cnf boxdemo < /dev/null > "$tmp/out" 2> "$tmp/err"; got=$?
rang cnf --json boxdemo > "$tmp/json" 2>> "$tmp/err"; got=$got$?
if [ "$got" = 00 ] && [ ! -s "$tmp/out" ] && [ "$(cat "$tmp/err")" = "boxdemo: command not found ($sandbox)" ] &&
  [ "$(cat "$tmp/json")" = "{\"command\":\"boxdemo\",\"status\":\"known\",\"route\":\"apk\",\"target\":\"chromium\",\"no_install\":\"$sandbox\",\"description\":\"A browser kept in the sandbox\"}" ]; then
  ok "the same without a terminal, in one line, and as JSON, where no_install says why there is no install: $(cat "$tmp/json")"
else
  bad "the same without a terminal, in one line, and as JSON, where no_install says why there is no install"; cat "$tmp/out" "$tmp/err" "$tmp/json"
fi
question_which="[a] ao add -- which   [t] ao try which (gone when the session ends)   [N] nothing:"
typed whichdemo whichdemo
if wait_for 20 "$question_which" && on_screen "whichdemo is in the package which: Locate a program" "Install with: ao add -- which"; then
  ok "a package named as a verb of ao gets the explicit form: 'Install with: ao add -- which', and the question names the same line: $question_which"
else
  bad "a package named as a verb of ao gets the explicit form: 'Install with: ao add -- which'"
fi
show
say a; key Enter
rang cnf --json whichdemo > "$tmp/json" 2> "$tmp/err"
if ended whichdemo 127 && printed whichdemo | grep -q '^ao: route core: which$' && printed whichdemo | grep -q '^ao: .*; nothing was changed$' && [ "$(packages)" = "$before" ] &&
  [ "$(cat "$tmp/json")" = '{"command":"whichdemo","status":"known","route":"apk","target":"which","install":"ao add -- which","install_argv":["/usr/bin/ao","add","--","which"],"try_argv":["/usr/bin/ao","try","--","which"],"description":"Locate a program"}' ]; then
  ok "an answer of a runs it and reaches ao's add with the package which ('$(printed whichdemo | grep '^ao: route')', then ao's own refusal on this medium); the JSON has the same line: $(cat "$tmp/json")"
else
  bad "an answer of a runs it and reaches ao's add with the package which; the JSON has the same line"; show; cat "$tmp/json" "$tmp/err"
fi
# T05.7: `ao add mise` is refused; the package of that name is asked for with --core.
question_mise="[a] ao --core mise   [t] ao try --core mise (gone when the session ends)   [N] nothing:"
for a in a t; do
  typed "misedemo$a" misedemo
  if wait_for 20 "$question_mise" && on_screen "misedemo is in the package mise: Runtimes" "Install with: ao --core mise"; then asks=yes; else asks=no; show; fi
  say "$a"; key Enter
  if [ "$asks" = yes ] && ended "misedemo$a" 127 && printed "misedemo$a" | grep -q '^ao: route core: mise$' && printed "misedemo$a" | grep -q '^ao: .*; nothing was changed$' && [ "$(packages)" = "$before" ]; then
    ok "the package named mise: 'Install with: ao --core mise', and an answer of $a runs a request ao takes for it ('$(printed "misedemo$a" | grep '^ao: route')', then ao's own refusal on this medium); the question: $question_mise"
  else
    bad "the package named mise: 'Install with: ao --core mise', and an answer of $a runs a request ao takes for it"; show
  fi
done
rm -f "$mine/demo.cmd"

# --- F75: the word mise itself, which the image does not have: the line of the route that
# puts it in the person's home, not the package of that name; nothing is asked or started. ---
mise_what="Install and manage language toolchains: node, python, go and others"
mise_json="{\"command\":\"mise\",\"status\":\"known\",\"route\":\"mise\",\"install\":\"ao mise\",\"install_argv\":[\"/usr/bin/ao\",\"mise\"],\"description\":\"$mise_what\"}"
ao which --json mise < /dev/null > "$tmp/json" 2> "$tmp/err"; got=$?
ao which mise < /dev/null > "$tmp/out" 2>> "$tmp/err"; got=$got$?
typed mise mise
ended mise 127; got=$got$?
if [ "$got" = 000 ] && [ "$(cat "$tmp/json")" = "$mise_json" ] && [ ! -s "$tmp/out" ] &&
  [ "$(cat "$tmp/err")" = "mise: command not found (try: ao mise)" ] &&
  [ "$(printed mise)" = "mise: command not found.
mise is installed by the route mise: $mise_what
Install with: ao mise" ] && [ ! -e "$HOME/.local/bin/mise" ] && [ "$(packages)" = "$before" ]; then
  ok "typing mise, which the image does not have, prints 'Install with: ao mise', asks nothing and installs nothing; without a terminal one line, '$(cat "$tmp/err")'; the JSON: $(cat "$tmp/json")"
else
  bad "typing mise, which the image does not have, prints 'Install with: ao mise', asks nothing and installs nothing (status $got)"; show; cat "$tmp/json" "$tmp/out" "$tmp/err"
fi

# --- T05.7: a command that comes with a toolchain. The lookup prints the line of the route
# mise and starts nothing: not `ao mise`, and not the mise of the person, here a program
# that writes down every call of it. ---
mkdir -p "$HOME/.local/bin"
: > "$tmp/mise.calls"
cat > "$HOME/.local/bin/mise" <<EOF
#!/bin/sh
echo "mise \$*" >> $tmp/mise.calls
echo "2099.1.1 linux-x64 (a stand-in)"
EOF
chmod 755 "$HOME/.local/bin/mise"
node_json='{"command":"node","status":"known","route":"mise","target":"node@lts","install":"ao mise node@lts","install_argv":["/usr/bin/ao","mise","node@lts"],"description":"JavaScript runtime"}'
ao which --json node < /dev/null > "$tmp/json" 2> "$tmp/err"; got=$?
ao which node < /dev/null > "$tmp/out" 2>> "$tmp/err"; got=$got$?
typed node node
ended node 127; got=$got$?
node_calls=$(lines_of "$tmp/mise.calls")
ao mise < /dev/null > "$tmp/ao-mise" 2>&1; mise_rc=$?
if [ "$got" = 000 ] && [ "$(cat "$tmp/json")" = "$node_json" ] && [ ! -s "$tmp/out" ] &&
  [ "$(cat "$tmp/err")" = "node: command not found (try: ao mise node@lts)" ] &&
  [ "$(printed node)" = "node: command not found.
node is installed by the route mise: JavaScript runtime
Install with: ao mise node@lts" ] && [ "$node_calls" = 0 ]; then
  ok "ao which --json node, ao which node and node typed into the shell print the line 'ao mise node@lts' and start no mise: the one in ~/.local/bin, which writes down its calls, has $node_calls; the JSON: $(cat "$tmp/json")"
else
  bad "ao which --json node, ao which node and node typed into the shell print the line 'ao mise node@lts' and start no mise (calls: $node_calls)"; show; cat "$tmp/json" "$tmp/out" "$tmp/err" "$tmp/mise.calls"
fi
if [ "$mise_rc" -eq 0 ] && [ "$(cat "$tmp/mise.calls")" = "mise --version" ] &&
  [ "$(cat "$tmp/ao-mise")" = "ao: route mise: mise 2099.1.1 is installed ($HOME/.local/bin/mise); nothing to do" ]; then
  ok "control: the route itself, ao mise, does start that mise, and the call is written down: '$(cat "$tmp/mise.calls")'"
else
  bad "control: the route itself, ao mise, does start that mise, and the call is written down (exit $mise_rc)"; cat "$tmp/ao-mise" "$tmp/mise.calls"
fi
rm -f "$HOME/.local/bin/mise"

# --- The PATH as the shell reads it, and one test for what a command is. ---
mkdir -p "$tmp/rel/bin"
printf '#!/bin/sh\necho demo\n' > "$tmp/rel/bin/rang-demo"; chmod 755 "$tmp/rel/bin/rang-demo"
in_bin=$(cd "$tmp/rel" && PATH=bin /usr/bin/rang cnf --json rang-demo 2>&1)
in_dot=$(cd "$tmp/rel/bin" && PATH=:/nonexistent /usr/bin/rang cnf --json rang-demo 2>&1)
by_shell=$(cd "$tmp/rel" && PATH=bin /bin/sh -c rang-demo 2>&1)
if [ "$by_shell" = demo ] && [ "$in_bin" = '{"command":"rang-demo","status":"installed","path":"bin/rang-demo"}' ] &&
  [ "$in_dot" = '{"command":"rang-demo","status":"installed","path":"./rang-demo"}' ]; then
  ok "a relative and an empty element of the PATH are read as the shell reads them: with PATH=bin, where the shell runs rang-demo, the lookup says $in_bin; with an empty element, $in_dot"
else
  bad "a relative and an empty element of the PATH are read as the shell reads them (shell: $by_shell; PATH=bin: $in_bin; empty element: $in_dot)"
fi
# Near names of the typo zzqdmeo that are not commands: a file without an execute bit, a
# directory, a link that leads nowhere.
printf 'not a program\n' > "$tmp/rel/bin/zzqdemo"; chmod 644 "$tmp/rel/bin/zzqdemo"
mkdir "$tmp/rel/bin/zzqdemos"
ln -s "$tmp/rel/nowhere" "$tmp/rel/bin/zzqdmeox"
not_one=$(cd "$tmp/rel" && PATH=bin /usr/bin/rang cnf --json zzqdmeo 2>&1)
exact=$(cd "$tmp/rel" && PATH=bin /usr/bin/rang cnf --json zzqdemo 2>&1)
chmod 755 "$tmp/rel/bin/zzqdemo"
one=$(cd "$tmp/rel" && PATH=bin /usr/bin/rang cnf --json zzqdmeo 2>&1)
if [ "$not_one" = '{"command":"zzqdmeo","status":"unknown"}' ] && [ "$exact" = '{"command":"zzqdemo","status":"unknown"}' ] &&
  [ "$one" = '{"command":"zzqdmeo","status":"similar","similar":["zzqdemo"]}' ]; then
  ok "a near name on the PATH is suggested only if it is a command, by the test the exact lookup uses: a file without an execute bit, a directory and a dangling link give $not_one; with the execute bit set, $one"
else
  bad "a near name on the PATH is suggested only if it is a command (not commands: $not_one; the exact name: $exact; with the execute bit: $one)"
fi

# --- T06.8's open clause: the stub agent echo-agent is used by rang cnf. ---
mkdir -p "$cfg/agents.d"
cat > "$cfg/agents.d/echo-agent.agent" <<'EOF'
# The stub of T06.8's Done-check.
agent echo-agent
title "Echo"
check echo echo-agent 1
ask   echo {prompt}
needs none
caps  oneshot offline
perm  os
EOF
rang agent use echo-agent > "$tmp/out" 2>&1 || { bad "rang agent use echo-agent"; cat "$tmp/out"; }
typed echo "rang cnf xyzzy"
if ended echo 1 && [ "$(printed echo | sed -n 1p)" = "xyzzy: command not found, and not in the commands database. Asking echo-agent ..." ] &&
  printed echo | sed -n 2p | grep -q '^echo-agent answered: The command `xyzzy` was typed on a Linux system .*It is not installed\.^JAnswer with one line and nothing else' &&
  [ "$(printed echo | sed -n 3p)" = "That answer is not used: it is not one line of plain text. Nothing was learned, nothing was run." ] &&
  [ "$(printed echo | wc -l)" -eq 3 ] && [ ! -e "$learned" ]; then
  ok "T06.8: a stub agent echo-agent with \`ask echo {prompt}\` is used by rang cnf: rang cnf xyzzy asks it, shows what it answered (the prompt it was given, its line ends drawn as ^J), does not take that for an entry, exits 1, and there is no learned.cmd"
else
  bad "T06.8: a stub agent echo-agent with \`ask echo {prompt}\` is used by rang cnf"
fi
show
typed echo2 xyzzy
if ended echo2 127 && printed echo2 | grep -qxE 'xyzzy: command not found \(not in the commands database; an agent was asked on [0-9]{4}-[0-9]{2}-[0-9]{2} and knew nothing\)' &&
  [ "$(printed echo2 | wc -l)" -eq 1 ] && [ "$(wc -l < "$cache")" -eq 1 ]; then
  ok "the name is remembered in ~/.cache/$ID/cnf.tsv ($(tr '\t' ' ' < "$cache")): typed again, one line and no question to the agent"
else
  bad "the name is remembered in ~/.cache/$ID/cnf.tsv: typed again, one line and no question to the agent"; show; cat "$cache"
fi

# --- Done-check 6: an agent whose answers are entries. Every call of it is a line of a file. ---
cat > "$tmp/stand-in" <<EOF
#!/bin/sh
echo called >> $tmp/calls
cat $tmp/answer
EOF
chmod 755 "$tmp/stand-in"
: > "$tmp/calls"
cat > "$cfg/agents.d/stand-in.agent" <<EOF
agent stand-in
title "Stand-in"
check echo stand-in 1
ask   $tmp/stand-in {prompt}
needs none
caps  oneshot offline
perm  os
EOF
rang agent use stand-in > "$tmp/out" 2>&1 || { bad "rang agent use stand-in"; cat "$tmp/out"; }
calls() { wc -l < "$tmp/calls"; }
keep="Is that right? If so it is kept as a line of $learned [y/N]"

# An answer with a sequence that would set the title of the terminal.
printf '\033]0;pwned\007frobnicate note "x"\n' > "$tmp/answer"
typed osc frobnicate
if ended osc 127 && on_screen 'stand-in answered: ^[]0;pwned^Gfrobnicate note "x"' "That answer is not used: it is not one line of plain text. Nothing was learned, nothing was run." &&
  [ "$(title)" = ctl ] && [ "$(calls)" -eq 1 ] && [ ! -e "$learned" ]; then
  ok "an answer that holds an escape sequence is drawn as text (stand-in answered: ^[]0;pwned^Gfrobnicate note \"x\"), the title of the terminal is still '$(title)', and the answer is not used"
else
  bad "an answer that holds an escape sequence is drawn as text, the title is unchanged ('$(title)'), and the answer is not used"; show
fi

# A package the database does not know is not taken from an agent.
echo 'wibblefrotz apk no-such-package-here "something"' > "$tmp/answer"
typed nopkg wibblefrotz
if ended nopkg 127 && printed nopkg | grep -qF "That answer is not used: the commands database knows no package no-such-package-here, and what an agent says is not installed unchecked" &&
  [ ! -e "$learned" ]; then
  ok "an answer that names a package the database does not know is not used, and nothing is learned"
else
  bad "an answer that names a package the database does not know is not used, and nothing is learned"; show
fi

echo 'quuxly apk moreutils "Extra tools of the old school"' > "$tmp/answer"
typed refuse quuxly
if wait_for 20 "$keep" && on_screen 'stand-in answered: quuxly apk moreutils "Extra tools of the old school"'; then
  ok "an answer that is an entry is shown, and the person is asked before anything is kept: $keep"
else
  bad "an answer that is an entry is shown, and the person is asked before anything is kept"
fi
show
say n; key Enter
if ended refuse 127 && on_screen "Not kept; nothing was changed." && [ ! -e "$learned" ] && [ "$(packages)" = "$before" ]; then
  ok "refused (n): 'Not kept; nothing was changed.', there is still no learned.cmd, nothing was installed"
else
  bad "refused (n): nothing is kept and nothing installed"; show; ls -la "$mine"
fi
echo "learned.cmd before the accepted answer: $(lines_of "$learned")"
n_before=$(calls)
typed accept quuxly
wait_for 20 "$keep" || bad "typed again, the agent is asked again and the person is asked again"
say y; key Enter
if wait_for 20 "[a] ao moreutils   [t] ao try moreutils (gone when the session ends)   [N] nothing:" &&
  on_screen "Kept: $learned has the line now." "quuxly is in the package moreutils: Extra tools of the old school" "Install with: ao moreutils"; then
  ok "accepted (y): 'Kept: $learned has the line now.', and the lookup goes on as for a known command: the install line and the question"
else
  bad "accepted (y): the line is kept and the lookup goes on as for a known command"
fi
show
key Enter
ended accept 127 || bad "an answer of nothing ends the lookup for quuxly with status 127"
echo "learned.cmd after it: $(lines_of "$learned") line(s):"; sed 's/^/  | /' "$learned" 2>/dev/null
if [ "$(cat "$learned" 2>/dev/null)" = 'quuxly apk moreutils "Extra tools of the old school"' ] && [ "$(wc -l < "$learned")" -eq 1 ] &&
  [ "$(calls)" -eq $((n_before + 1)) ] && [ "$(packages)" = "$before" ]; then
  ok "Done-check 6: learned.cmd gains a line after an accepted agent answer: there was no file, now it has exactly one line, $(cat "$learned"); nothing was installed"
else
  bad "Done-check 6: learned.cmd gains a line after an accepted agent answer: exactly one line"; ls -la "$mine"
fi
n_before=$(calls)
typed known quuxly
if wait_for 20 "[a] ao moreutils   [t] ao try moreutils (gone when the session ends)   [N] nothing:" && ! asked "Asking stand-in" && [ "$(calls)" -eq "$n_before" ]; then
  ok "typed again, quuxly is answered from learned.cmd: the agent is not asked ($(calls) calls, as before)"
else
  bad "typed again, quuxly is answered from learned.cmd: the agent is not asked"; show
fi
key Enter
ended known 127 || bad "an answer of nothing ends the lookup for quuxly with status 127"
# A second accepted answer, of another route: exactly one more line.
echo 'zz9zz9 note "there is no such program; the manual of the shell has the list"' > "$tmp/answer"
typed second zz9zz9
wait_for 20 "$keep" || bad "the person is asked about the second answer"
say y; key Enter
if ended second 127 && on_screen "zz9zz9: command not found. there is no such program; the manual of the shell has the list" && [ "$(wc -l < "$learned")" -eq 2 ] &&
  [ "$(sed -n 2p "$learned")" = 'zz9zz9 note "there is no such program; the manual of the shell has the list"' ] &&
  [ "$(sed -n 1p "$learned")" = 'quuxly apk moreutils "Extra tools of the old school"' ]; then
  ok "a second accepted answer adds exactly one more line (now 2; the first is unchanged), and its note is what the lookup says"
else
  bad "a second accepted answer adds exactly one more line"; show; cat "$learned"
fi
if vw cmd check "$learned" > "$tmp/check" 2>&1; then
  ok "vw cmd check accepts learned.cmd"
else
  bad "vw cmd check accepts learned.cmd"; cat "$tmp/check"
fi

# --- An agent that needs the network is asked by the person only (X4). ---
sed -e 's/^agent stand-in$/agent far-agent/' -e 's/^needs none$/needs net/' -e 's/^caps  oneshot offline$/caps  oneshot/' "$cfg/agents.d/stand-in.agent" > "$cfg/agents.d/far-agent.agent"
rang agent use far-agent > "$tmp/out" 2>&1 || { bad "rang agent use far-agent"; cat "$tmp/out"; }
n_before=$(calls)
far="gribblewomp: command not found (not in the commands database; far-agent is asked only by you: rang agent ask)"
typed far gribblewomp
if ended far 127 && [ "$(printed far)" = "$far" ] && [ "$(calls)" -eq "$n_before" ]; then
  ok "with an active agent that needs the network the lookup asks nobody: one line, '$far', and the agent was not run"
else
  bad "with an active agent that needs the network the lookup asks nobody: one line, and the agent was not run"; show; cat "$tmp/out"
fi

if [ "$(packages)" = "$before" ] && [ "$(cat /etc/apk/world 2>/dev/null | sha256sum | cut -d' ' -f1)" = "$world" ]; then
  ok "at the end the installed packages and /etc/apk/world are what they were at the start"
else
  bad "at the end the installed packages and /etc/apk/world are what they were at the start"
fi

if [ "$fail" -eq 0 ]; then echo "cnf.sh: all checks of this boot passed"; else echo "cnf.sh: FAILURES above"; fi
exit "$fail"
