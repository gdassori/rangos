#!/bin/sh
# F38: exercise the installer functions without touching a disk or requiring root.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
sed -n '/^write_etc_gitignore() {$/,/^}$/p; /^seed_etc_git() {$/,/^}$/p' \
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
etc_git() { GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 git -C "$target/etc" "$@"; }
in_target() {
	case "$*" in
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
seed_etc_git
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
echo "PASS: installer package list (partial, empty, sorted) and package lock (unwritable, incomplete, committed); no secret or machine-local file in the first commit"
