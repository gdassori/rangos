#!/bin/sh
# T08.22: the desktop as a choice of the installer: the plan with its size, the flag, the
# answers file, the wizard's answer, and which packages an install then asks apk for. No
# virtual machine, no disk, no network: the installer runs in a container of the image's own
# Alpine branch, with stand-ins for every program that could touch a disk (as in
# test/installer-firmware.sh). What the installed system does with it: test/desktop-installed.sh.
#
# Usage: test/installer-desktop.sh
set -u

if [ -z "${INSTALLER_DESKTOP_FIXTURE:-}" ]; then
	set -e
	TESTDIR=$(cd "$(dirname "$0")" && pwd)
	ROOT=$(dirname "$TESTDIR")
	. "$ROOT/recipe.conf"
	exec docker run --rm --network none -e INSTALLER_DESKTOP_FIXTURE=1 -v "$ROOT":/src:ro \
		"alpine:${ALPINE_BRANCH#v}" sh /src/test/installer-desktop.sh
fi

# ---- in the container ----
F=/fix
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
# check <description> <command...>
check() { desc=$1; shift; if "$@"; then ok "$desc"; else bad "$desc"; printf '%s\n' "$out" | sed 's/^/  | /'; fi; }
has() { case "$1" in *"$2"*) return 0 ;; *) return 1 ;; esac; }
. /src/recipe.conf

mkdir -p $F/sys/bus/pci/devices $F/sys/bus/usb/devices /stub /usr/libexec/os /etc/os /usr/share/testos
printf 'ID=testos\nPRETTY_NAME="Test"\n' > /etc/os-release
mkdir -p /etc/os; printf 'ALPINE_MIRROR=%s\nALPINE_BRANCH=%s\n' "$ALPINE_MIRROR" "$ALPINE_BRANCH" > /etc/os/apps-sysroot.conf
sed -e 's#/sys/#/fix/sys/#g' -e 's#/proc/cpuinfo#/fix/cpuinfo#g' /src/overlay/usr/sbin/installer > /usr/sbin/installer
chmod 755 /usr/sbin/installer
: > $F/cpuinfo
printf pass > $F/pass; echo pass > $F/userpass
mknod /dev/vdq b 240 0 && mknod /dev/vdq1 b 240 1 || exit 1
# The list as build.sh writes it.
sed -n '/^desktop_packages() {$/,/^}$/p' /src/build.sh > $F/packages.sh
sed -n '/^desktop_services() {$/,/^}$/p' /src/build.sh > $F/services.sh
. $F/packages.sh
. $F/services.sh
desktop_packages > /usr/share/testos/desktop.packages
desktop_services > /usr/share/testos/desktop.services
list=$(paste -sd ' ' - < /usr/share/testos/desktop.packages)
services=$(paste -sd ' ' - < /usr/share/testos/desktop.services)

# $F/calls: every call. The real `apk add` fails (the run then ends); a simulated one says a
# size, a larger one with sway in it, or fails as it does without a network ($F/offline), for a
# package there is none of (no-such-package), and, with $F/conflict, for sway beside the base system.
cat > /stub/stand-in <<'STUB'
#!/bin/sh
echo "${0##*/} $*" >> /fix/calls
case ${0##*/} in
	mountpoint) exit 1 ;;
	blockdev) cat /fix/bytes 2>/dev/null; exit ;;
	apk) case " $* " in
		*" --initdb add ") exit 0 ;;
		*" --simulate "*)
			[ ! -e /fix/offline ] || { printf 'WARNING: fetching: temporary error\nERROR: unable to select packages:\n'; exit 1; }
			case " $* " in *" no-such-package "*) printf 'ERROR: unable to select packages:\n  no-such-package (no such package):\n    required by: world[no-such-package]\n'; exit 1 ;; esac
			case "$([ ! -e /fix/conflict ] || echo " $*") " in *" alpine-base "*" sway "*) printf 'ERROR: unable to select packages:\n  sway-1: breaks: world[alpine-base]\n'; exit 1 ;; esac
			case " $* " in *" sway "*) echo "OK: 1.0 GiB in 258 packages" ;; *) echo "OK: 313.8 MiB in 170 packages" ;; esac
			exit 0 ;;
	esac
	exit 1 ;;
esac
exit 0
STUB
chmod 755 /stub/stand-in
for n in mountpoint blockdev mount umount cryptsetup apk; do ln -s stand-in /stub/$n; done
ln -s /stub/stand-in /usr/libexec/os/os-data-init
printf '#!/bin/sh\n' > /stub/sleep; chmod 755 /stub/sleep
export PATH=/stub:/usr/sbin:/usr/bin:/sbin:/bin

