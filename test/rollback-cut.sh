#!/bin/sh
# T05.12: a rollback that is cut off, by a kill and by a loss of power, and what is made of
# it afterwards. No VM: a system of its own stands on an ext4 in a file, in a container.
#
# The loss of power is the one ext4 has for its own tests (the ioctl "shutdown", by xfs_io,
# without a flush of its journal): from that moment nothing reaches the disk, and what was
# written and not synced is lost, a file apk wrote and renamed included. The file system is
# then unmounted, mounted again (its journal is replayed), and the next command runs. What
# this does not show: a disk that loses what it said it had written, and a machine that
# starts again (test/rollback.sh cuts one off).
#
# The two generations between which it goes differ in packages (one with an account of its
# own), in a file of /etc and in the kernel command line. The boot image is a stand-in: an
# EFI file with the version of a kernel, and the command line as it was when it was made.
#
#   1. cut at a chosen point, SIGKILL or power, and then on, or back, with and without a
#      commit somebody made in between;
#   2. power cuts at CUTS points spread over a whole rollback, on or back in turn.
# shellcheck disable=SC2034  # some variables are read by eval in check
set -eu
if [ -z "${ROLLBACK_CUT_FIXTURE:-}" ]; then
	TESTDIR=$(cd "$(dirname "$0")" && pwd)
	ROOT=$(dirname "$TESTDIR")
	. "$ROOT/recipe.conf"
	bin=${BIN:-$ROOT/out/bin}
	[ -x "$bin/rang" ] && [ -x "$bin/ao" ] || { echo "rollback-cut.sh: no $bin/rang and ao: ./build.sh all" >&2; exit 2; }
	# Privileged: it mounts a file system. DOCKER_ARGS: more words for docker, by hand.
	# shellcheck disable=SC2086
	exec docker run --rm --privileged -v /dev:/dev -e ROLLBACK_CUT_FIXTURE=1 -e PRODUCT_ID="$PRODUCT_ID" -e CUTS="${CUTS:-40}" \
		-e REPOS="$ALPINE_MIRROR/$ALPINE_BRANCH" ${DOCKER_ARGS:-} \
		-v "$bin":/bins:ro -v "$TESTDIR/rollback-cut.sh":/rollback-cut.sh:ro \
		"alpine:${ALPINE_BRANCH#v}" sh /rollback-cut.sh
fi

# ---- in the container ----
[ -e /.dockerenv ] || { echo "this part runs only in its container" >&2; exit 2; }
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
check() { desc=$1; shift; if "$@"; then ok "$desc"; else bad "$desc"; sed 's/^/     | /' /tmp/log; fi; }
says() { grep -qE -- "$1" /tmp/log; }
M=/mnt/system
WORK=$M/var/lib/$PRODUCT_ID/rollback
# Every mount is another start of the machine, for the programs in it.
mounted() { mount -o loop,noatime /disk.img $M && mount -t proc proc $M/proc && cat /proc/sys/kernel/random/uuid > /boot_id && mount --bind /boot_id $M/proc/sys/kernel/random/boot_id && mount --bind /dev $M/dev && mount -t tmpfs tmpfs $M/run && mount -t tmpfs tmpfs $M/tmp && : > $M/run/esp.checked; }
# esp_damaged: as a start of the machine at which the check of the ESP found damage (F93).
esp_damaged() { rm $M/run/esp.checked; mkdir -p $M/run/os; printf '%s\n' "The partition this machine starts from (/boot/efi) is damaged." "More of it." > $M/run/os/esp.notice; }
unmounted() {
	# What still runs in there works on a disk that is gone.
	for p in /proc/[0-9]*; do if [ "$(readlink "$p/root" 2>/dev/null)" = $M ]; then kill -9 "${p#/proc/}" 2>/dev/null || true; fi; done
	for d in tmp run dev proc/sys/kernel/random/boot_id proc .; do
		tries=0; until umount "$M/$d" 2>/dev/null; do tries=$((tries + 1)); [ $tries -lt 50 ] || { echo "FAIL - $M/$d stays busy"; exit 1; }; sleep 0.1; done
	done
}
trap 'set +e; [ -d $M/proc/1 ] && unmounted' EXIT
# The new system's own programs, without a network but for `online`.
online() { chroot $M /usr/bin/env -i HOME=/root PATH="${P:-}/usr/sbin:/usr/bin:/sbin:/bin" LC_ALL=C ${HTTPS_PROXY:+HTTPS_PROXY="$HTTPS_PROXY" https_proxy="$HTTPS_PROXY"} "$@"; }
in_it() { unshare -n chroot $M /usr/bin/env -i HOME=/root PATH="${P:-}/usr/sbin:/usr/bin:/sbin:/bin" LC_ALL=C "$@"; }
g() { in_it git -C /etc --no-optional-locks "$@"; }
run() { rc=0; in_it "$@" >/tmp/log 2>&1 || rc=$?; }

