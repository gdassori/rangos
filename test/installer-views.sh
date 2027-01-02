#!/bin/sh
# T11.3 end-to-end: the installer wizard - the seven views of /usr/share/<PRODUCT_ID>/installer,
# the wrapper /usr/libexec/os/installer-wizard and the verbs of /usr/sbin/installer behind
# them - driven in a pseudo-terminal with tmux send-keys / capture-pane, in the booted live
# image, as root (what the first console runs it as).
#
# One boot of out/<PRODUCT_ID>.efi with the network and two blank disks attached: the
# target (1536 MiB) and a decoy (48 MiB of random bytes) that nothing may touch. The
# scenario (the second half of this file, sent to the guest as test/vw-run.sh does):
#   - `vw check` on the seven shipped views exits 0, and each of their commands is the
#     installer CLI;
#   - the first console runs the wizard (and has created nothing: it waits for Enter), the
#     second one a shell;
#   - `installer disks` lists the target and the decoy, not the medium the system booted
#     from;
#   - the wizard, started with an answers file, is taken through all seven steps: a wrong
#     disk name (the decoy's, a made-up one, none) is refused and nothing is written;
#     the passphrase is typed at the wizard's own prompt (pasted from a file: never on an
#     argv, never on the screen); the confirmation of the last step shows the exact
#     command; the install runs and ends;
#   - the view of the last step polls without ever opening the target disk (F64);
#   - the decoy is byte for byte what it was (checksum before and after, in the guest and
#     of the image file here).
# Then the installed disk boots alone (test/installer.sh's way: qemu.py diskboot), the
# passphrase typed at the wizard unlocks it and the account of the answers file logs in; the
# clocks there are in the time zone typed in the user step (F153).
#
# Secrets (F30, F40): the passphrase and the account password are random, generated into
# mode-600 files under out/test, copied into the guest as files (GUEST_FILES) and never on
# an argv. The recovery key the install makes stays in the guest: the scenario writes its
# whole transcript to a private file first and releases it only if neither the two
# secrets nor the recovery key (nor anything that looks like one) is in it. The view that
# shows the key is only ever printed with that line blanked.
set -u

if [ -z "${INSTALLER_VIEWS_SCENARIO:-}" ]; then
	set -e
	TESTDIR=$(cd "$(dirname "$0")" && pwd)
	ROOT=$(dirname "$TESTDIR")
	. "$ROOT/recipe.conf"
	. "$TESTDIR/common.sh"
	[ $# -eq 0 ] || { echo "usage: $0" >&2; exit 2; }

	fail=0
	ok() { echo "ok   - $1"; }
	bad() { echo "FAIL - $1"; fail=1; }
	check() { desc=$1; shift; if "$@"; then ok "$desc"; else bad "$desc"; fi; }
	has() { case "$1" in *"$2"*) return 0 ;; *) return 1 ;; esac; }
	line() { printf '%s\n' "$1" | grep -qxF -- "$2"; }

	mkdir -p "$ROOT/out/test"
	img="$ROOT/out/test/installer-views-disk.img"
	decoy="$ROOT/out/test/installer-views-decoy.img"
	passf="$ROOT/out/test/installer-views.pass"
	userpassf="$ROOT/out/test/installer-views.userpass"
	answers="$ROOT/out/test/installer-views.answers.toml"
	patterns="$ROOT/out/test/installer-views.patterns"
	cleanup() { rm -f "$img" "$decoy" "$passf" "$userpassf" "$answers" "$patterns"; }
	trap cleanup EXIT
	cleanup

	# The sizes are how the scenario tells the disks apart; it never assumes a device name.
	dd if=/dev/zero of="$img" bs=1M count=0 seek=1536 2>/dev/null
	head -c $((48 * 1024 * 1024)) /dev/urandom > "$decoy"

	gen_secret() { (umask 077 && head -c 32 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 24 > "$1"); }
	gen_secret "$passf"
	gen_secret "$userpassf"
	[ -s "$passf" ] && [ -s "$userpassf" ] || { echo "could not generate test secrets" >&2; exit 1; }

	# The answers file of the wizard: the account and where its password is. Not the disk
	# (the wizard never takes it from a file) and not the passphrase, which is typed.
	TESTUSER=wizard
	TESTHOST=wizard-host
	cat > "$answers" <<ANSWERS
