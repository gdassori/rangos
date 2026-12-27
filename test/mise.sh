#!/bin/sh
# T05.7 end-to-end: `ao mise` on an installed disk (D05.4), as the ordinary user.
#
#   1. test/mkinstalled.sh builds a disk through `installer run` (DOAS=1: plus a test-only
#      doas rule, so that the logged-in user can look at what only root can read);
#   2. boot 1, with a network interface: what the installer left for mise (the settings in
#      /etc/profile.d/mise.sh as the login shell has them, the two libraries of the base
#      set, no mise, no node, no compiler), the requests `ao mise` must refuse, what the
#      mise it starts gets from a caller without the login profile (a stand-in), then
#      `ao mise` typed at the terminal (qemu.py answers its question), `mise use -g node@22`
#      and `node --version`; where the data is, what the node binary is linked against,
#      the word mise after a flag (`ao --yes mise`: the same route, never the package of
#      that name) and where a package name is expected (`ao add mise`: refused), and the
#      state of /etc;
#   3. boot 2, the same disk with no network interface (the reboot): node still answers,
#      from the same file, and nothing can have been downloaded.
#
# Hosts the guest contacts, and the step that contacts each (a failure names both):
#   github.com (and the storage host it redirects a release file to)    `ao mise`
#   mise-versions.jdx.dev (the list of node versions)                    `mise use -g node@22`
#   unofficial-builds.nodejs.org (the prebuilt node for musl, its sums)  `mise use -g node@22`
#   mise.jdx.dev (mise looks for a newer release of itself, once a day)  any mise command
# The hosts are printed as they were seen, not assumed: the one github.com redirects to
# (ASSET-HOSTS) and every host mise asked, from its own log of each of its runs here
# (MISE-HOSTS). The build of the disk asks the package mirror, as in every test with an
# installed disk. Every step that uses the network has a time limit of its own.
#
# The Done-check of T05.7 is checked clause by clause; those lines start "Done-check".
# Its second clause is checked as D05.4 has it since ruling 1.24 (plan/design/04-storage.md,
# D04.7 superseded): the installed system has one root filesystem, no /data and no bind
# mount, and mise's data is at its own default place in the home.
#
# Secrets (F30) are only ever in mode-600 files under out/test; exit codes and values
# inside the guest are printed as distinct tags, each on its own line, and matched as whole
# lines (F29), as in test/ao.sh.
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
# has <text> <substring>; line <text> <whole line>; rline <text> <ERE for a whole line>
has() { case "$1" in *"$2"*) return 0 ;; *) return 1 ;; esac; }
line() { printf '%s\n' "$1" | grep -qxF -- "$2"; }
rline() { printf '%s\n' "$1" | grep -qxE -- "$2"; }
# all <text> <whole line>...: every one of the lines is there.
all() { a_text=$1; shift; for a_line in "$@"; do line "$a_text" "$a_line" || return 1; done; }
# rhas <text> <ERE>: some line has a match (what follows ao's question is on the question's
# own line: the terminal does not echo the answer).
rhas() { printf '%s\n' "$1" | grep -qE -- "$2"; }
# value <text> <TAG>: what follows "<TAG>: " on the last such line.
value() { printf '%s\n' "$1" | sed -n "s/^$2: //p" | tail -n1; }

# The release `ao mise` installs: read from the source, never repeated here.
MISE_VERSION=$(sed -n 's/^pub const VERSION: &str = "\([0-9.]*\)";$/\1/p' "$ROOT/cli/src/mise.rs")
case "$MISE_VERSION" in
	"" | *[!0-9.]*) echo "mise.sh: no VERSION in cli/src/mise.rs" >&2; exit 1 ;;
esac
ARCHIVE=mise-v$MISE_VERSION-linux-x64-musl.tar.gz
# What ao says where the word mise stands for a package name: read from the source too.
NOT_A_PACKAGE=$(sed -n 's/^pub const NOT_A_PACKAGE: &str = "\(.*\)";$/\1/p' "$ROOT/cli/src/mise.rs")
[ -n "$NOT_A_PACKAGE" ] || { echo "mise.sh: no NOT_A_PACKAGE in cli/src/mise.rs" >&2; exit 1; }
# The two libraries the base set names for mise's toolchains may take this much (the
# Done-check: 3 MiB). They are installed with or without that: binutils depends on both.
CORE_LIMIT=$((3 * 1024 * 1024))
# Time limits, in seconds: of `ao mise` (two downloads from github.com, some 80 MiB), of
# `mise use -g node@22` (some 30 MiB), and of a whole boot.
AO_MISE_LIMIT=420
MISE_USE_LIMIT=600
BOOT_LIMIT=1500

mkdir -p "$ROOT/out/test"
img="$ROOT/out/test/mise-disk.img"
passf="$ROOT/out/test/mise.pass"
userpassf="$ROOT/out/test/mise.userpass"
patterns="$ROOT/out/test/mise.patterns"
cleanup() { rm -f "$img" "$passf" "$userpassf" "$patterns"; }
trap cleanup EXIT
cleanup

# scan <captured output>: neither it nor the serial log of the run that produced it may
# contain a generated secret, plain or in base64 (the form qemu.py copies files in).
leaked=0
scan() {
	[ -s "$patterns" ] || return 0
	if printf '%s\n' "$1" | grep -qF -f "$patterns"; then leaked=1; fi
	if [ -f "$ROOT/out/test/serial.log" ] && grep -qaF -f "$patterns" "$ROOT/out/test/serial.log"; then
		leaked=1
	fi
}

# --- 1. a fresh install, through the installer. 3 GiB: mise is some 210 MiB, its archive
# some 80 MiB next to it while it is installed, node some 200 MiB (the image file is
# sparse). ---
set +e
build=$(DOAS=1 SIZE_MIB=3072 USERPASS_OUT="$userpassf" "$TESTDIR/mkinstalled.sh" "$img" "$passf" 2>&1)
build_rc=$?
set -e
if [ -s "$passf" ] && [ -s "$userpassf" ]; then
	(
		umask 077
		for f in "$passf" "$userpassf"; do
			cat "$f"; echo
			base64 -w0 < "$f"; echo
		done > "$patterns"
	)
