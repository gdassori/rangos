#!/bin/sh
# F130, F124, F62: how build.sh stops without its mirror, next to another build in the same
# checkout, and at a command that fails. Compiles test/build_guard.rs, which has every check, and
# runs its unit tests first.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$ROOT/out/test"
rustc --edition 2021 --test "$ROOT/test/build_guard.rs" -o "$ROOT/out/test/build_guard_tests"
"$ROOT/out/test/build_guard_tests"
rustc --edition 2021 "$ROOT/test/build_guard.rs" -o "$ROOT/out/test/build_guard"
"$ROOT/out/test/build_guard" "$ROOT"
