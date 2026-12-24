#!/bin/sh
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
if [ "$passfile" = - ]; then
	PASSPHRASE=$(cat)
else
	PASSPHRASE=$(cat "$passfile")
fi
export PASSPHRASE
. "$(dirname "$0")/common.sh"
qemu_py "$img" diskboot
