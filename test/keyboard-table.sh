#!/bin/sh
# F95, without a VM: the keyboard layouts the installer offers (cli/data/keyboard/layouts) and
# the program that sets one, in a container with the two packages the layouts come from.
#   1. each line of the table names a console map and an xkb layout that exist, and both give
#      the same characters for the same keys; every printable character of ASCII can be typed,
#      with the same keys on both sides, and every character of a recovery key without a dead
#      key (test/keyboard-table.py);
#   2. /usr/libexec/os/keyboard and the installer's verbs around it, on a tree and a state of
#      this test: what is written, what is refused, what a login shell exports.
# Needs docker and the network (the packages).
set -u
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"

if [ "${1:-}" != in-container ]; then
	# The package versions of the image where a lock has them.
	bkeymaps=$(sed -n 's/^kbd-bkeymaps \([^ ]*\) .*/\1/p' "$ROOT/recipe.lock")
	xkb=$(sed -n 's/^xkeyboard-config \([^ ]*\) .*/\1/p' "$ROOT/recipe/desktop.lock")
	[ -n "$bkeymaps" ] && [ -n "$xkb" ] || { echo "FAIL - no kbd-bkeymaps or xkeyboard-config in the locks"; exit 1; }
	docker run --rm -v "$ROOT":/src:ro "alpine:${ALPINE_BRANCH#v}" sh -c \
		'i=0; until apk add -q --no-cache "$1" "$2" busybox-openrc libxkbcommon python3; do i=$((i + 1)); [ $i -lt 3 ] || exit 1; sleep 2; done; sh /src/test/keyboard-table.sh in-container' \
		- "kbd-bkeymaps=$bkeymaps" "xkeyboard-config=$xkb"
	exit
fi

fail=0
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*"; fail=1; }
check() { desc=$1; shift; if "$@" >/dev/null 2>&1; then ok "$desc"; else bad "$desc"; fi; }

# ---- 1 ----
table=$ROOT/cli/data/keyboard/layouts
python3 -I "$TESTDIR/keyboard-table.py" "$table" "$ROOT/overlay/usr/libexec/os/os-data-init" || fail=1

# ---- 2 ----
# As on the installed system, whose /etc/os-release has another ID than the product's.
share=/usr/share/$PRODUCT_ID/keyboard
mkdir -p "$share/maps" /usr/libexec/os
cp "$table" "$share/layouts"
sed "s|@PRODUCT_ID@|$PRODUCT_ID|g" "$ROOT/cli/data/keyboard/keyboard" > /usr/libexec/os/keyboard
chmod 755 /usr/libexec/os/keyboard
check "this system has the name of another one, as the installed system has" eval '! grep -qx "ID=$PRODUCT_ID" /etc/os-release'
names=$(grep -v '^#' "$table" | cut -f1)
grep -v '^#' "$table" | while read -r name map rest; do cp "/usr/share/bkeymaps/${map%%-*}/$map.bmap.gz" "$share/maps/$name.bmap.gz"; done
kb=/usr/libexec/os/keyboard
[ "$(id -u)" = 0 ] || { bad "root is needed"; exit 1; }
# The programs a set layout calls. loadkmap: what it was given; it fails while /tmp/load-fails is
# there. tty: the terminal in /tmp/tty, none without that file. boot-image: an "image" that is
# microcode and an initramfs with what /etc/keymap has; /tmp/image-how says how it ends.
image=$(sed -n 's/^IMAGE=//p' /usr/libexec/os/keyboard)
check "the image looked into is the one boot-image makes" [ -n "$image" -a "$image" = "$(. /dev/stdin <<X
$(grep -E '^(FLAVOR|ESP|IMAGE)=' "$ROOT/templates/boot-image")
echo "\$IMAGE"
X
)" ]
mkdir -p /boot "${image%/*}" /etc/mkinitfs /etc/runlevels/boot; echo microcode > /boot/intel-ucode.img; : > /etc/mkinitfs/mkinitfs.conf
rm -f /sbin/loadkmap /usr/bin/tty
cat > /usr/bin/loadkmap <<'STUB'
#!/bin/sh
[ ! -e /tmp/load-fails ] || exit 1
cat > /tmp/loaded
STUB
cat > /usr/bin/tty <<'STUB'
#!/bin/sh
cat /tmp/tty 2>/dev/null || { echo "not a tty"; exit 1; }
STUB
cat > /usr/bin/objcopy <<'STUB'
#!/bin/sh
cp "$4" "$5"
STUB
cat > /usr/libexec/os/boot-image <<'STUB'
#!/bin/sh
echo made >> /tmp/image
how=$(cat /tmp/image-how 2>/dev/null)
case $how in before) exit 1 ;; nothing) exit 0 ;; esac
t=$(mktemp -d); mkdir -p "$t/etc"; : > "$t/init"
[ ! -d /etc/keymap ] || cp -R /etc/keymap "$t/etc/"
(cd "$t" && find . | cpio -o -H newc 2>/dev/null | gzip) | cat /boot/intel-ucode.img - > /boot/efi/Alpine/linux-lts.efi
rm -rf "$t"
case $how in after) exit 1 ;; unreadable) echo > /boot/efi/Alpine/linux-lts.efi ;; esac
STUB
chmod 755 /usr/bin/loadkmap /usr/bin/tty /usr/bin/objcopy /usr/libexec/os/boot-image

