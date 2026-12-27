# Runs in the guest (sh), as root, fed by test/launcher-tui.sh over the serial console
# after the here-document that holds the user half. $1 is the default user.
# One "ok   - ..." or "FAIL - ..." line per check. Exit status 1 when a check failed.
user=$1
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
. /etc/os-release

# --- the size of the helper ------------------------------------------------------------------
size=$(stat -c %s /usr/libexec/os/os-launcher)
if [ "$size" -le 1572864 ] 2> /dev/null; then
	ok "stat -c %s /usr/libexec/os/os-launcher: $size (at most 1572864)"
else
	bad "stat -c %s /usr/libexec/os/os-launcher: '$size' (at most 1572864)"
fi

# --- the plain mode, byte for byte -----------------------------------------------------------
# The same command as the Done-check's, its output kept in a file: what is counted is what
# the launcher wrote, not what a console made of it.
printf "tm\t\n" | TERM=dumb rang launcher --plain --dry-run > /tmp/launcher-plain.out 2>&1
rc=$?
sed 's/^/  | /' /tmp/launcher-plain.out
escapes=$(grep -c "$(printf '\033')" /tmp/launcher-plain.out)
controls=$(tr -d '\n -~' < /tmp/launcher-plain.out | wc -c)
if [ "$rc" = 0 ] && [ "$escapes" = 0 ] && [ "$controls" = 0 ] \
	&& grep -Eq '^ *1  tmux +program +run /usr/bin/tmux$' /tmp/launcher-plain.out \
	&& grep -qx 'would run: /usr/bin/tmux' /tmp/launcher-plain.out; then
	ok "plain mode, in a file: the numbered matches, 'would run: /usr/bin/tmux', exit status 0; grep -c ESC is 0, and no byte but printable ASCII and line breaks"
else
	bad "plain mode, in a file: exit status $rc, $escapes line(s) with an ESC, $controls byte(s) that are not printable ASCII"
fi
# Without --dry-run, the input not a terminal: Enter runs the row, its arguments as typed.
ph=/tmp/launcher-plain-home
rm -rf "$ph"
mkdir -p "$ph"
(cd "$ph" && printf "touch touched 'a b; touch pwn'\n" | TERM=dumb HOME=$ph rang launcher --plain > /tmp/launcher-plain.out 2>&1)
rc=$?
if [ "$rc" = 0 ] && [ -e "$ph/touched" ] && [ -e "$ph/a b; touch pwn" ] && [ ! -e "$ph/pwn" ]; then
	ok "plain mode, Enter: the program ran with its two arguments, the quoted one as one word; no shell read it"
else
	bad "plain mode, Enter: exit status $rc; $(tr '\n' '|' < /tmp/launcher-plain.out); $(ls -A "$ph" | tr '\n' '|')"
fi
rm -rf "$ph"

# --- the box on vt1 --------------------------------------------------------------------------
# On the live image nothing logs in there (an installed disk: test/login.py): the launcher is started here on that console, with
# a history of one launch so that its home state has a row, and the cells of vt1 are read
# back. /dev/vcsu1 holds the code point written to each cell, /dev/vcsa1 the glyph the
# kernel stored for it (4 bytes of header, then glyph and attribute): a character the
# console's font lacks is stored as the glyph of a stand-in (`#`, `?`, or U+FFFD's), which
# are written to the first cells afterwards to learn their glyphs.
vt=/dev/tty1
# The code points of the cells of vt1, one a line, as U+XXXX. Through dd: the kernel answers
# a read of this device only when its offset and its size are multiples of 4 (one cell), and
# EINVAL otherwise. hexdump on the device itself asks for 3 bytes first (the C library's
# buffered read asks for one byte less than its caller did, the rest into its own buffer), is
# refused, and still exits 0. What dd says is kept, for a check that finds no cells.
points() { dd if=/dev/vcsu1 bs=4096 2> /tmp/launcher-vcsu.err | hexdump -v -e '1/4 "U+%04X "' | tr ' ' '\n'; }
# why_no_cells: what there is to know when points gives nothing.
why_no_cells() {
	echo "dd of /dev/vcsu1 said: $(tr '\n' '|' < /tmp/launcher-vcsu.err)"
	ls -l /dev/vcsu1 /dev/vcsa1 $vt 2>&1
	echo "as $(id -un), kernel $(uname -r), vt.default_utf8 $(cat /sys/module/vt/parameters/default_utf8 2>&1), the active console $(cat /sys/class/tty/tty0/active 2>&1), vt1 $(stty -F $vt size 2>&1) (rows columns)"
	echo "/dev/vcsa1 gives $(dd if=/dev/vcsa1 bs=4096 2> /dev/null | wc -c) bytes; its header: $(dd if=/dev/vcsa1 bs=4 count=1 2> /dev/null | hexdump -v -e '1/1 "%02x "')(rows, columns, cursor column, cursor row)"
}
# The mark of the selected row and the box's lines.
MARK=U+2588 TL=U+250C H=U+2500 TR=U+2510 V=U+2502 LT=U+251C RT=U+2524 BL=U+2514 BR=U+2518
# For the record, not checked: what the console is before anything is written to it.
echo "vt1 as booted: vt.default_utf8 is $(cat /sys/module/vt/parameters/default_utf8 2> /dev/null); /dev/vcsu1 gives $(points | grep -c .) cells"
# The console reads UTF-8, as it does for the measurements of T08.12 (ESC % G).
printf '\033%%G' > $vt
vh=/tmp/launcher-vt-home
mkdir -p "$vh/.local/state/$ID/launcher"
printf '%s\tprogram\ttmux\ttmux\n' "$(date +%s)" > "$vh/.local/state/$ID/launcher/history.tsv"
HOME=$vh TERM=linux setsid rang launcher < $vt > $vt 2> /tmp/launcher-vt.err &
n=40
while [ "$n" -gt 0 ]; do
	cps=$(points)
	case "$cps" in *"$MARK"*"$BR"*) break ;; esac
	sleep 0.25
	n=$((n - 1))
