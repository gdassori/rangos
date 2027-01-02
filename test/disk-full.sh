#!/bin/sh
# T04.6 end-to-end: the disk-full watcher and `rang repair` on an installed disk (D04.10 of
# plan/design/04-storage.md). One disk, four boots:
#   1. the live image: test/mkinstalled.sh installs through `installer run` (DOAS=1: a
#      test-only doas rule, so that the logged-in user can run what only root can);
#   2. the installed disk: files are planted in the caches of apk and mise, next to them, and
#      behind links in them; the root file system is filled to 96 % and nothing is started by
#      hand: cron has to. The clock is set forward to shortly before the next five minutes,
#      so that the test does not wait for them. That is done twice. First the packages of the
#      system are in the cache of apk, where the installer leaves them (T05.12): to empty it
#      makes so much room that there is nothing to give notice of. Then the cache holds next
#      to nothing, and the disk stays full: the notice. At the end the kernel is made to mark the
#      file system as damaged, and the machine is switched off without a shutdown: the root
#      is dirty in both ways there are;
#   3. the live image against that disk: `rang repair`, with the refusals, the damage that
#      needs an agreement (a directory's inode is cleared with debugfs) and a signal; then
#      a second installed disk next to it, a file in memory behind a loop device: its
#      recovery key, nodes that lead to another disk than their name says, and a disk or a
#      mapping that becomes another one while `rang repair` runs;
#   4. the installed disk again: it starts, and the login shows the banner.
#
# The Done-check of T04.6 is checked clause by clause; those lines start "Done-check".
#
# Secrets (F30) are only ever in mode-600 files under out/test, which qemu.py types at the
# guest's prompts or copies into it (GUEST_FILES). Exit codes and values inside the guest are
# printed as distinct tags, each on its own line, and matched as whole lines (F29).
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
line() { printf '%s\n' "$1" | grep -qxF -- "$2"; }
# all <text> <whole line>...: every one of the lines is there.
all() { a_text=$1; shift; for a_line in "$@"; do line "$a_text" "$a_line" || return 1; done; }
# tagged <text> <TAG>: the lines "<TAG>: ..." of <text>, without the tag.
tagged() { printf '%s\n' "$1" | sed -n "s/^$2: //p"; }

mkdir -p "$ROOT/out/test"
img="$ROOT/out/test/disk-full.img"
passf="$ROOT/out/test/disk-full.pass"
userpassf="$ROOT/out/test/disk-full.userpass"
patterns="$ROOT/out/test/disk-full.patterns"
serial="$ROOT/out/test/serial.log"
cleanup() { rm -f "$img" "$passf" "$userpassf" "$patterns"; }
trap cleanup EXIT
cleanup

# scan <captured output>: neither it nor the serial log of the run that produced it may
# contain a generated secret, plain or in base64 (the form qemu.py copies files in).
leaked=0
scan() {
	[ -s "$patterns" ] || return 0
	if printf '%s\n' "$1" | grep -qF -f "$patterns"; then leaked=1; fi
	if [ -f "$serial" ] && grep -qaF -f "$patterns" "$serial"; then leaked=1; fi
}

# --- 1. a fresh install, through the installer ---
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
	echo "disk-full.sh: no installed disk, nothing to test" >&2
	exit 1
fi

export PASSPHRASE_FILE=$passf
export LOGIN_USER=$DEFAULT_USER
export LOGIN_PASS_FILE=$userpassf

