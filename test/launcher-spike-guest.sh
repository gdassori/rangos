# T08.12 (D08.10): the measurements of the launcher spike. Runs as root in the booted image;
# test/launcher-spike.sh sends this file as the command of one VM run, prefixed with
# `set -- <part>`. It measures and prints; it builds nothing and changes nothing in the image
# (no `apk add`: the one package file it needs, the console font, is fetched into /tmp of the
# running guest and read from there).
#   packages   size, dependencies and download of each launcher candidate on the image's own
#              Alpine branch
#   console    what vt1 can draw (the ten glyphs of D08.10, with the kernel's font and with
#              the console font of D03.7), whether the console takes the 16-colour palette
#              escape, and which bytes Alt+Enter gives a program reading vt1
# Both parts need the network (NET=1). Lines starting with `ok` / `FAIL` are the checks: a
# FAIL is a measurement that could not be taken, or the one hard requirement of the task
# (no glyph replaced with the kernel's own font). Every other line between the BEGIN and END
# markers is a measured value for D08.10.
# The packages part also runs in a container of the same branch
# (`sh test/launcher-spike-guest.sh packages`, with MIRROR and BRANCH in the environment).
part=${1:-}
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }

CANDIDATES="fuzzel bemenu tofi wofi rofi fzf"
# What the desktop variant has before any launcher (D08.3, D08.4): the second base the cost
# of a candidate is counted from.
DESKTOP_BASE="sway foot"

conf=/etc/os/apps-sysroot.conf
if [ -r "$conf" ]; then
	MIRROR=$(sed -n 's/^ALPINE_MIRROR=//p' "$conf" | head -n1)
	BRANCH=$(sed -n 's/^ALPINE_BRANCH=//p' "$conf" | head -n1)
fi
cache=/tmp/launcher-spike-apk
a() { apk --cache-dir "$cache" -X "$MIRROR/$BRANCH/main" -X "$MIRROR/$BRANCH/community" "$@"; }

# index_fetched: the first request waits for the DHCP lease and rides out a transient DNS
# failure (F13). Prints what `apk update` said.
index_fetched() {
	[ -n "${MIRROR:-}" ] && [ -n "${BRANCH:-}" ] || { echo "no mirror or branch: $conf missing, MIRROR and BRANCH unset"; return 1; }
	mkdir -p "$cache"
	i=0
	until upd=$(a update 2>&1); do
		i=$((i + 1))
		[ "$i" -ge 10 ] && { printf '%s\n' "$upd"; return 1; }
		sleep 3
	done
	printf '%s\n' "$upd"
}

# human <bytes>: "<bytes> bytes (<n.n> MiB)".
human() { awk -v b="$1" 'BEGIN { printf "%d bytes (%.1f MiB)", b, b / 1048576 }'; }

# will_install <package>...: the names `apk add --simulate` would install here, one a line
# (its lines are "( 3/50) Installing <name> (<version>)"). Returns 1 when the number of
# names is not the total those lines announce.
will_install() {
	sim=$(a add --simulate "$@" 2>&1)
	printf '%s\n' "$sim" | sed -n 's/^( *[0-9]*\/[0-9]*) Installing \([^ ]*\) (.*$/\1/p'
	[ "$(printf '%s\n' "$sim" | grep -c '^( *[0-9]*/[0-9]*) Installing ')" = \
		"$(printf '%s\n' "$sim" | sed -n 's/^( *[0-9]*\/\([0-9]*\)) Installing .*$/\1/p' | tail -n 1)" ]
}

# sizes <names> <query output>: "<count> <download bytes> <installed bytes>" of the named
# packages, read from `apk query --fields name,file-size,installed-size`.
sizes() {
	printf '%s\n---\n%s\n' "$1" "$2" | awk '
		!sep && $0 == "---" { sep = 1; next }
		!sep { if ($0 != "") want[$0] = 1; next }
		/^Name: / { cur = $2; if (cur in want) n++ }
		/^File-Size: / { if (cur in want) f += $2 }
		/^Installed-Size: / { if (cur in want) s += $2 }
		END { printf "%d %d %d", n, f, s }'
}