done
cols=$(stty -F $vt size 2> /dev/null | awk '{ print $2 }')
size=$(stty -F $vt size 2> /dev/null | awk '{ print $1 * $2 }')
got=$(printf '%s\n' "$cps" | grep -c .)
if [ "$got" -gt 0 ] && [ "$got" = "$size" ]; then
	ok "/dev/vcsu1 gives the $got cells of vt1"
else
	bad "/dev/vcsu1 gives $got cells, vt1 has '$size'"
	why_no_cells | sed 's/^/  | /'
fi
echo "vt1 is $(stty -F $vt size 2> /dev/null | awk '{ print $2 "x" $1 }') cells; its lines that are not empty:"
printf '%s\n' "$cps" | awk -v cols="${cols:-80}" '
	function number(hex,    i, n) {
		n = 0
		for (i = 1; i <= length(hex); i++) n = n * 16 + index("0123456789ABCDEF", substr(hex, i, 1)) - 1
		return n
	}
	function utf8(c) {
		if (c < 128) return sprintf("%c", c)
		if (c < 2048) return sprintf("%c%c", 192 + int(c / 64), 128 + c % 64)
		return sprintf("%c%c%c", 224 + int(c / 4096), 128 + int(c / 64) % 64, 128 + c % 64)
	}
	/^U\+/ { c = number(substr($1, 3)); line = line utf8(c); if (c != 32) full = 1; cells++ }
	/^U\+/ && cells % cols == 0 { if (full) { sub(/ +$/, "", line); print "  | " line }; line = ""; full = 0 }'
# cell <code point>: the place of its first cell on vt1, counted from 0; empty when absent.
cell() { printf '%s\n' "$cps" | awk -v want="$1" '$1 == want { print NR - 1; exit }'; }
# glyph <cell>: the glyph byte the kernel stored there.
glyph() { dd if=/dev/vcsa1 bs=1 skip=$((4 + $1 * 2)) count=1 2> /dev/null | hexdump -v -e '1/1 "%02x"'; }
count() { printf '%s\n' "$cps" | grep -cxF "$1"; }
stored=""
for cp in $MARK $TL $H $TR $V $LT $RT $BL $BR; do
	at=$(cell $cp)
	if [ -n "$at" ]; then stored="$stored $cp:$(glyph "$at")"; else stored="$stored $cp:absent"; fi
done
if [ "$(count $MARK)" = 1 ] && [ "$(count $TL)" = 1 ] && [ "$(count $TR)" = 1 ] && [ "$(count $BL)" = 1 ] \
	&& [ "$(count $BR)" = 1 ] && [ "$(count $LT)" = 2 ] && [ "$(count $RT)" = 2 ] && [ "$(count $H)" = 296 ]; then
	ok "the box is on vt1: one mark U+2588, the four corners, two rules, 4 x 74 cells of U+2500"
else
	bad "the box on vt1: U+2588 x$(count $MARK), corners $(count $TL) $(count $TR) $(count $BL) $(count $BR), tees $(count $LT) $(count $RT), U+2500 x$(count $H); $(head -c 300 /tmp/launcher-vt.err | tr '\n' '|')"
fi
# The launcher is ended the way a session ends it; it gives the console back.
pid=$(pidof os-launcher)
[ -n "$pid" ] && kill -TERM $pid
n=20
while [ "$n" -gt 0 ] && [ -n "$(pidof os-launcher)" ]; do
	sleep 0.25
	n=$((n - 1))
done
cps=$(points)
got=$(printf '%s\n' "$cps" | grep -c .)
if [ -n "$pid" ] && [ -z "$(pidof os-launcher)" ] && [ "$got" -gt 0 ] && [ "$(count $MARK)" = 0 ] && [ "$(count $TL)" = 0 ]; then
	ok "SIGTERM ends the launcher on vt1, and the box is gone from the console"
else
	bad "SIGTERM did not end the launcher on vt1 cleanly (pid '$pid', still there: '$(pidof os-launcher)'; of the $got cells read, U+2588 x$(count $MARK), U+250C x$(count $TL))"
fi
# The stand-ins: U+FFFD, `#`, `?` in the first three cells.
printf '\033[H\357\277\275#?' > $vt
standins="$(glyph 0) $(glyph 1) $(glyph 2)"
replaced=""
for s in $stored; do
	case " $standins absent " in *" ${s#*:} "*) replaced="$replaced $s" ;; esac
done
if [ -z "$replaced" ]; then
	ok "on vt1 each is stored as a glyph of its own (code point:glyph$stored), none as a stand-in (the glyphs of U+FFFD, '#', '?': $standins)"
else
	bad "on vt1 stored as a stand-in or absent:$replaced (code point:glyph$stored; the glyphs of U+FFFD, '#', '?': $standins)"
fi
printf '\033[H\033[2J' > $vt

# --- the box in a terminal, as the default user ----------------------------------------------
echo "the login shell of $user in /etc/passwd: $(awk -F: -v u="$user" '$1 == u { print $7 }' /etc/passwd)"
chmod 644 /tmp/launcher-tui-user.sh
su -s /bin/sh "$user" -c 'sh /tmp/launcher-tui-user.sh' || { bad "the user half (exit status $?)"; }
rm -f /tmp/launcher-tui-user.sh
exit $fail