check "keyboard list: the names of the table" [ "$($kb list | cut -f1)" = "$names" ]
tree=/tmp/tree
mkdir -p $tree/etc/conf.d $tree/etc/init.d $tree/etc/runlevels/boot
cp /etc/init.d/loadkmap $tree/etc/init.d/; cp /etc/conf.d/loadkmap $tree/etc/conf.d/
find $tree | sort > /tmp/before; cksum $tree/etc/conf.d/loadkmap >> /tmp/before
check "keyboard set --root <tree> us: nothing changes in it" eval \
	'$kb set --root $tree us && { find $tree | sort; cksum $tree/etc/conf.d/loadkmap; } | cmp - /tmp/before'
wrong=
for n in $names; do
	[ "$n" != us ] || continue
	$kb set --root $tree "$n" && [ "$(ls -A $tree/etc/keymap)" = "$n.bmap.gz" ] && cmp -s "$tree/etc/keymap/$n.bmap.gz" "$share/maps/$n.bmap.gz" || wrong="$wrong $n"
done
check "keyboard set --root <tree>, one layout after the other: /etc/keymap has its map and no other file (not:${wrong:- none})" [ -z "$wrong" ]
check "the service loadkmap is enabled, and its configuration names no layout" eval \
	'[ "$(readlink $tree/etc/runlevels/boot/loadkmap)" = /etc/init.d/loadkmap ] && ! grep -qw jp $tree/etc/conf.d/loadkmap'
check "nothing was loaded and no boot image made for a tree" [ ! -e /tmp/loaded -a ! -e /tmp/image ]
$kb set --root $tree us
check "back to us: no map, no service" [ ! -e $tree/etc/keymap -a ! -e $tree/etc/runlevels/boot/loadkmap ]
for n in nosuch "" IT "../../it" "i*"; do
	out=$($kb set "$n" 2>&1); rc=$?
	check "keyboard set '$n' is refused, nothing is written" [ $rc -eq 1 -a -n "$out" -a ! -e /etc/keymap -a ! -e /tmp/loaded ]
done

