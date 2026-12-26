#!/bin/sh
# F87: a test that ends its tmux server and starts another at once can get no terminal: the
# new client reaches the old server while it ends ("server exited unexpectedly"). Boots the
# image and does it ROUNDS (default 200) times each way, with the image's own tmux:
#   - with `end_terminal` (test/view-wait.sh), which waits for the old server's process to
#     be gone and is what the tests use: every start must get its terminal;
#   - with `kill-server` alone: how often the race was lost is printed and not judged, it
#     depends on the machine.
# Needs out/<PRODUCT_ID>.efi. Without a VM, in a container that has tmux and `sh`:
#   (echo ROUNDS=1000; cat test/view-wait.sh test/tmux-restart-guest.sh) | docker run --rm -i <image> sh
set -u
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROUNDS=${ROUNDS:-200}
fail=0
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*"; fail=1; }

out=$(CMD_TIMEOUT=${CMD_TIMEOUT:-300} "$TESTDIR/run.sh" "ROUNDS=$ROUNDS
$(cat "$TESTDIR/view-wait.sh")
$(cat "$TESTDIR/tmux-restart-guest.sh")" < /dev/null)
printf '%s\n' "$out"
line() { printf '%s\n' "$out" | grep -qxF -- "$1"; }
if line RESTART_END=1; then ok "the rounds in the guest ran to their end"; else bad "the rounds in the guest did not run to their end"; fi
echo "with kill-server alone $(printf '%s\n' "$out" | sed -n 's/^AT_ONCE=//p') of $ROUNDS starts got no terminal (not judged)"
if line WAITED=0; then ok "with end_terminal each of $ROUNDS starts got its terminal"; else bad "with end_terminal some of $ROUNDS starts got no terminal"; fi
if line GONE=1; then ok "after end_terminal the process of the server is gone"; else bad "after end_terminal the process of the server is still there"; fi
if line NONE=0; then ok "end_terminal without a server does nothing"; else bad "end_terminal without a server fails"; fi

[ "$fail" -eq 0 ] && echo "PASS - tmux-restart" || echo "FAIL - tmux-restart"
exit "$fail"
