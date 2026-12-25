#!/bin/sh
# SPDX-License-Identifier: Apache-2.0
# Usage: test/boot-disk.sh <installed.img> <passphrase-file|->
# T02.15: boots ONLY the installed disk (built by mkinstalled.sh) with OVMF - no live
# medium, no EXTRA_DISK. Unlocks the LUKS root over the serial console with the given
# passphrase, waits for ROOT-READY (the test-only /etc/local.d/report.start marker) and a
# login prompt. Exit 0 on that path.
# A wrong passphrase is expected to be rejected (re-prompt, never ROOT-READY): that is
# reported as a plain exit 1 with "passphrase rejected", not a harness failure.
set -u
[ $# -eq 2 ] || { echo "usage: $0 <installed.img> <passphrase-file|->" >&2; exit 2; }
img=$1
passfile=$2
. "$(dirname "$0")/common.sh"
# The passphrase goes to qemu.py as a file the test container can read (out/test, mode 600),
# never as a string on an argv or in the environment (F30). A private copy, so that the
# given file may live anywhere (or be stdin); removed again below.
mkdir -p "$ROOT/out/test"
PASSPHRASE_FILE="$ROOT/out/test/boot-disk.$$.pass"
export PASSPHRASE_FILE
if [ "$passfile" = - ]; then
	(umask 077 && cat > "$PASSPHRASE_FILE")
else
	(umask 077 && cat "$passfile" > "$PASSPHRASE_FILE")
fi || { rm -f "$PASSPHRASE_FILE"; echo "cannot read the passphrase: $passfile" >&2; exit 2; }
# In a subshell: qemu_py sets its own EXIT trap, and the copy must be removed either way.
(qemu_py "$img" diskboot)
rc=$?
rm -f "$PASSPHRASE_FILE"
exit "$rc"
