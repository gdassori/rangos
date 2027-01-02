#!/bin/sh
# T11.20: the firmware packages the installer picks, on described machines. No network, no
# virtual machine and no disk: the installer runs in a container of the image's own Alpine
# branch (the same busybox), where /sys, /proc/cpuinfo and /proc/cmdline are made up and
# every program that could touch a disk or the network is a stand-in that records its call.
#
#   - for each of the four machines of T02.16 (test/fixtures/machines) the linux-firmware
#     packages picked are the set recorded in test/firmware-trim.sh, and everything picked
#     stays below its bound; the microcode is that of the processor's vendor;
#   - an empty description gives an empty pick, and `plan` says so;
#   - a device the map has no answer for is named, whatever the reason;
#   - the machine the installer runs on is described by the ids of its devices, not by the
#     drivers loaded, and without serial numbers or hardware addresses;
#   - `run` asks the package index before the first write for exactly what it then installs, with
#     the pick, and linux-firmware-none only when no linux-firmware package is picked;
#   - a disk without room for the packages, their files and the boot image is refused before
#     it is touched (T05.12);
#   - a description in a file is refused outside a test system;
#   - the map is of the recipe's branch and names only packages that branch has.
# The install itself, and the disk it leaves: test/installer-firmware-vm.sh.
#
# Usage: test/installer-firmware.sh
set -u

if [ -z "${INSTALLER_FIRMWARE_FIXTURE:-}" ]; then
	set -e
	TESTDIR=$(cd "$(dirname "$0")" && pwd)
	ROOT=$(dirname "$TESTDIR")
	. "$ROOT/recipe.conf"
	exec docker run --rm --network none -e INSTALLER_FIRMWARE_FIXTURE=1 -v "$ROOT":/src:ro \
		"alpine:${ALPINE_BRANCH#v}" sh /src/test/installer-firmware.sh
fi

# ---- in the container ----
F=/fix
MACHINES=/src/test/fixtures/machines
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
# check <description> <command...>
check() { desc=$1; shift; if "$@"; then ok "$desc"; else bad "$desc"; [ -z "${out:-}" ] || printf '%s\n' "$out" | sed 's/^/  | /'; fi; }
has() { case "$1" in *"$2"*) return 0 ;; *) return 1 ;; esac; }
lacks() { ! has "$1" "$2"; }
# refused <text>: the installer ended with status 1 and said so
refused() { [ "$rc" = 1 ] && has "$out" "$1"; }
. /src/recipe.conf

mkdir -p $F/sys/bus/pci/devices $F/sys/bus/usb/devices /stub /usr/libexec/os /etc/os /usr/share/os
printf 'ID=testos\nPRETTY_NAME="Test"\n' > /etc/os-release
mkdir -p /etc/os; printf 'ALPINE_MIRROR=%s\nALPINE_BRANCH=%s\n' "$ALPINE_MIRROR" "$ALPINE_BRANCH" > /etc/os/apps-sysroot.conf
sed -e 's#/sys/#/fix/sys/#g' -e 's#/proc/cpuinfo#/fix/cpuinfo#g' -e 's#/proc/cmdline#/fix/cmdline#g' \
	/src/overlay/usr/sbin/installer > /usr/sbin/installer
chmod 755 /usr/sbin/installer
MAP=/usr/share/os/firmware.map
cp /src/overlay/usr/share/os/firmware.map $MAP
mknod /dev/vdq b 240 0 && mknod /dev/vdq1 b 240 1 || exit 1

# The stand-ins, one program under many names. $F/calls: every call, in order. The real `apk
# add` always fails here (the run then ends); --simulate fails while $F/no-index is there.
cat > /stub/stand-in <<'STUB'
#!/bin/sh
# May this disk be erased? Yes: that answer is test/installer-run.sh's.
[ "${0##*/} $1" != "os-data-init --check" ] || exit 0
echo "${0##*/} $*" >> /fix/calls
case ${0##*/} in
	mountpoint) exit 1 ;;
	apk) case " $* " in
		*" --initdb add "*' '*--simulate*) exit 9 ;;
		*" --initdb add ") exit 0 ;;
		*" --simulate --interactive "*) cat /fix/sizes; exit ;;
		*" --simulate "*) [ ! -e /fix/no-index ] || { cat /fix/no-index; exit 1; }; exit 0 ;;
	esac
	exit 1 ;;
