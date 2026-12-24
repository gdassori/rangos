# 4. Storage

## Scope
What lives on disk and how it is protected: installer disk layout, the ESP budget, LUKS2 `/data`,
early unlock, the `/data` tree, live-USB persistence, first-run creation, backup/restore, disk-full
behaviour. Not here: the ESP slot mechanics, pack format and boot loader (02), the installer UI and
USB writer (11), Secure Boot, key management and secret handling policy (09), what runs from `/data`
(boxes, mise: 05; models: 06), the base-system services that touch it (03).

## Binding inputs
- Ruling 2026-12-23/24: "/data: LUKS2 by default". Hardware "x86_64 laptops", install "Installer to disk".
- Coordinator addendum: LUKS2 with argon2id; the ESP stays unencrypted but signed; the root is in RAM so it has
  nothing to encrypt; swap is zram only; hibernation decision; fscrypt rejected or deferred.
- D5 (design.md): `/data` is an ext4 partition (label from the recipe), holds `/home/<user>` and the recipe clone;
  without it the OS runs ephemeral. Kept, extended below. D5's fixed slot names are
  superseded by 02 (D02.3).
- D6: "big apps live on `/data`". Ruling: Local model is an optional download sized to RAM; Chromium native.
- Ruling "Updates: signed images + local rebuild, always with A/B rollback": the data layout must stay readable
  by the previous release (D04.8).

## Decisions

### D04.1 Installer disk layout (whole disk, GPT, two partitions)
- Decision. The installer creates a GPT with exactly two partitions and no swap partition:

  | # | Name (GPT PARTNAME) | Type GUID | Size | Content |
  |---|---|---|---|---|
  | 1 | `PRODUCT_ID-esp` | EFI System (C12A7328-...) | 2 GiB | FAT32, label = uppercased id (max 11 chars), see D04.2 |
  | 2 | `PRODUCT_ID-data` | Linux LUKS (CA7D7CCB-63ED-4C53-861C-1742536059CC) | rest of disk | LUKS2 -> ext4 label `PRODUCT_ID-data` |

  Two install modes in v1.0: (a) erase the whole disk; (b) use unallocated space only (creates its own ESP and
  data partition, never shrinks or edits existing partitions; so it can sit beside another OS). A reused foreign
  ESP is never used: Windows/OEM ESPs are 100-260 MB, too small for two slots.
- Why. A RAM root needs no root partition. ESP + one encrypted data partition is the smallest layout that
  satisfies A/B (02) and LUKS (ruling). Partition 1 first, so the ESP survives resizing of `/data`.
- Filesystem inside LUKS: ext4 with journal, `mke2fs -m 1` (1 % reserved for root, see D04.10). Evidence: ext4 is the D5 choice and `e2fsprogs` is 387 KiB in Alpine 3.25
  (`apk info -s e2fsprogs` in alpine:3.25, 2026-12-24).
- Rejected: btrfs/XFS (snapshots not needed because backup is file-level restic; ENOSPC handling and extra tooling
  in the initrd); f2fs (laptop NVMe gains small, recovery tools weaker); a separate swap or recovery partition
  (zram only; the live USB is the recovery); LVM (no use case); reusing a foreign ESP (size).
- Evidence: partition scheme exercised in spikes 1 and the sdb spike (GPT with a vfat ESP created by `sfdisk` +
  `mkfs.vfat`, booted by OVMF; see 02 Spikes). Sizes in D04.2.

### D04.2 ESP size: 2 GiB
- Decision. ESP = 2 GiB FAT32. It holds the boot loader, two version slots each of (UKI + packs, X2; packs are shared between slots by hash), the staging
  area for one incoming update, keys for Secure Boot enrolment (09) and a few KB of state.
