# 4. Storage

Re-designed 2026-12-24 after rulings 1.24-1.29.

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
- **Narrowed by ruling 1.24/1.28 (X21.2): partition 2 is now the system's real, persistent root, not a side `/data` volume next to a RAM root.** The two-partition shape (ESP + one LUKS2 volume) survives almost unchanged — D04.12 below only renames what partition 2 holds and shrinks the ESP (D04.2 is superseded; there is no 2-slot/pack budget any more). Everything else in this decision (whole-disk vs free-space modes, ext4 inside LUKS, rejecting a reused foreign ESP) stands.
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
- **Superseded by ruling 1.24 (X21.2): no A/B, no packs on the installed system, so none of the budget line items below apply any more.** The ESP now only has to hold the boot loader and **one** UKI (rebuilt in place by `secureboot-hook`, 02 D02.9) plus Secure Boot enrolment files and a transient `.bak` UKI the hook itself writes. See D04.12 for the new size.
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
- **Unchanged by ruling 1.24/1.28, applied to the root now instead of a side `/data` volume (D04.12).** `ext4, no snapshots` (ruling 1.28) is exactly this LUKS2-then-ext4 stack; no new parameters are needed.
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
- **Rewritten by ruling 1.24: there is no RAM root any more, so "n/a, lives in RAM" is gone.** The whole mutable system — `/`, `/home`, `/etc`, `/var`, everything — is now the one encrypted ext4 volume (D04.12); only the ESP (loader + UKI) stays unencrypted, same as before. See the updated table in D04.13.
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
- **Superseded by ruling 1.24/X21.2: there is no hand-written init script on the installed system any more.** mkinitfs's own generic initrd (the same one every `setup-disk -m sys` LUKS install uses) does steps 1-4 below with its stock `cryptsetup` feature (02 D02.10); we write no early-boot code for the installed system. Step 5 (`machine.conf`, keymap/regdom off the signed cmdline) is also superseded for the installed system: 02 D02.9 explains why the constraint that justified it (a per-machine value baked into one UKI shipped to every machine) no longer holds once the cmdline is generated and signed locally by `secureboot.conf`; keymap/regdom become ordinary, un-whitelisted `/etc` config (03's job) read at the LUKS prompt by mkinitfs's own keymap feature, already in Alpine's default `mkinitfs.conf` feature set. Everything below describes the **live/installer medium**, which still has no `/data` to unlock (its own text already says so) and is otherwise unaffected.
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
  passphrase retained. Not in v1.0: the measured boot, end-of-unseal phase, fail-closed early recovery and
  single-UKI update/re-enrolment procedure are designed in [T04.9](04a-tpm2-keyslot.md).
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
- As built (T04.4): the service `os-zram` in `boot`, on the installed disk and on the hardware variants of the live
  medium, not on core-vm. Not the package `zram-init`: it is 12 KiB but brings `util-linux-misc`, `e2fsprogs-extra`
  and others, 3.3 MiB, and wants the service `swap`, which this system does not have. Verified: `test/power.sh` (disk),
  `test/services.sh` (medium).
- Rejected: encrypted swap partition + resume (deferred to a post-1.0 task with its own spike); swap file on `/data`
  (leaks plaintext pages if the volume is unlocked while hibernated; mixes with LUKS state).

### D04.7 The `/data` tree
- **Superseded by ruling 1.24 (X21.2): there is no bind-mount indirection any more.** The RAM root this table was bridging into is gone; every path below now lives directly on the one persistent ext4 root (D04.12), at its ordinary Linux location, with no `/data/...` prefix and no bind mount. D04.14 below is the replacement table. `recipe/` is retired outright (ruling 1.29: no recipe on the installed system); what replaces it is `ao` keeping `/etc/apk/world` and `/etc` under git (D04.14, D02.11).
- Decision (history; describes the old RAM-root model). Layout (all paths under the mounted `/data`). Persistent paths are bind-mounted into the RAM root. This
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
  | `state/` | root | `/var/lib/PRODUCT_ID` | `layout-version`, `rollback-floor`, `trust-epoch`, `local-serial` (02), `hostname`, `localtime`, `firmware` (03 D03.9), `local-model` (06), `priv/` (06 D06.8), backup config, telemetry consent, `rollback/` (05 D05.12, while a rollback runs) | include (not `rollback-floor`, `rollback/`) |
  | `.first-run` | root | `/data/.first-run` (direct, flag file) | marker consumed by `rang first-run` (11); absence means the installer/first boot must still run it | exclude |

  `PRODUCT_ID` in these paths is substituted at build time (no product name in code). The user name is the one created at
  install (`DEFAULT_USER` is only the default).
