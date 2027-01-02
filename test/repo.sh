#!/bin/sh
# T05.8 end-to-end: `rang repo` on an installed disk (D05.7), as the ordinary user: a vendor's
# apt repository, added to the box `deb` and to nothing else.
#
# The vendor is made here: two signing keys (gpg, thrown away with the test), a package, and
# the repository's index signed with either key. In the guest `nc` serves it on 127.0.0.1,
# which a box of distrobox shares with the system. One boot, with a network interface: the box
# itself is made from docker.io (through the mirror mirror.gcr.io first, F184) and
# deb.debian.org, as in test/boxes.sh.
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
img="$ROOT/out/test/repo-disk.img"
passf="$ROOT/out/test/repo.pass"
userpassf="$ROOT/out/test/repo.userpass"
fix=$(mktemp -d)
cleanup() {
	for i in 1 2; do gpgconf --homedir "$fix/gpg$i" --kill all 2>/dev/null || true; done
	rm -rf "$fix" "$img" "$passf" "$userpassf"
}
trap cleanup EXIT
rm -rf "$img" "$passf" "$userpassf"

# --- 0. the vendor: the package t058-tool, and an index signed with key 1 and with key 2. ---
(
	cd "$fix"
	mkdir -p gpg1 gpg2 control data/usr/bin www/dists/stable/main/binary-amd64
	chmod 700 gpg1 gpg2
	printf 'Package: t058-tool\nVersion: 1.0\nArchitecture: all\nMaintainer: Test <noreply@example.invalid>\nDescription: a test\n' > control/control
	printf '#!/bin/sh\n. /etc/os-release\necho "TOOL: $ID $*"\n' > data/usr/bin/t058-tool
	chmod 755 data/usr/bin/t058-tool
	echo 2.0 > debian-binary
	tar --owner=0 --group=0 -C control -czf control.tar.gz ./control
	tar --owner=0 --group=0 -C data -czf data.tar.gz ./usr
	ar rc www/tool.deb debian-binary control.tar.gz data.tar.gz
	sum() { sha256sum "$1" | cut -d' ' -f1; }
	index=www/dists/stable/main/binary-amd64/Packages
	{ cat control/control; printf 'Filename: tool.deb\nSize: %s\nSHA256: %s\n' "$(stat -c %s www/tool.deb)" "$(sum www/tool.deb)"; } > "$index"
	{
		printf 'Suite: stable\nCodename: stable\nArchitectures: amd64\nComponents: main\n'
		LC_ALL=C date -u '+Date: %a, %d %b %Y %H:%M:%S UTC'
		printf 'SHA256:\n %s %s main/binary-amd64/Packages\n' "$(sum "$index")" "$(stat -c %s "$index")"
	} > Release
	for i in 1 2; do
		gpg --homedir "gpg$i" --batch --quiet --passphrase '' --quick-gen-key "Vendor key $i" ed25519 sign never
		gpg --homedir "gpg$i" --batch --quiet --armor --export > "www/key$i.asc"
		gpg --homedir "gpg$i" --batch --quiet --clearsign -o "www/InRelease.$i" Release
		gpg --homedir "gpg$i" --batch --quiet --with-colons --list-keys | sed -n 's/^fpr:*\([0-9A-F]*\):$/\1/p' > "fpr$i"
	done
	tar -czf www.tar.gz www
) >"$ROOT/out/test/repo-vendor.log" 2>&1 || { bad "the vendor's repository is made (gpg, ar, tar)"; cat "$ROOT/out/test/repo-vendor.log"; exit 1; }
fpr1=$(cat "$fix/fpr1") fpr2=$(cat "$fix/fpr2")
# grouped <fingerprint>: as rang repo prints it.
grouped() { echo "$1" | sed 's/..../& /g; s/ $//'; }
www64=$(base64 -w0 < "$fix/www.tar.gz")

