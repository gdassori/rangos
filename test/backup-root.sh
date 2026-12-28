#!/bin/sh
# The root half of test/backup.sh (T04.5): runs as root on the system under test, where
# `rang` and `restic` are installed, and exercises `rang backup` on the real tree - seeds
# every backup class of D04.14, backs up, deletes /home/<user>, restores, compares.
# Usage: backup-root.sh <product id> <user> <key file> <results dir>
#   <key file>     the repository key the test generated (one line), imported by `init`
#   <results dir>  where the outputs of the commands go, readable by everybody: no secret
#                  is ever written there (checked below, and again on the host)
# Prints one fact per line on stdout (TAG rc=<n>, TAG=value); test/backup.sh matches them
# as whole lines. It never stops at a failure: every fact is reported, then SCENARIO-DONE.
# Scratch files that may hold a secret (the output of the `init` that shows a generated
# key) stay next to this script, in a directory only root can read.
P=$1 U=$2 KEYSRC=$3 R=$4
export HOME=/root PATH=/usr/sbin:/usr/bin:/sbin:/bin
umask 022
H=/home/$U
REPO=/srv/backup-test-repo
REPO2=/srv/backup-test-repo2
REPO3=/srv/backup-test-repo3
KEY=/etc/$P/secrets/backup.key
CONF=/var/lib/$P/backup.conf
W=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$R"
chmod 755 "$R"
cd "$R" || exit 1

# t <TAG> <command...>: runs the command, its output into <results dir>/<TAG>.out, and
# prints "<TAG> rc=<exit status>".
t() {
	tg=$1
	shift
	"$@" > "$R/$tg.out" 2>&1
	echo "$tg rc=$?"
}
# says <TAG> <text>: prints <TAG>=yes if the output of that command holds <text>.
says() { if grep -q -F -- "$2" "$R/$1.out"; then echo "$1-SAYS=yes"; else echo "$1-SAYS=no"; fi; }
mk() { mkdir -p "$(dirname "$1")" && printf '%s\n' "$2" > "$1"; }
mode() { stat -c '%a %U:%G' "$1" 2>/dev/null || echo missing; }
snapshots() { rang backup list --json 2>/dev/null | tr ',' '\n' | grep -c '"short_id"'; }
newest() { rang backup list --json 2>/dev/null | tr ',' '\n' | sed -n 's/.*"short_id":"\([0-9a-f]*\)".*/\1/p' | tail -n 1; }

# --- seed: one path, at least, of every row of D04.14 ---
# backed up
mk "$H/projects/app/src/main.c" 'int main(void) { return 0; }'
mk "$H/projects/app/notes with blanks.txt" 'a file name with blanks'
head -c 1048576 /dev/urandom > "$H/projects/app/blob.bin"
ln -s src/main.c "$H/projects/app/link-to-main"
mkdir -p "$H/projects/empty-dir"
mk "$H/.ssh/id_test" 'not a key: stands for the user-level keys a restore brings back'
chmod 700 "$H/.ssh"
chmod 600 "$H/.ssh/id_test"
mk "$H/bin/tool" '#!/bin/sh'
chmod 755 "$H/bin/tool"
mk "$H/.claude/settings.json" '{}'
mk "$H/.local/share/$P/views/a.view" 'a saved view'
mk "$H/.local/share/$P/catalog/tool.entry" 'a catalogue entry'
mk "$H/.local/share/$P/commands/learned.cmd" 'a learned command'
mk "$H/.cache/other/kept" 'a cache no rule excludes'
mk "$H/Pictures/Screenshots/one.png" 'a screenshot'
mk "/var/lib/$P/hostname" 'machine state that is backed up'
mk /etc/backup-test.conf 'configuration that is backed up'
# not backed up
mk "$H/.claude/.credentials.json" '{"token":"tied to this machine"}'
mk "$H/.local/share/containers/storage/layer" x
mk "$H/.local/share/$P/boxes/deb-home/file" x
mk "$H/.local/share/$P/sandboxes/jq/file" x
mk "$H/.local/share/$P/export/bin/tool" x
mk "$H/.local/share/mise/installs/tool" x
mk "$H/.local/share/flatpak/app" x
mk "$H/.cache/mise/download" x
mk "$H/.cache/$P/cnf.tsv" x
mk "/var/lib/$P/models/model.gguf" x
mk "/var/lib/$P/.first-run" x
mk /var/log/backup-test.log x
mk /var/cache/apk/backup-test.apk x
chown -R "$(id -u "$U"):$(id -g "$U")" "$H"

