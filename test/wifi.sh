#!/bin/sh
# T03.1 (and T10.5) end-to-end: this system joins a Wi-Fi network the way the product does it,
# NetworkManager with iwd. core-hw boots in one VM without a network card. The kernel simulates
# two radios there (mac80211_hwsim); the second one goes into a network namespace, where hostapd
# runs an access point of a WPA2, of a WPA3 and of an open network, and dnsmasq gives addresses.
# Checked:
#   - the unprivileged user joins with `nmcli --ask device wifi connect`: `nmcli -t device` shows
#     wlan0:wifi:connected and wlan0 has an address of the namespace; a wrong passphrase is
#     refused in words before, and the installer then asks for another one;
#   - out of range and back in range, it joins again by itself, if the last scan is over half a
#     minute old when the link is lost. The other case mostly fails (F116): it is measured, one
#     line that is neither ok nor FAIL;
#   - the installer joins an open network whose name begins with a dash, and carries it over, twice
#     with the same answer; of a network whose name is not UTF-8 it says that it cannot be joined,
#     and of one that is not there that it is not in reach;
#   - a passphrase typed for longer than the 90 s of nmcli joins, and nothing of it, nor of one that
#     is left with Ctrl-C, is shown or reaches the next program on the terminal (F174); when iwd
#     hangs, the installer says that the time was over;
#   - the installer's wizard lists the networks and joins the selected one (WPA3), also after a
#     mistyped passphrase;
#   - what the installer carries over to the disk is enough to join by itself at a first start,
#     also when iwd is slow to start (F126);
#   - the passphrase, a random one, is on no command line and in no log.
# hostapd, dnsmasq and iw (test/wifi.lock) and the modules the image does not have, from the
# package of its own kernel, come on a second disk; the image is the one that ships. It has no
# part of the wireless drivers, so those are more than the simulated radio: they are listed.
# Not tested: real hardware and its firmware.
set -u
fail=0
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*"; fail=1; }
check() { desc=$1; shift; if "$@" >/dev/null 2>&1; then ok "$desc"; else bad "$desc"; return 1; fi; }
no() { ! "$@"; }

# hide <file with a secret>...: copies its input, without the lines that have half of a secret or
# more, whatever stands between its characters. Everything the test prints goes through it, in
# the guest and on the host: what leaks a passphrase must not be published by the test. Half,
# because a screen may break it: one of two pieces always holds the first half or the second.
HIDDEN="(a line with a passphrase: withheld)"
hide() {
	{ for f; do cat "$f"; echo; done; cat; } | LC_ALL=C awk -v hidden="$HIDDEN" -v files=$# '
		NR <= files { n = int(length($0) / 2); half[++h] = substr($0, 1, n); half[++h] = substr($0, n + 1); next }
		{ t = $0; gsub(/[^A-Za-z0-9]/, "", t); hit = 0
			for (i = 1; i <= h; i++) if (half[i] == "" || index(t, half[i])) hit = 1
			print hit ? hidden : $0 }'
}
if [ "${1:-}" = hide ]; then shift; hide "$@"; exit; fi

