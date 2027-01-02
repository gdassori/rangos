#!/bin/sh
# T05.12 end-to-end: `rang generations`, `rang rollback` and the packages kept for it, on an
# installed disk (ruling 1.32, X22 of plan/design/00-cross-area.md), with finding F90 (b).
#
#   1. test/mkinstalled.sh builds a disk through `installer run` (DOAS=1: plus a test-only
#      doas rule, so that the logged-in user can look at what only root may read);
#   2. boot 1, with a network: three `ao` changes, and one commit of /etc by hand with an
#      account and a file in it: `rang generations`, and what the cache holds;
#   3. boot 2, WITHOUT a network card: back to the first of them, forward again, a system
#      that is not what its record says, and a rollback that is killed half-way: it goes
#      back, and it goes on;
#   4. boot 3, with a network: a package that is not kept any more is downloaded; a fourth
#      `ao` change; then another kernel through `rang apply` (a real one: the linux-lts of
#      the branch before, as in test/kernel-upgrade.sh);
#   5. boot 4, without a network card, on that other kernel: a generation whose packages are
#      not kept any more; then back over the change of kernel, first with no room on the ESP
#      for the boot image, which is F90 (b), then `rang apply` makes the image;
#   6. boot 5, without a network card: the first kernel runs. A generation that holds a
#      password file. A rollback that is killed when it has made the boot image, between two
#      generations of one kernel with other command lines, and back. Then one to the other
#      kernel, and the power goes when apk has done its part: qemu.py kills QEMU when the
#      command of a boot has ended, and what the guest has not synced is lost;
#   7. boot 6, without a network card: what the power cut left, and back.
#   (test/rollback-cut.sh cuts at many more points, without a VM.)
#
# The Done-check of T05.12 is checked clause by clause; those lines start "Done-check".
#
# Secrets (F30) are only ever in mode-600 files under out/test; exit codes and values inside
# the guest are printed as distinct tags, each on its own line, and matched as whole lines
# (F29), as in test/apply.sh.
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
rline() { printf '%s\n' "$1" | grep -qxE -- "$2"; }
all() { a_text=$1; shift; for a_line in "$@"; do line "$a_text" "$a_line" || return 1; done; }
# tagval <text> <TAG>: what follows "TAG: " on its last line.
tagval() { printf '%s\n' "$1" | sed -n "s/^$2: //p" | tail -n1; }

mkdir -p "$ROOT/out/test"
img="$ROOT/out/test/rollback-disk.img"
passf="$ROOT/out/test/rollback.pass"
userpassf="$ROOT/out/test/rollback.userpass"
patterns="$ROOT/out/test/rollback.patterns"
cleanup() { rm -f "$img" "$passf" "$userpassf" "$patterns"; }
trap cleanup EXIT
cleanup

minor=${ALPINE_BRANCH#v3.}
case $minor in '' | *[!0-9]*) echo "rollback.sh: no branch before $ALPINE_BRANCH" >&2; exit 1 ;; esac
older_repo="$ALPINE_MIRROR/v3.$((minor - 1))/main"

# scan <captured output>: neither it nor the serial log may hold a secret.
scan() {
	[ -s "$patterns" ] || return 0
	if printf '%s\n' "$1" | grep -qF -f "$patterns" ||
		{ [ -f "$ROOT/out/test/serial.log" ] && grep -qaF -f "$patterns" "$ROOT/out/test/serial.log"; }; then
		echo "FAIL - generated secret detected, output withheld" >&2
		exit 1
	fi
}

# --- 1. the installed disk: room for two kernels, their packages and what is made of them. ---
set +e
build=$(DOAS=1 SIZE_MIB=3072 USERPASS_OUT="$userpassf" "$TESTDIR/mkinstalled.sh" "$img" "$passf" 2>&1)
build_rc=$?
set -e
if [ -s "$passf" ] && [ -s "$userpassf" ]; then
	(
		umask 077
		for f in "$passf" "$userpassf"; do cat "$f"; echo; base64 -w0 < "$f"; echo; done > "$patterns"
	)
fi
scan "$build"
printf '%s\n' "$build"
if [ "$build_rc" -eq 0 ] && line "$build" "mkinstalled: done" && [ -s "$patterns" ]; then
	ok "a disk is installed through the installer"
else
	bad "a disk is installed through the installer"
	echo "rollback.sh: no installed disk, nothing to test" >&2
	exit 1
fi

export PASSPHRASE_FILE=$passf LOGIN_USER=$DEFAULT_USER LOGIN_PASS_FILE=$userpassf
export CMD_TIMEOUT=${CMD_TIMEOUT:-420}