# --- 2. the installed disk ---
script=$(cat <<'GUEST'
apk info -e e2fsprogs > /dev/null; echo "E2FSPROGS-RC=$?"
rang repair; echo "REPAIR-HERE-RC=$?"
doas sh -s <<'ROOTSH'
exec 2>&1
rc-service crond status > /dev/null 2>&1; echo "CROND-RC=$?"
echo "CRON-LINES: $(grep -c '/usr/libexec/os/os-diskwatch$' /etc/crontabs/root)"
echo "NOTICE-BEFORE: $(ls /run/os/disk.notice 2>/dev/null | wc -l)"
# An older generation, which has what is removed here: it needs that from the cache.
ao rm --yes tmux > /run/rm.log 2>&1; echo "OLDER-RC=$?"
network() { rang generations > /run/generations; grep -c 'needs the network: ' /run/generations; }
echo "OLDER-NEEDS-NETWORK-BEFORE: $(network)"
U=/home/@USER@
plant() { mkdir -p "$(dirname "$1")"; head -c 100000 /dev/urandom > "$1"; }
deep=$(printf 'd/%.0s' $(seq 80))
# What may go: the two caches, with links that lead out of them, and a directory far down.
in_caches() {
	plant $U/.cache/mise/a; plant $U/.cache/mise/node/b; plant $U/.cache/mise/${deep}deep
	plant /var/cache/apk/APKINDEX.0badcafe.tar.gz; plant /var/cache/apk/x-1.0-r0.0badcafe.apk
	ln -s $U/projects $U/.cache/mise/projects
	ln -s /var/victim $U/.cache/mise/node/victim
	chown -R -h @USER@: $U/.cache/mise/a $U/.cache/mise/node $U/.cache/mise/d $U/.cache/mise/projects
}
# What must stay, next to them ...
plant $U/.cache/mise.toml; plant $U/.cache/other/a; plant $U/.local/share/mise/tool; plant $U/projects/p
plant /var/cache/apk.other; plant /var/cache/misc/a
# ... and behind links: from inside the cache, in place of it, and in place of what is above it.
# The person's own files, which the account could delete, and root's, which only root could.
plant /root/victim/a; plant /var/victim/mise/a; chmod -R 777 /var/victim
in_caches
for a in linkone linktwo; do adduser -D -h /srv/$a $a; done
plant /srv/linkone/projects/p; mkdir -p /srv/linkone/.cache; ln -s /srv/linkone/projects /srv/linkone/.cache/mise
ln -s /root/victim /srv/linktwo/.cache; mkdir /root/victim/mise; plant /root/victim/mise/a
chown -R -h @USER@: $U; for a in linkone linktwo; do chown -R -h $a: /srv/$a; done
# A directory in the cache that another file system is mounted on.
mkdir $U/.cache/mise/mounted; mount -t tmpfs -o mode=777 none $U/.cache/mise/mounted; plant $U/.cache/mise/mounted/a
chown -R @USER@: $U/.cache/mise
# A directory of root's in the cache: the account cannot empty it, and root does not either.
plant $U/.cache/mise/roots/a; chown -R 0:0 $U/.cache/mise/roots; chmod 755 $U/.cache/mise/roots
list() {
	find /home /srv /root /etc /var/cache /var/victim ! -type d | sort | while read -r f; do
		if [ -L "$f" ]; then echo "$f -> $(readlink "$f")"; else echo "$f $(sha256sum < "$f")"; fi
	done
}
# children: the processes cron has started and not taken note of the end of, the ended ones included.
children() { pgrep -P "$(cat /run/crond.pid)"; }
# full: the root file system is made 96 % full, and the clock is set to 3 s before a tick of cron.
full() {
	rm -f /fill
	# No tick of the real clock may fall into the fill (F128): the watcher would see a disk that
	# is not at 96 % yet. And cron must have no job left. busybox cron first starts what is due
	# and only then looks which jobs have ended; one that it has not seen the end of is skipped,
	# until its next time, five minutes later. After a jump of the clock the watcher has just
	# run: a second jump before cron's next look, up to ten seconds later, was for nothing.
	while start=$(date +%s); [ $((start % 300)) -lt 15 ] || [ $((start % 300)) -ge 240 ] || children > /dev/null; do sleep 1; done
	set -- $(df -P / | tail -n 1)
	dd if=/dev/zero of=/fill bs=1024 count=$((($3 + $4) * 96 / 100 - $3)) 2>/dev/null
	sync
	df -P / | awk 'END { print $5 }' > /run/filled
	now=$(date +%s)
	date -s "@$(((now / 300 + 1) * 300 - 3))" > /dev/null
}
# compared: what the two lists differ in. busybox diff: "-<line>" is no longer there,
# "+<line>" is new.
compared() { diff /run/before /run/after | sed -n 's,^-\(/[^ ]*\) .*,GONE: \1,p; s,^+/,CHANGED: /,p'; }
logged() { grep 'os-diskwatch' /var/log/messages; }
# watched <lines>: waits until the watcher has logged more than so many lines, which it does
# last, and says how long that took. Cron sleeps until the full minute it counted before the
# clock was set: the watcher starts up to 60 s after the jump. 240 s leaves it 180 for its work,
# and ends before the next tick of 300 s, so that what is found is of this jump.
watched() {
	i=0
	until [ "$(logged | wc -l)" -gt "$1" ] || [ "$i" -ge 240 ]; do i=$((i + 1)); sleep 1; done
	echo "INFO the watcher was done after $i s"
}

# First, with the packages of the system in the cache.
list > /run/before
echo "REAL-PACKAGES: $(apk info | wc -l), not in the cache $(apk info -v | while read -r p; do ls /var/cache/apk/"$p".*.apk; done 2>&1 >/dev/null | wc -l)"
lines=$(logged | wc -l)
full; echo "REAL-FILLED: $(cat /run/filled)"
watched "$lines"
echo "INFO the disk is $(df -P / | awk 'END { print $5 }') full now"
[ "$(df -P / | awk 'END { print $5 + 0 }')" -lt 90 ]; echo "REAL-ROOM=$?"
echo "REAL-NOTICE: $(ls /run/os/disk.notice 2>/dev/null | wc -l)"
list > /run/after
# What has to be gone, from the first list: all of the cache of apk, and what was planted in
# that of mise but for the two directories nobody may empty.
sed 's/ .*//' /run/before | grep -e '^/var/cache/apk/' -e "^$U/.cache/mise/" | grep -v -e "^$U/.cache/mise/mounted/" -e "^$U/.cache/mise/roots/" | sed 's/^/GONE: /' > /run/want
compared > /run/gone
echo "INFO gone: $(grep -c ' /var/cache/apk/' /run/gone) files of the cache of apk, $(grep -vc ' /var/cache/apk/' /run/gone) others"
if cmp -s /run/want /run/gone; then echo "REAL-GONE: what had to be, and nothing else"; else diff /run/want /run/gone | sed 's/^/REAL-GONE-DIFF: /'; fi
logged | sed 's/^/REAL-LOG: /'
logged | wc -l > /run/log.lines
echo "OLDER-NEEDS-NETWORK: $(network)"
sed 's/^/REAL-GENERATIONS: /' /run/generations

# Then with next to nothing there.
in_caches
list > /run/before
echo "PLANTED: $(wc -l < /run/before)"
echo "PLANTED-LINKS: $(grep -c ' -> /[a-z]*/[a-z]*/projects$\| -> /var/victim$\| -> /root/victim$' /run/before)"

full
echo "FILLED: $(cat /run/filled)"
echo "INFO the fill took $((now - start)) s"
echo "FILLED-UNSEEN: $((now / 300 - start / 300)) ticks, $(ls /run/os/disk.notice 2>/dev/null | wc -l) notices"
watched "$(cat /run/log.lines)"
sed 's/^/NOTICE: /' /run/os/disk.notice
echo "NOTICE-FILE: $(stat -c '%a %U' /run/os/disk.notice)"
list > /run/after
compared
echo "CACHE-DIRS: $(cd $U/.cache/mise && find . -type d | sort | tr '\n' ' ')"
logged | tail -n "+$(($(cat /run/log.lines) + 1))" | sed 's/^/LOG: /'
ROOTSH
echo "ROOT-RC=$?"
echo "BANNER-BEGIN"; sh -lic true < /dev/null 2> /dev/null; echo "BANNER-END"
echo "NOT-ASKED-FOR: $(sh -lc true 2>&1 | wc -c)"
doas sh -s <<'ROOTSH'
fs=$(ls -d /sys/fs/ext4/dm-*)
echo "FS: $fs"
echo test > "$fs/trigger_fs_error"
sync
ROOTSH
echo "BOOT2-END"
GUEST
)
script=$(printf '%s\n' "$script" | sed "s/@USER@/$DEFAULT_USER/g")
rc=0
# The time: twice, at most 85 s until `full` may begin and 240 s in `watched`, and the rest.
out=$(CMD_TIMEOUT=${CMD_TIMEOUT:-900} qemu_py "$img" diskboot "$script" 2>&1) || rc=$?
scan "$out"
printf '%s\n' "$out"
check "the installed disk boots, and the commands ran to their end" eval '[ "$rc" -eq 0 ] && all "$out" ROOT-RC=0 BOOT2-END'
check "Done-check: apk info -e e2fsprogs succeeds on the installed system" line "$out" "E2FSPROGS-RC=0"
check "cron is running there and has the watcher twice, at every boot and every five minutes" all "$out" "CROND-RC=0" "CRON-LINES: 2"
check "with room on the disk there is no notice" line "$out" "NOTICE-BEFORE: 0"
check "at first every package of the system is in the cache of apk, and the disk is filled to 96 %" \
	eval 'tagged "$out" REAL-PACKAGES | grep -qx "[1-9][0-9]*, not in the cache 0" && line "$out" "REAL-FILLED: 96%"'
