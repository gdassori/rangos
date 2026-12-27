# TPM2 sealing and an NV enrolment epoch — v1.1 design note (T09.8)

**Status:** proposal for review; no implementation, TPM provisioning, measured
boot experiment or hardware claim. T04.9's reviewed
[TPM2 keyslot design](04a-tpm2-keyslot.md) is the prerequisite and remains the
baseline. D04.5, D02.9/D02.10, D09.4/D09.5 and D09.15 are unchanged. This note
studies an additional, optional policy for that keyslot, not a new update or
release mechanism. Its availability is conditional on the validation below.

## Problem and boundary

D04.5 allows an opt-in TPM credential for slot 2 of the installed encrypted
LUKS2 root, sealed for authenticated measured boot (SHA-256 PCR 7 and 11 at
an exact early phase). After a verified UKI upgrade, a new credential can be
sealed for the new measurements. But an old signed UKI may still be accepted
by the firmware, and an offline attacker may restore an old LUKS header,
including the corresponding old wrapped TPM object. PCRs alone can then
match the old policy. Removing the old slot from today's header or writing
an epoch into `/etc`, the ESP, a header token or a UEFI variable does not
revoke that copied policy.

**Proposal:** an enrolment epoch in an owner-defined TPM NV counter, included in
every automatic-unlock policy, makes an authorisation from an earlier epoch
unusable after a verified transition on the same TPM. This is intentionally
narrower than a system rollback floor. It must not be marketed as protecting
all disk contents against rollback, making a stolen intact laptop require
a second factor, enforcing package versions, or defending a running root
compromise. The normal passphrase, recovery key and separate login
credential remain independent. They may deliberately unlock a recovered
older disk/image; this is not an automatic TPM unlock.

| Scenario | Intended protection / limit |
|---|---|
| Copied encrypted disk on a different TPM | The wrapped credential is device-bound; use passphrase or recovery. |
| Old signed UKI + old header + old wrapped object on the same intact TPM, after epoch advance | Automatic unseal denied, even if the old PCR values can be reproduced. |
| Only an old package or mutable root tree is restored with the current UKI and header | Not detected by the epoch; package trust, backups and manual recovery remain separate. |
| The current image is booted with current authorisation on a stolen laptop | Automatic root unlock may occur; the normal login remains required; no new second factor. |
| Counter increment or deletion authority used without local consent | Can destroy availability or force an epoch transition, not restore a retired epoch. Compromise of the unseal policy, wrapping keys, measured firmware or running root is outside this guarantee. |
| TPM cleared/replaced, NV removed/redefined, index or hierarchy no longer verifiably the enrolled one | Retired policy stays denied; missing or changed NV/TPM state requires passphrase recovery and explicit new enrolment. An identical redefinition is not necessarily observable, but cannot repeat a previously attained epoch for the same Name. See the lifecycle gate below. |
| Restored virtual machine *and* restored virtual TPM state | The counter can be rolled back with the virtual TPM. A virtual TPM is not an independent monotonic anchor unless its provider proves that property. |

D09.6's signed release manifest and `os-verify` keep their existing
**ISO-only** rollback-floor and trust-epoch semantics. An NV enrolment epoch
has no ordering relation to a release manifest, `apk` version, package
snapshot, `/etc` commit, `rang generations` generation or `dbx` version.
D09.14 and R09.6/R09.10 still describe the installed system's weaker package
rollback guarantees. A new counter value is not proof of package integrity.

## Proposed policy and provisioning

- Retain the T04.9 independently generated high-entropy unlock credential,
  wrapped by the local TPM's storage hierarchy, valid for an explicitly
  authorised measured UKI **before** the unseal phase is closed. Retain the
  SHA-256 PCR 7 + 11 policy, phase closure before passphrase entry or less
  trusted code, alternate EFI boot-path acceptance gate and recovery rules.
  If those rules cannot be made real on a machine, the counter is not a
  substitute: leave TPM unlock unavailable there.
