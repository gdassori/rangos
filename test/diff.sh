#!/bin/sh
# T05.13 end-to-end: `rang diff` on an installed disk (ruling 1.32, X22 of
# plan/design/00-cross-area.md).
#
#   1. test/mkinstalled.sh builds a disk through `installer run` (DOAS=1: plus a test-only
#      doas rule, so that the logged-in user can make each drift as root);
#   2. one boot, with a network interface (a few small packages are installed). For each
#      kind of drift: what `rang diff` prints, its exit status, its JSON, and what `rang
#      apply` does about the same drift, so that the two cannot say different things. The
#      clean system is looked at without a network, and everything rang diff reads, or could
#      write next to, is compared before and after. The user changes their password with
#      `passwd`, ao installs a package that adds an account, SSH host keys are made: none of
#      that is drift, and no commit and no object of the /etc repository holds any of it;
#   3. a second boot: the user logs in with the new password, and nothing differs.
#
# The Done-check of T05.13 is checked clause by clause; those lines start "Done-check".
#
# Secrets (F30) are only ever in mode-600 files under out/test; exit codes and values
# inside the guest are printed as distinct tags, each on its own line, and matched as whole
# lines (F29), as in test/apply.sh.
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
# line <text> <whole line>; rline <text> <ERE for a whole line>
line() { printf '%s\n' "$1" | grep -qxF -- "$2"; }
rline() { printf '%s\n' "$1" | grep -qxE -- "$2"; }
# none <text> <ERE>: no line matches.
none() { ! printf '%s\n' "$1" | grep -qE -- "$2"; }
# all <text> <whole line>...: every one of the lines is there.
all() { a_text=$1; shift; for a_line in "$@"; do line "$a_text" "$a_line" || return 1; done; }

mkdir -p "$ROOT/out/test"
img="$ROOT/out/test/diff-disk.img"
passf="$ROOT/out/test/diff.pass"
userpassf="$ROOT/out/test/diff.userpass"
newpassf="$ROOT/out/test/diff.newpass"
patterns="$ROOT/out/test/diff.patterns"
cleanup() { rm -f "$img" "$passf" "$userpassf" "$newpassf" "$patterns"; }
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
# The password the user changes to, made the way mkinstalled.sh makes the first one.
(umask 077 && head -c 32 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 24 > "$newpassf")
if [ -s "$passf" ] && [ -s "$userpassf" ] && [ -s "$newpassf" ]; then
	(
		umask 077
		for f in "$passf" "$userpassf" "$newpassf"; do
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
	echo "diff.sh: no installed disk, nothing to test" >&2
	exit 1
fi

export PASSPHRASE_FILE=$passf
export LOGIN_USER=$DEFAULT_USER
export LOGIN_PASS_FILE=$userpassf

# --- 2. the first boot. What the user types, and between those commands blocks run by root
# (`doas sh -s`, the test-only rule; the password is typed by qemu.py). The first block
# writes the helpers the later ones read (lib.sh, in a root-only directory on /run). ---
script=$(cat <<'GUEST'
echo "WHOAMI: $(id -un) $(id -u)"
i=0
until ip -4 addr show eth0 2>/dev/null | grep -q 'inet ' || [ "$i" -ge 30 ]; do i=$((i + 1)); sleep 1; done
echo "NET-ADDR: [$(ip -4 addr show eth0 2>/dev/null | awk '/inet / {print $2}')]"

# A. What the installer left; the test's own files become a commit; the clean system.
doas sh -s <<'ROOTSH'
mkdir -p /run/diff-test && chmod 700 /run/diff-test
cat > /run/diff-test/lib.sh <<'LIB'
export HOME=/root GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
T=/run/diff-test
g() { /usr/bin/git -C /etc "$@"; }
# d <TAG>: rang diff, its status, its sections, its lines and its JSON line.
d() {
	rang diff >$T/out 2>$T/err; echo "$1-RC=$?"
	echo "$1-SECTIONS: [$(grep '^[a-z]' $T/out | cut -d: -f1 | tr '\n' ' ')]"
	sed "s/^/$1-OUT: /" $T/out
	sed "s/^/$1-ERR: /" $T/err
	rang diff --json >$T/json 2>/dev/null; echo "$1-JSON-RC=$?"
	sed "s/^/$1-JSON: /" $T/json
	cat $T/out $T/err $T/json >> $T/all
}
# a <TAG> [--commit]: rang apply on the same system.
a() {
	tag=$1; shift
	rang apply "$@" >$T/a.out 2>&1; echo "$tag-APPLY-RC=$?"
	grep '^rang apply' $T/a.out | tail -n 1 | sed "s/^/$tag-APPLY: /"
}
# Every file and directory rang diff looks at or could write next to: size and both times.
snapshot() {
	find /etc /lib/apk /usr/lib/apk /usr/bin /usr/libexec /var/lib /var/cache /var/log/apk.log /run/@ID@ /tmp /root -xdev -exec stat -c '%n %s %Y %Z %i' {} + 2>/dev/null | LC_ALL=C sort
}
# The password hashes shadow and its backup hold now, added to those seen before.
hashes() { cat /etc/shadow /etc/shadow- 2>/dev/null | cut -d: -f2 | awk 'length > 8' >> $T/hashes; }
objects() { g cat-file --batch-all-objects --batch; }
# The files of X22 in the whole tree of the last commit, whichever commit brought them in.
tree_x22() { g ls-tree -r --name-only HEAD | grep -xE "$X22" | tr '\n' ' '; }
# What is on the disk under /etc, its repository left out: names, sizes, times, inodes. Not
# /etc itself, whose time changes when a new repository takes the place of the old one.
etc_files() { find /etc -mindepth 1 -path /etc/.git -prune -o -exec stat -c '%n %s %Y %Z %i %a %U:%G' {} + | LC_ALL=C sort; }
# The system before and after something that has to change nothing.
state() { g rev-parse HEAD; g status --porcelain; /sbin/apk info -v 2>/dev/null | LC_ALL=C sort; cat /etc/apk/world; etc_files; }
# ms <command...>: how many milliseconds one of ten runs of it takes.
ms() { t0=$(cut -d' ' -f1 /proc/uptime | tr -d .); for r in 1 2 3 4 5 6 7 8 9 10; do "$@" >/dev/null 2>&1; done; t1=$(cut -d' ' -f1 /proc/uptime | tr -d .); echo $((t1 - t0)); }
# The files of X22 (plan/design/00-cross-area.md), as a pattern for a whole line.
X22='g?shadow[-+]?|machine-id|ssh/ssh_host_.*|dropbear/.*_host_key|NetworkManager/system-connections/.*|iwd/.*\.(psk|8021x)|cryptsetup-keys\.d/.*|[^/]*/secrets/.*'
LIB
. /run/diff-test/lib.sh
: > $T/all
hashes

echo "GITIGNORE-FILE: $(stat -c '%a %U:%G' /etc/.gitignore)"
echo "GITIGNORE-COMMITTED: $(g show HEAD:.gitignore | cmp -s - /etc/.gitignore && echo same || echo differs)"
echo "GITIGNORE-ENTRIES: [$(grep '^/' /etc/.gitignore | tr '\n' ' ')]"
mkdir -p /etc/@ID@/secrets
echo x > /etc/@ID@/secrets/diff-test; echo "GITIGNORE-SECRETS-DIR: [$(g check-ignore /etc/@ID@/secrets/diff-test)]"
rm /etc/@ID@/secrets/diff-test
rmdir /etc/@ID@/secrets 2>/dev/null; rmdir /etc/@ID@ 2>/dev/null
echo "GITIGNORE-NOT-COVERED: [$(for f in shadow shadow- shadow+ gshadow gshadow- gshadow+ machine-id ssh/ssh_host_ed25519_key ssh/ssh_host_rsa_key.pub \
	dropbear/dropbear_ed25519_host_key NetworkManager/system-connections/x.nmconnection iwd/x.psk iwd/x.8021x cryptsetup-keys.d/x.key; do
	g check-ignore -q --no-index "$f" || printf '%s ' "$f"
done)]"
echo "GITIGNORE-KEEPS: [$(for f in passwd passwd- group fstab hostname ssh/sshd_config NetworkManager/NetworkManager.conf iwd/main.conf; do
	g check-ignore -q --no-index "$f" && printf '%s ' "$f"
