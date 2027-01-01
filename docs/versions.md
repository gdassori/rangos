# Versions and channels

How a release of Rang OS is numbered, which channel it belongs to, where an image says so, and
how the version relates to the Alpine branch the recipe pins. The decisions are in
`plan/design/01-product.md` (D01.8) and `plan/design/02-boot-image.md` (D02.8, D02.11).

Status: no release has been tagged yet, and nothing has passed a release gate.
`PRODUCT_VERSION=0.1.0` and `CHANNEL=stable` in the recipe on `main` are the values of an
untagged tree: the version the work is heading for and the default channel. They do not say
that a build passed the gate of the `stable` channel, or was ever in `beta`. A build from a
commit without a tag is not a release and belongs to no channel, whatever its `os-release`
says.

## The recipe keys

| Key in `recipe.conf` | Value |
|---|---|
| `PRODUCT_VERSION` | `X.Y.Z`, or `X.Y.0-beta.N` for a beta |
| `CHANNEL` | `stable` or `beta` |

`X`, `Y`, `Z` and `N` are decimal numbers without leading zeros; `N` starts at 1. This is a
subset of Semantic Versioning 2.0.0: the only pre-release form is `beta.N`, and there is no
build metadata (`+...`). A release is tagged `v` followed by the version (`v1.2.0`,
`v1.3.0-beta.2`).

- A **minor** (`Y`) is the regular release, and the only one that may move the recipe to a newer
  Alpine branch.
- A **patch** (`Z`) carries package fixes from the same Alpine branch and nothing else. A
  security fix of an Alpine package with no change in the recipe is a patch release.
- What increments `X` is not decided.

## Channels

| Channel | Releases | Condition | For |
|---|---|---|---|
| `stable` | `vX.Y.Z` | passed the full release gate and stayed at least 14 days in `beta` | everyone; the default |
| `beta` | `vX.Y.0-beta.N` | the same gate without the 14 days and without the hardware reports | volunteers |

- Cadence (estimates): a minor about every three months, patches as needed, a beta on demand,
  roughly every two to four weeks before a minor.
- Support: the current and the previous minor get security patches. To be revisited at 1.0.
- Nightly builds are CI artifacts, not a channel.
- A patch release goes to `beta` first and then to `stable`, like a minor. The design gives a
  beta tag only the form `vX.Y.0-beta.N`, so a patch has none of its own: the recipe check
  accepts `X.Y.Z` with `CHANNEL=beta` for it, and `X.Y.0-beta.N` with `CHANNEL=beta` only.

## What the build checks

`./build.sh check`, and every other `./build.sh` command before it does anything, refuses with
exit status 2 and a message naming the value:

- a `PRODUCT_VERSION` that is not `X.Y.Z` or `X.Y.0-beta.N` (`0.1`, `v1.0.0`, `01.0.0`,
  `1.0.0-rc.1`, `1.0.1-beta.1`, `1.0.0+5`, an empty value);
- a `CHANNEL` that is not `stable` or `beta`, an empty one, or a recipe without the key;
- a beta version with `CHANNEL=stable`.

```
$ ./build.sh efi
build.sh: check: recipe.conf:7: bad value for PRODUCT_VERSION "0.1" (want X.Y.Z or X.Y.0-beta.N)
build.sh: check: unknown CHANNEL "nightly" in recipe.conf:8 (valid: stable beta)
build.sh: check: PRODUCT_VERSION "1.1.0-beta.2" in recipe.conf is a beta version: CHANNEL must be beta, not "stable"
```

(one of the three, for the first problem found). `test/version.sh` runs these cases.

## Where the image says it

The build writes both values into the image's `/etc/os-release`, and into the `os-release`
section of the UKI, for every variant. For version `0.1.0` on `stable`, codename `betta`:

```
PRETTY_NAME="Rang OS 0.1.0 (Betta)"
VERSION="0.1.0 (Betta)"
VERSION_ID=0.1.0
VERSION_CODENAME=betta
CHANNEL=stable
BUILD_DATE=1798367140
BUILD_ID=8462c5e...
```

