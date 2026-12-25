#!/bin/sh
# T11.1 end-to-end: the installer CLI (overlay/usr/sbin/installer) does a classic install
# onto a disk and the result boots. Boots out/$PRODUCT_ID.efi (build it first) with a blank,
# sparse EXTRA_DISK raw image attached (NET=1: `installer run` needs the network for `apk`);
# per common.sh that disk is /dev/vda, and the booted image's own ESP becomes /dev/vdb (the
# "boot medium" used below).
# Each numbered check is its own test/run.sh (or qemu_py) call - a fresh VM boot - except
# where the disk's own persisted state is exactly what is under test; nothing else persists
# in the guest between calls.
set -eu
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
. "$TESTDIR/common.sh"

fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
has() { case "$1" in *"$2"*) return 0 ;; *) return 1 ;; esac; }

img="$ROOT/out/test/installer-disk.img"
mkdir -p "$ROOT/out/test"
rm -f "$img"
# ESP 512 MiB + root; same package set as test/mkinstalled.sh's plain (non-DESKTOP) disk.
dd if=/dev/zero of="$img" bs=1M count=0 seek=1280 2>/dev/null
cleanup() { rm -f "$img"; }
trap cleanup EXIT

export EXTRA_DISK=$img
export NET=1
export CMD_TIMEOUT=${CMD_TIMEOUT:-600}

PASS=$(head -c 32 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 24)
USERPASS=$(head -c 32 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 24)
[ -n "$PASS" ] && [ -n "$USERPASS" ] || { echo "could not generate test secrets" >&2; exit 1; }
TESTUSER=testuser

sum_first_mib() { dd if="$img" bs=1M count=1 2>/dev/null | sha256sum | cut -d' ' -f1; }

