#!/bin/sh
# T11.1 end-to-end: the installer CLI (overlay/usr/sbin/installer) does a classic install
# onto a disk and the result boots. Boots out/$PRODUCT_ID.efi (build it first) with a blank,
# sparse EXTRA_DISK raw image attached (NET=1: `installer run` needs the network for `apk`);
# per common.sh that disk is /dev/vda, and the booted image's own ESP becomes /dev/vdb (the
# "boot medium" used below).
# T04.13 rides on the same install: the installed disk's /etc is a git repository with one
# commit listing the installed package set, clean on both boots, readable by root only.
# Each numbered check is its own test/run.sh (or qemu_py) call - a fresh VM boot - except
# where the disk's own persisted state is exactly what is under test; nothing else persists
# in the guest between calls.
#
# Secrets (F30): the LUKS passphrase and the user password are generated straight into
# mode-600 files under out/test and never become a string on an argv or in an environment
# variable; qemu.py copies the files into the guest (GUEST_FILES, test/common.sh) and types
# them at the installed system's own no-echo prompts (PASSPHRASE_FILE, LOGIN_PASS_FILE).
# The answers file is the committed sample, test/answers.toml, copied in the same way.
#
# Exit codes inside the guest are printed as distinct tags (PLAN_RC=, RUN_RC=, ...), each
# on its own line, and matched as whole lines (F29): one tag can never satisfy the check
# meant for another.
set -eu
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
. "$TESTDIR/common.sh"

sh "$TESTDIR/installer-packages.sh"

fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
# check <description> <command...>: ok if the command succeeds, FAIL otherwise.
check() { desc=$1; shift; if "$@"; then ok "$desc"; else bad "$desc"; fi; }
# has <text> <substring>; line <text> <whole line>
has() { case "$1" in *"$2"*) return 0 ;; *) return 1 ;; esac; }
line() { printf '%s\n' "$1" | grep -qxF -- "$2"; }

img="$ROOT/out/test/installer-disk.img"
passf="$ROOT/out/test/installer.pass"
userpassf="$ROOT/out/test/installer.userpass"
answers="$TESTDIR/answers.toml"
mkdir -p "$ROOT/out/test"
rm -f "$img"
patterns="$ROOT/out/test/installer.patterns"
cleanup() { rm -f "$img" "$passf" "$userpassf" "$patterns"; }
trap cleanup EXIT
# ESP 512 MiB + root; same package set as test/mkinstalled.sh's plain (non-DESKTOP) disk.
dd if=/dev/zero of="$img" bs=1M count=0 seek=1280 2>/dev/null

gen_secret() { (umask 077 && head -c 32 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 24 > "$1"); }
gen_secret "$passf"
gen_secret "$userpassf"
[ -s "$passf" ] && [ -s "$userpassf" ] || { echo "could not generate test secrets" >&2; exit 1; }

# The guest paths are the ones test/answers.toml names; the account is the one it creates.
answer() { sed -n "s/^$1 = \"\\(.*\\)\"\$/\\1/p" "$answers"; }
guest_pass=$(answer passphrase_file)
guest_userpass=$(answer user_password_file)
TESTUSER=$(answer user)
TESTHOST=$(answer hostname)
[ -n "$guest_pass" ] && [ -n "$guest_userpass" ] && [ -n "$TESTUSER" ] && [ -n "$TESTHOST" ] ||
	{ echo "test/answers.toml lacks passphrase_file, user_password_file, user or hostname" >&2; exit 1; }
[ "$(answer disk)" = /dev/vda ] || { echo "test/answers.toml: disk must be /dev/vda for this test" >&2; exit 1; }
case "$TESTHOST" in *"$PRODUCT_ID"*) echo "test/answers.toml: hostname must not contain the product id" >&2; exit 1 ;; esac

export EXTRA_DISK=$img
export NET=1
export CMD_TIMEOUT=${CMD_TIMEOUT:-600}
export GUEST_FILES="$passf:$guest_pass $userpassf:$guest_userpass $answers:/tmp/answers.toml"

