# Runs in the guest (sh), fed by test/showcase.sh over the serial console: captures what the
# shipped commands print and what a terminal shows for `vw`, for the CI report's showcase.
# Each capture is printed as
#   @@CAP <id> <status>@@ / base64 of the capture / @@END@@
# so that escape sequences and long lines survive the serial line; test/showcase.py on the
# host decodes them and asserts their content. <status> of a command's output is its exit
# status; of a terminal screen it is 0, or the number of the step (see `screen`) whose
# condition was not met in time, or 127 when no terminal could be started. A view also
# prints `@@QUIT <id> <exit status of vw run>@@` after its capture. $1 is the blank disk
# `installer plan` is pointed at; the views are the files test/showcase.sh copied to /tmp.
disk=$1
set -f # the steps below are split into words: no file name is ever meant

# text <id> <command...>: the command's own output, stdout and stderr together.
text() {
	id=$1
	shift
	out=$("$@" 2>&1)
	rc=$?
	echo "@@CAP $id $rc@@"
	printf '%s\n' "$out" | base64
	echo "@@END@@"
}

# The terminal: a detached 100x28 tmux terminal of its own (its own server, -L showcase:
# nothing to do with the user's session). Its screen is the terminal emulator's own state,
# so a full-screen program is captured as drawn.
T="tmux -u -L showcase"
WAIT=30 # seconds a condition gets, at least (each look at the screen takes a little more)
esc=$(printf '\033')

# look: the screen now, with its colours and attributes in $shot, as plain text in $plain.
look() {
	shot=$($T capture-pane -e -p -t showcase)
	plain=$(printf '%s\n' "$shot" | sed "s/$esc\[[0-9;]*m//g")
}

# holds <condition>: is it true of $plain? A condition is "<n> <extended regex>" (at least
# n lines of the screen match) or "awk <program>" (the program, fed the screen, exits 0).
# No condition holds while the view says that a source has not delivered yet: `loading` in
# the heading of a widget or after a line of text, `no data yet` in the title bar.
holds() {
	if printf '%s\n' "$plain" | grep -Eq 'no data yet|^(==|--) .* loading [=-]*$|\[loading\]'; then
		return 1
	fi
	case $1 in
	awk\ *) printf '%s\n' "$plain" | awk "${1#awk }" ;;
	*) [ "$(printf '%s\n' "$plain" | grep -Ec -- "${1#* }")" -ge "${1%% *}" ] ;;
	esac
}

# await <condition>: looks four times a second, for $WAIT seconds, until the condition
# holds on two screens 0.3 s apart: a frame that is only half drawn, or on its way to the
# next one, is never the capture. The second of the two screens is left in $shot.
await() {
	n=$((WAIT * 4))
	while [ "$n" -gt 0 ]; do
		look
		if holds "$1"; then
			sleep 0.3
			look
			holds "$1" && return 0
		fi
		sleep 0.25
		n=$((n - 1))
	done
	return 1
}

# screen <id> <command line> <step>...: types the command line into the shell of a new
# terminal, then takes the steps in order:
#   wait:<condition>   until the condition holds (see `holds`, `await`)
#   keys:<key>...      tmux key names, pressed one at a time
#   type:<text>        the text, typed as it is
# The capture is the screen on which the last `wait` was met. A step that is not met ends
# the steps: the capture is then the screen as it was, and <status> is the step's number.
screen() {
	id=$1
	line=$2
	shift 2
	$T kill-server 2>/dev/null
	$T new-session -d -s showcase -x 100 -y 28 || { echo "@@CAP $id 127@@"; echo "@@END@@"; return 1; }
	# The shell's prompt first: keys sent before it would be echoed twice on the screen.
	i=0
	while [ $i -lt 40 ] && ! $T capture-pane -p -t showcase | grep -q '[^[:space:]]'; do
		sleep 0.25
		i=$((i + 1))
	done
	$T send-keys -t showcase -l "$line"
	$T send-keys -t showcase Enter
	failed=0
	step=0
	for s in "$@"; do
		step=$((step + 1))
		case $s in
		wait:*) await "${s#wait:}" || { failed=$step; break; } ;;
		keys:*)
			for k in ${s#keys:}; do
				$T send-keys -t showcase "$k"
				sleep 0.2
			done
			;;
		type:*)
			$T send-keys -t showcase -l "${s#type:}"
			sleep 0.2
			;;
		esac
	done
	echo "@@CAP $id $failed@@"
	printf '%s\n' "$shot" | base64
	echo "@@END@@"
}

