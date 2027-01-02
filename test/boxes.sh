#!/bin/sh
# T05.3 end-to-end: rootless podman, `ao --deb` and `rang box` on an installed disk (D05.3),
# as the ordinary user, on the login shell's own PATH.
#
#   1. test/mkinstalled.sh builds a disk through `installer run` (DOAS=1: plus a test-only
#      doas rule, so that the logged-in user can look at what only root can read);
#   2. boot 1, with a network interface: what the installer left for boxes, `podman run`, the
#      requests that must be refused, `ao --deb ./test.deb` and `rang box reset deb` typed at
#      the terminal (qemu.py answers their questions), what a reset may not touch, and one
#      that is killed half way;
#   3. boot 2, the same disk with no network interface: the exported command still answers,
#      from a box that has to start first, and so do two of them at once (F125); what needs the
#      network says so and changes nothing.
#
# Whatever can wait for the network or for another program runs under `timeout` ($T) and prints
# its exit status with a tag of its own: 143 says that this is the step that did not end (F125).
#
# Hosts the guest contacts: mirror.gcr.io first and docker.io if the mirror lacks the image
# (F184: Docker Hub refuses pulls without a login after a few runs in an hour), deb.debian.org
# (the packages of the box); the build of the disk asks the package mirror. test.deb is made
# here, with ar and tar: nothing of a vendor is downloaded.
#
# Secrets (F30) are only ever in mode-600 files under out/test; values inside the guest are
# printed as distinct tags, each on its own line, and matched as whole lines (F29).
set -eu
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
. "$TESTDIR/common.sh"

fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
# check <description> <command...>: ok if the command succeeds, FAIL otherwise.
check() { desc=$1; shift; if "$@"; then ok "$desc"; else bad "$desc"; fi; }
# all <text> <whole line>...: every one of the lines is there; has <text> <substring>.
all() { a_text=$1; shift; for a_line in "$@"; do printf '%s\n' "$a_text" | grep -qxF -- "$a_line" || return 1; done; }
has() { case "$1" in *"$2"*) return 0 ;; *) return 1 ;; esac; }

mkdir -p "$ROOT/out/test"
img="$ROOT/out/test/boxes-disk.img"
passf="$ROOT/out/test/boxes.pass"
userpassf="$ROOT/out/test/boxes.userpass"
debd="$ROOT/out/test/boxes-deb"
cleanup() { rm -rf "$img" "$passf" "$userpassf" "$debd"; }
trap cleanup EXIT
cleanup

# --- 0. test.deb: the package t053-hello with one command, which says where it runs. ---
mkdir -p "$debd/control" "$debd/data/usr/bin"
(
	cd "$debd"
	printf 'Package: t053-hello\nVersion: 1.0\nArchitecture: all\nMaintainer: Test <noreply@example.invalid>\nDescription: a test\n' > control/control
	cat > data/usr/bin/t053-hello <<'CMD'
#!/bin/sh
. /etc/os-release
echo "HELLO: $ID $(id -un) $# [$*]"
exit 7
CMD
	chmod 755 data/usr/bin/t053-hello
	echo 2.0 > debian-binary
	tar --owner=0 --group=0 -C control -czf control.tar.gz ./control
	tar --owner=0 --group=0 -C data -czf data.tar.gz ./usr
	ar rc test.deb debian-binary control.tar.gz data.tar.gz
)
deb64=$(base64 -w0 < "$debd/test.deb")

# --- 1. a fresh install. 5 GiB: the box is some 850 MiB, a reset has two of them for a
# while, and asks for 1.5 GiB free (the image file is sparse). ---
rc=0
build=$(TIMEZONE=Asia/Tokyo DOAS=1 SIZE_MIB=5120 USERPASS_OUT="$userpassf" "$TESTDIR/mkinstalled.sh" "$img" "$passf" 2>&1) || rc=$?
echo "$build"
if [ "$rc" -eq 0 ] && all "$build" "mkinstalled: done" && [ -s "$passf" ] && [ -s "$userpassf" ]; then
	ok "a fresh disk is installed through the installer"
