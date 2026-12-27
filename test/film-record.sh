#!/bin/sh
# Usage: test/film-record.sh
# Records the film of a run (F80): boots the installed disk of the graphical smoke test
# (out/smoke-desktop.img, test/smoke-desktop.sh) once more, with a screen, uses it from
# outside as a person would, and writes the pictures of the screen to out/film for
# test/ci-film.py. All of it is described in test/film_record.py. Nothing is written to the
# disk. Exits 1 without a recording; out/film/record.json then has the reason. The smoke
# test is over by then: its result does not depend on this.
set -eu
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
cd "$ROOT"

img="$ROOT/out/smoke-desktop.img"
rm -rf "$ROOT/out/film"
mkdir -p "$ROOT/out/film"
for f in "$img" "$img.pass" "$img.userpass"; do
	if [ ! -s "$f" ]; then
		echo '{"error": "the installed disk of the desktop smoke test was not built in this run"}' > "$ROOT/out/film/record.json"
		echo "film-record: no $f" >&2
		exit 1
	fi
done

. "$TESTDIR/common.sh"
export PASSPHRASE_FILE="$img.pass" LOGIN_USER="$DEFAULT_USER" LOGIN_PASS_FILE="$img.userpass" MEM="${MEM:-3G}"
qemu_py "$img" film /work/out/film