export CMD_TIMEOUT=${CMD_TIMEOUT:-900}
step=$((CMD_TIMEOUT / 3)) # seconds for one step in the guest: more than the longest, a new box
script=$(cat <<'GUEST'
T="timeout @STEP@"
# F184: Docker Hub refuses pulls without a login after a few runs in an hour. The test
# account's podman asks a mirror first; the image name stays docker.io's.
mkdir -p "$HOME/.config/containers"
cat > "$HOME/.config/containers/registries.conf" <<'REG'
[[registry]]
location = "docker.io"
[[registry.mirror]]
location = "mirror.gcr.io"
REG
conf=$HOME/.config/@ID@/deb-repos
log=$HOME/.local/state/@ID@/software.log
# etc <TAG>: the state of the /etc repository, as root sees it.
etc() { echo "$1: $(doas sh -c 'HOME=/root git -C /etc rev-parse HEAD; HOME=/root git -C /etc status --porcelain' | sha256sum)"; }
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
nc -lk -s 127.0.0.1 -p 8058 -e sh "$HOME/w/http.sh" </dev/null >/dev/null 2>&1 &
nc=$!
# signed <key>: the vendor signs with that key from now on.
signed() { cp "www/InRelease.$1" www/dists/stable/InRelease; }
signed 1
url=http://127.0.0.1:8058
echo "WHOAMI: $(id -un)"
etc ETC-BEFORE

# Nobody to ask: the key is shown, and nothing is there after it.
echo "BEGIN NOBODY"; rang repo add vscode $url stable main --key www/key1.asc </dev/null; echo "NOBODY-RC=$?"; echo "END NOBODY"
rang repo add vscode $url stable main --key www/key1.asc --yes; echo "YES-RC=$?"
rang repo add vscode $url stable main --key www/key1.asc --fingerprint @FPR2@; echo "OTHER-RC=$?"
rang repo add vscode $url "stable
Trusted: yes" main --key www/key1.asc --fingerprint @FPR1@; echo "LINE-RC=$?"
rang repo add vscode $url stable main --key http://127.0.0.1:8058/key1.asc --fingerprint @FPR1@; echo "HTTP-RC=$?"
rang repo add vscode $url stable main --key http.sh --fingerprint @FPR1@; echo "NOKEY-RC=$?"
echo "NOTHING: $(ls "$conf" "$log" 2>/dev/null | wc -l)"

# Done-check: typed at the terminal, which asks. There is no box yet; the one that is made then
# has the repository, and `ao --deb` finds its package by name.
rang repo add vscode $url stable main --key www/key1.asc; echo "ADD-RC=$?"
$T ao --deb --yes t058-tool; echo "DEB-RC=$?"
$T t058-tool first </dev/null; echo "TOOL-RC=$?"
rang repo list
echo "JSON: $(rang repo list --json)"

# In this box only, and for this repository only.
etc ETC-AFTER
echo "ETC-NAMES-IT: $(doas grep -rl 127.0.0.1:8058 /etc 2>/dev/null | wc -l)"
echo "NEW-CONTAINER: $($T podman run --rm docker.io/library/debian:trixie sh -c 'ls /etc/apt/sources.list.d /etc/apt/keyrings | grep -c rang')"
# up: what a person types in the box.
up() { $T podman exec --user root deb apt update 2>&1; echo "$1=$?"; }
up UPDATE-RC
# The same vendor under another name, for which nobody approved a key.
podman exec --user root deb sh -c "printf 'Types: deb\nURIs: http://localhost:8058\nSuites: stable\nComponents: main\n' > /etc/apt/sources.list.d/own.sources"
up OWN-RC
podman exec --user root deb rm /etc/apt/sources.list.d/own.sources

# Done-check: the vendor signs with another key.
signed 2
echo "BEGIN CHANGED"; up CHANGED-RC; echo "END CHANGED"
rang repo add vscode --key www/key1.asc --fingerprint @FPR1@; echo "OLD-RC=$?"
echo "BEGIN AGAIN"; rang repo add vscode --key www/key2.asc </dev/null; echo "AGAIN-NOBODY-RC=$?"; echo "END AGAIN"
up STILL-RC
rang repo add vscode --key www/key2.asc; echo "AGAIN-RC=$?"
up APPROVED-RC

# Done-check: somebody puts another key file in the place of the approved one.
cp www/key1.asc "$conf/vscode.gpg"
echo "BEGIN REPLACED"; up REPLACED-RC; ao --deb --yes hello; echo "REPLACED-DEB-RC=$?"; echo "END REPLACED"
# Another repository can be added meanwhile, and an update still fails for the first one.
echo "BEGIN SECOND"; rang repo add second http://localhost:8058 stable main --key www/key2.asc --fingerprint @FPR2@; echo "SECOND-RC=$?"; up SECOND-UP-RC; echo "END SECOND"
rang repo add vscode --key www/key2.asc --fingerprint "@GROUPED2@"; echo "MEND-RC=$?"
up MENDED-RC
rang repo rm second --yes; echo "SECOND-RM-RC=$?"

# Gone: what was installed stays, and is named.
echo "BEGIN RM"; rang repo rm vscode </dev/null; echo "RM-NOBODY-RC=$?"; echo "END RM"
rang repo rm vscode; echo "RM-RC=$?"
t058-tool last </dev/null; echo "TOOL2-RC=$?"
up GONE-RC
echo "LEFT: $(ls "$conf" | wc -l) $(podman exec deb sh -c 'ls /etc/apt /etc/apt/*.d /etc/apt/keyrings | grep -c rang')"
echo "BEGIN LOG"; cat "$log"; echo "END LOG"
echo "LOG-MODE: $(stat -c '%a %U' "$log")"
kill $nc
GUEST
)
script=$(printf '%s\nsync; echo "SYNCED=$?"' "$script" | sed -e "s|@ID@|$PRODUCT_ID|g" -e "s|@WWW@|$www64|" -e "s|@STEP@|$step|" -e "s|@FPR1@|$fpr1|g" -e "s|@FPR2@|$fpr2|g" -e "s|@GROUPED2@|$(grouped "$fpr2")|")