else
	bad "a fresh disk is installed through the installer (packages from the package mirror)"
	echo "boxes.sh: no installed disk, nothing to test" >&2
	exit 1
fi
export PASSPHRASE_FILE=$passf LOGIN_USER=$DEFAULT_USER LOGIN_PASS_FILE=$userpassf
export CONFIRM_PROMPT='(ao|rang box): proceed\? \[y/N\] '
export CMD_TIMEOUT=${CMD_TIMEOUT:-900}
step=$((CMD_TIMEOUT / 3)) # seconds for one step in the guest: more than the longest, a reset

# boot <script>: boots the installed disk alone, logs in as the user, runs the script. Sets
# $out and $rc. A secret in the output or on the serial line is a failure of its own. Every
# script ends with a sync: the machine is switched off, not shut down.
boot() {
	rc=0
	out=$(qemu_py "$img" diskboot "$(printf '%s\nsync; echo "SYNCED=$?"' "$1" | sed -e "s|@ID@|$PRODUCT_ID|g" -e "s|@DEB@|$deb64|" -e "s|@STEP@|$step|g")") || rc=$?
	for f in "$passf" "$userpassf"; do
		if printf '%s\n' "$out" | grep -qF -f "$f" || grep -qaF -f "$f" "$ROOT/out/test/serial.log"; then
			bad "no password is in the output of a boot"
			exit 1
		fi
	done
	echo "$out"
	if printf '%s\n' "$out" | grep -qi toomanyrequests; then
		bad "the registry did not refuse the pull (F184: Docker Hub rate limit, the mirror was not used)"
	fi
}