| Field | Content |
|---|---|
| `VERSION_ID` | `PRODUCT_VERSION` as it is; what a script should read |
| `VERSION` | `PRODUCT_VERSION` and the capitalized codename; for people |
| `PRETTY_NAME` | the product name followed by `VERSION` |
| `CHANNEL` | `CHANNEL`: the channel the image was built for. Not a field of os-release(5); it is this product's own |
| `BUILD_DATE` | the time of the build in seconds since 1970: `SOURCE_DATE_EPOCH`, or the time of the commit. The product's own too; the clock never starts before it (`test/clock.sh`) |
| `BUILD_ID` | the commit the image was built from. With `-dirty` after it if the tree had changes or files the commit does not have; `unknown` if the source was no git checkout. `scripts/release sign` takes neither |

Other places that carry the version, all from the same recipe value:

- the SBOM (`./build.sh sbom`): `metadata.component.version`, and `BUILD_ID` as the property `<id>:build-id`;
- the installer: the subject of the first commit of `/etc` on the installed disk
  (`install: <id> <VERSION_ID>`) and the title of the boot menu entry (`PRETTY_NAME`);
- `rang --version` and `ao --version`: the version, and the first twelve digits of `BUILD_ID`
  when that is a commit (`rang 0.1.0 (build 0123456789ab)`). Both are in the programs, so they
  are right on an installed disk too, where `/etc/os-release` belongs to the base system.

Places that do not carry it:

- `vw` prints no version. The crates (`cli/`, `views/`) have a version of their own in
  `Cargo.toml`, set by hand, not read from the recipe;
- the file names of a build and the ISO volume label. A release puts it in the names of its files
  ([`docs/release.md`](release.md)).

Not there yet:

- there is no project package repository, so nothing follows a channel, and there is no
  command to switch channel. `CHANNEL` only records what the image was built for;
- the installer writes no `os-release` on the disk it installs to: these fields are those of
  the live image.

## The Alpine branch

The recipe pins one Alpine stable branch (`ALPINE_BRANCH` in `recipe.conf`, today `v3.25`) and
takes every package from it. A minor release may move to a newer branch, within four weeks of
that branch's first release; a patch release never does.

Dates of `v3.25`, read on 2026-12-25 at alpinelinux.org. Nothing here is written from memory.

| What | Value | Source |
|---|---|---|
| First release of the branch | 3.25.0, 2026-12-03 | <https://alpinelinux.org/releases/> and the announcement <https://alpinelinux.org/posts/alpine-3.25.0-released/> |
| Latest release of the branch | 3.25.1, 2026-12-15 | the 3.25.1 announcement, linked from the 3.25.0 one. The `version:` and `date:` fields of <https://dl-cdn.alpinelinux.org/alpine/v3.25/releases/x86_64/latest-releases.yaml> say the same |
| End of support of the branch | 2028-11-01 | <https://alpinelinux.org/releases/>. The `community` repository, which the recipe also takes packages from, has its own, shorter window; the same page lists it |

The recipe pinned `v3.25` on 2026-12-22 (the comment above `ALPINE_BRANCH` in
`recipe.conf`), 19 days after the release of 3.25.0.

How often a new branch appears, from the release directory of each branch on the package
mirror (`https://dl-cdn.alpinelinux.org/alpine/<branch>/releases/x86_64/`, the date of the file
`alpine-minirootfs-<X.Y>.0-x86_64.tar.gz` in its listing), fetched on 2026-12-25:

| Branch | Date of the `.0` files | Days since the branch before |
|---|---|---|
| `v3.21` | 2024-12-05 | |
| `v3.22` | 2025-05-30 | 176 |
| `v3.23` | 2025-12-03 | 187 |
| `v3.24` | 2026-06-09 | 188 |
| `v3.25` | 2026-12-03 | 177 |

That is one branch about every six months, so about every second minor of Rang OS has a new
branch to move to.

When `ALPINE_BRANCH` changes, read these dates again at the sources above and update this
section; `test/version.sh` fails while this page does not name the pinned branch.
