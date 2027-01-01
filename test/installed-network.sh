#!/bin/sh
# T11.21 end-to-end: the installed system has the network of the live medium (F84, D03.1,
# D03.5), and the Wi-Fi network joined on the medium with its passphrase.
#   1. the lists the installer has for it are those of recipe.conf (no container, no VM);
#   2. in a container, what the wizard deletes after a refused attempt to join a network: the
#      profile of that attempt, and nothing if it is not certain which one that is. And the
#      functions that carry a Wi-Fi network over: the profile of a network that was joined for
#      certain and no other, with iwd's file of it or not at all, no file the repository of
#      /etc would keep, and no name of a network in what they say, also when a copy fails;
#   3. one install, from a medium with four made-up NetworkManager profiles (joined, tried and
#      never joined, wired, a link); no test has a radio (an association is T03.1);
#   4. that disk started with a network card: the services, `nmcli -t device`, the one manager,
#      the files of overlay-hw/, the profile and who may read it, no commit and no log with
#      the passphrase, what listens on the network (T03.3), and `rang diff`; the time from the
#      kernel to the login against its budget (T03.2, test/budgets.toml);
#   5. started again without the card: it takes no longer with it than without.
# That an install over cable carries nothing over is checked in test/ao.sh, whose disk is one.
#
# The passphrase is made up for each run and only ever in files of mode 600 (F30).
set -u
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"

fail=0
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*"; fail=1; }
check() { desc=$1; shift; if "$@" >/dev/null 2>&1; then ok "$desc"; else bad "$desc"; fi; }
no() { ! "$@"; }