fi
scan "$build"
echo "$build"
if [ "$build_rc" -eq 0 ] && line "$build" "mkinstalled: done" && [ -s "$img" ] && [ -s "$patterns" ]; then
	ok "a fresh disk is installed through the installer"
else
	bad "a fresh disk is installed through the installer (packages from the package mirror)"
	echo "mise.sh: no installed disk, nothing to test" >&2
	exit 1
fi

export PASSPHRASE_FILE=$passf
export LOGIN_USER=$DEFAULT_USER
export LOGIN_PASS_FILE=$userpassf

# guest <script>: the script with its placeholders filled in, after the helpers every boot
# uses. state <TAG> prints, as root, what only root can read of the /etc repository, one
# "<TAG>-..." line each. Root reads its script from the here-document; doas reads the
# password from the tty, where qemu.py types it. Every script ends with a sync: the machine
# is switched off, not shut down, when the script has finished.
guest() {
	{
		cat <<'HELPERS'
state() {
	doas sh -s "$1" <<'ROOTSH'
t=$1
export HOME=/root GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
echo "$t-COMMITS: $(git -C /etc rev-list --count HEAD)"
echo "$t-HEAD: $(git -C /etc rev-parse HEAD)"
git -C /etc status --porcelain --untracked-files=all | sed "s/^/$t-STATUS: /"
echo "$t-STATUS-LINES: $(git -C /etc status --porcelain --untracked-files=all | wc -l)"
echo "$t-ETC-MISE: [$(find /etc \( -name mise -o -name 'mise[.-]*' -o -name '.mise*' \) | sort | tr '\n' ' ')]"
echo "$t-WORLD-MISE: $(grep -c mise /etc/apk/world)"
ROOTSH
	echo "$1-STATE-RC=$?"
}
# present <TAG> <package>: "<TAG>: [<what apk info -e prints>] rc=<its status>".
present() { p_out=$(apk info -e "$2" 2>/dev/null); echo "$1: [$p_out] rc=$?"; }
# programs <TAG>: which of the programs a build from source needs are on the PATH.
programs() {
	p_found=
	for p in gcc cc g++ c++ clang make cmake ninja python3; do
		if command -v "$p" >/dev/null 2>&1; then p_found="$p_found$p "; fi
	done
	echo "$1: [$p_found]"
}
# clean: a program's output without colour sequences, the query part of an address, and
# any byte that is not printable ASCII.
clean() { sed -e 's/\x1b\[[0-9;?]*[A-Za-z]//g' -e 's/?[^ ]*//g' | tr -cd '\t\n -~'; }
# m <arguments>: mise, with a time limit and its log of what it asked which host kept.
m() { MISE_LOG_HTTP=1 timeout 60 mise "$@" 2>>/tmp/mise-http.log; }
# where_is <TAG> <path>: the filesystem <path> is on, as the kernel's mount table has it.
where_is() { echo "$1: $(df -P "$2" 2>/dev/null | awk 'NR == 2 {print $1 " on " $6}')"; }
HELPERS
		printf '%s\n' "$1"
		echo 'sync; echo "SYNCED=$?"'
	} | sed -e "s|@ID@|$PRODUCT_ID|g" -e "s|@USER@|$DEFAULT_USER|g" -e "s|@VERSION@|$MISE_VERSION|g" \
		-e "s|@ARCHIVE@|$ARCHIVE|g" -e "s|@AO_MISE_LIMIT@|$AO_MISE_LIMIT|g" -e "s|@MISE_USE_LIMIT@|$MISE_USE_LIMIT|g"
}

# boot <script>: boots the installed disk alone, logs in as the user, runs the script.
# Sets $out and $rc.
boot() {
	set +e
	out=$(qemu_py "$img" diskboot "$(guest "$1")")
	rc=$?
	set -e
	scan "$out"
	echo "$out"
}