# scan <captured output>: called after every VM run, while out/test/serial.log is still that
# run's log (each run overwrites it). Neither may contain a generated secret, plain or in
# the base64 form qemu.py sends it in: the guest never echoes one. A hit stops the test before it prints the captured output.
(
	umask 077
	for f in "$passf" "$userpassf"; do
		cat "$f"; echo
		base64 -w0 < "$f"; echo
	done > "$patterns"
)
leaked=0
scan() {
	if printf '%s\n' "$1" | grep -qF -f "$patterns"; then leaked=1; fi
	if [ -f "$ROOT/out/test/serial.log" ] && grep -qaF -f "$patterns" "$ROOT/out/test/serial.log"; then
		leaked=1
	fi
	if [ "$leaked" -ne 0 ]; then
		echo "FAIL - generated secret detected, output withheld" >&2
		exit 1
	fi
}

# The whole image, not just its first MiB: GPT also writes a backup table at the far end.
# The file is sparse, so this reads mostly holes.
sum_img() { sha256sum < "$img" | cut -d' ' -f1; }

# --- 1. plan --dry-run: prints the erase list and the layout, changes nothing, creates
# nothing. "Nothing" is checked three ways: the guest's own view of /dev/vda before and
# after, within one boot; /run/installer (the wrapper state) still absent; and the image
# file's hash on the host, taken before this boot and after it.
# The live image has no `lsblk` (it is not a busybox applet and the image carries no
# util-linux), so the listing is what lsblk would be derived from, plus more: the kernel's
# partition table view (/proc/partitions), blkid of the disk and its partitions, and a
# sha256 of the whole device. If lsblk is ever added to the image, its output joins the
# listing. An empty listing is a failure, not a pass (LISTING= below). ---
before=$(sum_img)
script1=$(cat <<'GUEST'
listing() {
	if command -v lsblk >/dev/null 2>&1; then lsblk /dev/vda; fi
	grep -E ' vda[0-9]*$' /proc/partitions
	blkid /dev/vda /dev/vda[0-9]* 2>/dev/null
	sha256sum < /dev/vda
}
listing > /tmp/before.txt 2>&1
/usr/sbin/installer plan --disk /dev/vda --dry-run; echo "PLAN_RC=$?"
listing > /tmp/after.txt 2>&1
if [ -s /tmp/before.txt ] && grep -q ' vda$' /tmp/before.txt && [ "$(wc -l < /tmp/before.txt)" -ge 2 ]; then
	echo LISTING=nonempty
else
	echo LISTING=empty
fi
cmp /tmp/before.txt /tmp/after.txt; echo "DIFF_RC=$?"
if [ -e /run/installer ]; then echo STATEDIR=present; else echo STATEDIR=absent; fi
echo ---listing-before---
cat /tmp/before.txt
GUEST
)
out1=$("$TESTDIR/run.sh" "$script1") || true
scan "$out1"
echo "$out1"
after1=$(sum_img)
check "plan --dry-run exits 0" line "$out1" "PLAN_RC=0"
if has "$out1" "erase: the entire disk /dev/vda" && has "$out1" "512 MiB" && has "$out1" "${PRODUCT_ID}-root"; then
	ok "plan prints the erase list and layout"
else
	bad "plan prints the erase list and layout"
fi
check "plan --dry-run: the disk listing is not empty" line "$out1" "LISTING=nonempty"
check "plan --dry-run changes nothing (listing identical before/after)" line "$out1" "DIFF_RC=0"
check "plan --dry-run creates no /run/installer" line "$out1" "STATEDIR=absent"
check "plan --dry-run: image file unchanged on the host" [ "$before" = "$after1" ]

# --- 1b. the wrapper contract, one check per subcommand, in one boot (F28): on a fresh
# system (no state file yet) `get` prints nothing and `next` starts at the first step, both
# with status 0. `next` names the same step until `step` has asked for another one (T11.3:
# a view that is closed without an answer comes back), and `step` refuses to go past a step
# that lacks its answer. NET=1, so net-state must say "online" once the live image has its
# lease (waited for, at most 30 s). ---
script1b=$(cat <<'GUEST'
I=/usr/sbin/installer
t() { tag=$1; shift; o=$("$@" 2>&1); echo "$tag rc=$? out=[$o]"; }
t GET_FRESH $I get hostname
t NEXT1 $I next
t NEXT2 $I next
t STEP $I step disk
t NEXT3 $I next
t GET_STEP $I get current_step
t STEP_PAST $I step user
t NEXT4 $I next
t SET $I set hostname 'box #1 = "a"'
t GET $I get hostname
t SET2 $I set hostname second
t GET2 $I get hostname
t SET_BAD $I set hostname
i=0
until $I net-state >/dev/null 2>&1 || [ "$i" -ge 30 ]; do i=$((i + 1)); sleep 1; done
t NET $I net-state
t HELP_STEP $I help disk
t HELP_BAD $I help no-such-step
$I help > /tmp/help.txt 2>&1; echo "HELP rc=$?"
if grep -q 'installer run --answers' /tmp/help.txt && grep -q 'user_password_file' /tmp/help.txt &&
	grep -q 'installer net-state' /tmp/help.txt; then
	echo HELP_TEXT=ok
else
	echo HELP_TEXT=missing
fi
GUEST
)
out1b=$("$TESTDIR/run.sh" "$script1b") || true
scan "$out1b"
echo "$out1b"
if line "$out1b" "NEXT1 rc=0 out=[network]" && line "$out1b" "NEXT2 rc=0 out=[network]" &&
	line "$out1b" "NEXT3 rc=0 out=[disk]" && line "$out1b" "NEXT4 rc=0 out=[disk]"; then
	ok "next: the first step on a fresh system, the same one until another is asked for"
