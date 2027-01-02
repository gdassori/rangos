#!/bin/sh
# T05.11 end-to-end: /etc/apk/world.lock and `rang apply` on an installed disk (ruling 1.32,
# X22 of plan/design/00-cross-area.md).
#
#   1. test/mkinstalled.sh builds a disk through `installer run` (DOAS=1: plus a test-only
#      doas rule, so that the logged-in user can look at what only root can read and edit the
#      world file "by hand"; the installer's own rule permits one command, ao's root half);
#   2. one boot, with a network interface. The user types `ao htop` and every `rang apply`
#      of the Done-check (both reach the root half through doas; qemu.py types the password);
#      between them root looks at the /etc repository, the lock file and apk's database, and
#      makes the hand edits. A stand-in for apk, first on the root half's PATH, writes down
#      every apk the root half starts: "no apk operation" is read from that list.
#
# The Done-check of T05.11 is checked clause by clause; those lines start "Done-check".
#
# Secrets (F30) are only ever in mode-600 files under out/test; exit codes and values
# inside the guest are printed as distinct tags, each on its own line, and matched as whole
# lines (F29), as in test/ao.sh.
set -eu
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
. "$TESTDIR/common.sh"

fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
# check <description> <command...>: ok if the command succeeds, FAIL otherwise.
check() { desc=$1; shift; if "$@"; then ok "$desc"; else bad "$desc"; fi; }
# has <text> <substring>; line <text> <whole line>; rline <text> <ERE for a whole line>
has() { case "$1" in *"$2"*) return 0 ;; *) return 1 ;; esac; }
line() { printf '%s\n' "$1" | grep -qxF -- "$2"; }
rline() { printf '%s\n' "$1" | grep -qxE -- "$2"; }
# all <text> <whole line>...: every one of the lines is there.
all() { a_text=$1; shift; for a_line in "$@"; do line "$a_text" "$a_line" || return 1; done; }

mkdir -p "$ROOT/out/test"
img="$ROOT/out/test/apply-disk.img"
passf="$ROOT/out/test/apply.pass"
userpassf="$ROOT/out/test/apply.userpass"
patterns="$ROOT/out/test/apply.patterns"
cleanup() { rm -f "$img" "$passf" "$userpassf" "$patterns"; }
trap cleanup EXIT
cleanup

# scan <captured output>: neither it nor the serial log of the run that produced it may
# contain a generated secret, plain or in base64 (the form qemu.py copies files in).
leaked=0
scan() {
	[ -s "$patterns" ] || return 0
	if printf '%s\n' "$1" | grep -qF -f "$patterns"; then leaked=1; fi
	if [ -f "$ROOT/out/test/serial.log" ] && grep -qaF -f "$patterns" "$ROOT/out/test/serial.log"; then
		leaked=1
	fi
}

# --- 1. a fresh install, through the installer (the default size: what this test installs
# later is a few small packages). ---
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
	echo "apply.sh: no installed disk, nothing to test" >&2
	exit 1
fi

export PASSPHRASE_FILE=$passf
export LOGIN_USER=$DEFAULT_USER
export LOGIN_PASS_FILE=$userpassf

# --- 2. the one boot. The guest script: what the user types, and between those commands
# blocks run by root (`doas sh -s`, the test-only rule; the password is typed by qemu.py).
# The first block writes the helpers the later ones read (lib.sh, in a root-only directory
# on /run):
#   st <TAG>            the last commit and git status, one "<TAG>-..." line each;
#   lockcmp <TAG>       the lock file against `apk info -v`, against apk's database (the
#                       checksums), against the world file and against the last commit;
#   snap <name>         writes down what an operation that changes nothing must leave alone
#                       (the last commit, git status, and the content, size and time of apk's
#                       database, the world file and the lock file), and empties the list of
#                       apk calls;
#   unchanged <TAG> <name>   compares with that, and prints the apk calls made since.
script=$(cat <<'GUEST'
echo "WHOAMI: $(id -un) $(id -u)"
i=0
until ip -4 addr show eth0 2>/dev/null | grep -q 'inet ' || [ "$i" -ge 30 ]; do i=$((i + 1)); sleep 1; done
echo "NET-ADDR: [$(ip -4 addr show eth0 2>/dev/null | awk '/inet / {print $2}')]"
echo "RANG: [$(command -v rang)]"

# A. What the installer left; then the test's own files become a commit of their own, and
# `rang apply` on the fresh system (run by root here).
doas sh -s <<'ROOTSH'
mkdir -p /run/apply-test && chmod 700 /run/apply-test
cat > /run/apply-test/lib.sh <<'LIB'
export HOME=/root GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
T=/run/apply-test
g() { /usr/bin/git -C /etc "$@"; }
st() {
	echo "$1-COMMITS: $(g rev-list --count HEAD)"
	echo "$1-SUBJECT: $(g log -1 --format=%s)"
	echo "INFO $1: the last commit holds $(g show --format= --name-only HEAD | wc -l) files: $(g show --format= --name-only HEAD | LC_ALL=C sort | tr '\n' ' ' | cut -c1-160)"
	echo "$1-HAS-WORLD: $(g show --format= --name-only HEAD | grep -cx 'apk/world')"
	echo "$1-HAS-LOCK: $(g show --format= --name-only HEAD | grep -cx 'apk/world.lock')"
	g status --porcelain --untracked-files=all | sed "s/^/$1-STATUS: /"
	echo "$1-STATUS-LINES: $(g status --porcelain --untracked-files=all | wc -l)"
}
lockcmp() {
	grep -v '^#' /etc/apk/world.lock > $T/lock.lines
	sed 's/ .*//; s/=/-/' $T/lock.lines | LC_ALL=C sort > $T/lock.set
	/sbin/apk info -v 2>/dev/null | LC_ALL=C sort > $T/apk.set
	if [ -s $T/apk.set ] && cmp -s $T/lock.set $T/apk.set; then echo "$1-LOCK-VS-APK: same"; else echo "$1-LOCK-VS-APK: differ"; fi
	echo "INFO $1: the lock file lists $(wc -l < $T/lock.lines) packages, apk info -v $(wc -l < $T/apk.set)"
	awk '/^C:/ {c = substr($0, 3)} /^P:/ {p = substr($0, 3)} /^V:/ {print p "=" substr($0, 3) " " c}' /lib/apk/db/installed | LC_ALL=C sort > $T/db.lines
	if [ -s $T/db.lines ] && cmp -s $T/lock.lines $T/db.lines; then echo "$1-LOCK-CHECKSUMS: same"; else echo "$1-LOCK-CHECKSUMS: differ"; fi
	echo "$1-LOCK-FORM: bad=$(grep -vcE '^[A-Za-z0-9._+-]+=[A-Za-z0-9._+~-]+ Q[A-Za-z0-9+/=]+$' $T/lock.lines) sorted=$(if LC_ALL=C sort -c $T/lock.lines 2>/dev/null; then echo yes; else echo no; fi)"
	if [ "$(head -n1 /etc/apk/world.lock)" = "# world: $(LC_ALL=C sort -u /etc/apk/world | tr '\n' ' ' | sed 's/ $//')" ]; then echo "$1-LOCK-WORLD: same"; else echo "$1-LOCK-WORLD: differ"; fi
	if g show HEAD:apk/world.lock 2>/dev/null | cmp -s - /etc/apk/world.lock; then echo "$1-LOCK-COMMITTED: same"; else echo "$1-LOCK-COMMITTED: differ"; fi
}
snapshot() {
	g rev-parse HEAD
	g status --porcelain --untracked-files=all
	sha256sum /lib/apk/db/installed /etc/apk/world /etc/apk/world.lock
	stat -c '%n %s %Y' /lib/apk/db/installed /etc/apk/world /etc/apk/world.lock
}
snap() { snapshot > "$T/snap.$1" 2>&1; : > $T/apk.log; }
unchanged() {
	if snapshot 2>&1 | cmp -s - "$T/snap.$2"; then echo "$1-UNCHANGED: yes"; else echo "$1-UNCHANGED: no"; fi
	echo "$1-APK-CALLS: $(wc -l < $T/apk.log)"
	sed "s/^/$1-APK-CALL: /" $T/apk.log
}
LIB
. /run/apply-test/lib.sh

# The stand-in for apk: /usr/sbin comes before /sbin on the PATH doas gives the root half.
if [ -e /usr/sbin/apk ] || [ /usr/sbin -ef /sbin ] || [ ! -x /sbin/apk ]; then
	echo APKLOG-SETUP=impossible
	exit 1
fi
cat > /usr/sbin/apk <<'WRAP'
#!/bin/sh
# Test scaffolding (test/apply.sh): writes down every apk that root starts. And when the
# test left something to be done while apk runs (the file "meanwhile"), does it, once,
# before the real apk starts; never for a simulation, which belongs to no transaction.
{ echo "$*" >> /run/apply-test/apk.log; } 2>/dev/null
case " $* " in
*" --simulate "*) ;;
*)
	if [ -f /run/apply-test/meanwhile ]; then
		mv /run/apply-test/meanwhile /run/apply-test/meanwhile.done && sh /run/apply-test/meanwhile.done
	fi ;;
esac
exec /sbin/apk "$@"
WRAP
chmod 755 /usr/sbin/apk
: > $T/apk.log
echo APKLOG-SETUP=ok

first=$(g rev-list --max-parents=0 HEAD)
echo "BASE-FIRST-COMMIT: [$(g ls-tree -r --name-only "$first" -- apk/world apk/world.lock | tr '\n' ' ')]"
if g show "$first:apk/world.lock" | cmp -s - /etc/apk/world.lock; then echo "BASE-FIRST-LOCK: as on disk"; else echo "BASE-FIRST-LOCK: differs"; fi
echo "BASE-LOCK-FILE: $(stat -c '%a %U:%G' /etc/apk/world.lock)"
echo "BASE-RANG-BINARY: $(stat -c '%a %U:%G' /usr/bin/rang)"
st BASE
lockcmp BASE
head -n 4 /etc/apk/world.lock | cut -c1-150 | sed 's/^/INFO lock file: /'

# No doas rule of its own: the installer's rule for ao's root half is what `rang apply` uses.
echo "DOAS-D: [$(ls /etc/doas.d | tr '\n' ' ')]"
echo "DOAS-PERMITS: $(cat /etc/doas.conf /etc/doas.d/ao.conf | grep -c '^[[:space:]]*permit')"
sed -n 's/^[[:space:]]*permit/AO-RULE: permit/p' /etc/doas.d/ao.conf
mv /etc/doas.d/20-wheel.conf /tmp/20-wheel.conf
echo "ONLY-AO-APPLY: [$(su -s /bin/sh @USER@ -c 'doas -n /usr/libexec/os/ao-priv apply' 2>&1 | tr '\n' ' ')]"
echo "ONLY-AO-RANG: [$(su -s /bin/sh @USER@ -c 'doas -n /usr/bin/rang apply' 2>&1 | tr '\n' ' ')]"
mv /tmp/20-wheel.conf /etc/doas.d/20-wheel.conf

