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
# The two programs a set layout calls: what they were given.
printf '#!/bin/sh\ncat > /tmp/loaded\n' > /usr/bin/loadkmap
rm -f /sbin/loadkmap; chmod 755 /usr/bin/loadkmap
printf '#!/bin/sh\necho made >> /tmp/image; exit "$(cat /tmp/image-rc 2>/dev/null || echo 0)"\n' > /usr/libexec/os/boot-image
chmod 755 /usr/libexec/os/boot-image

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
echo 1 > /tmp/image-rc
out=$($kb set de 2>&1); rc=$?
check "when that fails it is said, with what the passphrase is typed with" eval '[ $rc -eq 1 ] && echo "$out" | grep -q "is asked with the layout it had"'
rm -rf /etc/kernel /tmp/image-rc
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
for how in "--keyboard nosuch" "--answers /tmp/answers"; do
	echo 'keyboard = "nosuch"' > /tmp/answers
	out=$(installer run $how 2>&1); rc=$?
	check "installer run $how: a layout there is not is refused before the disk is touched" eval \
		'[ $rc -eq 1 ] && echo "$out" | grep -q "run: refusing before touching the disk: there is no keyboard layout .nosuch."'
done

[ "$fail" -eq 0 ] && echo "PASS - keyboard-table" || echo "FAIL - keyboard-table"
exit $fail
