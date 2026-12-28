#!/bin/sh
# T04.5 end-to-end: `rang backup` (cli/src/backup.rs, rules in cli/data/backup.rules) on an
# installed system. Two VM boots:
#   1. the live image (NET=1, a blank EXTRA_DISK): `installer run --answers` with restic as
#      an extra package (D04.11: restic is installed on demand, it is not in the base set),
#      then the test's own scaffolding on the new disk (below);
#   2. the installed disk alone: at the end of its boot, as root, test/backup-root.sh seeds
#      every backup class of D04.14, backs up to a local repository, deletes /home/<user>,
#      restores and compares; then the created user logs in and prints what was recorded.
#
# Root: the installed system gives the login user no way to become root, and this test adds
# none. The root half runs from /etc/local.d/report.start, the same test-only boot script
# test/installer.sh uses for its ROOT-READY marker; it writes its facts, one per line, to
# /run/backup-test (no secret in there), which the login user prints.
#
# Scaffolding on the installed disk, none of it part of the product: the boot script; the
# root half and the repository key under /root/backup-test (mode 0700); and /usr/bin/rang
# copied from the live image when the installer has not put it there (it does not yet).
#
# Secrets (F30): the LUKS passphrase, the user password and the repository key are generated
# straight into mode-600 files under out/test and are never a string on an argv or in an
# environment variable; qemu.py copies them into the guest (GUEST_FILES) or types them at a
# no-echo prompt. Every captured output and every serial log is scanned for all three
# before anything of it is printed: on a hit the output is withheld and the test fails
# there. The keys `rang backup init` generates inside the guest never leave a root-only
# directory there; the root half checks that they are in no output.
# The LUKS recovery key `installer run` generates and prints once stays in the guest too
# (F40): the installer runs under private_install (test/private-install.sh), which takes
# the key line out of the transcript before any of it reaches the serial console. This test
# cannot know that key, so it looks for its shape instead: a word of 24 symbols of the
# recovery-key alphabet, in a captured output or a serial log, is treated as a secret.
#
# Every fact is a line of its own, matched as a whole line (F29).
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
# has <text> <substring>; line <text> <whole line>
has() { case "$1" in *"$2"*) return 0 ;; *) return 1 ;; esac; }
line() { printf '%s\n' "$1" | grep -qxF -- "$2"; }
# lines <text> <whole line>...: every one of them is a line of <text>.
lines() {
	l_text=$1
	shift
	for l_want; do line "$l_text" "$l_want" || return 1; done
}
# at_least <text> <TAG> <n>: <text> has a line <TAG>=<number>, and the number is >= <n>.
at_least() {
	al_v=$(printf '%s\n' "$1" | sed -n "s/^$2=\\([0-9][0-9]*\\)\$/\\1/p" | head -n 1)
	[ -n "$al_v" ] && [ "$al_v" -ge "$3" ]
}

img="$ROOT/out/test/backup-disk.img"
passf="$ROOT/out/test/backup.pass"
userpassf="$ROOT/out/test/backup.userpass"
keyf="$ROOT/out/test/backup.key"
answersf="$ROOT/out/test/backup.answers.toml"
patterns="$ROOT/out/test/backup.patterns"
selflog="$ROOT/out/test/backup.selfcheck.log"
mkdir -p "$ROOT/out/test"
rm -f "$img"
cleanup() { rm -f "$img" "$passf" "$userpassf" "$keyf" "$answersf" "$patterns" "$selflog"; }
trap cleanup EXIT
# ESP 512 MiB + root: the base set (about 190 MiB), restic (54 MiB), the repositories.
dd if=/dev/zero of="$img" bs=1M count=0 seek=1536 2>/dev/null

gen_secret() { (umask 077 && head -c 32 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 24 > "$1"); }
gen_secret "$passf"
gen_secret "$userpassf"
gen_secret "$keyf"
[ -s "$passf" ] && [ -s "$userpassf" ] && [ -s "$keyf" ] || { echo "could not generate test secrets" >&2; exit 1; }

