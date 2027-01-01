#!/bin/sh
# T08.3, D08.3: how session-sway starts and ends what is its own; T08.22, D08.1: what a login
# makes of the way it ends. No VM: the scripts as they are installed, in a container, with the
# real dbus-daemon, and stand-ins for sway, rang and the launcher (test/session_sway.py). That the real ones come up is for test/desktop.sh.
set -u
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
[ $# -eq 0 ] || { echo "usage: $0" >&2; exit 2; }
exec docker run --rm -e PRODUCT_ID="$PRODUCT_ID" -v "$ROOT":/src:ro "alpine:${ALPINE_BRANCH#v}" \
	sh -c 'apk add -q dbus python3 >/dev/null && exec python3 /src/test/session_sway.py'
