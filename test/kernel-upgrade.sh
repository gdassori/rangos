#!/bin/sh
# T02.18 end-to-end (finding F81): on an installed disk another version of linux-lts gives a
# new boot image without any further command, and a rebuild that fails leaves the one there
# was. T02.14 uses the same disk, with the signing hook of D02.9 as built (T09.13),
# not a second hook: both images verify against the installed machine's certificate,
# missing signing material refuses publication, and package removal runs the hook.
#
# The second version is a real one: linux-lts of the Alpine branch before the recipe's
# (v3.24 when the recipe says v3.25), signed with the same keys, taken from its repository.
# It is older, so the disk goes back to it first and is then upgraded from it.
#
#   1. test/mkinstalled.sh builds a disk through `installer run`, with amd-ucode (the
#      smallest microcode package) and DOAS=1 (a test-only rule: the logged-in user can look
#      at what only root can read, and fill the ESP);
#   2. boot 1, the kernel the installer put there: what the installer left; then the world
#      file asks for the other version and the user runs `rang apply`;
#   3. boot 2, the other version: it runs, modules load. `apk upgrade` with no room on the
#      ESP, and an initramfs without what opens the root: refused, with the image, the one
#      before it and the modules of the running kernel as they were. The same holds
#      when the disposable guest's signing key is temporarily absent;
#   4. boot 3, the entry of the older image, chosen in loader.conf: the first kernel again,
#      with modules that no installed package holds any more. `apk upgrade`, which works. Then
#      the boot image is taken away, as if the power went between the two renames;
#   5. boot 4: the boot loader starts the older image by itself. The kernel is removed: the
#      image stays.
#
# Secrets (F30) are only ever in mode-600 files under out/test; values inside the guest are
# printed as distinct tags, each on its own line, and matched as whole lines (F29).
set -eu
[ $# -eq 0 ] || { echo "usage: $0" >&2; exit 2; }
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
. "$TESTDIR/common.sh"

fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
check() { desc=$1; shift; if "$@"; then ok "$desc"; else bad "$desc"; fi; }
line() { printf '%s\n' "$1" | grep -qxF -- "$2"; }
has() { case "$1" in *"$2"*) return 0 ;; *) return 1 ;; esac; }
# all <text> <whole line>...: every one of the lines is there.
all() { a_text=$1; shift; for a_line in "$@"; do line "$a_text" "$a_line" || return 1; done; }
# tagval <text> <TAG>: what follows "TAG: " on its last line.
tagval() { printf '%s\n' "$1" | sed -n "s/^$2: //p" | tail -n1; }
# A missing or unreadable image must not make an empty digest a passing comparison.
digest() { printf '%s\n' "$1" | grep -Eq '^[0-9a-f]{64}$'; }

mkdir -p "$ROOT/out/test"
img="$ROOT/out/test/kernel-upgrade-disk.img"
passf="$ROOT/out/test/kernel-upgrade.pass"
userpassf="$ROOT/out/test/kernel-upgrade.userpass"
patterns="$ROOT/out/test/kernel-upgrade.patterns"
cleanup() { rm -f "$img" "$passf" "$userpassf" "$patterns"; }
trap cleanup EXIT
cleanup

minor=${ALPINE_BRANCH#v3.}
case $minor in '' | *[!0-9]*) echo "kernel-upgrade.sh: no branch before $ALPINE_BRANCH" >&2; exit 1 ;; esac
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