# The excluded classes as this test states them, independently of the rules file: the
# paths under the home directory first (HOME_EXCLUDED), then the ones elsewhere.
HOME_EXCLUDED="$H/.claude/.credentials.json
$H/.local/share/containers
$H/.local/share/$P/boxes
$H/.local/share/$P/sandboxes
$H/.local/share/$P/export
$H/.local/share/mise
$H/.local/share/flatpak
$H/.cache/mise
$H/.cache/$P/cnf.tsv"
EXCLUDED="$HOME_EXCLUDED
/var/lib/$P/models
/var/lib/$P/.first-run
/var/log
/var/cache/apk"
n=0
seeded=0
for e in $EXCLUDED; do
	n=$((n + 1))
	[ -e "$e" ] && seeded=$((seeded + 1))
done
echo "EXCLUDED-PATHS=$n"
echo "EXCLUDED-SEEDED=$seeded"

# --- before init: clear errors, documented exit statuses ---
t RUN-BEFORE-INIT rang backup run
says RUN-BEFORE-INIT 'not initialised'
t BAD-COMMAND rang backup frobnicate
says BAD-COMMAND 'unknown command: frobnicate'
t INIT-EMPTY rang backup init ''
t HELP rang backup --help
says HELP 'Exit status: 0 done, 1 failed, 2 usage error, 3 not root.'
t RULES rang backup rules
if grep -q -F 'always excluded' "$R/RULES.out" && grep -q -F '.claude/.credentials.json' "$R/RULES.out" &&
	grep -q -x -F "include /var/lib/$P" "$R/RULES.out" && grep -q -x -F 'keep daily 7' "$R/RULES.out"; then
	echo RULES-TEXT=ok
else
	echo RULES-TEXT=missing
fi

# --- init with the key the test generated ---
t INIT rang backup init "$REPO" --key-file "$KEYSRC"
echo "KEY-DIR=$(mode "/etc/$P/secrets")"
echo "KEY-FILE=$(mode "$KEY")"
if [ -s "$KEY" ] && [ "$(cat "$KEYSRC")" = "$(cat "$KEY")" ]; then echo KEY-STORED=same; else echo KEY-STORED=differs; fi
echo "CONF-FILE=$(mode "$CONF")"
if grep -q -x -F "repo=$REPO" "$CONF" 2>/dev/null; then echo CONF-REPO=ok; else echo CONF-REPO=missing; fi
echo "REPO-DIR=$(mode "$REPO")"
t INIT-AGAIN rang backup init "$REPO"
says INIT-AGAIN 'already initialised'
if [ -d /etc/.git ]; then
	# /etc is a git repository (T04.13): the key must not show up as a change to commit.
	echo "ETC-GIT-KEY-LINES=$(git -C /etc status --porcelain --untracked-files=all 2>/dev/null | grep -c "$P/secrets")"
else
	echo ETC-GIT-KEY-LINES=no-repository
fi

# What this machine needs to start (F143): the command line of its boot images, with the UUID
# of its disk, and the keys it signs them with; and how far os-verify has come. Next to them
# a secret that a restore brings.
OWN="/etc/kernel/cmdline /var/lib/$P/os-verify/rollback-floor /var/lib/$P/os-verify/trust-epoch"
for role in PK KEK db; do OWN="$OWN /etc/$P/secrets/$role.key /etc/$P/secrets/$role.crt"; done
for f in $OWN "/etc/$P/secrets/backup-test.key"; do mk "$f" 'of the installation in the snapshot'; done

# --- run; meanwhile, look for the key in the command line and the environment of every
# process, over and over (root can read them all). PROC-SAW-RESTIC says that at least one
# look fell while restic was running. ---
: > "$R/proc.restic"
: > "$R/proc.hits"
(
	while [ ! -e "$R/proc.stop" ]; do
		cat /proc/[0-9]*/cmdline /proc/[0-9]*/environ 2>/dev/null | tr '\0' '\n' > "$W/proc.snap"
		if grep -q -x -F restic "$W/proc.snap"; then echo seen >> "$R/proc.restic"; fi
		if grep -q -F -f "$KEY" "$W/proc.snap"; then echo hit >> "$R/proc.hits"; fi
	done
	rm -f "$W/proc.snap"
) &
sampler=$!
t RUN1 rang backup run
touch "$R/proc.stop"
wait "$sampler"
if [ -s "$R/proc.restic" ]; then echo PROC-SAW-RESTIC=yes; else echo PROC-SAW-RESTIC=no; fi
echo "PROC-KEY-HITS=$(wc -l < "$R/proc.hits")"
echo "SNAPSHOTS-AFTER-RUN1=$(snapshots)"
id1=$(newest)
t LIST rang backup list