# view <id> <file.view> <step>...: `vw run` on the file, captured as `screen` does, then
# ended with Ctrl-c (it quits from anywhere: a confirmation, a form field) before the
# terminal goes away. A `vw run` that outlives its terminal would keep the processor busy
# under the captures that follow, so one that does not end is killed, and reported.
view() {
	id=$1
	file=$2
	shift 2
	screen "$id" "vw run $file; echo \"vw run ended: \$?\"" "$@" || return
	$T send-keys -t showcase C-c
	ended=none
	i=0
	while [ $i -lt 40 ]; do
		ended=$($T capture-pane -p -t showcase | sed -n 's/^vw run ended: \([0-9]*\)$/\1/p' | tail -n 1)
		[ -n "$ended" ] && break
		ended=none
		sleep 0.25
		i=$((i + 1))
	done
	echo "@@QUIT $id $ended@@"
	$T kill-server 2>/dev/null
	pkill -KILL -x vw 2>/dev/null
}

# The views, each with the data of this machine. A row is waited for in the shape its
# source gives it, never a label of the view: the labels are drawn before any data.

# A table and its selection: the services, the third one selected.
view vw-services /tmp/services.view \
	'wait:5 ^[> ] [^ ]+ +\[ +[a-z]+ +\]' \
	'keys:j j' \
	'wait:awk /^  name +state/ { h = NR } h && NR == h + 3 && /^> / { ok = 1 } END { exit !ok }'

# The filter of a table: the installed packages, down to those with "lib" in a field.
view vw-filter /tmp/packages.view \
	'wait:5 ^[> ] [^ ]+ +[^ ]+ +\{[^ ]+\} ' \
	'keys:/' \
	'type:lib' \
	'wait:1 ^== Packages [0-9]+/[0-9]+ rows  /lib_ '

# Several widgets in one view: two lines of text, a chart with at least eight of its
# one-a-second columns, a table.
view vw-processes /tmp/processes.view \
	'wait:5 ^[> ] [0-9]+ +[^ ]+ +[0-9][0-9.]*[kmg]? +[^ ]' \
	'wait:1 ^[#.]{8,} *$'

# A stream and a form. The system logger does not run in the live image: it is started
# here (the daemon alone, not its service, which would start others) unless a line logged
# first shows that one is running, for `tail -f /var/log/messages` to have a file to
# follow. The form is then used as a user would: one note sent with Enter, a second one
# typed and left.
# logged <text> <tries>: is the text in the log, looking four times a second?
logged() {
	i=0
	while [ $i -lt "$2" ]; do
		grep -q "showcase: $1" /var/log/messages 2>/dev/null && return 0
		sleep 0.25
		i=$((i + 1))
	done
	return 1
}
logger -t showcase 'the system logger was already running' 2>/dev/null
if ! logged 'the system logger was already running' 8; then
	rm -f /dev/log
	syslogd
	i=0
	while [ $i -lt 40 ] && [ ! -S /dev/log ]; do
		sleep 0.25
		i=$((i + 1))
	done
	logger -t showcase 'the showcase started the system logger'
	logged 'the showcase started the system logger' 40
fi
view vw-form /tmp/syslog.view \
	'wait:1 showcase: the (showcase started the system logger|system logger was already running)$' \
	'keys:Tab' \
	'type:sent from the form of this view' \
	'keys:Enter' \
	'wait:1 view: sent from the form of this view' \
	'type:typed, not sent' \
	'wait:1 ^  > Message: typed, not sent'

# An action about to run: `j` selects the next file system (if there is more than one),
# Tab goes to the Unmount button, Enter presses it. The confirmation shows the argv; it
# is left unanswered, and Ctrl-c ends the view: nothing is unmounted.
view vw-confirm /tmp/disk.view \
	'wait:1 ^[> ] [^ ]+ +[0-9.]+[A-Za-z]* +[0-9.]+[A-Za-z]* +[0-9.]+[A-Za-z]* +[0-9]+% +/' \
	'keys:j Tab Enter' \
	'wait:awk /Confirm: Unmount/ { a = 1 } /umount -- \// { b = 1 } /\[ No \]/ { c = 1 } END { exit !(a && b && c) }'

# A view with a mistake: the shell's own screen, no view is drawn.
screen vw-broken 'cat /tmp/unknown-field.view; vw check /tmp/unknown-field.view; echo "exit status $?"' \
	'wait:1 ^exit status [0-9]'
$T kill-server 2>/dev/null

text rang-help rang --help
text ao-help ao --help
text installer-help /usr/sbin/installer help
text installer-plan /usr/sbin/installer plan --disk "$disk" --dry-run
echo "@@SHOWCASE-DONE@@"