# ---- 2, in the container ----
if [ "${1:-}" = in-container ]; then
	set -e
	installer=$ROOT/overlay/usr/sbin/installer
	sed -n '/^\(wifi_uuid\|wifi_joined\|put_wifi\|put_wifi_ignored\|put_iwd\|carry_network\|carry_wifi\)() {/,/^}/p' "$installer" > /tmp/functions
	die() { echo "die: $*"; exit 1; }
	log() { echo "log: $*"; }
	# git, for the one question asked of it: one path, one line of /tmp/ignored; the file the
	# copy is made in has a name of its own each time ($temporary: ignored, yes or no).
	temporary=yes
	etc_git() {
		[ "$1 $2 $3 $#" = "check-ignore -q -- 4" ] || return 1
		case $4 in
		NetworkManager/system-connections/.wifi-??????) [ $temporary = yes ] ;;
		*) grep -qxF -- "$4" /tmp/ignored ;;
		esac
	}
	. /tmp/functions
	from=/etc/NetworkManager/system-connections stamps=/var/lib/NetworkManager/timestamps
	empty() { target=/tmp/target; rm -rf $target; mkdir $target; }
	carry() { rc=0; out=$(carry_wifi 2>&1) || rc=$?; got=$(cd $target && find . ! -type d | sort); }
	# profile <name> <uuid, or nothing> <type> <file>
	profile() { printf '[connection]\nid=%s\n%stype=%s\n\n[wifi]\nssid=%s\n\n[%s]\nkey-mgmt=%s\npsk=made-up-phrase\n' "$1" "${2:+uuid=$2
}" "$3" "$1" "${security:-wifi-security}" "${key:-wpa-psk}" > "$from/$4"; chmod 600 "$from/$4"; echo "NetworkManager/system-connections/$4" >> /tmp/ignored; }
	never="log: Wi-Fi networks not carried over, because this medium was never connected to them:"
	could="log: WARNING: Wi-Fi networks joined on this medium that could not be carried over:"
	again=". Join them again on the installed system: nmtui, or nmcli --ask device wifi connect <network>"
	set +e

	: > /tmp/ignored
	empty; carry
	check "carry_wifi: a medium without NetworkManager: nothing carried, nothing said" [ "$rc:$out:$got" = "0::" ]
	mkdir -p $from /var/lib/NetworkManager
	profile Cable u1 ethernet cable.nmconnection
	printf '[timestamps]\nu1=1798000000\n' > $stamps
	carry
	check "carry_wifi: over cable, no Wi-Fi network: nothing carried, nothing said" [ "$rc:$out:$got" = "0::" ]
	profile "Home Net" u3 wifi "Home Net.nmconnection"
	ln -s "Home Net.nmconnection" $from/link.nmconnection

	# Carried only if there is proof of a join.
	not() { empty; carry; check "carry_wifi: $1: not carried, said without a name" [ "$rc:$out:$got" = "0:$never 1:" ]; }
	not "over cable, a Wi-Fi network with no time"
	for t in 0 000 -5 "" " " abc 12x 1798000001.5 "1798000001 "; do
		printf '[timestamps]\nu1=1798000000\nu3=%s\n' "$t" > $stamps
		not "its time is '$t'"
	done
	printf '[timestamps]\nu33=1798000001\nxu3=1798000001\n[other]\nu3=1798000001\n' > $stamps
	not "a time of other profiles, and in another section"
	rm $stamps; not "there is no file of times"
	mkdir $stamps; not "the file of times cannot be read"
	rmdir $stamps
	printf '[timestamps]\nu3=1798000001\n' > $stamps
	mv "$from/Home Net.nmconnection" /tmp/kept
	profile "Home Net" "" wifi "Home Net.nmconnection"; not "the profile has no uuid"
	mv /tmp/kept "$from/Home Net.nmconnection"
	cp "$from/Home Net.nmconnection" /tmp/profile
	# NetworkManager, asked first: its answer to the time of u3, and what it calls u3 and u4.
	nm() {
		cat > /usr/bin/nmcli <<-NMCLI
			#!/bin/sh
			case "\$*" in
			"-g connection.timestamp connection show uuid u3") $1 ;;
			"-e no -g 802-11-wireless.ssid connection show uuid u3") ${2:-echo "Home Net"} ;;
			"-e no -g 802-11-wireless.ssid connection show uuid u4") echo "Old Name" ;;
			*) exit 9 ;;
			esac
		NMCLI
		chmod 755 /usr/bin/nmcli
	}
	iwd=/var/lib/iwd
	mkdir -p $iwd
	for i in "Home Net.psk" "Home Net.open" "Home Net.8021x" "Old Name.psk" Other.psk; do echo "of iwd: $i" > "$iwd/$i"; done
	nm 'echo 0'; not "NetworkManager says 0"
	nm 'echo'; not "NetworkManager has no time"
	# carried <what> [<iwd's file>]: the profile and the one file of iwd.
	carried() {
		i=${2:-Home Net.psk}
		check "carry_wifi: $1: carried with iwd's $i, mode 600, root's, the count said and nothing else" eval \
			'[ "$rc:$out" = "0:log: Wi-Fi networks joined on this medium and carried over: 1" ] &&
			[ "$got" = "./etc/NetworkManager/system-connections/Home Net.nmconnection
.$iwd/$i" ] &&
			cmp "$from/Home Net.nmconnection" "$target$from/Home Net.nmconnection" && cmp "$iwd/$i" "$target$iwd/$i" &&
			[ "$(stat -c "%a %u:%g" "$target$from/Home Net.nmconnection" "$target$iwd/$i" | uniq)" = "600 0:0" ]'
	}
	failed() { check "carry_wifi: $1: one general line, no name, nothing left there" [ "$rc:$out:$got" = "0:$could 1$again:${2:-}" ]; }
	rm $stamps; nm 'echo 1798000001'
	empty; carry; carried "a join of this moment, whose time only NetworkManager has"
	printf '[timestamps]\nu3=1798000001\n' > $stamps
	nm 'exit 10'
	empty; carry; carried "NetworkManager has no answer about the time, the file has it"

	# iwd's file is that of the network's own security, and named as iwd names it.
	for i in sae:psk wpa-eap:8021x owe:open; do
		key=${i%:*}; profile "Home Net" u3 wifi "Home Net.nmconnection"; key=
		empty; carry; carried "a network with the security ${i%:*}" "Home Net.${i#*:}"
	done
	security=proxy; profile "Home Net" u3 wifi "Home Net.nmconnection"; security=
	empty; carry; carried "an open network" "Home Net.open"
	security=802-11-wireless-security; profile "Home Net" u3 wifi "Home Net.nmconnection"; security=
	empty; carry; carried "a profile with the long name of the section"
	cp /tmp/profile "$from/Home Net.nmconnection"
	nm 'echo 1798000001' "printf 'caf\\303\\251/1\\n'"
	echo hexadecimal > $iwd/=636166c3a92f31.psk
	empty; carry; carried "a name with other characters" =636166c3a92f31.psk
	# Without iwd's file nothing would join it: that is said, and no half of it is left.
	nm 'echo 1798000001' 'echo "Error: Home Net" >&2; exit 8'; empty; carry; failed "the name of the network cannot be looked up"
	nm 'echo 1798000001' :; empty; carry; failed "NetworkManager has no name for it"
	rm /usr/bin/nmcli; empty; carry; failed "there is no nmcli"
	nm 'echo 1798000001'
	key=none; profile "Home Net" u3 wifi "Home Net.nmconnection"; key=
	empty; carry; failed "a security iwd does not have"
	cp /tmp/profile "$from/Home Net.nmconnection"
	mv "$iwd/Home Net.psk" /tmp/kept
	empty; carry; failed "iwd has no file for it"
	sed 's/^ssid=/mode=ap\nssid=/' /tmp/profile > "$from/Home Net.nmconnection"
	empty; carry
	check "carry_wifi: a network this machine offered itself: its profile, iwd has no file for it" \
		[ "$rc:$out:$got" = "0:log: Wi-Fi networks joined on this medium and carried over: 1:./etc/NetworkManager/system-connections/Home Net.nmconnection" ]
	cp /tmp/profile "$from/Home Net.nmconnection"
	ln -s /tmp/kept "$iwd/Home Net.psk"
	empty; carry; failed "iwd's file is a link"
	mv -f /tmp/kept "$iwd/Home Net.psk"

	# Two profiles of one network, which has one file of iwd. The directory of that is made.
	profile "Home Net" u3 wifi twice
	empty; carry
	check "carry_wifi: two profiles of one network: both carried, iwd's file once, in a directory of root alone" \
		[ "$rc:$out:$got:$(stat -c %a "$target$iwd")" = "0:log: Wi-Fi networks joined on this medium and carried over: 2:$(printf '.%s\n' "$from/Home Net.nmconnection" $from/twice "$iwd/Home Net.psk"):700" ]
	rm $from/twice
	# Only a file the repository of /etc ignores: each one by its own name.
	profile "Old Name" u4 802-11-wireless old
	echo u4=1798000002 >> $stamps
	empty; carry
	check "carry_wifi: two joined networks, not the link, not the cable" \
		[ "$rc:$out:$got" = "0:log: Wi-Fi networks joined on this medium and carried over: 2:$(printf '.%s\n' "$from/Home Net.nmconnection" $from/old "$iwd/Home Net.psk" "$iwd/Old Name.psk")" ]
	echo NetworkManager/system-connections/old > /tmp/ignored
	empty; carry
	check "carry_wifi: the repository of /etc ignores one of the two: that one is carried, the other said" \
		[ "$rc:$out:$got" = "0:log: Wi-Fi networks joined on this medium and carried over: 1
$could 1$again:./etc/NetworkManager/system-connections/old
.$iwd/Old Name.psk" ]
	: > /tmp/ignored
	empty; carry
	check "carry_wifi: it ignores none: nothing is written" [ "$rc:$out:$got" = "0:$could 2$again:" ]

	# A target that takes no file: no message of a program, which would name the network.
	echo "NetworkManager/system-connections/Home Net.nmconnection" > /tmp/ignored
	rm $from/old
	# A file system of one page (docker run --tmpfs), where the copy stops half-way.
	head -c 9000 /dev/zero | tr '\0' '#' >> "$from/Home Net.nmconnection"
	target=/small; carry; failed "no space on the target"
	cp /tmp/profile "$from/Home Net.nmconnection"
	head -c 9000 /dev/zero | tr '\0' '#' >> "$iwd/Home Net.psk"
	carry; failed "no space for iwd's file"
	empty; mkdir -p $target/etc; : > $target/etc/NetworkManager
	carry; failed "the directory cannot be made" ./etc/NetworkManager
	temporary=no; empty; carry; failed "the repository does not ignore the file the copy is made in"
	temporary=yes
	for c in mktemp cp chown chmod ln; do
		eval "$c() { for last; do :; done; echo \"$c: \$last: Read-only file system\" >&2; return 1; }"
		empty; carry; failed "$c fails"
		eval "$c() { for last; do case \$last in *$iwd/*) echo \"$c: \$last\" >&2; return 1 ;; esac; done; command $c \"\$@\"; }"
		empty; carry; failed "$c fails for iwd's file"
		unset -f $c
	done
	# What is there already is not ours: not written, not removed, and what a link points to
	# neither. All of it is compared, names, kinds, links and contents.
	there() { find $target /tmp/other -exec stat -c '%n %F %a %N' {} + | sort; find $target /tmp/other -type f -exec cksum {} + | sort; }
	stays() {
		before=$(there); carry
		check "carry_wifi: $1: stays as it was, one general line, nothing left there" [ "$rc:$out" = "0:$could 1$again" -a "$(there)" = "$before" ]
	}
	kept() { empty; rm -rf /tmp/other; mkdir -p $target$from /tmp/other; echo other > /tmp/other/file; to="$target$from/Home Net.nmconnection"; }
	for i in ignored committed; do
		[ $i = ignored ] || : > /tmp/ignored
		kept; echo theirs > "$to"; stays "a file there already, $i"
		kept; ln -s /tmp/other/file "$to"; stays "a link there already, $i"
		kept; ln -s /tmp/other/none "$to"; stays "a dangling link there already, $i"
		kept; mkdir "$to"; stays "a directory there already, $i"
		kept; ln -s /tmp/other "$to"; stays "a link to a directory there already, $i"
	done
	echo "NetworkManager/system-connections/Home Net.nmconnection" > /tmp/ignored
	for d in $from ${from%/*} /etc; do
		kept; rm -rf $target$d; ln -s /tmp/other $target$d; stays "$d is a link"
	done
	# The same for iwd's file. iwd_kept <directory>: a target with this one.
	iwd_kept() { empty; rm -rf /tmp/other; mkdir -p $target$from $target$1 /tmp/other; echo other > /tmp/other/file; }
	iwd_kept $iwd; echo theirs > "$target$iwd/Home Net.psk"; stays "a file of iwd there already"
	iwd_kept $iwd; ln -s /tmp/other/none "$target$iwd/Home Net.psk"; stays "a dangling link for iwd's file"
	iwd_kept $iwd; mkdir "$target$iwd/Home Net.psk"; stays "a directory for iwd's file"
	for d in $iwd ${iwd%/*} /var; do
		iwd_kept "${d%/*}"; ln -s /tmp/other $target$d; stays "$d is a link"
	done

	# The wizard's step that joins a network. cmd_ask itself, but for its question whether it is
	# on a terminal. What nmcli has is a file for each profile: its type, its network, its name.
	sed -n '/^\(wifi_new\|wifi_forget\|cmd_ask\)() {/,/^}/p' "$installer" | sed '/! -t 0/d' > /tmp/functions
	mkdir /tmp/profiles
	cat > /usr/bin/nmcli <<'NMCLI'
#!/bin/sh
cd /tmp/profiles || exit 9
case "$*" in "$(cat /tmp/fails)"*) exit 8 ;; esac
case "$*" in
"--ask device wifi connect Net 1" | "--ask device wifi connect Net 1 name Net 1 "????????????????)
	name=${7:-Net 1}; . /tmp/attempt ;;
"-g uuid,type connection show") for u in *; do echo "$u:$(head -n 1 "$u")"; done ;;
"-e no -g 802-11-wireless.ssid connection show uuid "*) sed -n 2p "$8" ;;
"connection delete id "* | "connection modify id "*" connection.id Net 1")
	f=$(grep -lxF -- "$4" *) || exit 10
	if [ "$2" = delete ]; then rm "$f"; else sed -i "3s/.*/$6/" "$f"; fi ;;
*) exit 9 ;;
esac
NMCLI
	chmod 755 /usr/bin/nmcli
	# attempt <call of nmcli that fails, or none> <what happens meanwhile, as commands>
	made() { printf '%s\n%s\n%s\n' "$2" "$3" "$4" > "/tmp/profiles/$1"; }
	attempt() {
		echo "$1" > /tmp/fails; echo "$2" > /tmp/attempt
		made a1 802-11-wireless "Saved Net" "Saved Net"; made a2 802-3-ethernet "" "Net 1"
		out=$(
			die() { echo "$*"; exit 1; }
			state_get() { case $1 in ask) echo wifi ;; wifi_ssid) echo "Net 1" ;; esac; }
			state_set() { if [ "$1" = said ]; then echo "$2"; fi; }
			set -eu
			. /tmp/functions
			cmd_ask 2>/dev/null
		)
		left=$(cd /tmp/profiles && for u in *; do echo "$u=$(sed -n 3p $u)"; done | tr '\n' ' ')
		rm -f /tmp/profiles/*
	}
	own='printf "802-11-wireless\nNet 1\n%s\n" "$name" > own'
	theirs='for u in b1 b2; do printf "802-11-wireless\nNet 1\nNet 1\n" > $u; done'
	saved="a1=Saved Net a2=Net 1 "
	short="wifi-join: could not join Net 1; if it has a password, check it and try again"
	long="wifi-join: could not join Net 1; if it has a password, check it. Before another attempt a saved one may have to go, in a shell: nmcli connection delete <network>"
	asked() { check "$1" [ "$left:$out" = "$saved$2:$3" ]; }
	attempt none "$own; exit 4"; asked "a refused join: the profile it made is deleted, the saved ones are not" "" "$short"
	attempt none "$theirs; rm b2; exit 4"; asked "a refused join: it made none, and one of this network made meanwhile stays" "b1=Net 1 " "$short"
	attempt none "$theirs; $own; exit 4"; asked "a refused join: two of this network made meanwhile stay, its own does not" "b1=Net 1 b2=Net 1 " "$short"
	made a3 802-11-wireless "Net 1" mine
	attempt none '[ $# -eq 5 ] || exit 9; echo used >> a3; exit 4'; asked "a refused join with a profile of this network that was there: it is used, and stays" "a3=mine " "$long"
	for c in "-g uuid,type" "-e no -g"; do
		attempt "$c" '[ $# -eq 5 ] || exit 9; '"$own; exit 4"; asked "a refused join, nmcli $c fails: nothing is deleted" "own=Net 1 " "$long"
	done
	attempt "connection delete" 'name="Net 1 x"; '"$own; exit 4"; asked "a refused join, its profile cannot be deleted: that is said" "own=Net 1 x " "$long"
	attempt none "$own"; asked "a join: the profile has the plain name of the network" "own=Net 1 " "ok: joined Net 1"
	attempt "connection modify" 'name="Net 1 x"; '"$own"; asked "a join whose profile cannot be renamed is a join" "own=Net 1 x " "ok: joined Net 1"
	# Nothing of this stand-in is left for what follows.
	rm -f /usr/bin/nmcli
	unset -f made attempt asked

	# The two lines of the first start that ask NetworkManager for the passphrase (F115), and the
	# script they run, with a stand-in for dbus-send: rows and exit status of each question.
	sed -n "/^cat > .tmp.nm-psk <<'ASK'\$/,/^ASK\$/p; /^echo \"\(USER-\)*NM-PSK: /p" "$0" > /tmp/questions
	cat > /usr/bin/dbus-send <<'STANDIN'
#!/bin/sh
nm=org.freedesktop.NetworkManager at=/org/freedesktop/NetworkManager/Settings
case "$*" in
"--system --print-reply --dest=$nm $at $nm.Settings.GetConnectionByUuid string:05697530-0c79-436c-8a47-4549f83379f7")
	printf "$PATHS"; exit $PATHS_RC ;;
"--system --print-reply --dest=$nm $at/7 $nm.Settings.Connection.GetSecrets string:802-11-wireless-security")
	printf "$ROWS"; exit $ROWS_RC ;;
esac
exit 9
STANDIN
	chmod 755 /usr/bin/dbus-send
	path='   object path "/org/freedesktop/NetworkManager/Settings/7"\n'
	rows='            dict entry(\n               string "psk"\n               variant                   string "made-up-phrase"\n            )\n'
	want=$(echo made-up-phrase | sha256sum | cut -d' ' -f1)
	# answers <paths> <exit status> <rows> <exit status>
	answers() { got=$(PATHS=$1 PATHS_RC=$2 ROWS=$3 ROWS_RC=$4 sh /tmp/questions 2>&1); }
	refused() {
		desc="the passphrase asked over D-Bus: $1: refused, as the user and as root"; shift
		answers "$@"
		check "$desc" eval '[ "$(echo "$got" | grep -cE "^(USER-)?NM-PSK: [0-9a-f]{64}$")" -eq 2 ] && no grep -q "$want" <<GOT
$got
GOT'
	}
	answers "$path" 0 "$rows" 0
	check "the passphrase asked over D-Bus: the right one is accepted, as the user and as root" \
		[ "$got" = "USER-NM-PSK: $want
NM-PSK: $want" ]
	refused "a wrong one" "$path" 0 "$(echo "$rows" | sed s/made-up/other/)" 0
	refused "no profile in the reply" "" 0 "$rows" 0
	refused "two profiles in the reply" "$path$path" 0 "$rows" 0
	refused "no passphrase in the reply" "$path" 0 "" 0
	refused "no profile, and an error" "" 1 "$rows" 0
	refused "no passphrase, and an error" "$path" 0 "" 1
	refused "the profile, then an error" "$path" 1 "$rows" 0
	refused "the passphrase, then an error" "$path" 0 "$rows" 1
	exit $fail
fi

. "$TESTDIR/common.sh"
. "$TESTDIR/sockets-guest.sh"
line() { printf '%s\n' "$out" | grep -qxF -- "$1"; }
started() { printf '%s\n' "$out" | grep -qE "^ $1 +\[ +started( [^]]*)? *\]$"; }

# ---- 1. one set of packages, services and files for the medium and the disk ----
installer=$ROOT/overlay/usr/sbin/installer
packages=$(sed -n 's/^NETWORK_PACKAGES="\(.*\)"$/\1/p' "$installer")
services=$(sed -n '/^install_network() {/,/^}/s/^	for s in \(.* networkmanager .*\); do$/\1/p' "$installer")
missing=
for p in $packages; do case " $PACKAGES_core_hw " in *" $p "*) ;; *) missing="$missing $p" ;; esac; done
check "the installer's NETWORK_PACKAGES are all in PACKAGES_core_hw of recipe.conf (not:${missing:- none})" \
	eval '[ -n "$packages" ] && [ -z "$missing" ]'
missing=
for s in $services; do case " $SERVICES_DEFAULT_core_hw " in *" $s "*) ;; *) missing="$missing $s" ;; esac; done
check "its services are all in SERVICES_DEFAULT_core_hw: $services (not:${missing:- none})" \
	eval '[ -n "$services" ] && [ -z "$missing" ]'

docker run --rm --network none --tmpfs /small:size=4k -v "$ROOT":/src:ro "alpine:${ALPINE_BRANCH#v}" \
	sh /src/test/installed-network.sh in-container || bad "the carry-over of a Wi-Fi network, in a container"

# ---- 3. the install ----
d=$ROOT/out/test
img=$d/net-disk.img passf=$d/net.pass userpassf=$d/net.userpass
psk=$d/net.psk joined=$d/net.joined other=$d/net.other stamps=$d/net.stamps patterns=$d/net.patterns
cleanup() { rm -f "$img" "$passf" "$userpassf" "$psk" "$joined" "$other" "$stamps" "$patterns"; }
trap cleanup EXIT
mkdir -p "$d"
cleanup
name="made-up $(head -c 32 /dev/urandom | base64 | tr -dc a-z | head -c 6)"
(
	umask 077
	head -c 48 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 24 > "$psk"
	# As `nmcli device wifi connect` writes it (NetworkManager 1.58).
	cat > "$joined" <<PROFILE
[connection]
id=$name
uuid=05697530-0c79-436c-8a47-4549f83379f7
type=wifi

[wifi]
mode=infrastructure
ssid=$name

[wifi-security]
key-mgmt=wpa-psk
psk=$(cat "$psk")

[ipv4]
method=auto

[ipv6]
addr-gen-mode=default
method=auto

[proxy]
PROFILE
	sed -e 's/^type=wifi$/type=ethernet/' -e 's/05697530/15697530/' "$joined" > "$other"
	# The second one: tried, never joined. NetworkManager records the time 0 for it.
	printf '[timestamps]\n05697530-0c79-436c-8a47-4549f83379f7=1798000000\n25697530-0c79-436c-8a47-4549f83379f7=0\n' > "$stamps"
	{ cat "$psk"; echo; base64 -w0 < "$psk" | tr -d '='; echo; } > "$patterns"
)
[ "$(wc -c < "$psk")" -eq 24 ] || { echo "installed-network.sh: no passphrase" >&2; exit 1; }
medium=$(cat <<'SETUP'
c=/etc/NetworkManager/system-connections
mkdir -p $c /var/lib/NetworkManager
mv /tmp/net.joined $c/joined.nmconnection; mv /tmp/net.other $c/wired.nmconnection
sed 's/05697530/25697530/' $c/joined.nmconnection > $c/mistyped.nmconnection; chmod 600 $c/*
ln -s joined.nmconnection $c/link.nmconnection
mv /tmp/net.stamps /var/lib/NetworkManager/timestamps
# iwd's file, and the name of the network, which NetworkManager would say.
mkdir -p /var/lib/iwd
sed -n 's/^psk=/[Security]\nPassphrase=/p' $c/joined.nmconnection > "/var/lib/iwd/$(sed -n 's/^ssid=//p' $c/joined.nmconnection).psk"
printf '#!/bin/sh\ncase "$*" in *.ssid*) sed -n s/^ssid=//p %s ;; *) exit 8 ;; esac\n' $c/joined.nmconnection > /tmp/nmcli
chmod 755 /tmp/nmcli; mv /tmp/nmcli /usr/bin/nmcli
SETUP
)
build=$(DOAS=1 USERPASS_OUT="$userpassf" MEDIUM_SETUP="${MEDIUM_SETUP:-}
$medium" MEDIUM_FILES="$joined:/tmp/net.joined $other:/tmp/net.other $stamps:/tmp/net.stamps${MEDIUM_FILES:+ $MEDIUM_FILES}" \
	"$TESTDIR/mkinstalled.sh" "$img" "$passf" 2>&1)
# scan <text>: neither it nor the serial log has the passphrase; the log has no line of it.
scan() {
	no grep -qF -f "$patterns" <<SCAN && no grep -qaF -f "$patterns" "$d/serial.log"
$1
SCAN
}
if scan "$build"; then scanned=ok; echo "$build"; else scanned=; echo "(the output of the install has the passphrase: withheld)"; fi
if ! printf '%s\n' "$build" | grep -qx 'mkinstalled: done' || [ ! -s "$img" ]; then
	bad "a disk is installed from a medium that has joined a Wi-Fi network"
	echo "FAIL - installed-network"; exit 1
fi
ok "a disk is installed from a medium that has joined a Wi-Fi network"
check "the output of the install and the console have no passphrase" [ -n "$scanned" ]
check "the output of the install says one network is carried over and one is not, not which" eval \
	'printf "%s\n" "$build" | grep -qx "installer: Wi-Fi networks joined on this medium and carried over: 1" &&
	printf "%s\n" "$build" | grep -qx "installer: Wi-Fi networks not carried over, because this medium was never connected to them: 1" &&
	! printf "%s\n" "$build" | grep -qF -- "$name"'

# ---- 4. the first start ----
sum() { sha256sum | cut -d' ' -f1; }
files=$(cd "$ROOT/overlay-hw/etc" && find NetworkManager conf.d network elogind init.d sysctl.d udev -type f | LC_ALL=C sort)
guest=$(cat <<'GUEST'
i=0
until nmcli -t device | grep -q '^eth0:ethernet:connected:' || [ "$i" -ge 30 ]; do i=$((i + 1)); sleep 1; done
echo "waited $i s for eth0 after the login"
echo '$ nmcli -t device'; nmcli -t device | cat
echo "USER-READS: $(cat /etc/NetworkManager/system-connections/* 2>/dev/null | wc -c)"
# The passphrase NetworkManager has, asked over D-Bus by whoever runs this. Not with nmcli: about
# one answer in fifty of its `connection show` lacks the secret, with exit status 0 (F115).
cat > /tmp/nm-psk <<'ASK'
nm=org.freedesktop.NetworkManager
ask() { dbus-send --system --print-reply --dest=$nm "$@"; }
# A reply counts only if its command succeeded, and the profile has to be one path; else nothing
# is printed, and the checksum of nothing is not that of the passphrase.
reply=$(ask /org/freedesktop/NetworkManager/Settings $nm.Settings.GetConnectionByUuid \
	string:05697530-0c79-436c-8a47-4549f83379f7) || exit 1
profile=$(printf '%s\n' "$reply" | sed -n 's/^ *object path "\(.*\)"$/\1/p')
case ${profile#/org/freedesktop/NetworkManager/Settings/} in "" | *[!0-9]*) exit 1 ;; esac
reply=$(ask "$profile" $nm.Settings.Connection.GetSecrets string:802-11-wireless-security) || exit 1
printf '%s\n' "$reply" | sed -n '/^ *string "psk"$/{n;s/^ *variant *string "\(.*\)"$/\1/p;}'
ASK
echo "USER-NM-PSK: $(sh /tmp/nm-psk | sha256sum | cut -d' ' -f1)"
doas sh -s <<'ROOTSH'
export EINFO_COLOR=NO NO_COLOR=1 TERM=dumb HOME=/root GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
echo '$ rc-status -a'; rc-status -a | cat
# The two modules /usr/lib/pam.d/base-session can take that directory from.
echo "RUNTIME-DIR: $(cd /usr/lib/security && ls | grep -E '^pam_(rundir|elogind)[.]so$' | tr '\n' ' ')"
echo "NETWORKING-ENABLED: $(ls /etc/runlevels/*/networking /etc/runlevels/*/mdev /etc/runlevels/*/hwdrivers 2>/dev/null | wc -l)"
echo "DHCP-CLIENTS: $(ps -o args | grep -c -E '^[^ ]*(udhcpc|dhcpcd|dhclient)( |$)')"
echo "KERNEL-ADDR: $(ip -4 -o addr show dev eth0 | awk '{ print $4 }' | tr '\n' ' ')"
echo "NM-ADDR: $(nmcli -g IP4.ADDRESS device show eth0 | tr '\n' ' ')"
echo "RESOLV: $(grep -c '^# Generated by NetworkManager' /etc/resolv.conf)"
for f in @FILES@; do echo "FILE $f $(sha256sum < /etc/$f | cut -d' ' -f1)"; done
# T09.5: runtime values, not just the copied configuration file. Never set
# sysctls in the test itself.
for key in kernel.kptr_restrict kernel.dmesg_restrict kernel.unprivileged_bpf_disabled \
	fs.protected_symlinks fs.protected_hardlinks fs.protected_fifos fs.protected_regular; do
	value=$(sysctl -n "$key" 2>/dev/null) || value=unavailable
	echo "HARDENING $key=$value"