# --- the Done-check's `restic ls` of the snapshot, by restic itself ---
RESTIC_REPOSITORY=$REPO RESTIC_PASSWORD_FILE=$KEY restic ls latest > "$R/ls.raw" 2> "$R/ls.err"
echo "LS rc=$?"
grep '^/' "$R/ls.raw" > "$R/ls.txt"
echo "LS-PATHS=$(wc -l < "$R/ls.txt")"
# under <path>: the number of listed paths that are <path> or below it.
under() { awk -v e="$1" '$0 == e || index($0, e "/") == 1 { n++ } END { print n + 0 }' "$R/ls.txt"; }
hits=0
for e in $EXCLUDED; do
	c=$(under "$e")
	[ "$c" -eq 0 ] || { hits=$((hits + 1)); echo "LS-HAS-EXCLUDED: $e ($c)"; }
done
echo "LS-EXCLUDED-FOUND=$hits"
echo "LS-CREDENTIALS=$(grep -c '\.claude/\.credentials\.json$' "$R/ls.txt")"
missing=0
while IFS= read -r p; do
	grep -q -x -F -- "$p" "$R/ls.txt" || { missing=$((missing + 1)); echo "LS-LACKS: $p"; }
done <<INCLUDED
$H/projects/app/src/main.c
$H/projects/app/notes with blanks.txt
$H/projects/app/blob.bin
$H/projects/app/link-to-main
$H/projects/empty-dir
$H/.ssh/id_test
$H/bin/tool
$H/.claude/settings.json
$H/.local/share/$P/views/a.view
$H/.local/share/$P/catalog/tool.entry
$H/.local/share/$P/commands/learned.cmd
$H/.cache/other/kept
$H/Pictures/Screenshots/one.png
/etc/hostname
/etc/backup-test.conf
/etc/passwd
/etc/shadow
/etc/$P/secrets/backup.key
/var/lib/$P/hostname
/var/lib/$P/backup.conf
INCLUDED
echo "LS-INCLUDED-MISSING=$missing"
# nothing but the three included trees (and the two directories above /var/lib/<id>)
echo "LS-OUTSIDE=$(awk -v s="/var/lib/$P" '
	$0 == "/home" || index($0, "/home/") == 1 { next }
	$0 == "/etc" || index($0, "/etc/") == 1 { next }
	$0 == "/var" || $0 == "/var/lib" || $0 == s || index($0, s "/") == 1 { next }
	{ n++ } END { print n + 0 }' "$R/ls.txt")"

# --- reference: the home directory as it is, minus what the rules exclude ---
REF=$W/home-ref
rm -rf "$REF"
cp -a "$H" "$REF"
for e in $HOME_EXCLUDED; do rm -rf "$REF${e#"$H"}"; done
sums() { (cd "$1" && find . -type f -exec sha256sum {} + | sort -k 2); }
meta() {
	(
		cd "$1" || exit 1
		find . ! -type l -exec stat -c '%n|%F|%a|%u:%g' {} +
		find . -type l | while IFS= read -r l; do echo "$l|link|$(readlink "$l")"; done
	) | sort
}
mtimes() { (cd "$1" && find . -type f -exec stat -c '%n|%Y' {} + | sort); }
sums "$REF" > "$R/sums.before"
meta "$REF" > "$R/meta.before"
mtimes "$REF" > "$R/mtimes.before"

# --- lose things, then restore ---
rm -rf "$H"
if [ -e "$H" ]; then echo HOME-DELETED=no; else echo HOME-DELETED=yes; fi
rm -f "/var/lib/$P/hostname"
echo '# backup-test: a line the snapshot does not have' >> /etc/fstab
for f in $OWN "/etc/$P/secrets/backup-test.key"; do mk "$f" 'of this installation'; done
t RESTORE rang backup restore latest
says RESTORE '/etc/fstab'
diff -r "$REF" "$H" > "$R/diff.txt" 2>&1
echo "DIFF-R rc=$? lines=$(wc -l < "$R/diff.txt")"
sums "$H" > "$R/sums.after"
meta "$H" > "$R/meta.after"
mtimes "$H" > "$R/mtimes.after"
echo "SUMS-FILES=$(wc -l < "$R/sums.after")"
if [ -s "$R/sums.before" ] && cmp -s "$R/sums.before" "$R/sums.after"; then echo SUMS=same; else echo SUMS=differ; fi
if [ -s "$R/meta.before" ] && cmp -s "$R/meta.before" "$R/meta.after"; then echo META=same; else echo META=differ; fi
if [ -s "$R/mtimes.before" ] && cmp -s "$R/mtimes.before" "$R/mtimes.after"; then echo MTIMES=same; else echo MTIMES=differ; fi
back=0
for e in $HOME_EXCLUDED; do [ -e "$e" ] && back=$((back + 1)); done
echo "EXCLUDED-RESTORED=$back"
if [ "$(cat "/var/lib/$P/hostname" 2>/dev/null)" = 'machine state that is backed up' ]; then
	echo STATE-FILE=restored
