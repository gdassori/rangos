#!/bin/sh
# F38: exercise the installer functions without touching a disk or requiring root.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
sed -n '/^etc_git() {$/,/^}$/p; /^write_etc_gitignore() {$/,/^}$/p; /^seed_etc_git() {$/,/^}$/p' \
	"$root/overlay/usr/sbin/installer" > "$tmp/functions"
. "$tmp/functions"

PRODUCT_ID=testos
VERSION_ID=1
target=$tmp/target
mkdir -p "$target/etc/apk" "$target/usr/bin"
ln -s "$(command -v git)" "$target/usr/bin/git"
# T05.11: seed_etc_git has the target's own `ao` (its root half) write /etc/apk/world.lock.
# Here a stand-in file, and in_target below answers for it.
: > "$target/usr/bin/ao"
chmod 755 "$target/usr/bin/ao"
die() { echo "$*" >&2; exit 1; }
chown() { :; }
# in_tree <command...>: the command of the installer's own etc_git, on this tree: the
# directory after -C is the target's, and HOME one that whoever runs this can read.
in_tree() {
	left=$# before=
	while [ "$left" -gt 0 ]; do
		word=$1
		shift
		[ "$before" != -C ] || word=$target$word
		case $word in HOME=*) word=HOME=$tmp ;; esac
		set -- "$@" "$word"
		before=$word left=$((left - 1))
	done
	"$@"
}
in_target() {
	case "$*" in
		"env "*" git "*) in_tree "$@" ;;
		"apk info -v")
			[ "$mode" != empty ] || return 0
			printf 'z-1\na-2\n'
			[ "$mode" != partial ] || return 42
			;;
		"/usr/libexec/os/ao-priv world-lock")
			[ "$mode" != nolock ] || return 1
			printf '# world: a z\na=2 Q1aaaa=\n'
			[ "$mode" != shortlock ] || return 0
			printf 'z=1 Q1zzzz=\n'
			;;
		*) return 2 ;;
	esac
}

# nolock: the lock file cannot be written; shortlock: it does not list every package.
for mode in partial empty nolock shortlock; do
	if (seed_etc_git) 2>"$tmp/error"; then
		die "accepted $mode package list"
	fi
	[ ! -e "$target/etc/.git" ] || die "created repository on $mode input"
	case $mode in
		partial) grep -Fq 'cannot list the installed packages' "$tmp/error" ;;
		empty) grep -Fq 'is empty' "$tmp/error" ;;
		nolock) grep -Fq 'cannot write the package lock' "$tmp/error" ;;
		shortlock) grep -Fq 'does not list its 2 installed packages' "$tmp/error" ;;
	esac
done
mode=valid
# T05.13: the secrets and machine-local files of X22 (plan/design/00-cross-area.md) are not
# in the first commit, nor is the object of one; what stands next to them is.
etc=$target/etc
mkdir -p "$etc/ssh" "$etc/dropbear" "$etc/NetworkManager/system-connections" "$etc/iwd" "$etc/cryptsetup-keys.d" "$etc/$PRODUCT_ID/secrets"
x22="shadow shadow- shadow+ gshadow gshadow- gshadow+ machine-id ssh/ssh_host_ed25519_key ssh/ssh_host_ed25519_key.pub
	ssh/ssh_host_rsa_key dropbear/dropbear_ed25519_host_key NetworkManager/system-connections/home.nmconnection
	iwd/cafe.psk iwd/work.8021x cryptsetup-keys.d/home.key $PRODUCT_ID/secrets/db.key"
for f in $x22; do echo "X22-SECRET $f" > "$etc/$f"; done
for f in passwd group ssh/sshd_config NetworkManager/NetworkManager.conf iwd/main.conf; do echo "kept $f" > "$etc/$f"; done
# F109: what the installer's git starts, by git's own trace.
GIT_TRACE=$tmp/trace
export GIT_TRACE
seed_etc_git
unset GIT_TRACE
[ "$(etc_git ls-tree -r --name-only HEAD | tr '\n' ' ')" = ".gitignore NetworkManager/NetworkManager.conf apk/world.lock group iwd/main.conf passwd ssh/sshd_config " ]
[ "$(etc_git cat-file --batch-all-objects --batch | grep -c 'X22-SECRET')" = 0 ]
[ "$(etc_git cat-file --batch-all-objects --batch | grep -c '^kept ')" = 5 ]
[ "$(stat -c %a "$etc/.git")" = 700 ]
[ -z "$(find "$etc/.git" -type f -perm /077)" ]
[ "$(etc_git rev-list --count HEAD)" = 1 ]
[ -z "$(etc_git status --porcelain)" ]
[ "$(etc_git log -1 --format=%B | sed -n '/^Installed packages/,$p')" = "$(printf 'Installed packages (2):\na-2\nz-1')" ]
[ "$(etc_git show HEAD:apk/world.lock)" = "$(printf '# world: a z\na=2 Q1aaaa=\nz=1 Q1zzzz=')" ]
[ "$(stat -c %a "$target/etc/apk/world.lock")" = 644 ]
# F109: git commit starts git's maintenance by itself, which newer versions of git leave
# running in the background; no git of the installer may start a program that outlives it.
started() { grep -E 'run_command: |exec: |start_command: ' "$1" || :; }
grep -q 'git commit' "$tmp/trace" || die "git's trace does not show the installer's commit"
[ -z "$(started "$tmp/trace")" ] || die "the installer's git starts another program: $(started "$tmp/trace")"
# The trace would show it: a commit in the same repository without the installer's options.
GIT_TRACE=$tmp/trace.plain GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null HOME=$tmp \
	git -C "$etc" commit -q --allow-empty -m plain
