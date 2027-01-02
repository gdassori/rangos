#!/bin/sh
# T05.2 end-to-end: `ao`, `ao try`, `ao rm` on an installed disk (D05.1, D05.1a), and what
# the installer sets up for them (the doas rule for ao's root half, the repositories file,
# wired networking at boot - F35 -, the service os-try-gc, a locked root account - F39).
#
#   1. test/mkinstalled.sh builds a disk through `installer run` (DOAS=1: plus a test-only
#      doas rule, so that the logged-in user can look at what only root can read; the
#      installer's own rule permits one command, ao's root half);
#   2. boot 1, with a network interface: the state the installer left, then `ao htop` typed
#      at the terminal (qemu.py answers ao's question and doas's password prompt), then the
#      requests `ao` must refuse;
#   3. boot 2, the same disk again (the reboot of the Done-check): htop is still there,
#      `ao try jq` and its removal (by `rc-service os-try-gc start`, and by the end of the
#      session that tried it), `ao rm htop`, `ao chromium`, and one more `ao try jq` that
#      nothing removes before the machine goes down;
#   4. boot 3, with no network interface: that jq is gone (os-try-gc at boot), chromium is
#      still there, and `ao` says it is offline and changes nothing.
#   5. boot 4, with a network interface again: two requests at the same time (each commit
#      holds its own package; the second request waits for the lock, also when the holder is
#      killed), the cleanup after a try when the record in /etc cannot be read (nothing is
#      removed) and when it can (a committed package with a stale try record stays), and two
#      sessions of the user, each trying a package through doas: the end of one removes its
#      own try only.
#
# The Done-check of T05.2 is checked clause by clause; those lines start "Done-check".
#
# Secrets (F30) are only ever in mode-600 files under out/test; exit codes and values
# inside the guest are printed as distinct tags, each on its own line, and matched as whole
# lines (F29), as in test/installer.sh.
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
img="$ROOT/out/test/ao-disk.img"
passf="$ROOT/out/test/ao.pass"
userpassf="$ROOT/out/test/ao.userpass"
patterns="$ROOT/out/test/ao.patterns"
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

# --- 1. a fresh install, through the installer. 3 GiB: chromium and what it needs take
# several hundred MiB of the root filesystem later (the image file is sparse). ---
set +e
build=$(DOAS=1 SIZE_MIB=3072 USERPASS_OUT="$userpassf" "$TESTDIR/mkinstalled.sh" "$img" "$passf" 2>&1)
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
	echo "ao.sh: no installed disk, nothing to test" >&2
	exit 1
fi

export PASSPHRASE_FILE=$passf
export LOGIN_USER=$DEFAULT_USER
export LOGIN_PASS_FILE=$userpassf

# guest <script>: the script with its placeholders filled in, after the helpers every boot
# uses. state <TAG> prints, as root, what only root can read of the /etc repository and
# the try records, one "<TAG>-..." line each. Root reads its script from the here-document;
# doas reads the password from the tty, where qemu.py types it. Every script ends with a
# sync: the machine is switched off, not shut down, when the script has finished.
guest() {
	{
		cat <<'HELPERS'
state() {
	doas sh -s "$1" <<'ROOTSH'
t=$1
export HOME=/root GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
echo "$t-COMMITS: $(git -C /etc rev-list --count HEAD)"
echo "$t-SUBJECT: $(git -C /etc log -1 --format=%s)"
echo "$t-WORLD-LOG: $(git -C /etc log --oneline -- apk/world | head -1)"
git -C /etc status --porcelain --untracked-files=all | sed "s/^/$t-STATUS: /"
echo "$t-STATUS-LINES: $(git -C /etc status --porcelain --untracked-files=all | wc -l)"
echo "$t-TRY-LIST: [$(cat /run/@ID@/try.list 2>/dev/null | tr '\n' ' ')]"
echo "$t-TRY-RECORDS: $(ls /var/lib/@ID@/try 2>/dev/null | wc -l)"
ROOTSH
	echo "$1-STATE-RC=$?"
}
# present <TAG> <package>: "<TAG>: [<what apk info -e prints>] rc=<its status>".
present() { p_out=$(apk info -e "$2" 2>/dev/null); echo "$1: [$p_out] rc=$?"; }
HELPERS
		printf '%s\n' "$1"
		echo 'sync; echo "SYNCED=$?"'
	} | sed -e "s|@ID@|$PRODUCT_ID|g" -e "s|@USER@|$DEFAULT_USER|g"
}

# boot <script>: boots the installed disk alone, logs in as the user, runs the script.
# Sets $out and $rc.
boot() {
	set +e
	out=$(qemu_py "$img" diskboot "$(guest "$1")")
	rc=$?
	set -e
	scan "$out"
	echo "$out"
}

