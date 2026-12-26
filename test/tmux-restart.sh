#!/bin/sh
# F87: a test that ends its tmux server and starts another at once can get no terminal: the
# new client reaches the old server while it ends ("server exited unexpectedly").
#   1. Without a VM: a stand-in for tmux whose server does not end on kill-server.
#      `new_terminal` (test/view-wait.sh) starts nothing and says why, and
#      test/showcase-guest.sh, which uses it, stops there with a FAIL. A new terminal that
#      does not start is told apart from that.
#   2. Boots the image and starts one server after another ROUNDS (default 200) times each
#      way, with the image's own tmux: with `new_terminal`, which waits for the old server's
#      process to end and is what the tests use, every start must get its terminal; with
#      `kill-server` alone how often the race was lost is printed and not judged, it depends
#      on the machine.
# Needs out/<PRODUCT_ID>.efi. Without a VM, part 2 in a container that has tmux and `sh`:
#   (echo ROUNDS=1000; cat test/view-wait.sh test/tmux-restart-guest.sh) | docker run --rm -i <image> sh
# and part 1 alone with ROUNDS=0.
set -u
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROUNDS=${ROUNDS:-200}
fail=0
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*"; fail=1; }

echo "== an old server that does not end (a stand-in)"
tmp=$(mktemp -d) || exit 1
sleep 600 &
stays=$!
trap 'kill "$stays" 2> /dev/null; rm -rf "$tmp"' EXIT
cat > "$tmp/tmux" <<'EOF'
#!/bin/sh
echo "$*" >> "$0.calls"
case "$*" in
*display-message*) cat "$0.pid" 2> /dev/null ;;
*new-session*) echo "no terminal today" >&2; exit 1 ;;
esac
EOF
chmod +x "$tmp/tmux"
echo "$stays" > "$tmp/tmux.pid"
END_WAIT=3
export END_WAIT
. "$TESTDIR/view-wait.sh"
T="$tmp/tmux -L stand-in"
new_terminal -s x "sleep 1"
rc=$?
if [ "$rc" -eq 1 ] && [ "$why" = "the tmux server (process $stays) has not ended after kill-server" ] \
	&& grep -q kill-server "$tmp/tmux.calls" && ! grep -q new-session "$tmp/tmux.calls"; then
	ok "new_terminal starts nothing next to it: $why"
else
	bad "new_terminal next to an old server that stays: exit status $rc, '$why'"; cat "$tmp/tmux.calls"
fi
: > "$tmp/tmux.calls"
out=$(PATH="$tmp:$PATH" sh -c "$(cat "$TESTDIR/view-wait.sh" "$TESTDIR/showcase-guest.sh")" sh /dev/null 2>&1)
rc=$?
if [ "$rc" -eq 1 ] && [ "$out" = "FAIL - $why" ] && ! grep -q new-session "$tmp/tmux.calls"; then
	ok "test/showcase-guest.sh stops there: exit status 1, '$out'"
else
	bad "test/showcase-guest.sh does not stop there: exit status $rc, '$out'"
fi
rm "$tmp/tmux.pid"
new_terminal -s x "sleep 1"
rc=$?
if [ "$rc" -eq 2 ] && [ "$why" = "no new tmux terminal: no terminal today" ]; then
	ok "no old server, and the new one does not start: $why"
else
	bad "a new terminal that does not start: exit status $rc, '$why'"
fi

if [ "$ROUNDS" -gt 0 ]; then
	echo "== one server after another, in the image"
	out=$(CMD_TIMEOUT=${CMD_TIMEOUT:-300} "$TESTDIR/run.sh" "ROUNDS=$ROUNDS
$(cat "$TESTDIR/view-wait.sh")
$(cat "$TESTDIR/tmux-restart-guest.sh")" < /dev/null)
	printf '%s\n' "$out"
	line() { printf '%s\n' "$out" | grep -qxF -- "$1"; }
	if line RESTART_END=1; then ok "the rounds in the guest ran to their end"; else bad "the rounds in the guest did not run to their end"; fi
	echo "with kill-server alone $(printf '%s\n' "$out" | sed -n 's/^AT_ONCE=//p') of $ROUNDS starts got no terminal (not judged)"
	if line WAITED=0; then ok "with new_terminal each of $ROUNDS starts got its terminal"; else bad "with new_terminal some of $ROUNDS starts got no terminal"; fi
	if line GONE=1; then ok "after end_terminal the process of the server is gone"; else bad "after end_terminal the process of the server is still there"; fi
	if line NONE=0; then ok "end_terminal without a server does nothing"; else bad "end_terminal without a server fails"; fi
fi

[ "$fail" -eq 0 ] && echo "PASS - tmux-restart" || echo "FAIL - tmux-restart"
exit "$fail"