# boot <guest script>: boots the disk alone and runs it as the user; $out is what it printed.
# With NET=1 the machine has a network card.
boot() {
	# How far it came is read from its lines, not from its status.
	out=$(qemu_py "$img" diskboot "$(printf '%s' "$1" | sed "s/@ID@/$PRODUCT_ID/g; s|@OLDER@|$older_repo|g")") || true
	trap cleanup EXIT
	scan "$out"
	printf '%s\n' "$out"
}

# --- 2. boot 1. ---
script1=$(cat <<'GUEST'
i=0
until ip -4 addr show eth0 2>/dev/null | grep -q 'inet ' || [ "$i" -ge 30 ]; do i=$((i + 1)); sleep 1; done
echo "B1-NET: $(ip -4 addr show eth0 2>/dev/null | grep -c 'inet ')"
doas sh -s <<'ROOTSH'
cat > /root/lib.sh <<'LIB'
export HOME=/root GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null LC_ALL=C
E=/boot/efi/Alpine/linux-lts.efi
g() { /usr/bin/git -C /etc "$@"; }
head1() { g rev-parse --short HEAD; }
id_of() { cat "/root/gen.$1"; }
# files_of <commit>: the names the packages of its lock file have in the cache of apk, worked
# out here from the checksums: the first four bytes, in hexadecimal.
files_of() {
	g show "$1:apk/world.lock" | grep -v '^#' | while read -r pkg sum; do
		echo "${pkg%%=*}-${pkg#*=}.$(printf %s "${sum#Q?}" | base64 -d | od -An -tx1 -N4 | tr -d ' \n').apk"
	done | sort
}
# last_sets: the last three commits whose package sets differ from one another.
last_sets() {
	n=0; seen=
	for c in $(g log --format=%H -- apk/world.lock); do
		s=$(g show "$c:apk/world.lock" | grep -v '^#' | sha256sum | cut -c1-16)
		case " $seen " in *" $s "*) continue ;; esac
		seen="$seen $s"; echo "$c"; n=$((n + 1)); [ "$n" -lt 3 ] || break
	done
}
# cache <TAG>: the packages in the cache against those of the last three package sets.
cache() {
	for c in $(last_sets); do files_of "$c"; done | sort -u > /tmp/want
	ls /var/cache/apk | grep '\.apk$' | sort > /tmp/have
	echo "$1-CACHE: $(wc -l < /tmp/have) packages of $(last_sets | wc -l) sets, lacking [$(comm -23 /tmp/want /tmp/have | tr '\n' ' ')], beyond them [$(comm -13 /tmp/want /tmp/have | tr '\n' ' ')]"
	echo "INFO $1: the cache takes $(du -sm /var/cache/apk | cut -f1) MiB, / is $(df -P / | awk 'END { print $5 }') full"
}
# is <TAG> <commit>: the system against that generation, and against its own record.
is() {
	g show "$2:apk/world.lock" | sed -n 's/^\([^# ]*\)=\([^ ]*\) .*/\1-\2/p' | sort > /tmp/want
	apk info -v 2>/dev/null | sort > /tmp/have
	if cmp -s /tmp/want /tmp/have; then echo "$1-PACKAGES: those of the generation"; else echo "$1-PACKAGES: others"; fi
	if g show "$2:apk/world.lock" | cmp -s - /etc/apk/world.lock && g show "$2:apk/world" | cmp -s - /etc/apk/world; then echo "$1-LOCK: that of the generation"; else echo "$1-LOCK: another"; fi
	echo "$1-ETC: [$(g diff --name-only "$2" HEAD | tr '\n' ' ')]"
	rang diff > /tmp/diff 2>&1; echo "$1-DIFF-RC: $?"
	sed "s/^/$1-DIFF: /" /tmp/diff
}
# state: everything a refused rollback must leave as it was.
state() { g rev-parse HEAD; g status --porcelain; apk info -v 2>/dev/null | sort; cat /etc/apk/world /etc/apk/world.lock; stat -c '%n %a %U:%G %s %Y' /etc/shadow /etc/passwd /etc/group $E*; ls /var/lib/@ID@/rollback 2>&1; }
# same <TAG>: nothing of that changed since `state > /tmp/state`.
same() { state > /tmp/state.now; if cmp -s /tmp/state /tmp/state.now; then echo "$1-STATE: as it was"; else echo "$1-STATE: changed"; diff /tmp/state /tmp/state.now | head -5; fi; }
facts() {
	echo "$1-RUNNING: $(uname -r)"
	echo "$1-IMAGE: $(objcopy -O binary --only-section=.uname $E /tmp/section 2>/dev/null && tr -d '\000\n' < /tmp/section)"
	echo "$1-KERNEL: $(apk list -I linux-lts 2>/dev/null | cut -d' ' -f1)"
}
# The user's own files, and what is this machine's: a rollback touches none of it.
own() { sha256sum "$(cat /root/mine)" /etc/machine-id /etc/ssh/ssh_host_test_key 2>&1; grep "^$(cat /root/user):" /etc/shadow | sha256sum; }
# owned <TAG>: that, against what it was.
owned() { if own | cmp -s - /root/own; then echo "$1-OWN: as it was"; else echo "$1-OWN: changed"; fi; }
LIB
. /root/lib.sh
echo "B1-CACHE-LINK: $(readlink /etc/apk/cache)"
mkdir -p /etc/ssh && head -c 100 /dev/urandom > /etc/ssh/ssh_host_test_key && chmod 600 /etc/ssh/ssh_host_test_key
g add -A && g commit -q -m 'test: scaffolding'; echo "SCAFFOLD-RC: $?"
cache INSTALLED
ROOTSH
echo "a file of the user" > ~/mine
id -un > /tmp/me; echo ~/mine > /tmp/mine

ao --yes figlet >/tmp/ao.1 2>&1; echo "AO1-RC: $?"
ao --yes tree >/tmp/ao.2 2>&1; echo "AO2-RC: $?"
ao rm --yes figlet >/tmp/ao.3 2>&1; echo "AO3-RC: $?"
rang generations > /tmp/gens; echo "GENS-RC: $?"
sed 's/^/GENS: /' /tmp/gens
rang generations --json > /tmp/gens.json; echo "GENS-JSON-RC: $?"
echo "GENS-JSON: $(cut -c1-160 /tmp/gens.json)"

doas sh -s <<'ROOTSH'
. /root/lib.sh
cp /tmp/me /root/user; cp /tmp/mine /root/mine
for n in 0 1 2; do g rev-parse --short "HEAD~$n" > "/root/gen.$((3 - n))"; done
echo "GENS-IDS: $(id_of 3) $(id_of 2) $(id_of 1)"
cache THREE
# A generation made by hand: an account with a password, and a file only root may read.
adduser -D -s /bin/sh guest1 && echo "guest1:$(head -c 12 /dev/urandom | base64)" | chpasswd 2>/dev/null
echo "a setting" > /etc/test-private.conf; chmod 600 /etc/test-private.conf
g add -A && g commit -q -m 'test: an account and a file'; echo "HAND-RC: $?"; head1 > /root/gen.hand
own > /root/own
is B1 HEAD
sync
ROOTSH
echo "B1-END"
GUEST
)
export NET=1
boot "$script1"
one=$out
ids=$(tagval "$one" GENS-IDS)
# shellcheck disable=SC2086
set -- $ids
g3=${1:-none} g2=${2:-none} g1=${3:-none}
date='[0-9]{4}-[0-9]{2}-[0-9]{2} [0-9]{2}:[0-9]{2}'
check "boot 1: network, three ao changes" all "$one" "B1-NET: 1" "SCAFFOLD-RC: 0" "AO1-RC: 0" "AO2-RC: 0" "AO3-RC: 0" "HAND-RC: 0" "B1-END"
check "the installer leaves every package of the system in the cache, and the link that keeps it filled" \
	eval 'line "$one" "B1-CACHE-LINK: /var/cache/apk" && rline "$one" "INSTALLED-CACHE: [0-9]+ packages of 1 sets, lacking \[\], beyond them \[\]"'
