# Shared by boot.sh and run.sh: run qemu.py in the <PRODUCT_ID>-qemu container.
# Usage: qemu_py <image> <mode> [args...]. Needs docker and /dev/kvm; nothing is installed on the host.
# EXTRA_DISK=<path to raw image> (env var, optional): attaches that file as an extra virtio
# disk (/dev/vda in the guest; the ESP becomes /dev/vdb), e.g. to test mounting a filesystem other than the rootfs/ESP.
# EXTRA_DISK2=<path to raw image> (env var, optional, only with EXTRA_DISK; T11.3): a second
# extra virtio disk, after the first one (the ESP then comes third). Which name each disk
# gets in the guest is for the test to find out (by size), not to assume.
# EXTRA_BUS=usb (env var, optional, only with EXTRA_DISK; F120): that disk is a USB stick, and
# not a virtio disk; the kernel looks at such a disk only some time after it has seen it.
# BAD_SECTOR=<n> (env var, optional, only with EXTRA_DISK2; F141): every read of that second
# disk's sector n (of 512 bytes) ends with an I/O error, in the guest, the way a bad disk does.
# DIRECT=1 (env var, optional): -kernel/-initrd direct boot, skipping OVMF/UEFI (T10.2);
# needs out/kernel/vmlinuz and out/initrd.img (built by ./build.sh rootfs). The harness
# explicitly supplies os.test=1 in this mode; an actual UEFI boot uses its UKI cmdline.
# CMDLINE_MORE=<parameters> (env var, optional, with DIRECT=1; F120): added to the kernel's command line.
# NET=1 (env var, optional, T03.12): user-mode (slirp) virtio-net NIC instead of no NIC.
# NET_MODEL=<QEMU's name of a card> (env var, optional, with NET=1, T02.17): e1000e, igb,
# rtl8139, vmxnet3 or usb-net (a USB adapter) instead of virtio-net.
# LIVE_FIRST=1 (env var, optional, T10.11): the firmware boots the live image whatever
# EXTRA_DISK holds. Needed as soon as that disk has a boot loader of its own (an installed
# disk): without it the firmware chooses between the two.
# DISK_BUS=virtio|nvme (env var, optional, T02.3): the bus of the disk an .efi image is
# booted from (default virtio).
# Secrets are passed by file, never as a string (F30): an environment variable given to
# `docker run -e` is on docker's argv and in the container's metadata. The variables
# below carry paths only; each file must be inside this repository checkout (in practice
# out/test, git-ignored), which the container sees as /work.
# PASSPHRASE_FILE=<file> (env var, optional, T02.15): holds the LUKS passphrase the "diskboot"
# and "desktopboot" modes of qemu.py type at the serial console's passphrase prompt. In
# "run" mode (T10.11) it is typed when the command runs `cryptsetup` and that asks for it.
# LOGIN_USER=<name>, LOGIN_PASS_FILE=<file> (env vars, optional, T11.1): with diskboot's
# optional [cmd] argument, the account qemu.py logs in as before running <cmd>.
# NEW_PASS_FILE=<file> (env var, optional, T05.13): with diskboot's [cmd], the password that
# account changes to when <cmd> runs `passwd`; qemu.py types the old one and this one.
# CONFIRM_PROMPT=<regular expression> (env var, optional, T05.2): with diskboot's [cmd], a
# question <cmd> asks on the tty that qemu.py answers with "y" each time it appears.
# GUEST_FILES="<file>:<guest path> ..." (env var, optional, "run" mode): small files (2 KiB
# at most, no blanks or colons in either path) qemu.py copies into the guest, mode 600,
# before the command runs - how a test hands a passphrase file to the guest.
# BOOT_TIMEOUT=/CMD_TIMEOUT=<seconds> (env vars, optional, default 60 each): qemu.py's own
# timeouts, raised by mkinstalled.sh for the one long `apk add` into a target disk.
# RTC=<date> (env var, optional, T03.5): the hardware clock starts at this date (2000-01-01,
# UTC) and not at the right time: a machine whose clock has lost its battery.
# MEM=<qemu -m size> (default 2G), SMOKE_TIMEOUT=<seconds> (default 120, per SMOKE-STEP),
# COMMIT_SHA=/RUN_DATE=<string> (T10.13): used by qemu.py's desktopboot mode.
# FILM_SLOW=<factor> (env var, optional, F80): stretches the waits of the film mode.
# FILM_MORE_STARTS=<n> (env var, optional, F80): after a film, n starts more up to the login.
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
# The tag carries a hash of test/Dockerfile, so a changed Dockerfile builds a new image
# instead of reusing a stale one (T10.13 added a QEMU display module).
QEMU_IMAGE=$PRODUCT_ID-qemu:$(sha256sum "$TESTDIR/Dockerfile" | cut -c1-12)