# --- 1. the installed disk. Room for two kernels, their packages and what is made of them. ---
# Read the actual installed guest's efivars while still in the same disposable
# OVMF session that registered the entry, and remove only that test entry.
# The later disk-only boot has no live medium or named entry.
entry_check=$(cat <<'CHECK'
ev=/mnt/sys/firmware/efi/efivars
mounted_here=no
if ! mountpoint -q "$ev"; then mount -t efivarfs efivarfs "$ev"; mounted_here=yes; fi
# Use the product's exact partition-qualified matcher, not a second parser.
# The label is from the booted medium, not Alpine's os-release in the target.
sed -n '/^esp_partuuid() {$/,/^}$/p; /^boot_entries_for_esp() {$/,/^}$/p' /usr/sbin/installer > /tmp/test-boot-entry
. /tmp/test-boot-entry
guid=$(esp_partuuid /dev/vda)
[ -n "$guid" ] || { echo "FAIL - no valid GPT ESP GUID"; exit 1; }
entries=$(chroot /mnt efibootmgr -v)
printf '%s\n' "$entries"
entry=$(printf '%s\n' "$entries" | boot_entries_for_esp "$guid" "$NAME")
if [ "$(printf '%s\n' "$entry" | grep -cE '^[0-9A-Fa-f]{4}$')" -ne 1 ]; then
	echo "FAIL - expected one named canonical entry on the fixture ESP"; exit 1
fi
echo "T02.7: one named canonical UEFI entry"
chroot /mnt efibootmgr -b "$entry" -B >/dev/null
remaining=$(chroot /mnt efibootmgr -v)
if printf '%s\n' "$remaining" | grep -q "^Boot$entry"; then
	echo "FAIL - deleted fixture entry still present"; exit 1
fi
if [ "$mounted_here" = yes ]; then umount "$ev"; fi
rm -f /tmp/test-boot-entry
echo "T02.7: test entry deleted"
CHECK
)
set +e
build=$(DISK_SETUP="$entry_check" DOAS=1 SIZE_MIB=2560 PACKAGES_EXTRA=amd-ucode USERPASS_OUT="$userpassf" "$TESTDIR/mkinstalled.sh" "$img" "$passf" 2>&1)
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
	check "installer registered one canonical entry; the disposable VM test deleted it" all "$build" "T02.7: one named canonical UEFI entry" "T02.7: test entry deleted"
else
	bad "a disk is installed through the installer"
	echo "kernel-upgrade.sh: no installed disk, nothing to test" >&2
	exit 1
fi

export PASSPHRASE_FILE=$passf LOGIN_USER=$DEFAULT_USER LOGIN_PASS_FILE=$userpassf NET=1
export CMD_TIMEOUT=${CMD_TIMEOUT:-300}

# boot <guest script>: boots the disk alone and runs it as the user; $out is what it printed.
boot() {
	# How far it came is read from its lines, not from its status.
	out=$(qemu_py "$img" diskboot "$1") || true
	# common.sh's trap took the place of the one above.
	trap cleanup EXIT
	scan "$out"
	printf '%s\n' "$out"
}

