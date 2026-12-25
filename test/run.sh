#!/bin/sh
# SPDX-License-Identifier: Apache-2.0
# Usage: test/run.sh '<cmd>'
# Boots out/<PRODUCT_ID>.efi (override: IMAGE=...), runs <cmd> in the guest over the serial
# console, prints only its output (stdout+stderr) and exits with its exit code.
set -u
[ $# -eq 1 ] || { echo "usage: $0 '<cmd>'" >&2; exit 2; }
. "$(dirname "$0")/common.sh"
qemu_py "${IMAGE:-$ROOT/out/$PRODUCT_ID.efi}" run "$1"
