# 2. Boot and image

## Scope
Everything from power-on to a running RAM root: firmware, boot loader, UKI contents, the packs, A/B slots on the ESP, rollback, reproducible builds, the
recipe format, image variants, versioning and release channels. Not here: services and the initrd's later stages (03), the LUKS layout and ESP size (04), keys, signatures and Secure Boot enrolment
(09), the installer and USB writer UIs and update hosting (11), CI (10).

## Binding inputs
- Rulings: x86_64 laptops; installer to disk; "Updates: Signed images + local rebuild", always with A/B rollback; "Secure Boot: Own keys, optional"; "Track Alpine stable and bump it each release"; NetworkManager + iwd and
  Wi-Fi/Ethernet from the live image at install time; graphics in a desktop variant; Apache-2.0.
- D1: Alpine userland packed as one UKI, rootfs is the initramfs, no `switch_root`. D2: one script, one recipe; naming comes from `recipe.conf`. D5: self-rebuild writes the inactive slot; the A/B names
  the fixed A/B file names and the `efibootmgr --bootnext` flow are **superseded by D02.3** (measured reasons below; X11).
- Orchestrator proposal evaluated here: the **packs**, generalised into **packs** by X2 (`00-cross-area.md`).
- Coordinator addendum: evaluate no-loader, systemd-boot, Limine; GRUB and LILO rejected with evidence; decide with the OVMF spike.
- Measured today: `out/<id>.efi` 20.6 MB (kernel `linux-virt` 13.5 MB + xz initrd 7.0 MB), boot to `OS-READY` ~1.5 s in QEMU+OVMF+KVM.

## Decisions

### D02.1 Boot chain and kernel flavour
- Decision. `UEFI firmware -> systemd-boot (signed, D02.2) -> UKI (signed) -> kernel + initrd (the initrd is the root, RAM) -> early init mounts the pack (D02.4), unlocks /data (04 D04.5) -> OpenRC`.
  Kernel per variant: `linux-virt` for `core-vm` (as today, no pack, all needed modules in the initrd); `linux-lts` for `core-hw` and `desktop` (modules and firmware in the pack).