check "at 96 % cron empties that cache and that of mise: exactly what the first list has there, no other file is gone or changed" \
	line "$out" "REAL-GONE: what had to be, and nothing else"
check "that made room, under 90 %: there is no notice" all "$out" "REAL-ROOM=0" "REAL-NOTICE: 0"
check "the system log has it, and how much came free" \
	eval 'tagged "$out" REAL-LOG | grep -q "the disk is [1-8][0-9] % full, [0-9]* MiB left; emptied the cache of apk and of mise (in part): [0-9]* MiB freed$"'
check "rang generations says that the older one needs the network now" \
	all "$out" "OLDER-RC=0" "OLDER-NEEDS-NETWORK-BEFORE: 0" "OLDER-NEEDS-NETWORK: 1"
check "the root file system is filled to 96 % again, with nothing left there that would help" line "$out" "FILLED: 96%"
check "no tick of cron fell into the fill, and there is no notice yet" line "$out" "FILLED-UNSEEN: 0 ticks, 0 notices"
banner=$(printf '%s\n' "$out" | sed -n '/^BANNER-BEGIN$/,/^BANNER-END$/p')
said=$(printf '%s\n' "$banner" | grep -c '^The disk is 9[56] % full: [0-9]* MiB left\.$') || true
check "Done-check: at 96 % a login shell shows the banner" [ "$said" -eq 1 ]
check "the banner says what was done, and nothing else was" \
	all "$banner" "The download cache of apk was emptied to make room; nothing else was deleted." \
	"The download cache of mise was emptied only in part: something in it could not be deleted."
