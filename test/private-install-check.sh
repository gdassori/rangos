#!/bin/sh
# Exercise the guest helper with a synthetic marker and no VM or disk.
set -eu
. "$(dirname "$0")/private-install.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export TMPDIR="$tmp"
marker=ABCDEFGHJKLMNPQRSTUVWXYZ
expected_umask=$(umask)
simulate() {
    [ "$(umask)" = "$expected_umask" ] || return 8
    echo "diagnostic before key"
    [ "$1" != refuse ] || return 7
    [ "$1" != missing ] || return 0
    if [ "$1" = malformed ]; then
        echo "os-data-init: recovery key (truncated): ABC"
        return 9
    fi
    echo "os-data-init: recovery key (store this safely, shown once): $marker"
    echo "diagnostic after key" >&2
    case "$1" in
        duplicate) echo "$marker" >&2 ;;
        failed) return 9 ;;
    esac
}
check() {
    status=0
    output=$(private_install simulate "$1" 2>&1) || status=$?
    [ "$status" = "$2" ] || exit 1
    case "$output" in *"$marker"*) exit 1 ;; esac
    case "$1" in
        missing|duplicate|malformed) case "$output" in *diagnostic*) exit 1 ;; esac ;;
        refuse) case "$output" in *"before key"*) ;; *) exit 1 ;; esac ;;
        *) case "$output" in *"before key"*"after key"*) ;; *) exit 1 ;; esac ;;
    esac
    [ -z "$(ls -A "$tmp")" ] || exit 1
}
check success 0
check failed 9
check refuse 7
check missing 125
check duplicate 125
check malformed 125
echo "ok   - private install diagnostics, failure status, key suppression and cleanup"
