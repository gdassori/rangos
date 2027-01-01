# A release of the ISO

No release has been made yet, and no key exists. A version tag starts
`.github/workflows/release.yml`: it builds every variant from scratch, independently rebuilds every ISO on a second runner
(T09.9), checks and compares their hashes before signing the files
(`scripts/release`, whose head says what it checks and writes), and uploads them to a
**draft** release on GitHub. `test/release.sh` exercises the proof/sign/compare path
in CI with the drill's ISO files and a key it makes and throws away. It does not
simulate two independent full release builds or upload anything.

## Once, before the first tag (by hand, by the owner)

1. The key ceremony of [`docs/key-rotation.md`](key-rotation.md), section 1: the root, the
   release key and the trust bundle.
2. Commit the public files to `keys/release/`: `root.pub`, `minisign.pub` (the public half of
   the release key), `trust.json` and `trust.json.minisig`. Announce the fingerprint of the root
   somewhere else too. From then on `rang usb write` and the `usb.sh` of a release have the root
   key in them.
3. On GitHub, Settings > Environments: make the environment `release` **before** any tag (a run
   that names one that is not there makes it, without protection). Give it required reviewers, no
   self-review once there are two maintainers, no bypass for administrators, and "Selected
   branches and tags" with the tag rule `v*`.
4. In that environment, not in the secrets of the repository: `RELEASE_KEY`, the whole
   content of the secret key file, and `RELEASE_KEY_PASSPHRASE`, if the key has one.
5. Settings > Rules: a ruleset for tags `v*` that lets only the maintainers create them, and
   nobody move or delete them. The workflow that runs is the one of the tagged commit.

At a rotation, `minisign.pub`, the two files of the bundle and the secret change together.

## Each release

1. `PRODUCT_VERSION` and `CHANNEL` in `recipe.conf` ([`docs/versions.md`](versions.md)), merged
   with green CI. Then the tag `v<PRODUCT_VERSION>` on that commit.
2. The job `sign` waits for a reviewer, who looks at the commit: is it the one that was
   reviewed, and what does it change in `scripts/release` and `.github/workflows/`?
   Both build jobs must be green; check the independent ISO hashes in the `rebuild` job summary.
3. The draft: download it and check it on another machine, in a checkout of the tag, with
   `scripts/release verify <directory>`. Write the notes, and publish it.
   The full release gate (T10.8) does not exist yet.

If a run fails, nothing was published; run it again, after deleting a draft it left. A
published release is not changed: a mistake in it gets a new version.

## Checking a download

With `minisign.pub` from this repository, at the tag of the release:

```sh
minisign -V -p minisign.pub -m SHA256SUMS      # prints product, version, channel and commit
sha256sum --ignore-missing -c SHA256SUMS
```

## Writing it to a USB stick

On Linux, with minisign installed, and in one directory the ISO, `SHA256SUMS`, `trust.json`, the
`.minisig` of both and `usb.sh`, all files of the release:

```sh
sudo sh usb.sh <the ISO>             # lists the disks it would take
sudo sh usb.sh <the ISO> /dev/sdX    # checks, asks, writes, and reads all of it back
```

On an installed system `doas rang usb write` is the same script (`sh usb.sh --help`, D11.2). It
checks the ISO, but nothing in it can say whether the script itself is ours: from a place you do
not trust, check it like the ISO, as above, before you run it. `--key root.pub` names the root
key, for the copy in this repository (`cli/data/usb.sh`), which has none in it; a script with a key takes no other.

What the script cannot see: it takes the `trust.json` that lies beside the image and remembers no
newer one. Somebody with a stolen release key can put a bundle there from before the key was
revoked, and it is good until the day the key or that bundle expires. With `--expired` it is good for
ever: give that only for a release whose day you have from the project, not from the place of the download.

On other systems check the ISO as above and write it with `dd`, or a program that writes an image as it is.

## Independent rebuild

The release workflow runs two builds in parallel, on separate fresh runners with
no signing secrets. The independent job uploads only its exact tag identity and
all ISO hashes (`scripts/release rebuild-hashes`). The signer can start only after
both jobs succeed; it refuses a missing or incomplete proof, wrong tag identity,
or any hash mismatch before signing. It compares the hashes of the staged ISO
copies that will be included in the signed manifest. No first-runner build
artifacts are inputs to the independent rebuild.

The two runners share the same CI provider and pinned build inputs; this is
independent execution, not independent trust in the provider or toolchain.
A green live test tag is still required to close T09.9.

To repeat after publication from a clean checkout of the exact tag (download
the release files to a directory outside the checkout):

```sh
. ./recipe.conf
for v in $VARIANTS; do VARIANT=$v ./build.sh all; done
scripts/release compare "v$PRODUCT_VERSION" /path/to/downloaded-release
```

Use release builds without `TEST_IMAGE`. If a pinned package is no longer
available, the rebuild fails rather than substituting a different package.
Retaining the original package archive is still separate release work.
