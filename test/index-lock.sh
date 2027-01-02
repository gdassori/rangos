#!/bin/sh
# F94: `rang apply`, `ao` and `rang rollback` killed while they record their change in /etc.
# The next run brings git's index and the branch of /etc together again, and never touches
# the index lock of another git command.
#
# In a container, without a VM: the container's own /etc becomes the repository and its own
# apk installs, with the programs of out/bin. strace kills the program, SIGKILL, at the
# start of one chosen system call, which is then not carried out: first at the rename the
# finding is about, then at each system call that changes git's lock or the files next to
# it, one after the other. (cli/src/pkg/settle.rs has unit tests of the same states; the
# build container has no git to run them with.)
# shellcheck disable=SC2034  # some variables are read by eval in check
set -eu
if [ -z "${INDEX_LOCK_FIXTURE:-}" ]; then
	TESTDIR=$(cd "$(dirname "$0")" && pwd)
	ROOT=$(dirname "$TESTDIR")
	. "$ROOT/recipe.conf"
	bin=${BIN:-$ROOT/out/bin}
	[ -x "$bin/rang" ] && [ -x "$bin/ao" ] || { echo "index-lock.sh: no $bin/rang and ao: ./build.sh all" >&2; exit 2; }
	# shellcheck disable=SC2086  # DOCKER_ARGS: more words for docker, for a run by hand
	exec docker run --rm --cap-add SYS_PTRACE -e INDEX_LOCK_FIXTURE=1 -e PRODUCT_ID="$PRODUCT_ID" ${DOCKER_ARGS:-} \
		-v "$bin":/bins:ro -v "$TESTDIR/index-lock.sh":/index-lock.sh:ro \
		"alpine:${ALPINE_BRANCH#v}" sh /index-lock.sh
fi

# ---- in the container ----
[ -e /.dockerenv ] || { echo "this part runs only in its container" >&2; exit 2; }
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
check() { desc=$1; shift; if "$@"; then ok "$desc"; else bad "$desc"; sed 's/^/     | /' /tmp/log; git status --short | sed 's/^/     | /'; fi; }
says() { grep -qE -- "$1" /tmp/log; }

apk add -q git strace >/tmp/log 2>&1 || { cat /tmp/log; echo "FAIL - git and strace could not be installed"; exit 1; }
export HOME=/root LC_ALL=C GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
install -m 755 /bins/rang /bins/ao /usr/bin/
mkdir -p /usr/libexec/os && ln -s /usr/bin/ao /usr/libexec/os/ao-priv
cd /etc
printf '%s\n' /shadow /shadow- /machine-id /mtab /resolv.conf /hosts /hostname > .gitignore
/usr/libexec/os/ao-priv world-lock > apk/world.lock
git init -q -b main && git config user.name test && git config user.email test.invalid
git add -A && git commit -q -m install
G=/etc/.git

# killed <nth> <call,...> <command...>: runs it and kills it at the nth of these system calls
# on git's index lock and what stands next to it. rc is 137 when that point was reached.
killed() {
	nth=$1 calls=$2; shift 2
	rc=0
	strace -o /tmp/trace -P $G/index.lock -P $G/index.ao -P $G/index.ao.note -P $G/.index.ao.note.ao-tmp \
		-e trace="$calls" -e inject="$calls:error=EPERM:signal=KILL:when=$nth" "$@" >/tmp/log 2>&1 || rc=$?
}
moves=rename,renameat,renameat2
leftovers() { find $G -maxdepth 1 \( -name 'index.*' -o -name '.index.*' \); }
staged() { git --no-optional-locks diff --cached --name-only; }
settled() { [ -z "$(leftovers)" ] && [ -z "$(staged)" ] && [ -z "$(git --no-optional-locks status --porcelain)" ]; }
subject() { git log -1 --format=%s; }
half() { [ "$rc" = 137 ] && [ -e $G/index.lock ] && [ "$(subject)" = "$1" ] && [ -n "$(staged)" ]; }
# wants <package...>: these are the last lines of the world file, committed by hand.
wants() {
	grep -vxE 'figlet|tree' apk/world > /tmp/world || true
	for p in "$@"; do echo "$p" >> /tmp/world; done
	cat /tmp/world > apk/world
	git commit -q -m "test: the world file" apk/world
}