- Budget (see 02 for the numbers behind it):

  | Item | Size |
  |---|---|
  | systemd-boot (signed) | 0.14 MB |
  | UKI core-hw, estimate | 40-70 MB |
  | UKI desktop (packs excluded), estimate | 40-80 MB (T02.9) |
  | `desktop` pack (sway, mesa, pipewire, bluez, fonts) | 100-150 MB estimate (03 D03.11: +75 MB xz sway set, +9 audio, +3 bluez) |
  | `boxes` pack (podman, distrobox) | ~30 MB estimate (05 D05.3) |
  | Pack installed (modules + machine firmware) | 120-250 MB, estimate from 02 spike 2 |
  | Pack live/full | ~350-450 MB, estimate from 02 spike 2 |
  | 2 slots x (UKI desktop + pack) worst case | ~1.2 GB |
  | Staging for the third in-flight pair is not kept: the oldest pair is deleted first (02 D02.3) | 0 |
  | Headroom | 0.8 GB |

- Why. FAT32 has a 32 GiB limit and costs nothing on a 256 GB+ laptop; ESPs that are too small are the classic
  failure of A/B designs. Estimates are marked; T02.9 and T04.1 verify them against real builds (X2).
- Rejected: 512 MiB (fits core-hw only, would force a repartition for the desktop variant); 1 GiB (about two
  desktop slots with no headroom for a larger pack); 4 GiB (wasteful on 128 GB machines).

### D04.3 LUKS2 parameters
- Decision. `cryptsetup luksFormat --type luks2 --cipher aes-xts-plain64 --key-size 512 --hash sha256 --pbkdf argon2id
  --pbkdf-memory 1048576 --iter-time 2000 --sector-size 4096 --label PRODUCT_ID-data`. On machines with less than
  4 GiB of RAM the installer lowers `--pbkdf-memory` to RAM/4 (the initrd root already occupies RAM).
- Keyslots: slot 0 = the user's passphrase; slot 1 = a generated recovery key (24 chars from a 32-symbol alphabet,
  about 120 bits; shown once, the installer asks the user to retype it); slot 2 is reserved for TPM2 (D04.5).
- A LUKS header backup is offered to the user as a file to save elsewhere (never written to the ESP).
- Passphrase policy: the installer refuses fewer than 12 characters or a failed entropy estimate (zxcvbn-style),
  with an explicit "I accept the risk" override.
- Why. argon2id is the ruling's coordinator addendum; 1 GiB / 2 s is cryptsetup's own default
  cost target; 4096-byte sectors are faster on NVMe. The recovery key avoids the lock-out failure mode.
- Rejected: LUKS1 (PBKDF2 only); plain dm-crypt (no header, no keyslots); fscrypt (D04.4); VeraCrypt (not in the kernel).
- Evidence: cryptsetup 2.8.8 is in Alpine 3.25 (`apk info -s cryptsetup`, 274 KiB). `cryptsetup luksFormat` runtime
  is a T04.2 done-check.

### D04.4 What is and is not encrypted
- Decision.

  | Piece | Encrypted? | Protection |
  |---|---|---|
  | ESP (boot loader, UKI, pack) | No | signed (Secure Boot, optional) + the manifest and dm-verity root hash (09); contains no secret, no per-user data |
  | Root filesystem | n/a | lives in RAM, built from the signed UKI, gone at power-off; nothing to encrypt |
  | `/data` | Yes, LUKS2 | everything personal: home, secrets, recipe, models, boxes |
  | Swap | n/a | zram only (compressed RAM, never reaches disk) |
  | Hibernation | Unsupported in v1.0 | see D04.6 |
  | fscrypt | Rejected | see below |

- fscrypt: rejected for v1.0. It encrypts file contents but leaves file names/sizes/directory structure of the
  underlying tree and all metadata outside the encrypted directories visible; it needs per-directory key management and
  an unlock daemon; one LUKS container over the whole partition gives a simpler and stronger boundary and fits the
  unlock-in-initrd flow. Revisit (as an add-on for multi-user homes) after v1.0 if a second user is ever supported.
- Why. Everything mutable and personal is on one device-mapper target; everything else is public, reproducible and
  signed.
- Rejected: encrypting the ESP (firmware cannot read it; UKI must stay loadable by the firmware); full-disk encryption of
  a root partition (there is none).

