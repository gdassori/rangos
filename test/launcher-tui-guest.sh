# Runs in the guest (sh), as the default user: test/launcher-tui.sh writes it to a file,
# test/view-wait.sh in front of it (`look`, `holds`, `await`, `steps`), and starts it with
# su. The launcher's text skin (D08.10) in a tmux terminal of 100x30 cells, driven with
# keys as test/tui.py drives a view; what the terminal shows is read with capture-pane.
# One "ok   - ..." or "FAIL - ..." line per check; the screens are printed under them.
# Exit status 1 when a check failed.
set -f # the steps are split into words: no file name is ever meant
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
# show <title>: the screen of the last look; a run of empty lines is one line that counts them.
show() {
	echo "--- $1"
	printf '%s\n' "$plain" | awk '
		function gap() { if (empty) print "  | (" empty " empty line" (empty > 1 ? "s" : "") ")"; empty = 0 }
		/[^ ]/ { gap(); print "  | " $0; next }
		{ empty++ }
		END { gap() }'
}
up() { cut -d' ' -f1 /proc/uptime; }
# at_most <a> <b>: both numbers, a <= b
at_most() { awk -v a="$1" -v b="$2" 'BEGIN { exit !(a ~ /^[0-9]+(\.[0-9]+)?$/ && a + 0 <= b + 0) }'; }
# stepped <what>: one line for the steps just taken.
stepped() { if [ "$failed" = 0 ]; then ok "$1"; else bad "$1 (step $failed was not met)"; fi; }

# A home of this user's own: in a boot without a data disk the home of the image is not
# writable, and the fixtures below are programs of the user (~/.local/bin).
HOME=$(mktemp -d /tmp/lt.XXXXXX) || exit 1
export HOME
cd "$HOME" || exit 1
bin=$HOME/.local/bin
mkdir -p "$bin"
# fx-args: writes `ran` and its arguments, one line each, and takes longer than the 1.5 s
# under which the launcher holds a program's output (D08.10): the box comes back by itself.
cat > "$bin/fx-args" <<EOF
#!/bin/sh
{ echo ran; for a in "\$@"; do printf '%s\n' "\$a"; done; } > "$HOME/ran.txt"
echo "fx-args is running"
sleep 1.52
cut -d' ' -f1 /proc/uptime > "$HOME/ran.end"
EOF
printf '#!/bin/sh\necho "fx-three is about to fail"\nexit 3\n' > "$bin/fx-three"
printf '#!/bin/sh\necho "fx-quick was here"\n' > "$bin/fx-quick"
printf '#!/bin/sh\necho "fx-wait is waiting"\nsleep 300\n' > "$bin/fx-wait"
chmod 755 "$bin"/fx-args "$bin"/fx-three "$bin"/fx-quick "$bin"/fx-wait

T="tmux -u -L launcher-tui"
PANE=box
BOX='┌(─){74}┐'
start() {
	# kill-server returns before the server has ended, and a new-session that finds it still
	# there fails ("server exited unexpectedly").
	server=$($T display-message -p '#{pid}' 2> /dev/null)
	$T kill-server 2> /dev/null
	n=100
	while [ -n "$server" ] && kill -0 "$server" 2> /dev/null && [ "$n" -gt 0 ]; do
		sleep 0.05
		n=$((n - 1))
	done
	rm -f "$HOME/left" "$HOME/timings"
	$T new-session -d -s "$PANE" -x 100 -y 30 "rang launcher --print-timings 2> $HOME/timings; echo \$? > $HOME/left; sleep 600"
}
# left: waits for the launcher to end; its exit status is then in $HOME/left.
left() {
	n=40
	while [ "$n" -gt 0 ] && [ ! -s "$HOME/left" ]; do
		sleep 0.25
		n=$((n - 1))
	done
	[ -s "$HOME/left" ]
}
timing() { awk -v name="$1" '$1 == name { print $2 }' "$HOME/timings" 2> /dev/null; }

if ! start; then
	bad "a tmux terminal for the launcher"
	exit 1
fi

# --- the box ---------------------------------------------------------------------------------
steps "wait:1 ^ {12}$BOX\$" 'wait:1 │ > +│'
stepped "rang launcher draws the box: 76 columns, centred in the 100 of the terminal, the typed line empty"
show "the launcher, nothing typed"

# --- tm --------------------------------------------------------------------------------------
steps type:tm 'wait:1 │ █ tmux .* program +│' 'wait:1 │ Enter  run /usr/bin/tmux '
stepped "after 'tm': a row tmux with kind program, selected, and a footer starting 'Enter  run /usr/bin/tmux'"
show "after send-keys 'tm'"

# --- Esc -------------------------------------------------------------------------------------
steps keys:Escape 'wait:awk /│ > +│/ { empty = 1 } /tmux/ { row = 1 } END { exit !(empty && !row) }'
stepped "Esc clears the box: the typed line is empty and the row is gone"

# --- a program in the foreground, and the box again ------------------------------------------
steps "type:fx-args one 'two words' \"three; touch pwn\"" "wait:1 │ Enter  run $bin/fx-args one 'two words'"
stepped "the footer is the argv of the fixture, its path first"
show "the fixture and its arguments, typed"
t0=$(up)
$T send-keys -t "$PANE" Enter
gone=0
back=
n=120
while [ "$n" -gt 0 ]; do
	look
	if printf '%s\n' "$plain" | grep -Eq "$BOX"; then
		if [ "$gone" = 1 ]; then
			back=$(up)
			break
		fi
	else
		gone=1
	fi
	sleep 0.05
	n=$((n - 1))