done
c=/etc/NetworkManager/system-connections
echo "PROFILES: [$(ls $c | tr '\n' ' ')]"
echo "PROFILE: $(stat -c '%a %U:%G %F' $c/joined.nmconnection) $(sha256sum < $c/joined.nmconnection | cut -d' ' -f1)"
echo "IWD: [$(cd /var/lib/iwd && stat -c '%n %a %U:%G' *.psk)]"
echo "NM-TYPE: $(nmcli -g connection.type connection show uuid 05697530-0c79-436c-8a47-4549f83379f7)"
echo "NM-PSK: $(sh /tmp/nm-psk | sha256sum | cut -d' ' -f1)"
# The passphrase, in a file only root reads, to look for: in every object of the repository
# and in every file of the disk (its own profile and iwd's file are the ones that have it).
umask 077
sed -n 's/^psk=//p' $c/joined.nmconnection > /run/psk
echo "GIT-PATHS: $(git -C /etc log --all --format= --name-only | grep -c system-connections)"
echo "GIT-OBJECTS: $(git -C /etc cat-file --batch-all-objects --batch | grep -acF -f /run/psk)"
echo "GIT-LOOKED: $(git -C /etc cat-file --batch-all-objects --batch | grep -acF 'wifi.backend=iwd')"
echo "ON-DISK: [$(find /etc /var /root /home /usr/libexec /usr/share/os /boot -xdev -type f -exec grep -alF -f /run/psk {} + 2>/dev/null | tr '\n' ' ')]"
rm /run/psk
logger -t net-test "a line of the test"
sleep 1
echo "LOG-FILE: $(grep -c 'net-test: a line of the test' /var/log/messages)"
echo "LOG-KERNEL: $([ "$(grep -c 'kern.* kernel: ' /var/log/messages)" -gt 0 ] && echo yes)"
echo "LOG-OPTIONS: $(ps -o args | sed -n 's/^[^ ]*syslogd //p')"
echo "CHRONY: $(chronyc -n activity >/dev/null 2>&1; echo $?) $(ps -o args | grep -c '^[^ ]*chronyd ')"
@SOCKETS@
sockets_report
git -C /etc status --porcelain --untracked-files=all | sed 's/^/STATUS: /'
# The test's own two files become a commit, so that a clean `rang diff` means just that.
git -C /etc add -A && git -C /etc commit -q -m 'test: scaffolding'
rang diff; echo "DIFF-RC=$?"
echo ROOT-END=1
ROOTSH
echo GUEST-END=1
GUEST
)
guest=$(printf '%s\n' "$guest" | sed -e "s|@FILES@|$(echo $files)|" -e "/^@SOCKETS@\$/{r $TESTDIR/sockets-guest.sh
d}")
export PASSPHRASE_FILE=$passf LOGIN_USER=$DEFAULT_USER LOGIN_PASS_FILE=$userpassf
out=$(NET=1 CMD_TIMEOUT=180 qemu_py "$img" diskboot "$guest" 2>&1)
if scan "$out"; then ok "the first start: the console has no passphrase"; echo "$out"; else bad "the first start: the console has the passphrase (withheld)"; fi
with=$(printf '%s\n' "$out" | sed -n 's/^DISKBOOT: ROOT-READY \([0-9.]*\)s after the passphrase.*/\1/p')
start=$(printf '%s\n' "$out" | sed -n "s/^DISKBOOT: since the kernel's start: //p")
check "the time from the kernel to the login is measured (T03.2, D10.8): ${start:-none}" [ -n "$start" ]
if verdict=$(python3 "$TESTDIR/boot-times.py" "$start" 2>&1); then ok "$verdict"; else bad "$verdict"; fi