apk add -q coreutils e2fsprogs xfsprogs-extra >/tmp/log 2>&1 || { cat /tmp/log; echo "FAIL - the tools could not be installed"; exit 1; }
truncate -s 1500M /disk.img && mkfs.ext4 -q /disk.img && mkdir -p $M && mount -o loop,noatime /disk.img $M
mkdir -p $M/var/cache/apk $M/proc $M/dev $M/run $M/tmp $M/etc/apk
cp /etc/ssl/certs/ca-certificates.crt /ca-here.crt
apk --root $M --initdb --keys-dir /etc/apk/keys --cache-packages --cache-dir $M/var/cache/apk -X "$REPOS/main" -X "$REPOS/community" \
	add alpine-base git xfsprogs-extra ca-certificates-bundle >/tmp/log 2>&1 || { tail -n 5 /tmp/log; echo "FAIL - no system to test with"; exit 1; }
umount $M; mounted
cp /ca-here.crt $M/etc/ssl/certs/ca-certificates.crt; cp /etc/resolv.conf $M/etc/resolv.conf
printf '%s\n' "$REPOS/main" "$REPOS/community" > $M/etc/apk/repositories
ln -s /var/cache/apk $M/etc/apk/cache
install -m 755 /bins/rang /bins/ao $M/usr/bin/
mkdir -p $M/usr/libexec/os $M/usr/share/kernel/lts $M/boot/efi/Alpine $M/etc/kernel $M/root/at && ln -s /usr/bin/ao $M/usr/libexec/os/ao-priv

