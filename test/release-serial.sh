#!/bin/sh
# T09.11 / F4: check the explicit build flag and the exact serial-autologin
# token on the host. Then test the actual baked-in UEFI command lines and boot
# both the CI test image and a release ISO made from a deliberately stale test UKI.
# --host runs the host-side checks without Docker, images or KVM.
set -eu
cd "$(dirname "$0")/.."
ROOT=$PWD
unset VARIANT BUILD_VERIFY BUILD_EPOCH
. ./recipe.conf
variant_cmdline() {
  suffix=$(printf %s "$1" | tr - _)
  eval "printf '%s' \"\${CMDLINE_$suffix-\$CMDLINE}\""
}
default_cmdline=$(variant_cmdline "$VARIANT")
case "${1:-}" in
  '') [ "$#" -eq 0 ] || exit 2 ;;
  --host) [ "$#" -eq 1 ] || exit 2 ;;
  *) echo "usage: $0 [--host]" >&2; exit 2 ;;
esac
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*" >&2; exit 1; }
check() { desc=$1; shift; "$@" && ok "$desc" || bad "$desc"; }
reject() {
  desc=$1; want=$2; shift 2
  rc=0; msg=$("$@" 2>&1) || rc=$?
  [ "$rc" -eq 2 ] && printf '%s\n' "$msg" | grep -qF "$want" || bad "$desc: exit $rc: $msg"
  ok "$desc"
}
tmp=$(mktemp -d)
work=
cleanup() { rm -rf "$tmp"; [ -z "$work" ] || rm -rf "$work"; }
trap cleanup EXIT
mkdir -p "$tmp/bin"
cp build.sh recipe.conf "$tmp/"
cat > "$tmp/bin/docker" <<'EOF'
#!/bin/sh
printf '%s\n' "$@"
EOF
chmod +x "$tmp/bin/docker"
# Force only the platform branch in this fixture; retain the production flag validation,
# recipe reading, variant selection and command forwarding (no actual Docker invocation).
sed 's/^in_alpine() { .*; }/in_alpine() { return 1; }/' "$tmp/build.sh" > "$tmp/off-alpine.sh"
host_build() { PATH="$tmp/bin:$PATH" sh "$tmp/off-alpine.sh" "$@"; }
out=$(unset TEST_IMAGE; host_build efi)
check "unset TEST_IMAGE forwards the release mode into Docker" test "$(printf '%s\n' "$out" | grep '^TEST_IMAGE=')" = TEST_IMAGE=0
out=$(TEST_IMAGE=0 host_build iso)
check "explicit release mode is forwarded" test "$(printf '%s\n' "$out" | grep '^TEST_IMAGE=')" = TEST_IMAGE=0
out=$(TEST_IMAGE=1 host_build all)
check "only explicit TEST_IMAGE=1 forwards the test mode" test "$(printf '%s\n' "$out" | grep '^TEST_IMAGE=')" = TEST_IMAGE=1
for invalid in '' yes 2 01; do
  reject "invalid TEST_IMAGE '$invalid' is refused" "TEST_IMAGE must be 0" env TEST_IMAGE="$invalid" sh "$tmp/off-alpine.sh" efi
done
sed 's/^CMDLINE=.*/CMDLINE="console=ttyS0 os.test=1"/' recipe.conf > "$tmp/recipe.conf"
reject "recipe check refuses a baked-in test flag" "os.test is reserved" env TEST_IMAGE=0 sh "$tmp/off-alpine.sh" check
reject "even test mode refuses the flag in the recipe" "os.test is reserved" env TEST_IMAGE=1 sh "$tmp/off-alpine.sh" iso
sed -e 's/^HOSTNAME=.*/HOSTNAME=os.test=1/' -e 's/^CMDLINE=.*/CMDLINE="$HOSTNAME"/' recipe.conf > "$tmp/recipe.conf"
reject "effective cmdline refuses the flag after variable expansion" "os.test is reserved" env TEST_IMAGE=0 sh "$tmp/off-alpine.sh" efi

# Run the real autologin gate against a private cmdline and a getty argument recorder.
cat > "$tmp/bin/getty" <<'EOF'
#!/bin/sh
printf '%s\n' "$@"
EOF
chmod +x "$tmp/bin/getty"
sed -e "s|/proc/cmdline|$tmp/cmdline|g" -e "s|/sbin/getty|$tmp/bin/getty|g" overlay/usr/libexec/os/autologin > "$tmp/autologin"
gate() { sh "$tmp/autologin"; }
printf '%s\n' 'quiet os.test=1 console=ttyS0' > "$tmp/cmdline"
out=$(gate)
check "the exact test token selects passwordless serial autologin" test "$(printf '%s\n' "$out" | grep -x -- '-n')" = -n
for cmdline in 'quiet' 'os.test=0' 'os.test=10' 'osXtest=1' 'foo=os.test=1' 'os.test=1x'; do
  printf '%s\n' "$cmdline" > "$tmp/cmdline"
  check "serial gate uses normal getty for '$cmdline'" test "$(gate)" = "$(printf '%s\n' -L 115200 ttyS0 vt100)"
done
rm "$tmp/cmdline"
check "missing cmdline is fail-closed" test "$(gate)" = "$(printf '%s\n' -L 115200 ttyS0 vt100)"
# run.sh's serial priming sees a real login quickly without mistaking it for a shell.
# Exercise its branch with a fake terminal as well as the real firmware boots below.
python3 - <<'EOF'
import re
import sys
sys.path.insert(0, "test")
import qemu