plan() { : > $F/calls; out=$(installer plan --disk /dev/vdq "$@" 2>&1); rc=$?; }
run() {
	: > $F/calls
	out=$(installer run --disk /dev/vdq --confirm-name vdq --user tester --passphrase-file $F/pass \
		--user-password-file $F/userpass "$@" 2>&1 < /dev/null); rc=$?
}
fresh() { rm -rf /run/installer $F/offline $F/conflict; }
# asked: the packages of the real `apk add`; simulated: how often apk was only asked.
asked() { grep '^apk ' $F/calls | grep -v -e --simulate | sed -n 's/^.* add \(.\+\)$/\1/p' | head -n1; }
simulated() { grep -c -e --simulate $F/calls; }
# same: apk was asked once beforehand, for the words of the real `apk add` and no others.
same() { [ "$(sed -n 's/^apk .* add --simulate //p' $F/calls)" = "$(asked)" ]; }
# refused <text>: run ended with that and has called nothing that lays out a disk.
refused() { [ "$rc $(grep -c -e '^os-data-init --yes' -e '^mount ' -e '^cryptsetup' $F/calls)" = "1 0" ] && has "$out" "$1" && has "$out" "refusing before touching the disk"; }
fixed="$(sed -n -e 's/^BASE_PACKAGES="\(.*\)"$/\1/p' -e 's/^NETWORK_PACKAGES="\(.*\)"$/\1/p' -e 's/^DOAS_PACKAGES="\(.*\)"$/\1/p' -e 's/^LOGIN_PACKAGES="\(.*\)"$/\1/p' /src/overlay/usr/sbin/installer | tr '\n' ' ')"
sorted() { printf '%s\n' $1 | sort | tr '\n' ' '; }
with() { [ "$(sorted "$(asked)")" = "$(sorted "$fixed $list")" ]; }
without() { [ "$(sorted "$(asked)")" = "$(sorted "$fixed")" ]; }

out=$list
check "the list is that of the recipe, with sway and without greetd, which every system has: $list" \
	[ "$(sorted "$PACKAGES_core_hw greetd $list")" = "$(sorted "$PACKAGES_desktop")" ]
check "and the services of the desktop are the ones core-hw does not enable: $services" \
	[ "$(sorted "$SERVICES_DEFAULT_core_hw $services")" = "$(sorted "$SERVICES_DEFAULT_desktop")" ]
if [ "$(sed -n 's/^DESKTOP_DEFAULT=//p' /src/overlay/usr/sbin/installer)" = no ]; then
	plan
	check "Done-check: the plan says so when there is no desktop, and asks the index nothing" has "$out/$(simulated)" "  desktop: no, a text session/0"
	run
	check "Done-check: an installation that says nothing asks apk for what it did before, package for package" without
	check "and asks the index nothing beforehand" [ "$(simulated)" = 0 ]
else
	run
	check "an installation that says nothing has the desktop (DESKTOP_DEFAULT)" with
fi
plan --desktop yes
check "Done-check: the plan has the desktop with its size and its packages" \
	has "$out" "  desktop: yes, 710 MiB more on the disk, in 88 packages
    packages: $list"
: > $F/offline; plan --desktop yes
check "without a network the plan says that the size is not known" has "$rc $out" "size not known: the package mirror does not answer"
run --desktop yes
check "run refuses a desktop that the index cannot give, before the disk is touched" \
	refused "the packages of the desktop ($list)"
fresh
run --desktop yes; check "--desktop yes: exactly the packages of the desktop besides the others" with
check "and the index was asked beforehand for the same words" same
echo 17179869184 > $F/bytes; run --desktop yes; rm $F/bytes
check "what the packages need on the disk is asked for the desktop too (T05.12)" \
	[ "$(sed -n 's/^apk .* add --simulate --interactive //p' $F/calls | sort -u)" = "$(asked)" ]
: > $F/conflict
alone() { apk add --simulate $list > /dev/null; }
check "a desktop that can be had alone and not with the rest" alone
run --desktop yes; check "is refused before the disk is touched, with what apk says" refused "breaks: world[alpine-base]"
fresh
run --desktop=no; check "--desktop=no: none of them" without
run --desktop maybe; check "another word is refused before the disk is touched" has "$rc $(wc -l < $F/calls) $out" "1 0 installer: run: desktop is yes or no, not 'maybe'"

printf '%s\n' 'disk = "/dev/vdq"' 'confirm_name = "vdq"' "passphrase_file = \"$F/pass\"" 'user = "tester"' \
	"user_password_file = \"$F/userpass\"" 'desktop = "yes"' > $F/answers
: > $F/calls; out=$(installer run --answers $F/answers 2>&1 < /dev/null)
check "desktop = \"yes\" in an answers file" with
{ grep -v '^desktop' $F/answers; echo 'packages_extra = "jq no-such-package"'; } > $F/extra
: > $F/calls; out=$(installer run --answers $F/extra 2>&1 < /dev/null); rc=$?
check "an extra package that does not exist is refused before the disk is touched, by its name" refused "  no-such-package (no such package)"
check "and the refusal says where it was asked for" has "$out" "those of packages_extra (jq no-such-package)"
sed -i 's/ no-such-package//' $F/extra; : > $F/calls; out=$(installer run --answers $F/extra 2>&1 < /dev/null)
check "with extra packages alone the index is asked too, for the words of the install" same

fresh; installer answers $F/answers > /dev/null 2>&1
check "the wizard takes it from the answers file" [ "$(installer get desktop)" = yes ]
out=$(installer set desktop maybe 2>&1); check "the wizard refuses another word" [ $? -eq 1 ]
out=$(installer set desktop no 2>&1; installer show desktop); check "and says what is chosen: $out" has "$out" "no: "
run; check "an install from the wizard follows it: no" without
installer set desktop yes; out=$(installer show desktop; installer said)
check "Done-check: chosen in the wizard, with its size: $(echo "$out" | tail -n 1)" has "$out" "the desktop: 710 MiB more on the disk, in 88 packages"
run; check "an install from the wizard follows it: yes" with

if [ $fail -eq 0 ]; then echo "installer-desktop.sh: all checks passed"; else echo "installer-desktop.sh: FAILURES above"; fi
exit $fail
