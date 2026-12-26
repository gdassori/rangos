# Not run by itself: test/tmux-restart.sh puts ROUNDS and test/view-wait.sh in front of this
# and runs it in the booted image. Ends a tmux server and starts the next one, ROUNDS times
# each way: with `kill-server` alone, as the tests did until F87, and with `new_terminal`.
T="tmux -L restart"
# rounds <command that ends the old terminal and starts a new one>: how many of ROUNDS did
# not get one. An old server that does not end stops the rounds: they are not all there then.
rounds() {
	lost=0
	i=0
	while [ "$i" -lt "$ROUNDS" ]; do
		i=$((i + 1))
		"$1"
		case $? in
		0) ;;
		1) echo "stopped in round $i: $why"; return ;;
		*) lost=$((lost + 1)); echo "$why" >> /tmp/restart.err ;;
		esac
	done
	echo "$lost"
}
at_once() {
	$T kill-server 2> /dev/null
	why=$($T new-session -d -s x "sleep 600" 2>&1) || return 2
}
waited() { new_terminal -s x "sleep 600"; }
: > /tmp/restart.err
echo "AT_ONCE=$(rounds at_once)"
sort /tmp/restart.err | uniq -c
end_terminal || echo "FAIL - $why"
: > /tmp/restart.err
echo "WAITED=$(rounds waited)"
sort /tmp/restart.err | uniq -c
last=$($T display-message -p '#{pid}')
end_terminal || echo "FAIL - $why"
if [ -n "$last" ] && ! grep -q '^State:.[^ZX]' "/proc/$last/status" 2> /dev/null; then echo "GONE=1"; else echo "GONE=0 ($last)"; fi
end_terminal
echo "NONE=$?"
echo RESTART_END=1
