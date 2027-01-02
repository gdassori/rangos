#!/bin/sh
# T02.17 end-to-end: the live medium of the hardware variants reaches the network on real
# machines (D02.4). Uses the builds test/variants.sh leaves in out/ (each built here if it is
# missing). Checks:
#   - core-hw boots from its ISO, as a CD-ROM and as a USB stick, in under 5 s; on a
#     slow runner, in the usual ratio to core-vm (`in_time` in test/common.sh, F88);
#   - booted from the ISO with each of the cards QEMU has (e1000e, igb, rtl8139, vmxnet3 and a
#     USB adapter), the running system names the card, has its driver loaded and gets an
#     address; the same from the UKI alone, where there is no network pack;
#   - the network pack of the medium is found, checked and mounted, a wireless driver in it
#     loads by the name of a card, and wireless is there in no other way;
#   - no network driver is loaded but the one of the card;
#   - every firmware file the network modules ask for (`modinfo -F firmware`, in the running
#     system) is on the medium or in recipe/firmware-net.except, with a reason; that check
#     fails when a file or an exception is taken away;
#   - if the last step of mounting it fails, the kernel looks for firmware where it did before
#     (F167; the checks are test/guest-check/src/netpack.rs);
#   - a pack with one byte changed is refused, and the wired network is there all the same;
#   - a byte changed deep in the pack, in a module: that module is not loaded; a medium with
#     another label is not looked at (F169; the same file);
#   - every firmware file has its licence next to it;
#   - desktop has the same drivers, firmware and pack; the recipe's own variant has none.
# Not tested, for want of the hardware: that a wireless card works.
set -u
unset VARIANT SOURCE_DATE_EPOCH IMAGE EXTRA_DISK DIRECT NET NET_MODEL LIVE_FIRST DISK_BUS ISO_AS_DISK
. "$(dirname "$0")/common.sh"
cd "$ROOT" || exit 1

fail=0
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*"; fail=1; }
dir() { if [ "$1" = "$VARIANT" ]; then echo out; else echo "out/$1"; fi; }
tmp=out/test/net-medium
rm -rf "$tmp"; mkdir -p "$tmp"
trap 'rm -rf "$tmp"' EXIT

for v in $VARIANTS; do
  if [ ! -s "$(dir "$v")/$PRODUCT_ID.iso" ] || [ ! -d "$(dir "$v")/rootfs" ]; then
    echo "no $(dir "$v")/$PRODUCT_ID.iso: building $v first"
    VARIANT=$v ./build.sh all || bad "VARIANT=$v ./build.sh all"
  fi
done
hw=$(dir core-hw); iso=$hw/$PRODUCT_ID.iso uki=$hw/$PRODUCT_ID.efi