### D04.5 Early unlock in the initrd
- Decision. The UKI's init script (02 D02.4) does this before OpenRC starts:
  1. `dm_crypt`, `nvme`, keyboard and display (`efifb`/`simpledrm`) modules are already loadable: they are
     part of 02's signed **early module set**, built into the initrd, not the pack (00-conflicts C5). The
     pack (02 D02.4) for the non-early modules and firmware is mounted independently of `/data`, by the ESP
     mount and dm-verity steps of D02.4; it does not wait for the LUKS unlock below, which is the only step
     here that depends on `/data`. This also holds on live media, which never has a `/data` to unlock: the
     NIC driver modules the pack carries still load, so Wi-Fi/Ethernet come up on a live boot (ruling 1.18).
  2. Find the data partition: scan `/sys/class/block/*/uevent` for `PARTNAME=PRODUCT_ID-data` (kernel GPT names, no
     blkid/udev needed). The cmdline may override with `os.data=PARTUUID=...`.
  3. `cryptsetup open --type luks2 --allow-discards ... data` with the passphrase read from the console (no echo; the
     same code path works on serial and tty1); 3 tries, then continue in **locked mode** (ephemeral session, no
     `/data`, no agent credentials, a banner explains and `rang unlock` retries). `--allow-discards` is on for NVMe
     TRIM; the (documented) trade-off is that free-space layout leaks, accepted for laptops.
  4. `mount /dev/mapper/data /data`, run the layout check (D04.8), start the bind mounts of D04.7.
  5. Keyboard layout: the keymap name is **not** on the signed cmdline (R1: a per-machine value cannot be
     baked into a signed PE without invalidating its signature, and D09.4 states the cmdline is part of that
     signed `.cmdline` section). It is read from a small, non-secret file on the ESP, `/EFI/PRODUCT_ID/machine.conf`
     (plain `KEY=value`, not signed, not on the UKI): a closed key set, `keymap` and `regdom`, nothing else. Init
     reads it **before** the LUKS passphrase prompt (the passphrase is typed with that keymap), validates
     `keymap` against the kbd data's list and `regdom` against ISO 3166 alpha-2; any value not on the whitelist,
     or a missing/malformed file, is ignored and the built-in default is used (the file can never make the boot
     fail or run code: it is a value lookup, not a script). The initrd carries busybox `loadkeys` with the chosen
     map. Console fonts are not needed in v1.0 (English UI). `regdom` is applied later, by userspace (03 D03.5),
     once up; it has no effect in the initrd. Live media use the shipped defaults, or the installer's live-session
     choice held in RAM (T04.11); `installer run` (11 D11.1 step 7) writes the machine's own `machine.conf` to the
     target ESP.
- TPM2 (later, v1.1): keyslot 2 sealed to the PCR 7 + PCR 11 policy using `tpm2-tools` (Alpine: 711 KiB), with the
  passphrase fallback unchanged. Not in v1.0 because PCR policy fragility across A/B updates needs a design of its own
  (T04.9 designs it).
- Why. A console prompt works on every laptop with no extra stack; unlocking in the initrd keeps the whole OS (including
  `/data` consumers) simple. Failing to a locked-but-bootable system is better than a dead laptop.
- Rejected: the unlock inside an OpenRC service (needs a root FS first); a graphical prompt (Plymouth-like stack for no
  gain); USB keyfile as default (loss/theft failure modes).
- Evidence: size of cryptsetup + dependencies in the initrd, measured 2026-12-24:
  `apk add --root /r4 --no-scripts cryptsetup` on a busybox-only root in alpine:3.25 -> +6668 K uncompressed
  (libcrypto 5.0 MB, libcryptsetup 0.48 MB, libdevmapper 0.34 MB, libblkid 0.20 MB, cryptsetup 0.19 MB, libjson-c, popt, libeconf, libuuid);
  libcrypto is also needed by apk and TLS clients, so the marginal cost over a networked image is about 1.7 MB (estimate, measured with the networked set in 03).
  Spike 4.

### D04.6 Swap, zram, hibernation
- Decision. Swap is zram only: `zram-init` (12 KiB), size = 50 % of RAM (capped at 8 GiB), algorithm zstd, `vm.swappiness=100`,
  no disk swap and no swap file. Hibernation is **unsupported in v1.0**: the kernel `resume=` is never set; the
  installer never creates swap. Suspend-to-RAM is area 03.