# --- 2. boot 1, with a network interface. ---
script1=$(cat <<'GUEST'
echo "WHOAMI: $(id -un) $(id -u)"
echo "SHELL-OF-USER: $(awk -F: -v u="$(id -un)" '$1 == u {print $7}' /etc/passwd)"
# The installed system's own networking service, nothing done by hand here.
i=0
until ip -4 addr show eth0 2>/dev/null | grep -q 'inet ' || [ "$i" -ge 30 ]; do i=$((i + 1)); sleep 1; done
echo "NET-ADDR: [$(ip -4 addr show eth0 2>/dev/null | awk '/inet / {print $2}')]"
echo "INFO os-release ID of the installed system: $(. /etc/os-release; echo "$ID")"

# What the installer left, before anything else is done.
state BASE
doas sh -s <<'ROOTSH'
export HOME=/root GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
if git -C /etc ls-files --error-unmatch profile.d/mise.sh >/dev/null 2>&1; then echo "PROFILE-TRACKED=yes"; else echo "PROFILE-TRACKED=no"; fi
echo "PROFILE-IN-INSTALL-COMMIT: $(git -C /etc log --format=%s -- profile.d/mise.sh | wc -l) commit(s), the first of $(git -C /etc rev-list --count HEAD)"
echo "PROFILE-FILE: $(stat -c '%a %U:%G' /etc/profile.d/mise.sh)"
# Everything named mise, mise.* or mise-* on the whole root filesystem: the settings file,
# and the part of the commands database (T05.6) that says which commands come with a
# toolchain, which is text. What that one is, is printed after the list.
echo "ROOT-MISE-FILES: [$(find / -xdev \( -name mise -o -name 'mise[.-]*' -o -name '.mise*' \) 2>/dev/null | sort | tr '\n' ' ')]"
echo "COMMANDS-FILE: $(stat -c '%a %U:%G %F' /usr/share/@ID@/commands/mise.cmd 2>&1) $(sha256sum < /usr/share/@ID@/commands/mise.cmd | cut -d' ' -f1)"
# From here on the test's own files in /etc are a commit of their own, so that "clean"
# below means exactly that: git status prints nothing.
git -C /etc add -A && git -C /etc commit -q -m 'test: scaffolding'; echo "SCAFFOLD-RC=$?"
ROOTSH
state CLEAN

# The settings, as this login shell has them from /etc/profile.d/mise.sh.
echo "ENV-ALL-COMPILE: [${MISE_ALL_COMPILE-unset}]"
echo "ENV-NODE-COMPILE: [${MISE_NODE_COMPILE-unset}]"
echo "ENV-OTHER-COMPILE: [${MISE_PYTHON_COMPILE-unset}] [${MISE_RUBY_COMPILE-unset}] [${MISE_ERLANG_COMPILE-unset}]"
echo "ENV-NPM-SHIM: [${MISE_NODE_NPM_SHIM-unset}]"
echo "ENV-PATH: $PATH"
echo "PROFILE-SETS: $(grep -cx 'export MISE_ALL_COMPILE=false' /etc/profile.d/mise.sh) $(grep -cx 'export MISE_NODE_COMPILE=false' /etc/profile.d/mise.sh) $(grep -cxE 'export MISE_(PYTHON|RUBY|ERLANG)_COMPILE=false' /etc/profile.d/mise.sh)"
programs BASE-PROGRAMS
present BASE-LIBSTDCXX libstdc++
present BASE-LIBGCC libgcc
present BASE-MISE-PACKAGE mise
# What the two libraries take on the installed root: the bytes of their files.
core=0
for f in $(apk info -qL libstdc++ libgcc 2>/dev/null); do
	if [ -f "/$f" ] && [ ! -L "/$f" ]; then core=$((core + $(stat -c %s "/$f"))); fi
done
echo "CORE-ADDED-BYTES: $core"
echo "CORE-ADDED-FILES: [$(apk info -qL libstdc++ libgcc 2>/dev/null | grep -c .)]"
echo "INFO apk: $(apk info -s libstdc++ libgcc 2>/dev/null | tr '\n' ' ')"
echo "INFO apk: $(apk info -r libstdc++ libgcc 2>/dev/null | tr '\n' ' ')"
echo "INFO installed packages: $(apk info 2>/dev/null | wc -l)"
echo "BASE-MISE: [$(command -v mise)]"
echo "BASE-NODE: [$(command -v node)]"
echo "BASE-HOME-LOCAL: [$(ls -A "$HOME/.local" 2>/dev/null | tr '\n' ' ')]"
where_is BASE-ROOT /
echo "INFO root filesystem before: $(df -Pm / | awk 'NR == 2 {print $3 " MiB used, " $4 " MiB free"}')"

# Requests that must be refused, and change nothing.
ao mise </dev/null; echo "NOYES-RC=$?"
ao mise 'node;id' --yes; echo "INJECT1-RC=$?"
ao mise --yes -- --global; echo "INJECT2-RC=$?"
ao mise --yes '$(touch /tmp/mise-injected)'; echo "INJECT3-RC=$?"
if [ -e /tmp/mise-injected ]; then echo INJECTED=yes; else echo INJECTED=no; fi
doas ao mise --yes; echo "AS-ROOT-RC=$?"
echo "REFUSED-LOCAL: [$(ls -A "$HOME/.local" 2>/dev/null | tr '\n' ' ')]"
doas sh -c 'echo "REFUSED-ROOT-LOCAL: [$(ls -A /root/.local 2>/dev/null | tr "\n" " ")]"'

# `ao mise <tool>` from an environment that has read no login profile: HOME and PATH and
# nothing else. The home is one made here, whose mise is a stand-in that writes down what it
# was called with and the settings it got; no network, nothing is installed. Then the same
# from a caller that asks for a compile.
stand=$(mktemp -d "$HOME/stand-in.XXXXXX")
mkdir -p "$stand/.local/bin"
cat > "$stand/.local/bin/mise" <<'STANDIN'
#!/bin/sh
[ "$1" != --version ] || { echo "2099.1.1 linux-x64 (a stand-in)"; exit 0; }
{
	for a in "$@"; do printf '<%s>' "$a"; done
	echo " ALL_COMPILE=[${MISE_ALL_COMPILE-unset}] NODE_COMPILE=[${MISE_NODE_COMPILE-unset}] PYTHON_COMPILE=[${MISE_PYTHON_COMPILE-unset}] RUBY_COMPILE=[${MISE_RUBY_COMPILE-unset}] ERLANG_COMPILE=[${MISE_ERLANG_COMPILE-unset}] NODE_NPM_SHIM=[${MISE_NODE_NPM_SHIM-unset}]"
} >> "$HOME/calls"
STANDIN
chmod 755 "$stand/.local/bin/mise"
clean_env="env -i HOME=$stand PATH=/usr/bin:/bin"
echo "NOPROFILE-CALLER: $($clean_env sh -c 'echo "[${MISE_ALL_COMPILE-unset}] [${MISE_NODE_COMPILE-unset}] [${MISE_NODE_NPM_SHIM-unset}]"')"
$clean_env ao mise --yes node@22 python@3.13 </dev/null >/dev/null 2>&1; echo "NOPROFILE-RC=$?"
echo "NOPROFILE-CHILD: $(cat "$stand/calls")"
rm -f "$stand/calls"
$clean_env MISE_ALL_COMPILE=true MISE_NODE_COMPILE=true ao mise --yes node@22 </dev/null >/dev/null 2>&1; echo "ASKS-COMPILE-RC=$?"
echo "ASKS-COMPILE-CHILD: $(cat "$stand/calls")"
rm -f "$stand/calls"
$clean_env MISE_PYTHON_COMPILE=true MISE_RUBY_COMPILE=true MISE_ERLANG_COMPILE=true ao mise --yes python@3.13 </dev/null >/dev/null 2>&1; echo "ASKS-LANGUAGE-RC=$?"
echo "ASKS-LANGUAGE-CHILD: $(cat "$stand/calls")"
rm -rf "$stand"

# Done-check: `ao mise`, typed at the terminal: ao shows the plan and asks.
t0=$(date +%s)
timeout @AO_MISE_LIMIT@ ao mise; echo "MISE-RC=$?"
echo "MISE-SECONDS: $(($(date +%s) - t0))"
echo "MISE-PATH: [$(command -v mise)]"
echo "MISE-FILE: $(stat -c '%a %U:%G' "$HOME/.local/bin/mise" 2>/dev/null)"
echo "MISE-BYTES: $(stat -c %s "$HOME/.local/bin/mise" 2>/dev/null)"
echo "MISE-BIN-DIR: [$(ls -A "$HOME/.local/bin" 2>/dev/null | tr '\n' ' ')]"
echo "MISE-VERSION: $(m --version | head -n1)"
echo "MISE-SETTING-ALL-COMPILE: [$(m settings get all_compile)]"
echo "MISE-SETTING-NODE-COMPILE: [$(m settings get node.compile)]"
echo "MISE-SETTING-OTHER-COMPILE: [$(m settings get python.compile)] [$(m settings get ruby.compile)] [$(m settings get erlang.compile)]"
# The host github.com sends a download of a release file to (the address has a signature:
# only the host is printed).
echo "ASSET-HOSTS: [github.com $(timeout 60 wget -S --spider -T 20 "https://github.com/jdx/mise/releases/download/v@VERSION@/SHASUMS256.txt" 2>&1 | sed -n 's|^ *[Ll]ocation: https\{0,1\}://\([^/]*\)/.*|\1|p' | sort -u | tr '\n' ' ')]"
# Asked again: it is there, nothing is downloaded, nothing is asked.
timeout 60 ao mise </dev/null; echo "AGAIN-RC=$?"
timeout 60 ao mise --json </dev/null 2>/dev/null | sed 's/^/AGAIN-JSON: /'
state MISE

# Done-check: `mise use -g node@22`, with mise's own log of what it asked which host.
t0=$(date +%s)
timeout @MISE_USE_LIMIT@ env MISE_LOG_HTTP=1 mise use -g node@22 >/tmp/mise-use.out 2>&1; echo "USE-RC=$?"
echo "USE-SECONDS: $(($(date +%s) - t0))"
clean < /tmp/mise-use.out | tail -n 60 | sed 's/^/USE| /'
echo "USE-ARCHIVE: [$(clean < /tmp/mise-use.out | grep -oE 'https://[^ ]*/node-v22\.[0-9.]+-linux-x64-musl\.tar\.[a-z]+' | sort -u | tr '\n' ' ')]"
echo "USE-SOURCE-ARCHIVES: $(clean < /tmp/mise-use.out | grep -cE '/node-v[0-9.]+\.tar\.[a-z]+')"
echo "USE-CONFIG: [$(tr '\n' ' ' < "$HOME/.config/mise/config.toml" 2>/dev/null)]"

# Done-check: `node --version`.
echo "NODE-PATH: [$(command -v node)]"
echo "NODE-VERSION: $(timeout 60 node --version 2>&1 | tail -n1)"
timeout 60 node --version >/dev/null 2>&1; echo "NODE-RC=$?"
echo "NPM-VERSION: $(timeout 120 npm --version 2>&1 | tail -n1)"
# The program runs, and says which C library it runs on: no glibc version means musl.
echo "NODE-RUNS: $(timeout 60 node -e 'console.log(6 * 7, process.arch, process.platform, String(process.report.getReport().header.glibcVersionRuntime))' 2>&1 | tail -n1)"
where=$(m where node)
real=$(readlink -f "$(m which node)")
echo "NODE-WHERE: $where"
echo "NODE-REAL: $real"
echo "NODE-REAL-FILE: $(stat -c '%a %U:%G' "$real" 2>/dev/null)"
# What the binary is linked against, as this system's loader resolves it.
/lib/ld-musl-x86_64.so.1 --list "$real" 2>&1 | sed 's/ (0x[0-9a-f]*)$//; s/^[[:space:]]*/NODE-LIB: /'
# Nothing was compiled: no compiler came with it, no object file was left anywhere.
programs AFTER-PROGRAMS
echo "OBJECT-FILES: $(find "$HOME/.local" "$HOME/.cache" -name '*.o' 2>/dev/null | wc -l)"

# Where the data is.
echo "DATA-DIR-ENV: [${MISE_DATA_DIR-unset}]"
echo "DATA-TOP: [$(ls -A "$HOME/.local/share/mise" 2>/dev/null | sort | tr '\n' ' ')]"
where_is DATA-MOUNT "$HOME/.local/share/mise"
where_is NODE-MOUNT "$real"
echo "DATA-DEVICE: $(if [ "$(stat -c %d /)" = "$(stat -c %d "$HOME/.local/share/mise")" ]; then echo the root filesystem; else echo another filesystem; fi)"
echo "MOUNTS-FOR-MISE: $(grep -c -e mise -e ' /data' /proc/mounts)"
if [ -e /data ]; then echo "SLASH-DATA=present"; else echo "SLASH-DATA=absent"; fi
echo "HOME-ROOT-OWNED: $(find "$HOME" -user 0 2>/dev/null | wc -l)"
echo "INFO sizes in MiB: mise $(du -sm "$HOME/.local/bin/mise" | cut -f1), ~/.local/share/mise $(du -sm "$HOME/.local/share/mise" | cut -f1), ~/.cache/mise $(du -sm "$HOME/.cache/mise" 2>/dev/null | cut -f1)"
echo "INFO root filesystem after: $(df -Pm / | awk 'NR == 2 {print $3 " MiB used, " $4 " MiB free"}')"

# `ao mise <tool>`: the same through ao; the tool is there already.
MISE_LOG_HTTP=1 timeout 120 ao mise --yes node@22 </dev/null >/tmp/ao-tool.out 2>&1; echo "TOOL-RC=$?"
clean < /tmp/ao-tool.out | tail -n 12 | sed 's/^/TOOL| /'
# The word mise after flags is the same route, with those flags; it is never a package.
ff=$(timeout 60 ao --yes mise </dev/null 2>&1); echo "FLAGFIRST-RC=$?"
printf '%s\n' "$ff" | sed 's/^/FLAGFIRST| /'
timeout 60 ao -y --json mise </dev/null 2>/dev/null | sed 's/^/FLAGFIRST-JSON: /'
ft=$(timeout 120 ao -y mise node@22 </dev/null 2>&1); echo "FLAGFIRST-TOOL-RC=$?"
printf '%s\n' "$ft" | clean | tail -n 12 | sed 's/^/FLAGFIRST-TOOL| /'
# ... and where a package name is expected it is refused.
for words in 'add mise' 'try --yes mise' '--yes htop mise'; do
	nw=$(timeout 60 ao $words </dev/null 2>&1); echo "NOTPKG-RC=$? [$words]"
	printf '%s\n' "$nw" | sed 's/^/NOTPKG| /'
done
present WORD-MISE-PACKAGE mise
present WORD-HTOP-PACKAGE htop
# Every host mise asked in this boot, from the log of each of its runs above.
echo "MISE-HOSTS: [$(cat /tmp/mise-use.out /tmp/mise-http.log /tmp/ao-tool.out 2>/dev/null | clean | grep -oE '(GET|HEAD|POST) https?://[^/ ]+' | sed 's|.*://||' | sort -u | tr '\n' ' ')]"
state END
GUEST
)
export NET=1
export CMD_TIMEOUT=$BOOT_LIMIT
export CONFIRM_PROMPT='ao: proceed\? \[y/N\] '
boot "$script1"
unset CONFIRM_PROMPT

