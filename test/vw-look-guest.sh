# Runs in the guest (sh), as root, sent by test/vw-look.sh after /tmp/services.view.
# One "ok   - ..." or "FAIL - ..." line per check. Exit status 1 when a check failed.
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
vt=/dev/tty9
printf '\033%%G' > $vt # the console reads UTF-8
size=$(stty -F $vt size)
rows=${size% *} cols=${size#* }
echo "tty9 is ${cols}x$rows cells"

# cells: one line per cell of tty9, "<code point> <glyph> <colours>", in hexadecimal. The
# kernel answers a read only at a multiple of a cell, which dd does and hexdump alone not.
cells() {
	dd if=/dev/vcsu9 bs=4096 2> /dev/null | hexdump -v -e '1/4 "%04x\n"' > /tmp/look.u
	dd if=/dev/vcsa9 bs=4096 2> /dev/null | tail -c +5 | hexdump -v -e '1/1 "%02x " 1/1 "%02x\n"' > /tmp/look.a
	paste -d ' ' /tmp/look.u /tmp/look.a
}
# text <cells>: the screen, other characters than ASCII as a letter: line l, mark M, dot o.
text() {
	awk -v cols="$cols" '
		BEGIN { for (i = 32; i < 127; i++) c[sprintf("%04x", i)] = sprintf("%c", i); c["2588"] = "M"; c["00b7"] = "o" }
		{ line = line (($1 in c) ? c[$1] : ($1 ~ /^25[01]/ ? "l" : "?")) }
		NR % cols == 0 { sub(/ +$/, "", line); print line; line = "" }' "$1"
}
# drawn <file> <regex of a line>: waits until the console shows it; its cells are in <file>.
drawn() {
	n=80
	while [ "$n" -gt 0 ]; do
		cells > "$1"
		if text "$1" | grep -Eq "$2"; then
			sleep 0.5 # the whole frame, not the half of one
			cells > "$1"
			return 0
		fi
		sleep 0.25
		n=$((n - 1))
	done
	return 1
}
# view <NAME=value>: starts vw on the console, with that in its environment.
view() { env "$@" TERM=linux setsid vw run /tmp/services.view < $vt > $vt 2> /tmp/look.err & }
# done_with <program>: ends it the way a session does, and waits.
done_with() {
	pid=$(pidof "$1") && kill -TERM $pid
	n=40
	while [ "$n" -gt 0 ] && pidof "$1" > /dev/null; do sleep 0.25; n=$((n - 1)); done
}

# --- the services, as vw draws them ----------------------------------------------------------
view LOOK=1
if drawn /tmp/look 'l   [^ ]+ +o started'; then ok "vw run services.view draws the services on the console"; else bad "no service on the console: $(cat /tmp/look.err)"; fi
text /tmp/look | sed '/^$/d; s/^/  | /'
# The first ten, name and state, in the order rc-status has them (more than fit a screen).
rc-status -s | sed 's/[][]//g' | awk '{ print $1, $2 }' | head -n 10 > /tmp/look.want
text /tmp/look | awk '/^l   name +state/ { on = 1; next } on && /^l / { sub(/^l [M ] /, ""); print $1, ($2 == "o" || $2 == "M" ? $3 : $2) }' | head -n 10 > /tmp/look.got
if [ "$(wc -l < /tmp/look.want)" -eq 10 ] && cmp -s /tmp/look.want /tmp/look.got; then
	ok "the first ten are those of rc-status, name and state: $(tr '\n' ',' < /tmp/look.got)"
else
	bad "rc-status has '$(tr '\n' ',' < /tmp/look.want)', the console '$(tr '\n' ',' < /tmp/look.got)'"
fi
if text /tmp/look | grep -q '\[  *started'; then bad "a state still has the brackets of rc-status"; else ok "a state is its word, without the brackets of rc-status"; fi

others=$(awk '$1 !~ /^00[2-7]/ { print $1 }' /tmp/look | sort -u | tr '\n' ' ')
odd=
for c in $others; do
	case $c in 250c | 2500 | 2510 | 2502 | 251c | 2524 | 2514 | 2518 | 00b7 | 2588) ;; *) odd="$odd $c" ;; esac