- Provision a dedicated nonvolatile monotonic counter for this enrolment.
  Allocate a handle through a reviewed reservation/provisioning procedure;
  never use a handle that happens to be empty or overwrite an existing index.
  On a shared TPM the index/credential pair must be unambiguously owned by
  this installation, without using a different installation's counter or
  deleting its NV data. An implementation and allocation registry are not
  specified by this design note. If ownership/capacity is uncertain, refuse
  enrolment rather than guessing.
- Initialise the counter with approved owner authorisation, read and verify the
  actual value and final public area/Name after its first increment. Do not
  assume an initial value of zero or that an unwritten index has the same
  Name as a written index. Record the expected index identity, LUKS UUID and
  enrolled epoch only as diagnostic/association metadata. That metadata is
  replayable; it is **not** the authority. The sealed object's TPM policy is
  bound to the provisioned index identity and the epoch operand.
- The policy requires both `PolicyPCR` for the authorised measured state and
  `PolicyNV` for equality (`TPM_EO_EQ`) to the enrolled epoch at offset zero
  across the whole unsigned eight-byte counter value (TPM-defined encoding),
  plus command binding to Unseal. There is no password/auth-value-only
  alternative and no OR branch that omits either assertion. Equality is what
  invalidates an old credential after the counter increases; testing
  `counter >= enrolled_epoch` would instead preserve its old authorisation.
  The exact trial/live policy sequence, attributes, public Name calculation
  and byte encoding must be validated on the selected tools/TPM before
  enabling it. A sealed object and policy digest constructed in userspace
  are not by themselves proof that the hardware will enforce those terms.
- Use an ordinary owner-defined eight-byte counter as the candidate
  (`TPM_NT_COUNTER`, `TPMA_NV_PLATFORMCREATE` and `TPMA_NV_POLICY_DELETE`
  clear). Keep `TPMA_NV_ORDERLY` clear so this low-frequency enrolment counter
  uses the nonvolatile value, not a volatile count that can jump after
  unorderly shutdown. A candidate authority split is `AUTHREAD` with an
  empty, nonsecret index read authorisation for the predicate, and
  `OWNERWRITE` with a separately held owner authorisation for increment;
  do not allow `AUTHWRITE` with that read credential. The owner may also
  undefine its index. Only the locally approved enrolment/retirement
  operation should use the owner credential; no early-boot image, header,
  ESP or ordinary service holds it. Do not take over a shared TPM or assume
  its owner is safely configured. If safe owner authority and allocation
  cannot be arranged, decline enrolment. A platform-created counter with
  protected deletion is an optional additional defence where supported,
  not a requirement: allocation of an index with `TPMA_NV_POLICY_DELETE`
  requires platform authorisation, normally reserved to firmware on a PC
  (TCG Part 1, rev 1.83, section 37.2.3).
- **Deletion/recreation gate:** the NV counter specification supplies the
  missing protection. An unwritten counter has no usable epoch. On its
  first increment the TPM must produce a value strictly above the values
  previously attained by a counter of that Name, even after deletion and
  redefinition (TCG Part 1, rev 1.83, section 37.2.6.3, notes 1–4;
  Part 3, rev 1.38, sections 31.2 and 31.8, defines an even stronger
  all-counter initialisation rule). The reference implementation achieves
  this with a high-water mark including deleted counters; the policy
  depends on the same-Name guarantee, not a particular global allocator or
  an assumption that the first value is one. An identical public area may
  yield the same Name, but it cannot revive a policy for an earlier
  attained value: equality is essential. After `TPM2_Clear` the owner NV
  index is removed and the Storage Primary Seed changes (Part 3,
  section 24.6.1; Part 1, section 14.4.4); require storage-hierarchy-bound
  nonmigratable wrapping so the old sealed object's private blob cannot
  load again even if the numeric value were repeated. Neither a different
  TPM nor a newly derived storage primary key can unwrap it.
