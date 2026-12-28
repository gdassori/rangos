# A release of the ISO

No release has been made yet, and no key exists. A version tag starts
`.github/workflows/release.yml`: it builds every variant from scratch, checks and signs the
files (`scripts/release`, whose head says what it checks and writes), and uploads them to a
**draft** release on GitHub. `test/release.sh` does the same in every run of CI, up to the
upload, with a key it makes and throws away.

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
3. The draft: download it and check it on another machine, in a checkout of the tag, with
   `scripts/release verify <directory>`. Write the notes, and publish it. The full gate of a release (T10.8)
   and the independent rebuild (T09.9) do not exist yet.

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
key, for the copy in this repository (`cli/data/usb.sh`), which has none in it.
On other systems check the ISO as above and write it with `dd`, or a program that writes an image as it is.