else
	bad "next: the first step on a fresh system, the same one until another is asked for"
fi
if line "$out1b" "STEP rc=0 out=[]" && line "$out1b" "GET_STEP rc=0 out=[disk]" &&
	line "$out1b" "STEP_PAST rc=1 out=[installer: step user: no disk is chosen yet]"; then
	ok "step: asks for a step; refused past a step without its answer"
else
	bad "step: asks for a step; refused past a step without its answer"
fi
check "get: empty and status 0 without a state file" line "$out1b" "GET_FRESH rc=0 out=[]"
if line "$out1b" "SET rc=0 out=[]" && line "$out1b" 'GET rc=0 out=[box #1 = "a"]' &&
	line "$out1b" "SET2 rc=0 out=[]" && line "$out1b" "GET2 rc=0 out=[second]" &&
	has "$out1b" "SET_BAD rc=1 out=[installer: set: usage"; then
	ok "set: set then get round-trips, a second set replaces the first"
else
	bad "set: set then get round-trips, a second set replaces the first"
fi
check "net-state: online with status 0 (NET=1)" line "$out1b" "NET rc=0 out=[online]"
if line "$out1b" "HELP rc=0" && line "$out1b" "HELP_TEXT=ok" && has "$out1b" "HELP_STEP rc=0 out=[disk: " &&
	has "$out1b" "HELP_BAD rc=1 out=[installer: help: unknown step"; then
	ok "help: usage, per-step help, unknown step refused"
else
	bad "help: usage, per-step help, unknown step refused"
fi

# --- 2. negative: wrong confirm_name refuses before touching the disk. ---
private=$(cat "$TESTDIR/private-install.sh")
script2=$(cat <<GUEST
$private
cat > /tmp/a.toml <<A
disk = "/dev/vda"
confirm_name = "not-vda"
passphrase_file = "$guest_pass"
user = "$TESTUSER"
user_password_file = "$guest_userpass"
A
private_install /usr/sbin/installer run --answers /tmp/a.toml; echo "RUN_RC=\$?"
GUEST
)
out2=$("$TESTDIR/run.sh" "$script2") || true
scan "$out2"
after2=$(sum_img)
if has "$out2" "confirm_name 'not-vda' does not match" && line "$out2" "RUN_RC=1"; then
	ok "refuses a wrong confirm_name"
else
	echo "$out2"
	bad "refuses a wrong confirm_name"
fi
check "wrong confirm_name: disk unchanged" [ "$before" = "$after2" ]

# --- 3. negative: a missing passphrase_file refuses before touching the disk. ---
script3=$(cat <<GUEST
$private
cat > /tmp/a.toml <<A
disk = "/dev/vda"
confirm_name = "vda"
passphrase_file = "/tmp/does-not-exist"
user = "$TESTUSER"
user_password_file = "/tmp/does-not-exist"
A
private_install /usr/sbin/installer run --answers /tmp/a.toml; echo "RUN_RC=\$?"
GUEST
)
out3=$("$TESTDIR/run.sh" "$script3") || true
scan "$out3"
after3=$(sum_img)
if has "$out3" "no such passphrase_file" && line "$out3" "RUN_RC=1"; then
	ok "refuses a missing passphrase_file"
else
	echo "$out3"
	bad "refuses a missing passphrase_file"
fi
check "missing passphrase_file: disk unchanged" [ "$before" = "$after3" ]

