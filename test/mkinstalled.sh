#!/bin/sh
# Usage: DESKTOP=1 test/mkinstalled.sh <out.img> [passphrase-out-file]
# DESKTOP=1 (T10.13, opt-in): also installs sway/grim/chromium/seatd + a test user and the
# graphical smoke-test driver (see desktop_setup/desktop_report_extra below), for
# test/qemu.py's desktopboot mode / test/smoke-desktop.sh. Off by default: plain T02.15 disks
# are unaffected.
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
# DESKTOP=1 (T10.13, opt-in): also installs sway/chromium/... (below) for the graphical
# smoke test; those add ~450 MiB installed, so the nominal disk is bigger too. Still sparse
# (seek, no real write), so the host only pays for the bytes actually used.
size_mib=1280
desktop_pkgs=""
if [ -n "${DESKTOP:-}" ]; then
	size_mib=3072
	desktop_pkgs=" sway swaybg grim chromium seatd seatd-openrc font-dejavu foot"
fi
dd if=/dev/zero of="$out" bs=1M count=0 seek=$size_mib 2>/dev/null

PASS=$(head -c 32 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 24)
[ -n "$PASS" ] || { echo "could not generate a test passphrase" >&2; exit 1; }

export EXTRA_DISK=$out
export NET=1
# apk downloads about 120 MB from the Alpine mirror (320 MB more with DESKTOP=1, chromium +
# its dependencies): the default 60 s command timeout is too short on a slower link (F22).
export CMD_TIMEOUT=${CMD_TIMEOUT:-$([ -n "${DESKTOP:-}" ] && echo 1200 || echo 600)}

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