- Treat deletion or unauthorised advancement of the counter as a denial
  of service for the current automatic unlock rather than a way to restore
  a retired one. A stale copy of a policy for an epoch **never attained**
  (for example a deliberately pre-authorised, durably staged future
  policy) is not revoked by the counter rule: an authority that advances
  to that value could enable that intended new measured state early.
  Do not claim detection of every identical redefinition or security of
  transition timing against an actor with increment/delete authority.
  Keep local consent, stage verification and session closure mandatory.
  A known loss/replacement or uncertain association must go through
  passphrase recovery and an explicit new trust ceremony; no automatic
  reconnection to a disk-supplied epoch. Demonstrate the actual old-blob
  failure after deletion/redefinition and clear on each supported TPM
  before enabling the feature; specification reading is not hardware
  evidence. If an old attained policy can still unseal, withhold it.

- Read and evaluate the live counter in the TPM policy session for **every**
  unseal attempt. Refuse missing, inaccessible, mismatched public identity,
  exhausted/unsupported, malformed or uncertain NV state. No comparison to
  a cached or on-disk number can substitute. Session handling follows the
  T04.9 end-of-unseal phase: discard live/saved policy sessions, flush loaded
  objects and close that phase before the passphrase prompt, recovery shell,
  root mount or mutable code. No session authorised before an increment may
  survive the transition, be saved on disk or be reused for a later unseal.
  Test that an old session/context cannot bypass the epoch check; do not
  assume a previously executed PolicyNV is continuously re-evaluated by the
  TPM at Unseal time. If exclusive early-phase access cannot be established,
  retain passphrase-only operation.

## Transition for enrolment and kernel upgrades

Follow T04.9's local consent, verified running image and two independent
recovery slots requirements. No counter advance per package update, per boot,
per failed boot or merely because an image with different PCRs was observed.
This prevents accidental lockout and avoids NV write endurance/rate issues.
There is no remote authorisation server or signed multi-image policy.

First enrolment: after a verified passphrase boot, explicitly initialise a
fresh owner-defined counter and prepare a credential for the attained epoch and
intended early measurement. Make the header/association durable, preserve
slots 0/1 and the external recovery material, then verify the next cold boot
and exact phase closure. If protection cannot be verified or enrolment is
interrupted, use the independent recovery slots. Never retry by silently
creating an index at the recorded disk value. Existing PCR-only enrolments
cannot be retroactively revoked by an NV counter: first migrate under local
approval, then document that any copied old PCR-only objects are still a
residual risk unless separately invalidated. Do not enable a downgrade to
PCR-only as an emergency path.

For an existing counter-backed enrolment at epoch `e`:

1. The existing kernel hook builds, signs, verifies and durably replaces the
   UKI as in T04.9, retaining the repair image. Do not increment NV during
   apk or the hook, on a failed build or on an unverified ESP write. The
   previous TPM policy remains available for the old measured image until
   the person approves a new enrolment. Check the real hook result, not
   just apk's exit status.
2. Boot the verified intended new UKI using the existing passphrase if its
   measurements differ, close the early phase and complete normal login.
   Confirm the actual running image/kernel and measured pre-unseal policy,
   the correct root and the enrolled TPM index, independent recovery material,
   and the local person's explicit approval to retire the old authorisation.
   Refuse silent re-enrolment on an old repair image, replayed token, or
   unexpected measurement. Serialize the epoch transition with other
   enrolment operations; no trusted-phase unseal sessions may remain live.
3. Read the actual counter `e`. Prepare a new wrapped credential with policy
   for the verified new measurement **and exactly `e + 1`**, including an
   independently generated key. Prepare its corresponding temporary keyslot
   or recoverable pending metadata under T04.9's header update rules. Check
   the new slot association, exact prospective policy digest using the
   verified index identity, and durable readback of all bytes. A trial policy
   can construct the prospective digest but cannot prove a successful live
   unseal before increment. If there is no safe temporary slot or the staged
   header cannot be recovered, choose explicit passphrase-only re-enrolment
   rather than removing either recovery slot or extending the old policy.
   Do not create two permanently accepted epochs or a `PolicyOR` fallback.
