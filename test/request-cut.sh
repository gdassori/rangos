#!/bin/sh
# F55: a package request that is killed half-way is finished, or taken back, by the next one.
# Compiles test/request_cut.rs, which has every check, and runs its unit tests first. Static: the
# program also runs in a container. It needs out/bin (./build.sh all), docker and the network.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$ROOT/out/test"
rustc --edition 2021 --test "$ROOT/test/request_cut.rs" -o "$ROOT/out/test/request_cut_tests"
"$ROOT/out/test/request_cut_tests"
rustc --edition 2021 -C target-feature=+crt-static "$ROOT/test/request_cut.rs" -o "$ROOT/out/test/request_cut"
"$ROOT/out/test/request_cut" "$ROOT"