# --- DESKTOP=1 only (T10.13): test user + sway (headless wlroots backend) + the smoke-test
# driver + a passwordless serial shell, so test/qemu.py's desktopboot mode can run the
# graphical smoke test and pull the screenshots back out. None of this is overlay/ content
# and none of it is installed by the real installer (T11.1) - it exists only on this
# DESKTOP=1 test disk.
desktop_setup=""
desktop_report_extra=""
if [ -n "${DESKTOP:-}" ]; then
	desktop_setup=$(cat <<'DESKTOPSETUP'
chroot /mnt adduser -D -u 1000 -h /home/user -s /bin/sh smoketest
chroot /mnt chown smoketest:smoketest /home/user
[ -e /mnt/etc/init.d/seatd ] && ln -sf /etc/init.d/seatd /mnt/etc/runlevels/default/seatd

# Fixed output size (headless backend, no real GPU/monitor - see the DRM-backend deviation
# note below): deterministic PNG dimensions for the host-side check in test/smoke-desktop.sh.
cat > /mnt/home/user/.sway-test <<'SWAYCFG'
output * resolution 1280x720
output * bg #2b303b solid_color
xwayland disable
# A plain solid_color background alone makes the first (desktop) screenshot a single
# colour, which test/check-png.py (and the T10.13 Done-check) rejects as "looks blank";
# swaynag (ships with the sway package) draws a bar with text/buttons, and the driver opens
# a foot terminal too, so the capture has real content even before chromium opens.
exec_always swaynag -m 'Rang OS - graphical smoke test' -b 'ok' true
exec /usr/local/bin/smoke-driver.sh
SWAYCFG
chroot /mnt chown smoketest:smoketest /home/user/.sway-test

cat > /mnt/usr/local/bin/smoke-driver.sh <<'DRIVERSH'
#!/bin/sh
# T10.13 test-only driver, exec'd by sway (as smoketest) once the headless compositor is
# up: screenshots + chromium + a DevTools poll, with SMOKE-STEP/SMOKE-DONE markers on the
# serial console (/dev/console). Never part of Rang OS or the installer.
set -u
OUT=/tmp/smoke
# The third field is the guest's uptime in seconds: run.json's step timings come from it,
# because the host reads these lines only once its serial shell is up (later).
mark() { echo "SMOKE-STEP $1 $2 $(cut -d' ' -f1 /proc/uptime)" > /dev/console; }
mkdir -p "$OUT"
sleep 3
# foot (T10.13 Done-check): a terminal window open before the first screenshot, so it shows
# real desktop content (swaynag's bar alone also already does) rather than relying on that.
foot >"$OUT/foot.log" 2>&1 &
sleep 2
if grim "$OUT/01-desktop.png" 2>"$OUT/grim1.err"; then mark desktop ok; else mark desktop fail; fi

# A fresh profile on every boot: /tmp is on the disk, and a profile left by the previous run
# makes Chromium open a "Restore pages?" bubble over the page. --test-type hides the
# "unsupported command-line flag" bar that --no-sandbox would otherwise show.
rm -rf /tmp/chrome-profile
chromium --ozone-platform=wayland --no-first-run --no-sandbox --test-type --disable-gpu \
	--disable-dev-shm-usage --remote-debugging-port=9222 --user-data-dir=/tmp/chrome-profile \
	https://github.com >"$OUT/chromium.log" 2>&1 &
sleep 3
if grim "$OUT/02-browser.png" 2>"$OUT/grim2.err"; then mark browser ok; else mark browser fail; fi

url=""; title=""
i=0
while [ "$i" -lt 30 ]; do
	json=$(wget -qO- http://127.0.0.1:9222/json 2>/dev/null) || json=""
	u=$(printf '%s' "$json" | grep -o '"url":[ ]*"[^"]*github\.com[^"]*"' | head -n1 | sed 's/.*"\(http[^"]*\)".*/\1/')
	t=$(printf '%s' "$json" | grep -o '"title":[ ]*"[^"]*GitHub[^"]*"' | head -n1 | sed 's/.*"title":[ ]*"\(.*\)"/\1/')
	if [ -n "$u" ] && [ -n "$t" ]; then url=$u; title=$t; printf '%s' "$json" > "$OUT/devtools.json"; break; fi
	i=$((i + 1))
	sleep 1
done

if [ -n "$url" ]; then
	if grim "$OUT/03-github.png" 2>"$OUT/grim3.err"; then mark page ok; else mark page fail; fi
else
	grim "$OUT/03-github.png" 2>"$OUT/grim3.err" || true
	mark page fail
fi
{ echo "url=$url"; echo "title=$title"; } > "$OUT/result.txt"
chmod -R a+r "$OUT"
echo SMOKE-DONE > /dev/console
DRIVERSH
chmod +x /mnt/usr/local/bin/smoke-driver.sh

# Serial-console autologin (test scaffolding only, mirrors the live image's own os.test=1
# autologin, D08.1 - never on this disk outside DESKTOP=1 test builds): the host harness
# needs a shell on ttyS0 to pull the screenshots back out after SMOKE-DONE.
cat > /mnt/usr/libexec/os-test-autologin <<'AUTOLOGIN'
#!/bin/sh
# T10.13 test scaffolding only: passwordless root shell on the serial console, never
# shipped by the installer.
exec /bin/sh -l
AUTOLOGIN
chmod +x /mnt/usr/libexec/os-test-autologin
DESKTOPSETUP
)
	desktop_report_extra=$(cat <<'DESKTOPREPORT'
if [ -x /usr/local/bin/smoke-driver.sh ]; then
	# No networking service is set up on this otherwise-offline T02.15 disk: bring the NIC
	# (NET=1's virtio-net-pci) up by hand with busybox's own udhcpc, one-shot, so chromium has
	# a route to the internet at all.
	ifname=$(ls /sys/class/net 2>/dev/null | grep -v '^lo$' | head -n1)
	# ip link up: the NIC starts administratively down; busybox udhcpc does not always bring
	# it up on its own. timeout: udhcpc must never be able to stall the boot (it blocks the
	# "local" openrc service, and with it this whole report.start script, including the
	# serial autologin that depends on the same runlevel) if the lease is ever slow/missing.
	# No networking/loopback init script runs on this minimal disk either: lo stays DOWN,
	# which makes chromium's own 127.0.0.1:9222 DevTools bind fail (EADDRNOTAVAIL) even once
	# eth0 has a real route out.
	ip link set lo up 2>/tmp/udhcpc.log
	if [ -n "$ifname" ]; then
		ip link set "$ifname" up 2>>/tmp/udhcpc.log
		timeout 10 udhcpc -i "$ifname" -n -q >>/tmp/udhcpc.log 2>&1
	fi
	{
		echo "ifname=$ifname"
		ip addr show 2>&1
		echo "---resolv.conf---"
		cat /etc/resolv.conf 2>&1
		echo "---udhcpc.log---"
		cat /tmp/udhcpc.log 2>&1
		echo "---wget-test---"
		wget -q -T 5 -O- http://example.com 2>&1 | head -c 200
		echo
	} >/tmp/smoke-net-debug.txt 2>&1
	mkdir -p /run/user/1000
	chown smoketest:smoketest /run/user/1000
	# smoketest (not root) needs to write the SMOKE-STEP/SMOKE-DONE markers to /dev/console
	# itself (grep T10.13 smoke-driver.sh); the devtmpfs default (root-only) blocks that.
	chmod 666 /dev/console
	# T10.13 deviation: the Done-check asks for virtio-gpu (added above, qemu.py's
	# desktopboot: -device virtio-gpu-pci) and tries sway on the DRM backend first, which was
	# attempted here (seatd socket relaxed to let smoketest open it; "output * mode --custom"
	# to get a deterministic size since virtio-gpu-pci's own EDID mode list is just 1280x800).
	# Both the custom mode and virtio-gpu's own native 1280x800 mode fail the same way
	# (sway.log: "Unable to clone DRM fd for client fd: Permission denied", "Requested
	# backend configuration failed, searching for valid fallbacks"): sway reports the output
	# as configured but grim's captures come back a single colour - the DRM backend never
	# actually scans a real frame out through virtio-gpu-pci without 3D/virgl in this QEMU
	# build (qemu-hw-display-virtio-gpu-pci, no -gl variant installed) with the pixman
	# (software) renderer. After 3 distinct fixes for 3 distinct DRM-path failures (missing
	# device model, mode mismatch, failed commit on the native mode too), falling back to the
	# headless wlroots backend, which is what T10.13 allows when DRM does not pan out within
	# ~2 attempts. The virtio-gpu-pci device stays attached (it is otherwise harmless and
	# unused) so a future retry of the DRM path (virgl, or a from-source qemu build with GL)
	# has it ready.
	su smoketest -c 'XDG_RUNTIME_DIR=/run/user/1000 WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman sway -c /home/user/.sway-test' >/tmp/sway.log 2>&1 &
fi
DESKTOPREPORT
)
fi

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
until apk --root /mnt --initdb --keys-dir /etc/apk/keys --no-cache -X "$ALPINE_MIRROR/$ALPINE_BRANCH/main" -X "$ALPINE_MIRROR/$ALPINE_BRANCH/community" add alpine-base linux-lts linux-firmware-none mkinitfs cryptsetup e2fsprogs systemd-boot efi-mkuki systemd-efistub$desktop_pkgs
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
[ -s /mnt/boot/efi/Alpine/linux-lts.efi ] || { echo "mkinstalled: no UKI written" >&2; exit 1; }

$desktop_setup

umount /mnt/sys /mnt/proc /mnt/dev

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
# DESKTOP=1 only (T10.13): replace the plain getty with the passwordless test-shell one
# (os-test-autologin, written above) - must run after the uncomment above, not before it.
[ -e /mnt/usr/libexec/os-test-autologin ] && sed -i 's#^ttyS0::respawn:/sbin/getty.*#ttyS0::respawn:/sbin/getty -n -l /usr/libexec/os-test-autologin -L ttyS0 115200 vt100#' /mnt/etc/inittab

# Test-only boot-report (never the product's init path, T02.15 Done-check): proves the root
# really is ext4 on /dev/mapper/root before the login prompt. The installer (T11.1) must
# never ship this file.
cat > /mnt/etc/local.d/report.start <<'REPORT'
#!/bin/sh
# Test scaffolding only (T02.15), not part of Rang OS: never installed by the real installer.
awk '\$2=="/" {print \$1, \$3}' /proc/mounts > /dev/console
echo ROOT-READY > /dev/console
$desktop_report_extra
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