echo "== what the variants carry"
conf=etc/os/net-pack.conf
# What is in the UKI and what in the pack may differ between the two (the pack leaves out the
# modules the UKI has): together they must have the same.
for v in core-hw desktop; do
  d=$(dir "$v")
  { (cd "$d/rootfs/lib" && find firmware ! -type d; cd modules/* && find kernel -name '*.ko')
    (cd "$d/net-pack" && find firmware ! -type d; cd modules && find kernel -name '*.ko'); } \
    | grep -E '^firmware/|/drivers/net/|^kernel/net/(wireless|mac80211|qrtr)/' | sort > "$tmp/has.$v"
  # The pack is in the ISO whole: its first 96 bytes are found once, and the rest follows.
  if [ -s "$d/rootfs/$conf" ] && python3 -c 'import sys
iso, pack = (open(f, "rb").read() for f in sys.argv[1:])
at = iso.find(pack[:96])
sys.exit(at < 0 or iso[at:at + len(pack)] != pack)' "$d/$PRODUCT_ID.iso" "$d/net-pack.img"; then
    ok "$v: the ISO has the network pack $(sed -n 's/^FILE=//p' "$d/rootfs/$conf"), $(stat -c %s "$d/net-pack.img") bytes"
  else
    bad "$v: the network pack is not in the ISO"
  fi
done
if [ "$(wc -l < "$tmp/has.core-hw")" -gt 300 ] && cmp -s "$tmp/has.core-hw" "$tmp/has.desktop"; then
  ok "core-hw and desktop have the same network drivers and firmware ($(wc -l < "$tmp/has.core-hw") files)"
else
  bad "core-hw and desktop differ in: $(diff "$tmp/has.core-hw" "$tmp/has.desktop" | head -n 20 | tr '\n' ' ')"
fi
own=$(dir "$VARIANT")/rootfs
if [ -d "$own" ] && [ -z "$(find "$own" -name '*net-pack*')" ] && [ -z "$(find "$own/lib/firmware" ! -type d)" ]; then
  ok "$VARIANT has no network pack and no firmware"
else
  bad "$VARIANT has a network pack or firmware"
fi
# The pack belongs to the medium: what the installer copies to the disk (T11.21) has none of it.
for v in core-hw desktop; do
  if [ -d "$(dir "$v")/rootfs/usr/share/os/installed/etc" ] && [ -z "$(find "$(dir "$v")/rootfs/usr/share/os/installed" -name '*net-pack*')" ]; then
    ok "$v: the files for the installed system have nothing of the network pack"
  else
    bad "$v: the files for the installed system are missing or have something of the network pack"
  fi
done

echo "== the time to OS-READY from the ISO"
machine=$(machine_secs)
echo "core-vm, the measure of this runner: OS-READY after ${machine:-?} s, the faster of two boots"
for way in CD-ROM USB; do
  case $way in CD-ROM) as= ;; USB) as=1 ;; esac
  out=$(ISO_AS_DISK=$as test/boot.sh "$iso"); rc=$?
  secs=$(printf '%s\n' "$out" | sed -n 's/^OS-READY after \([0-9.]*\)s$/\1/p')
  if verdict=$(in_time "$secs" "$machine") && [ "$rc" -eq 0 ]; then
    ok "$way: test/boot.sh $iso: $verdict"
  else
    bad "$way: test/boot.sh $iso: exit $rc, $verdict"
  fi
done

# In the guest: the network devices with hardware behind them, the card, its driver and the
# address. A card that no service has configured by then is asked to with udhcpc: which
# service does that for which card is not this test's subject.
cat > "$tmp/card.sh" <<'E1'
n=0; dev=
while [ -z "$dev" ] && [ $n -lt 40 ]; do
  for i in /sys/class/net/*; do [ -e "$i/device/driver" ] && [ "${i##*/virtio}" = "$i" ] && dev=${i##*/}; done
  [ -n "$dev" ] || sleep 0.5; n=$((n + 1))
done
[ -n "$dev" ] || { echo "no network device"; ls -l /sys/class/net; exit 3; }
d=$(readlink -f /sys/class/net/$dev/device)
if [ -e "$d/vendor" ]; then id=$(cat $d/vendor $d/device | sed 's/^0x//' | tr '\n' ':')
else id=$(cat $d/../idVendor $d/../idProduct | tr '\n' ':'); fi
drv=$(readlink $d/driver); drv=${drv##*/}
echo "card ${id%:} device $dev driver $drv"
m=$(readlink -f $d/driver/module); m=${m##*/}
lsmod | grep "^$m " && echo "module $m loaded"
addr() { ip -4 -o addr show dev $dev | sed -n 's/.* inet \([0-9.]*\).*/\1/p'; }
n=0; while [ -z "$(addr)" ] && [ $n -lt 40 ]; do sleep 0.5; n=$((n + 1)); done
by=boot
[ -n "$(addr)" ] || { by=udhcpc; ip link set $dev up; udhcpc -i $dev -n -q -t 10 >/dev/null 2>&1; }
echo "address $(addr) by $by"
n=0; while [ -n "${WAIT_PACK:-}" ] && ! grep -qs '^/dev/' /run/net-pack/log && [ $n -lt 40 ]; do sleep 0.5; n=$((n + 1)); done
echo "pack: $(cat /run/net-pack/log 2>&1 | tr '\n' ';')"
[ -e /run/net-pack/ready ] && echo "pack ready"
echo "network drivers loaded: $(cd /lib/modules/$(uname -r) && lsmod | while read -r l x; do
  grep -oE "^[^:]*/drivers/net/[^:]*/$(echo $l | sed 's/_/[-_]/g')[.]ko:" modules.dep; done | sed 's|.*/||; s|[.]ko:||' | sort | tr '\n' ' ')"
echo "wireless: $(modprobe pci:v00008086d00002723sv00008086sd00000084bc02sc80i00 2>/dev/null; lsmod | grep -c '^iwlwifi ')"
E1
# card <what> <image> <card> <id> <driver> <module>: boot the image with that card; the
# output stays in $tmp/out.
card() {
  NET=1 NET_MODEL=$3 IMAGE=$2 test/run.sh "WAIT_PACK=${WAIT_PACK-1}
$(cat "$tmp/card.sh")" </dev/null > "$tmp/out" 2>&1
  rc=$?
  sed "s/^/$1 $3: /" "$tmp/out"
  if [ "$rc" -eq 0 ] && grep -qE "^card $4 device [a-z0-9]+ driver ($5)\$" "$tmp/out" \
    && grep -qE "^module ($6) loaded\$" "$tmp/out" && grep -qE '^address 10[.]0[.]2[.][0-9]+ by ' "$tmp/out"; then
    ok "$1, $3: $(grep '^card ' "$tmp/out"), $(grep '^module ' "$tmp/out"), $(grep '^address ' "$tmp/out")"
  else
    bad "$1, $3: the card is not named, has no driver or no address (exit $rc)"
  fi
}
# wireless <what> <0|1>: is there a pack and a wireless driver, as wanted?
wireless() {
  if [ "$2" = "$(grep -c '^pack ready$' "$tmp/out")" ] && grep -qx "wireless: $2" "$tmp/out"; then
    case $2 in 1) ok "$1: the network pack is mounted and iwlwifi loads by the name of a card" ;;
      0) ok "$1: no network pack and no wireless driver" ;; esac
  else
    bad "$1: wanted $2 network pack and wireless driver"
  fi
}

