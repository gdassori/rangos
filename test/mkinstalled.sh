#!/bin/sh
# Usage: DESKTOP=1 test/mkinstalled.sh <out.img> [passphrase-out-file]
# WITH_DESKTOP=1 (T08.22, opt-in): an installation with the desktop (desktop = "yes" in the
# answers); otherwise one with what the installer does when nobody says.
# DESKTOP=1 (T10.13, opt-in): the same, and also chromium, and the graphical smoke-test driver
# (see desktop_setup/desktop_report_extra below), for test/qemu.py's desktopboot mode /
# test/smoke-desktop.sh, and what the film of a run needs (F80, test/film-disk-guest.sh). Off by
# default: plain T02.15 disks are unaffected.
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
# Neither it nor the user password is ever a string on an argv (F30): both are generated
# straight into mode-600 files under out/test, which qemu.py copies into the guest
# (GUEST_FILES, test/common.sh).
# USERPASS_OUT=<file> (env var, optional, T10.12): also keeps the generated user password, in
# that file (mode 600), for a test that logs in on the built disk; without it the password
# is thrown away with this run.
# DOAS=1 (T10.12, opt-in): also writes a test-only doas rule letting the wheel group run any
# command as root with the caller's password, so that a test logged in as the user can look
# at what only root can read (test/ownership.sh, test/ao.sh). Since T03.4 every install has
# such a rule, which asks once in a shell for five minutes; the one of the test comes after it
# and asks each time. Naming the package again in packages_extra, as this still does, changes
# nothing.
# PACKAGES_EXTRA="<name> ..." (env var, optional, T10.11): more packages for the installer's
# packages_extra, for a test that needs one on the built disk from the first boot on.
# MEDIUM_FILES="<file>:<guest path> ..." and MEDIUM_SETUP=<commands> (env vars, optional,
# T11.21): files put on the live medium (as GUEST_FILES, test/common.sh) and commands run
# there as root, both before the install: what a person did on the medium.
# KEYBOARD=<name> (env var, optional, F95): the keyboard layout asked of the installer.
# TIMEZONE=<place> (env var, optional, F153): the time zone asked of the installer.
# SECRET_TAIL=<characters> (env var, optional, F95): put after both generated secrets, for a
# test that types them on such a keyboard. Not a secret; no quote or backslash is needed.
# DISK_SETUP=<commands> (env var, optional, F95): run as root on the medium once the system is
# installed, with it mounted at /mnt: what a test needs on the disk.
# SCREEN_ONLY=1 (T02.19, opt-in): the disk of an install with the defaults, which asks for its
# passphrase on the screen and leaves the serial line alone (test/screen.sh). DESKTOP=1 is
# such an install too: its film shows the screen, and the smoke test adds the serial line to
# the kernel command line from outside (test/qemu.py). Without either the installer is told
# serial_console = "yes": every other test talks to the disk that way.
# The real install step (partition, LUKS2+ext4, apk --root, UKI, systemd-boot, fstab,
# hostname, user) is now `installer run --answers` (T11.1, overlay/usr/sbin/installer) -
# this script only generates the answers file and keeps the test-only extras around it
# (the DESKTOP=1 smoke-test setup, the serial-console test report, the overlay-leak check).
set -eu
[ $# -ge 1 ] || { echo "usage: $0 <out.img> [passphrase-out-file]" >&2; exit 2; }
out=$1
passout=${2:-$1.pass}
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"

mkdir -p "$(dirname "$out")"
rm -f "$out"
# ESP 512 MiB (D04.12) + root: 1536 MiB leave 961 for it. In use (T05.12, without firmware: no
# real hardware to support in a VM) are some 650 of them at the worst moment of the install,
# which is 301 of packages, 195 of their files, kept for `rang rollback`, 139 of boot-image in
# /tmp and 15 of the rest; 520 once it is done. So some 400 are free for what comes next, and
# it is still well inside the "4 GiB or less, sparse" host budget.
# The desktop adds some 300 MiB (`installer plan` says how much), and chromium of DESKTOP=1 as
# much again, so the nominal disk is bigger too. Still sparse (seek, no real write), so the
# host only pays for the bytes actually used.
# SIZE_MIB=<n> (env var, optional, T05.2): another size, for a test that installs more onto
# the built disk later (test/ao.sh).
size_mib=${SIZE_MIB:-1536}
desktop_pkgs="" desktop_answer=""
if [ -n "${DESKTOP:-}${WITH_DESKTOP:-}" ]; then
	size_mib=${SIZE_MIB:-3072}
	desktop_answer='desktop = "yes"'
fi
if [ -n "${DESKTOP:-}" ]; then
	# tmux (F66): the driver runs `vw run` in tmux inside a foot window, to read from outside
	# what the window shows before it takes the picture (test/smoke-views-guest.sh).
	desktop_pkgs=" chromium tmux"
fi
dd if=/dev/zero of="$out" bs=1M count=0 seek=$size_mib 2>/dev/null
doas_pkgs=""
[ -z "${DOAS:-}" ] || doas_pkgs=" doas"
more_pkgs=""
[ -z "${PACKAGES_EXTRA:-}" ] || more_pkgs=" $PACKAGES_EXTRA"

serial_answer='serial_console = "yes"'
[ -z "${SCREEN_ONLY:-}${DESKTOP:-}" ] || serial_answer=""
keyboard_answer=""
[ -z "${KEYBOARD:-}" ] || keyboard_answer="keyboard = \"$KEYBOARD\""
timezone_answer=""
[ -z "${TIMEZONE:-}" ] || timezone_answer="timezone = \"$TIMEZONE\""

mkdir -p "$ROOT/out/test"
passf="$ROOT/out/test/mkinstalled.$$.pass"
userpassf="$ROOT/out/test/mkinstalled.$$.userpass"
cleanup() { rm -f "$passf" "$userpassf"; }
trap cleanup EXIT
gen_secret() { (umask 077 && { head -c 32 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 24; printf '%s' "${SECRET_TAIL:-}"; } > "$1"); }
gen_secret "$passf"
gen_secret "$userpassf"
[ -s "$passf" ] && [ -s "$userpassf" ] || { echo "could not generate the test secrets" >&2; exit 1; }
export GUEST_FILES="$passf:/tmp/pass $userpassf:/tmp/userpass${MEDIUM_FILES:+ $MEDIUM_FILES}"

export EXTRA_DISK=$out
export NET=1
# apk downloads about 120 MB from the Alpine mirror (with DESKTOP=1 320 MB more, the desktop
# and chromium): the default 60 s command timeout is too short on a slower link (F22).
export CMD_TIMEOUT=${CMD_TIMEOUT:-$([ -n "$desktop_answer" ] && echo 1200 || echo 600)}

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

# --- DESKTOP=1 only (T10.13): a sway of its own (headless wlroots backend) + the smoke-test
# driver + a passwordless serial shell, so test/qemu.py's desktopboot mode can run the
# graphical smoke test and pull the screenshots back out. None of this is overlay/ content
# and none of it is installed by the real installer (T11.1) - it exists only on this
# DESKTOP=1 test disk.
desktop_setup=""
desktop_report_extra=""
if [ -n "${DESKTOP:-}" ]; then
	desktop_setup=$(cat <<'DESKTOPSETUP'
# No adduser here: installer run (T11.1) already created $DEFAULT_USER at uid 1000 with
# home /home/user; the graphical smoke test runs as that same account (never a separate
# "smoketest" user - that would collide on uid 1000).
chroot /mnt chown smoketest:smoketest /home/user
# The session of the smoke test is started by hand (/etc/local.d/report.start), with a
# directory of its own at /run/user/1000: the login on the first console (T08.1) must not
# mount another one over it. test/greetd.sh tests that login. The boot that is filmed (F80,
# os.film=1) has it as the installer wrote it.
cat >> /mnt/etc/conf.d/os-greetd <<'FILMLOGIN'

# Test disk only (test/mkinstalled.sh).
grep -qw os.film=1 /proc/cmdline || autologin=no
FILMLOGIN
# Nor may elogind, at boot (T05.3, install_boxes of the installer).
rm -r /mnt/var/lib/elogind/linger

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

# F66: views in a terminal window in sway. The line below is replaced, when this disk is
# built, by test/view-wait.sh and test/smoke-views-guest.sh.
@SMOKE_VIEWS@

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
# An install with the defaults leaves the line of ttyS0 in /etc/inittab a comment (T02.19); it
# becomes the passwordless test shell above.
sed -i 's#^\#*ttyS0::respawn:/sbin/getty.*#ttyS0::respawn:/sbin/getty -n -l /usr/libexec/os-test-autologin -L ttyS0 115200 vt100#' /mnt/etc/inittab
DESKTOPSETUP
)
	# "smoketest" above is a placeholder: the graphical smoke test runs as the installer's own
	# $DEFAULT_USER account (recipe.conf), never a separate user (uid 1000 collision).
	desktop_setup=$(printf '%s' "$desktop_setup" | sed "s/smoketest/$DEFAULT_USER/g")
	# F66: the view steps of the driver (the two files, in place of their placeholder line),
	# and the views they show. The installer puts `vw` on the disk; the live image ships no
	# view files, so the smoke test brings its own: two of views/examples and the processes
	# view of the showcase (the example one asks `ps` for a column the base `ps` lacks).
	desktop_setup=$(printf '%s\n' "$desktop_setup" | awk -v a="$TESTDIR/view-wait.sh" -v b="$TESTDIR/smoke-views-guest.sh" '
		$0 == "@SMOKE_VIEWS@" { while ((getline l < a) > 0) print l; while ((getline l < b) > 0) print l; n++; next }
		{ print }
		END { exit n != 1 }') || { echo "mkinstalled: could not put the view steps into the smoke driver" >&2; exit 1; }
	view_files="mkdir -p /mnt/usr/local/share/smoke-views"
	for v in "$ROOT/views/examples/services.view" "$ROOT/views/examples/disk.view" \
		"$TESTDIR/fixtures/showcase/processes.view"; do
		[ -s "$v" ] || { echo "mkinstalled: no $v" >&2; exit 1; }
		view_files="$view_files
cat > /mnt/usr/local/share/smoke-views/$(basename "$v") <<'SMOKEVIEW'
$(cat "$v")
SMOKEVIEW"
	done
	# F80: what the film of the run needs besides. Two of the same views go where `vw run`
	# finds them by name: the views of the user.
	desktop_setup="$desktop_setup
$view_files
DEFAULT_USER=$DEFAULT_USER
film_views=/mnt/home/$DEFAULT_USER/.local/share/$PRODUCT_ID/views
$(cat "$TESTDIR/film-disk-guest.sh")
cp /mnt/usr/local/share/smoke-views/services.view /mnt/usr/local/share/smoke-views/processes.view \"\$film_views/\"
chroot /mnt chown -R $DEFAULT_USER:$DEFAULT_USER /home/$DEFAULT_USER"
	desktop_report_extra=$(cat <<'DESKTOPREPORT'
if [ -x /usr/local/bin/smoke-driver.sh ]; then
	# The network is the installed system's own (NetworkManager, T11.21; it brings lo up too).
	# This script is run by the service "local", which waits for no network: up to 20 s here
	# for a route, so that chromium has one when the driver starts it.
	ifname=$(ls /sys/class/net 2>/dev/null | grep -v '^lo$' | head -n1)
	i=0
	until ip route 2>/dev/null | grep -q '^default ' || [ "$i" -ge 20 ]; do i=$((i + 1)); sleep 1; done
	{
		echo "ifname=$ifname"
		ip addr show 2>&1
		echo "---resolv.conf---"
		cat /etc/resolv.conf 2>&1
		echo "---nmcli---"
		nmcli -t device 2>&1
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
	# F80 found what does work: a plain VGA device (the bochs driver) with sway on the DRM
	# backend and the pixman renderer, photographed from outside with QEMU's screendump. The
	# film of a run is made so (test/film_record.py); this test keeps its own way.
	su smoketest -c 'XDG_RUNTIME_DIR=/run/user/1000 WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman
		export XDG_RUNTIME_DIR WLR_BACKENDS WLR_LIBINPUT_NO_DEVICES WLR_RENDERER
		# The terminal looks as it does in the session of the product (session-sway).
		rang theme os-dark; export XDG_CONFIG_DIRS=/usr/share/@ID@/xdg:/etc/xdg
		exec sway -c /home/user/.sway-test' >/tmp/sway.log 2>&1 &
fi
DESKTOPREPORT
)
	desktop_report_extra=$(printf '%s' "$desktop_report_extra" | sed "s/smoketest/$DEFAULT_USER/g; s/@ID@/$PRODUCT_ID/g")
fi

# --- DOAS=1 only (T10.12): test scaffolding, never written by the real installer. The rule
# asks for the caller's own password (no nopass, no persist). ---
doas_setup=""
if [ -n "${DOAS:-}" ]; then
	doas_setup=$(cat <<'DOASSETUP'
mkdir -p /mnt/etc/doas.d
echo 'permit :wheel' > /mnt/etc/doas.d/20-wheel.conf
chmod 644 /mnt/etc/doas.d/20-wheel.conf
DOASSETUP
)
fi

private=$(cat "$TESTDIR/private-install.sh")
script=$(cat <<GUEST
$private
set -e
. /etc/os-release
# /tmp/pass and /tmp/userpass are already here: qemu.py copied them in (GUEST_FILES).
[ -s /tmp/pass ] && [ -s /tmp/userpass ] || { echo "mkinstalled: no /tmp/pass or /tmp/userpass in the guest" >&2; exit 1; }

# --- pinned-key check (D09.9): the live image's own keys vs. keys/alpine, by content hash ---
got=\$(sha256sum /etc/apk/keys/*.rsa.pub 2>/dev/null | awk '{print \$1}' | sort)
want='$keyhashes'
[ "\$got" = "\$want" ] || { echo "mkinstalled: live-image apk keys do not match keys/alpine" >&2; exit 1; }
echo "mkinstalled: apk keys match keys/alpine (\$(echo "\$got" | wc -l) keys)"

# --- the real install (T11.1): partition, LUKS2+ext4, apk --root, UKI, systemd-boot,
# fstab, hostname, user - all of it is now installer run's job, not this script's. ---
cat > /tmp/answers.toml <<ANSWERS
disk = "/dev/vda"
confirm_name = "vda"
passphrase_file = "/tmp/pass"
hostname = "\$ID"
user = "$DEFAULT_USER"
user_password_file = "/tmp/userpass"
packages_extra = "$desktop_pkgs$doas_pkgs$more_pkgs"
$serial_answer
$keyboard_answer
$timezone_answer
$desktop_answer
ANSWERS
${MEDIUM_SETUP:-}
install_start=\$(date +%s)
private_install /usr/sbin/installer run --answers /tmp/answers.toml
echo "mkinstalled: installer run took \$((\$(date +%s) - install_start)) s"

# --- test-only extras around the real install: reopen what installer run closed, so this
# script can add the DESKTOP=1 smoke-test scaffolding, the serial-console boot-report, and
# check for leaked overlay/ content - none of which the real installer ever does. "root" is
# only this live session's name for the opened volume (the one os-data-init uses too); the
# installed system itself opens it as <PRODUCT_ID>-root (its kernel command line). ---
cryptsetup luksOpen --key-file /tmp/pass /dev/vda2 root
mount /dev/mapper/root /mnt
mkdir -p /mnt/boot/efi
mount /dev/vda1 /mnt/boot/efi
mount --bind /dev /mnt/dev
mount -t proc proc /mnt/proc
mount -t sysfs sysfs /mnt/sys

$desktop_setup

$doas_setup

${DISK_SETUP:-}

umount /mnt/sys /mnt/proc /mnt/dev
echo "mkinstalled: cmdline: \$(tail -n 1 /mnt/etc/kernel/cmdline)"
echo "mkinstalled: keyboard: [\$(ls /mnt/etc/keymap 2>/dev/null)] [\$(ls /mnt/etc/runlevels/boot | grep -x loadkmap)]"
echo "mkinstalled: login on the serial line: \$(grep -c '^ttyS0:' /mnt/etc/inittab)"

# Test-only boot-report (never the product's init path, T02.15 Done-check): proves the root
# really is ext4 on /dev/mapper/<PRODUCT_ID>-root before the login prompt. The installer (T11.1) must
# never ship this file.
cat > /mnt/etc/local.d/report.start <<'REPORT'
#!/bin/sh
# Test scaffolding only (T02.15), not part of Rang OS: never installed by the real installer.
# The boot that is filmed (F80) has a screen and prints nothing of the tests on it.
if grep -qw os.film=1 /proc/cmdline; then exec /usr/local/bin/film-start.sh; fi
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

# What the test put on the disk has not taken a service away: each one of a runlevel has its script.
for s in /mnt/etc/runlevels/*/*; do
	[ -x "/mnt/etc/init.d/\${s##*/}" ] || { echo "mkinstalled: FAIL: \${s#/mnt} is there, and /etc/init.d/\${s##*/} is not" >&2; exit 1; }
done
echo "mkinstalled: device manager: \$(ls /mnt/etc/runlevels/sysinit | grep -E '^(mdev|hwdrivers|udev|udev-trigger)\$' | tr '\n' ' ')"

echo "mkinstalled: ESP contents size: \$(du -sh /mnt/boot/efi | tail -1 | cut -f1)"
umount /mnt/boot/efi
echo "mkinstalled: installed root size (ESP excluded): \$(du -sh /mnt | tail -1 | cut -f1)"
umount /mnt
cryptsetup luksClose root
echo "mkinstalled: done"
GUEST
)

"$TESTDIR/run.sh" "$script"

(umask 077 && cat "$passf" > "$passout")
chmod 600 "$passout"
if [ -n "${USERPASS_OUT:-}" ]; then
	(umask 077 && cat "$userpassf" > "$USERPASS_OUT")
	chmod 600 "$USERPASS_OUT"
fi
echo "mkinstalled: built $out, passphrase in $passout"
