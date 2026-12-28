# Runs in the guest (sh), logged in as the ordinary user of an installed system:
# test/launcher-actions.sh puts PRODUCT_ID, view_src (a view file) and test/view-wait.sh
# (`look`, `holds`, `await`, `steps`) in front of it. One "ok   - ..." or "FAIL - ..." line
# per check; the screens are printed under them. Exit status 1 when a check failed.
set -f # the steps are split into words: no file name is ever meant
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
stepped() { if [ "$failed" = 0 ]; then ok "$1"; else bad "$1 (step $failed was not met)"; show "the screen then"; fi; }
# show <title>: the screen of the last look, without its empty lines. The prompt of doas is
# written apart: qemu.py answers that text wherever it reads it.
show() {
	echo "--- $1"
	printf '%s\n' "$plain" | grep '[^ ]' | sed -e 's/) password:/) pass word:/' -e 's/^/  | /'
}
installed() { apk info -e "$1" > /dev/null 2>&1; }

echo "WHOAMI: $(id -un) $(id -u)"
i=0
until ip -4 addr show eth0 2> /dev/null | grep -q 'inet ' || [ "$i" -ge 30 ]; do i=$((i + 1)); sleep 1; done
echo "NET-ADDR: [$(ip -4 addr show eth0 2> /dev/null | awk '/inet / {print $2}')]"

# --- the fixtures, root's ---------------------------------------------------------------------
echo "SHIPPED-VIEWS: $(ls "/usr/share/$PRODUCT_ID/views" 2> /dev/null | grep -c '\.view$')"
printf '%s\n' "$view_src" > /tmp/disk.view
doas sh -s "$PRODUCT_ID" <<'ROOTSH'
mkdir -p "/usr/share/$1/views" "/etc/$1/commands" &&
	install -m 644 -o root -g root /tmp/disk.view "/usr/share/$1/views/disk.view" &&
	echo 'boxdemo apk chromium @box "A browser"' > "/etc/$1/commands/demo.cmd"
ROOTSH
if [ $? = 0 ]; then ok "the fixtures are in place"; else bad "the fixtures are in place"; fi

# --- query --json ------------------------------------------------------------------------------
if installed htop; then bad "htop is not installed at the start"; else ok "htop is not installed at the start (apk info -e htop fails)"; fi
which_json=$(ao which --json htop < /dev/null)
row=$(rang launcher query --json htop | head -n 1)
echo "ao which --json htop: $which_json"
echo "rang launcher query --json htop: $row"
# field <name> <json>: a list of strings (no element here holds a bracket).
field() { printf '%s\n' "$2" | sed -n "s/.*\"$1\":\(\[[^]]*\]\).*/\1/p"; }
argv=$(field install_argv "$which_json")
if [ "$argv" = '["/usr/bin/ao","add","--","htop"]' ] && [ "$(field install_argv "$row")" = "$argv" ] &&
	[ -n "$(field try_argv "$which_json")" ] && [ "$(field try_argv "$row")" = "$(field try_argv "$which_json")" ]; then
	case $row in
	'[{"kind":"install","name":"htop",'*) ok "rang launcher query --json htop: the first row is of kind install and has the install_argv that ao which --json htop returns, $argv, and its try_argv" ;;
	*) bad "the first row of rang launcher query --json htop is not the install of htop" ;;
	esac
else
	bad "install_argv and try_argv of rang launcher query --json htop are not those of ao which --json htop"
fi

# The word mise (F75): the route itself, an install without a package and without a try.
which_json=$(ao which --json mise < /dev/null)
row=$(rang launcher query --json mise | head -n 1)
echo "rang launcher query --json mise: $row"
if [ "$(field install_argv "$row")" = '["/usr/bin/ao","mise"]' ] && [ "$(field install_argv "$which_json")" = '["/usr/bin/ao","mise"]' ] &&
	[ -z "$(field try_argv "$row")$(field try_argv "$which_json")" ]; then
	ok "rang launcher query --json mise: the install_argv of ao which --json mise, [\"/usr/bin/ao\",\"mise\"], and no try_argv"
else
	bad "rang launcher query --json mise: the install_argv of ao which --json mise ($which_json)"