# The stand-in for the boot image and what makes it: the header of an EFI file with one
# section, .uname, which is all that is read of it.
KERNEL=1.2.3-0-lts
echo $KERNEL > $M/usr/share/kernel/lts/kernel.release
{
	printf 'MZ'; head -c 58 /dev/zero; printf '\200\0\0\0'; head -c 64 /dev/zero
	printf 'PE\0\0\144\206\1\0'; head -c 12 /dev/zero; printf '\0\0\0\0'
	printf '.uname\0\0\14\0\0\0\0\0\0\0\14\0\0\0\0\2\0\0'; head -c 16 /dev/zero
	head -c 320 /dev/zero; printf '%s\n' $KERNEL
} > $M/root/image.head
cat > $M/usr/libexec/os/boot-image <<'IMAGE'
#!/bin/sh
# What it does without the word that the ESP is in order is test/boot-image.sh's.
i=/boot/efi/Alpine/linux-lts.efi owed=/var/lib/boot-image/owed
if [ ! -e /run/esp.checked ] || [ -e /run/os/esp.notice ]; then mkdir -p ${owed%/*}; : > $owed; exit 3; fi
{ head -c 512 /root/image.head; cat /usr/share/kernel/lts/kernel.release /etc/kernel/cmdline; } > $i.new && sync $i.new && mv $i.new $i && sync -f /boot/efi && rm -f $owed
IMAGE
chmod 755 $M/usr/libexec/os/boot-image

# The stand-ins that cut: /root/at/apk and /root/at/git, on the path before the real ones
# (git: in /usr/sbin, which is where the program looks). /root/at/cut says how and when.
cat > $M/root/at/cut-now <<'CUT'
#!/bin/sh
# cut-now <pid of the program>. The one fsync lets the journal have what apk did last, but
# not the content of the files: the worst case of a loss of power there.
how=$(cat /root/at/how); rm -f /root/at/cut /root/at/how
case $how in
kill) kill -9 "$1" ;;
power) echo x > /root/at/x; /bin/sync /root/at/x; xfs_io -x -c shutdown /; kill -9 "$1" ;;
esac
CUT
cat > $M/root/at/apk <<'APK'
#!/bin/sh
/sbin/apk "$@"; rc=$?
# An upgrade of the kernel: its hook makes the image, and what comes of that changes nothing for apk.
if [ -e /root/at/kernel ]; then case " $* " in *" --simulate "*) ;; *" del "*mksh*) mv /root/at/kernel /usr/share/kernel/lts/kernel.release; /usr/libexec/os/boot-image ;; esac; fi
case " $* " in *" /dev/null "*" add "*) [ "$(cat /root/at/cut 2>/dev/null)" != packages ] || /root/at/cut-now $PPID ;; esac
exit $rc
APK
cat > $M/root/at/sync <<'SYNC'
#!/bin/sh
# The last one: the commit is made, git's index has followed, and the note is there still.
if [ "$(cat /root/at/cut 2>/dev/null)" = end ] && grep -q "^commit $(/usr/bin/git -C /etc rev-parse HEAD)" /var/lib/*/rollback/note; then
	/root/at/cut-now $PPID; exit 1
fi
exec /bin/sync "$@"
SYNC
cat > $M/usr/sbin/git <<'GIT'
#!/bin/sh
at=$(cat /root/at/cut 2>/dev/null)
# Between the two halves of a move of the branch: git has both its locks, and is told to go on.
case "$at $* " in "locked "*" update-ref "*)
	rm -f /tmp/words; mkfifo /tmp/words; how=$(cat /root/at/how)
	/usr/bin/git "$@" < /tmp/words & git=$!
	exec 3> /tmp/words
	while read -r word; do
		if [ "$word" = commit ]; then
			[ "$how" != kill ] || kill -9 $git
			/root/at/cut-now $PPID; kill -9 $git; exit 1
		fi
		echo "$word" >&3
	done
	exec 3>&-; wait $git; exit ;;