g add -A && g commit -q -m 'test: scaffolding'; echo "SCAFFOLD-RC=$?"
st CLEAN
snap fresh
rang apply; echo "FRESH-RC=$?"
unchanged FRESH fresh
ROOTSH
echo "A-RC=$?"

# Done-check: `ao htop`, typed at the terminal: ao asks, doas asks for the password.
ao htop; echo "ADD-RC=$?"

# B. The commit of `ao htop`; a try (run by root); then the world file is edited by hand:
# htop out, tree in, not committed.
doas sh -s <<'ROOTSH'
. /run/apply-test/lib.sh
st ADD
lockcmp ADD
echo "ADD-WORLD-DIFF: [$(g show --format= -U0 HEAD -- apk/world | grep '^[+-][^+-]' | tr '\n' ' ')]"
echo "ADD-LOCK-GAINED-HTOP: $(g show --format= -U0 HEAD -- apk/world.lock | grep -c '^+htop=')"
echo "INFO the lock file gained $(g show --format= -U0 HEAD -- apk/world.lock | grep -c '^+[^+#]') lines in that commit: $(g show --format= -U0 HEAD -- apk/world.lock | sed -n 's/^+\([^+#=]*\)=.*/\1/p' | tr '\n' ' ')"
echo "ADD-LOCK-BEYOND-WORLD: $(if [ "$(grep -vc '^#' /etc/apk/world.lock)" -gt "$(grep -c . /etc/apk/world)" ]; then echo yes; else echo no; fi)"
echo "INFO /etc/apk/world names $(grep -c . /etc/apk/world) packages, the lock file lists $(grep -vc '^#' /etc/apk/world.lock)"
echo "ADD-LOCK-LOST: $(g show --format= -U0 HEAD -- apk/world.lock | grep -c '^-[^-#]')"

lock_sum=$(sha256sum < /etc/apk/world.lock)
lock_stat=$(stat -c '%i %s %Y' /etc/apk/world.lock)
ao try --yes jq </dev/null >$T/try.log 2>&1; echo "TRY-RC=$?"
tail -n 1 $T/try.log
echo "TRY-INSTALLED: [$(/sbin/apk info -e jq 2>/dev/null)]"
st TRY
if [ -n "$lock_sum" ] && [ "$lock_sum" = "$(sha256sum < /etc/apk/world.lock)" ]; then echo "TRY-LOCK-FILE: untouched"; else echo "TRY-LOCK-FILE: changed"; fi
if [ -n "$lock_stat" ] && [ "$lock_stat" = "$(stat -c '%i %s %Y' /etc/apk/world.lock)" ]; then echo "TRY-LOCK-STAT: same"; else echo "TRY-LOCK-STAT: changed"; fi
echo "TRY-LOCK-HAS-JQ: $(grep -c '^jq=' /etc/apk/world.lock)"
snap trying
rang apply; echo "TRYING-RC=$?"
unchanged TRYING trying
rc-service os-try-gc start >/dev/null 2>&1; echo "GC-RC=$?"
echo "GC-INSTALLED: [$(/sbin/apk info -e jq htop 2>/dev/null | sort | tr '\n' ' ')]"
st GC
lockcmp GC

sed -i '/^htop$/d' /etc/apk/world
echo tree >> /etc/apk/world
snap dirty
ROOTSH
echo "B-RC=$?"

# Done-check: uncommitted changes in /etc - refused with exit 1.
rang apply; echo "DIRTY-RC=$?"

# C. Nothing changed. Then a second uncommitted file, which --commit does not take.
doas sh -s <<'ROOTSH'
. /run/apply-test/lib.sh
unchanged DIRTY dirty
st DIRTY
echo '# a line the test added' >> /etc/motd
snap other
ROOTSH
echo "C-RC=$?"
rang apply --commit; echo "OTHER-RC=$?"

# D. Nothing changed. The other file is put back: the world file alone is uncommitted.
doas sh -s <<'ROOTSH'
. /run/apply-test/lib.sh
unchanged OTHER other
st OTHER
g checkout -q -- motd
snap precommit
st PRECOMMIT
ROOTSH
echo "D-RC=$?"

# Done-check: ... unless --commit; the hand edit is applied and committed with the lock file.
rang apply --commit; echo "COMMIT-RC=$?"

# E.
doas sh -s <<'ROOTSH'
. /run/apply-test/lib.sh
st COMMIT
lockcmp COMMIT
echo "COMMIT-APK-CALLS: $(wc -l < $T/apk.log)"
sed 's/^/COMMIT-APK-CALL: /' $T/apk.log
echo "COMMIT-INSTALLED: [$(/sbin/apk info -e htop tree 2>/dev/null | sort | tr '\n' ' ')]"
echo "COMMIT-WORLD-DIFF: [$(g show --format= -U0 HEAD -- apk/world | grep '^[+-][^+-]' | tr '\n' ' ')]"
echo "COMMIT-LOCK-TREE: $(g show --format= -U0 HEAD -- apk/world.lock | grep -c '^+tree=') COMMIT-LOCK-HTOP: $(g show --format= -U0 HEAD -- apk/world.lock | grep -c '^-htop=')"
snap again
ROOTSH
echo "E-RC=$?"

# Done-check: a second `rang apply` changes nothing.
rang apply; echo "AGAIN-RC=$?"
rang apply --json 2>/dev/null | sed 's/^/AGAIN-JSON: /'

# F. Nothing changed. Then an apply that must fail: the world file names a package that
# does not exist.
doas sh -s <<'ROOTSH'
. /run/apply-test/lib.sh
unchanged AGAIN again
st AGAIN
echo no-such-package-for-the-apply-test >> /etc/apk/world
snap nopkg
ROOTSH
echo "F-RC=$?"
rang apply --commit; echo "NOPKG-RC=$?"

# G. Nothing changed, the edited world file included. Then the edit is taken back, and
# another one is made and committed by hand: figlet in.
doas sh -s <<'ROOTSH'
. /run/apply-test/lib.sh
unchanged NOPKG nopkg
st NOPKG
g checkout -q -- apk/world
st RESTORED
echo figlet >> /etc/apk/world
g commit -q -m 'test: figlet into the world file, by hand' -- apk/world; echo "HAND-COMMIT-RC=$?"
st HANDEDIT
snap hand
ROOTSH
echo "G-RC=$?"

# Done-check: the world file was edited by hand (and committed by hand): `rang apply`
# installs to match and rewrites the lock file.
rang apply; echo "HAND-RC=$?"

# H. Then, all run by root: a lock file that cannot be read as one; the root half's own
# check of its arguments; and an older generation checked out and applied.
doas sh -s <<'ROOTSH'
. /run/apply-test/lib.sh
st HAND
lockcmp HAND
echo "HAND-INSTALLED: [$(/sbin/apk info -e figlet tree 2>/dev/null | sort | tr '\n' ' ')]"
echo "HAND-LOCK-FIGLET: $(g show --format= -U0 HEAD -- apk/world.lock | grep -c '^+figlet=')"

cp /etc/apk/world.lock $T/lock.good
for kind in malformed empty; do
	case $kind in
	malformed) sed -i '3s/=/ /' /etc/apk/world.lock ;;
	empty) : > /etc/apk/world.lock ;;
	esac
	snap "$kind"
	rang apply >$T/out 2>&1; echo "LOCK-$kind-APPLY-RC=$?"
	echo "LOCK-$kind-APPLY-LINES: $(wc -l < $T/out)"
	sed "s/^/LOCK-$kind-APPLY-LOG: /" $T/out
	rang apply --commit >$T/out 2>&1; echo "LOCK-$kind-COMMIT-RC=$?"
	ao --yes pv </dev/null >$T/out 2>&1; echo "LOCK-$kind-AO-RC=$?"
	grep -v '^ao: route\|^ao: plan' $T/out | sed "s/^/LOCK-$kind-AO-LOG: /"
	echo "LOCK-$kind-PV: [$(/sbin/apk info -e pv 2>/dev/null)]"
	unchanged "LOCK-$kind" "$kind" | grep -v 'APK-CALL'
	cp $T/lock.good /etc/apk/world.lock
done
st LOCKBACK

/usr/libexec/os/ao-priv apply --bogus >$T/out 2>&1; echo "ARG-FLAG-RC=$?"
/usr/libexec/os/ao-priv apply htop >$T/out 2>&1; echo "ARG-NAME-RC=$?"
/usr/libexec/os/ao-priv apply --commit -- 'tree;id' >$T/out 2>&1; echo "ARG-WORDS-RC=$?"
/usr/libexec/os/ao-priv apply --commit '--root=/tmp' >$T/out 2>&1; echo "ARG-OPTION-RC=$?"
st ARGS

# Back to the generation of `add: htop`: its world file and its lock file, checked out and
# committed by hand, then applied.
c=$(g log --format=%H --fixed-strings --grep='add: htop' | tail -n1)
g checkout -q "$c" -- apk/world apk/world.lock && g commit -q -m 'test: back to the generation of add: htop'; echo "BACK-COMMIT-RC=$?"
rang apply; echo "BACK-RC=$?"
st BACK
lockcmp BACK
echo "BACK-INSTALLED: [$(/sbin/apk info -e figlet htop tree 2>/dev/null | sort | tr '\n' ' ')]"
if g show "$c:apk/world" | cmp -s - /etc/apk/world; then echo "BACK-WORLD: as in that generation"; else echo "BACK-WORLD: differs"; fi
if g show "$c:apk/world.lock" | cmp -s - /etc/apk/world.lock; then echo "BACK-LOCK: as in that generation"; else echo "BACK-LOCK: differs"; fi
snap last
rang apply; echo "LAST-RC=$?"
unchanged LAST last

