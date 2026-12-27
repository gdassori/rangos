# Runs in the guest (sh), as the default user of the live image, with no network interface:
# test/session.sh puts PRODUCT_ID and test/view-wait.sh (`end_terminal`, `look`, `holds`, `await`,
# `steps`) in front of it. A terminal is a session of a tmux server of the test's own (-L terminals),
# whose variables are taken out: what runs in it is in no tmux, as on a console. One
# "ok   - ..." or "FAIL - ..." line per check; exit status 1 when a check failed.
set -f # the steps are split into words: no file name is ever meant
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
stepped() { if [ "$failed" = 0 ]; then ok "$1"; else bad "$1 (step $failed was not met)"; show "the screen then"; fi; }
is() { if [ "$2" = "$3" ]; then ok "$1: $3"; else bad "$1: '$3', not '$2'"; fi; }
show() {
	echo "--- $1"
	printf '%s\n' "$plain" | grep '[^ ]' | sed 's/^/  | /'
}
# A home of this user's own: that of the image is not writable in a boot without a data disk.
HOME=$(mktemp -d /tmp/session.XXXXXX) || exit 1
export HOME
cd "$HOME" || exit 1
SHELL_OF=$(awk -F: -v u="$(id -u)" '$3 == u { print $7 }' /etc/passwd)
T="tmux -u -L terminals -f /dev/null"
terminal() { # <name> [<TERM>]: a terminal of 100x30 with a login shell, and the steps go to it
	PANE=$1
	$T new-session -d -s "$1" -x 100 -y 30 env -u TMUX -u TMUX_PANE TERM="${2:-tmux-256color}" PS1='$ ' "$SHELL_OF" -l ||
		{ bad "a terminal"; exit 1; }
	steps 'wait:1 [$] *$'
}
# fresh: ends the user's own server, the one `rang session` uses, and stops here if it does
# not end: what starts next could reach it while it is still ending (F87).
fresh() { (T=tmux; end_terminal || { bad "$why"; exit 1; }) || exit 1; }
sessions() { tmux ls -F '#{session_name}' 2>&1; }
windows() { echo $(tmux list-windows -t "=$PRODUCT_ID:" -F '#I:#W' 2>&1); }
clients() { tmux list-clients -t "=$PRODUCT_ID:" 2> /dev/null | grep -c .; }
until_clients() { # <n>: up to 10 s
	n=40
	while [ "$n" -gt 0 ] && [ "$(clients)" != "$1" ]; do sleep 0.25; n=$((n - 1)); done
	clients
}
option() { tmux show-options -gv "$1" 2>&1; }
# drawn <text>: the numbers of the colours the last line of the screen has <text> in, text and
# ground, as the terminal was told them: #rrggbb, or the number of the escape sequence.
drawn() {
	look
	printf '%s\n' "$shot" | grep -F "$1" | tail -n 1 | awk -v t="$1" -v e="$esc" '{
		fg = 39; bg = 49; b = ""
		n = split($0, p, e "\\[")
		if (index(p[1], t)) { print fg, bg; exit }
		for (i = 2; i <= n; i++) {
			m = index(p[i], "m"); c = split(substr(p[i], 1, m - 1), k, ";")
			if (m == 1) { c = 1; k[1] = 0 }
			for (j = 1; j <= c; j++) {
				if (k[j] == 0 || k[j] == "") { fg = 39; bg = 49; b = "" }
				else if (k[j] == 1) b = " bold"
				else if (k[j] == 38 && k[j + 1] == 2) { fg = sprintf("#%02x%02x%02x", k[j + 2], k[j + 3], k[j + 4]); j += 4 }
				else if (k[j] == 48 && k[j + 1] == 2) { bg = sprintf("#%02x%02x%02x", k[j + 2], k[j + 3], k[j + 4]); j += 4 }
				else if (k[j] == 38) { fg = "38;5;" k[j + 2]; j += 2 }
				else if (k[j] == 48) { bg = "48;5;" k[j + 2]; j += 2 }
				else if (k[j] >= 30 && k[j] <= 39 || k[j] >= 90 && k[j] <= 97) fg = k[j]
				else if (k[j] >= 40 && k[j] <= 49) bg = k[j]
			}
			if (index(substr(p[i], m + 1), t)) { print fg, bg b; exit }
		}
	}'
}
STATUS="^\\[$PRODUCT_ID\\] *0:agent.* 1:sh"