fi

# The system rows of D08.10: what each one is, up to its match class.
shell=$(awk -F: -v u="$(id -u)" '$3 == u { print $7 }' /etc/passwd)
sys() { # <name> <argv and the rest, as JSON, up to the match class>
	# The row of that kind: a program can have the same name (`first`, below).
	got=$(rang launcher query --json "$1" | sed 's/^[[ ]//' | grep "^{\"kind\":\"system\",\"name\":\"$1\",")
	echo "SYSTEM $1: $got"
	case $got in
	"{\"kind\":\"system\",\"name\":\"$1\",$2,\"match\":\"exact\","*) ;;
	*) sys_bad="$sys_bad '$1'" ;;
	esac
}
runs() { echo "\"argv\":[$1],\"action\":\"run\",\"terminal\":true,\"confirm\":${2:-false}"; }
waits() { echo "\"argv\":[\"/usr/bin/rang\",$1],\"action\":\"none\",\"confirm\":$2,\"error\":\"rang $3 does nothing in this version: nothing was run\""; }
none='"action":"none","error":"no command is defined for this row yet"'
sys_bad=
sys shell "$(runs "\"$shell\",\"-l\"")"
sys agent "$(runs '"/usr/bin/rang","agent","start"')"
sys session "$(runs '"/usr/bin/rang","session"')"
[ -z "$sys_bad" ] && ok "query --json: shell is $shell -l, agent is rang agent start and session is rang session; the three run" || bad "query --json: not as expected:$sys_bad"
sys_bad=
sys suspend "$(runs '"/usr/bin/rang","power","suspend"' true)"
sys reboot "$(runs '"/usr/bin/rang","power","reboot"' true)"
sys 'power off' "$(runs '"/usr/bin/rang","power","off"' true)"
[ -z "$sys_bad" ] && ok "query --json: suspend, reboot and power off run rang power suspend, reboot and off, and ask first" || bad "query --json: not as expected:$sys_bad"
sys_bad=
# first <line> <name>: the default of that line is the system row of that name.
first() { case $(rang launcher query --json "$1" | head -n 1) in '[{"kind":"system","name":"'"$2"'",'*'"confirm":true,'*'"default":0}'*) ;; *) sys_bad="$sys_bad '$1'" ;; esac; }
first reboot reboot
for name in poweroff halt shutdown; do first "$name" 'power off'; done
[ -x /sbin/reboot ] && rang launcher query --json reboot | sed -n 2p | grep -q '"kind":"program","name":"reboot","argv":\["/sbin/reboot"\]' || sys_bad="$sys_bad /sbin/reboot"
[ -z "$sys_bad" ] && ok "query --json: reboot, poweroff, halt and shutdown are the system's row first, and /sbin/reboot is the row after it" || bad "query --json: not as expected:$sys_bad"
sys_bad=
sys keys "$(runs '"/usr/bin/rang","keys"')"
sys update "$(waits '"update"' false update)"
[ -z "$sys_bad" ] && ok "query --json: keys runs rang keys; update has the argv of D08.10, and says that the verb does nothing in this version" || bad "query --json: not as expected:$sys_bad"
sys_bad=
for name in lock display network; do sys "$name" "$none"; done
[ -z "$sys_bad" ] && ok "query --json: lock, display and network, for which no verb is named, run nothing and say so" || bad "query --json: not as expected:$sys_bad"

# --- the box in a tmux terminal -----------------------------------------------------------------
# The password of this user, for the prompt of doas in that terminal: qemu.py types it here,
# at the same words; it goes on to tmux through a standard input, never as an argument.
stty -echo
printf 'doas (for the terminal of the launcher) password: '
read -r secret
stty echo
echo
T="tmux -u -L launcher-actions"
PANE=box
BOX='┌(─){74}┐'
CHOICE='│ \[a\] install  \[t\] try  Esc +│'
cd "$HOME" || exit 1
# open_box: the launcher in a new terminal. Each part has its own, so that no wait is met by
# what an earlier program left on the screen, and doas (persist) asks in each.
open_box() {
	if ! new_terminal -s "$PANE" -x 100 -y 30 "rang launcher; sleep 600"; then
		bad "a tmux terminal for the launcher: $why"
		exit 1
	fi
	steps "wait:1 $BOX"
}
# back: from a program that has ended to the box; the launcher holds the output of one that
# ran for less than 1.5 seconds until a key.
back() {
	steps "wait:1 ($BOX|^\[exit 0\] press a key)"
	if [ "$failed" = 0 ] && ! holds "1 $BOX"; then steps keys:Space "wait:1 $BOX"; fi
}