if [ "$rc" -eq 0 ] && all "$out" "WHOAMI: $DEFAULT_USER 1000" "SYNCED=0"; then
	ok "boot 1: the installed disk boots and $DEFAULT_USER logs in"
else
	bad "boot 1: the installed disk boots and $DEFAULT_USER logs in (rc=$rc; a boot that does not end within ${BOOT_LIMIT}s is stopped)"
fi
check "the installed system has an address on eth0 by its own networking service" rline "$out" 'NET-ADDR: \[[0-9.]+/[0-9]+\]'

# What the installer left. The files named mise on the installed root are these two and no
# third, and the second is the file of this checkout, which the build puts into the image
# and the installer copies: a text of the commands database, no program.
mise_files="ROOT-MISE-FILES: [/etc/profile.d/mise.sh /usr/share/$PRODUCT_ID/commands/mise.cmd ]"
commands_file="COMMANDS-FILE: 644 root:root regular file $(sha256sum < "$ROOT/commands/generated/mise.cmd" | cut -d' ' -f1)"
home=/home/$DEFAULT_USER
if all "$out" "BASE-STATE-RC=0" "BASE-COMMITS: 1" "PROFILE-TRACKED=yes" "PROFILE-IN-INSTALL-COMMIT: 1 commit(s), the first of 1" \
	"PROFILE-FILE: 644 root:root" "PROFILE-SETS: 1 1 3" "BASE-ETC-MISE: [/etc/profile.d/mise.sh ]" "$mise_files" "$commands_file"; then
	ok "the installer wrote /etc/profile.d/mise.sh (root, 644, in the install commit); the only other file named mise on the installed root is the commands database's /usr/share/$PRODUCT_ID/commands/mise.cmd (root, 644, the bytes of commands/generated/mise.cmd)"