done)]"
echo "INSTALLED-ACCOUNTS: shadow $(ls /etc/shadow | grep -c .), machine id $(grep -cxE '[0-9a-f]{32}' /etc/machine-id), commits $(g rev-list --all --count), objects with that id $(objects | grep -cxF -f /etc/machine-id), in the first commit [$(g ls-tree -r --name-only HEAD | grep -xE "$X22" | tr '\n' ' ')]"

d BASE
g add -A && g commit -q -m 'test: scaffolding'; echo "SCAFFOLD-RC=$?"

[ -e /run/@ID@/ao.lock ] && echo "INFO the lock file of ao is there" || echo "INFO there is no lock file of ao"
snapshot > $T/snap.a
unshare -n rang diff >$T/out 2>$T/err; echo "CLEAN-RC=$?"
echo "CLEAN-BYTES: stdout $(wc -c < $T/out), stderr $(wc -c < $T/err)"
sed 's/^/CLEAN-OUT: /' $T/out $T/err
unshare -n rang diff --json 2>&1 | sed 's/^/CLEAN-JSON: /'
snapshot > $T/snap.b
echo "CLEAN-LOOKED-AT: $(if [ "$(wc -l < $T/snap.a)" -gt 1000 ]; then echo enough; else wc -l < $T/snap.a; fi)"
if cmp -s $T/snap.a $T/snap.b; then echo "CLEAN-UNCHANGED: yes"; else echo "CLEAN-UNCHANGED: no"; diff $T/snap.a $T/snap.b | head -20; fi
a CLEAN
ROOTSH
echo "A-RC=$?"

# The user: nothing found, and never "no drift" for what only root may read.
rang diff >/tmp/u.out 2>/tmp/u.err; echo "USER-RC=$?"
echo "USER-BYTES: stdout $(wc -c < /tmp/u.out)"
sed 's/^/USER-ERR: /' /tmp/u.err
rang diff --json 2>/dev/null | sed 's/^/USER-JSON: /'
rang diff --bogus; echo "USER-FLAG-RC=$?"
doas /usr/libexec/os/ao-priv diff; echo "USER-ROOT-RC=$?"

# The user changes their password (qemu.py types it at the prompts of passwd). Then ao
# installs a package whose script adds an account, and one that makes SSH host keys. The
# machine id is there since the install (the script of dbus made it, T08.1).
passwd; echo "PASSWD-CMD-RC=$?"
doas sh -s <<'ROOTSH'
. /run/diff-test/lib.sh
cp $T/hashes $T/hashes.old; hashes
echo "PASSWD-HASHES: new ones $(($(sort -u $T/hashes | grep -c .) - $(sort -u $T/hashes.old | grep -c .)))"
d PASSWD
a PASSWD

ao add --yes dnsmasq </dev/null >$T/add.log 2>&1; echo "AO-DNSMASQ-RC=$?"
hashes
files=$(g show --format= --name-only HEAD)
echo "ACCOUNT-ON-DISK: passwd $(grep -c '^dnsmasq:' /etc/passwd), group $(grep -c '^dnsmasq:' /etc/group), shadow $(grep -c '^dnsmasq:' /etc/shadow), machine id $(grep -cxE '[0-9a-f]{32}' /etc/machine-id)"
echo "ACCOUNT-IN-COMMIT: passwd $(echo "$files" | grep -cx passwd), group $(echo "$files" | grep -cx group), X22 in its tree [$(tree_x22)]"
d ACCOUNT
a ACCOUNT