# Written by test/installer-views.sh.
hostname = "from-answers"
user = "$TESTUSER"
user_password_file = "/tmp/wizard-userpass"
serial_console = "yes"
ANSWERS

	(
		umask 077
		for f in "$passf" "$userpassf"; do
			cat "$f"; echo
			base64 -w0 < "$f"; echo
		done > "$patterns"
	)
	# scan <captured output>: as in test/installer.sh - neither the output nor the serial
	# log of the run may hold a generated secret; a hit ends the test before it prints.
	scan() {
		leaked=0
		if printf '%s\n' "$1" | grep -qF -f "$patterns"; then leaked=1; fi
		if [ -f "$ROOT/out/test/serial.log" ] && grep -qaF -f "$patterns" "$ROOT/out/test/serial.log"; then
			leaked=1
		fi
		if [ "$leaked" -ne 0 ]; then
			echo "FAIL - generated secret detected, output withheld" >&2
			exit 1
		fi
	}

	sum() { sha256sum < "$1" | cut -d' ' -f1; }
	decoy_before=$(sum "$decoy")
	img_before=$(sum "$img")

	export EXTRA_DISK=$img
	export EXTRA_DISK2=$decoy
	export NET=1
	export CMD_TIMEOUT=900
	export GUEST_FILES="$passf:/tmp/wizard-pass $userpassf:/tmp/wizard-userpass $answers:/tmp/wizard-answers.toml"

	# In the guest the command is run from a file the harness has already unlinked
	# (test/qemu.py): the scenario is written to a file of its own from a here-document.
	eof=INSTALLER_VIEWS_SCENARIO_EOF
	out=$("$TESTDIR/run.sh" "s=\$(mktemp /tmp/installer-views.XXXXXX) || exit 1
cat > \"\$s\" <<'$eof'
$(cat "$0")
$eof
INSTALLER_VIEWS_SCENARIO=1 TESTHOST=$TESTHOST TESTUSER=$TESTUSER sh \"\$s\"
rc=\$?
rm -f \"\$s\"
exit \$rc") || true
	scan "$out"
	echo "$out"
	# The checks of the scenario are its own ok/FAIL lines, printed above; here only that
	# it ran to its end and how it ended.
	check "the scenario in the guest ran to its end without a failed check" line "$out" "SCENARIO_RC=0"

	decoy_after=$(sum "$decoy")
	check "the decoy disk's image is byte for byte what it was (sha256 ${decoy_before%"${decoy_before#????????????}"}...)" \
		[ "$decoy_before" = "$decoy_after" ]
	check "the target disk's image was written (control)" [ "$img_before" != "$(sum "$img")" ]

	# The installed disk alone: the passphrase typed at the wizard's prompt unlocks it, the
	# account of the answers file logs in, the hostname is the one typed in the user step.
	unset GUEST_FILES EXTRA_DISK EXTRA_DISK2 NET
	export PASSPHRASE_FILE=$passf
	export LOGIN_USER=$TESTUSER
	export LOGIN_PASS_FILE=$userpassf
	export CMD_TIMEOUT=120
	cmd=$(cat <<'GUEST'
awk '$2=="/" {print "ROOT:", $1, $3}' /proc/mounts
echo "HOSTNAME: $(hostname)"
echo "ID: $(id)"
echo "KEYBOARD: $(/usr/libexec/os/keyboard show)"
# The time zone (F153). The hour there, by the rule itself and not by the zone's file.
hour() { TZ=EST5EDT,M3.2.0,M11.1.0 date +%H; }
i=0; until [ -s /run/zone-cron ] && [ -s /run/zone-screen ] || [ $i -ge 100 ]; do sleep 1; i=$((i + 1)); done
echo "ZONE: $(cat /etc/timezone) $(readlink /etc/localtime)"
echo "ZONE-GIT: $(cat /run/zone-git)"
echo "ZONE-DATE: $([ "$(date +%H)" = "$(hour)" ]; echo $?) $(date '+%H:%M %Z')"
echo "ZONE-STATUS: $([ "$(/usr/libexec/os/os-status --plain | sed -n 's/.* \([0-9]*\):[0-9]*$/\1/p')" = "$(hour)" ]; echo $?) $(/usr/libexec/os/os-status --plain)"
echo "ZONE-CRON: $(cat /run/zone-cron)"
echo "ZONE-SCREEN: $(cat /run/zone-screen)"
GUEST
)
	set +e
	out=$(qemu_py "$img" diskboot "$cmd")
	rc=$?
	set -e
	scan "$out"
	echo "$out"
	if [ "$rc" -eq 0 ] && has "$out" "login prompt"; then
		ok "the installed disk boots: the passphrase typed at the wizard unlocks it and $TESTUSER logs in"
	else
		bad "the installed disk boots: the passphrase typed at the wizard unlocks it and $TESTUSER logs in"
	fi
	check "its root is /dev/mapper/${PRODUCT_ID}-root ext4" line "$out" "ROOT: /dev/mapper/${PRODUCT_ID}-root ext4"
	check "its hostname is the one typed in the user step ($TESTHOST)" line "$out" "HOSTNAME: $TESTHOST"
	check "its keyboard layout is the one chosen on the first screen" line "$out" "KEYBOARD: it"
	check "its time zone is the one typed in the user step: /etc/localtime and /etc/timezone" line "$out" "ZONE: America/New_York /usr/share/zoneinfo/America/New_York"
	check "both are in the /etc repository" line "$out" "ZONE-GIT: localtime timezone "
	check "date in the session has the time of that place" has "$out" "ZONE-DATE: 0 "
	check "so has the status line" has "$out" "ZONE-STATUS: 0 "
	check "and cron" line "$out" "ZONE-CRON: 0"
	check "and the first console, with the login screen or the session" has "$out" "ZONE-SCREEN: 0 "
	if printf '%s\n' "$out" | grep -q "^ID: uid=[0-9]*($TESTUSER) .*(wheel)"; then
		ok "$TESTUSER, the user of the answers file, is a member of wheel"
	else
		bad "$TESTUSER, the user of the answers file, is a member of wheel"
	fi

	if [ "$fail" -eq 0 ]; then echo "installer-views.sh: all checks passed"; else echo "installer-views.sh: FAILURES above" >&2; fi
	exit "$fail"
fi

# ---- in the guest ----
PATH=/usr/sbin:/usr/bin:/sbin:/bin
export PATH
PASS=/tmp/wizard-pass
STATE=/run/installer

# The private transcript: the scenario runs once more below, with its output in a file
# only root can read, on the RAM filesystem; it is printed only if it holds no secret.
if [ -z "${INSTALLER_VIEWS_PRIVATE:-}" ]; then
	umask 077
	priv=$(mktemp -d /tmp/installer-views-private.XXXXXX) || exit 125
	rc=0
	INSTALLER_VIEWS_PRIVATE=1 timeout 800 sh "$0" > "$priv/raw" 2>&1 || rc=$?
	leak=0
	for f in "$PASS" /tmp/wizard-userpass "$STATE/recovery-key"; do
		[ -s "$f" ] || continue
		head -n 1 "$f" > "$priv/pattern"
		if grep -qF -f "$priv/pattern" "$priv/raw"; then leak=1; fi
	done
	# Whatever the install did with it, nothing shaped like a recovery key gets out.
	if grep -Eq '(^|[^A-Z0-9])[A-HJ-NP-Z2-9]{24}([^A-Z0-9]|$)' "$priv/raw"; then leak=1; fi
	if [ "$leak" -ne 0 ]; then
		echo "FAIL - a secret is in the transcript of the scenario: transcript withheld"
		rc=125
	else
		cat "$priv/raw"
	fi
	rm -rf "$priv"
	echo "SCENARIO_RC=$rc"
	exit "$rc"
fi

. /etc/os-release
V=/usr/share/$ID/installer
T="tmux -u -L wizard$$"
tmp=$(mktemp -d /tmp/installer-views.XXXXXX)
cleanup() { $T kill-server 2>/dev/null; rm -rf "$tmp"; }
trap cleanup EXIT

fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
finish() {
	[ "$fail" -eq 0 ] && echo "PASS: the installer wizard" || echo "FAILED: the installer wizard"
	exit "$fail"
}
# The screen. The line of the recovery key is never printed.
screen() { $T capture-pane -p -t w; }
show() {
	echo "--- screen ---"
	screen | sed -e 's/\(\(Recovery key\|Three words\)[^:]*:\).*/\1 (not printed)/' -e '/^$/d' -e 's/^/  | /'
	echo "--------------"
}
# wait_for <seconds> <fixed string>: until the screen shows it
wait_for() {
	n=$(($1 * 5))
	while [ "$n" -gt 0 ]; do
		screen | grep -qF -- "$2" && return 0
		n=$((n - 1))
		sleep 0.2
	done
	return 1
}
# wait_line <seconds> <whole line>: until one line of the screen is exactly that
wait_line() {
	n=$(($1 * 5))
	while [ "$n" -gt 0 ]; do
		screen | grep -qxF -- "$2" && return 0
		n=$((n - 1))
		sleep 0.2
	done
	return 1
}
# expect <what> <seconds> <fixed string>
expect() {
	if wait_for "$2" "$3"; then ok "$1"; else bad "$1: no '$3' on the screen within $2s"; show; return 1; fi
}
# need: an expect the rest of the scenario depends on (a step that did not open).
need() { expect "$@" || { echo "the scenario stops here"; finish; }; }
key() { $T send-keys -t w "$@"; }
text() { $T send-keys -t w -l "$1"; }
# focus <fixed string of the focused widget>: Tab until the screen shows it.
focus() {
	n=12
	while [ "$n" -gt 0 ]; do
		screen | grep -qF -- "$1" && return 0
		key Tab
		n=$((n - 1))
		sleep 0.3
	done
	bad "the focus never reached '$1'"
	show
	return 1
}
press() { focus "█ $1  " && key Enter; }
# paste_secret: types the passphrase file's content into the terminal, then Enter. tmux
# reads the file itself: the passphrase is on no command line.
paste_secret() { $T load-buffer -b secret "$PASS" && $T paste-buffer -b secret -t w && key Enter; }
# argv_clean: no process has the passphrase on its command line.
argv_clean() {
	for c in /proc/[0-9]*/cmdline; do
		if { tr '\0' '\n' < "$c"; } 2>/dev/null | grep -qF -f "$PASS"; then return 1; fi
	done
	return 0
}
writes() { awk '{ print $5 "/" $7 }' "/sys/block/$1/stat"; }
sum_dev() { sha256sum < "/dev/$1" | cut -d' ' -f1; }
# on_console <tty> <pattern>: a process whose input is that console and whose command
# line matches.
on_console() {
	for p in /proc/[0-9]*; do
		[ "$(readlink "$p/fd/0" 2>/dev/null)" = "/dev/$1" ] || continue
		{ tr '\0' ' ' < "$p/cmdline"; } 2>/dev/null | grep -q -- "$2" && return 0
	done
	return 1
}

echo "scenario as $(id -un) on $PRETTY_NAME with $(command -v vw), $(tmux -V)"

# --- 0. The shipped views. ---
out=$(vw check "$V"/*.view 2>&1)
rc=$?
count=$(ls "$V"/*.view 2>/dev/null | wc -l)
echo "$ vw check $V/*.view; exit status $rc"
[ -z "$out" ] || echo "$out"
ls "$V"
if [ "$rc" -eq 0 ] && [ "$count" -eq 7 ]; then ok "vw check on the $count shipped installer views exits 0"; else bad "vw check on the $count shipped installer views: exit $rc"; fi
if [ -z "$out" ]; then ok "and prints nothing: no warning either"; else bad "vw check printed warnings"; fi
steps=0
for f in "$V"/*.view; do
	s=$(basename "$f" .view)
	installer help "$s" >/dev/null 2>&1 && steps=$((steps + 1))
done
if [ "$steps" -eq 7 ]; then ok "each view is a step the installer CLI knows"; else bad "only $steps of the views are steps of the installer CLI"; fi
cmds=$(grep -hoE '(<-|->) +[^ ]+' "$V"/*.view | awk '{ print $2 }' | sort | uniq -c | tr -s ' ' | tr '\n' ';')
if [ "$(grep -hoE '(<-|->) +[^ ]+' "$V"/*.view | awk '{ print $2 }' | sort -u)" = installer ]; then
	ok "every source and action of the views is the installer CLI ($cmds)"
else
	bad "a view runs something else than the installer CLI: $cmds"
fi

# --- 1. The consoles of the live medium. ---
if on_console tty1 installer-wizard; then ok "the first console runs the installer wizard"; else bad "no installer-wizard on tty1"; fi
if [ ! -e "$STATE" ]; then ok "which has created nothing: it waits for Enter ($STATE does not exist)"; else bad "$STATE exists before anybody started the wizard"; fi
if on_console tty2 'sh'; then ok "the second console runs a shell"; else bad "no shell on tty2"; fi
if [ -r /dev/vcs1 ] && tr -d '\0' < /dev/vcs1 | grep -q 'Press Enter to start'; then
	echo "info - the first console shows the wizard's first screen ('Press Enter to start')"
else
	echo "info - the text of the first console could not be read"
fi

# --- 2. The disks: told apart by size, never by name. ---
target="" decoy="" live=""
for b in /sys/block/vd*; do
	n=${b##*/}
	case $(cat "$b/size") in
		$((1536 * 2048))) target=$n ;;
		$((48 * 2048))) decoy=$n ;;
		*) live="$live$n" ;;
	esac