- Why. A RAM root makes resume-from-disk a design of its own (the root would have to be restored with the swap
  image, requiring an encrypted swap partition sized above RAM and an initrd resume path before the root is built). The
  ruling set (RAM OS, developers) does not ask for it, and the secret-leak argument favours none.
- Rejected: encrypted swap partition + resume (deferred to a post-1.0 task with its own spike); swap file on `/data`
  (leaks plaintext pages if the volume is unlocked while hibernated; mixes with LUKS state).

### D04.7 The `/data` tree
- Decision. Layout (all paths under the mounted `/data`). Persistent paths are bind-mounted into the RAM root. This
  table is the one place that names every `/data` path (00-conflicts C6); every other area file cites a row here
  instead of inventing its own path or top-level name.

  | Path | Owner / mode | Mounted at | Content | Backup class |
  |---|---|---|---|---|
  | `home/<user>/` | user 0700 | `/home/<user>` | dotfiles, `~/.claude`, projects, `Pictures/Screenshots/` (08) | include |
  | `recipe/` | user | `/home/<user>/recipe` -> symlink | git repo: `recipe.conf`, `overlay/`, `recipe.lock` (02 D02.6), `user.conf` (05, D02.7), `keys/<name>.gpg` (external-repo keys, 05 D05.7) | include |
  | `boxes/` | user | `~/.local/share/containers` and distrobox homes | podman storage, box images, `storage/`, `deb-home`, `<name>-home` | exclude (re-creatable) |
  | `models/` | user | `/data/models` (direct) | GGUF files, `<file>.gguf`, in-progress `<file>.part` (06) | exclude (re-downloadable) |
  | `secrets/` | root 0700 | `/etc/PRODUCT_ID/secrets` | local SB keys, NM connection files (Wi-Fi PSKs), SSH host keys, backup repo key, machine id | include (restic encrypted) |
  | `cache/` | mixed | `/var/cache/apk` (`cache/apk/`, root), `~/.cache/mise` (`cache/mise/`, user), `cache/cnf.tsv` (user, cnf's resolved-name cache, 05) | package cache, downloads, cnf cache | exclude |
  | `views/` | user | `~/.local/share/PRODUCT_ID/views` | saved views (git, 07): `<name>.view`, `.scratch/<slug>.view`, `.requests.tsv`, `.usage.tsv`, `archive/`, `config` | include |
  | `catalog/` | user | `~/.local/share/PRODUCT_ID/catalog` | user and learned CLI catalogue entries (07 D07.5); seed ships read-only in `/usr/share/PRODUCT_ID/catalog/` | include |
  | `commands/` | user | `~/.local/share/PRODUCT_ID/commands` | user and learned `*.cmd` (git, 05): `learned.cmd` | include |
  | `logs/` | root | `/var/log` | service logs (`messages*`, `rc.log`), `boot/<n>.dmesg`, update log, `software.log` (05), `agent-usage.jsonl`, `agent-tools.jsonl`, `priv.log` (06), `telemetry/` preview log (09) | exclude |
  | `apps/` | user | `~/.local/share/mise`, `~/.local/share/flatpak`, `apps/sysroot` (direct), `apps/export/` | mise installs, Flatpak, the apps sysroot (05), exported wrappers `export/<name>.app`, `export/bin` | exclude |
  | `state/` | root | `/var/lib/PRODUCT_ID` | `layout-version`, `rollback-floor`, `trust-epoch`, `local-serial` (02), `hostname`, `localtime`, `firmware` (03 D03.9), `local-model` (06), `priv-allow.list` (06), backup config, telemetry consent | include (not `rollback-floor`) |
  | `.first-run` | root | `/data/.first-run` (direct, flag file) | marker consumed by `rang first-run` (11); absence means the installer/first boot must still run it | exclude |

  `PRODUCT_ID` in these paths is substituted at build time (no product name in code). The user name is the one created at
  install (`DEFAULT_USER` is only the default).
- Why. One mount, one encryption boundary, one backup definition; bind mounts keep application paths standard so Alpine
  and box software find their files.
- Rejected: separate partitions per class (rigid; free space not shared); `~/.config` split from `~` (breaks tools);
  storing secrets inside `home` (a user-level compromise, or the agent, could read them; root-only `secrets/` is the
  broker-gated place, 09/D09.8).

### D04.8 Layout versioning and rollback compatibility
- Decision. `state/layout-version` is an integer. The booting OS runs `os-data-migrate` before services start. Rule:
  a layout change must be backward compatible by one release (expand, then contract): release N+1 may add
  directories/fields and may stop writing a field, but release N keeps working on N+1's data, so an A/B rollback never
  needs a data downgrade. A migration that cannot obey this must set `min-os-for-data` and the boot of an older UKI then
  refuses to mount `/data` rw (read-only + banner) rather than corrupt it.
- Why. A/B protects the OS image, not data; this closes the one hole.
- Rejected: snapshotting `/data` before each update (costly on large model/box trees; restic covers the small valuable set).

### D04.9 First-run creation, and live-USB persistence
- Decision.
  - Installer path (D04.1) creates everything: partitions, LUKS, ext4, the tree of D04.7, `recipe/` as a git repository seeded
    from the shipped recipe template, machine id, SSH host keys and the local Secure Boot keys (09), and records
    `layout-version`.
  - Live USB. Decided 2026-12-24 (ruling 1.23, QC7 a; 00-conflicts C7): the USB writer (11) `dd`s the ISO for v1.0, no custom
    layout and no persistence; the hybrid ISO stays for VMs and optical media. The "write the same layout as an install
    (ESP with UKI + full pack, 02 D02.5) and offer encrypted persistence on the stick" design below is deferred past v1.0
    (T04.7).
  - Deferred design (not v1.0): the writer would size an install-like layout to the artifacts plus 256 MiB and leave the
    rest of the stick unallocated; first run would offer "create encrypted persistence on this stick", adding partition 2
    (`PRODUCT_ID-data`) in the free space and running the same creation code as the installer (one code path,
    `os-data-init`). A stick with `/data` would unlock like a laptop; a second machine would see the same partition name
    and unlock it normally; the pack on the stick would be the full one so any hardware works.
- Why. `dd` only for v1.0 keeps the writer trivial; the deferred design would give one data format everywhere and turn the
  live USB into a portable development machine, which fits the audience, once T04.7 picks it up.
- Rejected: persistence file on the ESP FAT (size limits, no LUKS); persistence in the ISO's unused tail (needs hybrid GPT
  surgery; marked as T04.7 to evaluate later).
