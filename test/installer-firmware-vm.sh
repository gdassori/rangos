#!/bin/sh
# T11.20 end-to-end: `installer run` for a described machine leaves a disk with exactly the
# firmware packages `installer plan` shows, and no linux-firmware-none; and in the virtual
# machine it runs in the installer picks none.
#
# One boot of the live image (out/<PRODUCT_ID>.efi, built first) with a blank disk and the
# network: the plan of this machine, the plan of the machine test/fixtures/machines/
# intel-realtek.txt describes (the smallest of T02.16's sets, 39 MiB with the processor's
# microcode), and the install for that machine. Then one boot of the installed disk: the
# account of the answers file logs in and lists what is installed. What is picked for which
# machine, and every refusal, is test/installer-firmware.sh's, without a virtual machine.
#
# Secrets (F30, F40): as in test/installer.sh, generated into files, never on an argv; the
# recovery key stays in the guest.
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

img="$ROOT/out/test/installer-firmware-disk.img"
passf="$ROOT/out/test/installer-firmware.pass"
userpassf="$ROOT/out/test/installer-firmware.userpass"
patterns="$ROOT/out/test/installer-firmware.patterns"
machine="$TESTDIR/fixtures/machines/intel-realtek.txt"
answers="$TESTDIR/answers.toml"
mkdir -p "$ROOT/out/test"
cleanup() { rm -f "$img" "$passf" "$userpassf" "$patterns"; }
trap cleanup EXIT
cleanup
# 2048 MiB: 1442 are left for the root. Measured (T05.12, with the firmware of this machine): 742 of
# them in use at the worst moment, which is 265 of packages, 205 of their files, kept for
# `rang rollback`, 257 of boot-image in /tmp and 15 of the rest; 498 once it is installed. A
# disk of 1280 MiB has 713.
dd if=/dev/zero of="$img" bs=1M count=0 seek=2048 2>/dev/null
gen_secret() { (umask 077 && head -c 32 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 24 > "$1"); }
gen_secret "$passf"
gen_secret "$userpassf"
(
	umask 077
	for f in "$passf" "$userpassf"; do cat "$f"; echo; base64 -w0 < "$f"; echo; done > "$patterns"
)
# scan <captured output>: neither it nor the serial log may hold a secret.
scan() {
	if printf '%s\n' "$1" | grep -qF -f "$patterns" ||
		{ [ -f "$ROOT/out/test/serial.log" ] && grep -qaF -f "$patterns" "$ROOT/out/test/serial.log"; }; then
		echo "FAIL - generated secret detected, output withheld" >&2
		exit 1
	fi
}
answer() { sed -n "s/^$1 = \"\\(.*\\)\"\$/\\1/p" "$answers"; }

private=$(cat "$TESTDIR/private-install.sh")
script=$(cat <<GUEST
$private
echo ---this-machine---
/usr/sbin/installer plan --disk /dev/vda; echo "PLAN_RC=\$?"
echo ---described---
/usr/sbin/installer plan --disk /dev/vda --described-machine /tmp/machine.txt; echo "DESCRIBED_RC=\$?"
echo ---run---
private_install /usr/sbin/installer run --answers /tmp/answers.toml --described-machine /tmp/machine.txt; echo "RUN_RC=\$?"
(
	set -e
	cryptsetup luksOpen --key-file "$(answer passphrase_file)" /dev/vda2 fwtest
	mount /dev/mapper/fwtest /mnt
	# Test scaffolding only: qemu.py waits for this line of the installed system.
	printf '#!/bin/sh\necho ROOT-READY > /dev/console\n' > /mnt/etc/local.d/report.start
	chmod +x /mnt/etc/local.d/report.start
	umount /mnt
	cryptsetup luksClose fwtest
	mount -o ro /dev/vda1 /mnt
	# The first file of an early microcode archive, inside the one boot image.
	if grep -qa 'kernel/x86/microcode/GenuineIntel.bin' /mnt/Alpine/linux-lts.efi; then echo UKI-MICROCODE=yes; else echo UKI-MICROCODE=no; fi
	umount /mnt
); echo "MARKER_RC=\$?"
GUEST
)
out=$(EXTRA_DISK=$img NET=1 CMD_TIMEOUT=${CMD_TIMEOUT:-600} \
	GUEST_FILES="$passf:$(answer passphrase_file) $userpassf:$(answer user_password_file) $answers:/tmp/answers.toml $machine:/tmp/machine.txt" \
	"$TESTDIR/run.sh" "$script") || true
