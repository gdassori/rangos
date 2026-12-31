#!/bin/sh
# T09.10: thin CI glue for the Rust integration test in cli/tests/telemetry.rs.
# The loopback stub, transport contract, allowlist checks, byte comparisons and cohort-floor
# checks all live in Rust; cli/build.rs supplies RANG_PRODUCT_ID from ../recipe.conf.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
if [ -x "$ROOT/out/bin/rang" ] && [ -x "$ROOT/out/bin/rang-telemetry" ]; then
  echo "note: checking installed static binaries in $ROOT/out/bin"
  export RANG_TELEMETRY_INSTALLED_DIR="$ROOT/out/bin"
fi
cd "$ROOT/cli"
exec cargo test --release --test telemetry -- --nocapture --test-threads=1