else
	echo STATE-FILE=missing
fi
# a file that belongs to the machine (a `local` rule): kept by a full restore, written
# back when it is named
echo "FSTAB-MARKER-AFTER-RESTORE=$(grep -c 'backup-test' /etc/fstab)"
# shellcheck disable=SC2086
echo "OWN-KEPT=$(grep -lxF 'of this installation' $OWN | wc -l) of $(echo $OWN | wc -w)"
echo "OTHER-SECRET=$(cat "/etc/$P/secrets/backup-test.key")"
t RESTORE-NAMED rang backup restore latest /etc/fstab
echo "FSTAB-MARKER-AFTER-NAMED-RESTORE=$(grep -c 'backup-test' /etc/fstab)"
# a named directory above it: the directory is written back, the machine's own file in it
# is not (it was not named itself), and the command says so
echo '# backup-test: a line the snapshot does not have' >> /etc/fstab
echo 'changed after the snapshot' > /etc/backup-test.conf
t RESTORE-PARENT rang backup restore latest /etc
says RESTORE-PARENT '/etc/fstab'
echo "FSTAB-MARKER-AFTER-PARENT-RESTORE=$(grep -c 'backup-test' /etc/fstab)"
if [ "$(cat /etc/backup-test.conf)" = 'configuration that is backed up' ]; then
	echo PARENT-FILE=restored
else
	echo PARENT-FILE=not-restored
fi
sed -i '/backup-test/d' /etc/fstab
# shellcheck disable=SC2086
echo "OWN-KEPT-UNDER-ETC=$(grep -lxF 'of this installation' $OWN | wc -l)"
t RESTORE-STATE rang backup restore latest "/var/lib/$P"
# shellcheck disable=SC2086
echo "OWN-KEPT-UNDER-STATE=$(grep -lxF 'of this installation' $OWN | wc -l)"
# one key by its name: that one comes back, the certificate next to it does not
t RESTORE-ONE-KEY rang backup restore latest "/etc/$P/secrets" "/etc/$P/secrets/db.key"
echo "ONE-KEY=$(cat "/etc/$P/secrets/db.key"), $(cat "/etc/$P/secrets/db.crt")"
t RESTORE-RELATIVE rang backup restore latest relative/path
t RESTORE-UNKNOWN rang backup restore ffffffff

# --- retention: three snapshots on the same day are more than the rules keep ---
t RUN2 rang backup run
t RUN3 rang backup run
left=$(snapshots)
echo "SNAPSHOTS-AFTER-RUN3=$left"
if [ "$left" -ge 1 ] && [ "$left" -lt 3 ]; then echo RETENTION-DROPPED=yes; else echo RETENTION-DROPPED=no; fi
id3=$(newest)
if [ -n "$id1" ] && [ -n "$id3" ] && [ "$id1" != "$id3" ]; then echo NEWEST-KEPT=yes; else echo NEWEST-KEPT=no; fi
t CHECK rang backup check
says CHECK 'no errors were found'

# --- no restic: a clear error ---
t NO-RESTIC env PATH=/var/empty /usr/bin/rang backup list
says NO-RESTIC 'restic is not installed'

