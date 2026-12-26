# Runs in the guest (sh), as root, with a network card: test/netstate.sh puts MODE (kernel: core-vm,
# networkmanager: core-hw), FIELDS (what os-netstate asks nmcli for), DEFAULT_USER and
# test/view-wait.sh in front of it. One "ok   - ..." or "FAIL - ..." line per check, and
# "netstate-guest: the end" as the last line.
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
is() { if [ "$2" = "$3" ]; then ok "$1: $3"; else bad "$1: '$3', not '$2'"; fi; }
STATE=/run/os/net.state
STATUS=/usr/libexec/os/os-status
# Hundredths of a second since the boot.
now() { read -r up _ < /proc/uptime; echo "${up%.*}${up#*.}"; }
line() { l=; read -r l 2> /dev/null < "$1"; echo "$l"; }
# until_is <file> <line> <hundredths>: waits for the line, looking every 0.05 s; leaves the time in $took.
until_is() {
	from=$(now)
	while :; do
		took=$(($(now) - from))
		[ "$(line "$1")" != "$2" ] || return 0
		[ "$took" -lt "$3" ] || return 1
		sleep 0.05
	done
}
secs() { awk -v c="$1" 'BEGIN { printf "%.2f s", c / 100 }'; }
# within <what> <file> <line> <hundredths>
within() {
	if until_is "$2" "$3" "$4"; then ok "$1: '$3' after $(secs "$took") (at most $(secs "$4"))"
	else bad "$1: '$(line "$2")' after $(secs "$took"), not '$3'"; fi
}
children() { grep -l "^PPid:[[:space:]]*$1\$" /proc/[0-9]*/status 2> /dev/null | cut -d/ -f3; }
# used <pid>: the CPU time in ticks of the process, of its children that ended and of those that live.
used() {
	for p in "$1" $(children "$1"); do cat "/proc/$p/stat" 2> /dev/null; done |
		sed 's/^.*) //' | awk '{ n += $12 + $13 + $14 + $15 } END { print n + 0 }'
}
rss() { awk '/^VmRSS:/ { print $2 }' "/proc/$1/status"; }
service_pid() { pidof os-netstate; }

within "$MODE: the network comes up at boot" $STATE "eth0 up" 3000
pid=$(service_pid)
is "one process is os-netstate" 1 "$(echo $pid | wc -w)"
is "net.state can be read by everybody and written by root alone" "644 root" "$(stat -c '%a %U' $STATE)"
if rc-service os-netstate status > /dev/null 2>&1; then ok "the service os-netstate is started"; else bad "the service os-netstate is started"; fi

# --- it ends and starts; the start is what the boot waits for, as for every service --------------
rc-service os-netstate stop > /dev/null 2>&1
if [ -e $STATE ]; then bad "a stopped service leaves no line behind: $(line $STATE)"; else ok "a stopped service leaves no line behind"; fi
from=$(now)
rc-service os-netstate start > /dev/null 2>&1
took=$(($(now) - from))
if [ "$took" -le 50 ]; then ok "$MODE: the start of the service takes $(secs "$took") of the boot (at most 0.50 s)"
else bad "$MODE: the start of the service takes $(secs "$took") of the boot (at most 0.50 s)"; fi
within "started again" $STATE "eth0 up" 300
pid=$(service_pid)

# --- the link goes and comes back -------------------------------------------------------------
ip link set eth0 down
within "$MODE: the link is killed (ip link set eth0 down)" $STATE off 200
ip link set eth0 up
within "$MODE: the link is back" $STATE "eth0 up" 3000
card=$(basename "$(readlink -f /sys/class/net/eth0/device)")
echo "$card" > /sys/bus/virtio/drivers/virtio_net/unbind
[ ! -e /sys/class/net/eth0 ] || bad "the network card is gone"
within "$MODE: the network card is taken away" $STATE off 200
echo "$card" > /sys/bus/virtio/drivers/virtio_net/bind
[ "$MODE" = networkmanager ] || { ifdown -f eth0; ifup eth0; } > /dev/null 2>&1
within "$MODE: the network card is back" $STATE "eth0 up" 3000

