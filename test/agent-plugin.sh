#!/bin/sh
# T06.8 end-to-end: the agent plug-in API (D06.4): the `.agent` file, and
# `rang agent list|use|check|ask` with definitions of the person's own.
#   test/agent-plugin.sh          boots out/<PRODUCT_ID>.efi and runs the scenario in the guest,
#                                 as the default user, with the rang of the image (what CI runs)
#   test/agent-plugin.sh --host   runs the same scenario here, with out/bin/rang (RANG=<path>
#                                 overrides it); no VM. It needs a /run/os/agent.state the
#                                 caller can write, and leaves it as it found it.
# The scenario is the second half of this file: for the VM the whole file is sent to the
# guest inside one command, with the example definitions of docs/agents next to it.
#
# The Done-check of T06.8, clause by clause; those lines start "Done-check":
#   1. docs/agents/codex.agent and aider.agent pass `rang agent check` (gemini.agent too),
#      and an unknown key planted in one is rejected as file:line;
#   2. a stub agent `echo-agent` with `ask echo {prompt}` answers through `rang agent ask`.
#      The plan's clause says "is used by `rang cnf` in a test": `rang cnf` (T05.6) does not
#      exist yet, so what is tested is the entry point it will call, with a prompt that has
#      blanks, quotes, `$(...)`, a newline, and one that starts with `-`;
#   3. `rang agent use echo-agent` changes /run/os/agent.state.
# No agent of another vendor is run: the examples are only read.
#
# In the guest, before the scenario and as root: the steps of the installer that write
# under /usr/share/<product id>, or read there (install_keyboard of F95, install_desktop of T08.22,
# install_agent_defs, install_theme of T08.6, install_views of F162, install_catalog of F148, install_licenses of F183, install_priv of T06.2, which only reads, install_commands of T05.6, then
# install_agent_context, in the installer's order; the lines of /usr/sbin/installer on the
# medium) are run on trees of this test, where files of another owner are already under
# that directory: they keep their owner and mode. That these ten are all the steps that
# name the directory is checked too, so that another one cannot be added without being
# run here. A real install
# cannot show this: the installer makes the target itself, nothing can be put there before
# it. The install, and the state file of the installed system, are tested on an installed
# disk (test/agent.sh, test/agent-context.sh).
set -u

