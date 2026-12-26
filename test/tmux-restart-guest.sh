# Not run by itself: test/tmux-restart.sh puts ROUNDS and test/view-wait.sh in front of this
# and runs it in the booted image. Ends a tmux server and starts the next one, ROUNDS times
# each way: with `kill-server` alone, as the tests did until F87, and with `end_terminal`.
T="tmux -L restart"
one="sleep 600"
# rounds <command that ends the old server>: how many of ROUNDS starts got no terminal.
rounds() {
	lost=0
	i=0
	while [ "$i" -lt "$ROUNDS" ]; do
		i=$((i + 1))
		$1
		$T new-session -d -s x "$one" 2>> /tmp/restart.err || lost=$((lost + 1))
	done
	echo "$lost"
}
at_once() { $T kill-server 2> /dev/null; }
: > /tmp/restart.err
echo "AT_ONCE=$(rounds at_once)"
sort /tmp/restart.err | uniq -c
end_terminal
: > /tmp/restart.err
echo "WAITED=$(rounds end_terminal)"
sort /tmp/restart.err | uniq -c
last=$($T display-message -p '#{pid}')
end_terminal
if [ -n "$last" ] && ! grep -q '^State:.[^ZX]' "/proc/$last/status" 2> /dev/null; then echo "GONE=1"; else echo "GONE=0 ($last)"; fi
end_terminal
echo "NONE=$?"
echo RESTART_END=1