esac
case "$at $* " in "image "*" hash-object "* | "ready "*" update-ref "*) /root/at/cut-now $PPID; exit 1 ;; esac
/usr/bin/git "$@"; rc=$?
case "$at $* " in "recorded "*" update-ref "*) /root/at/cut-now $PPID ;; esac
exit $rc
GIT
chmod 755 $M/root/at/* $M/usr/sbin/git

# The two generations: A and B.
echo "root=/dev/a quiet" > $M/etc/kernel/cmdline; echo "of A" > $M/etc/test.conf
printf '%s\n' /shadow /shadow- /machine-id /mtab /resolv.conf /hosts /hostname /ssl/certs/ca-certificates.crt > $M/etc/.gitignore
in_it sh -c 'rm -f /etc/shadow-; /usr/libexec/os/ao-priv world-lock > /etc/apk/world.lock; cd /etc; git init -q -b main && git config user.name test && git config user.email test.invalid && git add -A && git commit -q -m install' > /tmp/log 2>&1 || { cat /tmp/log; echo "FAIL - no repository"; exit 1; }
{ online ao --yes figlet && online ao --yes mksh; } >/tmp/log 2>&1 || { cat /tmp/log; echo "FAIL - ao"; exit 1; }
A=$(g rev-parse --short HEAD)
# (One change of the packages: the cache keeps those of three.)
sed -i 's/^figlet$/dnsmasq/' $M/etc/apk/world; echo tree >> $M/etc/apk/world
online rang apply --commit >/tmp/log 2>&1 || { cat /tmp/log; echo "FAIL - rang apply"; exit 1; }
echo "root=/dev/b" > $M/etc/kernel/cmdline; echo "of B" > $M/etc/test.conf; echo "only B" > $M/etc/test.b
g add -A; g commit -q -m "by hand"
B=$(g rev-parse --short HEAD)
in_it /usr/libexec/os/boot-image
in_it apk audit --system > /tmp/audit || true
echo "INFO two generations, A $A and B $B: $(g diff --stat "$A" "$B" | tail -n1); apk audit --system says $(wc -l < /tmp/audit) lines of such a system"

# is <generation>: the system is all of it, and nothing is left behind. What is not: /tmp/not.
is() {
	: > /tmp/not
	not() { echo "$*" >> /tmp/not; }
	g show "$1:apk/world.lock" | sed -n 's/^\([^# ]*\)=\([^ ]*\) .*/\1-\2/p' | sort > /tmp/want
	in_it apk info -v 2>/dev/null | sort | cmp -s - /tmp/want || not "other packages"
	in_it apk audit --system 2>/dev/null | cmp -s - /tmp/audit || not "damaged files: $(in_it apk audit --system | head -n 3 | tr '\n' ' ')"
	in_it apk --no-network add >/tmp/apk 2>&1 || not "apk: $(tail -n1 /tmp/apk)"
	[ -z "$(g diff --name-only "$1" HEAD)" ] || not "the record differs in $(g diff --name-only "$1" HEAD | tr '\n' ' ')"
	[ -z "$(g status --porcelain)" ] || not "not committed: $(g status --porcelain | tr '\n' ' ')"
	in_it rang diff >/tmp/apk 2>&1 || not "rang diff: $(head -n 3 /tmp/apk)"
	tail -c +513 $M/boot/efi/Alpine/linux-lts.efi | tail -n +2 | cmp -s - $M/etc/kernel/cmdline || not "the boot image has the command line [$(tail -c +513 $M/boot/efi/Alpine/linux-lts.efi | tail -n +2)]"
	[ "$(cut -d: -f1 $M/etc/passwd | sort)" = "$(cut -d: -f1 $M/etc/shadow | sort)" ] || not "accounts in shadow"
	left_in_etc=$(find $M/etc -name '*.ao-tmp' -o -name '*+' -o -name '.apk.*' -o -name '*.lock' -path '*/.git/*' -o -name '*.ao' -o -name '*.new')
	[ -z "$left_in_etc" ] || not "files left in /etc: $(echo "$left_in_etc" | tr '\n' ' ')"
	[ ! -e "$WORK" ] || not "$WORK is left"
	g fsck --strict >/tmp/apk 2>&1 || not "git fsck: $(head -n 3 /tmp/apk)"
	[ ! -s /tmp/not ] || { sed 's/^/     ! /' /tmp/not; return 1; }
}
# told <words>: runs that; when it refuses for a lock of git's, that is removed as it says
# a person has to, and it runs again. by_hand: those locks.
told() {
	run "$@"
	while [ $rc = 1 ] && l=$(sed -n 's/.*as root: rm \(\/etc\/\.git\/[^)]*\.lock\)).*/\1/p' /tmp/log) && [ -n "$l" ] && [ -e "$M$l" ]; do
		by_hand="$by_hand ${l#/etc/.git/}"; rm "$M$l"; run "$@"
	done
}
# at <point> <kill|power> <generation>: a rollback to it that is cut there.
at() {
	echo "$1" > $M/root/at/cut; echo "$2" > $M/root/at/how; sync -f $M
	P=/root/at: run rang rollback "$3"
	if [ "$2" = power ]; then unmounted; mounted; else reaped; fi
	rm -f $M/root/at/cut $M/root/at/how
	damaged=$(in_it apk audit --system | wc -l)
}
# What the killed one had started ends.
reaped() { tries=0; while [ $tries -lt 50 ] && ps -o comm,args | grep -q '^git .*update-ref'; do tries=$((tries + 1)); sleep 0.1; done; }
halted() { [ -e "$WORK/note" ]; }
is "$B" && ok "the system to begin with is B" || bad "the system to begin with is B"
unmounted; cp --sparse=always /disk.img /disk.b; mounted
# fresh: that system again, whatever became of it.
fresh() { unmounted; cp --sparse=always /disk.b /disk.img; mounted; }