ao add --yes openssh-keygen </dev/null >$T/add.log 2>&1; echo "AO-KEYGEN-RC=$?"
mkdir -p /etc/ssh; ssh-keygen -A >/dev/null 2>&1
echo "HOSTKEYS-MADE: $(ls /etc/ssh/ssh_host_*_key | grep -c .), public $(ls /etc/ssh/ssh_host_*_key.pub | grep -c .)"
d HOSTKEYS
a HOSTKEYS
rm -f /etc/ssh/ssh_host_*

# Everything the repository ever held, before the mistakes the test makes on purpose below.
echo "EVER: [$(g log --all --format= --name-only | grep -xE "$X22" | tr '\n' ' ')], passwd $(g log --all --format= --name-only | grep -cx passwd)"
echo "OBJECTS: lines with a hash $(objects | grep -cF -f $T/hashes), with a machine id $(objects | grep -cxF -f /etc/machine-id), lines of passwd $(objects | grep -c '^@USER@:x:')"
echo "GITDIR: $(stat -c '%a %U:%G' /etc/.git), open to others $(find /etc/.git -exec stat -c %a {} + | grep -vc '00$')"
ROOTSH
echo "P-RC=$?"

# B. One drift of each kind, and what `rang apply` does about the same one.
doas sh -s <<'ROOTSH'
. /run/diff-test/lib.sh
# (a) an uncommitted edit of /etc
echo '# a line the test added' >> /etc/motd
d ETC
a ETC
echo x > /etc/diff-test-new; g add diff-test-new
d ETCSTAGED
a ETCSTAGED
g rm -q --cached diff-test-new; rm /etc/diff-test-new
g checkout -q -- motd

# (b) a package added with plain apk
/sbin/apk add tree >$T/apk.out 2>&1; echo "APKADD-RC=$?"
tree_version=$(/sbin/apk list -I tree 2>/dev/null | sed 's/^tree-\([^ ]*\) .*/\1/')
rang diff | grep -qxF "  added     tree $tree_version" && echo "PKG-VERSION: apk's"
d PKG
a PKG
a PKGCOMMIT --commit
d PKGAFTER
# a world file edited and committed by hand: /etc is clean, the packages are not the world's
sed -i '/^tree$/d' /etc/apk/world; g commit -q -m 'test: tree out of the world file' -- apk/world
d WORLD
a WORLD
d WORLDAFTER
echo "WORLD-TREE: [$(/sbin/apk info -e tree)]"

# (c) files of packages under /usr
cp -p /usr/bin/lddtree $T/lddtree; cp -p /usr/bin/efi-mkuki $T/efi-mkuki
echo '# a line the test added' >> /usr/bin/lddtree
d USR
a USR
rm /usr/bin/efi-mkuki
d USRGONE
ROOTSH
echo "B-RC=$?"

rang diff >/tmp/u.out 2>/tmp/u.err; echo "USERDRIFT-RC=$?"
sed 's/^/USERDRIFT-OUT: /' /tmp/u.out
echo "USERDRIFT-SAYS-NOT-LOOKED-AT: $(grep -c '^rang diff: not looked at: etc: ' /tmp/u.err)"

# C. Secrets; a try; a lock file that cannot be read; and the system as it was.
doas sh -s <<'ROOTSH'
. /run/diff-test/lib.sh
cp -p $T/lddtree /usr/bin/lddtree; cp -p $T/efi-mkuki /usr/bin/efi-mkuki
d RESTORED

cp -p /etc/shadow $T/shadow
echo 'difftest:!DIFF-TEST-SECRET:20000:0:99999:7:::' >> /etc/shadow
d SHADOWEDIT
g add shadow >/dev/null 2>&1; echo "SHADOW-GIT-ADD-RC=$?"
g add -f shadow
d SHADOW
a SHADOW
g reset -q -- shadow; cat $T/shadow > /etc/shadow; rm $T/shadow

sed -i '/ssh_host/d' /etc/.gitignore
echo DIFF-TEST-SECRET > /etc/ssh/ssh_host_ed25519_key; chmod 600 /etc/ssh/ssh_host_ed25519_key
d KEYNEW
a KEYNEW
g checkout -q -- .gitignore
d KEYIGNORED
g add -f ssh/ssh_host_ed25519_key
d KEY
a KEY
g commit -q -m 'test: a key committed by mistake' -- ssh/ssh_host_ed25519_key
d KEYIN
g reset -q --hard HEAD~1
d KEYOUT

# A repository as an older installer made it: the last commit holds shadow and the machine
# id. What makes a commit refuses, before anything is changed; what makes none goes on.
g add -f shadow machine-id; g commit -q -m 'test: shadow and the machine id committed by mistake'
hashes
d TRACKED
state > $T/state.a
ao add --yes lighttpd </dev/null >$T/add.log 2>&1; echo "TRACKEDADD-RC=$?"
grep '^ao: the last commit' $T/add.log | sed 's/^/TRACKEDADD-SAYS: /'
ao rm --yes dnsmasq </dev/null >$T/add.log 2>&1; echo "TRACKEDRM-RC=$?"
grep '^ao: the last commit' $T/add.log | sed 's/^/TRACKEDRM-SAYS: /'
a TRACKED
state > $T/state.b
if cmp -s $T/state.a $T/state.b; then echo "TRACKED-UNCHANGED: yes"; else echo "TRACKED-UNCHANGED: no"; diff $T/state.a $T/state.b | head -20; fi
echo "TRACKED-TREE: [$(tree_x22)]"
ao try --yes jq </dev/null >$T/try.log 2>&1; echo "TRACKEDTRY-RC=$?"
ao try --promote --yes jq </dev/null >$T/add.log 2>&1; echo "TRACKEDPROMOTE-RC=$?"
grep '^ao: the last commit' $T/add.log | sed 's/^/TRACKEDPROMOTE-SAYS: /'
rc-service os-try-gc start >/dev/null 2>&1; echo "TRACKEDGC-RC=$? [$(/sbin/apk info -e jq)]"