esac
exit 0
STUB
chmod 755 /stub/stand-in
for n in mountpoint mount umount cryptsetup apk; do ln -s stand-in /stub/$n; done
# blockdev: the size of the disk, $F/bytes; without that file it fails, and the installer does
# not ask whether there is room (that is part 6).
printf '#!/bin/sh\ncat /fix/bytes 2>/dev/null\n' > /stub/blockdev; chmod 755 /stub/blockdev
ln -s /stub/stand-in /usr/libexec/os/os-data-init
# modinfo -F firmware <driver>: what $F/modinfo.<driver> holds
printf '#!/bin/sh\ncat "/fix/modinfo.$3"\n' > /stub/modinfo; chmod 755 /stub/modinfo
printf '#!/bin/sh\n' > /stub/sleep; chmod 755 /stub/sleep
export PATH=/stub:/usr/sbin:/usr/bin:/sbin:/bin

test_system() { echo "console=ttyS0 quiet os.test=1" > $F/cmdline; }
test_system
printf 'processor\t: 0\nvendor_id\t: GenuineIntel\nflags\t\t: fpu vme\n\nvendor_id\t: GenuineIntel\n' > $F/cpuinfo
echo pass > $F/pass; printf 'pass' > $F/pass; echo pass > $F/userpass
# plan [<description>]: $out, $rc, and $pick, the packages it names
plan() {
	out=$(installer plan --disk /dev/vdq ${1:+--described-machine "$1"} 2>&1); rc=$?
	pick=$(printf '%s\n' "$out" | sed -n 's/^  firmware packages: //p')
	case $pick in none,*) pick= ;; esac
}
run() {
	: > $F/calls
	out=$(installer run --disk /dev/vdq --confirm-name vdq --user tester --passphrase-file $F/pass \
		--user-password-file $F/userpass "$@" 2>&1 < /dev/null); rc=$?
}
only() { printf '%s\n' $1 | grep -E "$2" | sort | tr '\n' ' '; }
sorted() { printf '%s\n' $1 | sort | tr '\n' ' '; }