- Evidence: GPT + vfat + `sfdisk` workflow booted by OVMF (02 spike 1/sdb). Appending a partition to a hybrid ISO is *not*
  verified.

### D04.10 Disk-full behaviour
- Decision.

  | Condition | Behaviour |
  |---|---|
  | `/data` used >= 90 % | `rang status` warns; a banner on login; `os-diskwatch` (busybox cron, every 5 min) writes a notice. |
  | `/data` >= 95 % | frees `cache/` (apk, mise) automatically; asks before `podman system prune`; blocks new model downloads and box creation. |
  | `/data` >= 98 % | read-only to non-root writers is not forced; instead the agent is told (status line + notification) and `logs/` rotation drops to a 20 MB cap; 1 % reserved blocks (`mke2fs -m 1`) keep root services (logrotate, update, backup) alive. |
  | ENOSPC during an update | the ESP stage fails before the commit rename; the old slots are untouched (02). |
  | ESP free < size(new UKI + pack) + 5 % | the update tool deletes the oldest **non-current, non-last-good** pair first; if it still does not fit it aborts with a message; it never deletes the running slot. |
  | `/data` fails to mount (corruption) | boot continues in locked/ephemeral mode with a banner; `e2fsck` is offered by `rang repair`; backups restore. |
  | RAM root full | tmpfs limits and OOM policy are area 03; the pack and UKI are never in RAM twice. |

- Why. Developers fill disks with caches and models; the first thing to protect is the ability to boot, update and back up.
- Rejected: a hard quota per directory (ext4 project quotas add setup and surprising failures); auto-deleting boxes or models.

