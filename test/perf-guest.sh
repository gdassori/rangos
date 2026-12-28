#!/bin/sh
# One sample is a batch: /proc/uptime ticks in hundredths, so time 40 runs of
# each command rather than attempting to time a 5 ms lookup individually.
# No agent, network, install or action is requested. Run on a fresh live guest.
set -eu
# No argument in the live guest. A host test supplies an isolated fixture root
# with the same three paths; never rewrite the host's /etc, /usr/share or /proc.
[ "$#" -le 1 ]
root=${1:-}
. "$root/etc/os-release"
v=$root/usr/share/$ID/installer
[ "$VARIANT_ID" = core-vm ]
[ -s "$v/user.view" ]
# Validate actual shipped inputs, not a glob that can silently match nothing.
set -- "$v"/*.view
for f do [ -s "$f" ]; done
files=$#
[ "$files" -gt 0 ]
now() { read -r seconds _ < "$root/proc/uptime"; printf '%s\n' "$seconds"; }
# First run of each batch is not special; the entire first batch warms caches.
batch() {
    label=$1 count=$2; shift 2
    start=$(now)
    batch_i=0
    while [ "$batch_i" -lt 40 ]; do
        "$@" </dev/null >/dev/null 2>&1
        batch_i=$((batch_i + 1))
    done
    end=$(now)
    printf 'PERF %s %s %s %s\n' "$label" "$start" "$end" "$((40 * count))"
}
# The installer view queries read-only state, and --once never invokes actions.
render=$(vw run --once "$v/user.view" </dev/null)
printf '%s\n' "$render" | grep -q 'Install 4/7: user'
check=$(vw check "$@" 2>&1)
[ -z "$check" ]
lookup=$(ao which htop </dev/null 2>&1)
printf '%s\n' "$lookup" | grep -Fxq 'htop: command not found (try: ao htop)'
round_i=0
while [ "$round_i" -lt 6 ]; do
    batch vw_once_ms 1 vw run --once "$v/user.view"
    batch ao_which_ms 1 ao which htop
    batch vw_check_ms_per_file "$files" vw check "$@"
    round_i=$((round_i + 1))
done