# The remedy that was named: the files stay, ao works again and the whole tree of its
# commit is clean. The older commit still holds them, and rang diff says so.
etc_files > $T/etc.a
g rm -q --cached shadow machine-id; g commit -q -m 'test: taken out again'
etc_files > $T/etc.b; cmp $T/etc.a $T/etc.b && [ "$(wc -l < $T/etc.a)" -gt 100 ] && echo "REMEDY-FILES: untouched"
d REMEDY
a REMEDY
ao add --yes lighttpd </dev/null >$T/add.log 2>&1; echo "AO-LIGHTTPD-RC=$?"
echo "AO-LIGHTTPD-TREE: X22 [$(tree_x22)], lighttpd in passwd $(g show HEAD:passwd | grep -c '^lighttpd:'), shadow on disk $(grep -c '^lighttpd:' /etc/shadow)"
echo "OLDER-OBJECTS: $([ "$(objects | grep -cF -f $T/hashes)" -gt 0 ] && echo 'a hash is there' || echo none)"

# A fresh history, by the commands of the manual page, as it prints them.
rang --man | sed -n '/^\.SH SECRETS IN THE HISTORY$/,/^\.SH BACKUP$/p' | sed -n '/^\.nf$/,/^\.fi$/p' | sed -e '/^\./d' -e 's/\\-/-/g' > $T/fresh.sh
sed 's/^/FRESH-CMD: /' $T/fresh.sh
etc_files > $T/etc.a
sh -e $T/fresh.sh > $T/fresh.out 2>&1; echo "FRESH-SH-RC=$?"
sed 's/^/FRESH-SAID: /' $T/fresh.out
etc_files > $T/etc.b; cmp $T/etc.a $T/etc.b && [ "$(wc -l < $T/etc.a)" -gt 100 ] && echo "FRESH-FILES: untouched"
hashes
echo "FRESH-REPO: commits $(g rev-list --all --count), X22 [$(tree_x22)], lines with a hash $(objects | grep -cF -f $T/hashes), with a machine id $(objects | grep -cxF -f /etc/machine-id), lines of passwd $(objects | grep -c '^@USER@:x:')"
echo "FRESH-GITDIR: $(stat -c '%a %U:%G' /etc/.git), open to others $(find /etc/.git -exec stat -c %a {} + | grep -vc '00$'), the old one $(ls -d /root/etc.git.old 2>/dev/null | grep -c .)"
d FRESH
a FRESH
ao rm --yes lighttpd </dev/null >$T/add.log 2>&1; echo "AO-FRESHRM-RC=$? commits $(g rev-list --all --count), by $(g log -1 --format=%an)"
d FRESHRM

ao try --yes jq </dev/null >$T/try.log 2>&1; echo "AO-TRY-RC=$?"
echo "TRY-INSTALLED: [$(/sbin/apk info -e jq)]"
d TRY
a TRY
rc-service os-try-gc start >/dev/null 2>&1; echo "GC-RC=$?"

sed -i '3s/=/ /' /etc/apk/world.lock
g commit -q -m 'test: a lock file that is none' -- apk/world.lock
d LOCK
a LOCK
g reset -q --hard HEAD~1

d END
a END

# What the look through all generations costs: rang diff with the few there are, and with
# 500 more.
few=$(ms rang diff); n=$(g rev-list --all --count)
i=0; while [ $i -lt 500 ]; do i=$((i + 1)); echo "generation $i" >> /etc/motd; g commit -q -m "test: $i" -- motd; done
many=$(ms rang diff)
look=$(ms g log --all --full-history -m --root --format= --name-only -z --no-renames -- shadow shadow- shadow+ gshadow gshadow- gshadow+ machine-id ssh dropbear NetworkManager/system-connections iwd cryptsetup-keys.d @ID@/secrets)
echo "INFO rang diff takes $few ms with $n generations, $many ms with $(g rev-list --all --count); the look through those alone $look ms"
echo "HISTORY-GENERATIONS: 500 more $([ "$(g rev-list --all --count)" -eq $((n + 500)) ] && echo yes || echo no)"
echo "HISTORY-COST: $([ $((many - few)) -lt 500 ] && echo 'under half a second' || echo "$((many - few)) ms")"
g reset -q --hard HEAD~500
echo "SECRETS-PRINTED: $(grep -c DIFF-TEST-SECRET $T/all) of the test's, $(hashes; [ -s $T/hashes ] && grep -cF -f $T/hashes $T/all) of the account's"
rm -f $T/hashes
ROOTSH
echo "C-RC=$?"
rm -f /tmp/u.out /tmp/u.err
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
export NEW_PASS_FILE=$newpassf
set +e
out=$(qemu_py "$img" diskboot "$(guest "$script")")
rc=$?
set -e
scan "$out"
echo "$out"

# --- 3. the second boot, with the password the user chose. ---
script2=$(cat <<'GUEST'
echo "BOOT2-WHOAMI: $(id -un) $(id -u)"
doas /usr/libexec/os/ao-priv diff >/tmp/b2.out 2>&1; echo "BOOT2-DIFF-RC=$?"
sed 's/^/BOOT2-DIFF: /' /tmp/b2.out; rm -f /tmp/b2.out
echo "BOOT2-MACHINE-ID: $(grep -cxE '[0-9a-f]{32}' /etc/machine-id)"
GUEST
)
unset NET NEW_PASS_FILE
export LOGIN_PASS_FILE=$newpassf
set +e
out2=$(qemu_py "$img" diskboot "$(guest "$script2")")
rc2=$?
set -e
scan "$out2"
echo "$out2"

NOTHING="rang apply: nothing to do: the installed packages are the ones /etc/apk/world and /etc/apk/world.lock record"
NOPKG='"packages":{"added":[],"removed":[],"changed":[],"world_added":[],"world_removed":[]}'
CLEAN_JSON="{\"verb\":\"diff\",\"clean\":true,\"complete\":true,\"secrets\":[],\"etc\":[],$NOPKG,\"files\":[],\"unchecked\":[]}"
# clean <TAG>: nothing printed, exit 0, and the JSON of a system where nothing differs.
clean() { all "$out" "$1-RC=0" "$1-SECTIONS: []" "$1-JSON-RC=0" "$1-JSON: $CLEAN_JSON" && none "$out" "^$1-(OUT|ERR): "; }

