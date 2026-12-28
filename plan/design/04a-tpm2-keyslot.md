# TPM2 keyslot for the installed root — v1.1 design note (T04.9)

**Status:** proposal for independent review, not implemented or measured.
T04.12 is the prerequisite (C24 in [00-conflicts](00-conflicts.md)); T09.8
may use this design for its separate sealing/NV-counter discussion. This
note extends D04.3, D04.5 and D04.12–D04.14 in
[04-storage](04-storage.md), D02.9/D02.10 in
[02-boot-image](02-boot-image.md), and D09.4/D09.5/D09.15 in
[09-security](09-security.md). The v1.0 passphrase and recovery paths,
unencrypted-install option, disk layout and update model do not change.

## Decision proposed

Offer manual, opt-in enrolment of an additional LUKS2 keyslot on the
installed encrypted root, with an independent login password still required.
The normal passphrase (slot 0) and recovery key (slot 1) stay valid and are
never automatically changed or removed. Slot 2 is reserved for the TPM2
credential, as D04.3 already states. A machine with no supported TPM,
without the required authenticated measured boot, with an unencrypted root,
or with an unsupported keyslot layout gets no TPM enrolment. A clear
diagnostic tells the user why and how to continue with the passphrase.
There is no TPM enrolment on a live or rescue medium.

The simplest acceptable initial policy is to seal an independently generated
high-entropy unlock credential for the *currently authorised measured boot*
to the local TPM's SHA-256 PCR 7 **and** PCR 11, using the TPM2 policy
mechanism (D04.5, `tpm2-tools`). A mismatch or any uncertainty never weakens
the policy. The first boot of a changed UKI may therefore need the existing
passphrase; after a successful, explicitly authorised boot the person can
enrol the new measurement. This is deliberate: no automatic enrolment for
an arbitrary boot state, no A/B slots, and no new trusted release signing
service for per-machine PCR values. An unattended update-unseal design
would require a separately reviewed signed-policy and rollback model;
it is not part of this proposal.

The reason to prefer a TPM-specific unlock credential over storing the user's
passphrase is that the TPM credential can be revoked independently. Losing
it does not change the passphrase, the recovery key or the disk's master key.
No plaintext unlock credential, TPM authorisation secret or passphrase is
persisted or written to the ESP, command line, log, `/etc` Git history or
backup. The LUKS2 header holds the normal encrypted slot and a recognised
TPM token containing only wrapped object material and public policy metadata,
bound to that header/device. An implementation spike must select a
maintained token format/cryptsetup integration; do not define a new
cryptographic format here. A copied header and wrapped object must not
unlock with another TPM. Root-only local state records public policy/UKI
identifiers and pending status (not a credential); exclude machine-bound
token state from configuration replication under X22.

## What the policy is intended to bind

| Item | Proposed rule at enrolment and early unlock |
|---|---|
| PCR bank | SHA-256, with both PCRs present and read successfully; no SHA-1 or empty-bank fallback. |
| PCR 7 | The enrolled Secure Boot trust policy (firmware state and measured authority/configuration). Secure Boot must be enabled and the running chain authenticated; Setup Mode, disabled verification or uncertain measurements are not enrolable. Policy/key/db/dbx changes are expected to require re-enrolment. |
| PCR 11 | The measured authorised UKI, including the relevant embedded sections and the actual phase at which the TPM credential is requested. Any kernel, initrd, embedded cmdline or phase change must either change the measured policy and cause fallback or be demonstrably covered by the measured identity. |
| Additional boot-path binding | PCR 7 + 11 is the baseline from D04.5, **not yet proof** of an exclusive authorised boot path. If testing shows alternate trusted EFI applications can reach or recreate the same pre-unlock values, the TPM feature must remain unavailable on that configuration until a reviewed additional measurement/binding (candidate: PCR 4 or an equivalent verified boot path) closes that gap. Do not silently relax the requirement or change the approved PCR baseline. |
| End of the unseal phase | The TPM-capable trusted initramfs must irrevocably extend a policy PCR (candidate: SHA-256 PCR 11, with a fixed, domain-separated phase event) before reaching passphrase entry, root mount, any recovery shell or other less-trusted code. Close the window on every path, including a foreign/missing token, timeout or failed unseal. If the phase cannot be closed and verified, stop; never proceed with a possibly reusable policy. |
| Root failure and recovery | The TPM-capable image must never give an unauthenticated console shell access to a TPM-opened root. An error after unlock (including a failed mount or missing init) must close the mapping and stop, without a debug/single-user shell. Only a distinct verified passphrase-only recovery boot whose measurements cannot satisfy the TPM policy may offer recovery. |
| TPM/keyslot identity | Seal to the local TPM; an enrolled token must refer to the correct encrypted root LUKS UUID and the TPM slot, never another disk, a label alone or the passphrase/recovery slots. TPM clear/replacement, moved disk, malformed or missing token, unsupported bank or timeout cause the passphrase-only path once the policy is definitively unavailable or the end-of-unseal phase is verified; otherwise stop. |