# ---- in the guest: sh wifi.sh guest <unprivileged user> <WPA2 network> <WPA3 network> <open network> ----
if [ "${1:-}" = guest ]; then
	user=$2 net=$3 net3=$4 open=$5
	export NO_COLOR=1
	cd /run/kit || exit 1
	R=/run/kit/root
	# within <seconds> <command>: until it succeeds.
	within() { w=$(($(date +%s) + $1)); shift; until "$@" >/dev/null 2>&1; do [ "$(date +%s)" -lt "$w" ] || return 1; sleep 1; done; }
	# The programs of the kit run with the kit's own libraries.
	kit() { k=$1; shift; "$R/lib/ld-musl-x86_64.so.1" --library-path "$R/usr/lib" "$R/usr/sbin/$k" "$@"; }
	in_ap() { k=$1; shift; ip netns exec ap "$R/lib/ld-musl-x86_64.so.1" --library-path "$R/usr/lib" "$R/usr/sbin/$k" "$@"; }
	connected() { nmcli -t -e no device | grep -qxF "wlan0:wifi:connected:$1"; }
	address() { ip -4 addr show wlan0 | grep -q "inet 10[.]77[.]$1[.]" && ip -br addr show wlan0 | grep -q " 10[.]77[.]$1[.]"; }
	joined() { connected "$1" && address "$2"; }
	lists() { for l in "$net" "$net3" "$open"; do installer wifi-list | grep -qxE -- "[0-9]+:$l" || return 1; done; }
	# disk <directory>: an empty one for the disk, with what `installer-wifi carry` needs there. Its
	# git is a stand-in that ignores every file it is asked about: the real one is
	# test/installed-network.sh's.
	disk() {
		mkdir -p "$1/bin" "$1/lib" "$1/etc/NetworkManager"
		cp /bin/busybox "$1/bin/" && cp /lib/ld-musl-x86_64.so.1 "$1/lib/"
		printf '#!/bin/busybox sh\nexec /bin/busybox cat\n' > "$1/bin/git" && chmod 755 "$1/bin/git"
	}
	one="Wi-Fi networks joined on this medium and carried over: 1"
	# said <lines>: the last ones of iwd, NetworkManager and the kernel's Wi-Fi. Not what iwd says
	# a radio can do: a hundred lines that begin with a tab.
	said() { logread | grep -E 'iwd: [^	]|NetworkManager\[|kernel:.*(wlan|phy|80211)' | cut -c 1-220 | tail -n "$1"; }
	# A terminal, as the person has it: `term <user> <command>` opens it, `screen` is what it
	# shows. tmux types the passphrase from a file: it is on no command line.
	term() {
		tty_user=$1
		cp right wrong /tmp/ && chown "$1" /tmp/right /tmp/wrong
		tm "new-session -d -s t -x 110 -y 40 '$2'"
	}
	tm() { su -s /bin/sh "$tty_user" -c "TERM=xterm tmux -u -f /dev/null -L wifi $1"; }
	screen() { tm "capture-pane -p -t t"; }
	shows() { screen | grep -qF -- "$1"; }
	# The question of nmcli or of the installer, not answered yet: the last line on the screen. An
	# answered one, as before a second attempt in the wizard, stays there with its answer's outcome below.
	asks() { screen | sed '/^ *$/d' | tail -n 1 | grep -q '^Password (.*): *$'; }
	type_in() { tm "load-buffer /tmp/$1" && tm "paste-buffer -d -t t" && tm "send-keys -t t Enter"; }
	keys() { tm "send-keys -t t $1"; sleep 0.5; }
	close() { tm kill-server; rm -f /tmp/right /tmp/wrong; }
	show() { screen | sed -e '/^$/d' -e 's/^/  | /'; }

	# In the order of a boot with one radio: its driver, iwd, NetworkManager. With iwd running, the
	# kernel may give radio 1 the name wlan0 in the moment between iwd's deleting that of radio 0
	# and making it anew; iwd then fails and leaves radio 0 without an interface (F122, D03.5).
	wifi_stop() { rc-service -q networkmanager stop; rc-service -q iwd stop; }
	wifi_start() { rc-service -q iwd start; rc-service -q networkmanager start; }
	wifi_stop
	cp -R modules/* "/lib/modules/$(uname -r)/" && depmod -a && modprobe mac80211_hwsim radios=2
	mount -t debugfs debugfs /sys/kernel/debug 2>/dev/null
	range=/sys/kernel/debug/ieee80211/phy0/hwsim/group
	ip netns add ap
	kit iw phy phy1 set netns name ap
	wifi_start
	for i in $(in_ap iw dev | sed -n 's/^.*Interface //p'); do in_ap iw dev "$i" del; done
	in_ap iw phy phy1 interface add ap0 type __ap
	in_ap hostapd -B -t hostapd.conf > hostapd.log || cat hostapd.log
	for i in 0 1 2; do ip -n ap addr add "10.77.$((i + 1)).1/24" dev ap$i; done
	in_ap dnsmasq --user=root --conf-file=/dev/null --bind-dynamic --dhcp-range=10.77.1.10,10.77.1.50 \
		--dhcp-range=10.77.2.10,10.77.2.50 --dhcp-range=10.77.3.10,10.77.3.50 '--address=/#/10.77.1.1' --pid-file=/run/kit/dnsmasq.pid \
		--dhcp-leasefile=/run/kit/leases
	# Every command line from here on, looked through for the passphrases.
	{ cat right; echo; cat wrong; echo; } > secrets
	while :; do
		cat /proc/[0-9]*/cmdline 2>/dev/null | tr '\0' '\n' | grep -qF -f secrets && echo >> on-argv
		echo >> looked; sleep 1
	done &
	watcher=$!

	echo "== the unprivileged user"
	check "NetworkManager has one radio, not the access point's" eval \
		'within 30 eval "nmcli -t device | grep -q ^wlan0:wifi:disconnected" && no eval "nmcli -t device | grep -q ^wlan1:"' || {
		echo "iwd: $(pidof iwd || echo does not run)"
		for i in "ip link" "kit iw dev" "ip -n ap link" "in_ap iw dev" "nmcli device"; do echo "-- $i"; $i 2>&1; done
		said 60
	}
	check "the installer's list has the three networks, each with its name as it is" within 60 lists
	connect() { term "$user" "nmcli --ask device wifi connect \"$net\"; echo RC=\$?; sleep 1000"; within 60 asks && type_in "$1" && within 120 shows RC=; }
	connect wrong
	check "a wrong passphrase is refused, in words" eval \
		'shows "Error: Connection activation failed" && no shows RC=0 && no connected "$net"'
	show; close
	term root "/usr/libexec/os/installer-wifi join \"$net\"; echo RC=\$?; sleep 1000"
	check "the installer asks anew where the saved passphrase was refused, and joins" eval \
		'within 60 asks && type_in right && within 60 shows RC=0 && connected "$net"'
	show; close
	term root "/usr/libexec/os/installer-wifi join \"$net\"; echo RC=\$?; sleep 1000"
	check "it joins a saved network without a question" eval 'within 60 shows RC=0 && no shows Password'
	show; close
	# For nmcli the profile of the refused attempt has to go: it keeps what was typed.
	su -s /bin/sh "$user" -c "nmcli connection delete \"$net\"" >/dev/null
	connect right
	check "the right one joins the WPA2 network" shows RC=0
	show; close
	check "nmcli -t device shows wlan0:wifi:connected" connected "$net"
	check "ip -4 addr and ip -br addr show an address of the namespace on wlan0" address 1
	nmcli -t device | grep ^wlan0; ip -br addr show wlan0
	check "the access point answers, and the installer says online" eval 'ping -c 1 -W 5 10.77.1.1 && installer net-state'

	echo "== out of range and back"
	# lose <seconds>: out of range for 5 s, then so long at most until it has joined again; $n is
	# how long that took. 2: there was no link, or it was not lost, so nothing is known.
	lose() {
		n=
		connected "$net" || return 2
		echo 2 > "$range"
		within 60 no connected "$net" || { echo 1 > "$range"; return 2; }
		sleep 5
		echo 1 > "$range"
		t=$(date +%s)
		within "$1" joined "$net" 1; rc=$?
		n=$(($(date +%s) - t))
		return $rc
	}
	# What the kernel saw in a scan it forgets after 30 s.
	sleep 35
	check "a link lost 35 s after a scan: back in range it joins again by itself" lose 180
	if [ -z "$n" ]; then echo "no link was lost"; else echo "after $n s"; fi
	# Until then iwd tries the access point that has just gone, and mostly nothing joins after
	# that: an open defect (F116, D03.5). Measured here, not judged.
	nmcli device wifi list --rescan yes >/dev/null
	lose 100; rc=$?
	case $rc in
	0) echo "F116  - a link lost right after a scan: joined again by itself after $n s" ;;
	2) echo "F116  - a link lost right after a scan: not measured, no link was lost" ;;
	*)
		echo "F116  - a link lost right after a scan: not joined again in $n s"
		timeout 60 nmcli connection up "$net" >/dev/null 2>&1
		;;
	esac

	echo "== names"
	nmcli connection delete "$net" >/dev/null
	term root "installer wifi-join --ssid=$open; installer ask; echo RC=\$?; sleep 1000"
	check "an open network whose name begins with a dash is joined, without a question" eval 'within 120 shows RC=0 && within 30 joined "$open" 3'
	show; close
	disk open
	check "it is carried over, with a file of iwd's for an open network" eval \
		'[ "$(/usr/libexec/os/installer-wifi carry /run/kit/open)" = "$one" ] && [ "$(ls open/var/lib/iwd/*.open | wc -l)" = 1 ]'
	check "carried a second time it counts the same" [ "$(/usr/libexec/os/installer-wifi carry /run/kit/open)" = "$one" ]
	nmcli connection delete id "$open" >/dev/null
	# iwd takes no such network (D03.5), so only who types the name comes here.
	check "a network whose name is not UTF-8 is on the air, and not in the list" eval \
		'kit iw dev wlan0 scan dump | grep -qF "SSID: caf\xe9" && no eval "installer wifi-list | grep -q caf"'
	term root "installer wifi-join --ssid=\$(printf %b caf\\\\0351); installer ask; echo RC=\$?; sleep 1000"
	check "and who asks for it is told that it cannot be joined" within 30 shows "no network with such a name can be joined here"
	show; close
	term root "installer wifi-join --ssid=none$open; installer ask; echo RC=\$?; sleep 1000"
	check "of a network that is not there it says so" within 30 shows "no network of this name is in reach"
	show; close
	rm -rf /run/installer

	echo "== a passphrase typed for longer than nmcli waits"
	head -c 10 right > half1; tail -c +11 right > half2
	{ cat half1; echo; cat half2; echo; } > halves
	half() { tm "load-buffer /run/kit/$1" && tm "paste-buffer -d -t t"; }
	# cat comes next on the terminal: what is typed then is there twice, from the terminal and from it.
	join() { term root "/usr/libexec/os/installer-wifi join \"$net\"; echo RC=\$?; exec cat"; within 60 asks && half half1; }
	join
	sleep 95
	half half2; keys Enter
	check "it joins the network" eval 'within 60 shows RC=0 && within 30 joined "$net" 1'
	check "nothing of it is on the screen" no eval 'screen | grep -qF -f halves'
	show; close
	nmcli connection delete "$net" >/dev/null
	join
	keys C-c
	check "Ctrl-C ends the question" within 10 shows RC=1
	keys after-it; keys Enter
	check "after it the terminal shows what is typed, and the next program has nothing from before" eval \
		'[ "$(screen | grep -cx after-it)" = 2 ] && no eval "screen | grep -qF -f halves"'
	check "and no profile is left" no eval 'nmcli -g type connection show | grep -q wireless'
	show; close

	echo "== the installer's wizard"
	term root "/usr/libexec/os/installer-wizard; sleep 1000"
	# choose: the row of the WPA3 network, then the button.
	choose() {
		n=40
		until screen | grep -qE "█ +[0-9]+ +$net3 " || [ $n -eq 0 ]; do
			n=$((n - 1))
			case $((n % 4)) in 3) keys Tab ;; *) keys j ;; esac
		done
		n=12
		until shows "█ Join the selected" || [ $n -eq 0 ]; do n=$((n - 1)); keys Tab; done
		keys Enter
		within 60 asks
	}
	within 60 shows "Press Enter to start" && keys Enter
	check "its network step lists the WPA3 network" within 60 shows "$net3"
	choose && type_in wrong
	check "a mistyped passphrase is refused, and the step says so" eval \
		'within 120 shows "could not join $net3; if it has a password" && no connected "$net3"'
	show
	choose && type_in right
	check "at the second attempt it joins" within 120 joined "$net3" 2
	check "and the step says so" within 30 shows "joined $net3"
	check "the only Wi-Fi profile is this network's, with its plain name and the passphrase" eval \
		'[ "$(nmcli -e no -g type,name connection show | grep ^802-11-wireless:)" = "802-11-wireless:$net3" ] &&
			grep -rqF -f right /etc/NetworkManager/system-connections'
	show; close

	echo "== iwd hangs"
	kill -STOP $(pidof iwd)
	term root "installer wifi-join --ssid=\"$net\"; installer ask; echo RC=\$?; sleep 1000"
	check "the installer says that the time was over" within 130 shows "the time for it was over; try again"
	kill -CONT $(pidof iwd)
	show; close

	echo "== the first start of the installed system"
	# What the installer calls.
	disk disk
	/usr/libexec/os/installer-wifi carry /run/kit/disk > carried
	cat carried
	check "one joined network is carried over" grep -qx "$one" carried
	wifi_stop
	rm -f /etc/NetworkManager/system-connections/*.nmconnection /var/lib/iwd/*.psk /var/lib/NetworkManager/timestamps
	cp -p disk/etc/NetworkManager/system-connections/* /etc/NetworkManager/system-connections/
	cp -p disk/var/lib/iwd/* /var/lib/iwd/
	# As at a boot, the driver's interface is there: iwd's own went with iwd, and without one
	# NetworkManager would not ask for iwd.
	kit iw phy phy0 interface add wlan0 type managed
	# iwd is slow, and NetworkManager asks for it once, so its service has to wait (F126): in the place
	# of iwd is a program that becomes the real one late (test/guest-check/src/lateiwd.rs).
	mkdir /usr/libexec/late && mv /usr/libexec/iwd /usr/libexec/late/ && cp guest-check /usr/libexec/iwd
	wifi_start
	check "with these files alone it joins by itself, though iwd comes 2 s late" within 120 joined "$net3" 2

	echo "== the passphrase"
	check "the command lines were looked through, and none has it" [ "$(wc -l < looked)" -gt 20 -a ! -e on-argv ]
	sh -c 'sleep 10; :' "$(cat right)" &
	check "one that has it is found" within 10 [ -e on-argv ]
	kill $watcher
	check "no log has it, nor the installer's state" no eval '{ logread; dmesg; cat hostapd.log; find /var/log /run/installer -type f -exec cat {} +; } 2>/dev/null | grep -qF -f secrets'
	[ $fail -eq 0 ] || said 150
	echo "GUEST-DONE"
	exit $fail
fi

TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
cd "$ROOT" || exit 1

# ---- in the container: the disk with what the test needs and the image does not have ----
if [ "${1:-}" = make-kit ]; then
	kit=$2 kver=$3 rootfs=$4
	# The build's own way to a package: fetched at the lock's version, its SHA-256 the lock's,
	# signed by a pinned Alpine key. The mirror, its branch and ARCH are the recipe's.
	. ./recipe.conf
	OUT=/tmp/out APK=apk
	sed -n '/^die() {/p; /^APK_CACHE=/p; /^ALPINE_KEYS_DIR=/p; /^WIFI_TEST_LOCK=/p
		/^verify_alpine_keys() {/,/^}/p; /^lock_entries() {/,/^}/p; /^check_lock() {/,/^}/p
		/^lock_files() {/p; /^fetch_locked() {/,/^}/p; /^verify_signatures() {/,/^}/p' build.sh > /tmp/functions
	. /tmp/functions
	set -e
	verify_alpine_keys
	grep '^linux-lts ' recipe/core-hw.lock > /tmp/kernel.lock
	for l in "$WIFI_TEST_LOCK" /tmp/kernel.lock; do fetch_locked "$l" >&2; verify_signatures "$l"; done
	chown -R "$HOST_UID:$HOST_GID" out/.cache
	mkdir -p /kit/root /kernel
	apk add -q --root /kit/root --initdb --no-network --no-cache --no-scripts --repositories-file /dev/null \
		--keys-dir "$ALPINE_KEYS_DIR" $(lock_files "$WIFI_TEST_LOCK")
	# The simulated radio and all it needs, as far as the image has it not.
	tar -xzf "$(lock_files /tmp/kernel.lock)" -C /kernel "lib/modules/$kver" 2>/dev/null ||
		die "no lib/modules/$kver in the package linux-lts of recipe/core-hw.lock"
	from=/kernel/lib/modules/$kver has=$rootfs/lib/modules/$kver
	for m in $(sed -n 's/^\([^:]*\/mac80211_hwsim[.]ko[^:]*\):/\1/p; s/^\([^:]*\/[cg]cm[.]ko[^:]*\):.*/\1/p' "$from/modules.dep"); do
		m=${m%.gz}
		[ -e "$has/$m" ] && continue
		mkdir -p "/kit/modules/${m%/*}"
		gzip -dc "$from/$m.gz" > "/kit/modules/$m"
		m=${m##*/}; echo "MODULE=${m%.ko}"
	done
	cp test/wifi.sh out/test/guest-check /kit/
	tar -cf "$kit" -C /kit root modules wifi.sh guest-check
	exit 0
fi

unset VARIANT SOURCE_DATE_EPOCH IMAGE EXTRA_DISK DIRECT NET LIVE_FIRST DISK_BUS RTC
. "$TESTDIR/common.sh"
if [ "$VARIANT" = core-hw ]; then hw=out; else hw=out/core-hw; fi
if [ ! -s "$hw/$PRODUCT_ID.efi" ] || [ ! -d "$hw/rootfs/lib/modules" ]; then
	echo "no $hw/$PRODUCT_ID.efi: building core-hw first"
	VARIANT=core-hw ./build.sh all || exit 1
fi
d=out/test
right=$d/wifi.right wrong=$d/wifi.wrong conf=$d/wifi.hostapd kitimg=$d/wifi.img
cleanup() { rm -f "$right" "$wrong" "$conf" "$kitimg"; }
trap cleanup EXIT
mkdir -p "$d"
cleanup
kver=$(ls "$hw/rootfs/lib/modules")
if guest_check; then ok "test/guest-check is built, and its unit tests pass"; else bad "test/guest-check is built, and its unit tests pass"; exit 1; fi
echo "== the access point"
made=$(docker run --rm -e HOST_UID="$(id -u)" -e HOST_GID="$(id -g)" -v "$ROOT":/work -w /work \
	"alpine:${ALPINE_BRANCH#v}" sh test/wifi.sh make-kit "$kitimg" "$kver" "$hw/rootfs") || { bad "the disk of the access point is made"; exit 1; }
modules=$(printf '%s\n' "$made" | sed -n 's/^MODULE=//p')
check "the disk of the access point is made, with the simulated radio" eval \
	'[ -s "$kitimg" ] && printf "%s\n" "$modules" | grep -qx mac80211_hwsim'
check "no image has the packages of the access point" eval \
	'! grep -hE "^(hostapd|dnsmasq|iw) " recipe.lock recipe/core-hw.lock recipe/desktop.lock && [ -s recipe.lock ] && [ -s recipe/core-hw.lock ] && [ -s recipe/desktop.lock ]'
echo "of $kver, and not in the image: $(echo $modules)"

# The secrets are made here, and go into the guest as files.
umask 077
random() { tr -dc "$1" < /dev/urandom | head -c "$2"; }
random a-zA-Z0-9 20 > "$right"
random a-zA-Z0-9 20 > "$wrong"
id=$(random a-z0-9 6)
# The second with a character that iwd does not take into a file's name, and that nmcli -t escapes.
net="net $id" net3="lab:$id" open="-open:$id"
cat > "$conf" <<CONF
interface=ap0
driver=nl80211
ssid=$net
hw_mode=g
channel=6
wpa=2
wpa_key_mgmt=WPA-PSK
rsn_pairwise=CCMP
wpa_passphrase=$(cat "$right")
bss=ap1
ssid=$net3
wpa=2
wpa_key_mgmt=SAE
rsn_pairwise=CCMP
ieee80211w=2
sae_password=$(cat "$right")
bss=ap2
ssid=$open
bss=ap3
ssid2=636166e9
CONF
text=$(printf 'Password: %s.\n  | %.12s\n  | %s\n' "$(cat "$right")" "$(cat "$right")" "$(tail -c 11 "$wrong")"; echo another line)
check "a planted passphrase, whole or broken by a screen, is not printed, and other lines are" [ "$(printf '%s\n' "$text" | hide "$right" "$wrong")" = "$HIDDEN
$HIDDEN
$HIDDEN
another line" ]
# The guest's own limit is under CMD_TIMEOUT, so that what it printed is seen in any case.
out=$(GUEST_FILES="$right:/run/right $wrong:/run/wrong $conf:/run/hostapd.conf" \
	EXTRA_DISK="$kitimg" IMAGE="$hw/$PRODUCT_ID.efi" CMD_TIMEOUT=1200 test/run.sh \
	"mkdir /run/kit && cd /run/kit && tar -xf /dev/vda && mv /run/right /run/wrong /run/hostapd.conf . &&
	{ timeout 1140 sh wifi.sh guest '$DEFAULT_USER' '$net' '$net3' '$open' > output 2>&1; sh wifi.sh hide right wrong < output; }" 2>&1 |
	hide "$right" "$wrong")
printf '%s\n' "$out"
# printed <pattern>: a line of the guest's output matches it.
printed() { printf '%s\n' "$out" | grep -q -- "$1"; }
check "every check in the guest was made" printed '^GUEST-DONE$'
check "none failed" no printed '^FAIL'
check "the output does not have the passphrase" no printed "^$HIDDEN"
console() { hide "$right" "$wrong" < out/test/serial.log | grep -aq -- "$1"; }
check "the serial log does not have it" eval 'console "^OS-READY" && no console "$HIDDEN"'
[ $fail -eq 0 ] && echo "PASS: Wi-Fi" || echo "FAILED: Wi-Fi"
exit $fail