# This system: a medium (no kernel command line of its own), then an installed one.
mkdir -p /etc/runlevels/boot
$kb set it > /dev/null
check "keyboard set it, on the medium: loaded on the console, no boot image" eval 'zcat "$share/maps/it.bmap.gz" | cmp - /tmp/loaded && [ ! -e /tmp/image ]'
mkdir -p /etc/kernel; echo words > /etc/kernel/cmdline
$kb set fi > /dev/null; rc=$?
check "on the installed system the boot image is made again" [ "$rc:$(cat /tmp/image)" = 0:made ]
# try <how boot-image ends> <layout>: $rc and $out of keyboard set.
try() { echo "$1" > /tmp/image-how; out=$($kb set "$2" 2>&1); rc=$?; rm -f /tmp/image-how; }
# both <layout> <layout>: the message names the two, and the command to type again for the first.
both() { echo "$out" | grep -q "with the layout $1 or with $2:" && echo "$out" | grep -q "run as root: $kb set $1\$"; }
try before de
check "boot-image fails before the image is written: status 1, either layout may be asked, and what to type again" eval '[ $rc -eq 1 ] && both de fi'
check "nothing says that all is well, or which of the two it is" eval '! echo "$out" | grep -q "is set\. \|still"'
try nothing de
check "the same again, boot-image ends well without making an image: status 1, and what the image has" eval '[ $rc -eq 1 ] && both de fi && echo "$out" | grep -q "the one this system starts from has fi"'
try after de
check "boot-image fails after the image was replaced: status 1, either may be asked" eval '[ $rc -eq 1 ] && both de fi'
try ok de
check "and once more, with nothing in the way: status 0" eval '[ $rc -eq 0 ] && echo "$out" | grep -q "de is set\."'
try before de
check "a layout the image has already: nothing to say about it, whatever boot-image does" [ $rc -eq 0 ]
try unreadable it
check "an image that cannot be looked into: status 1, either may be asked" eval '[ $rc -eq 1 ] && both it de && echo "$out" | grep -q "not known"'
try ok us
check "us: an image without a map" [ $rc -eq 0 ]
try nothing it
check "from us, no image made: status 1, us is named" eval '[ $rc -eq 1 ] && both it us'
try ok de
rm -rf /etc/kernel

# A layout that cannot be loaded.
on() { if [ -n "$1" ]; then echo "$1" > /tmp/tty; else rm -f /tmp/tty; fi; }
for t in /dev/tty1 /dev/console; do
	on $t; touch /tmp/load-fails; out=$($kb set it 2>&1); rc=$?; rm /tmp/load-fails
	check "loadkmap fails on $t: status 1, nothing changed, and the layout there is is named" eval \
		'[ $rc -eq 1 ] && [ "$($kb show):$($kb loaded)" = de:de ] && echo "$out" | grep -q "still de"'
done
mv "$share/maps/it.bmap.gz" /tmp/it.map; head -c 200 /tmp/it.map > "$share/maps/it.bmap.gz"; rm -f /tmp/loaded
out=$($kb set it 2>&1); rc=$?
check "a map that cannot be unpacked: the same, and loadkmap is given nothing" [ $rc -eq 1 -a "$($kb show):$($kb loaded)" = de:de -a ! -e /tmp/loaded ]
mv /tmp/it.map "$share/maps/it.bmap.gz"
on /dev/ttyS0; touch /tmp/load-fails; out=$($kb set it 2>&1); rc=$?; rm /tmp/load-fails
check "on a serial line it is set for the next start, and known that the consoles do not have it" eval \
	'[ $rc -eq 0 ] && [ "$($kb show):$($kb loaded)" = it:de ] && echo "$out" | grep -q "do not have it yet"'
$kb set de > /dev/null
check "and loaded with the next one that can be" [ "$($kb show):$($kb loaded)" = de:de ]
# /etc cannot be written: a directory where the new file has to go.
on /dev/tty1; mkdir -p /etc/keymap/.new/it.bmap.gz; out=$($kb set it 2>&1); rc=$?; rm -rf /etc/keymap/.new
check "/etc cannot be written: status 1, /etc and the consoles have what they had" eval \
	'[ $rc -eq 1 ] && [ "$($kb show):$($kb loaded)" = de:de ] && [ "$(ls -A /etc/keymap)" = de.bmap.gz ] && zcat "$share/maps/de.bmap.gz" | cmp - /tmp/loaded'
