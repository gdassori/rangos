#!/bin/sh
# F82: what the sound of a machine needs goes with the desktop. Compiles test/installer_sound.rs,
# which has every check, and runs its unit tests first. Static: the program is also the stand-in
# of other programs in a container.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$ROOT/out/test"
rustc --edition 2021 --test "$ROOT/test/installer_sound.rs" -o "$ROOT/out/test/installer_sound_tests"
"$ROOT/out/test/installer_sound_tests"
rustc --edition 2021 -C target-feature=+crt-static "$ROOT/test/installer_sound.rs" -o "$ROOT/out/test/installer_sound"
"$ROOT/out/test/installer_sound" "$ROOT"