check "the checks in the guest ran to their end" eval 'line GUEST-END=1 && line ROOT-END=1'
missing=
for s in devfs dmesg udev udev-trigger modules hwclock hostname sysctl bootmisc seedrng $services; do
	started "$s" || missing="$missing $s"
done
check "rc-status -a has the services of the live medium as started (not:${missing:- none})" [ -z "$missing" ]
check "no service crashed" no eval 'printf "%s\n" "$out" | grep -qE "\[ +(crashed|unsupervised|inactive) "'
check "nmcli -t device shows eth0:ethernet:connected" eval 'printf "%s\n" "$out" | grep -q "^eth0:ethernet:connected:"'
addr=$(printf '%s\n' "$out" | sed -n 's/^KERNEL-ADDR: //p')
check "NetworkManager is the only manager: networking and mdev not enabled, no DHCP client, its one address on eth0 ($addr), its resolv.conf" eval \
	'no started networking && line "NETWORKING-ENABLED: 0" && line "DHCP-CLIENTS: 0" && [ "$(echo $addr | wc -w)" -eq 1 ] && line "NM-ADDR: $addr" && line "RESOLV: 1"'
missing=
for f in $files; do line "FILE $f $(sum < "$ROOT/overlay-hw/etc/$f")" || missing="$missing $f"; done
check "the files of overlay-hw/etc are on the disk, byte for byte: $(echo $files) (not:${missing:- none})" eval '[ -n "$files" ] && [ -z "$missing" ]'
missing=
for item in kernel.kptr_restrict=2 kernel.dmesg_restrict=1 kernel.unprivileged_bpf_disabled=1 \
	fs.protected_symlinks=1 fs.protected_hardlinks=1 fs.protected_fifos=1 fs.protected_regular=1; do
	line "HARDENING $item" || missing="$missing $item"