- What is left of it on the live medium (F120, F129, 2027-01-02). `os-data` binds `/home/<user>` to the disk labelled
  `PRODUCT_ID-data` if there is one. When its first look finds none, `disks-wait` (`cli/src/diskswait.rs`) asks /sys
  whether a disk is on its way: a controller udev still works on, a USB hub or storage device less than a second old,
  a port whose device is not configured while the hub is less than two seconds old (a port can stay so for good with
  nothing in it: seen on a real machine), a storage device whose disks are not there. It waits until nothing is, ten
  seconds at most, and then `os-data` looks again. Rejected: `udev-settle` at every boot (0.3 s, and it does not cover
  USB, which goes on after udev is done); a fixed pause. Without the disk the home is in memory, and the account's.
  Nothing says on the login screen that an earlier boot had the disk: without it there is nowhere to have noted that.
- Why. One mount, one encryption boundary, one backup definition; bind mounts keep application paths standard so Alpine
  and box software find their files.
- Rejected: separate partitions per class (rigid; free space not shared); `~/.config` split from `~` (breaks tools);
  storing secrets inside `home` (a user-level compromise, or the agent, could read them; root-only `secrets/` is the
  broker-gated place, 09/D09.8).

### D04.8 Layout versioning and rollback compatibility
- **Narrowed by ruling 1.24: "an A/B rollback never needs a data downgrade" is moot, there is no A/B.** A booting-older-UKI scenario can still happen (the live USB's rescue system, or a user who keeps an old release's ISO around for repair), so the expand-then-contract discipline for `/etc`/`/var/lib/PRODUCT_ID` schema changes is kept as a lesser rule: an `apk upgrade` that changes an on-disk format runs its own migration (ordinary Alpine package `.post-upgrade` scripts, or our own for Rang-specific state under D04.14's `state/`), and nothing here assumes a second, parallel install to fall back to. `os-data-migrate` as a distinct always-run-before-services step is downgraded from "protects A/B" to "keeps `state/` readable by an older rescue boot", a much smaller job.
- Decision (history). `state/layout-version` is an integer. The booting OS runs `os-data-migrate` before services start. Rule:
  a layout change must be backward compatible by one release (expand, then contract): release N+1 may add
  directories/fields and may stop writing a field, but release N keeps working on N+1's data, so an A/B rollback never
  needs a data downgrade. A migration that cannot obey this must set `min-os-for-data` and the boot of an older UKI then
  refuses to mount `/data` rw (read-only + banner) rather than corrupt it.
- Why. A/B protects the OS image, not data; this closes the one hole.
- Rejected: snapshotting `/data` before each update (costly on large model/box trees; restic covers the small valuable set).

### D04.9 First-run creation, and live-USB persistence
- **Updated by ruling 1.29: no `recipe/` git seed on the installed system.** `installer run` now initialises `/etc` as a git repository (and records `/etc/apk/world`) instead of cloning the recipe (D04.14, D02.11); everything else below (whole-disk creation, `dd`-only USB for v1.0) is unaffected.
- Decision.
  - Installer path (D04.1/D04.12) creates everything: partitions, LUKS, ext4 root, the tree of D04.14, `/etc` as a git repository
    (seeded with the installed package set), machine id, SSH host keys and the local Secure Boot keys (09), and records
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
- **Updated by ruling 1.24: "`/data`" below now means the one root filesystem (D04.12), and the two ESP/slot rows are superseded** (`secureboot-hook` writes one UKI plus one `.bak`, no slot deletion heuristic needed; if the ESP is somehow full the hook fails loudly and the previous `linux-lts.efi` is simply left in place, since the hook writes to a temp dir first and only the final `sbsign --output` step touches the real file). "RAM root full" is also superseded (no RAM root to fill on the installed system; kept for the live medium).
- Decision.

  | Condition | Behaviour |
  |---|---|
  | root fs used >= 90 % | `rang status` warns; a banner on login; `os-diskwatch` (busybox cron, every 5 min) writes a notice. |
  | root fs >= 95 % | frees `cache/` (apk, mise) automatically; asks before `podman system prune`; blocks new model downloads and box creation. |
  | root fs >= 98 % | read-only to non-root writers is not forced; instead the agent is told (status line + notification) and `logs/` rotation drops to a 20 MB cap; 1 % reserved blocks (`mke2fs -m 1`) keep root services (logrotate, apk, backup) alive. |
  | ENOSPC during a `secureboot-hook` UKI rebuild | the hook builds in a temp dir and only renames/signs into place at the end (D02.9); a full ESP fails the hook with a logged error and the previous `linux-lts.efi` is untouched; `apk del` a kernel to free ESP space is the documented recovery. |
  | Root fs fails to mount (corruption) | boot continues from the live USB rescue path (ruling 1.28) with a banner; `e2fsck` is offered by `rang repair`; backups restore. |
  | RAM root full (live medium only) | tmpfs limits and OOM policy are area 03; not applicable to the installed system (no RAM root, D04.13). |

- Why. Developers fill disks with caches and models; the first thing to protect is the ability to boot, update and back up.
- Settled by T04.6 (2026-12-26); where it differs from the table above, this holds.
  - **The watcher.** `os-diskwatch`, a second name of the `rang` binary, started by busybox cron as root at every boot (`@reboot`)
    and every five minutes. Nothing that already runs on the installed system has a timer, and D04.11's weekly backup wants cron
    too; a run takes milliseconds. `crond` gets `-l 9`, or each start would be a line in the system log.
  - **What it does.** The percentage is `df`'s. From 90 %: the notice `/run/os/disk.notice` (in memory: it can be written when the
    disk is full), which `/etc/profile.d/diskwatch.sh` shows in an interactive login shell, and the launcher on the first console above its box (T08.15). From 95 %: empties `/var/cache/apk`
    (not while apk holds its lock) and `~/.cache/mise` of every account with a uid from 1000, and nothing else. From 98 %: the notice
    says that programs are about to fail. Under 90 % the notice goes. A purge is one line in the system log.
  - **Whose rights.** `~/.cache` belongs to the account and may hold any link, while the watcher is root. So the cache of an account
    is emptied by a child with that account's uid and gid and no other group: whatever the path is made to lead to, the child
    can delete nothing the account could not. It also follows no link, neither on the way to the cache nor in it, and does not
    leave the root file system, because the links of an account may lead to the person's own files. A cache moved elsewhere by
    a link is left alone. Rejected: root with checks of each path (a link can be swapped between the check and the deletion).
  - **By handles, not by paths**, for both caches, which can change while they are emptied. Each directory is opened from the
    handle of the one above it with `O_DIRECTORY|O_NOFOLLOW`; what is compared with the device of `/` is the directory that was
    opened; its entries are listed and deleted as `/proc/self/fd/<n>/<name>`. That is what `openat` and `unlinkat` do, without a new
    dependency or `unsafe` code (std lists a directory by its path only). Without `/proc` nothing opens, and the caches stay as
    they are. The name of an emptied directory is the one thing resolved again, in its parent's handle, by `rmdir`: it
    removes an empty directory or nothing. At most 32 levels are open; a directory below them is moved up into the cache
    and emptied from there.
  - **What cannot be opened or deleted**, for whatever reason, stays, and the rest goes on; the next run finds it. What came free
    is counted for what was deleted only. Whether the cache is empty is looked up at the end: if anything is left, the notice says
    "emptied only in part".
  - **`rang repair <disk>`** runs on the live medium only. The kernel has the running root mounted, so there it says what to do
    instead. It never chooses a disk: without one it lists those with a partition named `PRODUCT_ID-root`. It works on that one
    partition, only while nothing holds it, through a mapping named after its process, and closes that mapping and no other on
    every way out, signals included. `cryptsetup` asks for the passphrase itself, so it is never in this program, on an argv or
    in a log.
  - **`rang repair --guide`** (F103) shows `docs/recovery.md`. The page is compiled into the program, since it is needed where nothing
    else is to be had: on the live medium, without a network, on a damaged system. Any account can read it. On a terminal it opens
    in `less`. What stands in the page for the tests is left out.
  - **Which disk that is** is told by numbers, not by names: the `major:minor` of the opened node, looked up in `/sys/dev/block`. A
    node with the name of one disk and the number of another is refused, and the message names the disk it leads to. Following it
    was rejected: the person has said two different things, and this command does not choose. The node of the partition is
    compared with the partition's `dev` before `cryptsetup` gets it. Right before the opening and before every `fsck.ext4` the
    `diskseq` of the disk has to be the one from the start, the mapping's only slave that partition, and `/dev/mapper/<name>` that
    mapping. Anything else ends it with status 1. A mapping is closed if `cryptsetup` said that it made it, or if it is on the
    partition under this run's name; another one of that name is somebody else's and stays.
  - **What it answers for the person.** `fsck.ext4 -f -p` first: the journal, and what e2fsck itself counts as safe. If damage is
    left, `-n` lists it and the person is asked; `-y` runs only after that yes or with `--yes`. With no terminal the answer is no.
    Exit status: 0 clean, 5 repaired and clean now, 4 damage is left, 1 not checked, 2 usage, 3 not root (D03.14's closed
    codes, and two more, because "repaired" and "not repairable" have to be told apart).
  - **Left out, for want of what they act on**: the question before `podman system prune` (nothing of ours runs it), the block on new boxes (since T05.3 `ao --deb` asks for 1.5 GiB free instead), the
    block on model downloads (T06.4), the line in `rang status` (still a stub), the agent's status line and a desktop
    notification (the installed system has neither yet), the 20 MB cap on `logs/` (nothing rotates logs there but busybox
    syslogd, at 200 KB).