if [ -z "${AGENT_PLUGIN_SCENARIO:-}" ]; then
  ROOT=$(cd "$(dirname "$0")/.." && pwd)
  . "$ROOT/recipe.conf"
  examples="codex aider gemini"
  if [ "${1:-}" = --host ]; then
    RANG=${RANG:-$ROOT/out/bin/rang}
    [ -x "$RANG" ] || { echo "FAIL - $RANG not found: run ./build.sh cli first"; exit 1; }
    RANG=$RANG EXAMPLES=$ROOT/docs/agents PRODUCT_ID=$PRODUCT_ID AGENT_PLUGIN_SCENARIO=host exec sh "$0"
  fi
  [ $# -eq 0 ] || { echo "usage: $0 [--host]" >&2; exit 2; }
  # In the guest the command is run by root, from a file the harness has already unlinked
  # (test/qemu.py): the scenario and the examples are written to files of their own from
  # here-documents, the scenario is run as the default user, and all of it is removed.
  # The end marks are spelled through a variable, so that neither is a line of this file.
  eof=AGENT_PLUGIN_EOF
  files=""
  for e in $examples; do
    files="$files
cat > \"\$s/examples/$e.agent\" <<'EXAMPLE_$eof'
$(cat "$ROOT/docs/agents/$e.agent")
EXAMPLE_$eof"
  done
  CMD_TIMEOUT=${CMD_TIMEOUT:-300} exec "$ROOT/test/run.sh" "s=\$(mktemp -d /tmp/agent-plugin.XXXXXX) || exit 1
mkdir \"\$s/examples\"
cat > \"\$s/scenario.sh\" <<'SCENARIO_$eof'
$(cat "$0")
SCENARIO_$eof
$files
chmod -R a+rX \"\$s\"
env=\"AGENT_PLUGIN_SCENARIO=guest EXAMPLES=\$s/examples PRODUCT_ID=$PRODUCT_ID\"
if [ \"\$(id -u)\" = 0 ]; then
  AGENT_PLUGIN_SCENARIO=installer PRODUCT_ID=$PRODUCT_ID sh \"\$s/scenario.sh\" || env=\"\$env AGENT_PLUGIN_FAILED=1\"
  su -s /bin/sh $DEFAULT_USER -c \"\$env sh \$s/scenario.sh\"
else
  env \$env sh \"\$s/scenario.sh\"
fi
rc=\$?
rm -rf \"\$s\"
exit \$rc"
fi

# ---- the installer's steps under /usr/share/<product id> (in the guest, as root) ----
if [ "$AGENT_PLUGIN_SCENARIO" = installer ]; then
  fail=0
  ok() { echo "ok   - $1"; }
  bad() { echo "FAIL - $1"; fail=1; }
  t=$(mktemp -d /tmp/agentcopy.XXXXXX) || exit 1
  trap 'rm -rf "$t"' EXIT
  medium=/usr/share/$PRODUCT_ID
  # The steps, in the order cmd_run of the installer runs them (install_ao calls the first).
  steps="install_keyboard install_desktop install_agent_defs install_theme install_views install_catalog install_licenses install_priv install_commands install_agent_context"
  code=""
  for f in $steps; do
    code="$code
$(sed -n "/^$f() {\$/,/^}\$/p" /usr/sbin/installer)"
  done
  # named: the functions of the installer with a line, not a comment or a constant of the file, that names the
  # directory of the product under /usr/share. Two are no steps: desktop_list and desktop_pick read
  # the list of the desktop's packages before there is a target, and have no line that names it.
  named=$(awk '/^[a-z_]+\(\) \{/ { f = $1; sub(/\(\)/, "", f) } /^[ \t]*#|^[A-Z_]+=/ { next } /usr\/share\/\$PRODUCT_ID/ { print f }' /usr/sbin/installer | sort -u | tr '\n' ' ')
  # run_steps <tree>: the steps with <tree> as the installer's target, under a umask that
  # gives nothing to anybody: the modes that come out are the ones the steps set.
  run_steps() {
    (
      set -eu
      umask 077
      target=$1 keyboard=us
      die() { echo "installer: $*" >&2; exit 1; }
      mkdir -p "$target/etc/init.d" "$target/etc/runlevels/default" # of the packages of a real install
      eval "$code"
      for f in $steps; do "$f"; done
    )
  }
  # others <directory>: owner, mode and name of all that is under it and is none of
  # agents.d, theme, views, catalog, licenses, commands, keyboard and agent, and of the desktop sway, xdg, wallpaper and
  # desktop.packages: what the steps make (install_priv makes nothing there).
  others() { find "$1" \( -path "$1/sway" -o -path "$1/xdg" -o -path "$1/wallpaper" -o -path "$1/desktop.packages" -o -path "$1/desktop.services" -o -path "$1/agents.d" -o -path "$1/theme" -o -path "$1/views" -o -path "$1/catalog" -o -path "$1/licenses" -o -path "$1/commands" -o -path "$1/keyboard" -o -path "$1/agent" \) -prune -o -exec stat -c '%u:%g %a %n' {} + | sort; }
  # same_files <directory> <directory of the medium> <pattern>: the first is root's, 755,
  # and holds the files of the second that match the pattern and nothing else, each root's,
  # 644, the same bytes.
  same_files() {
    [ "$(stat -c '%u:%g %a' "$1" 2>/dev/null)" = "0:0 755" ] || return 1
    n=0
    for f in "$2"/$3; do
      [ -f "$f" ] || return 1
      n=$((n + 1))
      [ "$(stat -c '%u:%g %a' "$1/${f##*/}" 2>/dev/null)" = "0:0 644" ] || return 1
      cmp -s "$f" "$1/${f##*/}" || return 1
    done
    [ "$(ls -A "$1" | grep -c .)" -eq "$n" ]
  }
  # desktop <directory>: the session files of the desktop (T08.22) are in it as on the medium, the
  # wallpapers only where the medium has them (core-vm has none), and session-sway is in the tree.
  desktop() {
    same_files "$1/sway" "$medium/sway" '*' && same_files "$1/xdg/foot" "$medium/xdg/foot" '*' &&
      [ "$(stat -c '%u:%g %a' "$1/xdg" "$1/desktop.packages" "$1/desktop.services" "$1/../../libexec/os/session-sway" | tr '\n' ' ')" = "0:0 755 0:0 644 0:0 644 0:0 755 " ] &&
      [ "$(ls -A "$1/xdg")" = foot ] && cmp -s "$medium/desktop.packages" "$1/desktop.packages" && cmp -s "$medium/desktop.services" "$1/desktop.services" &&
      cmp -s /usr/libexec/os/session-sway "$1/../../libexec/os/session-sway" &&
      if [ -d "$medium/wallpaper" ]; then same_files "$1/wallpaper" "$medium/wallpaper" '*'; else [ ! -e "$1/wallpaper" ]; fi
  }
  # copied <directory>: agents.d in it holds the definitions of the medium, commands the
  # commands database of the medium (T05.6), keyboard the layouts (F95), theme the palette (T08.6), and
  # views the views (F162), as same_files says, catalog the catalogue of the medium (F148),
  # licenses the texts of the crates (F183);
  # the desktop as desktop says; /etc has the rules of rang priv (T06.2).
  copied() {
    desktop "$1" && same_files "$1/agents.d" "$medium/agents.d" '*.agent' && same_files "$1/commands" "$medium/commands" '*' &&
      same_files "$1/keyboard/maps" "$medium/keyboard/maps" '*' && [ "$(stat -c '%u:%g %a' "$1/keyboard" "$1/keyboard/layouts" | tr '\n' ' ')" = "0:0 755 0:0 644 " ] &&
      cmp -s "$medium/keyboard/layouts" "$1/keyboard/layouts" &&
      same_files "$1/theme" "$medium/theme" 'palette' && same_files "$1/views" "$medium/views" '*.view' && same_files "$1/licenses" "$medium/licenses" 'crates.txt' &&
      same_files "$1/catalog/reviewed" "$medium/catalog/reviewed" '*.cat' && diff -r "$medium/catalog" "$1/catalog" >/dev/null &&
      [ -z "$(find "$1/catalog" \( ! -user 0 -o ! -group 0 \) | head -n 1)" ] &&
      cmp -s "$medium/priv.policy" "$1/../../../etc/$PRODUCT_ID/priv.policy"
  }
  # context <tree>: the agent directory and /etc/claude-code of the tree are there, all of
  # both root's, the first with the files of the medium.
  context() {
    [ -f "$1/etc/claude-code/CLAUDE.md" ] && [ -d "$1/usr/share/$PRODUCT_ID/agent/skills" ] || return 1
    [ -z "$(find "$1/etc/claude-code" "$1/usr/share/$PRODUCT_ID/agent" \( ! -user 0 -o ! -group 0 \) | head -n 1)" ] || return 1
    diff -r "$medium/agent" "$1/usr/share/$PRODUCT_ID/agent" >/dev/null
  }

  readers=$(sed -n '/^desktop_list() {.*}$/p; /^desktop_pick() {$/,/^}$/p' /usr/sbin/installer)
  if [ "$named" = "desktop_list desktop_pick install_agent_context install_agent_defs install_catalog install_commands install_desktop install_keyboard install_licenses install_priv install_theme install_views " ] && case $readers in *target*) false ;; *"desktop_list() {"*"desktop_pick() {"*) ;; *) false ;; esac; then
    ok "the steps of the installer that name /usr/share/$PRODUCT_ID are install_keyboard, install_desktop, install_agent_defs, install_theme, install_views, install_catalog, install_licenses, install_priv, install_commands and install_agent_context, the ten run here, and no other (desktop_list and desktop_pick only read there)"
  else
    bad "the steps of the installer that name /usr/share/$PRODUCT_ID are install_keyboard, install_desktop, install_agent_defs, install_theme, install_views, install_catalog, install_licenses, install_priv, install_commands and install_agent_context, the ten run here, and no other (desktop_list and desktop_pick only read there)"
    echo "  named: $named"
  fi

  # A tree where the directory of the product is somebody else's and holds their files.
  a=$t/a/usr/share/$PRODUCT_ID
  mkdir -p "$a/other"
  echo planted > "$a/planted"
  echo planted > "$a/other/file"
  chown 1234:4321 "$a" "$a/planted" "$a/other" "$a/other/file"
  chmod 750 "$a"; chmod 640 "$a/planted"; chmod 700 "$a/other"; chmod 600 "$a/other/file"
  before=$(others "$a")
  run_steps "$t/a"; rc=$?
  if [ "$rc" -eq 0 ] && [ "$(others "$a")" = "$before" ] && [ "$(echo "$before" | grep -c '^1234:4321 ')" -eq 4 ]; then
    ok "the installer's steps under /usr/share/$PRODUCT_ID, in its order: a directory and files of another owner that are already there keep owner and mode (4 planted, uid 1234)"
  else
    bad "the installer's steps under /usr/share/$PRODUCT_ID, in its order: a directory and files of another owner that are already there keep owner and mode (4 planted, uid 1234)"
    echo "  rc=$rc"; echo "$before" | sed 's/^/  before| /'; others "$a" | sed 's/^/  after | /'
  fi
  if copied "$a" && context "$t/a"; then
    ok "next to them agents.d, commands, keyboard, theme and the session files of the desktop are root's, mode 755, with the definitions, the commands database, the layouts, palette and session files of the medium and nothing else, each file root's, mode 644, the same bytes (session-sway: 755); agent and /etc/claude-code are there, all of both root's"
  else
    bad "next to them agents.d, commands, keyboard, theme and the session files of the desktop are root's, mode 755, with the definitions, the commands database, the layouts, palette and session files of the medium and nothing else, each file root's, mode 644, the same bytes (session-sway: 755); agent and /etc/claude-code are there, all of both root's"
    ls -lanR "$a" "$t/a/etc" 2>&1 | head -n 60 | sed 's/^/  /'
  fi

  # A tree where the directory of the product is not there: the first step makes it.
  b=$t/b/usr/share/$PRODUCT_ID
  mkdir -p "$t/b/usr/share"
  run_steps "$t/b"; rc=$?
  if [ "$rc" -eq 0 ] && [ "$(stat -c '%u:%g %a' "$b" 2>/dev/null)" = "0:0 755" ] && copied "$b" && context "$t/b"; then
    ok "where /usr/share/$PRODUCT_ID is not there the steps make it root's, mode 755, whatever the umask, with agents.d, commands, keyboard, theme, the desktop, their files and agent as above"
  else
    bad "where /usr/share/$PRODUCT_ID is not there the steps make it root's, mode 755, whatever the umask, with agents.d, commands, keyboard, theme, the desktop, their files and agent as above"
    echo "  rc=$rc"; ls -lanR "$t/b/usr/share" 2>&1 | head -n 60 | sed 's/^/  /'
  fi
  exit "$fail"
fi

# ---- the scenario (here with --host, or in the guest) ----
R=${RANG:-rang}
command -v "$R" >/dev/null || { echo "FAIL - no rang ($R)"; exit 1; }
STATE=/run/os/agent.state
SHIPPED=/usr/share/$PRODUCT_ID/agents.d/claude.agent
echo "scenario ($AGENT_PLUGIN_SCENARIO) as $(id -un) with $(command -v "$R")"

tmp=$(mktemp -d /tmp/agentplugin.XXXXXX) || exit 1
state_before=$(cat "$STATE" 2>/dev/null)
cleanup() {
  # On a host the state file is somebody's: it gets back what it said.
  if [ "$AGENT_PLUGIN_SCENARIO" = host ] && [ -w "$STATE" ]; then printf '%s\n' "$state_before" > "$STATE"; fi
  rm -rf "$tmp"
}
trap cleanup EXIT

# A home of this test: the choice and the definitions of the person are read from it.
export HOME="$tmp/home"
cfg=$HOME/.config/$PRODUCT_ID
mkdir -p "$cfg/agents.d" "$tmp/bin" "$tmp/work"
cd "$tmp/work" || exit 1

# In the guest the checks of the installer's steps ran before these: a failure there is one here.
fail=${AGENT_PLUGIN_FAILED:-0}
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
# run <command...>: sets $rc, and $out / $err to the files of its two outputs.
out=$tmp/out; err=$tmp/err
run() { "$@" > "$out" 2> "$err"; rc=$?; }
# show: what the last run printed, for the log of a failure.
show() {
  echo "  rc=$rc"
  sed 's/^/  out| /' "$out" | cat -v | cut -c1-300
  sed 's/^/  err| /' "$err" | cat -v | cut -c1-300
}
# expect <description> <rc> <file with the expected stdout> <file with the expected stderr>
expect() {
  if [ "$rc" -eq "$2" ] && cmp -s "$out" "$3" && cmp -s "$err" "$4"; then ok "$1"; else bad "$1"; show; fi
}
empty=$tmp/empty; : > "$empty"
want=$tmp/want; wanterr=$tmp/wanterr
KEYS="agent title route check login start message ask askin context env needs caps perm"

# --- T06.1 is as it was: before any choice the active agent is Claude Code. ---
run "$R" agent list
if [ -f "$SHIPPED" ]; then from=$SHIPPED; else from="built into rang"; fi
echo "* claude: Claude Code; caps interactive oneshot tools mcp skills cost model; needs net; perm own; $from" > "$want"
expect "rang agent list: one agent before anything is added, claude, the active one, read from $from" 0 "$want" "$empty"
if [ "$AGENT_PLUGIN_SCENARIO" = guest ]; then
  if [ "$(stat -c '%U:%G %a' "$SHIPPED" 2>/dev/null)" = "root:root 644" ]; then
    ok "the image carries the shipped definition, $SHIPPED, root's, mode 644"
  else
    bad "the image carries the shipped definition, $SHIPPED, root's, mode 644"; ls -l "$(dirname "$SHIPPED")"
  fi
  run "$R" agent check "$SHIPPED"
  echo "$SHIPPED: a definition: claude (Claude Code)" > "$want"
  expect "rang agent check <the shipped file>: it is a definition" 0 "$want" "$empty"
fi
if [ ! -e /usr/bin/claude ]; then
  run "$R" agent check
  echo "claude: not installed (install and start it with: rang agent start)" > "$want"
  expect "plain rang agent check, as before this task: claude is not installed here, one line, exit 1" 1 "$want" "$empty"
fi

# --- Done-check 1: the examples are definitions; a planted unknown key is file:line. ---
for e in codex aider gemini; do
  run "$R" agent check "$EXAMPLES/$e.agent"
  if [ "$rc" -eq 0 ] && [ ! -s "$err" ] && [ "$(wc -l < "$out")" -eq 1 ] && grep -q "^$EXAMPLES/$e.agent: a definition: $e (.*)\$" "$out"; then
    ok "Done-check 1: docs/agents/$e.agent passes rang agent check ($(sed 's/^.*: a definition: //' "$out"))"
  else
    bad "Done-check 1: docs/agents/$e.agent passes rang agent check"; show
  fi
done
mkdir "$tmp/planted"
planted=$tmp/planted/codex.agent
n=$(grep -n '^title ' "$EXAMPLES/codex.agent" | cut -d: -f1)
{ head -n "$((n - 1))" "$EXAMPLES/codex.agent"; echo 'colour blue'; tail -n "+$n" "$EXAMPLES/codex.agent"; } > "$planted"
run "$R" agent check "$planted"
echo "$planted:$n: unknown key \`colour\` (the keys are: $KEYS)" > "$wanterr"
expect "Done-check 1: an unknown key planted in line $n of codex.agent is rejected as file:line, in one line, exit 1" 1 "$empty" "$wanterr"
run "$R" agent check "$EXAMPLES/aider.agent" "$planted" "$EXAMPLES/gemini.agent"
if [ "$rc" -eq 1 ] && cmp -s "$err" "$wanterr" && [ "$(wc -l < "$out")" -eq 2 ]; then
  ok "several files at once: the two definitions are named, the bad file is named with its line, exit 1"
else
  bad "several files at once: the two definitions are named, the bad file is named with its line, exit 1"; show
fi

# --- The stubs: definitions of the person's own. ---
cat > "$cfg/agents.d/echo-agent.agent" <<'EOF'
# The stub of the Done-check.
agent echo-agent
title "Echo"
check echo echo-agent 1
ask   echo {prompt}
needs none
caps  oneshot offline
perm  os
EOF
# Prints how many arguments it got, then each of them between brackets.
cat > "$tmp/bin/argv" <<'EOF'
#!/bin/sh
echo "$#"
for a in "$@"; do printf '[%s]\n' "$a"; done
EOF
chmod 755 "$tmp/bin/argv"
cat > "$cfg/agents.d/argv-agent.agent" <<EOF
agent argv-agent
check echo argv-agent 1
ask   $tmp/bin/argv -- {prompt}
needs none
caps  oneshot
perm  os
EOF
cat > "$cfg/agents.d/cat-agent.agent" <<'EOF'
agent cat-agent
check echo cat-agent 1
ask   cat
askin stdin
needs none
caps  oneshot
perm  os
EOF
cat > "$cfg/agents.d/chat-agent.agent" <<'EOF'
agent chat-agent
check echo chat-agent 1
start sh
needs none
caps  interactive
perm  os
EOF

run "$R" agent check echo-agent
echo "echo-agent: echo-agent 1" > "$want"
expect "rang agent check echo-agent runs the stub's check command: one line, exit 0" 0 "$want" "$empty"
run "$R" agent list
if [ "$rc" -eq 0 ] && [ ! -s "$err" ] && [ "$(wc -l < "$out")" -eq 5 ] &&
  grep -qxF "  echo-agent: Echo; caps oneshot offline; needs none; perm os; $cfg/agents.d/echo-agent.agent" "$out" &&
  grep -q '^\* claude: ' "$out"; then
  ok "rang agent list: the four stubs after claude, each with its file; claude is still the active one"
else
  bad "rang agent list: the four stubs after claude, each with its file; claude is still the active one"; show
fi

# --- Done-check 2: echo-agent answers through rang agent ask. ---
printf 'which package has the command htop\n' > "$tmp/plain"
run "$R" agent ask echo-agent < "$tmp/plain"
expect "Done-check 2: echo-agent (ask echo {prompt}) answers a prompt given to rang agent ask on standard input" 0 "$tmp/plain" "$empty"

# A prompt nothing of which may be read as anything but text. The file ends with one
# newline, which is not part of the prompt; echo adds one: the answer is the file again.
cat > "$tmp/nasty" <<'EOF'
it's a "prompt"  with two  blanks, $(touch PWNED1) `touch PWNED2` ; touch PWNED3 > PWNED4 & * ~ $HOME {prompt} {{home}}
and a second line
EOF
run "$R" agent ask echo-agent < "$tmp/nasty"
expect "Done-check 2: a prompt with blanks, quotes, \$(...), backquotes, ; > & and a newline comes back byte for byte" 0 "$tmp/nasty" "$empty"
run "$R" agent ask argv-agent < "$tmp/nasty"
{ echo 2; echo '[--]'; printf '['; printf '%s' "$(cat "$tmp/nasty")"; echo ']'; } > "$want"
expect "that prompt is ONE argument of the agent's command (2 arguments: -- and the prompt, the newline in it)" 0 "$want" "$empty"
run "$R" agent ask cat-agent < "$tmp/nasty"
expect "with askin stdin the agent reads the same bytes on its standard input" 0 "$tmp/nasty" "$empty"
if [ -z "$(ls "$tmp/work")" ]; then
  ok "nothing in the prompt was run: no file was created by \$(touch ...), \`touch ...\`, ; touch or >"
else
  bad "nothing in the prompt was run: no file was created by \$(touch ...), \`touch ...\`, ; touch or >"; ls -l "$tmp/work"
fi

# A prompt that starts with `-`: refused where the command has no `--` before {prompt}.
printf -- '-n is an option of echo\n' > "$tmp/dash"
run "$R" agent ask echo-agent < "$tmp/dash"
echo "rang agent ask: the prompt starts with \`-\` and the \`ask\` line of echo-agent has no \`--\` before {prompt}: it would be read as an option; nothing was run" > "$wanterr"
expect "Done-check 2: a prompt that starts with - is refused for ask echo {prompt} (no -- before it): exit 2, nothing printed" 2 "$empty" "$wanterr"
run "$R" agent ask argv-agent < "$tmp/dash"
{ echo 2; echo '[--]'; echo '[-n is an option of echo]'; } > "$want"
expect "the same prompt after a -- in the ask line is one argument like any other" 0 "$want" "$empty"
run "$R" agent ask cat-agent < "$tmp/dash"
expect "the same prompt on standard input (askin stdin) is text" 0 "$tmp/dash" "$empty"

# --- Done-check 3: use changes the state file. ---
if [ "$AGENT_PLUGIN_SCENARIO" = guest ]; then
  if [ "$state_before" = off ] && [ "$(stat -c '%U %a' "$STATE")" = "$(id -un) 644" ] && [ "$(stat -c '%U %a' "$(dirname "$STATE")")" = "root 755" ]; then
    ok "$STATE says off after the boot; it is the session user's, in a directory that is root's"
  else
    bad "$STATE says off after the boot; it is the session user's, in a directory that is root's"; ls -ld "$STATE" "$(dirname "$STATE")"; echo "  [$state_before]"
  fi
fi
run "$R" agent use echo-agent
echo "rang agent: echo-agent is the active agent now; $STATE says echo-agent" > "$want"
expect "rang agent use echo-agent: one line, exit 0" 0 "$want" "$empty"
if [ "$(cat "$STATE")" = echo-agent ] && [ "$(wc -l < "$STATE")" -eq 1 ] && [ "$state_before" != echo-agent ]; then
  ok "Done-check 3: rang agent use echo-agent changes $STATE (it said ${state_before:-nothing}, it says echo-agent)"
else
  bad "Done-check 3: rang agent use echo-agent changes $STATE (it said ${state_before:-nothing}, it says $(cat "$STATE"))"
fi
if [ "$(cat "$cfg/agent")" = echo-agent ]; then
  ok "the choice is recorded in ~/.config/<product id>/agent"
else
  bad "the choice is recorded in ~/.config/<product id>/agent"; ls -la "$cfg"
fi
run "$R" agent ask < "$tmp/plain"
expect "rang agent ask with no agent named asks the active one, echo-agent" 0 "$tmp/plain" "$empty"
run "$R" agent list
if [ "$rc" -eq 0 ] && grep -q '^\* echo-agent: ' "$out" && grep -q '^  claude: ' "$out"; then
  ok "rang agent list marks echo-agent as the active agent"
else
  bad "rang agent list marks echo-agent as the active agent"; show
fi
if [ -x /usr/libexec/os/os-status ]; then
  status=$(/usr/libexec/os/os-status)
  case "$status" in
    "agent:echo-agent  "*) ok "the status line shows the id as it is: $status" ;;
    *) bad "the status line shows the id as it is: $status" ;;
  esac