check "a shell that nobody types in does not show it" line "$out" "NOT-ASKED-FOR: 0"
check "the notice is root's, and everybody can read it" line "$out" "NOTICE-FILE: 644 root"
want_gone="/home/$DEFAULT_USER/.cache/mise/a
/home/$DEFAULT_USER/.cache/mise/$(printf 'd/%.0s' $(seq 80))deep
/home/$DEFAULT_USER/.cache/mise/node/b
/home/$DEFAULT_USER/.cache/mise/node/victim
/home/$DEFAULT_USER/.cache/mise/projects
/var/cache/apk/APKINDEX.0badcafe.tar.gz
/var/cache/apk/x-1.0-r0.0badcafe.apk"
check "Done-check: at 96 % the caches of apk and mise are purged" [ "$(tagged "$out" GONE)" = "$want_gone" ]
if [ "$(tagged "$out" GONE)" = "$want_gone" ] && [ -z "$(tagged "$out" CHANGED)" ] && line "$out" "PLANTED-LINKS: 4"; then
	ok "Done-check: only those: no other file of /home, /srv, /root, /etc and /var/cache is gone or changed ($(tagged "$out" PLANTED) before)"
else
	bad "Done-check: only those: no other file of /home, /srv, /root, /etc and /var/cache is gone or changed"
fi
check "the four links out of the caches were not followed, to the person's files nor to root's" \
	eval '[ "$(tagged "$out" GONE)" = "$want_gone" ] && line "$out" "PLANTED-LINKS: 4"'
check "nothing is left of the directories there either, but root's and the one another file system is mounted on" \
	line "$out" "CACHE-DIRS: . ./mounted ./roots "
if printf '%s\n' "$out" | grep -q '^LOG: .*emptied the cache of apk and of mise (in part): [0-9]* KiB freed$'; then
	ok "the system log has the purge and how much came free"
else
	bad "the system log has the purge and how much came free"
fi
if line "$out" "REPAIR-HERE-RC=1" && printf '%s\n' "$out" | grep -q '^Start the machine from the live medium'; then
	ok "rang repair on the running system repairs nothing and says what to do instead"
else
	bad "rang repair on the running system repairs nothing and says what to do instead"
fi

