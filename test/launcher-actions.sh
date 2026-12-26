#!/bin/sh
# T08.16 on an installed disk: what Enter does in the launcher (D08.10) on a command that is
# not installed, on a view and on the system rows.
#   test/launcher-actions.sh    needs out/<PRODUCT_ID>.efi (./build.sh all)
#
#   1. test/mkinstalled.sh builds a disk through `installer run`, with tmux on it to type
#      into (PACKAGES_EXTRA) and DOAS=1, a test-only doas rule: root puts the two fixtures
#      below in place;
#   2. one boot, with a network interface, logged in as the user:
#      test/launcher-actions-guest.sh. `rang launcher query --json` for htop against
#      `ao which --json htop`, and for each system row; then the launcher in a tmux
#      terminal, driven with keys: the choice, Esc, `a` (ao, its question, the password,
#      htop), `t`, a view, an entry nothing can install, and system rows.
#
# The fixtures, root's: the file views/examples/disk.view as a shipped view (in
# /usr/share/<product id>/views: no image ships a view yet, F63), and an entry of the
# sandbox in /etc/<product id>/commands, which has no install line.
# Host the guest contacts: the package mirror (`ao htop`, `ao try jq`).
#
# Secrets (F30): the password of the user is typed by qemu.py at a prompt of the guest
# script, which hands it to tmux on a standard input, never on an argv; no captured output
# may contain it.
set -eu
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
. "$TESTDIR/common.sh"

fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
line() { printf '%s\n' "$1" | grep -qxF -- "$2"; }

mkdir -p "$ROOT/out/test"
img="$ROOT/out/test/launcher-actions.img"
passf="$ROOT/out/test/launcher-actions.pass"
userpassf="$ROOT/out/test/launcher-actions.userpass"
patterns="$ROOT/out/test/launcher-actions.patterns"
cleanup() { rm -f "$img" "$passf" "$userpassf" "$patterns"; }
trap cleanup EXIT
cleanup

# scan <captured output>: neither it nor the serial log of the run that produced it may
# contain a generated secret, plain or in base64 (the form qemu.py copies files in).
leaked=0
scan() {
	[ -s "$patterns" ] || return 0
	if printf '%s\n' "$1" | grep -qF -f "$patterns"; then leaked=1; fi
	if [ -f "$ROOT/out/test/serial.log" ]; then
		if grep -qaF -f "$patterns" "$ROOT/out/test/serial.log"; then leaked=1; fi
	fi
}

# --- 1. a fresh install, through the installer. ---
set +e
build=$(DOAS=1 PACKAGES_EXTRA=tmux SIZE_MIB=1536 USERPASS_OUT="$userpassf" "$TESTDIR/mkinstalled.sh" "$img" "$passf" 2>&1)
build_rc=$?
set -e
if [ -s "$passf" ] && [ -s "$userpassf" ]; then
	(
		umask 077
		for f in "$passf" "$userpassf"; do
			cat "$f"; echo
			base64 -w0 < "$f"; echo
		done > "$patterns"
	)
fi
scan "$build"
echo "$build"
if [ "$build_rc" -eq 0 ] && line "$build" "mkinstalled: done" && [ -s "$img" ] && [ -s "$patterns" ]; then
	ok "a fresh disk is installed through the installer"
else
	bad "a fresh disk is installed through the installer (packages from the package mirror)"
	echo "launcher-actions.sh: no installed disk, nothing to test" >&2
	exit 1
fi

# --- 2. one boot, with a network interface. The guest half prints its own "ok" and "FAIL"
# lines. ---
export PASSPHRASE_FILE=$passf
export LOGIN_USER=$DEFAULT_USER
export LOGIN_PASS_FILE=$userpassf
export NET=1
export CMD_TIMEOUT=${CMD_TIMEOUT:-900}
script="PRODUCT_ID=$PRODUCT_ID
view_src=\$(cat <<'@@VIEW@@'
$(cat "$ROOT/views/examples/disk.view")
@@VIEW@@
)
$(cat "$TESTDIR/view-wait.sh")
$(cat "$TESTDIR/launcher-actions-guest.sh")"
set +e
out=$(qemu_py "$img" diskboot "$script")
rc=$?
set -e
scan "$out"
echo "$out"
if [ "$rc" -eq 0 ] && line "$out" "launcher-actions-guest: the end"; then
	ok "the guest half ran to its end with every check passing"
else
	bad "the guest half ran to its end with every check passing (exit status $rc)"
fi
if [ "$leaked" -eq 0 ]; then
	ok "no generated secret in any captured output or serial log"
else
	bad "no generated secret in any captured output or serial log"
fi

if [ "$fail" -eq 0 ]; then echo "launcher-actions.sh: all checks passed"; else echo "launcher-actions.sh: FAILURES above" >&2; fi
exit "$fail"