if [ "$rc" -eq 0 ] && all "$out" "WHOAMI: $DEFAULT_USER 1000" "SYNCED=0" "A-RC=0" "P-RC=0" "B-RC=0" "C-RC=0" &&
	rline "$out" 'NET-ADDR: \[[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+/[0-9]+\]'; then
	ok "the installed disk boots with a network interface, $DEFAULT_USER logs in, every root block ran"
else
	bad "the installed disk boots with a network interface, $DEFAULT_USER logs in, every root block ran"
fi

# --- the clean system ---
if all "$out" "BASE-RC=1" "BASE-SECTIONS: [etc ]" "BASE-OUT:   new       /etc/doas.d/20-wheel.conf" "BASE-OUT:   new       /etc/local.d/report.start" &&
	[ "$(printf '%s\n' "$out" | grep -c '^BASE-OUT: ')" -eq 3 ]; then
	ok "as installed: the only drift is the two files the test itself put into /etc"
else
	bad "as installed: the only drift is the two files the test itself put into /etc"
fi
if all "$out" "SCAFFOLD-RC=0" "CLEAN-RC=0" "CLEAN-BYTES: stdout 0, stderr 0" "CLEAN-JSON: $CLEAN_JSON"; then
	ok "Done-check 1: a clean system prints nothing and exits 0 (run without a network)"
else
	bad "Done-check 1: a clean system prints nothing and exits 0 (run without a network)"
fi
if all "$out" "CLEAN-LOOKED-AT: enough" "CLEAN-UNCHANGED: yes"; then
	ok "rang diff changes nothing: every file and directory of /etc (its repository too), of apk's database, cache and log, of /usr/bin, /var/lib, /run, /tmp and /root has the size and the times it had"
else
	bad "rang diff changes nothing: every file and directory of /etc (its repository too), of apk's database, cache and log, of /usr/bin, /var/lib, /run, /tmp and /root has the size and the times it had"
fi
if all "$out" "CLEAN-APPLY-RC=0" "CLEAN-APPLY: $NOTHING"; then
	ok "the same clean system: rang apply has nothing to do"
else
	bad "the same clean system: rang apply has nothing to do"
fi

# --- an ordinary user ---
if all "$out" "USER-RC=4" "USER-BYTES: stdout 0" \
	"USER-ERR: rang diff: not looked at: etc: only root may read its repository, /etc/.git" \
	"USER-ERR: rang diff: not looked at: secrets: only root may read its repository, /etc/.git" \
	"USER-ERR: rang diff: root sees all of it: doas /usr/libexec/os/ao-priv diff" &&
	rline "$out" 'USER-JSON: \{"verb":"diff","clean":false,"complete":false,"secrets":null,"etc":null,"packages":\{.*\},"files":\[\],"unchecked":\[.*\]\}'; then
	ok "the clean system, for $DEFAULT_USER: exit 4, not 0; what only root may read is named as not looked at, and is null in the JSON"
else
	bad "the clean system, for $DEFAULT_USER: exit 4, not 0; what only root may read is named as not looked at, and is null in the JSON"
fi
check "$DEFAULT_USER gets root's answer through the installer's doas rule (ao-priv diff): exit 0" line "$out" "USER-ROOT-RC=0"
check "an unknown flag is a usage error: exit 2" all "$out" "rang diff: unknown flag: --bogus" "USER-FLAG-RC=2"
if all "$out" "USERDRIFT-RC=1" "USERDRIFT-OUT:   modified  /usr/bin/lddtree" "USERDRIFT-OUT:   missing   /usr/bin/efi-mkuki" "USERDRIFT-SAYS-NOT-LOOKED-AT: 1" &&
	[ "$(printf '%s\n' "$out" | grep -c '^USERDRIFT-OUT: ')" -eq 3 ]; then
	ok "changed files under /usr, for $DEFAULT_USER: reported, exit 1, and still said what was not looked at"
else
	bad "changed files under /usr, for $DEFAULT_USER: reported, exit 1, and still said what was not looked at"
fi

# --- (a) ---
if all "$out" "ETC-RC=1" "ETC-SECTIONS: [etc ]" "ETC-OUT: etc: not committed (git -C /etc status):" "ETC-OUT:   modified  /etc/motd" "ETC-JSON-RC=1" \
	"ETC-JSON: {\"verb\":\"diff\",\"clean\":false,\"complete\":true,\"secrets\":[],\"etc\":[{\"path\":\"/etc/motd\",\"state\":\"modified\",\"staged\":false}],$NOPKG,\"files\":[],\"unchecked\":[]}"; then
	ok "Done-check 2a: an uncommitted /etc edit is reported in its own section (etc), exit 1"
else
	bad "Done-check 2a: an uncommitted /etc edit is reported in its own section (etc), exit 1"
fi
if all "$out" "ETC-APPLY-RC=1" "ETCSTAGED-RC=1" "ETCSTAGED-OUT:   new       /etc/diff-test-new (staged)" "ETCSTAGED-APPLY-RC=1" &&
	rline "$out" 'ETC-APPLY: rang apply: /etc has uncommitted changes \(motd\)\. .*' && rline "$out" 'ETCSTAGED-APPLY: rang apply: /etc has staged changes .*'; then
	ok "the same drift: rang apply refuses for the edit, and for a staged file rang diff marks as staged"
else
	bad "the same drift: rang apply refuses for the edit, and for a staged file rang diff marks as staged"
fi