echo "== the cards, booted from the ISO"
card CD-ROM "$iso" e1000e 8086:10d3 e1000e e1000e
wireless CD-ROM 1
# No driver without its hardware, from the UKI or from the pack.
if grep -qx 'network drivers loaded: e1000e ' "$tmp/out"; then ok "CD-ROM: of all the network drivers only e1000e is loaded"
else bad "CD-ROM: not only e1000e is loaded: $(grep '^network drivers' "$tmp/out")"; fi
card CD-ROM "$iso" igb 8086:10c9 igb igb
card CD-ROM "$iso" rtl8139 10ec:8139 '8139cp|8139too' '8139cp|8139too'
card CD-ROM "$iso" vmxnet3 15ad:07b0 vmxnet3 vmxnet3
ISO_AS_DISK=1; export ISO_AS_DISK
card USB "$iso" usb-net 0525:a4a2 'cdc_ether|cdc_subset|rndis_host' 'cdc_ether|cdc_subset|rndis_host'
wireless USB 1
unset ISO_AS_DISK

echo "== the UKI alone, and a pack that was changed"
WAIT_PACK=
card UKI "$uki" e1000e 8086:10d3 e1000e e1000e
wireless UKI 0
unset WAIT_PACK
# changed <first|deep|label>: a copy of the ISO with that changed, in $tmp/changed.iso.
if guest_check; then ok "test/guest-check is built, and its unit tests pass"; else bad "test/guest-check is built, and its unit tests pass"; fi
changed() { out/test/guest-check net-pack-copy root 1 "$iso" "$hw/net-pack.img" "$tmp/changed.iso" "$1" || bad "no copy of the ISO with another $1"; }
# inside <part of test/guest-check> <image>: runs it in that image.
inside() {
  EXTRA_DISK=out/test/guest-check IMAGE=$2 test/run.sh "install -m 755 /dev/vda /tmp/guest-check && /tmp/guest-check $1 root 1" </dev/null > "$tmp/out" 2>&1
  rc=$?
  if [ "$rc" -eq 0 ] && grep -qx 'guest-check: the end, every check passed' "$tmp/out"; then
    grep -E '^ok   - ' "$tmp/out"; ok "test/guest-check $1 ran to its end with every check passing"
  else
    tail -n 30 "$tmp/out"; bad "test/guest-check $1 ran to its end with every check passing (exit $rc)"
  fi
}
changed first
card changed "$tmp/changed.iso" e1000e 8086:10d3 e1000e e1000e
wireless "changed" 0
if grep -q '^pack: .*not the pack of this image' "$tmp/out"; then ok "changed: the reason is in /run/net-pack/log"; else bad "changed: no reason in /run/net-pack/log"; fi
rm -f "$tmp/changed.iso"