# --- 2. boot 1, with a network interface. ---
script1=$(cat <<'GUEST'
echo "WHOAMI: $(id -un) $(id -u)"
# F35: the installed system's own network (NetworkManager, T11.21), nothing done by hand here.
i=0
until ip -4 addr show eth0 2>/dev/null | grep -q 'inet ' || [ "$i" -ge 30 ]; do i=$((i + 1)); sleep 1; done
echo "NET-ADDR: [$(ip -4 addr show eth0 2>/dev/null | awk '/inet / {print $2}')]"
echo "NET-LO: [$(ip -4 addr show lo 2>/dev/null | awk '/inet / {print $2}')]"
echo "REPOS: $(grep -c '/main$\|/community$' /etc/apk/repositories 2>/dev/null) of $(grep -c . /etc/apk/repositories 2>/dev/null)"
echo "INFO os-release ID of the installed system: $(. /etc/os-release; echo "$ID")"
echo "AO-PRIV: $(readlink /usr/libexec/os/ao-priv)"

# What the installer left, before anything else is done (root only).
state BASE
doas sh -s <<'ROOTSH'
export HOME=/root GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
# F39: the root account is locked.
awk -F: '$1=="root" {print "ROOT-SHADOW: " ($2=="" ? "empty" : ($2 ~ /^[!*]/ ? "locked" : "set"))}' /etc/shadow
for f in doas.d/ao.conf init.d/os-try-gc runlevels/default/os-try-gc runlevels/default/networkmanager apk/repositories network/interfaces; do
	if git -C /etc ls-files --error-unmatch "$f" >/dev/null 2>&1; then echo "TRACKED: $f"; fi
done
# T11.21: this disk was installed over cable.
echo "WIFI-CARRIED: $(ls -A /etc/NetworkManager/system-connections | wc -l)"
echo "DOAS-D: [$(ls /etc/doas.d | tr '\n' ' ')]"
echo "DOAS-CONF-PERMITS: $(grep -c '^[[:space:]]*permit' /etc/doas.conf)"
sed -n 's/^[[:space:]]*permit/AO-RULE: permit/p' /etc/doas.d/ao.conf
for f in /etc/doas.d/10-wheel.conf /etc/doas.d/power.conf; do sed -n "s/^[[:space:]]*permit/OTHER-RULE: permit/p" $f; done
echo "AO-RULE-FILE: $(stat -c '%a %U:%G' /etc/doas.d/ao.conf)"
echo "AO-BINARY: $(stat -c '%a %U:%G' /usr/bin/ao)"
echo "TRY-GC-STATUS-RC: $(rc-service os-try-gc status >/dev/null 2>&1; echo $?)"
# The installer's rule alone, without the test's: the user may run ao's root half (after a
# password: "Authentication required" where none can be typed) and nothing else.
mv /etc/doas.d/20-wheel.conf /tmp/20-wheel.conf
echo "ONLY-AO-APK: [$(su -s /bin/sh @USER@ -c 'doas -n /sbin/apk --version' 2>&1 | tr '\n' ' ')]"
echo "ONLY-AO-SH: [$(su -s /bin/sh @USER@ -c 'doas -n /bin/sh -c id' 2>&1 | tr '\n' ' ')]"
echo "ONLY-AO-AO: [$(su -s /bin/sh @USER@ -c 'doas -n /usr/bin/ao --version' 2>&1 | tr '\n' ' ')]"
echo "ONLY-AO-HELPER: [$(su -s /bin/sh @USER@ -c 'doas -n /usr/libexec/os/ao-priv gc' 2>&1 | tr '\n' ' ')]"
mv /tmp/20-wheel.conf /etc/doas.d/20-wheel.conf
# From here on the test's own files in /etc are a commit of their own, so that "clean"
# below means exactly that: git status prints nothing.
git -C /etc add -A && git -C /etc commit -q -m 'test: scaffolding'; echo "SCAFFOLD-RC=$?"
ROOTSH
state CLEAN

# F39: no way to root without the right password. Without a terminal to type on ...
su -c 'echo "SU-NULL-ID=$(id -u)"' root </dev/null >/tmp/su-null.out 2>&1; echo "SU-NULL-RC=$?"
echo "SU-NULL-ROOT: $(grep -c 'SU-NULL-ID=0' /tmp/su-null.out)"
# ... and on this terminal, a login console, where an empty password field would let su
# through without asking. su asks (qemu.py types a wrong password) and refuses.
timeout 60 su -c 'echo "SU-TTY-ID=$(id -u)"' root; echo "SU-TTY-RC=$?"

# Done-check: `ao htop`, typed at the terminal: ao asks, doas asks for the password.
ao htop; echo "ADD-RC=$?"
present ADD-INFO htop
state ADD

# Requests that must be refused, and change nothing.
ao jq </dev/null; echo "NOYES-RC=$?"
ao 'jq;id' --yes; echo "INJECT1-RC=$?"
ao --yes -- --allow-untrusted; echo "INJECT2-RC=$?"
ao --yes jq '$(touch /tmp/ao-injected)'; echo "INJECT3-RC=$?"
ao --yes 'jq=1.0'; echo "INJECT4-RC=$?"
(cd /tmp && : > jq.apk && ao --yes jq.apk); echo "INJECT5-RC=$?"
if [ -e /tmp/ao-injected ]; then echo INJECTED=yes; else echo INJECTED=no; fi
ao --yes no-such-package-for-the-ao-test; echo "NOPKG-RC=$?"
/usr/libexec/os/ao-priv add jq; echo "HELPER-AS-USER-RC=$?"
apk add jq >/dev/null 2>&1; echo "APK-AS-USER-RC=$?"
git -C /etc log >/dev/null 2>&1; echo "USER-GIT-LOG-RC=$?"
present REFUSED-INFO jq
state REFUSED
GUEST
)
export NET=1
export CMD_TIMEOUT=600
export CONFIRM_PROMPT='ao: proceed\? \[y/N\] |Password: '
boot "$script1"
unset CONFIRM_PROMPT

if [ "$rc" -eq 0 ] && all "$out" "WHOAMI: $DEFAULT_USER 1000" "SYNCED=0"; then
	ok "boot 1: the installed disk boots and $DEFAULT_USER logs in"
else
	bad "boot 1: the installed disk boots and $DEFAULT_USER logs in"
fi
if rline "$out" 'NET-ADDR: \[[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+/[0-9]+\]' && line "$out" "NET-LO: [127.0.0.1/8]"; then
	ok "F35: the installed system brings up lo and gets an address on eth0 by itself"
