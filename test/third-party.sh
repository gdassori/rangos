#!/bin/sh
# T01.1: THIRD_PARTY.md is up to date with the lock files, and says what the images say of their
# packages. Needs the images of every variant (./build.sh all). Runs the unit tests of
# scripts/third_party.rs first, which has every check.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$ROOT/out/test"
rustc --edition 2021 --test "$ROOT/scripts/third_party.rs" -o "$ROOT/out/test/third_party_tests"
"$ROOT/out/test/third_party_tests"
if said=$("$ROOT/scripts/third-party" --check); then echo "ok   - $said"; else echo "FAIL - THIRD_PARTY.md"; exit 1; fi
