#!/bin/sh
# D10.8: test core-vm on the actual live medium (KVM, 2 GiB), append
# perf/history.tsv and leave this run's samples/table/history in out/ci.
# --check <raw-samples.json> [--budgets <file>] performs the gate without a VM.
set -eu
if [ "${1:-}" = --check ]; then exec python3 "$(dirname "$0")/perf.py" "$@"; fi
[ "$#" -eq 0 ] || { echo "usage: $0 [--check samples.json [--budgets file]]" >&2; exit 2; }
unset VARIANT SOURCE_DATE_EPOCH IMAGE EXTRA_DISK EXTRA_DISK2 DIRECT NET LIVE_FIRST DISK_BUS ISO_AS_DISK RTC
unset CMDLINE PASSPHRASE_FILE LOGIN_PASS_FILE NEW_PASS_FILE GUEST_FILES CONFIRM_PROMPT
export MEM=2G
. "$(dirname "$0")/common.sh"
cd "$ROOT"
mkdir -p out/ci
# A failed or interrupted run must not masquerade as an earlier result.
rm -f out/ci/perf.md out/ci/perf.json out/ci/perf-history.tsv
# core-vm is the recipe default and has its rootfs directly under out/.
[ "$VARIANT" = core-vm ] || { echo "FAIL - unexpected recipe default: $VARIANT"; exit 1; }
for path in "out/$PRODUCT_ID.efi" "out/$PRODUCT_ID.iso" out/rootfs/etc/runlevels; do
    if [ ! -e "$path" ]; then ./build.sh all; break; fi
done
log=$(mktemp)
# qemu_py installs its own trap; use a subshell so ours still cleans the log.
trap 'rm -f "$log"' EXIT
if (qemu_py "out/$PRODUCT_ID.efi" drive /work/test/perf.py) > "$log"; then
    cat "$log"
else
    cat "$log"
    echo "FAIL - perf: guest measurement"
    exit 1
fi
python3 test/perf.py --log "$log" --uki "out/$PRODUCT_ID.efi" --iso "out/$PRODUCT_ID.iso" \
    --commit "$(git rev-parse HEAD)" --history perf/history.tsv --report out/ci