PCR semantics here are the design assumptions to validate, not evidence that
the shipped `systemd-efistub` package's
`/usr/lib/systemd/boot/efi/linuxx64.efi.stub` measures every relevant section.
The UKI is assembled with `efi-mkuki`, locally signed and started via the project's actual
systemd-boot route. In the future implementation spike, inspect the firmware
event log and PCR 7/11 values before and after the precise unlock phase,
including cold boots and different paths through the loader. Verify the
kernel, initrd, microcode, embedded command line and applicable phase are
really measured in the shipped stub, and compare the expected values with
the actual TPM at unseal time. The trusted initramfs must make the
measurements later in a login shell different from those at early unlock
by the mandatory phase extension;
there is no installed `systemd-pcrphase` to do this for us. Login-shell
PCR values are not an enrolment baseline. Do not
substitute a digest of the PE file for the PCR extend sequence; keep the UKI
hash as a separate audit identifier. If the measured identity is incomplete,
do not enrol.

Concretely, the candidate implementation uses a TPM policy session with
`PolicyPCR` selecting SHA-256 PCR 7 and 11 (and only a separately reviewed
additional binding if needed); its authorised policy digest is computed from
the measured **pre-unlock** PCR values, not from a guessed UKI hash. A
trusted measurement-only passphrase boot of the exact signed image can
capture the relevant event sequence and PCR values at the proposed unlock
point. Before enrolment, compare the reconstructed measurement to the
trusted recorded early values and the actual image; prove the recording
cannot be replaced by an untrusted ESP file or unrelated later boot. A
trial policy computed for those values may be used to create the sealed
object after the root is open, but releasing it at boot requires an actual
TPM policy session satisfying those PCRs. If a trustworthy early-phase
measurement/verification path is not obtained, retain passphrase-only
operation. This describes the policy, not a bespoke TPM token serialization
or cryptographic implementation.

Secure Boot policy D09.4 retains the Microsoft UEFI CA by default for boot
compatibility. That policy alone is not an entitlement to automatic disk
unlock. A broadly trusted boot chain can admit another signed environment,
and PCR 11 extensions are not a secret. The opt-in TPM feature must prove
that no alternate allowed boot path can obtain the same policy and release
the key (see additional binding above). If this cannot be demonstrated with
the retained CA, the TPM option is unavailable there; the user can retain
their ordinary passphrase without changing firmware policy. Restricting
trusted authorities for optional enrolment, if required, is a separate
explicit user decision; no keys are removed by this feature.

### Threat boundary

The feature is intended to protect an offline disk copied away from its
enrolled TPM and to reject changed or unauthorised measured boot paths.
It is not a substitute for the login password or an independent second
factor on a stolen intact laptop that can boot the authorised image. It does
not protect a running unlocked system against root compromise, memory
extraction, TPM hardware/bus attacks, malicious firmware or all physical
attacks. Root already controls the installed system and can change keyslots;
the threat model does not treat root as a trustworthy enrolment authority
without the person's explicit approval. At most an unchanged PCR state
identifies a measured boot, not the owner or the integrity of every mutable
file on the root filesystem. A LUKS header backup may contain an old slot
and token; restoring it may restore the old authorisation. An old image plus
an old header cannot be ruled out without a separate rollback policy.
T09.8 owns any TPM NV counter study; do not claim cryptographic anti-rollback
from PCR matching or from an on-disk generation number.

## Enrolment and early boot

1. The person opts in at a local trusted console after a successful
   passphrase boot of the verified installed system. The implementation
   confirms the boot chain/TPM policy above, the correct LUKS2 target,
   keyslot 0 and 1 availability, the external recovery-key/header-backup
   procedure of D04.3, and enough free header/keyslot capacity. Require an
   existing LUKS credential to authorise enrolment; use the existing
   interactive cryptsetup mechanisms for this check, never a secret on an
   argument or in a shell variable that is exported. Do not proceed if
   recovery cannot be confirmed.