else
	bad "the installer wrote /etc/profile.d/mise.sh (root, 644, in the install commit); the only other file named mise on the installed root is the commands database's /usr/share/$PRODUCT_ID/commands/mise.cmd (root, 644, the bytes of commands/generated/mise.cmd)"
fi
if all "$out" "SCAFFOLD-RC=0" "CLEAN-STATE-RC=0" "CLEAN-COMMITS: 2" "CLEAN-STATUS-LINES: 0"; then
	ok "baseline: /etc is clean at 2 commits (the install, the test's scaffolding)"
else
	bad "baseline: /etc is clean at 2 commits (the install, the test's scaffolding)"
fi
if all "$out" "SHELL-OF-USER: /bin/bash" "ENV-ALL-COMPILE: [false]" "ENV-NODE-COMPILE: [false]" "ENV-OTHER-COMPILE: [false] [false] [false]" "ENV-NPM-SHIM: [unset]" \
	"ENV-PATH: /usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:$home/.local/bin:$home/.local/share/mise/shims:$home/.local/share/$PRODUCT_ID/export/bin"; then
	ok "the login shell has MISE_ALL_COMPILE=false and the same for node, python, ruby and erlang (MISE_NODE_COMPILE and so on) from /etc/profile.d/mise.sh, MISE_NODE_NPM_SHIM not set (the shell is bash, which the npm of mise needs), and the two directories of the home after the system's on the PATH"
else
	bad "the login shell has MISE_ALL_COMPILE=false and the same for node, python, ruby and erlang (MISE_NODE_COMPILE and so on) from /etc/profile.d/mise.sh, MISE_NODE_NPM_SHIM not set (the shell is bash, which the npm of mise needs), and the two directories of the home after the system's on the PATH"
fi
if all "$out" "BASE-PROGRAMS: []" "BASE-MISE-PACKAGE: [] rc=1" "BASE-MISE: []" "BASE-NODE: []" "BASE-HOME-LOCAL: []" \
	"BASE-ROOT: /dev/mapper/$PRODUCT_ID-root on /" &&
	rline "$out" 'BASE-LIBSTDCXX: \[libstdc\+\+\] rc=0' && line "$out" "BASE-LIBGCC: [libgcc] rc=0"; then
	ok "baseline: libstdc++ and libgcc are installed; no mise (program or package), no node, no compiler, make or python3, nothing in ~/.local"
else
	bad "baseline: libstdc++ and libgcc are installed; no mise (program or package), no node, no compiler, make or python3, nothing in ~/.local"
fi

# Requests that must be refused.
if all "$out" "NOYES-RC=2" "ao: not confirmed: pass --yes where there is no terminal to ask on; nothing was changed" \
	"INJECT1-RC=2" "ao mise: not a tool name: node;id" "INJECT2-RC=2" "ao mise: not a tool name: --global" \
	"INJECT3-RC=2" "INJECTED=no" "AS-ROOT-RC=1" \
	"ao mise: mise belongs to an account and is installed in its home: run this as that account, not as root; nothing was changed" \
	"REFUSED-LOCAL: []" "REFUSED-ROOT-LOCAL: []"; then
	ok "refused, nothing changed: no terminal and no --yes (exit 2), words that are not tool names (exit 2), root (exit 1)"