# --- 1. at a chosen point. ---
# Always from B to A; on is A, back is B.
for how in kill power; do
	for way in on back; do
		for commit in "" "a commit"; do
			for point in packages image; do
				fresh
				from=$B; [ "$way" = on ] && to=$A || to=$from
				at $point $how "$A"
				[ $point != packages ] || [ $how != power ] || lost=$damaged
				name="$how at the $point${commit:+, then a commit by hand}, then $way"
				if [ -n "$commit" ]; then
					echo "by hand, $name" > $M/etc/motd; g commit -q -m "a motd" motd >/tmp/log 2>&1 || true; u=$(g rev-parse --short HEAD)
					found="The last commit of /etc is $u \(a motd\), which is not of that rollback: rang rollback $A goes on, rang rollback $from goes back; either way what that commit changed is undone too"
				else
					found="between two generations: rang rollback $A goes on, rang rollback $from goes back"
				fi
				run ao rm --yes mksh; r1=$rc; says "$found" && s1=1 || s1=0
				run rang apply; r2=$rc; says "$found" && s2=1 || s2=0
				check "$name: ao and rang apply refuse, and say what was found and the two ways" eval '[ $r1$r2$s1$s2 = 1111 ] && halted'
				run rang rollback "$to"
				check "$name: it ends, and the system is all of that generation, the boot image too" eval '[ $rc = 0 ] && is "$to"'
				[ -z "$commit" ] || check "$name: the commit is in the history" eval 'g merge-base --is-ancestor "$u" HEAD && [ "$(g show "$u:motd")" = "by hand, $name" ]'
			done
		done
	done
	[ $how != power ] || check "the power cut at the packages does lose files that apk's database says are there ($lost)" [ "$lost" -gt 0 ]
	# Right after its own commit: it is done, whoever committed on top.
	fresh
	at recorded $how "$A"
	halted && left=1 || left=0
	run rang generations; r=$rc
	check "$how right after the commit: the next command finds it done, and ends it" eval '[ $left$r = 10 ] && is "$A"'
	fresh
	at end $how "$A"
	halted && left=1 || left=0
	echo "by hand, $how" > $M/etc/motd; g commit -q -m "a motd" motd >/tmp/log 2>&1 || true
	run ao rm --yes mksh
	check "$how right after the commit, and one of somebody on top of it: done all the same, and ao goes on" \
		eval '[ $left$rc = 10 ] && ! halted && [ "$(g log -3 --format=%s | cut -c1-12 | tr "\n" ,)" = "rm: mksh,a motd,rollback: to," ]'
done
# All was ready for git to move the branch.
for how in kill power; do
	fresh
	at ready $how "$A"
	halted && [ "$(g rev-parse --short HEAD)" = "$B" ] && left=1 || left=0
	by_hand=""; told rang rollback "$A"
	check "$how before git moves the branch: nothing has to be removed by hand, and it ends" \
		eval '[ $left$rc = 10 ] && [ -z "$by_hand" ] && is "$A"'
done
# While git moves the branch: its locks are there, and were given a name of ours.
for how in kill power; do
	fresh
	at locked $how "$A"
	halted && [ -e $M/etc/.git/HEAD.lock ] && [ -s $M/etc/.git/refs/heads/main.lock ] && left=1 || left=0
	by_hand=""; told rang rollback "$A"
	check "$how while git moves the branch: the locks it leaves are taken away, none by hand, and it ends" \
		eval '[ $left$rc = 10 ] && [ -z "$by_hand" ] && is "$A"'
done
# The locks of somebody else, who lives, whatever is in them and whatever its name is.
for theirs in "HEAD.lock refs/heads/main.lock" HEAD.lock refs/heads/main.lock; do
	for how in kill power; do
		fresh
		at image $how "$A"
		: > /tmp/end
		( cd $M/etc/.git && for l in $theirs; do : > $l; done; while [ -e /tmp/end ]; do sleep 0.1; done; for l in $theirs; do mv $l /tmp/theirs || touch /tmp/lost; done ) & owner=$!
		sleep 0.3; rm -f /tmp/lost
		run rang rollback "$A"; r1=$rc; says "^rang rollback: /etc/.git/${theirs%% *} exists: .*nothing was changed" && s1=1 || s1=0
		run ao rm --yes mksh; r2=$rc
		for l in $theirs; do [ -e "$M/etc/.git/$l" ] || touch /tmp/lost; done
		rm /tmp/end; wait $owner
		run rang rollback "$A"
		check "$how, then somebody else holds $theirs, empty: named and left alone, and when they are done it goes on" \
			eval '[ $r1$r2$s1$rc = 1110 ] && [ ! -e /tmp/lost ] && is "$A"'
	done
