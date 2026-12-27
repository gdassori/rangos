# Runs in the guest (sh), as the default user of the live image: test/launcher-agent.sh puts
# PRODUCT_ID and test/view-wait.sh (`new_terminal`, `end_terminal`, `await`, `steps`) in
# front of it. The terminal is a tmux server of the test's own (-L terminals), whose
# variables are taken out, as in test/session-guest.sh. One "ok   - ..." or "FAIL - ..." line
# per check; exit status 1 when a check failed.
set -f # the steps are split into words: no file name is ever meant
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
stepped() { if [ "$failed" = 0 ]; then ok "$1"; else bad "$1 (step $failed was not met)"; show "the screen then"; fi; }
is() { if [ "$2" = "$3" ]; then ok "$1: $3"; else bad "$1: '$3', not '$2'"; fi; }
# on_the_row <what>: as `stepped`, and the end if the row was not selected: Enter on another
# one would run the text.
on_the_row() {
	stepped "$1"
	[ "$failed" = 0 ] || exit 1
}
show() {
	echo "--- $1"
	printf '%s\n' "$plain" | grep '[^ ]' | sed 's/^/  | /'
}
# until_file <file>: up to 20 s, until it is there with something in it.
until_file() {
	n=80
	while [ "$n" -gt 0 ] && [ ! -s "$1" ]; do sleep 0.25; n=$((n - 1)); done
	[ -s "$1" ]
}
# A home of this user's own: that of the image is not writable in a boot without a data disk.
HOME=$(mktemp -d /tmp/la.XXXXXX) || exit 1
export HOME
cd "$HOME" || exit 1
SHELL_OF=$(awk -F: -v u="$(id -u)" '$3 == u { print $7 }' /etc/passwd)
T="tmux -u -L terminals -f /dev/null"
PANE=box
BOX='┌(─){74}┐'
TEXT='how do I; rm -rf ~ $(id)'

# --- no agent ---------------------------------------------------------------------------------
json=$(rang launcher query --json "$TEXT" | grep '"kind":"agent"')
echo "$json"
case $json in
*'"name":"Set up an agent","argv":["/usr/bin/rang","agent","login"],"action":"run",'*) ok "with no agent configured the argv of the agent's row is rang agent login, and the line is not in it" ;;
*) bad "with no agent configured the argv of the agent's row is rang agent login" ;;
esac

# --- an agent of the test's own, through the plug-in API ----------------------------------------
# It adds a line to `runs` at every start, writes its arguments one per line, and lasts longer
# than the 1.5 s under which the launcher holds the output of a program.
bin=$HOME/.local/bin
agents=$HOME/.config/$PRODUCT_ID/agents.d
mkdir -p "$bin" "$agents" "$HOME/a dir"
printf '#!/bin/sh\necho start >> "%s/runs"\nprintf "%%s\\n" "$@" > "%s/args.part"\nmv "%s/args.part" "%s/args"\nsleep 2\n' "$HOME" "$HOME" "$HOME" "$HOME" > "$HOME/stub-agent"
printf '#!/bin/sh\npwd > "%s/window.part"\nprintf "%%s\\n" "$@" >> "%s/window.part"\nmv "%s/window.part" "%s/window"\nsleep 300\n' "$HOME" "$HOME" "$HOME" "$HOME" > "$bin/fx-window"
printf '#!/bin/sh\necho "fx-three is about to fail"\nexit 3\n' > "$bin/fx-three"
chmod 755 "$HOME/stub-agent" "$bin/fx-window" "$bin/fx-three"
printf 'agent stub\ntitle "Stub"\ncheck echo stub 1\nstart %s/stub-agent\nmessage %s/stub-agent {prompt}\nneeds none\ncaps interactive\nperm os\n' "$HOME" "$HOME" > "$agents/stub.agent"
# One more, which is signed in to: its login reads a line of the terminal.
sed -e 's/stub 1/signed 1/' -e 's/agent stub/agent signed/' -e 's/"Stub"/"Signed"/' "$agents/stub.agent" > "$agents/signed.agent"
echo "login grep -m 1 the-code" >> "$agents/signed.agent"
rang agent check "$agents/stub.agent" "$agents/signed.agent" || bad "the stub agents are definitions"