# --- 3. the live image against the disk of that machine ---
live=$(cat <<'GUEST'
exec 2>&1
. /etc/os-release
for p in /sys/block/*/*/uevent; do
	if grep -qx "PARTNAME=$ID-root" "$p"; then PART=$(basename "$(dirname "$p")"); D=$(basename "$(dirname "$(dirname "$p")")"); fi
done
echo "INFO the installed system is on $D, its root is $PART"
modprobe dm_crypt; modprobe ext4
# The test's own look at the volume, by a mapping of its own.
opened() { cryptsetup open --type luks --key-file /tmp/pass "$@" /dev/$PART t046; }
closed() { cryptsetup close t046; }
word() { dd if=/dev/mapper/t046 bs=1 skip=$1 count=2 2>/dev/null | od -An -tu2 | tr -d ' '; }
# marks <TAG>: what the superblock says: s_state (1 clean, 2 errors) and the journal's flag.
marks() { opened --readonly; echo "$1: state=$(word 1082) journal=$((($(word 1120) & 4) / 4))"; closed; }
maps() { echo "$1: $(ls /dev/mapper | grep -vx control | tr '\n' ' ')"; }
# The rest of the disk: the table and the ESP.
rest() { { dd if=/dev/$D bs=1M count=1; cat /dev/${PART%2}1; } 2>/dev/null | sha256sum; }
rest > /run/rest
# Stand-ins that write down how the two programs are called, then run them.
mkdir -p /run/bin
for c in fsck.ext4 cryptsetup; do
	printf '#!/bin/sh\necho "%s $*" >> /run/calls\nexec /sbin/%s "$@"\n' $c $c > /run/bin/$c
	chmod 755 /run/bin/$c
done
ls -l /sbin/fsck.ext4 /sbin/cryptsetup
repair() { : > /run/calls; PATH=/run/bin:$PATH rang repair "$@"; }
calls() { sed "s/repair-[0-9]*/repair-N/g; s/^/$1: /" /run/calls; }

marks DIRTY
repair; echo "NODISK-RC=$?"; calls NODISK
repair /dev/$PART; echo "PARTITION-RC=$?"; calls PARTITION
opened; repair /dev/$D; echo "INUSE-RC=$?"; calls INUSE; maps INUSE-MAPS; closed
printf 'not the passphrase\n' | repair /dev/$D; echo "WRONG-RC=$?"; maps WRONG-MAPS
marks STILL-DIRTY

# Here the passphrase is asked for on the terminal.
repair /dev/$D; echo "DIRTY-RC=$?"; calls DIRTY-CALL; maps DIRTY-MAPS
marks REPAIRED
opened; mount -t ext4 /dev/mapper/t046 /mnt; echo "MOUNT-RC=$?"
echo "HOSTNAME-THERE: $(cat /mnt/etc/hostname)"
mkdir -p /mnt/srv/lost; echo kept > /mnt/srv/lost/file; umount /mnt; closed
repair --json /dev/$D < /tmp/pass; echo "CLEAN-RC=$?"; calls CLEAN-CALL

# A signal while fsck.ext4 is at work.
cp /run/bin/fsck.ext4 /run/fsck.saved
printf '#!/bin/sh\ntouch /run/working\nexec sleep 100\n' > /run/bin/fsck.ext4
repair /dev/$D < /tmp/pass > /run/signal.out &
pid=$!
i=0; until [ -e /run/working ] || [ $i -ge 60 ]; do i=$((i + 1)); sleep 1; done
maps SIGNAL-DURING | sed 's/repair-[0-9]*/repair-N/'
# $pid is the shell of the function: the signal is for the program.
kill -TERM $(pidof rang); wait $pid; echo "SIGNAL-RC=$?"; maps SIGNAL-MAPS; cat /run/signal.out
mv /run/fsck.saved /run/bin/fsck.ext4

# Damage that takes a decision: a directory whose inode is gone. debugfs makes it; `script`
# gives the question a terminal.
i=0; until ip -4 addr show eth0 | grep -q 'inet ' || [ $i -ge 30 ]; do i=$((i + 1)); sleep 1; done
i=0; until apk --no-cache -X @MIRROR@/@BRANCH@/main add e2fsprogs-extra util-linux-misc || [ $i -ge 3 ]; do i=$((i + 1)); sleep 2; done
opened; debugfs -w -R 'clri /srv/lost' /dev/mapper/t046; closed
repair /dev/$D < /tmp/pass; echo "DAMAGE-RC=$?"; calls DAMAGE-CALL; maps DAMAGE-MAPS
marks DAMAGED
# The same on a terminal, a pseudo-terminal of `script`. typed <TAG> <keys at the question>
: > /run/typed
until_there() { i=0; until grep -q "$1" /run/typed || [ $i -ge 300 ]; do i=$((i + 1)); sleep 0.2; done; sleep 0.5; }
typed() {
	: > /run/typed; : > /run/calls
	{
		until_there 'Enter passphrase'; cat /tmp/pass; echo
		until_there 'Repair it now?'; printf "$2"
		until_there '^RC='
	} | PATH=/run/bin:$PATH script -q -f -c "trap : INT; rang repair /dev/$D; echo RC=\$?" /run/typed > /dev/null
	tr -d '\r' < /run/typed | sed -n "/Repair it now/,\$p" | grep -v '^Script ' | sed "s/^/$1: /"; calls $1-CALL; maps $1-MAPS
}
typed TYPED-NO 'n\n'
typed TYPED-INT '\003'
typed TYPED-YES 'y\n'
marks TYPED
opened; mount -t ext4 /dev/mapper/t046 /mnt; echo "FOUND: $(cat /mnt/lost+found/*)"
mkdir -p /mnt/srv/again; echo again > /mnt/srv/again/file; umount /mnt
debugfs -w -R 'clri /srv/again' /dev/mapper/t046; closed
repair --yes /dev/$D < /tmp/pass; echo "AGREED-RC=$?"; calls AGREED-CALL; maps AGREED-MAPS
marks AGREED
# Ctrl-C at the passphrase.
: > /run/typed; : > /run/calls
{ until_there 'Enter passphrase'; printf '\003'; until_there '^RC='; } |
	PATH=/run/bin:$PATH script -q -f -c "trap : INT; rang repair /dev/$D; echo RC=\$?" /run/typed > /dev/null
echo "PROMPT-INT: $(tr -d '\r' < /run/typed | grep '^RC=')"; calls PROMPT-INT-CALL; maps PROMPT-INT-MAPS

# A second disk with an installed system, laid out as the installer does it: a file in
# memory behind a loop device.
modprobe loop
dd if=/dev/zero of=/run/second.img bs=1M count=0 seek=1200 2>/dev/null
losetup -P /dev/loop0 /run/second.img
(umask 077; tr -dc A-Za-z0-9 < /dev/urandom | head -c 24 > /run/second.pass)
/usr/libexec/os/os-data-init --yes --recovery-key-file /run/second.key --passphrase-file /run/second.pass /dev/loop0 > /run/second.log 2>&1
echo "SECOND-RC=$?"; tail -n 1 /run/second.log
second() { cryptsetup open --type luks --key-file /run/second.pass "$@" /dev/loop0p2 t046b; }
repair; echo "BOTH-RC=$?"
repair /dev/loop0 < /run/second.key; echo "RECOVERY-RC=$?"; calls RECOVERY-CALL; maps RECOVERY-MAPS

# A node with the name of one disk and the number of the other; then the same with the
# partition's node.
node() { rm -f "$1"; mknod "$1" b $(tr : ' ' < /sys/class/block/$2/dev); }
mkdir -p /run/node; node /run/node/loop0 $D
repair /run/node/loop0 < /run/second.key; echo "NODE-RC=$?"; calls NODE-CALL; maps NODE-MAPS
node /dev/loop0p2 $PART
repair /dev/loop0 < /tmp/pass; echo "PARTNODE-RC=$?"; calls PARTNODE-CALL; maps PARTNODE-MAPS
for m in $(ls /dev/mapper | grep -vx control); do cryptsetup close $m; done
node /dev/loop0p2 loop0p2

# A mapping with the right name on another disk: made by this run's cryptsetup, and there
# already when it starts.
cp /run/bin/cryptsetup /run/cryptsetup.saved
for how in made found; do
	cat > /run/bin/cryptsetup <<STANDIN
#!/bin/sh
echo "cryptsetup \$*" >> /run/calls
[ "\$1" = open ] || exec /sbin/cryptsetup "\$@"
/sbin/cryptsetup open --type luks --key-file /tmp/pass /dev/$PART "\$5" || exit 9
[ $how = made ] || exec /sbin/cryptsetup "\$@"
STANDIN
	repair /dev/loop0 < /run/second.key; echo "MAP-$how-RC=$?"; calls MAP-$how-CALL
	maps MAP-$how-MAPS | sed 's/repair-[0-9]*/repair-N/'
	for m in $(ls /dev/mapper | grep -vx control); do cryptsetup close $m; done
done
cp /run/cryptsetup.saved /run/bin/cryptsetup

# Another disk in the place of the first one, at three moments: right before the disk is
# opened, before the first fsck.ext4, and while the person reads what is damaged. A disk in
# use cannot be taken out here, so what the kernel says of it is changed: its diskseq.
echo 999999 > /run/seq
seq=$(readlink -f /sys/block/loop0)/diskseq
swap="mount --bind /run/seq $seq"
second; mount -t ext4 /dev/mapper/t046b /mnt; mkdir -p /mnt/srv/lost; echo kept > /mnt/srv/lost/file; umount /mnt
debugfs -w -R 'clri /srv/lost' /dev/mapper/t046b; cryptsetup close t046b
printf '#!/bin/sh\n%s\n' "$swap" > /run/bin/modprobe; chmod 755 /run/bin/modprobe
repair --yes /dev/loop0 < /run/second.key; echo "SEQ-OPEN-RC=$?"; calls SEQ-OPEN-CALL; maps SEQ-OPEN-MAPS
rm /run/bin/modprobe; while umount $seq 2>/dev/null; do :; done
printf '#!/bin/sh\necho "cryptsetup $*" >> /run/calls\n/sbin/cryptsetup "$@"; rc=$?\n[ "$1" != open ] || %s\nexit $rc\n' "$swap" > /run/bin/cryptsetup
repair --yes /dev/loop0 < /run/second.key; echo "SEQ-FIRST-RC=$?"; calls SEQ-FIRST-CALL; maps SEQ-FIRST-MAPS
cp /run/cryptsetup.saved /run/bin/cryptsetup; while umount $seq 2>/dev/null; do :; done
cp /run/bin/fsck.ext4 /run/fsck.saved
printf '#!/bin/sh\necho "fsck.ext4 $*" >> /run/calls\n/sbin/fsck.ext4 "$@"; rc=$?\n[ "$2" != -n ] || %s\nexit $rc\n' "$swap" > /run/bin/fsck.ext4
repair --yes /dev/loop0 < /run/second.key; echo "SEQ-YES-RC=$?"; calls SEQ-YES-CALL; maps SEQ-YES-MAPS
mv /run/fsck.saved /run/bin/fsck.ext4; while umount $seq 2>/dev/null; do :; done
repair --yes /dev/loop0 < /run/second.key; echo "SEQ-NONE-RC=$?"; maps SEQ-NONE-MAPS
rest | cmp - /run/rest && echo "REST: same"
marks FIRST-DISK
echo "LIVE-END"
GUEST
)
live=$(printf '%s\n' "$live" | sed "s|@MIRROR@|$ALPINE_MIRROR|; s|@BRANCH@|$ALPINE_BRANCH|")
rc=0
out=$(
	export EXTRA_DISK=$img LIVE_FIRST=1 NET=1 GUEST_FILES="$passf:/tmp/pass" CMD_TIMEOUT=${CMD_TIMEOUT:-600}
	"$TESTDIR/run.sh" "$live" 2>&1
) || rc=$?
scan "$out"
printf '%s\n' "$out"
check "the live medium starts with that disk, and the commands ran to their end" eval '[ "$rc" -eq 0 ] && line "$out" LIVE-END'
check "the root is dirty: marked as damaged, and its journal not replayed" line "$out" "DIRTY: state=3 journal=1"
check "without a disk: exit 2, and the list of what could be repaired" \
	eval 'line "$out" "NODISK-RC=2" && printf "%s\n" "$out" | grep -q "^  /dev/vda  "'