# The committed sample answers, plus restic. The guest paths are the ones the sample names.
sample="$TESTDIR/answers.toml"
answer() { sed -n "s/^$1 = \"\\(.*\\)\"\$/\\1/p" "$sample"; }
guest_pass=$(answer passphrase_file)
guest_userpass=$(answer user_password_file)
TESTUSER=$(answer user)
[ -n "$guest_pass" ] && [ -n "$guest_userpass" ] && [ -n "$TESTUSER" ] ||
	{ echo "test/answers.toml lacks passphrase_file, user_password_file or user" >&2; exit 1; }
[ "$(answer disk)" = /dev/vda ] || { echo "test/answers.toml: disk must be /dev/vda for this test" >&2; exit 1; }
{ cat "$sample"; echo 'packages_extra = "restic"'; } > "$answersf"
guest_key=/tmp/backup-test-key

# The generated secrets, plain and in the base64 form qemu.py sends them in.
(
	umask 077
	for f in "$passf" "$userpassf" "$keyf"; do
		cat "$f"; echo
		base64 -w0 < "$f"; echo
	done > "$patterns"
)
serial="$ROOT/out/test/serial.log"
# A recovery key (os-data-init, D04.3) as a word of its own: 24 symbols, no I, O, 0, 1.
keyword='(^|[^A-Za-z0-9])[A-HJ-NP-Z2-9]{24}([^A-Za-z0-9]|$)'
# holds_secret <text>: true if <text> holds a generated secret or a recovery-key-shaped word.
holds_secret() {
	printf '%s\n' "$1" | grep -qF -f "$patterns" && return 0
	printf '%s\n' "$1" | grep -qE -- "$keyword"
}
# show <captured output>: called after every VM run, while $serial is still that run's log
# (each run overwrites it). Prints the output - unless it or the serial log holds a
# generated secret or a word shaped like a recovery key: then nothing of either is printed
# or kept (the serial log is published with the CI report), and the test stops as failed.
show() {
	sh_hit=0
	if holds_secret "$1"; then sh_hit=1; fi
	if [ -f "$serial" ] && { grep -qaF -f "$patterns" "$serial" || grep -qaE -- "$keyword" "$serial"; }; then
		sh_hit=1
		echo "withheld by test/backup.sh: this log held a generated secret or a recovery key" > "$serial"
	fi
	if [ "$sh_hit" -ne 0 ]; then
		echo "FAIL - a generated secret or a recovery key is in the captured output or the serial log: both withheld" >&2
		exit 1
	fi
	printf '%s\n' "$1"
}
# The withholding itself, before any VM: a text that holds the key does not come out of
# show, and ends the (sub)shell with status 1; a text without one comes out as it is. The
# serial log of these four is a file of this self-check, never the log another test left.
madeup="os-data-init: recovery key (store this safely, shown once): ABCDEFGHJKLMNPQRSTUVWXYZ"
rm -f "$selflog"
set +e
probe=$( (serial=$selflog; show "INSTALL_RC=0 $(cat "$keyf") SCAFFOLD_RC=0") 2>&1 )
probe_rc=$?
clean=$( (serial=$selflog; show "INSTALL_RC=0") 2>&1 )
clean_rc=$?
# the installer's own line, with a made-up key of the right shape: in the output, then in the log
reckey=$( (serial=$selflog; show "$madeup") 2>&1 )
reckey_rc=$?
printf 'boot\n%s\nlogin:\n' "$madeup" > "$selflog"
logkey=$( (serial=$selflog; show "INSTALL_RC=0") 2>&1 )
logkey_rc=$?
set -e
if [ "$probe_rc" -eq 1 ] && ! holds_secret "$probe" && has "$probe" "both withheld" && ! has "$probe" "INSTALL_RC"; then
	ok "an output that holds a generated secret is withheld, and the test fails"
else
	bad "an output that holds a generated secret is withheld, and the test fails"
fi
check "an output without one is printed as it is" [ "$clean_rc:$clean" = "0:INSTALL_RC=0" ]
if [ "$reckey_rc" -eq 1 ] && has "$reckey" "both withheld" && ! has "$reckey" "ABCDEFGH"; then
	ok "an output with a recovery key line (24 symbols) is withheld too"
