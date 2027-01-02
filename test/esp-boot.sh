#!/bin/sh
# F93 end-to-end, on a disk installed through the installer: what a text login shows, and the
# check of the EFI system partition at boot (templates/esp-check), with the real fsck.vfat.
#
#   0. the live medium: its /etc/issue and /etc/motd;
#   1. boot 1, after a clean installation: the login shows the product's own texts, `rang diff`
#      finds nothing, the check says nothing. The machine is then switched off by force while the
#      partition is mounted;
#   2. boot 2: the mark that leaves is removed, one line says so, and no file has changed. Two
#      boot images are put there, and the machine is switched off by force again; then the
#      partition is damaged from outside so that a repair by itself cuts the image that is
#      started to 0 bytes (test/fat-damage.py);
#   3. boot 3: it is said, nothing is repaired, the boot comes to the login, which says it too,
#      and boot-image refuses to write; `rang rollback` over a change of what the image is made
#      of is done and recorded all the same, with status 5, and says why there is no new image
#      and what to do (T05.12);
#   4. the live medium: the last part of docs/recovery.md, each command as it is written there;
#   5. boot 4: the machine starts from what was put back, and nothing is said any more. A
#      rollback with the check's word taken away, as if the partition had not been checked, and
#      then with the word there again: `rang apply` makes the image that was owed.
# Each kind of damage, and what is said about it, is test/esp-check.sh's (no virtual machine).
#
# Secrets (F30) are only ever in mode-600 files under out/test; values inside the guest are
# printed as distinct tags, each on its own line, and matched as whole lines (F29).
set -eu
[ $# -eq 0 ] || { echo "usage: $0" >&2; exit 2; }
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
. "$TESTDIR/common.sh"
PAGE="$ROOT/docs/recovery.md"
. "$TESTDIR/page-steps.sh"

fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
check() { desc=$1; shift; if "$@"; then ok "$desc"; else bad "$desc"; fi; }
line() { printf '%s\n' "$1" | grep -qxF -- "$2"; }
all() { a_text=$1; shift; for a_line in "$@"; do line "$a_text" "$a_line" || { echo "     (missing: $a_line)"; return 1; }; done; }
tagval() { printf '%s\n' "$1" | sed -n "s/^$2: //p" | tail -n1; }

mkdir -p "$ROOT/out/test"
img="$ROOT/out/test/esp-boot-disk.img"
passf="$ROOT/out/test/esp-boot.pass"
userpassf="$ROOT/out/test/esp-boot.userpass"
patterns="$ROOT/out/test/esp-boot.patterns"
cleanup() { rm -f "$img" "$passf" "$userpassf" "$patterns"; }
trap cleanup EXIT
cleanup

# scan <captured output>: neither it nor the serial log may hold a secret.
scan() {
	[ -s "$patterns" ] || return 0
	if printf '%s\n' "$1" | grep -qF -f "$patterns" ||
		{ [ -f "$ROOT/out/test/serial.log" ] && grep -qaF -f "$patterns" "$ROOT/out/test/serial.log"; }; then
		echo "FAIL - generated secret detected, output withheld" >&2
		exit 1
	fi
}

# What the two files have to hold, from the image's own os-release.
pretty=$(. "$ROOT/out/os-release" && echo "$PRETTY_NAME")
texts="ISSUE:$pretty on \\n (\\l)
ISSUE:
MOTD:$pretty
MOTD:\"rang --help\" lists what the system can do.
MOTD:"
show_texts='sed "s/^/ISSUE:/" /etc/issue; sed "s/^/MOTD:/" /etc/motd'

# --- 0. the live medium ---
live=$("$TESTDIR/run.sh" "$show_texts") || true
trap cleanup EXIT
printf '%s\n' "$live"
if [ "$(printf '%s\n' "$live" | grep -E '^(ISSUE|MOTD):')" = "$texts" ]; then ok "the live medium shows the product's own text at a login: $pretty"; else bad "the live medium shows the product's own text at a login: $pretty"; fi

# --- the installed disk ---
set +e
build=$(DOAS=1 USERPASS_OUT="$userpassf" "$TESTDIR/mkinstalled.sh" "$img" "$passf" 2>&1)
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
	echo "esp-boot.sh: no installed disk, nothing to test" >&2
	exit 1
fi

export PASSPHRASE_FILE=$passf LOGIN_USER=$DEFAULT_USER LOGIN_PASS_FILE=$userpassf
export CMD_TIMEOUT=${CMD_TIMEOUT:-300}

# boot <guest script>: boots the disk alone and runs it as the user; $out is what it printed,
# $serial all that was on the console. The machine is switched off by force.
boot() {
	# How far it came is read from its lines, not from its status.
	out=$(qemu_py "$img" diskboot "$1") || true
	trap cleanup EXIT
	scan "$out"
	printf '%s\n' "$out"
	serial=$(tr -d '\r' < "$ROOT/out/test/serial.log" | tr -d '\000')
}
esp_state() { python3 "$TESTDIR/fat-damage.py" "$img" state; }

# What root reads in each boot. The texts of the check are read from the kernel's log: the lines
# of the console can have others in between.
lib=$(cat <<'LIB'
export HOME=/root GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
g() { /usr/bin/git -C /etc "$@"; }
facts() {
	echo "SERVICE: $(rc-service os-esp-check status 2>&1 | sed 's/.*status: //')"
	echo "MOUNTED: $(awk '$2 == "/boot/efi" { print $3, substr($4, 1, 2) }' /proc/mounts)"
	echo "FAILED: [$(rc-status -a 2>/dev/null | grep crashed | tr -s ' ')]"
	echo "LEFT: $(ls /run/esp.checked /run/os/esp.notice 2>/dev/null | tr "\n" " ")"
	dmesg | sed -n 's/^.*\(esp-check: .*\)$/SAID: \1/p'
	echo "SAID-LINES: $(dmesg | grep -c 'esp-check: ')"
	# Not NvVars, which the firmware of the virtual machine writes.
	(cd /boot/efi && find . -type f ! -name NvVars -exec sha256sum {} + | LC_ALL=C sort -k 2) | sed 's/^/FILE: /'
}
# What is on the first console, after the automatic login there: the launcher and what stands above it.
vt1() { tr -c ' -~' ' ' < /dev/vcs1 | fold -w "$(stty -F /dev/tty1 size | cut -d ' ' -f 2)" | sed -e 's/^ */VT1: /' -e 's/ *$//' | grep -v '^VT1:$'; }
# image_of <TAG>: the image's own command line, whether an image is owed, and /etc.
image_of() {
	objcopy -O binary --only-section=.cmdline /boot/efi/Alpine/linux-lts.efi /tmp/section 2>/dev/null
	echo "$1-IMAGE: $(tr -d '\000\n' < /tmp/section | grep -c 'esp\.test=1')"
	echo "$1-ETC: $(grep -c 'esp\.test=1' /etc/kernel/cmdline) [$(g status --porcelain | tr '\n' ' ')] $(g log -1 --format=%s | cut -d ' ' -f 1,2)"
	echo "$1-OWED: $(ls /var/lib/boot-image | grep -c owed)"
}
first_console() {
	i=0; until { pidof os-launcher > /dev/null && vt1 | grep -q '^VT1: What to do: '; } || [ "$i" -ge 60 ]; do i=$((i + 1)); sleep 1; done
	vt1
	echo "VT1-LAUNCHER: $(pidof os-launcher | wc -w)"
}
LIB
)
root_block() { printf "doas sh -s <<'ROOTSH'\n%s\n%s\nsync\necho ROOT-END\nROOTSH\n" "$lib" "$1"; }

# --- 1. boot 1 ---
check "the installer leaves the partition unmounted" [ "$(esp_state)" = clean ]
boot "$show_texts
$(root_block 'facts
echo "PACKAGE: $(apk info -e dosfstools)"
echo "FSTAB: $(awk "\$2 == \"/boot/efi\" { print \$3, \$5, \$6 }" /etc/fstab)"
echo "ETC-HELD: $(g ls-files issue motd fstab init.d/os-esp-check runlevels/boot/os-esp-check | tr "\n" " ")"
echo "ETC-CHANGED: $(g status --porcelain | grep -c -e issue -e motd -e esp-check -e fstab)"
g add -A && g commit -q -m "test: scaffolding"
rang diff > /tmp/diff 2>&1; echo "DIFF-RC: $?"; sed "s/^/DIFF: /" /tmp/diff')"
first=$out
check "an installed system's files hold the product's own text" [ "$(printf '%s\n' "$first" | grep -E '^(ISSUE|MOTD):')" = "$texts" ]
check "a login on the console shows them: before the question" line "$serial" "$pretty on $PRODUCT_ID (/dev/ttyS0)"
check "and after it" all "$serial" "$pretty" '"rang --help" lists what the system can do.'
check "no advice for the setup tool of the base distribution, and not its banner" [ "$(printf '%s\n' "$serial" | grep -ciE 'setup-alpine|Welcome to')" = 0 ]
check "rang diff finds nothing after an installation; the files are in the history of /etc" \
	all "$first" "ROOT-END" "ETC-HELD: fstab init.d/os-esp-check issue motd runlevels/boot/os-esp-check " "ETC-CHANGED: 0" "DIFF-RC: 0"
check "the partition is checked at boot by the service, with the package for it" \
	all "$first" "PACKAGE: dosfstools" "FSTAB: vfat 0 0" "SERVICE: started" "MOUNTED: vfat rw" "FAILED: []" "LEFT: /run/esp.checked "
check "a clean one: nothing is said" line "$first" "SAID-LINES: 0"
check "fsck.vfat is not missed at boot any more" [ "$(printf '%s\n' "$serial" | grep -c 'fsck.vfat')" = 0 ]
files=$(printf '%s\n' "$first" | grep '^FILE: ')
check "there is a boot image to lose" [ "$(printf '%s\n' "$files" | grep -c 'linux-lts.efi$')" = 1 ]

# --- 2. boot 2 ---
check "switched off by force while it was mounted, the partition has the mark of that" [ "$(esp_state)" = dirty ]
boot "$(root_block 'facts
cd /boot/efi/Alpine && cp linux-lts.efi /root/image && rm -f linux-lts.efi && sync &&
	cp /root/image linux-lts.efi.bak && cp /root/image linux-lts.efi && sync && echo "TWO-IMAGES: $(ls | tr "\n" " ")"
rm -f /root/image
sed -i "/^[^#]/s/\$/ esp.test=1/" /etc/kernel/cmdline; g commit -q -m "test: a generation with another command line" kernel/cmdline
echo "TWO-GENERATIONS: $(g log --oneline -- kernel/cmdline | wc -l)"')"
second=$out
check "boot 2: repaired without a question, and one line says so" all "$second" "ROOT-END" "SERVICE: started" "MOUNTED: vfat rw" "LEFT: /run/esp.checked " "SAID-LINES: 1" \
	"SAID: esp-check: the EFI system partition (/boot/efi) was still in use when the machine last stopped: checked and repaired, no file was touched"
check "every file on it is as it was" [ "$(printf '%s\n' "$second" | grep '^FILE: ')" = "$files" ]
check "two boot images are there for the next step, and two generations" all "$second" "TWO-IMAGES: linux-lts.efi linux-lts.efi.bak " "TWO-GENERATIONS: 2"

# --- 3. boot 3 ---
check "the partition is damaged from outside: two names, one content" [ "$(python3 "$TESTDIR/fat-damage.py" "$img" shared)" = shared ]
boot "bash -lic : 2>/dev/null | sed 's/^/LOGIN: /'
$(root_block 'facts
first_console
/usr/libexec/os/boot-image > /tmp/refused 2>&1; echo "IMAGE-RC: $?"; sed "s/^/IMAGE: /" /tmp/refused
rang rollback "$(g rev-parse --short HEAD~1)" > /tmp/back 2>&1; echo "BACK-RC: $?"; sed "s/^/BACK-LOG: /" /tmp/back; echo "BACK-LAST: $(tail -n 1 /tmp/back)"
image_of BACK
(cd /boot/efi && find . -name "linux-lts.efi*" -exec sha256sum {} + | LC_ALL=C sort -k 2) | sed "s/^/BACK-FILE: /"')"
third=$out
image=$(printf '%s\n' "$files" | sed -n 's/^FILE: \([0-9a-f]*\) .*linux-lts\.efi$/\1/p')
check "boot 3: damage that a repair would make worse: the boot goes on to the login, without a question" \
	all "$third" "ROOT-END" "SERVICE: started" "MOUNTED: vfat rw" "LEFT: /run/os/esp.notice " "FAILED: []"
check "it says what was found, and where the way out is" all "$third" \
	"SAID: esp-check: the EFI system partition (/boot/efi) is damaged. fsck.vfat says:" "SAID: esp-check:     Truncating second to 0 bytes." \
	'SAID: esp-check: What to do: rang repair --guide, "The partition the machine starts from".'
check "it was checked once in that boot, before the partition was mounted" \
	[ "$(printf '%s\n' "$third" | grep '^SAID: ' | grep -oE 'is damaged\. fsck\.vfat says|was not checked' | tr '\n' ' ')" = "is damaged. fsck.vfat says " ]
check "the first console shows it after the login, whole, above the launcher" all "$third" "VT1-LAUNCHER: 1" \
	"VT1: The partition this machine starts from (/boot/efi) is damaged." "VT1: The machine has started this time, and may not the next." \
	"VT1: It is not repaired by itself: a repair can lose a boot image that works." \
	"VT1: Until it is done by hand, with the live medium, no new one is written." \
	'VT1: What to do: rang repair --guide, "The partition the machine starts from".'
check "and not that a service did not start" [ "$(printf '%s\n' "$third" | grep -c '^VT1: Did not start')" = 0 ]
check "a login shell says it too" line "$third" 'LOGIN: What to do: rang repair --guide, "The partition the machine starts from".'
check "nothing was repaired: both images are there" [ "$(printf '%s\n' "$third" | grep -c "^FILE: ${image:-none} .*linux-lts\.efi")" = 2 ]
check "boot-image writes nothing there: status 3" all "$third" "IMAGE-RC: 3" \
	"IMAGE: boot-image: ERROR: nothing is written to /boot/efi now: The partition this machine starts from (/boot/efi) is damaged. What to do is in /run/os/esp.notice"

said="rang rollback: the last try to make the boot image failed: this machine starts with the one it had. Nothing is written to /boot/efi now:"
later="rang apply makes the image"
check "rang rollback there: done and recorded, status 5, nothing left over; an image is owed" \
	all "$third" "BACK-RC: 5" "BACK-ETC: 0 [] rollback: to" "BACK-OWED: 1" "BACK-IMAGE: 0"
check "its last line says why there is no new image, and the way out" line "$third" \
	"BACK-LAST: $said The partition this machine starts from (/boot/efi) is damaged. What to do is in /run/os/esp.notice. When the partition is in order again, $later"
check "and both images are what they were" [ "$(printf '%s\n' "$third" | grep -c "^BACK-FILE: ${image:-none} .*linux-lts\.efi")" = 2 ]

# --- 4. the live medium, by the page ---
steps=$(step_names | grep '^esp-' | tr '\n' ' ')
check "the page has the steps this test runs: $steps" [ "$steps" = "esp-copy esp-repair esp-compare esp-put-back esp-image " ]
script=$(transcript page unlock mount esp-copy esp-repair esp-compare esp-put-back esp-image
	echo 'cd /; mount -t vfat "$esp" /mnt/boot/efi && (cd /mnt/boot/efi && find . -type f ! -name NvVars -exec sha256sum {} + | LC_ALL=C sort -k 2 | sed "s/^/FILE: /"); umount /mnt/boot/efi'
	transcript page close)
out=$(EXTRA_DISK=$img LIVE_FIRST=1 "$TESTDIR/run.sh" "$script") || true
trap cleanup EXIT
scan "$out"
printf '%s\n' "$out"
live=$out
# Every command of the page ends with 0, but fsck.vfat -p, which has repaired, and diff, which
# has found what it cut.
check "by the page: every command worked, the repair and the comparison found something" \
	[ "$(printf '%s\n' "$live" | sed -n 's/^.*\[page\/\([a-z.0-9-]*\)\] rc=\([0-9]*\)$/\1 \2/p' | grep -v ' 0$' | tr '\n' ' ')" = "esp-repair.1 1 esp-compare.2 1 " ]
check "it ran all of them" [ "$(printf '%s\n' "$live" | grep -c '\[page/[a-z.0-9-]*\] rc=')" = "$(for s in unlock mount $steps close; do step_lines "$s"; done | wc -l)" ]
check "the repair cut the image that is started, as the page says, and the comparison names it" \
	line "$live" "Files /mnt/root/esp/Alpine/linux-lts.efi and /mnt/boot/efi/Alpine/linux-lts.efi differ"
check "boot-image makes the image again from the live medium" [ "$(printf '%s\n' "$live" | grep -c '^boot-image: /boot/efi/Alpine/linux-lts.efi starts kernel ')" = 1 ]
rest() { printf '%s\n' "$1" | grep '^FILE: ' | grep -v 'linux-lts\.efi$'; }
check "the second image and every other file are as they were" [ "$(rest "$live")" = "$(rest "$third")" ]

# --- 5. boot 4 ---
boot "$(root_block 'facts
echo "COPY: $(ls /root/esp | tr "\n" " ")"
image_of PAGE
rm /run/esp.checked
rang rollback "$(g rev-parse --short HEAD~1)" > /tmp/back 2>&1; echo "AGAIN-RC: $?"; sed "s/^/AGAIN-LOG: /" /tmp/back; echo "AGAIN-LAST: $(tail -n 1 /tmp/back)"
image_of AGAIN
: > /run/esp.checked
rang apply > /tmp/apply 2>&1; echo "APPLY-RC: $?"; sed "s/^/APPLY-LOG: /" /tmp/apply
image_of APPLY')"
check "boot 4: the machine starts from its disk again" all "$out" "ROOT-END" "SERVICE: started" "MOUNTED: vfat rw" "FAILED: []" "LEFT: /run/esp.checked "
check "nothing is said about the partition any more" all "$out" "SAID-LINES: 0" "LEFT: /run/esp.checked "
check "the image made by the page is owed no more" all "$out" "PAGE-IMAGE: 0" "PAGE-ETC: 0 [] rollback: to" "PAGE-OWED: 0"
check "a rollback while the partition counts as not checked: status 5, recorded, the image as it was" \
	all "$out" "AGAIN-RC: 5" "AGAIN-ETC: 1 [] rollback: to" "AGAIN-IMAGE: 0" "AGAIN-OWED: 1" \
	"AGAIN-LAST: $said it was not checked at this boot. Start the machine again, which checks it; then $later"
check "with the partition in order rang apply makes the image, of the files there are now" all "$out" "APPLY-RC: 0" "APPLY-IMAGE: 1" "APPLY-OWED: 0" "APPLY-ETC: 1 [] rollback: to"

if [ $fail -eq 0 ]; then echo "esp-boot.sh: all checks passed"; else echo "esp-boot.sh: FAILURES above"; fi
exit $fail
