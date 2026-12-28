#!/bin/sh
# T10.2 / F155: test/vm, the machine that stays up between commands. Its commands arrive in one
# and the same guest and give back what they print and how they end; twenty of them take under
# 10 seconds; and when the client is killed with -9 its container is gone within 5 seconds.
# The rest of T10.2 is elsewhere: a view that refreshes in tmux in test/vw-run.sh.
set -u
. "$(dirname "$0")/common.sh"
cd "$ROOT" || exit 1
unset NET DIRECT
fail=0
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*"; fail=1; }

if test/vm status > /dev/null; then
  echo "FAIL - test/vm runs already in this checkout: $(test/vm status)"
  exit 1
fi
trap 'test/vm stop' EXIT INT TERM

# start: sets $name (the container) and $client (the process whose death ends it).
start() {
  said=$(test/vm start --direct 2>&1)
  name=$(printf '%s\n' "$said" | sed -n 's/^started \([^ ]*\) (client pid [0-9]*)$/\1/p')
  client=$(printf '%s\n' "$said" | sed -n 's/^started .* (client pid \([0-9]*\))$/\1/p')
  [ -n "$name" ] && [ -n "$client" ] && up
}
up() { docker ps --format '{{.Names}}' | grep -qxF "$name"; }
# gone <seconds>: the container ends within that time.
gone() {
  end=$(($(date +%s) + $1))
  while up; do [ "$(date +%s)" -lt "$end" ] || return 1; sleep 0.2; done
}

if start; then ok "test/vm start: $said"; else bad "test/vm start: $said"; exit 1; fi

from=$(date +%s)
got=''
for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do got="$got $(test/vm run "echo $i")"; done
secs=$(($(date +%s) - from))
if [ "$got" = " 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20" ] && [ "$secs" -lt 10 ]; then
  ok "twenty commands, one after the other, have their own answers in $secs s (under 10)"
else
  bad "twenty commands in $secs s:$got"
fi
test/vm run 'echo here > /tmp/left; exit 7'
rc=$?
if [ "$rc" -eq 7 ] && [ "$(test/vm run 'cat /tmp/left')" = here ]; then
  ok "a command ends with its own exit status, and the next one finds what it left"
else
  bad "a command that ends with 7 ended with $rc, or the next one is in another guest"
fi

kill -9 "$client"
if gone 5; then ok "the client killed with -9: its container is gone within 5 s"; else bad "the client killed with -9: $name still runs after 5 s"; fi
test/vm stop
if start && test/vm stop && gone 5 && ! test/vm status > /dev/null; then ok "it starts again after that, and test/vm stop ends it"; else bad "a second start and stop: $said"; fi

exit "$fail"
