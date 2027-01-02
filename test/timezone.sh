#!/bin/sh
# F153, without a VM: the time zone of the installed system (D03.6), as the installer asks for it.
#   1. the list on the medium is that of the package tzdata, name by name, and the data is not
#      on the medium;
#   2. what a person types: one zone, several, none; what a keyboard layout suggests;
#   3. the wizard's verbs and the answers file;
#   4. `installer run`: a wrong name and one of several zones are refused with nothing called
#      that lays out a disk; which zone it will be is said; the package is asked for;
#   5. what is written on the installed system, and the time it then is there.
# In a container of the image's Alpine branch without a network, with stand-ins as in
# test/installer-desktop.sh. The list and the package are those of the build in out/. The wizard
# on the screen and the clock of the installed disk: test/installer-views.sh.
set -u

if [ -z "${TIMEZONE_FIXTURE:-}" ]; then
	set -e
	TESTDIR=$(cd "$(dirname "$0")" && pwd)
	ROOT=$(dirname "$TESTDIR")
	. "$ROOT/recipe.conf"
	list=$ROOT/out/rootfs/usr/share/$PRODUCT_ID/timezones
	apk=$ROOT/out/.cache/apk/tzdata-$(sed -n 's/^tzdata \([^ ]*\) .*/\1/p' "$ROOT/recipe.lock").apk
	[ -s "$list" ] && [ -s "$apk" ] || { echo "FAIL - no $list or no $apk: run ./build.sh all first"; exit 1; }
	exec docker run --rm --network none -e TIMEZONE_FIXTURE=1 -v "$ROOT":/src:ro -v "$list":/fix/timezones:ro \
		-v "$apk":/fix/tzdata.apk:ro -v "$ROOT/out/rootfs/usr/share":/fix/share:ro \
		"alpine:${ALPINE_BRANCH#v}" sh /src/test/timezone.sh
fi