echo "WHOAMI: $(id -un) $(id -u), login shell $SHELL_OF, $(tmux -V)"

# --- the first call -----------------------------------------------------------------------------
if tmux ls > /dev/null 2>&1; then bad "no session at the start"; else ok "no session at the start: $(tmux ls 2>&1)"; fi
terminal one
steps 'type:rang session; echo "status=$?"' keys:Enter "wait:1 $STATUS"
stepped "from a login shell, rang session creates the layout and attaches to it: the status line has the windows agent and sh"
is "tmux ls shows one session, named after the product id" "$PRODUCT_ID" "$(sessions)"
is "its two windows" "0:agent 1:sh" "$(windows)"
is "one terminal is attached" 1 "$(until_clients 1)"
created=$(tmux display-message -p -t "=$PRODUCT_ID:" '#{session_created} #{pid}')

# --- the window agent, with no agent and no network -------------------------------------------------
steps 'wait:1 ^rang session: rang agent start ended with exit status [1-9][0-9]*\.$' 'wait:1 ^This window is a shell now; rang agent start tries again\.$' "wait:1 agent:off  net:off .*[0-9][0-9]:[0-9][0-9]"
stepped "with no agent installed and no network the window agent stays, says why, and the status line has the fields of os-status"
show "the window agent"
steps 'type:echo "still $((40 + 2))"' keys:Enter 'wait:1 ^still 42$'
stepped "the window agent is a shell then"
is "the shell in both windows is the login shell of the account" "${SHELL_OF##*/} ${SHELL_OF##*/}" "$(echo $(tmux list-panes -s -t "=$PRODUCT_ID:" -F '#{pane_current_command}'))"

# Ctrl-C at the question of ao, or at the agent, is not the end of the window either: with a
# definition of the person's own, an agent that waits.
mkdir -p "$HOME/.config/$PRODUCT_ID/agents.d"
printf 'agent waiter\ntitle "Waiter"\ncheck echo waiter 1\nstart sleep 300\nneeds none\ncaps interactive\nperm os\n' > "$HOME/.config/$PRODUCT_ID/agents.d/waiter.agent"
rang agent use waiter
tmux respawn-window -k -t "=$PRODUCT_ID:0" "$(command -v rang)" session agent-window
n=40
while [ "$n" -gt 0 ] && ! pgrep -f 'sleep 300' > /dev/null; do sleep 0.25; n=$((n - 1)); done
if pgrep -f 'sleep 300' > /dev/null; then ok "the window agent runs what rang agent start starts"; else bad "the window agent runs what rang agent start starts"; fi
steps keys:C-c 'wait:1 ^rang session: rang agent start was ended by signal 2\.$' 'wait:1 ^This window is a shell now'
stepped "Ctrl-C ends the agent, not the window"
is "the windows after it" "0:agent 1:sh" "$(windows)"
rm -r "$HOME/.config/$PRODUCT_ID"

# --- again, while attached, and after a detach ----------------------------------------------------
terminal two
steps 'type:rang session; echo "status=$?"' keys:Enter "wait:1 $STATUS"
stepped "run again in a second terminal while the first is attached, it attaches"
is "two terminals are attached" 2 "$(until_clients 2)"
is "tmux ls still shows one session" "$PRODUCT_ID" "$(sessions)"
steps keys:C-Space keys:d "wait:1 ^\\[detached \\(from session $PRODUCT_ID\\)\\]" 'wait:1 ^status=0$'
stepped "the prefix is C-Space: C-Space d detaches, and the exit status is 0"
PANE=one
steps keys:C-Space keys:d 'wait:1 ^status=0$'
stepped "the first terminal detaches too"
is "nobody is attached" 0 "$(until_clients 0)"
steps 'type:clear; rang session' keys:Enter "wait:1 $STATUS"
stepped "run again after the detach, it attaches"
is "tmux ls still shows one session" "$PRODUCT_ID" "$(sessions)"
is "it is the same session of the same server" "$created" "$(tmux display-message -p -t "=$PRODUCT_ID:" '#{session_created} #{pid}')"