fi

# --- An agent without `oneshot` is not asked. ---
run "$R" agent ask chat-agent < "$tmp/plain"
echo "rang agent ask: chat-agent does not answer one prompt (no \`oneshot\` in its caps: interactive); nothing was run" > "$wanterr"
expect "an agent without oneshot in its caps is refused for ask: exit 2, one line" 2 "$empty" "$wanterr"
run "$R" agent use chat-agent
if [ "$rc" -eq 0 ] && [ "$(cat "$STATE")" = chat-agent ]; then
  ok "rang agent use chat-agent: the state file says chat-agent"
else
  bad "rang agent use chat-agent: the state file says chat-agent"; show
fi
run "$R" agent ask < "$tmp/plain"
expect "and as the active agent it is refused for ask as well" 2 "$empty" "$wanterr"

# --- A first message is a message, never a subcommand or an option (F112). ---
# The stub has a subcommand, which it runs also when its name comes after `--`.
cat > "$tmp/bin/sub" <<'EOF'
#!/bin/sh
[ "$1" != -- ] || shift
case $1 in
update) echo "SUBCOMMAND update" ;;
--force) echo "OPTION --force" ;;
*) printf 'message [%s] of %s\n' "$1" "$#" ;;
esac
EOF
chmod 755 "$tmp/bin/sub"
stub() { # <id> <message line, or nothing>
  printf 'agent %s\ncheck echo %s 1\nstart %s\n%s\nneeds none\ncaps interactive\nperm os\n' "$1" "$1" "$tmp/bin/sub" "$2" > "$cfg/agents.d/$1.agent"
}
stub sub-agent "message $tmp/bin/sub -- \" {prompt}\""
stub old-agent ""
for m in update --force 'how do I; rm -rf ~ $(touch PWNED5) "x"'; do
  run "$R" agent start sub-agent --message "$m"
  echo "message [ $m] of 1" > "$want"
  expect "rang agent start --message '$m': the agent has it as a message, one argument" 0 "$want" "$empty"
  run "$R" agent start old-agent --message "$m"
  echo "rang agent start: the definition of old-agent has no \`message\` line, which says how it takes a first message; nothing was run (rang agent start old-agent starts it, to type there)" > "$wanterr"
  expect "a definition without a message line: '$m' is refused, exit 2, and nothing is run" 2 "$empty" "$wanterr"