# --- 4. negative: targeting the boot medium (/dev/vdb, the booted image's own ESP) refuses
# - os-data-init's own check (T04.12), reached through installer run. ---
script4=$(cat <<GUEST
$private
cat > /tmp/a.toml <<A
disk = "/dev/vdb"
confirm_name = "vdb"
passphrase_file = "$guest_pass"
user = "$TESTUSER"
user_password_file = "$guest_userpass"
A
private_install /usr/sbin/installer run --answers /tmp/a.toml; echo "RUN_RC=\$?"
GUEST
)
out4=$("$TESTDIR/run.sh" "$script4") || true
scan "$out4"
if has "$out4" "boot medium" && line "$out4" "RUN_RC=1"; then
	ok "refuses the boot medium"
else
	echo "$out4"
	bad "refuses the boot medium"
fi

# --- 5. one boot, three parts, in this order:
# a. an extra package that does not exist is refused by the real index with nothing written
#    (T08.22); and a run that fails half-way (an `apk` whose install into the target fails, with
#    the disk already laid out, the LUKS volume open and the target mounted) must give the
#    target mounts and the mapping back (F31), so that
# b. the real install, `installer run --answers` with the committed sample answers file,
#    is not refused right after it, in the same boot;
# c. a test-only marker: qemu.py's diskboot mode (T02.15) waits for a ROOT-READY line on
#    the console before it will even look for a login prompt, so re-open what installer run
#    just closed and add it (never installer's own job, same as test/mkinstalled.sh's
#    report.start). "itest" is only this live session's name for the opened volume.
#    The same script, which runs as root at the end of every boot of the installed disk,
#    also records what only root can read there - the state of the /etc git repository
#    (T04.13; /etc/.git is mode 0700) - into /run/etc-git, for the logged-in test user to
#    print (checks 6/7).
#    The script itself is a file in /etc that the install commit cannot contain, so it is
#    the one path `git status` is allowed, and required, to report.
# All of it must stay inside this one boot: once installer run leaves a genuinely bootable
# disk on EXTRA_DISK, booting the live image again risks OVMF picking the installed disk's
# own boot loader instead (two valid ESPs). ---
script5=$(cat <<GUEST
$private
{ cat /tmp/answers.toml; echo 'packages_extra = "no-such-package-for-the-installer-test"'; } > /tmp/bad.toml
private_install /usr/sbin/installer run --answers /tmp/bad.toml; echo "NO_PACKAGE_RC=\$? \$(blkid /dev/vda; ls /dev/vda*)"
mkdir /tmp/broken
printf '%s\n' '#!/bin/sh' 'case " \$* " in *" --root /mnt "*) echo "the apk of the test fails"; exit 1 ;; esac' 'PATH=\${PATH#*:} exec apk "\$@"' > /tmp/broken/apk
chmod 755 /tmp/broken/apk
private_install env PATH="/tmp/broken:\$PATH" /usr/sbin/installer run --answers /tmp/answers.toml; echo "FAILED_RUN_RC=\$?"
if [ -e /dev/mapper/root ] || grep -q ' /mnt' /proc/mounts || [ -n "\$(ls /sys/class/block/vda2/holders 2>/dev/null)" ]; then
	echo RELEASED=no
	grep ' /mnt' /proc/mounts; ls /dev/mapper
else
	echo RELEASED=yes
fi
private_install /usr/sbin/installer run --answers /tmp/answers.toml; echo "RUN_RC=\$?"
(
	set -e
	cryptsetup luksOpen --key-file "$guest_pass" /dev/vda2 itest
	mount /dev/mapper/itest /mnt
	cat > /mnt/etc/local.d/report.start <<'REPORT'
#!/bin/sh
# Test scaffolding only (T02.15), not part of Rang OS: never installed by the real installer.
awk '\$2=="/" {print \$1, \$3}' /proc/mounts > /dev/console
export HOME=/root
mkdir -p /run/etc-git
cd /run/etc-git
git -C /etc log --oneline > commits 2>&1; echo "\$?" > commits.rc
git -C /etc log --format=%B > body 2>&1
git -C /etc log --format='%an <%ae> / %cn <%ce>' > ident 2>&1
git -C /etc status --porcelain --untracked-files=all > status 2>&1; echo "\$?" > status.rc
git -C /etc ls-files > files 2>&1
# T05.13: every path any commit ever held; and, of the password hashes in shadow, how many
# there are and how many lines of the objects of the repository hold one (and, to show that
# such a look finds what is there, the user's line of passwd). The hashes stay in a
# root-only file that is removed again.
git -C /etc log --all --format= --name-only > ever 2>&1
( umask 077; cat /etc/shadow /etc/shadow- 2>/dev/null | cut -d: -f2 | awk 'length > 8' > hashes )
objects() { git -C /etc cat-file --batch-all-objects --batch; }
echo "hashes \$(grep -c . hashes), lines with one \$(objects | grep -cF -f hashes), lines of passwd \$(objects | grep -c '^$TESTUSER:x:')" > objects 2>&1
rm hashes
stat -c '%a %U:%G' /etc/.git > gitdir 2>&1
find /etc/.git -exec stat -c %a {} + | grep -vc '00\$' > loose 2>&1
apk info 2>/dev/null | sort > apk-info
echo ROOT-READY > /dev/console
REPORT
	chmod +x /mnt/etc/local.d/report.start
	umount /mnt
	cryptsetup luksClose itest
); echo "MARKER_RC=\$?"
GUEST
)
out5=$("$TESTDIR/run.sh" "$script5") || true
scan "$out5"
echo "$out5"
if line "$out5" "NO_PACKAGE_RC=1 /dev/vda" && has "$out5" "no-such-package-for-the-installer-test (no such package)" &&
	! has "$out5" "alpine-base (no such package)"; then
	ok "an extra package that does not exist is refused, by its name and it alone, before the disk is touched"