4. Commit the irreversible boundary only after the stage and recovery paths
   are verified: increment that exact index once using the separately
   authorised local operation. Read back the live value. A timeout/lost
   command response is ambiguous: re-read the authenticated index, never
   blindly retry the increment. If still `e`, a newly authorised retry is
   possible only after revalidating the stage; if `e + 1`, the old policy is
   retired, finish the verified stage or use passphrase recovery; any other
   or uncertain result is fail-closed. Refuse overflow or rate/resource/
   authorisation failure; do not reset or roll the counter back.
5. After verified increment, finalise the pending association to the normal
   TPM slot 2 and remove only the proven superseded TPM enrolment. Preserve
   slots 0 and 1, keep recovery data, and never reconstruct an old policy
   just to make the `.bak` boot automatically. Do not trust a "complete"
   marker on the disk instead of the live TPM. A crash may leave only
   passphrase unlock available; diagnose and repair under explicit approval.
   Confirm a fresh cold boot with the new measured UKI and epoch, independent
   login, phase closure and actual failure of old image/header replay before
   reporting the new enrolment active. Until then report pending/recovery,
   not success.

On an explicit disable, remove only the intended TPM enrolment, keep both
independent recovery paths, and verify passphrase-only boot. Removing a disk
slot does not revoke a copied header: if the user requests durable retirement
of a counter-backed old enrolment, an approved counter advance (with no new
TPM authorisation at that epoch) may retire it. That is a separate irreversible
operation with the same verification and recovery requirements. Do not
undefine/recreate a counter as a substitute for irreversible retirement;
never touch unrelated NV resources. Previously copied PCR-only objects remain
outside this property. If old replay cannot be ruled out after decommissioning,
state that limit rather than calling disable cryptographic revocation.

### Crash/recovery matrix

`e`/`e+1` below always mean the *verified hardware value*, not disk state.
The ordinary passphrase-only recovery route from T04.9 remains available;
if uncertainty prevents closing the TPM-capable boot phase, halt and use the
separate verified passphrase-only boot path rather than an early rescue shell.

| Interruption / observation | Expected result and repair |
|---|---|
| Failed hook, new UKI not durably activated | No advance. Prior policy remains as before. Repair with existing recovery procedure. |
| Stage partially written or power loss before increment | Counter still `e`; prior valid image/header may unseal, future policy cannot. Verify stage or discard it under local consent. |
| Stage durable, response to increment lost | Read exact index identity/value. Never blindly increment again. Decide only as step 4 above. |
| Counter `e+1`, old header token restored or only old UKI left | Old policy denied. Use passphrase/recovery. Do not decrement or silently enrol old image. |
| Counter `e+1`, staged credential durable but final activation interrupted | Finish only a verified exact association for `e+1` and the explicitly intended image; otherwise passphrase-only recovery and explicitly authorised fresh transition. |
| Counter `e+1`, lost new blob or removed temporary slot | Old blob stays denied. Passphrase-only recovery; new enrolment requires the full local trust procedure. |
| Counter identity/value unreadable or abnormal, including rate/space failure or overflow | No automatic unseal or counter reset; diagnose, close the phase, use passphrase-only recovery. |
| Header clone contains a future or unrelated epoch | It cannot authorise current TPM unseal merely by changing disk metadata; the sealed proof and live counter must match. |

No crash state is allowed to recover by offering a less restrictive auto-
unlock policy. An attacker who can destroy the header or remove TPM access
can cause denial of service; this note provides an independent recovery
route, not an availability guarantee. Losing both passphrase and recovery
key still risks permanent loss.

## Validation required before implementation can claim the property

Use disposable TPM/NV state and test credentials, in a QEMU/OVMF + TPM2
fixture first, then on supported real hardware. No production key, personal
credential or unrestricted TPM dump in a report. Record command success,
actual public attributes and Names (without unique device identifiers),
PCR bank, exact phase/event sequence, anonymised observed epochs and the
actual unseal outcome, not just a successful userspace token parse. Do not
claim physical reset/ownership behavior from an emulator alone.