# --- another root (--root), a new repository, a key generated by init ---
ALT=$W/alt
AKEY=$ALT/etc/$P/secrets/backup.key
mk "$ALT/home/$U/docs/a" 'in the other root'
mk "$ALT/home/$U/.claude/.credentials.json" x
mk "$ALT/etc/hostname" alt-host
(umask 077 && rang backup init --root "$ALT" "$REPO2" > "$W/init2.out" 2>&1)
echo "INIT-GENERATED rc=$?"
echo "GENKEY-FILE=$(mode "$AKEY")"
echo "GENKEY-FORMAT=$(grep -c -x -E '[A-HJ-NP-Z2-9]{32}' "$AKEY" 2>/dev/null)"
echo "GENKEY-SHOWN=$(grep -c -x -F -f "$AKEY" "$W/init2.out" 2>/dev/null)"
if [ -s "$AKEY" ] && ! cmp -s "$AKEY" "$KEY"; then echo GENKEY-NEW=yes; else echo GENKEY-NEW=no; fi
t RUN-ALT rang backup run --root "$ALT"
RESTIC_REPOSITORY=$REPO2 RESTIC_PASSWORD_FILE=$AKEY restic ls latest 2>/dev/null | grep '^/' > "$R/ls-alt.txt"
echo "ALT-LS-FILE=$(grep -c -x -F "/home/$U/docs/a" "$R/ls-alt.txt")"
echo "ALT-LS-PREFIXED=$(grep -c -F "$ALT" "$R/ls-alt.txt")"
echo "ALT-LS-CREDENTIALS=$(grep -c 'credentials' "$R/ls-alt.txt")"
echo "ALT-HOST=$(RESTIC_REPOSITORY=$REPO2 RESTIC_PASSWORD_FILE=$AKEY restic snapshots --json 2>/dev/null | grep -c '"hostname":"alt-host"')"
rm -f "$ALT/home/$U/docs/a"
t RESTORE-ALT rang backup restore latest --root "$ALT"
if [ "$(cat "$ALT/home/$U/docs/a" 2>/dev/null)" = 'in the other root' ]; then echo ALT-RESTORED=yes; else echo ALT-RESTORED=no; fi

# --- a repository shared by two machines. The first has a host name; the second has none
# (no etc/hostname under its root) and rules of its own: nothing but an include, and a
# retention of one snapshot. Its runs must neither expire the first machine's snapshots
# nor carry a credentials file, in whatever home directory. ---
HA=$W/host-a
HKEY=$HA/etc/$P/secrets/backup.key
mk "$HA/home/$U/f" 'the machine with a host name'
mk "$HA/etc/hostname" host-a
(umask 077 && rang backup init --root "$HA" "$REPO3" > "$W/init3.out" 2>&1)
echo "INIT-HOST-A rc=$?"
t RUN-HOST-A1 rang backup run --root "$HA"
t RUN-HOST-A2 rang backup run --root "$HA"
# shared <restic snapshots arguments...>: the number of snapshots restic lists in REPO3.
shared() {
	RESTIC_REPOSITORY=$REPO3 RESTIC_PASSWORD_FILE=$HKEY restic snapshots --json "$@" 2>/dev/null |
		tr ',' '\n' | grep -c '"short_id"'
}
echo "HOST-A-SNAPSHOTS-BEFORE=$(shared --host host-a)"
NH=$W/no-host
# G: a group of home directories, one level further down than /home/<user>.
G=team
mk "$NH/home/$U/f" 'the machine without a host name'
mk "$NH/home/$U/.claude/settings.json" '{}'
mk "$NH/home/$U/.claude/.credentials.json" x
mk "$NH/home/$G/member/notes" 'a home directory one level further down'
mk "$NH/home/$G/member/.claude/.credentials.json" x
mk "$NH/etc/$P/backup.rules" 'include /home
keep last 1'
t INIT-NO-HOST rang backup init --root "$NH" "$REPO3" --key-file "$HKEY"
t RUN-NO-HOST1 rang backup run --root "$NH"
t RUN-NO-HOST2 rang backup run --root "$NH"
says RUN-NO-HOST2 'retention is not applied'
echo "HOST-A-SNAPSHOTS-AFTER=$(shared --host host-a)"
echo "SHARED-SNAPSHOTS=$(shared)"
RESTIC_REPOSITORY=$REPO3 RESTIC_PASSWORD_FILE=$HKEY restic ls latest 2>/dev/null | grep '^/' > "$R/ls-own-rules.txt"
echo "OWN-RULES-LS-CREDENTIALS=$(grep -c '\.claude/\.credentials\.json$' "$R/ls-own-rules.txt")"
echo "OWN-RULES-LS-KEPT=$(grep -c -x -F -e "/home/$U/.claude/settings.json" -e "/home/$G/member/notes" "$R/ls-own-rules.txt")"
t RULES-OWN rang backup rules --root "$NH"
says RULES-OWN '.claude/.credentials.json'

# --- no key is in anything this script left readable ---
echo "KEY-IN-RESULTS=$(grep -r -l -F -f "$KEY" "$R" 2>/dev/null | wc -l)"
cat "$AKEY" "$HKEY" > "$W/generated-keys" 2>/dev/null
echo "GENERATED-KEYS=$(grep -c . "$W/generated-keys")"
echo "GENKEY-IN-RESULTS=$(grep -r -l -F -f "$W/generated-keys" "$R" 2>/dev/null | wc -l)"
echo SCENARIO-DONE
