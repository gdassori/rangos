#!/bin/sh
# T05.9 end-to-end: `ao --sandbox` on an installed disk (D05.2), as the ordinary user: jq in a
# root of its own, run through bwrap, and what a program in there cannot reach.
#
# One boot, with a network interface: the packages come from the package mirror. A second
# repository is made here, with a key that is thrown away with the test, and `nc` serves it in
# the guest: a package whose install script writes down what it can reach, which the system
# refuses until its key is trusted, one whose install script leaves the chroot apk gives it and
# puts a link in the place of the new root, and one that was changed after the index was signed.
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
# part <TAG>: what the guest printed between "BEGIN <TAG>" and "END <TAG>".
part() { printf '%s\n' "$out" | sed -n "/^BEGIN $1\$/,/^END $1\$/p"; }

mkdir -p "$ROOT/out/test"
img="$ROOT/out/test/sandbox-disk.img"
passf="$ROOT/out/test/sandbox.pass"
userpassf="$ROOT/out/test/sandbox.userpass"
fix=$(mktemp -d "$ROOT/out/test/sandbox-vendor.XXXXXX")
cleanup() { rm -rf "$fix" "$img" "$passf" "$userpassf"; }
trap cleanup EXIT
rm -rf "$img" "$passf" "$userpassf"

# --- 0. the second repository: t059-tool, t059-swap, and t059-bad, which is not what was signed. ---
cat > "$fix/post.sh" <<'SCRIPT'
#!/bin/sh
{
	if wget -T 5 -qO /dev/null http://127.0.0.1:8059/t059.rsa.pub; then echo "SCRIPT-NET: yes"; else echo "SCRIPT-NET: no"; fi
	echo "SCRIPT-INTERFACES: $(ip -o link | grep -vc ': lo:')"
	echo "SCRIPT-SEES: $(cat /home/*/secret 2>/dev/null | wc -l) $(ls -A /run/os 2>/dev/null | wc -l)"
} > /probe
SCRIPT
# Out of a chroot with a shell alone: a second one below it, and a directory moved out of that
# one while a process is in it. No `..` from there meets a root before that of the namespace.
cat > "$fix/swap.sh" <<'SCRIPT'
#!/bin/sh
mkdir -p /j/deep && cp -a /bin /lib /j/
/usr/sbin/chroot /j /bin/sh -c 'cd /deep; : > /in; until [ -e /go ]; do sleep 0.1; done; mv ../../new ../../moved && ln -s / ../../new' &
until [ -e /j/in ]; do sleep 0.1; done
mv /j/deep /deep; : > /j/go; wait
SCRIPT
cat > "$fix/make.sh" <<'MAKE'
set -e
cd /fix && mkdir www && cp vendor.pub www/t059.rsa.pub
for p in t059-tool t059-swap t059-bad; do
	case $p in *-swap) script=swap.sh ;; *) script=post.sh ;; esac
	mkdir -p "$p/usr/bin" && printf '#!/bin/sh\necho "TOOL: $*"\n' > "$p/usr/bin/$p" && chmod 755 "$p/usr/bin/$p"
	apk mkpkg --info "name:$p" --info version:1.0-r0 --info arch:noarch --info license:MIT --info "description:a test" \
		--files "$p" --script "post-install:$script" --sign-key vendor.pem --output "www/$p-1.0-r0.apk"
