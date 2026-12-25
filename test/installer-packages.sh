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
mkdir -p "$target/etc" "$target/usr/bin"
ln -s "$(command -v git)" "$target/usr/bin/git"
die() { echo "$*" >&2; exit 1; }
chown() { :; }
etc_git() { GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 git -C "$target/etc" "$@"; }
in_target() {
	[ "$*" = "apk info -v" ] || return 2
	[ "$mode" != empty ] || return 0
	printf 'z-1\na-2\n'
	[ "$mode" != partial ] || return 42
}

for mode in partial empty; do
	if (seed_etc_git) 2>"$tmp/error"; then
		die "accepted $mode package list"
	fi
	[ ! -e "$target/etc/.git" ] || die "created repository on $mode input"
	case $mode in
		partial) grep -Fq 'cannot list the installed packages' "$tmp/error" ;;
		empty) grep -Fq 'is empty' "$tmp/error" ;;
	esac
done
mode=valid
seed_etc_git
[ "$(etc_git rev-list --count HEAD)" = 1 ]
[ -z "$(etc_git status --porcelain)" ]
[ "$(etc_git log -1 --format=%B | sed -n '/^Installed packages/,$p')" = "$(printf 'Installed packages (2):\na-2\nz-1')" ]
echo "PASS: installer package list (partial, empty, sorted)"
