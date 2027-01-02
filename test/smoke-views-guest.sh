# Not run by itself: the part of the graphical smoke test's driver (test/mkinstalled.sh,
# DESKTOP=1, where it follows test/view-wait.sh) that shows views in sway, F66. Runs in the
# guest, in the sway session, as the user, after the browser steps; `mark` and $OUT are
# the driver's.
# `vw run` draws each view in a terminal window (foot) on a workspace of its own. The
# program in the window is tmux, so that this script can read from outside what the window
# shows (tmux capture-pane) and wait for the data of the view as test/showcase-guest.sh
# does: rows in the shape of the source, never a label, never while the view says
# `loading`. Only then is the picture taken (grim), and the screen is read once more after
# it: the picture lies between two screens that both held the data. The screen is kept as
# text next to the picture (<name>.txt), for test/smoke-views.py on the host. A view
# whose data does not come within $WAIT seconds is a failed step and leaves no picture.
# On the console: SMOKE-STEP terminal ok|fail <uptime> for the size of the window, then one
# line per view, SMOKE-STEP view-<name> ok|fail <uptime>.
VIEWS=$(dirname /usr/share/*/views/disk.view) # the views of the product
T="tmux -u -L smoke -f /dev/null"
PANE=views
# The font of the window, by name (the disk's `font-dejavu`; it has the box-drawing
# characters of a confirmation, which foot draws itself anyway): at 16 pt the window that
# fills the 1280x720 output holds 98 columns by 25 lines, close to the 100x28 terminal of
# the showcase, and the letters can still be read when the report scales the picture down
# to the width of its column.
VIEW_FONT="DejaVu Sans Mono:size=16"
set -f # the steps are split into words: no file name is ever meant

swaymsg workspace 2 >/dev/null 2>"$OUT/swaymsg.err"
$T new-session -d -s "$PANE" -x 100 -y 28 2>"$OUT/tmux.err"
$T set-option -g status off 2>>"$OUT/tmux.err"
foot --font="$VIEW_FONT" --title="vw run" tmux -u -L smoke attach -t "$PANE" >"$OUT/foot-views.log" 2>&1 &
# The size of the window (F108). foot starts tmux in a terminal of 80x24 with no size in
# pixels, makes that 52x18 (its own first window, 700x500), and sway then gives the window the
# whole output. A tmux that finds no size in pixels asks the terminal for its size (ESC [ 18 t),
# and when it reads the answer, "52x18", after it has heard of the last change, it believes the
# answer: it stays at 52x18 in the corner of a window that is full size. So at each look tmux
# is told to take the size again (SIGWINCH to its client); by now there is one in pixels, and it
# asks nothing.
# Good is a size that a view fits in (MIN_COLUMNS, MIN_LINES in test/smoke-views.py) and that
# two looks agree on. Without it no view is tried: a step of its own has failed, and
# window.txt and tree.json are for whoever asks why.
i=0
size=
seen=none
while [ $i -lt 80 ]; do
	client=$($T list-clients -F '#{client_width} #{client_height} #{client_pid} #{client_tty}' 2>/dev/null | head -n 1)
	if [ -n "$client" ]; then
		# shellcheck disable=SC2086 # four words
		set -- $client
		if [ "$1x$2" = "$seen" ] && [ "$1" -ge 80 ] && [ "$2" -ge 20 ]; then
			size=$seen
			break
		fi
		seen=$1x$2
		kill -WINCH "$3" 2>/dev/null
	fi
	sleep 0.25
	i=$((i + 1))
done
echo "$seen" > "$OUT/vw-window.txt"
if [ -n "$size" ]; then
	mark terminal ok
else
	# stty says "<lines> <columns>".
	echo "tmux says $seen, its terminal $([ -z "$client" ] || stty size < "$4" 2>&1) (lines, columns), $i looks" > "$OUT/window.txt"
	swaymsg -r -t get_tree > "$OUT/tree.json" 2>>"$OUT/swaymsg.err"
	mark terminal fail
fi

# shot_view <name> <picture> <file.view> <step>...: `vw run` on the file, the steps of
# test/view-wait.sh, the picture, the second look; then Ctrl-c, which ends `vw run` from
# anywhere, and the shell's prompt again before the next view.
shot_view() {
	name=$1
	png=$2
	file=$3
	shift 3
	res=fail
	if [ -n "$size" ]; then
		$T send-keys -t "$PANE" -l "clear; vw run $VIEWS/$file; echo \"vw run ended: \$?\""
		$T send-keys -t "$PANE" Enter
		steps "$@"
		if [ "$failed" = 0 ] && grim "$OUT/$png" 2>"$OUT/grim-$name.err"; then
			look
			holds "$last_wait" && res=ok
		fi
		printf '%s\n' "$plain" > "$OUT/${png%.png}.txt"
		$T send-keys -t "$PANE" C-c
		i=0
		while [ $i -lt 40 ] && ! $T capture-pane -p -t "$PANE" | grep -q '^vw run ended: [0-9]'; do
			sleep 0.25
			i=$((i + 1))
		done
	fi
	[ "$res" = ok ] || rm -f "$OUT/$png"
	mark "view-$name" "$res"
}

# A table and its selection: the services of the machine, the third one selected.
shot_view services 04-vw-services.png services.view \
	'wait:5 ^│ (█|>| ) [^ ]+ +(· started|stopped|█ [a-z]+) +│$' \
	'keys:j j' \
	'wait:awk /^│   name +state/ { h = NR } h && NR == h + 3 && /^│ █ / { ok = 1 } END { exit !ok }'

# Text, a chart of at least eight values, one every two seconds, a table, buttons.
shot_view processes 05-vw-processes.png processes.view \
	'wait:5 ^│ (█|>| ) [0-9]+ +[^ ]+ +[0-9][0-9.]*[kmg]? +[^ ]' \
	'wait:1 last ([89]|[1-9][0-9]) values '

# An action about to run: the next file system selected, Tab to the Unmount button, Enter.
# The confirmation shows the argv and is left unanswered: nothing is unmounted.
shot_view confirm 06-vw-confirm.png disk.view \
	'wait:1 ^│ (█|>| ) [^ ]+ +[0-9.]+[A-Za-z]* +[0-9.]+[A-Za-z]* +[0-9.]+[A-Za-z]* +[0-9]+% +/' \
	'keys:j Tab Enter' \
	'wait:awk /Confirm: Unmount/ { a = 1 } /umount -- \// { b = 1 } /█ No +\[ Yes \]/ { c = 1 } END { exit !(a && b && c) }'

$T kill-server 2>/dev/null
set +f
