#!/bin/sh
# T05.13 end-to-end: `rang diff` on an installed disk (ruling 1.32, X22 of
# plan/design/00-cross-area.md).
#
#   1. test/mkinstalled.sh builds a disk through `installer run` (DOAS=1: plus a test-only
#      doas rule, so that the logged-in user can make each drift as root);
#   2. one boot, with a network interface (one package is installed with plain apk). For each
#      kind of drift: what `rang diff` prints, its exit status, its JSON, and what `rang
#      apply` does about the same drift, so that the two cannot say different things. The
#      clean system is looked at without a network, and everything rang diff reads, or could
#      write next to, is compared before and after.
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
patterns="$ROOT/out/test/diff.patterns"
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
	echo "diff.sh: no installed disk, nothing to test" >&2
	exit 1
fi

export PASSPHRASE_FILE=$passf
export LOGIN_USER=$DEFAULT_USER
export LOGIN_PASS_FILE=$userpassf

# --- 2. the one boot. What the user types, and between those commands blocks run by root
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
LIB
. /run/diff-test/lib.sh
: > $T/all

echo "GITIGNORE-FILE: $(stat -c '%a %U:%G' /etc/.gitignore)"
echo "GITIGNORE-COMMITTED: $(g show HEAD:.gitignore | cmp -s - /etc/.gitignore && echo same || echo differs)"
echo "GITIGNORE-ENTRIES: [$(grep '^/' /etc/.gitignore | tr '\n' ' ')]"
mkdir -p /etc/@ID@/secrets
echo x > /etc/@ID@/secrets/diff-test; echo "GITIGNORE-SECRETS-DIR: [$(g check-ignore /etc/@ID@/secrets/diff-test)]"
rm /etc/@ID@/secrets/diff-test
rmdir /etc/@ID@/secrets 2>/dev/null; rmdir /etc/@ID@ 2>/dev/null
for f in shadow machine-id ssh/ssh_host_ed25519_key NetworkManager/system-connections/x; do
	g check-ignore -q --no-index "$f" && echo "INFO .gitignore covers $f" || echo "INFO .gitignore does not cover $f"
done
echo "INFO the last commit holds: $(g ls-tree -r --name-only HEAD | grep -xE 'shadow-?|gshadow-?|machine-id|ssh/.*|NetworkManager/.*' | tr '\n' ' ')"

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
g add shadow
d SHADOW
a SHADOW
g reset -q -- shadow; cat $T/shadow > /etc/shadow; rm $T/shadow

had_ssh=$([ -d /etc/ssh ] && echo yes || echo no)
mkdir -p /etc/ssh
echo DIFF-TEST-SECRET > /etc/ssh/ssh_host_ed25519_key; chmod 600 /etc/ssh/ssh_host_ed25519_key
d KEYNEW
a KEYNEW
g add ssh/ssh_host_ed25519_key
d KEY
a KEY
g commit -q -m 'test: a key committed by mistake' -- ssh/ssh_host_ed25519_key
d KEYIN
g reset -q --hard HEAD~1
[ "$had_ssh" = yes ] || rmdir /etc/ssh 2>/dev/null
d KEYOUT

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
echo "SECRETS-PRINTED: $(grep -c DIFF-TEST-SECRET $T/all) of the test's, $(cut -d: -f2 /etc/shadow | awk 'length > 8' > $T/hashes; [ -s $T/hashes ] && grep -cF -f $T/hashes $T/all) of the account's"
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
set +e
out=$(qemu_py "$img" diskboot "$(guest "$script")")
rc=$?
set -e
scan "$out"
echo "$out"


NOTHING="rang apply: nothing to do: the installed packages are the ones /etc/apk/world and /etc/apk/world.lock record"
NOPKG='"packages":{"added":[],"removed":[],"changed":[],"world_added":[],"world_removed":[]}'
CLEAN_JSON="{\"verb\":\"diff\",\"clean\":true,\"complete\":true,\"secrets\":[],\"etc\":[],$NOPKG,\"files\":[],\"unchecked\":[]}"
# clean <TAG>: nothing printed, exit 0, and the JSON of a system where nothing differs.
clean() { all "$out" "$1-RC=0" "$1-SECTIONS: []" "$1-JSON-RC=0" "$1-JSON: $CLEAN_JSON" && none "$out" "^$1-(OUT|ERR): "; }

