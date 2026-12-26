#!/bin/sh
# Installs what test/ci-film.py needs to make the film of a run (F69): the packages of
# test/film-requirements.txt, each at its pinned version and checked against its pinned
# sha256, into out/film-pkgs (nothing is installed into the system's Python), and checks
# that the fonts the frames are drawn with are there.
#
# Usage: test/film-setup.sh
#
# Does nothing when out/film-pkgs already holds the packages of the present requirements
# file. Needs python3 with pip, and the network the first time (the package index).
# The fonts are not installed here: DejaVu Sans Mono, regular and bold, are expected in
# $FILM_FONT_DIR or /usr/share/fonts/truetype/dejavu (the package fonts-dejavu-core; the
# CI workflow installs it when the runner lacks it).
# Exit 0: ready. Exit 1: something is missing, named on stderr.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
req=$ROOT/test/film-requirements.txt
pkgs=$ROOT/out/film-pkgs
want="$(sha256sum "$req" | cut -d' ' -f1) $(python3 -c 'import sys; print("%d.%d" % sys.version_info[:2])')"

if [ "$(cat "$pkgs/.installed" 2>/dev/null)" = "$want" ]; then
	echo "film-setup: $pkgs is up to date"
else
	python3 -m pip --version >/dev/null 2>&1 || {
		echo "film-setup: python3 has no pip (python3 -m pip): cannot install the packages" >&2
		exit 1
	}
	rm -rf "$pkgs"
	mkdir -p "$pkgs"
	python3 -m pip install --quiet --disable-pip-version-check --no-deps --only-binary=:all: \
		--require-hashes --target "$pkgs" -r "$req" || {
		echo "film-setup: the packages of $req could not be installed" >&2
		rm -rf "$pkgs"
		exit 1
	}
	echo "$want" >"$pkgs/.installed"
	echo "film-setup: installed into $pkgs, for python3 ${want##* }:"
	grep -E '^[a-z].*==' "$req" | sed 's/ \\$//; s/^/film-setup:   /'
fi

fonts=${FILM_FONT_DIR:-/usr/share/fonts/truetype/dejavu}
for f in DejaVuSansMono.ttf DejaVuSansMono-Bold.ttf; do
	[ -f "$fonts/$f" ] || {
		echo "film-setup: the font $fonts/$f is missing (the package fonts-dejavu-core has it)" >&2
		exit 1
	}
done
echo "film-setup: fonts in $fonts: $(cd "$fonts" && sha256sum DejaVuSansMono.ttf DejaVuSansMono-Bold.ttf | cut -c1-16 | tr '\n' ' ')"