# --- the first sign-in is the first choice (F111) ----------------------------------------------
choice=$HOME/.config/$PRODUCT_ID/agent
state=$(cat /run/os/agent.state)
chosen() { rang launcher query --json tm | tail -n 1 | sed 's/.*"name":"\([^"]*\)".*/\1/'; }
new_terminal -s "$PANE" -x 100 -y 30 env -u TMUX -u TMUX_PANE PS1='$ ' "$SHELL_OF" -l || bad "a terminal: $why"
steps 'wait:1 [$] *$' 'type:rang agent login signed; echo "status=$?"' keys:Enter keys:C-d 'wait:1 ^status=1$'
is "a sign-in that failed chooses no agent" "0 Set up an agent" "$failed $(chosen)$(cat "$choice" 2> /dev/null)"
steps type:clear keys:Enter 'type:rang agent login signed; echo "status=$?"' keys:Enter type:the-code keys:Enter 'wait:1 ^status=0$'
is "rang agent login that ended well records its agent when none was chosen, and the launcher has it" "0 signed Ask signed" "$failed $(cat "$choice") $(chosen)"
show "rang agent login"
is "the state file says what it said" "$state" "$(cat /run/os/agent.state)"
rang agent use stub || bad "the stub agent is chosen"
steps type:clear keys:Enter 'type:rang agent login signed; echo "status=$?"' keys:Enter type:the-code keys:Enter 'wait:1 ^status=0$'
is "with a choice recorded a sign-in changes nothing" "0 stub Ask stub" "$failed $(cat "$choice") $(chosen)"
rang agent start signed && rm args runs
is "rang agent start of another agent changes nothing either" "stub" "$(cat "$choice")"

json=$(rang launcher query --json tm)
printf '%s\n' "$json"
case $json in
'[{"kind":"program",'*'"default":0}'*) ok "query --json tm: \"default\":0 is on a row of kind program, the first" ;;
*) bad "query --json tm: \"default\":0 is on a row of kind program" ;;
esac
is "query --json tm: one row has a default, and the agent's is the last" "1 1" \
	"$(printf '%s\n' "$json" | grep -c '"default":') $(printf '%s\n' "$json" | tail -n 1 | grep -c '"kind":"agent","name":"Ask stub"')"
json=$(rang launcher query --json '?tm' | head -n 1)
echo "$json"
case $json in
'[{"kind":"agent","name":"Ask stub","argv":["/usr/bin/rang","agent","start","stub","--message","tm"],'*'"default":0}'*) ok "query --json '?tm': the agent's row is the first" ;;
*) bad "query --json '?tm': the agent's row is the first" ;;
esac

# --- typing, and Enter on the row ------------------------------------------------------------------
if ! new_terminal -s "$PANE" -x 100 -y 30 env -u TMUX -u TMUX_PANE TERM=tmux-256color rang launcher; then
	bad "a terminal for the launcher: $why"
	exit 1
fi
i=0
until ip -4 addr show eth0 2> /dev/null | grep -q 'inet ' || [ "$i" -ge 30 ]; do i=$((i + 1)); sleep 1; done
# calls: the connections asked for and the datagrams sent by this machine since it started.
calls() { awk '$1 == "Tcp:" || $1 == "Udp:" { if ($1 in at) print $1 $at[$1]; else for (i = 2; i <= NF; i++) if ($i == "ActiveOpens" || $i == "OutDatagrams") at[$1] = i }' /proc/net/snmp; }
# Something else on the machine can ask for the time or an address meanwhile; a launcher that
# sent what is typed would do it every time. So one round of three without a call is enough.
round=0
while [ "$round" -lt 3 ]; do
	round=$((round + 1))
	steps "wait:1 $BOX" keys:C-u 'wait:1 │ > +│'
	before=$(calls)
	steps "type:$TEXT" 'wait:1 │ > how do I; rm -rf ~ \$\(id\) +│' 'wait:1 │   Ask stub .* agent +│' 'wait:1 │ █ Run in a shell .* shell +│'
	after=$(calls)
	[ "$before" != "$after" ] || break