on ""
service() { (. /etc/conf.d/loadkmap; echo "$KEYMAP"); }
check "the service loads the file that is there" [ "$(service)" = /etc/keymap/de.bmap.gz ]
login() { env -i ${1:+"$1"} sh -c '. /src/cli/data/keyboard/keyboard.sh; env | grep ^XKB | sort | tr "\n" " "'; }
$kb set de-nodeadkeys > /dev/null
check "a login shell exports the xkb layout and variant" [ "$(login)" = "XKB_DEFAULT_LAYOUT=de XKB_DEFAULT_VARIANT=nodeadkeys " ]
$kb set fi > /dev/null
check "a layout without a variant: an empty one" [ "$(login)" = "XKB_DEFAULT_LAYOUT=fi XKB_DEFAULT_VARIANT= " ]
check "a layout that is set already stays" [ "$(login XKB_DEFAULT_LAYOUT=gb)" = "XKB_DEFAULT_LAYOUT=gb " ]
mv /etc/keymap/fi.bmap.gz /etc/keymap/mine.bmap.gz
check "a map of somebody's own: named, nothing exported" [ "$($kb show):$(login)" = "mine:" ]
$kb set us > /dev/null
check "us: nothing exported" [ "$($kb show):$(login)" = "us:" ]

# The installer, on the medium, whose /etc/os-release is the product's.
rm -f /etc/os-release; echo "ID=$PRODUCT_ID" > /etc/os-release
export INSTALLER_STATE_DIR=/tmp/state
cp "$ROOT/overlay/usr/sbin/installer" /usr/sbin/installer
out=$(installer keyboard nosuch 2>&1); rc=$?
check "installer keyboard nosuch: refused, nothing recorded" eval '[ $rc -eq 1 ] && echo "$out" | grep -q "no keyboard layout .nosuch." && [ ! -e /tmp/state ]'
check "installer show keyboard: us when nothing was said" [ "$(installer show keyboard)" = "US English (us)" ]
secrets() {
	mkdir -p /tmp/state; echo x > /tmp/state/passphrase; echo x > /tmp/state/user-password
	printf 'passphrase_file=/tmp/state/passphrase\nuser_password_file=%s\n' "$1" >> /tmp/state/state
}
secrets /tmp/state/user-password
installer keyboard us > /dev/null
check "the layout there was already: what was typed stays" [ -e /tmp/state/passphrase -a -e /tmp/state/user-password ]
out=$(installer keyboard it 2>&1)
check "another layout: both secrets typed with the old one are forgotten, and that is said" eval \
	'[ ! -e /tmp/state/passphrase ] && [ ! -e /tmp/state/user-password ] && [ -z "$(installer get passphrase_file)$(installer get user_password_file)" ] && [ "$(echo "$out" | grep -c "is asked again")" = 2 ]'