# --- --json, and the arguments -------------------------------------------------------------------------
json=$(rang session --json)
is "rang session --json exits 0 with the documented fields" "0 {\"session\":\"$PRODUCT_ID\",\"started\":false,\"attached\":1,\"windows\":[\"agent\",\"sh\"]}" "$? $json"
rang session --bogus 2> "$HOME/err"
is "a flag it does not have is a usage error" "2 rang session: unknown flag: --bogus" "$? $(cat "$HOME/err")"

# --- inside ------------------------------------------------------------------------------------------------
steps keys:C-Space keys:1 "wait:1 1:sh\\*" 'type:clear; rang session; echo "status=$?"' keys:Enter "wait:1 ^rang session: this is the session $PRODUCT_ID already" 'wait:1 ^status=0$'
stepped "inside the session itself it says so, starts nothing and exits 0"
tmux new-session -d -s other "$SHELL_OF" -l
tmux switch-client -c "$(tmux list-clients -F '#{client_name}')" -t =other:
steps 'wait:1 ^\[other\]' 'type:rang session' keys:Enter "wait:1 $STATUS"
stepped "inside another session of the same server it switches the terminal to the layout"
tmux kill-session -t =other:
steps keys:C-Space keys:d "wait:1 ^\\[detached \\(from session $PRODUCT_ID\\)\\]"
$T new-session -d -s three -x 100 -y 30 "$SHELL_OF" -l
PANE=three
steps 'type:rang session; echo "status=$?"' keys:Enter 'wait:1 ^rang session: this terminal is inside another tmux \(.*/terminals\); detach from it first' 'wait:1 ^status=1$'
stepped "inside a tmux with another server it refuses, with exit status 1"

# --- no terminal, on a fresh server -----------------------------------------------------------------------
fresh
rang session > /dev/null 2> "$HOME/err" < /dev/null
is "with no terminal it starts the layout and attaches nothing" "0 rang session: $PRODUCT_ID started; not attached: the standard input and output are not both a terminal" "$? $(cat "$HOME/err")"
is "the two windows" "0:agent 1:sh" "$(windows)"
is "the options of D08.2" "C-Space on on 10 50000 tmux-256color 5" "$(option prefix) $(option mouse) $(option set-clipboard) $(option escape-time) $(option history-limit) $(option default-terminal) $(option status-interval)"
is "default-shell is the login shell of the account" "$SHELL_OF" "$(option default-shell)"

# --- the colours (F93): this system's palette (the text console is looked at by test/session.sh) --
# An alert of os-status in the place of its fields: the marks are the ones it uses.
tmux set-option -g @os-status '#[fg=white,bg=red]an alert#[default] and a field'
terminal colours
steps 'type:rang session' keys:Enter "wait:1 ^\\[$PRODUCT_ID\\] .* an alert and a field"
stepped "the status line has what os-status prints"
is "its bar is the dark ground, not a colour, and the fields are on it" "#d8dee9 #14161b, #d8dee9 #14161b" "$(drawn "[$PRODUCT_ID]"), $(drawn ' and a field')"
is "the window that is open is the accent" "#14161b #6fb1ff" "$(drawn ':agent')"
is "an alert uses the ground on the error colour of the palette" "#14161b #ff8585" "$(drawn 'an alert')"
steps keys:C-Space keys::  'wait:1 ^:'
is "what tmux asks is the accent as well" "#14161b #6fb1ff" "$(drawn ':')"
steps keys:Escape keys:C-Space keys:d 'wait:1 ^\[detached'