# --- (b) --- (apk writes the name into the world file, so that is an uncommitted edit too)
if all "$out" "APKADD-RC=0" "PKG-VERSION: apk's" "PKG-RC=1" "PKG-SECTIONS: [etc packages ]" "PKG-OUT: packages: installed, against /etc/apk/world.lock:" \
	"PKG-OUT:   modified  /etc/apk/world" "PKG-OUT:   world     +tree (/etc/apk/world, against the one the lock was made from)" "PKG-JSON-RC=1" &&
	rline "$out" 'PKG-JSON: .*"packages":\{"added":\[\{"name":"tree","version":"[^"]+"\}\],"removed":\[\],"changed":\[\],"world_added":\["tree"\],"world_removed":\[\]\},"files":\[\],"unchecked":\[\]\}'; then
	ok "Done-check 2b: a package added with plain apk add is reported in its own section (packages), exit 1; the edit apk made to /etc/apk/world is in etc"
else
	bad "Done-check 2b: a package added with plain apk add is reported in its own section (packages), exit 1; the edit apk made to /etc/apk/world is in etc"
fi
if all "$out" "PKG-APPLY-RC=1" "PKGCOMMIT-APPLY-RC=0" && rline "$out" 'PKG-APPLY: rang apply: /etc has uncommitted changes \(apk/world\)\. .*' &&
	rline "$out" 'PKGCOMMIT-APPLY: rang apply: no package installed or removed; recorded in /etc as [0-9a-f]+ apply: \+tree' && clean PKGAFTER; then
	ok "the same drift: rang apply refuses, rang apply --commit records it, and then rang diff finds nothing"
else
	bad "the same drift: rang apply refuses, rang apply --commit records it, and then rang diff finds nothing"
fi
if all "$out" "WORLD-RC=1" "WORLD-SECTIONS: [packages ]" "WORLD-OUT:   world     -tree (/etc/apk/world, against the one the lock was made from)" "WORLD-APPLY-RC=0" "WORLD-TREE: []" &&
	rline "$out" 'WORLD-APPLY: rang apply: removed 1 \(tree\); recorded in /etc as [0-9a-f]+ apply: 1 removed' && clean WORLDAFTER; then
	ok "a world file edited and committed by hand: /etc is clean, rang diff names what is not applied, rang apply applies it, and then rang diff finds nothing"
else
	bad "a world file edited and committed by hand: /etc is clean, rang diff names what is not applied, rang apply applies it, and then rang diff finds nothing"
fi

# --- (c) ---
if all "$out" "USR-RC=1" "USR-SECTIONS: [files ]" "USR-OUT: files: outside /etc, against their packages (rang apply does not put them back):" "USR-OUT:   modified  /usr/bin/lddtree" "USR-JSON-RC=1" \
	"USR-JSON: {\"verb\":\"diff\",\"clean\":false,\"complete\":true,\"secrets\":[],\"etc\":[],$NOPKG,\"files\":[{\"path\":\"/usr/bin/lddtree\",\"state\":\"modified\"}],\"unchecked\":[]}"; then
	ok "Done-check 2c: a modified file under /usr is reported in its own section (files), exit 1"
else
	bad "Done-check 2c: a modified file under /usr is reported in its own section (files), exit 1"
fi
if all "$out" "USR-APPLY-RC=0" "USR-APPLY: $NOTHING" "USRGONE-RC=1" "USRGONE-OUT:   missing   /usr/bin/efi-mkuki" && clean RESTORED; then
	ok "the same drift: rang apply says the packages are the recorded ones, as the heading of the section says it will; a deleted file is reported as missing; both put back, nothing is found"
else
	bad "the same drift: rang apply says the packages are the recorded ones, as the heading of the section says it will; a deleted file is reported as missing; both put back, nothing is found"
fi

# --- secrets ---
if clean SHADOWEDIT && all "$out" "SHADOW-GIT-ADD-RC=1" "SHADOW-RC=1" "SHADOW-SECTIONS: [error etc ]" \
	"SHADOW-OUT:   staged    /etc/shadow (password hashes): unstage it (doas git -C /etc restore --staged -- /etc/shadow), do not commit it" "SHADOW-JSON-RC=1" &&
	rline "$out" 'SHADOW-JSON: .*"secrets":\[\{"path":"/etc/shadow","kind":"password hashes","state":"staged"\}\].*'; then
	ok "Done-check 3a: /etc/shadow staged by mistake (git add refuses it, git add -f does not) is reported as an error, exit 1; edited and not staged it is no drift"
else
	bad "Done-check 3a: /etc/shadow staged by mistake (git add refuses it, git add -f does not) is reported as an error, exit 1; edited and not staged it is no drift"
fi
if all "$out" "KEY-RC=1" "KEY-SECTIONS: [error etc ]" \
	"KEY-OUT:   staged    /etc/ssh/ssh_host_ed25519_key (an SSH host key): unstage it (doas git -C /etc restore --staged -- /etc/ssh/ssh_host_ed25519_key), do not commit it" "KEY-JSON-RC=1" &&
	rline "$out" 'KEY-JSON: .*"secrets":\[\{"path":"/etc/ssh/ssh_host_ed25519_key","kind":"an SSH host key","state":"staged"\}\].*'; then
	ok "Done-check 3b: an SSH host key staged by mistake is reported as an error, exit 1"
else
	bad "Done-check 3b: an SSH host key staged by mistake is reported as an error, exit 1"
fi
if all "$out" "KEYNEW-RC=1" "KEYNEW-SECTIONS: [error etc ]" "KEYIN-RC=1" "KEYIN-SECTIONS: [error ]" && clean KEYIGNORED && clean KEYOUT &&
	rline "$out" 'KEYNEW-OUT:   unignored /etc/ssh/ssh_host_ed25519_key \(an SSH host key\): .*' && rline "$out" 'KEYIN-OUT:   committed /etc/ssh/ssh_host_ed25519_key \(an SSH host key\): .*'; then
	ok "the same key when no ignore rule names it, and after it was committed: an error, exit 1; ignored again, or taken out again, nothing is found"
else
	bad "the same key when no ignore rule names it, and after it was committed: an error, exit 1; ignored again, or taken out again, nothing is found"
