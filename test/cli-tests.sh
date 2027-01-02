#!/bin/sh
# F79: every unit test of cli/, in a container with git and age. The container of the build has
# neither, and there the tests that need one of them say that they were skipped. Here such a test
# fails (NO_SKIP). Needs docker and the network; no VM.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
. "$ROOT/recipe.conf"
"$ROOT/build.sh" cli-tests
# /src: where the build had the checkout, and where some tests read its files. DOCKER_ARGS: more
# words for docker, for a run by hand.
# shellcheck disable=SC2086
docker run --rm -e NO_SKIP=1 ${DOCKER_ARGS:-} -v "$ROOT:/src:ro" "alpine:${ALPINE_BRANCH#v}" \
	sh -euc 'apk add -q git age; exec /src/out/test/cli-tests'
echo "ok   - every unit test of cli/ passes where git and age are, and none is skipped"
