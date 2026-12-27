#!/bin/sh
# T06.1 end-to-end: the Claude Code install route on an installed disk (D06.1, D05.7), and
# `rang agent` (D06.2).
#
#   1. test/mkinstalled.sh builds a disk through `installer run` (DOAS=1: plus a test-only
#      doas rule, so that the logged-in user can look at what only root can read);
#   2. boot 1, with no network interface: the agent is not there, `rang agent start` says it
#      is offline in one line and changes nothing;
#   3. boot 2, with a network interface: what must be refused (apk alone without the key, a
#      wrong key at the key's path, a try, no terminal and no --yes), then
#      `rang agent start --yes -- --version`, which runs `ao claude-code` and then the agent;
#      `claude --version`, `claude doctor`, the commit in /etc, `rang agent check`; a key
#      tampered with afterwards is refused too. bash comes with the agent (F54: the agent
#      runs commands with it): the same install, the same commit, and no refusal leaves it.
#      The repositories file is apk's, not text of ours: it has a comment that is not UTF-8
#      and a mode of its own from boot 1 on, and keeps both; with a change in it that is
#      not committed the install is refused; an install that fails where there was no
#      repositories file leaves none;
#   4. boot 3, the same disk again with no network interface (the reboot of the Done-check):
#      `claude --version` still prints and nothing ran to make it so.
#
# The disk is one from before bash was in the base set of the installer (T08.1): boot 1 takes
# bash out first, so that what brings it is the install of the agent.
#
# Six checks are T06.8's, their lines start "T06.8": the installed system has the shipped
# definition of the agent (/usr/share/<product id>/agents.d/claude.agent, copied by the
# installer), and `rang agent` reads it from there; after a boot /run/os/agent.state says
# `off` and is the user's, written by a service the installer made for that account;
# `rang agent use` of a stub agent, as the user, changes it and says so (the last thing of
# boot 1); after the reboot it says `off` again and the choice is still the stub (the first
# thing of boot 2, which then makes Claude Code the active agent again and removes the
# stub: the rest of the test is as it was). The rest of T06.8 is tested in the live image
# (test/agent-plugin.sh).
#
# The Done-check of T06.1 is checked clause by clause; those lines start "Done-check". Its
# last two clauses (a login by hand, and the mode of the credentials file that login
# writes) need a person and a subscription: this test never logs in, and checks instead
# that there is no credentials file when it ends.
#
# `claude doctor` is run with its output in a file, not on the terminal: it then prints its
# report as plain text and ends (on a terminal it draws a screen and waits for a key).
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
# count <text> <whole line>: how many lines of the text are exactly that line.
count() { printf '%s\n' "$1" | grep -cxF -- "$2" || true; }

# What the design names (D06.1), stated here on its own and not read from the code under
# test; the pin is the reviewed one of keys/claude-code.
REPO_URL=https://downloads.claude.ai/claude-code/apk/stable
KEY_NAME=claude-code.rsa.pub
KEY_PIN=$(awk -v k="$KEY_NAME" '$2 == k {print $1}' "$ROOT/keys/claude-code/SHA256SUMS")
case "$KEY_PIN" in
	*[!0-9a-f]* | "") echo "agent.sh: no pin for $KEY_NAME in keys/claude-code/SHA256SUMS" >&2; exit 1 ;;
esac
[ "${#KEY_PIN}" -eq 64 ] || { echo "agent.sh: the pin for $KEY_NAME is not a SHA-256" >&2; exit 1; }
# A version line of the agent: "2.1.352 (Claude Code)".
VERSION_RE='[0-9]+\.[0-9]+\.[0-9]+[^ ]* \(Claude Code\)'
OFFLINE_LINE="ao: offline: downloads.claude.ai cannot be reached for the key of the claude-code repository; nothing was changed"

mkdir -p "$ROOT/out/test"
img="$ROOT/out/test/agent-disk.img"
passf="$ROOT/out/test/agent.pass"
userpassf="$ROOT/out/test/agent.userpass"
patterns="$ROOT/out/test/agent.patterns"
cleanup() { rm -f "$img" "$passf" "$userpassf" "$patterns"; }
trap cleanup EXIT
cleanup

# scan <captured output>: neither it nor the serial log of the run that produced it may
# contain a generated secret, plain or in base64 (the form qemu.py copies files in), nor
# anything shaped like a key or token of the agent's vendor.
leaked=0
token_re='sk-ant-[A-Za-z0-9_-]{8,}|"(accessToken|refreshToken)"'
scan() {
	[ -s "$patterns" ] || return 0
	if printf '%s\n' "$1" | grep -qF -f "$patterns"; then leaked=1; fi
	if printf '%s\n' "$1" | grep -qE -- "$token_re"; then leaked=1; fi
	if [ -f "$ROOT/out/test/serial.log" ]; then
		if grep -qaF -f "$patterns" "$ROOT/out/test/serial.log"; then leaked=1; fi
		if grep -qaE -- "$token_re" "$ROOT/out/test/serial.log"; then leaked=1; fi
	fi
}

# --- 1. a fresh install, through the installer. 2 GiB: the agent is about 300 MiB on the
# root filesystem (the image file is sparse). ---
set +e
build=$(DOAS=1 SIZE_MIB=2048 USERPASS_OUT="$userpassf" "$TESTDIR/mkinstalled.sh" "$img" "$passf" 2>&1)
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
	echo "agent.sh: no installed disk, nothing to test" >&2
	exit 1
fi

export PASSPHRASE_FILE=$passf
export LOGIN_USER=$DEFAULT_USER
export LOGIN_PASS_FILE=$userpassf