fi
if all "$out" "SHADOW-APPLY-RC=1" "KEYNEW-APPLY-RC=1" "KEY-APPLY-RC=1" && rline "$out" 'SHADOW-APPLY: rang apply: .* must not be \(shadow\): unstage it: doas git -C /etc restore --staged \. ; .*' &&
	rline "$out" 'KEY-APPLY: rang apply: .* must not be \(ssh/ssh_host_ed25519_key\): unstage it: doas git -C /etc restore --staged \. ; .*' &&
	rline "$out" 'KEYNEW-APPLY: rang apply: .* must not be committed \(ssh/ssh_host_ed25519_key\): as root, name it in /etc/\.gitignore .*'; then
	ok "the same three: rang apply refuses, and does not say to commit them"
else
	bad "the same three: rang apply refuses, and does not say to commit them"
fi
SAYS='the last commit of /etc holds what no commit may hold (machine-id, shadow), and the next one would hold it too: as root, name it in /etc/.gitignore, take it out (doas git -C /etc rm --cached -- machine-id shadow; the file stays on the disk) and commit that. What was committed stays in the older commits: rang(1), SECRETS IN THE HISTORY, says what to do about that; nothing was changed'
OLDER='  What was committed stays in the older commits: rang(1), SECRETS IN THE HISTORY, says what to do about that.'
if all "$out" "TRACKED-RC=1" "TRACKED-SECTIONS: [error ]" "TRACKED-JSON-RC=1" "TRACKED-OUT: $OLDER" &&
	rline "$out" 'TRACKED-OUT:   committed /etc/shadow \(password hashes\): .* take the file out of the repository \(doas git -C /etc rm --cached -- /etc/shadow; .*' &&
	rline "$out" 'TRACKED-OUT:   committed /etc/machine-id \(the identity of this machine\): .* take the file out of the repository \(doas git -C /etc rm --cached -- /etc/machine-id; .*'; then
	ok "shadow and the machine id in the last commit: each is an error with the remedy, and what the remedy does not do is said, exit 1"
else
	bad "shadow and the machine id in the last commit: each is an error with the remedy, and what the remedy does not do is said, exit 1"
fi
if all "$out" "TRACKEDADD-RC=1" "TRACKEDADD-SAYS: ao: $SAYS" "TRACKEDRM-RC=1" "TRACKEDRM-SAYS: ao: $SAYS" "TRACKED-APPLY-RC=1" "TRACKED-APPLY: rang apply: $SAYS" \
	"TRACKED-TREE: [machine-id shadow ]" "TRACKED-UNCHANGED: yes" "TRACKEDPROMOTE-RC=1" "TRACKEDPROMOTE-SAYS: ao: $SAYS"; then
	ok "with such a last commit ao add, ao rm, ao try --promote and rang apply refuse, exit 1, name both files and the remedy; no package, no file of /etc and no commit is changed"
else
	bad "with such a last commit ao add, ao rm, ao try --promote and rang apply refuse, exit 1, name both files and the remedy; no package, no file of /etc and no commit is changed"
fi
if all "$out" "TRACKEDTRY-RC=0" "TRACKEDGC-RC=0 []"; then
	ok "what makes no commit goes on with it: ao try, and the cleanup of what was tried"
else
	bad "what makes no commit goes on with it: ao try, and the cleanup of what was tried"
fi
if all "$out" "REMEDY-FILES: untouched" "REMEDY-APPLY-RC=0" "REMEDY-APPLY: $NOTHING" "AO-LIGHTTPD-RC=0" "AO-LIGHTTPD-TREE: X22 [], lighttpd in passwd 1, shadow on disk 1"; then
	ok "after the remedy, which leaves the files as they are, ao installs a package that adds an account, and the whole tree of its commit holds no file of X22"
else
	bad "after the remedy, which leaves the files as they are, ao installs a package that adds an account, and the whole tree of its commit holds no file of X22"
fi
if all "$out" "REMEDY-RC=1" "REMEDY-SECTIONS: [error ]" "REMEDY-OUT:   older     /etc/shadow (password hashes): an older commit of /etc still holds it" \
	"REMEDY-OUT:   older     /etc/machine-id (the identity of this machine): an older commit of /etc still holds it" "REMEDY-OUT: $OLDER" "OLDER-OBJECTS: a hash is there" &&
	rline "$out" 'REMEDY-JSON: .*"path":"/etc/shadow","kind":"password hashes","state":"older".*'; then
	ok "rang diff says that an older generation still holds both, exit 1"
else
	bad "rang diff says that an older generation still holds both, exit 1"
fi
if all "$out" "FRESH-SH-RC=0" "FRESH-FILES: untouched" \
	"FRESH-GITDIR: 700 root:root, open to others 0, the old one 0" "FRESH-APPLY-RC=0" "FRESH-APPLY: $NOTHING" "AO-FRESHRM-RC=0 commits 2, by $PRODUCT_ID installer" &&
	rline "$out" 'FRESH-REPO: commits 1, X22 \[\], lines with a hash 0, with a machine id 0, lines of passwd [1-9][0-9]*' &&
	[ "$(printf '%s\n' "$out" | grep -c '^FRESH-CMD: ')" -eq 9 ] && none "$out" '^FRESH-SAID: ' && clean FRESH && clean FRESHRM; then
	ok "the commands of rang(1) for a fresh history, run as the page prints them: no file of /etc is touched, no object holds a hash or the machine id, rang diff finds nothing, ao commits on top of it"
else
	bad "the commands of rang(1) for a fresh history, run as the page prints them: no file of /etc is touched, no object holds a hash or the machine id, rang diff finds nothing, ao commits on top of it"
fi
if all "$out" "HISTORY-GENERATIONS: 500 more yes" "HISTORY-COST: under half a second"; then
	ok "500 more generations cost rang diff less than half a second (the times: the INFO line above)"
else
	bad "500 more generations cost rang diff less than half a second (the times: the INFO line above)"
fi
check "no password hash and nothing of a secret file is in any output of rang diff" line "$out" "SECRETS-PRINTED: 0 of the test's, 0 of the account's"

