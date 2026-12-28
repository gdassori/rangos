# 9. Security

Re-designed 2026-12-24 after rulings 1.24-1.29.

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
  **A2** user data (`/home`: code, models; ruling 1.24 removed `/data` and the on-device recipe); **A3** the machine (integrity of what boots, availability, the ability to do root things).
  Adversaries and the mitigation set (details in later decisions):

  | # | Adversary / vector | Targets | Mitigations (decision) | Residual risk |
  |---|---|---|---|---|
  | T1 | Malicious apk package or compromised mirror | A1-A3 | **Rewritten by ruling 1.24: "runtime `apk add` lives only in RAM, gone at reboot" no longer holds — there is no RAM root, so every `ao`/`apk` change is persistent immediately (D09.13).** Mitigations now: Alpine index signatures + keys pinned in-repo (D09.9) for Alpine packages; the project's own signed apk repo key (D09.13) for Rang packages; `/etc` under git (D02.11/04 D04.14) gives an audit trail *after the fact*, not a pre-approval gate (there is no recipe diff to review before a package lands, 1.29); lockfile + SBOM (D09.9, D09.10) still cover the **ISO build**. The agent's own packages installs still go through the broker for anything privileged (06) | a package install is trusted at `apk`'s signature check, not reviewed by a human first; `git log /etc` is forensics, not prevention (residual risk, see R09.9) |
  | T2 | Malicious `.deb` / external repo (box) | A1, A2 | per-`@repo` key fingerprint pinned and shown at add time (D09.9); runs in a rootless box, not in the core; no systemd units, no kernel modules (D6); the box shares the kernel and the user's `$HOME`, so it is **not** a boundary for user data | a box can read `$HOME`; documented; keys in `~/.claude` are the main exposure, see T3 |
  | T3 | Prompt injection reaching the agent (web page, file, repo, tool output) | A1, A2, A3 | root actions always ask (06 broker; the agent cannot reach `secrets/`, mode 0700 root); credentials only for the one agent that needs them; no secrets in env or cmdline; egress and file-scope policy is 06's job; persistence locations (autostart, `~/.profile`, cron, mise shims, systemd-less hooks) are broker-gated writes; the OS-level guarantee is that **root and the boot chain cannot be altered without a broker approval** | the agent *can* read and exfiltrate what the user can read (`~/.claude`, `~/.ssh`) unless 06's sandbox restricts it; this is the largest open risk and is owned jointly (R09.1) |
  | T4 | Stolen or lost laptop (powered off) | A1, A2 | LUKS2 argon2id with a strong-passphrase gate (04 D04.3); zram-only swap, no hibernation (04 D04.6); (narrowed by ruling 1.24) LUKS2 protects the one root filesystem (`/`, `/etc`, `/home`); the ESP holds only signed kernels and the bootloader, no secrets | cold-boot and DMA attacks on a running or suspended machine are out of scope; weak passphrase |
  | T5 | Evil maid (physical access, returns the laptop) | A1 (passphrase capture), A3 | Secure Boot with own keys + signed boot loader and UKI (D09.4), now a *single* UKI rebuilt and re-signed by `secureboot-hook` (02 D02.9) instead of an A/B pair with a pack hash; no pack, so no pack dm-verity hash to embed (ruling 1.24) | with Secure Boot **off** an attacker can replace the UKI and capture the unlock passphrase; the OS warns, see D09.5 |
  | T6 | Network attacker (Wi-Fi, LAN, hostile network) | A1-A3 | no inbound listening services by default (03); for the installed system, TLS plus `apk`'s own index/package signatures (D09.13/D09.14) replace the manifest-signature check for day-to-day updates (X21.5); TLS + an **independent** manifest signature stays only for the ISO release (D09.6, narrowed); NetworkManager + iwd defaults (WPA3 where offered); `ssh` server off by default | captive-portal / DNS attacks on the *first* download of the ISO: users verify the signature (D09.6); on the installed system, `apk`'s own anti-rollback is whatever Alpine's index provides (best effort, X21.5), weaker than the old signed-manifest floor |
  | T7 | Compromised update server / CDN / mirror | A3 | For Alpine packages: Alpine's own key/index infrastructure (out of our control, trusted per D09.9). For the project's own repo (D09.13): the repo key signs the index; for the **ISO**: signed manifest, signed artifacts, version and expiry binding (D09.6, narrowed to the ISO, X21.5); servers hold no signing keys | a denial-of-update (freeze) on the project repo is bounded only by how often `apk update` runs (no `valid_until` field in a plain apk index, R09.10); the ISO manifest's `valid_until` is unaffected |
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
  | **SB machine keys** (PK, KEK, db) | generated on the machine at install, private halves in `/etc/PRODUCT_ID/secrets/` (root 0600, path renamed from `/data/secrets/` by 04's D04.14); `secureboot-hook`'s own default path (`/etc/uefi-keys/db.{crt,key}`) is pointed at them by `signing_cert`/`signing_key` in `/etc/kernel-hooks.d/secureboot.conf` (02 D02.9) rather than moved | life of the install | the user's own authority; **re-signs the installed system's one UKI automatically on every kernel upgrade, via `secureboot-hook`** (D09.4, D02.9), superseding D09.7's hand-rolled "local rebuild" path below |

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
- **Narrowed by ruling 1.24/X21.5 to the ISO release only.** There is no installed-system manifest any more (D09.14): day-to-day
  updates are `apk upgrade` against Alpine's signed index plus the project's own signed repo (D09.13), with no custom anti-rollback
  floor beyond what `apk` itself provides. Everything below describes the ISO's own release manifest (still useful: it is what the
  installer and the USB writer verify before writing media, 11 D11.5), not a per-machine update check.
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
- **Superseded by ruling 1.24/1.29: there is no `rang rebuild` and no recipe on the installed system.** The UKI is instead rebuilt
  and signed automatically, with no human-reviewed diff, by `secureboot-hook` on every kernel apk upgrade (D09.3 row above,
  02 D02.9). This removes the "agent edits a text file, the human approves an image" review gate this decision relied on for the
  signing step specifically; what is reviewed instead is the *package* (apk's own signature, D09.13/D09.14) and, after the fact,
  the `/etc` git log (04 D04.14) — a weaker, after-the-fact guarantee, carried as R09.9 below.
  Kept as history: it accurately describes the **live/installer ISO's** own "self-build" path if one is ever added (it is not
  today, 1.29: the recipe only builds the live ISO, there is nothing on the live medium to rebuild at runtime).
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
- Amended 2026-12-27 (ruling 1.48): what a person wants to keep and carry (passwords, tokens) has a place of its own, D09.16. The files above stay where the programs look for them.