# --- 1. a fresh install, and the one boot. ---
rc=0
build=$(DOAS=1 SIZE_MIB=5120 USERPASS_OUT="$userpassf" "$TESTDIR/mkinstalled.sh" "$img" "$passf" 2>&1) || rc=$?
echo "$build"
if [ "$rc" -eq 0 ] && all "$build" "mkinstalled: done" && [ -s "$passf" ] && [ -s "$userpassf" ]; then
	ok "a fresh disk is installed through the installer"
else
	bad "a fresh disk is installed through the installer (packages from the package mirror)"
	echo "repo.sh: no installed disk, nothing to test" >&2
	exit 1
fi
export PASSPHRASE_FILE=$passf LOGIN_USER=$DEFAULT_USER LOGIN_PASS_FILE=$userpassf NET=1
export CONFIRM_PROMPT='rang repo: proceed\? \[y/N\] '
out=$(qemu_py "$img" diskboot "$script") || true
if printf '%s\n' "$out" | grep -qi toomanyrequests; then
	bad "the registry did not refuse the pull (F184: Docker Hub rate limit, the mirror was not used)"
fi
for f in "$passf" "$userpassf"; do
	if printf '%s\n' "$out" | grep -qF -f "$f" || grep -qaF -f "$f" "$ROOT/out/test/serial.log"; then
		bad "no password is in the output of the boot"
		exit 1
	fi
done
echo "$out"

# --- 2. what it showed. ---
conf="/home/$DEFAULT_USER/.config/$PRODUCT_ID/deb-repos"
again="rang repo add vscode --key <file|https-url> shows a key and asks"
notsame="rang repo: vscode is not in the box as $conf has it: $again"
notapproved="$conf/vscode.gpg is not the key that was approved for the repository vscode: $again"
check "the script of the boot ran to its end, as the ordinary user" all "$out" "SYNCED=0" "WHOAMI: $DEFAULT_USER"
check "Done-check: rang repo add shows the fingerprint gpg gives the key, the name in it and what the repository may do" all "$(part NOBODY)" \
	"rang repo: key: $(grouped "$fpr1")" "rang repo:      it calls itself: Vendor key 1" "rang repo: vscode for the box deb: deb http://127.0.0.1:8058 stable main" \
	"rang repo: it can install and replace every package of that box, and what is installed there can read and change every file in your home. The system itself does not get it"
check "Done-check: with nobody to ask, with --yes and with another fingerprint nothing is added" all "$out" "NOBODY-RC=2" "YES-RC=2" "OTHER-RC=1" "NOTHING: 0"
check "a suite with a second line, a key over plain http and a file that is no key are refused" all "$out" "LINE-RC=1" "HTTP-RC=1" "NOKEY-RC=1"
check "Done-check: it is added, with exit status 0" all "$out" "ADD-RC=0"
# The guest's terminal does not echo the answer, so what comes next is on the line of the question.
check "Done-check: the terminal was asked before" has "$(printf '%s' "$out" | tr '\r\n' '  ' | sed 's/\[y\/N\] y  */[y\/N] /g')" \
	"rang repo: proceed? [y/N] rang repo: vscode is there, and is tried when ao --deb makes the box"