# Somebody else at work in /etc while apk runs for an apply (the stand-in for apk does it,
# after the request has looked at /etc and before it commits): a line added to motd, a new
# file staged, and an edit of shells staged. None is the apply's - pv has no script, so
# nothing accounts for a change of shells: not in its commit, and still there, as made.
cat > $T/meanwhile <<'MEANWHILE'
echo "a line added while apk ran" >> /etc/motd
echo "staged while apk ran" > /etc/apply-test-staged
echo "# apply-test: an independent edit" >> /etc/shells
/usr/bin/git -C /etc add apply-test-staged shells
cp /etc/shells /run/apply-test/shells.staged
MEANWHILE
echo pv >> /etc/apk/world
rang apply --commit >$T/out 2>&1; echo "MEAN-RC=$?"
sed 's/^/MEAN-LOG: /' $T/out | cut -c1-500
st MEAN
lockcmp MEAN
echo "MEAN-DONE: $(ls $T/meanwhile.done 2>/dev/null | wc -l)"
echo "MEAN-COMMIT-FILES: [$(g show --format= --name-only HEAD | LC_ALL=C sort | tr '\n' ' ')]"
echo "MEAN-STAGED: [$(g diff --cached --name-only | tr '\n' ' ')]"
echo "MEAN-MOTD: [$(tail -n1 /etc/motd)] in the commit: $(g show HEAD:motd | grep -c 'a line added while apk ran')"
echo "MEAN-INSTALLED: [$(/sbin/apk info -e pv 2>/dev/null)]"
if g show :shells | cmp -s - $T/shells.staged; then echo "MEAN-SHELLS-STAGED: as it was staged"; else echo "MEAN-SHELLS-STAGED: differs"; fi
g reset -q && g checkout -q -- motd shells && rm -f /etc/apply-test-staged $T/meanwhile.done; echo "MEAN-CLEANED=$?"
st MEANCLEAN

# The same two kinds of edit, staged BEFORE the apply, in places a script of this
# transaction may write (zsh has one: it adds itself to shells, and zsh is a
# directory of its): the apply refuses before it changes anything.
stage_theirs() {
	echo "# apply-test: an independent edit" >> /etc/shells
	mkdir -p /etc/zsh
	echo "# apply-test: an independent file" > /etc/zsh/apply-test.sh
	/usr/bin/git -C /etc add shells zsh/apply-test.sh
	cp /etc/shells /run/apply-test/shells.staged
}
echo zsh >> /etc/apk/world
stage_theirs
snap stagedbefore
rang apply --commit >$T/out 2>&1; echo "STAGEDBEFORE-RC=$?"
sed 's/^/STAGEDBEFORE-LOG: /' $T/out | cut -c1-300
unchanged STAGEDBEFORE stagedbefore
echo "STAGEDBEFORE-STAGED: [$(g diff --cached --name-only | tr '\n' ' ')]"
if g show :shells | cmp -s - $T/shells.staged; then echo "STAGEDBEFORE-SHELLS-STAGED: as it was staged"; else echo "STAGEDBEFORE-SHELLS-STAGED: differs"; fi
g reset -q && g checkout -q -- shells && rm -r /etc/zsh; echo "STAGEDBEFORE-CLEANED=$?"

# And staged while apk runs for that apply. The script of zsh then adds its line to
# shells: two changes of one file, one staged by somebody. The commit holds neither that
# file nor the staged new one; both stay staged exactly as they were staged, shells is
# named as a conflict, the other as a change made meanwhile.
cat > $T/meanwhile <<'MEANWHILE'
echo "# apply-test: an independent edit" >> /etc/shells
mkdir -p /etc/zsh
echo "# apply-test: an independent file" > /etc/zsh/apply-test.sh
/usr/bin/git -C /etc add shells zsh/apply-test.sh
cp /etc/shells /run/apply-test/shells.staged
MEANWHILE
rang apply --commit >$T/out 2>&1; echo "CONFLICT-RC=$?"
sed 's/^/CONFLICT-LOG: /' $T/out | cut -c1-500
st CONFLICT
lockcmp CONFLICT
files=$(g show --format= --name-only HEAD)
echo "CONFLICT-IN-COMMIT: world $(echo "$files" | grep -cx apk/world), lock $(echo "$files" | grep -cx apk/world.lock), zshrc $(echo "$files" | grep -cx zsh/zshrc), shells $(echo "$files" | grep -cx shells), the staged file $(echo "$files" | grep -cx zsh/apply-test.sh)"
echo "CONFLICT-STAGED: [$(g diff --cached --name-only | LC_ALL=C sort | tr '\n' ' ')]"
if g show :shells | cmp -s - $T/shells.staged; then echo "CONFLICT-SHELLS-STAGED: as it was staged"; else echo "CONFLICT-SHELLS-STAGED: differs"; fi
echo "CONFLICT-FILE-STAGED: [$(g show :zsh/apply-test.sh)]"
echo "CONFLICT-SHELLS-ON-DISK: their line $(grep -c 'apply-test: an independent edit' /etc/shells), the line of the script of zsh $(grep -cx /bin/zsh /etc/shells)"
echo "CONFLICT-INSTALLED: [$(/sbin/apk info -e zsh 2>/dev/null)]"
# What is left is committed by hand, without their edits.
sed -i '/apply-test: an independent edit/d' /etc/shells && rm -f /etc/zsh/apply-test.sh $T/meanwhile.done && g reset -q &&
	g add shells && g commit -q -m 'test: the line the script of zsh added to shells'; echo "CONFLICT-CLEANED=$?"
st CONFLICTCLEAN

# What package scripts write is judged by what changed, not by where (review, round 3).
# A shell taken out and one put in: remove-shell and add-shell change whole lines of
# shells, each the path of a file of the package. One commit each, /etc clean after it.
sed -i '/^zsh$/d' /etc/apk/world
rang apply --commit >$T/out 2>&1; echo "SHELLRM-RC=$?"
st SHELLRM
lockcmp SHELLRM
echo "SHELLRM-IN-COMMIT: shells $(g show --format= --name-only HEAD | grep -cx shells), zshrc $(g show --format= --name-only HEAD | grep -cx zsh/zshrc)"
echo "SHELLRM-SHELLS: the line of zsh $(grep -cx /bin/zsh /etc/shells)"
echo dash >> /etc/apk/world
rang apply --commit >$T/out 2>&1; echo "SHELLADD-RC=$?"
st SHELLADD
lockcmp SHELLADD
echo "SHELLADD-COMMIT-FILES: [$(g show --format= --name-only HEAD | LC_ALL=C sort | tr '\n' ' ')]"
echo "SHELLADD-SHELLS: the line of dash $(grep -cx /usr/bin/dash /etc/shells)"

# zsh again, with somebody at work by hand while apk runs, and nothing staged: a line
# added to shells (the script of zsh adds its own to the same file) and a file made in
# /etc/zsh, a directory of zsh. Nothing tells the hand edit of shells from the script's,
# and nothing accounts for the file: neither is committed, both are left as they are and
# named, the exit status is 0 (the packages are recorded). The next apply refuses, names
# them and says how to settle.
cat > $T/meanwhile <<'MEANWHILE'
echo "# apply-test: edited by hand" >> /etc/shells
mkdir -p /etc/zsh
echo "# apply-test: made by hand" > /etc/zsh/theirs.sh
MEANWHILE
echo zsh >> /etc/apk/world
rang apply --commit --json >$T/out 2>&1; echo "BYHAND-RC=$?"
grep -e '^rang apply' -e '^{' $T/out | sed 's/^/BYHAND-LOG: /' | cut -c1-500
st BYHAND
lockcmp BYHAND
files=$(g show --format= --name-only HEAD)
echo "BYHAND-IN-COMMIT: world $(echo "$files" | grep -cx apk/world), lock $(echo "$files" | grep -cx apk/world.lock), zshrc $(echo "$files" | grep -cx zsh/zshrc), shells $(echo "$files" | grep -cx shells), the hand-made file $(echo "$files" | grep -cx zsh/theirs.sh)"
echo "BYHAND-STAGED: [$(g diff --cached --name-only | tr '\n' ' ')]"
echo "BYHAND-SHELLS-ON-DISK: the hand line $(grep -c 'apply-test: edited by hand' /etc/shells), the line of the script of zsh $(grep -cx /bin/zsh /etc/shells)"
echo "BYHAND-FILE-ON-DISK: [$(cat /etc/zsh/theirs.sh)]"
snap handnext
rang apply >$T/out 2>&1; echo "BYHANDNEXT-RC=$?"
sed 's/^/BYHANDNEXT-LOG: /' $T/out | cut -c1-600
unchanged BYHANDNEXT handnext
sed -i '/apply-test: edited by hand/d' /etc/shells && rm -f /etc/zsh/theirs.sh $T/meanwhile.done && g add shells &&
	g commit -q -m 'test: the line the script of zsh added to shells, again'; echo "BYHAND-CLEANED=$?"
st BYHANDCLEAN

# A package whose script makes an account (dnsmasq: dnsmasq), while somebody edits a line
# of passwd that stays. passwd is not committed, nor is its backup; group, where only the
# script's lines changed, is; shadow, where the script adds a line too, never is (X22), and
# is not named as left. No line of an account file is printed.
cat > $T/meanwhile <<'MEANWHILE'
sed -i 's|^nobody:x:65534:65534:nobody:|nobody:x:65534:65534:apply-test edited by hand:|' /etc/passwd
MEANWHILE
echo dnsmasq >> /etc/apk/world
rang apply --commit >$T/out 2>&1; echo "ACCT-RC=$?"
grep '^rang apply' $T/out | sed 's/^/ACCT-LOG: /' | cut -c1-500
st ACCT
lockcmp ACCT
files=$(g show --format= --name-only HEAD)
echo "ACCT-IN-COMMIT: world $(echo "$files" | grep -cx apk/world), lock $(echo "$files" | grep -cx apk/world.lock), group $(echo "$files" | grep -cx group), shadow in its tree $(g ls-tree -r --name-only HEAD | grep -cE "^g?shadow"), passwd $(echo "$files" | grep -cx passwd), the backup of passwd $(echo "$files" | grep -cx passwd-)"
echo "ACCT-ON-DISK: the hand edit of passwd $(grep -c 'apply-test edited by hand' /etc/passwd), the account of dnsmasq in passwd $(grep -c '^dnsmasq:' /etc/passwd), in group $(grep -c '^dnsmasq:' /etc/group), in shadow $(grep -c '^dnsmasq:' /etc/shadow)"
echo "ACCT-PRINTED: lines of an account file $(grep -c -e 'dnsmasq:' -e 'nobody:' -e '65534' $T/out)"
sed -i 's|^nobody:x:65534:65534:apply-test edited by hand:|nobody:x:65534:65534:nobody:|' /etc/passwd && rm -f $T/meanwhile.done && g add passwd passwd- &&
	g commit -q -m 'test: the account the script of dnsmasq added to passwd'; echo "ACCT-CLEANED=$?"
st ACCTCLEAN

