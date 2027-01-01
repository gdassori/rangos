# Signed package repository (T09.12)

The repository uses the third key family of [D09.13](https://github.com/gdassori/rangos/blob/main/plan/design/09-security.md#d0913-the-projects-own-apk-repository-key-ruling-124x214-x215):
an **abuild-format RSA package/index key**, not the ISO manifest key or the
machine Secure Boot key. `stable` and `beta` are branches of a single trust
domain, not separately keyed repositories. This document and the staging
command do not publish a real repository or provision a real key.

## Build and stage in protected CI

Generate a key only in the approved key ceremony (see T09.7). `abuild-keygen`
produces `*.rsa` and the corresponding `*.rsa.pub`. The protected signing
environment holds the private key for package builds; keep it outside the
checkout and output, restrict access to the release job, and mount it
read-only from approved secret storage. Never run unreviewed PR code with
the release key. Do not fetch a private key, pass its contents on a command
line, or use the key from an ordinary build job. In the drill below all
keys are disposable and generated inside the container.

For builds using `abuild`, configure its `PACKAGER_PRIVKEY` to the protected
`.rsa` path (and retain the corresponding named `.rsa.pub`). The normal
package signing step must use that key for **each** package, including meta
packages. A build producing unsigned v2 control and data streams signs the
control stream with `abuild-sign -k "$key" control.tar.gz` before joining it
to the data stream; the control metadata must contain the data hash. Do
not use the ephemeral trust repository of `build.sh` as a release signer:
that one exists to reconstruct the pinned live-image package set and its
unsigned local stub; it is deliberately not a public package trust root.

In the isolated signing job, pass the **signed** package files, the target
architecture and a new destination directory to the stage command:

```sh
. ./recipe.conf
# key is a path to the read-only, protected RSA key, not its contents.
scripts/apk-repo "$key" "$ARCH" "$stage_dir" "$package_dir"/*.apk
```

The command copies the exact APKs into a private staging directory (input
files are unchanged), checks the key pair, verifies every APK against only
the corresponding public key, checks package architecture and a bijection of signed `P:`/`V:` metadata and
actual `P-V.apk` filenames, builds `APKINDEX.tar.gz` with `apk index`, then
rewrites its architecture to the target directory (including `noarch`
packages), rechecks the index and signs it with `abuild-sign`. Renamed files
and duplicate package identities are refused.
It refuses unsigned/foreign packages and does not use `--allow-untrusted`.
The output contains the public key and architecture directory only:

```
STAGE/
    keys/<keyname>.rsa.pub
    <arch>/APKINDEX.tar.gz
    <arch>/<signed packages>.apk
```

An existing destination is not overwritten. The caller deliberately
chooses a fresh staging directory, checks it, then publishes atomically;
channel paths, protected workflow configuration, actual project APK build
recipes and publication are the T11.18 packaging/publishing integration.
No signing credentials are necessary for the ordinary PR/CI fixture.

## Trust at install and update time

Only the independently approved `.rsa.pub` is to be pinned on the client in
`/etc/apk/keys/` (installer integration is separate). A download of a key
from the same untrusted server as the package is not proof of its identity.
Do not replace the ordinary vendor key set; do not make a client accept
unsigned indexes or packages if a signature check fails. Rotation ships a
new verified public pin before the old key is removed, with retirement and
recovery as described by T09.7. Index/package signatures authenticate
content; they do not supply a manifest expiry or cryptographic rollback
floor for the continuously updated package repository (D09.14).

On an installed system `rang update check` and `rang update apply` do not go on when the index of any
repository is missing or badly signed; `apk upgrade` alone does, with the last good index, and ends
with status 0 (D11.4). `rang update check` prints the date of each index, the only sign of a mirror that
serves an old one.

## Re-runnable fixture

`test/apk-repo.sh` creates two disposable abuild-style key pairs, builds
and signs an actual `noarch` package with per-file data checksums, stages it
with the production-path command,
and exercises separate fresh apk roots with one public pin each and no
external repositories or network. A matching pin must install the exact
payload, the unrelated pin must reject it with a signature diagnostic, a
single-byte mutation in the signed index's gzip header must reject it
without changing the decoded tar, and changed index content with the
original signature must likewise fail. Unsigned and foreign-signed
packages, renamed files and duplicate package identities cannot be staged,
and staging never overwrites an existing
repository. No private material or test repository leaves the container.
The test prints a final marker only after all checks pass; the host checks
both the exit status and that marker. Real protected-key custody, actual
channels, snapshots, installer pinning and production publication remain
out of scope of this fixture.

## Dated, lock-exact snapshots (T09.14)

The input to each snapshot job is a canonical installed-system
`world.lock` (T05.11), the architecture, and an already fetched local
mirror of the exact requested APKs. Package identities include apk's own
`C:` checksum, not just `name=version`. Supply the source verification
keys from an independently trusted Alpine key set (and the verified Rang
public key if a lock also references Rang packages); do not download keys
from the mirror in the signing job. The source keys must not be writable
by that mirror. In protected, reviewed signing CI, with Python 3, apk,
abuild, OpenSSL and tar:

```sh
# repository is an existing private staging root; date is a UTC date.
scripts/apk-snapshot "$key" "$trusted_source_keys" "$mirror/$ARCH" \
    world.lock "$repository" "$ARCH" 2026-12-25
```

The job copies only the lock's exact package filenames, verifies each
private copy against the source keys, indexes the original verified bytes
and requires a bijection of name/version/architecture/checksum with the
lock. For APK v2 it replaces the signature member using the project key
without recompressing the control or data member. The existing T09.12
stage command verifies the resulting packages against the project key and
signs the new index; the final index is checked against the original lock
again. A missing version, wrong checksum, wrong architecture, unsupported
package format, invalid signature or interrupted staging fails without
replacing or exposing a partial dated repository. This is not a general
APK converter or a mirror crawler.

The stage is `$repository/snapshots/YYYY-MM-DD/{keys,ARCH}`; clients use
`apk --repository <snapshot URL> add name=version` with the independently
pinned project public key and no fallback to a rolling mirror when
replaying the lock. Publishing and the installer's selection of the
snapshot date belong to the subsequent protected publication/rebuild
integration; this command neither publishes nor accesses real secrets
during ordinary PR tests.

**Retention:** every successfully staged date is immutable and retained
indefinitely by this command (no automatic expiry or replacement).
A disconnected machine can still reference any old generation, so a
publisher must not discard a date simply because it is old. An explicit
future retention/garbage-collection policy would require evidence that no
supported lock refers to the removed packages and a reviewed migration.
The fixture stages two dates, removes the older package from the mirror,
then checks both dates remain installable with their original checksum.
A second invocation for an existing date is refused. A date represents one
complete lock for the current recipe architecture; collect that day's
intended lock before publication. Multi-architecture/multiple-lock union
publication is not implemented here.

Run `python3 test/apk-snapshot-test.py` for local format, trust-flow and
cleanup regressions with stand-ins, and `test/apk-snapshot.sh` for a disposable
real Alpine/apk signing and offline-install drill. Both are registered in CI.

## Channel staging and publication (T11.18)

The reviewed recipe inventories in `packaging/stable/` and
`packaging/beta/` are separate. The first supported recipe type is a
data-only APK: a strict manifest and regular, non-executable files under
`usr/share/`, with no unreviewed install hooks or network downloads. The
seed package describes the channel; migration of the actual CLI and system
packages into this tree requires further reviewed packaging changes. Bump
the APK version when changing its contents.

```sh
# In an isolated Alpine tool container with abuild, apk, tar, openssl, Python:
. ./recipe.conf
scripts/apk-build-channels --product-id "$PRODUCT_ID" --check packaging
scripts/apk-build-channels --product-id "$PRODUCT_ID" packaging "$key" "$ARCH" "$new_tree"
# For already signed APKs, lower-level staging is also available:
scripts/apk-channels "$key" "$ARCH" "$new_tree" "$stable_packages" "$beta_packages"
```

```
NEW-TREE/
    keys/<keyname>.rsa.pub
    stable/<arch>/APKINDEX.tar.gz
    stable/<arch>/*.apk
    beta/<arch>/APKINDEX.tar.gz
    beta/<arch>/*.apk
```

Each APK is built with a signed v2 control stream and data hash. Each
package and index passes through T09.12's signing/verification logic.
An empty or failed channel, different public pin, or existing destination
is an error; neither channel is made visible alone. The key must be
provided as a path outside the output tree.

### Main-only protected workflow

A separate `apk-release.yml` workflow is triggered only by a successful
trusted main push/manual VM run, and only when `APK_PUBLISH_ENABLED=true`.
A fingerprint of reviewed packaging, signer/stager source, key pins,
recipe and release workflow is compared with the last published source
marker and current main's inputs. A failed or omitted publication is
retried on a subsequent green main run (or manual main VM run). A
plan-only heartbeat does not invalidate identical tested release inputs.
The VM workflow and report publisher remain unchanged: an environment
approval cannot hold the VM concurrency group or delay report publication.

A changed fingerprint enters the `apk-release` protected environment.
Signing tools are prepared before the secret is made available, and
`scripts/apk-release-stage` runs the builder offline under the host
runner's ordinary numerical UID/GID with the key, packaging and previous
public repository mounted read-only. The runner can write the source
marker to the output, verifies the public artifact, and removes the
temporary key. Only the exact public artifact is uploaded.

A published name-version cannot acquire different signed control or data
streams. Before indexing, if the existing package has the same body and
public pin, the builder reuses and verifies the already-published bytes;
this keeps the index's metadata and the package bytes consistent.
A public-pin rotation can re-sign the same body (the v2 signature member
is excluded from the identity check). The publisher also refuses a
changed body or unreused old bytes before replacing either channel,
including conflicting identities between stable and beta.

Only the short, keyless write job joins the existing
`gh-pages-publish` concurrency group. It downloads the same-run public
artifact, rechecks source freshness, public pin and structure, and
replaces `apk/stable`, `apk/beta`, `apk/keys` and `apk/source.sha256`
in its disposable site checkout. Dated `apk/snapshots/` and website
reports are not replaced. One non-force Pages-branch commit publishes
both channels. Dry runs, forks, failed tests and disabled release jobs
cannot upload production packages. The static repository root is the
repository's Pages URL plus `/apk/`, with `stable` and `beta`
subdirectories (not separate trust roots).

**Owner provisioning required before enabling:** review the workflow and
create the protected `apk-release` environment with main-only deployment
restriction and approved reviewer(s). In the reviewed key ceremony, commit
only the approved repository public pin as `keys/apk/<name>.rsa.pub`;
set repository variable `APK_SIGNING_KEY_NAME=<name>.rsa` and the
independently verified SHA-256 as `APK_PUBLIC_SHA256`. Store the base64
private key as environment secret `APK_SIGNING_KEY_B64` only. Enable
`APK_PUBLISH_ENABLED=true` only after review and pin/secret provisioning;
production activation is not part of this PR. No production key is
generated or supplied here. The signing tool container still resolves
packages from the recipe-pinned Alpine branch; migrating it to the full
locked-tool closure is separate hardening, not proven by this drill. The existing report site must already have
a gh-pages branch before the first opted-in release. Installer pinning,
key rotation and actual client updates are separate work.

### Regression evidence

`python3 test/apk-channels-test.py` exercises both channels with disposable
RSA material and T09.12 stand-ins; it checks isolation, no-overwrite and
failure of the second channel without exposing the first.
`python3 test/apk-build-channels-test.py` tests the recipe and public
artifact guard, including wrong pin/source, unexpected files, symlinks,
missing channels, immutable package bodies and signature-only identity,
and preservation of old snapshots and reports.

`test/apk-channels.sh` uses the real production APK builder with the
reviewed seed recipes and two additional proof packages, signs with a
disposable key in tmpfs, and stages the same publication layout into a
test site. A small FAT disk carries only the public paths to a fresh KVM
guest. The guest points `/etc/apk/repositories` at stable, installs the
stable-only proof, confirms beta-only is not found there, then points at
beta to install the beta-only proof. The private key never leaves tmpfs.
The ordinary runner builds a second signed release, proves existing APK bytes
are reused, and refuses changed content with the same version. This tests static-file selection and signing, not live production
hosting or owner key provisioning.
