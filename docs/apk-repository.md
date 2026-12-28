# Signed package repository (T09.12)

The repository uses the third key family of [D09.13](../plan/design/09-security.md#d0913-the-projects-own-apk-repository-key-ruling-124x214-x215):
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
