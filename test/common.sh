# Shared by boot.sh and run.sh: run qemu.py in the <PRODUCT_ID>-qemu container.
# Usage: qemu_py <image> <mode> [args...]. Needs docker and /dev/kvm; nothing is installed on the host.
# EXTRA_DISK=<path to raw image> (env var, optional): attaches that file as an extra virtio
# disk (/dev/vda in the guest; the ESP becomes /dev/vdb), e.g. to test mounting a filesystem other than the rootfs/ESP.
# EXTRA_DISK2=<path to raw image> (env var, optional, only with EXTRA_DISK; T11.3): a second
# extra virtio disk, after the first one (the ESP then comes third). Which name each disk
# gets in the guest is for the test to find out (by size), not to assume.
# DIRECT=1 (env var, optional): -kernel/-initrd direct boot, skipping OVMF/UEFI (T10.2);
# needs out/kernel/vmlinuz and out/initrd.img (built by ./build.sh rootfs).
# NET=1 (env var, optional, T03.12): user-mode (slirp) virtio-net NIC instead of no NIC.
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
# MEM=<qemu -m size> (default 2G), SMOKE_TIMEOUT=<seconds> (default 120, per SMOKE-STEP),
# COMMIT_SHA=/RUN_DATE=<string> (T10.13): used by qemu.py's desktopboot mode.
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

qemu_py() {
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
    extra_disk_env="-e EXTRA_DISK=/image/extra-disk.img"
  fi
  if [ -n "${EXTRA_DISK2:-}" ]; then
    [ -n "${EXTRA_DISK:-}" ] || { echo "EXTRA_DISK2 needs EXTRA_DISK" >&2; return 1; }
    [ -e "$EXTRA_DISK2" ] || { echo "no such file: $EXTRA_DISK2" >&2; return 1; }
    extra_disk_mount="$extra_disk_mount -v $(realpath "$EXTRA_DISK2"):/image/extra-disk2.img"
    extra_disk_env="$extra_disk_env -e EXTRA_DISK2=/image/extra-disk2.img"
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
  case "$mode" in diskboot | desktopboot) img_mount= ;; esac
  # No --init needed: qemu.py kills QEMU in a finally block; the trap kills the container itself.
  # No --network flag here: the container keeps Docker's default bridge network, which is what
  # lets QEMU's slirp NIC (NET=1) reach the host's network / the internet.
  docker run --rm --name "$name" --device /dev/kvm \
    -e HOST_UID="$(id -u)" -e HOST_GID="$(id -g)" \
    -e ISO_AS_DISK="${ISO_AS_DISK:-}" \
    -e LIVE_FIRST="${LIVE_FIRST:-}" -e DISK_BUS="${DISK_BUS:-}" \
    -e CMDLINE="$CMDLINE" \
    -e PASSPHRASE_FILE="$passphrase_file" \
    -e LOGIN_USER="${LOGIN_USER:-}" -e LOGIN_PASS_FILE="$login_pass_file" \
    -e NEW_PASS_FILE="$new_pass_file" \
    -e CONFIRM_PROMPT="${CONFIRM_PROMPT:-}" \
    -e GUEST_FILES="$guest_files" \
    -e BOOT_TIMEOUT="${BOOT_TIMEOUT:-60}" -e CMD_TIMEOUT="${CMD_TIMEOUT:-60}" \
    -e MEM="${MEM:-2G}" -e SMOKE_TIMEOUT="${SMOKE_TIMEOUT:-120}" \
    -e COMMIT_SHA="${COMMIT_SHA:-}" -e RUN_DATE="${RUN_DATE:-}" \
    $extra_disk_env \
    -v "$ROOT":/work -v "$(realpath "$img")":/image/"$(basename "$img")"$img_mount $extra_disk_mount \
    $QEMU_IMAGE python3 /work/test/qemu.py "$mode" /image/"$(basename "$img")" "$@" $direct_flag $net_flag
}