# --- 1. The four machines of T02.16. ---
# The recorded sets and the arithmetic of the bound are test/firmware-trim.sh's own.
TABLE=/src/test/fixtures/firmware-trim.table
sed -n '/^closure() {$/,/^}$/p' /src/test/firmware-trim.sh > $F/closure; . $F/closure
sed -n "/^MACHINES='/,/'\$/p" /src/test/firmware-trim.sh | sed -e "s/^MACHINES='//" -e "s/'\$//" > $F/recorded
check "test/firmware-trim.sh records four machine sets" [ "$(wc -l < $F/recorded)" = 4 ]
set -- $(closure linux-firmware); meta=$1
# intel-ucode is of another source and not in the table: its installed size, in bytes.
INTEL_UCODE=16775069
while IFS='|' read -r id desc set; do
	plan "$MACHINES/$id.txt"
	check "$id: plan exits 0 and says it is for a described machine, not this one" has "$rc $out" "0 installer: plan for /dev/vdq"
	check "$id: plan names the file of the description" has "$out" "TEST: the firmware below is for the machine described in $MACHINES/$id.txt, NOT FOR THIS ONE"
	check "$id: the linux-firmware packages picked are the recorded set: $set" [ "$(only "$pick" '^linux-firmware-')" = "$(sorted "$set")" ]
	case $id in intel-*) micro=intel-ucode extra=$INTEL_UCODE ;; amd-*) micro=amd-ucode extra=0 ;; esac
	check "$id: nothing else is picked but the microcode of its processor: $micro" [ "$(printf '%s\n' $pick | grep -v '^linux-firmware-')" = "$micro" ]
	set -- $(closure $(printf '%s\n' $pick | grep -vx intel-ucode))
	bytes=$(($1 + extra))
	check "$id: all of it, dependencies and microcode included, is below a quarter of the meta-package ($((bytes / 1048576)) of $((meta / 1048576)) MiB)" [ $# = 2 -a $((bytes * 4)) -lt "$meta" ]
	# The reason: a line for each package names a device or the processor.
	why=
	for p in $pick; do
		printf '%s\n' "$out" | grep -Eq "^    (.* (PCI|USB) [0-9A-F]{4}:[0-9A-F]{4}, driver .*|processor [A-Za-z]+): (.* )?$p( .*)?\$" || why="$why $p"
	done
	check "$id: plan gives a device, or the processor, as the reason of each package (without:${why:- none})" [ -z "$why" ]
done < $F/recorded

# --- 2. An empty description. ---
plan $MACHINES/empty.txt
check "an empty description: the pick is empty and plan says so" has "$rc $out" "  firmware packages: none, the description of the machine is empty"

# --- 3. What the map does not know is named. ---
plan $MACHINES/unknown.txt
told() { check "$1" has "$out" "$2"; }
told "a PCI device no driver takes is named" "not known: wireless network PCI F00D:BEEF, no driver"
told "a USB device no driver takes is named" "not known: device USB F00D:BEEF, no driver"
told "a Bluetooth adapter with an unknown chip is named" "not known: Bluetooth USB F00D:0001, driver btusb"
told "a device whose files are in no package is named, with a file" "no package: device USB 0586:340F, driver zd1211rw, asks for zd1211/"
told "audio that needs sof-firmware is named, and the package left to the desktop" "with the desktop: multimedia PCI 8086:51C8, driver snd_sof_pci_intel_tgl: sof-firmware"
told "a device that is neither PCI nor USB is named" "not known: device sdio:c07v02D0d4329"
told "a processor vendor without microcode is named" "not known: processor CentaurHauls"
told "a file no package has, asked for by a driver of the medium, is named with its device" "not known: network PCI F00D:D00D, no driver of linux-lts $(sed -n 's/^# branch.* kernel=\([^ ]*\) .*/\1/p' $MAP) takes it; driver vendor_net of this medium asks for nobody/has/this.fw"
told "the firmware names are used where the map has no answer" "network PCI F00D:CAFE, not in the map, driver r8169 of this medium asks for its files: linux-firmware-rtl_nic"
check "and nothing else is picked for these" [ "$pick" = linux-firmware-rtl_nic ]
told "devices that need no firmware are counted, with their drivers" "no firmware needed: 2 devices (drivers nvme)"
# Every device of every fixture: its ids are shown, or it is one of the number that need none.
for f in $MACHINES/*.txt; do
	plan "$f"
	shown=0 devices=0
	for m in $(sed -n 's/^device \([^ ]*\).*/\1/p' "$f"); do
		devices=$((devices + 1))
		ids=$(printf '%s\n' "$m" | sed -n -e 's/^pci:v0000\(....\)d0000\(....\)sv.*/PCI \1:\2/p' -e 's/^usb:v\(....\)p\(....\)d.*/USB \1:\2/p')
		if has "$out" "${ids:-$m}"; then shown=$((shown + 1)); fi
	done
	idle=$(printf '%s\n' "$out" | sed -n 's/^    no firmware needed: \([0-9]*\) devices.*/\1/p')
	check "$(basename "$f" .txt): none of its $devices devices is dropped ($shown by their ids, ${idle:-0} that need none)" [ $((shown + ${idle:-0})) = "$devices" ]
done

# --- 4. This machine: described from /sys, by the ids of its devices. ---
# device <bus> <address> <modalias> [<driver> <firmware file>...]
device() {
	d=$F/sys/bus/$1/devices/$2; mkdir -p "$d"; echo "$3" > "$d/modalias"
	echo SERIAL-4711 > "$d/serial"; echo 02:00:5e:47:11:00 > "$d/address"; echo "Somebody's telephone" > "$d/product"
	[ $# -gt 3 ] || return 0
	mkdir -p "$F/sys/bus/$1/drivers/$4" "$F/sys/module/$4"
	ln -sfn "$F/sys/module/$4" "$F/sys/bus/$1/drivers/$4/module"; ln -sfn "$F/sys/bus/$1/drivers/$4" "$d/driver"
	drv=$4; shift 4; printf '%s\n' "$@" > "$F/modinfo.$drv"
}
modalias() { sed -n "s/^device \([^ ]*$1[^ ]*\).*/\1/p" $MACHINES/intel-be200.txt; }
device pci 0000:00:02.0 "$(modalias d00007D55)"
device pci 0000:00:14.3 "$(modalias d0000272B)"
device usb 3-10:1.0 "$(modalias v8087p0036)"
device pci 0000:01:00.0 "$(modalias d0000A80C)" nvme
plan; bare=$pick
check "this machine: its devices give the pick, with none of their drivers loaded" [ "$(sorted "$pick")" = "intel-ucode linux-firmware-i915 linux-firmware-intel linux-firmware-xe " ]
check "this machine: plan does not say that it is a test" lacks "$out" "TEST:"
device pci 0000:00:14.3 "$(modalias d0000272B)" iwlwifi iwlwifi-gl-c0-fm-c0-101.ucode rtl_nic/not-of-this-device.fw
plan
check "this machine: the same pick once a driver is loaded: the ids decide, not the modules" [ "$pick" = "$bare" ]
check "this machine: no serial number, hardware address or device name is shown" [ "$(printf '%s\n' "$out" | grep -c -e SERIAL -e 02:00:5e -e telephone -e 0000:00)" = 0 ]
device pci 0000:02:00.0 pci:v0000F00Dd0000CAFEsv00000000sd00000000bc02sc00i00 r8169 rtl_nic/rtl8168h-2.fw
plan
check "this machine: a device not in the map, by the files its driver on this medium asks for" has "$pick" linux-firmware-rtl_nic
sed -i 's/fpu vme/fpu hypervisor vme/' $F/cpuinfo
plan
check "this machine, virtual: no microcode, and plan says why" has "$(only "$pick" ucode)$out" "    processor GenuineIntel, in a virtual machine: no microcode"
mv $MAP $MAP.away; plan
check "without the map the installer refuses: it never guesses" refused "installer: no $MAP on this medium"
run
check "and run refuses before the disk is touched" [ "$rc $(grep -c os-data-init $F/calls)" = "1 0" ]
mv $MAP.away $MAP
rm -rf $F/sys/bus/*/devices/*

# --- 5. run: the index first, then the disk, then exactly the pick. ---
# installed: the packages of the real `apk add`
installed() { grep '^apk ' $F/calls | grep -v -e --simulate | sed -n 's/^.* add \(.\+\)$/\1/p' | head -n1; }
# The fixed lists of the installer: the base set, the network, time and log (T11.21), sudo
# (T03.4), the login (T08.1), which the same call installs, in this order.
base="$(sed -n -e 's/^BASE_PACKAGES="\(.*\)"$/\1/p' -e 's/^NETWORK_PACKAGES="\(.*\)"$/\1/p' -e 's/^DOAS_PACKAGES="\(.*\)"$/\1/p' -e 's/^LOGIN_PACKAGES="\(.*\)"$/\1/p' /src/overlay/usr/sbin/installer | tr '\n' ' ')"
for id in intel-realtek amd-mediatek; do
	plan $MACHINES/$id.txt
	run --described-machine $MACHINES/$id.txt
	n=$(grep -n -m1 -e --simulate $F/calls | cut -d: -f1); l=$(grep -n -m1 '^os-data-init --yes' $F/calls | cut -d: -f1)
	check "$id: run asks the package index for the pick before it lays the disk out" [ "${n:-9999}" -lt "${l:-0}" ]
	check "$id: of the index it asks exactly what the install then asks for" [ "$(sed -n 's/^apk .* add --simulate //p' $F/calls)" = "$(installed)" ]
	check "$id: the firmware it installs is exactly the pick, without linux-firmware-none" [ "$(only "$(installed)" '^linux-firmware|ucode')" = "$(sorted "$pick")" ]
	check "$id: the rest of the base set is installed as before" [ "$(sorted "$(printf '%s\n' $(installed) | grep -vE '^linux-firmware|ucode')")" = "$(sorted "$(printf '%s\n' $base | grep -vx linux-firmware-none)")" ]
	check "$id: the output of run has the pick and says that it is a test" has "$out" "NOT FOR THIS ONE
  firmware packages: $pick"
done
run --described-machine $MACHINES/empty.txt
check "empty: linux-firmware-none is installed, no other firmware" [ "$(only "$(installed)" '^linux-firmware|ucode')" = "linux-firmware-none " ]
check "empty: the index is not asked" [ "$(grep -c -e --simulate $F/calls)" = 0 ]
printf 'machine-description 1\ncpu GenuineIntel\n' > $F/cpu.txt
run --described-machine $F/cpu.txt
check "microcode alone: linux-firmware-none stays, or linux-lts would pull every firmware package" [ "$(only "$(installed)" '^linux-firmware|ucode')" = "intel-ucode linux-firmware-none " ]
printf 'ERROR: unable to select packages:\n  linux-firmware-xe (no such package)\n' > $F/no-index
run --described-machine $MACHINES/intel-realtek.txt
check "a pick the index cannot give: refused, with what apk says" refused "linux-firmware-xe (no such package)"
check "a pick the index cannot give: the refusal names the reason" has "$out" "cannot give what this install asks for: the base system, the firmware packages of this machine ("
check "a pick the index cannot give: the disk is not touched" [ "$(grep -c -e '^os-data-init' -e '^mount ' -e '^cryptsetup' $F/calls)" = 0 ]
check "a pick the index cannot give: asked once, not three times" [ "$(grep -c -e --simulate $F/calls)" = 1 ]
# What apk says without a network: the missing index, then every package as unknown.
printf 'WARNING: fetching https://mirror.invalid/main: temporary error (try again later)\nERROR: unable to select packages:\n  linux-firmware-xe (no such package)\n' > $F/no-index
run --described-machine $MACHINES/intel-realtek.txt
check "a network that fails: tried three times, then refused before the disk is touched" [ "$rc $(grep -c -e --simulate $F/calls) $(grep -c os-data-init $F/calls)" = "1 3 0" ]
rm $F/no-index

# --- 6. run: a disk without room for the system is refused before it is touched (T05.12). ---
sizes() { printf '(1/2) Installing x (1-r0)\nNeed to download %s of packages.\nAfter this operation, %s of additional disk space will be used.\nOK: %s in 2 packages\n' "$1" "$2" "$2" > $F/sizes; }
disk_of() { echo $(($1 * 1048576 + ${2:-0})) > $F/bytes; }
touched() { grep -c -e '^os-data-init' -e '^mount ' -e '^cryptsetup' $F/calls; }
needs() { printf '%s\n' "$out" | sed -n 's/.* needs a disk of \([0-9]*\) MiB at least .*/\1/p'; }
sizes "205.0 MiB" "264.9 MiB"; disk_of 1000
run --described-machine $MACHINES/intel-realtek.txt
need=$(needs)
check "a disk of 1000 MiB: refused, and the disk is not touched" [ "$rc $(touched)" = "1 0" ]
check "... and the message has both sizes, what takes them, and that nothing was changed" \
	has "$out" "installer: run: /dev/vdq has 1000 MiB, and this system needs a disk of $need MiB at least (its packages take 265 MiB, their files, kept for rang rollback, 205 MiB); refusing before touching the disk"
check "... that is more than the ESP, the packages and their files: $need MiB" [ "${need:-0}" -gt $((512 + 265 + 205)) ]
asked=$(sed -n 's/^apk .* add --simulate --interactive //p' $F/calls)
disk_of "$need" -1; run --described-machine $MACHINES/intel-realtek.txt
check "a byte less than it says: refused" [ "$rc $(touched)" = "1 0" ]
disk_of "$need"; run --described-machine $MACHINES/intel-realtek.txt
check "as much as it says: the install begins" [ "$(touched)" -gt 0 ]
check "the packages it asked about are those it installs" [ "$(sorted "$asked")" = "$(sorted "$(installed)")" ]
disk_of 1000; run --described-machine $MACHINES/empty.txt; bare=$(needs)
check "without firmware the boot image needs less, and so does the system: ${bare:-?} MiB, not $need" [ "${bare:-9999}" -lt "$need" ]
disk_of "$bare"; run --described-machine $MACHINES/empty.txt
check "... and with that much the install begins" [ "$(touched)" -gt 0 ]
sizes "0.5 GiB" "1.2 GiB"; run --described-machine $MACHINES/intel-realtek.txt
check "sizes in GiB are understood" has "$out" "(its packages take 1229 MiB, their files, kept for rang rollback, 512 MiB)"
echo "ERROR: no answer" > $F/sizes; run --described-machine $MACHINES/intel-realtek.txt
check "apk cannot say it: asked three times, that is said, and the install begins as before" \
	eval '[ "$(grep -c -e --interactive $F/calls)" = 3 ] && [ "$(touched)" -gt 0 ] && has "$out" "NOTE: whether /dev/vdq is large enough could not be found out beforehand"'
rm $F/bytes $F/sizes

# --- 7. The description in a file is for tests only. ---
echo "console=ttyS0 quiet" > $F/cmdline
plan $MACHINES/intel-be200.txt
check "without os.test=1 plan refuses a described machine" refused "for tests only"
run --described-machine $MACHINES/intel-be200.txt
check "without os.test=1 run refuses it, before the disk is touched" [ "$rc $(has "$out" "for tests only" && echo said) $(grep -c os-data-init $F/calls)" = "1 said 0" ]
printf 'disk = "/dev/vdq"\nconfirm_name = "vdq"\npassphrase_file = "%s"\nuser = "tester"\nuser_password_file = "%s"\ndescribed_machine = "%s"\ndescribed = "%s"\n' \
	$F/pass $F/userpass $MACHINES/intel-be200.txt $MACHINES/intel-be200.txt > $F/answers.toml
test_system
: > $F/calls
described=$MACHINES/intel-be200.txt DESCRIBED_MACHINE=$MACHINES/intel-be200.txt installer run --answers $F/answers.toml > $F/out 2>&1 < /dev/null
check "neither an answers file nor the environment can name one" [ "$(grep -c TEST: $F/out) $(only "$(installed)" '^linux-firmware')" = "0 linux-firmware-none " ]
printf 'pci 1234\n' > $F/bad.txt; plan $F/bad.txt
check "a file that is not a description is refused" refused 'its first line is not "machine-description 1"'
printf 'machine-description 1\ncpu GenuineIntel\nfirmware x\n' > $F/bad.txt; plan $F/bad.txt
check "a line that is not understood is refused, not skipped" refused "line 3 is not understood"

# --- 8. The map. ---
out=
check "the map is of the recipe's Alpine branch ($ALPINE_BRANCH)" grep -q "^# branch=$ALPINE_BRANCH " $MAP
absent=$(awk 'NR == FNR { if ($0 !~ /^#/) have[$1] = 1; next }
	/^#/ { next }
	$1 == "file" { p[$2] = 1; next }
	$3 !~ /^[-?!=]/ { n = split($3, a, ","); for (i = 1; i <= n; i++) p[a[i]] = 1 }
	END { p["amd-ucode"] = p["linux-firmware-amd-ucode"] = 1; for (x in p) if (!(x in have)) print x }' $TABLE $MAP)
check "every package the map names exists in the branch (absent:${absent:- none})" [ -z "$absent" ]
pins=$(cat /src/recipe/*.lock | awk '$1 == "linux-lts" { k = $2 } $1 ~ /^linux-firmware/ { f = $2 } END { print "kernel=" k " firmware=" f }')
grep -q "^# branch=.* $pins\$" $MAP || echo "note - the map was made from other versions than the lock files pin ($pins): scripts/firmware-map"

if [ $fail -eq 0 ]; then echo "installer-firmware.sh: all checks passed"; else echo "installer-firmware.sh: FAILURES above"; fi
exit $fail