if [ "$MODE" = networkmanager ]; then
	# --- NetworkManager ------------------------------------------------------------------------
	nmcli -t -f "$FIELDS" device show eth0 > /tmp/answer 2>&1
	rc=$?
	if [ "$rc" -eq 0 ] && grep -Eq '^GENERAL.IP4-CONNECTIVITY:[0-4] \(' /tmp/answer; then
		ok "nmcli knows the fields os-netstate asks for: $(head -n 1 /tmp/answer)"
	else
		bad "nmcli knows the fields os-netstate asks for (exit status $rc): $(cat /tmp/answer)"
	fi
	monitor=$(pidof dbus-monitor)
	is "the events come from one dbus-monitor, a child of os-netstate" "$pid" "$(awk '/^PPid:/ { print $2 }' "/proc/${monitor:-0}/status" 2>&1)"
	# The connection outlives the restart, and the line says so all along.
	: > /tmp/seen
	(while [ ! -e /tmp/stop ]; do line $STATE; sleep 0.02; done | sort -u > /tmp/seen) &
	reader=$!
	rc-service networkmanager restart > /tmp/restart 2>&1 || bad "rc-service networkmanager restart: $(cat /tmp/restart)"
	n=0
	until nmcli -t device 2> /dev/null | grep -q '^eth0:ethernet:connected' || [ "$n" -ge 30 ]; do sleep 1; n=$((n + 1)); done
	touch /tmp/stop
	wait "$reader"
	within "NetworkManager is restarted and has eth0 again" $STATE "eth0 up" 1000
	echo "       the lines seen meanwhile: $(tr '\n' ',' < /tmp/seen)"
	is "os-netstate and its dbus-monitor are the same processes" "$pid $monitor" "$(service_pid) $(pidof dbus-monitor)"
	nmcli device disconnect eth0 > /dev/null
	within "after the restart: nmcli device disconnect eth0" $STATE off 200
	nmcli device connect eth0 > /dev/null
	within "after the restart: nmcli device connect eth0" $STATE "eth0 up" 3000
	kill "$monitor"
	n=0
	until { again=$(pidof dbus-monitor) && [ "$again" != "$monitor" ]; } || [ "$n" -ge 50 ]; do sleep 0.1; n=$((n + 1)); done
	is "a dbus-monitor that ended is started again, by the same os-netstate" "$pid" "$(awk '/^PPid:/ { print $2 }' "/proc/${again:-0}/status" 2>&1)"
	# Without NetworkManager the kernel still says what is there.
	rc-service networkmanager stop > /dev/null 2>&1
	ip link set eth0 down
	within "with NetworkManager stopped the link is killed" $STATE off 200
	rc-service networkmanager start > /dev/null 2>&1
	ip link set eth0 up
	within "NetworkManager is started again" $STATE "eth0 up" 3000
fi

# --- what it costs: 60 s in which the link goes and comes back five times, and in which (core-hw)
# the bus ends every connection of dbus-monitor within a second ----------------------------------------
pid=$(service_pid)
rm -f /tmp/stop
: > /tmp/ended
[ "$MODE" = kernel ] || (while [ ! -e /tmp/stop ]; do
	sleep 1
	m=$(pidof dbus-monitor) && kill $m && echo "$m" >> /tmp/ended
done) &
start=$(now)
before=$(used "$pid")
changes=0
for i in 1 2 3 4 5; do
	sleep 5
	ip link set eth0 down
	until_is $STATE off 200 && changes=$((changes + 1))
	sleep 1
	ip link set eth0 up
	until_is $STATE "eth0 up" 3000 && changes=$((changes + 1))
done
while [ $(($(now) - start)) -lt 6000 ]; do sleep 0.2; done
ticks=$(($(used "$pid") - before))
over=$(($(now) - start))
touch /tmp/stop
ends=$(grep -c . /tmp/ended)
[ "$MODE" = kernel ] || if [ "$ends" -ge 3 ] && [ "$ends" -le 8 ]; then ok "its dbus-monitor was ended $ends times in these seconds: it comes back after growing pauses"
else bad "its dbus-monitor was ended $ends times in these seconds, not 3 to 8"; fi
is "the link went and came back five times in the measured time, and the line followed each time" 10 "$changes"
hz=$(getconf CLK_TCK)
share=$(awk -v t="$ticks" -v h="$hz" -v o="$over" 'BEGIN { printf "%.3f", 100 * (t / h) / (o / 100) }')
if [ "$(service_pid)" = "$pid" ] && awk -v s="$share" 'BEGIN { exit !(s < 0.5) }'; then
	ok "$MODE: os-netstate with its children used $share % of a CPU over $(secs "$over"), five changes of the link and $ends ends of dbus-monitor in it (under 0.5 %)"