else
	bad "refused, nothing changed: no terminal and no --yes (exit 2), words that are not tool names (exit 2), root (exit 1)"
fi

# `ao mise <tool>` gives mise the settings itself.
quiet="ALL_COMPILE=[false] NODE_COMPILE=[false] PYTHON_COMPILE=[false] RUBY_COMPILE=[false] ERLANG_COMPILE=[false] NODE_NPM_SHIM=[unset]"
if all "$out" "NOPROFILE-CALLER: [unset] [unset] [unset]" "NOPROFILE-RC=0" "NOPROFILE-CHILD: <use><-g><node@22><python@3.13> $quiet" \
	"ASKS-COMPILE-RC=0" "ASKS-COMPILE-CHILD: <use><-g><node@22> $quiet" \
	"ASKS-LANGUAGE-RC=0" "ASKS-LANGUAGE-CHILD: <use><-g><python@3.13> $quiet"; then
	ok "\`ao mise node@22 python@3.13\` from an environment with HOME and PATH only (no login profile): the mise it starts gets $quiet, and each tool as an argument of its own; the same from a caller with MISE_ALL_COMPILE=true and MISE_NODE_COMPILE=true, and from one with MISE_PYTHON_COMPILE, MISE_RUBY_COMPILE and MISE_ERLANG_COMPILE=true"
else
	bad "\`ao mise node@22 python@3.13\` from an environment with HOME and PATH only (no login profile): the mise it starts gets $quiet, and each tool as an argument of its own; the same from a caller with MISE_ALL_COMPILE=true and MISE_NODE_COMPILE=true, and from one with MISE_PYTHON_COMPILE, MISE_RUBY_COMPILE and MISE_ERLANG_COMPILE=true"
fi

# `ao mise`.
mise_ok=0
if all "$out" "MISE-RC=0" "ao: route mise: mise $MISE_VERSION" "ao: installed mise $MISE_VERSION: $home/.local/bin/mise ($(( ($(value "$out" MISE-BYTES) + 1048575) / 1048576 )) MiB)" \
	"MISE-PATH: [$home/.local/bin/mise]" "MISE-FILE: 755 $DEFAULT_USER:$DEFAULT_USER" "MISE-BIN-DIR: [mise ]" &&
	has "$out" "ao: plan: download $ARCHIVE from github.com, check it against the SHA-256 its release lists for it (SHASUMS256.txt), and put its program at $home/.local/bin/mise for this account; nothing runs as root and nothing in /etc changes" &&
	has "$out" "ao: proceed? [y/N] " &&
	rhas "$out" "ao: $ARCHIVE: [0-9]+ MiB, sha256 [0-9a-f]{64}, as its release lists it\$" &&
	rline "$out" "MISE-VERSION: $MISE_VERSION linux-x64.*"; then
	mise_ok=1
	ok "\`ao mise\` at the terminal: the plan, the question, the archive checked against its release's SHA-256, mise $MISE_VERSION in ~/.local/bin (755, the user's), nothing else left there"
else
	bad "\`ao mise\` at the terminal: the plan, the question, the archive checked against its release's SHA-256, mise $MISE_VERSION in ~/.local/bin (755, the user's), nothing else left there"
	echo "mise.sh: step \`ao mise\` failed (limit ${AO_MISE_LIMIT}s; exit 143 is that limit). It downloads SHASUMS256.txt and $ARCHIVE from github.com, which redirects to its storage host; ao's own message above names the file and what wget said" >&2
fi
echo "INFO \`ao mise\`: $(value "$out" MISE-SECONDS) s, the program is $(value "$out" MISE-BYTES) bytes; hosts: $(value "$out" ASSET-HOSTS)"
if all "$out" "MISE-SETTING-ALL-COMPILE: [false]" "MISE-SETTING-NODE-COMPILE: [false]" "MISE-SETTING-OTHER-COMPILE: [false] [false] [false]"; then
	ok "mise itself reports all_compile=false, and node.compile, python.compile, ruby.compile and erlang.compile=false"
else
	bad "mise itself reports all_compile=false, and node.compile, python.compile, ruby.compile and erlang.compile=false"
fi
if all "$out" "AGAIN-RC=0" "ao: route mise: mise $MISE_VERSION is installed ($home/.local/bin/mise); nothing to do" \
	"AGAIN-JSON: {\"ok\":true,\"verb\":\"mise\",\"route\":\"mise\",\"version\":\"$MISE_VERSION\",\"path\":\"$home/.local/bin/mise\",\"installed\":false,\"tools\":[]}"; then
	ok "\`ao mise\` again: mise is there, nothing to do, exit 0; --json prints one object"
else
	bad "\`ao mise\` again: mise is there, nothing to do, exit 0; --json prints one object"
fi
base_head=$(value "$out" CLEAN-HEAD)
if all "$out" "MISE-STATE-RC=0" "MISE-COMMITS: 2" "MISE-HEAD: $base_head" "MISE-STATUS-LINES: 0" "MISE-ETC-MISE: [/etc/profile.d/mise.sh ]" "MISE-WORLD-MISE: 0" &&
	[ -n "$base_head" ]; then
	ok "after \`ao mise\`: no commit in /etc (mise is no package: world and world.lock are as they were), /etc clean, nothing of mise in it but the installer's file"
else
	bad "after \`ao mise\`: no commit in /etc (mise is no package: world and world.lock are as they were), /etc clean, nothing of mise in it but the installer's file"
fi

# `mise use -g node@22` and `node --version`.
hosts=$(value "$out" MISE-HOSTS)
echo "INFO hosts mise asked in this boot, from its own log of each run: $hosts"
echo "INFO \`mise use -g node@22\`: $(value "$out" USE-SECONDS) s"
use_ok=0
if all "$out" "USE-RC=0" "USE-SOURCE-ARCHIVES: 0" "USE-CONFIG: [[tools] node = \"22\" ]" &&
	rline "$out" 'USE-ARCHIVE: \[https://unofficial-builds\.nodejs\.org/download/release/v22\.[0-9]+\.[0-9]+/node-v22\.[0-9]+\.[0-9]+-linux-x64-musl\.tar\.[a-z]+ \]'; then
	use_ok=1
	ok "\`mise use -g node@22\` exits 0: it downloaded the prebuilt node 22 for musl from unofficial-builds.nodejs.org and no source archive, and recorded node = \"22\" in ~/.config/mise/config.toml"