# --- the finding: killed between the move of the branch and the rename. ---
# The second rename on these paths; the first one puts the note in its place.
AT=2
wants tree
killed $AT $moves rang apply
check "rang apply, killed after the branch moved: git's lock is left, and /etc has staged changes" half "apply: 1 installed"
sha=$(git rev-parse --short HEAD)
rang apply >/tmp/log 2>&1 && rc=0 || rc=$?
check "the next rang apply completes that record, says so, and has nothing else to do" \
	eval '[ $rc = 0 ] && settled && [ "$(git rev-parse --short HEAD)" = "$sha" ] && says "stopped while it recorded its change in /etc as $sha \(apply: 1 installed\); that record is complete now" && says "nothing to do"'

killed $AT $moves ao --yes figlet
check "ao, killed at the same point" half "add: figlet"
ao rm --yes figlet >/tmp/log 2>&1 && rc=0 || rc=$?
check "the next ao completes that record and does what it was asked" \
	eval '[ $rc = 0 ] && settled && [ "$(git log -2 --format=%s | tr "\n" ,)" = "rm: figlet,add: figlet," ] && says "\(add: figlet\); that record is complete now"'

to=$(git rev-parse --short HEAD~1)
killed $AT $moves rang rollback "$to"
check "rang rollback, killed at the same point" half "rollback: to $to (add: figlet)"
sha=$(git rev-parse HEAD)
rang rollback "$to" >/tmp/log 2>&1 && rc=0 || rc=$?
check "the same rollback again completes that record, and has nothing else to do" \
	eval '[ $rc = 0 ] && settled && [ "$(git rev-parse HEAD)" = "$sha" ] && says "that record is complete now" && says "nothing to do"'

# --- the two others that record something: the commit of rang priv, and rang update. ---
wants tree
killed $AT $moves rang apply
echo "by hand" > motd
/usr/libexec/os/ao-priv etc-commit -- "a motd" >/tmp/log 2>&1 && rc=0 || rc=$?
check "the commit of rang priv completes that record first, and then makes its own" \
	eval '[ $rc = 0 ] && settled && [ "$(git log -2 --format=%s | tr "\n" ,)" = "a motd,apply: 1 removed," ] && says "that record is complete now"'
wants figlet tree
killed $AT $moves rang apply
sha=$(git rev-parse HEAD)
/usr/libexec/os/ao-priv update 00 >/tmp/log 2>&1 && rc=0 || rc=$?
check "rang update completes that record too, before it looks for anything" \
	eval '[ $rc = 1 ] && settled && [ "$(git rev-parse HEAD)" = "$sha" ] && says "that record is complete now" && says "not what was shown"'

# --- killed at the command that moves the branch: before it does, and while it runs on. ---
# /usr/sbin comes before /usr/bin on the path the programs give git. This stand-in kills the
# program that started it, then does what git does, after 2 s, or nothing.
if [ /usr/sbin -ef /usr/bin ] || [ -e /usr/sbin/git ]; then bad "no place for a stand-in for git"; fi
cat > /usr/sbin/git <<'WRAP'
#!/bin/sh
case " $* " in *" update-ref "*)
	if [ -e /tmp/not-moved ]; then rm /tmp/not-moved; kill -9 $PPID; exit 1; fi
	if [ -e /tmp/moves-late ]; then rm /tmp/moves-late; kill -9 $PPID; sleep 2; fi ;;
esac
exec /usr/bin/git "$@"
WRAP
chmod 755 /usr/sbin/git
for how in not-moved moves-late; do
	if [ $how = not-moved ]; then wants; else wants tree; fi
	base=$(git rev-parse HEAD)
	: > /tmp/$how
	rang apply >/tmp/log 2>&1 && rc=0 || rc=$?
	check "rang apply, killed when git is to move the branch ($how): it has not moved, and the lock is left" \
		eval '[ $rc = 137 ] && [ "$(git rev-parse HEAD)" = "$base" ] && [ -e $G/index.lock ]'
	rang apply >/tmp/log 2>&1 && rc=0 || rc=$?
	check "the next rang apply has it moved, once, and the record is complete ($how)" \
		eval '[ $rc = 0 ] && settled && [ "$(git rev-parse HEAD~1)" = "$base" ] && says "that record is complete now" && says "nothing to do"'