else
	bad "F35: the installed system brings up lo and gets an address on eth0 by itself"
fi
check "the installed system has its repositories file (main and community)" line "$out" "REPOS: 2 of 2"
if all "$out" "BASE-STATE-RC=0" "BASE-COMMITS: 1" "BASE-SUBJECT: install: $PRODUCT_ID $PRODUCT_VERSION" \
	"BASE-STATUS-LINES: 2" "BASE-STATUS: ?? doas.d/20-wheel.conf" "BASE-STATUS: ?? local.d/report.start"; then
	ok "first boot, network up: one commit, git status reports only the test's own two files"
else
	bad "first boot, network up: one commit, git status reports only the test's own two files"
fi
if all "$out" "TRACKED: doas.d/ao.conf" "TRACKED: init.d/os-try-gc" "TRACKED: runlevels/default/os-try-gc" \
	"TRACKED: runlevels/default/networkmanager" "TRACKED: apk/repositories" "TRACKED: network/interfaces"; then
	ok "the install commit holds the doas rule, os-try-gc, the repositories and the network setup"
else
	bad "the install commit holds the doas rule, os-try-gc, the repositories and the network setup"
fi
check "T11.21: an install over cable carries no network connection over" line "$out" "WIFI-CARRIED: 0"
check "F39: root's password field in /etc/shadow is locked (starts with ! or *)" line "$out" "ROOT-SHADOW: locked"
if all "$out" "SU-NULL-RC=1" "SU-NULL-ROOT: 0"; then
	ok "F39: su -c ... root </dev/null as $DEFAULT_USER is refused (no uid 0)"
else
	bad "F39: su -c ... root </dev/null as $DEFAULT_USER is refused (no uid 0)"
fi
if line "$out" "SU-TTY-RC=1" && ! line "$out" "SU-TTY-ID=0" && has "$out" "Password: "; then
	ok "F39: su to root on the login console asks for a password and refuses a wrong one (no uid 0)"
else
	bad "F39: su to root on the login console asks for a password and refuses a wrong one (no uid 0)"
