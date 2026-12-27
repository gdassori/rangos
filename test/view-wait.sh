# Not run by itself: a piece of sh that test/showcase.sh puts in front of
# test/showcase-guest.sh, and test/mkinstalled.sh (DESKTOP=1) into the driver of the
# graphical smoke test. How a test knows, from outside, what a full-screen program has
# drawn in a tmux terminal, and waits for it: a view of `vw run` is captured, or
# photographed, only once the data of its sources is on the screen.
# The caller sets T (the tmux command with its own server, e.g. "tmux -u -L showcase") and
# PANE (the session or pane); WAIT may be set before this is read.
WAIT=${WAIT:-30} # seconds a condition gets, at least (each look at the screen takes a little more)
esc=$(printf '\033')

# end_terminal: ends the tmux server of $T and returns when its process has ended. No
# server: nothing to do. Exit status 1, with the reason in $why, if it is still there after
# END_WAIT looks, 0.05 s apart; the caller reports that. To start another terminal use
# new_terminal, never `new-session` after this or after a bare `kill-server`.
end_terminal() {
	server=$($T display-message -p '#{pid}' 2> /dev/null)
	$T kill-server 2> /dev/null
	[ -n "$server" ] || return 0
	looks=${END_WAIT:-200}
	# A zombie (Z) has ended: it has let go of the socket, only its parent has not looked yet.
	while grep -q '^State:.[^ZX]' "/proc/$server/status" 2> /dev/null; do
		if [ "$looks" -eq 0 ]; then
			why="the tmux server (process $server) has not ended after kill-server"
			return 1
		fi
		looks=$((looks - 1))
		sleep 0.05
	done
}

# new_terminal <argument of new-session>...: ends the old terminal and starts the new one,
# detached, on a server of its own. `kill-server` returns while the old server is still
# ending, and a client that reaches it at that moment gets "server exited unexpectedly" and
# no terminal (F87; test/tmux-restart.sh shows it): so the new one starts only when the old
# one has ended. The reason of a failure is in $why; exit status 1 if the old server has not
# ended (nothing was started), 2 if the new one did not start.
new_terminal() {
	end_terminal || return 1
	why=$($T new-session -d "$@" 2>&1) && return 0
	why="no new tmux terminal: $why"
	return 2
}

# look: the screen now, with its colours and attributes in $shot, as plain text in $plain.
look() {
	shot=$($T capture-pane -e -p -t "$PANE")
	plain=$(printf '%s\n' "$shot" | sed "s/$esc\[[0-9;]*m//g")
}

# holds <condition>: is it true of $plain? A condition is "<n> <extended regex>" (at least
# n lines of the screen match) or "awk <program>" (the program, fed the screen, exits 0).
# No condition holds while the view says that a source has not delivered yet: `loading` in
# the heading of a widget or after a line of text, `no data yet` beside the title.
holds() {
	if printf '%s\n' "$plain" | grep -Eq 'no data yet|^(├─)?(█|─) .* loading (─)*(┤)?$|\[loading\]'; then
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