- Rejected: a hard quota per directory (ext4 project quotas add setup and surprising failures); auto-deleting boxes or models.

### D04.11 Backup and restore: restic
- **Unaffected in mechanism by ruling 1.24/1.28; "fresh machine" now means a fresh classic install, not a fresh RAM-root boot with an empty `/data`.** `rang backup restore` into the new tree happens into the real persistent root's `/home/<user>` etc. (D04.14) after `installer run` finishes, not before a first RAM-root login; same classes, same exclusions.
- Decision. `rang backup` wraps **restic** (static Go binary, Alpine `restic` 0.20.0, 53 MiB installed). Commands: `rang backup init`,
  `run`, `list`, `restore <snapshot> [path]`, `check`. Backup classes follow the table of D04.7. Targets, in v1.0: a local path (USB disk,
  a mounted share), SFTP, and S3-compatible storage (restic native backends); `rclone` as a documented pass-through, not bundled
  (114 MiB). The repository key lives in `secrets/backup.key` and is also shown once at `init` for the user to store elsewhere.
  Scheduling: opt-in; when a target is configured a weekly busybox cron entry runs `rang backup run` (mode, retention
  `--keep-daily 7 --keep-weekly 4 --keep-monthly 6`). Backups of secrets are restic-encrypted client-side. Restore on a fresh machine: the installer's
  and first-run's "restore from backup" step runs `rang backup restore` into the new `/data` tree before the first login, then
  re-creates machine-specific items (SSH host keys, local SB keys stay *new*; user-level keys are restored).
  What stays new is the `local` rules of `cli/data/backup.rules`: also `/etc/fstab`, `/etc/crypttab`, `/etc/machine-id` and
  `/etc/kernel/cmdline`, which has the UUID of the disk in it, and the
  rollback floor and trust epoch of `os-verify`, which only go up (F143). A rules file of the machine's own replaces them all.
  Exclude from the `home/<user>/` include class: `~/.claude/.credentials.json` (06 D06.2; the login token is tied to the
  machine and must not travel in a backup, 00-conflicts C19).