fi
if all "$out" "AO-RULE: permit persist :wheel as root cmd /usr/libexec/os/ao-priv" "AO-RULE-FILE: 600 root:root" \
	"DOAS-CONF-PERMITS: 0" "DOAS-D: [10-wheel.conf 20-wheel.conf ao.conf power.conf ]" "AO-PRIV: /usr/bin/ao" "AO-BINARY: 755 root:root" &&
	[ "$(printf '%s\n' "$out" | grep -c '^AO-RULE: ')" -eq 1 ] &&
	[ "$(printf '%s\n' "$out" | grep '^OTHER-RULE: ')" = "OTHER-RULE: permit persist :wheel
OTHER-RULE: permit nopass nolog :wheel as root cmd /usr/libexec/os/power-priv" ]; then
	ok "the installer's doas rules are the line for ao's root half, root-only, the general one, which asks for the password, and the one for power-priv (T03.4)"
else
	bad "the installer's doas rules are the line for ao's root half, root-only, the general one, which asks for the password, and the one for power-priv (T03.4)"
fi
if all "$out" "ONLY-AO-APK: [doas: Authentication required ]" "ONLY-AO-SH: [doas: Authentication required ]" \
	"ONLY-AO-AO: [doas: Authentication required ]" "ONLY-AO-HELPER: [doas: Authentication required ]"; then
	ok "with those rules alone $DEFAULT_USER runs none of apk, sh, ao and ao's root half as root without the password"
else
	bad "with those rules alone $DEFAULT_USER runs none of apk, sh, ao and ao's root half as root without the password"
fi
check "os-try-gc is not left started after boot (it can be started again)" line "$out" "TRY-GC-STATUS-RC: 3"
if all "$out" "SCAFFOLD-RC=0" "CLEAN-STATE-RC=0" "CLEAN-COMMITS: 2" "CLEAN-STATUS-LINES: 0"; then
	ok "baseline: the test's files committed, git status prints nothing"
else
	bad "baseline: the test's files committed, git status prints nothing"
fi

if all "$out" "ADD-RC=0" "ao: route core: htop" "ADD-INFO: [htop] rc=0" && has "$out" "ao: proceed? [y/N] " &&
	rline "$out" 'ao: plan: install [0-9]+ packages? \(afterwards: .+\)'; then
	ok "Done-check 1: ao htop (route and plan shown, confirmed at the terminal) -> apk info -e htop succeeds"
else
	bad "Done-check 1: ao htop (route and plan shown, confirmed at the terminal) -> apk info -e htop succeeds"
fi
if rline "$out" 'ADD-WORLD-LOG: [0-9a-f]{7,40} add: htop' && all "$out" "ADD-SUBJECT: add: htop" "ADD-COMMITS: 3"; then
	ok "Done-check 2: git -C /etc log --oneline -- apk/world | head -1 shows add: htop (one new commit)"
else
	bad "Done-check 2: git -C /etc log --oneline -- apk/world | head -1 shows add: htop (one new commit)"
fi
check "Done-check 3: git -C /etc status is clean afterwards" all "$out" "ADD-STATE-RC=0" "ADD-STATUS-LINES: 0"

check "no terminal and no --yes: refused with status 2" line "$out" "NOYES-RC=2"
if all "$out" "INJECT1-RC=2" "INJECT2-RC=2" "INJECT3-RC=2" "INJECT4-RC=2" "INJECT5-RC=2" "INJECTED=no"; then
	ok "a word that is not a package name (option, shell text, version, .apk file) is refused with status 2"
else
	bad "a word that is not a package name (option, shell text, version, .apk file) is refused with status 2"
fi
check "an unknown package fails with status 1" line "$out" "NOPKG-RC=1"
if line "$out" "HELPER-AS-USER-RC=3" && rline "$out" 'APK-AS-USER-RC=[1-9][0-9]*' && line "$out" "USER-GIT-LOG-RC=128"; then
	ok "$DEFAULT_USER cannot run ao's root half, apk add, or read the /etc repository directly"
else
	bad "$DEFAULT_USER cannot run ao's root half, apk add, or read the /etc repository directly"
fi
if all "$out" "REFUSED-INFO: [] rc=1" "REFUSED-STATE-RC=0" "REFUSED-COMMITS: 3" "REFUSED-STATUS-LINES: 0" \
	"REFUSED-TRY-LIST: []" "REFUSED-TRY-RECORDS: 0"; then
	ok "the refused requests installed nothing and left /etc as it was"
else
	bad "the refused requests installed nothing and left /etc as it was"
fi

# --- 3. boot 2: the reboot, then try, remove, chromium. ---
script2=$(cat <<'GUEST'
# Done-check: after the reboot htop is simply there; nothing ran to put it back.
echo "HTOP-VERSION: [$(htop --version 2>/dev/null | head -n1)]"
present REBOOT-INFO htop
state REBOOT

# Done-check: ao try jq - installed, no commit.
ao try jq --yes; echo "TRY-RC=$?"
present TRY-INFO jq
echo "TRY-JQ-VERSION: [$(jq --version 2>/dev/null)]"
# The end of this login session is being waited for, to remove jq then.
sid=$(awk '{print $6}' /proc/self/stat)
if ps -o args | grep -q "[a]o-priv watch $sid "; then echo TRY-WATCHED=yes; else echo TRY-WATCHED=no; fi
state TRY
# ... and the simulated logout of the Done-check removes it.
doas rc-service os-try-gc start; echo "GC-RC=$?"
present GC-INFO jq
state GC

# The session's own hook: a session tries jq and ends; no service is started by hand.
doas setsid sh -c 'ao try --yes jq </dev/null >/tmp/try2.log 2>&1; echo "rc=$?" >>/tmp/try2.log; apk info -e jq >/tmp/try2.present 2>&1; sleep 2'
i=0
until grep -q '^rc=' /tmp/try2.log 2>/dev/null || [ "$i" -ge 120 ]; do i=$((i + 1)); sleep 1; done
echo "SESSION-TRY: [$(grep '^rc=' /tmp/try2.log 2>/dev/null)]"
echo "SESSION-PRESENT: [$(cat /tmp/try2.present 2>/dev/null)]"
i=0
while apk info -e jq >/dev/null 2>&1 && [ "$i" -lt 60 ]; do i=$((i + 1)); sleep 1; done
sleep 2
echo "INFO jq gone ${i}s after the session's command returned"
present SESSION-END-INFO jq
state SESSION

# Done-check: ao rm htop - a commit, and htop is gone.
ao rm htop --yes; echo "RM-RC=$?"
present RM-INFO htop
if command -v htop >/dev/null 2>&1; then echo RM-HTOP-COMMAND=present; else echo RM-HTOP-COMMAND=absent; fi
state RM
ao rm --yes busybox; echo "PROTECTED-RC=$?"
present PROTECTED-INFO busybox
state PROTECTED

# Done-check: ao chromium - a plain install into the root, no second root bootstrapped.
ao chromium --yes > /tmp/chromium.log 2>&1; echo "CHROMIUM-RC=$?"
head -n 4 /tmp/chromium.log
echo "INFO ao chromium printed $(wc -l < /tmp/chromium.log) lines; the last:"
tail -n 3 /tmp/chromium.log
if grep -qi 'sysroot\|bootstrap' /tmp/chromium.log; then echo CHROMIUM-BOOTSTRAP=mentioned; else echo CHROMIUM-BOOTSTRAP=none; fi
if [ -e "$HOME/.local/share/@ID@/sandboxes" ]; then echo CHROMIUM-SECOND-ROOT=present; else echo CHROMIUM-SECOND-ROOT=absent; fi
present CHROMIUM-INFO chromium
echo "CHROMIUM-OWNER: [$(apk info -W /usr/bin/chromium 2>/dev/null | head -n1)]"
echo "CHROMIUM-VERSION: [$(chromium --version 2>/dev/null | head -n1)]"
state CHROMIUM
echo "INFO root filesystem: $(df -mP / | awk 'NR==2 {print $3 " MiB used, " $4 " MiB free"}')"

# One more try, which nothing removes in this boot: the machine goes down with it.
ao try jq --yes >/dev/null 2>&1; echo "LAST-TRY-RC=$?"
present LAST-TRY-INFO jq
state LAST
GUEST
)
export CMD_TIMEOUT=1800
boot "$script2"

if [ "$rc" -eq 0 ] && line "$out" "SYNCED=0"; then
	ok "boot 2: the installed disk boots again and $DEFAULT_USER logs in"
else
	bad "boot 2: the installed disk boots again and $DEFAULT_USER logs in"
fi
if rline "$out" 'HTOP-VERSION: \[htop [0-9][^]]*\]' && all "$out" "REBOOT-INFO: [htop] rc=0" "REBOOT-STATE-RC=0" \
	"REBOOT-COMMITS: 3" "REBOOT-SUBJECT: add: htop" "REBOOT-STATUS-LINES: 0"; then
	ok "Done-check 4: after the reboot htop --version works, with no replay step (no new commit, /etc clean)"
else
	bad "Done-check 4: after the reboot htop --version works, with no replay step (no new commit, /etc clean)"
fi
if all "$out" "TRY-RC=0" "TRY-INFO: [jq] rc=0" "TRY-STATE-RC=0" "TRY-COMMITS: 3" "TRY-SUBJECT: add: htop" \
	"TRY-TRY-LIST: [jq ]" "TRY-STATUS-LINES: 1" "TRY-STATUS:  M apk/world" && rline "$out" 'TRY-JQ-VERSION: \[jq-[0-9][^]]*\]'; then
	ok "Done-check 5: ao try jq installs jq and leaves no /etc commit (only apk/world differs, uncommitted)"
else
	bad "Done-check 5: ao try jq installs jq and leaves no /etc commit (only apk/world differs, uncommitted)"
fi
check "ao try in the login session: the end of that session is watched for" line "$out" "TRY-WATCHED=yes"
if all "$out" "GC-RC=0" "GC-INFO: [] rc=1" "GC-STATE-RC=0" "GC-COMMITS: 3" "GC-STATUS-LINES: 0" "GC-TRY-LIST: []" "GC-TRY-RECORDS: 0"; then
	ok "Done-check 6: after rc-service os-try-gc start, apk info -e jq fails (no commit, /etc clean again)"
else
	bad "Done-check 6: after rc-service os-try-gc start, apk info -e jq fails (no commit, /etc clean again)"
fi
if all "$out" "SESSION-TRY: [rc=0]" "SESSION-PRESENT: [jq]" "SESSION-END-INFO: [] rc=1" "SESSION-STATE-RC=0" \
	"SESSION-COMMITS: 3" "SESSION-STATUS-LINES: 0" "SESSION-TRY-LIST: []" "SESSION-TRY-RECORDS: 0"; then
	ok "the session's own hook: jq tried in a session is removed once that session has ended"
else
	bad "the session's own hook: jq tried in a session is removed once that session has ended"
fi
if all "$out" "RM-RC=0" "RM-INFO: [] rc=1" "RM-HTOP-COMMAND=absent" "RM-STATE-RC=0" "RM-SUBJECT: rm: htop" \
	"RM-COMMITS: 4" "RM-STATUS-LINES: 0" && rline "$out" 'RM-WORLD-LOG: [0-9a-f]{7,40} rm: htop'; then
	ok "Done-check 7: ao rm htop commits (rm: htop) and htop is gone, /etc clean"
else
	bad "Done-check 7: ao rm htop commits (rm: htop) and htop is gone, /etc clean"
fi
if all "$out" "PROTECTED-RC=1" "PROTECTED-INFO: [busybox] rc=0" "PROTECTED-COMMITS: 4" "PROTECTED-STATUS-LINES: 0" &&
	has "$out" "ao rm: busybox is protected"; then
	ok "ao rm of a protected package is refused with a reason, and changes nothing"
else
	bad "ao rm of a protected package is refused with a reason, and changes nothing"
fi
if all "$out" "CHROMIUM-RC=0" "ao: route core: chromium" "CHROMIUM-BOOTSTRAP=none" "CHROMIUM-SECOND-ROOT=absent" \
	"CHROMIUM-INFO: [chromium] rc=0" && rline "$out" 'CHROMIUM-OWNER: \[/usr/bin/chromium .*is owned by chromium-[0-9][^]]*\]'; then
	ok "Done-check 8: ao chromium installs the package directly into the root, no sysroot bootstrap step"
else
	bad "Done-check 8: ao chromium installs the package directly into the root, no sysroot bootstrap step"
fi
check "Done-check 9: chromium --version prints" rline "$out" 'CHROMIUM-VERSION: \[Chromium [0-9][^]]*\]'
if all "$out" "CHROMIUM-STATE-RC=0" "CHROMIUM-SUBJECT: add: chromium" "CHROMIUM-COMMITS: 5" "CHROMIUM-STATUS-LINES: 0"; then
	ok "ao chromium is one commit (add: chromium) holding what it changed in /etc, git status clean"
else
	bad "ao chromium is one commit (add: chromium) holding what it changed in /etc, git status clean"
fi
if all "$out" "LAST-TRY-RC=0" "LAST-TRY-INFO: [jq] rc=0" "LAST-STATE-RC=0" "LAST-COMMITS: 5" "LAST-TRY-LIST: [jq ]"; then
	ok "jq is tried once more and still installed when the machine goes down"
else
	bad "jq is tried once more and still installed when the machine goes down"
fi

# --- 4. boot 3: no network interface at all. ---
script3=$(cat <<'GUEST'
echo "NET-ADDR: [$(ip -4 addr show eth0 2>/dev/null | awk '/inet / {print $2}')]"
echo "CHROMIUM-VERSION: [$(chromium --version 2>/dev/null | head -n1)]"
present BOOT-GC-INFO jq
state BOOT-GC
ao --yes htop; echo "OFFLINE-RC=$?"
ao try --yes jq; echo "OFFLINE-TRY-RC=$?"
present OFFLINE-INFO htop
present OFFLINE-TRY-INFO jq
state OFFLINE
GUEST
)
unset NET
export CMD_TIMEOUT=600
boot "$script3"

if [ "$rc" -eq 0 ] && all "$out" "NET-ADDR: []" "SYNCED=0"; then
	ok "boot 3: the installed disk boots with no network interface and $DEFAULT_USER logs in"
else
	bad "boot 3: the installed disk boots with no network interface and $DEFAULT_USER logs in"
fi
check "chromium --version still prints after a reboot" rline "$out" 'CHROMIUM-VERSION: \[Chromium [0-9][^]]*\]'
if all "$out" "BOOT-GC-INFO: [] rc=1" "BOOT-GC-STATE-RC=0" "BOOT-GC-COMMITS: 5" "BOOT-GC-STATUS-LINES: 0" \
	"BOOT-GC-TRY-LIST: []" "BOOT-GC-TRY-RECORDS: 0"; then
	ok "os-try-gc at boot: the jq left tried in boot 2 is gone, no commit, /etc clean"
else
	bad "os-try-gc at boot: the jq left tried in boot 2 is gone, no commit, /etc clean"
fi
if all "$out" "OFFLINE-RC=1" "OFFLINE-TRY-RC=1" &&
	[ "$(printf '%s\n' "$out" | grep -cxF 'ao: offline: the package repositories cannot be reached; nothing was changed')" -eq 2 ]; then
	ok "offline: ao and ao try each say so in one line and exit 1"
else
	bad "offline: ao and ao try each say so in one line and exit 1"
fi
if all "$out" "OFFLINE-INFO: [] rc=1" "OFFLINE-TRY-INFO: [] rc=1" "OFFLINE-STATE-RC=0" "OFFLINE-COMMITS: 5" \
	"OFFLINE-SUBJECT: add: chromium" "OFFLINE-STATUS-LINES: 0" "OFFLINE-TRY-LIST: []" "OFFLINE-TRY-RECORDS: 0"; then
	ok "offline: nothing installed, no commit, /etc clean, nothing recorded as tried"
else
	bad "offline: nothing installed, no commit, /etc clean, nothing recorded as tried"
fi

# --- 5. boot 4, with a network interface: what a review of T05.2 found. ---
script4=$(cat <<'GUEST'
state REVIEW
# `script` gives a command a terminal and a session of its own (the two sessions below).
ao util-linux-misc --yes >/tmp/script-pkg.log 2>&1; echo "SCRIPT-PKG-RC=$?"
tail -n 1 /tmp/script-pkg.log

doas sh -s <<'ROOTSH'
export HOME=/root GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
g() { /usr/bin/git -C /etc "$@"; }

# 1. Two requests at the same time, for packages that need no other package (each commit
# is then the world file and its lock file, T05.11, and nothing else). This stand-in for git (first on the PATH the root half
# gives git) orders their git steps: where nothing serialises the requests, the second one
# stages its world file between the first one's staging and the first one's commit. A
# request that is waiting for the other (it says so in its log) cannot stage, and the first
# goes on at once. (The staging meant is the one that builds the commit; the second
# update-index of a request, on the copy of the repository's index, is not held up.)
if [ -e /usr/sbin/git ] || [ /usr/sbin -ef /usr/bin ] || [ ! -x /usr/bin/git ]; then
	echo RACE-SETUP=impossible
	exit 1
fi
echo RACE-SETUP=ok
cat > /usr/sbin/git <<'WRAP'
#!/bin/sh
d=/run/ao-race
real=/usr/bin/git
[ -d "$d" ] || exec "$real" "$@"
waiting() { grep -qs 'waiting for it' "$d"/a.log "$d"/b.log; }
case " $* " in
*" update-index "*)
	"$real" "$@"; rc=$?
	case "${GIT_INDEX_FILE:-}" in */index.pending.*) exit "$rc" ;; esac
	if mkdir "$d/first" 2>/dev/null; then
		i=0; until [ -e "$d/second" ] || waiting || [ "$i" -ge 600 ]; do i=$((i + 1)); sleep 0.1; done
	else
		: > "$d/second"
		i=0; until [ -e "$d/committed" ] || [ "$i" -ge 100 ]; do i=$((i + 1)); sleep 0.1; done
	fi
	exit "$rc" ;;