done
echo "disks: target=$target decoy=$decoy live medium=$live"
if [ -n "$target" ] && [ -n "$decoy" ] && [ -b "/dev/$live" ]; then
	ok "the VM has the target ($target), the decoy ($decoy) and the live medium ($live)"
else
	bad "the three disks were not found"
	finish
fi
listed=$(installer disks)
echo "$ installer disks"
echo "$listed"
names=$(printf '%s\n' "$listed" | cut -f1 | tr '\n' ' ')
if [ "$names" = "$(printf '%s\n' "$target" "$decoy" | sort | tr '\n' ' ')" ]; then
	ok "installer disks lists the target and the decoy, not the live medium ($live)"
else
	bad "installer disks lists: $names"
fi
if [ ! -e "$STATE" ]; then ok "and still creates nothing"; else bad "installer disks created $STATE"; fi
decoy_sum=$(sum_dev "$decoy")
target_sum=$(sum_dev "$target")
echo "sha256 before: $decoy $decoy_sum, $target $target_sum"

# --- 3. The wizard, with an answers file. ---
$T new-session -d -s w -x 100 -y 40 || { bad "cannot start tmux"; finish; }
text "/usr/libexec/os/installer-wizard /tmp/wizard-answers.toml; echo WIZARD_RC=\$?"
key Enter
need "the wizard opens on its first screen" 15 "Press Enter to start."
if [ ! -e "$STATE" ]; then ok "nothing is created before Enter"; else bad "$STATE exists before Enter"; fi
# The keyboard layout (F95): asked before anything else.
expect "it says which keyboard layout there is" 5 "Keyboard layout: US English (us)."
text "nosuch"
key Enter
expect "a layout there is not is refused" 10 "keyboard: there is no keyboard layout 'nosuch'"
if [ ! -e "$STATE" ]; then ok "and nothing is recorded"; else bad "$STATE exists after a refused layout"; fi
text "it"
key Enter
expect "another one is used at once" 10 "keyboard layout: Italian (it), on the screen and keyboard of this machine from now on"
expect "this terminal is not the console, and it is said that it keeps its own" 10 "NOTE: this terminal (/dev/pts/"
expect "a few characters can be tried" 10 "Try it: type a few characters"
text "try @#"
key Enter
expect "the question again, with the layout chosen" 10 "Keyboard layout: Italian (it). For another one"
if [ "$(ls /etc/keymap)" = it.bmap.gz ] && [ "$(installer show keyboard)" = "Italian (it)" ]; then ok "the medium has it"; else bad "the medium does not have it"; fi
show
key Enter

