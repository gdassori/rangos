#!/bin/sh
# Builds every variant of the recipe at the same time, for the CI job `build` (T10.18), and
# answers for those builds to a test that would otherwise build them again.
#
# Usage: test/build-variants.sh
#        test/build-variants.sh --check <variant>
#
# Without an argument: `./build.sh all` for each variant of VARIANTS, each from scratch, all
# at once. The recipe's own variant is built here, into out/, which must hold no build yet.
# Any other is built in a copy of this checkout (what `chown -R out` does at the end of one
# build must not reach the root filesystem another one is packing), and its out/<variant>/
# is then moved here, with the packages it downloaded (out/.cache/apk). In that copy out/
# holds stand-ins where the recipe's own variant has its outputs: a build of another variant
# must leave them as they are and put nothing next to them.
#
# Writes out/builds.txt, one fact per line:
#   commit <commit id>
#   <variant> status <exit status of ./build.sh all>
#   <variant> seconds <how long it took, the others running at the same time>
#   <variant> alone yes|no        nothing outside out/<variant>/ and out/.cache/ changed
#                                 (always yes for the recipe's own variant, not checked)
#   <variant> sha256 <sum> <file> of the UKI, the ISO and the SBOM
# Exit 0 if every variant was built, has the three outputs, and left the rest alone.
#
# --check: does out/builds.txt say that <variant> was built from scratch, from the commit
# checked out here, with success and leaving the rest alone, and are its three outputs still
# the bytes it wrote? Exit 0 and one line that says so, or exit 1 and the reason. A test that
# is told there was a build (test/variants.sh) asks this instead of believing it.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT" || exit 1
unset VARIANT SOURCE_DATE_EPOCH BUILD_VERIFY BUILD_EPOCH
. ./recipe.conf
record=out/builds.txt
dir() { if [ "$1" = "$VARIANT" ]; then echo out; else echo "out/$1"; fi; }
outputs() { for x in efi iso cdx.json; do echo "$(dir "$1")/$PRODUCT_ID.$x"; done; }

