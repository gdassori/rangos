#!/bin/sh
# F82, F33, F35: what the sound of a machine needs goes with the desktop; what `installer run`
# refuses before it touches the disk. Compiles test/installer_check.rs, which has every check, and
# runs its unit tests first. Static: the program is also the stand-in
# of other programs in a container.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$ROOT/out/test"
rustc --edition 2021 --test "$ROOT/test/installer_check.rs" -o "$ROOT/out/test/installer_check_tests"
"$ROOT/out/test/installer_check_tests"
rustc --edition 2021 -C target-feature=+crt-static "$ROOT/test/installer_check.rs" -o "$ROOT/out/test/installer_check"
"$ROOT/out/test/installer_check" "$ROOT"
