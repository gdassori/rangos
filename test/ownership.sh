#!/bin/sh
# T10.12, the ownership audit as a release gate (Diary F15): on a freshly installed system
# no file outside /home belongs to a non-root account. A file of the login user in /etc or
# /usr would be a root escalation for the user and for the agent, which runs as that user. So
# would a file of root that others may write, and a new set-user-ID program of root (F158).
#
#   1. test/mkinstalled.sh builds the plain (non-desktop) disk through `installer run`;
#   2. the disk boots alone, the user logs in, becomes root and runs
#      test/ownership-guest.sh, a `find / -xdev` for owners and modes, which must print
#      nothing but the entries of test/ownership.allow. -xdev keeps the audit on the one
#      filesystem that holds / and /home (not /proc, /sys, /dev, /run). `-user 0` is the
#      plan's `-uid 0`: the installed system's find (busybox) has no -uid and takes a
#      numeric id with -user. The disk with the desktop: test/desktop-installed.sh;
#   3. negative control, same boot: the login user creates a file under /var/tmp, and root
#      one of each mode the audit is for, and what looks like one and is none (a directory
#      with the sticky bit, a link); the audit runs again, and the gate must fail on exactly
#      those; they are removed and a third audit must be clean again;
#   4. no account of the installed system has an empty password field (F152): the account
#      databases are read in the same boot, and root's field is emptied in a copy as the control.
#
# Root: the installer gives the user one way to root only, the root half of `ao` through
# `doas` (T05.2), and locks the root account (this test only prints the state of its
# password field, as an INFO line), so the disk is built with mkinstalled.sh's DOAS=1: a
# test-only rule for the wheel group. The audit then runs under `doas`, which asks for the
# user's password on the tty; qemu.py types it there from the mode-600 file (LOGIN_PASS_FILE).
# The audited system therefore differs from a default install by that rule.
#
# Secrets (F30) are only ever in mode-600 files under out/test; exit codes inside the guest
# are printed as distinct whole-line tags (F29), as in test/installer.sh.
set -eu
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
. "$TESTDIR/common.sh"

fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
check() { desc=$1; shift; if "$@"; then ok "$desc"; else bad "$desc"; fi; }
line() { printf '%s\n' "$1" | grep -qxF -- "$2"; }
# tagval <text> <TAG>: the value of the last whole line "TAG=<value>".
tagval() { printf '%s\n' "$1" | sed -n "s/^$2=//p" | tail -n1; }
atleast() { case "$1" in '' | *[!0-9]*) return 1 ;; esac; [ "$1" -ge "$2" ]; }

mkdir -p "$ROOT/out/test"
img="$ROOT/out/test/ownership-disk.img"
passf="$ROOT/out/test/ownership.pass"
userpassf="$ROOT/out/test/ownership.userpass"
patterns="$ROOT/out/test/ownership.patterns"
allowf="$ROOT/out/test/ownership.allow"
cleanup() { rm -f "$img" "$passf" "$userpassf" "$patterns" "$allowf"; }
trap cleanup EXIT
cleanup

