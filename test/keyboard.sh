#!/bin/sh
# F95 end-to-end: the keyboard layout, with the keys of a keyboard (test/keyboard.py: QEMU
# sends key codes). Needs out/$PRODUCT_ID.efi (./build.sh), /dev/kvm and the network.
#   1. the medium: `it`, typed on the first screen of the installer, is the layout of the very
#      next keys;
#   2. one install with keyboard = "it" in the answers file, and a passphrase and a password
#      with signs that are on other keys there;
#   3. two starts of that disk: the passphrase typed with those keys opens it; the same keys at
#      the login, on the text console and in a terminal of sway give the same characters; the
#      layout is in the boot image that the hook of a new kernel makes, and the second start
#      is from that one.
# An install without the option is the one of every other test of an installed disk; that it
# has no layout set is checked in test/screen.sh. The table of layouts: test/keyboard-table.sh.
# The passphrase and the password are made for this run, in files of mode 600 (F30).
set -u
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
. "$TESTDIR/common.sh"

img=$ROOT/out/test/keyboard-disk.img
passf=$ROOT/out/test/keyboard.pass
userpassf=$ROOT/out/test/keyboard.userpass
patterns=$ROOT/out/test/keyboard.patterns
cleanup() { rm -f "$img" "$passf" "$userpassf" "$patterns"; }
trap cleanup EXIT
mkdir -p "$ROOT/out/test"

fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }

echo "--- medium"
(qemu_py "$ROOT/out/$PRODUCT_ID.efi" keyboard medium) || fail=1

# On the disk, for the test only: a shell of root on the serial line, to look from outside;
# sway with a terminal and nothing else, on the plain screen of the machine, and what a login
# has to have for it until the desktop session comes (T08.3).
disk=$(cat <<SETUP
sed -i 's|^#*ttyS0::.*|ttyS0::respawn:/sbin/getty -n -l /usr/libexec/os-test-shell -L ttyS0 115200 vt100|' /mnt/etc/inittab
grep -q '^ttyS0::' /mnt/etc/inittab || echo 'ttyS0::respawn:/sbin/getty -n -l /usr/libexec/os-test-shell -L ttyS0 115200 vt100' >> /mnt/etc/inittab
printf '#!/bin/sh\nexec /bin/sh -l\n' > /mnt/usr/libexec/os-test-shell
chmod 755 /mnt/usr/libexec/os-test-shell
chroot /mnt addgroup $DEFAULT_USER seat
ln -sf /etc/init.d/seatd /mnt/etc/runlevels/default/seatd
printf '#!/bin/sh\nmkdir -p /run/user/1000; chown 1000:1000 /run/user/1000; chmod 700 /run/user/1000\n' > /mnt/etc/local.d/test-sway.start
chmod 755 /mnt/etc/local.d/test-sway.start
echo 'export XDG_RUNTIME_DIR=/run/user/1000 WLR_RENDERER=pixman' > /mnt/etc/profile.d/test-sway.sh
mkdir -p /mnt/home/$DEFAULT_USER/.config/sway
printf 'xwayland disable\nexec foot\n' > /mnt/home/$DEFAULT_USER/.config/sway/config
chroot /mnt chown -R $DEFAULT_USER:$DEFAULT_USER /home/$DEFAULT_USER/.config
SETUP
)
# Signs that are on other keys than on a US keyboard, with Shift and AltGr, and one letter
# that a US keyboard has not.
tail='@#[]{}?-_/;:<è'
echo "--- install"
out=$(KEYBOARD=it SECRET_TAIL="$tail" DISK_SETUP="$disk" SCREEN_ONLY=1 SIZE_MIB=2048 USERPASS_OUT="$userpassf" \
	PACKAGES_EXTRA="sway foot seatd seatd-openrc font-dejavu" "$TESTDIR/mkinstalled.sh" "$img" "$passf" 2>&1)
rc=$?
if [ "$rc" -ne 0 ] || [ ! -s "$passf" ] || [ ! -s "$userpassf" ]; then
	printf '%s\n' "$out" | tail -n 40
	bad "a disk is installed with the layout it"
	exit 1
fi
(umask 077; { cat "$passf"; echo; cat "$userpassf"; echo; } > "$patterns")
if printf '%s\n' "$out" | grep -qF -f "$patterns" || grep -qaF -f "$patterns" "$ROOT/out/test/serial.log"; then
	bad "the output of the install and the console have neither the passphrase nor the password (withheld)"
	exit 1
fi
printf '%s\n' "$out"
ok "a disk is installed with the layout it; no secret in the output or on the console"
says() { printf '%s\n' "$out" | grep -qxF -- "$1"; }
if says "installer: keyboard layout of the installed system: Italian (it)"; then ok "the installer says which layout"; else bad "the installer says which layout"; fi
if says "mkinstalled: keyboard: [it.bmap.gz] [loadkmap]"; then ok "one file in /etc says it, and the service loadkmap is enabled"; else bad "one file in /etc says it, and the service loadkmap is enabled"; fi

export PASSPHRASE_FILE="$passf" LOGIN_USER="$DEFAULT_USER" LOGIN_PASS_FILE="$userpassf"
for case in first second; do
	echo "--- $case start"
	(qemu_py "$img" keyboard "$case") || { fail=1; break; }
	if grep -qaF -f "$patterns" "$ROOT/out/test/serial.log"; then bad "a secret is on the serial line"; fi
done

if [ "$fail" -eq 0 ]; then echo "keyboard.sh: all checks passed"; else echo "keyboard.sh: FAILURES above"; fi
exit "$fail"
