# 9. Security

## Scope
Threat model, the keys and signatures that make an image trustworthy, Secure Boot with own keys, update verification and anti-rollback, secrets
at rest, supply chain, vulnerability tracking, the telemetry privacy boundary. Not here: the agent permission broker and the agent sandbox (06,
referenced under Interfaces), the boot mechanics (02), the LUKS layout (04), views security (07), the box/deb install flow (05).

## Binding inputs
- "Agent power: User + ask for root": the agent runs as the user and asks before any root action (broker = area 06).
- "Updates: Signed images + local rebuild", always with A/B rollback. "Secure Boot: Own keys, optional". "/data: LUKS2 by default".
- "Telemetry: Opt-in crash/usage". "Browser: Chromium native only". "Hosting: GitHub org". "Alpine: Stable, bump each release".
- D6: boxes are a convenience boundary, not a security one. D1: the root is in RAM and rebuilt from the signed UKI on every boot.
- Phase-0 finding F8 (tasks.md): mkinitfs removal edits the apk db; supply-chain checks must understand that image state.

## Decisions

### D09.1 Threat model
- Decision. Assets: **A1** credentials (the user's Claude subscription login `~/.claude`, SSH keys, tokens, Wi-Fi PSKs, backup key);
  **A2** user data (`/data`: code, models, recipe); **A3** the machine (integrity of what boots, availability, the ability to do root things).
  Adversaries and the mitigation set (details in later decisions):

  | # | Adversary / vector | Targets | Mitigations (decision) | Residual risk |
  |---|---|---|---|---|
  | T1 | Malicious apk package or compromised mirror | A1-A3 | Alpine index signatures + keys pinned in-repo (D09.9); runtime `apk add` lives only in RAM, gone at reboot; persistent changes go through the recipe + `rang rebuild --diff` review (D09.7 local path); lockfile + SBOM (D09.9, D09.10) | a package in the *recipe* is trusted once approved |
  | T2 | Malicious `.deb` / external repo (box) | A1, A2 | per-`@repo` key fingerprint pinned and shown at add time (D09.9); runs in a rootless box, not in the core; no systemd units, no kernel modules (D6); the box shares the kernel and the user's `$HOME`, so it is **not** a boundary for user data | a box can read `$HOME`; documented; keys in `~/.claude` are the main exposure, see T3 |
  | T3 | Prompt injection reaching the agent (web page, file, repo, tool output) | A1, A2, A3 | root actions always ask (06 broker; the agent cannot reach `secrets/`, mode 0700 root); credentials only for the one agent that needs them; no secrets in env or cmdline; egress and file-scope policy is 06's job; persistence locations (autostart, `~/.profile`, cron, mise shims, systemd-less hooks) are broker-gated writes; the OS-level guarantee is that **root and the boot chain cannot be altered without a broker approval** | the agent *can* read and exfiltrate what the user can read (`~/.claude`, `~/.ssh`) unless 06's sandbox restricts it; this is the largest open risk and is owned jointly (R09.1) |
  | T4 | Stolen or lost laptop (powered off) | A1, A2 | LUKS2 argon2id with a strong-passphrase gate (04 D04.3); zram-only swap, no hibernation (04 D04.6); RAM root, nothing at rest on the ESP; secrets inside `/data` | cold-boot and DMA attacks on a running or suspended machine are out of scope; weak passphrase |
  | T5 | Evil maid (physical access, returns the laptop) | A1 (passphrase capture), A3 | Secure Boot with own keys + signed boot loader and UKI (D09.4); the UKI embeds the pack dm-verity root hash (02) | with Secure Boot **off** an attacker can replace the UKI and capture the unlock passphrase; the OS warns, see D09.5 |
  | T6 | Network attacker (Wi-Fi, LAN, hostile network) | A1-A3 | no inbound listening services by default (03); TLS to the update host plus **independent** signature on the manifest (D09.6); NetworkManager + iwd defaults (WPA3 where offered); `ssh` server off by default | captive-portal / DNS attacks on the *first* download of the ISO: users verify the signature (D09.6) |
  | T7 | Compromised update server / CDN / mirror | A3 | signed manifest, signed artifacts, version and expiry binding (D09.6); servers hold no signing keys | a denial-of-update (freeze) is bounded by `valid_until` |
  | T8 | Compromised CI or GitHub account | A3 (all users) | CI holds only a short-lived signing subkey (D09.3); the root key is offline; reproducible rebuild by an independent second runner (02 D02.6); protected branches, signed tags, two maintainers per release | a CI-key compromise within the subkey validity window can ship a malicious *signed* image; bounded by revocation (D09.3) |
  | T9 | Compromise of the project's telemetry endpoint / insider | A1, A2 | the client never sends anything covered by A1/A2 (D09.12); schema whitelist enforced in the client | metadata about installs (coarse hardware class) |
  | T10 | Another local user / service | A1-A3 | single-user OS; root-only `secrets/`; services run unprivileged (03) | no multi-user hardening in v1.0 |

- Why. The table is the contract: every mitigation below is traced to a row; items marked "residual" are the honest limits.
- Out of scope for v1.0: nation-state firmware implants, side channels, malicious hardware, a malicious kernel build from Alpine (we trust the signed
  Alpine packages, T1 covers transport only).

### D09.2 Two independent signature systems
- Decision. We use two key families and keep them separate:
  1. **Manifest keys** (ed25519, `minisign` format; Alpine `minisign` is 29 KiB) sign the release manifest and the trust bundle (D09.3, D09.6). Verified in userspace
     by the update tool and the USB writer; works with Secure Boot on or off.
  2. **Secure Boot keys** (X.509 RSA-3072, used with `sbsign`/`sbverify`, Alpine `sbsigntool` 238 KiB): sign `systemd-boot` and the UKIs so *firmware* enforces boot integrity (D09.4).
- Why. Different verifiers (firmware needs X.509/Authenticode; userspace can use small modern keys), different rotation cadence, and a failure of one does not forge the other.
- Rejected: GPG (large stack, trust-model baggage); sigstore/cosign (needs a transparency log online for verification; the updater must also work offline from a USB stick); `signify` (equivalent
  to minisign, OpenBSD key format has less tooling; Alpine has both, we pick minisign for the trusted-comment feature); a single RSA key for everything (firmware keys cannot be small).
- Evidence: `apk info -s minisign sbsigntool signify` in alpine:3.25 (29 KiB, 238 KiB, 166 KiB), 2026-12-24.

### D09.3 Image-signing key management
- Decision.

  | Key | Where | Lifetime | Used for |
  |---|---|---|---|
  | **Root manifest key** (ed25519) | offline, on two encrypted USB sticks in separate places + a paper copy of the passphrase; never on a networked machine | 5 years; rotated by a signed chain | signs the **trust bundle** only |
  | **Trust bundle** `trust.json` + `.minisig` | published with every release; the root public key is also compiled into the UKI and the installer | each bundle valid ~1 year, has `epoch` (monotonic) | lists the active CI subkeys (public keys, `not_after`), the revoked key IDs, `epoch` |
  | **CI release subkey** (ed25519) | GitHub Actions secret on a protected environment, required-reviewer release job | 90 days | signs each `manifest.json` |
  | **SB release cert** (RSA-3072, X.509) | CI protected environment | 1 year (firmware ignores expiry; it is a rotation marker) | signs systemd-boot and UKIs of official images |
  | **SB machine keys** (PK, KEK, db) | generated on the machine at install, private halves in `/data/secrets/` (root 0600) | life of the install | the user's own authority, re-signs local rebuilds (D09.4, D09.7) |

  Rotation: the root key signs a new `trust.json` every 90 days listing the new CI subkey (new `epoch`); the old subkey stays valid until its `not_after`. Revocation: a new bundle with the
  key ID in `revoked` and a higher `epoch`; clients keep the highest `epoch` they have seen (`/data/state/trust-epoch`) and refuse lower ones. Root rotation: a new root public key is announced in a
  bundle signed by the **old** root and published out-of-band (website, repo tag, release notes); the installer ships both for one release. Root compromise: new root, announced out-of-band, all users re-trust by
  reinstall (documented as the worst case, procedure in T09.7).
- Why. An offline root plus short-lived online keys is the minimum that bounds a CI compromise without forcing the owner to sign every nightly build. Epoch + revoked list gives revocation without a PKI online service.
- Rejected: CI holding the root (single point of failure); hardware token in v1.0 (nice later, T09.8); TUF full metadata (heavy; we keep its useful ideas: expiry, epoch, threshold of one root).
- Evidence: design; `sbsign` + `sbverify` mechanics measured in spike 3 below.

### D09.4 Secure Boot with own keys
- Decision. Secure Boot is optional and off until the user enrols. The installer enrols **our** keys; the user machine owns its PK.
  - Setup mode path (preferred): the installer writes `PK.auth`, `KEK.auth`, `db.auth` into `/loader/keys/PRODUCT_ID/` on the ESP; with `secure-boot-enroll` set in `loader.conf` systemd-boot enrols them on the next boot when the firmware is in Setup Mode (user clears the platform keys in the firmware menu; the installer prints exact steps and the vendor menu names it knows).
  - No-setup-mode path: the same keys are also placed as `.cer`/`.auth` files at the ESP root for the firmware's "enrol from file" menu, and `efi-updatevar` (Alpine `efitools`, 973 KiB) is offered from the running OS when the firmware is in Setup Mode and efivars are writable.
  - db contents: our release cert + the machine's local cert **+ the Microsoft UEFI CA by default**, because many laptops need it for GPU/NIC option ROMs; the expert option `--no-microsoft` drops it with a warning (Q09.1). KEK: our machine KEK + the vendor/Microsoft KEK entries kept. PK: the machine PK.
  - What is signed: `systemd-boot` (D02.2), every UKI, no pack (verified by the UKI's embedded dm-verity root hash, 02 D02.4). The UKI cmdline is part of the signed PE (`.cmdline` section); systemd-boot's editor is disabled; add-ons are not loaded.
  - A UKI verified by the firmware keeps the kernel lockdown assumptions: whether Alpine `linux-lts` enables lockdown in integrity mode under Secure Boot must be checked (T09.5).
  - Revocation of a released image: append the PE hash of the bad UKI to `dbx` with the machine KEK (`rang sb revoke <hash>`), triggered by a signed revocation notice in the manifest; also the primary protection against *downgrade to an old vulnerable signed UKI* (D09.6).
  - Per-machine values (keymap, Wi-Fi regulatory domain) are never on the signed cmdline (R1): they live in
    `machine.conf`, a plain, non-secret, whitelisted file on the ESP (04 D04.5, T04.11), read before `/data` is
    reachable. Tampering with that file is bounded by design: the closed key set and the whitelist mean an
    attacker who edits it can only change which keymap or regulatory domain gets applied (or trigger the
    default), never inject code or alter the boot chain the UKI's own signature already covers.
- Why. Own keys with a machine-held PK make revocation local and keep the firmware vendor out of the trust path; the systemd-boot auto-enrol removes the need for `sbctl` (10 MiB).
- Rejected: shim + MOK (needs a Microsoft-signed shim submission process and an extra loader); only Microsoft-signed distro keys (we are not one); sbctl (10 MiB package, a Go tool for a job the loader does); requiring Secure Boot (ruling: optional).
- Evidence: spike 3 (below) shows `sbsign`/`sbverify` over the current UKI. systemd-boot auto-enrol behaviour in OVMF is **not verified** (T09.4 does it in OVMF with a Setup Mode VARS file).

### D09.5 Behaviour with Secure Boot off
- Decision. The system boots and works. `rang status` prints `Secure Boot: off, boot chain not verified by firmware`; the installer says so in clear text and `rang status --json` exposes
  it. The update tool **still verifies** the manifest signature and runs `sbverify` against the release or local cert before staging (so a bad file never lands on the ESP through us). The unlock prompt shows a
  checksum line of the running UKI (a 12-character prefix of its PE hash) so a user can compare it to the one printed at install (a manual evil-maid check; cheap and honest).
- Why. Many corporate or cheap laptops cannot enrol keys; blocking them would exclude the audience.
- Rejected: refusing to install without Secure Boot; nagging at every boot.

### D09.6 Update verification and anti-rollback
- Decision. 09 owns the one manifest format (00-conflicts C8); 11 hosts it and 02's on-ESP copy cites it, neither
  invents its own fields or file names. File name, settled here: one file per channel, `<channel>.json` (`stable.json`,
  `beta.json`, X5), served by 11 under `manifest/`; the same JSON, detached-signed (`.minisig`), is staged on the ESP
  as `\EFI\PRODUCT_ID\manifest-<serial>.json(+.minisig)` (02 D02.3) once an update is fetched.
  Fields (JSON; a busybox-parseable line-oriented subset is derived from it by `os-verify`, not a second format):
  `schema`, `product`, `channel`, `version` (SemVer, 02 D02.8), `released`, `rollback_index` (monotonic integer,
  this release's), `min_rollback_index` (the floor; images below it must not be installed), `min_from` (lowest
  installed version this manifest may update from), `valid_until` (freeze-attack expiry, 11 called this `expires`:
  same field, this name wins), `trust_epoch` (minimum),
  `variants` each with `uki` (name, size, sha256, `urls`: the release asset first then mirrors, D11.5 policy),
  `packs` (name, size, sha256, dm-verity root hash, `urls`, one entry per pack), `sbom` (name, sha256),
  `revoked_pe_hashes` (specific bad UKI/pack binaries), `revoked` (version strings a client must refuse to install or
  mark good, 11 called this `revoked`: kept), `built_with` (Alpine branch, lockfile sha256, SOURCE_DATE_EPOCH),
  `notes_url`.
  The update tool: fetch over HTTPS -> verify the manifest with a subkey listed in a trust bundle signed by the pinned root (D09.3) -> check `valid_until`, `trust_epoch`, `rollback_index` >=
  `/data/state/rollback-floor` and >= the installed index, and `version` not in `revoked` -> download to a staging name on the ESP -> check sizes and sha256 -> `sbverify` the UKI against the release cert -> check that the UKI's
  embedded root hash equals the manifest's -> commit by rename (02 D02.3) -> only after the new slot is marked good, raise `rollback-floor` to `min_rollback_index` of that manifest.
  An older *file* put on the ESP by an attacker is blocked by Secure Boot only through `dbx` (D09.4); with Secure Boot off it is not blocked. Local rebuilds get `rollback_index` = base index + 0 and version `<base>+local.<n>`.
- Why. A signature over (version, hashes, floor, expiry) prevents mix-and-match, freeze and rollback via the update path; the pack is bound twice (manifest hash, UKI root hash); a monotonic integer is simpler than comparing human versions.
- Rejected: trusting TLS alone; signing every file separately (no atomic story); a counter in a UEFI variable (any root process can reset it; kept as a later TPM NV counter in v1.1, T09.8); a second, line-oriented wire format (one JSON schema, T09.1 ships the small parser needed in busybox).
- Evidence: signature mechanics in spike 3; boot-slot mechanics in 02 spikes 1 and sdb. The manifest parser and floor logic are T09.1/T09.2.

### D09.7 Local rebuild trust path
- Decision. `rang rebuild` builds as the user from `/data/recipe`; the diff to the last accepted recipe (`git diff`) and the package delta are shown; the **root helper** (broker-gated, 06) signs the UKI with the machine
  db key in `secrets/`, stages and commits it as a slot. The local build is never offered to other machines. The agent cannot sign without the broker's confirmation of that exact UKI hash.
- Why. Self-rebuild is a headline feature; the recipe diff is the reviewable surface (the agent edits a text file, the human approves an image).
- Rejected: signing automatically after the agent's own edit; a long-lived signing key readable by the user.

### D09.8 Secrets storage
- Decision. At rest, secrets live only on the LUKS `/data`: `home/<user>/.claude` (0700/0600, user), `home/<user>/.ssh`, and root-only `secrets/` (0700 root: local SB keys, NetworkManager connection files, backup repo key, SSH host keys, machine id).
  No secrets in the UKI, initrd, kernel cmdline, recipe repository, environment of long-running services or logs. There is no keyring daemon in v1.0 (TTY OS; gnome-keyring/kwallet rejected as dependencies). The recipe repo has a
  pre-commit scan (`rang secrets scan`: private key headers, high-entropy tokens, known token prefixes) and a `.gitignore` template. Logs redact known token patterns. `rang backup` includes `secrets/` encrypted client-side (04 D04.11).
  The Claude credentials are only readable by processes running as the user; whether and how the agent sandbox hides them from *tools* it spawns is 06's decision.
- Why. One encryption boundary is the simplest honest model for a single-user laptop.
- Rejected: per-secret encryption with a second passphrase (users disable it); a TPM-bound store in v1.0.

### D09.9 Supply chain
- Decision.
  - **Alpine keys pinned.** The repo carries `recipe/keys/alpine/*.rsa.pub` with the SHA-256 of each in a lockfile; `build.sh` passes `--keys-dir` to **that** directory instead of the build container's `/etc/apk/keys` (today it trusts whatever `alpine:3.25` ships, an unpinned input). Key rotation per Alpine branch is a reviewed PR.
  - **Lockfile.** `recipe.lock` lists, per package, the exact version and the `.apk` SHA-256 (02 D02.6); CI archives the used `.apk` files with each release so a rebuild never depends on the mirror still having them.
  - **External `.deb` repos.** Syntax and key store are owned by 05 (D05.7, the DSL owner): every `@REPO` line carries `key=sha256:<fingerprint>` and the key is stored per repository in `/data/recipe/keys/<name>.gpg` (under the recipe repo, so backup of `recipe/` covers it); adding a repo prints the repository URL, key fingerprint and owner; `ao` refuses a repo without a pinned fingerprint; keys are verified with the signed-by mechanism of apt, never `trusted=yes`. The default shipped repos (e.g. one for a vendor editor) are
    reviewed in the repo with their fingerprints.
  - **SBOM per image**: CycloneDX 1.5 JSON generated by the build from the installed apk database (name, version, license `L:`, origin, `.apk` SHA-256) and the kernel/pack firmware package list; one file per variant; hash in the manifest; published next to the image. Generator is our own 100-line script (T09.3); `syft` rejected (heavy, mutable).
  - **Reproducible builds** (02 D02.6) are the check that CI built what the source says.
  - **Source pinning** of anything fetched at build time other than apk (e.g. Claude Code installer, if shipped in the image): version + SHA-256 pinned in the recipe, verified, never `curl | sh` in the build.
- Why. Today's pipeline trusts the container's key set and whatever the mirror serves; pinning plus a lockfile turns both into reviewable data.
- Rejected: building from Alpine's rolling index at release time without a lock (non-reproducible, unreviewable).
- Evidence: `build.sh` currently uses `keys=/etc/apk/keys` of the build container (`build.sh:119-121`); lockfile mechanics and verification are T09.2/T09.3 and 02 spike 5 (determinism).

### D09.10 Vulnerability tracking: Alpine secdb
- Decision. Three layers: (1) CI downloads `https://secdb.alpinelinux.org/v3.25/{main,community}.json` for the branch, compares every package of every variant's SBOM against the `secfixes` map
  (a package with an installed version lower than a fixed version listed there is vulnerable; the map lists fixed versions only), and fails the release when a known CVE with a fix is present in a base package; (2) a nightly CI job
  does the same for the last release and files an issue; (3) on the machine `rang audit` fetches secdb for the installed branch, applies the same comparison to the `apk` db and prints affected packages with
  CVE IDs and the version that fixes them; a monthly opt-in reminder. Boxes are audited by their own distro tools (`debsecan`), out of scope here. Kernel CVEs follow the `linux-lts` package in secdb.
- Why. Alpine publishes exactly this data; the comparison is small code and works offline against a cached copy.
- Rejected: Trivy/Grype (large, heavy databases, not needed for one distro); relying on `apk upgrade` alone (does not tell the user what is exposed).
- Evidence: the secdb format was fetched 2026-12-24 (`curl -sL https://secdb.alpinelinux.org/v3.25/main.json | head -c 700`): keys `apkurl`, `archs`, `reponame`, `distroversion`, `packages[].pkg.{name,secfixes{"<fixed-version>":[CVE...]}}`, HTTP 200 for `community.json`.

### D09.11 Hardening defaults
- Decision. Kernel cmdline in the signed UKI: `lockdown=integrity` (if supported, T09.5), `init_on_alloc=1`, `slab_nomerge`, `page_alloc.shuffle=1`, `vsyscall=none`, `randomize_kstack_offset=on`; `/data` mounted `nosuid,nodev` except `apps/` and `boxes/` as needed for exec; sysctls: `kernel.kptr_restrict=2`, `kernel.dmesg_restrict=1`, `kernel.unprivileged_bpf_disabled=1`, `fs.protected_{symlinks,hardlinks,fifos,regular}=1`; no root login over serial (the test-harness autologin of task 2.3 is removed before 1.0, finding F4). Unprivileged user namespaces stay **on** (rootless podman and Chromium need them) and are listed as an accepted risk.
- Why. Cheap, standard defaults with no developer-workflow cost.
- Rejected: a hardened kernel (not in Alpine); SELinux/AppArmor (no policy to maintain in v1.0).

### D09.12 Telemetry privacy boundary
- Decision (X12: the one schema file `telemetry/schema.json` is owned by this area and written by T09.10; 01 D01.9 states the policy and 11 D11.9 the backend; all three reference that file). Telemetry is **off** until the user opts in, asked once at first run with the exact payload schema shown; two separate switches: *crash reports* and *usage counters*. Revocable any time (`rang telemetry off`); no re-prompting. Data model, enforced by an allowlist schema in the client (an unknown field is dropped, not sent):

  | Class | Allowed | Never |
  |---|---|---|
  | Crash | kernel oops/panic signature hash and module names, userspace crash: binary name, package version, build id, signal, stack of function names (no arguments, no memory) | core dumps, command lines, paths under `$HOME`, environment, logs |
  | Usage | counters per feature id (for example `view.open`, `update.ok`, `rebuild.ok`, `agent.session_start`), OS version, variant, update channel, boot time bucket | prompts, replies, tool outputs, file names, URLs, domains, view contents, package names the user installs, Wi-Fi SSID/BSSID/IP, MAC, serials, hostname, user name |
  | Machine class (optional with usage) | CPU vendor + family, RAM bucket (4/8/16/32+ GiB), GPU vendor, firmware vendor class, Secure Boot on/off, boot loader entry type | DMI serials, model strings with serials, disk serials, any hardware ID |

  The machine-class bucket set is coarse but, combined, can still narrow to one or a few real machines
  while the installed base is small (R09.8): `telemetry/schema.json` (T09.10) refuses machine-class fields
  entirely while the channel is `beta` (D01.8's soak population is a handful of opted-in installs), and on
  `stable` the backend (11 D11.9) publishes a machine-class cohort only once it has >= 20 installs that
  week; smaller cohorts fold into an "other" bucket instead of being published narrow. T09.10's Done-check
  enforces the threshold on the client side (a reply below the floor is never shown as its own row).

  The install ID is a random 128-bit value, rotated every 30 days, not derived from hardware. Transport: HTTPS POST to the project endpoint; the server stores no IP addresses (relay in front, no logs); 90-day retention; aggregates are published. `rang telemetry show`
  displays every report **before** it is sent and a local log of sent reports is kept in `/data/logs/telemetry/`. The agent's session data are never part of telemetry (the agent layer, 06, has its own privacy rule). Telemetry code is a small separate binary with a pinned
  endpoint; its schema is versioned in the repo and reviewed like code.
- Why. Opt-in with a visible payload is the trust condition for a distribution aimed at developers and security-aware users.
- Rejected: opt-out telemetry (ruling is opt-in); unique hardware IDs; sending free-text error messages (may contain paths and secrets).

## Interfaces
- 06 (W3, agent): provides the permission broker (every root action, the signing helper of D09.7, `secrets/` reads) and the agent sandbox/egress policy that mitigate T3. This area only states the requirement: no root path for the agent without a broker confirmation naming the exact action.
- 02: UKI contents (`.cmdline`, root hash, SBAT-free PE), systemd-boot signing, slot commit and mark-good (D09.6 relies on D02.3), manifest consumed by the updater, reproducible build and lockfile (D02.6), pack dm-verity (D02.4).
- 04: LUKS policy (D04.3), `secrets/`, `state/` (rollback-floor, trust-epoch, telemetry consent), backup (D04.11).
- 05: owns the `@REPO ... key=sha256:` syntax and the key store under `recipe/keys/` (D05.7, cited by D09.9); `ao` confirmation text.
- 07: views `confirm` and argv-only actions are the app-level counterpart of the broker.
- 03: no listening services, services as unprivileged users, sysctls of D09.11.
- 10: CI jobs for secdb scan, reproducibility check, SBOM presence, signature verification tests. 11: the USB writer verifies the manifest before writing; update hosting serves `trust.json`, `manifest.json`, `.minisig`.

## Risks
- R09.1: Prompt-injected agent exfiltrates credentials the user can read. Likelihood medium-high, impact high. Mitigation: sandbox and egress policy (06), credentials only in `~/.claude`, broker for everything privileged; residual risk documented in the threat model.
- R09.2: Loss of the offline root key or its passphrase. Likelihood low, impact high. Mitigation: two copies in separate places, annual restore drill (T09.7).
- R09.3: CI subkey stolen. Likelihood low-medium, impact high. Mitigation: 90-day life, protected environment, revocation by `trust.json` epoch, reproducibility cross-check (T09.9).
- R09.4: Firmware ignores or mis-handles our keys, or boots anything (Secure Boot is optional and firmware bugs exist). Likelihood medium, impact medium. Mitigation: status honesty (D09.5), userspace verification before staging.
- R09.5: Enrolling Microsoft keys by default widens what can boot. Likelihood certain, impact low-medium. Mitigation: documented, `--no-microsoft` option (Q09.1).
- R09.6: Downgrade to an older signed UKI when Secure Boot is off or the old image is not in `dbx`. Likelihood low, impact medium. Mitigation: `dbx` revocation, floor in `/data/state`; TPM counter later.
- R09.7: Local machine db key in `secrets/` lets a root compromise sign persistent malicious UKIs. Likelihood low, impact high. Mitigation: the key is usable only by the root helper; Secure Boot does not defend against root in the running OS (by design); the broker requires a hash-bound approval.
- R09.8: Machine-class telemetry (D09.12), though individually coarse, can re-identify one of a handful of beta testers when combined (R4 of the independent review). Likelihood medium during the beta soak, low after; impact medium (re-identification, not content exposure). Mitigation: no machine-class field while on the `beta` channel; on `stable`, a weekly cohort is published only at >= 20 installs, smaller ones fold into "other" (T09.10 enforces the floor).

## Open questions
- Q09.1: Decided 2026-12-24 (ruling 1.23): keep the Microsoft UEFI CA in `db` by default, `--no-microsoft` flag to drop.
- Q09.2: Decided 2026-12-24 (ruling 1.23): one owner with two sticks in v1.0; a second maintainer and a hardware token before 1.0 ships publicly.

## Tasks
- T09.1 Manifest and trust-bundle formats + verifier library/CLI (`os-verify`). Depends: 02 T02.1. Done-check: `os-verify manifest.txt manifest.minisig` exits 0 for a good file and non-zero (with the failing reason) for each of: wrong key, edited file, expired `valid_until`, lower `rollback_index`, lower `trust_epoch`, hash mismatch; 6 unit tests. Out of scope: the downloader.
- T09.2 Pin Alpine keys and the lockfile in `build.sh`. Depends: 02 T02.1 (was T02.2, a cycle: see 00-conflicts C2). Done-check: `./build.sh rootfs` fails when a key file is replaced; passes with the pinned keys; `recipe.lock` regenerated by `./build.sh lock` is byte-identical twice. Out of scope: the apk archive in CI.
- T09.3 SBOM generator (CycloneDX 1.5). Depends: T09.2. Done-check: `./build.sh sbom` writes `out/<id>.cdx.json`, validates against the CycloneDX schema, lists every installed package of `apk info -v` with a SHA-256. Out of scope: kernel module level SBOM.
- T09.4 Secure Boot enrolment in OVMF. Depends: 02 T02.3. Done-check: boot QEMU with an OVMF VARS file in Setup Mode, the ESP carrying `loader/keys/PRODUCT_ID/*.auth` and `secure-boot-enroll force`; after one reboot `efibootmgr`/`mokutil --sb-state` equivalent shows Secure Boot enabled and a UKI signed with the release cert boots, an unsigned copy is rejected. Out of scope: real hardware.
- T09.5 Verify lockdown + hardening cmdline on `linux-lts`. Depends: 02 T02.7. Done-check: in QEMU with Secure Boot on, `cat /sys/kernel/security/lockdown` shows `[integrity]` (or the task records that Alpine lts cannot, with the alternative); `sysctl` list of D09.11 matches.
- T09.6 `rang audit` and the CI secdb scan. Depends: T09.3, T03.10 (dispatcher skeleton). Done-check: against a fixture db with a package below a `secfixes` version, `rang audit` prints the CVE and the fix version and exits 1; on the clean fixture exits 0; CI job fails on the fixture.
- T09.7 Root key ceremony + rotation runbook, with a drill. Depends: T09.1. Done-check: a document and a scripted drill that creates a root, issues a bundle with a subkey, rotates it, revokes the first and shows an old-client rejection of the revoked key (`os-verify` exit codes).
- T09.8 TPM2 sealing and NV counter design (v1.1). Depends: 04 T04.9 (T04.9 now depends on T04.3, see 00-conflicts C2). Done-check: design note reviewed. Out of scope: implementation.
- T09.9 Independent rebuild verification job. Depends: 02 T02.2 (cited as T02.6 in the first draft; reproducible builds are D02.6 / T02.2). Done-check: a second CI runner rebuilds the tagged release and fails the job on a hash mismatch against the published manifest; run once green on a test tag.
- T09.10 `telemetry/schema.json` (X12) and the telemetry client with the allowlist and preview. Depends: T01.5, T04.10, T03.10 (dispatcher skeleton). Done-check: with telemetry off a network capture of a 10-minute session shows zero packets to the endpoint; with usage on, `rang telemetry show` output equals the bytes captured, and a payload with an extra field is dropped by the client test; on the `beta` channel the machine-class fields are absent from every payload (schema test); a simulated `stable` cohort below 20 installs is reported as "other", not its own row (R09.8).
- T09.11 Remove the serial root autologin from release images (finding F4). Depends: 03. Done-check: `test/run.sh` with a release image gets a login prompt, not a shell; the test image keeps the autologin only through a build flag.

## Spikes (run 2026-12-24)
- Spike 3, `sbsign`/`sbverify` of a copy of `out/<id>.efi` (20,637,696 B) in an alpine:3.25 container with a throwaway RSA-3072 key:
  `sbsign --key db.key --cert db.crt --output signed.efi image.efi` took 0.03 s; the signed file is 20,639,632 B (+1,936 B).
  `sbverify --cert db.crt signed.efi` -> `Signature verification OK`. The unsigned file -> `No signature table present`, rc=1; the signed file against another cert -> `Signature verification failed`, rc=1;
  one flipped byte at offset 5,000,000 of the signed file -> `Hash doesn't match image`, rc=1. Two `sbsign` runs of the same input are byte-identical (`cmp` clean), so signing does not break reproducibility.
- Spike 4 (shared with 04): cryptsetup 2.8.8 and dependencies +6.7 MB uncompressed in the initrd.
- Spike for the pack, boot slots and the boot loader are in 02.