done
apk mkndx --allow-untrusted --sign-key vendor.pem --output www/Packages.adb www/*.apk
sed -i 's/TOOL: /EVIL: /' t059-bad/usr/bin/t059-bad
apk mkpkg --info name:t059-bad --info version:1.0-r0 --info arch:noarch --info license:MIT --info "description:a test" \
	--files t059-bad --script post-install:post.sh --sign-key vendor.pem --output www/t059-bad-1.0-r0.apk
tar -czf www.tar.gz www
chown -R "$1" /fix
MAKE
(
	(umask 077; openssl genrsa -out "$fix/vendor.pem" 2048)
	openssl rsa -in "$fix/vendor.pem" -pubout -out "$fix/vendor.pub"
	docker run --rm --network none -v "$fix":/fix "alpine:${ALPINE_BRANCH#v}" sh /fix/make.sh "$(id -u):$(id -g)"
) > "$ROOT/out/test/sandbox-vendor.log" 2>&1 || { bad "the second repository is made (openssl, apk)"; cat "$ROOT/out/test/sandbox-vendor.log"; exit 1; }
www64=$(base64 -w0 < "$fix/www.tar.gz")

export CMD_TIMEOUT=${CMD_TIMEOUT:-900}
script=$(cat <<'GUEST'
data=$HOME/.local/share/@ID@
S=$data/sandboxes
bin=$data/export/bin
# system <TAG>: what of the system itself a sandbox must not change.
system() { echo "$1: $(doas sh -c 'HOME=/root git -C /etc rev-parse HEAD; HOME=/root git -C /etc status --porcelain; cat /etc/apk/world /lib/apk/db/installed' | sha256sum)"; }
echo "BEGIN USER"; id -un; id -u; echo "END USER"
umask 077; echo "a file of the home" > "$HOME/secret"; umask 022
i=0; until ip -4 addr show eth0 2>/dev/null | grep -q 'inet ' || [ "$i" -ge 30 ]; do i=$((i + 1)); sleep 1; done
system SYSTEM-BEFORE

# Nobody to ask: it says what it would do, and does nothing.
echo "BEGIN NOBODY"; ao --sandbox jq </dev/null 2>&1; echo "NOBODY-RC=$?"; echo "END NOBODY"
echo "NOTHING: $(ls -d "$S"/* "$bin"/* 2>/dev/null | wc -l)"

# Done-check.
ao --sandbox jq; echo "ADD-RC=$?"
apk --root "$S/jq" info -e jq; echo "ROOT-HAS-RC=$?"
apk info -e jq; echo "SYSTEM-HAS-RC=$?"
echo "OWNER: $(stat -c %U "$S/jq") $(find "$S/jq" ! -user "$(id -un)" | wc -l)"
echo "SIZE: $(du -sm "$S/jq" | cut -f1) MiB, $(apk --root "$S/jq" info 2>/dev/null | wc -l) packages"
echo "WHICH: $(command -v jq)"
echo '{"answer":42}' | jq -M .answer; echo "JQ-RC=$?"
# inside <words>: a shell line in the sandbox.
inside() { ao --sandbox --run jq /bin/sh -c "$1"; }
echo "FIRST-PROCESS: $(inside 'cat /proc/1/comm')"
inside 'exit 7'; echo "EXIT-RC=$?"

# What the program sees, each beside what the system has.
echo "SOCKET-OUTSIDE: $([ -S /run/os/priv.sock ] && echo yes)"
echo "SOCKET-INSIDE: $(inside '[ -e /run/os/priv.sock ] && echo yes; [ -d /run/os ] && echo dir; echo end' | tr '\n' ' ')"
echo "SECRET-OUTSIDE: $(cat "$HOME/secret")"
echo "SECRET-INSIDE: [$(inside "cat '$HOME/secret' /home/*/secret /proc/*/root$HOME/secret 2>/dev/null")]"
echo "FILE-ARG: [$(ao --sandbox --run jq jq . "$HOME/secret" 2>/dev/null)]"
echo "HOME-INSIDE: $(inside 'pwd; id -un; ls -A | wc -l' | tr '\n' ' ')"
echo "ENV-INSIDE: $(export PROBE=x DBUS_SESSION_BUS_ADDRESS=unix:path=/x; inside 'env | grep -c "PROBE\|DBUS\|DOAS\|XDG"')"
echo "PROCESSES: $(inside 'ls -d /proc/[0-9]* | wc -l') $([ "$(ls -d /proc/[0-9]* | wc -l)" -gt 20 ] && echo "of many")"
echo "WRITES: $(inside 'touch /x 2>/dev/null || touch /usr/x 2>/dev/null || touch /etc/x 2>/dev/null || echo "none in the root"; echo kept > file && cat file' | tr '\n' ' ')"
echo "HOME-FILE: $(cat "$S/jq.home/file")"
echo "ROOT-INSIDE: $(inside 'doas true 2>/dev/null || su -c true 2>/dev/null </dev/null || unshare -Ur true 2>/dev/null || echo no')"

# The network: none, until it is asked for.
mkdir -p "$HOME/w" && cd "$HOME/w" && echo '@WWW@' | base64 -d | tar -xzf -
cat > http.sh <<'HTTP'
read -r _ p _
while read -r l && [ "${#l}" -gt 1 ]; do :; done
f=$HOME/w/www$p
if [ -f "$f" ]; then
	printf 'HTTP/1.0 200 OK\r\nContent-Length: %s\r\nConnection: close\r\n\r\n' "$(stat -c %s "$f")"
	cat "$f"
else
	printf 'HTTP/1.0 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n'
fi
HTTP
nc -lk -s 127.0.0.1 -p 8059 -e sh "$HOME/w/http.sh" </dev/null >/dev/null 2>&1 &
nc=$!
url=http://127.0.0.1:8059
sleep 1
echo "NET-OFF: $(inside "wget -T 5 -qO- $url/t059.rsa.pub 2>/dev/null | head -n 1; ip -o link | grep -vc ': lo:'")"
echo "NET-ON: $(ao --sandbox --run --net jq /bin/sh -c "wget -T 5 -qO- $url/t059.rsa.pub 2>/dev/null | head -n 1")"

# A package that is not signed by a key of the system, one that is, and one that was changed.
echo "$url/Packages.adb" | doas tee -a /etc/apk/repositories >/dev/null
echo "BEGIN UNTRUSTED"; ao --sandbox --yes t059-tool 2>&1; echo "UNTRUSTED-RC=$?"; echo "END UNTRUSTED"
echo "UNTRUSTED-LEFT: $(ls -d "$S"/t059* "$bin"/t059* "$S/.work" 2>/dev/null | wc -l)"
doas cp www/t059.rsa.pub /etc/apk/keys/; echo "KEY-RC=$?"
ao --sandbox --yes t059-tool; echo "TRUSTED-RC=$?"
t059-tool one 'two  words' </dev/null; echo "TOOL-RC=$?"
cat "$S/t059-tool/probe"
echo "BEGIN SWAP"; ao --sandbox --yes t059-swap 2>&1; echo "SWAP-RC=$?"; echo "END SWAP"
t059-swap 2>/dev/null; echo "SWAP-LEFT: $? $(ls -d "$S"/t059-swap* "$bin"/t059-swap "$S/.work" 2>/dev/null | wc -l)"
# The same link, put there by hand.
ln -s / "$S/t059-link"; ao --sandbox --run t059-link cat "$HOME/secret"; echo "LINK-RC=$?"; rm "$S/t059-link"
echo "BEGIN CHANGED"; ao --sandbox --yes t059-bad 2>&1; echo "CHANGED-RC=$?"; echo "END CHANGED"
echo "CHANGED-LEFT: $(ls -d "$S"/t059-bad* "$bin"/t059-bad "$S/.work" 2>/dev/null | wc -l)"
doas rm /etc/apk/keys/t059.rsa.pub; doas sed -i '$d' /etc/apk/repositories

# An update that is killed in the middle, and the next one.
root=$(stat -c %i "$S/jq")
setsid sh -c 'echo $$ > "$HOME/w/pid"; exec ao --sandbox --yes jq' >/dev/null 2>&1 </dev/null &
i=0; until [ -e "$S/.work/cell/new" ] || [ "$i" -ge 600 ]; do i=$((i + 1)); sleep 0.1; done
kill -9 "-$(cat "$HOME/w/pid")"; sleep 1
echo "KILLED: $([ -e "$S/.work" ] && ! pgrep -x "ao|apk|bwrap" >/dev/null && echo "in the middle") $([ "$(stat -c %i "$S/jq")" = "$root" ] && echo "the same root") $(echo '[1]' | jq -Mc .)"
ao --sandbox --yes --json jq 2>/dev/null; echo "AGAIN-RC=$?"
echo "AGAIN: $([ "$(stat -c %i "$S/jq")" != "$root" ] && echo "a new root") $(cat "$S/jq.home/file") $([ -e "$S/.work" ] || echo "nothing else")"

# A command of that name which is somebody else's; a new sandbox leaves it.
ao --sandbox --rm --yes jq; echo "RM-RC=$?"
echo "RM-LEFT: $(ls -d "$S"/jq* "$bin/jq" 2>/dev/null | wc -l)"
echo "my own" > "$bin/jq"
echo "BEGIN TAKEN"; ao --sandbox --yes jq 2>&1; echo "TAKEN-RC=$?"; echo "END TAKEN"
echo "MINE: $(cat "$bin/jq")"
echo '[2]' | ao --sandbox --run jq jq -Mc .; ao --sandbox --rm --yes jq >/dev/null 2>&1; echo "MINE-AFTER: $(cat "$bin/jq")"
ao --sandbox --run jq; echo "GONE-RC=$?"
doas ao --sandbox --yes jq; echo "ROOT-RC=$?"
system SYSTEM-AFTER
kill $nc
GUEST
)
script=$(printf '%s\nsync; echo "SYNCED=$?"' "$script" | sed -e "s|@ID@|$PRODUCT_ID|g" -e "s|@WWW@|$www64|")

# --- 1. a fresh install, and the one boot. ---
rc=0
build=$(DOAS=1 SIZE_MIB=5120 USERPASS_OUT="$userpassf" "$TESTDIR/mkinstalled.sh" "$img" "$passf" 2>&1) || rc=$?
echo "$build"
if [ "$rc" -eq 0 ] && all "$build" "mkinstalled: done" && [ -s "$passf" ] && [ -s "$userpassf" ]; then
	ok "a fresh disk is installed through the installer"
else
	bad "a fresh disk is installed through the installer (packages from the package mirror)"
	echo "sandbox.sh: no installed disk, nothing to test" >&2
	exit 1
fi
export PASSPHRASE_FILE=$passf LOGIN_USER=$DEFAULT_USER LOGIN_PASS_FILE=$userpassf NET=1
export CONFIRM_PROMPT='ao: proceed\? \[y/N\] '
out=$(qemu_py "$img" diskboot "$script") || true
for f in "$passf" "$userpassf"; do
	if printf '%s\n' "$out" | grep -qF -f "$f" || grep -qaF -f "$f" "$ROOT/out/test/serial.log"; then
		bad "no password is in the output of the boot"
		exit 1
	fi
done
echo "$out"

# --- 2. what it showed. ---
S="/home/$DEFAULT_USER/.local/share/$PRODUCT_ID/sandboxes"
bin="/home/$DEFAULT_USER/.local/share/$PRODUCT_ID/export/bin"
user=$(part USER)
check "the script of the boot ran to its end, as the ordinary user" sh -c '[ "$1" = 0 ] && [ "$2" != 0 ]' sh \
	"$(printf '%s\n' "$out" | sed -n 's/^SYNCED=//p')" "$(printf '%s\n' "$user" | sed -n 3p)"
check "it says what it protects from and what not, and with nobody to ask does nothing" all "$(part NOBODY)" "NOBODY-RC=2" \
	"ao: route sandbox: jq" "ao: that protects your files from a program that is curious or goes wrong; not from one that attacks the kernel, which it shares with the system"
check "nothing is there after it" all "$out" "NOTHING: 0"
check "Done-check: as the ordinary user, ao --sandbox jq makes $S/jq, without root" all "$out" "ADD-RC=0" "OWNER: $DEFAULT_USER 0"
check "Done-check: apk --root $S/jq info -e jq succeeds; the system itself has no jq" all "$out" "ROOT-HAS-RC=0" "SYSTEM-HAS-RC=1"
check "Done-check: the program runs through bwrap, by its name" all "$out" "WHICH: $bin/jq" "42" "JQ-RC=0" "FIRST-PROCESS: bwrap"
size=$(printf '%s\n' "$out" | sed -n 's/^SIZE: //p')
check "Done-check: its size is measured (du -sm): $size" sh -c 'case $1 in [1-9]*" MiB, "[1-9]*" packages") ;; *) exit 1 ;; esac' sh "$size"
check "the exit status is the program's" all "$out" "EXIT-RC=7"
check "a program in the sandbox cannot read a file of the real home, by path, by /proc or as an argument" all "$out" "SECRET-OUTSIDE: a file of the home" "SECRET-INSIDE: []" "FILE-ARG: []"
check "it cannot see the broker's socket, which the system has" all "$out" "SOCKET-OUTSIDE: yes" "SOCKET-INSIDE: end "
check "it has a home and an account name of its own, and nothing of the environment of the session" all "$out" "HOME-INSIDE: /home/user user 0 " "ENV-INSIDE: 0"
check "it does not see the processes of the system" sh -c 'n=$(printf "%s\n" "$1" | sed -n "s/^PROCESSES: \([0-9]*\) of many\$/\1/p"); [ "${n:-99}" -le 5 ]' sh "$out"
check "it cannot change its own root, and what it writes in its home stays" all "$out" "WRITES: none in the root kept " "HOME-FILE: kept"
check "it cannot become root in there, nor make a namespace of its own" all "$out" "ROOT-INSIDE: no"
check "it has no network, not even this machine's own services; with --net it has" all "$out" "NET-OFF: 0" "NET-ON: -----BEGIN PUBLIC KEY-----"
check "a package from a repository whose key the system does not trust is refused, and nothing is left" sh -c \
	'printf "%s\n" "$1" | grep -qi "untrusted" && printf "%s\n" "$1" | grep -qx "UNTRUSTED-RC=1" && printf "%s\n" "$2" | grep -qx "UNTRUSTED-LEFT: 0"' sh "$(part UNTRUSTED)" "$out"
check "with that key among the system's the same package is installed and runs" all "$out" "KEY-RC=0" "TRUSTED-RC=0" "TOOL: one two  words" "TOOL-RC=0"
check "its install script ran in a sandbox too: no network, no file of the home, no /run/os" all "$out" "SCRIPT-NET: no" "SCRIPT-INTERFACES: 0" "SCRIPT-SEES: 0 0"
check "an install script that leaves its chroot and puts a link in the place of the new root gets nothing: the link is seen, and nothing is left" all "$out" \
	"ao --sandbox: a script of t059-swap, or of what it needs, put something else in the place of its root; nothing was installed" "SWAP-RC=1" "SWAP-LEFT: 127 0"
check "a link is not run as a sandbox" all "$out" "LINK-RC=127" "ao --sandbox: $S/t059-link is not a directory"
check "a package that is not the one of the signed index is refused, and nothing is left" all "$out" "CHANGED-RC=1" "CHANGED-LEFT: 0"
check "an update that is killed in the middle leaves the sandbox as it was, and it runs" all "$out" "KILLED: in the middle the same root [1]"
check "the same request again is the update: a new root, the same home" all "$out" "AGAIN-RC=0" "AGAIN: a new root kept nothing else" \
	'{"ok":true,"verb":"sandbox","route":"sandbox","package":"jq","made":false,"net":false,"commands":["jq"],"taken":[]}'
check "ao --sandbox --rm removes the root, the home and the command" all "$out" "RM-RC=0" "RM-LEFT: 0"
check "a file of somebody else in the place of a command stays, and is named" all "$(part TAKEN)" "TAKEN-RC=0" \
	"ao: $bin/jq is somebody else's and stays as it is; the one in the sandbox: ao --sandbox --run jq jq"
check "the program runs with --run then; the removal leaves that file too" all "$out" "MINE: my own" "[2]" "MINE-AFTER: my own"
check "without the sandbox --run says how to make it, with exit status 127; root gets none" all "$out" "GONE-RC=127" "ROOT-RC=1" \
	"ao --sandbox: the sandbox jq is not there: ao --sandbox jq makes it"
before=$(printf '%s\n' "$out" | sed -n 's/^SYSTEM-BEFORE: //p'); after=$(printf '%s\n' "$out" | sed -n 's/^SYSTEM-AFTER: //p')
check "the packages of the system and /etc are as they were" [ "${before:-none}" = "$after" ]

[ "$fail" -eq 0 ] || { echo "sandbox.sh: FAILED" >&2; exit 1; }
echo "sandbox.sh: all checks passed"