2. Build the future mkinitfs TPM2 feature and signed UKI through the existing
   kernel hook, with the passphrase capability retained. Establish the
   actual pre-unlock PCR policy of this image (using a verified measurement
   method); the boot-builder may not seal to the running kernel's later
   PCR state. If this first installation changes the measured UKI, boot it
   with the passphrase, then enrol from the new, verified image. Merely
   adding a token must not make another UKI rebuild necessary; otherwise
   the policy would be invalidated by its own enrolment.
3. Generate an independent random slot credential and a TPM-sealed object
   for the measured policy. Add and verify it through cryptsetup's
   maintained API, associating the TPM token with slot 2. Secrets are
   short-lived, kept in memory or a narrowly scoped protected RAM channel,
   no environment/argv, no temporary disk files or logging. Discard them
   after use. Validate header/token association and slot authentication;
   if full pre-unlock unseal cannot be exercised in the running boot phase,
   report enrolment as pending validation, not successful automatic unlock.
4. Commit/verify the slot/token association before reporting enrolment.
   A crash or failure at any point may leave no TPM token or leave a
   pending/invalid token, but the normal authorised passphrase and recovery
   slots must still work. Do not silently remove any unrelated token or
   keyslot. If state is ambiguous, ask for a human repair with the normal
   credential, not an automatic overwrite.
5. On the next boot the early mkinitfs path detects the exact encrypted root
   by the existing UUID, validates the token and checks the TPM policy at
   the defined phase. Make one bounded attempt (no infinite retries or
   blocking prompts; select a measured finite timeout in the spike).
   The initramfs owns this whole security boundary: on any outcome (success,
   rejection, timeout, malformed/missing/foreign token or skipped attempt),
   stop the unseal operation, retire its sessions and transient material,
   read and extend the selected SHA-256 policy PCR with the end-of-unseal
   phase event, and verify the resulting value matches the expected extension
   of the value just read (and cannot satisfy the pre-unlock policy). Do this before a passphrase question,
   root mount, recovery shell or execution of any code from the mutable
   disk. A successful mapping is the same dm-crypt/ext4 root as before;
   the credential is discarded before crossing that boundary. In particular,
   never condition the extension on finding a matching TPM token on the disk:
   a foreign root header may be replaced by an attacker while the UKI and TPM
   still have the original policy. A timeout must not leave a surviving
   helper with an outstanding unseal session. If the TPM is genuinely absent
   or the required bank definitively unsupported, no such policy can be
   satisfied and the ordinary passphrase path is available. If an enrolled
   policy might still be satisfied but extension/verification cannot be
   completed (including an unavailable TPM interface), stop, close any mapping
   opened in this attempt, and direct the person to the distinct verified
   passphrase-only recovery boot. Do not equate an inaccessible TPM with an
   absent TPM. Only after this boundary is verified may a failed unseal fall
   back to the **existing** console passphrase question, with a short,
   non-secret reason. Recovery key remains available there; no network or
   external secret service is required. Measure and implement the gate in the
   trusted initramfs rather than an OpenRC service on the unlocked root.
6. A TPM-capable image must fail closed on every pre-login recovery path.
   In the shipped mkinitfs init, errors after `nlplug-findfs` (mount failure,
   missing init in the root, and recovery-shell paths) and an editable `single`
   parameter need particular attention. Do not allow any console/debug shell
   during the pre-unseal window or after a mapping has been opened
   automatically, even if the kernel and PCRs are unchanged. Close the mapping on failure if possible and halt/reboot;
   a failed close must still stop without offering a shell. Verify that every
   path, including `single` and other command-line overrides, is either rejected
   by the authenticated measured policy or cannot reach a shell. Investigate
   mkinitfs's existing `panic=` route as a candidate, but it is not evidence
   that all paths are covered. A separate verified passphrase-only recovery
   image must have measurements that cannot unseal this policy, and require
   the typed credential before access. If the stock init cannot enforce the
   boundary with a narrowly scoped, reviewed feature, do not enable TPM2
   enrolment; no unreviewed replacement init is part of this design.
