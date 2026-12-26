# Not run by itself: a piece of sh that test/showcase.sh puts in front of
# test/showcase-guest.sh, and test/mkinstalled.sh (DESKTOP=1) into the driver of the
# graphical smoke test. How a test knows, from outside, what a full-screen program has
# drawn in a tmux terminal, and waits for it: a view of `vw run` is captured, or
# photographed, only once the data of its sources is on the screen.
# The caller sets T (the tmux command with its own server, e.g. "tmux -u -L showcase") and
# PANE (the session or pane); WAIT may be set before this is read.
WAIT=${WAIT:-30} # seconds a condition gets, at least (each look at the screen takes a little more)
esc=$(printf '\033')

# end_terminal: ends the tmux server of $T and returns when its process is gone. The next
# `new-session` then starts a server of its own. `kill-server` alone returns while the old
# one is still ending, and a client that reaches it at that moment gets "server exited
# unexpectedly" and no terminal (F87; test/tmux-restart.sh shows it). No server: nothing to
# do. Exit status 1, and a line that says so, if it does not end within ten seconds or so.
end_terminal() {
	server=$($T display-message -p '#{pid}' 2> /dev/null)
	$T kill-server 2> /dev/null
	[ -n "$server" ] || return 0
	looks=200
	# A zombie (Z) has ended: it has let go of the socket, only its parent has not looked yet.
	while grep -q '^State:.[^ZX]' "/proc/$server/status" 2> /dev/null; do
		if [ "$looks" -eq 0 ]; then
			echo "the tmux server $server has not ended after kill-server"
			return 1
		fi
		looks=$((looks - 1))
		sleep 0.05
	done
}

# look: the screen now, with its colours and attributes in $shot, as plain text in $plain.
look() {
	shot=$($T capture-pane -e -p -t "$PANE")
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

# steps <step>...: takes the steps in order:
#   wait:<condition>   until the condition holds (see `holds`, `await`)
#   keys:<key>...      tmux key names, pressed one at a time
#   type:<text>        the text, typed as it is
# A wait that is not met ends the steps. Leaves in $failed 0, or the number of that step;
# in $shot and $plain the screen on which the last wait was met, or the screen as it was;
# in $last_wait the condition of the last wait that was met.
# The caller has `set -f`: the keys are split into words, no file name is ever meant.
steps() {
	failed=0
	step=0
	last_wait=
	for s in "$@"; do
		step=$((step + 1))
		case $s in
		wait:*)
			await "${s#wait:}" || { failed=$step; break; }
			last_wait=${s#wait:}
			;;
		keys:*)
			for k in ${s#keys:}; do
				$T send-keys -t "$PANE" "$k"
				sleep 0.2
			done
			;;
		type:*)
			$T send-keys -t "$PANE" -l "${s#type:}"
			sleep 0.2
			;;
		esac
	done
}
