#!/bin/sh
# T08.19 end-to-end: thin invocation glue for the Rust acceptance harness
# (test/launcher_surface.rs with test/launcher_surface_check.rs as its check module).
# Every check, measurement, keyboard and screenshot decision is made in Rust; the timeout
# bounds the single QEMU/KVM boot and the harness's guard removes its container on every exit.
set -u
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
cd "$ROOT" || exit 1
[ $# -eq 0 ] || { echo "usage: $0" >&2; exit 2; }
mkdir -p out/test
rustc --edition 2021 --test "$TESTDIR/launcher_surface.rs" -o out/test/launcher_surface_tests || {
	echo "FAIL - the unit tests of the Rust acceptance harness compile" >&2
	exit 1
}
./out/test/launcher_surface_tests || exit 1
echo "ok   - ran the unit tests of test/launcher_surface.rs"
rustc --edition 2021 -O "$TESTDIR/launcher_surface.rs" -o out/test/launcher_surface || {
	echo "FAIL - the Rust acceptance harness compiles" >&2
	exit 1
}
echo "ok   - compiled test/launcher_surface.rs (Rust acceptance harness)"
timeout -k 10 900 ./out/test/launcher_surface