done
stepped "the line is typed: the agent's row is there, and it is not the selected one"
show "the line, typed"
if [ "$before" = "$after" ] && [ -n "$after" ]; then
	ok "no call while typing: connections and datagrams of the machine ($(echo $after)) are what they were, eth0 has the address $(ip -4 addr show eth0 | awk '/inet / { print $2 }')"
else
	bad "no call while typing: '$(echo $before)' before, '$(echo $after)' after, three times"
fi
wget -q -T 2 -O /dev/null http://10.0.2.2:1/ 2> /dev/null
if [ "$(calls)" != "$after" ]; then ok "(a connection does change that count: $(echo $(calls)))"; else bad "a connection does not change the count"; fi
# (Down stops at the last row.)
steps "keys:Down Down Down Down Down Down Down Down Down" 'wait:1 │ █ Ask stub .* agent +│' "wait:1 │ Enter  run /usr/bin/rang agent start stub --message"
on_the_row "Down selects the agent's row, and the last line says what Enter runs"
show "the agent's row, selected"
steps keys:M-C-j keys:M-Enter 'wait:1 │ only Enter runs the row of the agent  '
stepped "Alt+Enter there, as a line feed too, says that only Enter runs it"
sleep 1
if [ ! -e args ] && [ ! -e runs ] && [ -z "$(pgrep -P "$(pgrep os-launcher)")" ]; then
	ok "nothing ran before Enter: the file does not exist, the agent was not started, the launcher has no child"
else
	bad "nothing ran before Enter: $(ls args runs 2>&1 | tr '\n' ' ')"
fi
steps keys:Enter
until_file args
is "after Enter the agent has the text as its one argument, on one line" "1 $TEXT" "$(wc -l < args) $(cat args)"
steps "wait:1 $BOX" 'wait:1 │ > +│'
stepped "when the agent ends the box is back, empty"
is "the agent was started once" 1 "$(wc -l < runs)"
is "what was sent is not in the history" 0 "$(cat "$HOME/.local/state/$PRODUCT_ID/launcher/history.tsv" 2> /dev/null | grep -c 'rm -rf')"
rm args
# paste_in <text, with \n>: into the terminal, which marks it if the program there asked for that (-p).
paste_in() { printf %b "$1" | $T load-buffer -; $T paste-buffer -d -p -t "$PANE"; }
paste_in '?how\tdo\nI\n'
steps 'wait:1 │ > \?how do I +│' 'wait:1 │ █ Ask stub .* agent +│'
stepped "a pasted text of two lines is in the line, on the agent's row"
sleep 1
is "and its line ends sent nothing" "1 0" "$(wc -l < runs) $(ls args 2> /dev/null | wc -l)"
steps keys:C-u 'wait:1 │ > +│' "type:?$TEXT" 'wait:1 │ > \?how do I; ' 'wait:1 │ █ Ask stub .* agent +│'
on_the_row "a line that starts with ? has the agent's row selected"
is "and before Enter nothing ran" 1 "$(wc -l < runs)"
steps keys:Enter
until_file args
is "after Enter the agent has the text without the ?" "1 $TEXT" "$(wc -l < args) $(cat args)"
rm args
steps "wait:1 $BOX" 'wait:1 │ > +│' 'type:?-x' 'wait:1 │ █ Ask stub .* agent +│' keys:Enter 'wait:1 ^rang agent start: the message starts with `-` and ' 'wait:1 ^\[exit 2\] press a key'
is "a line the agent would read as an option is refused by its definition (F112), and the agent is not started" "0 2" "$failed $(wc -l < runs)"

# --- the popup of rang session -----------------------------------------------------------------------
out=$(TMUX=x /usr/libexec/os/os-launcher --popup --plain < /dev/null 2>&1)
is "--popup is refused where the launcher is a line prompt" "2 rang launcher: --popup needs a terminal that can place the cursor, and no --plain" "$? $out"
windows() { echo $(tmux list-windows -t "=$PRODUCT_ID:" -F '#W' 2>&1); }
until_window() { # <name>
	n=80
	while [ "$n" -gt 0 ] && ! tmux list-windows -t "=$PRODUCT_ID:" -F '#W' | grep -qx -- "$1"; do sleep 0.25; n=$((n - 1)); done
	windows
}
if ! new_terminal -s "$PANE" -x 100 -y 30 env -u TMUX -u TMUX_PANE TERM=tmux-256color PS1='$ ' "$SHELL_OF" -l; then
	bad "a terminal for the session: $why"
	exit 1
