#!/bin/sh
# F88, F91: the judgement of the time to OS-READY (`in_time`, `machine_secs`, `card_in_time` in
# test/common.sh) on numbers recorded in CI, and on the same numbers with an image that is held up. No VM.
set -u
. "$(dirname "$0")/common.sh"
fail=0
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*"; fail=1; }
# judged <0|1> <words of the verdict> <seconds> <core-vm's seconds, or those without a card> <what>
judge=in_time
judged() {
  verdict=$($judge "$3" "$4"); got=$?
  case $verdict in *"$2"*) said=1 ;; *) said=0 ;; esac
  if [ "$got" -eq "$1" ] && [ "$said" -eq 1 ]; then ok "$5: $verdict"; else bad "$5: exit $got, wanted $1 and '$2': $verdict"; fi
}

# Runs of 2026-12-26 since T03.9: core-vm, then core-hw from virtio, from NVMe, without a
# network card and with one (test/hw-boot.sh, test/services.sh), all on one runner.
recorded='51946442015 2.5 3.8 3.9 3.8 4.2
51952671545 2.5 3.8 3.8 3.8 4.1
51965003289 3.1 4.5 4.5 4.5 4.9
51965042210 3.1 4.7 4.8 4.8 5.1
51966233975 3.0 4.7 4.8 4.8 5.1
51966674666 2.8 3.9 3.9 3.9 4.4'
while read -r run vm virtio nvme alone card; do
  for secs in "$virtio" "$nvme" "$alone" "$card"; do
    judged 0 "ratio" "$secs" "$vm" "run $run"
  done
  # Held up by 1.5 s, less than the 3.5 s that DHCP in the boot runlevel cost (F17).
  for secs in "$virtio" "$nvme" "$alone" "$card"; do
    judged 1 "the image is slow" "$(awk -v s="$secs" 'BEGIN { print s + 1.5 }')" "$vm" "run $run, core-hw held up by 1.5 s"
  done
done <<EOF
$recorded
EOF

judged 0 "under 5 s" 4.9 3.1 "just under the bound"
judged 1 "the image is slow" 5.0 2.5 "at the bound on a fast runner"
judged 0 "the runner is slow" 5.0 3.1 "at the bound on a slow runner"
judged 0 "under 5 s" 4.9 "" "under the bound, core-vm did not boot"
judged 1 "nothing to judge the runner by" 5.1 "" "over the bound, core-vm did not boot"
judged 1 "no measure" 8.1 6.1 "both images held up by 3 s"
judged 1 "no time to OS-READY" "" 3.1 "core-hw did not boot"

# Twelve runs of 2026-12-26, with a network card / without (test/services.sh).
judge=card_in_time
for v in desktop core-hw; do
  case $v in
    desktop) pairs="10.0/8.9 9.7/8.9 10.5/9.4 12.3/11.1 12.3/11.3 12.9/11.7 12.6/11.6 10.4/9.3 10.2/9.1 9.6/8.8 9.2/8.7 13.2/11.7" ;;
    core-hw) pairs="4.2/3.8 4.1/3.8 4.5/4.0 4.9/4.5 5.1/4.8 5.4/4.8 5.1/4.8 4.4/3.9 4.2/3.8 4.1/3.7 4.0/3.6 5.3/4.7" ;;
  esac
  for pair in $pairs; do
    with=${pair%/*} alone=${pair#*/}
    judged 0 "ratio" "$with" "$alone" "$v"
    # 2 s, and the 3.5 s that DHCP in the boot runlevel cost (F17).
    for held in 2 3.5; do
      judged 1 "the card holds the boot" "$(awk -v s="$with" -v h="$held" 'BEGIN { print s + h }')" "$alone" "$v, held up by $held s"
    done
  done
done
judged 0 "less than 2 s more" 13.2 11.7 "desktop in run 51974726202, red before F91"
judged 0 "less than 2 s more" 7.9 6.4 "a desktop that starts in half the time, with the same card (T03.2)"
judged 0 "less than 2 s more" 5.7 3.8 "just under the margin"
judged 1 "the card holds the boot" 5.8 3.8 "at the margin on a fast runner"
judged 0 "the runner is slow" 14.2 12.0 "over the margin on a slow runner"
judged 1 "whatever the ratio" 23.5 20 "a long boot, held up by the 3.5 s of F17"
judged 1 "whatever the ratio" 23.0 20.0 "at the cap"
judged 1 "whatever the ratio" 19.3 16.3 "at the cap"
judged 0 "less than 3 s, and up to 1.2 is usual" 22.9 20.0 "just under the cap in a usual ratio"
judged 1 "less than 3 s, and over 1.2" 14.6 11.7 "just under the cap, not in a usual ratio"
judged 1 "no time to OS-READY" "" 3.8 "no boot with a card"
judged 1 "no time to OS-READY" 4.2 "" "no boot without a card"

# machine_secs, with a stand-in for test/boot.sh.
tmp=$(mktemp -d) || exit 1
trap 'rm -rf "$tmp"' EXIT
cat > "$tmp/boot.sh" <<'EOF'
#!/bin/sh
echo "$1 NET=${NET-unset} DISK_BUS=${DISK_BUS-unset}" >> "$0.calls"
n=$(wc -l < "$0.calls")
sed -n "${n}p" "$0.says"
EOF
chmod +x "$tmp/boot.sh"
TESTDIR=$tmp
printf 'OS-READY after 3.2s\nOS-READY after 3.0s\n' > "$tmp/boot.sh.says"
got=$(NET=1 DISK_BUS=nvme VARIANT=core-vm machine_secs); rc=$?
want="$ROOT/out/$PRODUCT_ID.efi NET=unset DISK_BUS=unset"
if [ "$rc" -eq 0 ] && [ "$got" = 3.0 ] && [ "$(sort -u "$tmp/boot.sh.calls")" = "$want" ]; then
  ok "machine_secs: the faster of two boots of core-vm, without the settings of the test around it"
else
  bad "machine_secs: exit $rc, '$got'"; cat "$tmp/boot.sh.calls"
fi
rm "$tmp/boot.sh.calls"
printf 'OS-READY after 3.2s\nFAIL\n' > "$tmp/boot.sh.says"
got=$(VARIANT=core-hw machine_secs 2>&1); rc=$?
if [ "$rc" -ne 0 ] && [ -z "$got" ] && grep -q "/out/core-vm/$PRODUCT_ID.efi " "$tmp/boot.sh.calls"; then
  ok "machine_secs: no time if one of the two boots fails"
else
  bad "machine_secs with a failed boot: exit $rc, '$got'"; cat "$tmp/boot.sh.calls"
fi

[ "$fail" -eq 0 ] && echo "PASS - boot-time-test" || echo "FAIL - boot-time-test"
exit "$fail"