### D09.9 Supply chain
- **Extended by ruling 1.24/X21.4: there is now a second, ongoing supply chain (the installed system's apk upgrades), not just the ISO build's.** Everything below still describes the ISO build correctly. D09.13 adds the project's own apk repository key, which is the installed system's equivalent of "Alpine keys pinned" for packages we publish ourselves (`rang`, `ao`, `vw`, `smith`, `os-*`, configs, the `${PRODUCT_ID}-base`/`${PRODUCT_ID}-desktop` meta-packages, X21.4).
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
- **Unaffected in content by ruling 1.24; delivery mechanism changes.** This cmdline is now the `cmdline=` value the installer writes into `/etc/kernel-hooks.d/secureboot.conf` (02 D02.9), not a value baked into a recipe-built image; `secureboot-hook` embeds it in every rebuilt UKI the same way. No parameter listed below needs to change.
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

### D09.13 The project's own apk repository key (ruling 1.24/X21.4, X21.5)
- Decision. A third key family, separate from the manifest keys (D09.2 #1) and the Secure Boot keys (D09.2 #2): an **apk repository
  signing key** (RSA, `abuild-keygen` format — the same mechanism Alpine itself uses for its own repos), used to sign the index of
  the project's own apk repository that carries `rang`, `ao`, `vw`, `smith`, `os-*` scripts and configs, and the `${PRODUCT_ID}-base`
  / `${PRODUCT_ID}-desktop` meta-packages (X21.4). The public half ships in the image (and the ISO) as `/etc/apk/keys/<keyname>.rsa.pub`,
  the same pinning mechanism D09.9 already uses for Alpine's own keys. `stable`/`beta` channels (X21.5, 02 D02.11) are branches of
  this one repository, not two separately keyed repositories; a channel switch is `/etc/apk/repositories` pointing at the other
  branch's URL, still verified by the same key. Key custody follows the same offline-root-plus-rotation shape as D09.3's manifest
  key (an apk repo key that signs every package, a lot like the manifest key's role, not like the once-a-release SB cert): generated
  and stored like the root manifest key (two encrypted USB sticks, never on a networked machine is **not** practical here because
  CI must sign every package build; instead it follows the **CI release subkey** model of D09.3 — a repo-signing key held in a
  protected CI environment, rotated periodically, with the public half's rotation announced the same way Alpine rotates its own
  keys (a new key shipped pinned in a release, the old one kept valid for a grace period)).
- Why. `apk`'s own index-signature mechanism is exactly the "update chain" ruling 1.24/X21.5 asks for once there is no A/B/manifest
  update path on the installed system; reusing Alpine's own tooling (`abuild-keygen`, the index-signing convention) instead of a
  bespoke format costs nothing new to verify (the client already trusts apk index signatures for Alpine's own repo) and nothing new
  to build (`abuild`/`apk index --sign` are already in the Alpine toolchain).
- Rejected: minisign for the ongoing package stream (X21.5 keeps minisign for the ISO release files only, not a fit for apk's own
  index format); one key per channel (unnecessary key-management overhead; a channel is a branch, not a trust boundary — the same
  people publish both).
- Evidence (spike, alpine:3.25, 2026-12-24): `abuild-keygen -n` (as the Alpine `abuild` package provides) produced a working RSA
  key pair unattended: private key 3272 B, public key 800 B, written to `~/.config/abuild/*.rsa[.pub]`, with the tool's own
  instructions to install the `.pub` half into `/etc/apk/keys` — the exact mechanism D09.9 already documents for Alpine's keys.

### D09.14 Update chain is apk signatures; minisign stays for the ISO only (X21.5, rewrite of D09.6's scope)
- Decision. Two different things, two different signatures, kept deliberately separate:
  - **Ongoing updates to an installed machine**: `apk upgrade` against Alpine's repo (signed by Alpine's keys, D09.9) and the
    project's repo (signed by the key of D09.13). No manifest, no `rollback_index`, no `trust_epoch`; anti-rollback is whatever
    `apk`'s own version comparison gives (best effort, X21.5) — a real but smaller guarantee than D09.6's old design, accepted as
    the cost of dropping A/B (R09.10 records the gap).
  - **ISO release artifacts** (the live/installer image, 11 D11.5): unchanged from D09.6/D09.2 — minisign-signed `SHA256SUMS`,
    published alongside the ISO. A user downloading the ISO still gets the old guarantee in full; what changed is only what
    happens *after* install.
- Why. ruling 1.24/X21.5's own words: "The package signatures are the update chain (apk keys); minisign stays for ISO release
  files." This decision is that sentence, spelled out with the mechanism (D09.13) that makes it concrete.
- Rejected: keeping a signed update manifest for the installed system anyway, "just in case" (duplicate verification machinery
  for a slot-based rollback floor that no longer has a slot to protect).

### D09.15 Secure Boot with own keys, delivered by `secureboot-hook` (rewrite of the mechanism in D09.4, same policy)
- Decision. D09.4's policy — own keys, machine-held PK, Microsoft UEFI CA kept by default, `--no-microsoft` opt-out, `dbx`
  revocation — is **unchanged**. What changes is who signs and when: instead of our own staging/commit code calling `sbsign` as
  part of an A/B "stage, verify, commit" sequence (D09.6's old flow), Alpine's `secureboot-hook` calls `sbsign` directly, with the
  machine's own db key (D09.3's updated row), every time `linux-lts` is installed, upgraded or its initrd is rebuilt — automatically,
  with no `rang`-side trigger. The installer's job (11) narrows to: generate the machine's PK/KEK/db keypairs as before (D09.4),
  enrol them as before, and additionally write `/etc/kernel-hooks.d/secureboot.conf` pointing `signing_cert`/`signing_key` at them
  and setting `cmdline=` to the hardened cmdline of D09.11. `rang sb revoke <hash>` (D09.4) is unaffected: `dbx` still works the
  same way regardless of what signed the image originally.
- Why. One less piece of bespoke code to maintain and audit; the Secure Boot *policy* the user asked for ("own keys, optional")
  needed no change at all, only the *build/sign trigger*, which ruling 1.24 changes for an unrelated reason (no A/B to stage into).
- Rejected: writing our own kernel-upgrade hook that duplicates `secureboot-hook` (02 D02.9 already rejects this for the same
  reason: it is in the Alpine repo, tested upstream, and exactly the size needed).

### D09.16 The vault: `rang vault` (ruling 1.48)
- Decision. Personal secrets are kept in the format of `passage` (`pass` with `age` in place of GnuPG): one encrypted file for each entry, in a git repository of the user's own, `~/.passage/store`. No cryptography and no format of ours: the plain `passage` with the exported copy of the key reads the vault anywhere. Only `age` is installed (1.4.0, 13 MiB, on the installed system; not in the live image of `core-vm`, which is at its bound, ruling 1.43): `rang vault` does what the script `passage` does, and `passage` is the name of the format and what test/vault.sh reads the vault with.
- Verbs. `init`, `import`, `export` and `show` ask on console 12 through `os-privd` (06 D06.8), each time: no line of `priv.policy` and no kept answer can allow them, a `deny` can refuse them. `add`, `rm`, `list` and `sync` need no key and ask nothing.
- The key belongs to root: `/etc/PRODUCT_ID/secrets/vault.key` (0600 in 0700, X22: ignored by the `/etc` repository, named by `rang diff`, refused by every commit of ours, also when somebody adds it by force). Its public half, `/var/lib/PRODUCT_ID/vault.pub`, is everybody's to read; it is made from the key, anew when it is missing or of another key (the daemon looks when it starts and at each request), so it is state and not configuration: in `/etc` its history would ask for it, and `rang apply` would wait for an answer. `add` encrypts for this file and not for the `.age-recipients` in the vault, which a program of the user could change to a key of its own; when the two differ, `add` refuses and `sync` says so.
- What the daemon does. It makes the key, encrypts its copy, and decrypts an entry. It opens no path of the user: the client sends the bytes of the entry (64 KiB at most) and its name as text. It decrypts before it asks, because the name inside is part of the question, and what it hands out after the yes are the bytes it asked about. They go from its memory to the socket, never through the files the output of other acts goes through. The log has the names, never a content.
- `age` reads what a program of the user wrote, so it does not run as root: a uid and gid that no account has, no groups, no new privileges, no file it can write, at most 768 MiB of memory (a passphrase takes 256) and 120 s. The key and a passphrase reach it through a pipe, on no argv, in no environment, in no file. A crate was not needed for that.
- An entry carries its name. `add` puts a last line `vault-entry: <name>` below the secret. Any program of the user can copy the file of one entry over another, and the person would then say yes to `wifi` and give away `bank`: the question names what stands inside, and warns when that differs from what was asked for, or is missing (an entry `passage` wrote). `rang vault show` leaves the line out. **The plain `passage` shows it**: a password is its first line as always, but an entry that is a whole file (an SSH key, a certificate) has one line end and this line too many there, and they have to be cut off by hand.
- Losing the key is losing the vault, so there is no vault before there is a copy. `init` has the daemon make the key and a passphrase (24 symbols, 120 bits); the passphrase is shown on console 12, goes away, and has to be typed back from the paper; the encrypted copy is written to the file the user named, flushed, read back from the medium and not from memory, and sent back to the daemon, which only then makes the new key the key of this machine. Stopped anywhere before that, nothing is there and `init` starts again; stopped after it, `init` without a file finishes. `export` makes another copy with another passphrase.
  - A key is never replaced. The answer to a question can come late: an `import` that waits for its passphrase while an `init` ends would write over the new key, and all that was encrypted for it would be lost. So every change of the key is made under one lock, looks again whether there is a key, and puts `vault.key` in place with a link, which fails where a file is. Each `init` has a new key of its own until its copy came back; the first one to end has the key of the machine, the others are told that there is one.
  - **That there is a copy is the promise of `rang vault`, not of the daemon.** The writing and the reading back are done by the client; the daemon is content with the bytes of the copy, and any program of the account that asked for an `init` was just given them. Such a program can have a key made and leave the person without the copy. The daemon cannot do better without opening paths for a user, and a program that means harm could remove the copy a minute later as well. What the person can notice: the question names the path, and `ls` shows whether the file is there. The way out, as long as the key is on the machine: `rang vault export`.
  - The passphrase is made by the machine: one that a person thinks of is weak, and one that a program of the user asks for is known to that program.
  - The copy is refused on the disk of this machine and in a filesystem that is only in memory. `--same-disk` allows the first, for a machine that has only the network to carry the copy away: the question then says that this copy is lost with the disk, and every `rang vault` says so again as long as the file is there.
  - A stick is mounted by hand (`doas mount`), until the desktop does it.
  - The key is of the kind `age` makes by default, post-quantum. **It takes `age` 1.3 or newer to read it** (measured: 1.3.0 and 1.4.0 do, 1.2.1 refuses the key). The older kind would be read by every version, but what is in a git repository today can be kept until a quantum computer is there.
- Nothing is overwritten or removed that git does not have, and a new file never takes the place of another (a link again, not a rename). `add` refuses an entry that is there; `--replace` and `rm` first compare the file with the last commit. A command that was stopped between the file and the commit is finished by the next one. Only entries and `.age-recipients` are ever committed, so a file in clear that lies in the vault is not sent anywhere.
- Two machines. The second one gets the key with `rang vault import <copy>`, whose passphrase is typed on console 12 only, and the vault with `rang remote set vault <address>` and `rang remote pull vault` (D09.17). `sync` fetches, merges and pushes, and never forces. Encrypted files cannot be merged: an entry changed on both sides keeps its name here, the other one becomes `<name>.<commit>`, and `sync` says so; where something has that name already, on the disk, in the index or on one of the two sides, a number follows it. Changed on one side and removed on the other, it is kept. What another machine removed is named. The remote is the one git calls `origin`; `rang remote` sets it, and its `push` and `pull` are `sync` with and without the sending (T09.17).
- What the remote sends is taken as files and nothing else, since the vault has to survive a bad remote. No link in it is followed: `add`, `rm`, `show` and `sync` refuse an entry, or a directory of one, that is a link to somewhere in the home. New files are written in `.git`, where a remote can put nothing, and moved into place. Encrypted files are short and often have no zero byte, so git may take them for text and change their line ends or merge them line by line, because of a `core.autocrlf` of the person or a `.gitattributes` in the repository; `.git/info/attributes`, which comes before both, forbids it, and every command sees that it is there. After a plain `git clone`, files that git has already changed that way are put right. A `.gitignore` does not keep an entry out of a commit.
- `rang backup` holds the key (in `/etc`) and the vault (in the home), so a restored machine opens its vault. It also means that whoever has the key of the backup has every secret; `rang backup --help` and the man page say it.
- What it does not protect:
  - A secret that was let out is with the program that asked, and in the terminal where it was printed; a denied question protects, an allowed one does not. A program of the same user can read that terminal, and what is typed into it at `add`. `show` refuses an output that is no terminal unless `--pipe` is given: that stops an accident (a secret in a file, in the context of an agent), not a program that means harm.
  - A program of the same user can remove or damage the vault with its git history. Only the remote, or a backup, helps against that.
  - Root reads the key, and so does whoever has the password that `doas` takes.
  - Whoever sees the repository reads the names of the entries, how many there are and when they changed.
- When somebody else has the key (or a copy and its passphrase), nothing takes back what is in the repository: git keeps every old version. There is no command for that. By hand: change every secret that was ever in the vault, where it is used; move `~/.passage` away; remove `/etc/PRODUCT_ID/secrets/vault.key` and `/var/lib/PRODUCT_ID/vault.pub` as root; `rang vault init`, and add the new secrets; give the new vault an empty remote. A new key for the old vault would look like a cure and be none.
- Rejected: `pass` with GnuPG (an agent of its own, keys that expire, more to explain); one encrypted file for everything (every change is a conflict, each read opens all); `git-crypt` (whoever has the repository open has every secret in clear on the disk); an unlock that lasts for a time (the agent reads everything while it lasts); a keyring daemon in the first version (D09.8); installing `passage` as well (a second way to add entries, without the name inside).
- Evidence: test/vault.sh (T09.15), on an installed disk and with the plain `passage` in a container.

### D09.17 Three repositories: system, configuration, vault (ruling 1.48)
- Decision. Three git repositories, each with a remote the user chooses, or none: **system** (`/etc` and the package lock, X22, there already), **config** (files of the home the user names one by one; never the whole home), **vault** (D09.16). `rang remote` sets the remotes, shows the state, pushes and pulls (`rang repo` is the word for package repositories, D05.7; F135). Nothing is sent by itself, and none has a remote until the user gives one.
- Why three. They have different owners (root for the first), different readers (configuration can be shown to others, the vault to nobody) and different lives. One repository would have the rights of the most secret part and the noise of the busiest.
- Before each push: `system` has no secret file of X22 in any of its commits (the list of `rang diff`), `config` no private key and no known kind of token, and a remote that anyone can read is refused unless it is confirmed.
- A new machine. The three addresses, a login for them and the exported key with its passphrase are enough: `rang rebuild` (T11.19) for the system, then the configuration, then the vault. SSH host keys and the machine id are made anew. The files themselves (documents, projects) stay with `rang backup`, which also includes the three repositories.
- Rejected: `chezmoi` (47.5 MB, a language of templates of its own) where git and a list of files do.

Built (T09.17, `cli/src/remote.rs`, `cli/src/tokens.rs`):
- Who does what. Everything that talks to a remote runs as the person, with the person's git configuration and login; root never does. For `system` a word of root's half, `ao-priv etc-bundle`, asked for through doas, looks through the history of `/etc` and writes it as one file of git; the account takes it into a repository of its own (`~/.local/share/PRODUCT_ID/remote/system.git`, mode 700) and pushes from there. So no hook, credential helper, address rewrite, attribute or ssh command of the person runs as root, and nothing a remote sends reaches root. Rejected: git as root with the person's login handed over, since a login is a program of the person's choice; and a verb of the broker, since doas is what `ao` asks through for the same repository. A program without a terminal is stopped by doas. The price: after a push the account can read the history of `/etc`, which only root could.
- Files that only root can read. A password has no form that could be found, so the mode of a file is the one sign that it has a secret. After root gave out the history and before git sends it, files of the last commit that this account cannot read in `/etc`, and that the last known commit of the remote does not have, are named, with what it means, and the person is asked. Without a terminal it is refused; there is no flag. The same files are not asked about again, a new one is. A file that is in the commit and not in `/etc` counts as closed. At the first push the question also says how many files only older commits have, since git does not keep who could read them. Not asked about: a file that was sent before and has other contents now, one that was closed once and is open now, and one that came and went between two pushes.
- What was looked through is what is sent: the account pushes the id of a commit, not a branch, and root's half refuses when `/etc` has another commit before the bundle than before the look, since git by hand does not know the lock. Git's replacements of objects (`git replace`) are switched off in both halves: they change what is shown, not what is sent.
- What is not committed in `/etc` is not sent; `push` says how many files that are. `ao` and `rang apply` commit.
- `pull system` fetches and lists the commits that were not sent from this machine, and changes nothing. To apply another machine's `/etc` is `rang rebuild` (T11.19). Two machines cannot share one remote for `system`: their histories are different, and nothing is forced.
- `config` is a bare repository (`~/.local/share/PRODUCT_ID/remote/config.git`), without a working tree: git never looks at the home, and `rang` reads and writes the files. That rules out a stray `git add` of the home, and every attribute, filter and checkout hook. Its list of files is the tree of the last commit; there is no second list. A file is a plain file below the home, up to 1 MiB, with no link on the way to it, not in a `.git`, not in the vault or in `rang`'s own directory. The same rule holds for what a remote sends: one name that breaks it, a link or a submodule, and nothing is taken. Git keeps whether a file is a program, and no other permission: a new file is made for the person alone (600 or 700), an old one keeps its mode.
- `pull config` takes each file whole, from the side that changed it since the last common commit. One changed on both sides, or one here that was never kept and is different, is named, and nothing at all is written until the person says `--mine <file>` or `--theirs <file>`. Rejected: merging by lines, which leaves marks of a conflict in a file a program reads. What `--theirs` replaces is in git, or, if it was never kept, goes to `~/.local/share/PRODUCT_ID/remote/replaced`. The files to be written are listed and asked about, since a `.profile` from a remote runs as the person; `--yes` answers that. The files are written before the commit is taken, so a pull that was stopped can be repeated. A file that is not kept any more on the other machine stays here, and is named.
- `vault` has one implementation: `push` is `rang vault sync`, `pull` is that without the sending. `rang remote set vault` makes an empty vault where there is a key and none yet, so a new machine needs no `git clone`. The checks before a push are in `sync`.
- Secrets. `system` and `config` are looked through in every commit that is sent, messages included, not only the last one; `system` for the files of X22 on every branch. The kinds are a table in `tokens.rs`: private keys (PEM, OpenSSH, PGP, PuTTY, age, WireGuard) and the tokens of GitHub, GitLab, Anthropic, OpenAI, AWS, Google, Slack, npm, PyPI, Hugging Face and Stripe, by how they start, their characters and their length. File, line, kind and commit are printed, never the text. `add` refuses such a file before git has it. Not found: a password, or a token without a form of its own. There is no way to push all the same: a false alarm would have to be fixed in the table.
- Can anyone read it? Asked before every push, since a repository can be opened to all at any time: `git ls-remote` without the person's configuration, helpers, `.netrc` and keys; only the proxy and the certificates to trust are taken over. An answer means yes. Only a refusal by the server (401, 403, 404) means no. By ssh it is a connection that offers no way to log in, and because servers show an open repository on the web and still ask for a key by ssh, `https://` with the same host and path is asked too; where nothing listens there, that is a no. All else (no network, a certificate that is not trusted, an ssh server whose key is not known, an error of the server) means that it cannot be told, and is treated as yes, with the reason. The person can confirm at the terminal, each time; without a terminal the push is refused, and there is no flag for it, which a program would pass. Not covered: a repository every member of a server can read, and one that is opened later. A path (a stick, a mounted disk) counts as closed.
- Addresses are https, ssh and a path. http is refused, being in clear, and so is an address with a user name in https, a password, a question mark or a known token, without repeating it: git would keep it in a file and show it to every program. The rule is applied again to what git makes of the address (`insteadOf`, a second push address) before each push and pull.
- The login is git's business: a credential helper, an ssh key, or git's own question at the terminal. The helper of T09.16 is one line of the person's git configuration, and `rang remote` needs no change for it. The system has no ssh client; for an ssh address the message names the package.
- Whoever runs as the person can read the three repositories and change git's configuration; these checks are against a mistake of the person, not against such a program.
- Evidence: test/remote.sh (T09.17), on two installed disks with a git server over https beside them, and one by ssh in the first.

## Interfaces
- 06 (W3, agent): provides the permission broker (every root action, `secrets/` reads) and the agent sandbox/egress policy that mitigate T3 and R09.9. The old "signing helper of D09.7" line is superseded: there is no agent-triggered signing step any more (D09.15), only package installs the broker still gates.
- 02 (redesigned): UKI contents (`.cmdline`), systemd-boot signing (unchanged mechanism); `secureboot-hook` as the signing trigger (D02.9/D09.15) replaces slot commit/mark-good and the manifest-driven updater for the installed system; reproducible build and lockfile (D02.6) scoped to the ISO.
- 04 (redesigned): LUKS policy (D04.3, unchanged) now protects the whole root, not a side `/data` (D04.13); secrets live at `/etc/PRODUCT_ID/secrets` (renamed); no more rollback-floor/trust-epoch in `state/` (D02.11/D09.14); backup (D04.11) unaffected.
- 05: owns the `@REPO ... key=sha256:` syntax and the key store under `recipe/keys/` (D05.7, cited by D09.9, still used by the installer/recipe for the ISO's own package set); `ao`'s confirmation text now also covers ordinary installed-system `apk`/`ao` actions, which D09.13/R09.9 make persistent immediately.
- 07: views `confirm` and argv-only actions are the app-level counterpart of the broker, unaffected.
- 03: no listening services, services as unprivileged users, sysctls of D09.11, unaffected.
- 10: CI jobs for secdb scan, reproducibility check (ISO-scoped), SBOM presence (ISO-scoped), signature verification tests (now also the project apk repo key, D09.13/T09.12). 11: the USB writer verifies the ISO manifest before writing (unaffected); update hosting (11 D11.5) now serves the apk repo (D09.13/D09.14), not a per-machine update manifest.

## Risks
- R09.1: Prompt-injected agent exfiltrates credentials the user can read. Likelihood medium-high, impact high. Mitigation: sandbox and egress policy (06), credentials only in `~/.claude`, broker for everything privileged; residual risk documented in the threat model.
- R09.2: Loss of the offline root key or its passphrase. Likelihood low, impact high. Mitigation: two copies in separate places, annual restore drill (T09.7).
- R09.3: CI subkey stolen. Likelihood low-medium, impact high. Mitigation: 90-day life, protected environment, revocation by `trust.json` epoch, reproducibility cross-check (T09.9).
- R09.4: Firmware ignores or mis-handles our keys, or boots anything (Secure Boot is optional and firmware bugs exist). Likelihood medium, impact medium. Mitigation: status honesty (D09.5), userspace verification before staging.
- R09.5: Enrolling Microsoft keys by default widens what can boot. Likelihood certain, impact low-medium. Mitigation: documented, `--no-microsoft` option (Q09.1).
- R09.6: Narrowed by ruling 1.24: "floor in `/data/state`" (the manifest anti-rollback floor) no longer exists for the installed system (D09.14); downgrade protection there is only `dbx` revocation plus whatever version floor `apk` itself enforces (R09.10 below is the honest restatement). Unaffected for the ISO.
- R09.7: Local machine db key in `/etc/PRODUCT_ID/secrets/` (renamed path, 04 D04.14) lets a root compromise sign persistent malicious UKIs. Likelihood low, impact high. Mitigation: the key is usable only by root (`secureboot-hook` runs as root at package-upgrade time, same privilege boundary as any apk trigger); Secure Boot does not defend against root in the running OS (by design). **Weakened by ruling 1.24**: the old "the broker requires a hash-bound approval" mitigation assumed a human-reviewed `rang rebuild` step (D09.7, now superseded); there is no such approval gate left on the signing step itself (only on *installing* the package that triggers it, via the broker for anything privileged, 06) — recorded honestly as part of R09.9.
- R09.8: Machine-class telemetry (D09.12), though individually coarse, can re-identify one of a handful of beta testers when combined (R4 of the independent review). Likelihood medium during the beta soak, low after; impact medium (re-identification, not content exposure). Mitigation: no machine-class field while on the `beta` channel; on `stable`, a weekly cohort is published only at >= 20 installs, smaller ones fold into "other" (T09.10 enforces the floor). Unaffected by 1.24-1.29.
- R09.9 (new, ruling 1.24): removing the recipe-diff review gate (D09.7) means a malicious or buggy package reaching the project's own apk repo (D09.13), or a malicious `ao`/`apk` action the agent is allowed to take, is persistent immediately, with no human approval step between "package installed" and "system changed" — only `apk`'s own signature check and, after the fact, an `/etc` git commit to notice in review (D04.14). Likelihood medium (CI compromise is already R09.3; this widens its blast radius from "one signed image" to "every install on every machine immediately"), impact high. Mitigation: the project repo key is CI-protected and rotatable like the manifest subkey (D09.13); `rang audit`/secdb (D09.10) catches known-vulnerable versions after the fact; the broker (06) still gates anything the agent does that needs root, which covers most of what a compromised package could otherwise do unprompted; no stronger pre-install gate is planned for v1.0 (documented residual risk, matching the honesty of T1 in D09.1).
- R09.10 (new, ruling 1.24/X21.5): `apk`'s own anti-downgrade is weaker than the old signed-manifest `rollback_index`/`min_rollback_index` floor (D09.6, now ISO-only): a local attacker (or a confused user) with root can `apk add <old-package-version>.apk` from a cached file, and nothing but `dbx` (which only covers *UKI/PE* binaries, not arbitrary packages) stops it. Likelihood low (needs local root already, which is most of the way to "already compromised"), impact medium. Mitigation: documented; revisit if Alpine ships its own apk-level downgrade floor; out of scope for v1.0.

## Open questions
- Q09.1: Decided 2026-12-24 (ruling 1.23): keep the Microsoft UEFI CA in `db` by default, `--no-microsoft` flag to drop. Unaffected by 1.24-1.29.
- Q09.2: Decided 2026-12-24 (ruling 1.23): one owner with two sticks in v1.0; a second maintainer and a hardware token before 1.0 ships publicly. Unaffected; now covers the project apk repo key (D09.13) too, not only the manifest/SB keys.

## Tasks
- T09.1 Manifest and trust-bundle formats + verifier library/CLI (`os-verify`). Depends: 02 T02.1. Done-check: `os-verify manifest.txt manifest.minisig` exits 0 for a good file and non-zero (with the failing reason) for each of: wrong key, edited file, expired `valid_until`, lower `rollback_index`, lower `trust_epoch`, hash mismatch; 6 unit tests. Out of scope: the downloader. **Scope narrowed to the ISO release manifest (D09.6/D09.14); unaffected otherwise.**
- T09.2 Pin Alpine keys and the lockfile in `build.sh`. Depends: 02 T02.1 (was T02.2, a cycle: see 00-conflicts C2). Done-check: `./build.sh rootfs` fails when a key file is replaced; passes with the pinned keys; `recipe.lock` regenerated by `./build.sh lock` is byte-identical twice. Out of scope: the apk archive in CI. Unaffected; still builds the ISO (1.29).
- T09.3 SBOM generator (CycloneDX 1.5). Depends: T09.2. Done-check: `./build.sh sbom` writes `out/<id>.cdx.json`, validates against the CycloneDX schema, lists every installed package of `apk info -v` with a SHA-256. Out of scope: kernel module level SBOM. Unaffected (covers the ISO's installed package set).
- T09.4 Secure Boot enrolment in OVMF. Depends: 02 T02.3. Done-check: boot QEMU with an OVMF VARS file in Setup Mode, the ESP carrying `loader/keys/PRODUCT_ID/*.auth` and `secure-boot-enroll force`; after one reboot `efibootmgr`/`mokutil --sb-state` equivalent shows Secure Boot enabled and a UKI signed with the release cert boots, an unsigned copy is rejected. Out of scope: real hardware. Unaffected: key enrolment is identical, only the later re-signing trigger changes (T09.12).
- T09.5 Verify lockdown + hardening cmdline on `linux-lts`. Depends: 02 T02.7. Done-check: in QEMU with Secure Boot on, `cat /sys/kernel/security/lockdown` shows `[integrity]` (or the task records that Alpine lts cannot, with the alternative); `sysctl` list of D09.11 matches. Unaffected.
- T09.6 `rang audit` and the CI secdb scan. Depends: T09.3, T03.10 (dispatcher skeleton). Done-check: against a fixture db with a package below a `secfixes` version, `rang audit` prints the CVE and the fix version and exits 1; on the clean fixture exits 0; CI job fails on the fixture. Unaffected; now also the main pre-R09.9 mitigation since there is no pre-install review any more.
- T09.7 Root key ceremony + rotation runbook, with a drill. Depends: T09.1. Done-check: a document and a scripted drill that creates a root, issues a bundle with a subkey, rotates it, revokes the first and shows an old-client rejection of the revoked key (`os-verify` exit codes). **Extend to cover the project apk repo key of D09.13**, not only the manifest key: same drill, one more key family.
- T09.8 TPM2 sealing and NV counter design (v1.1). Depends: 04 T04.9 (T04.9 now depends on T04.3, see 00-conflicts C2). Done-check: design note reviewed. Out of scope: implementation. Note: 04's T04.3 it depended on is retired (04's redesign); depend on 04 T04.12 instead. Proposal: [TPM2 sealing and NV enrolment epoch](09a-tpm2-nv.md); conditional on validation, for the automatic LUKS unlock policy only, not the ISO manifest or package rollback floor.
- T09.9 Retired (ruling 1.24/1.29): independent rebuild verification of the *installed system*. There is no installed-system image to rebuild and compare any more. **Kept, scope narrowed, for the ISO release** (unaffected: 02 D02.6 already narrows this the same way).
- T09.10 `telemetry/schema.json` (X12) and the telemetry client with the allowlist and preview. Depends: T01.5, 04 T04.10, T03.10 (dispatcher skeleton). Done-check: with telemetry off a network capture of a 10-minute session shows zero packets to the endpoint; with usage on, `rang telemetry show` output equals the bytes captured, and a payload with an extra field is dropped by the client test; on the `beta` channel the machine-class fields are absent from every payload (schema test); a simulated `stable` cohort below 20 installs is reported as "other", not its own row (R09.8). Unaffected by 1.24-1.29 (already deferred to v1.1 by X20).
- T09.11 Remove the serial root autologin from release images (finding F4). Depends: 03. Done-check: `test/run.sh` with a release image gets a login prompt, not a shell; the test image keeps the autologin only through a build flag. Unaffected.
- T09.12 (new) The project's own apk repository: `abuild-keygen`-style key generation, CI signing of every package build, `apk index --sign`, and the installed image's `/etc/apk/keys/<keyname>.rsa.pub` pinning (D09.13). Depends: none. Done-check: a test repo built and signed in CI, `apk add --repository <test-repo>` against a root with only the pinned public key installed succeeds; the same `apk add` against a root with an unrelated key, or a repo with one byte of the index flipped, fails with a signature error.
- T09.13 (new) `secureboot-hook` configured end-to-end by the installer (D09.15): write `secureboot.conf` (`cmdline=` with D09.11's hardening parameters, `signing_cert`/`signing_key` pointing at `/etc/PRODUCT_ID/secrets/`). Depends: T09.4, 04 T04.12. Done-check: after `installer run`, `cat /etc/kernel-hooks.d/secureboot.conf` shows a non-empty `cmdline` and the two key paths resolving to existing files; a kernel apk operation afterwards produces a `sbverify`-clean UKI (02 T02.14 is the boot-side half of this check).
- T09.14 Dated snapshots of the Alpine packages in the project apk repository (new 2026-12-25, ruling 1.32, X22). Depends: T09.12. Done-check: a snapshot job copies every package referenced by a test lock into the project repository under `snapshots/<date>/`, signed with the project key; `apk add --repository <snapshot>` installs those exact versions with only the pinned keys; a lock written today still installs after the Alpine mirror has moved on (simulated by a mirror fixture without the old version); retention policy documented and enforced by a test. Out of scope: mirroring all of Alpine.
- T09.15 `rang vault`: personal secrets, encrypted one by one, in git (new 2026-12-27, ruling 1.48). Depends: T06.2, T05.11. Done-check: on an installed disk, as the user: `rang vault init` makes the key and does not end before the copy to keep elsewhere has been written and read back; `rang vault add <name>` asks no question and `git log` of the vault has one more commit; `rang vault show <name>` prints the secret only after the question of `rang priv` on its own console, which names the entry; denied, it exits 3 and prints nothing; a program of the same user can neither read the key nor answer the question; the plain `passage` in a container with the exported copy and its passphrase reads every entry; no secret is on an argv, in a log or in a file that is not encrypted; after a second machine changed the same entry, `rang vault sync` keeps both and says so. Out of scope: graphical programs that ask for a keyring (Secret Service); one-time codes; hardware keys; browser passwords.
- T09.16 The vault in use: git and the saved networks (new 2026-12-27, ruling 1.48). Depends: T09.15. Done-check: `git push` over HTTPS to a test server gets its token from the vault after the question, and with the question denied fails without asking for it in the terminal; the passphrase of a joined Wi-Fi network is kept in the vault on request and `rang vault` gives it back to NetworkManager on another disk. Out of scope: ssh keys, unless a page of design shows that they cost little; the launcher (T09.18).
- T09.17 Three repositories with a remote of one's own: system, configuration, vault (new 2026-12-27, ruling 1.48). Depends: T09.15, T05.13. Done-check: `rang remote set <system|config|vault> <url>`, `rang remote status`, `rang remote push` and `rang remote pull` work with a git server in the test; `rang remote add ~/.config/x` puts one file under `config`, and a file with a private key or a known kind of token in it is refused by name; a push of `system` is refused while a secret file of X22 is in any of its commits; a push to a remote that can be read without a login is refused with the reason, for all three, unless it is confirmed; on a second disk the three addresses, the login for them, and the exported key with its passphrase bring back the configuration files and the vault. Out of scope: the packages and `/etc` of the second machine (`rang rebuild`, T11.19, takes them from the same remote); user data (`rang backup`).
- T09.18 The vault in the launcher (new 2026-12-28, split off T09.16, whose parts for git and the networks need no desktop). Depends: T09.16, T08.18, T08.22. Done-check: on an installed desktop the launcher finds an entry of the vault by its name, without the key; Enter asks on console 12 and after the yes the secret is in the clipboard, 45 s later it is not, also if the launcher has ended meanwhile, and what was copied after it stays; the secret is in no argv, history or log; on the text console, which has no clipboard, the launcher says what it does instead. Out of scope: a graphical skin of its own; a keyring for graphical programs (ruling 1.48).

## Spikes (run 2026-12-24)
- Spike 3, `sbsign`/`sbverify` of a copy of `out/<id>.efi` (20,637,696 B) in an alpine:3.25 container with a throwaway RSA-3072 key:
  `sbsign --key db.key --cert db.crt --output signed.efi image.efi` took 0.03 s; the signed file is 20,639,632 B (+1,936 B).
  `sbverify --cert db.crt signed.efi` -> `Signature verification OK`. The unsigned file -> `No signature table present`, rc=1; the signed file against another cert -> `Signature verification failed`, rc=1;
  one flipped byte at offset 5,000,000 of the signed file -> `Hash doesn't match image`, rc=1. Two `sbsign` runs of the same input are byte-identical (`cmp` clean), so signing does not break reproducibility.
- Spike 4 (shared with 04): cryptsetup 2.8.8 and dependencies +6.7 MB uncompressed in the initrd.
- Spike for the pack, boot slots and the boot loader are in 02.