check "a partition in place of a disk: exit 1, and the disk to name" \
	eval 'line "$out" "PARTITION-RC=1" && printf "%s\n" "$out" | grep -q "is a partition; name the whole disk: /dev/vda\.$"'
check "a disk in use: exit 1, and what somebody else has opened stays open" all "$out" "INUSE-RC=1" "INUSE-MAPS: t046 "
check "none of the three has started cryptsetup or fsck.ext4" \
	eval '! printf "%s\n" "$out" | grep -qE "^(NODISK|PARTITION|INUSE): "'
check "a wrong passphrase: exit 1, nothing left open, nothing changed" \
	all "$out" "WRONG-RC=1" "WRONG-MAPS: " "STILL-DIRTY: state=3 journal=1"
map=/dev/mapper/$PRODUCT_ID-repair-N
dirty_calls=$(tagged "$out" DIRTY-CALL)
if line "$dirty_calls" "fsck.ext4 -f -p -C 0 $map" || line "$dirty_calls" "fsck.ext4 -f -p $map"; then
	ok "Done-check: rang repair on a root marked dirty runs fsck.ext4"
else
	bad "Done-check: rang repair on a root marked dirty runs fsck.ext4"
fi
check "Done-check: and returns it to a clean state (exit 5: repaired)" \
	eval 'all "$out" "DIRTY-RC=5" "REPAIRED: state=1 journal=0" && printf "%s\n" "$out" | grep -q "^rang repair: repaired: "'