done
run "$R" agent start old-agent
echo "message [] of 0" > "$want"
expect "that agent is started without a message as before" 0 "$want" "$empty"
run "$R" agent start old-agent -- update
echo "SUBCOMMAND update" > "$want"
expect "what follows -- are the agent's own arguments, as before (so the stub does have that subcommand)" 0 "$want" "$empty"
[ -z "$(ls "$tmp/work")" ] || bad "something in a message was run: $(ls "$tmp/work")"
rm "$cfg/agents.d/sub-agent.agent" "$cfg/agents.d/old-agent.agent"

# --- A file of the person's does not take the id of a shipped agent. ---
sed 's/echo-agent/claude/' "$cfg/agents.d/echo-agent.agent" > "$cfg/agents.d/claude.agent"
run "$R" agent list
echo "$cfg/agents.d/claude.agent:1: claude is a shipped agent: a file of yours cannot replace its definition; this file is not used" > "$wanterr"
if [ "$rc" -eq 1 ] && cmp -s "$err" "$wanterr" && grep -qxF "  claude: Claude Code; caps interactive oneshot tools mcp skills cost model; needs net; perm own; $from" "$out"; then
  ok "a claude.agent of the person's is named as not used (file:line, exit 1); claude is still the shipped definition"
else
  bad "a claude.agent of the person's is named as not used (file:line, exit 1); claude is still the shipped definition"; show
fi
rm "$cfg/agents.d/claude.agent"

# --- An agent that is not installed: the choice is recorded, the state says off. ---
if [ ! -e /usr/bin/claude ]; then
  run "$R" agent use claude
  echo "rang agent: claude is the active agent now; $STATE says off (claude is not installed)" > "$want"
  expect "rang agent use claude, which is not installed here: recorded, one line, exit 0" 0 "$want" "$empty"
  if [ "$(cat "$STATE")" = off ] && [ "$(cat "$cfg/agent")" = claude ]; then
    ok "the state file says off again, and the recorded agent is claude"
  else
    bad "the state file says off again, and the recorded agent is claude"; cat "$STATE" "$cfg/agent"
  fi
fi

if [ "$fail" -eq 0 ]; then echo "agent-plugin.sh: all checks passed"; else echo "agent-plugin.sh: FAILURES above"; fi
exit "$fail"