done
# The run that goes on after a power cut is stopped too, before it has put the packages
# right: the next one has to know still that they are not to be believed.
fresh
at packages power "$A"
at packages kill "$A"
run rang rollback "$A"
check "power at the packages, the run that goes on killed there, then on: every file of the packages is whole" eval '[ $rc = 0 ] && is "$A"'

# --- the ESP was not found in order at this start of the machine (F93): no image is written. ---
image() { sha256sum < $M/boot/efi/Alpine/linux-lts.efi; }
reason="Nothing is written to /boot/efi now: The partition this machine starts from \(/boot/efi\) is damaged\. What to do is in /run/os/esp\.notice\. When the partition is in order again, rang apply makes the image$"
# all_but_the_image <generation>: that is all that is missing.
all_but_the_image() { ! is "$1" && [ "$(wc -l < /tmp/not)" = 1 ] && grep -q '^the boot image has the command line' /tmp/not; }
next_start() { sync -f $M; unmounted; mounted; }
for point in "" packages image; do
	fresh
	name="the ESP is damaged${point:+, found after a power cut at the $point}"
	if [ -n "$point" ]; then at $point power "$A"; fi
	esp_damaged; old=$(image)
	run rang rollback "$A"
	check "$name: rang rollback is done and recorded, status 5; the last line says why there is no new image, and the way out" \
		eval '[ $rc = 5 ] && tail -n 1 /tmp/log | grep -qE "^rang rollback: .*this machine starts with the one it had\. $reason"'
	# (At the last point the image had been made already.)
	[ "$point" = image ] && whole=is || whole=all_but_the_image
	check "$name: the packages and /etc are all of that generation, and the image is as it was" eval '$whole "$A" && [ "$(image)" = "$old" ]'
	run rang apply; r1=$rc; says "^rang apply: .*$reason" && s1=1 || s1=0
	run ao rm --yes mksh; r2=$rc; says "^ao: .*$reason" && s2=1 || s2=0
	check "$name: rang apply tries and says the same, status 5; ao goes on (0), and says it" eval '[ $r1$s1$r2$s2 = 5101 ]'
	next_start
	run rang apply
	check "$name: once it is in order rang apply makes the image, and is quiet the next time" \
		eval '[ $rc = 0 ] && is HEAD && [ ! -e $M/var/lib/boot-image/owed ] && { run rang apply; [ $rc = 0 ] && ! says "boot image"; }'
done
fresh
rm $M/run/esp.checked
run rang rollback "$A"
check "the ESP was not checked at all: the same, and the way out is to start the machine again" \
	eval '[ $rc = 5 ] && all_but_the_image "$A" && tail -n 1 /tmp/log | grep -q "it was not checked at this boot. Start the machine again, which checks it; then rang apply makes the image$"'
next_start; run rang apply
check "and then rang apply does it" eval '[ $rc = 0 ] && is "$A"'
# An upgrade: apk's hook cannot make the image either.
fresh
esp_damaged; old=$(image); echo 1.2.4-0-lts > $M/root/at/kernel
P=/root/at: run ao rm --yes mksh
check "the ESP is damaged, an operation of ao brings another kernel: done and recorded, status 5, and it is said" \
	eval '[ $rc = 5 ] && [ "$(image)" = "$old" ] && [ -z "$(g status --porcelain)" ] && [ "$(g log -1 --format=%s)" = "rm: mksh" ] && tail -n 1 /tmp/log | grep -qE "^ao: the boot image is not the one of the installed kernel, 1.2.4-0-lts: .*$reason"'
next_start; run rang apply
check "and rang apply makes it once it is in order" eval '[ $rc = 0 ] && is HEAD && grep -q "^1.2.4-0-lts$" $M/boot/efi/Alpine/linux-lts.efi'

