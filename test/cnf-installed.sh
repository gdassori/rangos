#!/bin/sh
# T05.6 on an installed disk: what the installer's step install_commands leaves there, and
# the lookup for a command that is not found (`ao which`, `rang cnf`; D05.6) on the
# installed system. The lookup itself, typed into a shell, is tested in the live image
# (test/cnf.sh).
#
#   1. test/mkinstalled.sh builds a disk through `installer run` (DOAS=1: plus a test-only
#      doas rule, so that the logged-in user can look at the repository of /etc, which is
#      root's);
#   2. one boot, with no network interface, logged in as the user:
#      - the commands database is /usr/share/<product id>/commands, root's, mode 755, and
#        holds the files of commands/generated and commands/ATTRIBUTION of this checkout
#        and nothing else, each root's, mode 644, the same bytes;
#      - /etc/profile.d/cnf.sh and /etc/bash/cnf.sh are root's, mode 644, and are files of
#        the first commit of /etc, with no change pending on them;
#      - the account's shell is bash and /bin/sh is busybox ash; `rang cnf` and `ao which` answer in one line
#        for htop, fdfind, the typo htpo and xyzzy; a login shell of either that runs
#        `htop` calls the lookup and ends with status 127;
#      - a line the user writes to learned.cmd in the home of the account is read;
#      - the install line of an entry of the sandbox and of a package named `which`.
#
# Secrets (F30) are only ever in mode-600 files under out/test; exit codes and values
# inside the guest are printed as distinct tags, each on its own line, and matched as whole
# lines (F29), as in test/agent.sh.
set -eu
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
. "$TESTDIR/common.sh"

fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
# line <text> <whole line>; all <text> <whole line>...: every one of the lines is there.
line() { printf '%s\n' "$1" | grep -qxF -- "$2"; }
all() { a_text=$1; shift; for a_line in "$@"; do line "$a_text" "$a_line" || return 1; done; }

mkdir -p "$ROOT/out/test"
img="$ROOT/out/test/cnf-disk.img"
passf="$ROOT/out/test/cnf.pass"
userpassf="$ROOT/out/test/cnf.userpass"
patterns="$ROOT/out/test/cnf.patterns"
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
build=$(DOAS=1 USERPASS_OUT="$userpassf" "$TESTDIR/mkinstalled.sh" "$img" "$passf" 2>&1)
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
	bad "a fresh disk is installed through the installer"
	echo "cnf-installed.sh: no installed disk, nothing to test" >&2
	exit 1
fi

export PASSPHRASE_FILE=$passf
export LOGIN_USER=$DEFAULT_USER
export LOGIN_PASS_FILE=$userpassf

# --- 2. one boot, with no network interface. Root reads its script from the here-document;
# doas reads the password from the tty, where qemu.py types it. The lookups have /dev/null
# as their standard input: the script runs on the terminal of the login, where the lookup
# would ask its question. The script ends with a sync: the machine is switched off, not
# shut down, when it has finished. ---
script=$(sed -e "s|@ID@|$PRODUCT_ID|g" <<'GUEST'
echo "WHOAMI: $(id -un) $(id -u)"
echo "NET-ADDR: [$(ip -4 addr show eth0 2>/dev/null | awk '/inet / {print $2}')]"
echo "SHELL: $(awk -F: -v u="$(id -un)" '$1 == u { print $7 }' /etc/passwd) -> $(readlink -f /bin/sh)"
db=/usr/share/@ID@/commands
echo "DB-DIRS: $(stat -c '%a %U:%G' /usr/share/@ID@ 2>/dev/null), $(stat -c '%a %U:%G' "$db" 2>/dev/null)"
for f in "$db"/*; do
	echo "DB-FILE: $(sha256sum < "$f" | cut -d' ' -f1) $(stat -c '%a %U:%G' "$f") ${f##*/}"
done
echo "DB-COUNT: $(ls -A "$db" | grep -c .)"
echo "HOOK: $(stat -c '%a %U:%G' /etc/profile.d/cnf.sh 2>/dev/null), $(stat -c '%a %U:%G' /etc/bash/cnf.sh 2>/dev/null), $(stat -c '%a %U:%G' /etc/bash 2>/dev/null)"
echo "HOOK-SUMS: $(sha256sum < /etc/profile.d/cnf.sh | cut -d' ' -f1) $(sha256sum < /etc/bash/cnf.sh | cut -d' ' -f1)"
doas sh -s <<'ROOTSH'
export HOME=/root GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
first=$(git -C /etc rev-list --max-parents=0 HEAD)
echo "HOOK-IN-FIRST-COMMIT: $(git -C /etc show --name-only --format= "$first" -- profile.d/cnf.sh bash/cnf.sh | grep -c .)"
echo "HOOK-PENDING: $(git -C /etc status --porcelain --untracked-files=all -- profile.d/cnf.sh bash/cnf.sh | wc -l)"
ROOTSH
echo "ROOT-RC=$?"
for name in htop fdfind htpo xyzzy; do
	got=$(rang cnf "$name" < /dev/null 2>&1); echo "CNF-$name: rc=$? [$got]"