*" update-ref "*)
	"$real" "$@"; rc=$?
	: > "$d/committed"
	exit "$rc" ;;
esac
exec "$real" "$@"
WRAP
chmod 755 /usr/sbin/git
before=$(g rev-list --count HEAD)
mkdir /run/ao-race
(ao --yes tree </dev/null >/run/ao-race/a.log 2>&1; echo "rc=$?" >>/run/ao-race/a.log) &
(ao --yes figlet </dev/null >/run/ao-race/b.log 2>&1; echo "rc=$?" >>/run/ao-race/b.log) &
wait
rm -f /usr/sbin/git
echo "RACE-RC: [$(grep -h '^rc=' /run/ao-race/a.log /run/ao-race/b.log | tr '\n' ' ')]"
echo "RACE-WAITED: $(grep -l 'waiting for it' /run/ao-race/a.log /run/ao-race/b.log 2>/dev/null | wc -l)"
echo "RACE-INSTALLED: [$(apk info -e tree figlet | sort | tr '\n' ' ')]"
echo "RACE-NEW-COMMITS: $(($(g rev-list --count HEAD) - before))"
for p in tree figlet; do
	c=$(g log --format=%h --fixed-strings --grep="add: $p" | head -n1)
	echo "RACE-COMMITS-$p: $(g log --format=%s | grep -cx "add: $p")"
	echo "RACE-WORLD-$p: [$(g show --format= -U0 "${c:-none}" -- apk/world 2>/dev/null | grep '^[+-][^+-]' | tr '\n' ' ')]"
	echo "RACE-FILES-$p: [$(g show --format= --name-only "${c:-none}" 2>/dev/null | tr '\n' ' ')]"
	echo "RACE-LOCK-$p: [$(g show --format= -U0 "${c:-none}" -- apk/world.lock 2>/dev/null | grep '^[+-][^+#-]' | sed 's/=.*//' | tr '\n' ' ')]"