# --- 2. boot 1, with a network interface. ---
script1=$(cat <<'GUEST'
data=$HOME/.local/share/@ID@
# F184: Docker Hub refuses pulls without a login after a few runs in an hour. The test
# account's podman asks a mirror first; the image name stays docker.io's.
mkdir -p "$HOME/.config/containers"
cat > "$HOME/.config/containers/registries.conf" <<'REG'
[[registry]]
location = "docker.io"
[[registry.mirror]]
location = "mirror.gcr.io"
REG
T="timeout @STEP@"
# inbox <TAG> <command...>: what the command prints in the box, by way of a file: what a stopped
# distrobox leaves behind would hold a pipe open.
inbox() { tag=$1; shift; $T distrobox enter deb -- "$@" </dev/null >/tmp/inbox 2>/dev/null; echo "$tag-RC=$?"; echo "$tag: $(cat /tmp/inbox)"; }
# etc <TAG>: the state of the /etc repository, as root sees it.
etc() { echo "$1: $(doas sh -c 'HOME=/root git -C /etc rev-parse HEAD; HOME=/root git -C /etc status --porcelain' | sha256sum)"; }
echo "WHOAMI: $(id -un) $(id -u)"
echo "SUBUID: $(cat /etc/subuid) SUBGID: $(cat /etc/subgid)"
echo "TUN: $(stat -c '%a' /dev/net/tun)"
echo "CGROUP: $(awk '$2 == "/sys/fs/cgroup" { print $3 }' /proc/mounts)"
# This login is on the serial line, which elogind knows nothing of: nobody has a session, and
# the directory is there all the same.
echo "RUNTIME: [${XDG_RUNTIME_DIR-}] $(stat -c '%a %U' "/run/user/$(id -u)")"
echo "INFO size of the installed system: $(apk add -s podman 2>/dev/null | tail -n1)"
echo "INFO size without podman and distrobox: $(apk del -s podman distrobox 2>/dev/null | tail -n1)"
etc ETC-BEFORE

# Rootless podman.
$T podman run --rm docker.io/library/alpine echo ok > /tmp/run.out; echo "RUN-RC=$?"
echo "RUN: [$(cat /tmp/run.out)]"
echo "DRIVER: $(podman info | grep graphDriverName)"
echo "ROOTLESS: $(podman info --format '{{.Host.Security.Rootless}} {{.Host.CgroupsVersion}} {{.Store.RunRoot}}')"
echo "BY-ROOT: $(ps -o user,comm | grep -c '^root.*\(conmon\|crun\|pasta\)')"

# Requests that are refused, and make no box.
mkdir -p "$HOME/w" && cd "$HOME/w" && echo '@DEB@' | base64 -d > test.deb && echo '<html>' > page.deb
for w in https://example.invalid/x.deb ./none.deb ./page.deb 'foo=1' '-foo' 'x;id'; do $T ao --deb --yes "$w"; echo "REFUSED: $w $?"; done
$T ao --deb ./test.deb </dev/null; echo "NOYES-RC=$?"
doas ao --deb --yes "$HOME/w/test.deb"; echo "ROOT-RC=$?"
rang box list; echo "LIST-RC=$?"
$T rang box reset deb; echo "RESET-NONE-RC=$?"

# Done-check: ao --deb ./test.deb, typed at the terminal.
$T ao --deb ./test.deb; echo "DEB-RC=$?"
rm test.deb
echo "LIST: $(rang box list | tr -s ' ')"
echo "WHERE: $(command -v t053-hello)"
$T t053-hello 'a b' '$x' </dev/null; echo "HELLO-RC=$?"
# The exports are the last directory: a command of the same name of the person's own wins.
echo "LAST: ${PATH##*:}"
mkdir -p "$HOME/.local/bin"; printf '#!/bin/sh\necho OWN\n' > "$HOME/.local/bin/t053-hello"; chmod 755 "$HOME/.local/bin/t053-hello"
echo "OWN-WINS: $(sh -c 't053-hello')"; rm "$HOME/.local/bin/t053-hello"
echo "CREATED: $(podman container inspect --format '{{.Id}}' deb)" > /tmp/id1
echo "LABEL: $(podman container inspect --format '{{index .Config.Labels "@ID@.box"}}' deb)"
etc ETC-AFTER

# A package of the archive, and what the box is to the home: reachable, but not its HOME.
$T ao --deb --yes hello >/dev/null; echo "APT-RC=$?"
$T hello </dev/null; echo "APT1-RC=$?"
echo mine > "$HOME/mine"; echo mine > "$data/boxes/deb-home/mine"; echo mine > "$data/export/bin/mine"
inbox BOX-HOME sh -c 'echo $HOME'
inbox BOX-ZONE date +%Z
inbox BOX-READS cat "$HOME/mine"
inbox BOX-SHADOW sh -c 'cat /run/host/etc/shadow >/dev/null 2>&1; echo $?'

# Done-check: rang box reset deb.
$T podman exec --user root deb touch /by-hand; echo "BY-HAND-RC=$?"
$T rang box reset deb </dev/null; echo "RESET-NOYES-RC=$?"
echo "SAME: $(podman container inspect --format '{{.Id}}' deb | sed 's/^/CREATED: /' | cmp -s - /tmp/id1; echo $?)"
$T rang box reset deb; echo "RESET-RC=$?"
echo "NEW: $(podman container inspect --format '{{.Id}}' deb | sed 's/^/CREATED: /' | cmp -s - /tmp/id1; echo $?)"
$T podman exec deb test -e /by-hand; echo "BY-HAND-LEFT: $?"
echo "CONTAINERS: [$(podman ps -a --format '{{.Names}}' | tr '\n' ' ')]"
$T t053-hello again </dev/null; echo "HELLO2-RC=$?"
$T hello </dev/null; echo "APT2-RC=$?"
echo "KEPT: $(cat "$HOME/mine" "$data/boxes/deb-home/mine" "$data/export/bin/mine" | tr '\n' ' ')"
echo "LABEL2: $(podman container inspect --format '{{index .Config.Labels "@ID@.box"}}' deb)"

# A reset that is killed while the new box is made: the next request undoes it, after a yes.
$T podman exec --user root deb touch /by-hand; echo "BY-HAND2-RC=$?"
old=$(podman container inspect --format '{{.Id}}' deb)
rang box reset deb --yes >/dev/null 2>&1 &
i=0; until podman container exists deb.before-reset && podman container exists deb || [ "$i" -ge @STEP@ ]; do i=$((i + 1)); sleep 1; done
kill -9 $!; echo "KILLED=$?"
names() { podman ps -a --format '{{.Names}}' | sort | tr '\n' ' '; }
echo "HALF: [$(names)]"
$T ao --deb hello </dev/null; echo "HALF-NOYES-RC=$?"
echo "HALF-STILL: [$(names)]"
$T ao --deb --yes hello >/dev/null; echo "UNDO-RC=$?"
echo "UNDONE: [$(names)]"
echo "OLD-BACK: $([ "$(podman container inspect --format '{{.Id}}' deb)" = "$old" ]; echo $?) $($T podman exec deb test -e /by-hand; echo $?)"
echo "INFO the box and its image: $(podman system df 2>/dev/null | tr -s ' ' | tr '\n' ';')"
GUEST
)
export NET=1
boot "$script1"
check "the script of the first boot ran to its end" all "$out" "SYNCED=0"
check "the account is an ordinary one, with 65536 ids of its own for boxes" all "$out" "WHOAMI: $DEFAULT_USER 1000" "SUBUID: $DEFAULT_USER:100000:65536 SUBGID: $DEFAULT_USER:100000:65536"
check "cgroups are v2, and /dev/net/tun is open to every account" all "$out" "CGROUP: cgroup2" "TUN: 666"
check "Done-check: podman run --rm docker.io/library/alpine echo ok prints ok, as the user" all "$out" "RUN-RC=0" "RUN: [ok]" "ROOTLESS: true v2 /run/user/1000/containers" "BY-ROOT: 0"
check "podman's record of what runs is in a directory that does not go at a logout" all "$out" "RUNTIME: [] 700 $DEFAULT_USER"
check "Done-check: podman info says graphDriverName: overlay" all "$out" "DRIVER:   graphDriverName: overlay"
check "a web address, a missing file, a page, a version, a flag and a command are refused" all "$out" \
	"REFUSED: https://example.invalid/x.deb 2" "REFUSED: ./none.deb 1" "REFUSED: ./page.deb 1" "REFUSED: foo=1 2" "REFUSED: -foo 2" "REFUSED: x;id 2"