- Why lts. Measured 2026-12-24 in alpine:3.25: `apk search -v linux-lts` -> `linux-lts-7.3.11-r0`; the same branch ships `linux-virt` 7.3.x (7.3.10 in today's build). A 7.3 kernel postdates the first-support kernels for the machines named in the brief:
  Intel Arrow Lake (Core Ultra 200; CPU PMU support appears in 6.11, https://kernelnewbies.org/Linux_6.11, and graphics/Wi-Fi 7 support came in the 6.x series before 7.3 [estimate: not re-verified page by page, T02.10 tests on hardware]), and recent AMD (Zen 5) which Linux supports since 6.10-6.12.
  Wi-Fi 7: `linux-firmware-intel` 20261124 in that branch contains the BE200/BE201 families, measured: `find stage/lib/firmware -name 'iwlwifi-gl-c0-fm-c0*' -o -name 'iwlwifi-bz-b0-fm-c0*'` returns `iwlwifi-gl-c0-fm-c0-{86..101,c101,c102,c103,c106}.ucode.zst`, `iwlwifi-bz-b0-fm-c0-{92..101,...}` and the `.pnvm` files (spike 2).
  The branch tracks Alpine stable (ruling), so a newer kernel arrives with each release bump; no out-of-tree or `linux-edge` needed in v1.0. `linux-edge` stays available as a recipe switch for brand-new silicon.
- Rejected: `linux-edge` as default (shorter support window; kept as a switch); one kernel for all variants (the virt build is 13.5 MB and boots 1.5 s; lts is larger and needs a pack); custom-built kernel (rejected in the proposal non-goals).
- Evidence: commands above. Not verified: real Arrow Lake / Strix hardware boot (T02.10, hardware lab in 10).

### D02.2 Boot loader: systemd-boot, signed (candidate evaluation)
- Decision. **(b) systemd-boot** is the default, installed as `\EFI\BOOT\BOOTX64.EFI` (the removable-media fallback path every firmware has) and `\EFI\systemd\systemd-bootx64.efi` (target of the one UEFI boot entry `PRODUCT_NAME`).
  The boot loader is signed with the same Secure Boot key as the UKIs (09 D09.4). `loader.conf`: `timeout 0` (a held key shows the menu), `editor no`, `console-mode keep`, `beep no`, `secure-boot-enroll if-safe` (09).
  A plain-text feel close to LILO: `loader.conf` is a 5-line text file, the menu is one text line per kept slot (`PRODUCT_NAME <version>`), and an advanced user can drop a Type #1 `/loader/entries/*.conf` entry (kernel + cmdline as plain text) next to the UKIs (unsigned, so it only works with Secure Boot off).
- Evidence (candidate table):

  | Candidate | Verdict | Evidence |
  |---|---|---|
  | (a) No loader: firmware boots the UKI via entries + `BootNext` | Works in OVMF; **kept only as the repair path**, not the default | Spike 1 (below): efibootmgr and efivarfs work in the guest; created `OS-A` / `OS-B` entries; `BootNext` pointed at B; the guest rebooted into slot B (`slot=B` in `/proc/cmdline`, `BootCurrent: 0006`), then the next boot (no BootNext) used the `BootOrder` again, so one-shot semantics work. Weak point: the whole A/B depends on the **firmware** keeping our entries, honouring `BootNext` and not reordering; laptops are known to delete or reorder entries after firmware updates or ignore BootNext (estimate; not measurable in OVMF; T02.10 hardware matrix). Also no try-counter: a failing slot gets one try. |
  | (b) systemd-boot, boot counting by file name | **Chosen** | Spike sdb (below): `os_1.2.0+2.efi` was booted twice (renamed by the loader to `+1-1` then `+0-2`), then the loader booted `os_1.1.0.efi` on every later boot, **with no OS cooperation**. Mark-good by renaming `os_1.2.0+1-1.efi` -> `os_1.2.0.efi` from inside the guest worked and the new slot kept booting. Package `systemd-boot` 262.2-r0 is 132 KiB (`apk info -s`), binary `systemd-bootx64.efi` 135,680 B. Spec for the naming: https://uapi-group.org/specifications/specs/boot_loader_specification/ ("Boot counting"). |
  | (c) Limine 12.12.0 (Alpine `limine-efi-x86_64`) | **Rejected** for A/B | Facts checked 2026-12-24: Alpine 3.25 has `limine-efi-x86_64` (332 KiB) and `limine-tool` (57 KiB) (`apk info -s`); `setup-disk` of alpine-conf (package in the 3.25 repo) contains a Limine bootloader branch (`grep -n limine /usr/sbin/setup-disk` lines 240, 501-559), so it is an installer option; CONFIG.md (https://raw.githubusercontent.com/limine-bootloader/limine/trunk/CONFIG.md) documents `protocol: efi` as "Path of the EFI application to chainload" (a UKI is one; **not tested by us**), and says chainloaded `efi` images are verified by the **firmware**, not Limine (so under Secure Boot the UKI still goes through firmware verification); config-hash enrolment: without an enrolled hash "Limine treats Secure Boot as inactive", and under enrolment every file path must carry a hash suffix (`#` + 64 hex = BLAKE3, 128 hex = BLAKE2b; the coordinator's "BLAKE2B" is the longer form); **no boot counting, no tries counter, no boot assessment**: the only selection helpers are the UEFI Boot Loader Interface variables `LoaderEntryOneShot` (one-shot) and `LoaderEntryDefault` (persistent) and `remember_last_entry`. A one-shot is the same one-try, efivar-dependent mechanism as (a), with an extra loader, so unattended multi-try rollback is missing. Not tested: chainload of a UKI in OVMF, EFI binary size beyond the 332 KiB package. |
  | GRUB 2 | **Rejected** | Alpine 3.25: `grub` 14 MiB + `grub-efi` 3.9 MiB (coordinator measurement; `apk info -s grub grub-efi` -> `14 MiB`, `3919 KiB`); duplicates crypto and filesystem drivers we do not need because the ESP holds only signed UKIs and `/data` is unlocked by the initrd; script-generated config; no native UKI boot counting; `grubenv` writes are unsafe on FAT. |
  | LILO | **Rejected** | BIOS-only and unmaintained (coordinator statement; I did not re-verify upstream); this OS is UEFI-only (ruling: x86_64 laptops, UEFI). |

- Boot-entry naming. UEFI entry label `PRODUCT_NAME`, loader path `\EFI\systemd\systemd-bootx64.efi`, created at install by `efibootmgr` (Alpine, in the installer only; the image keeps `efibootmgr` for repair, 0.1 MB-class). The UKI menu title is `PRETTY_NAME` from the UKI's os-release: `PRODUCT_NAME <version>`. Slot files: `PRODUCT_ID_<serial>[+<tries-left>[-<tries-done>]].efi` in `\EFI\Linux\`, where `serial` is the zero-padded monotonic build serial of D02.7.
- Behaviour when the firmware ignores or loses entries. Nothing in the slot logic uses `BootNext` or entry order: the boot loader is also at the removable-media path `\EFI\BOOT\BOOTX64.EFI`, which every UEFI firmware tries when no entry works; A/B lives entirely in file names on the ESP. (b) therefore needs only one thing from the firmware: boot the loader.
- Why. Unattended rollback is the deciding criterion (task 4.2: the agent rebuilds the OS and a failed boot must fall back to the previous slot with nobody at the keyboard). Only (b) has a tries counter, needs no efivar writes, and is a 132 KiB signed binary.
- Rejected: see table. Also rejected: a custom EFI boot manager (we would reimplement boot counting).
- Not verified: the interactive menu key behaviour (documented in `loader.conf(5)`; not driven in QEMU), systemd-boot behaviour on real firmware (T02.10).

### D02.3 A/B layout, boot counting, mark-good, fallback
- Decision. ESP layout (FAT32, 04 D04.2):

  ```
  \EFI\BOOT\BOOTX64.EFI                      signed systemd-boot (fallback path)
  \EFI\systemd\systemd-bootx64.efi           same file, the UEFI boot entry target
  \loader\loader.conf
  \loader\keys\PRODUCT_ID\{PK,KEK,db}.auth   Secure Boot enrolment (09)
  \EFI\Linux\PRODUCT_ID_<serial>.efi         good slot, no counter
  \EFI\Linux\PRODUCT_ID_<serial>+3.efi       candidate slot, 3 tries
  \EFI\PRODUCT_ID\packs\<name>-<id8>.sqfs      packs images (D02.4), shared by slots
  \EFI\PRODUCT_ID\manifest-<serial>.json(+.minisig)  format and name owned by 09 (D09.6, C8)
  \EFI\PRODUCT_ID\stage\                     in-flight download, never read by the loader
  ```
  Slots are **versions, not letters**: at most two UKIs are kept (current good + one other: the previous good, or a candidate under test). The loader picks the highest `IMAGE_VERSION` (= serial) among entries with tries left; entries at `+0-N` sort last.
  Update procedure (`rang update` / `rang rebuild`), all with the ESP remounted `rw` only for the steps and `ro` otherwise: (1) free space check (04 D04.10), delete the older of the two slots (never the running one, never the last good); (2) copy pack images missing by hash into `hw/`; (3) write the UKI to `stage/`, verify (09 D09.6); (4) **commit by rename** to `PRODUCT_ID_<serial>+3.efi`; (5) reboot.
  Mark good: when the new slot reaches `OS-READY` and `os-health` passes (default runlevel up, no failed critical service, `/data` unlocked or explicitly locked mode), `os-slot mark-good` renames `PRODUCT_ID_<serial>+L-D.efi` to `PRODUCT_ID_<serial>.efi`; it never deletes the previous slot (that stays as the fallback). A hardware watchdog is opened in early init with a 120 s timeout and closed by `mark-good`; the kernel runs with `panic=10` so panics and hangs reset the machine and consume a try.
  Fallback: after 3 failed boots the loader skips the candidate and boots the previous good slot; that OS notices the sibling `+0-3` file, records `update-failed` in `/data/state/` and tells the user/agent. A user can also hold a key at the loader menu to choose the previous slot manually.
  Reserved: the loader can be asked for a one-shot slot by writing the `LoaderEntryOneShot` EFI variable (`rang reboot --previous`); this is a convenience, not part of the safety path.
- Why. Everything the safety path needs was **measured to work without a running OS** (spike sdb). It needs no efivar writes at runtime (firmware independence) and uses two renames (atomic enough on FAT) instead of a state machine in NVRAM.
- Rejected: fixed `a`/`b` file names with `efibootmgr --bootnext` and "make default after READY" (D5): depends on firmware entry handling; no try count; rewrites `BootOrder` on every update. A third slot (space, and no benefit).
- Evidence: spikes 1 and sdb below. Finding F10: ESP mount with the vfat default charset fails in the initrd ("FAT-fs (vda1): IO charset ascii not found"): the pruned module set has `nls_cp437`, `nls_iso8859-1`, `nls_utf8` but not `nls_ascii`. Decided (X15): `nls_ascii` is added to `recipe/modules.list` as boot-critical (T02.12, the first task after approval); the mount also keeps `-o iocharset=utf8`.

### D02.4 UKI contents, and packs (X2)
- Decision (X2). The UKI holds only what boot, unlock, the network and the agent bootstrap need. Everything heavy lives in **packs**: content-addressed squashfs images on the ESP, verified by dm-verity, their root hashes pinned in the signed UKI's `pack-index` (formerly `pack-index`). A mounted pack is read from disk, never copied into RAM. Packs:

  | Pack | Content | Where shipped |
  |---|---|---|
  | `mod` | lts kernel modules (non-early) | core-hw, desktop |
  | `fw-<group>` | firmware groups | core-hw, desktop |
  | `desktop` | sway, foot, mesa, pipewire, bluez, fonts (03 D03.11) | desktop |
  | `boxes` | podman, distrobox, uidmap (05 D05.3) | all hw variants; opt-out in the `min` profile |
  | `agent` | Claude Code, read-only, so the installer can offer guidance (X3, 11 D11.1) | downloaded by the installer, hash-pinned, once the network is up (X20, QC18 b); not on the live ISO |

  Installed systems keep Claude Code in the `/data` apps sysroot (06 D06.1, X3). 04 sizes the ESP for 2 slots x (UKI + packs) + headroom; T02.9 re-checks with real sizes. Decided 2026-12-24 (ruling 1.23, QC18 b): the live ISO does not carry the `agent` pack; the installer downloads it, hash-pinned, once the network is up (00-cross-area X3/X20; 11 D11.1 step 5).

  | In the UKI initrd (core-hw) | In the pack |
  |---|---|
  | busybox, OpenRC, base rootfs, NetworkManager + iwd + iproute2 userland (03), cryptsetup + veritysetup, `blkid`, `loadkeys` + one keymap | all other kernel modules of the lts build, pruned by device class (`recipe/modules.list`) |
  | **early module set** (storage, input, console, FS): `nvme`, `ahci`, `libata`, `xhci_pci`, `usb_storage`, `uas`, `sdhci_pci`, `mmc_block`, `virtio_blk`, `vfat` + `nls_*`, `loop`, `squashfs`, `dm_mod`, `dm_verity`, `dm_crypt`, `efivarfs`, `atkbd`, `i8042`, `usbhid`, `hid_generic`, `simpledrm`/`efifb` | firmware groups (below) |
  | `pack-index` (names, sizes, dm-verity root hashes of every official pack) | the images themselves |

  Packs are read-only images in `\EFI\PRODUCT_ID\packs\`: one **`mod`** image per kernel build (the non-early modules) and several **`fw-<group>`** images (firmware, content-addressed so an unchanged group is neither re-downloaded nor stored twice across slots).
  Groups are listed in `recipe/firmware-groups.list` (glob -> group). Initial set: `fw-wifi-intel` (iwlwifi), `fw-wifi-realtek` (rtw89 + rtlwifi), `fw-wifi-mediatek`, `fw-wifi-atheros` (ath10k/ath11k/ath12k), `fw-wifi-broadcom`, `fw-bt` (Bluetooth), `fw-gpu-intel`, `fw-gpu-amd`, `fw-audio`, `fw-misc`. The installer builds the machine list from the running hardware (`modalias` -> `modinfo -F firmware` -> group) and always adds the whole `fw-wifi-*` + `fw-bt` family so that a USB dongle or a replaced card still gets network (network is needed to fetch anything else, D4 of 03).
  **Live media carry every group; an install keeps only the groups the machine needs** (plus the network family).
  How early init finds, verifies and mounts it:
  1. mount `efivarfs`, read `LoaderDevicePartUUID` (set by systemd-boot/stub) to identify the ESP the UKI came from; `blkid -o device -t PARTUUID=<value>`; fallback: GPT `PARTNAME=PRODUCT_ID-esp` scan in `/sys/class/block/*/uevent`.
  2. `mount -t vfat -o ro,iocharset=utf8` the ESP at `/run/esp`.
  3. For each name present in `/run/esp/EFI/PRODUCT_ID/hw/`: refuse it unless it is in the initrd's `pack-index`; `losetup -r` the file; `veritysetup open ... --hash-offset <data size>` with the index's root hash (the hash tree is appended to the same file); `mount -t squashfs -o ro` it under `/run/hw/<name>`.
  4. `mod` is bind-mounted at `/lib/modules/<kver>/kernel-hw` (a second `modules.dep` generated at build covers both trees); the `fw-*` mounts are combined with a read-only `overlayfs` at `/lib/firmware` (the initrd's `/lib/firmware` is empty). `depmod` is not run at boot.
  5. Verity failure (corrupt or unlisted image): the image is skipped and a line goes to the console and `/run/hw/errors`; the boot continues with whatever loaded (network may be absent; documented), and the loader's try counter is **not** reset, so a persistently bad pack rolls back.
  Why the pack is verified by hash in the signed initrd: the UKI is signed (09 D09.4); its `pack-index` pins every official image, so no per-image firmware signature is needed and Secure Boot covers the whole chain. Images built locally by `rang rebuild` are listed in a locally generated `pack-index` inside the locally signed UKI.
  Format: **erofs vs squashfs** is decided by the spike 2 numbers (below): **squashfs**, `mod` compressed with xz (`-comp xz -b 1M`), firmware groups stored without extra compression (the files are already `.zst`; the kernel must have `FW_LOADER_COMPRESS_ZSTD`, verified in T02.4, otherwise the group builder decompresses them). Measured (spike 2): the 3728 modules of linux-lts decompressed are 494 MB; squashfs-xz 80.0 MB, squashfs-zstd19 89.5 MB, squashfs-zstd3 122.4 MB, **erofs 191.8 MB** (lz4hc, the only compressor Alpine's `erofs-utils` 1.9.4 was built with: `mkfs.erofs -zlzma` and `-zzstd` fail with "Cannot find a valid compressor"), erofs uncompressed 510.8 MB. Squashfs-xz is 2.4x smaller than erofs here and modules are read once at boot, so read speed does not matter; erofs wins only on random-read latency, irrelevant for this payload. Revisit if Alpine builds erofs-utils with zstd/lzma.
- Why a pack at all. `linux-lts` modules are 138 MB (3728 `.ko.gz`) and `linux-firmware-*` for the relevant vendors 236 MB measured; the UKI would exceed 400 MB and every update would re-download firmware that did not change. With the split, the UKI stays near the 30-70 MB class, firmware changes only when the Alpine package does, and an
  installed machine carries only what it needs.
- Rejected: everything in the UKI (size per update, firmware reload, RAM: the initrd is RAM-resident, firmware in it would cost resident RAM); a separate firmware partition (breaks the single-ESP A/B layout); copying the pack to RAM (resident cost); signing each image separately (more keys and verification code than a hash index).
- Evidence: spike 2 (sizes), spike 5 (determinism), spikes 1/sdb (ESP mount and the finding above). Not verified: dm-verity on a loop device over FAT in the initrd, overlayfs for firmware, the early set against real hardware (T02.4).

### D02.5 Variants
- Decision.

  | Variant | Kernel | Pack | Use | Contents beyond the base |
  |---|---|---|---|---|
  | `core-vm` | linux-virt | none | CI, VMs, cloud; the current build | OpenRC, tmux, agent layer, views; no NetworkManager (DHCP only, as today) |
  | `core-hw` | linux-lts | mod + fw groups | laptops, TTY + tmux | adds NetworkManager + iwd + iproute2, cryptsetup, hw detection, installer |
  | `desktop` | linux-lts | mod + fw groups incl. GPU/audio | laptops with a display | adds sway, foot, grim, greetd, PipeWire, Bluetooth, Mesa in the `desktop` pack (X2); Chromium lives on `/data` (05 D05.2) |

  Recipe selects variant by `VARIANT=`. The live/install media of v1.0 are `core-hw` and `desktop`; `core-vm` is the test and VM image.
- Why. One recipe, three build targets; the VM image stays tiny and fast for CI (10), the hardware variants share a pack mechanism.
- Rejected: one fat image (CI boot time, update size); a variant per vendor.

### D02.6 Reproducible builds
- Decision. Two images built from the same commit and lockfile are **byte-identical**. Rules:
  - `SOURCE_DATE_EPOCH` = the commit time of the release commit (`git log -1 --format=%ct`), exported by `build.sh`; every file in the rootfs, pack images, and the cpio gets that mtime (`touch -h -d @$SOURCE_DATE_EPOCH`), owner 0:0.
  - `recipe.lock`: one line per package, `name version sha256-of-apk`, produced by `./build.sh lock` from the resolved set and checked into git; the build installs from a local repository of those exact `.apk` files (CI archives them per release) and fails on a hash mismatch. Pinned Alpine keys (09 D09.9). A build without the lock is allowed only as `./build.sh lock`.
  - Deterministic packing: sorted file list (`LC_ALL=C sort`), `cpio -H newc --owner=0:0 --reproducible`, `xz -9e --check=crc32 -T4` (a **fixed** thread count: the output is the same for `-T0` and `-T4` on a multi-core machine but a single-thread run differs, so never `-T0`), `mkfs.sqfs` with `-T <epoch> -U <fixed uuid from the lockfile hash>` and fixed cluster size, `ukify` with a fixed section order. `sbsign` is deterministic.
  - Check: `./build.sh verify` builds twice in separate containers and compares SHA-256 of the UKI and every pack image; CI fails on a difference and the independent second runner repeats it (09 T09.9).
- Evidence (spike 5, 2026-12-24, rootfs copy of `out/rootfs`, cpio + xz): without mtime clamping two runs differ (`ff477e55...` vs `548cb518...` after touching one file); with clamping and sorted input `-T0`, `-T4` give the same hash (`1729e8da...`) while `-T1` differs (`7a848fff...`); `ukify build` run three times (twice with `SOURCE_DATE_EPOCH`, once without, with a pause in between) gave the same hash (`eb9335ab...`); `sbsign` twice on the same input is byte-identical (09 spike 3).
  Not verified: the full `build.sh all` twice (rootfs from `apk` includes install-time files such as `/etc/passwd` mtimes, handled by the clamp; scripts in `lib/apk/db/scripts.tar` are removed by the build); T02.6.
- Why. Reproducibility lets an independent runner prove that the signed image matches the source (threat T8 in 09).
- Rejected: Nix (store weight, no apk); relying on a mirror snapshot service (does not exist for Alpine; old `.apk` versions disappear from the branch).

### D02.7 Recipe format
- Decision. **Keep it shell-sourceable and structured**, in two files:
  - `recipe.conf` (as today, `KEY=value`, sourced by `build.sh` and readable by the agent) with a closed key set, documented in `docs/recipe.md`, validated by `./build.sh check` (unknown key, missing key, bad value -> exit 2). New keys: `VARIANT`, `KERNEL_FLAVOR` (derived from VARIANT, overridable), `PACKAGES` (space list), `PACKAGES_<VARIANT>` additions, `FIRMWARE_GROUPS`, `CMDLINE`, `BOOT_TRIES=3`, `CHANNEL`, `IMAGE_SERIAL` (build serial, set by CI, local counter on-device), `LOCK_FILE=recipe.lock`.
  - `recipe.lock` (D02.6) and `overlay/` (files copied over the rootfs) as today; `recipe/modules.list`, `recipe/firmware-groups.list` stay line-oriented lists with reason comments.
  - `user.conf` (same directory as `recipe.conf`, same `KEY="space separated value"` syntax, sourced by `build.sh` **after** `recipe.conf`), owned by area 5's `ao`/`ao rm` user layer (00-conflicts C13). Its closed key set, also validated by `./build.sh check`: `PACKAGES_ADD`, `PACKAGES_DEL`, `APPS`, `DEBS`, `MISE`, `REPOS`.
  Spec of a recipe line: `KEY=value` or `KEY="space separated value"`; no command substitution except `$PRODUCT_ID`-style variables defined earlier in the same file (checked by the validator); comments `#`; no logic. Conditionals are expressed by variables, not `if`.
- Why. The agent edits this file and the human reads a git diff; shell syntax is already what `build.sh` sources, zero new parser, and a validator catches the typed-edit mistakes an agent can make. Declarative formats (TOML/YAML) would need a parser in the Alpine image or a Rust tool before the first build.
- Rejected: TOML/YAML (parser dependency in the shell build path; the views crate is not part of the build); a DSL in the commands/views style (premature); NixOS-like modules.
- Evidence: `recipe.conf` (19 lines) already works with `build.sh`. The validator is T02.1.

### D02.8 Versioning and release channels (X5, X6)
- Decision. Releases use **SemVer** (`1.0.0`, `1.1.0-beta.2`), recorded as `VERSION_ID` in os-release; a minor tracks an Alpine branch bump (01 D01.8). The **build serial** is a separate monotonic integer (the `rollback_index` of 09 D09.6): official releases use `release_counter * 1000`; local builds `base + n` (n = 1..999, kept in `/data/state/local-serial`). `IMAGE_VERSION` in the UKI = serial zero-padded to 12 digits (so the loader's version sort is numeric), and the UKI file name carries the same serial. Q02.2 is closed by X6.
  Channels (X5): `stable` (default) and `beta`; each has its own manifest. Nightly builds are CI artifacts, not a channel, and no update manifest points at them. Only `stable` ships with the installer; switching is an explicit `rang channel set`.
  Security fixes for an Alpine package bump with no recipe change are a patch release (`+1` PATCH) built from the same recipe by CI when secdb (09 D09.10) shows a fixed package; they go to `beta` then `stable` on the same rule as a minor.
- Why. SemVer is what users and tools expect; the separate integer serial avoids parsing versions in the loader and in the anti-rollback logic.
- Rejected: date-based `YYYY.MM.PATCH` (closed by X6); comparing human strings in the loader (the loader's version compare is not what we sign); a `testing` and a `nightly` channel (X5).

## Interfaces
- 03 (W2): provides the base rootfs content of the variants, services, `os-health` criteria (D02.3), hardware detection for groups (D02.4), the early kernel module list; I provide the init order (pack, unlock) and the module/firmware split. The watchdog and `panic=10` live in the UKI cmdline.
- 04: ESP 2 GiB and name `PRODUCT_ID-esp` (D04.1/D04.2), unlock block in the init (D04.5), slot-deletion/space rule (D04.10); ESP mounted `ro` except during update/mark-good.
- 05: `rang rebuild` and `ao` produce recipe changes; the boot-slot API is `os-slot {stage,commit,mark-good,list,rollback}` used by both.
- 06: the agent triggers `rang rebuild`/`rang update` only through the broker (09 D09.7).
- 09: signing of loader and UKI, `pack-index` inside the signed initrd, manifest, serial/floor, `sbverify` before staging (D09.4, D09.6); keys in the recipe tree.
- 10: `./build.sh verify`, boot tests with OVMF persistent NVRAM (spike scripts are the starting point), A/B failure injection test, hardware lab for T02.10.
- 11: installer lays out the ESP of D02.3, builds the machine pack selection, creates the UEFI entry; the USB writer copies loader + UKI + all `hw/` images; update hosting serves manifests (09).

## Risks
- R02.1: Firmware that does not boot a loader from the fallback path or rejects Secure Boot signatures. Likelihood low, impact high. Mitigation: hardware lab matrix (T02.10), documented firmware quirks; direct-UKI boot path (a) kept as repair.
- R02.2: A slot that boots, passes `os-health` but is broken later. Likelihood medium, impact medium. Mitigation: previous slot kept; the user (or the agent via the broker) runs `rang rollback`; `os-health` extended over time.
- R02.3: dm-verity over a loop device on FAT or overlayfs for firmware misbehaves in the initrd. Likelihood medium, impact medium. Mitigation: T02.4 spike first; fallback is plain SHA-256 of whole images at boot (0.3 s class, estimate) and a single firmware path.
- R02.4: Desktop UKI too big for some firmware loaders. Likelihood medium, impact medium. Mitigation: measure (T02.9); the desktop userland is already in the `desktop` pack (X2), so only boot-critical content is in the UKI.
- R02.5: Reproducibility regresses silently. Likelihood medium, impact medium. Mitigation: `verify` in CI on every PR.
- R02.6: systemd-boot kept the stock `loader.conf` default "menu timeout" semantics differently across versions. Likelihood low, impact low. Mitigation: the version is pinned by the lockfile; test in OVMF each bump.

## Open questions
- Q02.1: Decided 2026-12-24 (ruling 1.23): public artifact (developers want a VM image; it costs nothing).
- Q02.2: CLOSED by X6: SemVer for releases, a separate monotonic serial for rollback (was: date vs semver).

## Tasks
- T02.1 `recipe.conf` validator and `./build.sh check`, `recipe.lock` generation. Depends: none. Done-check: `./build.sh check` exits 0 on the repo recipe; with an unknown key in either `recipe.conf` or `user.conf` it exits 2 naming the key and the file; `./build.sh lock` run twice gives byte-identical files. Out of scope: signing.
- T02.2 `./build.sh` consumes `recipe.lock` and pinned Alpine keys; `SOURCE_DATE_EPOCH`; deterministic packing. Depends: T02.1, 09 T09.2. Done-check: `./build.sh verify` prints `UKI identical` and the SHA-256; a build with one package version changed in the lock fails. Out of scope: pack.
- T02.3 `core-hw` UKI with linux-lts and early module set, boots in OVMF without a pack. Depends: T02.2. Done-check: `test/boot.sh out/<id>-hw.efi` reaches `OS-READY` in under 5 s with NVMe and virtio disks. Out of scope: real hardware.
- T02.4 Pack builder (`mod`, `fw-*`, `desktop`, `boxes`) and early init (efivar PARTUUID lookup, verity over loop on FAT, squashfs, overlay firmware, `iocharset=utf8`, failure rules). Depends: T02.3. Done-check: in OVMF with an ESP holding `mod` and two `fw-*` images, `ls /lib/firmware` shows files from both; corrupting one byte of an image prints the verity error to the console, the boot still reaches `OS-READY`, and the try counter is consumed.
- T02.5 Pack group map and per-machine selection. Depends: T02.4. Done-check: on a machine description with Intel BE200, the selection contains `fw-wifi-intel`, `fw-bt` and the network family and its pack bytes are below the numbers in D02.4 (recorded).
- T02.6 `os-slot` (stage, commit, mark-good, rollback) and the A/B failure-injection test, plus pack garbage collection (00-conflicts C17: packs are shared by hash across slots; a pack no slot references after mark-good is deleted). Depends: T02.3. Done-check: OVMF boot with a candidate slot that panics at boot ends on the previous slot after 3 tries and `os-slot list` shows `bad`; a good candidate becomes `os-slot list` = `good` after `OS-READY`; ESP unmounted `ro` when idle; after mark-good, a pack image referenced only by the superseded slot is removed from `\EFI\PRODUCT_ID\packs\` and a pack still shared by the two kept slots is not.
- T02.7 systemd-boot signed install, `loader.conf`, UEFI entry + fallback path. Depends: 09 T09.4. Done-check: OVMF boots with Secure Boot on and the signed loader; the boot entry list shows one `PRODUCT_NAME` entry; deleting the entry still boots through `\EFI\BOOT\BOOTX64.EFI`.
- T02.8 Variants in the recipe (`VARIANT`). Depends: T02.3. Done-check: `./build.sh all` for each variant produces `out/<id>-<variant>.efi` (+ `hw/` for hw variants); `core-vm` stays at or below 22 MB.
- T02.9 Measure core-hw and desktop UKI and all pack sizes (`mod`, `fw-*`, `desktop`, `boxes`) against the ESP budget (feeds 04 T04.1; X2). The `agent` pack is not part of the live ISO budget (X20, QC18 b): it is downloaded, hash-pinned, by the installer once the network is up, so it is measured separately and does not count against the ISO's 2 GiB. Depends: 03, T02.8. Done-check: a table in this file under D02.4 with measured sizes; both slots plus shared packs fit in 2 GiB with >= 500 MB spare.
- T02.10 Hardware matrix for the boot chain (BootNext-less fallback, loader keys, Arrow Lake + recent AMD, BE200, firmware that ignores entries). Depends: T02.7, 10. Done-check: results table per machine (boot, Wi-Fi, Ethernet, rollback); a machine that fails is recorded with the quirk.
- T02.11 Channels and manifest publishing. Depends: 09 T09.1, 11. Done-check: `beta` and `stable` manifests (X5) are published by CI and `rang update --channel beta` fetches one without touching `stable`.

- T02.12 Add `nls_ascii` to `recipe/modules.list` (X15, F10). Depends: none. Done-check: `grep -c '^nls_ascii' recipe/modules.list` prints 1 (with a reason comment); after `./build.sh all`, `test/run.sh 'mkdir -p /mnt/e && mount -t vfat -o ro /dev/vda1 /mnt/e && echo MOUNT-OK'` on a VM with a FAT disk prints `MOUNT-OK` without `iocharset`. Out of scope: the full early module set (T02.4).
- T02.13 `rang rebuild` in the guest (from old plan 4.2): build from `/data/recipe`, stage and commit a slot through `os-slot`, reboot into it. Depends: T02.6, T04.10, T05.2, T03.10 (dispatcher skeleton). Done-check: in the guest change `HOSTNAME` in the recipe, `rang rebuild && reboot`; after boot `hostname` shows the new value and `os-slot list` shows the new serial `good` and the old one kept. Out of scope: Secure Boot signing (09 T09.4), the agent triggering it (T06.9).

## Spikes (run 2026-12-24; command, then result)
Spike 1, OVMF with persistent NVRAM in the `<id>-qemu` container (alpine:3.25 + qemu + ovmf). Build copy: `out/rootfs` + `efibootmgr` (`apk --root ... add efibootmgr`), an OpenRC service that runs `efibootmgr` and reboots; two UKIs `A.efi`/`B.efi` (cmdline `slot=A`/`slot=B`), GPT disk with FAT ESP, QEMU
`-drive if=pflash,format=raw,readonly=on,file=OVMF_CODE.fd -drive if=pflash,format=raw,file=vars.fd` (vars.fd a writable copy of `OVMF_VARS.fd`). Result: `efivarfs` is mounted by the guest (`efivarfs on /sys/firmware/efi/efivars type efivarfs (rw,...)`) and `efibootmgr` works; first boot: `BootCurrent: 0002`, `slot=A` (fallback path);
`efibootmgr -c -d /dev/vda -p 1 -L OS-A -l '\EFI\os\a.efi'` and the same for B created `Boot0005`/`Boot0006` with `BootOrder: 0006,0005,...`; `efibootmgr -n 0006` -> `BootNext: 0006`; after `reboot -f` the guest came up with `slot=B`, `BootCurrent: 0006`, and no `BootNext` listed: NVRAM persisted across the reset and BootNext is one-shot.
Spike sdb, systemd-boot boot counting and mark-good (same harness; `systemd-bootx64.efi` from Alpine `systemd-boot` 262.2 as `\EFI\BOOT\BOOTX64.EFI`; UKIs `os_1.1.0.efi` and `os_1.2.0+2.efi`, `IMAGE_VERSION` 1.1.0/1.2.0 via `--os-release`; guest reboots every boot without marking): boot sequence from the serial log: `slot=new`, `slot=new`, then `slot=old` on every
further boot; the ESP listing seen from the guest: `os_1.2.0+1-1.efi` on boot 2, `os_1.2.0+0-2.efi` on boot 3 and later. With `mark=1` (guest renames the file at boot): boot 1 listing `os_1.2.0+1-1.efi`, guest runs `mv ... os_1.2.0.efi`, every later boot is `slot=new` and the listing is `os_1.1.0.efi os_1.2.0.efi`. Finding F10 (vfat charset in the pruned initrd) was found here.
Spike 2, sizes in alpine:3.25 (`apk add --root stage --no-scripts linux-lts linux-firmware-{intel,rtw89,mediatek,ath11k,rtlwifi,amdgpu,amd-ucode}`): `du -sm`: modules 138 MB (3728 `.ko.gz`, kernel 7.3.11-0-lts), firmware 236 MB (1210 `.zst`).

  | Set | Raw | squashfs-xz | squashfs-zstd19 | squashfs-zstd3 | erofs (lz4hc) | erofs raw |
  |---|---|---|---|---|---|---|
  | all lts modules, decompressed | 494 MB | **80.0 MB** | 89.5 MB | 122.4 MB | 191.8 MB | 510.8 MB |
  | modules + firmware amdgpu/amd-ucode/mediatek/ath11k/rtlwifi, decompressed | 691 MB | 168.3 MB | 184.3 MB | 234.1 MB | 324.1 MB | 763.9 MB |

  Firmware as shipped is already compressed (`.zst`, 1210 files, 236 MB for the first install attempt; a repeat attempt lost packages to network errors, so the 691 MB row has no Intel firmware and its firmware part is 197 MB decompressed, about 88 MB after xz). Re-compressing `.zst` files inside a filesystem gains nothing, measured on the BE200 subset: 23 MB of `.zst` files -> 23.3 MB squashfs-xz.
  `linux-firmware-intel` 20261124: `apk fetch` 138.8 MB, 134 MB installed (matches the 132 MiB brief), of which iwlwifi files 104 MB. **BE200/BE201 subset** (`iwlwifi-gl-c0-fm-c0*`, `iwlwifi-bz-b0-fm-c0*`, `iwlwifi-bz-b0-gf-a0*`, all firmware API versions in the package): 39 files, 23 MB. The kernel asks for the newest API version it knows and falls back stepwise, so a per-kernel pruned set of the highest 1-2 versions per family is a few MB (estimate; T02.5 measures).
  Consequence for the budget (04 D04.2): `mod` 80 MB (all modules; class pruning lowers it, estimate 40-60 MB) + network firmware family tens of MB + GPU groups, so an installed pack is about 120-250 MB and the live full pack about 350-450 MB (estimate: 80 MB modules + 236 MB firmware as measured + Intel remaining groups). Two slots share firmware groups by hash, so only `mod` and changed groups are duplicated.
  erofs-vs-squashfs and compression runs used `mksquashfs` 4.7.5 and `mkfs.erofs` 1.9.4 from alpine:3.25 (`apk info -s squashfs-tools erofs-utils`: 501 KiB, 761 KiB).
Spike 4 (storage and cryptsetup): in 04 D04.5 and 09.
Spike 5, reproducible packing: see D02.6.
