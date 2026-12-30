#!/bin/sh
# T09.10: thin CI glue for the Rust integration test in cli/tests/telemetry.rs.
# The loopback stub, allowlist checks, byte comparisons and cohort-floor checks all live
# in Rust; this only invokes cargo with the product id that build.sh uses.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT/cli"
PRODUCT_ID=${PRODUCT_ID:-rangos}
export PRODUCT_ID
exec cargo test --release --test telemetry -- --nocapture --test-threads=1