- Why. restic is one static binary with no runtime, encrypted and deduplicated by default, with the backends the audience uses. The
  binary is installed on demand (`ao restic`, or part of the `backup` feature set), so it does not cost the core UKI 53 MiB.
- Rejected: borg (Alpine package 2.1 MiB but needs python3 and dependencies, about 40 MB estimate; remote targets only over SSH; no native object store);
  kopia (not packaged in Alpine 3.25); an own tool (reinventing crypto and dedup); plain `tar`/`rsync` (no encryption, no
  versioning).
- Evidence: `apk info -s restic borgbackup rclone` in alpine:3.25 (2026-12-24). restic runtime and restore time is T04.5.

### D04.12 Installed disk layout (classic Alpine, ruling 1.24/1.28)
- Decision. GPT, two partitions, as D04.1, but partition 2 is now the **system root**, not a side volume:

  | # | Name (GPT PARTNAME) | Type GUID | Size | Content |
  |---|---|---|---|---|
  | 1 | `PRODUCT_ID-esp` | EFI System | 512 MiB | FAT32, label = uppercased id; systemd-boot + **one** UKI + its `.bak` + Secure Boot enrolment files (02 D04.9) |
  | 2 | `PRODUCT_ID-root` | Linux LUKS | rest of disk | LUKS2 (D04.3, unchanged) -> ext4 label `PRODUCT_ID-root`, no snapshots (ruling 1.28): `/`, `/home`, everything (D04.14) |

  ESP size: 512 MiB, down from the old 2 GiB budget (D04.2 superseded). Evidence: the ESP now holds systemd-boot (0.14 MB), one UKI
  (measured class 20-70 MB depending on kernel/initrd content, 02 D02.9/D02.10; no desktop pack to add), its `.bak` (same size again,
  worst case ~140 MB for the pair), Secure Boot enrolment files (`<KB`), with the rest as headroom for a future second kernel flavour
  or a manual rescue copy; 512 MiB is comfortably >= 2x the worst-case UKI pair with headroom, and FAT32's 32 GiB ceiling is nowhere
  close. GPT PARTNAME is renamed from `PRODUCT_ID-data` to `PRODUCT_ID-root` because the partition is no longer a side "data" volume
  next to a RAM root; it *is* the system. (Any already-written tooling that greps for `PRODUCT_ID-data` must be updated; flagged for
  05/11 as a global rename, not re-litigated per area.)
  Two install modes (D04.1 whole-disk / free-space) and ext4-inside-LUKS (D04.3) are otherwise unchanged.