# guest <script>: the script with its placeholders filled in, after the helpers every boot
# uses. state <TAG> prints, as root, what only root can read of the /etc repository and of
# the vendor repository's two files, one "<TAG>-..." line each; agent <TAG> prints, as the
# user, what there is of the agent. Root reads its script from the here-document; doas
# reads the password from the tty, where qemu.py types it. Every script ends with a sync:
# the machine is switched off, not shut down, when the script has finished.
guest() {
	{
		cat <<'HELPERS'
state() {
	doas sh -s "$1" <<'ROOTSH'
t=$1
export HOME=/root GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
echo "$t-COMMITS: $(git -C /etc rev-list --count HEAD)"
echo "$t-SUBJECT: $(git -C /etc log -1 --format=%s)"
git -C /etc status --porcelain --untracked-files=all | sed "s/^/$t-STATUS: /"
echo "$t-STATUS-LINES: $(git -C /etc status --porcelain --untracked-files=all | wc -l)"
if [ -e /etc/apk/keys/@KEY@ ]; then
	echo "$t-KEY: $(sha256sum < /etc/apk/keys/@KEY@ | cut -d' ' -f1) $(stat -c '%a %U:%G' /etc/apk/keys/@KEY@)"
else
	echo "$t-KEY: absent"
fi
echo "$t-REPO-LINES: $(grep -cxF '@URL@' /etc/apk/repositories) of $(grep -c . /etc/apk/repositories)"
echo "$t-REPO-FILE: $(stat -c '%a %U:%G' /etc/apk/repositories)"
echo "$t-WORLD: claude-code $(grep -cxF claude-code /etc/apk/world), bash $(grep -cxF bash /etc/apk/world)"
ROOTSH
	echo "$1-STATE-RC=$?"
}
agent() {
	a_out=$(apk info -e claude-code 2>/dev/null); echo "$1-PACKAGE: [$a_out] rc=$?"
	a_out=$(apk info -e bash 2>/dev/null); echo "$1-BASH: [$a_out] rc=$?"
	if [ -e /usr/bin/claude ]; then echo "$1-PROGRAM=present"; else echo "$1-PROGRAM=absent"; fi
	if [ -e "$HOME/.claude/.credentials.json" ]; then echo "$1-CREDENTIALS=present"; else echo "$1-CREDENTIALS=absent"; fi
}
HELPERS
		printf '%s\n' "$1"
		echo 'sync; echo "SYNCED=$?"'
	} | sed -e "s|@ID@|$PRODUCT_ID|g" -e "s|@USER@|$DEFAULT_USER|g" -e "s|@URL@|$REPO_URL|g" -e "s|@KEY@|$KEY_NAME|g"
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

# --- 2. boot 1, with no network interface: nothing is there yet, and nothing can be fetched. ---
script1=$(cat <<'GUEST'
echo "WHOAMI: $(id -un) $(id -u)"
echo "NET-ADDR: [$(ip -4 addr show eth0 2>/dev/null | awk '/inet / {print $2}')]"
echo "RANG: $(stat -c '%a %U:%G' /usr/bin/rang 2>/dev/null)"
# The help names the verb in either of its forms (D03.14: one line per verb, or the names
# by group once there are too many); what the verb does is the first line of its own help.
rang --help | grep -q -w agent && echo "RANG-HELP-NAMES-AGENT=yes"
rang agent --help | sed -n '1s/^rang agent: /RANG-HELP-AGENT: /p'
# T06.8: the definition of the agent is a file of the installed system, and the one read.
echo "SHIPPED-AGENT: $(stat -c '%a %U:%G' /usr/share/@ID@/agents.d/claude.agent 2>/dev/null)"
rang agent list; echo "LIST-RC=$?"
# T06.8: the state of the agent after a boot, and the service of the installer that wrote it.
echo "STATE-BOOT1: $(stat -c '%a %U' /run/os/agent.state 2>/dev/null) [$(cat /run/os/agent.state 2>/dev/null)]"
echo "STATE-DIR: $(stat -c '%a %U:%G' /run/os 2>/dev/null)"
echo "STATE-SERVICE: $(stat -c '%a %U:%G' /etc/init.d/os-agent-state 2>/dev/null) -> $(readlink /etc/runlevels/boot/os-agent-state 2>/dev/null)"
echo "STATE-SERVICE-OWNER-LINES: $(grep -c "chown $(id -u) /run/os/agent.state " /etc/init.d/os-agent-state 2>/dev/null) of $(grep -c 'chown .*agent.state' /etc/init.d/os-agent-state 2>/dev/null)"
echo "SHARE-DIRS: $(stat -c '%a %U:%G' /usr/share/@ID@ 2>/dev/null), $(stat -c '%a %U:%G' /usr/share/@ID@/agents.d 2>/dev/null)"
# From here on the test's own files in /etc are a commit of their own, so that "clean"
# below means exactly that: git status prints nothing.
doas sh -s <<'ROOTSH'
export HOME=/root GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
echo "STATE-SERVICE-TRACKED: $(git -C /etc ls-files init.d/os-agent-state runlevels/boot/os-agent-state | grep -c .)"
# bash is taken out, and with it the shell of the account: a system installed before bash
# was in the base set (T08.1). The agent must bring it (F54).
sed -i 's|:/bin/bash$|:/bin/sh|' /etc/passwd && apk del -q --no-progress --no-network bash && /usr/libexec/os/ao-priv world-lock > /etc/apk/world.lock; echo "NO-BASH-SET=$?"
# The repositories file as somebody may well have it: a comment in another encoding (apk
# reads bytes) and a mode that is not the usual one. Both are there for the whole test.
printf '# caf\351\n' >> /etc/apk/repositories && chmod 664 /etc/apk/repositories; echo "REPO-FILE-SET=$?"
git -C /etc add -A && git -C /etc commit -q -m 'test: scaffolding'; echo "SCAFFOLD-RC=$?"
ROOTSH
state BASE
agent BASE
rang agent check; echo "CHECK0-RC=$?"
rang agent check --json; echo "CHECK0-JSON-RC=$?"
rang agent start --yes -- --version; echo "OFFLINE-RC=$?"
ao --yes claude-code; echo "OFFLINE-AO-RC=$?"
agent OFFLINE
state OFFLINE
# T06.8: an agent of the person's, made the active one. Last: what is above is Claude Code's.
mkdir -p "$HOME/.config/@ID@/agents.d"
cat > "$HOME/.config/@ID@/agents.d/stub-agent.agent" <<'STUB'
agent stub-agent
check /bin/echo stub-agent 1.0
ask   /bin/echo -- {prompt}
needs none
caps  oneshot offline
perm  own
STUB
rang agent use stub-agent; echo "USE-STUB-RC=$?"
echo "STATE-USED: $(stat -c '%a %U' /run/os/agent.state 2>/dev/null) [$(cat /run/os/agent.state 2>/dev/null)]"
echo "CHOICE-USED: [$(cat "$HOME/.config/@ID@/agent" 2>/dev/null)]"
GUEST
)
unset NET
export CMD_TIMEOUT=600
boot "$script1"

if [ "$rc" -eq 0 ] && all "$out" "WHOAMI: $DEFAULT_USER 1000" "NET-ADDR: []" "SYNCED=0"; then
	ok "boot 1: the installed disk boots with no network interface and $DEFAULT_USER logs in"
else
	bad "boot 1: the installed disk boots with no network interface and $DEFAULT_USER logs in"
fi
if all "$out" "RANG: 755 root:root" "RANG-HELP-NAMES-AGENT=yes" "RANG-HELP-AGENT: list, choose, check, log in to, start and ask the coding agents"; then
	ok "the installed system has rang: rang --help names the agent verb, and rang agent --help describes it as it is"
else
	bad "the installed system has rang: rang --help names the agent verb, and rang agent --help describes it as it is"
fi
if all "$out" "SHIPPED-AGENT: 644 root:root" "LIST-RC=0" \
	"* claude: Claude Code; caps interactive oneshot tools mcp skills cost model; needs net; perm own; /usr/share/$PRODUCT_ID/agents.d/claude.agent"; then
	ok "T06.8: the installed system has the shipped definition of the agent (root's, mode 644), and rang agent list reads it from there"
else
	bad "T06.8: the installed system has the shipped definition of the agent (root's, mode 644), and rang agent list reads it from there"
fi
if all "$out" "STATE-BOOT1: 644 $DEFAULT_USER [off]" "STATE-DIR: 755 root:root"; then
	ok "T06.8: after a boot of the installed system /run/os/agent.state says off, is $DEFAULT_USER's, mode 644, in a directory that is root's"
else
	bad "T06.8: after a boot of the installed system /run/os/agent.state says off, is $DEFAULT_USER's, mode 644, in a directory that is root's"
fi
if all "$out" "STATE-SERVICE: 755 root:root -> /etc/init.d/os-agent-state" "STATE-SERVICE-OWNER-LINES: 1 of 1" "STATE-SERVICE-TRACKED: 2" \
	"SHARE-DIRS: 755 root:root, 755 root:root"; then
	ok "T06.8: the service that writes it is the installer's: root's, in the runlevel boot, in the first commit of /etc, and it names the account by its uid (1000); /usr/share/$PRODUCT_ID and agents.d are root's, mode 755"
else
	bad "T06.8: the service that writes it is the installer's: root's, in the runlevel boot, in the first commit of /etc, and it names the account by its uid (1000); /usr/share/$PRODUCT_ID and agents.d are root's, mode 755"
fi
if all "$out" "rang agent: stub-agent is the active agent now; /run/os/agent.state says stub-agent" "USE-STUB-RC=0" \
	"STATE-USED: 644 $DEFAULT_USER [stub-agent]" "CHOICE-USED: [stub-agent]"; then
	ok "T06.8: rang agent use stub-agent, as $DEFAULT_USER on the installed system, changes /run/os/agent.state to stub-agent and says so in one line"
else
	bad "T06.8: rang agent use stub-agent, as $DEFAULT_USER on the installed system, changes /run/os/agent.state to stub-agent and says so in one line"
fi
if all "$out" "NO-BASH-SET=0" "REPO-FILE-SET=0" "BASE-REPO-FILE: 664 root:root" "SCAFFOLD-RC=0" "BASE-STATE-RC=0" "BASE-COMMITS: 2" "BASE-STATUS-LINES: 0" "BASE-KEY: absent" \
	"BASE-REPO-LINES: 0 of 3" "BASE-WORLD: claude-code 0, bash 0" "BASE-PACKAGE: [] rc=1" "BASE-BASH: [] rc=1" "BASE-PROGRAM=absent" "BASE-CREDENTIALS=absent"; then
	ok "baseline: /etc clean, no agent, no bash, no vendor repository line, no vendor key, no credentials"
else
	bad "baseline: /etc clean, no agent, no bash, no vendor repository line, no vendor key, no credentials"
fi
if all "$out" "claude: not installed (install and start it with: rang agent start)" "CHECK0-RC=1" \
	'{"agent":"claude","installed":false,"version":null,"logged_in":false}' "CHECK0-JSON-RC=1"; then
	ok "rang agent check says the agent is not installed, in one line and as JSON, and exits 1"
else
	bad "rang agent check says the agent is not installed, in one line and as JSON, and exits 1"
fi
if all "$out" "OFFLINE-RC=1" "OFFLINE-AO-RC=1" "rang agent: Claude Code is not installed; installing it with: ao claude-code" &&
	[ "$(count "$out" "$OFFLINE_LINE")" -eq 2 ]; then
	ok "offline: rang agent start and ao claude-code each say so in one line and exit 1"
else
	bad "offline: rang agent start and ao claude-code each say so in one line and exit 1"
fi
if all "$out" "OFFLINE-STATE-RC=0" "OFFLINE-COMMITS: 2" "OFFLINE-STATUS-LINES: 0" "OFFLINE-KEY: absent" \
	"OFFLINE-REPO-LINES: 0 of 3" "OFFLINE-WORLD: claude-code 0, bash 0" "OFFLINE-PACKAGE: [] rc=1" "OFFLINE-BASH: [] rc=1" "OFFLINE-PROGRAM=absent"; then
	ok "offline: nothing installed (no agent, no bash), no commit, /etc clean, no key and no repository line added"
else
	bad "offline: nothing installed (no agent, no bash), no commit, /etc clean, no key and no repository line added"
fi

# --- 3. boot 2, with a network interface: the refusals, then the install. ---
script2=$(cat <<'GUEST'
# T06.8: after the reboot the state says off again and the choice is still the stub. Then
# Claude Code is the active agent again and the stub is gone: from here on, as before.
echo "STATE-BOOT2: $(stat -c '%a %U' /run/os/agent.state 2>/dev/null) [$(cat /run/os/agent.state 2>/dev/null)]"
echo "CHOICE-BOOT2: [$(cat "$HOME/.config/@ID@/agent" 2>/dev/null)]"
rang agent list | sed -n 's/^\* \([a-z0-9-]*\):.*/ACTIVE-BOOT2: \1/p'
rang agent use claude; echo "USE-CLAUDE-RC=$?"
rm "$HOME/.config/@ID@/agents.d/stub-agent.agent"; echo "STUB-REMOVED=$?"
rang agent list | sed 's/^/LIST-RESTORED: /'
i=0
until ip -4 addr show eth0 2>/dev/null | grep -q 'inet ' || [ "$i" -ge 30 ]; do i=$((i + 1)); sleep 1; done
echo "NET-ADDR: [$(ip -4 addr show eth0 2>/dev/null | awk '/inet / {print $2}')]"

# apk by itself, as root, with the repository named and its key not trusted: the index is
# signed, and without the key it is not used. Then a key that is not the pinned one, put
# where the vendor's key belongs: the caller's half of ao refuses it, and so does the root
# half when it is called directly.
doas sh -s <<'ROOTSH'
apk --no-cache --repository '@URL@' add --simulate claude-code >/tmp/nokey.log 2>&1; echo "NOKEY-APK-RC=$?"
echo "NOKEY-APK-UNTRUSTED: $(grep -c '@URL@.*UNTRUSTED' /tmp/nokey.log)"
cp "$(ls /etc/apk/keys/*.rsa.pub | head -n1)" '/etc/apk/keys/@KEY@'; echo "WRONGKEY-PLACED=$?"
echo "WRONGKEY-SHA256: $(sha256sum < '/etc/apk/keys/@KEY@' | cut -d' ' -f1)"
ROOTSH
rang agent start --yes -- --version; echo "WRONGKEY-RC=$?"
doas /usr/libexec/os/ao-priv add -- claude-code; echo "WRONGKEY-ROOT-RC=$?"
agent WRONGKEY
doas rm '/etc/apk/keys/@KEY@'; echo "WRONGKEY-REMOVED=$?"
state WRONGKEY

# A change in the repositories file that is not committed. ao commits only what its own
# run changed, so the install would be recorded without its repository line; committing
# the file would record an edit nobody asked ao to record. It is refused instead, by the
# root half, before anything is written.
doas sh -c 'echo "# a local note" >> /etc/apk/repositories'; echo "PENDING-EDIT=$?"
ao --yes claude-code; echo "PENDING-RC=$?"
agent PENDING
state PENDING

# No repositories file at all, and the record says so; an install that fails (bash is in
# no repository then). The rollback leaves no file, not an empty one, and no key. Then the
# file is brought back as it was, with its mode.
doas sh -s <<'ROOTSH'
export HOME=/root GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
git -C /etc checkout -q -- apk/repositories; echo "PENDING-UNDONE=$?"
git -C /etc rm -q apk/repositories && git -C /etc commit -q -m 'test: no repositories file'; echo "ABSENT-SETUP=$?"
/usr/libexec/os/ao-priv add -- claude-code </dev/null; echo "ABSENT-RC=$?"
if [ -e /etc/apk/repositories ]; then echo "ABSENT-AFTER: there, $(wc -c < /etc/apk/repositories) bytes"; else echo "ABSENT-AFTER: absent"; fi
if [ -e '/etc/apk/keys/@KEY@' ]; then echo "ABSENT-KEY: there"; else echo "ABSENT-KEY: absent"; fi
echo "ABSENT-STATUS-LINES: $(git -C /etc status --porcelain --untracked-files=all | wc -l)"
echo "ABSENT-LEFTOVERS: $(ls -A /etc/apk /etc/apk/keys | grep -c 'ao-tmp')"
echo "ABSENT-BASH: [$(apk info -e bash 2>/dev/null)]"
git -C /etc reset -q --hard HEAD~1 && chmod 664 /etc/apk/repositories; echo "ABSENT-UNDONE=$?"
ROOTSH

# A vendor's package is installed, never tried; and nothing is installed unasked.
ao try --yes claude-code; echo "TRY-RC=$?"
rang agent start </dev/null; echo "NOYES-RC=$?"
rang agent login </dev/null; echo "LOGIN-NOTTY-RC=$?"
agent REFUSED
state REFUSED

# Done-check: rang agent start (--yes: nobody is asked) runs ao claude-code, then the agent,
# here with --version as the agent's own argument.
rang agent start --yes -- --version; echo "START-RC=$?"
agent INSTALL
state INSTALL
echo "VERSION: [$(claude --version 2>/dev/null | head -n1)]"
# F54: the agent runs commands with bash; this is the form it starts one in.
b_out=$(bash --noprofile --norc -o pipefail -c 'echo ok' 2>&1); echo "BASH-RUN: [$b_out] rc=$?"
echo "CLAUDE-BIN: $(stat -L -c '%a %U:%G' /usr/bin/claude 2>/dev/null) $(($(stat -L -c %s /usr/bin/claude 2>/dev/null || echo 0) / 1048576)) MiB"
echo "OWNER: [$(apk info -W /usr/bin/claude 2>/dev/null | head -n1)]"

# Done-check: claude doctor, its report in a file (no terminal: plain text, no key awaited).
timeout 180 claude doctor </dev/null >/tmp/doctor.log 2>&1; echo "DOCTOR-RC=$?"
# Colour sequences, should there be any, are taken out before the lines are picked.
tr -d '\033\r' < /tmp/doctor.log > /tmp/doctor.txt
sed -E -n -e 's/\[[0-9;]*m//g' -e 's/[[:space:]]+$//' \
	-e 's/^[^A-Za-z]*((Running|Platform|Path|Package manager|Auto-updates|Search): .*)$/DOCTOR: \1/p' /tmp/doctor.txt
if ! grep -q 'Package manager: ' /tmp/doctor.txt; then
	echo "INFO claude doctor printed no package manager line; its first lines:"
	head -n 30 /tmp/doctor.txt | cat -v | cut -c1-160 | sed 's/^/DOCTOR-LOG: /'
fi
rm -f /tmp/doctor.log /tmp/doctor.txt

# The commit of the install, as root: its files, the repository line and the key in it.
doas sh -s <<'ROOTSH'
export HOME=/root GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
git -C /etc show --name-only --format= HEAD | sed 's/^/COMMIT-FILE: /'
echo "INFO the commit of the install changes $(git -C /etc show --name-only --format= HEAD | grep -c .) files"
echo "COMMIT-REPO-LINE: $(git -C /etc show HEAD:apk/repositories | grep -cxF '@URL@')"
echo "COMMIT-KEY: $(git -C /etc show 'HEAD:apk/keys/@KEY@' | sha256sum | cut -d' ' -f1)"
echo "COMMIT-WORLD: claude-code $(git -C /etc show HEAD:apk/world | grep -cxF claude-code), bash $(git -C /etc show HEAD:apk/world | grep -cxF bash)"
git -C /etc show --format= HEAD -- apk/world | sed -n 's/^\([+-][^+-].*\)$/COMMIT-WORLD-DIFF: \1/p'
# The repositories file: what it was before the install, byte for byte, and the line.
r_want=$({ git -C /etc show HEAD~1:apk/repositories; echo '@URL@'; } | sha256sum | cut -d' ' -f1)
r_disk=$(sha256sum < /etc/apk/repositories | cut -d' ' -f1)
r_head=$(git -C /etc show HEAD:apk/repositories | sha256sum | cut -d' ' -f1)
if [ "$r_want" = "$r_disk" ] && [ "$r_disk" = "$r_head" ]; then echo "REPO-BYTES: the old bytes and the line, on disk and in the commit"; else echo "REPO-BYTES: differ ($r_want $r_disk $r_head)"; fi
echo "REPO-COMMENT: $(od -An -tx1 /etc/apk/repositories | tr -d ' \n' | grep -c '2320636166e90a')"
ROOTSH

rang agent check; echo "CHECK-RC=$?"
rang agent check --json; echo "CHECK-JSON-RC=$?"
rang agent start -- --version; echo "START-AGAIN-RC=$?"
ao --yes claude-code; echo "AGAIN-RC=$?"
state AGAIN

# A key tampered with after the install is refused as well; the commit has the real one.
doas sh -c 'echo >> /etc/apk/keys/@KEY@'; echo "TAMPER=$?"
ao --yes claude-code; echo "TAMPERED-RC=$?"
state TAMPERED
doas sh -s <<'ROOTSH'
export HOME=/root GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
git -C /etc checkout -q -- 'apk/keys/@KEY@'; echo "RESTORE-RC=$?"
ROOTSH
state RESTORED
agent END
echo "INFO root filesystem: $(df -mP / | awk 'NR==2 {print $3 " MiB used, " $4 " MiB free"}')"
echo "INFO names in ~/.claude: [$(ls -A "$HOME/.claude" 2>/dev/null | tr '\n' ' ')]"
GUEST
)
export NET=1
export CMD_TIMEOUT=1800
boot "$script2"
unset NET

if [ "$rc" -eq 0 ] && line "$out" "SYNCED=0" && rline "$out" 'NET-ADDR: \[[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+/[0-9]+\]'; then
	ok "boot 2: the installed disk boots with a network interface and gets an address"
else
	bad "boot 2: the installed disk boots with a network interface and gets an address"
fi
if all "$out" "STATE-BOOT2: 644 $DEFAULT_USER [off]" "CHOICE-BOOT2: [stub-agent]" "ACTIVE-BOOT2: stub-agent"; then
	ok "T06.8: after a reboot /run/os/agent.state says off again ($DEFAULT_USER's, mode 644), and the recorded choice is still stub-agent"
else
	bad "T06.8: after a reboot /run/os/agent.state says off again ($DEFAULT_USER's, mode 644), and the recorded choice is still stub-agent"
fi
if all "$out" "rang agent: claude is the active agent now; /run/os/agent.state says off (claude is not installed)" "USE-CLAUDE-RC=0" "STUB-REMOVED=0" \
	"LIST-RESTORED: * claude: Claude Code; caps interactive oneshot tools mcp skills cost model; needs net; perm own; /usr/share/$PRODUCT_ID/agents.d/claude.agent" &&
	[ "$(printf '%s\n' "$out" | grep -c '^LIST-RESTORED: ')" -eq 1 ]; then
	ok "T06.8: rang agent use claude, not installed yet: the state file says off and the line says why; claude is the only agent and the active one again"
else
	bad "T06.8: rang agent use claude, not installed yet: the state file says off and the line says why; claude is the only agent and the active one again"
fi
if rline "$out" 'NOKEY-APK-RC=[1-9][0-9]*' && rline "$out" 'NOKEY-APK-UNTRUSTED: [1-9][0-9]*'; then
	ok "apk alone, without the vendor's key, does not trust the repository index (UNTRUSTED signature)"
else
	bad "apk alone, without the vendor's key, does not trust the repository index (UNTRUSTED signature)"
fi
# refusal <sha256>: the line ao prints for a file at the key's path with that SHA-256.
refusal() {
	echo "ao: /etc/apk/keys/$KEY_NAME is not the signing key pinned for the claude-code repository (sha256 $1, pinned $KEY_PIN); refused, nothing was changed"
}
wrong=$(printf '%s\n' "$out" | sed -n 's/^WRONGKEY-SHA256: \([0-9a-f]\{64\}\)$/\1/p' | head -n1)
if [ -n "$wrong" ] && [ "$wrong" != "$KEY_PIN" ] &&
	all "$out" "WRONGKEY-PLACED=0" "WRONGKEY-RC=1" "WRONGKEY-ROOT-RC=1" "WRONGKEY-PACKAGE: [] rc=1" "WRONGKEY-BASH: [] rc=1" "WRONGKEY-PROGRAM=absent" &&
	[ "$(count "$out" "$(refusal "$wrong")")" -eq 2 ]; then
	ok "a wrong key at the key's path: refused by ao and by its root half, each in one line naming the pin; nothing installed (no agent, no bash)"
else
	bad "a wrong key at the key's path: refused by ao and by its root half, each in one line naming the pin; nothing installed (no agent, no bash)"
fi
if all "$out" "WRONGKEY-REMOVED=0" "WRONGKEY-STATE-RC=0" "WRONGKEY-COMMITS: 2" "WRONGKEY-STATUS-LINES: 0" \
	"WRONGKEY-REPO-LINES: 0 of 3" "WRONGKEY-WORLD: claude-code 0, bash 0"; then
	ok "the refusal changed nothing: no commit, no repository line, /etc clean once the wrong key is taken away"
else
	bad "the refusal changed nothing: no commit, no repository line, /etc clean once the wrong key is taken away"
fi
pending_line="ao: /etc/apk/repositories has changes that are not committed (git -C /etc status): commit them or take them back first, the install records that file as it is; nothing was changed"
if all "$out" "PENDING-EDIT=0" "PENDING-RC=1" "$pending_line" "PENDING-STATE-RC=0" "PENDING-COMMITS: 2" "PENDING-STATUS-LINES: 1" \
	"PENDING-STATUS:  M apk/repositories" "PENDING-KEY: absent" "PENDING-REPO-LINES: 0 of 4" "PENDING-WORLD: claude-code 0, bash 0" \
	"PENDING-PACKAGE: [] rc=1" "PENDING-BASH: [] rc=1" "PENDING-UNDONE=0"; then
	ok "an uncommitted change in /etc/apk/repositories: the install is refused in one line naming the file, before anything is written; the edit is neither committed nor lost"
else
	bad "an uncommitted change in /etc/apk/repositories: the install is refused in one line naming the file, before anything is written; the edit is neither committed nor lost"
fi
if all "$out" "ABSENT-SETUP=0" "ABSENT-RC=1" "ao: installing claude-code bash failed (apk's own messages are above); nothing was changed" \
	"ABSENT-AFTER: absent" "ABSENT-KEY: absent" "ABSENT-STATUS-LINES: 0" "ABSENT-LEFTOVERS: 0" "ABSENT-BASH: []" "ABSENT-UNDONE=0" &&
	[ "$(count "$out" "ao: installing claude-code bash failed; trying once more")" -eq 1 ]; then
	ok "no repositories file and an install that fails: after the rollback there is no file (not an empty one), no key, nothing uncommitted, and it is true that nothing was changed"
else
	bad "no repositories file and an install that fails: after the rollback there is no file (not an empty one), no key, nothing uncommitted, and it is true that nothing was changed"
fi
if all "$out" "TRY-RC=1" "NOYES-RC=2" "LOGIN-NOTTY-RC=2" "REFUSED-PACKAGE: [] rc=1" "REFUSED-BASH: [] rc=1" "REFUSED-STATE-RC=0" "REFUSED-COMMITS: 2" \
	"REFUSED-STATUS-LINES: 0" "REFUSED-KEY: absent" "REFUSED-REPO-LINES: 0 of 3" "REFUSED-WORLD: claude-code 0, bash 0" "REFUSED-CREDENTIALS=absent" "REFUSED-REPO-FILE: 664 root:root" &&
	has "$out" "ao try: claude-code comes from its vendor's repository" &&
	has "$out" "ao: not confirmed: pass --yes where there is no terminal to ask on; nothing was changed" &&
	has "$out" "rang agent login: needs a terminal"; then
	ok "ao try claude-code (1), rang agent start with nobody to ask (2) and rang agent login without a terminal (2) are refused and change nothing (no agent, no bash)"
else
	bad "ao try claude-code (1), rang agent start with nobody to ask (2) and rang agent login without a terminal (2) are refused and change nothing (no agent, no bash)"
fi

if all "$out" "START-RC=0" "rang agent: Claude Code is not installed; installing it with: ao claude-code" "ao: route core: claude-code bash" \
	"ao: claude-code is installed together with bash: it needs it to do its work, and its package does not say so" \
	"INSTALL-PACKAGE: [claude-code] rc=0" "INSTALL-BASH: [bash] rc=0" "INSTALL-PROGRAM=present" &&
	rline "$out" 'ao: installed claude-code bash; recorded in /etc as [0-9a-f]{7,40} add: claude-code bash' &&
	rline "$out" 'ao: plan: install [0-9]+ packages? \(afterwards: .+\)' &&
	has "$out" "ao: claude-code is published in its vendor's own repository; installing it adds to /etc/apk the repository $REPO_URL and its signing key $KEY_NAME (sha256 $KEY_PIN)"; then
	ok "Done-check 1: rang agent start runs ao claude-code (route, bash with it, repository, key pin and plan shown; installed and recorded)"
else
	bad "Done-check 1: rang agent start runs ao claude-code (route, bash with it, repository, key pin and plan shown; installed and recorded)"
fi
# The agent's own line, printed by `rang agent start --yes -- --version` after the install
# and again by the second start, and the same line from `claude --version`.
version=$(printf '%s\n' "$out" | sed -n 's/^VERSION: \[\(.*\)\]$/\1/p' | head -n1)
if printf '%s\n' "$version" | grep -qxE -- "$VERSION_RE" && [ "$(count "$out" "$version")" -ge 2 ] && line "$out" "START-AGAIN-RC=0"; then
	ok "Done-check 2: claude --version prints a version ($version), and rang agent start -- --version starts the agent, which prints the same"
else
	bad "Done-check 2: claude --version prints a version (${version:-none}), and rang agent start -- --version starts the agent, which prints the same"
fi
# The report's own exit status is printed, not judged: what the Done-check asks for is the line.
if rline "$out" 'DOCTOR-RC=[0-9]+' && rline "$out" 'DOCTOR: Package manager: apk( .*)?'; then
	ok "Done-check 3: claude doctor shows Package manager: apk"
else
	bad "Done-check 3: claude doctor shows Package manager: apk"
fi
check "F54: on the installed system bash --noprofile --norc -o pipefail -c 'echo ok' prints ok" line "$out" "BASH-RUN: [ok] rc=0"
if all "$out" "COMMIT-FILE: apk/keys/$KEY_NAME" "COMMIT-FILE: apk/repositories" "COMMIT-FILE: apk/world" "COMMIT-FILE: apk/world.lock" \
	"COMMIT-REPO-LINE: 1" "COMMIT-KEY: $KEY_PIN" "COMMIT-WORLD: claude-code 1, bash 1" "COMMIT-WORLD-DIFF: +claude-code" "COMMIT-WORLD-DIFF: +bash" \
	"INSTALL-SUBJECT: add: claude-code bash" "INSTALL-COMMITS: 3" &&
	[ "$(printf '%s\n' "$out" | grep -c '^COMMIT-WORLD-DIFF: ')" -eq 2 ]; then
	ok "the install is one commit (add: claude-code bash) holding the repository line, the key (the pinned SHA-256), the two world lines, claude-code and bash, and the lock file (T05.11)"
else
	bad "the install is one commit (add: claude-code bash) holding the repository line, the key (the pinned SHA-256), the two world lines, claude-code and bash, and the lock file (T05.11)"
fi
if all "$out" "REPO-BYTES: the old bytes and the line, on disk and in the commit" "REPO-COMMENT: 1" "INSTALL-REPO-FILE: 664 root:root" "RESTORED-REPO-FILE: 664 root:root"; then
	ok "the repositories file keeps every byte (a comment that is not UTF-8), its mode (664) and its owner; the line is added after them, on disk and in the commit"
else
	bad "the repositories file keeps every byte (a comment that is not UTF-8), its mode (664) and its owner; the line is added after them, on disk and in the commit"
fi
if all "$out" "INSTALL-STATE-RC=0" "INSTALL-STATUS-LINES: 0" "INSTALL-KEY: $KEY_PIN 644 root:root" "INSTALL-REPO-LINES: 1 of 4" "INSTALL-WORLD: claude-code 1, bash 1"; then
	ok "git -C /etc status is clean after the install; the key on disk is the pinned one, root-owned, mode 644"
else
	bad "git -C /etc status is clean after the install; the key on disk is the pinned one, root-owned, mode 644"
fi
if rline "$out" 'OWNER: \[/usr/bin/claude .*is owned by claude-code-[0-9][^]]*\]' && rline "$out" 'CLAUDE-BIN: [0-7]+ root:root [1-9][0-9]* MiB'; then
	ok "/usr/bin/claude is a file of the apk package claude-code, in the root, root-owned"
else
	bad "/usr/bin/claude is a file of the apk package claude-code, in the root, root-owned"
fi
if all "$out" "CHECK-RC=0" "CHECK-JSON-RC=0" "claude: $version; not logged in (log in with: rang agent login)" \
	"{\"agent\":\"claude\",\"installed\":true,\"version\":\"$version\",\"logged_in\":false}"; then
	ok "rang agent check: installed, that version, not logged in (one line, and as JSON)"
else
	bad "rang agent check: installed, that version, not logged in (one line, and as JSON)"
fi
if all "$out" "AGAIN-RC=0" "ao: route core: claude-code bash" "ao: claude-code bash: already installed and recorded; nothing to do" "AGAIN-WORLD: claude-code 1, bash 1" "AGAIN-STATE-RC=0" "AGAIN-COMMITS: 3" "AGAIN-STATUS-LINES: 0"; then
	ok "ao claude-code again: nothing to do (the agent and bash are installed and recorded), no commit, /etc clean"
else
	bad "ao claude-code again: nothing to do (the agent and bash are installed and recorded), no commit, /etc clean"
fi
tampered=$(printf '%s\n' "$out" | sed -n 's/^TAMPERED-KEY: \([0-9a-f]\{64\}\) .*$/\1/p' | head -n1)
if [ -n "$tampered" ] && [ "$tampered" != "$KEY_PIN" ] &&
	all "$out" "TAMPER=0" "TAMPERED-RC=1" "TAMPERED-COMMITS: 3" "TAMPERED-STATUS-LINES: 1" "TAMPERED-STATUS:  M apk/keys/$KEY_NAME" &&
	[ "$(count "$out" "$(refusal "$tampered")")" -eq 1 ]; then
	ok "a key tampered with after the install: ao refuses, and git status shows the changed key"
else
	bad "a key tampered with after the install: ao refuses, and git status shows the changed key"
fi
if all "$out" "RESTORE-RC=0" "RESTORED-STATE-RC=0" "RESTORED-COMMITS: 3" "RESTORED-STATUS-LINES: 0" && rline "$out" "RESTORED-KEY: $KEY_PIN [0-7]+ root:root"; then
	ok "the key comes back from the commit (git checkout): the pinned one again, /etc clean"
else
	bad "the key comes back from the commit (git checkout): the pinned one again, /etc clean"
fi
check "no ~/.claude/.credentials.json at the end of boot 2 (the test never logs in)" line "$out" "END-CREDENTIALS=absent"

# --- 4. boot 3: the reboot, with no network interface. ---
script3=$(cat <<'GUEST'
echo "NET-ADDR: [$(ip -4 addr show eth0 2>/dev/null | awk '/inet / {print $2}')]"
echo "VERSION: [$(claude --version 2>/dev/null | head -n1)]"
rang agent start -- --version; echo "START-RC=$?"
rang agent check; echo "CHECK-RC=$?"
b_out=$(bash --noprofile --norc -o pipefail -c 'echo ok' 2>&1); echo "BASH-RUN: [$b_out] rc=$?"
agent REBOOT
state REBOOT
GUEST
)
export CMD_TIMEOUT=600
boot "$script3"

if [ "$rc" -eq 0 ] && all "$out" "NET-ADDR: []" "SYNCED=0"; then
	ok "boot 3: the installed disk boots again, with no network interface"
else
	bad "boot 3: the installed disk boots again, with no network interface"
fi
if [ -n "$version" ] && all "$out" "VERSION: [$version]" "START-RC=0" "CHECK-RC=0" "REBOOT-PACKAGE: [claude-code] rc=0" \
	"REBOOT-BASH: [bash] rc=0" "BASH-RUN: [ok] rc=0" &&
	[ "$(count "$out" "$version")" -ge 1 ] && ! has "$out" "ao: "; then
	ok "Done-check 4: after the reboot claude --version still prints ($version); rang agent start starts it without installing anything; bash still runs"
else
	bad "Done-check 4: after the reboot claude --version still prints (${version:-none}); rang agent start starts it without installing anything; bash still runs"
fi
if all "$out" "REBOOT-STATE-RC=0" "REBOOT-COMMITS: 3" "REBOOT-SUBJECT: add: claude-code bash" "REBOOT-STATUS-LINES: 0" \
	"REBOOT-REPO-LINES: 1 of 4" "REBOOT-REPO-FILE: 664 root:root" "REBOOT-WORLD: claude-code 1, bash 1" && rline "$out" "REBOOT-KEY: $KEY_PIN [0-7]+ root:root"; then
	ok "after the reboot: no new commit, /etc clean, the repository line and the pinned key still there"
else
	bad "after the reboot: no new commit, /etc clean, the repository line and the pinned key still there"
fi
check "no ~/.claude/.credentials.json after the test (the login of the Done-check is done by hand, not here)" line "$out" "REBOOT-CREDENTIALS=absent"

check "no generated secret and nothing shaped like a token in any captured output or serial log" [ "$leaked" -eq 0 ]

if [ "$fail" -eq 0 ]; then echo "agent.sh: all checks passed"; else echo "agent.sh: FAILURES above" >&2; fi
exit "$fail"