done
echo "RACE-HEAD-WORLD: [$(g show HEAD:apk/world | grep -x -e tree -e figlet | sort | tr '\n' ' ')]"
echo "RACE-STATUS-LINES: $(g status --porcelain --untracked-files=all | wc -l)"
sed 's/^/RACE-LOG-A: /' /run/ao-race/a.log | grep -v 'Installing\|Executing\|^RACE-LOG-A: OK:'
sed 's/^/RACE-LOG-B: /' /run/ao-race/b.log | grep -v 'Installing\|Executing\|^RACE-LOG-B: OK:'
rm -f /run/ao-race/a.log /run/ao-race/b.log /run/ao-race/second /run/ao-race/committed
rmdir /run/ao-race/first /run/ao-race

# The holder of the lock is killed: the request that waits for it gets the lock. apk's own
# database lock, held here, keeps the first request inside its transaction meanwhile.
flock -x /lib/apk/db/lock sh -c 'until [ -e /run/ao-kill-release ]; do sleep 0.2; done' &
sleep 1
ao --yes pv </dev/null >/tmp/kill-a.log 2>&1 &
victim=$!
i=0
until pgrep -f 'apk --wait 60 --no-progress add' >/dev/null || [ "$i" -ge 120 ]; do i=$((i + 1)); sleep 1; done
echo "KILL-HOLDER-IN-APK: $(pgrep -f 'apk --wait 60 --no-progress add' | wc -l)"
ao --yes dos2unix </dev/null >/tmp/kill-b.log 2>&1 &
second=$!
i=0
until grep -q 'waiting for it' /tmp/kill-b.log || [ "$i" -ge 120 ]; do i=$((i + 1)); sleep 1; done
echo "KILL-SECOND-WAITS: $(grep -c 'waiting for it' /tmp/kill-b.log)"
kill -9 "$victim"; echo "KILL-RC=$?"
pkill -9 -f 'apk --wait 60 --no-progress add'
: > /run/ao-kill-release
wait "$second"; echo "KILL-SECOND-RC=$?"
wait
rm -f /run/ao-kill-release
echo "KILL-INSTALLED: [$(apk info -e pv dos2unix | sort | tr '\n' ' ')]"
echo "KILL-SUBJECT: $(g log -1 --format=%s)"
echo "KILL-STATUS-LINES: $(g status --porcelain --untracked-files=all | wc -l)"