check "Done-check: and to a mountable one, with the files of the system" all "$out" "MOUNT-RC=0" "HOSTNAME-THERE: $PRODUCT_ID"
check "it asked nothing and repaired without -y; the disk is closed again" \
	eval '! printf "%s\n" "$dirty_calls" | grep -q -- " -y " && line "$out" "DIRTY-MAPS: "'
check "a clean root: exit 0, and --json says clean" all "$out" "CLEAN-RC=0" '{"disk":"/dev/vda","result":"clean"}'
check "a signal while fsck.ext4 is at work: exit 1, and the disk is closed" \
	all "$out" "SIGNAL-DURING: $PRODUCT_ID-repair-N " "SIGNAL-RC=1" "SIGNAL-MAPS: "
check "damage that takes a decision, and nobody to ask: exit 4, it is listed and left" \
	eval 'line "$out" "DAMAGE-RC=4" && printf "%s\n" "$out" | grep -q "^  Unattached inode " && line "$out" "DAMAGED: state=3 journal=0"'
check "... fsck.ext4 was not told to answer yes, and the disk is closed" \
	eval '! tagged "$out" DAMAGE-CALL | grep -q -- " -y " && tagged "$out" DAMAGE-CALL | grep -q -- " -n " && line "$out" "DAMAGE-MAPS: "'
check "at the question, n: exit 4, and no fsck.ext4 -y" \
	eval 'line "$out" "TYPED-NO: RC=4" && ! tagged "$out" TYPED-NO-CALL | grep -q -- " -y " && line "$out" "TYPED-NO-MAPS: "'
check "at the question, Ctrl-C: exit 1, no fsck.ext4 -y, and the disk is closed" \
	eval 'line "$out" "TYPED-INT: RC=1" && ! tagged "$out" TYPED-INT-CALL | grep -q -- " -y " && line "$out" "TYPED-INT-MAPS: "'