# What the root blocks of every boot read (written once, on the disk, outside /etc).
#   facts <TAG>     the running kernel, the versions in the two images, their sums, whether
#                   the new image's half-written file is left, the versions with modules;
#   mod <TAG> <m>   whether the module <m> loads into the running kernel.
lib=$(cat <<'LIB'
E=/boot/efi/Alpine/linux-lts.efi
export HOME=/root GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
# SB_DIR is set by the harness from the recipe before this library.
g() { /usr/bin/git -C /etc "$@"; }
section() { objcopy -O binary --only-section="$1" "$2" /tmp/section 2>/dev/null && cat /tmp/section; rm -f /tmp/section; }
sum() { if [ -e "$1" ]; then sha256sum < "$1" | cut -d' ' -f1; else echo none; fi; }
facts() {
	echo "$1-RUNNING: $(uname -r)"
	echo "$1-IMAGE: $(section .uname $E | tr -d '\000\n')"
	echo "$1-BEFORE: $(if [ -e $E.bak ]; then section .uname $E.bak | tr -d '\000\n'; else echo none; fi)"
	echo "$1-SUM: $(sum $E)"
	echo "$1-SUM-BEFORE: $(sum $E.bak)"
	echo "$1-FILES: $(ls /boot/efi/Alpine | tr '\n' ' ')"
	echo "$1-MODULES: $(for d in /lib/modules/*; do [ ! -s "$d/modules.dep" ] || echo "${d##*/}"; done | LC_ALL=C sort | tr '\n' ' ')"
	echo "$1-PACKAGE: $(apk list -I linux-lts 2>/dev/null | cut -d' ' -f1)"
	if sbverify --cert "$SB_DIR/db.crt" "$E" >/dev/null 2>&1; then echo "$1-SIGNATURE: verified"; else echo "$1-SIGNATURE: failed"; fi
	if [ -e "$E.bak" ]; then
		if sbverify --cert "$SB_DIR/db.crt" "$E.bak" >/dev/null 2>&1; then echo "$1-BEFORE-SIGNATURE: verified"; else echo "$1-BEFORE-SIGNATURE: failed"; fi
	fi
}
mod() { modprobe "$2" 2>&1; if grep -q "^$2 " /proc/modules; then echo "$1: $2 loaded"; else echo "$1: $2 not loaded"; fi; }
# image_like_conf <TAG>: the image holds the command line of the one file and the word that
# boot-image adds to it (os.unlock=ask, D08.1), and starts its
# initrd with the microcode, whole, before the initramfs.
image_like_conf() {
	grep '^[^#]' /etc/kernel/cmdline > /tmp/line
	if [ "$(wc -l < /tmp/line)" = 1 ] && [ "$(section .cmdline $E | tr -d '\000\n' | sed 's/ *$//')" = "$(cat /tmp/line) os.unlock=ask" ]; then echo "$1-CMDLINE: that of /etc/kernel/cmdline"; else echo "$1-CMDLINE: another one"; fi
	size=$(stat -c %s /boot/amd-ucode.img)
	section .initrd $E > /tmp/initrd
	if [ "$size" -gt 0 ] && head -c "$size" /tmp/initrd | cmp -s - /boot/amd-ucode.img && tail -c +$((size + 1)) /tmp/initrd | gzip -t; then echo "$1-MICROCODE: first"; else echo "$1-MICROCODE: not first"; fi
	mkdir -p /tmp/initramfs
	(cd /tmp/initramfs && tail -c +$((size + 1)) /tmp/initrd | gzip -dc | cpio -id etc/mdev.conf) 2>/dev/null
	# F107: a rule without "!" lets mdev take away a node that by then is another device's.
	if cmp -s /tmp/initramfs/etc/mdev.conf /etc/mkinitfs/mdev.conf && ! grep -v '^#' /tmp/initramfs/etc/mdev.conf | grep -qvE '0660 !( |$)'; then echo "$1-MDEV: leaves the nodes to the kernel"; else echo "$1-MDEV: makes and removes nodes"; fi
	rm -rf /tmp/initrd /tmp/line /tmp/initramfs
}
# login <TAG>: what the first console did in this boot (T08.1).
login() {
	i=0; until [ -s /run/os-greetd/greetd.toml ] || [ "$i" -ge 30 ]; do i=$((i + 1)); sleep 1; done
	echo "$1-LOGIN: $(sed -n '2s/^# //p' /run/os-greetd/greetd.toml)"
}
LIB
)
# The user's part of every boot: an address first.
net=$(cat <<'NET'
i=0
until ip -4 addr show eth0 2>/dev/null | grep -q 'inet ' || [ "$i" -ge 30 ]; do i=$((i + 1)); sleep 1; done
echo "NET: $(ip -4 addr show eth0 2>/dev/null | grep -c 'inet ')"
NET
)

# --- 2. boot 1. ---
boot "$net
$(cat <<GUEST
doas sh -s <<'ROOTSH'
cat > /root/lib.sh <<'LIBFILE'
SB_DIR=/etc/$PRODUCT_ID/secrets
$lib
LIBFILE
older_repo=$older_repo
GUEST
)
$(cat <<'GUEST'
. /root/lib.sh
facts FIRST
a=/boot/efi/EFI/BOOT/BOOTX64.EFI
b=/boot/efi/EFI/systemd/systemd-bootx64.efi
if cmp -s "$a" "$b" && sbverify --cert "$SB_DIR/db.crt" "$a" >/dev/null 2>&1 &&
   sbverify --cert "$SB_DIR/db.crt" "$b" >/dev/null 2>&1 &&
   grep -qx 'editor no' /boot/efi/loader/loader.conf; then
	echo "FIRST-LOADER: verified identical paths, editor disabled"
else
	echo "FIRST-LOADER: failed"
fi
# No private material or certificate prints here. The exact secret paths are separately
# checked in the install commit and in the root-owned directory.
echo "FIRST-SB-DIR: $(stat -c '%a %U:%G' "${SB_DIR%/*}") $(stat -c '%a %U:%G' "$SB_DIR")"
for role in PK KEK db; do
	if [ -s "$SB_DIR/$role.key" ] && [ -s "$SB_DIR/$role.crt" ]; then
		echo "FIRST-SB-$role: $(stat -c '%a %U:%G' "$SB_DIR/$role.key") $(stat -c '%a %U:%G' "$SB_DIR/$role.crt")"
	else echo "FIRST-SB-$role: missing"; fi
done
echo "FIRST-SB-TRACKED: $(g ls-files "${SB_DIR#/etc/}")"
echo "FIRST-SB-IGNORED: $(if g check-ignore -q "${SB_DIR#/etc/}/db.key"; then echo yes; else echo no; fi)"
missing=
for word in lockdown=integrity init_on_alloc=1 slab_nomerge page_alloc.shuffle=1 vsyscall=none randomize_kstack_offset=on; do
	case " $(grep '^[^#]' /etc/kernel/cmdline) " in *" $word "*) ;; *) missing="$missing $word" ;; esac
done
echo "FIRST-HARDENED: ${missing:-yes}"
image_like_conf FIRST
if [ "$(sed 's/ *$//' /proc/cmdline)" = "$(grep '^[^#]' /etc/kernel/cmdline) os.unlock=ask" ]; then echo "FIRST-PROC-CMDLINE: that of /etc/kernel/cmdline"; else echo "FIRST-PROC-CMDLINE: another one"; fi
echo "FIRST-CMDLINE-FILES: $(find /etc -path /etc/.git -prune -o -type f -exec grep -l 'cryptroot=' {} + | tr '\n' ' ')"
echo "FIRST-HOOK: $(readlink -f /etc/kernel-hooks.d/50-boot-image.hook) $(stat -Lc '%a %U:%G' /etc/kernel-hooks.d/50-boot-image.hook)"
echo "FIRST-TRACKED: $(g ls-files kernel kernel-hooks.d/50-boot-image.hook | tr '\n' ' ')"
echo "FIRST-ETC: $(g status --porcelain --untracked-files=all | tr '\n' ' ')"
# T08.2: the one test of an installed disk that has a network card and does nothing before this.
i=0
until [ "$(cat /run/os/net.state 2>/dev/null)" = "eth0 up" ] || [ "$i" -ge 10 ]; do i=$((i + 1)); sleep 1; done
echo "FIRST-NETSTATE: $(cat /run/os/net.state) $(rc-service os-netstate status 2>&1 | sed 's/.*status: //')"
echo "FIRST-STATUS: $(/usr/libexec/os/os-status | sed 's/[0-2][0-9]:[0-5][0-9]$/HH:MM/')"
# The start of a process, in ticks since the start of the machine.
since() { cut -d' ' -f22 "/proc/$(pidof "$1" | awk '{ print $NF }')/stat"; }
if [ "$(since os-netstate)" -le "$(since greetd)" ]; then echo "FIRST-ORDER: os-netstate, greetd"; else echo "FIRST-ORDER: greetd, os-netstate"; fi
echo "FIRST-OLD-INITRAMFS: $(ls /boot/initramfs* 2>/dev/null | wc -l)"

# The other version: its repository, and the world file asks for it. Packages are kept, so
# that each kernel is downloaded once. Recorded by hand; what follows is not.
mkdir -p /var/cache/apk && ln -s /var/cache/apk /etc/apk/cache
echo "$older_repo" >> /etc/apk/repositories
apk update >/dev/null 2>&1; echo "UPDATE-RC: $?"
here=$(apk list -I linux-lts 2>/dev/null | cut -d' ' -f1)
other=$(apk list -a linux-lts 2>/dev/null | cut -d' ' -f1 | grep -vxF "$here" | head -n1)
other=${other#linux-lts-}
echo "$other" > /root/other
echo "OTHER: $other"
sed -i "s/^linux-lts\$/linux-lts=$other/" /etc/apk/world
g add -A && g commit -q -m 'test: scaffolding, and the other kernel in the world file'; echo "COMMIT-RC: $?"
ROOTSH
echo "ROOT-RC: $?"

# As the user, and no other command after it.
rang apply 2>&1; echo "APPLY-RC: $?"

doas sh -s <<'ROOTSH'
. /root/lib.sh
facts APPLY
image_like_conf APPLY
echo "APPLY-ETC: $(g status --porcelain --untracked-files=all | tr '\n' ' ')"
mod APPLY-MOD dummy
sync
ROOTSH
GUEST
)"
first=$out
v1=$(tagval "$first" FIRST-RUNNING)
s1=$(tagval "$first" FIRST-SUM)
other=$(tagval "$first" OTHER)
v2="${other%-r*}-${other##*-r}-lts"
check "boot 1: the installed disk boots the kernel the installer put in the image: $v1" \
	all "$first" "NET: 1" "ROOT-RC: 0" "FIRST-IMAGE: $v1" "FIRST-MODULES: $v1 "
check "boot 1: the status line of an installed system has its network, from a service that starts before the login (T08.2)" \
	all "$first" "FIRST-NETSTATE: eth0 up started" "FIRST-STATUS: agent:off  net:eth  bat:n/a  HH:MM" "FIRST-ORDER: os-netstate, greetd"
check "boot 1: no older image yet" all "$first" "FIRST-BEFORE: none" "FIRST-FILES: linux-lts.efi "
check "the kernel command line the installer wrote is in one file, /etc/kernel/cmdline: in the image and in /proc/cmdline as there" \
	all "$first" "FIRST-CMDLINE: that of /etc/kernel/cmdline" "FIRST-PROC-CMDLINE: that of /etc/kernel/cmdline" "FIRST-CMDLINE-FILES: /etc/kernel/cmdline "
check "T09.13: the machine keys are root-only, present, excluded from /etc history and the first UKI is signed" \
	all "$first" "FIRST-SB-DIR: 755 root:root 700 root:root" "FIRST-SB-PK: 600 root:root 600 root:root" \
	"FIRST-SB-KEK: 600 root:root 600 root:root" "FIRST-SB-db: 600 root:root 600 root:root" \
	"FIRST-SB-TRACKED: " "FIRST-SB-IGNORED: yes" "FIRST-SIGNATURE: verified" "FIRST-HARDENED: yes"
check "T02.7: disk-only fallback boot succeeded and both installed loader paths verify" line "$first" "FIRST-LOADER: verified identical paths, editor disabled"
check "the image of the installer has the microcode first" line "$first" "FIRST-MICROCODE: first"
check "in its initramfs mdev leaves the nodes in /dev to the kernel (F107)" line "$first" "FIRST-MDEV: leaves the nodes to the kernel"
check "what makes the image hangs on the package: a link of /etc/kernel-hooks.d, root's; no second initramfs in /boot" \
	all "$first" "FIRST-HOOK: /usr/libexec/os/boot-image 755 root:root" "FIRST-OLD-INITRAMFS: 0"
check "the link and the command line are in the install commit; /etc is clean (but for the test's own two files)" \
	all "$first" "FIRST-TRACKED: kernel-hooks.d/50-boot-image.hook kernel/cmdline " "FIRST-ETC: ?? doas.d/20-wheel.conf ?? local.d/report.start "
check "there is another real version of linux-lts ($older_repo): $other" [ -n "$other" ] && [ "$v2" != "$v1" ]
check "rang apply replaces linux-lts by it" all "$first" "COMMIT-RC: 0" "APPLY-RC: 0" "APPLY-PACKAGE: linux-lts-$other"
check "Done-check: replacing linux-lts gives a new boot image without any further command: $v1 -> $v2" \
	all "$first" "APPLY-IMAGE: $v2"
check "T09.13: after the real kernel package replacement both current and previous UKIs verify under the same machine db cert" \
	all "$first" "APPLY-SIGNATURE: verified" "APPLY-BEFORE-SIGNATURE: verified"
check "Done-check: the image before it is kept beside it, the same bytes" \
	eval 'digest "$s1" && all "$first" "APPLY-BEFORE: $v1" "APPLY-SUM-BEFORE: $s1" "APPLY-FILES: linux-lts.efi linux-lts.efi.bak "'
check "Done-check: the processor's microcode is still first in the image" line "$first" "APPLY-MICROCODE: first"
check "and mdev leaves the nodes to the kernel in the new one too (F107)" line "$first" "APPLY-MDEV: leaves the nodes to the kernel"
check "Done-check: the kernel command line is the one the installer wrote" line "$first" "APPLY-CMDLINE: that of /etc/kernel/cmdline"
both=$(printf '%s\n' "$v1" "$v2" | LC_ALL=C sort | tr '\n' ' ')
check "the running kernel keeps its modules after its package is gone" all "$first" "APPLY-MODULES: $both" "APPLY-MOD: dummy loaded"
check "the rebuild leaves /etc as rang apply recorded it" line "$first" "APPLY-ETC: "

# --- 3. boot 2. ---
boot "$net
$(cat <<'GUEST'
doas sh -s <<'ROOTSH'
. /root/lib.sh
other=$(cat /root/other)
facts SECOND
login SECOND
mod SECOND-MOD dummy
echo "SECOND-ESP: $(awk '$2=="/boot/efi" {print $3}' /proc/mounts)"

# No room: the new image does not fit in what is left of the ESP.
sed -i 's/^linux-lts=.*/linux-lts/' /etc/apk/world
free=$(df -k /boot/efi | awk 'END { print int($(NF - 2) / 1024) }')
dd if=/dev/zero of=/boot/efi/filler bs=1M count=$((free - 20)) 2>/dev/null; sync
apk upgrade > /tmp/log 2>&1; echo "FULL-RC: $?"
sed 's/^/FULL-LOG: /' /tmp/log
facts FULL
mod FULL-MOD tun
rm /boot/efi/filler

# A broken initramfs: mkinitfs ends well, and what it made cannot open the root.
sed -i 's/cryptsetup //' /etc/mkinitfs/mkinitfs.conf
apk fix linux-lts > /tmp/log 2>&1; echo "BROKEN-RC: $?"
sed 's/^/BROKEN-LOG: /' /tmp/log
facts BROKEN
g checkout -q -- mkinitfs/mkinitfs.conf
# And one that ends in the middle.
cp /sbin/mkinitfs /root/mkinitfs
printf '#!/bin/sh\n/root/mkinitfs "$@" && truncate -s 3000000 /tmp/boot-image.*/initramfs\n' > /tmp/short
chmod 755 /tmp/short && mount --bind /tmp/short /sbin/mkinitfs
/usr/libexec/os/boot-image > /tmp/log 2>&1; echo "SHORT-RC: $?"
sed 's/^/SHORT-LOG: /' /tmp/log
umount /sbin/mkinitfs
facts SHORT

# T02.14: temporarily move only the signing key generated by this disposable
# install, within its root-only directory. The certificate stays for sbverify.
# Restore the key on every normal/error exit of the subshell, without printing it.
(
	set -e
	hold=$(mktemp -d "$SB_DIR/.kernel-upgrade.XXXXXX")
	restore_db() {
		if [ -e "$hold/db.key" ]; then mv "$hold/db.key" "$SB_DIR/db.key" || exit 1; fi
		rmdir "$hold"
	}
	trap restore_db EXIT
	trap 'exit 1' HUP INT TERM
	mv "$SB_DIR/db.key" "$hold/db.key"
	[ ! -e "$SB_DIR/db.key" ] && [ -s "$hold/db.key" ] && [ -s "$SB_DIR/db.crt" ] || exit 1
	if /usr/libexec/os/boot-image > /tmp/log 2>&1; then rc=0; else rc=$?; fi
	echo "NO-DB-RC: $rc"
	sed 's/^/NO-DB-LOG: /' /tmp/log
	facts NO-DB
	# The real apk trigger reports a hook error, even if apk itself returns 0.
	if apk fix linux-lts > /tmp/log 2>&1; then rc=0; else rc=$?; fi
	echo "NO-DB-APK-RC: $rc"
	sed 's/^/NO-DB-APK-LOG: /' /tmp/log
	facts NO-DB-APK
)
if [ "$?" -ne 0 ] || [ ! -s "$SB_DIR/db.key" ]; then echo "NO-DB-RESTORE: failed"; exit 1; fi
echo "NO-DB-RESTORE: yes"

# Back to the version of the image: made again for the same kernel, it does not push the
# older one out. Then the boot loader is told to start the older one.
sed -i "s/^linux-lts\$/linux-lts=$other/" /etc/apk/world
apk add > /tmp/log 2>&1; echo "AGAIN-RC: $?"
facts AGAIN
sed -i 's/^default \(.*\)\.conf$/default \1-previous.conf/' /boot/efi/loader/loader.conf
grep '^default' /boot/efi/loader/loader.conf
sync
ROOTSH
echo "ROOT-RC: $?"
GUEST
)"
second=$out
s2=$(tagval "$second" SECOND-SUM)
untouched() { digest "$s1" && digest "$s2" && all "$second" "$1-IMAGE: $v2" "$1-SUM: $s2" "$1-BEFORE: $v1" "$1-SUM-BEFORE: $s1" "$1-FILES: linux-lts.efi linux-lts.efi.bak "; }
s_apply=$(tagval "$first" APPLY-SUM)
check "T02.14: first replacement differs from the original and the next boot has exactly its bytes" \
	eval 'digest "$s_apply" && [ "$s_apply" != "$s1" ] && [ "$s_apply" = "$s2" ]'
check "Done-check: the new image boots, uname -r is the new version: $v2" all "$second" "ROOT-RC: 0" "SECOND-RUNNING: $v2"
check "Done-check: modules load, by hand and at boot (network, ESP)" all "$second" "SECOND-MOD: dummy loaded" "NET: 1" "SECOND-ESP: vfat"
alone() { tagval "$1" "$2-LOGIN" | grep -q ' is logged in: the root (LUKS2, .*) was opened by the boot image, which has no other way than the passphrase$'; }
check "T08.1: with the image of the upgrade the first console logs in by itself" alone "$second" SECOND
check "no space on the ESP: apk upgrade replaced the package" line "$second" "FULL-PACKAGE: linux-lts-${v1%-*-lts}-r$(echo "$v1" | sed 's/.*-\([0-9]*\)-lts$/\1/')"
check "Done-check: a rebuild that fails, no space on the ESP: the image that worked is as it was, and the one before it" untouched FULL
if has "$second" "boot-image: ERROR: cannot write the image to /boot/efi" && has "$second" "kernel-hooks: ERROR: hook 50-boot-image.hook failed" &&
	has "$second" "the boot image was NOT replaced: this machine still starts with the image it had, of kernel $v2"; then
	ok "Done-check: no space on the ESP: the command says so"
else
	bad "Done-check: no space on the ESP: the command says so"
fi
echo "note - apk itself ended with status $(tagval "$second" FULL-RC): kernel-hooks never fails a transaction"
check "no space on the ESP: the running kernel, whose package is gone, still loads modules" line "$second" "FULL-MOD: tun loaded"
check "Done-check: a rebuild that fails, an initramfs that cannot open the root: the image that worked is as it was" untouched BROKEN
check "Done-check: a broken initramfs: the command says so" has "$second" "boot-image: ERROR: the initramfs of kernel $v1 lacks: cryptsetup dm-crypt"
check "an initramfs that ends in the middle: refused, the image is as it was" untouched SHORT
check "an initramfs that ends in the middle: said, status 1" eval 'line "$second" "SHORT-RC: 1" && has "$second" "SHORT-LOG: boot-image: ERROR: the initramfs of kernel $v1 is damaged"'
check "T02.14: missing machine db key: the real hook refuses, with its own status 1" \
	eval 'line "$second" "NO-DB-RC: 1" && has "$second" "NO-DB-LOG: boot-image: ERROR: no machine db signing material"'
check "T02.14: missing key through apk fix: the kernel-hooks trigger reports the refusal" \
	eval 'has "$second" "NO-DB-APK-LOG: * kernel-hooks: ERROR: hook 50-boot-image.hook failed" && has "$second" "NO-DB-APK-LOG: * boot-image: ERROR: no machine db signing material"'
check "T02.14: both missing-key attempts preserve the full SHA-256, layout and signatures of both images" \
	eval 'untouched NO-DB && untouched NO-DB-APK && all "$second" "NO-DB-SIGNATURE: verified" "NO-DB-BEFORE-SIGNATURE: verified" "NO-DB-APK-SIGNATURE: verified" "NO-DB-APK-BEFORE-SIGNATURE: verified"'
check "made again for the kernel it has, the image does not push the older kernel out" \
	all "$second" "AGAIN-RC: 0" "AGAIN-IMAGE: $v2" "AGAIN-BEFORE: $v1" "AGAIN-SUM-BEFORE: $s1"
check "T02.14: key restored and subsequent rebuild verifies both images" \
	all "$second" "NO-DB-RESTORE: yes" "AGAIN-SIGNATURE: verified" "AGAIN-BEFORE-SIGNATURE: verified"

# --- 4. boot 3. ---
boot "$net
$(cat <<'GUEST'
doas sh -s <<'ROOTSH'
. /root/lib.sh
facts THIRD
login THIRD
mod THIRD-MOD dummy
echo "THIRD-ESP: $(awk '$2=="/boot/efi" {print $3}' /proc/mounts)"
sed -i 's/^default \(.*\)-previous\.conf$/default \1.conf/' /boot/efi/loader/loader.conf
sed -i 's/^linux-lts=.*/linux-lts/' /etc/apk/world
apk upgrade > /tmp/log 2>&1; echo "UPGRADE-RC: $?"
sed 's/^/UPGRADE-LOG: /' /tmp/log
facts UPGRADE
image_like_conf UPGRADE
echo "UPGRADE-KEPT: $(ls /var/lib/boot-image/modules | wc -l)"
# The state between the two renames.
mv $E /boot/efi/taken-away; sync
ROOTSH
echo "ROOT-RC: $?"
GUEST
)"
third=$out
check "Done-check: the image before it can be booted, by its entry of the boot loader: $v1" all "$third" "ROOT-RC: 0" "THIRD-RUNNING: $v1" "THIRD-PACKAGE: linux-lts-$other"
check "T08.1: with the image before it too, which has the word of its own build" alone "$third" THIRD
check "the older image has its modules, which no installed package holds (network, ESP, by hand)" all "$third" "NET: 1" "THIRD-ESP: vfat" "THIRD-MOD: dummy loaded"
check "apk upgrade to the newer version gives its image, and keeps the one before: $v2 -> $v1" \
	all "$third" "UPGRADE-RC: 0" "UPGRADE-IMAGE: $v1" "UPGRADE-BEFORE: $v2" "UPGRADE-MICROCODE: first" "UPGRADE-CMDLINE: that of /etc/kernel/cmdline"
check "T09.13: a second real kernel upgrade keeps both signatures valid" \
	all "$third" "UPGRADE-SIGNATURE: verified" "UPGRADE-BEFORE-SIGNATURE: verified"
s_again=$(tagval "$second" AGAIN-SUM)
s_upgrade=$(tagval "$third" UPGRADE-SUM)
check "T02.14: second replacement keeps precisely the image that was there, with a different current image" \
	eval 'digest "$s_again" && digest "$s_upgrade" && [ "$s_upgrade" != "$s_again" ] && line "$third" "UPGRADE-SUM-BEFORE: $s_again"'
check "the modules of two kernels are kept, not of more" line "$third" "UPGRADE-KEPT: 2"

# --- 5. boot 4. ---
boot "$net
$(cat <<'GUEST'
doas sh -s <<'ROOTSH'
. /root/lib.sh
facts FOURTH
mv /boot/efi/taken-away $E
apk del linux-lts > /tmp/log 2>&1; echo "DEL-RC: $?"
sed 's/^/DEL-LOG: /' /tmp/log
facts DEL
ROOTSH
echo "ROOT-RC: $?"
GUEST
)"
fourth=$out
check "interrupted between the two renames, the boot loader starts the older image by itself: $v2" \
	all "$fourth" "ROOT-RC: 0" "FOURTH-RUNNING: $v2" "FOURTH-FILES: linux-lts.efi.bak "
check "linux-lts removed: the image stays, with the modules of its kernel" \
	all "$fourth" "DEL-PACKAGE: " "DEL-IMAGE: $v1" "DEL-BEFORE: $v2" "DEL-MODULES: $both"
check "T02.14: apk del returns 0, executes the removal hook and reports no hook error" \
	eval 'line "$fourth" "DEL-RC: 0" && has "$fourth" "DEL-LOG: * kernel-hooks: executing hook 50-boot-image.hook" && has "$fourth" "DEL-LOG: * boot-image: linux-lts is not installed any more; the boot image stays as it is" && ! has "$fourth" "DEL-LOG: * kernel-hooks: ERROR:"'
check "T02.14: removal retains both exact signed images" \
	eval 'digest "$s_upgrade" && digest "$s_again" && all "$fourth" "DEL-SUM: $s_upgrade" "DEL-SUM-BEFORE: $s_again" "DEL-SIGNATURE: verified" "DEL-BEFORE-SIGNATURE: verified" "DEL-FILES: linux-lts.efi linux-lts.efi.bak "'

if [ "$fail" -eq 0 ]; then echo "kernel-upgrade.sh: all checks passed"; else echo "kernel-upgrade.sh: FAILURES above" >&2; fi
exit "$fail"