# --- the watcher of a full disk (T04.6) empties the cache a rollback installs from. ---
fresh
ln -s rang $M/usr/bin/os-diskwatch
kib() { df -k -P $M | awk -v c="$1" 'NR == 2 { print $c }'; }
fill() { fallocate -l "$(($(kib 3) + $(kib 4) - ($(kib 3) + $(kib 4)) * 4 / 100 - $(kib 3)))K" $M/root/full; }
purged() { [ -s $M/run/os/disk.notice ] && [ -z "$(ls -A $M/var/cache/apk)" ]; }
fill; run os-diskwatch; r=$rc
run rang rollback "$A"
check "the disk is full and the cache of apk was emptied, no network: refused, the packages are named, nothing changed" \
	eval '[ $r$rc = 01 ] && purged && says "figlet" && says "nothing was changed" && ! halted && [ "$(g rev-parse --short HEAD)" = "$B" ] && [ -z "$(g status --porcelain)" ]'
rm $M/root/full; online rang rollback "$A" >/tmp/log 2>&1 && rc=0 || rc=$?
check "with room and a network again: the packages are downloaded, and it ends" eval '[ $rc = 0 ] && is "$A"'
fresh
ln -s rang $M/usr/bin/os-diskwatch
at packages kill "$A"
fill; run os-diskwatch; r=$rc; purged || r=2
rm $M/root/full; run rang rollback "$B"
check "emptied while a rollback is under way: what it needs, on or back, is in its own directory; back, without a network" eval '[ $r$rc = 00 ] && is "$B"'

# --- 2. power cuts, spread over a rollback. ---
fresh
# (%.0f: with %d the awk of busybox stays at 2^31 ms, which is 25 days after the start of the host.)
now() { awk '{ printf "%.0f\n", $1 * 1000 }' /proc/uptime; }
run rang rollback "$A"; run rang rollback "$B"
begin=$(now); run rang rollback "$A"; took=$(($(now) - begin))
echo "INFO a rollback takes $took ms here"
rm -f /tmp/locks; touch /tmp/locks
n=0 by_hand="" before=0 half=0 after=0 wrong=0
while [ $n -lt "$CUTS" ]; do
	n=$((n + 1))
	from=$(g rev-parse --short HEAD)
	if [ -z "$(g diff --name-only "$A" HEAD)" ]; then to=$B; else to=$A; fi
	sync -f $M
	in_it rang rollback "$to" >/tmp/log.cut 2>&1 & pid=$!
	sleep "$(awk "BEGIN { print $took * ($n + 1) / ($CUTS + 1) / 1000 }")"
	xfs_io -x -c shutdown $M; kill -9 $pid 2>/dev/null || true; wait $pid 2>/dev/null || true
	unmounted; mounted
	for l in index.lock HEAD.lock refs/heads/main.lock; do [ ! -e $M/etc/.git/$l ] || echo "$l" >> /tmp/locks; done
	if halted; then
		run ao rm --yes mksh
		if [ $rc = 1 ] && says "was not finished"; then where=half; half=$((half + 1)); else where="after"; after=$((after + 1)); fi
	else
		where=before; before=$((before + 1))
	fi
	[ $((n % 3)) != 0 ] || [ "$where" = "after" ] && end=$to || end=$from
	# (While a lock is there git lets nobody commit.)
	if [ $((n % 4)) = 0 ] && [ $where = half ] && [ -z "$(find $M/etc/.git -name '*.lock')" ]; then
		echo "cut $n" > $M/etc/motd; g commit -q -m "a motd" motd >/tmp/log 2>&1 || true; where="half, then a commit"
	fi
	told rang rollback "$end"
	if [ $rc != 0 ] || ! is "$end"; then
		wrong=$((wrong + 1)); echo "     cut $n of $CUTS ($where), then to $end: status $rc"; sed 's/^/     | /' /tmp/log
		fresh
	fi
done
echo "INFO $n power cuts, the locks of git found after them:$(sort /tmp/locks | uniq -c | sed 's/  */ /g' | tr '\n' ','); $half between the generations, $((before + after)) before anything was changed or when all was; removed by hand, as told:${by_hand:- none}"
check "F94: git's index lock had never to be removed by hand" eval 'case $by_hand in *index*) false ;; esac'
check "Done-check: after each of $n power cuts the next command leads to all of one generation or the other, as asked" \
	eval '[ $wrong = 0 ] && [ $half -ge 5 ]'

if [ "$fail" -eq 0 ]; then echo "rollback-cut.sh: all checks passed"; else echo "rollback-cut.sh: FAILURES above" >&2; fi
exit "$fail"
