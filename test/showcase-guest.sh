# Runs in the guest (sh), fed by test/showcase.sh over the serial console: captures what the
# shipped commands print and what a terminal shows for `vw`, for the CI report's showcase.
# Each capture is printed as
#   @@CAP <id> <exit status>@@ / base64 of the capture / @@END@@
# so that escape sequences and long lines survive the serial line; test/showcase.py on the
# host decodes them and asserts their content. $1 is the blank disk `installer plan` is
# pointed at; the views are the files test/showcase.sh copied to /tmp.
disk=$1

# text <id> <command...>: the command's own output, stdout and stderr together.
text() {
	id=$1
	shift
	out=$("$@" 2>&1)
	rc=$?
	echo "@@CAP $id $rc@@"
	printf '%s\n' "$out" | base64
	echo "@@END@@"
}

# screen <id> <wait-for regex> <keys to quit, or ""> <command line>: types the command line
# into a shell in a detached 100x28 tmux terminal of its own (its own server, -L showcase:
# nothing to do with the user's session), waits up to 20 s for the regex to show on the
# screen, and captures the screen with its colours and attributes (capture-pane -e). This
# is the terminal emulator's own state, so a full-screen program is captured as drawn.
screen() {
	id=$1
	wait_for=$2
	quit=$3
	line=$4
	t="tmux -u -L showcase"
	$t kill-server 2>/dev/null
	$t new-session -d -s showcase -x 100 -y 28 || { echo "@@CAP $id 127@@"; echo "@@END@@"; return; }
	# The shell's prompt first: keys sent before it would be echoed twice on the screen.
	i=0
	while [ $i -lt 10 ] && ! $t capture-pane -p -t showcase | grep -q '[^[:space:]]'; do
		sleep 1
		i=$((i + 1))
	done
	$t send-keys -t showcase -l "$line"
	$t send-keys -t showcase Enter
	rc=1
	i=0
	while [ $i -lt 20 ]; do
		if $t capture-pane -p -t showcase | grep -Eq -- "$wait_for"; then
			rc=0
			break
		fi
		sleep 1
		i=$((i + 1))
	done
	echo "@@CAP $id $rc@@"
	$t capture-pane -e -p -t showcase | base64
	echo "@@END@@"
	[ -z "$quit" ] || $t send-keys -t showcase "$quit"
	$t kill-server 2>/dev/null
}

# vw today only checks views (`vw check`); its terminal UI belongs to the views runtime.
# The mode is detected from vw's own usage line, so that the day `vw run` exists the
# showcase captures the rendered views without anybody remembering to switch it over.
if vw 2>&1 | grep -q 'vw run'; then
	echo "@@VWMODE run@@"
	screen vw-disk 'Unmount' q 'vw run /tmp/disk.view'
	screen vw-wifi 'Connect' q 'vw run /tmp/wifi.view'
else
	echo "@@VWMODE check@@"
	screen vw-disk 'exit status [0-9]' '' 'cat /tmp/disk.view; vw check /tmp/disk.view; echo "exit status $?"'
	screen vw-wifi 'exit status [0-9]' '' 'cat /tmp/wifi.view; vw check /tmp/wifi.view; echo "exit status $?"'
fi
screen vw-broken 'exit status [0-9]' '' 'cat /tmp/unknown-field.view; vw check /tmp/unknown-field.view; echo "exit status $?"'

text rang-help rang --help
text ao-help ao --help
text installer-help /usr/sbin/installer help
text installer-plan /usr/sbin/installer plan --disk "$disk" --dry-run
echo "@@SHOWCASE-DONE@@"
