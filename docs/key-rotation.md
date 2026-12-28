# Release key ceremony and rotation (T09.7)

This is the operator runbook for D09.2, D09.3, D09.6 and D09.13 in
[the security design](https://github.com/gdassori/rangos/blob/main/plan/design/09-security.md). The root of trust for an
ISO release and the key for packages are **different**. Secure Boot keys are a
third, independent authority; do not use any of these keys for firmware or
machine enrolment. This is not a release workflow (T11.5/T11.18), a key
generation event for the project, or a change to the verifier format.

## 1. Offline ISO root ceremony

Before the first public release, two maintainers agree the product ID from
`recipe.conf`, the channel policy, the starting trust epoch and rollback
floor, and the date. Record the participants, public fingerprints, epoch,
expiry, and hashes of published *public* files in an offline ceremony record
and release notes. Do not record secrets or passphrases there.

1. Prepare a clean, offline system with independently checked minisign and
   removable encrypted storage. Disconnect networking and external accounts.
   Use a private working directory on encrypted media, `umask 077`, and
   `minisign -G -p root.pub -s root.key`; enter a strong passphrase at the
   prompt. Never use `-W` for real keys. The root signs **only** trust bundles.
2. Keep the encrypted root private key on two encrypted USB devices held in
   separate places, with a sealed paper copy of the passphrase stored
   separately. Verify that each copy restores on the offline machine and can
   verify a newly signed test message; compare the public-key fingerprint
   independently. Record an annual restore-drill date. Do not copy the
   root private key to CI, a networked machine, the repo, or any image.
3. Publish and pin `root.pub` in the ISO/installer's trust path
   `/etc/<id>/trust/root.pub`. Publish its fingerprint through an independent
   trusted channel as well as the repo/tag/release notes. A downloaded root
   from the same untrusted server as the ISO is not a trust anchor.
4. Generate a distinct Ed25519 minisign release subkey under the protected CI
   environment (90-day lifetime). Its private material and any passphrase go
   only into the protected, required-reviewer release environment via the
   approved secret-management process, never into logs, an argv or a workflow
   artifact. The offline ceremony receives the **public** key only.
5. On the offline machine author `trust.json` using the existing schema:
   `schema: 1`, `product`, strictly increasing integer `epoch`, UTC
   `valid_until` (about one year), `keys` (each with the 16 uppercase-hex
   minisign key ID, second/base64 line of its public key, and UTC
   `not_after`), and `revoked` (IDs). Review the ID against the encoded key
   and the dates; include only authorised release keys. Keep previously
   revoked IDs in subsequent bundles. Sign with
   `minisign -S -s root.key -m trust.json -x trust.json.minisig`.
   Verify the detached signature on another machine with the pinned public
   key before publishing the two files together.

The release job ([`docs/release.md`](release.md)) signs `SHA256SUMS` with the current
release subkey, not the root; the signed trusted comment binds product, version,
channel and commit. It signs no `<channel>.json` manifest (D11.5): the manifests in
section 2 are those of the verifier and of the drill. Two maintainers verify the
independently rebuilt artifact and the intended public bundle before publishing.

## 2. Verify and rotate the ISO release subkey

Use the existing verifier, not just minisign on the manifest. Example commands
below assume an independently pinned public root, the downloaded bundle and
its detached signature, and the matching signed ISO manifest. Keep the
per-product client state directory across checks; never reset it to work
around a rejection.

```sh
os-verify --product "$PRODUCT_ID" --root-key root.pub --trust trust.json \
  --state-dir "$STATE_DIR" --bundle-only --record
os-verify --product "$PRODUCT_ID" --root-key root.pub --trust trust.json \
  --state-dir "$STATE_DIR" --channel stable --record --file "$ISO" \
  stable.json stable.json.minisig
```

Only exit 0 is success; exit 1 is a policy/signature/hash rejection, exit 2
is an input, usage or state-write error. Do not install on either failure.
The verified epoch and rollback floor are recorded by `--record`, at the
verifier default `/var/lib/<id>/os-verify` unless a dedicated state directory
is supplied. The ISO verification is separate from ongoing `apk upgrade`.

`rang backup restore` leaves the two files of the default directory as they are, because an
old snapshot would take them back. That is a rule of the default rules file: a machine with
its own `backup.rules`, or a check with another `--state-dir` inside a tree that is backed
up, needs a `local` line for each of the two files.

For normal rotation, schedule the next ceremony before the 90-day expiry:

- Make a new release key and approve its public fingerprint. Sign a bundle
  at epoch N+1 with both old and new valid keys. Leave the old key's original
  expiry in place; do not extend it to disguise a missed rotation.
- Publish the new bundle (and signature) before releasing manifests signed by
  the new subkey. Update CI's protected secret by the normal reviewer process.
  Check the new manifest and artifact with a client previously at N, then
  verify the old manifest during the overlap.
- At the end of the grace period (or immediately on suspected compromise),
  disable the old CI secret, remove the old active key from the bundle and
  put its ID in `revoked`; sign and publish a new, higher epoch. Inform
  clients to fetch and verify/record the new bundle even if no new ISO is
  needed. Verify that a client whose state was from before rotation accepts
  the new bundle, rejects a manifest signed by the revoked key
  (`revoked-key`, exit 1), rejects the previous signed bundle after recording
  the new epoch (`trust-epoch`, exit 1), and accepts the new subkey.
- Preserve the public bundles, signatures, manifest hashes and the ceremony
  record; never retain the revoked private subkey in CI.

For a suspected stolen release key, stop publishing immediately, revoke the
key in a higher-epoch bundle signed offline, disclose affected releases and
hashes, and require independent verification of replacement assets before
resuming. A client with a stale bundle that has **not** received the
revocation can still accept an otherwise valid old signature until expiry;
recording a new epoch prevents replay only after that client has seen it.
Revocation cannot undo an already installed malicious ISO.

For planned **root** rotation, establish a new offline root separately.
Publish a transition signed by the old root and independently announce the
new root's fingerprint (site, repo tag and release notes); include both public
anchors for one transition release as D09.3 specifies. Test the transition on
clients, retaining the old public trust anchor until a verified path exists.
The current `os-verify` accepts one pinned root per invocation; it does not
automatically install a replacement trust anchor. Establish the new anchor
through the reviewed release/installer process, not an instruction in a
downloaded bundle. If the root itself may be compromised, stop relying on
its signatures, announce the new root through previously trusted independent
channels, and require users to re-trust via a verified reinstall. Loss of
both root copies or the passphrase requires that same recovery path.

## 3. Project APK repository key (D09.13)

The RSA signing key for the project repository is not an ISO subkey or an
Alpine key. The `stable` and `beta` repository branches share the project
key; they are not independent trust boundaries.

- Generate the key with `abuild-keygen` in a controlled environment with
  private storage; check the resulting public key's name and SHA-256
  fingerprint independently. Keep the private key in the protected CI
  signing environment, not on the repository server. Signing every package
  and index uses the project key; the ISO and the installed system trust the
  published public half in `/etc/apk/keys/<keyname>.rsa.pub`. The package
  publishing workflow is a separate task, T09.12/T11.18.
- For planned rotation, generate a different RSA key with a distinct key
  name and publish its public fingerprint. While the old key is trusted,
  distribute the new public half through a verified ISO or an old-key
  authenticated update; confirm clients have both pinned public keys.
  Neither a raw download nor `--allow-untrusted` is an acceptable way to
  add a new trust anchor.
- Sign a test package and index with the new key; a client with only the old
  pin must reject it and a client with both pins must accept it. During
  overlap, exercise the old repository too. Only then change the signing
  secret for both channels, rebuild/sign the packages and indices that
  remain served, and verify a fresh client using the new pin.
- After the announced grace period, remove the old public pin from clients
  and the release image, disable the old signing secret, and verify that
  a new-only client accepts the new repository and rejects the old one.
  Keep Alpine's pinned keys unchanged. Audit the public fingerprints and
  package/index hashes; never publish the private key.

On compromise, suspend the package stream and remove the compromised pin
from trusted clients through a separately verified ISO or other independently
authenticated recovery mechanism. Do not trust a replacement key delivered
only by the compromised key. Re-sign/rebuild and verify from a clean
environment before restarting publication. APK has no ISO trust epoch or
revoked-key list; a client that still pins the old public key can still
accept a correctly signed old repository. Removing the old pin is the
client-side revocation, not a server-side announcement, and is no guarantee
against package-version rollback or a freeze attack (D09.14).

## 4. Disposable rehearsal

Run `test/key-rotation.sh` after `./build.sh os-verify` (CI already runs
the verifier test before this one; it builds if the binary is absent). The drill uses a throwaway Alpine
container and newly generated passwordless **test** keys only, no production
keys, state, credentials, public releases, or networked key service.
The container's key material and client roots are discarded. It checks:

- original trust bundle + old release manifest, overlap with both
  signing keys, rotated/revoked bundle, old-client replay rejection, new
  manifest acceptance, and the explicit stale-client limitation;
- actual APK signatures and isolated package/index trust with old-only,
  dual-pin and new-only clients, including rejection after pin removal.

A nonzero result blocks the drill; exit-code/reason assertions must succeed
without relying on logs from a real project signing account. This is a
functional rehearsal of the tools and rotation policy, not an audit of key
custody, a root-transition implementation, or proof of a production ceremony.