# --- 1. plan --dry-run: prints the erase list and the layout; lsblk of /dev/vda is
# byte-identical before and after, within one boot (lsblk's own output can vary slot to
# slot, not run to run of the same kernel/disk). ---
out1=$("$TESTDIR/run.sh" "lsblk /dev/vda > /tmp/before.txt
/usr/sbin/installer plan --disk /dev/vda --dry-run; echo RC=\$?
lsblk /dev/vda > /tmp/after.txt
echo ---PLAN-OUTPUT-ABOVE---
diff /tmp/before.txt /tmp/after.txt; echo DIFF_RC=\$?")
if has "$out1" "RC=0"; then ok "plan --dry-run exits 0"; else bad "plan --dry-run exits 0"; fi
if has "$out1" "erase" && has "$out1" "512 MiB"; then ok "plan prints the erase list and layout"; else bad "plan prints the erase list and layout"; fi
if has "$out1" "DIFF_RC=0"; then ok "plan --dry-run changes nothing (lsblk identical)"; else bad "plan --dry-run changes nothing (lsblk identical)"; fi

before=$(sum_first_mib)

# --- 2. negative: wrong confirm_name refuses before touching the disk. ---
out2=$("$TESTDIR/run.sh" "printf '%s' '$PASS' > /tmp/p
cat > /tmp/a.toml <<A
disk = \"/dev/vda\"
confirm_name = \"not-vda\"
passphrase_file = \"/tmp/p\"
user = \"$TESTUSER\"
user_password_file = \"/tmp/p\"
A
/usr/sbin/installer run --answers /tmp/a.toml; echo RC=\$?")
after2=$(sum_first_mib)
if has "$out2" "confirm_name" && ! has "$out2" "RC=0"; then ok "refuses a wrong confirm_name"; else bad "refuses a wrong confirm_name"; fi
if [ "$before" = "$after2" ]; then ok "wrong confirm_name: disk unchanged"; else bad "wrong confirm_name: disk unchanged"; fi

# --- 3. negative: a missing passphrase_file refuses before touching the disk. ---
out3=$("$TESTDIR/run.sh" "cat > /tmp/a.toml <<A
disk = \"/dev/vda\"
confirm_name = \"vda\"
passphrase_file = \"/tmp/does-not-exist\"
user = \"$TESTUSER\"
user_password_file = \"/tmp/does-not-exist\"
A
/usr/sbin/installer run --answers /tmp/a.toml; echo RC=\$?")
after3=$(sum_first_mib)
if has "$out3" "passphrase_file" && ! has "$out3" "RC=0"; then ok "refuses a missing passphrase_file"; else bad "refuses a missing passphrase_file"; fi
if [ "$before" = "$after3" ]; then ok "missing passphrase_file: disk unchanged"; else bad "missing passphrase_file: disk unchanged"; fi

# --- 4. negative: targeting the boot medium (/dev/vdb, the booted image's own ESP) refuses
# - os-data-init's own check (T04.12), reached through installer run. ---
out4=$("$TESTDIR/run.sh" "printf '%s' '$PASS' > /tmp/p
cat > /tmp/a.toml <<A
disk = \"/dev/vdb\"
confirm_name = \"vdb\"
passphrase_file = \"/tmp/p\"
user = \"$TESTUSER\"
user_password_file = \"/tmp/p\"
A
/usr/sbin/installer run --answers /tmp/a.toml; echo RC=\$?")
if has "$out4" "boot medium" && ! has "$out4" "RC=0"; then ok "refuses the boot medium"; else bad "refuses the boot medium"; fi

# --- 5. the real install, plus (same boot, same run.sh call) a test-only marker: once
# installer run leaves a genuinely bootable disk on EXTRA_DISK, booting the live image a
# second time risks OVMF picking the installed disk's own boot loader instead (two valid
# ESPs); everything below must stay inside this one boot, never a later one. The marker
# itself (never installer's own job, same as test/mkinstalled.sh's report.start): qemu.py's
# diskboot mode (T02.15) waits for a ROOT-READY line on the console before it will even
# look for a login prompt, so re-open what installer run just closed and add it. ---
out5=$("$TESTDIR/run.sh" "printf '%s' '$PASS' > /tmp/pass
printf '%s' '$USERPASS' > /tmp/userpass
cat > /tmp/a.toml <<A
disk = \"/dev/vda\"
confirm_name = \"vda\"
passphrase_file = \"/tmp/pass\"
hostname = \"installer-test\"
user = \"$TESTUSER\"
user_password_file = \"/tmp/userpass\"
A
/usr/sbin/installer run --answers /tmp/a.toml; echo RC=\$?
cryptsetup luksOpen --key-file /tmp/pass /dev/vda2 root
mount /dev/mapper/root /mnt
cat > /mnt/etc/local.d/report.start <<'REPORT'
#!/bin/sh
# Test scaffolding only (T02.15), not part of Rang OS: never installed by the real installer.
awk '\$2==\"/\" {print \$1, \$3}' /proc/mounts > /dev/console
echo ROOT-READY > /dev/console
REPORT
chmod +x /mnt/etc/local.d/report.start
umount /mnt
cryptsetup luksClose root
echo MARKER_RC=\$?")
echo "$out5"
if has "$out5" "RC=0"; then ok "installer run --answers installs"; else bad "installer run --answers installs"; fi
if has "$out5" "MARKER_RC=0"; then ok "test-only ROOT-READY marker added"; else bad "test-only ROOT-READY marker added"; fi

# --- 6/7. boot the installed disk alone, twice (R19): findmnt / and findmnt /boot/efi come
# from the generated /etc/fstab; the created user can log in (wheel group too). ---
export PASSPHRASE=$PASS
export LOGIN_USER=$TESTUSER
export LOGIN_PASS=$USERPASS
# busybox has no findmnt; /proc/mounts gives the same answer (source, mountpoint, fstype).
cmd='awk '"'"'$2=="/" {print $1, $3}'"'"' /proc/mounts; awk '"'"'$2=="/boot/efi" {print $1, $3}'"'"' /proc/mounts; id'

n=1
while [ "$n" -le 2 ]; do
	set +e
	out=$(qemu_py "$img" diskboot "$cmd")
	rc=$?
	set -e
	echo "$out"
	if [ "$rc" -eq 0 ] && has "$out" "/dev/mapper/root" && has "$out" "ext4"; then
		ok "boot $n: findmnt / is /dev/mapper/root ext4"
	else
		bad "boot $n: findmnt / is /dev/mapper/root ext4"
	fi
	if [ "$rc" -eq 0 ] && has "$out" "/dev/vda1" && has "$out" "vfat"; then
		ok "boot $n: findmnt /boot/efi is the ESP"
	else
		bad "boot $n: findmnt /boot/efi is the ESP"
	fi
	if [ "$rc" -eq 0 ] && has "$out" "wheel"; then
		ok "boot $n: $TESTUSER can log in, member of wheel"
	else
		bad "boot $n: $TESTUSER can log in, member of wheel"
	fi
	n=$((n + 1))
done

if [ "$fail" -eq 0 ]; then echo "installer.sh: all checks passed"; else echo "installer.sh: FAILURES above" >&2; fi
exit "$fail"
