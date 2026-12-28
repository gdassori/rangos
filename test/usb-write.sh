#!/bin/sh
# T11.7: cli/data/usb.sh, the script that writes a release to a USB stick, on loop devices:
#   - shellcheck finds nothing;
#   - it writes the whole image, and reads all of it back from the disk and not from memory: a
#     byte changed behind the kernel's back after the first 64 MiB is found, with its place;
#   - what is mounted, or in use in another way, what is no whole disk, too small, or was not
#     named at the question is refused, and so is any image that is not signed down from the
#     root key. After each refusal the disk is what it was, byte for byte;
#   - a disk that fails, or a run that is stopped, ends with "NOT good" and status 4.
# All of it twice: with the tools of busybox, as `rang usb write`, and as a file with dash and
# the tools of GNU and util-linux, which is what other machines have. The keys are made here.
# test/usb-guest.sh has what a loop device cannot show; test/release.sh the script of a release.
# Needs out/bin/rang (./build.sh all), docker (a privileged container) and the network; no KVM.
set -u
if [ -z "${USB_WRITE_FIXTURE:-}" ]; then
	cd "$(dirname "$0")/.." || exit 1
	. ./recipe.conf
	rc=0
	if docker run --rm --network none -v "$PWD/cli/data:/data:ro" koalaman/shellcheck:v0.12.0 /data/usb.sh; then
		echo "ok   - shellcheck: cli/data/usb.sh is clean"
	else
		echo "FAIL - shellcheck of cli/data/usb.sh"
		rc=1
	fi
	mkdir -p out/test
	work=$(mktemp -d "$PWD/out/test/usb-write.XXXXXX")
	# The container makes loop devices, whose nodes the kernel puts in the /dev of the host.
	docker run --rm --privileged -v /dev:/dev -e USB_WRITE_FIXTURE=1 -v "$PWD:/src:ro" -v "$work:/w" -w /w \
		"alpine:${ALPINE_BRANCH#v}" sh /src/test/usb-write.sh || rc=1
	rm -rf "$work"
	exit "$rc"
fi

# ---- in the container ----
fail=0
ok() { echo "ok   - $set: $1"; }
bad() { echo "FAIL - $set: $1"; fail=1; }
install() { i=0; until apk add -q --no-cache "$@"; do i=$((i + 1)); [ "$i" -lt 3 ] || exit 1; sleep 2; done; }
install minisign python3 util-linux-misc e2fsprogs
ME=testos IMG=/w/rel/testos-core-1.2.3.iso

# loop <variable> <file> [<option>]: a loop device of the file.
loop() {
	i=0
	until dev=$(losetup -f) && losetup ${3:-} "$dev" "$2" 2> /dev/null; do i=$((i + 1)); [ "$i" -lt 20 ] || { echo "FAIL - no loop device"; exit 1; }; done
	loops="$dev $loops"
	eval "$1=$dev"
}
loops=
cleanup() {
	[ -z "${holder:-}" ] || kill "$holder"
	umount /w/m /w/small 2> /dev/null
	swapoff -a 2> /dev/null
	for l in $loops; do losetup -d "$l"; done
}
trap cleanup EXIT

# on_terminal <text to wait for> <what is typed then> <command>: its output, and its status.
cat > /w/terminal.py << 'PY'
import os, pty, sys
wait, typed = sys.argv[1].encode(), sys.argv[2].encode().decode("unicode_escape").encode()
pid, fd = pty.fork()
if pid == 0:
    os.execvp(sys.argv[3], sys.argv[3:])
said = b""
while True:
    try:
        new = os.read(fd, 65536)
    except OSError:
        break
    said += new
    if wait and wait in said:
        os.write(fd, typed)
        wait = b""
sys.stdout.buffer.write(said.replace(b"\r", b"\n"))
sys.exit(os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1]))
PY
on_terminal() { python3 /w/terminal.py "$@"; }

