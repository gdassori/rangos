# Shared by boot.sh and run.sh: run qemu.py in the <PRODUCT_ID>-qemu container.
# Usage: qemu_py <image> <mode> [args...]. Needs docker and /dev/kvm; nothing is installed on the host.
# EXTRA_DISK=<path to raw image> (env var, optional): attaches that file as an extra virtio
# disk (/dev/vda in the guest; the ESP becomes /dev/vdb), e.g. to test mounting a filesystem other than the rootfs/ESP.
# DIRECT=1 (env var, optional): -kernel/-initrd direct boot, skipping OVMF/UEFI (T10.2);
# needs out/kernel/vmlinuz and out/initrd.img (built by ./build.sh rootfs).
# NET=1 (env var, optional, T03.12): user-mode (slirp) virtio-net NIC instead of no NIC.
# PASSPHRASE=<string> (env var, optional, T02.15): the LUKS passphrase boot-disk.sh sends to
# the "diskboot" mode of qemu.py after the serial console's passphrase prompt.
# LOGIN_USER=/LOGIN_PASS=<string> (env vars, optional, T11.1): with diskboot's optional [cmd]
# argument, the account qemu.py logs in as before running <cmd>.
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
    -e CMDLINE="$CMDLINE" \
    -e PASSPHRASE="${PASSPHRASE:-}" \
    -e LOGIN_USER="${LOGIN_USER:-}" -e LOGIN_PASS="${LOGIN_PASS:-}" \
    -e BOOT_TIMEOUT="${BOOT_TIMEOUT:-60}" -e CMD_TIMEOUT="${CMD_TIMEOUT:-60}" \
    -e MEM="${MEM:-2G}" -e SMOKE_TIMEOUT="${SMOKE_TIMEOUT:-120}" \
    -e COMMIT_SHA="${COMMIT_SHA:-}" -e RUN_DATE="${RUN_DATE:-}" \
    $extra_disk_env \
    -v "$ROOT":/work -v "$(realpath "$img")":/image/"$(basename "$img")"$img_mount $extra_disk_mount \
    $QEMU_IMAGE python3 /work/test/qemu.py "$mode" /image/"$(basename "$img")" "$@" $direct_flag $net_flag
}