# 2. The cleanup after a try and the record in /etc. tree is committed (above); it gets a
# stale try record, and jq is really being tried.
ao try --yes jq </dev/null >/dev/null 2>&1; echo "GCR-TRY-RC=$?"
: > /var/lib/@ID@/try/tree
# The record cannot be read: the object store of the /etc repository is out of reach.
mv /etc/.git/objects /etc/.git/objects.off
/usr/libexec/os/ao-priv gc >/tmp/gcr.log 2>&1; echo "GCR-UNREADABLE-RC=$?"
mv /etc/.git/objects.off /etc/.git/objects
echo "GCR-UNREADABLE-LINES: $(wc -l < /tmp/gcr.log)"
sed 's/^/GCR-UNREADABLE-LOG: /' /tmp/gcr.log
echo "GCR-UNREADABLE-INSTALLED: [$(apk info -e jq tree | sort | tr '\n' ' ')]"
echo "GCR-UNREADABLE-RECORDS: [$(ls /var/lib/@ID@/try | tr '\n' ' ')]"
# The record can be read again: it protects the committed package, whatever its try record
# says; what is really only tried goes.
rc-service os-try-gc start >/dev/null 2>&1; echo "GCR-READABLE-RC=$?"
echo "GCR-READABLE-INSTALLED: [$(apk info -e jq tree | sort | tr '\n' ' ')]"
echo "GCR-READABLE-RECORDS: [$(ls /var/lib/@ID@/try | tr '\n' ' ')]"
echo "GCR-STATUS-LINES: $(g status --porcelain --untracked-files=all | wc -l)"
ROOTSH
echo "REVIEW-ROOT-RC=$?"

# 3. Two sessions of the user, both through doas with the password typed: this login
# session (S1) and one on a terminal of its own (S2), which ends while S1 goes on. The end
# of S2 removes what S2 tried and leaves what S1 tried.
ao try --yes htop; echo "SES-TRY1-RC=$?"
script -qec "ao try --yes jq; echo SES-TRY2-RC=\$?; apk info -e jq | sed 's/^/SES-TRY2-PRESENT: /'; awk '{print \"SES-S2-SID: \" \$6}' /proc/self/stat" /dev/null
echo "SES-SCRIPT-RC=$?"
sid=$(awk '{print $6}' /proc/self/stat)
echo "SES-S1-SID: $sid"
i=0
while apk info -e jq >/dev/null 2>&1 && [ "$i" -lt 60 ]; do i=$((i + 1)); sleep 1; done
sleep 3
echo "INFO jq gone ${i}s after session S2 ended"
echo "SES-AFTER-S2: [$(apk info -e htop jq | sort | tr '\n' ' ')]"
echo "SES-WATCHERS: $(ps -o args | grep -c '[a]o-priv watch')"
if ps -o args | grep -q "[a]o-priv watch $sid "; then echo SES-S1-WATCHED=yes; else echo SES-S1-WATCHED=no; fi
doas sh -s "$sid" <<'ROOTSH'
echo "SES-RECORDS: [$(ls /var/lib/@ID@/try | tr '\n' ' ')]"
case "$(tr '\0' ' ' < /var/lib/@ID@/try/htop)" in "$1 "[0-9]*) echo SES-HTOP-OWNER=S1 ;; *) echo SES-HTOP-OWNER=other ;; esac
echo "SES-TRY-LIST: [$(cat /run/@ID@/try.list 2>/dev/null | tr '\n' ' ')]"
# The collection of everything (the service) still removes what S1 tried.
rc-service os-try-gc start >/dev/null 2>&1; echo "SES-GC-RC=$?"
ROOTSH
echo "SES-AFTER-GC: [$(apk info -e htop jq | sort | tr '\n' ' ')]"
state REVIEW-END
GUEST
)
export NET=1
export CMD_TIMEOUT=900
boot "$script4"
unset NET

