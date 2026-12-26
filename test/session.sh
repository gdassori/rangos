#!/bin/sh
# T08.10 end-to-end: `rang session` (D08.2), the tmux layout on demand.
#   test/session.sh    needs out/<PRODUCT_ID>.efi (./build.sh all)
# Two boots of the live image, no network interface:
#   1. the command of the Done-check as it is written, `test/run.sh 'pgrep tmux'` after a
#      fresh boot: nothing;
#   2. test/session-guest.sh as the default user, in tmux terminals of another server: the
#      layout, attach and re-attach, --json, no terminal, inside the session, the agent
#      window with no agent and no network, the person's own ~/.tmux.conf, the launcher's row.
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
out=$("$TESTDIR/run.sh" 'pgrep tmux' 2>&1)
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
if [ "$fail" -eq 0 ]; then echo "session.sh: all checks passed"; else echo "session.sh: FAILURES above" >&2; fi
exit $fail