scan "$out"
printf '%s\n' "$out"

this=$(printf '%s\n' "$out" | sed -n '/^---this-machine---$/,/^---described---$/p')
described=$(printf '%s\n' "$out" | sed -n '/^---described---$/,/^---run---$/p')
check "plan on this virtual machine exits 0" line "$this" "PLAN_RC=0"
check "plan on this virtual machine: no firmware package is picked, and it says so" \
	line "$this" "  firmware packages: none, nothing in this machine is known to need one"
check "plan on this virtual machine does not say that it is a test" eval '! has "$this" "TEST:"'
check "plan for the described machine exits 0" line "$described" "DESCRIBED_RC=0"
check "plan says that the description is not of this machine" has "$described" "described in /tmp/machine.txt, NOT FOR THIS ONE"
pick=$(printf '%s\n' "$described" | sed -n 's/^  firmware packages: //p')
check "plan picks the described machine's packages: $pick" \
	[ "$pick" = "intel-ucode linux-firmware-i915 linux-firmware-rtl_bt linux-firmware-rtw89 linux-firmware-xe" ]
check "plan says why: wireless" line "$described" "    wireless network PCI 10EC:B852, driver rtw89_8852be: linux-firmware-rtw89"
check "installer run for the described machine installs" line "$out" "RUN_RC=0"
check "the boot image starts with the processor's microcode" line "$out" "UKI-MICROCODE=yes"
check "test-only ROOT-READY marker added" line "$out" "MARKER_RC=0"

if line "$out" "MARKER_RC=0"; then
	cmd=$(cat <<'GUEST'
grep -E '^linux-firmware|ucode' /etc/apk/world | sort | sed 's/^/WORLD: /'
apk info 2>/dev/null | grep -E '^linux-firmware|ucode' | sort | sed 's/^/INSTALLED: /'
if [ -s /lib/firmware/rtw89/rtw8852b_fw-1.bin ] || [ -s /lib/firmware/rtw89/rtw8852b_fw-1.bin.zst ]; then echo WIRELESS-FILE=there; else echo WIRELESS-FILE=absent; fi
GUEST
	)
	set +e
	boot=$(PASSPHRASE_FILE=$passf LOGIN_USER=$(answer user) LOGIN_PASS_FILE=$userpassf qemu_py "$img" diskboot "$cmd")
	rc=$?
	set -e
	scan "$boot"
	printf '%s\n' "$boot"
	# common.sh's trap took the place of the one above.
	trap cleanup EXIT
	check "the installed disk boots, with the microcode before its initramfs, and the user logs in" [ "$rc" -eq 0 ]
	list() { printf '%s\n' "$boot" | tr -d '\r' | sed -n "s/^$1: //p" | LC_ALL=C sort | tr '\n' ' '; }
	want=$(printf '%s\n' $pick | LC_ALL=C sort | tr '\n' ' ')
	check "the installed system names exactly the firmware packages plan showed: $(list WORLD)" [ "$(list WORLD)" = "$want" ]
	# With what those depend on, by the package index (test/fixtures/firmware-trim.table).
	all=$(awk -v want="$pick" '!/^#/ && NF { d[$1] = ""; for (i = 3; i <= NF; i++) d[$1] = d[$1] " " $i }
		END { n = split(want, q, " "); for (i = 1; i <= n; i++) { if (seen[q[i]]++) continue; print q[i]; m = split(d[q[i]], x, " "); for (j = 1; j <= m; j++) q[++n] = x[j] } }' \
		"$TESTDIR/fixtures/firmware-trim.table" | LC_ALL=C sort | tr '\n' ' ')
	check "installed are those and what they depend on, no other firmware and no linux-firmware-none: $(list INSTALLED)" [ "$(list INSTALLED)" = "$all" ]
	check "the wireless card's firmware file is there" line "$(printf '%s\n' "$boot" | tr -d '\r')" "WIRELESS-FILE=there"
else
	bad "the installed disk was not made: its packages are not checked"
fi

if [ "$fail" -eq 0 ]; then echo "installer-firmware-vm.sh: all checks passed"; else echo "installer-firmware-vm.sh: FAILURES above" >&2; fi
exit "$fail"