class Terminal:
    def __init__(self, shell):
        self.shell = shell
        self.sent = []
    def send(self, command):
        self.sent.append(command)
    def text(self):
        return "host login: " if not self.shell else ""
    def wait_for(self, regex, timeout, start=0):
        return re.search(regex, "SYNC42 QUIET42") if self.shell else None

login = Terminal(False)
assert not qemu.prime(login, stop_at_login=True) and len(login.sent) == 1
print("ok   - run.sh stops after the first unsuccessful probe at a real login prompt")
shell = Terminal(True)
assert qemu.prime(shell, stop_at_login=True) and len(shell.sent) == 3
print("ok   - run.sh primes a test shell as before")
EOF
sed 's/^CMDLINE_core_hw=.*/CMDLINE_core_hw="quiet os.test=1"/' recipe.conf > "$tmp/recipe.conf"
reject "recipe check refuses a variant test flag even for the default variant" "os.test is reserved" env TEST_IMAGE=0 sh "$tmp/off-alpine.sh" check
sed -e 's/^HOSTNAME=.*/HOSTNAME=os.test=1/' -e 's/^CMDLINE_core_hw=.*/CMDLINE_core_hw="$HOSTNAME"/' recipe.conf > "$tmp/recipe.conf"
reject "selected variant expansion cannot embed the test flag" "os.test is reserved" env VARIANT=core-hw TEST_IMAGE=0 sh "$tmp/off-alpine.sh" efi
check "linux-virt recipe cmdline stays unchanged" test "$(variant_cmdline core-vm)" = "$CMDLINE"
for v in core-hw desktop; do
  check "$v recipe default contains all six D09.11 parameters" test "$(variant_cmdline "$v")" = "$CMDLINE lockdown=integrity init_on_alloc=1 slab_nomerge page_alloc.shuffle=1 vsyscall=none randomize_kstack_offset=on"
done

[ "${1:-}" != --host ] || exit 0

# Check the actual .cmdline section, not unrelated strings somewhere in the UKI.
cmdline_of() {
  objcopy -O binary --only-section=.cmdline "$1" "$tmp/section" &&
    [ -s "$tmp/section" ] && tr -d '\000' < "$tmp/section"
}
dir() { if [ "$1" = "$VARIANT" ]; then echo out; else echo "out/$1"; fi; }
for v in $VARIANTS; do
  uki=$(dir "$v")/$PRODUCT_ID.efi
  check "$v CI UKI embeds exactly the recipe cmdline and test flag" test "$(cmdline_of "$uki")" = "$(variant_cmdline "$v") os.test=1"
done

# An isolated, deliberately stale build output. Copy the existing kernel/initrd and
# the pinned build-tool inputs only; no real release keys and no rebuild of the rootfs.
# Do not replace the images that the remaining CI checks or the developer use.
mkdir -p out/test
work=$(mktemp -d "$ROOT/out/test/release-serial.XXXXXX")
mkdir -p "$work/out/kernel" "$work/out/.cache/apk" "$work/recipe" "$work/templates" "$work/keys"
cp build.sh recipe.conf "$work/"
cp recipe/tools.lock "$work/recipe/"
cp templates/os-release.in "$work/templates/"
cp -a keys/alpine "$work/keys/"
cp out/initrd.img out/"$PRODUCT_ID.efi" "$work/out/"
cp out/kernel/vmlinuz "$work/out/kernel/"
awk 'NF == 3 && $1 !~ /^#/ {print $1 "-" $2 ".apk"}' recipe/tools.lock |
while IFS= read -r apk; do
  if [ -f "out/.cache/apk/$apk" ]; then cp "out/.cache/apk/$apk" "$work/out/.cache/apk/"; fi
done
uki="$work/out/$PRODUCT_ID.efi"
iso="$work/out/$PRODUCT_ID.iso"
check "the release build starts with a stale test UKI" test "$(cmdline_of "$uki")" = "$default_cmdline os.test=1"
epoch=$(git log -1 --format=%ct)
if ! (cd "$work" && unset TEST_IMAGE && SOURCE_DATE_EPOCH="$epoch" ./build.sh iso) > "$tmp/build.log" 2>&1; then
  cat "$tmp/build.log"
  bad "default build.sh iso succeeds with a stale test UKI"
fi
check "default ISO build replaces its stale test UKI with the release cmdline" test "$(cmdline_of "$uki")" = "$default_cmdline"
check "release ISO exists" test -s "$iso"

# Both modes must boot through firmware, not the direct-kernel override.
unset DIRECT NET EXTRA_DISK EXTRA_DISK2 ISO_AS_DISK LIVE_FIRST
out=$(IMAGE="$ROOT/out/$PRODUCT_ID.efi" test/run.sh 'id -u; cat /proc/cmdline') || bad "the CI test UKI has a working serial shell"
check "the explicit test image retains the root shell" test "$(printf '%s\n' "$out" | head -n 1)" = 0
check "the test image really booted with os.test=1" grep -Eq '(^|[[:space:]])os[.]test=1([[:space:]]|$)' <<EOF
$out
EOF
for release in "$uki" "$iso"; do
  rc=0
  IMAGE="$release" test/run.sh 'printf "%s\n" RELEASE-SHELL-MARKER' > "$tmp/release.log" 2>&1 || rc=$?
  if [ "$rc" -eq 1 ] && grep -q '^FAIL: no shell on the serial console' "$tmp/release.log" &&
    grep -Eq '(^|[[:space:]])login:' "$tmp/release.log" && ! grep -qF RELEASE-SHELL-MARKER "$tmp/release.log"; then
    ok "release ${release##*.}: test/run.sh saw an actual login prompt and no shell"
  else
    cat "$tmp/release.log"
    bad "release ${release##*.}: expected login prompt and refused shell (rc=$rc)"
  fi
done
