#!/bin/sh
# T08.1 end-to-end: the login on the first console of the installed system (D08.1).
#   test/greetd.sh    needs out/<PRODUCT_ID>.efi, out/kernel and out/initrd.img (./build.sh all)
#
# test/mkinstalled.sh builds a disk through `installer run` (DOAS=1: plus a test-only doas
# rule, so that the test can look at what only root can read); test/login.py boots it, a copy
# of it on an unencrypted root, and the live image without os.test=1. The clauses of the
# Done-check start "Done-check". The login screen is kept as out/test/login.png and as text,
# and the text joins the captures of test/showcase.sh for the report of the run.
#
# Secrets (F30) are only ever in mode-600 files under out/test, removed at the end.
set -u
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
. "$TESTDIR/common.sh"
[ $# -eq 0 ] || { echo "usage: $0" >&2; exit 2; }
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }

mkdir -p "$ROOT/out/test"
img="$ROOT/out/test/greetd-disk.img"
plain="$ROOT/out/test/greetd-plain.img"
passf="$ROOT/out/test/greetd.pass"
userpassf="$ROOT/out/test/greetd.userpass"
cleanup() { rm -f "$img" "$plain" "$passf" "$userpassf"; }
cleanup
trap cleanup EXIT INT TERM
rm -f "$ROOT/out/test/login.txt" "$ROOT/out/test/login.png"

if DOAS=1 USERPASS_OUT="$userpassf" "$TESTDIR/mkinstalled.sh" "$img" "$passf" > "$ROOT/out/test/greetd-install.log" 2>&1; then
	ok "a disk is installed through the installer: $(sed -n 's/^mkinstalled: \(installed root size.*\)/\1/p' "$ROOT/out/test/greetd-install.log" | tr -d '\r')"
else
	tail -n 40 "$ROOT/out/test/greetd-install.log"
	bad "a disk is installed through the installer"
	exit 1
fi
rm -f "$ROOT/out/test/greetd-install.log"
truncate -s "$(stat -c %s "$img")" "$plain"

# In a subshell: qemu_py sets an EXIT trap of its own.
(
	export EXTRA_DISK="$plain" PASSPHRASE_FILE="$passf" LOGIN_USER="$DEFAULT_USER" LOGIN_PASS_FILE="$userpassf"
	unset NET GUEST_FILES DIRECT
	qemu_py "$img" drive /work/test/login.py
) > "$ROOT/out/test/greetd.log" 2>&1
rc=$?
cat "$ROOT/out/test/greetd.log"
if [ "$rc" -eq 0 ] && grep -qx 'login.py: the end' "$ROOT/out/test/greetd.log"; then
	ok "test/login.py ran to its end with every check passing"
else
	bad "test/login.py ran to its end with every check passing (exit status $rc)"
fi
rm -f "$ROOT/out/test/greetd.log"

# The picture for the report: among the captures of test/showcase.sh if it ran here before, or
# alone; in CI that test may be in another part, and test/ci-parts.py joins the two.
if [ "$fail" -eq 0 ]; then
	if python3 - "$ROOT/out/ci/showcase" "$ROOT/out/test/login.txt" <<'PY'; then
import json, os, shutil, sys
out, text = sys.argv[1:]
os.makedirs(out, exist_ok=True)
index = {"format": 2, "captures": []}
if os.path.exists(out + "/index.json"):
    with open(out + "/index.json", encoding="utf-8") as f:
        index = json.load(f)
index["captures"] = [c for c in index["captures"] if c["id"] != "login"] + [{
    "id": "login", "title": "The login screen of an installed system", "command": "logout",
    "note": "The first console after a logout, read from the screen of the virtual machine. After a start of the machine "
            "at which the passphrase of the disk was typed, the user is logged in without it.",
    "kind": "text", "file": "login.txt", "exit_status": 0}]
shutil.copyfile(text, out + "/login.txt")
with open(out + "/index.json", "w", encoding="utf-8") as f:
    json.dump(index, f, indent=2)
    f.write("\n")
PY
		ok "the login screen is among the showcase captures"
	else
		bad "the login screen is among the showcase captures"
	fi
fi
if [ "$fail" -eq 0 ]; then echo "greetd.sh: all checks passed"; else echo "greetd.sh: FAILURES above" >&2; fi
exit $fail