check "without an answer nothing is made, and root is refused" all "$out" "NOYES-RC=2" "ROOT-RC=1" "no box; ao --deb makes one" "LIST-RC=0" "RESET-NONE-RC=1"
check "the plan says what a box is before it is made" has "$out" "It is no protection"
check "Done-check: ao --deb ./test.deb makes the box deb and installs the package" all "$out" "DEB-RC=0" "ao: installed in the box deb: t053-hello"
check "rang box list names the box and the package" has "$out" "docker.io/library/debian:trixie ao --deb: t053-hello"
check "Done-check: the exported command runs from the PATH of the login, in the box, with its arguments and status" all "$out" \
	"WHERE: /home/$DEFAULT_USER/.local/share/$PRODUCT_ID/export/bin/t053-hello" "HELLO: debian $DEFAULT_USER 2 [a b \$x]" "HELLO-RC=7"
check "the exports are the last directory of the PATH: a command of that name in ~/.local/bin wins" all "$out" \
	"LAST: /home/$DEFAULT_USER/.local/share/$PRODUCT_ID/export/bin" "OWN-WINS: OWN"
before=$(printf '%s\n' "$out" | sed -n 's/^ETC-BEFORE: //p'); after=$(printf '%s\n' "$out" | sed -n 's/^ETC-AFTER: //p')
check "/etc is as it was before: the same commit, the same files" [ "${before:-none}" = "$after" ]
check "a package of the archive is installed by its name" all "$out" "APT-RC=0" "APT1-RC=0" "Hello, world!"
check "the box has a home of its own, sees the user's, and has no right the user has not" all "$out" \
	"BOX-HOME: /home/$DEFAULT_USER/.local/share/$PRODUCT_ID/boxes/deb-home" "BOX-READS: mine" "BOX-SHADOW: 1" \
	"BOX-HOME-RC=0" "BOX-READS-RC=0" "BOX-SHADOW-RC=0"
check "F153: a program in the box, which has another C library, is in the time zone of the system" all "$out" "BOX-ZONE-RC=0" "BOX-ZONE: JST"
check "rang box reset deb says what goes and changes nothing without an answer" all "$out" "BY-HAND-RC=0" "RESET-NOYES-RC=2" "SAME: 0" \
	"goes: the box deb, with everything that was installed or changed in it by hand; programs that run in it are ended"