done

# --- a git that prepares an index and outlives the program: it goes on, late, when the next
# operation is at the same step, and its file is not the one of that operation. ---
cat > /usr/sbin/git <<'WRAP'
#!/bin/sh
case " $* " in *" update-index "*)
	case ${GIT_INDEX_FILE##*/} in "$(cat /tmp/late 2>/dev/null)".*)
		cat > /tmp/records.$$
		if [ ! -e /tmp/late-waits ]; then
			: > /tmp/late-waits
			kill -9 $PPID
			i=0; until [ -e /tmp/late-goes ] || [ $i -ge 600 ]; do i=$((i + 1)); sleep 0.1; done
			/usr/bin/git "$@" < /tmp/records.$$; echo "$? ${GIT_INDEX_FILE##*/}" > /tmp/late-ended
			exit
		fi
		if [ ! -e /tmp/late-goes ]; then
			: > /tmp/late-goes
			i=0; until [ -e /tmp/late-ended ] || [ $i -ge 600 ]; do i=$((i + 1)); sleep 0.1; done
			echo "${GIT_INDEX_FILE##*/}" > /tmp/next
		fi
		exec /usr/bin/git "$@" < /tmp/records.$$ ;;
	esac ;;
esac
exec /usr/bin/git "$@"
WRAP
chmod 755 /usr/sbin/git
for which in ao.index index.pending; do
	if grep -qx tree apk/world; then wants figlet; else wants tree; fi
	base=$(git rev-parse HEAD)
	echo $which > /tmp/late
	rang apply >/tmp/log 2>&1 && rc=0 || rc=$?
	check "rang apply, killed while its git writes $which: nothing is recorded, and that git is left" \
		eval '[ $rc = 137 ] && [ "$(git rev-parse HEAD)" = "$base" ] && [ -e /tmp/late-waits ] && [ ! -e /tmp/late-ended ]'
	rang apply --commit >/tmp/log 2>&1 && rc=0 || rc=$?
	echo "INFO the late git ended with: $(cat /tmp/late-ended); the next operation had $(cat /tmp/next)"
	check "the next one records its change whole, while the late git ends in the middle of it ($which)" \
		eval '[ $rc = 0 ] && [ -e /tmp/late-ended ] && [ "$(git rev-parse HEAD~1)" = "$base" ] && [ -z "$(staged)" ] && [ -z "$(git --no-optional-locks status --porcelain)" ] && [ "$(git ls-tree -r --name-only HEAD | wc -l)" = "$(git ls-tree -r --name-only HEAD~1 | wc -l)" ]'
	rm -f /tmp/late /tmp/late-* /tmp/next /tmp/records.*
	rang apply >/tmp/log 2>&1 && rc=0 || rc=$?
	check "what that git left is gone after the next one ($which)" \
		eval '[ $rc = 0 ] && settled && says "nothing to do" && [ -z "$(ls "/run/$PRODUCT_ID" | grep "^ao.index")" ]'
done
rm /usr/sbin/git

# --- HEAD was switched, to another branch at the same commit, while git's lock was left. ---
for switched in branch detached; do
	if grep -qx tree apk/world; then wants figlet; else wants tree; fi
	killed $AT $moves rang apply
	sha=$(git rev-parse HEAD)
	if [ $switched = branch ]; then git branch other; git symbolic-ref HEAD refs/heads/other; else git update-ref --no-deref HEAD "$sha"; fi
	was=$(git show-ref --head; leftovers | sort; sha256sum $G/index)
	rang apply >/tmp/log 2>&1 && rc=0 || rc=$?
	check "HEAD is another one now ($switched), at the same commit: refused, nothing is touched, and what to type is said" \
		eval '[ $rc = 1 ] && [ "$(git show-ref --head; leftovers | sort; sha256sum $G/index)" = "$was" ] && says "on the branch main, and /etc is on (the branch other|no branch \(a detached HEAD\)) now: .*; nothing was changed"'
	typed=$(sed -n 's/.* as root: \(git -C .*\), and run this again\. .*/\1/p' /tmp/log)
	sh -c "$typed" >/tmp/log 2>&1 || true
	rang apply >/tmp/log 2>&1 && rc=0 || rc=$?
	check "that command, typed, and the record is completed on its branch ($switched)" \
		eval '[ $rc = 0 ] && settled && [ "$(git symbolic-ref HEAD) $(git rev-parse HEAD)" = "refs/heads/main $sha" ] && says "that record is complete now"'
	git branch -q -D other 2>/dev/null || true
done

# --- staged work of somebody is kept: it is in the index that takes its place. ---
wants figlet
mkdir /tmp/bin
cat > /tmp/bin/apk <<'WRAP'
#!/bin/sh
/sbin/apk "$@"; rc=$?
case " $* " in *" add "*) echo theirs > /etc/motd; git -C /etc add motd ;; esac
exit $rc
WRAP
chmod 755 /tmp/bin/apk
killed $AT $moves env PATH="/tmp/bin:$PATH" rang apply
rang apply >/tmp/log 2>&1 && rc=0 || rc=$?
check "what somebody staged while the killed one ran is staged still, and only that" \
	eval '[ $rc = 1 ] && [ "$(staged)" = motd ] && [ -z "$(leftovers)" ] && [ "$(git show :motd)" = theirs ] && says "that record is complete now"'
