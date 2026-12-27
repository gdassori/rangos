#!/bin/sh
# T03.4 and T04.4 end-to-end, on an installed disk: elogind, doas, power, the swap in memory
# (D03.3, D03.4, D03.7, D04.6).
#   test/power.sh    needs out/<PRODUCT_ID>.efi, out/kernel and out/initrd.img (./build.sh all)
#
# test/mkinstalled.sh builds a disk through `installer run`, with no doas rule of the test
# (what is tested is the installer's); test/power.py starts it four times and says what each
# start is for. The clauses of the two Done-checks start "Done-check". Before that, in a
# container: `priv-run`.
#
# Secrets (F30) are only ever in mode-600 files under out/test, removed at the end.
set -u
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }

if [ "${1:-}" = in-container ]; then
	# A logger that writes down what it is given; the log of a real one is read by power.py.
	# shellcheck disable=SC2016
	printf '#!/bin/sh\nfor a; do printf "[%%s]" "$a"; done >> /tmp/log; echo >> /tmp/log\n' > /usr/bin/logger.new
	rm /usr/bin/logger && mv /usr/bin/logger.new /usr/bin/logger && chmod 755 /usr/bin/logger
	run() { : > /tmp/log; out=$(/src/cli/data/priv/priv-run "$@" 2>&1); rc=$?; log=$(cat /tmp/log); }
	is() { if [ "$rc|$out|$log" = "$2" ]; then ok "priv-run: $1"; else bad "priv-run: $1: $rc|$out|$log"; fi; }
	tag='[-t][priv-run][-p][authpriv.notice][--]'
	# shellcheck disable=SC2016
	run -- sh -c 'echo "$#:$1"; exit 7' x "a  b
c'd"
	is "the words reach the program as they are, its status comes back, the log has them on one line each" \
		"7|1:a  b
c'd|${tag}[run: 'sh' '-c' 'echo \"\$#:\$1\"; exit 7' 'x' 'a  b?c'\\''d']
${tag}[exit 7: 'sh' '-c' 'echo \"\$#:\$1\"; exit 7' 'x' 'a  b?c'\\''d']"
	run; is "no program: usage" "2|usage: priv-run [--] <program> [<argument>...]|"
	out=$(su -s /bin/sh nobody -c '/src/cli/data/priv/priv-run true' 2>&1); rc=$? log=
	is "not root: refused" "3|priv-run: must be run as root|"
	exit $fail
fi
[ $# -eq 0 ] || { echo "usage: $0" >&2; exit 2; }
. "$TESTDIR/common.sh"
docker run --rm --network none -v "$ROOT":/src:ro "alpine:${ALPINE_BRANCH#v}" sh /src/test/power.sh in-container || fail=1

mkdir -p "$ROOT/out/test"
img="$ROOT/out/test/power-disk.img"
passf="$ROOT/out/test/power.pass"
userpassf="$ROOT/out/test/power.userpass"
log="$ROOT/out/test/power.log"
cleanup() { rm -f "$img" "$passf" "$userpassf" "$log"; }
cleanup
trap cleanup EXIT INT TERM

if USERPASS_OUT="$userpassf" "$TESTDIR/mkinstalled.sh" "$img" "$passf" > "$log" 2>&1; then
	ok "a disk is installed through the installer: $(sed -n 's/^mkinstalled: \(installed root size.*\)/\1/p' "$log" | tr -d '\r')"
else
	tail -n 40 "$log"
	bad "a disk is installed through the installer"
	exit 1
fi

# In a subshell: qemu_py sets an EXIT trap of its own.
(
	export PASSPHRASE_FILE="$passf" LOGIN_USER="$DEFAULT_USER" LOGIN_PASS_FILE="$userpassf"
	unset NET EXTRA_DISK GUEST_FILES DIRECT
	qemu_py "$img" drive /work/test/power.py
) > "$log" 2>&1
rc=$?
cat "$log"
if [ "$rc" -eq 0 ] && grep -qx 'power.py: the end' "$log"; then
	ok "test/power.py ran to its end with every check passing"
else
	bad "test/power.py ran to its end with every check passing (exit status $rc)"
fi
if [ "$fail" -eq 0 ]; then echo "power.sh: all checks passed"; else echo "power.sh: FAILURES above" >&2; fi
exit $fail