done
check "T09.5: all D09.11 sysctl values match on the installed disk (not:${missing:- none})" [ -z "$missing" ]
check "one profile is on the disk: not the wired one, not the network never joined, not the link" line "PROFILES: [joined.nmconnection ]"
check "it is the medium's file, mode 600, root's" line "PROFILE: 600 root:root regular file $(sum < "$joined")"
check "iwd's file of it is there, and no other, mode 600, root's" line "IWD: [$name.psk 600 root:root]"
check "$DEFAULT_USER cannot read it" line "USER-READS: 0"
# As it is, not as it has to be: when this changes, D03.5 says something else.
check "but NetworkManager tells $DEFAULT_USER the passphrase when asked (GetSecrets; auth-polkit=false, D03.5)" \
	line "USER-NM-PSK: $({ cat "$psk"; echo; } | sum)"
check "NetworkManager has it as a Wi-Fi network, with the passphrase" eval \
	'line "NM-TYPE: 802-11-wireless" && line "NM-PSK: $({ cat "$psk"; echo; } | sum)"'
check "no commit of /etc holds the file or the passphrase (X22)" eval \
	'line "GIT-PATHS: 0" && line "GIT-OBJECTS: 0" && printf "%s\n" "$out" | grep -qxE "GIT-LOOKED: [1-9][0-9]*"'