else
	bad "an extra package that does not exist is refused, by its name and it alone, before the disk is touched"
fi
if line "$out5" "FAILED_RUN_RC=1" && has "$out5" "apk add into /mnt failed after"; then
	ok "a run whose apk add fails exits 1"
else
	bad "a run whose apk add fails exits 1"
fi
check "the failed run released the target mounts and the LUKS mapping" line "$out5" "RELEASED=yes"
check "installer run --answers installs (right after the failed run)" line "$out5" "RUN_RC=0"
check "test-only ROOT-READY marker added" line "$out5" "MARKER_RC=0"

# --- 6/7. boot the installed disk alone, twice (R19): / and /boot/efi are mounted as the
# generated /etc/fstab says, / from the ${PRODUCT_ID}-root LUKS mapping; the created user
# can log in (wheel group too). busybox has no findmnt; /proc/mounts gives the same answer
# (source, mountpoint, fstype). ---
# NET too: these two boots are of a machine with no network interface, as before diskboot
# learned to attach one (T05.2).
unset GUEST_FILES EXTRA_DISK NET
export PASSPHRASE_FILE=$passf
export LOGIN_USER=$TESTUSER
export LOGIN_PASS_FILE=$userpassf
cmd=$(cat <<'GUEST'
awk '$2=="/" {print "ROOT:", $1, $3}' /proc/mounts
awk '$2=="/boot/efi" {print "ESP:", $1, $3}' /proc/mounts
awk '$1 !~ /^#/ && $2=="/" {print "FSTAB-ROOT:", ($1 ~ /^UUID=./ ? "by-uuid" : $1), $3}' /etc/fstab
awk '$1 !~ /^#/ && $2=="/boot/efi" {print "FSTAB-ESP:", ($1 ~ /^UUID=./ ? "by-uuid" : $1), $3}' /etc/fstab
echo "HOSTNAME: $(hostname)"
echo "CMDLINE: $(cat /proc/cmdline)"
echo "ID: $(id)"
# F66: the installer copies `vw` from the medium, as it does `ao` and `rang`: the views
# runtime is there, owned by root, and draws a view for the user (once, to stdout).
echo "VW-BINARY: $(stat -c '%a %U:%G' /usr/bin/vw 2>&1)"
printf 'view "Installed system"\ntext host "Hostname" <- hostname\n' > /tmp/vw-check.view
vw run --once /tmp/vw-check.view > /tmp/vw-check.out 2>&1
echo "VW-RUN: rc=$? $(grep -cxF "  $(hostname)" /tmp/vw-check.out)"
sed 's/^/VW-OUT: /' /tmp/vw-check.out
# F162: and the views of the product. `wifi` has its data without a radio, `syslog` the log file.
echo "VIEWS: $(cd /usr/share/$product_id/views && stat -c '%a %U:%G %n' *.view | tr '\n' ' ')$(cat /usr/share/$product_id/views/*.view | sha256sum | cut -d ' ' -f 1)"
logger -t f162 'a line in the file'
for v in disk processes services syslog wifi; do vw run --once $v > /tmp/vw-check.out 2>&1; echo "VIEW-RUN $v: $?"; sed 's/^/VW-OUT: /' /tmp/vw-check.out; done
# T08.13: the installer copies the launcher's helper too, the program `rang launcher`
# starts. git is a program of this system: the first row for `git` is git, with an argv
# from an absolute path; nothing typed is not an error; and the cache the query leaves
# is a file of this user alone.
echo "LAUNCHER-BINARY: $(stat -c '%a %U:%G' /usr/libexec/os/os-launcher 2>&1)"
echo "LAUNCHER-QUERY: $(rang launcher query --json git 2>&1 | head -c 42)"
rang launcher query --json "" > /tmp/launcher-empty.out 2>&1
echo "LAUNCHER-EMPTY: rc=$? $(head -c 1 /tmp/launcher-empty.out)"
echo "LAUNCHER-CACHE: $(stat -c '%a %U' "$HOME"/.cache/*/launcher/index 2>&1)"
# T08.6: the installed user's CLI and other consumers share this exact palette.
# The installed system's base os-release need not name this product: use the
# recipe ID passed by the host, the same ID the installer uses for its data.
palette=/usr/share/$product_id/theme/palette
echo "THEME-PALETTE: $(stat -c '%a %U:%G' "$palette" 2>&1) $(sha256sum "$palette" | cut -d ' ' -f 1)"
# T04.13: what the root-run boot script recorded about /etc/.git (see 5c above).
R=/run/etc-git
echo "GIT-COMMITS: $(wc -l < $R/commits) rc=$(cat $R/commits.rc)"
echo "GIT-SUBJECT: $(head -n 1 $R/body)"
echo "GIT-IDENT: $(cat $R/ident)"
echo "GIT-STATUS-RC: $(cat $R/status.rc)"
echo "GIT-STATUS-LINES: $(wc -l < $R/status)"
sed 's/^/GIT-STATUS: /' $R/status
echo "GIT-DIR: $(cat $R/gitdir)"
echo "GIT-LOOSE: $(cat $R/loose)"
for f in .gitignore passwd group apk/world hostname fstab; do
	if grep -qxF "$f" $R/files; then echo "GIT-TRACKED: $f"; fi
done
# T05.13: the files of X22 (plan/design/00-cross-area.md) that any commit ever held: none.
echo "GIT-SECRETS: [$(grep -xE 'g?shadow[-+]?|machine-id|ssh/ssh_host_.*|dropbear/.*_host_key|NetworkManager/system-connections/.*|iwd/.*\.(psk|8021x)|cryptsetup-keys\.d/.*|[^/]*/secrets/.*' $R/ever | tr '\n' ' ')]"
echo "GIT-EVER: passwd $(grep -cx passwd $R/ever)"
echo "GIT-OBJECTS: $(cat $R/objects)"
if grep -qxF local.d/report.start $R/files; then echo GIT-SCAFFOLD=tracked; else echo GIT-SCAFFOLD=untracked; fi
# The package list: the lines after the "Installed packages (N):" heading, up to the first
# blank line. N, the number of lines, and `apk info` of the running system must agree.
awk 'on && $0 == "" {exit} on {print} /^Installed packages \([0-9]+\):$/ {on = 1}' $R/body > /tmp/pkgs
echo "PKG-HEADING: $(sed -n 's/^Installed packages (\([0-9]*\)):$/\1/p' $R/body)"
echo "PKG-LISTED: $(wc -l < /tmp/pkgs)"
echo "PKG-APK-INFO: $(wc -l < $R/apk-info)"
# every installed package name must begin one listed line, as <name>-<version>
missing=0
while read -r p; do
	grep -q "^$p-[0-9]" /tmp/pkgs || { missing=$((missing + 1)); echo "PKG-MISSING: $p"; }
done < $R/apk-info
echo "PKG-MISSING-COUNT: $missing"
for p in git alpine-base linux-lts cryptsetup systemd-boot; do
	if grep -q "^$p-[0-9]" /tmp/pkgs; then echo "PKG-HAS: $p"; fi
done
if LC_ALL=C sort -c /tmp/pkgs 2>/dev/null; then echo PKG-SORTED=yes; else echo PKG-SORTED=no; fi
# and the test user, not being root, cannot read the repository at all
git -C /etc log >/dev/null 2>&1; echo "USER-GIT-LOG-RC=$?"
if [ -r /etc/.git/HEAD ]; then echo USER-GIT-HEAD=readable; else echo USER-GIT-HEAD=unreadable; fi
echo ---etc-git-commit---
cat $R/body
GUEST
)
cmd=$(printf "product_id='%s'\n%s\n" "$PRODUCT_ID" "$cmd")