done
[ -n "$others" ] && [ -z "$odd" ] && ok "outside ASCII only glyphs every console font has: $others" || bad "other glyphs:$odd (of: $others)"
# The glyph of each of them is not the one of `#` or `?`, the kernel's stand-ins.
glyphs=$(awk '$1 !~ /^00[2-7]/ { print $1 ":" $2 }' /tmp/look | sort -u | tr '\n' ' ')
case " $glyphs" in *:23\ * | *:3f\ * | *:fe\ *) bad "drawn as a stand-in: $glyphs" ;; *) ok "each stored as a glyph of its own: $glyphs" ;; esac

# The colours of every letter and digit: grey 07 or white 0f on black, black on grey 70. Dark
# grey (entry 8, 2.8:1 on black and 3.2:1 on grey) is for the lines of the frame only.
letters() { awk '$1 ~ /^00(3[0-9]|[46][1-9a-f]|[57][0-9a])$/ { print $3 }' /tmp/look | sort | uniq -c | awk '{ printf "%s%s x%s", (NR > 1 ? ", " : ""), $2, $1 }'; }
if awk '$1 ~ /^00(3[0-9]|[46][1-9a-f]|[57][0-9a])$/ { n++; if ($3 !~ /^(07|0f|70)$/) bad = 1 } END { exit !(n && !bad) }' /tmp/look; then
	ok "every letter in a pair of colours of 7:1 or better: $(letters)"
else
	bad "letters in other colours than 07, 0f, 70: $(letters)"
fi
marks=$(awk '$1 == "2588" || $1 == "00b7" { print $1 ":" $3 }' /tmp/look | sort -u | tr '\n' ' ')
# In the order of the VGA's colours: a is bright green, 9 bright blue. 70: on the selected row.
case "$marks" in "00b7:0a 00b7:70 2588:09 " | "00b7:0a 2588:09 ") ok "the dot of what runs is green, the mark of the keyboard is the accent: $marks" ;; *) bad "the marks have other colours: $marks" ;; esac
done_with vw

# --- NO_COLOR --------------------------------------------------------------------------------
view NO_COLOR=1
drawn /tmp/look 'l   [^ ]+ +o started' || bad "NO_COLOR: no service on the console"
used=$(awk '{ print $3 }' /tmp/look | sort -u | tr '\n' ' ')
odd=
for c in $used; do case $c in 07 | 0f | 08 | 70) ;; *) odd="$odd $c" ;; esac; done
[ -z "$odd" ] && ok "NO_COLOR: no colour on any cell ($used), the marks and the words are there" || bad "NO_COLOR: colours$odd"
done_with vw

# --- the line under the launcher's box -------------------------------------------------------
n=80
while [ "$n" -gt 0 ] && ! grep -q ' up$' /run/os/net.state 2> /dev/null; do sleep 0.25; n=$((n - 1)); done
echo "/run/os/net.state: $(cat /run/os/net.state 2>&1)"
said=$(/usr/libexec/os/os-status --plain)
said=${said% *} # without the time
TERM=linux HOME=/tmp setsid rang launcher < $vt > $vt 2> /tmp/look.err &
if drawn /tmp/look "^ *$said +[0-2][0-9]:[0-5][0-9]\$"; then
	ok "the line under the launcher's box is the one of the status bar: '$(text /tmp/look | grep 'agent:' | sed 's/^ *//')'"
else
	bad "the launcher's line is '$(text /tmp/look | grep 'agent:' | sed 's/^ *//')', os-status says '$said'; $(cat /tmp/look.err)"
fi
case "$said" in *"  net:eth  "*) ok "with a cable it says net:eth, not the line of the state file" ;; *) bad "with a cable os-status says '$said'" ;; esac
done_with os-launcher
exit $fail