else
	bad "an output with a recovery key line (24 symbols) is withheld too"
fi
if [ "$logkey_rc" -eq 1 ] && has "$logkey" "both withheld" && ! has "$logkey" "INSTALL_RC" &&
	[ -s "$selflog" ] && ! grep -qaE -- "$keyword" "$selflog" && ! grep -q "login:" "$selflog"; then
	ok "a serial log with a recovery key line is emptied, and the output withheld"
else
	bad "a serial log with a recovery key line is emptied, and the output withheld"
fi
rm -f "$selflog"
unset probe

# --- boot 1: install, then put the scaffolding on the installed disk. All in one boot: once
# installer run leaves a bootable disk on EXTRA_DISK, booting the live image again risks
# OVMF picking the installed disk's own boot loader (two valid ESPs). "btest" is only this
# live session's name for the opened volume. ---
scenario=$(cat "$TESTDIR/backup-root.sh")
private=$(cat "$TESTDIR/private-install.sh")
case "$scenario" in *SCENARIO_EOF*) echo "test/backup-root.sh must not contain SCENARIO_EOF" >&2; exit 1 ;; esac
script1=$(cat <<GUEST
$private
private_install /usr/sbin/installer run --answers /tmp/answers.toml; echo "INSTALL_RC=\$?"
(
	set -e
	cryptsetup luksOpen --key-file "$guest_pass" /dev/vda2 btest
	mount /dev/mapper/btest /mnt
	if [ -x /mnt/usr/bin/rang ]; then
		echo RANG=installed
	else
		install -m 755 /usr/bin/rang /mnt/usr/bin/rang
		echo RANG=copied
	fi
	if [ -x /mnt/usr/bin/restic ]; then echo RESTIC=installed; else echo RESTIC=missing; fi
	echo "INFO: restic \$(du -k /mnt/usr/bin/restic | cut -f1) KiB, rang \$(du -k /mnt/usr/bin/rang | cut -f1) KiB"
	mkdir -p /mnt/root/backup-test
	chmod 700 /mnt/root/backup-test
	(umask 077 && cp "$guest_key" /mnt/root/backup-test/key)
	cat > /mnt/root/backup-test/scenario.sh <<'SCENARIO_EOF'
$scenario
SCENARIO_EOF
	cat > /mnt/etc/local.d/report.start <<'REPORT'
#!/bin/sh
# Test scaffolding only (T04.5, test/backup.sh), not part of the product: runs the root half
# of the backup test once, then prints the marker test/qemu.py's diskboot mode waits for.
umask 022
if [ ! -e /root/backup-test/ran ]; then
	touch /root/backup-test/ran
	mkdir -p /run/backup-test
	sh /root/backup-test/scenario.sh "$PRODUCT_ID" "$TESTUSER" /root/backup-test/key /run/backup-test \\
		> /run/backup-test/tags 2> /run/backup-test/scenario.err
fi
echo ROOT-READY > /dev/console
REPORT
	chmod +x /mnt/etc/local.d/report.start
	umount /mnt
	cryptsetup luksClose btest
); echo "SCAFFOLD_RC=\$?"
GUEST
)
out1=$(
	export EXTRA_DISK=$img NET=1 CMD_TIMEOUT=${CMD_TIMEOUT:-600}
	export GUEST_FILES="$passf:$guest_pass $userpassf:$guest_userpass $answersf:/tmp/answers.toml $keyf:$guest_key"
	"$TESTDIR/run.sh" "$script1"
) || true
show "$out1"
check "installer run --answers installs, restic as an extra package" lines "$out1" "INSTALL_RC=0" "RESTIC=installed"
# show has already refused a transcript or a serial log with a key-shaped word in it; said
# again here, with the line that tells where the key went.
if line "$out1" "private_install: recovery key captured in guest" &&
	! printf '%s\n' "$out1" | grep -qE -- "$keyword" && ! has "$out1" "os-data-init: recovery key" &&
	! grep -qaE -- "$keyword" "$serial"; then
	ok "the recovery key stays in the guest: no 24-symbol key in the install transcript or its serial log"