# Step 1: network.
need "step 1 opens: network" 20 "Install 1/7: network"
expect "the network is online" 60 "Network: online"
expect "the interface is listed" 10 "eth0"
show
press "Next: disk"

# Step 2: disk.
need "step 2 opens: disk" 20 "Install 2/7: disk"
need "and says that no disk is left out for a reason of its own" 20 "Cannot be chosen: none"
expect "the target is listed" 20 " $target "
if screen | grep -Eq "^│ (█|>| ) $decoy " && ! screen | grep -Eq "^│ (█|>| ) $live "; then
	ok "the table has the decoy and not the live medium"
else
	bad "the table of disks is not target + decoy"
fi
# Select the target, whichever row it is.
key g
n=6
while [ "$n" -gt 0 ] && ! screen | grep -q "^│ █ $target "; do key j; n=$((n - 1)); sleep 0.3; done
if screen | grep -q "^│ █ $target "; then ok "the target's row is selected"; else bad "could not select the row of $target"; fi
expect "the plan of the selected disk is shown" 15 "erase: the entire disk /dev/$target"
show

# Wrong names: the decoy's, a made-up one, none. Each is refused, nothing is recorded.
focus "█   Name of the selected disk:"
text "$decoy"
key Enter
expect "typing the decoy's name for the target is refused" 10 "refused: disk: '$decoy' is not the selected disk's name ($target)"
key C-u
text "sdz9"
key Enter
expect "typing a made-up name is refused" 10 "refused: disk: 'sdz9' is not the selected disk's name ($target)"
key C-u
key Enter
expect "typing no name is refused" 10 "refused: disk: no name typed"
if [ -z "$(installer get disk)" ] && screen | grep -qF "Chosen disk: none yet"; then
	ok "no disk is recorded after the three refusals"
