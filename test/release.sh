#!/bin/sh
# T11.5: a release from beginning to end, without a tag, a key or an upload of the project
# (D11.5, docs/release.md). In a clone of this checkout, with a tag that exists only there and
# keys made here, scripts/release does what it does in .github/workflows/release.yml:
#   - the images as CI built them (os.test=1) are refused;
#   - an image is of one commit (BUILD_ID): one of a changed tree, or of no git, one of another
#     commit of the same second, and an old root filesystem in a new UKI are refused;
#   - the kernel and root filesystem of every variant, made into an ISO as a release is (without
#     TEST_IMAGE), are checked, named and signed, and `minisign -V` agrees. They are not built
#     again: in the root filesystem of CI, BUILD_DATE and BUILD_ID are made those of the drill;
#   - the usb.sh among them writes one of its ISOs to a disk (T11.7);
#   - one byte changed in an artifact, in SHA256SUMS or in the signature is found;
#   - what is no release of this tag, or signed by no key of the trust bundle, is refused.
# Needs out/ of every variant (./build.sh all, in a tree without changes), docker and the network; no KVM.
set -eu
cd "$(dirname "$0")/.."
ROOT=$PWD
unset TEST_IMAGE VARIANT SOURCE_DATE_EPOCH BUILD_VERIFY BUILD_EPOCH
. ./recipe.conf
fail=0
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*"; fail=1; }
# Under out/, on the filesystem of the images: it holds copies of them.
mkdir -p out/test
tmp=$(mktemp -d "$ROOT/out/test/release.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
dir() { if [ "$1" = "$VARIANT" ]; then echo out; else echo "out/$1"; fi; }
# built <variant>: the commit the image in out/ was built from, as it says.
built() { sed -n 's/^BUILD_ID=//p' "$ROOT/$(dir "$1")/rootfs/etc/os-release"; }
for v in $VARIANTS; do
	if built "$v" | grep -qxE '[0-9a-f]{40}'; then ok "$v: the image in $(dir "$v")/ names the commit it was built from: $(built "$v")"
	else bad "$v: the image in $(dir "$v")/ names no commit: '$(built "$v")'"; fi
done
[ "$fail" -eq 0 ] || exit 1
git clone -q --no-local "$ROOT" "$tmp/src"
cd "$tmp/src"
tag=v$PRODUCT_VERSION
key=$tmp/keys/release.key
# The passphrase of the key goes to minisign by its standard input, as in the workflow.
(umask 077; od -An -N16 -tx1 /dev/urandom | tr -d ' \n' > "$tmp/pass"; echo >> "$tmp/pass")
release() { scripts/release "$@" < "$tmp/pass" 2>&1; }

# accepted <what> <arguments>; refused <what> <text of the reason> <arguments>: a refusal
# leaves nothing in the place of the new release either.
accepted() {
	what=$1; shift
	if out=$(release "$@"); then ok "$what: $(printf '%s\n' "$out" | tail -n 1)"; else bad "$what: $out"; fi
}
refused() {
	what=$1 why=$2; shift 2
	rc=0; out=$(release "$@") || rc=$?
	if [ "$rc" -eq 1 ] && printf '%s\n' "$out" | grep -qF -- "$why" && [ ! -e "$tmp/no" ] && [ -z "$(find "$tmp" -maxdepth 1 -name '.release.*')" ]; then
		ok "$what: $out"
	else
		bad "$what (exit $rc, wanted 1 and '$why'): $out"
	fi
}

# Throw-away keys, made by the minisign of a container: a root, the key of the release with a
# passphrase, and one more. trust <not_after> <revoked>: the bundle, signed by the root.
mkdir -p "$tmp/keys" keys/release
# locked <command>: with the tools of recipe/tools.lock, from the files the build has fetched and checked.
apks=$(awk '$1 ~ /^(minisign|libsodium|xz|xz-libs|libgcc|libstdc[+][+]|zstd|zstd-libs)$/ { print "/apk/" $1 "-" $2 ".apk" }' recipe/tools.lock)
locked() {
	docker run --rm -i --network none -v "$ROOT/out/.cache/apk:/apk:ro" -v "$ROOT/keys/alpine:/pinned:ro" -v "$tmp/keys:/keys" -w /keys \
		"alpine:${ALPINE_BRANCH#v}" sh -c 'apk add -q --no-network --no-cache --repositories-file /dev/null --keys-dir /pinned '"$(echo $apks)"' \
			> /dev/null < /dev/null && { rc=0; "$@" || rc=$?; chown -R '"$(id -u):$(id -g)"' /keys; exit $rc; }' sh "$@"
}
minisign() { locked minisign "$@"; }
minisign -G -W -p root.pub -s root.key > /dev/null
minisign -G -W -p other.pub -s other.key > /dev/null
cat "$tmp/pass" "$tmp/pass" | minisign -G -p minisign.pub -s release.key > /dev/null 2>&1
# A secret of GitHub may have lost the last line end of the file: both keys sign without it.
for k in release other; do printf %s "$(cat "$tmp/keys/$k.key")" > "$tmp/cut" && cat "$tmp/cut" > "$tmp/keys/$k.key"; done
[ "$(tail -c 1 "$key" | wc -l)" -eq 0 ] || bad "the key file still ends with a line end"
id=$(sed -n '1s/.*minisign public key //p' "$tmp/keys/minisign.pub")
trust() {
	printf '{"schema":1,"product":"%s","epoch":1,"valid_until":"2999-01-01T00:00:00Z","keys":[{"id":"%s","public_key":"%s","not_after":"%s"}],"revoked":[%s]}\n' \
		"$PRODUCT_ID" "$id" "$(sed -n 2p "$tmp/keys/minisign.pub")" "$1" "$2" > "$tmp/keys/trust.json"
	minisign -S -s root.key -m trust.json -x trust.json.minisig > /dev/null
	cp "$tmp/keys/root.pub" "$tmp/keys/minisign.pub" "$tmp/keys/trust.json" "$tmp/keys/trust.json.minisig" keys/release/
	commit
}
# A commit of the clone at the time of the commit under test, and the tag on it.
time=$(git log -1 --format=%ct)
commit() {
	git add -A
	GIT_AUTHOR_DATE="@$time +0000" GIT_COMMITTER_DATE="@$time +0000" git -c user.name=drill -c user.email=drill@example.org \
		commit -q --allow-empty -m "drill" && git tag -f "$tag" > /dev/null
}
LC_ALL=C; export LC_ALL

git tag -f "$tag" > /dev/null
refused "without the public keys" "no keys/release/root.pub" check "$tag"
trust 2000-01-01T00:00:00Z ""
refused "a key that has expired" "has expired" check "$tag"
trust 2999-01-01T00:00:00Z "\"$id\""
refused "a revoked key" "revoked" check "$tag"
trust 2999-01-01T00:00:00Z ""
sed -i 's/"epoch":1/"epoch":2/' keys/release/trust.json; commit
refused "a trust bundle the root did not sign" "not signed by root.pub: Signature verification failed" check "$tag"
trust 2999-01-01T00:00:00Z ""
accepted "the tag, the tree and the keys" check "$tag"

refused "a tag of another version" "the recipe's version" check v999.0.0
refused "a tag that is a shell command" "the recipe's version" check "\$(touch $tmp/no)"
echo >> README.md
refused "a changed tree" "not clean" check "$tag"
git checkout -q README.md
git tag -f "$tag" HEAD~1 > /dev/null
refused "a tag on another commit" "not at HEAD" check "$tag"
git tag -f "$tag" > /dev/null

# The builds: first as CI left them, test images.
for v in $VARIANTS; do
	mkdir -p "$(dir "$v")/kernel"
	for f in "$PRODUCT_ID.iso" "$PRODUCT_ID.cdx.json" "$PRODUCT_ID.sources.txt" initrd.img kernel/vmlinuz; do cp "$ROOT/$(dir "$v")/$f" "$(dir "$v")/$f"; done
	# The network pack (T02.17) is beside the root filesystem, whose net-pack.conf names it.
	[ -e "$ROOT/$(dir "$v")/net-pack.img" ] || continue
	mkdir -p "$(dir "$v")/rootfs/etc/os"
	for f in net-pack.img rootfs/etc/os/net-pack.conf; do cp "$ROOT/$(dir "$v")/$f" "$(dir "$v")/$f"; done
done
refused "the images of CI, with os.test=1" "os.test=1" sign "$tag" "$key" "$tmp/no" "$tmp/rebuild.proof"

# What a build without git says it is made from, here in a directory below a checkout.
mkdir -p out/tarball "$tmp/bin"
git archive HEAD | tar -x -C out/tarball
printf '#!/bin/sh\nprintf "%%s\\n" "$@"\n' > "$tmp/bin/docker"
chmod +x "$tmp/bin/docker"
out=$(PATH="$tmp/bin:$PATH" out/tarball/build.sh iso | grep '^BUILD_ID=')
[ "$out" = BUILD_ID=unknown ] && ok "a build of a tarball: $out" || bad "a build of a tarball: '$out', not BUILD_ID=unknown"

# Then as a release is: the UKI and the ISO without TEST_IMAGE.
mkdir -p out/.cache
cp -R "$ROOT/out/.cache/apk" out/.cache/
iso() { VARIANT=$1 ./build.sh iso > "$tmp/build.log" 2>&1 || { cat "$tmp/build.log"; bad "$1: ./build.sh iso"; exit 1; }; }
commit=$(git rev-parse HEAD)
echo > overlay/new-file
iso "$VARIANT"
rm overlay/new-file
refused "an image of a changed tree" "the BUILD_ID of its UKI is $commit-dirty" sign "$tag" "$key" "$tmp/no" "$tmp/rebuild.proof"
iso "$VARIANT"
refused "an older root filesystem in a new UKI" "the BUILD_ID of its root filesystem is $(built "$VARIANT")" sign "$tag" "$key" "$tmp/no" "$tmp/rebuild.proof"
# The same root filesystems, as this commit would have them: the lines keep their length, so
# the archive is right as it is. Packed faster than by the recipe.
start=$(date +%s)
for v in $VARIANTS; do
	eval "pack=\${INITRD_COMPRESS_$(printf %s "$v" | tr - _)-$INITRD_COMPRESS}"
	pack=${pack%% *}
	locked "$pack" -dc < "$ROOT/$(dir "$v")/initrd.img" | sed "s/^BUILD_ID=$(built "$v")\$/BUILD_ID=$commit/; s/^BUILD_DATE=[0-9]\{10\}\$/BUILD_DATE=$time/" |
		locked "$pack" -1 -c > "$(dir "$v")/initrd.img"
	iso "$v"
done
echo "root filesystems and ISOs of the drill's commit: $(($(date +%s) - start)) s"
refused "the SBOM of another commit" "cdx.json: it is not of commit $commit" sign "$tag" "$key" "$tmp/no" "$tmp/rebuild.proof"
for v in $VARIANTS; do sed -i "s/$(built "$v")/$commit/" "$(dir "$v")/$PRODUCT_ID.cdx.json"; done
refused "the list of sources of another commit" "sources.txt: it is not of commit $commit" sign "$tag" "$key" "$tmp/no" "$tmp/rebuild.proof"
for v in $VARIANTS; do sed -i "1s/$(built "$v")/$commit/" "$(dir "$v")/$PRODUCT_ID.sources.txt"; done
accepted "all independent ISO hashes" rebuild-hashes "$tag" "$tmp/rebuild.proof"
refused "no independent proof" "independent rebuild proof is missing" sign "$tag" "$key" "$tmp/no" "$tmp/missing.proof"
sed '$d' "$tmp/rebuild.proof" > "$tmp/incomplete.proof"
refused "a proof missing a variant" "does not name every ISO variant" sign "$tag" "$key" "$tmp/no" "$tmp/incomplete.proof"
sed '2s/^[0-9a-f]\{64\}/0000000000000000000000000000000000000000000000000000000000000000/' "$tmp/rebuild.proof" > "$tmp/wrong.proof"
refused "a different independent ISO hash" "independently rebuilt ISO SHA-256 mismatch" sign "$tag" "$key" "$tmp/no" "$tmp/wrong.proof"
accepted "the release" sign "$tag" "$key" "$tmp/release" "$tmp/rebuild.proof"
[ -d "$tmp/release" ] || exit 1
want=$({ for v in $VARIANTS; do for x in iso cdx.json sources.txt; do echo "$PRODUCT_ID-$v-$PRODUCT_VERSION.$x"; done; done
	printf '%s\n' SHA256SUMS SHA256SUMS.minisig trust.json trust.json.minisig usb.sh; } | sort)
[ "$(ls -A "$tmp/release")" = "$want" ] && ok "it has the ISO, the SBOM and the list of sources of each variant, the trust bundle, usb.sh, the sums and their signature" ||
	{ bad "the files of the release:"; ls -lA "$tmp/release"; }
(cd "$tmp/release" && sha256sum --quiet -c SHA256SUMS) && [ "$(wc -l < "$tmp/release/SHA256SUMS")" -eq "$(($(printf '%s\n' "$want" | wc -l) - 2))" ] &&
	ok "sha256sum -c SHA256SUMS: every file but the two of the signature" || bad "sha256sum -c SHA256SUMS"
mv "$tmp/release" "$tmp/keys/release"
V="-V -p minisign.pub -m release/SHA256SUMS"
out=$(minisign $V 2>&1) && printf '%s\n' "$out" | grep -qxF "Trusted comment: $PRODUCT_ID $PRODUCT_VERSION $CHANNEL $(git rev-parse HEAD)" &&
	ok "minisign -V: $(printf '%s\n' "$out" | tr '\n' ' ')" || bad "minisign -V: $out"
mv "$tmp/keys/release" "$tmp/release"
accepted "scripts/release verify" verify "$tmp/release"
accepted "the drill ISO files match the signed release" compare "$tag" "$tmp/release"

# T11.7: usb.sh of the release, with no key given and nothing else of the project, on a loop
# device: the last variant, which has more than 64 MiB. test/usb-write.sh has what it refuses.
for v in $VARIANTS; do last=$PRODUCT_ID-$v-$PRODUCT_VERSION.iso; done
truncate -s 4G "$tmp/stick"
out=$(docker run --rm --privileged --network none -v /dev:/dev -v "$ROOT/out/.cache/apk:/apk:ro" -v "$ROOT/keys/alpine:/pinned:ro" \
	-v "$tmp:/t" -w /t "alpine:${ALPINE_BRANCH#v}" sh -c 'apk add -q --no-network --no-cache --repositories-file /dev/null --keys-dir /pinned '"$(echo $apks)"' > /dev/null
		disk=$(losetup -f) && losetup -P "$disk" stick || exit 9
		rc=0; sh release/usb.sh "release/$1" "$disk" --answer "erase ${disk#/dev/} 4.3 GB" || rc=$?
		losetup -d "$disk"; exit $rc' sh "$last" 2>&1) && rc=0 || rc=$?
size=$(($(wc -c < "$tmp/release/$last")))
if [ "$rc" -eq 0 ] && [ "$size" -gt $((64 * 1048576)) ] && cmp -n "$size" "$tmp/stick" "$tmp/release/$last"; then ok "usb.sh of the release writes $last: $(printf '%s\n' "$out" | tail -n 1)"
else bad "usb.sh of the release (status $rc, $size bytes): $out"; fi
rm "$tmp/stick"

# flip <file> <offset>: another byte there. The offset in the signature is in its second line.
flip() {
	b=$(od -An -tu1 -j "$2" -N1 "$1" | tr -d ' ')
	[ "$b" -eq 65 ] && b=B || b=A
	printf %s "$b" | dd of="$1" bs=1 seek="$2" conv=notrunc 2> /dev/null
}
# A mismatch in independently built output must fail even though the signed reference is whole.
rebuilt="out/$PRODUCT_ID.iso"
cp "$rebuilt" "$tmp/kept-rebuild"
flip "$rebuilt" 5000000
refused "a changed rebuilt ISO" "independently rebuilt ISO SHA-256 mismatch" compare "$tag" "$tmp/release"
mv "$tmp/kept-rebuild" "$rebuilt"
accepted "the restored drill ISO matches the signed release" compare "$tag" "$tmp/release"

iso=$PRODUCT_ID-$VARIANT-$PRODUCT_VERSION.iso
line1=$(head -n 1 "$tmp/release/SHA256SUMS.minisig" | wc -c)
for case in "$iso 5000000" "trust.json 20" "SHA256SUMS 3" "SHA256SUMS.minisig $((line1 + 40))"; do
	f=$tmp/release/${case% *}
	cp "$f" "$tmp/kept"
	flip "$f" "${case#* }"
	[ "$(cmp -l "$f" "$tmp/kept" | wc -l)" -eq 1 ] || bad "${case% *}: not one byte changed"
	case $case in SHA256SUMS*) why="Signature verification failed" ;; *) why="is not the file SHA256SUMS names" ;; esac
	refused "one byte changed in ${case% *}" "$why" verify "$tmp/release"
	mv "$tmp/kept" "$f"