# The same kinds of change with nobody else at work: one commit each, /etc clean after it.
# lighttpd: its script makes an account and a group and makes the account a member of www-data,
# a line of group that stays.
echo lighttpd >> /etc/apk/world
rang apply --commit >$T/out 2>&1; echo "LIGHTTPD-RC=$?"
st LIGHTTPD
lockcmp LIGHTTPD
files=$(g show --format= --name-only HEAD)
echo "LIGHTTPD-IN-COMMIT: passwd $(echo "$files" | grep -cx passwd), group $(echo "$files" | grep -cx group), shadow in its tree $(g ls-tree -r --name-only HEAD | grep -cE "^g?shadow")"
echo "LIGHTTPD-ON-DISK: the account $(grep -c '^lighttpd:' /etc/passwd), member of www-data $(grep -c '^www-data:.*[:,]lighttpd' /etc/group)"
echo "LIGHTTPD-LEFT: $(grep -c -e 'left uncommitted' -e 'conflict' $T/out)"

# Three things the stand-in for git does (it is first on the PATH the root half gives
# git), each once. The first, "git-edit", at the first object an apply hands to git, that
# is after it has read and judged every path of its commit and before the commit is built:
# somebody adds a line to shells and to a file of the package. At the same moment,
# "git-stage": somebody stages a version of shells and then writes another. Then, when
# the branch is moved, which is inside the index lock, "git-locked": somebody tries to
# stage that file. The others at the moment the commit object is made.
# - "git-lock": a git command of somebody else takes the index lock and keeps it.
# - "git-other": somebody else commits (motd) between the moment the apply read the last
#   commit and the moment it would move the branch. The apply must not put its commit on
#   top: nothing recorded, their commit and its file untouched, the packages put back.
# - "git-fail": the commit is refused; by then the new lock file is written. A directory
#   is put where the lock file is written through (its name plus ".new"), so that the old
#   one cannot be written back. The packages do go back; the message must name the lock
#   file and must not say that /etc is as it was.
if [ -e /usr/sbin/git ] || [ /usr/sbin -ef /usr/bin ] || [ ! -x /usr/bin/git ]; then
	echo GITFAIL-SETUP=impossible
else
	echo GITFAIL-SETUP=ok
	cat > /usr/sbin/git <<'WRAP'
#!/bin/sh
# Test scaffolding (test/apply.sh): see above.
case " $* " in
*" hash-object "*)
	if [ -e /run/apply-test/git-edit ]; then
		rm -f /run/apply-test/git-edit
		echo "# apply-test: edited after it was read" >> /etc/shells
		echo "# apply-test: edited after it was read" >> /etc/skel/.mkshrc
	fi
	if [ -e /run/apply-test/git-stage ]; then
		rm -f /run/apply-test/git-stage
		echo "# apply-test: staged after it was read" >> /etc/shells
		env -u GIT_INDEX_FILE /usr/bin/git -C /etc add shells
		echo "# apply-test: written after it was staged" >> /etc/shells
	fi ;;
*" update-ref "*)
	if [ -e /run/apply-test/git-locked ]; then
		rm -f /run/apply-test/git-locked
		ls /etc/.git/index.lock > /run/apply-test/locked.ls 2>&1
		env -u GIT_INDEX_FILE /usr/bin/git -C /etc add shells > /run/apply-test/locked.out 2>&1
		echo $? > /run/apply-test/locked.rc
	fi ;;
*" commit-tree "*)
	if [ -e /run/apply-test/git-lock ]; then
		rm -f /run/apply-test/git-lock
		echo "apply-test: the lock of somebody else" > /etc/.git/index.lock
	fi
	if [ -e /run/apply-test/git-other ]; then
		rm -f /run/apply-test/git-other
		echo "committed by somebody else while apk ran" >> /etc/motd
		env -u GIT_INDEX_FILE /usr/bin/git -C /etc commit -q -m 'test: somebody else commits motd' -- motd
	fi
	if [ -e /run/apply-test/git-fail ]; then
		rm -f /run/apply-test/git-fail
		mkdir /etc/apk/world.lock.new
		echo "stand-in: the commit is refused" >&2
		exit 1
	fi ;;
esac
exec /usr/bin/git "$@"
WRAP
	chmod 755 /usr/sbin/git
	# An edit after the read (review, round 4). mksh: its script adds a line to shells,
	# and it owns skel/.mkshrc. The commit holds both as the apply read them; the files
	# keep the lines added afterwards, which are not staged, and are named.
	echo mksh >> /etc/apk/world
	: > $T/git-edit
	rang apply --commit >$T/out 2>&1; echo "AFTERREAD-RC=$?"
	grep '^rang apply' $T/out | sed 's/^/AFTERREAD-LOG: /' | cut -c1-500
	st AFTERREAD
	lockcmp AFTERREAD
	echo "AFTERREAD-EDIT: $(ls $T/git-edit 2>/dev/null | wc -l) left to make"
	echo "AFTERREAD-COMMIT-FILES: [$(g show --format= --name-only HEAD | LC_ALL=C sort | tr '\n' ' ')]"
	(g show HEAD~1:shells; echo /bin/mksh) > $T/expect
	if g show HEAD:shells | cmp -s - $T/expect; then echo "AFTERREAD-SHELLS-IN-COMMIT: the one of the commit before, and /bin/mksh"; else echo "AFTERREAD-SHELLS-IN-COMMIT: something else"; fi
	g show HEAD:skel/.mkshrc > $T/expect
	if [ -s $T/expect ] && sed '$d' /etc/skel/.mkshrc | cmp -s - $T/expect; then echo "AFTERREAD-FILE-IN-COMMIT: the file on disk without its last line"; else echo "AFTERREAD-FILE-IN-COMMIT: something else"; fi
	echo "AFTERREAD-LATER-LINE: in the commit: shells $(g show HEAD:shells | grep -c 'edited after it was read'), .mkshrc $(g show HEAD:skel/.mkshrc | grep -c 'edited after it was read'); on disk: shells $(grep -c 'edited after it was read' /etc/shells), .mkshrc $(grep -c 'edited after it was read' /etc/skel/.mkshrc)"
	echo "AFTERREAD-STAGED: [$(g diff --cached --name-only | tr '\n' ' ')]"
	g checkout -q -- shells skel/.mkshrc; echo "AFTERREAD-CLEANED=$?"
	st AFTERREADCLEAN

	# Staged after the read (review, round 5). loksh: its script adds a line to shells.
	# Three versions of shells: the one the apply read, the one somebody staged after
	# that, the one they wrote after staging. The commit holds the first, the index
	# entry stays the second, the file stays the third, and the path is named. And
	# while the apply moves the branch and the index, nobody can stage: git says why.
	echo "INDEX-FEATURES: version$(od -An -tu1 -j4 -N4 /etc/.git/index | tr -s ' '), split index [$(g rev-parse --shared-index-path)], core.splitIndex [$(g config --get core.splitIndex)], index.version [$(g config --get index.version)], core.untrackedCache [$(g config --get core.untrackedCache)], feature.manyFiles [$(g config --get feature.manyFiles)], untracked cache in the index: $(grep -c UNTR /etc/.git/index)"
	echo loksh >> /etc/apk/world
	: > $T/git-stage
	: > $T/git-locked
	rang apply --commit --json >$T/json 2>$T/out; echo "STAGEDLATE-RC=$?"
	grep '^rang apply' $T/out | sed 's/^/STAGEDLATE-LOG: /' | cut -c1-500
	echo "STAGEDLATE-JSON: $(cut -c1-300 $T/json)"
	st STAGEDLATE
	lockcmp STAGEDLATE
	echo "STAGEDLATE-FLAGS: $(ls $T/git-stage $T/git-locked 2>/dev/null | wc -l) left"
	echo "STAGEDLATE-COMMIT-FILES: [$(g show --format= --name-only HEAD | LC_ALL=C sort | tr '\n' ' ')]"
	(g show HEAD~1:shells; echo /bin/ksh) > $T/expect
	if g show HEAD:shells | cmp -s - $T/expect; then echo "STAGEDLATE-IN-COMMIT: the one of the commit before, and /bin/ksh"; else echo "STAGEDLATE-IN-COMMIT: something else"; fi
	echo "# apply-test: staged after it was read" >> $T/expect
	if [ "$(g rev-parse :shells)" = "$(g hash-object $T/expect)" ]; then echo "STAGEDLATE-IN-INDEX: the object of the version that was staged"; else echo "STAGEDLATE-IN-INDEX: something else"; fi
	echo "# apply-test: written after it was staged" >> $T/expect
	if cmp -s /etc/shells $T/expect; then echo "STAGEDLATE-ON-DISK: the version written after staging"; else echo "STAGEDLATE-ON-DISK: something else"; fi
	echo "STAGEDLATE-STAGED: [$(g diff --cached --name-only | tr '\n' ' ')]"
	echo "STAGEDLATE-ADD-WHILE-LOCKED: rc=$(cat $T/locked.rc 2>/dev/null) lock=[$(cat $T/locked.ls 2>/dev/null)] git said: $(head -1 $T/locked.out 2>/dev/null)"
	echo "STAGEDLATE-LEFT-BEHIND: [$(ls /etc/.git/index.lock /etc/.git/index.pending* 2>/dev/null | tr '\n' ' ')]"
	snap stagednext
	rang apply >$T/out 2>$T/err; echo "STAGEDNEXT-RC=$?"
	sed 's/^/STAGEDNEXT-ERR: /' $T/err | cut -c1-300
	unchanged STAGEDNEXT stagednext
	g checkout -q HEAD -- shells; echo "STAGEDLATE-CLEANED=$?"
	st STAGEDLATECLEAN

	cp /etc/apk/world.lock $T/lock.before
	/sbin/apk info -v 2>/dev/null | LC_ALL=C sort > $T/pkgs.before
	echo tree >> /etc/apk/world
	: > $T/git-other
	rang apply --commit >$T/out 2>$T/err; echo "MOVED-RC=$?"
	sed 's/^/MOVED-ERR: /' $T/err | cut -c1-400
	echo "MOVED-SAYS: $(grep -c 'rang apply: could not record the change in /etc: somebody else committed to /etc while this ran (its last commit was [0-9a-f]*, it is [0-9a-f]* now), and this change is not put on top of theirs; the packages are as they were and /etc is as it was' $T/err)"
	st MOVED
	echo "MOVED-COMMIT-FILES: [$(g show --format= --name-only HEAD | tr '\n' ' ')]"
	echo "MOVED-MOTD: in their commit $(g show HEAD:motd | grep -c 'committed by somebody else while apk ran'), on disk $(grep -c 'committed by somebody else while apk ran' /etc/motd)"
	echo "MOVED-STAGED: [$(g diff --cached --name-only | tr '\n' ' ')]"
	echo "MOVED-OURS: $(g log --format=%s | grep -c '^apply: +tree$')"
	if /sbin/apk info -v 2>/dev/null | LC_ALL=C sort | cmp -s - $T/pkgs.before; then echo "MOVED-PACKAGES: as before"; else echo "MOVED-PACKAGES: changed"; fi
	if cmp -s /etc/apk/world.lock $T/lock.before; then echo "MOVED-LOCK: as before"; else echo "MOVED-LOCK: changed"; fi
	g checkout -q -- apk/world; echo "MOVED-CLEANED=$?"
	st MOVEDCLEAN

	# The index lock is somebody else's, taken after the apply started, and stays: the
	# change cannot be recorded. The line names the lock, the packages go back, the
	# index and the lock are untouched. Then, the lock still there (as a git command
	# that was killed leaves it): the next apply names it before it changes anything,
	# git status still answers, and git add stops with git's message.
	cp /etc/.git/index $T/index.before
	echo tree >> /etc/apk/world
	: > $T/git-lock
	rang apply --commit >$T/out 2>$T/err; echo "HELD-RC=$?"
	sed 's/^/HELD-ERR: /' $T/err | cut -c1-500
	st HELD
	if cmp -s /etc/.git/index $T/index.before; then echo "HELD-INDEX: as before"; else echo "HELD-INDEX: changed"; fi
	echo "HELD-LOCK-FILE: [$(cat /etc/.git/index.lock 2>&1)] copy left: $(ls /etc/.git/index.pending* 2>/dev/null | wc -l)"
	echo "HELD-OURS: $(g log --format=%s | grep -c '^apply: +tree$')"
	if /sbin/apk info -v 2>/dev/null | LC_ALL=C sort | cmp -s - $T/pkgs.before; then echo "HELD-PACKAGES: as before"; else echo "HELD-PACKAGES: changed"; fi
	if cmp -s /etc/apk/world.lock $T/lock.before; then echo "HELD-LOCK: as before"; else echo "HELD-LOCK: changed"; fi
	snap stale
	rang apply --commit >$T/out 2>$T/err; echo "STALE-RC=$?"
	sed 's/^/STALE-ERR: /' $T/err | cut -c1-500
	unchanged STALE stale
	g status --porcelain >$T/status 2>&1; echo "STALE-GIT-STATUS: rc=$? [$(tr '\n' ' ' < $T/status)]"
	g add apk/world >$T/add 2>&1; echo "STALE-GIT-ADD: rc=$? git said: $(head -1 $T/add)"
	rm -f /etc/.git/index.lock
	g checkout -q -- apk/world; echo "HELD-CLEANED=$?"
	st HELDCLEAN
	cp /etc/apk/world.lock $T/lock.before
	/sbin/apk info -v 2>/dev/null | LC_ALL=C sort > $T/pkgs.before
	echo tree >> /etc/apk/world
	: > $T/git-fail
	rang apply --commit >$T/out 2>$T/err; echo "LOCKFAIL-RC=$?"
	rm -f /usr/sbin/git
	sed 's/^/LOCKFAIL-ERR: /' $T/err | cut -c1-400
	echo "LOCKFAIL-REFUSED: $(grep -c 'could not record the change in /etc: git commit-tree: stand-in: the commit is refused' $T/err)"
	echo "LOCKFAIL-NAMES-LOCK: $(grep -c 'undoing it failed, the system was left changed: /etc/apk/world.lock is not what it was (cannot write /etc/apk/world.lock: ' $T/err)"
	echo "LOCKFAIL-SAYS-AS-IT-WAS: $(cat $T/out $T/err | grep -c 'as it was\|as they were\|nothing was changed')"
	st LOCKFAIL
	if /sbin/apk info -v 2>/dev/null | LC_ALL=C sort | cmp -s - $T/pkgs.before; then echo "LOCKFAIL-PACKAGES: as before"; else echo "LOCKFAIL-PACKAGES: changed"; fi
	if cmp -s /etc/apk/world.lock $T/lock.before; then echo "LOCKFAIL-LOCK: as before"; else echo "LOCKFAIL-LOCK: left changed, tree in it: $(grep -c '^tree=' /etc/apk/world.lock)"; fi
	rmdir /etc/apk/world.lock.new && g checkout -q -- apk/world apk/world.lock; echo "LOCKFAIL-CLEANED=$?"
	st LOCKFAILCLEAN
	snap end
	rang apply; echo "END-RC=$?"
	unchanged END end