echo "== the network pack: its last step fails, a byte deep in it is changed, the medium is another one"
inside net-pack "$iso"
changed deep; inside net-pack-changed "$tmp/changed.iso"
changed label; inside net-pack-other "$tmp/changed.iso"
rm -f "$tmp/changed.iso"

echo "== the firmware the network modules ask for"
IMAGE=$iso test/run.sh '
n=0; while [ ! -e /run/net-pack/ready ] && [ $n -lt 40 ]; do sleep 0.5; n=$((n + 1)); done
cd /lib/modules/$(uname -r) || exit 3
for m in $(find kernel pack/kernel -name "*.ko" | grep -E "/drivers/net/|kernel/net/"); do
  modinfo -F firmware "$PWD/$m" | sed "s|^|ASK $(basename "$m" .ko) |"
done
(cd /lib/firmware && find . ! -type d) | sed "s|^[.]/|HAVE |"
(cd "$(cat /sys/module/firmware_class/parameters/path)" && find . ! -type d) | sed "s|^[.]/|HAVE |"
for l in /usr/share/licenses/linux-firmware /run/net-pack/fs/licences; do
  while IFS="$(printf "\t")" read -r f t; do [ -s "$l/$t" ] && echo "LICENCE $f"; done < "$l/FILES"
done' </dev/null > "$tmp/firmware" 2>&1 || bad "cannot list the firmware in the running system"
cat > "$tmp/compare.py" <<'E1'
import fnmatch, sys
ask, have, licence = set(), set(), set()
for line in open(sys.argv[1]):
    word = line.rstrip("\n").split(" ", 1)
    if word[0] == "ASK": ask.add(tuple(word[1].split(" ", 1)))
    if word[0] == "HAVE": have.add(word[1].removesuffix(".zst"))
    if word[0] == "LICENCE": licence.add(word[1])
exceptions, bad = [], 0
for line in open(sys.argv[2]):
    if not line.strip() or line.startswith("#"): continue
    glob, _, reason = line.rstrip("\n").partition("#")
    if not reason.strip(): print("no reason:", glob); bad = 1
    exceptions.append(glob.strip())
def match(name, glob): return fnmatch.fnmatchcase(name, glob)
missing = excepted = 0
for module, name in sorted(ask):
    if name in have or any(match(h, name) for h in have): continue
    if any(match(name, e) for e in exceptions): excepted += 1; continue
    print(f"missing: {module} asks for {name}"); missing += 1
for h in sorted(have - licence): print("no licence:", h); bad = 1
print(f"{len({m for m, _ in ask})} modules ask for {len(ask)} files; {len(have)} files on the medium; "
      f"{excepted} names excepted; {missing} missing")
sys.exit(1 if missing or bad or len(ask) < 100 or len(have) < 100 else 0)
E1
if python3 "$tmp/compare.py" "$tmp/firmware" recipe/firmware-net.except > "$tmp/result"; then
  ok "firmware: $(tail -n 1 "$tmp/result"), each file with its licence"
else
  bad "firmware: the names, the files and the exceptions do not agree"; cat "$tmp/result"
fi
# The same check with a file taken away, and with an exception taken away.
grep -v '^HAVE rtl_nic/rtl8168h-2.fw' "$tmp/firmware" > "$tmp/firmware.less"
grep -v '^iwlwifi-6000-6' recipe/firmware-net.except > "$tmp/except.less"
for pair in "firmware.less recipe/firmware-net.except rtl_nic/rtl8168h-2.fw" "firmware $tmp/except.less iwlwifi-6000-6.ucode"; do
  set -- $pair
  if ! python3 "$tmp/compare.py" "$tmp/$1" "$2" > "$tmp/result" && [ "$(grep -c '^missing: ' "$tmp/result")" -eq 1 ] \
    && grep -q "^missing: .* asks for $3\$" "$tmp/result"; then
    ok "firmware: the check fails without $3"
  else
    bad "firmware: the check does not fail without $3"
  fi
done

[ "$fail" -eq 0 ] && echo "PASS - net-medium" || echo "FAIL - net-medium"
exit $fail