else
	bad "a disk is recorded: $(installer get disk)"
fi
press "Next: encryption"
expect "going on without a chosen disk is refused" 10 "refused: step luks: no disk is chosen yet"
if screen | grep -qF "Install 2/7: disk"; then ok "the wizard is still on step 2"; else bad "the wizard left step 2"; show; fi
if [ "$(writes "$target")" = 0/0 ] && [ "$(writes "$decoy")" = 0/0 ]; then
	ok "nothing was written: the kernel counts 0 writes on $target and on $decoy"
else
	bad "writes counted: $target $(writes "$target"), $decoy $(writes "$decoy")"
fi
if [ "$(sum_dev "$target")" = "$target_sum" ] && [ "$(sum_dev "$decoy")" = "$decoy_sum" ]; then
	ok "both disks are byte for byte what they were (sha256)"
else
	bad "a disk changed after the refusals"
fi

# The right name.
focus "█   Name of the selected disk:"
text "$target"
key Enter
expect "typing the target's own name chooses it" 10 "Chosen disk: /dev/$target"
show
press "Next: encryption"

# Step 3: encryption.
need "step 3 opens: encryption" 20 "Install 3/7: encryption"
expect "no passphrase yet" 10 "Passphrase: not typed yet"
expect "the switch is on" 10 "[x] Encrypt the disk"
focus "█ [x] Encrypt the disk"
key Space
expect "switching it off asks first" 10 "Confirm: Encrypt the disk"
if screen | grep -qF " installer set luks off "; then ok "with the exact command: installer set luks off"; else bad "the modal does not show the command"; show; fi
key y
expect "and is refused: the disk is always encrypted" 10 "refused: set luks off"
if screen | grep -qF "[x] Encrypt the disk"; then ok "the switch is still on"; else bad "the switch changed"; fi
press "Next: user"
expect "going on without a passphrase is refused" 10 "refused: step user: the disk passphrase is not typed yet"