fi

# The same kind of change, nobody else at work: one commit each, /etc clean after it.
# ca-certificates: its trigger fills the certificate store with links, two deep, to the
# certificates the package owns, and writes the bundle again; its removal script deletes
# the links, which are then judged by what they were in the last commit.
links() { echo "$1-LINKS: on disk $(find /etc/ssl/certs -type l 2>/dev/null | wc -l), in the last commit $(g ls-tree -r HEAD -- ssl/certs | grep -c '^120000')"; }
echo ca-certificates >> /etc/apk/world
rang apply --commit >$T/out 2>&1; echo "CERTS-RC=$?"
st CERTS
lockcmp CERTS
links CERTS
echo "CERTS-LEFT: $(grep -c -e 'left uncommitted' -e 'conflict' $T/out)"
sed -i '/^ca-certificates$/d' /etc/apk/world
rang apply --commit >$T/out 2>&1; echo "CERTSRM-RC=$?"
st CERTSRM
lockcmp CERTSRM
links CERTSRM
echo "CERTSRM-LEFT: $(grep -c -e 'left uncommitted' -e 'conflict' $T/out)"
rm -f /usr/sbin/apk
ROOTSH
echo "H-RC=$?"

# The user's side: the root half is root's, and `rang apply` takes no other word.
/usr/libexec/os/ao-priv apply; echo "USER-HELPER-RC=$?"
rang apply htop; echo "USER-NAME-RC=$?"
rang apply --yes; echo "USER-FLAG-RC=$?"
GUEST
)

guest() {
	{
		printf '%s\n' "$1"
		echo 'sync; echo "SYNCED=$?"'
	} | sed -e "s|@ID@|$PRODUCT_ID|g" -e "s|@USER@|$DEFAULT_USER|g"
}

export NET=1
export CMD_TIMEOUT=900
export CONFIRM_PROMPT='ao: proceed\? \[y/N\] '
set +e
out=$(qemu_py "$img" diskboot "$(guest "$script")")
rc=$?
set -e
scan "$out"
echo "$out"

NOTHING="rang apply: nothing to do: the installed packages are the ones /etc/apk/world and /etc/apk/world.lock record"
# lock_ok <TAG>: the lock file is the installed set, well-formed, and what the last commit holds.
lock_ok() {
	all "$out" "$1-LOCK-VS-APK: same" "$1-LOCK-CHECKSUMS: same" "$1-LOCK-FORM: bad=0 sorted=yes" "$1-LOCK-WORLD: same" "$1-LOCK-COMMITTED: same"
}

if [ "$rc" -eq 0 ] && all "$out" "WHOAMI: $DEFAULT_USER 1000" "SYNCED=0" "A-RC=0" "B-RC=0" "C-RC=0" "D-RC=0" "E-RC=0" "F-RC=0" "G-RC=0" "H-RC=0" &&
	rline "$out" 'NET-ADDR: \[[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+/[0-9]+\]'; then
	ok "the installed disk boots with a network interface, $DEFAULT_USER logs in, every root block ran"
else
	bad "the installed disk boots with a network interface, $DEFAULT_USER logs in, every root block ran"
fi
check "the stand-in that writes down root's apk calls is in place" line "$out" "APKLOG-SETUP=ok"

# --- the fresh install ---
if all "$out" "BASE-FIRST-COMMIT: [apk/world apk/world.lock ]" "BASE-FIRST-LOCK: as on disk" "BASE-LOCK-FILE: 644 root:root" \
	"BASE-COMMITS: 1" "BASE-STATUS-LINES: 2" "BASE-STATUS: ?? doas.d/20-wheel.conf" "BASE-STATUS: ?? local.d/report.start"; then
	ok "fresh install: the installer's one commit holds apk/world and apk/world.lock; git status reports only the test's own two files"
else
	bad "fresh install: the installer's one commit holds apk/world and apk/world.lock; git status reports only the test's own two files"
fi
check "fresh install: the lock file is the installed set (apk info -v), name=version and apk's checksum per line, sorted, as committed" lock_ok BASE
if all "$out" "RANG: [/usr/bin/rang]" "BASE-RANG-BINARY: 755 root:root"; then
	ok "the installed system has rang (/usr/bin/rang, root's)"
else
	bad "the installed system has rang (/usr/bin/rang, root's)"
fi
if all "$out" "DOAS-D: [10-wheel.conf 20-wheel.conf ao.conf power.conf ]" "DOAS-PERMITS: 1" "AO-RULE: permit persist :wheel as root cmd /usr/libexec/os/ao-priv" \
	"ONLY-AO-APPLY: [doas: Authentication required ]" "ONLY-AO-RANG: [doas: Authentication required ]"; then
	ok "no doas rule of its own: with the installer's rules alone $DEFAULT_USER reaches ao-priv apply with the password, and nothing without it"
else
	bad "no doas rule of its own: with the installer's rules alone $DEFAULT_USER reaches ao-priv apply with the password, and nothing without it"
fi
if all "$out" "SCAFFOLD-RC=0" "CLEAN-COMMITS: 2" "CLEAN-STATUS-LINES: 0" "FRESH-RC=0" "FRESH-UNCHANGED: yes" "FRESH-APK-CALLS: 0" && line "$out" "$NOTHING"; then
	ok "fresh install: rang apply says nothing to do (no commit, no file touched, apk not run)"
else
	bad "fresh install: rang apply says nothing to do (no commit, no file touched, apk not run)"
fi

# --- Done-check 1 ---
if all "$out" "ADD-RC=0" "ao: route core: htop" "ADD-SUBJECT: add: htop" "ADD-COMMITS: 3" "ADD-STATUS-LINES: 0" && lock_ok ADD &&
	all "$out" "ADD-LOCK-GAINED-HTOP: 1" "ADD-LOCK-BEYOND-WORLD: yes" "ADD-LOCK-LOST: 0"; then
	ok "Done-check 1a: after ao htop, /etc/apk/world.lock lists every installed package (the apk info -v set, dependencies included) as name=version with apk's checksum"
else
	bad "Done-check 1a: after ao htop, /etc/apk/world.lock lists every installed package (the apk info -v set, dependencies included) as name=version with apk's checksum"