started "$tmp/trace.plain" | grep -q maintenance ||
	die "a plain git commit shows no maintenance in its trace: the check above proves nothing with this git"
# And it stays the installer's matter: the repository of the installed system has no such setting.
if git -C "$etc" config --local --get-regexp '^(maintenance|gc)[.]'; then
	die "the installer turned git's maintenance off in the repository itself"
fi
echo "PASS: installer package list (partial, empty, sorted) and package lock (unwritable, incomplete, committed); no secret or machine-local file in the first commit; no maintenance by git"

# T09.13: actual OpenSSL generation, in a scratch target, without a disk or chroot.
# Give OpenSSL the same paths relative to this target. No key contents go to the log.
(
	sed -n '/^install_machine_keys() {$/,/^}$/p' "$root/overlay/usr/sbin/installer" > "$tmp/machine-keys"
	. "$tmp/machine-keys"
	target=$tmp/keys-target
	mkdir -p "$target/etc"
	in_target() {
		[ "$1" = openssl ] || return 2
		shift
		left=$#
		while [ "$left" -gt 0 ]; do
			a=$1; shift
			case $a in "$sb_dir"/*) a=$target$a ;; esac
			set -- "$@" "$a"
			left=$((left - 1))
		done
		openssl "$@"
	}
	install_machine_keys
	keys=$target/etc/$PRODUCT_ID/secrets
	[ "$(stat -c %a "$target/etc/$PRODUCT_ID")" = 755 ]
	[ "$(stat -c %a "$keys")" = 700 ]
	for role in PK KEK db; do
		[ "$(stat -c %a "$keys/$role.key")" = 600 ]
		[ "$(stat -c %a "$keys/$role.crt")" = 600 ]
		openssl pkey -in "$keys/$role.key" -pubout > "$tmp/$role.pub"
		openssl x509 -in "$keys/$role.crt" -noout -pubkey > "$tmp/$role.certpub"
		cmp -s "$tmp/$role.pub" "$tmp/$role.certpub"
	done
	if cmp -s "$tmp/PK.pub" "$tmp/KEK.pub"; then die "identical PK and KEK keys"; fi
	if cmp -s "$tmp/KEK.pub" "$tmp/db.pub"; then die "identical KEK and db keys"; fi
	if cmp -s "$tmp/PK.pub" "$tmp/db.pub"; then die "identical PK and db keys"; fi
	before=$(sha256sum "$keys"/*)
	if (install_machine_keys) > "$tmp/refused" 2>&1; then die "overwrote machine signing material"; fi
	[ "$(sha256sum "$keys"/*)" = "$before" ]
	grep -q 'refusing to replace machine' "$tmp/refused"
	target=$tmp/keys-other
	mkdir -p "$target/etc/$PRODUCT_ID"
	ln -s "$keys" "$target/etc/$PRODUCT_ID/secrets"
	if (install_machine_keys) > "$tmp/refused" 2>&1; then die "followed a linked secrets directory"; fi
	[ "$(sha256sum "$keys"/*)" = "$before" ]
	grep -q 'secrets directory.*is a link' "$tmp/refused"
	rm "$target/etc/$PRODUCT_ID/secrets"
	install_machine_keys
	openssl x509 -in "$target/etc/$PRODUCT_ID/secrets/db.crt" -noout -pubkey > "$tmp/other.pub"
	if cmp -s "$tmp/db.pub" "$tmp/other.pub"; then die "shared db key between installs"; fi
	echo "PASS: independent machine keys and certificates, matching public keys, root-only modes, no replacement of existing material or linked secrets directory"
)
