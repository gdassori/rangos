#!/bin/sh
# Usage: test/mkinstalled.sh <out.img> [passphrase-out-file]
# T02.15 test helper (NOT the installer, T11.1): builds a classic installed-system disk
# image, boot-ready for test/boot-disk.sh. One live-image boot (NET=1, a blank EXTRA_DISK):
#   1. os-data-init lays out GPT + ESP + LUKS2 root (T04.12) and leaves it mounted at /mnt;
#   2. the ESP (/dev/vda1) is also mounted at /mnt/boot/efi;
#   3. alpine-base, linux-lts, mkinitfs, cryptsetup, e2fsprogs, systemd-boot (+ efi-mkuki,
#      systemd-efistub for the UKI, + linux-firmware-none: no real hardware here) are
#      installed into /mnt with `apk --root`, verified against the live image's own pinned
#      Alpine keys (checked here against keys/alpine, D09.9);
#   4. mkinitfs.conf gets the `cryptsetup` feature (D02.10) and the initramfs is rebuilt for
#      the installed kernel; an unsigned UKI is built with efi-mkuki at
#      /boot/efi/Alpine/linux-lts.efi - the same path Alpine's own `secureboot-hook` (T02.14)
#      will later write to and sign in place, so that task only adds signing (D02.9);
#      systemd-boot is laid out as the fallback + the one loader entry pointing at it;
#   5. LUKS is closed.
# The passphrase is generated fresh for this run, never committed; written to
# [passphrase-out-file] if given (mode 600), otherwise to <out.img>.pass next to the image.
set -eu
[ $# -ge 1 ] || { echo "usage: $0 <out.img> [passphrase-out-file]" >&2; exit 2; }
out=$1
passout=${2:-$1.pass}
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"

mkdir -p "$(dirname "$out")"
rm -f "$out"
# ESP 512 MiB (D04.12) + root; the target package set is ~180 MiB installed (measured,
# linux-firmware-none - no real hardware to support in a VM), so 1.25 GiB total is ample
# and still well inside the "4 GiB or less, sparse" host budget.
dd if=/dev/zero of="$out" bs=1M count=0 seek=1280 2>/dev/null

PASS=$(head -c 32 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 24)
[ -n "$PASS" ] || { echo "could not generate a test passphrase" >&2; exit 1; }

export EXTRA_DISK=$out
export NET=1
# apk downloads about 120 MB from the Alpine mirror: the default 60 s command timeout is too short
# on a slower link (F22).
export CMD_TIMEOUT=${CMD_TIMEOUT:-600}

# Host-side expected key hashes (D09.9): the guest script below checks its own
# /etc/apk/keys (the live image's alpine-keys package) against these, so a key mismatch
# between the pinned set and what the live image actually shipped is caught here, not
# silently trusted.
keyhashes=$(sha256sum "$ROOT"/keys/alpine/*.rsa.pub | awk '{print $1}' | sort)

# Host-side "<path> <sha256>" pairs for every overlay/ file (D02.15 Done-check: no file of
# overlay/ belongs on the installed root); the guest has no access to the host tree. A path
# that also exists on a plain Alpine install (e.g. /etc/inittab, alpine-base's own) is not by
# itself a leak - only matching *content* is, so the check compares hashes, not just paths.
overlay_hashes=$(cd "$ROOT/overlay" && find . -type f -exec sh -c 'echo "${1#.} $(sha256sum < "$1" | cut -d" " -f1)"' _ {} \; | tr '\n' ';')
noverlay=$(cd "$ROOT/overlay" && find . -type f | wc -l)

script=$(cat <<GUEST
set -e
. /etc/os-release
printf '%s' '$PASS' > /tmp/pass

# --- step 1/2: disk layout + LUKS2 root (T04.12), ESP mounted too ---
/usr/libexec/os/os-data-init --yes --passphrase-file /tmp/pass --target /mnt /dev/vda
mkdir -p /mnt/boot/efi
mount /dev/vda1 /mnt/boot/efi

# --- pinned-key check (D09.9): the live image's own keys vs. keys/alpine, by content hash ---
got=\$(sha256sum /etc/apk/keys/*.rsa.pub 2>/dev/null | awk '{print \$1}' | sort)
want='$keyhashes'
[ "\$got" = "\$want" ] || { echo "mkinstalled: live-image apk keys do not match keys/alpine" >&2; exit 1; }
echo "mkinstalled: apk keys match keys/alpine (\$(echo "\$got" | wc -l) keys)"

# --- step 3: target packages (D02.9 evidence set + efi-mkuki/systemd-efistub for the UKI;
# linux-firmware-none: no hardware to support inside a VM, R02.7 is the real trim) ---
i=0
until apk --root /mnt --initdb --keys-dir /etc/apk/keys --no-cache -X "$ALPINE_MIRROR/$ALPINE_BRANCH/main" -X "$ALPINE_MIRROR/$ALPINE_BRANCH/community" add alpine-base linux-lts linux-firmware-none mkinitfs cryptsetup e2fsprogs systemd-boot efi-mkuki systemd-efistub
do
	i=\$((i + 1))
	[ "\$i" -ge 3 ] && { echo "mkinstalled: apk add into /mnt failed after \$i tries" >&2; exit 1; }
	echo "mkinstalled: apk add into /mnt failed, retrying (F13: transient Alpine CDN DNS)" >&2
	sleep 2
done

KVER=\$(ls /mnt/lib/modules)
[ -n "\$KVER" ] || { echo "mkinstalled: no kernel under /mnt/lib/modules" >&2; exit 1; }

# --- step 4: mkinitfs.conf + fstab, rebuild the initramfs, build the UKI, lay out the loader ---
sed -i 's/^features="/features="cryptsetup /' /mnt/etc/mkinitfs/mkinitfs.conf
grep -c '^features=.*cryptsetup' /mnt/etc/mkinitfs/mkinitfs.conf

# busybox blkid takes no -s/-o (util-linux's blkid does; this is the live medium's own,
# F8-stub-sized busybox): parse its one-line "/dev/x: UUID=\"...\" TYPE=\"...\"" output instead.
uuid_of() { blkid "\$1" | sed -n 's/.*UUID="\([^"]*\)".*/\1/p'; }

# The root fstab entry wants the ext4 filesystem's own UUID (on /dev/mapper/root, still open
# and mounted here), not the UUID of the LUKS container around it (/dev/vda2, used below for
# cryptroot=).
rootuuid=\$(uuid_of /dev/mapper/root)
espuuid=\$(uuid_of /dev/vda1)
cat > /mnt/etc/fstab <<FSTAB
UUID=\$rootuuid	/		ext4	rw,relatime		0 1
UUID=\$espuuid	/boot/efi	vfat	rw,relatime		0 2
FSTAB

mount --bind /dev /mnt/dev
mount -t proc proc /mnt/proc
mount -t sysfs sysfs /mnt/sys
chroot /mnt /sbin/mkinitfs -q "\$KVER"

luksuuid=\$(uuid_of /dev/vda2)
cmdline="console=ttyS0 cryptroot=UUID=\$luksuuid cryptdm=root root=/dev/mapper/root rw"
mkdir -p /mnt/boot/efi/Alpine
chroot /mnt /usr/bin/efi-mkuki -c "\$cmdline" -k "\$KVER" -S /usr/lib/systemd/boot/efi/linuxx64.efi.stub -o /boot/efi/Alpine/linux-lts.efi /boot/vmlinuz-lts /boot/initramfs-lts
umount /mnt/sys /mnt/proc /mnt/dev
[ -s /mnt/boot/efi/Alpine/linux-lts.efi ] || { echo "mkinstalled: no UKI written" >&2; exit 1; }

# systemd-boot (D02.2): fallback path + the one UEFI boot-entry target, same file; one
# Type #2 loader entry pointing at the UKI secureboot-hook will later sign in place.
mkdir -p /mnt/boot/efi/EFI/BOOT /mnt/boot/efi/EFI/systemd /mnt/boot/efi/loader/entries
cp /mnt/usr/lib/systemd/boot/efi/systemd-bootx64.efi /mnt/boot/efi/EFI/BOOT/BOOTX64.EFI
cp /mnt/usr/lib/systemd/boot/efi/systemd-bootx64.efi /mnt/boot/efi/EFI/systemd/systemd-bootx64.efi
cat > /mnt/boot/efi/loader/loader.conf <<LOADERCONF
default \$ID.conf
timeout 0
console-mode keep
editor no
LOADERCONF
cat > "/mnt/boot/efi/loader/entries/\$ID.conf" <<ENTRY
title \$PRETTY_NAME
efi /Alpine/linux-lts.efi
ENTRY

# Minimal classic-Alpine runlevels (setup-disk's own choice, done by hand here since
# setup-disk itself is interactive/installer-shaped and out of scope, T11.1): just enough
# to reach a console and a login prompt. No file of overlay/ goes onto this root.
for s in devfs dmesg mdev hwdrivers; do
	[ -e "/mnt/etc/init.d/\$s" ] && ln -sf "/etc/init.d/\$s" "/mnt/etc/runlevels/sysinit/\$s"
done
for s in modules sysctl hostname bootmisc syslog seedrng hwclock; do
	[ -e "/mnt/etc/init.d/\$s" ] && ln -sf "/etc/init.d/\$s" "/mnt/etc/runlevels/boot/\$s"
done
ln -sf /etc/init.d/local /mnt/etc/runlevels/default/local
for s in killprocs mount-ro savecache; do
	[ -e "/mnt/etc/init.d/\$s" ] && ln -sf "/etc/init.d/\$s" "/mnt/etc/runlevels/shutdown/\$s"
done
sed -i 's/^#ttyS0::/ttyS0::/' /mnt/etc/inittab

# Test-only boot-report (never the product's init path, T02.15 Done-check): proves the root
# really is ext4 on /dev/mapper/root before the login prompt. The installer (T11.1) must
# never ship this file.
cat > /mnt/etc/local.d/report.start <<'REPORT'
#!/bin/sh
# Test scaffolding only (T02.15), not part of Rang OS: never installed by the real installer.
awk '\$2=="/" {print \$1, \$3}' /proc/mounts > /dev/console
echo ROOT-READY > /dev/console
REPORT
chmod +x /mnt/etc/local.d/report.start

# --- no file of overlay/ (the live medium's own content) belongs on this classic root ---
# A shared path (e.g. /etc/inittab, alpine-base's own) is not a leak by itself; only matching
# content is.
found=0
overlay_hashes='$overlay_hashes'
oldifs=\$IFS
IFS=';'
for pair in \$overlay_hashes; do
	IFS=\$oldifs
	p=\${pair%% *}
	h=\${pair#* }
	[ -n "\$p" ] || continue
	[ -e "/mnt\$p" ] || continue
	[ "\$(sha256sum < "/mnt\$p" | cut -d' ' -f1)" = "\$h" ] && { echo "mkinstalled: overlay file leaked onto the installed root: \$p" >&2; found=1; }
	IFS=';'
done
IFS=\$oldifs
[ "\$found" -eq 0 ] && echo "mkinstalled: no overlay/ file content leaked onto the installed root ($noverlay checked)"

echo "mkinstalled: ESP contents size: \$(du -sh /mnt/boot/efi | tail -1 | cut -f1)"
umount /mnt/boot/efi
echo "mkinstalled: installed root size (ESP excluded): \$(du -sh /mnt | tail -1 | cut -f1)"
umount /mnt
cryptsetup luksClose root
echo "mkinstalled: done"
GUEST
)

"$TESTDIR/run.sh" "$script"

printf '%s' "$PASS" > "$passout"
chmod 600 "$passout"
echo "mkinstalled: built $out, passphrase in $passout"