### D04.11 Backup and restore: restic
- Decision. `rang backup` wraps **restic** (static Go binary, Alpine `restic` 0.20.0, 53 MiB installed). Commands: `rang backup init`,
  `run`, `list`, `restore <snapshot> [path]`, `check`. Backup classes follow the table of D04.7. Targets, in v1.0: a local path (USB disk,
  a mounted share), SFTP, and S3-compatible storage (restic native backends); `rclone` as a documented pass-through, not bundled
  (114 MiB). The repository key lives in `secrets/backup.key` and is also shown once at `init` for the user to store elsewhere.
  Scheduling: opt-in; when a target is configured a weekly busybox cron entry runs `rang backup run` (mode, retention
  `--keep-daily 7 --keep-weekly 4 --keep-monthly 6`). Backups of secrets are restic-encrypted client-side. Restore on a fresh machine: the installer's
  and first-run's "restore from backup" step runs `rang backup restore` into the new `/data` tree before the first login, then
  re-creates machine-specific items (SSH host keys, local SB keys stay *new*; user-level keys are restored).
  Exclude from the `home/<user>/` include class: `~/.claude/.credentials.json` (06 D06.2; the login token is tied to the
  machine and must not travel in a backup, 00-conflicts C19).
- Why. restic is one static binary with no runtime, encrypted and deduplicated by default, with the backends the audience uses. The
  binary is installed on demand (`ao restic`, or part of the `backup` feature set), so it does not cost the core UKI 53 MiB.
- Rejected: borg (Alpine package 2.1 MiB but needs python3 and dependencies, about 40 MB estimate; remote targets only over SSH; no native object store);
  kopia (not packaged in Alpine 3.25); an own tool (reinventing crypto and dedup); plain `tar`/`rsync` (no encryption, no
  versioning).
- Evidence: `apk info -s restic borgbackup rclone` in alpine:3.25 (2026-12-24). restic runtime and restore time is T04.5.

## Interfaces
- 02: ESP name/size contract (D04.1/D04.2), initrd steps (D04.5 provides the unlock block, 02 defines the init order); the
  signed UKI's early module set already carries `dm_crypt`, `nvme`, keyboard and efifb/simpledrm modules (00-conflicts
  C5), not the pack; the slot deletion rule (D04.10) uses 02's slot API.
- 03: services expecting the bind mounts of D04.7, zram-init, suspend, tmpfs limits, keymap, NetworkManager state in `secrets/`.
- 05: `boxes/`, `apps/`, `commands/`; apk cache in `cache/apk/`.
- 06: `models/` quota and model sizing; credentials in `home/<user>/.claude`.
- 07: `views/` is a git repo here.
- 09: LUKS key policy, SB local key in `secrets/`, rollback-floor in `state/` (D09.6), secret handling rules (D09.8), telemetry consent in `state/`.
- 11: installer UI and USB writer implement D04.1/D04.9; they call the shared `os-data-init`.

## Risks
- R04.1: LUKS passphrase lost. Likelihood medium, impact high (data loss). Mitigation: recovery key slot, header backup, restic backup.
- R04.2: 1 GiB argon2id on a 4 GiB machine with a RAM root fails or swaps. Likelihood medium, impact medium. Mitigation: installer lowers pbkdf memory (D04.3).
- R04.3: ESP corruption on FAT after power loss during an update. Likelihood low, impact high. Mitigation: write pack first, UKI rename last, `fsck.vfat` at boot in 02, live USB repair; the other slot is untouched.
- R04.4: `--allow-discards` leaks free-space pattern. Likelihood certain, impact low. Mitigation: documented; option to disable.
- R04.5: keyboard not working at the passphrase prompt (USB hubs, new laptops). Likelihood medium, impact high. Mitigation: keyboard modules in the early set (02 D02.4), serial fallback, recovery doc.
- R04.6: ESP size estimates wrong for the desktop variant. Likelihood medium, impact medium. Mitigation: T04.1 measures before the installer freezes the layout.

## Open questions
- Q04.1: Decided 2026-12-24 (ruling 1.23): both, whole-disk and whole-disk + free-space (the free-space mode only appends two partitions, little code, big adoption for developers with an existing OS).
- Q04.2: Decided 2026-12-24 (ruling 1.23): mandatory, retyped once, because LUKS lock-out is the dominant data-loss risk.