fi
if all "$out" "ADD-HAS-WORLD: 1" "ADD-HAS-LOCK: 1" "ADD-WORLD-DIFF: [+htop ]" "ADD-LOCK-COMMITTED: same"; then
	ok "Done-check 1b: the lock file is in the same /etc commit as world (add: htop holds apk/world and apk/world.lock)"
else
	bad "Done-check 1b: the lock file is in the same /etc commit as world (add: htop holds apk/world and apk/world.lock)"
fi

# --- a try ---
if all "$out" "TRY-RC=0" "TRY-INSTALLED: [jq]" "TRY-COMMITS: 3" "TRY-SUBJECT: add: htop" "TRY-STATUS-LINES: 1" "TRY-STATUS:  M apk/world" \
	"TRY-LOCK-FILE: untouched" "TRY-LOCK-STAT: same" "TRY-LOCK-HAS-JQ: 0"; then
	ok "ao try jq leaves the lock file untouched (same bytes, same file, same time, no jq in it, no commit; only apk/world differs)"
else
	bad "ao try jq leaves the lock file untouched (same bytes, same file, same time, no jq in it, no commit; only apk/world differs)"
fi
if all "$out" "TRYING-RC=0" "TRYING-UNCHANGED: yes" "TRYING-APK-CALLS: 1" "TRYING-APK-CALL: del --simulate jq"; then
	ok "rang apply while jq is being tried: nothing to do, nothing changed (apk run once, to simulate)"
else
	bad "rang apply while jq is being tried: nothing to do, nothing changed (apk run once, to simulate)"
fi
if all "$out" "GC-RC=0" "GC-INSTALLED: [htop ]" "GC-COMMITS: 3" "GC-STATUS-LINES: 0" && lock_ok GC; then
	ok "after the try is collected the lock file is again exactly the installed set, /etc clean"
else
	bad "after the try is collected the lock file is again exactly the installed set, /etc clean"
fi

# --- Done-check 4, first half: refused ---
if all "$out" "DIRTY-RC=1" "DIRTY-UNCHANGED: yes" "DIRTY-APK-CALLS: 0" "DIRTY-COMMITS: 3" "DIRTY-STATUS-LINES: 1" "DIRTY-STATUS:  M apk/world" &&
	rline "$out" 'rang apply: /etc has uncommitted changes \(apk/world\)\. rang apply --commit records .*\. Nothing was changed'; then
	ok "Done-check 4a: rang apply with an uncommitted edit of /etc/apk/world refuses with exit 1 and changes nothing (no commit, no apk, files as they were)"
else
	bad "Done-check 4a: rang apply with an uncommitted edit of /etc/apk/world refuses with exit 1 and changes nothing (no commit, no apk, files as they were)"
fi
if all "$out" "OTHER-RC=1" "OTHER-UNCHANGED: yes" "OTHER-APK-CALLS: 0" "OTHER-COMMITS: 3" "OTHER-STATUS-LINES: 2" "OTHER-STATUS:  M apk/world" "OTHER-STATUS:  M motd" &&
	rline "$out" 'rang apply --commit: /etc has uncommitted changes besides apk/world \(motd\), and .*\. Nothing was changed'; then
	ok "rang apply --commit with another uncommitted file (motd) refuses with exit 1 and changes nothing"
else
	bad "rang apply --commit with another uncommitted file (motd) refuses with exit 1 and changes nothing"
fi

# --- Done-check 2 and 4, second half: --commit ---
if all "$out" "PRECOMMIT-STATUS-LINES: 1" "PRECOMMIT-STATUS:  M apk/world" "COMMIT-RC=0" "COMMIT-INSTALLED: [tree ]" \
	"COMMIT-APK-CALLS: 1" "COMMIT-APK-CALL: --wait 60 --no-progress add" && lock_ok COMMIT; then
	ok "Done-check 2a: world edited by hand (htop out, tree in), rang apply --commit removes htop, installs tree and rewrites the lock file to the installed set"
else
	bad "Done-check 2a: world edited by hand (htop out, tree in), rang apply --commit removes htop, installs tree and rewrites the lock file to the installed set"
fi
if all "$out" "COMMIT-COMMITS: 4" "COMMIT-SUBJECT: apply: +tree -htop" "COMMIT-HAS-WORLD: 1" "COMMIT-HAS-LOCK: 1" "COMMIT-STATUS-LINES: 0" \
	"COMMIT-WORLD-DIFF: [-htop +tree ]" "COMMIT-LOCK-TREE: 1 COMMIT-LOCK-HTOP: 1"; then
	ok "Done-check 4b: ... unless --commit: one commit (apply: +tree -htop) holds the edit of apk/world and apk/world.lock, /etc clean"
else
	bad "Done-check 4b: ... unless --commit: one commit (apply: +tree -htop) holds the edit of apk/world and apk/world.lock, /etc clean"
fi

# --- Done-check 3 ---
if all "$out" "AGAIN-RC=0" "AGAIN-UNCHANGED: yes" "AGAIN-APK-CALLS: 0" "AGAIN-COMMITS: 4" "AGAIN-STATUS-LINES: 0" \
	'AGAIN-JSON: {"ok":true,"verb":"apply","installed":[],"removed":[],"commit":null,"uncommitted":[]}' &&
	[ "$(printf '%s\n' "$out" | grep -cxF "$NOTHING")" -ge 3 ]; then
	ok "Done-check 3: a second rang apply changes nothing (no new commit, no apk operation, no file touched)"
else
	bad "Done-check 3: a second rang apply changes nothing (no new commit, no apk operation, no file touched)"
fi

# --- a failing apply ---
if all "$out" "NOPKG-RC=1" "NOPKG-UNCHANGED: yes" "NOPKG-APK-CALLS: 1" "NOPKG-COMMITS: 4" "NOPKG-STATUS-LINES: 1" "NOPKG-STATUS:  M apk/world" \
	"rang apply: apk could not make the installed packages match /etc/apk/world (its own messages are above); the packages are as they were and /etc is as it was"; then
	ok "a failing apply (a package that does not exist) exits 1: no commit, packages and lock file as before, /etc exactly as it was (the edit still uncommitted)"
else
	bad "a failing apply (a package that does not exist) exits 1: no commit, packages and lock file as before, /etc exactly as it was (the edit still uncommitted)"
fi

# --- Done-check 2, the edit committed by hand ---
if all "$out" "RESTORED-STATUS-LINES: 0" "HAND-COMMIT-RC=0" "HANDEDIT-COMMITS: 5" "HANDEDIT-STATUS-LINES: 0" "HAND-RC=0" \
	"HAND-INSTALLED: [figlet tree ]" "HAND-COMMITS: 6" "HAND-HAS-LOCK: 1" "HAND-LOCK-FIGLET: 1" "HAND-STATUS-LINES: 0" && lock_ok HAND; then
	ok "Done-check 2b: world edited and committed by hand (figlet in), plain rang apply installs figlet, rewrites the lock file and commits it"
else
	bad "Done-check 2b: world edited and committed by hand (figlet in), plain rang apply installs figlet, rewrites the lock file and commits it"
fi

# --- a lock file that is not one ---
lock_refused() {
	all "$out" "LOCK-$1-APPLY-RC=1" "LOCK-$1-APPLY-LINES: 1" "LOCK-$1-COMMIT-RC=1" "LOCK-$1-AO-RC=1" "LOCK-$1-PV: []" "LOCK-$1-UNCHANGED: yes" &&
		rline "$out" "LOCK-$1-APPLY-LOG: rang apply: /etc/apk/world\\.lock is malformed \\($2\\): .*; nothing was changed" &&
		rline "$out" "LOCK-$1-AO-LOG: ao: /etc/apk/world\\.lock is malformed \\($2\\): .*; nothing was changed" &&
		[ "$(printf '%s\n' "$out" | grep -c "^LOCK-$1-AO-LOG: ")" -eq 1 ]
}
check "a malformed lock file: rang apply, rang apply --commit and ao each fail in one line and change nothing" lock_refused malformed 'line 3: not "name=version checksum"'
check "an empty lock file is not an empty set: rang apply, rang apply --commit and ao each fail in one line and change nothing" lock_refused empty 'it is empty'
check "the lock file put back: /etc clean again" all "$out" "LOCKBACK-COMMITS: 6" "LOCKBACK-STATUS-LINES: 0"

# --- the root half checks its arguments ---
if all "$out" "ARG-FLAG-RC=2" "ARG-NAME-RC=2" "ARG-WORDS-RC=2" "ARG-OPTION-RC=2" "ARGS-COMMITS: 6" "ARGS-STATUS-LINES: 0" \
	"USER-HELPER-RC=3" "USER-NAME-RC=2" "USER-FLAG-RC=2"; then
	ok "ao-priv apply takes --commit and --json only (anything else: status 2, nothing changed), and is root's (status 3 for $DEFAULT_USER)"
else
	bad "ao-priv apply takes --commit and --json only (anything else: status 2, nothing changed), and is root's (status 3 for $DEFAULT_USER)"
fi

# --- an older generation, checked out ---
# No commit of its own: world and lock are committed already, and what htop needs with files in
# /etc (ncurses-terminfo-base) is in the base set since tmux and bash are (T08.1).
if all "$out" "BACK-COMMIT-RC=0" "BACK-RC=0" "BACK-COMMITS: 7" "BACK-INSTALLED: [htop ]" "BACK-STATUS-LINES: 0" "BACK-WORLD: as in that generation" && lock_ok BACK &&
	all "$out" "LAST-RC=0" "LAST-UNCHANGED: yes" "LAST-APK-CALLS: 0"; then
	ok "the world file and lock file of an older generation (add: htop) checked out: rang apply puts htop back and removes tree and figlet; then nothing to do"
else
	bad "the world file and lock file of an older generation (add: htop) checked out: rang apply puts htop back and removes tree and figlet; then nothing to do"
fi
if line "$out" "BACK-LOCK: as in that generation"; then
	echo "INFO the lock file after that apply is byte for byte the one of the older generation"
else
	echo "INFO the lock file after that apply differs from the older generation's (the repositories offer another build now)"
fi