open_box
steps type:htop 'wait:1 │ █ htop .* install · apk +│' 'wait:1 │ Enter  install htop with ao, then run htop ' keys:Enter "wait:1 $CHOICE"
stepped "typing htop and Enter shows the choice line '[a] install  [t] try  Esc'"
show "htop, Enter"
if installed htop || pgrep -x ao > /dev/null; then bad "at the choice nothing is installed and no ao runs"; else ok "at the choice apk info -e htop still fails and no ao runs"; fi
steps keys:Escape 'wait:1 │ Enter  install htop with ao, then run htop '
sleep 1
if [ "$failed" = 0 ] && ! installed htop && ! pgrep -x ao > /dev/null; then
	ok "Esc at the choice installs nothing: the footer is the row's again, apk info -e htop fails, no ao runs"
else
	bad "Esc at the choice installs nothing (step $failed)"
fi

# carried_out <condition>: answers ao's question with y, then the password where doas asks
# for it (it may not ask a second time on one terminal), until the condition holds.
WAIT=180
carried_out() {
	steps 'wait:1 ^ao: proceed\? \[y/N\]' keys:y keys:Enter "wait:1 (^doas \(.*\) password:|$1)"
	[ "$failed" = 0 ] || return 1
	if ! holds "1 $1"; then
		printf '%s' "$secret" | $T load-buffer -b answer -
		$T paste-buffer -d -b answer -t "$PANE"
		steps keys:Enter "wait:1 $1"
	fi
	[ "$failed" = 0 ]
}
steps keys:Enter "wait:1 $CHOICE" keys:a 'wait:1 ^ao: proceed\? \[y/N\]'
show "a: ao in the foreground, at its own question"
if [ "$failed" = 0 ] && ! installed htop; then ok "a runs ao in the foreground, which asks its own question; nothing is installed before the answer"; else bad "a runs ao in the foreground (step $failed)"; fi
carried_out '^F1Help.*F10Quit'
stepped "after the y and the password, ao installs and htop runs: capture-pane shows it"
show "htop, started by the launcher"
if installed htop; then ok "apk info -e htop succeeds"; else bad "apk info -e htop succeeds"; fi
if pgrep -a htop | grep -qE '^[0-9]+ /usr/bin/htop$'; then ok "the program running is /usr/bin/htop: $(pgrep -a htop)"; else bad "the program running is /usr/bin/htop: '$(pgrep -a htop)'"; fi
WAIT=30
steps keys:q
back
[ "$failed" = 0 ] && steps type:htop 'wait:1 │ █ [Hh]top .* (program|app) +│' 'wait:1 │ Enter  run /usr/bin/htop '
stepped "the box is back when htop ends, and its first row runs /usr/bin/htop now"
history=$HOME/.local/state/$PRODUCT_ID/launcher/history.tsv
if [ "$(cut -f2- "$history")" = "$(printf 'program\thtop\thtop')" ]; then
	ok "the history has the launch of htop, and none of ao"
else
	bad "the history has the launch of htop, and none of ao: $(tr '\n\t' '|,' < "$history")"
fi

WAIT=180
if installed jq || command -v jq > /dev/null; then bad "jq is not installed before the try"; else ok "jq is not installed before the try"; fi
open_box
steps 'type:jq -n 6*7' 'wait:1 │ Enter  install jq with ao, then run jq -n ' keys:Enter "wait:1 $CHOICE" keys:t
[ "$failed" = 0 ] && carried_out '^\[exit 0\] press a key'
stepped "t runs ao try, and then the command with its arguments: jq -n 6*7"
show "jq, after t"
if installed jq && holds '1 ^42$'; then ok "jq is installed, and printed 42"; else bad "jq is installed, and printed 42"; fi
unset secret
WAIT=30