## Tasks
- T04.1 Measure ESP budget on real builds. Depends: 02 T02.5, T02.9. Done-check: `os-esp-budget` prints sizes of core-hw and desktop UKI + pack; both slots fit into 2 GiB with >= 500 MB free. Out of scope: the installer UI.
- T04.2 `os-data-init`: partition, LUKS2 (D04.3), mkfs, tree, recipe git seed. Depends: T04.1. Done-check: in a QEMU disk, `os-data-init /dev/vdb` exits 0, `cryptsetup luksDump` shows `argon2id` and 2 keyslots, `find /data -maxdepth 1` matches the D04.7 table, `git -C /data/recipe log` has one commit. Out of scope: UI, TPM2.
- T04.3 Initrd unlock block (D04.5), locked-mode fallback, keymap. Depends: 02 T02.4, T04.2, T03.10 (dispatcher skeleton). Done-check: a scripted QEMU boot with a LUKS data disk and a passphrase on the serial console reaches `OS-READY` with `/data` mounted; with a wrong passphrase 3 times it reaches `OS-READY` with the marker `LOCKED`; `rang unlock` then succeeds. Out of scope: TPM2.
- T04.4 zram-init and no swap. Depends: 03. Done-check: `cat /proc/swaps` lists only `/dev/zram0`; `grep -c resume /proc/cmdline` is 0.
- T04.5 `rang backup` on restic: init/run/restore, classes, retention. Depends: T04.2, 05 (add), T03.10 (dispatcher skeleton). Done-check: back up a seeded `/data` to a local repo, delete `home/<user>`, restore, `diff -r` is empty; excluded classes are absent from `restic ls`; `restic ls` of the snapshot has no path ending in `.claude/.credentials.json`. Out of scope: schedule UI.
- T04.6 Disk-full watcher, update-time ESP checks, and `rang repair` (D04.10). Depends: T04.2, 02 T02.6. Done-check: filling the loop-mounted `/data` to 96 % triggers a banner and cache purge; an update with a too-small ESP aborts with the running slot intact (`sbverify`/boot check); `apk info -e e2fsprogs` in the `core-hw` image succeeds, and `rang repair` on a `/data` marked dirty runs `fsck.ext4` and returns it to a clean, mountable state. Out of scope: quotas.
- T04.7 Live-USB writer layout and persistence creation (shared code with T04.2). Deferred past v1.0 (decided 2026-12-24, ruling 1.23, QC7 a): the v1.0 writer plain-`dd`s the ISO (11 T11.7); this task picks up the persistence design later. Depends: T04.2, 11. Done-check: write a stick image to a raw file, boot it under QEMU, create persistence, reboot, the file written before the reboot is present. Out of scope: raw-ISO persistence.
- T04.8 Layout versioning and `os-data-migrate`. Depends: T04.2. Done-check: a test migration N->N+1 leaves N bootable on the migrated data; the `min-os-for-data` case mounts read-only.
- T04.9 TPM2 keyslot design (v1.1). Depends: 09 T09.8. Done-check: written design note with PCR policy and the A/B update procedure, reviewed. Out of scope: implementation.
- T04.10 `/data` on core-vm (from old plan 4.1): a second disk labelled by the recipe, ext4, mounted at boot, `/home/<user>` and the recipe repository on it; no disk means an ephemeral boot. Depends: none. Done-check: `test/run.sh 'echo x > ~/p'`, reboot with the same disk, `test/run.sh 'cat ~/p'` prints `x`; without the disk the boot still reaches `OS-READY`. Out of scope: LUKS (T04.2, T04.3), the full tree of D04.7.
- T04.11 `machine.conf` on the ESP: the `keymap`/`regdom` whitelist, read before the LUKS prompt (D04.5, R1), and the installer step that writes it (11 D11.1 step 7). Depends: T04.3, T11.1. Done-check: a malformed or absent `machine.conf` boots to `OS-READY` with the built-in default keymap and regdom (no failure, no code run from the file); a valid `machine.conf` with a whitelisted `keymap=it` and `regdom=IT` results in `loadkeys it` having run before the passphrase prompt and, once userspace is up, `iw reg get` reporting `IT`; a `keymap`/`regdom` value outside the whitelist is ignored and logged. Out of scope: TPM2; any other machine.conf key.