# work_path <file>: the path of <file> as the container sees it (under /work).
work_path() {
  wp_root=$(realpath "$ROOT") && wp_file=$(realpath "$1") || return 1
  case "$wp_file" in
    "$wp_root"/*) echo "/work/${wp_file#"$wp_root"/}" ;;
    *) echo "not inside $wp_root (the container cannot read it): $1" >&2; return 1 ;;
  esac
}

# guest_check: builds test/guest-check, which the machines of some tests run (qemu.py), into
# out/test. Says what went wrong if it fails.
guest_check() {
  gc_said=$("$ROOT/build.sh" guest-check 2>&1) || { printf '%s\n' "$gc_said" | tail -n 40; return 1; }
}

# F33(e): a subshell keeps the container's cleanup traps and temporary variables
# inside this call, including when a caller invokes qemu_py directly.
qemu_py() (
  img=$1; mode=$2; shift 2
  [ -e "$img" ] || { echo "no such image: $img" >&2; return 1; }
  docker image inspect $QEMU_IMAGE >/dev/null 2>&1 || docker build -q -t $QEMU_IMAGE "$TESTDIR" >/dev/null || return 1
  mkdir -p "$ROOT/out/test"
  name=$PRODUCT_ID-qemu-$$
  # '|| true': under set -e a failing trap command (the container has already gone) would
  # replace the script's exit status with its own.
  trap 'docker kill "$name" >/dev/null 2>&1 || true' EXIT INT TERM
  extra_disk_mount=""
  extra_disk_env=""
  if [ -n "${EXTRA_DISK:-}" ]; then
    [ -e "$EXTRA_DISK" ] || { echo "no such file: $EXTRA_DISK" >&2; return 1; }
    extra_disk_mount="-v $(realpath "$EXTRA_DISK"):/image/extra-disk.img"
    extra_disk_env="-e EXTRA_DISK=/image/extra-disk.img -e EXTRA_BUS=${EXTRA_BUS:-}"
  fi
  if [ -n "${EXTRA_DISK2:-}" ]; then
    [ -n "${EXTRA_DISK:-}" ] || { echo "EXTRA_DISK2 needs EXTRA_DISK" >&2; return 1; }
    [ -e "$EXTRA_DISK2" ] || { echo "no such file: $EXTRA_DISK2" >&2; return 1; }
    extra_disk_mount="$extra_disk_mount -v $(realpath "$EXTRA_DISK2"):/image/extra-disk2.img"
    extra_disk_env="$extra_disk_env -e EXTRA_DISK2=/image/extra-disk2.img -e BAD_SECTOR=${BAD_SECTOR:-}"
  fi
  passphrase_file=""
  if [ -n "${PASSPHRASE_FILE:-}" ]; then
    [ -f "$PASSPHRASE_FILE" ] || { echo "no such file: $PASSPHRASE_FILE" >&2; return 1; }
    passphrase_file=$(work_path "$PASSPHRASE_FILE") || return 1
  fi
  login_pass_file=""
  if [ -n "${LOGIN_PASS_FILE:-}" ]; then
    [ -f "$LOGIN_PASS_FILE" ] || { echo "no such file: $LOGIN_PASS_FILE" >&2; return 1; }
    login_pass_file=$(work_path "$LOGIN_PASS_FILE") || return 1
  fi
  new_pass_file=""
  if [ -n "${NEW_PASS_FILE:-}" ]; then
    [ -f "$NEW_PASS_FILE" ] || { echo "no such file: $NEW_PASS_FILE" >&2; return 1; }
    new_pass_file=$(work_path "$NEW_PASS_FILE") || return 1
  fi
  guest_files=""
  for gf in ${GUEST_FILES:-}; do
    gf_src=${gf%%:*}
    [ -f "$gf_src" ] || { echo "GUEST_FILES: no such file: $gf_src" >&2; return 1; }
    gf_work=$(work_path "$gf_src") || return 1
    guest_files="$guest_files $gf_work:${gf#*:}"
  done
  direct_flag=""
  [ -n "${DIRECT:-}" ] && direct_flag="--direct"
  net_flag=""
  [ -n "${NET:-}" ] && net_flag="--net"
  # diskboot (T02.15) / desktopboot (T10.13) attach <img> itself as a plain QEMU disk, not a
  # vvfat-wrapped .efi: QEMU needs it read-write (mount options other than :ro below), not
  # just to boot it.
  img_mount=:ro
  # "drive" (T08.1): a script of its own (test/login.py), which boots an installed disk too.
  case "$mode" in diskboot | desktopboot | drive | keyboard) img_mount= ;; esac
  # No --init needed: qemu.py kills QEMU in a finally block; the trap kills the container itself.
  # No --network flag here: the container keeps Docker's default bridge network, which is what
  # lets QEMU's slirp NIC (NET=1) reach the host's network / the internet.
  docker run --rm --name "$name" --device /dev/kvm \
    -e HOST_UID="$(id -u)" -e HOST_GID="$(id -g)" \
    -e ISO_AS_DISK="${ISO_AS_DISK:-}" \
    -e LIVE_FIRST="${LIVE_FIRST:-}" -e DISK_BUS="${DISK_BUS:-}" -e RTC="${RTC:-}" \
    -e NET_MODEL="${NET_MODEL:-}" \
    -e CMDLINE="$CMDLINE os.test=1${CMDLINE_MORE:+ $CMDLINE_MORE}" \
    -e PASSPHRASE_FILE="$passphrase_file" \
    -e LOGIN_USER="${LOGIN_USER:-}" -e LOGIN_PASS_FILE="$login_pass_file" \
    -e NEW_PASS_FILE="$new_pass_file" \
    -e CONFIRM_PROMPT="${CONFIRM_PROMPT:-}" \
    -e GUEST_FILES="$guest_files" \
    -e BOOT_TIMEOUT="${BOOT_TIMEOUT:-60}" -e CMD_TIMEOUT="${CMD_TIMEOUT:-60}" \
    -e MEM="${MEM:-2G}" -e SMOKE_TIMEOUT="${SMOKE_TIMEOUT:-120}" \
    -e FILM_SLOW="${FILM_SLOW:-}" -e FILM_MORE_STARTS="${FILM_MORE_STARTS:-}" -e COMMIT_SHA="${COMMIT_SHA:-}" -e RUN_DATE="${RUN_DATE:-}" \
    $extra_disk_env \
    -v "$ROOT":/work -v "$(realpath "$img")":/image/"$(basename "$img")"$img_mount $extra_disk_mount \
    $QEMU_IMAGE python3 /work/test/qemu.py "$mode" /image/"$(basename "$img")" "$@" $direct_flag $net_flag
)

# The bound on the time to OS-READY (T02.3), for every test that judges it (F88). Runners
# differ by a third and more, so a time over the bound is held against the time core-vm takes
# on the same runner. A test does:
#   machine=$(machine_secs)                     # once: two boots of core-vm
#   if verdict=$(in_time "$secs" "$machine"); then ok "...: $verdict"; else bad "...: $verdict"; fi
# The numbers, from the six runs of 2026-12-26 that booted both images on one runner since
# T03.9 (test/boot-time-test.sh has them): core-hw / core-vm is 1.39 to 1.60 without a network
# card (mean 1.50) and 1.57 to 1.70 with one (mean 1.64, standard deviation 0.05). The limit is
# that mean, three deviations, and what rounding both times to 0.1 s can add.
# core-vm itself took 2.3 to 3.2 s in 16 runs. Over MACHINE_LIMIT it is no measure any more:
# what holds up both images alike would otherwise pass as a slow runner.
READY_LIMIT=5     # seconds to OS-READY
RATIO_LIMIT=1.85  # times core-vm's
MACHINE_LIMIT=4   # seconds, core-vm

# machine_secs: the faster of two boots of core-vm, without a network card, in seconds.
# Prints nothing, with exit status 1, if one of them does not reach OS-READY.
machine_secs() {
  ms_uki=out/core-vm/$PRODUCT_ID.efi
  [ "$VARIANT" != core-vm ] || ms_uki=out/$PRODUCT_ID.efi
  for ms_n in 1 2; do
    env -u NET -u DISK_BUS -u DIRECT -u EXTRA_DISK -u EXTRA_DISK2 -u ISO_AS_DISK -u LIVE_FIRST \
      "$TESTDIR/boot.sh" "$ROOT/$ms_uki"
  done | sed -n 's/^OS-READY after \([0-9.]*\)s$/\1/p' | sort -n |
    awk 'NR == 1 { s = $1 } END { if (NR != 2) exit 1; print s }'
}

# in_time <seconds to OS-READY> <seconds of machine_secs>: prints the verdict with both
# numbers. Exit status 0 if the time is under the bound, or over it on a slow runner.
in_time() {
  awk -v s="$1" -v m="$2" -v l="$READY_LIMIT" -v r="$RATIO_LIMIT" -v c="$MACHINE_LIMIT" 'BEGIN {
    number = "^[0-9]+([.][0-9]+)?$"
    if (s !~ number || s + 0 == 0) { print "no time to OS-READY"; exit 1 }
    known = m ~ number && m + 0 > 0
    here = known ? sprintf("core-vm takes %s s on this runner, ratio %.2f", m, s / m) : "core-vm gave no time on this runner"
    if (s + 0 < l + 0) { printf "OS-READY in %s s (under %s s; %s)\n", s, l, here; exit 0 }
    printf "OS-READY in %s s, not under %s s; %s: ", s, l, here
    if (!known) { print "nothing to judge the runner by"; exit 1 }
    if (m + 0 > c + 0) { printf "over %s s it is no measure, the runner or both images are slow\n", c; exit 1 }
    if (s / m > r + 0) { printf "over %s, the image is slow\n", r; exit 1 }
    printf "up to %s is usual, the runner is slow\n", r
  }'
}

# What a network card may add to the time to OS-READY: the boot does not wait for the network
# (F17). A slow runner stretches that too (F91), so over the margin the ratio is judged. In 19
# runs of 2026-12-27 a card added 0.3 to 0.6 s to core-hw and 0.7 to 1.5 s to desktop, whose
# image is three times the size: most of it is the firmware's, which reads the image more
# slowly with a card, and does not get less when the system itself starts faster (T03.2). DHCP
# in the boot runlevel cost 3.5 s (F17). The ratio alone would let a card hold a long boot by
# seconds: from CARD_CAP on it is too much whatever the ratio.
CARD_MARGIN=2    # seconds, between the faster of two boots each way
CARD_RATIO=1.2   # times the time without a card
CARD_CAP=3       # seconds

# card_in_time <seconds with a card> <seconds without>: prints the verdict with both numbers.
# Exit status 0 if the card adds less than the margin, or less than the cap in the usual ratio.
card_in_time() {
  awk -v w="$1" -v a="$2" -v g="$CARD_MARGIN" -v r="$CARD_RATIO" -v c="$CARD_CAP" 'BEGIN {
    number = "^[0-9]+([.][0-9]+)?$"
    if (w !~ number || a !~ number || a + 0 == 0) { print "no time to OS-READY with a card or without"; exit 1 }
    printf "OS-READY in %s s with it, %s s without, ratio %.2f: ", w, a, w / a
    more = sprintf("%.1f", w - a) + 0  # the times have one decimal
    if (more < g + 0) { printf "less than %s s more\n", g; exit 0 }
    if (more >= c + 0) { printf "%s s more or over, whatever the ratio the card holds the boot\n", c; exit 1 }
    printf "%s s more or over but less than %s s, and ", g, c
    if (w / a > r + 0) { printf "over %s, the card holds the boot\n", r; exit 1 }
    printf "up to %s is usual, the runner is slow\n", r
  }'
}