packages() {
	echo "=== T08.12 packages BEGIN ==="
	echo "date (UTC): $(date -u +%Y-%m-%d)"
	echo "Alpine branch: ${BRANCH:-?}, mirror: ${MIRROR:-?}, arch: $(apk --print-arch)"
	echo "apk: $(apk --version)"
	if ! upd=$(index_fetched); then
		printf '%s\n' "$upd" | sed 's/^/index: /'
		bad "the package index of the branch was fetched"
		echo "=== T08.12 packages END ==="
		return
	fi
	printf '%s\n' "$upd" | sed 's/^/index: /'
	ok "the package index of $BRANCH was fetched"
	echo "packages installed in this system (the base of the first delta): $(apk info 2>/dev/null | wc -l)"
	desk=$(will_install $DESKTOP_BASE) || desk=""
	echo "the desktop base ($DESKTOP_BASE) adds $(printf '%s\n' "$desk" | sed '/^$/d' | wc -l) packages to this system (the base of the second delta)"
	[ -n "$desk" ] || bad "apk add --simulate $DESKTOP_BASE listed what it would install"

	for p in $CANDIDATES; do
		echo
		echo "--- candidate: $p"
		# From the repositories only: the answer must not depend on what is installed here.
		id=$(a query --from repositories --fields package "$p" 2>/dev/null | sed -n 's/^Package: //p' | head -n1)
		if [ -z "$id" ]; then
			echo "$p: absent from the branch ($BRANCH main and community)"
			ok "$p: recorded as absent from the branch"
			continue
		fi
		echo "$p: package $id"
		a query --from repositories --fields license,repositories "$p" 2>&1 | sed '/^$/d; s/^/  /'
		echo "$p: apk info -s (installed size of the package itself):"
		a info -s "$p" 2>&1 | sed '/^$/d; s/^/  /'
		deps=$(a info -R "$p" 2>&1 | sed '1d; /^$/d')
		echo "$p: apk info -R (direct dependencies): $(printf '%s\n' "$deps" | sed '/^$/d' | wc -l)"
		printf '%s\n' "$deps" | sed '/^$/d; s/^/  /'

		# The whole dependency closure, as the solver picks it on an empty system.
		clo=$(a query --from repositories --recursive --fields name,file-size,installed-size "$p" 2>&1)
		all=$(printf '%s\n' "$clo" | sed -n 's/^Name: //p')
		set -- $(sizes "$all" "$clo")
		if [ "${1:-0}" -gt 0 ]; then
			echo "$p: closure on an empty system (apk query --recursive): $1 packages, itself included; download $(human "$2"); installed $(human "$3")"
			echo "$p: apk fetch --simulate --recursive: $(a fetch --simulate --recursive "$p" 2>/dev/null | grep -c '^Downloading ') packages"
		else
			printf '%s\n' "$clo" | sed 's/^/  /'
			bad "$p: the dependency closure was resolved"
			continue
		fi

		# What it would add to this system: the packages `apk add --simulate` lists, with the
		# sizes the index gives for each.
		new=$(will_install "$p") || new=""
		if [ -z "$new" ]; then
			a add --simulate "$p" 2>&1 | sed 's/^/  /'
			bad "$p: apk add --simulate listed what it would install"
			continue
		fi
		nnew=$(printf '%s\n' "$new" | wc -l)
		set -- $(sizes "$new" "$clo")
		echo "$p: added to this system (apk add --simulate): $nnew packages; download $(human "$2"); installed $(human "$3")"
		[ "$1" = "$nnew" ] || echo "$p: note: sizes found for $1 of the $nnew packages"
		echo "$p: the packages it adds: $(printf '%s\n' "$new" | tr '\n' ' ')"
		# The package the solver installs for the name (the last of the transaction) can be
		# another one that provides it.
		target=$(printf '%s\n' "$new" | tail -n 1)
		if [ "$target" != "$p" ]; then
			echo "$p: note: \`apk add $p\` installs $target for the name; its own size and dependencies:"
			a info -s "$target" 2>&1 | sed '/^$/d; s/^/  /'
			a info -R "$target" 2>&1 | sed '/^$/d; s/^/  /'
		fi

		# What it would add to the desktop variant, which already has sway and foot.
		both=$(will_install $DESKTOP_BASE "$p") || both=""
		extra=$(printf '%s\n---\n%s\n' "$desk" "$both" | awk '
			!sep && $0 == "---" { sep = 1; next }
			!sep { have[$0] = 1; next }
			!($0 in have)')
		clo2=$(a query --from repositories --recursive --fields name,file-size,installed-size $DESKTOP_BASE "$p" 2>&1)
		if [ -n "$desk" ] && [ -n "$both" ]; then
			nextra=$(printf '%s\n' "$extra" | sed '/^$/d' | wc -l)
			set -- $(sizes "$extra" "$clo2")
			echo "$p: added on top of $DESKTOP_BASE: $nextra packages; download $(human "$2"); installed $(human "$3")"
			[ "$1" = "$nextra" ] || echo "$p: note: sizes found for $1 of the $nextra packages"
			echo "$p: the packages it adds there: $(printf '%s\n' "$extra" | tr '\n' ' ')"
		else
			bad "$p: the delta on top of $DESKTOP_BASE was resolved"
			continue
		fi
		ok "$p: measured"
	done
	echo "=== T08.12 packages END ==="
	rm -rf "$cache"
}

# ---------------------------------------------------------------------------------------
# console

tty=/dev/tty1
# The ten glyphs of D08.10, in its order, as UTF-8 in octal. After them the test writes
# U+FFFD and the 95 printable ASCII characters: a glyph the font lacks is stored as another
# one, an ASCII stand-in where the kernel knows one, else U+FFFD's glyph, else `?`
# (drivers/tty/vt/vt.c), so a cell equal to one of those cells is a replaced glyph.
GLYPHS='\342\224\214\342\224\200\342\224\220\342\224\202\342\224\234\342\224\244\342\224\224\342\224\230\342\226\214\302\267'
NAMES="U+250C U+2500 U+2510 U+2502 U+251C U+2524 U+2514 U+2518 U+258C U+00B7"
FFFD='\357\277\275'
ASCII=$(awk 'BEGIN { for (i = 32; i < 127; i++) printf "\\%03o", i }')

hex() { hexdump -v -e '1/1 "%02x "'; }

# cells <n>: the first <n> cells of vt1 from /dev/vcsa1 (4 bytes of header, then a glyph
# byte and an attribute byte per cell), one "<attribute><glyph>" word per cell.
cells() {
	set -- $(dd if=/dev/vcsa1 bs=1 skip=4 count=$(($1 * 2)) 2>/dev/null | hex)
	while [ $# -ge 2 ]; do
		printf '%s%s ' "$2" "$1"
		shift 2
	done
}

console_driver() {
	for v in /sys/class/vtconsole/vtcon*; do
		[ "$(cat "$v/bind" 2>/dev/null)" = 1 ] && sed 's/^([A-Z]) //' "$v/name"
	done | tr '\n' ' ' | sed 's/ $//'
}

# glyph_check <label>: writes the glyphs, U+FFFD and the ASCII set from the top left of vt1
# and reads the cells back. Sets $replaced to the glyphs stored as something else, with
# what each is stored as ("" when none); returns 1 when the cells could not be read.
glyph_check() {
	label=$1
	printf '\033%%G\033[0m\033[H\033[2J'"$GLYPHS$FFFD$ASCII" > $tty
	row=$(cells 106)
	echo "glyphs [$label]: vt1 is $(stty -F $tty size 2>/dev/null | awk '{ print $2 "x" $1 }') cells; first 16 bytes of /dev/vcs1 (od -c):"
	head -c 16 /dev/vcs1 | od -c | head -n 1 | sed 's/^/  /'
	set -- $row
	[ $# -eq 106 ] || { echo "glyphs [$label]: read $# cells, not 106"; return 1; }
	stored="$1 $2 $3 $4 $5 $6 $7 $8 $9 ${10}"
	fffd=${11}
	echo "glyphs [$label]: cells of /dev/vcsa1 (attribute, glyph) of the ten: $stored; of U+FFFD: $fffd; of '#' and '?': ${15} ${43}"
	if [ -r /dev/vcsu1 ]; then
		echo "glyphs [$label]: code points of /dev/vcsu1: $(dd if=/dev/vcsu1 bs=4 count=10 2>/dev/null | hexdump -v -e '1/4 "U+%04X "')"
	fi
	shift 11
	map=" "
	code=32
	for c in "$@"; do
		map="$map$c:$code "
		code=$((code + 1))
	done
	replaced=""
	seen=""
	set -- $stored
	for name in $NAMES; do
		c=$1
		shift
		case "$map" in
		*" $c:"*)
			code=${map#*" $c:"}
			code=${code%% *}
			replaced="$replaced, $name stored as '$(printf "\\$(printf %03o "$code")")'"
			;;
		*) [ "$c" = "$fffd" ] && replaced="$replaced, $name stored as the replacement glyph (U+FFFD)" ;;
		esac
		case " $seen " in *" $c "*) echo "glyphs [$label]: note: $name shares its cell $c with another of the ten" ;; esac
		seen="$seen $c"
	done
	replaced=${replaced#, }
	if [ -z "$replaced" ]; then
		echo "glyphs [$label]: 10 of 10 stored as a glyph of their own, none replaced"
	else
		echo "glyphs [$label]: REPLACED: $replaced"
	fi
}

# in_table <U+XXXX>: is the code point in the Unicode table font_table has read ($kind,
# $tab)? PSF1 lists UCS-2 words, PSF2 UTF-8 sequences.
in_table() {
	cp=$((0x${1#U+}))
	if [ "$kind" = PSF1 ]; then
		printf '%s\n' "$tab" | grep -qx "$(printf %04x $cp)"
		return
	fi
	if [ $cp -lt 128 ]; then
		u=$(printf '%02x' $cp)
	elif [ $cp -lt 2048 ]; then
		u=$(printf '%02x %02x' $((0xc0 | cp >> 6)) $((0x80 | cp & 0x3f)))
	else
		u=$(printf '%02x %02x %02x' $((0xe0 | cp >> 12)) $((0x80 | cp >> 6 & 0x3f)) $((0x80 | cp & 0x3f)))
	fi
	case " $tab" in *" $u "*) return 0 ;; esac
	return 1
}

# font_table <file.psf>: looks the ten code points (and three that could stand in for a
# missing one) up in the Unicode table of a PSF1 or PSF2 font file. Prints one line.
font_table() {
	psf=$1
	u32() { hexdump -v -s "$1" -n 4 -e '1/4 "%u"' "$psf"; }
	set -- $(head -c 4 "$psf" | hex)
	case "$1 $2 $3 $4" in
	"36 04 "*)
		kind=PSF1
		n=256
		[ $((0x$3 & 1)) = 1 ] && n=512
		rows=$((0x$4))
		tab=$(tail -c +$((4 + n * rows + 1)) "$psf" | hexdump -v -e '1/2 "%04x\n"')
		;;
	"72 b5 4a 86")
		kind=PSF2
		n=$(u32 16)
		rows=$(u32 24)
		tab=$(tail -c +$(($(u32 8) + n * $(u32 20) + 1)) "$psf" | hex)
		;;
	*)
		echo "font table of $(basename "$psf"): neither PSF1 nor PSF2, not read"
		return
		;;
	esac
	absent=""
	for name in $NAMES; do
		in_table "$name" || absent="$absent $name"
	done
	also=""
	for name in U+2588 U+2590 U+2503; do
		if in_table "$name"; then also="$also $name present,"; else also="$also $name absent,"; fi
	done
	echo "font table of $(basename "$psf") ($kind, $n glyphs, $rows rows high): of the ten, absent:${absent:- none}; also looked up:${also%,}"
}

# pixel: the top left pixel of the frame buffer (the top left of the first cell of vt1).
pixel() { dd if=/dev/fb0 bs=4 count=1 2>/dev/null | hexdump -v -e '1/1 "%02x"'; }
# paint <SGR>: a full block (U+2588) in the first cell, drawn with that attribute.
paint() { printf '\033[H\033[%sm\342\226\210\033[0m' "$1" > $tty; }
# entry_rgb <n>: a colour of its own for palette entry <n>, as "rr gg bb".
entry_rgb() { printf '%02x %02x %02x' $((16 + $1 * 14)) $((240 - $1 * 13)) $((33 + $1 * 7)); }

# palette_check <label>: sets the 16 palette entries with the console's palette escape
# (ESC ] P n rrggbb), draws with each and reads the pixel back from the frame buffer.
palette_check() {
	pl=$1
	printf '\033[?25l\033[0m\033[H\033[2J' > $tty
	# The escape must be consumed by the console, not printed.
	printf '\033]P7aaaaaaZ' > $tty
	first=$(cells 1)
	case "$first" in
	*5a\ ) echo "palette [$pl]: the escape is consumed (the cell after it holds the next character, $first)" ;;
	*) echo "palette [$pl]: the escape is NOT consumed: first cell $first" ;;
	esac
	if [ ! -c /dev/fb0 ]; then
		echo "palette [$pl]: no frame buffer (/dev/fb0), the drawn colour cannot be read back"
		return 1
	fi
	bpp=$(cat /sys/class/graphics/fb0/bits_per_pixel 2>/dev/null)
	echo "palette [$pl]: frame buffer $(cat /sys/class/graphics/fb0/virtual_size 2>/dev/null), $bpp bits per pixel"
	printf '\033[H\033[2J' > $tty
	paint 31
	before=$(pixel)
	n=0
	while [ $n -lt 16 ]; do
		set -- $(entry_rgb $n)
		printf '\033]P%x%s%s%s' $n "$1" "$2" "$3" > $tty
		n=$((n + 1))
	done
	n=0
	match=0
	wrong=""
	while [ $n -lt 16 ]; do
		set -- $(entry_rgb $n)
		if [ $n -lt 8 ]; then paint $((30 + n)); else paint $((90 + n - 8)); fi
		px=$(pixel)
		case "$px" in
		"$3$2$1"* | "$1$2$3"*) match=$((match + 1)) ;;
		*) wrong="$wrong $n:set=$1$2$3,pixel=$px" ;;
		esac
		n=$((n + 1))
	done
	echo "palette [$pl]: entries drawn in the colour just set (foreground, SGR 30-37 and 90-97): $match of 16${wrong:+; not:$wrong}"
	# A background can only name entries 0-7: SGR 100-107 is read as 40-47.
	set -- $(entry_rgb 9) $(entry_rgb 1)
	printf '\033[H\033[101m \033[0m' > $tty
	px=$(pixel)
	case "$px" in
	"$3$2$1"* | "$1$2$3"*) echo "palette [$pl]: background SGR 101 draws entry 9 (bright backgrounds exist)" ;;
	"$6$5$4"* | "$4$5$6"*) echo "palette [$pl]: background SGR 101 draws entry 1, not entry 9: a background can use entries 0-7 only" ;;
	*) echo "palette [$pl]: background SGR 101 draws pixel $px (neither entry 9 nor entry 1)" ;;
	esac
	printf '\033]R\033[H\033[2J' > $tty
	paint 31
	after=$(pixel)
	echo "palette [$pl]: SGR 31 before the escape $before, after the reset escape (ESC ] R) $after"
	[ "$match" = 16 ] && [ "$before" = "$after" ]
}