# trust <not_after> <revoked> [<valid_until>]: the bundle, signed by the root key.
trust() {
	printf '{"schema": 1, "product": "%s", "epoch": 1, "valid_until": "%s",\n "keys": [{"id": "%s", "public_key": "%s", "not_after": "2999-01-01T00:00:00Z"},\n  {"id": "%s", "public_key": "%s", "not_after": "%s"}], "revoked": [%s]}\n' \
		$ME "${3:-2999-01-01T00:00:00Z}" "$(id other)" "$(sed -n 2p other.pub)" "$(id key)" "$(sed -n 2p key.pub)" "$1" "$2" > rel/trust.json
	minisign -S -s root.key -m rel/trust.json > /dev/null
}
id() { sed -n '1s/.*minisign public key //p' "$1.pub"; }
sums() { (cd rel && sha256sum ./*.iso trust.json | sed 's|\./||' > SHA256SUMS); minisign -S -s "$1.key" -m rel/SHA256SUMS -t "$ME 1.2.3 stable 0123abcd" > /dev/null; }
good_release() { trust 2999-01-01T00:00:00Z '"0123456789ABCDEF"'; sums key; }

# partitions: the kernel reads the table of $D, or is told of the two partitions, if it is one
# that knows no tables.
partitions() { blockdev --rereadpt $D; [ -e ${D}p1 ] || { addpart $D 1 2048 65536 && addpart $D 2 67584 65536; }; }

# refused <what> <text of the reason> <words of the command>: status 1, the reason, and the disk
# as it was ($file, the file behind it).
file=stick
refused() {
	what=$1 why=$2; shift 2
	before=$(sha256sum < "$file")
	out=$("$@" 2>&1 < /dev/null) && rc=0 || rc=$?
	after=$(sha256sum < "$file")
	if [ "$rc" -eq 1 ] && printf '%s\n' "$out" | grep -qF -- "$why" && [ "$before" = "$after" ]; then ok "$what: $(printf '%s\n' "$out" | tail -n 1)"
	else bad "$what (status $rc, wanted 1 and '$why'; the disk: $([ "$before" = "$after" ] && echo unchanged || echo CHANGED)): $out"; fi
}

for k in root key other; do minisign -G -W -p $k.pub -s $k.key > /dev/null; done
mkdir rel m small stub
# 70 MiB and a CD sector: more than 64 MiB, and no multiple of 1 MiB.
head -c $((70 * 1048576 + 2048)) /dev/urandom > $IMG
good_release
sed "s|^ROOT_KEY=\$|ROOT_KEY=$(sed -n 2p root.pub)|" /src/cli/data/usb.sh > usb.sh

checks() {
	truncate -s 0 stick; truncate -s 100M stick
	loop D stick -P
	n=${D#/dev/}
	yes="erase $n 104.9 MB"

	# Two partitions, by hand: an MBR with a file system and one for the rest.
	part() { printf "$(printf '\\%03o' 0 0 0 0 "$1" 0 0 0 $(($2 % 256)) $(($2 / 256 % 256)) $(($2 / 65536)) 0 $(($3 % 256)) $(($3 / 256 % 256)) $(($3 / 65536)) 0)"; }
	{ part 131 2048 65536; part 130 67584 65536; } | dd of=$D bs=1 seek=446 2> /dev/null
	printf '\125\252' | dd of=$D bs=1 seek=510 2> /dev/null
	partitions
	mkfs.ext4 -q -F -L OLDSTICK ${D}p1 > /dev/null
	mkswap ${D}p2 > /dev/null

	echo "== $set: the disk"
	mount ${D}p1 m
	refused "a disk with a mounted partition" "${D}p1 is mounted on /w/m" $run $IMG $D --answer "$yes" --force
	umount m
	swapon ${D}p2
	refused "a disk with swap space in use" "${D}p2 is swap space in use" $run $IMG $D --answer "$yes" --force
	swapoff ${D}p2
	loop over ${D}p2
	refused "a partition that is open as a loop device" "${D}p2 is open as $over" $run $IMG $D --answer "$yes" --force
	losetup -d $over; loops=${loops#* }
	unshare -m sh -c "mount ${D}p1 /w/m && touch /w/there && exec sleep 600" & holder=$!
	i=0; until [ -e there ] || [ $i -ge 50 ]; do i=$((i + 1)); sleep 0.1; done
	refused "a partition mounted where this process cannot see it" "the kernel says so" $run $IMG $D --answer "$yes" --force
	kill $holder; wait $holder 2> /dev/null; holder=; rm -f there
	refused "a partition" "a partition of $D, not a disk" $run $IMG ${D}p1 --answer "$yes" --force
	partitions
	refused "a file" "is not a disk" $run $IMG /w/stick --answer "$yes" --force
	refused "a name that is none (nothing is made there)" "is not a disk" $run $IMG /dev/no-such-disk --answer "$yes"
	[ ! -e /dev/no-such-disk ] || bad "/dev/no-such-disk was made"
	truncate -s 60M other; file=other
	loop S other
	refused "a disk that is too small" "is too small: 62.9 MB, and the image has 73.4 MB" $run $IMG $S --answer "erase ${S#/dev/} 62.9 MB"
	loop R other -r
	refused "a disk that is write-protected" "write-protected" $run $IMG $R
	truncate -s 300G huge; file=rel/trust.json
	loop H huge
	refused "a disk of 300 GiB" "larger than a stick usually is, 322.1 GB; --force" $run $IMG $H --answer "erase ${H#/dev/} 322.1 GB"
	if [ "$set" = gnu ]; then
		truncate -s 100M wide; file=wide
		loop W wide "-b 4096"
		refused "a disk with sectors of 4096 bytes" "not of 512 bytes" $run $IMG $W --force
	fi
	file=stick
	out=$($run $IMG 2>&1) && rc=0 || rc=$?
	if [ "$rc" -eq 2 ] && printf '%s\n' "$out" | grep -q "^$D: /.*, 104.9 MB, " && printf '%s\n' "$out" | grep -q "^    ${n}p1: 33.6 MB .*OLDSTICK" &&
		! printf '%s\n' "$out" | grep -qE "^(${D}p|$H|$R)"; then ok "without a disk it lists those it would take, and what is on them"
	else bad "the list (status $rc): $out"; fi

	echo "== $set: the question"
	refused "no terminal and no --answer" "there is no terminal to ask on: --answer \"$yes\"" $run $IMG $D
	refused "the answer for another disk" "that was not \"$yes\"" $run $IMG $D --answer "erase sda 104.9 MB"
	refused "\"y\" at the question" "that was not \"$yes\"" on_terminal "type the words" 'y\n' $run $IMG $D
	refused "only the name at the question" "that was not \"$yes\"" on_terminal "type the words" "$n\\n" $run $IMG $D
	refused "Ctrl-D at the question" "that was not \"$yes\"" on_terminal "type the words" '\x04' $run $IMG $D
	# Between the first look and the answer: blkid is what describes the disk.
	printf '#!/bin/sh\ntruncate -s 101M /w/stick && losetup -c %s\n' "$D" > stub/blkid; chmod 755 stub/blkid
	head -c 104857600 stick > kept; file=rel/trust.json
	refused "another medium while the question is asked" "has another medium in it" env PATH=/w/stub:$PATH $run $IMG $D --answer "$yes"
	truncate -s 100M stick; losetup -c $D; rm stub/blkid; file=stick
	cmp stick kept && ok "and nothing was written to it" || bad "it was written to"

	echo "== $set: the release"
	with() { $run $IMG $D --answer "$yes" "$@"; }
	refused "a copy without a root key" "no root key in it" sh /src/cli/data/usb.sh $IMG $D --answer "$yes"
	refused "another root key" "trust.json is not signed by the root key" with --key other.pub
	mv /usr/bin/minisign hidden
	refused "no minisign" "there is no minisign here" with
	mv hidden /usr/bin/minisign
	for f in SHA256SUMS SHA256SUMS.minisig trust.json trust.json.minisig; do
		mv rel/$f kept
		refused "no $f" "there is no $f beside" with
		mv kept rel/$f
	done
	sed -i '1s/^./x/' rel/SHA256SUMS
	refused "one byte changed in SHA256SUMS" "is not signed by a key trust.json names: Signature" with
	sums other
	if with > said 2>&1; then ok "a release signed with the other key of the bundle: $(tail -n 1 said)"; else bad "the other key: $(cat said)"; fi
	sums root
	refused "sums signed by a key that is not in the bundle" "is not signed by a key trust.json names" with
	good_release
	sed -i 's/"epoch": 1/"epoch": 2/' rel/trust.json
	refused "one byte changed in trust.json" "trust.json is not signed by the root key" with
	trust 2999-01-01T00:00:00Z "\"0123456789ABCDEF\", \"$(id key)\""; sums key
	refused "a revoked key" "$(id key), is revoked" with --expired
	trust 2001-02-03T00:00:00Z ""; sums key
	refused "a key that has expired" "good until 2001-02-03T00:00:00Z only" with
	if with --expired > said 2>&1; then ok "the same with --expired, though a newer bundle, not here, has the key revoked: $(tail -n 1 said)"; else bad "--expired: $(cat said)"; fi
	trust 2999-01-01T00:00:00Z "" 2001-02-03T00:00:00Z; sums key
	refused "a bundle that has expired" "good until 2001-02-03T00:00:00Z only" with
	good_release
	cp $IMG kept
	printf x | dd of=$IMG bs=1 seek=70000000 conv=notrunc 2> /dev/null
	cmp -s $IMG kept && printf y | dd of=$IMG bs=1 seek=70000000 conv=notrunc 2> /dev/null
	refused "one byte changed in the image" "is not the file SHA256SUMS names" with
	truncate -s 50M $IMG
	refused "half an image" "is not the file SHA256SUMS names" with
	mv kept $IMG
	cp $IMG "rel/image (1).iso"
	refused "an image with another name" "SHA256SUMS has no image (1).iso" $run "rel/image (1).iso" $D --answer "$yes"
	rm "rel/image (1).iso"

	echo "== $set: writing"
	dd if=/dev/urandom of=$D bs=1M count=100 2> /dev/null; sync
	end=$(tail -c 10485760 stick | sha256sum)
	if on_terminal "type the words" "$yes\\n" $run $IMG $D > said; then ok "the words at the question: $(grep "read back" said)"; else bad "writing: $(cat said)"; fi
	grep -q "read 71 of 71 MiB" said || bad "it says how far it is: $(cat said)"
	sync
	cmp -n $((64 * 1048576)) stick $IMG && cmp -n "$(wc -c < $IMG)" stick $IMG && ok "cmp: the first 64 MiB of the disk are the image's, and so is the rest of it" || bad "cmp"
	[ "$end" = "$(tail -c 10485760 stick | sha256sum)" ] && ok "nothing is written after the image" || bad "the end of the disk was changed"

	# The dd of these tells where the script is: it goes through this one.
	stub() { printf '#!/bin/sh\n%s\nexec %s "$@"\n' "$1" "$dd" > stub/dd; chmod 755 stub/dd; }
	dd=$(command -v dd)
	[ -x "$dd" ] && [ ! -L "$dd" ] || dd="busybox dd"
	stubbed() { PATH=/w/stub:$PATH "$@" > said 2>&1; }
	# Status 4 and the reason, and what has to be done.
	not_good() {
		if [ "$rc" -eq 4 ] && grep -qE -- "$2" said && grep -q "NOT good" said; then ok "$1: $(grep -oE -- "$2" said | head -n 1)"
		else bad "$1 (status $rc, wanted 4 and '$2'): $(cat said)"; fi
	}
	# Byte 70000001 is changed in the file behind the disk once all is written.
	stub 'case "$*" in *skip=16\ *) printf "\\$(( $(od -An -to1 -j70000000 -N1 /w/stick) == 101 ? 102 : 101 ))" | busybox dd of=/w/stick bs=1 seek=70000000 conv=notrunc 2> /dev/null ;; esac'
	stubbed $run $IMG $D --answer "$yes" && rc=0 || rc=$?
	not_good "a byte that is not kept" "the first difference is at byte 70000001, in MiB 67 of 71"
	# And it was not to be seen in the kernel's memory: the reason for O_DIRECT.
	stub 'case "$*" in *skip=16\ *) printf "\\$(( $(od -An -to1 -j70000000 -N1 /w/stick) == 101 ? 102 : 101 ))" | busybox dd of=/w/stick bs=1 seek=70000000 conv=notrunc 2> /dev/null ;; esac
for a; do shift; [ "$a" = iflag=direct ] || set -- "$@" "$a"; done'
	stubbed $run $IMG $D --answer "$yes" && rc=0 || rc=$?
	[ "$rc" -eq 0 ] && ok "the control: read through the kernel's memory the same byte is not seen" || bad "the control (status $rc): $(cat said)"
	stub 'case "$*" in *conv=fsync*) sleep 1 ;; esac'
	stubbed on_terminal "written 32 of" '\x03' $run $IMG $D --answer "$yes" && rc=0 || rc=$?
	not_good "Ctrl-C while it writes" "written 32 of 71 MiB"
	# A disk that has less room than it says: the file behind it cannot grow.
	mount -t tmpfs -o size=40m tmpfs small
	truncate -s 100M small/stick
	loop F small/stick
	rc=0; $run $IMG $F --answer "erase ${F#/dev/} 104.9 MB" > said 2>&1 || rc=$?
	not_good "a disk that fails while it is written" "writing failed after 32 of 71 MiB: .*I/O error"
	for l in $loops; do losetup -d "$l"; done; loops=
	umount small
	rm -f huge other wide
}

set=busybox run="/src/out/bin/rang usb write --key /w/root.pub"
checks
install dash coreutils util-linux blkid losetup flock diffutils gawk mawk findutils sed grep
set=gnu run="dash /w/usb.sh"
for t in dd cmp stat; do $t --version 2>&1 | head -n 1 | grep -q "coreutils\|diffutils" || bad "$t is not that of GNU"; done
for t in flock blkid blockdev; do $t --version 2>&1 | grep -q util-linux || bad "$t is not that of util-linux"; done
checks
exit "$fail"