else
	bad "\`mise use -g node@22\` exits 0: it downloaded the prebuilt node 22 for musl from unofficial-builds.nodejs.org and no source archive, and recorded node = \"22\" in ~/.config/mise/config.toml"
	echo "mise.sh: step \`mise use -g node@22\` failed (limit ${MISE_USE_LIMIT}s; exit 143 is that limit). It asks mise-versions.jdx.dev for the versions of node and unofficial-builds.nodejs.org for the archive and its checksums; the hosts it did ask: $hosts; mise's own lines are the USE| lines above" >&2
fi
node_version=$(value "$out" NODE-VERSION)
node_ok=0
if all "$out" "NODE-PATH: [$home/.local/share/mise/shims/node]" "NODE-RC=0" "NODE-RUNS: 42 x64 linux undefined" &&
	rline "$out" 'NODE-VERSION: v22\.[0-9]+\.[0-9]+' && rline "$out" 'NPM-VERSION: [0-9]+\.[0-9]+\.[0-9]+'; then
	node_ok=1
	ok "\`node --version\` prints $node_version (npm $(value "$out" NPM-VERSION)) through mise's shim on the PATH; node runs a script and reports no glibc: it runs on this system's C library"
else
	bad "\`node --version\` prints a 22.x version through mise's shim on the PATH; node runs a script and reports no glibc: it runs on this system's C library"
fi
real=$(value "$out" NODE-REAL)
if rline "$out" 'NODE-LIB: /lib/ld-musl-x86_64\.so\.1' &&
	line "$out" "NODE-LIB: libstdc++.so.6 => /usr/lib/libstdc++.so.6" && line "$out" "NODE-LIB: libgcc_s.so.1 => /usr/lib/libgcc_s.so.1" &&
	rline "$out" 'NODE-LIB: libc\.musl-x86_64\.so\.1 => /lib/ld-musl-x86_64\.so\.1' && ! has "$out" "Error loading shared library" &&
	all "$out" "AFTER-PROGRAMS: []" "OBJECT-FILES: 0"; then
	ok "nothing was compiled: the node binary is a prebuilt one for musl, linked against the base set's libstdc++ and libgcc; still no compiler, make or python3, and no object file in the home"
else
	bad "nothing was compiled: the node binary is a prebuilt one for musl, linked against the base set's libstdc++ and libgcc; still no compiler, make or python3, and no object file in the home"
fi
if [ "$mise_ok" -eq 1 ] && [ "$use_ok" -eq 1 ] && [ "$node_ok" -eq 1 ] && all "$out" "ENV-ALL-COMPILE: [false]" "MISE-SETTING-ALL-COMPILE: [false]"; then
	ok "Done-check 1: \`ao mise\` (mise $MISE_VERSION), then \`mise use -g node@22\` and \`node --version\` ($node_version) print versions with MISE_ALL_COMPILE=false"
else
	bad "Done-check 1: \`ao mise\`, then \`mise use -g node@22\` and \`node --version\` print versions with MISE_ALL_COMPILE=false"
fi

# Where the data is.
data=$home/.local/share/mise
if all "$out" "DATA-DIR-ENV: [unset]" "DATA-MOUNT: /dev/mapper/$PRODUCT_ID-root on /" "NODE-MOUNT: /dev/mapper/$PRODUCT_ID-root on /" \
	"DATA-DEVICE: the root filesystem" "MOUNTS-FOR-MISE: 0" "SLASH-DATA=absent" "HOME-ROOT-OWNED: 0" \
	"NODE-REAL-FILE: 755 $DEFAULT_USER:$DEFAULT_USER" &&
	rline "$out" "NODE-WHERE: $data/installs/node/22\.[0-9]+\.[0-9]+" &&
	rline "$out" "NODE-REAL: $data/installs/node/22\.[0-9]+\.[0-9]+/bin/node" &&
	rline "$out" 'DATA-TOP: \[.*installs .*shims .*\]'; then
	ok "Done-check 2 (as D05.4 has it: no /data and no bind on the installed system): mise's data is in ~/.local/share/mise, a plain directory of the root filesystem (/dev/mapper/$PRODUCT_ID-root on /); the node binary is $real"
else
	bad "Done-check 2 (as D05.4 has it: no /data and no bind on the installed system): mise's data is in ~/.local/share/mise, a plain directory of the root filesystem; the node binary is under it"
fi

# What the core gained.
core=$(value "$out" CORE-ADDED-BYTES)
case "$core" in "" | *[!0-9]*) core=0 ;; esac
if [ "$core" -gt 0 ] && [ "$core" -le "$CORE_LIMIT" ] && all "$out" "$mise_files" "$commands_file"; then
	ok "Done-check 3: what the base set names for mise is libstdc++ and libgcc, $core bytes of files, at most 3 MiB ($CORE_LIMIT); mise itself ($(value "$out" MISE-BYTES) bytes) is in no image and no package (the two files of that name on the installed root are settings and a text of the commands database), only in the home after \`ao mise\`"
else
	bad "Done-check 3: what the base set names for mise is libstdc++ and libgcc, $core bytes of files, at most 3 MiB ($CORE_LIMIT); mise itself is in no image and no package (the two files of that name on the installed root are settings and a text of the commands database), only in the home after \`ao mise\`"
fi

# `ao mise <tool>`, and /etc after the whole sequence.
if all "$out" "TOOL-RC=0" "TOOL| ao: route mise: node@22 (mise $MISE_VERSION, $home/.local/bin/mise)" && has "$out" "already installed"; then
	ok "\`ao mise --yes node@22\`: the route line, then mise's own \`use -g\`: node is already installed, exit 0"
else
	bad "\`ao mise --yes node@22\`: the route line, then mise's own \`use -g\`: node is already installed, exit 0"