# --- damaged managed UI settings cannot prevent a new session -------------------------------------------
fresh
export XDG_CONFIG_HOME="$HOME/.config"
rang theme os-light >/dev/null || exit 1
ui="$HOME/.config/$PRODUCT_ID/theme/ui.conf"
for damage in invalid missing; do
    if [ "$damage" = invalid ]; then printf 'scale=9\n' > "$ui"; else rm -f "$ui"; fi
    rang session --json > "$HOME/out" 2> "$HOME/err"
    is "$damage UI settings: session still starts" "0 {\"session\":\"$PRODUCT_ID\",\"started\":true,\"attached\":0,\"windows\":[\"agent\",\"sh\"]}" "$? $(cat "$HOME/out")"
    is "$damage UI settings: one fallback warning" "rang session: cannot read UI settings or palette; using os-dark" "$(cat "$HOME/err")"
    case $(option dark-theme-black) in *'#14161b'*) ok "$damage UI settings: dark background";; *) bad "$damage UI settings: dark background";; esac
    fresh
done
# Session itself does not mutate the damaged snapshot. Repair via the explicit command.
[ ! -e "$ui" ] && ok "session did not recreate missing UI state" || bad "session did not recreate missing UI state"
rang ui motion off > "$HOME/out" 2>"$HOME/err"
is "explicit motion can repair missing settings" 0 "$?"
grep -q "damaged UI settings replaced" "$HOME/err" && ok "repair says so" || bad "repair says so"
rm -rf "$HOME/.config/$PRODUCT_ID"

# --- the person's own ~/.tmux.conf, with a line tmux does not take ----------------------------------------------
fresh
printf 'set -g prefix C-a\nset -g no-such-option 1\nset -g history-limit 1234\nset -g status-style bg=blue\n' > "$HOME/.tmux.conf"
SHELL=/bin/false rang session --json > "$HOME/out" 2> "$HOME/err"
is "a line of ~/.tmux.conf that tmux refuses does not keep the layout from starting" "0 {\"session\":\"$PRODUCT_ID\",\"started\":true,\"attached\":0,\"windows\":[\"agent\",\"sh\"]}" "$? $(cat "$HOME/out")"
is "and what tmux says of it is passed on" "rang session: tmux says: invalid option: no-such-option" "$(cat "$HOME/err")"
is "~/.tmux.conf wins over the options, the others stay (prefix, history-limit, mouse)" "C-a 1234 on" "$(option prefix) $(option history-limit) $(option mouse)"
is "its colours too" "bg=blue" "$(option status-style)"
is "the first window has the history-limit of ~/.tmux.conf already" 1234 "$(tmux display-message -p -t "=$PRODUCT_ID:0" '#{history_limit}')"
is "\$SHELL is not what the windows run" "$SHELL_OF" "$(option default-shell)"
rm "$HOME/.tmux.conf"

# --- a server that is running already --------------------------------------------------------------------------
fresh
tmux -f /dev/null new-session -d -s work "$SHELL_OF" -l
rang session --json > "$HOME/out"
is "next to a session of the person's the layout is added" "$PRODUCT_ID work" "$(echo $(sessions))"
is "and the options of the running server are left alone (prefix)" "C-b" "$(option prefix)"
fresh

# --- from the launcher ---------------------------------------------------------------------------------------------
BOX='┌(─){74}┐'
terminal launcher
steps type:rang keys:Space type:launcher keys:Enter "wait:1 $BOX" type:session 'wait:1 │ █ session .* system +│' 'wait:1 │ Enter  run /usr/bin/rang session ' keys:Enter "wait:1 $STATUS"
stepped "in the launcher, Enter on the row session starts the layout and attaches to it"
is "tmux ls shows one session" "$PRODUCT_ID" "$(sessions)"
sleep 2 # the launcher holds the last lines of a program that ran for less than 1.5 seconds
steps keys:C-Space keys:d "wait:1 $BOX" 'wait:1 │ > +│'
stepped "after C-Space d the box of the launcher is back, empty"
is "the layout goes on" "0:agent 1:sh" "$(windows)"

(T=tmux; end_terminal || { bad "$why"; exit 1; }) || fail=1
end_terminal || bad "$why"
rm -rf "$HOME"
echo "session-guest: the end"
exit $fail