7. If TPM unlock succeeds, the normal login password is still required.
   D08.1/T08.1 already makes this safe by design: the existing
   `os.unlock=ask` marker is emitted only for an initramfs that can unlock
   solely with the typed passphrase, and any LUKS token disqualifies
   autologin (see [08-session-ui](08-session-ui.md) D08.1). A TPM-capable
   image must never emit that marker and must never bypass greetd login;
   even a successful fallback through a TPM-capable image gets the login
   screen. The older image must also reject autologin while the header
   carries a token. Do not infer identity merely from an unlocked volume.

User-facing status should distinguish unavailable, passphrase-only, TPM
enrolled, pending first successful TPM boot, PCR mismatch/fallback, and
needs re-enrolment; no private data or device identifiers should be sent
with telemetry. Exact command names and token plugin packaging belong to
the implementation. All changes to enrolment, disable, and re-enrolment
require explicit local user authorisation; the ordinary user or an agent
must not silently authorise a TPM policy change through a persisted
privilege grant.

## Kernel/package upgrade procedure: one UKI, no A/B

The earlier wording of T04.9 referred to Alpine's `secureboot-hook`.
D02.9's **as-built** correction T02.18/F81 uses `kernel-hooks` with
`/usr/libexec/os/boot-image` (source `templates/boot-image`, linked as
`/etc/kernel-hooks.d/50-boot-image.hook`) instead. The command line comes
from `/etc/kernel/cmdline`. T02.14/T09.13 are to add signing in that
mechanism; this design requires that verified signing path before TPM
enrolment, not that those tasks are already complete. The user still
updates through `apk` and the hook rebuilds the one current
`/boot/efi/Alpine/linux-lts.efi`, retaining its `.bak` and previous
kernel modules as D02.9 specifies. Do not introduce a new image builder or
two-slot orchestration.

1. Before update, warn a TPM-enrolled user that a changed kernel/initrd/UKI
   or Secure Boot policy will likely require the normal passphrase and later
   re-enrolment. Confirm access to recovery material. Do not change the
   existing TPM object, slot or policy while producing the new image.
2. The normal kernel hook builds, checks, signs, copies and verifies the
   new image under its existing lock, with the existing durable
   replacement and backup rules. Record the expected new image hash and
   kernel identity only after a successful verified activation and sync.
   `kernel-hooks` can report a failed rebuild even when `apk` itself exits
   zero (D02.9); do not infer success from `apk` exit status. Check the
   hook result, actual ESP contents, signatures and intended kernel first.
   If a hook, signature check, space check or durability check fails,
   preserve the previous policy and advise going through existing
   [recovery](../../docs/recovery.md); no PCR or keyslot change on failure.
3. Reboot into the intended signed new image. A PCR mismatch is the
   expected safe result: the TPM does not release its key, the initramfs
   closes the unseal phase, the existing passphrase unlocks, then the
   ordinary login authenticates the user.
   If the previous image is selected from the menu, it may still match the
   old policy until re-enrolment. In both paths the token means login stays
   required. A failed boot is recovered by the existing `.bak`/rescue
   procedure with the passphrase or recovery key, not by accepting an
   unmeasured image or making a weaker policy.
4. After the new signed image successfully boots, check the installed vs
   running kernel, authorised Secure Boot state, measured identity at
   unlock phase, expected UKI hash, correct LUKS UUID and user credential.
   Ask explicitly to replace the TPM authorisation. Never re-enrol
   because merely a PCR changed or a boot succeeded, or automatically
   from the contents now on the ESP; verify the intended updated image.
   Do not re-enrol a previous/rescue image by accident.
5. Create and validate replacement sealed credential and association. An
   implementation may use a spare temporary keyslot to make the change
   recoverable, then remove only the superseded TPM token/keyslot after
   verifying the new authorisation and keeping slots 0 and 1 intact. Slot
   2 remains the normal persistent TPM slot; no permanent second UKI
   policy or slot is introduced. If interruption prevents transactional
   replacement, the safe repair state is passphrase-only (with an explicit
   pending/invalid TPM diagnostic). Any removal or reassociation must
   prove the slot belongs to TPM enrolment, never guess based on a slot
   number in a foreign header. Do not claim a new automatic unlock until
   the subsequent cold-boot check succeeds.
6. After verification, the normal current TPM policy authorises only the
   new measured boot. The retained `.bak` is a repair path: if it differs
   in policy it should now require the passphrase. Do not keep indefinite
   dual-policy exceptions for old UKIs. Old-header rollback and explicit
   human-authorised recovery still have the limits above; T09.8 must
   evaluate any stronger protection. Apply the same sequence to db/dbx
   changes, Secure Boot key rotation, initramfs changes and any other
   change in the measured inputs.