done
got=$(ao which htop < /dev/null 2>&1); echo "WHICH-htop: rc=$? [$got]"
got=$(sh -lc 'htop' < /dev/null 2>&1); echo "LOGIN-SHELL-htop: rc=$? [$got]"
got=$(bash -lc 'htop' < /dev/null 2>&1); echo "LOGIN-BASH-htop: rc=$? [$got]"
got=$(sh -c 'htop' < /dev/null 2>&1); echo "PLAIN-SHELL-htop: rc=$? [$got]"
# The person's layer, in the home of the account: a line of learned.cmd is read.
mine=$HOME/.local/share/@ID@/commands
got=$(rang cnf quuxly < /dev/null 2>&1); echo "MINE-BEFORE: rc=$? [$got]"
mkdir -p "$mine" && echo 'quuxly note "a line of the person"' > "$mine/learned.cmd"; echo "MINE-WRITTEN=$?"
echo "MINE-FILE: $(stat -c '%U' "$mine/learned.cmd" 2>/dev/null) $HOME"
got=$(rang cnf quuxly < /dev/null 2>&1); echo "MINE-AFTER: rc=$? [$got]"
rm -f "$mine/learned.cmd"; echo "MINE-REMOVED=$?"
# The install line: an entry of the sandbox has that route; a package named as a verb of ao.
printf '%s\n' 'boxdemo apk chromium @box "A browser"' 'whichdemo apk which "Locate a program"' > "$mine/demo.cmd"; echo "DEMO-WRITTEN=$?"
got=$(rang cnf boxdemo < /dev/null 2>&1); echo "BOX-LINE: rc=$? [$got]"
got=$(rang cnf --json boxdemo < /dev/null 2>&1); echo "BOX-JSON: rc=$? [$got]"
got=$(rang cnf whichdemo < /dev/null 2>&1); echo "WHICH-LINE: rc=$? [$got]"
got=$(rang cnf --json whichdemo < /dev/null 2>&1); echo "WHICH-JSON: rc=$? [$got]"
rm -f "$mine/demo.cmd"; echo "DEMO-REMOVED=$?"
sync; echo "SYNCED=$?"
GUEST
)
unset NET
export CMD_TIMEOUT=300
set +e
out=$(qemu_py "$img" diskboot "$script")
rc=$?
set -e
scan "$out"
echo "$out"

if [ "$rc" -eq 0 ] && all "$out" "WHOAMI: $DEFAULT_USER 1000" "NET-ADDR: []" "ROOT-RC=0" "SYNCED=0"; then
	ok "the installed disk boots with no network interface and $DEFAULT_USER logs in"
else
	bad "the installed disk boots with no network interface and $DEFAULT_USER logs in"
fi

# What the checkout has: the files the build puts into the image.
want=""
n=0
for f in "$ROOT"/commands/generated/*.cmd "$ROOT/commands/ATTRIBUTION"; do
	want="$want
DB-FILE: $(sha256sum < "$f" | cut -d' ' -f1) 644 root:root ${f##*/}"
	n=$((n + 1))
done
missing=0
oldifs=$IFS
IFS='
'
for l in $want; do
	line "$out" "$l" || missing=$((missing + 1))
done
IFS=$oldifs
if [ "$n" -ge 2 ] && [ "$missing" -eq 0 ] && all "$out" "DB-DIRS: 755 root:root, 755 root:root" "DB-COUNT: $n"; then
	ok "the installed system has the commands database: /usr/share/$PRODUCT_ID/commands, root's, mode 755, with the $n files of this checkout (commands/generated and ATTRIBUTION) and nothing else, each root's, mode 644, the same bytes"
else
	bad "the installed system has the commands database: /usr/share/$PRODUCT_ID/commands with the $n files of this checkout and nothing else, each root's, mode 644, the same bytes ($missing not there)"
fi
sums="$(sha256sum < "$ROOT/cli/data/shell/cnf.sh" | cut -d' ' -f1) $(sha256sum < "$ROOT/cli/data/shell/cnf-bash.sh" | cut -d' ' -f1)"
if all "$out" "HOOK: 644 root:root, 644 root:root, 755 root:root" "HOOK-SUMS: $sums" "HOOK-IN-FIRST-COMMIT: 2" "HOOK-PENDING: 0"; then
	ok "/etc/profile.d/cnf.sh and /etc/bash/cnf.sh are there, root's, mode 644, the bytes of cli/data/shell; both are files of the first commit of /etc and nothing is pending on them"