# --- somebody else at work in /etc while apk runs (review of T05.11, finding 1) ---
left() { echo "rang apply: left uncommitted, cannot tell whose change: $1: changed in /etc while this ran, and neither apk's database nor a package script accounts for the change; nothing of it was touched. As root, commit it or take it back (git -C /etc status): rang apply refuses until then"; }
others=$(left 'apply-test-staged, motd, shells')
if all "$out" "MEAN-RC=0" "MEAN-DONE: 1" "MEAN-INSTALLED: [pv]" "MEAN-COMMITS: 8" "MEAN-SUBJECT: apply: +pv" "MEAN-COMMIT-FILES: [apk/world apk/world.lock ]" \
	"MEAN-STATUS-LINES: 3" "MEAN-STATUS:  M motd" "MEAN-STATUS: A  apply-test-staged" "MEAN-STATUS: M  shells" "MEAN-STAGED: [apply-test-staged shells ]" \
	"MEAN-SHELLS-STAGED: as it was staged" "MEAN-MOTD: [a line added while apk ran] in the commit: 0" "MEAN-LOG: $others" \
	"MEAN-CLEANED=0" "MEANCLEAN-COMMITS: 8" "MEANCLEAN-STATUS-LINES: 0" && lock_ok MEAN; then
	ok "motd edited, a file staged and an edit of shells staged while apk runs for rang apply: the commit (apply: +pv) holds apk/world and apk/world.lock only; the edit stands uncommitted, what was staged stays staged with the same content, all three are named"
else
	bad "motd edited, a file staged and an edit of shells staged while apk runs for rang apply: the commit (apply: +pv) holds apk/world and apk/world.lock only; the edit stands uncommitted, what was staged stays staged with the same content, all three are named"
fi

# --- staged by somebody where a script of the transaction may write (review, round 2, finding 1) ---
if all "$out" "STAGEDBEFORE-RC=1" "STAGEDBEFORE-LOG: rang apply: /etc has staged changes that are not committed. To see them: doas git -C /etc status. To unstage them: doas git -C /etc restore --staged . To record them: doas git -C /etc commit. Nothing was changed" \
	"STAGEDBEFORE-UNCHANGED: yes" "STAGEDBEFORE-APK-CALLS: 0" "STAGEDBEFORE-STAGED: [shells zsh/apply-test.sh ]" "STAGEDBEFORE-SHELLS-STAGED: as it was staged" "STAGEDBEFORE-CLEANED=0" &&
	[ "$(printf '%s\n' "$out" | grep -c '^STAGEDBEFORE-LOG: ')" -eq 1 ]; then
	ok "an edit of shells and a new file in /etc/zsh staged before rang apply --commit (zsh added to world): refused in one line, exit 1, nothing changed, both still staged with the same content"
else
	bad "an edit of shells and a new file in /etc/zsh staged before rang apply --commit (zsh added to world): refused in one line, exit 1, nothing changed, both still staged with the same content"
fi
conflict='rang apply: conflict: somebody staged changes to shells while this ran, and a package script may have changed the same file after that; not committed, the staged changes are as they were (git -C /etc status)'
meanwhile=$(left 'zsh/apply-test.sh')
if all "$out" "CONFLICT-RC=0" "CONFLICT-INSTALLED: [zsh]" "CONFLICT-COMMITS: 9" "CONFLICT-SUBJECT: apply: +zsh" \
	"CONFLICT-IN-COMMIT: world 1, lock 1, zshrc 1, shells 0, the staged file 0" "CONFLICT-STAGED: [shells zsh/apply-test.sh ]" \
	"CONFLICT-SHELLS-STAGED: as it was staged" "CONFLICT-FILE-STAGED: [# apply-test: an independent file]" \
	"CONFLICT-SHELLS-ON-DISK: their line 1, the line of the script of zsh 1" "CONFLICT-STATUS-LINES: 2" "CONFLICT-STATUS: MM shells" "CONFLICT-STATUS: A  zsh/apply-test.sh" \
	"CONFLICT-LOG: $conflict" "CONFLICT-LOG: $meanwhile" "CONFLICT-CLEANED=0" "CONFLICTCLEAN-COMMITS: 10" "CONFLICTCLEAN-STATUS-LINES: 0" && lock_ok CONFLICT; then
	ok "the same two staged while apk runs for that apply, and the script of zsh edits shells after it: the commit (apply: +zsh) holds neither; both are still staged with the same content; shells is named as a conflict, the new file as a change made meanwhile"
else
	bad "the same two staged while apk runs for that apply, and the script of zsh edits shells after it: the commit (apply: +zsh) holds neither; both are still staged with the same content; shells is named as a conflict, the new file as a change made meanwhile"
fi

# --- what package scripts write, judged by what changed (review, round 3) ---
if all "$out" "SHELLRM-RC=0" "SHELLRM-COMMITS: 11" "SHELLRM-SUBJECT: apply: -zsh" "SHELLRM-IN-COMMIT: shells 1, zshrc 1" "SHELLRM-SHELLS: the line of zsh 0" "SHELLRM-STATUS-LINES: 0" \
	"SHELLADD-RC=0" "SHELLADD-COMMITS: 12" "SHELLADD-SUBJECT: apply: +dash" "SHELLADD-COMMIT-FILES: [apk/world apk/world.lock shells ]" "SHELLADD-SHELLS: the line of dash 1" "SHELLADD-STATUS-LINES: 0" &&
	lock_ok SHELLRM && lock_ok SHELLADD; then
	ok "a shell removed (apply: -zsh) and one installed (apply: +dash), nobody else at work: each commit holds the change its script made to shells, /etc is clean"
else
	bad "a shell removed (apply: -zsh) and one installed (apply: +dash), nobody else at work: each commit holds the change its script made to shells, /etc is clean"
fi
if all "$out" "BYHAND-RC=0" "BYHAND-COMMITS: 13" "BYHAND-SUBJECT: apply: +zsh" "BYHAND-IN-COMMIT: world 1, lock 1, zshrc 1, shells 0, the hand-made file 0" "BYHAND-STAGED: []" \
	"BYHAND-SHELLS-ON-DISK: the hand line 1, the line of the script of zsh 1" "BYHAND-FILE-ON-DISK: [# apply-test: made by hand]" \
	"BYHAND-STATUS-LINES: 2" "BYHAND-STATUS:  M shells" "BYHAND-STATUS: ?? zsh/theirs.sh" "BYHAND-LOG: $(left 'shells, zsh/theirs.sh')" &&
	rline "$out" 'BYHAND-LOG: \{"ok":true,"verb":"apply","installed":\[.*"zsh".*\],"removed":\[\],"commit":"[0-9a-f]+","uncommitted":\["shells","zsh/theirs.sh"\]\}' && lock_ok BYHAND; then
	ok "shells edited by hand and a file made by hand in /etc/zsh, not staged, while apk installs zsh and its script edits shells: exit 0, the commit (apply: +zsh) holds neither; both are as they were made, named in one line and under uncommitted in --json"
else
	bad "shells edited by hand and a file made by hand in /etc/zsh, not staged, while apk installs zsh and its script edits shells: exit 0, the commit (apply: +zsh) holds neither; both are as they were made, named in one line and under uncommitted in --json"
fi
if all "$out" "BYHANDNEXT-RC=1" "BYHANDNEXT-UNCHANGED: yes" "BYHANDNEXT-APK-CALLS: 0" \
	"BYHANDNEXT-LOG: rang apply: /etc has uncommitted changes (shells, zsh/theirs.sh). rang apply --commit records apk/world and its lock file, when they are the only ones. To record them: doas git -C /etc add -- shells zsh/theirs.sh && doas git -C /etc commit. To take back what was changed or deleted: doas git -C /etc restore -- shells. New, so no commit has a copy: zsh/theirs.sh. Nothing was changed" \
	"BYHAND-CLEANED=0" "BYHANDCLEAN-COMMITS: 14" "BYHANDCLEAN-STATUS-LINES: 0" &&
	[ "$(printf '%s\n' "$out" | grep -c '^BYHANDNEXT-LOG: ')" -eq 1 ]; then
	ok "the next rang apply refuses in one line, exit 1, nothing changed: it names the two paths left uncommitted and says how root settles them (commit, or take back)"
else
	bad "the next rang apply refuses in one line, exit 1, nothing changed: it names the two paths left uncommitted and says how root settles them (commit, or take back)"
fi
if all "$out" "ACCT-RC=0" "ACCT-COMMITS: 15" "ACCT-SUBJECT: apply: +dnsmasq" "ACCT-IN-COMMIT: world 1, lock 1, group 1, shadow in its tree 0, passwd 0, the backup of passwd 0" \
	"ACCT-ON-DISK: the hand edit of passwd 1, the account of dnsmasq in passwd 1, in group 1, in shadow 1" "ACCT-PRINTED: lines of an account file 0" \
	"ACCT-STATUS-LINES: 2" "ACCT-STATUS:  M passwd" "ACCT-STATUS:  M passwd-" "ACCT-LOG: $(left 'passwd, passwd-')" \
	"ACCT-CLEANED=0" "ACCTCLEAN-COMMITS: 16" "ACCTCLEAN-STATUS-LINES: 0" && lock_ok ACCT; then
	ok "a line of passwd that stays edited by hand while apk installs dnsmasq and its script adds an account: exit 0, the commit (apply: +dnsmasq) holds group, not passwd nor its backup, which are named, and not shadow, which no commit holds (X22), and no line of an account file is printed"
else
	bad "a line of passwd that stays edited by hand while apk installs dnsmasq and its script adds an account: exit 0, the commit (apply: +dnsmasq) holds group, not passwd nor its backup, which are named, and not shadow, which no commit holds (X22), and no line of an account file is printed"
fi
if all "$out" "LIGHTTPD-RC=0" "LIGHTTPD-COMMITS: 17" "LIGHTTPD-SUBJECT: apply: +lighttpd" "LIGHTTPD-IN-COMMIT: passwd 1, group 1, shadow in its tree 0" "LIGHTTPD-ON-DISK: the account 1, member of www-data 1" \
	"LIGHTTPD-LEFT: 0" "LIGHTTPD-STATUS-LINES: 0" && lock_ok LIGHTTPD; then
	ok "lighttpd installed, nobody else at work (its script adds an account and a group and makes the account a member of www-data): one commit holds passwd and group and, as no commit does (X22), not shadow; nothing is left, /etc is clean"
else
	bad "lighttpd installed, nobody else at work (its script adds an account and a group and makes the account a member of www-data): one commit holds passwd and group and, as no commit does (X22), not shadow; nothing is left, /etc is clean"
fi
if all "$out" "CERTS-RC=0" "CERTS-COMMITS: 21" "CERTS-SUBJECT: apply: +ca-certificates" "CERTS-LEFT: 0" "CERTS-STATUS-LINES: 0" \
	"CERTSRM-RC=0" "CERTSRM-COMMITS: 22" "CERTSRM-SUBJECT: apply: -ca-certificates" "CERTSRM-LEFT: 0" "CERTSRM-STATUS-LINES: 0" "CERTSRM-LINKS: on disk 0, in the last commit 0" &&
	rline "$out" 'CERTS-LINKS: on disk ([1-9][0-9]{2,}), in the last commit \1' && lock_ok CERTS && lock_ok CERTSRM; then
	ok "ca-certificates installed and removed, nobody else at work: the links its trigger makes in the certificate store are all in one commit (apply: +ca-certificates), their removal in another, nothing is left, /etc is clean"
