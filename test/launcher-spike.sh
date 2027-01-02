#!/bin/sh
# Usage: test/launcher-spike.sh [console] [packages]     (both without a word)
# T08.12 (D08.10), a measuring spike: boots out/$PRODUCT_ID.efi (build it first) twice with a
# NIC (NET=1) and runs one part of test/launcher-spike-guest.sh in each guest. CI runs the first
# (F57); the second measured the candidates once, for D08.10, and is run by hand to do it again:
#   console    the ten glyphs of D08.10 on vt1 with the kernel's font and with the console
#              font of D03.7, the 16-colour palette escape, the bytes of Alt+Enter;
#   packages   installed size, dependencies and download of the launcher candidates
#              (fuzzel, bemenu, tofi, wofi, rofi, fzf) on the image's Alpine branch.
# The measured values are printed between `=== T08.12 <part> BEGIN ===` and `END` markers:
# the log of the CI run is where D08.10 takes its numbers from. One `ok`/`FAIL` line per
# check; exits non-zero if a measurement could not be taken. Nothing is installed in the
# image and nothing here is secret.
set -eu
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"

export NET=1
export CMD_TIMEOUT=${CMD_TIMEOUT:-300}

guest=$(cat "$TESTDIR/launcher-spike-guest.sh")
fail=0
for part in ${*:-console packages}; do
	rc=0
	# The guest script travels as the command itself (qemu.py feeds it base64-encoded).
	"$TESTDIR/run.sh" "set -- $part
$guest" || rc=$?
	if [ "$rc" != 0 ]; then
		echo "FAIL - part $part ran to its end with every check passing (exit status $rc)"
		fail=1
		# What the guest printed before a timeout is only in the serial log of that run.
		log="$ROOT/out/test/serial.log"
		if [ -f "$log" ]; then
			echo "--- serial log of part $part, from its BEGIN marker ---"
			tr -d '\r' < "$log" | sed -n '/^=== T08.12 .* BEGIN ===/,$p' | sed 's/^/| /' | tail -n 200
		fi
	fi
done
exit $fail
