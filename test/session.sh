#!/bin/sh
# T08.10 end-to-end: `rang session` (D08.2), the tmux layout on demand.
#   test/session.sh    needs out/<PRODUCT_ID>.efi (./build.sh all)
# Three boots of the live image, no network interface:
#   1. the command of the Done-check as it is written, `test/run.sh 'pgrep tmux'` after a
#      fresh boot: nothing;
#   2. test/session-guest.sh as the default user, in tmux terminals of another server: the
#      layout, attach and re-attach, --json, no terminal, inside the session, the agent
#      window with no agent and no network, the person's own ~/.tmux.conf, the launcher's row;
#   3. the layout on a text console, whose memory says which colours it shows (F93).
set -u
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
cd "$ROOT" || exit 1
[ $# -eq 0 ] || { echo "usage: $0" >&2; exit 2; }
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }

[ -f "${IMAGE:-$ROOT/out/$PRODUCT_ID.efi}" ] || { bad "no image: run ./build.sh all first"; exit 1; }

# pgrep exits 1 when it finds nothing, and prints nothing.
out=$("$TESTDIR/run.sh" 'pgrep tmux')
rc=$?
if [ "$rc" -eq 1 ] && [ -z "$(printf '%s' "$out" | tr -d '[:space:]')" ]; then
	ok "test/run.sh 'pgrep tmux' after a fresh boot finds nothing (exit status 1, no output)"
else
	bad "test/run.sh 'pgrep tmux' after a fresh boot: exit status $rc, output '$out'"
fi

# The user half travels inside the command, as a here-document (as in test/launcher-tui.sh).
guest="cat > /tmp/session-user.sh <<'@@USER-HALF@@'
PRODUCT_ID=$PRODUCT_ID
$(cat "$TESTDIR/view-wait.sh")
$(cat "$TESTDIR/session-guest.sh")
@@USER-HALF@@
chmod 644 /tmp/session-user.sh
su -s /bin/sh $DEFAULT_USER -c 'sh /tmp/session-user.sh'"
out=$(CMD_TIMEOUT=${CMD_TIMEOUT:-600} "$TESTDIR/run.sh" "$guest" 2>&1)
rc=$?
printf '%s\n' "$out"
if [ "$rc" -eq 0 ] && printf '%s\n' "$out" | tr -d '\r' | grep -qx 'session-guest: the end'; then
	ok "the guest half ran to its end with every check passing"
else
	bad "the guest half ran to its end with every check passing (exit status $rc)"
fi
# The console has sixteen colours, of which eight can be a ground, and answers no question about
# itself: only a real one shows what tmux makes of that. Its memory holds two bytes for each
# place: the sign, and the colours (0 black, 1 blue, 2 green, 3 cyan, 4 red, 7 white, 15 bright
# white; the ground is the higher half).
guest="cat > /tmp/console.sh <<'@@CONSOLE@@'
cd /tmp
rang session > /dev/null 2>&1 < /dev/null
tmux set-option -g @os-status '#[fg=white,bg=red]an alert#[default] and a field'
exec rang session
@@CONSOLE@@
chmod 644 /tmp/console.sh
openvt -c 9 -- su -s /bin/sh $DEFAULT_USER -c 'TERM=linux HOME=/tmp sh /tmp/console.sh'
$(cat <<'CONSOLE'
# colours <text>: text and ground of <text> where it is last on the console.
colours() {
	dd if=/dev/vcsa9 bs=4 skip=1 2>/dev/null | od -An -v -tu1 -w2 | awk -v t="$1" '
		{ s = s sprintf("%c", $1 > 31 && $1 < 127 ? $1 : 32); a[NR] = $2 }
		END { for (i = length(s) - length(t) + 1; i > 0; i--) if (substr(s, i, length(t)) == t) { print a[i] % 16 "/" int(a[i] / 16); exit }; print "not there" }'
}
n=60
while [ "$n" -gt 0 ] && { [ "$(colours 'an alert and a field')" = "not there" ] || [ "$(colours ':agent*')" = "not there" ]; }; do sleep 0.5; n=$((n - 1)); done
echo "CONSOLE: bar $(colours ']'), field $(colours ' and a field'), open window $(colours ':agent*'), alert $(colours 'an alert')"
CONSOLE
)"
out=$("$TESTDIR/run.sh" "$guest" 2>&1)
printf '%s\n' "$out"
if printf '%s\n' "$out" | tr -d '\r' | grep -qx 'CONSOLE: bar 7/0, field 7/0, open window 0/3, alert 15/4'; then
	ok "on the text console: the bar white on black, the open window black on cyan, an alert bright white on red"
else
	bad "on the text console: the bar white on black, the open window black on cyan, an alert bright white on red"
fi
if [ "$fail" -eq 0 ]; then echo "session.sh: all checks passed"; else echo "session.sh: FAILURES above" >&2; fi
exit $fail