# The passphrase: asked by the wizard itself, on the terminal, between two views.
press "Type the passphrase"
if wait_line 15 "Disk passphrase:" && screen | grep -qF "It is not shown while you type it"; then
	ok "the view closes and the passphrase is asked on a plain screen"
else
	bad "no passphrase prompt"
	show
	finish
fi
if screen | grep -qxF "Keyboard layout: Italian (it)."; then ok "with the name of the keyboard layout"; else bad "without the name of the keyboard layout"; show; fi
paste_secret
if wait_line 10 "Disk passphrase, again:"; then ok "it is asked a second time"; else bad "no second prompt"; show; fi
if screen | grep -qF -f "$PASS"; then bad "the passphrase is on the screen"; else ok "what was typed is not on the screen"; fi
if argv_clean; then ok "nor on the command line of any process"; else bad "a process has the passphrase on its command line"; fi
paste_secret
need "the view comes back" 20 "Install 3/7: encryption"
expect "the passphrase is recorded" 10 "Passphrase: recorded"
if $T capture-pane -p -S -500 -t w | grep -qF -f "$PASS"; then bad "the passphrase is in the terminal's history"; else ok "the passphrase is nowhere in the terminal's history"; fi
if cmp -s "$PASS" "$STATE/passphrase" && [ "$(stat -c %a "$STATE/passphrase")" = 600 ] && [ "$(stat -c %a "$STATE")" = 700 ]; then
	ok "it is kept as typed, in a file of mode 600 in a directory of mode 700"
else
	bad "the recorded passphrase differs from what was typed, or its file is open to others"
fi
if grep -qF -f "$PASS" "$STATE/state"; then bad "the passphrase is in the state file"; else ok "and not in the wizard's state file"; fi
press "Next: user"