# One struct input_event (x86_64: 16 bytes of time, then type, code, value) on stdout.
ev() {
	printf '\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0'
	printf "\\$(printf %03o "$1")\\0\\$(printf %03o "$2")\\0\\$(printf %03o "$3")\\0\\0\\0"
}
# keys <file> <keycode>...: writes to <file> the events of pressing the keys in the order
# given and releasing them in the reverse order (EV_KEY, then EV_SYN, for each).
keys() {
	kf=$1
	shift
	rel=""
	for k in "$@"; do
		ev 1 "$k" 1
		ev 0 0 0
		rel="$k $rel"
	done > "$kf"
	for k in $rel; do
		ev 1 "$k" 0
		ev 0 0 0
	done >> "$kf"
}
# type_keys <file>: injects the events into the keyboard's event device, one event a write.
type_keys() { dd if="$1" of="$kdev" bs=24 2>/dev/null; }

# read_keys <label> <keycode>...: a reader on vt1 in raw mode, the keys, then what it read.
read_keys() {
	label=$1
	shift
	keys /tmp/launcher-spike-keys "$@"
	: > /tmp/launcher-spike-read
	cat < $tty > /tmp/launcher-spike-read &
	reader=$!
	sleep 1
	type_keys /tmp/launcher-spike-keys
	sleep 1
	kill $reader 2>/dev/null
	wait $reader 2>/dev/null
	got=$(hex < /tmp/launcher-spike-read | sed 's/ $//')
	echo "keys: $label gives vt1 the bytes: ${got:-none}"
}

