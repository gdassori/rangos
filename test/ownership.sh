#!/bin/sh
# T10.12, the ownership audit as a release gate (Diary F15): on a freshly installed system
# no file outside /home belongs to a non-root account. A file of the login user in /etc or
# /usr would be a root escalation for the user and for the agent, which runs as that user.
#
#   1. test/mkinstalled.sh builds the plain (non-desktop) disk through `installer run`;
#   2. the disk boots alone, the user logs in, becomes root and runs
#          find / -xdev ! -user 0 ! -path "/home/*"
#      which must print nothing but the entries of the allow-list below. -xdev keeps the
#      audit on the one filesystem that holds / and /home (not /proc, /sys, /dev, /run).
#      `-user 0` is the plan's `-uid 0`: the installed system's find (busybox) has no -uid
#      and takes a numeric id with -user;
#   3. negative control, same boot: the login user creates a file under /var/tmp, the
#      audit runs again, and the gate must fail on exactly that file; the file is removed
#      and a third audit must be clean again;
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

# The allow-list: entries the audit may print, because a system account owns them by
# design. One per line, "<absolute path>|<reason>"; matched as whole paths, no patterns,
# no directories standing for their content. Anything else the audit prints fails the test.
ALLOWED=$(cat <<'LIST'
/var/lib/chrony|package chrony: the drift file of the clock; chronyd gives root up and runs as the account chrony (T11.21)
/var/log/chrony|package chrony: the statistics chronyd can write, as the same account (T11.21)
/var/cache/tuigreet|package greetd-tuigreet: the cache of the login screen, which runs as the account greetd (T08.1)
/var/lib/greetd|package greetd: the home of the account greetd (T08.1)
LIST
)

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
printf '%s\n' "$ALLOWED" | while IFS= read -r entry; do
	[ -n "$entry" ] || continue
	case "$entry" in
		/*"|"?*) printf '%s\n' "${entry%%|*}" ;;
		*) echo "bad allow-list entry: $entry" >&2 ;;
	esac
done > "$allowf"
[ "$(grep -c . "$allowf" || true)" = "$(printf '%s\n' "$ALLOWED" | grep -c . || true)" ] || allow_ok=0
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
cmd=$(sed -e "s|@USER@|$DEFAULT_USER|g" -e "s|@PLANT@|$PLANT|g" <<'GUEST'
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
# audit <TAG>: one "<TAG>: <entry>" line per entry (find's own errors included: they fail
# the gate too), then "<TAG>_RC=<find's status>".
audit() {
	found=$(find / -xdev ! -user 0 ! -path "/home/*" 2>&1); rc=$?
	[ -z "$found" ] || printf '%s\n' "$found" | sed "s|^|$1: |"
	echo "$1_RC=$rc"
}
audit FRESH
rm -f "$PLANT"
su -s /bin/sh "$U" -c ": > $PLANT"; echo "PLANT_RC=$?"
echo "PLANT_OWNER=$(stat -c %U "$PLANT" 2>&1)"
audit PLANTED
rm -f "$PLANT"; echo "UNPLANT_RC=$?"
if [ -e "$PLANT" ]; then echo PLANT_LEFT=yes; else echo PLANT_LEFT=no; fi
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
	ok "fresh install: nothing outside /home is owned by a non-root account (allow-list aside)"
else
	bad "fresh install: nothing outside /home is owned by a non-root account (allow-list aside)"
	printf '%s\n' "$offenders" | sed 's/^/  not root-owned: /'
fi

# Negative control: the planted file must make the same gate fail, on exactly that file.
if line "$out" "PLANT_RC=0" && line "$out" "PLANT_OWNER=$DEFAULT_USER"; then
	ok "negative control: $DEFAULT_USER created $PLANT"
else
	bad "negative control: $DEFAULT_USER created $PLANT"
fi
if gate PLANTED; then
	bad "negative control: the gate fails with the planted file"
else
	ok "negative control: the gate fails with the planted file"
fi
check "negative control: the audit ran to the end (status 0)" line "$out" "PLANTED_RC=0"
if [ "$offenders" = "$PLANT" ]; then
	ok "negative control: the audit reports exactly the planted file"
else
	bad "negative control: the audit reports exactly the planted file"
	printf '%s\n' "$offenders" | sed 's/^/  reported: /'
fi
if line "$out" "UNPLANT_RC=0" && line "$out" "PLANT_LEFT=no"; then
	ok "negative control: the planted file is removed"
else
	bad "negative control: the planted file is removed"
fi
if gate AFTER; then
	ok "the audit is clean again once the planted file is gone"
else
	bad "the audit is clean again once the planted file is gone"
	printf '%s\n' "$offenders" | sed 's/^/  not root-owned: /'
fi

check "no generated secret in any captured output or serial log" [ "$leaked" -eq 0 ]

if [ "$fail" -eq 0 ]; then echo "ownership.sh: all checks passed"; else echo "ownership.sh: FAILURES above" >&2; fi
exit "$fail"