# --- a view -------------------------------------------------------------------------------------
open_box
steps type:disk 'wait:1 │ █ disk .* view +│' 'wait:1 │ Enter  run /usr/bin/vw run disk ' keys:Enter 'wait:1 Unmount' 'wait:1 /dev/'
stepped "Enter on the view disk opens it"
show "the view, opened by the launcher"
pid=$(pgrep -x vw)
# The fields after the name in /proc/<pid>/stat: state, ppid, pgrp, session, tty, tpgid.
fore=$(sed 's/.*) //' "/proc/${pid:-none}/stat" 2> /dev/null | awk '{ if ($3 == $6) print "foreground" }')
# The pgrep of busybox prints argv[0] alone for -a: the whole argv is read from /proc.
cmd=$(tr '\0' ' ' 2> /dev/null < "/proc/${pid:-none}/cmdline")
if [ "$cmd" = "/usr/bin/vw run disk " ] && [ "$fore" = foreground ]; then
	ok "vw run disk is in the foreground of the terminal: pgrep -a vw '$(pgrep -a vw)', its argv '$cmd'"
else
	bad "vw run disk is in the foreground of the terminal: pgrep -a vw '$(pgrep -a vw)', its argv '$cmd', '$fore'"
fi
steps keys:q
back
stepped "the box is back when the view is left"

# --- what cannot be done from here ----------------------------------------------------------------
open_box
steps type:code 'wait:1 │ Enter  not installed: see whether ao can install code ' keys:Enter 'wait:1 │ not installed from here: the package code is in the '
stepped "code, a package of a vendor's repository: no choice, and the reason ao gives"
show "code, Enter"
steps keys:C-u type:boxdemo 'wait:1 │ Enter  not installed: see whether ao can install boxdemo ' keys:Enter 'wait:1 │ \[a\] install  Esc +│' keys:Escape 'wait:1 │ Enter  not installed: see whether ao can install boxdemo '
stepped "an entry of the sandbox: the choice is '[a] install  Esc', with no try"
steps keys:C-u type:mise 'wait:1 │ Enter  install mise with ao, then run mise ' keys:Enter 'wait:1 │ \[a\] install  Esc +│' keys:Escape 'wait:1 │ Enter  install mise with ao, then run mise '
stepped "mise: the choice is '[a] install  Esc', with no try, and Esc leaves it"
steps keys:C-u 'type:power off' 'wait:1 │ █ power off .* system +│' 'wait:1 │ Enter  run /usr/bin/rang power off +\(asks first\)' keys:Enter 'wait:1 │ run /usr/bin/rang power off\? \[y/N\]' keys:Enter 'wait:1 │ Enter  run /usr/bin/rang power off +\(asks first\)'
stepped "power off asks first, and Enter is no: the machine is still on"
steps keys:C-u 'type:reboot' 'wait:1 │ █ reboot .* system +│' keys:Enter 'wait:1 │ run /usr/bin/rang power reboot\? \[y/N\]' keys:Enter 'wait:1 │ Enter  run /usr/bin/rang power reboot +\(asks first\)'
stepped "reboot is that row too, not the program: it asks first, and Enter is no"
steps keys:C-u type:lock 'wait:1 │ █ lock .* system +│' 'wait:1 │ Enter  nothing: no command is defined for this row yet ' keys:Enter 'wait:1 │ no command is defined for this row yet '
stepped "lock, for which no verb is named: the row says so and runs nothing"
# With the interface down: no agent is installed here, so the verb hands over to ao, which
# would otherwise ask the vendor's own repository.
if doas ip link set eth0 down; then ok "the interface is down"; else bad "the interface is down"; fi
open_box
steps type:agent 'wait:1 │ █ agent .* system +│' 'wait:1 │ Enter  run /usr/bin/rang agent start ' keys:Enter 'wait:1 ^rang agent: .* is not installed; installing it with: ao ' 'wait:1 ^\[exit [1-9][0-9]*\] press a key'
stepped "agent runs rang agent start (no agent is installed and there is no network: it says so and ends)"
show "rang agent start, from its row"

end_terminal || bad "$why"
echo "launcher-actions-guest: the end"
exit $fail