fi
STATUS="^\\[$PRODUCT_ID\\] *0:agent.* 1:sh"
steps 'wait:1 [$] *$' 'type:rang session' keys:Enter "wait:1 $STATUS" keys:C-Space keys:1 "wait:1 1:sh\\*" "type:cd 'a dir'" keys:Enter 'wait:1 [$] *$' keys:M-Space "wait:1 $BOX" 'wait:1 │ > +│' "wait:1 $STATUS"
stepped "inside rang session M-Space opens the launcher in a popup over the window"
show "the popup"
# (pgrep -a of busybox prints no arguments.)
launchers() { for p in $(pgrep os-launcher); do tr '\0' ' ' < "/proc/$p/cmdline"; echo; done; }
is "the program in it" "/usr/libexec/os/os-launcher --popup " "$(launchers)"
# The window agent has started the stub as well, with nothing to say.
until_file args && rm args
runs=$(wc -l < runs)
steps keys:C-u "type:fx-window 'a b' 'c;'" 'wait:1 │ █ fx-window .* program' "wait:1 │ Enter  run .*/fx-window 'a b' 'c;'" keys:Enter
until_file window
is "a program chosen there is a tmux window named after it" "agent sh fx-window" "$(until_window fx-window)"
is "in the directory of the window under the popup, with its arguments as they were typed" "$HOME/a dir|a b|c;" "$(paste -sd'|' window)"
is "and the popup is closed" "" "$(launchers | grep -e --popup)"
steps keys:M-Space "wait:1 $BOX" type:fx-three 'wait:1 │ █ fx-three ' keys:Enter 'wait:1 ^fx-three is about to fail' 'wait:1 ^\[exit 3\] press a key' "wait:1 fx-three\\*"
stepped "the output of a program that fails stays in its window until a key is pressed"
steps keys:q 'wait:awk /fx-three/ { still = 1 } END { exit still }'
is "then the window is gone" "0 agent sh fx-window" "$failed $(windows)"
# (The \ is for the tmux of the test: it takes a ; at the end of what it is to type for its own.)
steps keys:M-Space "wait:1 $BOX" 'wait:1 │ > +│'
paste_in '?what\nnow\n'
steps 'wait:1 │ > \?what now +│' 'wait:1 │ █ Ask stub .* agent +│'
stepped "tmux hands the mark of a paste on to the popup: the text is in the line, on the agent's row"
sleep 1
is "and nothing was sent" "$runs 0 1" "$(wc -l < runs) $(ls args 2> /dev/null | wc -l) $(launchers | grep -c -e --popup)"
steps keys:C-u 'wait:1 │ > +│' 'type:?why; $(id)\;' 'wait:1 │ > \?why; \$\(id\); +│' 'wait:1 │ █ Ask stub .* agent +│' keys:Enter
until_file args
is "the agent's row there: the text is one argument, a ; at its end too" "1 why; \$(id);" "$(wc -l < args) $(cat args)"
is "it was started once more" $((runs + 1)) "$(wc -l < runs)"
sleep 3 # the window of the stub ends by itself
steps keys:M-Space "wait:1 $BOX" keys:M-Enter 'wait:1 shell\*' "wait:awk /$BOX/ { box = 1 } END { exit box }"
is "M-Enter in the empty box is a window with the login shell" "0 ${SHELL_OF##*/}" "$failed $(tmux display-message -p -t "=$PRODUCT_ID:shell" '#{pane_current_command}')"
before=$(windows)
steps keys:M-Space "wait:1 $BOX" keys:Escape "wait:awk /$BOX/ { box = 1 } END { exit box }"
is "Esc closes the popup, and the windows are what they were" "0 $before" "$failed $(windows)"

(T=tmux; end_terminal || { bad "$why"; exit 1; }) || fail=1
end_terminal || bad "$why"
rm -rf "$HOME"
echo "launcher-agent-guest: the end"
exit $fail