check "a box that is made then has the repository: ao --deb finds its package by name" all "$out" "DEB-RC=0" "TOOL: debian first" "TOOL-RC=0" "UPDATE-RC=0"
check "rang repo list names it and its key" all "$out" "vscode  deb http://127.0.0.1:8058 stable main" "  key $(grouped "$fpr1")" \
	"JSON: [{\"name\":\"vscode\",\"url\":\"http://127.0.0.1:8058\",\"suite\":\"stable\",\"components\":[\"main\"],\"arch\":null,\"keys\":[\"$fpr1\"],\"error\":null}]"
before=$(printf '%s\n' "$out" | sed -n 's/^ETC-BEFORE: //p'); after=$(printf '%s\n' "$out" | sed -n 's/^ETC-AFTER: //p')
check "Done-check: it is in the box deb only: no file of /etc has it, nor has a new container of the same image" all "$out" "ETC-NAMES-IT: 0" "NEW-CONTAINER: 0"
check "/etc is as it was before: the same commit, the same files" [ "${before:-none}" = "$after" ]
check "the key is trusted for this repository only: apt refuses another one that is signed with it" all "$out" "OWN-RC=100"
check "Done-check: a new key of the vendor makes apt update in the box fail, and it says what to do" all "$(part CHANGED)" "CHANGED-RC=100" \
	"rang repo: apt cannot verify a repository (above). If it misses a key, the vendor has a new one, or somebody else signs in its place. Look the fingerprint up at the vendor, then: rang repo add <name> --key <file|https-url> shows a key and asks (repositories: vscode)"
check "the key that is out of use is refused, and changes nothing" all "$out" "OLD-RC=1" "rang repo: the box cannot use the repository (apt says why above); everything is as it was"
check "Done-check: a new key is shown beside the approved one, and until somebody approves it apt update fails" all "$out" "AGAIN-NOBODY-RC=2" "STILL-RC=100" \
	"rang repo: key: $(grouped "$fpr2")" "rang repo: THE KEY CHANGES; approved until now: $(grouped "$fpr1")"
check "Done-check: approved on the terminal, apt update works again" all "$out" "AGAIN-RC=0" "APPROVED-RC=0"
check "Done-check: with another key file in place of the approved one apt update in the box fails and says so" all "$(part REPLACED)" "REPLACED-RC=100" \
	"$notsame"
check "ao --deb refuses then too" all "$(part REPLACED)" "REPLACED-DEB-RC=1" \
	"ao --deb: $notapproved; nothing was changed"
check "another repository can be added then, the first one is named, and still nothing is quiet about it" all "$(part SECOND)" "SECOND-RC=0" "SECOND-UP-RC=100" \
	"rang repo: another one is not in order, and is left as it is: $notapproved" "$notsame"
check "approved again, by its fingerprint: both work" all "$out" "MEND-RC=0" "MENDED-RC=0" "SECOND-RM-RC=0"
check "rang repo rm names what was installed from it, and does nothing without an answer" all "$(part RM)" "RM-NOBODY-RC=2" \
	"rang repo: stays: what was installed from it, without updates from now on: t058-tool"
check "removed: the package stays, the box and the configuration have nothing of it left" all "$out" "RM-RC=0" "TOOL: debian last" "TOOL2-RC=0" "GONE-RC=0" "LEFT: 0 0"
check "Done-check: software.log has one line per action, and none for what was refused" sh -c \
	'[ "$(printf "%s\n" "$1" | sed -n "s/^{\"ts\":\"[0-9TZ:-]*\",\"action\":\"\([a-z-]*\)\",\"name\":\"\([a-z]*\)\",.*}\$/\1 \2/p" | tr "\n" " ")" = "repo-add vscode repo-key vscode repo-add second repo-add vscode repo-rm second repo-rm vscode " ] && [ "$(printf "%s\n" "$1" | wc -l)" = 8 ]' sh "$(part LOG)"
check "the log is the account's own" all "$out" "LOG-MODE: 600 $DEFAULT_USER"

[ "$fail" -eq 0 ] || { echo "repo.sh: FAILED" >&2; exit 1; }
echo "repo.sh: all checks passed"