# Step 4: user. The account comes from the answers file; the hostname is typed here.
need "step 4 opens: user" 20 "Install 4/7: user"
expect "the answers file's account is there" 10 "Recorded: user $TESTUSER, hostname from-answers, password recorded"
text "Root"
key Enter
expect "a name that is not a user name is refused" 10 "refused: user: 'Root' is not a user name"
key C-u
focus "█   Hostname:"
text "$TESTHOST"
key Enter
expect "a hostname typed in the form is recorded" 10 "Recorded: user $TESTUSER, hostname $TESTHOST, password recorded"
# The time zone (F153): the keyboard chosen on the first screen suggests one.
expect "the time zone is UTC until one is chosen, with what the keyboard layout suggests" 10 "Time zone: UTC, none is chosen (the keyboard suggests Europe/Rome)"
press "Use the suggested time zone"
expect "one button takes that" 10 "Time zone: Europe/Rome"
focus "█   City or country:"
text "germany"
key Enter
expect "a country with several is refused, with their names" 10 "refused: type the city; 'germany' has 2 time zones: Europe/Berlin, Europe/Busingen"
key C-u
text "nowhere"
key Enter
expect "a place that is not known is refused" 10 "refused: no time zone 'nowhere'; type a country or a big city"
key C-u
text "new york"
key Enter
expect "a city typed in small letters is found" 10 "Time zone: America/New_York"
show
press "Next: agent"

# Steps 5 and 6: optional, and left for later by this version.
need "step 5 opens: agent" 20 "Install 5/7: agent"
expect "the agent is left for later" 10 "Later (the default)"
press "Next: local model"
need "step 6 opens: local model" 20 "Install 6/7: local model"
expect "the machine's memory is shown, no download" 10 "Memory of this machine:"
press "Next: install"

# Step 7: install.
need "step 7 opens: install" 20 "Install 7/7: install"
if wait_for 10 "█ $target " && screen | grep -Eq "^│ █ $target +$target +.* $TESTUSER +$TESTHOST *│\$"; then
	ok "the summary names the disk, the name typed for it, the user and the hostname"
else
	bad "the summary row is not there"
	show
fi
expect "nothing has started" 10 "Install: not started"
expect "the time zone is named before the install" 10 "Time zone: America/New_York"
press "With the desktop"
expect "the button With the desktop is an answer, and the step shows it" 30 "Desktop: yes"
# Until apk has answered no other button does anything.
expect "with how much it adds to the disk" 100 " MiB more on the disk, in "
press "Without the desktop"
expect "and so is the other one" 10 "Desktop: no"

# What the view polls (every 2 to 3 s, the same commands before and during the install) must
# not open the target: an open partition makes the kernel refuse the table os-data-init
# writes (F64). inotifyd reports every open of a node in /dev, however short.
opens() { grep -c "[[:space:]]$target[p0-9]*\$" "$tmp/opens"; }
inotifyd - /dev:r > "$tmp/opens" 2>/dev/null &
watcher=$!
sleep 10
polled=$(opens)
: < "/dev/$target"
sleep 1
control=$(opens)
kill "$watcher"
if [ "$polled" -eq 0 ] && [ "$control" -gt 0 ]; then
	ok "the view of the install step never opens the target: 0 opens in 10 s of polling (control: $control seen)"
else
	bad "opens of the target counted while the view polled: $polled in 10 s (control: $control)"
fi

press "Erase the disk and install"
need "the destructive step asks first" 10 "Confirm: Erase the disk and install"
argv="installer run --disk /dev/$target --confirm-name=$target --background"
if screen | grep -qF -- " $argv "; then ok "and shows the exact command: $argv"; else bad "the modal does not show: $argv"; fi
expect "the default answer is No" 5 "█ No    [ Yes ]"
show
key n
expect "n cancels" 10 "not run: cancelled"
if [ "$(writes "$target")" = 0/0 ] && [ ! -e "$STATE/install.status" ]; then
	ok "cancelled: no install started, still 0 writes on $target"
else
	bad "something ran after the cancel"
fi
key Enter
need "Enter asks again" 10 "Confirm: Erase the disk and install"
key y
expect "y starts the install" 30 "Install: running"

# The install: up to 10 minutes. No process may carry the passphrase meanwhile.
n=300
leaked=0
while [ "$n" -gt 0 ] && [ "$(sed -n 1p "$STATE/install.status" 2>/dev/null)" = running ]; do
	argv_clean || leaked=1
	n=$((n - 1))
	sleep 2
done
status=$(sed -n 1p "$STATE/install.status" 2>/dev/null)
if [ "$status" = "done" ]; then
	ok "the install ended: done"
else
	bad "the install ended: ${status:-no status}"
	echo "--- the end of its output ---"
	tail -n 40 "$STATE/install.log" | sed 's/^/  | /'