check "at the question, y: exit 5, clean, and the file that lost its name is in lost+found" \
	all "$out" "TYPED-YES: RC=5" "TYPED: state=1 journal=0" "FOUND: kept" "TYPED-YES-MAPS: "
check "with --yes it does not ask: exit 5, and clean" \
	eval 'all "$out" "AGREED-RC=5" "AGREED: state=1 journal=0" "AGREED-MAPS: " && tagged "$out" AGREED-CALL | grep -q -- " -y "'
check "Ctrl-C at the passphrase: exit 1, no fsck.ext4, and nothing is left open" \
	eval 'all "$out" "PROMPT-INT: RC=1" "PROMPT-INT-MAPS: " && ! tagged "$out" PROMPT-INT-CALL | grep -q fsck'
second_calls="cryptsetup open --type luks /dev/loop0p2 $PRODUCT_ID-repair-N"
second_close="cryptsetup close $PRODUCT_ID-repair-N"
# no_fsck <TAG>: that run started no fsck.ext4, and nothing is open after it.
no_fsck() { ! tagged "$out" "$1-CALL" | grep -q fsck && line "$out" "$1-MAPS: "; }
check "two disks with an installed system: without a disk both are listed, exit 2" \
	eval 'all "$out" "SECOND-RC=0" "BOTH-RC=2" && [ "$(printf "%s\n" "$out" | grep -c "^  /dev/\(vda\|loop0\)  ")" -ge 3 ]'
check "the recovery key of the disk is accepted: exit 0, clean" \
	eval 'all "$out" "RECOVERY-RC=0" "RECOVERY-MAPS: " && line "$(tagged "$out" RECOVERY-CALL)" "$second_calls"'
check "a node with the name of one disk and the number of another: exit 1, both are named, nothing is opened" \
	eval 'line "$out" "NODE-RC=1" && [ -z "$(tagged "$out" NODE-CALL)" ] && line "$out" "rang repair: not checked: /run/node/loop0 has the name of one disk and leads to another, /dev/vda. If that is the one you mean, name it."'
check "the same with the node of the partition: exit 1, nothing is opened" \
	eval 'line "$out" "PARTNODE-RC=1" && [ -z "$(tagged "$out" PARTNODE-CALL)" ] && line "$out" "PARTNODE-MAPS: "'
check "a mapping that this run made on another disk: exit 1, no fsck.ext4, and it is closed" \
	eval 'line "$out" "MAP-made-RC=1" && no_fsck MAP-made'
check "a mapping of that name that somebody else has made on another disk: exit 1, no fsck.ext4, and it stays open" \
	eval 'all "$out" "MAP-found-RC=1" "MAP-found-MAPS: $PRODUCT_ID-repair-N " && [ "$(tagged "$out" MAP-found-CALL)" = "$second_calls" ]'
check "another disk in its place before it is opened: exit 1, cryptsetup is not started" \
	eval 'line "$out" "SEQ-OPEN-RC=1" && [ -z "$(tagged "$out" SEQ-OPEN-CALL)" ]'
check "... before the first fsck.ext4: exit 1, it is not started, and the mapping is closed" \
	eval 'line "$out" "SEQ-FIRST-RC=1" && no_fsck SEQ-FIRST && line "$(tagged "$out" SEQ-FIRST-CALL)" "$second_close"'
check "... before fsck.ext4 -y, agreed to with --yes: exit 1, it is not started, and the mapping is closed" \
	eval 'all "$out" "SEQ-YES-RC=1" "SEQ-YES-MAPS: " && tagged "$out" SEQ-YES-CALL | grep -q -- " -n " && ! tagged "$out" SEQ-YES-CALL | grep -q -- " -y "'
check "... and with the disk as it was, that repair is made: exit 5" all "$out" "SEQ-NONE-RC=5" "SEQ-NONE-MAPS: "
check "the first disk is as clean as before all this" line "$out" "FIRST-DISK: state=1 journal=0"
check "the partition table and the ESP are the same bytes as before" line "$out" "REST: same"

# --- 4. the installed disk again: the next login ---
rc=0
out=$(qemu_py "$img" diskboot 'echo BOOT4-END' 2>&1) || rc=$?
scan "$out"
printf '%s\n' "$out"
check "the repaired disk starts" eval '[ "$rc" -eq 0 ] && line "$out" BOOT4-END'
screen=$(tr -d '\r' < "$serial")
said=$(printf '%s\n' "$screen" | grep -c '^The disk is 9[56] % full: [0-9]* MiB left\.$') || true
check "Done-check: the next login on the console shows the banner" [ "$said" -eq 1 ]

check "no generated secret is in any output or serial log" [ "$leaked" -eq 0 ]
if [ "$fail" -eq 0 ]; then echo "disk-full.sh: all checks passed"; else echo "disk-full.sh: FAILURES above" >&2; fi
exit "$fail"