- Which disk is erased (F141, 2026-12-28, `test/boot-medium.sh`, `test/usb-stick.sh`). `os-data-init` first asks whether the disk is the medium
  the system was booted from, and `installer disks` asks it the same. Three answers: it is; everything there is to look at was read and
  it is not; it cannot be told, with the reason. Only the second one lets a disk be offered and erased.
  - A disk of which it cannot be told is no row of `installer disks`; stderr names it with the reason, and the disk step has the line
    "Cannot be chosen" for it (F145, 2027-01-02), so that somebody with a damaged disk sees that it was found and why it is not offered.
  - With the EFI variable `LoaderDevicePartUUID`: is that GUID in the main GPT or in its backup? Both are read by the script itself. A disk
    without a GPT, or with a damaged one, is a plain no. Without the variable: every partition the kernel has is read at its start, a FAT is mounted
    read-only and its boot loaders are read to the end. A partition that cannot be read or a FAT that is broken then means "cannot be told".
  - Why not the status of the tools: on a disk with a sector that cannot be read (QEMU's `blkdebug`) `sgdisk -p` ends with 0 and an empty table
    if that hits both headers, or one of a blank disk; busybox `blkid` says nothing and ends with 0; `grep -q` ends with "no match"; and a
    directory the FAT driver cannot read is an empty one, which only the kernel's log tells.
- Why. Ruling 1.24's "classic Alpine install on an encrypted disk" is, mechanically, almost the same partition table this area had
  already designed for `/data` — only the semantics of partition 2 change (it is now `/`, not a side volume) and the ESP shrinks
  because there is no 2-slot/pack budget (02 D02.9) to protect. Reusing the shape was cheaper than inventing a new one.
- Rejected: a separate, small unencrypted `/boot` partition outside LUKS (classic grub-era pattern): unnecessary here because the
  kernel and initrd are the signed UKI on the ESP, not files inside the encrypted root that something must read before unlocking it.
- Evidence: UKI size class and `secureboot-hook`/`sbsigntool` sizes from 02 D02.9/D02.2's spikes; ESP mount and GPT mechanics
  unchanged from the original spikes 1/sdb (02).

### D04.13 What is and is not encrypted (rewrite of D04.4)
- Decision.

  | Piece | Encrypted? | Protection |
  |---|---|---|
  | ESP (boot loader, one UKI + `.bak`) | No | signed (Secure Boot, optional, 02 D02.9) + the hook's own `sbverify`-checked signature; contains no secret, no per-user data |
  | Root filesystem (`/`, `/home`, `/etc`, everything) | **Yes, LUKS2** | the whole mutable, persistent system; D04.3 parameters, unchanged |
  | Swap | n/a | zram only (D04.6, unaffected) |
  | Hibernation | Unsupported in v1.0 | D04.6, unaffected (the reason text about "the root would have to be restored" is now moot — there is a real root to resume into — but hibernation is still not asked for and still not built; revisit post-1.0 if wanted) |
  | fscrypt | Rejected | unchanged reasoning (D04.4 history) |

- Why. Ruling 1.24 removes the RAM root, so there is exactly one thing left to protect at rest (the real root) and exactly one
  thing that must stay plaintext for the firmware to read (the ESP) — a simpler statement than the old three-way split.
- Rejected: see D04.4 history (fscrypt, encrypting the ESP, "full-disk encryption of a root partition" — which is now exactly
  what D04.12 does, so that old rejection line no longer applies and is superseded by this decision).

### D04.14 The real root tree (replaces the `/data` bind-mount model of D04.7)
- Decision. Every path below is an ordinary path on the one persistent ext4 root (D04.12); there is no `/data` prefix and no bind
  mount. This table is still the one place that names every Rang-specific path (00-conflicts C6's rule carries over); `PRODUCT_ID`
  is substituted at install/build time as before.

  | Path | Owner / mode | Content | Backup class |
  |---|---|---|---|
  | `/home/<user>/` | user 0700 | dotfiles, `~/.claude`, projects, `Pictures/Screenshots/` (08) | include |
  | `/etc` (whole tree) | root, git repo (09's rule, D02.11/D02.7) | `ao` keeps `/etc/apk/world` and `/etc` under git (ruling 1.29): every `ao`/`apk` change is a commit, so the running config has the same reviewable history the old `recipe/` git clone gave the RAM-root design. **Retired**: `recipe/` as a separate clone — there is no recipe on the installed system. Corrected 2026-12-26 (T05.13): not quite the whole tree: X22 of `00-cross-area.md` wins, so `/etc/.gitignore` keeps `shadow`, `gshadow`, SSH host keys, network secrets, `machine-id` and LUKS key files out. | include |
  | `~/.local/share/containers`, distrobox homes | user | podman storage, box images, `deb-home`, `<name>-home` (05) | exclude (re-creatable) |
  | `/var/lib/PRODUCT_ID/models` (was `models/`) | user | GGUF files, `<file>.gguf`, in-progress `<file>.part` (06) | exclude (re-downloadable) |
  | `/etc/PRODUCT_ID/secrets` | root 0700 | local SB keys, NM connection files, SSH host keys, backup repo key, machine id | include (restic encrypted) |
  | `/var/cache/apk`, `~/.cache/mise`, `~/.cache/PRODUCT_ID/cnf.tsv` | mixed | package cache, downloads, cnf cache | exclude |
  | `~/.local/share/PRODUCT_ID/views` | user | saved views (git, 07) | include |
  | `~/.local/share/PRODUCT_ID/catalog` | user | CLI catalogue entries (07 D07.5) | include |
  | `~/.local/share/PRODUCT_ID/commands` | user | learned `*.cmd` (git, 05) | include |
  | `/var/log` | root | service logs, `agent-usage.jsonl`, `priv.log` (06), `telemetry/` preview log (09) | exclude |
  | `~/.local/share/mise`, `~/.local/share/flatpak`, `~/.local/share/PRODUCT_ID/sandboxes` (the optional sandboxes of `ao --sandbox`, D05.2), `export/` | user | mise/Flatpak installs, exported wrappers | exclude |
  | `/var/lib/PRODUCT_ID` | root | `hostname`, `localtime`, `firmware` (03), `local-model` (06), `priv/` (06 D06.8; its `words` and `log.head` stay with their machine), backup config, telemetry consent; `layout-version` kept at reduced scope (D04.8) | include |
  | `/var/lib/PRODUCT_ID/.first-run` | root | marker consumed by `rang first-run` (11) | exclude |

  Dropped entirely (ruling 1.24/1.29): `recipe/` (no recipe on the installed system), `rollback-floor`/`trust-epoch` under `state/`
  (no A/B anti-rollback on the installed system, D02.11).
  `core-vm`'s own `/data` disk (T04.10) is **untouched by this decision**: it remains a separate, *live/test-only* persistence
  mechanism (X21.9) for the RAM-root test image, not a model for the installed system, which has no RAM root at all.
- Why. One real filesystem is a simpler encryption and backup boundary than one real filesystem (`/data`) bind-mounted into a second,
  ephemeral one (the RAM root); the bind-mount indirection existed only to serve the RAM-root design, which ruling 1.24 removed.
- Rejected: keeping a `/data`-style second mount point purely for naming continuity (adds an unnecessary mount and fstab entry with
  no longer any ephemeral root on the other side of it to bridge into).

## Interfaces
- 02 (redesigned): ESP name/size contract (D04.12, down from 2 GiB), the LUKS-unlock path is mkinitfs's generic one, driven by
  02 D02.10's feature list, not a hand-written init block; `secureboot-hook` (02 D02.9) is the only thing that writes to the ESP
  on the installed system, so D04.10's old "slot deletion rule" is gone.
- 03: services expecting the real paths of D04.14 (no more bind mounts), zram-init, suspend, tmpfs limits (live medium only),
  keymap/regdom now ordinary `/etc` config (02 D02.9 note) instead of NetworkManager state read from a `secrets/` bind mount.
- 05: `boxes/`, `sandboxes/` (D05.2), `commands/`; apk cache; and now also `/etc` git history (D02.11,
  D04.14) since `ao` is what commits it.
- 06: model quota and sizing against `/var/lib/PRODUCT_ID/models`; credentials in `~/.claude`, unaffected.
- 07: `views/` is still a git repo here, unaffected.
- 09: LUKS key policy (unaffected), SB local key in `secrets/` (unaffected: it was always a *local* key, D02.9 note), no more
  rollback-floor/trust-epoch (D02.11); secret handling rules (D09.8) and telemetry consent, unaffected paths-wise.
- 11: installer implements D04.12/D04.14 and writes `/etc/kernel-hooks.d/secureboot.conf` (02 D04.9's pointer) as part of the
  same first-run creation step that used to seed `recipe/`.

## Risks
- R04.1: LUKS passphrase lost. Likelihood medium, impact high (data loss). Mitigation: recovery key slot, header backup, restic backup. Unaffected; the stakes are higher now (the LUKS volume is the whole system, not just `/data`), noted for emphasis.
- R04.2: 1 GiB argon2id on a 4 GiB machine fails or swaps. Likelihood medium, impact medium. Mitigation: installer lowers pbkdf memory (D04.3). "With a RAM root" dropped (no RAM root competes for memory at unlock time any more; if anything this risk is slightly lower now).
- R04.3: Superseded by ruling 1.24 for the installed system: there is no "pack first, UKI rename last" sequence to interrupt (D02.9's hook writes to a temp dir and renames once); ESP corruption on power loss is now bounded by having only the loader + one UKI + its `.bak` to lose, with the previous good UKI the recovery path (plus the live USB, ruling 1.28). `esp-check` looks at the ESP at boot (D02.9, F93), repairs only what touches no file and says the rest; the repair of that is by hand from the live USB (`docs/recovery.md`).
- R04.4: `--allow-discards` leaks free-space pattern. Likelihood certain, impact low. Mitigation: documented; option to disable. Unaffected.
- R04.5: keyboard not working at the passphrase prompt. Likelihood medium, impact high. Mitigation: mkinitfs's stock early module set (not our own D02.4 list any more, 02 D02.10), serial fallback, recovery doc.
- R04.6: Superseded by ruling 1.24 (no desktop-pack ESP budget to get wrong, D04.12's 512 MiB headroom is generous against a single UKI pair).
- R04.7 (new, ruling 1.24): the GPT PARTNAME rename (`PRODUCT_ID-data` -> `PRODUCT_ID-root`, D04.12) can silently break any script or `fstab`-style tooling already written against the old name. Likelihood medium (nothing is built on it yet, so mostly a documentation risk going forward), impact low. Mitigation: grep the repo for `PRODUCT_ID-data` before T04.12's done-check is accepted.

## Open questions
- Q04.1: Decided 2026-12-24 (ruling 1.23): both, whole-disk and whole-disk + free-space. Unaffected by 1.24-1.29 (still applies to partition 2 = root, D04.12).
- Q04.2: Decided 2026-12-24 (ruling 1.23): mandatory, retyped once. Unaffected, and more important now that the LUKS volume is the whole system.

## Tasks
- T04.1 Retired (ruling 1.24): ESP pack-size budget measurement. Superseded by T04.12 (fixed 512 MiB ESP, D04.12; no pack to measure).
- T04.2 Retired, split by ruling 1.24/1.29: `os-data-init`'s LUKS2/mkfs half becomes T04.12; its "recipe git seed" half is retired (1.29: no recipe on the installed system) and replaced by the `/etc` git-seed half of T04.13.
- T04.3 Retired (ruling 1.24): the hand-written initrd unlock block. Superseded by mkinitfs's generic LUKS path (02 D02.10, T02.15); `rang unlock`/locked-mode fallback is replaced by the live-USB rescue path (ruling 1.28, T04.14 below) since there is no separate `/data` to run ephemeral-without.
- T04.4 zram-init and no swap. Depends: 03. Done-check: `cat /proc/swaps` lists only `/dev/zram0`; `grep -c resume /proc/cmdline` is 0. Unaffected by 1.24-1.29.
- T04.5 `rang backup` on restic: init/run/restore, classes, retention. Depends: T04.12, 05 (add), T03.10 (dispatcher skeleton). Done-check: back up a seeded root to a local repo, delete `/home/<user>`, restore, `diff -r` is empty; excluded classes are absent from `restic ls`; `restic ls` of the snapshot has no path ending in `.claude/.credentials.json`. Out of scope: schedule UI. (Paths updated to D04.14; mechanism unaffected.)
- T04.6 Disk-full watcher and `rang repair` (D04.10). Depends: T04.12. Done-check: filling the root filesystem to 96 % triggers a banner and cache purge; `apk info -e e2fsprogs` on the installed image succeeds, and `rang repair` on a root marked dirty runs `fsck.ext4` and returns it to a clean, mountable state. Out of scope: quotas; the old "update-time ESP check" (retired, no slot-deletion heuristic any more, D04.10 note).
- T04.7 Live-USB writer layout and persistence creation. Deferred past v1.0 (ruling 1.23, QC7 a), unaffected by 1.24-1.29: the v1.0 writer plain-`dd`s the ISO (11 T11.7).
- T04.8 Retired, narrowed by ruling 1.24: `os-data-migrate` for A/B compatibility. Replaced by T04.13's lesser "keep `/var/lib/PRODUCT_ID` readable by an older rescue boot" job (D04.8 note); no A/B migration test needed.
- T04.9 TPM2 keyslot design (v1.1). Depends: 09 T09.8. Done-check: written design note with PCR policy and the update procedure (no longer "A/B update procedure": a kernel-upgrade-driven UKI rebuild, D02.9), reviewed. Out of scope: implementation.
- T04.10 `/data` on core-vm (from old plan 4.1). Unaffected by 1.24-1.29 (X21.9): this is the **live/test image's own persistence**, unrelated to the installed system's real LUKS root; kept exactly as written. Depends: none. Done-check: `test/run.sh 'echo x > ~/p'`, reboot with the same disk, `test/run.sh 'cat ~/p'` prints `x`; without the disk the boot still reaches `OS-READY`. Out of scope: LUKS, the installed-system tree of D04.14.
- T04.11 Retired (ruling 1.24): `machine.conf` whitelist read before the LUKS prompt, for the installed system. Superseded: keymap/regdom are ordinary `/etc` config on the installed system (02 D02.9 note), no whitelist file needed there. **Kept, unmodified, for the live/installer medium**, which still boots one centrally-built UKI and still needs it; re-numbered nowhere, same done-check, scope narrowed to "the live medium" in its text.
- T04.12 `os-data-init` for the classic layout (D04.12): GPT, LUKS2 (D04.3), `mkfs.ext4` on the LUKS volume, the real tree of D04.14. Depends: none. Done-check: in a QEMU disk, `os-data-init /dev/vdb` exits 0, `cryptsetup luksDump` shows `argon2id` and 2 keyslots, `blkid /dev/mapper/root` reports `TYPE="ext4"` and `LABEL="PRODUCT_ID-root"`, `find / -maxdepth 1` (mounted) matches the top-level entries implied by D04.14. Out of scope: UI, TPM2, `/etc` git seed (T04.13).
- T04.13 `/etc` as a git repository, seeded at install and kept current by `ao` (D02.11/D04.14). Depends: T04.12, T11.1 (plan change P1, 2026-12-24: the `ao` half of the Done-check moved to T05.2). Done-check: after `installer run`, `git -C /etc log` has one commit listing the installed package set; after one `ao <pkg>` install, `git -C /etc log -1` shows a new commit touching `/etc/apk/world`; `git -C /etc status` is clean between `ao` runs (no untracked drift left behind). Out of scope: `ao`'s own command surface (05).
- T04.14 Live-USB rescue path for a locked/corrupt installed root (ruling 1.28: "recovery is from the live USB plus `rang backup`"). Depends: T04.12, 11 (USB writer). Done-check: booting the live/installer ISO on a disk with an existing classic install offers "unlock and repair" (runs `cryptsetup open` + `fsck.ext4` against the found `PRODUCT_ID-root` partition) without touching the installer's own erase path; `rang backup restore` run from the live session against the mounted root succeeds. Out of scope: an in-OS equivalent (there is none by design; the live USB *is* the recovery mechanism, ruling 1.28).