echo x > /tmp/own; secrets /tmp/own
installer keyboard de > /dev/null
check "a file somebody gave is not the wizard's to forget" [ "$(installer get user_password_file)" = /tmp/own -a -e /tmp/own ]
check "installer set keyboard: it has a verb of its own" eval '! installer set keyboard it 2>/dev/null && [ "$(installer get keyboard)" = de ]'
rm -rf /tmp/state
echo 'keyboard = "nosuch"' > /tmp/answers
check "installer answers: a layout there is not is refused" eval '! installer answers /tmp/answers && [ -z "$(installer get keyboard)" ]'
echo 'keyboard = "ch-fr"' > /tmp/answers; installer answers /tmp/answers
check "installer answers: a layout is taken" [ "$(installer show keyboard):$($kb show)" = "Swiss French (ch-fr):ch-fr" ]
echo 'keyboard = "gb"' > /tmp/answers; installer answers /tmp/answers
check "but not over one that was chosen" [ "$(installer get keyboard)" = ch-fr ]
# A change that fails, and the same one again.
again() {
	rm -rf /tmp/state; $kb set us > /dev/null; installer keyboard us > /dev/null; secrets /tmp/state/user-password
}
gone() { [ ! -e /tmp/state/passphrase ] && [ ! -e /tmp/state/user-password ] && [ -z "$(installer get passphrase_file)$(installer get user_password_file)" ]; }
for t in /dev/tty1 /dev/console /dev/ttyS0; do
	for fault in map loadkmap; do
		case $t:$fault in /dev/ttyS0:loadkmap) continue ;; esac
		on $t; again
		if [ $fault = map ]; then mv "$share/maps/de.bmap.gz" /tmp/de.map; else touch /tmp/load-fails; fi
		out=$(installer keyboard de 2>&1); rc=$?
		have=$(installer get keyboard):$($kb show):$($kb loaded)
		if [ $fault = map ]; then mv /tmp/de.map "$share/maps/de.bmap.gz"; else rm /tmp/load-fails; fi
		check "installer keyboard de on $t, $fault fails: refused, us is recorded and in force, nothing else is said" eval \
			'[ $rc -eq 1 ] && [ $have = us:us:us ] && ! echo "$out" | grep -q "from now on" && echo "$out" | grep -q "still US English (us)"'
		check "the secrets typed before are gone" gone
		check "Enter may go on, with us" installer keyboard-ready
		secrets /tmp/state/user-password
		installer keyboard de > /dev/null 2>&1
		check "the same layout again, and it works: a secret typed in between is asked again" eval 'gone && [ "$(installer get keyboard):$($kb show):$($kb loaded)" = de:de:de ]'
	done
done
# Chosen on a serial line, not loaded on the console; then somebody sits down at the console.
on /dev/ttyS0; again; touch /tmp/load-fails
out=$(installer keyboard de 2>&1); rc=$?
check "on a serial line a failed loadkmap is no failure; it is said that the screen does not have it" eval \
	'[ $rc -eq 0 ] && [ "$(installer get keyboard)" = de ] && echo "$out" | grep -q "do not have it" && echo "$out" | grep -q "NOTE: this terminal (/dev/ttyS0)" && ! echo "$out" | grep -q "from now on"'
check "there Enter goes on" installer keyboard-ready
on /dev/tty1; out=$(installer keyboard-ready 2>&1); rc=$?
check "on the console it does not, and both layouts are named" eval '[ $rc -eq 1 ] && echo "$out" | grep -q "US English (us) now" && echo "$out" | grep -q "German (de)"'
# The first screen itself: the layout fails, Enter alone; then it is refused no more.
rm /tmp/load-fails; again; touch /tmp/load-fails; cp "$ROOT/overlay/usr/libexec/os/installer-wizard" /tmp/wizard
out=$(printf 'de\n' | sh /tmp/wizard 2>&1)
check "the first screen, loadkmap fails: it stays, and names the layout there is" eval \
	'[ "$(echo "$out" | grep -c "Keyboard layout: US English (us)")" = 2 ] && ! echo "$out" | grep -q "Try it"'
rm /tmp/load-fails
on ""; rm -rf /tmp/state
for how in "--keyboard nosuch" "--answers /tmp/answers"; do
	echo 'keyboard = "nosuch"' > /tmp/answers
	out=$(installer run $how 2>&1); rc=$?
	check "installer run $how: a layout there is not is refused before the disk is touched" eval \
		'[ $rc -eq 1 ] && echo "$out" | grep -q "run: refusing before touching the disk: there is no keyboard layout .nosuch."'
done

[ "$fail" -eq 0 ] && echo "PASS - keyboard-table" || echo "FAIL - keyboard-table"
exit $fail