# --- .gitignore, and what the repository holds (X22) ---
if all "$out" "GITIGNORE-FILE: 644 root:root" "GITIGNORE-COMMITTED: same" "GITIGNORE-NOT-COVERED: []" "GITIGNORE-KEEPS: []" \
	"GITIGNORE-ENTRIES: [/resolv.conf /adjtime /$PRODUCT_ID/secrets/ /shadow /shadow- /shadow+ /gshadow /gshadow- /gshadow+ /machine-id /ssh/ssh_host_*_key /ssh/ssh_host_*_key.pub /dropbear/dropbear_*_host_key /NetworkManager/system-connections/ /iwd/*.psk /iwd/*.8021x /cryptsetup-keys.d/ ]" \
	"GITIGNORE-SECRETS-DIR: [/etc/$PRODUCT_ID/secrets/diff-test]"; then
	ok "Done-check 4: the /etc/.gitignore of X22 is in place, committed, root's; it names every file of X22 and no file next to one"
else
	bad "Done-check 4: the /etc/.gitignore of X22 is in place, committed, root's; it names every file of X22 and no file next to one"
fi
if all "$out" "INSTALLED-ACCOUNTS: shadow 1, machine id 1, commits 1, objects with that id 0, in the first commit []"; then
	ok "the commit the installer made holds none of the files of X22: shadow and the machine id are on the disk, and in no object of the repository"
else
	bad "the commit the installer made holds none of the files of X22: shadow and the machine id are on the disk, and in no object of the repository"
fi
if all "$out" "PASSWD-CMD-RC=0" "PASSWD-HASHES: new ones 1" "PASSWD-APPLY-RC=0" "PASSWD-APPLY: $NOTHING" && clean PASSWD; then
	ok "$DEFAULT_USER changes their password with passwd: rang diff finds nothing, rang apply has nothing to do"
else
	bad "$DEFAULT_USER changes their password with passwd: rang diff finds nothing, rang apply has nothing to do"
fi
if all "$out" "AO-DNSMASQ-RC=0" "ACCOUNT-ON-DISK: passwd 1, group 1, shadow 1, machine id 1" "ACCOUNT-IN-COMMIT: passwd 1, group 1, X22 in its tree []" "ACCOUNT-APPLY-RC=0" "ACCOUNT-APPLY: $NOTHING" && clean ACCOUNT; then
	ok "ao installs dnsmasq, whose script adds an account: the commit holds passwd and group, not shadow and not the machine id, and rang diff finds nothing"
else
	bad "ao installs dnsmasq, whose script adds an account: the commit holds passwd and group, not shadow and not the machine id, and rang diff finds nothing"
fi
if all "$out" "AO-KEYGEN-RC=0" "HOSTKEYS-APPLY-RC=0" "HOSTKEYS-APPLY: $NOTHING" && rline "$out" 'HOSTKEYS-MADE: ([1-9]), public \1' && clean HOSTKEYS; then
	ok "ssh-keygen -A makes the SSH host keys: rang diff finds nothing"
else
	bad "ssh-keygen -A makes the SSH host keys: rang diff finds nothing"
fi
if line "$out" "GITDIR: 700 root:root, open to others 0" && rline "$out" 'EVER: \[\], passwd [1-9][0-9]*' &&
	rline "$out" 'OBJECTS: lines with a hash 0, with a machine id 0, lines of passwd [1-9][0-9]*'; then
	ok "after all that no commit ever held a file of X22, no object of the repository holds a password hash (the one before the change, the one after) or the machine id, and /etc/.git is root's alone"
else
	bad "after all that no commit ever held a file of X22, no object of the repository holds a password hash (the one before the change, the one after) or the machine id, and /etc/.git is root's alone"
fi
if [ "$rc2" -eq 0 ] && all "$out2" "BOOT2-WHOAMI: $DEFAULT_USER 1000" "SYNCED=0" "BOOT2-DIFF-RC=0" "BOOT2-MACHINE-ID: 1" && none "$out2" '^BOOT2-DIFF: '; then
	ok "the machine boots again, $DEFAULT_USER logs in with the new password, and rang diff, as root, finds nothing"
else
	bad "the machine boots again, $DEFAULT_USER logs in with the new password, and rang diff, as root, finds nothing"
fi

# --- a try, a lock file that is none, the end ---
if all "$out" "AO-TRY-RC=0" "TRY-INSTALLED: [jq]" "TRY-APPLY-RC=0" "TRY-APPLY: $NOTHING" "GC-RC=0" && clean TRY; then
	ok "while jq is being tried rang diff finds nothing, and rang apply has nothing to do"
else
	bad "while jq is being tried rang diff finds nothing, and rang apply has nothing to do"
fi
if all "$out" "LOCK-RC=4" "LOCK-SECTIONS: []" "LOCK-APPLY-RC=1" && rline "$out" 'LOCK-ERR: rang diff: not looked at: packages: /etc/apk/world\.lock is malformed .*' &&
	rline "$out" 'LOCK-JSON: .*"packages":null,.*' && rline "$out" 'LOCK-APPLY: rang apply: /etc/apk/world\.lock is malformed .*'; then
	ok "a lock file that cannot be read as one: exit 4, the packages are named as not looked at; rang apply refuses for the same reason"
else
	bad "a lock file that cannot be read as one: exit 4, the packages are named as not looked at; rang apply refuses for the same reason"
fi
if clean END && all "$out" "END-APPLY-RC=0" "END-APPLY: $NOTHING"; then
	ok "every drift taken back: rang diff finds nothing, rang apply has nothing to do"
else
	bad "every drift taken back: rang diff finds nothing, rang apply has nothing to do"
fi

check "no generated secret in any captured output or serial log" [ "$leaked" -eq 0 ]

if [ "$fail" -eq 0 ]; then echo "diff.sh: all checks passed"; else echo "diff.sh: FAILURES above" >&2; fi
exit "$fail"