check "Done-check: rang box reset deb makes it again, with its packages, and removes the old one" all "$out" "RESET-RC=0" "NEW: 1" "BY-HAND-LEFT: 1" \
	"CONTAINERS: [deb ]" "HELLO: debian $DEFAULT_USER 1 [again]" "HELLO2-RC=7" "APT2-RC=0"
check "the box has our label after it is made and after a reset" all "$out" "LABEL: deb" "LABEL2: deb"
check "a killed reset is undone by the next request, after a yes and not before: the old box is back" all "$out" "KILLED=0" \
	"HALF: [deb deb.before-reset ]" "HALF-NOYES-RC=2" "HALF-STILL: [deb deb.before-reset ]" "UNDO-RC=0" "UNDONE: [deb ]" "OLD-BACK: 0 0" \
	"ao: plan: a reset was interrupted: it is undone first; the box it had set aside comes back, and a half made new one goes"
check "a reset touches no file of the user" all "$out" "KEPT: mine mine mine "

# --- 3. boot 2, with no network interface. ---
script2=$(cat <<'GUEST'
T="timeout @STEP@"
# Two exported commands at once in a box that is stopped, as in `a | b` after a restart.
for n in 1 2 3 4 5; do
	[ "$n" = 1 ] || podman stop -t 2 deb >/dev/null
	$T t053-hello "one-$n" </dev/null >/tmp/one 2>&1 & one=$!
	$T t053-hello "two-$n" </dev/null >/tmp/two 2>&1 & two=$!
	wait "$one"; a=$?; wait "$two"; b=$?
	cat /tmp/one /tmp/two; echo "BOTH: $n $a $b"
	[ "$a $b" = "7 7" ] || break
done
podman stop -t 2 deb >/dev/null; echo "STOPPED=$?"
$T t053-hello offline </dev/null; echo "HELLO3-RC=$?"
$T rang box reset deb --yes; echo "RESET-OFF-RC=$?"
$T t053-hello still </dev/null; echo "HELLO4-RC=$?"
podman rm -f -t 2 deb >/dev/null
$T t053-hello gone </dev/null; echo "HELLO5-RC=$?"
$T ao --deb --yes hello; echo "DEB-OFF-RC=$?"
echo "CONTAINERS-OFF: [$(podman ps -a --format '{{.Names}}' | tr '\n' ' ')]"
GUEST
)
unset NET
boot "$script2"
check "the script of the second boot ran to its end" all "$out" "SYNCED=0"
check "after a restart, and four times after a stop, two exported commands at once both answer" all "$out" "BOTH: 1 7 7" "BOTH: 2 7 7" "BOTH: 3 7 7" "BOTH: 4 7 7" "BOTH: 5 7 7" \
	"HELLO: debian $DEFAULT_USER 1 [one-5]" "HELLO: debian $DEFAULT_USER 1 [two-5]"
check "without a network the command answers from a box that was stopped" all "$out" "STOPPED=0" "HELLO: debian $DEFAULT_USER 1 [offline]" "HELLO3-RC=7"
check "a reset without a network is refused in plain words, and the box stays" all "$out" "RESET-OFF-RC=1" "HELLO: debian $DEFAULT_USER 1 [still]" "HELLO4-RC=7" \
	"rang box: docker.io/library/debian:trixie cannot be downloaded (podman says why above): a new box needs the network; nothing was changed"
check "a command whose box was removed says how to get it back" all "$out" "HELLO5-RC=127" "t053-hello: the box deb is not there: rang box reset deb makes it again"
check "ao --deb without a network and without a box is refused, and leaves none" all "$out" "DEB-OFF-RC=1" "CONTAINERS-OFF: []" \
	"ao --deb: docker.io/library/debian:trixie cannot be downloaded (podman says why above): a new box needs the network; nothing was changed"

[ "$fail" -eq 0 ] || { echo "boxes.sh: FAILED" >&2; exit 1; }
echo "boxes.sh: all checks passed"