# Every allow-list entry is an absolute path with a reason.
allow_ok=1
: > "$allowf"
allowed=$(grep -v '^#' "$TESTDIR/ownership.allow")
printf '%s\n' "$allowed" | while IFS= read -r entry; do
	case "$entry" in
		/*"|"?*) printf '%s\n' "${entry%%|*}" ;;
		*) echo "bad allow-list entry: $entry" >&2 ;;
	esac
done > "$allowf"
[ -s "$allowf" ] && [ "$(wc -l < "$allowf")" -eq "$(printf '%s\n' "$allowed" | wc -l)" ] || allow_ok=0
check "every allow-list entry is an absolute path with a reason" [ "$allow_ok" -eq 1 ]

# scan <captured output>: neither it nor the serial log of the run that produced it may
# contain a generated secret, plain or in base64 (the form qemu.py copies files in).
leaked=0
scan() {
	[ -s "$patterns" ] || return 0
	if printf '%s\n' "$1" | grep -qF -f "$patterns"; then leaked=1; fi
	if [ -f "$ROOT/out/test/serial.log" ] && grep -qaF -f "$patterns" "$ROOT/out/test/serial.log"; then
		leaked=1
	fi
	if [ "$leaked" -ne 0 ]; then
		echo "FAIL - generated secret detected, output withheld" >&2
		exit 1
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
	echo "ownership.sh: no installed disk, nothing to audit" >&2
	exit 1
fi

# --- 2/3. one boot of the installed disk: the audit, the negative control, the audit again.
# The harness must have unlinked its own command file before the audit starts.
# The root shell reads its script from the here-document; doas reads the password from the
# tty, not from standard input. ---
PLANT=/var/tmp/ownership-audit-negative-control
cmd=$(sed -e "s|@USER@|$DEFAULT_USER|g" -e "s|@PLANT@|$PLANT|g" -e "/^@AUDIT@\$/{
r $TESTDIR/ownership-guest.sh
d
}" <<'GUEST'
[ ! -e /tmp/cmd.sh ] || exit 1
doas sh -s <<'ROOTSH'
U=@USER@
PLANT=@PLANT@
echo "ROOT_UID=$(id -u)"
awk '$2=="/" {print "ROOTFS=" $1 " " $3}' /proc/mounts
if [ "$(stat -c %d /)" = "$(stat -c %d /home)" ]; then echo HOME_FS=same; else echo HOME_FS=other; fi
echo "SCANNED=$(find / -xdev | wc -l)"
echo "HOME_OWNED=$(find /home -xdev -user "$U" | wc -l)"
awk -F: '$1=="root" {print "INFO root password field: " ($2=="" ? "empty" : ($2 ~ /^[!*]/ ? "locked" : "set"))}' /etc/shadow
# empty <TAG> <file>: one "<TAG>: <account>" line per account of it with an empty password
# field, then "<TAG>_ACCOUNTS=<how many accounts it has>".
empty() { awk -F: -v t="$1" '$2 == "" { print t ": " $1 } END { print t "_ACCOUNTS=" NR }' "$2"; }
empty NOPASS_PASSWD /etc/passwd
empty NOPASS_SHADOW /etc/shadow
(umask 077; sed 's/^root:[^:]*:/root::/' /etc/shadow > /run/ownership-shadow)
empty NOPASS_PLANTED /run/ownership-shadow
rm -f /run/ownership-shadow
@AUDIT@
audit FRESH
rm -rf "$PLANT"*
su -s /bin/sh "$U" -c ": > $PLANT"; echo "PLANT_RC=$?"
echo "PLANT_OWNER=$(stat -c %U "$PLANT" 2>&1)"
(set -e; umask 022
 for f in "$PLANT-all" "$PLANT-setuid" "$PLANT-setgid" "$PLANT-root-group"; do : > "$f"; done
 mkdir "$PLANT-dir" "$PLANT-group" "$PLANT-sticky"; ln -s nowhere "$PLANT-link"
 chmod 666 "$PLANT-all"; chmod 777 "$PLANT-dir"; chmod 1777 "$PLANT-sticky"; chmod 664 "$PLANT-root-group"
 chgrp wheel "$PLANT-group"; chmod 775 "$PLANT-group"; chmod 4755 "$PLANT-setuid"; chmod 2755 "$PLANT-setgid"); echo "MODES_RC=$?"
audit PLANTED
rm -rf "$PLANT"*; echo "UNPLANT_RC=$?"
if ls "$PLANT"* >/dev/null 2>&1; then echo PLANT_LEFT=yes; else echo PLANT_LEFT=no; fi
audit AFTER
ROOTSH
echo "DOAS_RC=$?"
GUEST
)

export PASSPHRASE_FILE=$passf
export LOGIN_USER=$DEFAULT_USER
export LOGIN_PASS_FILE=$userpassf
export CMD_TIMEOUT=${CMD_TIMEOUT:-180}
set +e
out=$(qemu_py "$img" diskboot "$cmd")
rc=$?
set -e
scan "$out"
echo "$out"

if [ "$rc" -eq 0 ] && line "$out" "DOAS_RC=0" && line "$out" "ROOT_UID=0"; then
	ok "the installed disk boots, $DEFAULT_USER logs in and the audit runs as root"
else
	bad "the installed disk boots, $DEFAULT_USER logs in and the audit runs as root"
fi
check "the audited filesystem is the installed root (/dev/mapper/${PRODUCT_ID}-root ext4)" \
	line "$out" "ROOTFS=/dev/mapper/${PRODUCT_ID}-root ext4"
check "/home is on that same filesystem (the audit excludes it by path, not by -xdev)" line "$out" "HOME_FS=same"
check "the audit walks a whole system (1000 entries or more)" atleast "$(tagval "$out" SCANNED)" 1000
check "$DEFAULT_USER owns files under /home (ownership is visible to the audit)" atleast "$(tagval "$out" HOME_OWNED)" 1

# nopass <TAG>: the accounts with an empty field, on one line.
nopass() { printf '%s\n' "$out" | sed -n "s/^$1: //p" | tr '\n' ' '; }
for db in PASSWD SHADOW; do
	if atleast "$(tagval "$out" "NOPASS_${db}_ACCOUNTS")" 10 && [ -z "$(nopass "NOPASS_$db")" ]; then
		ok "no account has an empty password field ($db: $(tagval "$out" "NOPASS_${db}_ACCOUNTS") accounts)"
	else
		bad "accounts with an empty password field ($db): $(nopass "NOPASS_$db")"
	fi
done
check "negative control: root is named when its field is empty" [ "$(nopass NOPASS_PLANTED)" = "root " ]

# gate <TAG>: the release gate itself. Status 0 only if that audit ran to the end with
# status 0 and printed nothing outside the allow-list; $offenders holds what it printed
# beyond the list.
gate() {
	offenders=$(printf '%s\n' "$out" | sed -n "s/^$1: //p" | { grep -vxF -f "$allowf" || true; })
	line "$out" "$1_RC=0" && [ -z "$offenders" ]
}

if gate FRESH; then
	ok "fresh install: outside /home nothing belongs to another account than root, may be written by one, or runs as root for one (allow-list aside)"
else
	bad "fresh install: outside /home nothing belongs to another account than root, may be written by one, or runs as root for one (allow-list aside)"
	printf '%s\n' "$offenders" | sed 's/^/  found: /'
fi

# Negative control: what was planted must make the same gate fail, on exactly that.
if line "$out" "PLANT_RC=0" && line "$out" "PLANT_OWNER=$DEFAULT_USER" && line "$out" "MODES_RC=0"; then
	ok "negative control: $DEFAULT_USER created $PLANT, and root files of its own with bad modes and good ones"
else
	bad "negative control: $DEFAULT_USER created $PLANT, and root files of its own with bad modes and good ones"
fi
if gate PLANTED; then
	bad "negative control: the gate fails with the planted files"
else
	ok "negative control: the gate fails with the planted files"
fi
check "negative control: the audit ran to the end (status 0)" line "$out" "PLANTED_RC=0"
planted=$(printf '%s\n' "$PLANT" "$PLANT-all" "$PLANT-dir" "$PLANT-group" "$PLANT-setgid" "$PLANT-setuid")
if [ "$(printf '%s\n' "$offenders" | LC_ALL=C sort)" = "$planted" ]; then
	ok "negative control: it names the file of $DEFAULT_USER and those that others may write or that run as root, and not the sticky directory, the link and the file of root's group"
else
	bad "negative control: it names exactly the file of $DEFAULT_USER and those that others may write or that run as root"
	printf '%s\n' "$offenders" | sed 's/^/  reported: /'
fi
if line "$out" "UNPLANT_RC=0" && line "$out" "PLANT_LEFT=no"; then
	ok "negative control: the planted files are removed"
else
	bad "negative control: the planted files are removed"
fi
if gate AFTER; then
	ok "the audit is clean again once they are gone"
else
	bad "the audit is clean again once they are gone"
	printf '%s\n' "$offenders" | sed 's/^/  found: /'
fi

check "no generated secret in any captured output or serial log" [ "$leaked" -eq 0 ]

if [ "$fail" -eq 0 ]; then echo "ownership.sh: all checks passed"; else echo "ownership.sh: FAILURES above" >&2; fi
exit "$fail"