if [ "${1:-}" = --check ] && [ $# -eq 2 ]; then
	v=$2
	no() { echo "$v: $*"; exit 1; }
	# fact <name>: the value the record has for the variant.
	fact() { awk -v v="$v" -v k="$1" '$1 == v && $2 == k { print $3; exit }' "$record"; }
	[ -s "$record" ] || no "there is no $record"
	head=$(git rev-parse HEAD) || no "cannot read the commit of this checkout"
	[ "$(awk '$1 == "commit" { print $2; exit }' "$record")" = "$head" ] || no "$record is not of the commit $head"
	[ "$(fact status)" = 0 ] || no "$record has no build of it that succeeded (status '$(fact status)')"
	[ "$(fact alone)" = yes ] || no "its build changed something outside $(dir "$v")/ (alone '$(fact alone)')"
	for f in $(outputs "$v"); do
		want=$(awk -v v="$v" -v f="$f" '$1 == v && $2 == "sha256" && $4 == f { print $3; exit }' "$record")
		[ -n "$want" ] || no "$record has no checksum of $f"
		[ -s "$f" ] || no "$f is missing"
		[ "$(sha256sum < "$f" | cut -d' ' -f1)" = "$want" ] || no "$f is not the file that was built (sha256 $want)"
	done
	echo "$v: built from scratch by test/build-variants.sh in $(fact seconds) s, its UKI, ISO and SBOM are the bytes it wrote"
	exit 0
fi
[ $# -eq 0 ] || { echo "usage: $0 [--check <variant>]" >&2; exit 2; }

# The outputs of this test helper are test images, not release artifacts.
export TEST_IMAGE=1
./build.sh check || exit 1
for v in $VARIANTS; do
	[ ! -e "$(dir "$v")/$PRODUCT_ID.efi" ] || { echo "build-variants: $(dir "$v")/$PRODUCT_ID.efi is there already: not a build from scratch" >&2; exit 1; }
done
# Next to the checkout, not under out/ (see above), on the same filesystem where it can be:
# the results are then renamed into place, not copied.
work=$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/build-variants.XXXXXX") || exit 1
trap 'rm -rf "$work" 2>/dev/null || true' EXIT
mkdir -p out
commit=$(git rev-parse HEAD) || exit 1

# A file at each place where a build of the recipe's own variant writes.
stand_ins() {
	for f in "$PRODUCT_ID.efi" "$PRODUCT_ID.iso" "$PRODUCT_ID.cdx.json" "$PRODUCT_ID.sources.txt" initrd.img local.lock os-release \
		views-test.log kernel/version kernel/vmlinuz bin/vw bin/rang bin/ao rootfs/etc/os-release; do
		mkdir -p "$(dirname "out/$f")" && echo "a stand-in for out/$f" > "out/$f" || return 1
	done
}
# Everything in out/ but what a build of <variant> may write: the names, and the checksums.
others() { (cd out && find . \( -path "./$1" -o -path ./.cache \) -prune -o -print | LC_ALL=C sort \
	&& find . \( -path "./$1" -o -path ./.cache \) -prune -o -type f -exec sha256sum {} + | LC_ALL=C sort); }

# one <variant>: the build of one variant, in this directory or in its copy.
one() (
	v=$1 alone=yes
	if [ "$v" != "$VARIANT" ]; then
		mkdir -p "$work/$v" && tar --exclude=./out -cf - . | tar -C "$work/$v" -xpf - && cd "$work/$v" && stand_ins || exit 1
		others "$v" > "$work/$v.before"
	fi
	start=$(date +%s)
	VARIANT=$v ./build.sh all < /dev/null; rc=$?
	seconds=$(($(date +%s) - start))
	if [ "$v" != "$VARIANT" ]; then
		others "$v" > "$work/$v.after"
		diff "$work/$v.before" "$work/$v.after" || alone=no
	fi
	{
		echo "$v status $rc"
		echo "$v seconds $seconds"
		echo "$v alone $alone"
	} > "$work/$v.record"
)

echo "build-variants: $VARIANTS, at the same time, on $(nproc) processors; the output of each follows when it is done"
for v in $VARIANTS; do
	{ one "$v" > "$work/$v.log" 2>&1; touch "$work/$v.done"; } &
done
left=$VARIANTS
while [ -n "$left" ]; do
	next=""
	for v in $left; do
		if [ -e "$work/$v.done" ]; then
			echo "::group::VARIANT=$v ./build.sh all"
			cat "$work/$v.log"
			echo "::endgroup::"
			[ ! -s "$work/$v.record" ] || tr '\n' ';' < "$work/$v.record" | sed 's/;$/\n/; s/;/, /g'
		else
			next="$next $v"
		fi
	done
	left=${next# }
	[ -z "$left" ] || sleep 1
done
wait

fail=0
bad() { echo "build-variants: $*" >&2; fail=1; }
echo "commit $commit" > "$record.new"
for v in $VARIANTS; do
	[ -s "$work/$v.record" ] || { bad "$v: its build did not start"; continue; }
	cat "$work/$v.record" >> "$record.new"
	grep -qx "$v status 0" "$work/$v.record" || bad "$v: ./build.sh all failed"
	grep -qx "$v alone yes" "$work/$v.record" || bad "$v: its build changed something outside out/$v/ (see the end of its output)"
	if [ "$v" != "$VARIANT" ]; then
		mkdir -p out/.cache/apk
		mv "$work/$v/out/$v" "out/$v" || bad "$v: cannot take over its build"
		for f in "$work/$v"/out/.cache/apk/*; do
			[ ! -e "$f" ] || [ -e "out/.cache/apk/${f##*/}" ] || mv "$f" out/.cache/apk/ || bad "$v: cannot take over its packages"
		done
	fi
	for f in $(outputs "$v"); do
		if [ -s "$f" ]; then echo "$v sha256 $(sha256sum < "$f" | cut -d' ' -f1) $f" >> "$record.new"; else bad "$v: no $f"; fi
	done
done
mv "$record.new" "$record" || exit 1
cat "$record"
exit $fail