git restore --staged motd && git checkout -q -- motd

# --- a repository that cannot be read: each verb says what that means for it, not git's words
# about what a stopped operation left; and that is still there when it can be read again. ---
wants figlet tree
killed $AT $moves rang apply
before=$(leftovers | sort)
mkdir -p "/var/lib/$PRODUCT_ID/try" && : > "/var/lib/$PRODUCT_ID/try/figlet"
mv $G/objects /tmp/objects
said=""
unread() {
	want=$1; shift
	"$@" >/tmp/log 2>&1 && rc=0 || rc=$?
	[ $rc = 1 ] && [ "$(tail -n 1 /tmp/log)" = "$want" ] || said="$said [$*: $rc, $(tail -n 1 /tmp/log)]"
}
unusable="/etc is not a usable git repository (git -C /etc status); nothing was changed"
unread "ao: $unusable" ao --yes mksh
unread "ao: $unusable" ao try --yes mksh
unread "ao: $unusable" ao rm --yes tree
unread "rang apply: $unusable" rang apply
unread "rang rollback: git log: fatal: not a git repository (or any of the parent directories): .git; nothing was changed" rang rollback "$to"
unread "ao: cannot read the package record of /etc (git ls-tree: fatal: not a git repository (or any of the parent directories): .git); nothing was removed and the try records are kept" /usr/libexec/os/ao-priv gc
kept=$(ls "/var/lib/$PRODUCT_ID/try")
mv /tmp/objects $G/objects; rm "/var/lib/$PRODUCT_ID/try/figlet"
echo "$said" >/tmp/log
check "/etc/.git cannot be read: ao, ao try, ao rm, rang apply, rang rollback and the cleanup after a try say what they always said" \
	eval '[ -z "$said" ] && [ "$kept" = figlet ] && [ "$(leftovers | sort)" = "$before" ]'
rang apply >/tmp/log 2>&1 && rc=0 || rc=$?
check "when it can be read again the record is completed" eval '[ $rc = 0 ] && settled && says "that record is complete now"'

# --- the lock of another git, and what cannot be told. ---
wants tree
killed $AT $moves rang apply
rm $G/index.lock; : > $G/index.lock
index=$(sha256sum $G/index); inode=$(stat -c %i $G/index.lock)
rang apply >/tmp/log 2>&1 && rc=0 || rc=$?
check "ours was removed, and the lock there is another git's: refused, neither it nor the index is touched, and what to type is said" \
	eval '[ $rc = 1 ] && [ "$(stat -c %i $G/index.lock)" = "$inode" ] && [ "$(sha256sum $G/index)" = "$index" ] && says "If nobody staged them, as root: git --literal-pathspecs -C /etc restore --staged -- /etc/.*; nothing was changed"'
