#!/bin/sh
# T08.17 end-to-end: the launcher's row of the agent, and the launcher in the popup of
# `rang session` (D08.10).
#   test/launcher-agent.sh    needs out/<PRODUCT_ID>.efi (./build.sh all)
# One boot of the live image with a network interface: test/launcher-agent-guest.sh as the
# default user, with an agent of its own that writes its arguments to a file. No host is
# contacted: the one connection of the test, which shows that the count of connections
# counts, goes to a closed port of the virtual machine's own gateway.
set -u
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
cd "$ROOT" || exit 1
[ $# -eq 0 ] || { echo "usage: $0" >&2; exit 2; }
[ -f "${IMAGE:-$ROOT/out/$PRODUCT_ID.efi}" ] || { echo "FAIL - no image: run ./build.sh all first"; exit 1; }

# The user half travels inside the command, as a here-document (as in test/session.sh).
guest="cat > /tmp/launcher-agent-user.sh <<'@@USER-HALF@@'
PRODUCT_ID=$PRODUCT_ID
$(cat "$TESTDIR/view-wait.sh")
$(cat "$TESTDIR/launcher-agent-guest.sh")
@@USER-HALF@@
chmod 644 /tmp/launcher-agent-user.sh
su -s /bin/sh $DEFAULT_USER -c 'sh /tmp/launcher-agent-user.sh'"
out=$(NET=1 CMD_TIMEOUT=${CMD_TIMEOUT:-600} "$TESTDIR/run.sh" "$guest" 2>&1)
rc=$?
printf '%s\n' "$out"
if [ "$rc" -eq 0 ] && printf '%s\n' "$out" | tr -d '\r' | grep -qx 'launcher-agent-guest: the end'; then
	echo "ok   - the guest half ran to its end with every check passing"
else
	echo "FAIL - the guest half ran to its end with every check passing (exit status $rc)"
	exit 1
fi