check "no other file of the disk holds the passphrase, no log either" line "ON-DISK: [/etc/NetworkManager/system-connections/joined.nmconnection /var/lib/iwd/$name.psk ]"
check "XDG_RUNTIME_DIR comes from one place, elogind: no pam_rundir on the disk" line "RUNTIME-DIR: pam_elogind.so "
check "chronyd runs and answers" eval 'printf "%s\n" "$out" | grep -qxE "CHRONY: 0 [1-9]"'
check "nothing listens on the network: twelve good samples show no listener, and the two of the test are found (T03.3)" sockets_proven "$out"
check "syslog and klogd write /var/log/messages, at most 9 files of 2 MiB (D03.8)" eval \
	'line "LOG-FILE: 1" && line "LOG-KERNEL: yes" && line "LOG-OPTIONS: -t -s 2048 -b 8 -n"'
check "git status in /etc: the test's own two files, nothing else" eval \
	'[ "$(printf "%s\n" "$out" | grep "^STATUS: ")" = "STATUS: ?? doas.d/20-wheel.conf
STATUS: ?? local.d/report.start" ]'
check "rang diff is clean" line DIFF-RC=0

# ---- 5. no wait for the network ----
out=$(qemu_py "$img" diskboot 2>&1)
without=$(printf '%s\n' "$out" | sed -n 's/^DISKBOOT: ROOT-READY \([0-9.]*\)s after the passphrase.*/\1/p')
# DHCP in the boot runlevel cost 3.5 s (F17), and more where nothing answers. Judged as on the
# live medium (card_in_time, F91); its "OS-READY" is here the last service of the disk.
desc="the start does not wait for the network, from the passphrase to the last service"
if verdict=$(card_in_time "$with" "$without"); then ok "$desc: $verdict"; else bad "$desc: $verdict"; fi

[ "$fail" -eq 0 ] && echo "PASS - installed-network" || echo "FAIL - installed-network"
exit $fail