done
want=$(printf 'ran\none\ntwo words\nthree; touch pwn')
if [ "$(cat "$HOME/ran.txt" 2> /dev/null)" = "$want" ] && [ ! -e "$HOME/pwn" ]; then
	ok "Enter ran the fixture: it wrote 'ran' and its three arguments, one line each ($(tr '\n' '|' < "$HOME/ran.txt")); no file pwn"
else
	bad "the fixture's file: '$(tr '\n' '|' < "$HOME/ran.txt" 2> /dev/null)'$([ -e "$HOME/pwn" ] && echo ', and a file pwn exists')"
fi
if [ -n "$back" ]; then
	took=$(awk -v a="$t0" -v b="$back" 'BEGIN { printf "%.2f", b - a }')
	after=$(awk -v a="$(cat "$HOME/ran.end" 2> /dev/null)" -v b="$back" 'BEGIN { printf "%.2f", b - a }')
	if at_most "$took" 2; then
		ok "the launcher box is on the screen again $took s after Enter ($after s after the fixture ended, which runs for 1.52 s)"
	else
		bad "the launcher box came back $took s after Enter, over 2 s ($after s after the fixture ended)"
	fi
else
	bad "the launcher box did not come back within 6 s of Enter (it left the screen: $gone)"
fi
steps 'wait:1 │ > +│' 'wait:1 │ █ fx-args .* program · user +│'
stepped "the box is empty again, and the program just run is the first row of the home state"
show "the box again, after the fixture"

# --- a program that fails --------------------------------------------------------------------
steps type:fx-three "wait:1 │ Enter  run $bin/fx-three " keys:Enter 'wait:1 ^\[exit 3\] press a key'
stepped "a fixture exiting 3 leaves '[exit 3] press a key' under its output"
show "after the fixture that exits 3"
steps keys:Space "wait:1 $BOX" 'wait:1 │ > +│'
stepped "a key brings the box back"

# --- a program that ends at once -------------------------------------------------------------
steps type:fx-quick "wait:1 │ Enter  run $bin/fx-quick " keys:Enter 'wait:1 ^fx-quick was here' 'wait:1 ^\[exit 0\] press a key' keys:Space "wait:1 $BOX"
stepped "a program that ends in under 1.5 s keeps its output on the screen: '[exit 0] press a key', then the box"

# --- the typed line with shell syntax --------------------------------------------------------
shell=$(awk -F: -v u="$(id -u)" '$3 == u { print $7 }' /etc/passwd)
echo "the login shell of $(id -un) in /etc/passwd: $shell ($(readlink -f "$shell" 2> /dev/null))"
steps 'type:echo one > sh.txt; echo two >> sh.txt' 'wait:1 │ █ Run in a shell .* shell +│' "wait:1 │ Enter  run $shell -lc 'echo one > sh.txt; echo two >> sh.txt'"
stepped "a line with ; and >: the row 'Run in a shell' is first; the footer is the login shell, -lc, the line as one argument"
show "a line with shell syntax"
steps keys:Enter 'wait:1 ^\[exit 0\] press a key' keys:Space "wait:1 $BOX"
if [ "$failed" = 0 ] && [ "$(cat "$HOME/sh.txt" 2> /dev/null)" = "$(printf 'one\ntwo')" ]; then
	ok "Enter ran the line in $shell: sh.txt holds its two lines"
else
	bad "the line was not run by the shell (step $failed; sh.txt: '$(tr '\n' '|' < "$HOME/sh.txt" 2> /dev/null)')"
fi

# --- Ctrl-Z ----------------------------------------------------------------------------------
steps type:fx-wait "wait:1 │ Enter  run $bin/fx-wait " keys:Enter 'wait:1 ^fx-wait is waiting' keys:C-z \
	'wait:1 │ █ .*/fx-wait +suspended +│' 'wait:1 │ Enter  resume .*/fx-wait +Ctrl-k end it │'
stepped "Ctrl-Z stops the program: the box is back with a row 'suspended', and Enter would resume it"
show "a suspended program"
steps keys:C-k 'wait:awk /suspended/ { row = 1 } /┌/ { box = 1 } END { exit !(box && !row) }'
sleep 0.5
if [ "$failed" = 0 ] && ! ps -o args | grep -q '^sleep 300'; then
	ok "Ctrl-k ends it: the row is gone, and so is its process"
else
	bad "Ctrl-k did not end the suspended program (step $failed; $(ps -o pid,args | grep '[s]leep 300' | tr '\n' ' '))"
fi

# --- leaving, and the time to the first frame ------------------------------------------------
steps keys:C-u keys:Escape
if left && [ "$(cat "$HOME/left")" = 0 ]; then
	ok "Esc in an empty box leaves the launcher: exit status 0"
else
	bad "the launcher did not end on Esc in an empty box (exit status '$(cat "$HOME/left" 2> /dev/null)')"
fi
first=$(timing first_frame_ms)
rows=$(timing rows_frame_ms)
# A second start, now that the files it reads were read before.
start
steps "wait:1 $BOX" 'wait:1 │ █ fx-' keys:Escape
left
again=$(timing first_frame_ms)
rows_again=$(timing rows_frame_ms)
if at_most "$first" 80 && at_most "$again" 80; then
	ok "start to first frame (--print-timings): first_frame_ms $first <= 80 (with the rows at $rows ms); a second start $again (rows at $rows_again ms)"
else
	bad "start to first frame (--print-timings): first_frame_ms '$first', a second start '$again': over 80 ms, or not printed"
fi

$T kill-server 2> /dev/null
exit $fail