check "Done-check: three ao changes give three generations in rang generations: commit, date, package delta" \
	eval 'line "$one" "GENS-RC: 0" && rline "$one" "GENS: \* $g3  $date  -figlet +  rm: figlet" && rline "$one" "GENS:   $g2  $date  \+tree +  add: tree" && rline "$one" "GENS:   $g1  $date  \+figlet +  add: figlet"'
check "rang generations --json" eval 'line "$one" "GENS-JSON-RC: 0" && rline "$one" "GENS-JSON: \{\"ok\":true,\"verb\":\"generations\",\"generations\":\[\{\"id\":\"$g3[0-9a-f]*\",\"date\":\"[^\"]*\",\"subject\":\"rm: figlet\".*"'
check "Done-check: the cache holds the packages of the last three generations, and no others" \
	rline "$one" "THREE-CACHE: [0-9]+ packages of 3 sets, lacking \[\], beyond them \[\]"
check "rang diff is clean with the cache in place" line "$one" "B1-DIFF-RC: 0"

# --- 3. boot 2, no network card. ---
script2=$(cat <<'GUEST'
echo "B2-CARDS: $(ls /sys/class/net | grep -vc '^lo$')"
doas sh -s <<'ROOTSH'
. /root/lib.sh
echo drift >> /etc/motd; state > /tmp/state
rang rollback "$(id_of 1)" > /tmp/log 2>&1; echo "DRIFT-RC: $?"
sed 's/^/DRIFT-LOG: /' /tmp/log
same DRIFT
g checkout -q -- motd
state > /tmp/state
rang rollback 0000000 > /tmp/log 2>&1; echo "NOSUCH-RC: $?"; sed 's/^/NOSUCH-LOG: /' /tmp/log
same NOSUCH
g rev-list HEAD > /root/history
cat /root/gen.1 > /tmp/gen.1; cat /root/gen.hand > /tmp/gen.hand; chmod 644 /tmp/gen.*
ROOTSH
g1=$(cat /tmp/gen.1); hand=$(cat /tmp/gen.hand)
rang rollback "$g1" > /tmp/log.user 2>&1; echo "BACK-RC: $?"
sed 's/^/BACK-LOG: /' /tmp/log.user
doas sh -s <<'ROOTSH'
. /root/lib.sh
is BACK "$(id_of 1)"
echo "BACK-SUBJECT: $(g log -1 --format=%s)"
if g rev-list HEAD | tail -n +2 | cmp -s - /root/history; then echo "BACK-HISTORY: one more"; else echo "BACK-HISTORY: changed"; fi
echo "BACK-ACCOUNT: passwd $(grep -c '^guest1:' /etc/passwd), shadow $(grep -c '^guest1:' /etc/shadow)"
echo "BACK-FILE: $(ls /etc/test-private.conf 2>/dev/null | wc -l)"
owned BACK
cache BACK
echo "BACK-WORK: $(ls /var/lib/@ID@/rollback 2>/dev/null | wc -l)"
g rev-parse HEAD > /root/head
ROOTSH
rang rollback --json "$g1" > /tmp/again 2>/tmp/err.user; echo "AGAIN-RC: $?"
echo "AGAIN-JSON: $(cat /tmp/again)"; sed 's/^/AGAIN-LOG: /' /tmp/err.user
doas sh -c '. /root/lib.sh; if g rev-parse HEAD | cmp -s - /root/head; then echo "AGAIN-HEAD: same"; else echo "AGAIN-HEAD: moved"; fi'

rang rollback --json "$hand" > /tmp/fwd 2>/tmp/err.user; echo "FORWARD-RC: $?"
echo "FORWARD-JSON: $(cat /tmp/fwd)"; sed 's/^/FORWARD-LOG: /' /tmp/err.user
doas sh -s <<'ROOTSH'
. /root/lib.sh
is FORWARD "$(id_of hand)"
echo "FORWARD-ACCOUNT: $(grep '^guest1:' /etc/shadow | cut -d: -f2)"
echo "FORWARD-FILE: $(stat -c '%a %U:%G' /etc/test-private.conf)"
owned FORWARD

# A rollback that is killed when apk has done its part: an apk that does it, and then takes
# the program that called it with it.
mkdir -p /root/kill
cat > /root/kill/apk <<'KILL'
#!/bin/sh
/sbin/apk "$@"; rc=$?
case " $* " in *" /dev/null "*" add "*) kill -9 $PPID ;; esac
exit $rc
KILL
chmod 755 /root/kill/apk
g rev-parse HEAD > /root/head
PATH=/root/kill:$PATH rang rollback "$(id_of 1)" > /tmp/log 2>&1; echo "KILLED-RC: $?"
echo "KILLED-FIGLET: $(apk info -e figlet)"
ao rm --yes figlet > /tmp/log 2>&1; echo "KILLED-AO-RC: $?"; sed 's/^/KILLED-AO: /' /tmp/log
rang apply > /tmp/log 2>&1; echo "KILLED-APPLY-RC: $?"
# The cache is emptied meanwhile, as the watcher of a full disk does: set aside here.
mkdir /root/aside && mv /var/cache/apk/*.apk /root/aside/
rang rollback "$(cut -c1-12 /root/head)" > /tmp/log 2>&1; echo "WAYBACK-RC: $?"; sed 's/^/WAYBACK-LOG: /' /tmp/log
if g rev-parse HEAD | cmp -s - /root/head; then echo "WAYBACK-HEAD: same"; else echo "WAYBACK-HEAD: moved"; fi
is WAYBACK HEAD
owned WAYBACK
rang generations > /tmp/log; echo "EMPTIED-NEED: $(grep -c 'needs the network' /tmp/log)"
state > /tmp/state
rang rollback "$(id_of 1)" > /tmp/log 2>&1; echo "EMPTIED-RC: $?"; sed 's/^/EMPTIED-LOG: /' /tmp/log
same EMPTIED
mv /root/aside/*.apk /var/cache/apk/

PATH=/root/kill:$PATH rang rollback "$(id_of 1)" > /tmp/log 2>&1; echo "KILLED2-RC: $?"
rang rollback "$(id_of 1)" > /tmp/log 2>&1; echo "GOON-RC: $?"; sed 's/^/GOON-LOG: /' /tmp/log
is GOON "$(id_of 1)"
owned GOON
cache GOON
sync
ROOTSH
echo "B2-END"
GUEST
)
unset NET
boot "$script2"
two=$out
was() { all "$two" "$1-PACKAGES: those of the generation" "$1-LOCK: that of the generation" "$1-ETC: []" "$1-DIFF-RC: 0"; }
check "boot 2: no network card" all "$two" "B2-CARDS: 0" "B2-END"
check "a system that is not what its record says: refused, exit 1, nothing changed" \
	eval 'all "$two" "DRIFT-RC: 1" "DRIFT-STATE: as it was" && rline "$two" "DRIFT-LOG: rang rollback: the system is not what its last commit says \(not committed: /etc/motd\).*; nothing was changed"'
check "a generation that does not exist: refused, exit 1, nothing changed" all "$two" "NOSUCH-RC: 1" "NOSUCH-STATE: as it was"
check "Done-check: rang rollback <first> with the NIC off restores the first package set exactly: apk info -v is that generation's lock" \
	eval 'line "$two" "BACK-RC: 0" && was BACK'
check "Done-check: it creates a new generation, and history is not rewritten" \
	all "$two" "BACK-SUBJECT: rollback: to $g1 (add: figlet)" "BACK-HISTORY: one more"
check "an account that generation does not have is gone, from shadow too; a file as well" all "$two" "BACK-ACCOUNT: passwd 0, shadow 0" "BACK-FILE: 0"
check "the user's file and password, the host key and the machine id are as they were" line "$two" "BACK-OWN: as it was"
check "the cache holds the last three package sets, and nothing is left of the rollback" \
	eval 'rline "$two" "BACK-CACHE: [0-9]+ packages of 3 sets, lacking \[\], beyond them \[\]" && line "$two" "BACK-WORK: 0"'
check "the same rollback again has nothing to do, and makes no commit" \
	eval 'all "$two" "AGAIN-RC: 0" "AGAIN-HEAD: same" && rline "$two" "AGAIN-JSON: \{\"ok\":true,\"verb\":\"rollback\",.*\"commit\":null,.*"'
check "forward again, without a network, to the generation made by hand" \
	eval 'line "$two" "FORWARD-RC: 0" && was FORWARD && rline "$two" "FORWARD-JSON: .*\"installed\":\[\"tree\"\],\"removed\":\[\"figlet\"\],.*"'
check "the account is back, locked, and that is said; the file is root's alone, and that is said" \
	eval 'all "$two" "FORWARD-ACCOUNT: !" "FORWARD-FILE: 600 root:root" "FORWARD-OWN: as it was" && rline "$two" "FORWARD-LOG: .*account guest1 is back without a password.*" && rline "$two" "FORWARD-LOG: .*readable for root only.*: test-private.conf .*"'
check "killed half-way: ao and rang apply refuse and name the two ways on" \
	eval 'all "$two" "KILLED-FIGLET: figlet" "KILLED-AO-RC: 1" "KILLED-APPLY-RC: 1" && ! line "$two" "KILLED-RC: 0" && rline "$two" "KILLED-AO: ao: a rollback to $g1 was not finished.*rang rollback $g1 goes on, rang rollback [0-9a-f]{7} goes back.*"'
check "killed half-way, and the cache emptied: the way back is there, and makes no commit" \
	eval 'all "$two" "WAYBACK-RC: 0" "WAYBACK-HEAD: same" "WAYBACK-OWN: as it was" && was WAYBACK'
check "an emptied cache and no network: refused, the package is named, nothing changed; rang generations says which need the network" \
	eval 'all "$two" "EMPTIED-RC: 1" "EMPTIED-STATE: as it was" && ! line "$two" "EMPTIED-NEED: 0" && rline "$two" "EMPTIED-LOG: rang rollback: $g1 .*\(figlet-[^ ]*\), and the repositories cannot be reached.*; nothing was changed"'
check "killed half-way: the same command goes on and ends it" \
	eval 'line "$two" "GOON-RC: 0" && ! line "$two" "KILLED2-RC: 0" && was GOON && line "$two" "GOON-OWN: as it was" && rline "$two" "GOON-CACHE: [0-9]+ packages of 3 sets, lacking \[\], beyond them \[\]"'

# --- 4. boot 3, with a network. ---
script3=$(cat <<'GUEST'
i=0
until ip -4 addr show eth0 2>/dev/null | grep -q 'inet ' || [ "$i" -ge 30 ]; do i=$((i + 1)); sleep 1; done
doas sh -s <<'ROOTSH'
. /root/lib.sh
# tree is not kept, and there is a network. There, and back again.
mv /var/cache/apk/tree-*.apk /root/aside/
rang rollback "$(id_of 3)" > /tmp/log 2>&1; echo "ONLINE-RC: $?"; sed 's/^/ONLINE-LOG: /' /tmp/log
is ONLINE "$(id_of 3)"
cache ONLINE
rang rollback "$(id_of 1)" > /tmp/log 2>&1; echo "ONLINE-BACK-RC: $?"
ROOTSH
ao --yes jq >/tmp/ao.4 2>&1; echo "AO4-RC: $?"
doas sh -s <<'ROOTSH'
. /root/lib.sh
head1 > /root/gen.4
cache FOURTH
facts FIRST
echo '@OLDER@' >> /etc/apk/repositories
apk update >/dev/null 2>&1
here=$(apk list -I linux-lts 2>/dev/null | cut -d' ' -f1)
other=$(apk list -a linux-lts 2>/dev/null | cut -d' ' -f1 | grep -vxF "$here" | head -n1)
other=${other#linux-lts-}
echo "OTHER: $other"
sed -i "s/^linux-lts\$/linux-lts=$other/" /etc/apk/world
g add -A && g commit -q -m 'test: the other kernel in the world file'; echo "KERNEL-COMMIT-RC: $?"
ROOTSH
rang apply >/tmp/log.user 2>&1; echo "APPLY-RC: $?"
tail -n 3 /tmp/log.user | sed 's/^/APPLY-LOG: /'
doas sh -s <<'ROOTSH'
. /root/lib.sh
facts APPLY
head1 > /root/gen.other
cache FIFTH
echo "FIFTH-TREE: $(ls /var/cache/apk | grep -c '^tree-')"
sync
ROOTSH
echo "B3-END"
GUEST
)
export NET=1
boot "$script3"
three=$out
v1=$(tagval "$three" FIRST-RUNNING)
k1=$(tagval "$three" FIRST-KERNEL)
other=$(tagval "$three" OTHER)
v2="${other%-r*}-${other##*-r}-lts"
check "a package that is not kept is downloaded when there is a network, and is kept then" \
	eval 'all "$three" "ONLINE-RC: 0" "ONLINE-PACKAGES: those of the generation" "ONLINE-LOCK: that of the generation" "ONLINE-DIFF-RC: 0" "ONLINE-BACK-RC: 0" && rline "$three" "ONLINE-CACHE: [0-9]+ packages of 3 sets, lacking \[\], beyond them \[\]"'
check "Done-check: after a fourth ao change the cache stays within the last three generations" \
	eval 'line "$three" "AO4-RC: 0" && rline "$three" "FOURTH-CACHE: [0-9]+ packages of 3 sets, lacking \[\], beyond them \[\]"'
check "there is another real version of linux-lts ($older_repo): $other" [ -n "$other" ]
check "another kernel through rang apply: $v1 -> $v2" all "$three" "KERNEL-COMMIT-RC: 0" "APPLY-RC: 0" "APPLY-IMAGE: $v2" "APPLY-KERNEL: linux-lts-$other" "B3-END"
check "after it the cache is still within three generations, and tree, of none of them, is gone" \
	eval 'rline "$three" "FIFTH-CACHE: [0-9]+ packages of 3 sets, lacking \[\], beyond them \[\]" && line "$three" "FIFTH-TREE: 0"'

# --- 5. boot 4, no network card, on the other kernel. ---
script4=$(cat <<'GUEST'
doas sh -s <<'ROOTSH'
. /root/lib.sh
facts OTHER
echo "B4-CARDS: $(ls /sys/class/net | grep -vc '^lo$')"
state > /tmp/state
rang rollback "$(id_of 3)" > /tmp/log 2>&1; echo "OLD-RC: $?"; sed 's/^/OLD-LOG: /' /tmp/log
same OLD
# No room on the ESP for the new image.
free=$(df -k /boot/efi | awk 'END { print int($(NF - 2) / 1024) }')
dd if=/dev/zero of=/boot/efi/filler bs=1M count=$((free - 20)) 2>/dev/null; sync
rang rollback --json "$(id_of 4)" > /tmp/out 2> /tmp/log; echo "FULL-RC: $?"
echo "FULL-JSON: $(cat /tmp/out)"; sed 's/^/FULL-LOG: /' /tmp/log
facts FULL
is FULL "$(id_of 4)"
rang apply > /tmp/log 2>&1; echo "FULL-APPLY-RC: $?"
rm /boot/efi/filler; sync
rang apply > /tmp/log 2>&1; echo "RETRY-RC: $?"; sed 's/^/RETRY-LOG: /' /tmp/log
facts RETRY
owned RETRY
sync
ROOTSH
echo "B4-END"
GUEST
)
unset NET
boot "$script4"
four=$out
check "boot 4: the other kernel runs, no network card" all "$four" "OTHER-RUNNING: $v2" "B4-CARDS: 0" "B4-END"
check "Done-check: a generation older than the last three, without a network: refused, and the missing packages are named; nothing changed" \
	eval 'all "$four" "OLD-RC: 1" "OLD-STATE: as it was" && rline "$four" "OLD-LOG: rang rollback: $g3 \(rm: figlet\) needs packages that are not kept on this disk any more \((.* )?tree-[^ ]*( .*)?\), and the repositories cannot be reached.*; nothing was changed"'
check "F90: a rollback over a change of kernel, no room for the boot image: done and recorded, exit 5, and it is said" \
	eval 'all "$four" "FULL-RC: 5" "FULL-IMAGE: $v2" "FULL-KERNEL: $k1" "FULL-PACKAGES: those of the generation" "FULL-DIFF-RC: 0" && rline "$four" "FULL-JSON: .*\"boot_image_failed\":true\}" && rline "$four" "FULL-LOG: rang rollback: the boot image is not the one of the installed kernel, $v1: .*rang apply makes the image again"'
check "F90: rang apply tries again, and says with the same status that it failed" line "$four" "FULL-APPLY-RC: 5"
check "F90: with room again, rang apply makes the image" all "$four" "RETRY-RC: 0" "RETRY-IMAGE: $v1" "RETRY-OWN: as it was"

# --- 6. boot 5. ---
script5=$(cat <<'GUEST'
doas sh -s <<'ROOTSH'
. /root/lib.sh
facts LAST
is LAST "$(id_of 4)"
modprobe dummy; echo "LAST-MODULE: $(grep -c '^dummy ' /proc/modules)"
# An older generation that holds a password file, as an older installer made them.
g add -f shadow && g commit -q -m 'test: a password file'; head1 > /root/gen.secret
g rm -q --cached shadow; g commit -q -m 'test: taken out again'
echo "a word" >> /etc/motd; g commit -q -a -m 'test: motd'
sha256sum /etc/shadow > /tmp/shadow.sum
rang rollback --json "$(id_of secret)" > /tmp/out 2> /tmp/log; echo "SECRET-RC: $?"
echo "SECRET-JSON: $(cat /tmp/out)"; sed 's/^/SECRET-LOG: /' /tmp/log
echo "SECRET-SHADOW: $(sha256sum -c /tmp/shadow.sum 2>&1)"
echo "SECRET-COMMITTED: [$(g ls-tree -r --name-only HEAD | grep -E '^g?shadow' | tr '\n' ' ')]"
echo "SECRET-MOTD: $(grep -c 'a word' /etc/motd)"
echo "SECRET-ETC: [$(g status --porcelain | tr '\n' ' ')]"

# The same kernel, two command lines.
cat >> /root/lib.sh <<'LIB'
# imageline <TAG>: the command line in the image, against /etc/kernel/cmdline and the word
# that boot-image adds to it (os.unlock=ask, D08.1).
imageline() {
	has=$(objcopy -O binary --only-section=.cmdline $E /tmp/section 2>/dev/null; tr -d '\000\n' < /tmp/section | sed 's/ *$//')
	want=$(grep '^[^#]' /etc/kernel/cmdline | tr '\n' ' ' | sed 's/ *$//')
	if [ "$has" = "$want os.unlock=ask" ]; then echo "$1-LINE: that of /etc/kernel/cmdline"; else echo "$1-LINE: another one"; fi
	echo "$1-LINE-NEW: image $(echo "$has" | grep -c 'rollback[.]test=1'), file $(echo "$want" | grep -c 'rollback[.]test=1')"
}
LIB
. /root/lib.sh
echo "rollback.test=1" >> /etc/kernel/cmdline
/usr/libexec/os/boot-image > /tmp/log 2>&1; echo "LINE-IMAGE-RC: $?"
g commit -q -a -m 'test: another command line'; head1 > /root/gen.line
imageline LINE-FIRST
# git first stores what the commit will hold: by then the image is made.
cat > /usr/sbin/git <<'WRAP'
#!/bin/sh
case " $* " in *" hash-object "*) kill -9 $PPID; exit 1 ;; esac
exec /usr/bin/git "$@"
WRAP
chmod 755 /usr/sbin/git
rang rollback "$(g rev-parse --short HEAD~1)" > /tmp/log 2>&1; echo "LINE-KILLED-RC: $?"
rm /usr/sbin/git
imageline LINE-KILLED
echo "a word" >> /etc/motd; g commit -q -m 'test: a commit in between' motd; echo "LINE-COMMIT-RC: $?"
ao rm --yes figlet > /tmp/log 2>&1; echo "LINE-AO-RC: $?"; sed 's/^/LINE-AO: /' /tmp/log
rang rollback "$(id_of line)" > /tmp/log 2>&1; echo "LINE-BACK-RC: $?"; sed 's/^/LINE-LOG: /' /tmp/log
imageline LINE-BACK
is LINE "$(id_of line)"

# The power cut, on the way to the other kernel. One file is synced, and the journal of the
# file system with it: it then knows of the files of apk, but not yet what is in them.
apk audit --system | sort > /root/audit
cat > /root/kill/apk <<'KILL'
#!/bin/sh
/sbin/apk "$@"; rc=$?
case " $* " in *" /dev/null "*" add "*) echo "apk ended with $rc" > /root/cut; sync /root/cut; kill -9 $PPID ;; esac
exit $rc
KILL
g rev-parse HEAD > /root/head; sync
PATH=/root/kill:$PATH rang rollback "$(id_of other)" > /tmp/log 2>&1; echo "CUT-RC: $?"
ROOTSH
echo "B5-END"
GUEST
)
boot "$script5"
five=$out
check "the machine boots with the kernel of the generation it went back to: $v1" \
	all "$five" "LAST-RUNNING: $v1" "LAST-IMAGE: $v1" "LAST-PACKAGES: those of the generation" "LAST-DIFF-RC: 0" "LAST-MODULE: 1" "B5-END"
check "a generation that holds a password file: said, not taken, and the file on the disk stays" \
	eval 'all "$five" "SECRET-RC: 0" "SECRET-SHADOW: /etc/shadow: OK" "SECRET-COMMITTED: []" "SECRET-MOTD: 0" "SECRET-ETC: []" && rline "$five" "SECRET-LOG: .*holds what no commit may hold \(shadow\).*" && rline "$five" "SECRET-JSON: .*\"not_taken\":\[\"shadow\"\].*"'

check "one kernel, two command lines, killed when the image is made, and a commit in between: ao refuses, and says what was found and the two ways" \
	eval 'all "$five" "LINE-IMAGE-RC: 0" "LINE-FIRST-LINE-NEW: image 1, file 1" "LINE-KILLED-LINE-NEW: image 0, file 0" "LINE-COMMIT-RC: 0" "LINE-AO-RC: 1" && ! line "$five" "LINE-KILLED-RC: 0" && rline "$five" "LINE-AO: ao: a rollback to [0-9a-f]{7} was not finished.*\(test: a commit in between\), which is not of that rollback: rang rollback [0-9a-f]{7} goes on, rang rollback [0-9a-f]{7} goes back; .*"'
check "back from there: the boot image has the command line of /etc/kernel/cmdline again, and the system is all of that generation" \
	all "$five" "LINE-BACK-RC: 0" "LINE-BACK-LINE: that of /etc/kernel/cmdline" "LINE-BACK-LINE-NEW: image 1, file 1" "LINE-PACKAGES: those of the generation" "LINE-LOCK: that of the generation" "LINE-ETC: []"

# --- 7. boot 6, after the power cut. ---
script6=$(cat <<'GUEST'
doas sh -s <<'ROOTSH'
. /root/lib.sh
echo "POWER-CUT: $(cat /root/cut)"
facts POWER
echo "POWER-ESP: $(mountpoint -q /boot/efi && echo mounted)"
echo "INFO POWER: $(apk audit --system | sort | diff - /root/audit | grep -c '^[<>]') files are not what apk's database says"
ao rm --yes figlet > /tmp/log 2>&1; echo "POWER-AO-RC: $?"; sed 's/^/POWER-AO: /' /tmp/log
rang rollback "$(cut -c1-12 /root/head)" > /tmp/log 2>&1; echo "POWER-BACK-RC: $?"; sed 's/^/POWER-LOG: /' /tmp/log
if g rev-parse HEAD | cmp -s - /root/head; then echo "POWER-HEAD: same"; else echo "POWER-HEAD: moved"; fi
is POWER HEAD
facts BACK
imageline POWER
apk audit --system | sort > /tmp/audit
if cmp -s /tmp/audit /root/audit; then echo "POWER-FILES: whole"; else echo "POWER-FILES: others"; diff /tmp/audit /root/audit | head -n 5; fi
g fsck --strict > /dev/null 2>&1; echo "POWER-FSCK-RC: $?"
owned POWER
sync
ROOTSH
echo "B6-END"
GUEST
)
boot "$script6"
six=$out
check "the power goes when apk has changed the kernel: the machine starts, and ao refuses" \
	eval 'all "$six" "POWER-CUT: apk ended with 0" "POWER-RUNNING: $v2" "POWER-ESP: mounted" "POWER-AO-RC: 1" "B6-END" && rline "$six" "POWER-AO: ao: a rollback to [0-9a-f]{7} was not finished.*"'
check "back from there, without a network: the packages, every file of theirs, /etc, the boot image and the history are those of before" \
	all "$six" "POWER-BACK-RC: 0" "POWER-HEAD: same" "POWER-PACKAGES: those of the generation" "POWER-LOCK: that of the generation" "POWER-ETC: []" "BACK-IMAGE: $v1" "BACK-KERNEL: $k1" "POWER-LINE: that of /etc/kernel/cmdline" "POWER-FILES: whole" "POWER-FSCK-RC: 0" "POWER-OWN: as it was"

if [ "$fail" -eq 0 ]; then echo "rollback.sh: all checks passed"; else echo "rollback.sh: FAILURES above" >&2; fi
exit "$fail"