if [ "$rc" -eq 0 ] && all "$out" "WHOAMI: $DEFAULT_USER 1000" "SYNCED=0" "A-RC=0" "B-RC=0" "C-RC=0" &&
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
	rline "$out" 'ETC-APPLY: rang apply: /etc has uncommitted changes \(motd\): .*' && rline "$out" 'ETCSTAGED-APPLY: rang apply: /etc has staged changes .*'; then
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
if all "$out" "PKG-APPLY-RC=1" "PKGCOMMIT-APPLY-RC=0" && rline "$out" 'PKG-APPLY: rang apply: /etc has uncommitted changes \(apk/world\): .*' &&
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
if all "$out" "SHADOWEDIT-RC=1" "SHADOWEDIT-SECTIONS: [etc ]" "SHADOW-RC=1" "SHADOW-SECTIONS: [error etc ]" \
	"SHADOW-OUT:   staged    /etc/shadow (password hashes): unstage it (git -C /etc restore --staged), do not commit it" "SHADOW-JSON-RC=1" &&
	rline "$out" 'SHADOW-JSON: .*"secrets":\[\{"path":"/etc/shadow","kind":"password hashes","state":"staged"\}\].*'; then
	ok "Done-check 3a: /etc/shadow staged by mistake is reported as an error, exit 1"
else
	bad "Done-check 3a: /etc/shadow staged by mistake is reported as an error, exit 1"
fi
if all "$out" "KEY-RC=1" "KEY-SECTIONS: [error etc ]" \
	"KEY-OUT:   staged    /etc/ssh/ssh_host_ed25519_key (an SSH host key): unstage it (git -C /etc restore --staged), do not commit it" "KEY-JSON-RC=1" &&
	rline "$out" 'KEY-JSON: .*"secrets":\[\{"path":"/etc/ssh/ssh_host_ed25519_key","kind":"an SSH host key","state":"staged"\}\].*'; then
	ok "Done-check 3b: an SSH host key staged by mistake is reported as an error, exit 1"
else
	bad "Done-check 3b: an SSH host key staged by mistake is reported as an error, exit 1"
fi
if all "$out" "KEYNEW-RC=1" "KEYIN-RC=1" "KEYIN-SECTIONS: [error ]" && clean KEYOUT &&
	rline "$out" 'KEYNEW-OUT:   unignored /etc/ssh/ssh_host_ed25519_key \(an SSH host key\): .*' && rline "$out" 'KEYIN-OUT:   committed /etc/ssh/ssh_host_ed25519_key \(an SSH host key\): .*'; then
	ok "the same key before it is staged (no ignore rule names it) and after it was committed: an error, exit 1; taken out again, nothing is found"
else
	bad "the same key before it is staged (no ignore rule names it) and after it was committed: an error, exit 1; taken out again, nothing is found"
fi
if all "$out" "SHADOW-APPLY-RC=1" "KEYNEW-APPLY-RC=1" "KEY-APPLY-RC=1" && rline "$out" 'SHADOW-APPLY: rang apply: .* must not be \(shadow\): unstage it .*' &&
	rline "$out" 'KEY-APPLY: rang apply: .* must not be \(ssh/ssh_host_ed25519_key\): unstage it .*' &&
	rline "$out" 'KEYNEW-APPLY: rang apply: .* must not be committed \(ssh/ssh_host_ed25519_key\): as root, name it in /etc/\.gitignore .*'; then
	ok "the same three: rang apply refuses, and does not say to commit them"
else
	bad "the same three: rang apply refuses, and does not say to commit them"
fi
check "no password hash and nothing of a secret file is in any output of rang diff" line "$out" "SECRETS-PRINTED: 0 of the test's, 0 of the account's"

# --- .gitignore ---
if all "$out" "GITIGNORE-FILE: 644 root:root" "GITIGNORE-COMMITTED: same" "GITIGNORE-ENTRIES: [/resolv.conf /adjtime /$PRODUCT_ID/secrets/ ]" \
	"GITIGNORE-SECRETS-DIR: [/etc/$PRODUCT_ID/secrets/diff-test]"; then
	ok "/etc/.gitignore is in place, as the installer writes it, committed, and keeps the secrets directory out (which files of X22 it does not name: the INFO lines above)"
else
	bad "/etc/.gitignore is in place, as the installer writes it, committed, and keeps the secrets directory out (which files of X22 it does not name: the INFO lines above)"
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