else
	bad "/etc/profile.d/cnf.sh and /etc/bash/cnf.sh are there, root's, mode 644, the bytes of cli/data/shell; both are files of the first commit of /etc and nothing is pending on them"
fi
if all "$out" "SHELL: /bin/bash -> /bin/busybox" \
	"CNF-htop: rc=0 [htop: command not found (try: ao htop)]" \
	"WHICH-htop: rc=0 [htop: command not found (try: ao htop)]" \
	"CNF-fdfind: rc=0 [fdfind: command not found (it is called fd here; try: ao fd)]" \
	"CNF-htpo: rc=0 [htpo: command not found (did you mean htop? try: ao htop)]" \
	"CNF-xyzzy: rc=1 [xyzzy: command not found]"; then
	ok "on the installed system, whose account shell is bash and whose /bin/sh is busybox ash, rang cnf and ao which answer in one line: htop (try: ao htop), fdfind (it is called fd here), htpo (did you mean htop?), xyzzy (nothing, exit 1)"
else
	bad "on the installed system rang cnf and ao which answer in one line for htop, fdfind, htpo and xyzzy"
fi
plain=$(printf '%s\n' "$out" | sed -n 's/^PLAIN-SHELL-htop: rc=127 \[\(sh: .*htop: not found\)\]$/\1/p')
if all "$out" "LOGIN-SHELL-htop: rc=127 [htop: command not found (try: ao htop)]" "LOGIN-BASH-htop: rc=127 [htop: command not found (try: ao htop)]" && [ -n "$plain" ]; then
	ok "a login shell of the installed system calls the lookup for a command it does not find (sh -lc htop and bash -lc htop: the lookup's line, status 127); a shell that reads no profile says its own '$plain'"
else
	bad "a login shell of the installed system calls the lookup for a command it does not find; a shell that reads no profile says its own line"
fi
if all "$out" "MINE-BEFORE: rc=1 [quuxly: command not found]" "MINE-WRITTEN=0" "MINE-FILE: $DEFAULT_USER /home/$DEFAULT_USER" \
	"MINE-AFTER: rc=0 [quuxly: command not found (a line of the person)]" "MINE-REMOVED=0"; then
	ok "the person's layer is read from the home of the account: a line written to ~/.local/share/$PRODUCT_ID/commands/learned.cmd by $DEFAULT_USER answers a name that had no answer before"
else
	bad "the person's layer is read from the home of the account: a line written to ~/.local/share/$PRODUCT_ID/commands/learned.cmd answers a name that had no answer before"
fi
if all "$out" "DEMO-WRITTEN=0" "DEMO-REMOVED=0" "BOX-LINE: rc=0 [boxdemo: command not found (try: ao --sandbox chromium)]" \
	"BOX-JSON: rc=0 [{\"command\":\"boxdemo\",\"status\":\"known\",\"route\":\"apk\",\"target\":\"chromium\",\"install\":\"ao --sandbox chromium\",\"install_argv\":[\"/usr/bin/ao\",\"--sandbox\",\"chromium\"],\"description\":\"A browser\"}]" \
	"WHICH-LINE: rc=0 [whichdemo: command not found (try: ao add -- which)]" \
	"WHICH-JSON: rc=0 [{\"command\":\"whichdemo\",\"status\":\"known\",\"route\":\"apk\",\"target\":\"which\",\"install\":\"ao add -- which\",\"install_argv\":[\"/usr/bin/ao\",\"add\",\"--\",\"which\"],\"try_argv\":[\"/usr/bin/ao\",\"try\",\"--\",\"which\"],\"description\":\"Locate a program\"}]"; then
	ok "the install line does what it says, in words and as JSON: an entry of the sandbox (@box) gets 'ao --sandbox chromium'; a package named which gets 'ao add -- which'"
else
	bad "the install line does what it says, in words and as JSON: an entry of the sandbox (@box) gets 'ao --sandbox chromium'; a package named which gets 'ao add -- which'"
fi
if [ "$leaked" -eq 0 ]; then
	ok "no generated secret in any captured output or serial log"
else
	bad "no generated secret in any captured output or serial log"
fi

if [ "$fail" -eq 0 ]; then echo "cnf-installed.sh: all checks passed"; else echo "cnf-installed.sh: FAILURES above" >&2; fi
exit "$fail"
