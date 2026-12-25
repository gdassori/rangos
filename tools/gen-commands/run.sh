#!/bin/sh
# SPDX-License-Identifier: Apache-2.0
# Commands generator (D05.6, T05.5): writes commands/generated/, commands/ATTRIBUTION and
# commands/SOURCES.lock from five inputs (tldr-pages, Debian popcon, Debian Contents, the
# Alpine index, the mise registry). The pipeline is gen.py; this wrapper reads the recipe
# and finds the tools.
#
# Usage: tools/gen-commands/run.sh [--update | --locked] [--offline] [--cache DIR] [--out DIR]
#                                  [--min-entries N] [--alpine-idx FILE]
#   (no option)  use a cached input that matches SOURCES.lock, download the others; an
#                input that changed upstream is re-pinned and shows in `git diff`
#   --update     download every input again (the weekly run, an Alpine branch bump)
#   --locked     exit 3, before any input is read, unless SOURCES.lock has exactly one row
#                per input of this run, for its URLs; exit 3 if an input then differs
#                from its row. The lock is never written in this mode.
# In every mode a lock with a malformed row or two rows for one input is refused (exit 3).
#   --offline    never download: use the inputs in the cache as they are
#   --alpine-idx FILE  also write command<TAB>package for every Alpine command (D05.6)
# Inputs are cached in out/gen-commands (about 110 MiB). Needs python3 >= 3.11 and the vw
# binary of `./build.sh views` (out/bin/vw, or VW=<path>) for `vw cmd check`.
set -eu
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
. "$ROOT/recipe.conf"
if ! command -v python3 >/dev/null; then
  [ -f /etc/alpine-release ] && apk add --no-cache python3 >/dev/null \
    || { echo "gen-commands: python3 not found" >&2; exit 1; }
fi
VW=${VW:-$ROOT/out/bin/vw}
[ -x "$VW" ] || { echo "gen-commands: $VW not found: run ./build.sh views first, or set VW" >&2; exit 1; }
# -I: isolated mode, the inputs are untrusted data and nothing is imported from their directory.
exec python3 -I "$ROOT/tools/gen-commands/gen.py" --root "$ROOT" --vw "$VW" \
  --alpine-mirror "$ALPINE_MIRROR" --alpine-branch "$ALPINE_BRANCH" --arch "$ARCH" "$@"
