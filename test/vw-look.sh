#!/bin/sh
# F98 end-to-end: the look of `vw run` on the text console of the image (D07.2, D08.10), and
# the line under the launcher's box.
#   test/vw-look.sh    needs out/<PRODUCT_ID>.efi (./build.sh all)
# One boot with a network card. As root, on a console of its own (tty9, not the one shown):
# `vw run` on views/examples/services.view, then the launcher; what the kernel stored for
# each cell is read back (/dev/vcsu9: the character; /dev/vcsa9: its glyph and its colours).
# What a picture shows of it, and foot in sway, is in the film of a run and in the pictures
# of test/smoke-desktop.sh. The layout is tested in views/vw/src/tui.rs, the contrast of each
# style in views/tui-kit/src/look.rs.
set -u
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
[ $# -eq 0 ] || { echo "usage: $0" >&2; exit 2; }
guest="cat > /tmp/services.view <<'@@VIEW@@'
$(cat "$ROOT/views/examples/services.view")
@@VIEW@@
$(cat "$TESTDIR/vw-look-guest.sh")"
rc=0
NET=1 CMD_TIMEOUT=${CMD_TIMEOUT:-300} "$TESTDIR/run.sh" "$guest" || rc=$?
if [ "$rc" = 0 ]; then echo "vw-look.sh: all checks passed"; else echo "FAIL - vw-look.sh: exit status $rc"; exit 1; fi