fi
if [ "$leaked" -eq 0 ]; then ok "no process had the passphrase on its command line during the install"; else bad "a process had the passphrase on its command line"; fi
expect "the view says so" 15 "Install: done"
expect "the progress ends with the installer's last line" 15 "installer: done; /dev/$target is ready to boot"
show
if screen | grep -Eq 'Recovery key[^:]*: [A-HJ-NP-Z2-9]{24} *│$'; then
	ok "the view shows the recovery key (not printed here)"
else
	bad "the view does not show a recovery key"
fi
if [ -s "$STATE/recovery-key" ] && ! grep -qF -f "$STATE/recovery-key" "$STATE/install.log"; then
	ok "the recovery key is not in the output of the install"
else
	bad "no recovery key file, or the key is in the output of the install"
fi
words=$(cat "$STATE/priv-words" 2>/dev/null)
if [ "$(echo "$words" | wc -w)" = 3 ] && screen | grep -qF "(write them down; shown only here): $words" && ! grep -qF "$words" "$STATE/install.log"; then
	ok "the view shows the three words of rang priv on a line of their own, and the output of the install does not have them"
else
	bad "the three words of rang priv are not in the view, or are in the output of the install"
fi
head -c 24 "$STATE/recovery-key" > "$tmp/rk" 2>/dev/null
case $target in *[0-9]) rootpart=/dev/${target}p2 ;; *) rootpart=/dev/${target}2 ;; esac
if cryptsetup luksOpen --test-passphrase --key-file "$tmp/rk" "$rootpart" 2>/dev/null; then
	ok "the recovery key shown opens the encrypted disk"
else
	bad "the recovery key shown does not open $rootpart"
fi
rm -f "$tmp/rk"

# The decoy.
if [ "$(sum_dev "$decoy")" = "$decoy_sum" ]; then ok "the decoy $decoy is byte for byte what it was (sha256 before and after the install)"; else bad "the decoy $decoy changed"; fi
if [ "$(writes "$decoy")" = 0/0 ]; then ok "the kernel counts 0 writes on the decoy"; else bad "writes on the decoy: $(writes "$decoy")"; fi
w=$(writes "$target")
if [ "${w%%/*}" -gt 0 ]; then ok "and ${w%%/*} writes on the target (control)"; else bad "no write on the target"; fi

# After the install there is no way back, and Ctrl-c leaves the wizard.
press "Back: local model"
expect "going back after the install is refused" 10 "refused: step: the install is complete"
key C-c
expect "Ctrl-c leaves the wizard: exit status 130" 10 "WIZARD_RC=130"

# Test scaffolding only, as in test/installer.sh: qemu.py's diskboot waits for ROOT-READY
# on the console of the installed disk before it looks for a login prompt.
(
	set -e
	cryptsetup luksOpen --key-file "$PASS" "$rootpart" itest
	mount /dev/mapper/itest /mnt
	[ "$(cat "/mnt/var/lib/$ID/priv/words")" = "$words" ]
	# For the time zone (F153): what cron and the first console say the hour is, and what of it git has.
	cat > /mnt/etc/local.d/report.start <<'REPORT'
#!/bin/sh
# Test scaffolding only, not part of the product: never installed by the installer.
hour() { TZ=EST5EDT,M3.2.0,M11.1.0 date +%H; }
if [ "${1:-}" = cron ]; then [ "$(date +%H)" = "$(hour)" ]; echo $? > /run/zone-cron; exit; fi
HOME=/root git -C /etc ls-files localtime timezone | tr '\n' ' ' > /run/zone-git
(
	n=0 rc=0
	until screen=$(tr -c ' -~' ' ' < /dev/vcs1) && printf '%s ' "$screen" | grep -q " $(hour):[0-5][0-9] "; do n=$((n + 1)); [ $n -lt 90 ] || { rc=1; break; }; sleep 1; done
	echo "$rc" "$(printf '%s' "$screen" | tr -s ' ' | tail -c 300)" > /run/zone-screen
) &
echo ROOT-READY > /dev/console
REPORT
	echo '* * * * * /etc/local.d/report.start cron' >> /mnt/etc/crontabs/root
	chmod +x /mnt/etc/local.d/report.start
	umount /mnt
	cryptsetup luksClose itest
)
if [ $? -eq 0 ]; then ok "the words shown are those of the installed disk; test-only ROOT-READY marker added to it"; else bad "the words shown are not those of the installed disk, or the test-only ROOT-READY marker could not be added"; fi

finish