else
	bad "$MODE: os-netstate with its children used $share % of a CPU over $(secs "$over") (under 0.5 %)"
fi
echo "       memory (VmRSS): $(for p in $pid $(children "$pid"); do echo "$(cat "/proc/$p/comm") $(rss "$p") KiB"; done | tr '\n' ' ')"

if [ "$MODE" = kernel ]; then
	# --- 200 changes: the file is always one whole line, and the memory stays ----------------------------
	# The address goes and comes back, and each change is waited for before the next: so the file is
	# known to be replaced each time. (A link that changes faster than once a second is never seen up:
	# the kernel reports a carrier that is back only that often.)
	# QEMU's network gives an IPv6 address as well, with which eth0 is still connected: not here.
	six=/proc/sys/net/ipv6/conf/eth0/disable_ipv6
	[ ! -e $six ] || echo 1 > $six
	address=$(ip -4 addr show dev eth0 | awk '$1 == "inet" { print $2 }')
	flap() { # <n>: n times both ways; the changes that were seen in $changes
		i=0
		changes=0
		while [ "$i" -lt "$1" ]; do
			ip addr del "$address" dev eth0
			until_is $STATE off 200 && changes=$((changes + 1))
			ip addr add "$address" dev eth0
			until_is $STATE "eth0 up" 200 && changes=$((changes + 1))
			i=$((i + 1))
		done
	}
	flap 10
	small=$(rss "$pid")
	rm -f /tmp/stop /tmp/seen
	# What the reader saw: how often it read, how often the line was another one than before, and
	# the lines that must never be there.
	(while [ ! -e /tmp/stop ]; do line $STATE; done |
		awk 'NR > 1 && $0 != last { turns++ } { last = $0 } $0 != "off" && $0 != "eth0 up" { wrong[$0] }
			END { print NR, turns + 0; for (w in wrong) print "[" w "]" }' > /tmp/seen) &
	reader=$!
	flap 100
	touch /tmp/stop
	wait "$reader"
	big=$(rss "$pid")
	[ ! -e $six ] || echo 0 > $six
	read -r reads turns < /tmp/seen
	is "the file was replaced 200 times" 200 "$changes"
	if [ "$turns" -ge 10 ]; then ok "meanwhile a reader read it $reads times and saw it change $turns times (at least 10)"
	else bad "meanwhile a reader read it $reads times and saw it change $turns times (at least 10)"; fi
	is "what it read other than the whole lines 'off' and 'eth0 up'" "" "$(tail -n +2 /tmp/seen)"
	if [ $((big - small)) -le 64 ]; then ok "os-netstate does not grow in 200 changes: $small KiB before, $big KiB after"
	else bad "os-netstate grows in 200 changes: $small KiB before, $big KiB after"; fi

	# --- it is killed, and what it wrote last is no longer true ---------------------------------------------
	within "after the last change" $STATE "eth0 up" 300
	kill -9 "$(service_pid)"
	ip link set eth0 down
	within "killed, it is started again by its supervisor" $STATE off 1000
	ip link set eth0 up
	within "and goes on" $STATE "eth0 up" 1000

	# --- Wi-Fi, a captive portal: a second os-netstate, for which eth0 is a wireless card, with an
	# nmcli and a dbus-monitor that say what this test wants ----------------------------------------------
	N=/tmp/net
	mkdir -p $N/sys/eth0/device $N/sys/eth0/phy80211 $N/run
	mkfifo $N/events
	cat > $N/nmcli <<-'SCRIPT'
		#!/bin/sh
		echo "$*" > /tmp/net/asked
		echo x >> /tmp/net/questions
		fails=$(cat /tmp/net/fails 2> /dev/null) || fails=0
		if [ "$fails" -gt 0 ]; then
			echo $((fails - 1)) > /tmp/net/fails
			echo "Error: NetworkManager is not running." >&2
			exit 8
		fi
		cat /tmp/net/answer
	SCRIPT
	cat > $N/monitor <<-'SCRIPT'
		#!/bin/sh
		[ ! -e /tmp/net/away ] || exit 1
		# What the real one writes once it listens, before any signal.
		printf '#type\ttimestamp\tserial\tsender\tdestination\tpath\tinterface\tmember\n#\t\t\t\t\tin_reply_to\n'
		exec cat /tmp/net/events
	SCRIPT
	chmod 755 $N $N/run $N/nmcli $N/monitor
	# air <connectivity> <strength> <name>
	air() {
		{
			printf 'GENERAL.IP4-CONNECTIVITY:%s (x)\nGENERAL.IP6-CONNECTIVITY:1 (none)\n' "$1"
			printf 'AP[1].IN-USE: \nAP[1].SSID-HEX:6E656172\nAP[1].SIGNAL:99\nAP[2].IN-USE:*\nAP[2].SSID-HEX:%s\nAP[2].SIGNAL:%s\n' \
				"$(printf '%s' "$3" | od -An -v -tx1 | tr -d ' \n')" "$2"
		} > $N/answer.new
		mv $N/answer.new $N/answer
	}
	event() { printf 'sig\t1.5\t9\t:1.4\t<none>\t/org/freedesktop/NetworkManager\torg.freedesktop.DBus.Properties\tPropertiesChanged\n' >&9; }
	# The children of the second os-netstate: the source of its events (a `cat`), a question under way.
	named() { for p in $(children "$second"); do [ "$(cat "/proc/$p/comm" 2> /dev/null)" != "$1" ] || echo "$p"; done; }
	source_of() { named cat; }
	asking() { named nmcli; }
	air 4 72 home
	/usr/libexec/os/os-netstate --out $N/run --sys $N/sys --nmcli $N/nmcli --monitor $N/monitor &
	second=$!
	exec 9> $N/events
	within "Wi-Fi: the name of the network and its strength" $N/run/net.state "home 72%" 500
	is "what nmcli was asked" "-t -f $FIELDS device show eth0" "$(cat $N/asked)"
	air 4 38 home
	event
	within "Wi-Fi: a signal of NetworkManager, and the strength is the new one" $N/run/net.state "home 38%" 500
	air 2 38 hotel
	event
	within "a captive portal" $N/run/net.state portal 500
	is "os-status shows it" "net:portal" "$(OS_STATUS_RUN=$N/run $STATUS | sed 's/^agent:[^ ]*  \(net:[^ ]*\)  .*/\1/')"
	: > $N/answer
	ip link set eth0 down
	within "Wi-Fi: the link is killed" $N/run/net.state off 200
	rm -f $N/asked
	ip link set eth0 up
	# Only once the question is answered is the line the final one.
	n=0
	while [ "$n" -lt 100 ] && { [ ! -e $N/asked ] || [ -n "$(asking)" ]; }; do sleep 0.1; n=$((n + 1)); done
	if [ -e $N/asked ]; then ok "NetworkManager was asked again"; else bad "NetworkManager was asked again"; fi
	within "and says nothing: the interface is named" $N/run/net.state "eth0 up" 300
	old=$(source_of)
	exec 9>&-
	n=0
	until { new=$(source_of) && [ -n "$new" ] && [ "$new" != "$old" ]; } || [ "$n" -ge 100 ]; do sleep 0.1; n=$((n + 1)); done
	if [ -n "$old" ] && [ -n "$new" ] && [ "$new" != "$old" ]; then ok "the source of the events ended and was started again"
	else bad "the source of the events ended and was started again ('$old', then '$new')"; fi
	air 4 50 again
	exec 9> $N/events
	n=0
	while [ "$n" -lt 40 ] && [ "$(line $N/run/net.state)" != "again 50%" ]; do event; sleep 0.25; n=$((n + 1)); done
	is "and its signals count" "again 50%" "$(line $N/run/net.state)"

	# --- what changes while nobody listens, and questions without an answer; the link stays as it is -----------
	questions() { grep -c . $N/questions; }
	# asked_to <n> <seconds>: waits for the n-th question since the count began, answered or not.
	asked_to() {
		n=$(($2 * 10))
		while [ "$n" -gt 0 ] && { [ "$(questions)" -lt "$1" ] || [ -n "$(asking)" ]; }; do sleep 0.1; n=$((n - 1)); done
		[ "$n" -gt 0 ]
	}
	sleep 3 # the last question of those signals
	: > $N/questions
	touch $N/away
	exec 9>&-
	if asked_to 1 5; then ok "the source of the events ends, and one question follows"
	else bad "the source of the events ends, and one question follows: $(questions)"; fi
	air 2 50 hotel
	sleep 3
	is "a portal comes while nobody listens: the line does not know yet" "again 50%" "$(line $N/run/net.state)"
	rm $N/away
	exec 9> $N/events # it waits here until the source is back
	within "the source is back and says nothing: the line comes right without a signal" $N/run/net.state portal 500
	air 4 61 home
	event
	within "the portal is gone" $N/run/net.state "home 61%" 500
	sleep 2

	: > $N/questions
	echo 2 > $N/fails
	air 4 44 later
	event
	asked_to 2 6
	is "nmcli fails twice: the line stays meanwhile" "home 61%" "$(line $N/run/net.state)"
	within "it answers then: the line comes right without another signal" $N/run/net.state "later 44%" 700
	is "questions this took" 3 "$(questions)"
	sleep 2

	: > $N/questions
	echo 99 > $N/fails
	event
	asked_to 1 5 || bad "a question that fails"
	ip link set eth0 down
	within "the link goes while a question waits for its next time" $N/run/net.state off 200
	: > $N/questions
	sleep 7
	is "questions without a link, in 7 s" 0 "$(questions)"
	echo 0 > $N/fails
	ip link set eth0 up
	within "the link is back" $N/run/net.state "later 44%" 700
	sleep 2

	: > $N/questions
	echo 99 > $N/fails
	event
	within "nmcli does not answer any more: the name goes" $N/run/net.state "eth0 up" 5000
	sleep 5
	is "questions until then, and none after" 5 "$(questions)"
	echo 0 > $N/fails
	event
	within "NetworkManager says something again: the name is back" $N/run/net.state "later 44%" 500

	# --- the status line -----------------------------------------------------------------------------------
	# fields <what> <wanted> <net.state> [<capacity> <status>]: os-status for tmux, without the colours and the time.
	export OS_STATUS_RUN=/tmp/status/run OS_STATUS_POWER=/tmp/status/power
	fields() {
		rm -rf /tmp/status
		mkdir -p $OS_STATUS_RUN $OS_STATUS_POWER/AC
		echo claude > $OS_STATUS_RUN/agent.state
		[ -z "$3" ] || echo "$3" > $OS_STATUS_RUN/net.state
		[ -z "${notice+x}" ] || printf '%s' "$notice" > $OS_STATUS_RUN/disk.notice
		if [ $# -gt 3 ]; then
			mkdir $OS_STATUS_POWER/BAT0
			echo "$4" > $OS_STATUS_POWER/BAT0/capacity
			echo "$5" > $OS_STATUS_POWER/BAT0/status
		fi
		out=$($STATUS)
		is "os-status, $1" "$2  HH:MM" "$(echo "$out" | sed 's/[0-2][0-9]:[0-5][0-9]$/HH:MM/')"
	}
	RED='#[fg=white,bg=red]'
	END='#[default]'
	fields "a cable and no battery" "agent:claude  net:eth  bat:n/a" "eth0 up"
	fields "a battery that is charged" "agent:claude  net:eth  bat:87%+" "eth0 up" 87 Charging
	fields "a battery in use" "agent:claude  net:home 72%  bat:23%-" "home 72%" 23 Discharging
	fields "under 15 % in red" "agent:claude  net:home 72%  ${RED}bat:14%-$END" "home 72%" 14 Discharging
	fields "under 15 % and charged is not" "agent:claude  net:home 72%  bat:14%+" "home 72%" 14 Charging
	fields "no network in red" "agent:claude  ${RED}net:off$END  bat:n/a" off
	fields "no net.state" "agent:claude  ${RED}net:off$END  bat:n/a" ""
	fields "a network called off" "agent:claude  net:off 72%  bat:n/a" "off 72%"
	notice='The disk is 91 % full. #(touch /tmp/pwn)' # of os-diskwatch: its text is for a login shell, not for here
	fields "the disk is nearly full" "agent:claude  net:eth  bat:n/a  ${RED}disk:full$END" "eth0 up"
	notice=
	fields "an empty notice" "agent:claude  net:eth  bat:n/a" "eth0 up"
	unset notice OS_STATUS_RUN OS_STATUS_POWER
	is "os-status on this machine" "agent:off  net:eth  bat:n/a  HH:MM" "$($STATUS | sed 's/[0-2][0-9]:[0-5][0-9]$/HH:MM/')"

	# --- a network with a hostile name, through all of it: nmcli, net.state, os-status, tmux ----------------
	# The status line belongs to the user's session, so tmux is the user's. The control gives tmux the line
	# as it is in net.state, to show that the name is one that tmux expands.
	cat > /tmp/hostile.sh <<-'SCRIPT'
		T="tmux -u -L terminals -f /dev/null"
		PANE=one
		WAIT=15
		export OS_STATUS_RUN=/tmp/net/run
		careless() { printf '%s\n' 'set -g status-interval 1' 'set -g status-right-length 80' "set -g status-right '#(cat /tmp/net/run/net.state)'" > /tmp/careless.conf; }
		case $1 in
		rang) inside='rang session' ;;
		careless) careless; inside='tmux -L careless -f /tmp/careless.conf new-session' ;;
		esac
		new_terminal -s one -x 100 -y 10 "env -u TMUX -u TMUX_PANE TERM=tmux-256color HOME=/tmp/hostile-home $inside" || { echo "no terminal: $why"; exit 1; }
		await "$2"
		rc=$?
		[ "$1" = rang ] && T2="tmux" || T2="tmux -L careless"
		[ "$rc" -eq 0 ] || { echo "the screen:"; printf '%s\n' "$plain" | sed 's/^/  | /'; }
		printf '%s\n' "$plain" | grep '[^ ]' | tail -n 1
		$T2 kill-server
		end_terminal
		exit $rc
	SCRIPT
	{ cat /tmp/view-wait.sh; cat /tmp/hostile.sh; } > /tmp/hostile-user.sh
	mkdir -p /tmp/hostile-home
	chown "$DEFAULT_USER" /tmp/hostile-home
	chmod 755 /tmp/hostile-user.sh
	as_user() { su -s /bin/sh "$DEFAULT_USER" -c "sh /tmp/hostile-user.sh $1 '$2'"; }
	# name <name> <the line in net.state> <an extended regex for the screen, or nothing>
	name() {
		air 4 72 "$1"
		event
		within "a network called $(printf '%s' "$1" | tr -c ' -~' '?')" $N/run/net.state "$2" 500
		[ -n "$3" ] || return 0
		out=$(as_user rang "1 agent:off  net:$3  bat:n/a  [0-2][0-9]:[0-5][0-9]" 2>&1)
		rc=$?
		if [ "$rc" -eq 0 ] && [ ! -e /tmp/pwn ]; then ok "the status line of rang session shows it and runs nothing: $out"
		else bad "the status line of rang session shows it and runs nothing: $out $(ls /tmp/pwn 2>&1)"; fi
		rm -f /tmp/pwn
	}
	name '#(touch /tmp/pwn)' '#(touch /tmp/pwn) 72%' '#\(touch /tmp/pwn\) 72%'
	name '#[fg=red]#{pid}%H' '#[fg=red]#{pid}%H 72%' '#\[fg=red\]#\{pid\}%H 72%'
	if out=$(as_user careless '1 ^\[.* [0-9]+%H 72%$' 2>&1); then ok "the control: without the care of os-status tmux expands that name: $out"
	else bad "the control: without the care of os-status tmux expands that name: $out"; fi
	name "$(printf '\033]0;x\007\033[2J\na\342\200\256b')" '?]0;x??[2J?a?b 72%' '\?\]0;x\?\?\[2J\?a\?b 72%'
	name 'a name of thirty-two characters..' 'a name of thirty-tw~ 72%' 'a name of thirty-tw~ 72%'
	name "\$(touch /tmp/pwn)" "\$(touch /tmp/pwn) 72%" '\$\(touch /tmp/pwn\) 72%'
	kill "$second"
	exec 9>&-
fi
echo "netstate-guest: the end"
exit $fail
