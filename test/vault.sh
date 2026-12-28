#!/bin/sh
# T09.15 end-to-end, on an installed disk: `rang vault` (D09.16).
#   test/vault.sh   needs out/<PRODUCT_ID>.efi, out/kernel and out/initrd.img (./build.sh all),
#                   and the network (a container installs passage)
#
# test/mkinstalled.sh builds a disk through `installer run`; test/vault.py starts it once, with a
# second medium (the stick), and says what each part is for. What it leaves on the stick, the copy
# of the key and the vault, is then read by the plain `passage` in a container. The clauses of the
# Done-check start "Done-check".
#
# Secrets (F30) are only ever in mode-600 files under out/test, removed at the end. Those of the
# vault are made in the machine and do not leave it: what comes out is their SHA-256.
set -u
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
[ $# -eq 0 ] || { echo "usage: $0" >&2; exit 2; }
. "$TESTDIR/common.sh"

mkdir -p "$ROOT/out/test"
img="$ROOT/out/test/vault-disk.img"
passf="$ROOT/out/test/vault.pass"
userpassf="$ROOT/out/test/vault.userpass"
stick="$ROOT/out/test/vault-stick.img"    # vault.py attaches it from this place,
copypassf="$ROOT/out/test/vault.copypass" # and writes the passphrase of the copy to this one,
sums="$ROOT/out/test/vault.sums"          # and `<sha256> <entry>` for each entry to this one
log="$ROOT/out/test/vault.log"
cleanup() { rm -f "$img" "$passf" "$userpassf" "$stick" "$copypassf" "$sums" "$log" "$log.err"; }
cleanup
trap cleanup EXIT INT TERM

if USERPASS_OUT="$userpassf" SIZE_MIB=1536 "$TESTDIR/mkinstalled.sh" "$img" "$passf" > "$log" 2>&1; then
	ok "a disk is installed through the installer"
else
	tail -n 40 "$log"
	bad "a disk is installed through the installer"
	exit 1
fi
(umask 077 && truncate -s 64M "$stick" && : > "$copypassf")

# In a subshell: qemu_py sets an EXIT trap of its own.
(
	export PASSPHRASE_FILE="$passf" LOGIN_USER="$DEFAULT_USER" LOGIN_PASS_FILE="$userpassf"
	unset NET EXTRA_DISK GUEST_FILES DIRECT
	qemu_py "$img" drive /work/test/vault.py
) > "$log" 2>&1
rc=$?
cat "$log"
if [ "$rc" -eq 0 ] && grep -qx 'vault.py: the end' "$log"; then
	ok "test/vault.py ran to its end with every check passing"
else
	bad "test/vault.py ran to its end with every check passing (exit status $rc)"
fi

# The plain passage, with what is on the stick and the passphrase, typed as a person would. What is
# compared is stdout alone: docker says on stderr that it fetches the image, where it is not there yet.
docker run --rm -v "$stick:/stick.img:ro" -v "$copypassf:/copypass:ro" "alpine:${ALPINE_BRANCH#v}" sh -c '
apk add -q passage expect mtools || exit 9
mcopy -i /stick.img ::copy ::vault.tar /tmp/ && mkdir /tmp/store && tar -xf /tmp/vault.tar -C /tmp/store || exit 8
cat > /tmp/show.exp <<"X"
log_user 0
set timeout 60
set f [open /copypass]; gets $f pass; close $f
set out [open /tmp/entry w]; fconfigure $out -translation binary
spawn sh -c {stty -echo -onlcr; exec passage show "$0"} [lindex $argv 0]
expect "nter passphrase*: "
send "$pass\r"
expect eof
puts -nonewline $out $expect_out(buffer); close $out
X
export PASSAGE_IDENTITIES_FILE=/tmp/copy PASSAGE_DIR=/tmp/store
cd /tmp/store && find . -name "*.age" | sed "s|^\./||; s|\.age$||" | sort | while read -r name; do
	expect /tmp/show.exp "$name"
	# Past what age wrote over its own prompt; then all but the last line, and the line end before it.
	sed "1,/\[K/s/^.*\[K//" /tmp/entry | sed "1{/^\r*$/d}" > /tmp/text
	last=$(tail -n 1 /tmp/text)
	echo "$(head -c $(($(wc -c < /tmp/text) - ${#last} - 2)) /tmp/text | sha256sum | cut -d" " -f1) $name $last"
done' > "$log" 2> "$log.err"
rc=$?
want=$(awk '{ print $1, $2, "vault-entry:", $3 }' "$sums" 2>/dev/null)
if [ "$rc" -eq 0 ] && [ -n "$want" ] && [ "$(cat "$log")" = "$want" ]; then
	ok "Done-check: the plain passage in a container, with the exported copy and its passphrase, reads every entry ($(wc -l < "$sums"))"
else
	bad "Done-check: the plain passage in a container, with the exported copy and its passphrase, reads every entry (exit status $rc)"
	printf 'wanted:\n%s\ngot:\n' "$want"; cat "$log"; echo "its stderr:"; cat "$log.err"
fi
if [ "$fail" -eq 0 ]; then echo "vault.sh: all checks passed"; else echo "vault.sh: FAILURES above" >&2; fi
exit $fail