else
	bad "the recovery key stays in the guest: no 24-symbol key in the install transcript or its serial log"
fi
check "test scaffolding (root script, key file, rang) is on the installed disk" line "$out1" "SCAFFOLD_RC=0"
if line "$out1" "RANG=copied"; then
	echo "note - the installer does not install rang yet: the test copied it from the live image"
fi

# --- boot 2: the installed disk alone. The root half runs before the login prompt (hence
# the long BOOT_TIMEOUT); the user's half is the command below. ---
cmd="P=$PRODUCT_ID
$(cat <<'GUEST'
R=/run/backup-test
echo "WHO=$(id -un)"
rang backup list > /tmp/user-list.out 2>&1; echo "USER-LIST rc=$?"
cat /tmp/user-list.out
rm -f /tmp/user-list.out
rang backup rules > /dev/null 2>&1; echo "USER-RULES rc=$?"
if [ -r "/etc/$P/secrets/backup.key" ]; then echo USER-KEY=readable; else echo USER-KEY=unreadable; fi
if ls "/etc/$P/secrets" > /dev/null 2>&1; then echo USER-SECRETS=listable; else echo USER-SECRETS=closed; fi
if ls /srv/backup-test-repo > /dev/null 2>&1; then echo USER-REPO=listable; else echo USER-REPO=closed; fi
if ls /root/backup-test > /dev/null 2>&1; then echo USER-SCRATCH=listable; else echo USER-SCRATCH=closed; fi
echo "---facts recorded by root---"
cat $R/tags
echo "---root script stderr---"
cat $R/scenario.err
for f in "$R"/*.out; do echo "---$f---"; cat "$f"; done
echo "---restic ls of the snapshot, /home---"
grep '^/home' $R/ls.txt
echo "---end of restic ls---"
echo "---diff -r reference restored---"
cat $R/diff.txt
echo "---sha256 of the restored files---"
cat $R/sums.after
GUEST
)"
set +e
out=$(
	export PASSPHRASE_FILE=$passf LOGIN_USER=$TESTUSER LOGIN_PASS_FILE=$userpassf
	export BOOT_TIMEOUT=${BOOT_TIMEOUT:-300} CMD_TIMEOUT=${CMD_TIMEOUT:-120}
	qemu_py "$img" diskboot "$cmd"
)
rc=$?
set -e
show "$out"
H=/home/$TESTUSER

if [ "$rc" -eq 0 ] && has "$out" "login prompt" && line "$out" "WHO=$TESTUSER"; then
	ok "the installed disk boots and $TESTUSER logs in"
else
	bad "the installed disk boots and $TESTUSER logs in"
fi
check "the root half ran to its end" line "$out" "SCENARIO-DONE"

# --- Done-check: back up a seeded root to a local repository ---
check "every excluded class is seeded on disk before the backup (13 paths)" \
	lines "$out" "EXCLUDED-PATHS=13" "EXCLUDED-SEEDED=13"
check "init: creates the local repository and records it" \
	lines "$out" "INIT rc=0" "CONF-REPO=ok" "CONF-FILE=600 root:root" "REPO-DIR=700 root:root"
check "run: exits 0 and leaves one snapshot" lines "$out" "RUN1 rc=0" "SNAPSHOTS-AFTER-RUN1=1"
check "list: exits 0" line "$out" "LIST rc=0"

# --- Done-check: delete /home/<user>, restore, diff -r is empty ---
check "$H is deleted before the restore" line "$out" "HOME-DELETED=yes"
check "restore latest: exits 0" line "$out" "RESTORE rc=0"
check "diff -r of the reference and the restored $H is empty" line "$out" "DIFF-R rc=0 lines=0"
if at_least "$out" SUMS-FILES 11 && line "$out" "SUMS=same"; then
	ok "restored content has the same sha256, file by file (at least 11 files)"
else
	bad "restored content has the same sha256, file by file (at least 11 files)"
fi
check "restored types, modes, owners, link targets and file times are the same" lines "$out" "META=same" "MTIMES=same"
check "no excluded path is back after the restore" line "$out" "EXCLUDED-RESTORED=0"
check "a deleted file of /var/lib/$PRODUCT_ID is restored too" line "$out" "STATE-FILE=restored"

# --- Done-check: excluded classes are absent from `restic ls` ---
if line "$out" "LS rc=0" && at_least "$out" LS-PATHS 100; then
	ok "restic ls of the snapshot lists the tree (at least 100 paths)"
else
	bad "restic ls of the snapshot lists the tree (at least 100 paths)"
fi
if line "$out" "LS-EXCLUDED-FOUND=0" && ! has "$out" "LS-HAS-EXCLUDED:"; then
	ok "restic ls: none of the 13 excluded paths, nor anything below one"
else
	bad "restic ls: none of the 13 excluded paths, nor anything below one"
fi
if line "$out" "LS-INCLUDED-MISSING=0" && ! has "$out" "LS-LACKS:"; then
	ok "restic ls: every included sentinel (home, /etc, the secrets, /var/lib/$PRODUCT_ID)"
else
	bad "restic ls: every included sentinel (home, /etc, the secrets, /var/lib/$PRODUCT_ID)"
fi
check "restic ls: nothing outside /home, /etc and /var/lib/$PRODUCT_ID" line "$out" "LS-OUTSIDE=0"

# --- Done-check: no path ending in .claude/.credentials.json. Counted in the guest, and
# once more here, in the listing the guest printed (which must be the real one: it holds the
# file next to the excluded one). ---
listing=$(printf '%s\n' "$out" | sed -n '/^---restic ls of the snapshot, \/home---$/,/^---end of restic ls---$/p')
if line "$out" "LS-CREDENTIALS=0" && line "$listing" "$H/.claude/settings.json" &&
	! printf '%s\n' "$listing" | grep -q '\.claude/\.credentials\.json$'; then
	ok "restic ls: no path ends in .claude/.credentials.json"
else
	bad "restic ls: no path ends in .claude/.credentials.json"
fi

# --- the repository key ---
check "the key is a 0600 root file in a 0700 root directory, as given to init" \
	lines "$out" "KEY-DIR=700 root:root" "KEY-FILE=600 root:root" "KEY-STORED=same"
check "the key is not a pending change in the /etc git repository" line "$out" "ETC-GIT-KEY-LINES=0"
check "during a run the key is on no command line and in no environment" \
	lines "$out" "PROC-SAW-RESTIC=yes" "PROC-KEY-HITS=0"
check "the login user cannot read the key, the repository or the test's scratch directory" \
	lines "$out" "USER-KEY=unreadable" "USER-SECRETS=closed" "USER-REPO=closed" "USER-SCRATCH=closed"
check "init without a key file generates one (32 symbols, 0600), shows it exactly once" \
	lines "$out" "INIT-GENERATED rc=0" "GENKEY-FILE=600 root:root" "GENKEY-FORMAT=1" "GENKEY-SHOWN=1" "GENKEY-NEW=yes"
check "no key, given or generated (two), is in any output the root half left readable" \
	lines "$out" "KEY-IN-RESULTS=0" "GENERATED-KEYS=2" "GENKEY-IN-RESULTS=0"

# --- retention, check ---
check "rules: prints the rules in effect (the state include, keep daily 7) and the exclusion no rule can drop" \
	lines "$out" "RULES rc=0" "RULES-TEXT=ok"
check "retention: of three same-day snapshots one is dropped, the newest is kept" \
	lines "$out" "RUN2 rc=0" "RUN3 rc=0" "RETENTION-DROPPED=yes" "NEWEST-KEPT=yes"
check "check: exits 0, restic finds no errors" lines "$out" "CHECK rc=0" "CHECK-SAYS=yes"

# --- files that belong to the machine ---
check "a full restore keeps this machine's /etc/fstab and says so; naming it restores it" \
	lines "$out" "FSTAB-MARKER-AFTER-RESTORE=1" "RESTORE-SAYS=yes" "RESTORE-NAMED rc=0" "FSTAB-MARKER-AFTER-NAMED-RESTORE=0"
check "naming /etc restores /etc, keeps this machine's /etc/fstab and says so" \
	lines "$out" "RESTORE-PARENT rc=0" "PARENT-FILE=restored" "FSTAB-MARKER-AFTER-PARENT-RESTORE=1" "RESTORE-PARENT-SAYS=yes"
check "a restore keeps what this machine needs to start (F143): the command line of its boot images, the six files of its signing keys, the two of os-verify; another secret comes back" \
	lines "$out" "OWN-KEPT=9 of 9" "OWN-KEPT-UNDER-ETC=9" "RESTORE-STATE rc=0" "OWN-KEPT-UNDER-STATE=9" "OTHER-SECRET=of the installation in the snapshot"
check "one of its keys comes back when it is named, the others stay" \
	lines "$out" "RESTORE-ONE-KEY rc=0" "ONE-KEY=of the installation in the snapshot, of this installation"

# --- a repository shared by two machines ---
check "the machine with a host name has two snapshots in the shared repository" \
	lines "$out" "INIT-HOST-A rc=0" "RUN-HOST-A1 rc=0" "RUN-HOST-A2 rc=0" "HOST-A-SNAPSHOTS-BEFORE=2"
check "a machine without a host name backs up, skips retention and says so (exit 0)" \
	lines "$out" "INIT-NO-HOST rc=0" "RUN-NO-HOST1 rc=0" "RUN-NO-HOST2 rc=0" "RUN-NO-HOST2-SAYS=yes"
check "its keep-one-snapshot rule expired nothing: the other machine's two snapshots and its own two are there" \
	lines "$out" "HOST-A-SNAPSHOTS-AFTER=2" "SHARED-SNAPSHOTS=4"
check "a rules file with nothing but an include still leaves out .claude/.credentials.json, in a nested home too" \
	lines "$out" "OWN-RULES-LS-CREDENTIALS=0" "OWN-RULES-LS-KEPT=2" "RULES-OWN rc=0" "RULES-OWN-SAYS=yes"

# --- another root ---
check "--root: backs up a mounted tree under its own paths and host name, restores into it" \
	lines "$out" "RUN-ALT rc=0" "ALT-LS-FILE=1" "ALT-LS-PREFIXED=0" "ALT-LS-CREDENTIALS=0" "ALT-HOST=1" \
	"RESTORE-ALT rc=0" "ALT-RESTORED=yes"

# --- clear errors, documented exit statuses ---
check "exit 1 before init, with the reason" lines "$out" "RUN-BEFORE-INIT rc=1" "RUN-BEFORE-INIT-SAYS=yes"
check "exit 1 for a second init, with the reason" lines "$out" "INIT-AGAIN rc=1" "INIT-AGAIN-SAYS=yes"
check "exit 1 without restic, with the reason" lines "$out" "NO-RESTIC rc=1" "NO-RESTIC-SAYS=yes"
check "exit 1 for a snapshot that does not exist" line "$out" "RESTORE-UNKNOWN rc=1"
check "exit 2 for an unknown command, an empty repository and a relative restore path" \
	lines "$out" "BAD-COMMAND rc=2" "BAD-COMMAND-SAYS=yes" "INIT-EMPTY rc=2" "RESTORE-RELATIVE rc=2"
check "--help exits 0 and documents the exit statuses" lines "$out" "HELP rc=0" "HELP-SAYS=yes"
if line "$out" "USER-LIST rc=3" && has "$out" "rang backup: must run as root"; then
	ok "exit 3 for the login user, with the reason"
else
	bad "exit 3 for the login user, with the reason"
fi
check "rules needs no root" line "$out" "USER-RULES rc=0"

# Reached only if no captured output and no serial log held a generated secret (show).
ok "no generated secret in any captured output or serial log"

if [ "$fail" -eq 0 ]; then echo "backup.sh: all checks passed"; else echo "backup.sh: FAILURES above" >&2; fi
exit "$fail"