else
	bad "ca-certificates installed and removed, nobody else at work: the links its trigger makes in the certificate store are all in one commit (apply: +ca-certificates), their removal in another, nothing is left, /etc is clean"
fi

# --- an edit after the read (review, round 4) ---
if all "$out" "GITFAIL-SETUP=ok" "AFTERREAD-RC=0" "AFTERREAD-EDIT: 0 left to make" "AFTERREAD-COMMITS: 18" "AFTERREAD-SUBJECT: apply: +mksh" \
	"AFTERREAD-COMMIT-FILES: [apk/world apk/world.lock shells skel/.mkshrc ]" "AFTERREAD-SHELLS-IN-COMMIT: the one of the commit before, and /bin/mksh" \
	"AFTERREAD-FILE-IN-COMMIT: the file on disk without its last line" "AFTERREAD-LATER-LINE: in the commit: shells 0, .mkshrc 0; on disk: shells 1, .mkshrc 1" \
	"AFTERREAD-STAGED: []" "AFTERREAD-STATUS-LINES: 2" "AFTERREAD-STATUS:  M shells" "AFTERREAD-STATUS:  M skel/.mkshrc" "AFTERREAD-LOG: $(left 'shells, skel/.mkshrc')" \
	"AFTERREAD-CLEANED=0" "AFTERREADCLEAN-COMMITS: 18" "AFTERREADCLEAN-STATUS-LINES: 0" && lock_ok AFTERREAD; then
	ok "shells (edited by the script of mksh) and a file of mksh edited after rang apply read them and before it built the commit: the commit (apply: +mksh) holds both as they were read; the files keep the later lines, modified and not staged, and are named"
else
	bad "shells (edited by the script of mksh) and a file of mksh edited after rang apply read them and before it built the commit: the commit (apply: +mksh) holds both as they were read; the files keep the later lines, modified and not staged, and are named"
fi

# --- staged after the read; the index lock (review, round 5) ---
staged_line="rang apply: left uncommitted, staged by somebody while this ran and left staged: shells: the commit holds each as it was read before that; what they staged is still staged, and their file was not touched. As root, commit it or unstage it (git -C /etc status): ao and rang apply refuse until then"
if all "$out" "GITFAIL-SETUP=ok" "STAGEDLATE-RC=0" "STAGEDLATE-FLAGS: 0 left" "STAGEDLATE-COMMITS: 19" "STAGEDLATE-SUBJECT: apply: +loksh" \
	"STAGEDLATE-COMMIT-FILES: [apk/world apk/world.lock shells ]" "STAGEDLATE-IN-COMMIT: the one of the commit before, and /bin/ksh" \
	"STAGEDLATE-IN-INDEX: the object of the version that was staged" "STAGEDLATE-ON-DISK: the version written after staging" \
	"STAGEDLATE-STAGED: [shells ]" "STAGEDLATE-STATUS-LINES: 1" "STAGEDLATE-STATUS: MM shells" "STAGEDLATE-LOG: $staged_line" "STAGEDLATE-LEFT-BEHIND: []" \
	"STAGEDNEXT-RC=1" "STAGEDNEXT-ERR: rang apply: /etc has staged changes that are not committed. To see them: doas git -C /etc status. To unstage them: doas git -C /etc restore --staged . To record them: doas git -C /etc commit. Nothing was changed" \
	"STAGEDNEXT-UNCHANGED: yes" "STAGEDNEXT-APK-CALLS: 0" "STAGEDLATE-CLEANED=0" "STAGEDLATECLEAN-COMMITS: 19" "STAGEDLATECLEAN-STATUS-LINES: 0" && lock_ok STAGEDLATE &&
	rline "$out" 'STAGEDLATE-JSON: \{"ok":true,"verb":"apply","installed":\[[^]]*"loksh"[^]]*\],"removed":\[\],"commit":"[0-9a-f]+","uncommitted":\["shells"\]\}' &&
	! line "$out" "STAGEDLATE-LOG: $(left 'shells')"; then
	ok "three versions of shells (edited by the script of loksh): the one rang apply read, one somebody staged after that, one they wrote after staging: the commit (apply: +loksh) holds the first, the index entry is the object of the second, the file is the third; one line names shells as staged meanwhile and left staged, --json lists it, no lock and no index copy is left; the next apply refuses the staged change and changes nothing"
else
	bad "three versions of shells (edited by the script of loksh): the one rang apply read, one somebody staged after that, one they wrote after staging: the commit (apply: +loksh) holds the first, the index entry is the object of the second, the file is the third; one line names shells as staged meanwhile and left staged, --json lists it, no lock and no index copy is left; the next apply refuses the staged change and changes nothing"
fi
if all "$out" "STAGEDLATE-ADD-WHILE-LOCKED: rc=128 lock=[/etc/.git/index.lock] git said: fatal: Unable to create '/etc/.git/index.lock': File exists."; then
	ok "git -C /etc add, tried at the moment rang apply moves the branch: the index lock is there, and git stops with its own message (Unable to create '/etc/.git/index.lock': File exists), exit 128"
else
	bad "git -C /etc add, tried at the moment rang apply moves the branch: the index lock is there, and git stops with its own message (Unable to create '/etc/.git/index.lock': File exists), exit 128"
fi
if all "$out" "INDEX-FEATURES: version 0 0 0 2, split index [], core.splitIndex [], index.version [], core.untrackedCache [], feature.manyFiles [], untracked cache in the index: 0"; then
	ok "the index of /etc on the installed system: version 2, no split index, no untracked cache, none of them configured"
else
	bad "the index of /etc on the installed system: version 2, no split index, no untracked cache, none of them configured"
fi
held="/etc/.git/index.lock exists: another git command is using the repository of /etc, or one was stopped and left its lock behind (when no git command runs there any more, as root: rm /etc/.git/index.lock)"
if all "$out" "GITFAIL-SETUP=ok" "HELD-RC=1" "HELD-ERR: rang apply: could not record the change in /etc: $held; the packages are as they were and /etc is as it was" \
	"HELD-COMMITS: 20" "HELD-INDEX: as before" "HELD-LOCK-FILE: [apply-test: the lock of somebody else] copy left: 0" "HELD-OURS: 0" "HELD-PACKAGES: as before" "HELD-LOCK: as before" \
	"HELD-STATUS-LINES: 1" "HELD-STATUS:  M apk/world"; then
	ok "the index lock taken by somebody else while rang apply runs, and kept: exit 1 after a second, the message names /etc/.git/index.lock, no commit, the index byte for byte as before, their lock file untouched, the packages and the lock file of the world put back"
else
	bad "the index lock taken by somebody else while rang apply runs, and kept: exit 1 after a second, the message names /etc/.git/index.lock, no commit, the index byte for byte as before, their lock file untouched, the packages and the lock file of the world put back"
fi
if all "$out" "STALE-RC=1" "STALE-ERR: rang apply: $held; nothing was changed" "STALE-UNCHANGED: yes" "STALE-APK-CALLS: 0" "STALE-GIT-STATUS: rc=0 [ M apk/world ]" \
	"STALE-GIT-ADD: rc=128 git said: fatal: Unable to create '/etc/.git/index.lock': File exists." \
	"HELD-CLEANED=0" "HELDCLEAN-COMMITS: 20" "HELDCLEAN-STATUS-LINES: 0"; then
	ok "an index lock left behind (as by a git command that was killed): the next rang apply names it and how root removes it, before apk is run, and changes nothing; git status still answers; git add stops with git's own message about the file"
else
	bad "an index lock left behind (as by a git command that was killed): the next rang apply names it and how root removes it, before apk is run, and changes nothing; git status still answers; git add stops with git's own message about the file"
fi

# --- somebody else commits while the apply runs (review, round 2, finding 2) ---
if all "$out" "GITFAIL-SETUP=ok" "MOVED-RC=1" "MOVED-SAYS: 1" "MOVED-COMMITS: 20" "MOVED-SUBJECT: test: somebody else commits motd" "MOVED-COMMIT-FILES: [motd ]" \
	"MOVED-MOTD: in their commit 1, on disk 1" "MOVED-STAGED: []" "MOVED-OURS: 0" "MOVED-PACKAGES: as before" "MOVED-LOCK: as before" \
	"MOVED-STATUS-LINES: 1" "MOVED-STATUS:  M apk/world" "MOVED-CLEANED=0" "MOVEDCLEAN-COMMITS: 20" "MOVEDCLEAN-STATUS-LINES: 0"; then
	ok "somebody else commits motd between the apply's reading of the last commit and its moving the branch: exit 1, the message says so, their commit is the last one and holds motd only, nothing of the apply is recorded or staged, packages and lock file put back"
else
	bad "somebody else commits motd between the apply's reading of the last commit and its moving the branch: exit 1, the message says so, their commit is the last one and holds motd only, nothing of the apply is recorded or staged, packages and lock file put back"
fi

# --- a restore that fails is reported (review of T05.11, finding 2) ---
if all "$out" "GITFAIL-SETUP=ok" "LOCKFAIL-RC=1" "LOCKFAIL-REFUSED: 1" "LOCKFAIL-NAMES-LOCK: 1" "LOCKFAIL-SAYS-AS-IT-WAS: 0" "LOCKFAIL-COMMITS: 20" \
	"LOCKFAIL-PACKAGES: as before" "LOCKFAIL-LOCK: left changed, tree in it: 1" "LOCKFAIL-STATUS-LINES: 2" "LOCKFAIL-STATUS:  M apk/world" "LOCKFAIL-STATUS:  M apk/world.lock" \
	"LOCKFAIL-CLEANED=0" "LOCKFAILCLEAN-COMMITS: 20" "LOCKFAILCLEAN-STATUS-LINES: 0" "END-RC=0" "END-UNCHANGED: yes" "END-APK-CALLS: 0"; then
	ok "a commit that fails and a lock file that cannot be put back (a directory where it is written through): exit 1, the message names /etc/apk/world.lock as left changed and does not say /etc is as it was; packages put back, no commit"
else
	bad "a commit that fails and a lock file that cannot be put back (a directory where it is written through): exit 1, the message names /etc/apk/world.lock as left changed and does not say /etc is as it was; packages put back, no commit"
fi

check "no generated secret in any captured output or serial log" [ "$leaked" -eq 0 ]

if [ "$fail" -eq 0 ]; then echo "apply.sh: all checks passed"; else echo "apply.sh: FAILURES above" >&2; fi
exit "$fail"