# ---- in the container ----
F=/fix
T=/tmp/t
fail=0
out=
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
check() { desc=$1; shift; if "$@"; then ok "$desc"; else bad "$desc"; printf '%s\n' "$out" | sed 's/^/  | /'; fi; }
has() { case "$1" in *"$2"*) return 0 ;; *) return 1 ;; esac; }
# is <wanted> <got>
is() { [ "$1" = "$2" ] || { out="wanted: $1
got:    $2"; return 1; }; }

mkdir -p $T/pkg /stub /usr/libexec/os /etc/os /usr/share/testos/keyboard/maps $T/sys/bus/pci/devices $T/sys/bus/usb/devices
tar -xzf $F/tzdata.apk -C $T/pkg 2>/dev/null
Z=$T/pkg/usr/share/zoneinfo
printf 'ID=testos\nPRETTY_NAME="Test"\n' > /etc/os-release
# The mirror and the branch of the medium, which the installer wants before it changes anything (F35).
printf 'ALPINE_MIRROR=https://example.org/alpine\nALPINE_BRANCH=v0\n' > /etc/os/apps-sysroot.conf
sed -e "s#/sys/#$T/sys/#g" -e "s#/proc/cpuinfo#$T/cpuinfo#g" /src/overlay/usr/sbin/installer > /usr/sbin/installer
chmod 755 /usr/sbin/installer
: > $T/cpuinfo
cp $F/timezones /usr/share/testos/timezones
cp /src/cli/data/keyboard/layouts /usr/share/testos/keyboard/layouts
sed 's|@PRODUCT_ID@|testos|g' /src/cli/data/keyboard/keyboard > /usr/libexec/os/keyboard; chmod 755 /usr/libexec/os/keyboard
printf pass > $T/pass; echo pass > $T/userpass
mknod /dev/vdq b 240 0 && mknod /dev/vdq1 b 240 1 || exit 1
# $T/calls: every call. Whatever would reach a disk, or apk, is only recorded; the real
# `apk add` fails, which ends the run.
cat > /stub/stand-in <<STUB
#!/bin/sh
echo "\${0##*/} \$*" >> $T/calls
case \${0##*/} in mountpoint | apk) exit 1 ;; esac
exit 0
STUB
chmod 755 /stub/stand-in
for n in mountpoint mount umount cryptsetup apk; do ln -s stand-in /stub/$n; done
ln -s /stub/stand-in /usr/libexec/os/os-data-init
printf '#!/bin/sh\n' > /stub/sleep; chmod 755 /stub/sleep
export PATH=/stub:/usr/sbin:/usr/bin:/sbin:/bin

# --- 1. the list ---
(cd $Z && find . -type f -o -type l) | sed -n 's|^\./\([A-Z].*\)|\1|p' | grep -vx Factory | sort > $T/there
cut -f 1 $F/timezones | sort > $T/listed
check "the medium lists the time zones of the package tzdata and no other: $(wc -l < $T/listed) names, $(wc -c < $F/timezones) bytes" cmp -s $T/there $T/listed
check "the data itself is not on the medium" [ ! -e $F/share/zoneinfo ]
check "every country of the package is there" is "$(grep -v '^#' $Z/zone.tab | cut -f 1 | sort -u)" "$(cut -f 2 $F/timezones | grep . | sort -u)"

# --- 2. what is typed ---
# typed <words> <wanted: the zones, with blanks between>
typed() { check "'$1' is ${2:-no time zone}" is "$2" "$(installer timezones "$1" | tr '\n' ' ' | sed 's/ $//')"; }
typed rome Europe/Rome
typed "new york" America/New_York
typed "  NEW  york " America/New_York
typed New_York America/New_York
typed italy Europe/Rome
typed it Europe/Rome
typed Europe/Rome Europe/Rome
typed europe/rome Europe/Rome
typed "são paulo" America/Sao_Paulo
typed istanbul Europe/Istanbul
typed "buenos aires" America/Argentina/Buenos_Aires
typed "port-au-prince" America/Port-au-Prince
typed uk Europe/London
typed britain Europe/London
typed Zürich Europe/Zurich
typed "costa rica" America/Costa_Rica
typed "réunion" Indian/Reunion
typed usa "$(installer timezones us | tr '\n' ' ' | sed 's/ $//')"
typed japan Asia/Tokyo
typed Japan Japan
typed kiev Europe/Kiev
typed utc UTC
typed Etc/GMT-3 Etc/GMT-3
typed etc/gmt+3 Etc/GMT+3
typed germany "Europe/Berlin Europe/Busingen"
typed lisb Europe/Lisbon
typed nowhere ""
typed "" ""
typed "../../etc/passwd" ""
typed ".*" ""
typed 'x"; print "UTC' ""
# layout <name>: as if it had been chosen on the first screen.
layout() { mkdir -p /run/installer; echo "keyboard=$1" > /run/installer/state; }
for l in $(grep -v '^#' /src/cli/data/keyboard/layouts | cut -f 1); do
	layout "$l"
	p=$(installer show timezone | sed -n 's/.*suggests \(.*\))$/\1/p')
	echo "$l:${p:--}"
done > $T/proposed
rm -rf /run/installer
check "what the keyboard layouts suggest: nothing where a layout has many countries or a country many zones" is \
"us:- us-intl:- us-altgr-intl:- us-dvorak:- us-colemak:- gb:Europe/London ie:Europe/Dublin it:Europe/Rome de:Europe/Berlin de-nodeadkeys:Europe/Berlin at:Europe/Vienna ch:Europe/Zurich ch-fr:Europe/Zurich fr:Europe/Paris fr-bepo:Europe/Paris be:Europe/Brussels nl:Europe/Amsterdam es:Europe/Madrid latam:- pt:Europe/Lisbon br:America/Sao_Paulo ca:- ca-eng:- dk:Europe/Copenhagen no:Europe/Oslo se:Europe/Stockholm fi:Europe/Helsinki is:Atlantic/Reykjavik ee:Europe/Tallinn lv:Europe/Riga lt:Europe/Vilnius pl:Europe/Warsaw cz:Europe/Prague cz-qwerty:Europe/Prague sk:Europe/Bratislava sk-qwerty:Europe/Bratislava hu:Europe/Budapest ro:Europe/Bucharest hr:Europe/Zagreb si:Europe/Ljubljana al:Europe/Tirane tr:Europe/Istanbul jp:Asia/Tokyo" \
	"$(tr '\n' ' ' < $T/proposed | sed 's/ $//')"

cut -d : -f 2 $T/proposed | grep -vx -e - | sort -u > $T/names
check "each of them is a time zone" [ -z "$(comm -23 $T/names $T/there)" ]

# --- 3. the wizard's verbs, the answers file ---
verb() { out=$(installer "$@" 2>&1); rc=$?; }
verb show timezone
check "without an answer it is UTC, and that is said" is "UTC, none is chosen" "$out"
verb timezone --proposed
check "a layout that says no country suggests none" has "$rc $out" "1 installer: timezone: the keyboard layout suggests none"
layout it; verb show timezone
check "an Italian keyboard suggests Rome, and it stays UTC until somebody takes it" is "UTC, none is chosen (the keyboard suggests Europe/Rome)/" "$out/$(installer get timezone)"
verb timezone --proposed
check "the button takes it" is "0 Europe/Rome Europe/Rome" "$rc $(installer get timezone) $(installer show timezone)"
verb timezone "--name=new york"
check "a city typed in the form is recorded by its name" is "0 America/New_York ok: the time zone is America/New_York" "$rc $(installer get timezone) $(installer said)"
verb timezone los angeles
check "on a command line it needs no quotes" is "0 America/Los_Angeles" "$rc $(installer get timezone)"
verb timezone --name=nowhere
check "a place that is not known is refused, with what to type" is "1 America/Los_Angeles refused: no time zone 'nowhere'; type a country or a big city" "$rc $(installer get timezone) $(installer said)"
verb timezone --name=germany
check "of several it names them" has "$rc $(installer said)" "1 refused: type the city; 'germany' has 2 time zones: Europe/Berlin, Europe/Busingen"
verb timezone --name=usa
check "of many the first six" has "$rc $(installer said)" "1 refused: type the city; 'usa' has 29 time zones: America/New_York, "
verb timezone --name=
check "an empty field changes nothing" is "1 America/Los_Angeles" "$rc $(installer get timezone)"
verb set timezone Mars
check "\`set\` is no way around that" is "1 America/Los_Angeles" "$rc $(installer get timezone)"
verb timezone utc
check "and back to UTC" is "0 UTC" "$rc $(installer show timezone)"
rm -rf /run/installer
echo 'timezone = "rome"' > $T/wizard.toml; verb answers $T/wizard.toml
check "the wizard takes it from an answers file" is "0 Europe/Rome" "$rc $(installer get timezone)"
echo 'timezone = "Europe/Rom"' > $T/wizard.toml; verb answers $T/wizard.toml
check "and refuses one there is not" has "$rc $out" "1 installer: answers: no time zone 'Europe/Rom'"
rm -rf /run/installer

# --- 4. run ---
run() {
	: > $T/calls
	out=$(installer run --disk /dev/vdq --confirm-name vdq --user tester --passphrase-file $T/pass --user-password-file $T/userpass "$@" 2>&1 < /dev/null); rc=$?
}
file() {
	cat > $T/answers <<ANSWERS
disk = "/dev/vdq"
confirm_name = "vdq"
user = "tester"
passphrase_file = "$T/pass"
user_password_file = "$T/userpass"
timezone = "$1"
ANSWERS
	: > $T/calls; out=$(installer run --answers $T/answers 2>&1 < /dev/null); rc=$?
}
# untouched <text>: refused with that, and nothing at all was called.
untouched() { [ "$rc $(wc -l < $T/calls)" = "1 0" ] && has "$out" "refusing before touching the disk: $1"; }
said() { has "$out" "installer: time zone of the installed system: $1
"; }
run --timezone Europe/Rom
check "Done-check: a wrong name is refused before the disk is touched" untouched "no time zone 'Europe/Rom'"
file Mars/Base
check "Done-check: and so is one of the answers file" untouched "no time zone 'Mars/Base'"
file germany
check "and one that is several" untouched "type the city; 'germany' has 2 time zones"
run
check "without one the output says that it is UTC" said "UTC, none is chosen"
check "the package comes to the installed system with the others, without a zone too" has "$(grep '^apk .* add alpine-base ' $T/calls | head -n 1) " " tzdata "
run --keyboard it
check "with what the keyboard layout suggests" said "UTC, none is chosen (the keyboard suggests Europe/Rome)"
file "new york"
check "a city in the answers file is enough" said America/New_York
run --timezone=Asia/Kolkata
check "and on the command line" said Asia/Kolkata

# --- 5. the installed system ---
# laid <time zone>: what install_timezone leaves in a tree with the package in it.
laid() {
	rm -rf $T/root; mkdir -p $T/root/etc $T/root/usr/share; ln -s $Z $T/root/usr/share/zoneinfo
	out=$( (sed -n '/^install_timezone() {$/,/^}$/p' /usr/sbin/installer; echo install_timezone) > $T/f.sh
		target=$T/root timezone_val=$1; die() { echo "die: $*"; exit 1; }; . $T/f.sh 2>&1)
}
laid America/New_York
check "/etc/localtime is a link to the zone of the package, and /etc/timezone has its name" \
	is "/usr/share/zoneinfo/America/New_York America/New_York" "$(readlink $T/root/etc/localtime) $(cat $T/root/etc/timezone)"
laid ""
check "without a zone neither is written" is "" "$(ls $T/root/etc)"
ln -s $Z /usr/share/zoneinfo; ln -sf /usr/share/zoneinfo/Europe/Rome /etc/localtime
check "a program then has the time of the place, in summer and in winter" \
	is "14:00 CEST 13:00 CET" "$(date -d @1782907200 '+%H:%M %Z') $(date -d @1798632000 '+%H:%M %Z')"

if [ $fail -eq 0 ]; then echo "timezone.sh: all checks passed"; else echo "timezone.sh: FAILURES above"; fi
exit $fail