## Disable and recovery procedure

- Offer an explicit disable operation which authenticates an existing
  passphrase/recovery credential, verifies the other recovery slots and
  removes only its TPM object/token and corresponding slot, then verifies
  passphrase-only unlock. It must not clear the TPM, delete another
  enrolment, remove a signing key, or destroy a header backup. It does not
  revoke an old copied header.
- TPM failure/clear, motherboard replacement, firmware updates, changed
  Secure Boot db/dbx, lost wrapped object, moved disk or mismatched PCRs
  do not call for reformatting or slot removal at boot. Prompt for the
  existing passphrase/recovery key. Validate the new environment before a
  separate opt-in enrolment; reject unattended or remote re-enrolment.
- Loss of both passphrase and recovery key still risks permanent loss.
  A functioning old TPM slot might be able to open the existing image,
  but cannot be treated as a portable backup, a recovery-key substitute or
  guaranteed after any update. Restore the header only from a known
  backup with explicit human review, never from untrusted ESP content.

## Future implementation validation (not executed by this design task)

| Check in OVMF + swtpm and on representative TPM2 hardware | Accept only if |
|---|---|
| Existing encrypted install; no TPM/unsupported PCR bank/unencrypted install | no enrolment offered or applicable; existing passphrase/recovery boots remain unchanged. |
| Supported enrolled boot, repeated cold boots, correct measurement phase | known PCR/phase values match real measurements; unseal works; independent greetd password required; v1.0-only image without a token behaves unchanged. |
| Substitute UKI kernel/initrd/microcode/cmdline, changed PCR 7, Secure Boot off/Setup Mode, missing/measured-differently section | unseal fails or enrolment is unavailable; passphrase fallback within a measured bound; no automatic login. |
| Alternate signed boot route, boot editor/add-on, Microsoft-authorised boot environment, attempted reproduction of PCR 11 extensions | no unseal for a different boot path; if not proven, withhold enrolment and review additional policy binding before enabling. |
| Healthy kernel upgrade using real kernel hook, before/after re-enrolment | first new-UKI boot falls back when PCRs differ, current verified image re-enrolled only after local auth, next cold boot unseals; previous UKI is not silently re-authorised. |
| Rebuild failure despite apk exit 0, out-of-space, bad signature, interrupted rename/sync, power loss around LUKS token/slot replacement | existing hook recovery works; no early policy/slot mutation; passphrase and recovery key remain usable; state reports actual result, not inferred success. |
| TPM missing, cleared, replaced or moved disk; corrupt/missing token, timeout | bounded safe fallback only once the policy is definitively unavailable or the end-of-unseal phase is verified; no reformat or automatic reseal. |
| Damaged root behind intact enrolled LUKS header (mount error or missing init), `single` and other recovery/debug routes | no unauthenticated shell and no usable open volume on failure; stop if mapping cleanup fails; the separate verified recovery boot requires the passphrase. |
| Foreign LUKS root with its own passphrase, missing or foreign token, but the original enrolled TPM object retained for the test | close the unseal phase before prompting or mounting; after fallback login the original wrapped object cannot be unsealed with this boot's PCRs. |
| Forced PCR extend error, uncertain TPM access, timeout with in-flight helper, or attempted early-phase re-entry | no passphrase prompt or mutable system execution while the old policy could still be satisfied; no reusable session, no shell with a TPM-opened mapping. Verify normal/rejected attempts extend exactly as expected and a distinct measured recovery image cannot satisfy the policy. |
| Header clone/restore, old UKI with old authorisation, rollback after re-enrolment | document the real old-header limitation; no claim of rollback resistance until T09.8's separate policy is reviewed. |
| Disable, interrupted re-enrolment, nonstandard occupied slot layout | no unrelated keyslot/token changed, passphrase and recovery remain, no stale success. |
| Inspection of UKI, ESP, initrd, header, process args, logs, backups and Git history | no plaintext credential at rest or secret in diagnostic/telemetry; only expected public/wrapped TPM metadata. |

The spike must measure package/initrd size, boot timing including
passphrase-fallback timeout, and the actual mkinitfs integration for Alpine
before an implementation task is accepted. The spike must demonstrate that
an enrolled policy cannot be reached by any editable boot/recovery option
before the mandatory extension, and that no already-authorised TPM session
survives it. No TPM code, Secure Boot
enrolment, NV counter mechanism, login change, test image or hardware claim
is delivered as part of this note.