console() {
	echo "=== T08.12 console BEGIN ==="
	echo "date (UTC): $(date -u +%Y-%m-%d)"
	echo "kernel: $(uname -r); active console: $(cat /sys/class/tty/tty0/active 2>/dev/null)"
	echo "console driver as booted: $(console_driver)"
	echo "keyboard mode of vt1: $(kbd_mode -C $tty 2>&1)"
	dmesg -n 1
	# What reads vt1 (a getty, or the installer's wizard that waits there for Enter, T11.3)
	# would read the keys and draw on the screen: it is stopped for the length of the test
	# (the guest is thrown away afterwards).
	getty=""
	for proc in /proc/[0-9]*; do
		[ "$(readlink "$proc/fd/0" 2>/dev/null)" = "$tty" ] && getty="$getty ${proc#/proc/}"
	done
	[ -n "$getty" ] && kill -STOP $getty
	saved=$(stty -F $tty -g)

	# 1. The glyphs, as booted.
	booted=$(console_driver)
	if glyph_check "as booted, $booted" && [ -z "$replaced" ]; then
		ok "the ten glyphs of D08.10 are stored on vt1, none replaced (as booted: $booted)"
	else
		bad "the ten glyphs of D08.10 are stored on vt1, none replaced (as booted: $booted)"
	fi

	# 2. A console that draws. Where vt1 has none as booted, the frame buffer driver the
	# image ships for the firmware's frame buffer is loaded for the rest of this run.
	if [ ! -c /dev/fb0 ]; then
		echo "console: no frame buffer as booted; loading simpledrm (in the image, not loaded at boot)"
		modprobe simpledrm 2>&1 | sed 's/^/  /'
		i=0
		while [ ! -c /dev/fb0 ] && [ $i -lt 10 ]; do sleep 1; i=$((i + 1)); done
		echo "console driver now: $(console_driver)"
	fi
	if [ -c /dev/fb0 ]; then
		drawn=1
		if glyph_check "frame buffer, the kernel's font" && [ -z "$replaced" ]; then
			ok "the ten glyphs are drawn with the kernel's own font, none replaced (frame buffer console)"
		else
			bad "the ten glyphs are drawn with the kernel's own font, none replaced (frame buffer console)"
		fi
		if palette_check "the kernel's font"; then
			ok "measured: the palette escape sets all 16 entries (pixels read back, the kernel's font)"
		else
			ok "measured: the palette escape is NOT fully honoured with the kernel's font (lines above)"
		fi
	else
		drawn=""
		bad "a frame buffer console is there to draw on"
	fi

	# 3. The console font of D03.7: Terminus, ter-v16n below 2000 px of width, ter-v28n from
	# there. Neither the font nor kbd is in the image yet: the package is fetched to /tmp and
	# the two files are loaded from there with the image's own setfont (busybox).
	fontdir=/tmp/launcher-spike-font
	mkdir -p "$fontdir"
	upd=$(index_fetched) || printf '%s\n' "$upd" | sed 's/^/index: /'
	echo "Alpine branch: ${BRANCH:-?}; $(a query --from repositories --fields package font-terminus 2>/dev/null | head -n1)"
	i=0
	until a fetch -q -o "$fontdir" font-terminus > "$fontdir/fetch.log" 2>&1; do
		i=$((i + 1))
		[ "$i" -ge 3 ] && break
		sleep 3
	done
	pkg=$(ls "$fontdir"/font-terminus-*.apk 2>/dev/null | head -n1)
	if [ -n "$pkg" ]; then
		for f in ter-v16n ter-v28n; do
			tar -xzOf "$pkg" "usr/share/consolefonts/$f.psf.gz" 2>/dev/null | gunzip > "$fontdir/$f.psf" 2>/dev/null
		done
	fi
	if [ -s "$fontdir/ter-v16n.psf" ] && [ -s "$fontdir/ter-v28n.psf" ]; then
		ok "the console font of D03.7 was fetched ($(basename "$pkg"): ter-v16n $(wc -c < "$fontdir/ter-v16n.psf") bytes, ter-v28n $(wc -c < "$fontdir/ter-v28n.psf") bytes)"
		width=$(sed 's/,.*//' /sys/class/graphics/fb0/virtual_size 2>/dev/null)
		echo "console: frame buffer width ${width:-unknown}: D03.7 picks $([ "${width:-0}" -ge 2000 ] && echo ter-v28n || echo ter-v16n) here; both are tried"
		for f in ter-v16n ter-v28n; do
			font_table "$fontdir/$f.psf"
			if out=$(setfont -C $tty "$fontdir/$f.psf" 2>&1); then
				if glyph_check "after setfont $f"; then
					if [ -z "$replaced" ]; then
						ok "measured: after setfont $f the ten glyphs are stored, none replaced"
					else
						ok "measured: after setfont $f the font lacks: $replaced"
					fi
				else
					bad "the cells of vt1 were read after setfont $f"
				fi
				if [ "$f" = ter-v16n ] && [ -n "$drawn" ]; then
					if palette_check "after setfont $f"; then
						ok "measured: the palette escape sets all 16 entries (pixels read back, $f)"
					else
						ok "measured: the palette escape is NOT fully honoured with $f (lines above)"
					fi
				fi
			else
				echo "setfont $f: $out"
				bad "setfont $f loaded the font on vt1 (console driver: $(console_driver))"
			fi
		done
	else
		sed 's/^/  /' "$fontdir/fetch.log" 2>/dev/null
		bad "the console font of D03.7 was fetched (font-terminus, from $BRANCH)"
	fi

	# 4. The bytes of Alt+Enter. QEMU's `sendkey` is out of reach (the harness starts QEMU
	# with no monitor), so the key events are injected one layer down, into the event device
	# of the VM's keyboard: from there on they take the path of a typed key (the kernel's
	# keyboard handler and its keymap, then the line discipline of vt1).
	kdev=$(awk '
		/^N: / { name = $0; sub(/^N: Name=/, "", name) }
		/^H: / && /[ =]kbd( |$)/ { for (i = 1; i <= NF; i++) if ($i ~ /^event[0-9]+$/) { print "/dev/input/" $i " " name; exit } }
		' /proc/bus/input/devices)
	kname=${kdev#* }
	kdev=${kdev%% *}
	if [ -c "$kdev" ]; then
		echo "keys: injected into $kdev ($kname); vt1 in raw mode, $(kbd_mode -C $tty 2>&1)"
		stty -F $tty raw -echo
		# KEY_ENTER 28, KEY_LEFTALT 56, KEY_LEFTCTRL 29, KEY_D 32 (linux/input-event-codes.h).
		read_keys "Enter" 28
		enter=$got
		read_keys "Alt+Enter (left Alt)" 56 28
		altenter=$got
		# The same through `showkey -a`, ended by an injected Ctrl+D.
		keys /tmp/launcher-spike-keys 56 28
		keys /tmp/launcher-spike-eof 29 32
		showkey -a < $tty > /tmp/launcher-spike-showkey 2>&1 &
		sk=$!
		sleep 1
		type_keys /tmp/launcher-spike-keys
		sleep 1
		type_keys /tmp/launcher-spike-eof
		sleep 1
		kill $sk 2>/dev/null
		wait $sk 2>/dev/null
		echo "keys: showkey -a on vt1, Alt+Enter then Ctrl+D:"
		tr -d '\r' < /tmp/launcher-spike-showkey | sed '/^$/d; s/^/  /'
		if [ -n "$enter" ] && [ -n "$altenter" ]; then
			ok "measured: Alt+Enter gives vt1 the bytes $altenter (Enter alone: $enter)"
		else
			bad "the injected keys reached vt1 (Enter: ${enter:-nothing}, Alt+Enter: ${altenter:-nothing})"
		fi
	else
		bad "the VM has a keyboard with an event device to inject keys into"
	fi

	stty -F $tty "$saved" 2>/dev/null
	printf '\033]R\033[?25h\033[0m\033[H\033[2J' > $tty
	[ -n "$getty" ] && kill -CONT $getty
	rm -rf "$fontdir" "$cache" /tmp/launcher-spike-keys /tmp/launcher-spike-eof /tmp/launcher-spike-read /tmp/launcher-spike-showkey
	echo "=== T08.12 console END ==="
}

case "$part" in
packages) packages ;;
console) console ;;
*) echo "usage: set -- packages|console" >&2; exit 2 ;;
esac
exit $fail