done
sed -i '3s/stable\|beta/other/' "$tmp/release/SHA256SUMS.minisig"
refused "another trusted comment" "verification failed" verify "$tmp/release"

# What a real release must not be made of.
refused "a directory that is there" "exists already" sign "$tag" "$key" "$tmp/release" "$tmp/rebuild.proof"
refused "no key (a secret that is not set is an empty file)" "missing or empty" sign "$tag" /dev/null "$tmp/no" "$tmp/rebuild.proof"
refused "another key than minisign.pub" "SHA256SUMS is not signed by minisign.pub: Signature key id" sign "$tag" "$tmp/keys/other.key" "$tmp/no" "$tmp/rebuild.proof"
set -- $VARIANTS
other=$2
mv "$(dir "$other")/$PRODUCT_ID.iso" "$tmp/kept"
refused "a variant without an ISO" "no out/$other/$PRODUCT_ID.iso" sign "$tag" "$key" "$tmp/no" "$tmp/rebuild.proof"
truncate -s 2G "$(dir "$other")/$PRODUCT_ID.iso"
refused "an ISO of 2 GiB" "not under 2 GiB" sign "$tag" "$key" "$tmp/no" "$tmp/rebuild.proof"
cp "out/$PRODUCT_ID.iso" "$(dir "$other")/$PRODUCT_ID.iso"
refused "the ISO of another variant" "the VARIANT_ID of its UKI is $VARIANT, not $other" sign "$tag" "$key" "$tmp/no" "$tmp/rebuild.proof"
mv "$tmp/kept" "$(dir "$other")/$PRODUCT_ID.iso"
# The start of the ESP in the second entry of the partition table (sectors 2 and on).
cp "out/$PRODUCT_ID.iso" "$tmp/kept"
printf '\001' | dd of="out/$PRODUCT_ID.iso" bs=1 seek=$((1024 + 128 + 32)) conv=notrunc 2> /dev/null
refused "an ISO whose partition table leads elsewhere than its boot catalog" "do not lead to one ESP" sign "$tag" "$key" "$tmp/no" "$tmp/rebuild.proof"
mv "$tmp/kept" "out/$PRODUCT_ID.iso"
cp "out/$PRODUCT_ID.cdx.json" "$(dir "$other")/$PRODUCT_ID.cdx.json"
refused "the SBOM of another variant" "cdx.json: it is not of" sign "$tag" "$key" "$tmp/no" "$tmp/rebuild.proof"
commit
[ "$(git log -2 --format=%ct | sort -u | wc -l)" -eq 1 ] || bad "the two commits have not one time"
refused "images of another commit of the same time" "the BUILD_ID of its UKI is $commit" sign "$tag" "$key" "$tmp/no" "$tmp/rebuild.proof"
exit "$fail"