if [ "$rc" -eq 0 ] && all "$out" "SYNCED=0" "REVIEW-STATE-RC=0" "REVIEW-COMMITS: 5" "REVIEW-STATUS-LINES: 0" \
	"SCRIPT-PKG-RC=0" "REVIEW-ROOT-RC=0"; then
	ok "boot 4: the installed disk boots with a network interface, /etc as boot 3 left it"
else
	bad "boot 4: the installed disk boots with a network interface, /etc as boot 3 left it"
fi
if all "$out" "RACE-SETUP=ok" "RACE-RC: [rc=0 rc=0 ]" "RACE-WAITED: 1" "RACE-INSTALLED: [figlet tree ]"; then
	ok "two requests at once: one says it waits for the other, both succeed, both packages are installed"
else
	bad "two requests at once: one says it waits for the other, both succeed, both packages are installed"
fi
if all "$out" "RACE-NEW-COMMITS: 2" "RACE-COMMITS-tree: 1" "RACE-WORLD-tree: [+tree ]" "RACE-FILES-tree: [apk/world apk/world.lock ]" \
	"RACE-LOCK-tree: [+tree ]" "RACE-COMMITS-figlet: 1" "RACE-WORLD-figlet: [+figlet ]" "RACE-FILES-figlet: [apk/world apk/world.lock ]" \
	"RACE-LOCK-figlet: [+figlet ]" "RACE-HEAD-WORLD: [figlet tree ]" "RACE-STATUS-LINES: 0"; then
	ok "two requests at once: two commits, add: tree holds tree and add: figlet holds figlet (world file and lock file), nothing else; /etc clean"
else
	bad "two requests at once: two commits, add: tree holds tree and add: figlet holds figlet (world file and lock file), nothing else; /etc clean"
fi
if all "$out" "KILL-HOLDER-IN-APK: 1" "KILL-SECOND-WAITS: 1" "KILL-RC=0" "KILL-SECOND-RC=0" "KILL-INSTALLED: [dos2unix pv ]" \
	"KILL-SUBJECT: add: dos2unix" "KILL-STATUS-LINES: 0"; then
	ok "the request holding the lock is killed: the waiting one gets the lock and completes, /etc clean"
else
	bad "the request holding the lock is killed: the waiting one gets the lock and completes, /etc clean"
fi
if all "$out" "GCR-TRY-RC=0" "GCR-UNREADABLE-RC=1" "GCR-UNREADABLE-LINES: 1" "GCR-UNREADABLE-INSTALLED: [jq tree ]" \
	"GCR-UNREADABLE-RECORDS: [jq tree ]" &&
	rline "$out" 'GCR-UNREADABLE-LOG: ao: cannot read the package record of /etc \(.*\); nothing was removed and the try records are kept'; then
	ok "cleanup, record unreadable: fails in one line, removes nothing, keeps every try record"
else
	bad "cleanup, record unreadable: fails in one line, removes nothing, keeps every try record"
fi
if all "$out" "GCR-READABLE-RC=0" "GCR-READABLE-INSTALLED: [tree ]" "GCR-READABLE-RECORDS: []" "GCR-STATUS-LINES: 0"; then
	ok "cleanup, record readable: the committed tree stays despite its stale try record, the tried jq goes"
else
	bad "cleanup, record readable: the committed tree stays despite its stale try record, the tried jq goes"
fi
s1=$(printf '%s\n' "$out" | sed -n 's/^SES-S1-SID: //p' | tail -n1)
s2=$(printf '%s\n' "$out" | sed -n 's/^SES-S2-SID: //p' | tail -n1)
if all "$out" "SES-TRY1-RC=0" "SES-TRY2-RC=0" "SES-TRY2-PRESENT: jq" "SES-SCRIPT-RC=0" &&
	rline "$out" 'SES-S1-SID: [0-9]+' && rline "$out" 'SES-S2-SID: [0-9]+' && [ "$s1" != "$s2" ]; then
	ok "two sessions of $DEFAULT_USER each try a package through doas (htop in S1, jq in S2)"
else
	bad "two sessions of $DEFAULT_USER each try a package through doas (htop in S1, jq in S2)"
fi
if all "$out" "SES-AFTER-S2: [htop ]" "SES-RECORDS: [htop ]" "SES-TRY-LIST: [htop ]" "SES-HTOP-OWNER=S1" \
	"SES-WATCHERS: 1" "SES-S1-WATCHED=yes"; then
	ok "S2 ends: its jq is removed, the htop of the live session S1 stays, recorded as S1's and still watched"
else
	bad "S2 ends: its jq is removed, the htop of the live session S1 stays, recorded as S1's and still watched"
fi
if all "$out" "SES-GC-RC=0" "SES-AFTER-GC: []" "REVIEW-END-STATE-RC=0" "REVIEW-END-COMMITS: 10" "REVIEW-END-STATUS-LINES: 0" \
	"REVIEW-END-TRY-LIST: []" "REVIEW-END-TRY-RECORDS: 0"; then
	ok "the service still removes every try, S1's included; five commits in this boot (pv, whose ao was killed, has one), /etc clean"
else
	bad "the service still removes every try, S1's included; five commits in this boot (pv, whose ao was killed, has one), /etc clean"
fi

check "no generated secret in any captured output or serial log" [ "$leaked" -eq 0 ]

if [ "$fail" -eq 0 ]; then echo "ao.sh: all checks passed"; else echo "ao.sh: FAILURES above" >&2; fi
exit "$fail"