fi
if all "$out" "FLAGFIRST-RC=0" "FLAGFIRST| ao: route mise: mise $MISE_VERSION is installed ($home/.local/bin/mise); nothing to do" \
	"FLAGFIRST-JSON: {\"ok\":true,\"verb\":\"mise\",\"route\":\"mise\",\"version\":\"$MISE_VERSION\",\"path\":\"$home/.local/bin/mise\",\"installed\":false,\"tools\":[]}" \
	"FLAGFIRST-TOOL-RC=0" "FLAGFIRST-TOOL| ao: route mise: node@22 (mise $MISE_VERSION, $home/.local/bin/mise)" \
	"WORD-MISE-PACKAGE: [] rc=1" "END-COMMITS: 2" "END-HEAD: $base_head" "END-STATUS-LINES: 0" "END-WORLD-MISE: 0" &&
	[ "$(printf '%s\n' "$out" | grep -c '^FLAGFIRST| ')" -eq 1 ] && ! has "$out" "route core" &&
	rhas "$out" '^FLAGFIRST-TOOL\| .*already installed'; then
	ok "\`ao --yes mise\` where mise is there: the route mise, nothing to do, exit 0 (\`ao -y --json mise\`: route \"mise\"; \`ao -y mise node@22\`: mise's own \`use -g\`); no route core, no package mise, /etc clean at the same commit"
else
	bad "\`ao --yes mise\` where mise is there: the route mise, nothing to do, exit 0 (\`ao -y --json mise\`: route \"mise\"; \`ao -y mise node@22\`: mise's own \`use -g\`); no route core, no package mise, /etc clean at the same commit"
fi
if all "$out" "NOTPKG-RC=2 [add mise]" "NOTPKG-RC=2 [try --yes mise]" "NOTPKG-RC=2 [--yes htop mise]" "NOTPKG| $NOT_A_PACKAGE" \
	"WORD-MISE-PACKAGE: [] rc=1" "WORD-HTOP-PACKAGE: [] rc=1" "END-COMMITS: 2" "END-STATUS-LINES: 0" &&
	[ "$(printf '%s\n' "$out" | grep -c '^NOTPKG| ')" -eq 3 ]; then
	ok "\`ao add mise\`, \`ao try --yes mise\`, \`ao --yes htop mise\`: each refused in one line that names the route and --core, exit 2, nothing installed (no mise, no htop), /etc clean"
else
	bad "\`ao add mise\`, \`ao try --yes mise\`, \`ao --yes htop mise\`: each refused in one line that names the route and --core, exit 2, nothing installed (no mise, no htop), /etc clean"
fi
if all "$out" "END-STATE-RC=0" "END-COMMITS: 2" "END-HEAD: $base_head" "END-STATUS-LINES: 0" "END-ETC-MISE: [/etc/profile.d/mise.sh ]" "END-WORLD-MISE: 0"; then
	ok "after the whole sequence: /etc has no new commit and git status prints nothing; no file of mise or node in /etc; nothing in the home belongs to root"
else
	bad "after the whole sequence: /etc has no new commit and git status prints nothing; no file of mise or node in /etc; nothing in the home belongs to root"
fi

# --- 3. boot 2: the same disk, no network interface. ---
script2=$(cat <<'GUEST'
echo "WHOAMI: $(id -un) $(id -u)"
echo "NET-LINKS: [$(ls /sys/class/net | tr '\n' ' ')]"
echo "NODE2-PATH: [$(command -v node)]"
echo "NODE2-VERSION: $(timeout 60 node --version 2>&1 | tail -n1)"
timeout 60 node --version >/dev/null 2>&1; echo "NODE2-RC=$?"
echo "NODE2-RUNS: $(timeout 60 node -e 'console.log(6 * 7)' 2>&1 | tail -n1)"
echo "NODE2-REAL: $(readlink -f "$(m which node)")"
echo "MISE2-VERSION: $(m --version | head -n1)"
echo "MISE2-CURRENT: $(m current node | tail -n1)"
echo "ENV2-ALL-COMPILE: [${MISE_ALL_COMPILE-unset}]"
where_is DATA2-MOUNT "$HOME/.local/share/mise"
timeout 60 ao mise </dev/null; echo "AGAIN2-RC=$?"
state BOOT2
GUEST
)
unset NET
export CMD_TIMEOUT=600
boot "$script2"

if [ "$rc" -eq 0 ] && all "$out" "WHOAMI: $DEFAULT_USER 1000" "SYNCED=0" "NET-LINKS: [lo ]"; then
	ok "boot 2: the same disk boots with no network interface and $DEFAULT_USER logs in"
else
	bad "boot 2: the same disk boots with no network interface and $DEFAULT_USER logs in (rc=$rc)"
fi
if [ "$node_ok" -eq 1 ] && all "$out" "NODE2-PATH: [$home/.local/share/mise/shims/node]" "NODE2-VERSION: $node_version" "NODE2-RC=0" "NODE2-RUNS: 42" \
	"NODE2-REAL: $real" "MISE2-CURRENT: ${node_version#v}" "ENV2-ALL-COMPILE: [false]" "DATA2-MOUNT: /dev/mapper/$PRODUCT_ID-root on /" &&
	rline "$out" "MISE2-VERSION: $MISE_VERSION linux-x64.*"; then
	ok "after the reboot, with no network to download from: \`node --version\` prints $node_version again, from the same file ($real)"
else
	bad "after the reboot, with no network to download from: \`node --version\` prints the same version again, from the same file"
fi
if all "$out" "AGAIN2-RC=0" "ao: route mise: mise $MISE_VERSION is installed ($home/.local/bin/mise); nothing to do" \
	"BOOT2-STATE-RC=0" "BOOT2-COMMITS: 2" "BOOT2-HEAD: $base_head" "BOOT2-STATUS-LINES: 0" "BOOT2-ETC-MISE: [/etc/profile.d/mise.sh ]"; then
	ok "after the reboot: \`ao mise\` has nothing to do without a network, /etc is at the same commit and clean"
else
	bad "after the reboot: \`ao mise\` has nothing to do without a network, /etc is at the same commit and clean"
fi

check "no generated secret in any captured output or serial log" [ "$leaked" -eq 0 ]

if [ "$fail" -eq 0 ]; then echo "mise.sh: all checks passed"; else echo "mise.sh: FAILURES above" >&2; fi
exit "$fail"