n=1
while [ "$n" -le 2 ]; do
	set +e
	out=$(qemu_py "$img" diskboot "$cmd")
	rc=$?
	set -e
	scan "$out"
	echo "$out"
	if [ "$rc" -eq 0 ] && has "$out" "login prompt"; then
		ok "boot $n: the installed disk reaches a login prompt and $TESTUSER logs in"
	else
		bad "boot $n: the installed disk reaches a login prompt and $TESTUSER logs in"
	fi
	check "boot $n: findmnt / is /dev/mapper/${PRODUCT_ID}-root ext4" line "$out" "ROOT: /dev/mapper/${PRODUCT_ID}-root ext4"
	check "boot $n: findmnt /boot/efi is the ESP (/dev/vda1 vfat)" line "$out" "ESP: /dev/vda1 vfat"
	if line "$out" "FSTAB-ROOT: by-uuid ext4" && line "$out" "FSTAB-ESP: by-uuid vfat"; then
		ok "boot $n: both are in the generated /etc/fstab, by UUID"
	else
		bad "boot $n: both are in the generated /etc/fstab, by UUID"
	fi
	if has "$out" "cryptdm=${PRODUCT_ID}-root root=/dev/mapper/${PRODUCT_ID}-root"; then
		ok "boot $n: kernel command line names the ${PRODUCT_ID}-root mapping"
	else
		bad "boot $n: kernel command line names the ${PRODUCT_ID}-root mapping"
	fi
	# --- T02.19: test/answers.toml says serial_console = "yes" ---
	if has "$out" "CMDLINE: console=tty0 console=ttyS0,115200 cryptroot="; then
		ok "boot $n: installed with the serial option: the serial line is the last console, and asked for the passphrase"
	else
		bad "boot $n: installed with the serial option: the serial line is the last console, and asked for the passphrase"
	fi
	check "boot $n: hostname is the one from the answers file" line "$out" "HOSTNAME: $TESTHOST"
	if printf '%s\n' "$out" | grep -q "^ID: uid=[0-9]*($TESTUSER) .*(wheel)"; then
		ok "boot $n: $TESTUSER is a member of wheel"
	else
		bad "boot $n: $TESTUSER is a member of wheel"
	fi
	# --- F66: the views runtime is on the installed system ---
	check "boot $n: /usr/bin/vw is on the installed system, 755 root:root" line "$out" "VW-BINARY: 755 root:root"
	check "boot $n: vw run --once draws a view there, with the data of its source" line "$out" "VW-RUN: rc=0 1"
	# --- F162: the views of the product are there, and have their data for the account ---
	check "boot $n: the five views are installed unchanged, root's and mode 644" line "$out" "VIEWS: $(for v in disk processes services syslog wifi; do printf '644 root:root %s.view ' "$v"; done)$(cat "$ROOT"/views/examples/*.view | sha256sum | cut -d ' ' -f 1)"
	for v in disk processes services syslog wifi; do
		check "boot $n: vw run --once $v has its data for $TESTUSER" line "$out" "VIEW-RUN $v: 0"
	done
	check "boot $n: syslog shows the log of this system" has "$out" " f162: a line in the file"
	# --- T08.13: the launcher's helper is on the installed system and answers there ---
	check "boot $n: /usr/libexec/os/os-launcher is on the installed system, 755 root:root" line "$out" "LAUNCHER-BINARY: 755 root:root"
	check "boot $n: rang launcher query --json git: the first row is the program git, argv from an absolute path" \
		line "$out" 'LAUNCHER-QUERY: [{"kind":"program","name":"git","argv":["/'
	check "boot $n: rang launcher query with an empty line prints a JSON array and exits 0" line "$out" "LAUNCHER-EMPTY: rc=0 ["
	check "boot $n: the launcher's cache is a file of $TESTUSER alone (mode 600)" line "$out" "LAUNCHER-CACHE: 600 $TESTUSER"
	check "boot $n: the canonical theme palette is installed unchanged, root's and mode 644" line "$out" \
		"THEME-PALETTE: 644 root:root $(sha256sum "$ROOT/cli/data/theme.palette" | cut -d ' ' -f 1)"
	# --- T04.13: /etc is a git repository, seeded by installer run ---
	check "boot $n: git -C /etc log has exactly one commit" line "$out" "GIT-COMMITS: 1 rc=0"
	if printf '%s\n' "$out" | grep -qx "GIT-SUBJECT: install: $PRODUCT_ID $PRODUCT_VERSION"; then
		ok "boot $n: the commit subject is install: <product id> <version>"
	else
		bad "boot $n: the commit subject is install: <product id> <version>"
	fi
	check "boot $n: author and committer are the fixed installer identity" line "$out" \
		"GIT-IDENT: $PRODUCT_ID installer <installer@$PRODUCT_ID.invalid> / $PRODUCT_ID installer <installer@$PRODUCT_ID.invalid>"
	npkg=$(printf '%s\n' "$out" | sed -n 's/^PKG-APK-INFO: \([0-9][0-9]*\)$/\1/p')
	if [ -n "$npkg" ] && [ "$npkg" -ge 20 ] && line "$out" "PKG-HEADING: $npkg" &&
		line "$out" "PKG-LISTED: $npkg" && line "$out" "PKG-MISSING-COUNT: 0" && line "$out" "PKG-SORTED=yes"; then
		ok "boot $n: the commit lists the installed package set (${npkg} packages, as apk info, sorted)"
	else
		bad "boot $n: the commit lists the installed package set (${npkg:-no} packages, as apk info, sorted)"
	fi
	if line "$out" "PKG-HAS: git" && line "$out" "PKG-HAS: alpine-base" && line "$out" "PKG-HAS: linux-lts" &&
		line "$out" "PKG-HAS: cryptsetup" && line "$out" "PKG-HAS: systemd-boot"; then
		ok "boot $n: the list names git, alpine-base, linux-lts, cryptsetup, systemd-boot"
	else
		bad "boot $n: the list names git, alpine-base, linux-lts, cryptsetup, systemd-boot"
	fi
	# Clean = git status reports nothing but the test's own boot script (5c), which was
	# added after the install: exactly that one line, and that file is not in the commit.
	if line "$out" "GIT-STATUS-RC: 0" && line "$out" "GIT-STATUS-LINES: 1" &&
		line "$out" "GIT-STATUS: ?? local.d/report.start" && line "$out" "GIT-SCAFFOLD=untracked"; then
		ok "boot $n: git -C /etc status is clean (only the test's own boot script is reported)"
	else
		bad "boot $n: git -C /etc status is clean (only the test's own boot script is reported)"
	fi
	if line "$out" "GIT-TRACKED: .gitignore" && line "$out" "GIT-TRACKED: group" && line "$out" "GIT-TRACKED: passwd" &&
		line "$out" "GIT-TRACKED: apk/world" && line "$out" "GIT-TRACKED: hostname" && line "$out" "GIT-TRACKED: fstab"; then
		ok "boot $n: the commit holds .gitignore, passwd, group, apk/world, hostname, fstab"
	else
		bad "boot $n: the commit holds .gitignore, passwd, group, apk/world, hostname, fstab"
	fi
	if line "$out" "GIT-SECRETS: []" && line "$out" "GIT-EVER: passwd 1" &&
		printf '%s\n' "$out" | grep -qxE 'GIT-OBJECTS: hashes [1-9][0-9]*, lines with one 0, lines of passwd [1-9][0-9]*'; then
		ok "boot $n: no commit holds a password hash, a host or disk key, a network secret or the machine id (X22), and no object of the repository holds a hash of shadow"
	else
		bad "boot $n: no commit holds a password hash, a host or disk key, a network secret or the machine id (X22), and no object of the repository holds a hash of shadow"
	fi
	if line "$out" "GIT-DIR: 700 root:root" && line "$out" "GIT-LOOSE: 0"; then
		ok "boot $n: /etc/.git is root:root, mode 0700, nothing in it open to group or others"
	else
		bad "boot $n: /etc/.git is root:root, mode 0700, nothing in it open to group or others"
	fi
	if line "$out" "USER-GIT-LOG-RC=128" && line "$out" "USER-GIT-HEAD=unreadable"; then
		ok "boot $n: $TESTUSER cannot read the /etc repository"
	else
		bad "boot $n: $TESTUSER cannot read the /etc repository"
	fi
	n=$((n + 1))
done

check "no generated secret in any captured output or serial log" [ "$leaked" -eq 0 ]

if [ "$fail" -eq 0 ]; then echo "installer.sh: all checks passed"; else echo "installer.sh: FAILURES above" >&2; fi
exit "$fail"