| Case | Required evidence |
|---|---|
| Baseline and unsupported hardware | Successful independent PCR/phase test from T04.9, then normal counter-backed unlock and login; no TPM/no NV support stays passphrase-only. |
| Policy conjunction and byte order | Right PCRs + matching epoch unseal, wrong PCRs with matching epoch deny, right PCRs with lower/higher epoch deny. Test values crossing byte boundaries; verify no alternate auth path. |
| Old signed image and old copied header | Before transition old policy can unseal; after exactly one advance, same old image+header+blob cannot; current new combination succeeds. A stale token edited to the new epoch must not succeed. |
| Ordinary package rollback and manual recovery | Show explicitly that the epoch does not enforce package contents or prohibit the independent passphrase recovery. Do not report those as protected. |
| NV identity substitution, competing installation, deletion/redefinition/clear | Wrong Name denied; unrelated NV untouched. With a disposable owner-defined index, save old object/header/Name, delete it with owner authority, recreate the same definition and first increment; inspect final Name and show a strictly greater value, then attempt the old blob with the old PCRs. Separately clear and reprovision the TPM and show the old storage-wrapped blob cannot load. Test actual physical lifecycle, not only an absent handle; otherwise withhold feature. |
| Read vs increment/delete | The boot predicate can be evaluated with the nonsecret read right but cannot increment/undefine; approved owner operation advances once. Exercise the owner increment/delete capability and show denial of old unseal and independent passphrase recovery. Verify TPM rate/resource failure and lost-response handling without repeated increments. |
| Reuse of live or saved policy session | Old authorised session/context cannot release the old credential after a transition or after phase closure; uncertain close halts. Test foreign/missing token, timeout and failed unseal too. |
| Cut at each durable boundary | Stage, header sync, increment, lost reply, activation/removal and final verification; verify slots 0/1 remain usable; no earlier epoch accepted after successful advance. |
| Re-enrol/disable/clear and recovery | Correct credential after locally authorised new enrolment; no auto re-enrol after TPM loss/replacement; retired epoch denied while the intact index is retained. Explicitly document PCR-only migration/replay limitation. |
| Restored virtual TPM | Show the limit with a disposable snapshot of both VM and TPM, not a passing hardware anti-rollback assertion. |

This matrix is a design obligation, not a set of passing test results. Any
failure that permits old automatic unseal at a newer attained epoch blocks
this optional feature. Where platform ownership, lifecycle or exclusive
phase binding cannot be assured, leave the current passphrase/recovery
mechanism in place. A PCR-only enrolment, if separately supported under
T04.9, must be described as PCR-only, not as the NV-backed policy.

## Out of scope and open implementation decisions

No TPM calls, NV handle assignment, keyslot changes, service/CLI, installer
updates, new signing service, online attestation, package anti-rollback,
measured filesystem, firmware update policy, v1.0 release-gate change or
claims about supported hardware. The exact owner credential handling,
resource allocation/attributes and TPM2-tools/cryptsetup integration need
measurement and independent implementation review. If the required
irreversible and non-replayable index lifecycle cannot be demonstrated,
retain the T04.9 limitations; revisiting the product threat boundary would
be a separate owner decision.

## Specification references

- [TCG TPM 2.0 Library, Part 1: Architecture, rev 1.83, 25 January 2024](https://trustedcomputinggroup.org/wp-content/uploads/TPM-2.0-1.83-Part-1-Architecture.pdf): sections 37.2.3 (NV deletion), 37.2.6.3 (NV counter initialisation, same-Name persistence) and 14.4.4 (Storage Primary Seed).
- [TCG TPM 2.0 Library, Part 3: Commands, rev 1.38](https://trustedcomputinggroup.org/wp-content/uploads/TPM-Rev-2.0-Part-3-Commands-01.38.pdf): sections 31.2 (NV counters), 31.8.1 (NV increment), and 24.6.1 (Clear).

The referenced clauses were checked as specification text; neither their
implementation on target hardware nor the complete PolicyNV sequence has
been exercised for this design task.