cp /tmp/log /tmp/refused
rang generations >/tmp/log 2>&1 && rc=0 || rc=$?
check "rang generations shows its list there, says the same and is no success" \
	eval '[ $rc = 1 ] && [ "$(stat -c %i $G/index.lock)" = "$inode" ] && [ "$(sha256sum $G/index)" = "$index" ] && says "^rang generations: an operation was stopped" && says "$(git rev-parse --short=7 HEAD)"'
cp /tmp/refused /tmp/log
rm $G/index.lock
typed=$(sed -n 's/.*as root: \(git --literal-pathspecs -C .*\); nothing was changed$/\1/p' /tmp/log)
sh -c "$typed" >/tmp/log 2>&1 || true
rang apply >/tmp/log 2>&1 && rc=0 || rc=$?
check "that command, typed, settles it" eval '[ $rc = 0 ] && settled && says "nothing to do"'
: > $G/index.lock
rang apply >/tmp/log 2>&1 && rc=0 || rc=$?
check "a lock with nothing of ours next to it: named and left, as before" eval '[ $rc = 1 ] && [ -e $G/index.lock ] && says "index.lock exists: another git command"'
rm $G/index.lock

# --- every other point: whatever was reached, the next run ends with git in order. ---
# strace counts each kind of system call by itself.
kills=0 moved=0 unready=0 wrong=
for call in open link linkat unlink write fsync fchmod $(echo $moves | tr , ' '); do
	nth=0
	while :; do
		nth=$((nth + 1))
		if grep -qx tree apk/world; then wants figlet; else wants tree; fi
		base=$(git rev-parse HEAD)
		killed $nth $call rang apply
		[ "$rc" = 137 ] || break
		kills=$((kills + 1))
		at="$call $nth ($(grep -vE '^(---|\+\+\+)' /tmp/trace | tail -n1 | cut -c1-70))"
		rang apply >/tmp/log 2>&1 && rc=0 || rc=$?
		[ -z "$(leftovers)" ] && [ -z "$(staged)" ] || wrong="$wrong; $at: not in order"
		if [ "$(git rev-parse HEAD)" != "$base" ] && [ "$(git rev-parse HEAD~1)" = "$base" ] && settled; then
			[ "$rc" = 0 ] || wrong="$wrong; $at: recorded, status $rc"
			moved=$((moved + 1))
		else
			# Killed before the record was ready: the packages are changed, and the world file
			# or its lock file is written and not committed. rang apply says so, as it does for
			# an edit by hand, and its --commit records them.
			[ "$rc" = 1 ] && says "has uncommitted changes .* rang apply --commit records" || wrong="$wrong; $at: not recorded, status $rc"
			rang apply --commit >/tmp/log2 2>&1 && settled || wrong="$wrong; $at: rang apply --commit: $(tail -n1 /tmp/log2)"
			unready=$((unready + 1))
		fi
		echo "INFO killed at $at: $(sed -n 's/^ao: //p' /tmp/log | head -n1 | cut -c1-100)"
	done
	# Not killed: this one has gone through, whatever it does with these files.
	[ "$rc" = 0 ] && settled || wrong="$wrong; $call $nth: status $rc, not killed"
done
echo "INFO killed at $kills system calls: $unready before the record was ready, $moved at or after that, or before anything was done"
printf '%s\n' "$wrong" > /tmp/log
check "killed at each system call that changes git's lock or what is next to it: no lock is left, nothing is staged, and a record that was ready is made" \
	eval '[ -z "$wrong" ] && [ $moved -ge 5 ] && [ $unready -ge 5 ]'
git fsck --strict >/tmp/log 2>&1 && rc=0 || rc=$?
check "git fsck" [ "$rc" = 0 ]

if [ "$fail" -eq 0 ]; then echo "index-lock.sh: all checks passed"; else echo "index-lock.sh: FAILURES above" >&2; fi
exit "$fail"
