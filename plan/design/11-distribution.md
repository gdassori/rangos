# 11. Distribution

Re-designed 2026-12-24 after rulings 1.24-1.29.

## Scope
How the OS reaches a developer and stays up to date: the installer, writing the USB stick,
first run, update hosting and mirrors, the website and docs, contributing rules, and the
opt-in telemetry backend. Left to others: disk layout, LUKS and `/data` creation (4), the UKI
and A/B mechanics (2), signing keys and manifest verification (9), the agent login and
local-model catalogue (6), networking stack (3).

## Binding inputs
- "Installer to disk"; "LUKS2 by default"; "Own keys, optional" (Secure Boot); "Signed images +
  local rebuild" (updates); "Optional download" (local model); "GitHub org" (hosting);
  "Opt-in crash/usage" (telemetry); "English UI, i18n-ready".
- 1.18: "dobbiamo supportare rete on install, o la distro non puo' lavorare ... wifi e ethernet"
  [network at install time, Wi-Fi and Ethernet] and "e vogliamo il comando 'ip'".
- 1.6: Claude Code logged in with the user's subscription, device flow on the TTY, no API key.
- Hybrid ISO: 25 MB, ESP exposed as GPT (until 2026-12-28 this was only believed: there was no partition table, F136),
  boots as CD-ROM and as a USB disk in QEMU (task 2.4). Real USB not yet verified (task 5.2).

## Evidence base
- Spike 3: two installer views checked with `vw check`: `installer-network.view` and
  `installer-disk.view` both exit 0 (listing in D11.1). A deliberately unsafe `rm {t.a}` view
  warns only about destruction, the F6 gap is described in 07-views D07.3.
- Tools cited: Rufus https://rufus.ie/en/ ; Etcher https://etcher.balena.io/ ; mdBook
  https://rust-lang.github.io/mdBook/ ; minisign https://github.com/jedisct1/minisign ;
  DCO https://developercertificate.org/ ; Contributor Covenant 2.1
  https://www.contributor-covenant.org/version/2/1/code_of_conduct/ ; GitHub Releases
  https://docs.github.com/en/repositories/releasing-projects-on-github/about-releases.

## Decisions

### D11.1 Installer UX: a TUI built from views
- **Updated by ruling 1.24/X21.2/X21.4/X21.6: step 7's CLI behaviour, and step 5's "agent pack", change; the view-driven TUI shape does not.** Step 7 ("install and done") now does a classic Alpine `setup-disk -m sys`-style install instead of copying a RAM-root image: partition the disk (D04.12 in 04, redesigned), format LUKS2 + ext4 for the one root partition, `apk add --root <target>` the base package set (`alpine-base`, `linux-lts`, `mkinitfs`, `cryptsetup`, `e2fsprogs`, `systemd-boot`, plus `${PRODUCT_ID}-base` and, if chosen, `${PRODUCT_ID}-desktop`, X21.4) with `linux-firmware-<vendor>` packages picked by hardware detection (02 R02.7/X21.4) rather than the `linux-firmware` meta-package, install and configure the boot loader (02 D02.9: write `/etc/kernel-hooks.d/secureboot.conf`, enrol Secure Boot keys if asked), and seed `/etc` as a git repository (04 D04.14, D02.11). Step 5's "agent" is no longer a hash-pinned read-only pack mounted from the ESP: X21.6 retires the apps-sysroot/agent-pack design entirely — Claude Code is installed with `apk` from Anthropic's own apk repository straight into the target root, the same way any other package is (`apk add` a repo pointed at Anthropic's packages, pinned the same way D09.9 pins Alpine's keys); the device-flow login (`claude`/`/login`) is unaffected. Everything else in this decision (the `vw`-driven steps, the wrapper, the view language) is unaffected by 1.24-1.29.
- Hardware step (T11.20, 2026-12-26; how the map is made: 02 R02.7). There is no view of its own: `installer plan` prints the pick and the device behind each package, the disk step shows it, and `installer run` prints it again, asks the package index for it before the first write, and installs exactly it. `linux-firmware-none` is installed only when no `linux-firmware-*` package is picked. By device id and not by loaded module, because the medium may lack a driver the installed kernel has; the firmware names a loaded driver asks for count only for a device the map has no answer for. A device without an answer is named, with the reason. In a virtual machine no microcode is picked. `--described-machine <file>` (plan and run) puts a described machine in the place of this one, for tests: an option only, refused without `os.test=1` on the kernel command line, and said in the output.
- Decision (history, read with the update above for steps 5 and 7). The installer is the `vw` TUI (07-views) running a fixed sequence of `.view`
  files, plus a small CLI `installer` that does the real work. The views hold no logic (D7);
  the CLI holds the logic and is scriptable, so the same install works unattended
  (`installer run --answers answers.toml`, used by the tests, D10.2). The live image
  autologs into `installer` on tty1; `Ctrl-Alt-F2` (tty2) is a shell. The wrapper:
  `while step=$(installer next); do vw run --until /run/installer/next /usr/share/PRODUCT_ID/installer/$step.view; done`.
- Steps and what each does:
  | # | Step | View shows | CLI behind it | Rules |
  |---|---|---|---|---|
  | 1 | network | links (`ip -br link`), Wi-Fi list, password form, state | `nmcli`, `installer net-state` | Ethernet connects by itself via DHCP; Wi-Fi via NetworkManager+iwd (area 3); skip is allowed with a warning "no agent, no updates" |
  | 2 | disk | disks from `lsblk -J`, size/model/transport | `installer plan --disk D` prints the plan (what is erased, the layout of area 4) | a disk holding the live media is not listed; typing the disk name is required to continue (below) |
  | 3 | LUKS | passphrase x2, strength note, recovery key shown once | `installer plan --luks` | default on; "off" needs a second confirmation; passphrase never passes on an argv (read from a pipe by the CLI: the form's action is `installer luks-set` which prompts on the TTY itself; area 9 confirms) |
  | 4 | user | user name, hostname, time zone (F153, 03 D03.6), (optional) SSH public key import | `installer user` | one user (non-goal: multi-user); account password always required (03 D03.4, 08 D08.1 both assume it) |
  | 5 | agent login | Claude Code device-flow URL and code, status | `claude` `/login` via `installer agent-login` | optional ("later"); credentials land in the new install's `~/.claude` (area 6). **Rewritten by ruling 1.24/X21.6**: `installer agent-login` first `apk add`s Claude Code from Anthropic's apk repository (pinned key, same mechanism as 09 D09.9/D09.13) into the target root if the network is up — there is no `agent` pack any more (X3/X20's pack-based design is retired with the rest of 02 D02.4); without network the step is skipped and Claude Code can be installed later with `ao` |
  | 6 | model offer | RAM detected, recommended model name and download size, free `/data` space | `installer model-plan` (catalogue from area 6) | default "later"; no download without a yes; requires step 1 |
  | 7 | install and done | progress `log` widget, final summary, "remove the stick and reboot" | `installer run` | **Rewritten by ruling 1.24**: partitions the disk, formats LUKS2+ext4 (area 4 D04.12), `apk add --root` the base/variant/desktop package set plus the hardware-picked `linux-firmware-<vendor>` packages (02 R02.7, X21.4), installs and configures systemd-boot and `/usr/libexec/os/boot-image`, which makes the boot image and makes it again after a kernel upgrade (area 2 D02.9, area 9 D09.15), creates the UEFI entry, optional Secure Boot enrolment (area 4/9), seeds `/etc` as a git repo (area 4 D04.14) |
- The desktop is a choice (T08.22, 2026-12-28): `desktop = "yes"` or `"no"` in the answers file, `--desktop yes|no`, two
  buttons in the last view. What happens when nobody says is one line of the installer, `DESKTOP_DEFAULT`, and that is
  `no` until the owner decides. `installer plan` says which it is, and with it how much it adds, asked of `apk` (two
  simulated installs; without a network it says that the size is not known); the view says it once, when the button
  is pressed. Before it touches the disk `run` asks the index for exactly
  the words of the install that follows, all of them at once, as soon as there is anything besides the fixed lists: firmware
  (until then asked for alone), the desktop or `packages_extra` (until then not asked for). What can be had alone may not go
  together with the rest. What it is: D08.1.
- Erase confirmation. The disk view's install button has `confirm` and a typed-name form:
  `installer run --disk /dev/{disks.name} --confirm-name {typed}` which refuses unless `typed`
  equals the disk name. The modal shows the exact argv (07-views D07.2).
- Agent guidance (optional). After step 5 the key `F1` opens a side pane running the agent in an
  **installer-guide profile** (area 6): read-only tools (`lsblk`, `ip`, `installer plan --dry-run`,
  `dmesg`), no `installer run`. Before login (steps 1-4) `F1` shows static help (`installer help <step>`).
  The agent can also be reached at any time by "log in now" from step 1 once the network is up.
- Example (spike 3, both files pass `vw check`); the first step:
  ```
  view "Install: network"
  text "Pick a network. Ethernet connects by itself."
  table links <- ip -br link | cols name,state,rest | sep ws  every 3s
  table aps <- nmcli -t -f signal,ssid dev wifi | sep : | cols signal,ssid  every 5s
  form join -> nmcli dev wifi connect {aps.ssid} password {pass}
  field pass "Password"
  button "Rescan" -> nmcli dev wifi rescan
  text online <- installer net-state  every 2s
  button "Next: disk" -> installer step disk
  ```
  and the disk step:
  ```
  view "Install: disk"
  table disks <- lsblk -J -d -o NAME,SIZE,MODEL,TRAN | json  every 5s
  text "Everything on the chosen disk is erased."
  form plan -> installer plan --disk /dev/{disks.name} --luks {luks}
  field luks "Encrypt /data (yes/no)"
  button "Install now" -> installer run --disk /dev/{disks.name} --luks {luks}  confirm
  ```
  Observation to fix (T11.3): the `form` + `field` pair above is not a good place for a yes/no;
  the final views use a `toggle luks <- installer get luks -> installer set luks {luks}`. A
  password in `nmcli ... password {pass}` shows on the argv (visible in `ps`): `installer
  wifi-join` replaces it and reads the secret from stdin; the example is for the grammar only.
- Agent pack: **retired (ruling 1.24/X21.6)**. The live medium's own guidance pane (used during steps 1-7, before the target
  system exists) still needs an agent to run *from the live image*, not from the not-yet-installed target: that copy is whatever
  the live/installer ISO itself carries (X21.1, unaffected — `smith` in the core as before, per the original X3/X20 text, since the
  live medium is still a RAM-root UKI and the pack mechanism it used was never implemented anyway, 02 D02.4 note); what is retired
  is only the idea of a downloadable, hash-pinned **pack** destined for the *installed* system, because the installed system has
  no pack mechanism at all and gets Claude Code the same way as any other apk package (step 5, X21.6).
- Offline install: the media carries the live-image agent and the recipe's package set, but **the classic install itself needs
  network** for anything beyond what fits on the ISO (ruling 1.24 changes this from the old RAM-root design): steps 2-4 and 7's
  partitioning/LUKS/base-package install work offline only if the base packages are cached on the ISO (an offline-install package
  cache is **not** designed here, Q11.4 below); steps 5-6 (agent, model) and later `apk upgrade` always need network, unchanged.
- Accessibility: keyboard-only; high-contrast theme (no colour-only signals); screen reader out of scope for v1.0.
- Rejected: a graphical installer (no GUI in `core-hw`); an ncurses installer written from scratch
  (not dogfooding views); Calamares (Qt, size, no agent); Alpine's `setup-alpine` (interactive
  prompts, no LUKS-by-default flow, no TUI widgets).
- Requirement on views: `vw run --until <path>` exits 0 when the file appears (T07.3 adds it).

### D11.2 Writing the USB stick
- The ISO is a hybrid image: `dd`-able as is (GPT + ESP, 29 MB `core-vm`; `core-hw`/`desktop` larger).
  Since F136: a protective MBR and a GPT (xorriso `-efi-boot-part --efi-boot-image`) whose one ESP is the very file the
  El Torito entry leads to, so there is one copy and the ISO grew by 32 KiB. The rest of the ISO is in two more entries
  ("Gap0", "Gap1", read-only basic data). The GUIDs come from the time of the build: the same in every copy of one build,
  so all sticks of one build count as the live medium and none is offered as a target; nor is a disk of which it cannot be
  told whether it is the medium (D04.12, F141). On a stick larger than the ISO the
  backup GPT is where the main one says it is, at the end of the image and not of the stick: the firmware and the kernel
  take the main one, `sgdisk -v` names it as a problem. Rejected: `-append_partition` (the same table and size, but the
  ESP is then no file of the ISO any more).
  Instructions on the site, one block per OS, each ending in the checksum and signature check:
  | Host | Tool | Command or steps |
  |---|---|---|
  | Linux | our command, or `dd` | `rang usb write <iso> /dev/sdX` (as a file of the release: `sudo sh usb.sh <iso> /dev/sdX`); plain: `sudo dd if=<iso> of=/dev/sdX bs=4M conv=fsync status=progress` |
  | macOS | `dd` | `usb.sh` is for Linux and says so (T11.7): check with minisign and `shasum -a 256`, then `diskutil unmountDisk` and `dd` to `/dev/rdiskN`; or Etcher |
  | Windows | Rufus in "DD Image mode", or Etcher | https://rufus.ie/en/ , https://etcher.balena.io/ |
- `usb.sh` and `rang usb write` as built (T11.7, 2026-12-28): one implementation, the script `cli/data/usb.sh`. `scripts/release`
  puts it among the files of a release, and `rang usb write` runs the same text from inside the program, so nothing has to be
  installed for it. The other way round was rejected: somebody on another system has the release and not our program. It
  needs a Linux with minisign and the usual tools (`--help` names them), of busybox or of GNU and util-linux.
  - The key: the script has the **root** key in it (`ROOT_KEY=`, from `keys/release/root.pub`), not the release key: that one
    changes every 90 days, and the copy in an installed system would soon know none of the new releases. From the root it is the
    way of 09 D09.3: the root signs `trust.json`, a key of that signs `SHA256SUMS`, that has the sum of the ISO; a revoked key is
    refused. All of it, and minisign itself, has to be there, or nothing is written: no flag goes around the signature. The
    repository has the line empty until the owner has made the keys; `--key <root.pub>` until then. A script that has a key
    refuses another one: who can talk somebody into an option must not be able to change whom the script believes.
  - An expired key is refused unless `--expired` is given: a release may well be older than 90 days and still the newest, but
    without the limit a stolen old key would be good for ever. What the script cannot see: it takes the `trust.json` beside the
    image and remembers no epoch, unlike os-verify, so whoever has a stolen key can put a bundle there from before it was revoked.
    The limit is then the day the key or that bundle expires, and with `--expired` there is none: its text says so. The person is told the day and has to look when the release was made.
  - It runs as root from the start. The earlier idea, root for the last step only, needs a second process that has to be told
    what the first has checked; here one process holds the disk open and locked (`flock`, which udev respects, so no automounter
    comes in between) from the first look to the last byte read, and writes through that one descriptor. While it is open the
    kernel gives its name to no other disk.
  - Only what was checked is written, and exactly as much. The image is opened once. The check reads it in pieces of 16 MiB, each
    into one private file, and notes the sum and the length of each while it sums the whole; the writing reads a piece into that
    file again and writes the file only if both are the same. An image that is changed or grows after the check stops it before
    the first byte of that piece. A private copy of the whole image was rejected: on a live system it is hundreds of MiB of memory.
  - Refused, whatever is said: a disk mounted or used as swap, itself or a partition; one open through LUKS, LVM, a RAID, a loop
    device or as part of a btrfs; what only the kernel knows to be in use (another mount namespace, a ZFS pool: BLKRRPART), and
    any other error of that question; a loop device made without partitions (`losetup` without `-P`), for there the kernel answers
    EINVAL before it looks who has it; the
    medium the system runs from (`os-data-init --is-boot-medium`, F141), and with it, on a live system, any disk that has the
    same image on it, whole or in part: the partitions of every copy have the same numbers, and nobody can tell which copy it
    was. The error says so, and the way out: another system, or zeros over the old image; a partition; a write-protected disk, one with sectors
    of other than 512 bytes, one that is too small. Only with `--force`: more than 256 GB, or neither on USB nor removable nor an
    SD card nor a loop device.
  - The question shows model, size, serial number and what is on each partition, and wants `erase sdb 15.5 GB` typed. Without a
    terminal `--answer` with those words is the only yes: it names the disk, and a disk of another size under that name is
    refused.
  - The whole image is read back past the kernel's memory (O_DIRECT) and its SHA-256 compared with the signed one, so an ISO that
    was changed after the check is found too; a difference is told with its byte. 64 MiB, as first planned, would leave most of
    `desktop` unread, and reading is quick. A stick that fails, is pulled out, or a run that is stopped: status 4, and that no
    machine must be started from it.
  - Not built: `--download`, and the ejecting. All is on the stick when it was read back.
- Persistent partition on the stick: not offered (the installer copies from the stick; `/data` is on
  the laptop disk). Ventoy and multiboot sticks: not supported in v1.0 (UKI-in-ISO layout unverified).
- Why. A single dd-able image keeps instructions short; our script closes the "wrote to the wrong
  disk" and "corrupt download" failure modes. Rejected: a graphical writer of our own (a GUI per
  OS); a Windows `.exe`.
- Evidence: `test/usb-stick.sh`, every run of CI: the table of every variant by `sgdisk -v` and by its bytes, and starts as a
  USB disk with the El Torito record destroyed. The earlier evidence (design.md 2.4, 2.5) was OVMF reading El Torito from a
  disk. Real USB boot **not verified** (task 5.2, T11.2).

### D11.3 First run
After the first boot of an installed system the user lands in the agent window (D4) and sees
the first-run view (a `.view` too), idempotent via `/data/.first-run`; all steps skippable and
repeatable (`rang first-run`):
1. unlock: handled earlier by the boot passphrase prompt (area 4), not part of this view;
2. **telemetry choice**: the screen of D01.9 (field list, payload preview, default No);
3. **agent**: if step 5 of the installer was skipped, device-flow login (area 6);
4. **local model**: offered if skipped, with RAM-based size and "Later" as default (area 6);
5. **channel**: shows `stable`, one key to pick `beta`;
6. **three first things**: `?` help, `ao <tool>`, ask the agent for a view; one screen;
7. **add-ons**: one line mentioning the hive toolkit and boxes; nothing installed.
Budget: reachable end to end in <= 60 s with the keyboard, <= 8 screens. First-run runs as the user,
never asks for root.
- Rejected: a long tour; a forced login (offline use must work); a mandatory account of any kind.

### D11.4 Update flow (client side; hosting in D11.5)
- **Rewritten by ruling 1.24/X21.5: `rang update` is now a thin wrapper over `apk`, not a manifest-driven A/B updater.**
  `rang update check|apply|status` (no `rollback` of its own: there is no slot to roll back to; the packages before an update are a generation of `rang rollback`, D05.12)
  maps to `apk update` + `apk upgrade --simulate` (check) and `apk upgrade` (apply) against the two repositories in
  `/etc/apk/repositories`: Alpine's pinned branch and the project's own repo on whichever channel branch is selected (09 D09.13,
  02 D02.11). A timer (cron, area 3) still runs `check` daily with jitter and only notifies (`rang status`); `apply` is still an
  explicit user action. A kernel package upgrade makes the boot image again (`/usr/libexec/os/boot-image`, run by `kernel-hooks`; area 2 D02.9) as a side effect of
  `apk upgrade`, not as a separate step this flow drives. "Local rebuild" (old D5/D02.7's `rang rebuild`) is **retired**
  (ruling 1.29: no recipe on the installed system); there is nothing left to rebuild locally — a package change is already live
  the moment `apk` finishes.
- The client verifies, in order: the apk index signature (09 D09.13/D09.14, the same check `apk` always does for any configured
  repository — no bespoke verification code of ours), then installs. There is no separate manifest, `expires` field, or
  `rollback_index` for the installed system any more; `rang update status` reports what `apk policy` would, formatted.
- **As built (T11.17, `cli/src/pkg/update.rs`).** It wins over the text above where they differ.
  - What apk does with a bad index (measured, apk-tools 3.0): `apk update` keeps the last index that was good, warns, and ends
    with the number of repositories that failed. The `apk upgrade` after it says nothing, installs what the good repositories
    and the *old* index of the bad one offer, and ends with 0; with nothing newer there it looks up to date. A tampered index,
    one with an unknown key and one that is missing are the same in this. So the status of `apk upgrade` is worth nothing alone.
  - Therefore each look fetches every index into an empty directory of its own, where no old one can stand in: then apk itself
    fails. One bad index of two is no list at all, with an exit status of its own (4), never "up to date", and nothing is
    installed from the other repository. An empty list of repositories, for which apk ends with 0, is the same error.
  - `check` needs no root: the directory is the caller's, and the cache and the database of the system are only read. It ends
    with 1 when there is something to do. It says when each index was made, which is in its signed part: a mirror that keeps
    handing out an old index is not found by any signature (D09.14), only by a person who sees the date.
  - `apply` goes through `ao-priv`, so with the lock, the commit (`update: 3 upgraded`) and `world.lock` of `ao`. The root half
    makes the list again and refuses if it is not the one that was shown. It then installs from the very index files that the
    list was made from.
  - Nothing is replaced before every package is downloaded and verified: a missing or a tampered one changes nothing. They are
    fetched by name and version with `apk fetch`, which verifies them, into the cache of this update. Measured, 3.0.12 and 3.0.15:
    `--cache-predownload` leaves out a package that is installed again in the same version, which is what a repair is; and `apk
    cache download` fails for a package that needs something two others provide, whichever is installed. Then the list is made
    once more without network, where apk leaves out what it has not got: it has to be the same. What changes the system is one
    transaction without network: `apk upgrade`, or, when something is to be repaired, `apk fix --upgrade --reinstall` with the
    names of both. `--preupgrade=no`: apk otherwise replaces itself first, in a transaction of its own, before it has downloaded
    the rest.
  - apk that stops in the middle: a package it could not write has the new version in its database all the same, and from then
    on every apk command ends with an error. `apply` names it and records the rest; the next one repairs or upgrades it. As long
    as something on the list is not done or a package is broken, `apply` ends with 1. Nothing is taken back by itself: the old
    versions may not be in any repository any more.
  - A note, `update.begun` in `/var/lib/PRODUCT_ID`, stands from before the first change until the record. After a kill or a
    power cut `status` and `check` name it and `apply` finishes. It is root's alone and holds what tells whose a change in
    `/etc` is, once apk's database has forgotten it: the paths that had changes already, the version of every package, and the
    file names and scripts of the packages on the list; no content of a file. The file and its directory are synced before apk
    starts, and everything is synced before the note goes. (`write_atomic`, which `ao` uses for keys and repositories, does not
    sync the directory: nothing there is relied on after a power cut.) A note that cannot be read stops `apply`. One that is
    damaged does not, but what it leaves unaccounted for in `/etc` is named, not committed, and the end is 1; so it is when the
    end cannot be written down. The test kills apk, which shows that the note is sufficient; that it survives a power cut rests
    on the sync calls, and is not tested. Killed alone, `rang` leaves an apk that works on, out of the directory with the
    packages: `apply` waits for it before it touches that directory, the note or anything it compares with. If that apk has done
    the whole list by then, it is recorded without another question. What the other operations do meanwhile is in 05 D05.12.
  - A restart is asked for when the installed kernel is not the running one, or the boot image was made again. A new kernel
    without a new boot image is an exit status of its own (5): kernel-hooks never fails apk.
  - `status` works without network and root: the last update, one that was cut off, a restart that is due. Not what `apk policy`
    says: that needs the indexes, and is `check`.
  - Not built: the daily timer, and with it a word in `rang status` (a stub until T03.10). Until then nothing looks for updates
    by itself. The installer does not add the project's repository yet: `rang update` takes whatever `/etc/apk/repositories` names.

### D11.5 Update hosting: two hosting stories now, ISO releases and the apk repository (rewrite, X21.5)
- **Rewritten by ruling 1.24/X21.5: there are now two separate hosted things, where there used to be one.** Neither replaces the
  other; they serve different consumers.
  1. **ISO release artifacts** (unchanged in kind from the history below, scope narrowed): `<id>-<variant>-<version>.iso`,
     `SHA256SUMS`, `SHA256SUMS.minisig`, `sbom.json`, `sources.txt`, the reproducibility report — uploaded by the release workflow
     to GitHub Releases, same size/CDN/mirror reasoning as the history text. There is no `.efi`/pack asset list any more (02 D02.4
     note: packs were never built; a release's `.efi` is just inside the ISO, there is no separate slot artifact to publish since
     there is no A/B). This is what the installer and the USB writer consume (D11.2).
  2. **The project apk repository** (new, X21.4/X21.5/09 D09.13): a signed apk repo (`index.apk`/packages, `apk index --sign`,
     the key of 09 D09.13) published for `$ARCH`, with `stable` and `beta` as **branches** (X21.5) — two parallel trees under the
     repo root (`/stable/<arch>/...`, `/beta/<arch>/...`) rather than two differently-named manifests. This is what an **installed**
     machine's `apk upgrade` consumes continuously (D11.4); it is unrelated to the ISO's release cadence (new packages land here
     far more often than a new ISO is cut). Hosting: static files, so GitHub Pages or the same object store as the ISO works;
     CI publishes to it on every merge to the packaging tree, signed in the same protected environment as 09 D09.13's key.
  The old single signed `manifest/<channel>.json` (history below) is **retired for the installed system** (09 D09.14): there is
  no `rollback_index`/`min_rollback_index`/`trust_epoch` to publish any more. It may still exist in a reduced form purely to
  describe *the ISO* (a release's version, its sha256, its `minisig`) if 09/10 want one for the release workflow's own bookkeeping,
  but it is no longer consumed by a per-machine updater.
- The release of the ISO as built (T11.5, 2026-12-28; `docs/release.md`). The files of 1. are `<id>-<variant>-<version>.iso` and
  `.cdx.json` (the SBOM) and `.sources.txt` (where the source of the packages is, D01.7) per variant, the trust bundle (`trust.json`, `.minisig`, 09 D09.3), `usb.sh` (D11.2), `SHA256SUMS` and `SHA256SUMS.minisig`.
  - One script, `scripts/release`, makes and checks them; the workflow only says who may do what: `build` (reads), `sign` (reads,
    the environment `release`, the only job with the key), `rebuild` (reads, fresh runner, no key), `publish` (writes, no key).
    `test/release.sh` runs the script in CI. T09.9 rebuilds all ISO variants from the same tag in parallel with `build`,
    uploading only the identity and ISO digests. `sign` waits for both jobs and compares the SHA-256 of every staged ISO
    to that proof before signing; a missing variant or mismatch prevents signing and draft upload. The independent job summary
    records the digests. `scripts/release compare` can repeat the comparison against the published signed manifest.
    The two runners share the CI provider and build inputs; independence is of execution, not a separate trust provider.
  - No JSON manifest, not even a reduced one: `SHA256SUMS` has the hashes, the names have variant and version, and minisign's
    signed trusted comment has product, version, channel and commit, which is what the rebuild (09 T09.9) and the USB writer
    (D11.2) need. A `valid_until` would have to be signed anew all the time for files that do not change.
  - The script refuses an ISO by what it boots: the UKI is read from the one ESP that the El Torito entry and
    the partition table must both lead to, and its command line must be the
    recipe's (no `os.test=1`, T09.11), its `os-release` of this version, variant, channel and commit.
    The commit is `BUILD_ID`, which the build takes from git (`-dirty` after it for a changed tree, `unknown` without git):
    the time of the commit does not tell two commits of one second apart. It is read in the UKI and in the root filesystem
    inside it, since a new UKI can be made around an older root, and in the SBOM.
    There is no flag that lets a test image through: the test makes release images of CI's root filesystems instead.
  - The upload is a draft: a person looks at it, and the rebuild can compare it, before anybody can download it.
  - Nothing goes to GitHub Pages: the files are on the release, and `gh-pages` belongs to the reports of CI (`vm.yml`).
  - The limit is confirmed: each file under 2 GiB, 1000 files per release, no limit on the total or the traffic (GitHub's
    documentation, "About releases", read on 2026-12-28).
  - Not there: the separate reproducibility report asset
    (T09.9 records comparison evidence in the runner's summary), and the `.apk`
    files of the locks (02 D02.6 wants them kept per release: they are needed once the mirror drops a version).
- Why. `apk`'s own repository format and signature check already solve "serve signed packages, verify them on the client" for the
  installed system (09 D09.13/D09.14); building a second bespoke manifest format on top, as the old design did, duplicated work
  that only made sense when there was an A/B floor to publish.
- Rejected: keeping the old manifest for the installed system "just in case" (09 D09.14 already rejects this); hosting the apk
  repo anywhere other than plain static files (no need for a dynamic server; Alpine's own mirrors are static too).

### History (superseded by the rewrite above for the installed system; still describes the ISO's own release hosting)
- Release artifacts per version, uploaded by the release workflow:
  `<id>-<variant>-<version>.efi`, `.iso`, pack images `<pack>-<id8>.sqfs` (area 2, X2), `SHA256SUMS`,
  `SHA256SUMS.minisig`, `sbom.json`, `sources.txt`, and the reproducibility report (D10.4).
  GitHub Releases limits an asset to 2 GiB (confirmed, see above): our files
  are far smaller (20-250 MB).
- Manifest `manifest/<channel>.json` (`stable.json`, `beta.json`), served by GitHub Pages at
  `https://<org>.github.io/<repo>/updates/`, signed detached with minisign (key and rotation in
  area 9; two public keys embedded in the image so one can be rotated). Format, field names and the
  file name itself are owned by 09 (D09.6, T09.1, 00-conflicts C8); this area only supplies the `urls`
  values (the GitHub release asset first, then mirrors, D11.5 policy below) and hosts the file. `revoked`
  lists version strings a client must refuse to boot-mark good or to install (a bad release is revoked
  and `rollback` is offered); `valid_until` stops an attacker replaying an old manifest (freeze attack).
- CDN: not needed at start. GitHub's asset URLs redirect to its CDN; rate limits for unauthenticated
  downloads exist and are not documented as a hard number we can rely on (estimate). If limits
  bite, add a second URL on a static object store (Cloudflare R2 or any S3-compatible bucket,
  no egress fee) written by the release workflow. The client treats all hosts as untrusted: only
  the signature matters.
- Mirror policy: anyone may mirror the ISO and the artifacts; a mirror is listed in
  `mirrors.json` (in the repo) after a PR that shows it serves byte-identical files (a CI job
  fetches and hashes); a mirror that fails the check twice is removed. Clients never need a
  mirror to be honest.
- Alpine packages: the image's `apk` mirror is Alpine's (`ALPINE_MIRROR`); for reproducible rebuilds
  we keep `recipe.lock` and, when Alpine drops an old build from its archive, a mirror of the
  exact `.apk` files on our object store (estimate of need; T11.5).
- Delta updates: no in v1.0 (full UKI 20-30 MB). Rejected: a custom update server (cost and
  attack surface); self-signed per-file keys; TUF in v1.0 (revisit; the manifest design is a
  small subset of it: expiry, versions, revocation).

### D11.6 Website and docs
- Static site in the main repo's `site/`, built by the release workflow and published on GitHub
  Pages: landing (what/why, the three measured numbers, download button, 30-second install
  gif), Download (variants, checksums, signature), Docs, Hardware (`docs/hardware.md`), Security
  (reporting, signing keys), Telemetry (schema, retention), Blog (release notes only).
- Docs tool: **mdBook** (Rust, one binary, an Alpine package exists to verify, Markdown in git,
  built offline). The docs ship in the image as plain Markdown under `/usr/share/doc/PRODUCT_ID/`
  (size to measure, estimate < 1 MB) so they are readable offline by the user or the agent;
  HTML only on the site. Rejected: Docusaurus/Next (Node toolchain in CI and for contributors);
  a wiki (no review).
- What goes where:
  | Content | Home |
  |---|---|
  | Command reference (`ao`, `update`, `vw`, `installer`) | **man pages**, section 1 and 8; generated from the CLIs (`clap_mangen` for Rust, `scdoc` for shell tools); also on the site |
  | File formats (`.view`, `.cmd`, `.cat`, `recipe.conf`) | man section 5 (`vw-view(5)`, ...) plus the grammar cards |
  | Guides, concepts, how-tos, troubleshooting, the design | mdBook docs |
  | Release notes, upgrade notes | GitHub Releases + `CHANGELOG.md` |
  | Hardware support | `docs/hardware.md` |
- The `man` and `tldr`-style pages are part of the image budget (D10.8): `mandoc` (small) not `man-db`.
- Every command has `--help` of at most 25 lines; docs never duplicate it, they link.
- Rejected: docs only on the site (offline users and the agent need them locally).

### D11.7 Governance (and project hygiene files)
- Maintainers: the founder as lead maintainer; a `MAINTAINERS.md` with scopes; add a maintainer
  after 5 merged non-trivial PRs and unanimous current maintainers. Decisions: lazy consensus in issues
  and PRs; larger changes as a short ADR in `docs/adr/` (this Phase 0 design is ADR-0). No
  foundation in v1.0.
- `SECURITY.md`: private reporting via GitHub Security Advisories, 90-day disclosure, supported
  versions per D01.8. `CODE_OF_CONDUCT.md`: Contributor Covenant 2.1 (link above), enforcement
  contact an organisation alias (not a person's mail).
- Rejected: a steering committee before there are contributors.

### D11.8 Contributing: DCO, not a CLA
- Decision. Developer Certificate of Origin (https://developercertificate.org/): contributors add
  `Signed-off-by:` (`git commit -s`); a GitHub App or workflow (`dco`) checks it. Apache-2.0 inbound = outbound.
- Why. Lowest friction for a developer audience; no legal entity or signature tool needed; the
  Linux kernel and many Apache-licensed projects use it. A CLA is needed only if we plan to
  relicense or take dual-license contributions; we do not. Rejected: CLA (friction, needs a legal
  owner of the copyright).
- Files: `CONTRIBUTING.md` (build with `./build.sh`, test with `test/vm`, a PR needs a task id and a
  Done-check result), PR template, issue templates in `.github/ISSUE_TEMPLATE/`:
  | Template | Fields |
  |---|---|
  | `bug.yml` | variant, version (`rang --version`), medium (live/installed), steps, expected, `rang bugreport` output (a local tarball of logs; the user reviews before attaching) |
  | `feature.yml` | problem, who for, alternative, willing to implement |
  | `hardware-report.yml` | model, variant, version, checklist of the smoke list (Wi-Fi, suspend, audio, Bluetooth, display, LUKS), the block printed by `rang hardware report` (D10.7), result: works / partial / broken |
  | `view-submission.yml` | gallery view name, what it does, `vw check` output |
  | config | security issues -> private advisory link, questions -> Discussions |
- Labels: `area/1..11`, `hardware`, `good-first-issue`, `needs-repro`. Enabled: GitHub Discussions.
- Code rules: `cargo fmt` + `clippy -D warnings`, `shellcheck`, SPDX headers, English only,
  no personal data (R.2 guard).

### D11.9 Opt-in telemetry backend (minimal, self-hostable)
- Decided 2026-12-24 (ruling 1.23, QV15 b): `telemetryd` (T11.10) moves to the v1.1 backlog; it does
  not ship in v1.0. In v1.0, `rang bug` (T11.16) opens a prefilled GitHub issue instead; Q11.3
  (telemetry operator) is moot until v1.1. The description below is the v1.1 design.
- Client: `os-telemetry`, a small Rust binary run weekly (cron) and from the crash hook; it
  builds the payload from the local counters and the schema `telemetry/schema.json` (owned by area 9, X12; policy in D01.9),
  prints it with `--dry-run`, sends it over HTTPS with a `User-Agent` of `PRODUCT_ID/<version>` only.
- Server: `telemetryd`, one static Rust binary (`axum` + SQLite), image `ghcr.io/<org>/telemetryd`,
  config by environment, an OpenRC/Docker service. Endpoints: `POST /v1/report` (<= 8 KB JSON, schema
  validated, unknown field -> 422, source IP never stored, `X-Forwarded-For` ignored for storage),
  `POST /v1/forget` (install id -> delete rows), `GET /healthz`, `GET /v1/stats.json` (aggregates).
  Rate limit per IP in memory (not persisted). Retention job (daily): events 90 days, crashes 180 days
  (D01.9), then aggregates stay. Backup: the SQLite file, encrypted, optional.
- Data flow:
  ```
  laptop: counters + crash hook -> payload (schema-checked) -> HTTPS POST
    -> reverse proxy (TLS, no access log of IPs) -> telemetryd -> SQLite (events, crashes)
    -> daily job -> aggregates (per version/variant/week) -> stats.json -> public page on the site
  user: telemetry forget -> POST /v1/forget -> rows deleted, id rotated
  ```
- Hosting: a small VPS or a container host paid by the project; the code and deployment recipe are in
  the repo (`telemetry/`), so anyone can run their own and point `telemetry.url` at it (also the
  route for organisations that want private instances).
- Why. Rust (already the toolchain), SQLite (no ops), no third-party analytics. Rejected: Plausible/
  Matomo/Sentry (heavier, IP and user-agent handling we do not control); a serverless function with a
  managed DB (lock-in, harder to self-host); GitHub issues as the channel (no aggregates).
- The legal text (privacy notice) on the site lists: what, why, retention, deletion, the operator,
  a contact alias; reviewed before the first public release.

### D11.10 A machine from the `/etc` repository of another one (T11.19, X22)
- Decided 2026-12-28. `installer run --from <bundle | directory | https address>`; on the medium `rang rebuild`
  is the same command, on an installed system it only says where it runs. The installer goes its usual way;
  what differs is the source of the packages' names, and that at the point where `/etc` becomes a repository
  the one that came is laid over it instead. Reading the repository and writing `/etc` is in
  `cli/src/rebuild.rs`, what goes around it in `overlay/usr/sbin/installer` (`from_*`), the options in its header.
- **Git is not on the medium.** It is installed with `apk --root` into a directory in memory (20 MiB) with
  `rang`, and `rang rebuild look` runs there in a chroot. Rejected: git in the image (the UKI has its limit, and
  nothing else needs it), and installing it into the running medium (it would exchange libraries under it).
  The fetch runs as `nobody`, checks every object, takes `refs/heads/main` (of a bundle without it, `HEAD`: that is
  what `ao-priv etc-bundle` writes), and only the objects are handed on. No ssh address: there is no ssh and
  no key on the medium; a bundle on a stick does the same.
- **How far the repository is trusted: not before the person has said yes, and wholly after.** Whoever can write to it
  decides who is root on the new machine, by a rule of doas, a service, a script, a key of apk. No check can take
  that away, so none claims to. In this order, all before the disk is touched:
  1. What is refused whatever the person says: another kind of entry than a file, a program or a link (submodules; git
     knows no devices and no setuid), a name with `..`, `.git` or control characters, more than 16 MiB in a file,
     64 MiB or 20 000 files in all; a link where the installation writes; a directory in place of a file that this
     machine has of its own, or a file in place of a directory (git would make room for it when the disk is erased already); no `/etc` of this system (its world,
     lock, accounts, `os-greetd`, `priv.policy`); an account whose password field is not `x`, two accounts with one number; a world that is
     not the lock's. **A secret in any commit** (the files of X22, a token, a private key: the look of `rang remote
     push`, D09.17) is refused too, by name: who could read the repository has it already.
  2. What is shown: address, commit, date, subject; the files changed since the first commit, by the repository's own
     word; every file, by name, that a fresh installation does not have, and every link that leads elsewhere. Last, where
     no long list pushes it off the screen: what is new, against a fresh installation, among the accounts that can log
     in or are root, the members of groups, the rules of doas, the lines of `inittab` and of root's crontab, the numbers
     containers may use (`subuid`), the services that start, the package sources and keys, and `priv.policy`; and files in
     directories whose files root runs by themselves (`local.d`, `periodic`, `dispatcher.d` and so on).
     - Fresh is data: `cli/data/fresh/` has the names of all files of a fresh `/etc` (without the desktop, and without the keys of apk, which are compared by content), its accounts, groups,
       `inittab` and crontab. `test/rebuild.sh` fails when an installation has more, and says what to add.
     - Whole lines are compared, and only a line whose first character is `#` is a comment. A group goes by its number, over
       its line and the own group of each account. What two programs could read in two ways is refused: a name or a number
       that is there twice, a number with a sign or a leading zero, a link in place of a directory of `/etc` or of a file that
       the review reads.
     - What is looked at is what is written: `.git/info/attributes` takes away what a `.gitattributes` says (`ident`, `eol`,
       filters, `working-tree-encoding`), and `rang rebuild lay` compares each file on the disk with its blob.
     - **Not compared: what is IN scripts and settings** (`init.d`, `conf.d`, `profile`, `pam.d`, `udev`, `sshd_config` and all
       others). Before the packages are there nothing says what is usual in them, and each of them can make somebody
       root. The review says so in the same place, and never that all is as in a fresh installation. After the packages are
       in, and before the first start, the installer names every file that differs: that list needs nobody's word.
       Rejected: sums of all fresh files in `rang`, which would be out of date with every update of a package.
  3. The yes is for that commit: typed at the terminal, or `from_commit` with the whole id. A branch that moved in
     between is refused. **Before it nothing of the repository is used, only read**: its keys and its sources of packages
     go to `apk`, which runs as root, after the yes. So a lock that is partly gone from the mirror is named after the
     yes, and still before the disk is touched.
- **Packages** are pinned by the checksum in the lock, not only by version, and checked with the keys of the medium
  and those pinned in `rang` for a vendor. A key only the repository brings is a refusal, with `from_keys = "yes"`
  as the way on: with it, whoever has its other half can install anything. Alpine's mirror keeps only
  the newest version of a branch, so a lock is often partly gone after some weeks: then the packages are
  named and nothing is installed. `from_packages = "newest"` installs the same world in the versions of today,
  and the output and the commit say that `world.lock` is NOT the same. That is claimed only when the two files are equal,
  byte by byte. The dated snapshots (T09.14) make the exact install possible for longer once T11.18 publishes them:
  they are then one more source, and nothing here changes. Firmware this machine needs and the other did not have is
  added, and said. What the installer itself needs and the other machine had removed is installed and taken out again.
  Their files stay in apk's cache for `rang rollback`, and a disk without the room for them is refused before it is touched, as in
  any installation (T05.12). The generations of the other machine are in the history too; those with other packages need the network.
  Without `efibootmgr` among its packages the firmware gets no entry of its own (T02.7), and the fallback path starts the disk.
- **This machine's own**: the `local` rules of `cli/data/backup.rules` (one list, for a restore and for this) and the
  host name, which has to be given. Whether there is a desktop is in its world: the answer `desktop` (T08.22) is refused beside `from`. The serial console is by the answers; keyboard and time zone are the repository's
  unless given. **The kernel's command line is the one the installer of this medium writes**, whole, as in any installation:
  nothing of `/etc/kernel/cmdline` in the repository is taken, neither words the other machine had added nor fewer
  hardening words of an older release (T09.5). The old one stays in the history (`git -C /etc show <commit>:kernel/cmdline`),
  as do further lines of its `fstab`.
- **Every other file of `/etc` is as in the repository, also where this medium has a newer one.** An `/etc` from before
  `sysctl.d/60-hardening.conf` (T09.5) gives a machine without that file; the installer names it under "not in the repository,
  removed". Rejected: files of the medium on top, which would make it another `/etc` than the one asked for. The same
  question is open for a machine that is only updated, and has to get one answer for both.
- **Accounts** keep their numbers: `passwd` and `group` are there before the packages, whose scripts then find them.
  The repository has no password. The person gives one, for the account the login is for; every other account is
  locked, root as always. To be typed or brought: that password, the passphrase, Wi-Fi (the medium's is carried over),
  the vault's key (`rang vault import`), the home (`rang backup`).
- **git keeps no modes and owners.** A file a package brings keeps those of the package; one that only the
  repository has is `root`'s with mode 644, and the installer names these, so that the person closes what was closed.
  A file that the repository's `.gitignore` names is in no commit: it stays as this installation has it, and is named.
  Rejected: 600 for them all, which breaks what services and programs of the user read, without a word.
- **The login of a private address** is typed at git's own prompt, or is in a file (`from_login_file`) that a
  credential helper reads: it is in no argument, environment, log or file of the new disk. It goes to that one server;
  a redirect is not followed. An address with a login in it is refused and not repeated.
- The history comes along, with one commit on top for what is this machine's own, so that `rang remote push system`
  can go on with the same remote.
- `--background` (the wizard) does not take `--from`: a view for it is not part of T11.19.

## Interfaces
- Area 1: telemetry fields and retention (D01.9), channels (D01.8), license files (D01.7). Unaffected.
- Area 2 (redesigned): media layout (ESP, one UKI, D02.9), no hwpack and no A/B slot write; `installer run` now drives a classic
  apk-based install (D11.1 step 7) and `update apply` is `apk upgrade` (D11.4), not a slot write.
- Area 3: networking CLI the network step drives (`nmcli`, `ip`), firmware selection for the install (now per-vendor apk packages,
  02 R02.7/X21.4, not a pack group).
- Area 4 (redesigned): disk plan, LUKS2 + ext4 **root** creation (D04.12), `/etc` git seed (D04.14) instead of `/data` first-run
  creation with a recipe clone; `installer plan` output is theirs.
- Area 6: Claude login flow unaffected; installer-guide agent profile runs from the live medium (unaffected, X21.1); model
  catalogue and RAM sizing unaffected. Claude Code itself is now `apk`-installed into the target (D11.1 step 5, X21.6), not a pack.
- Area 7: `vw run --until`, toggle/form widgets, TUI behaviour; installer views are shipped files. Unaffected.
- Area 8: tty1 autologin into `installer` on the live image; tmux integration. Unaffected.
- Area 9 (redesigned): minisign keys for the ISO only now (D11.5); the apk repository key (09 D09.13) for ongoing updates;
  Secure Boot enrolment in the installer plus writing `secureboot.conf` (09 D09.15, T09.13) are both the installer's job.
- Area 10: unattended install in tests (now exercising the classic-install path, not an image copy); release gate consumes the
  ISO's reproducibility/SBOM build, not a per-machine manifest; hardware report template unaffected.

## Risks
- R11.1 Installer erases the wrong disk. Likelihood low, impact very high. Mitigation: hide the live media, typed disk name, argv shown, tests with decoy disks (T11.3). Unaffected (arguably higher stakes now: the target disk also becomes the running system immediately via apk, not a reviewable image copy).
- R11.2 Hybrid ISO fails on real firmware (certain in part until F136: it had no partition table). Likelihood medium, impact high. Mitigation: T11.2 on the reference laptop and 2 others before beta; documented Rufus DD mode. Unaffected (the live/installer ISO itself is unchanged, X21.1).
- R11.3 Wi-Fi fails at install on some chipsets (firmware missing in the live pack). Likelihood medium, impact high. Mitigation: live media carries the full firmware set (area 3; "live pack" wording kept loosely since the live medium was never actually split into packs, 02 D02.4 note); tethering via USB Ethernet documented. Unaffected otherwise.
- R11.4 Superseded in part by ruling 1.24: "block updates" no longer means "no new signed manifest" (there is none to fetch, D11.4) but "no `apk update`/`apk upgrade` against our repo or Alpine's mirror"; likelihood and mitigation (a mirror, no hard dependency to boot) are otherwise unchanged. The ISO half (GitHub Releases rate limits for downloading the installer) is unaffected.
- R11.5 Narrowed by ruling 1.24: now about the **ISO's** minisign key (D11.5) and the **apk repo** key (09 D09.13) separately — two keys where there used to be one manifest key doing this job; loss/leak of either is still low-likelihood/very-high-impact, mitigated by 09's rotation/revocation (D09.3 extended to D09.13).
- R11.6 Contributors expect a CLA/foundation. Likelihood low, impact low. Mitigation: ADR explaining DCO. Unaffected.
- R11.7 A password lands on an argv (`ps`). Likelihood medium, impact medium. Mitigation: helper CLIs read secrets from stdin; lint rule in `vw lint --policy` for known secret-taking commands. Unaffected.
- R11.8 (new, ruling 1.24) The classic install's `apk add --root` step partially fails partway through (network drop, disk full) with the target root already partition-formatted and partly populated. Likelihood medium, impact high (a half-installed, unbootable disk). Mitigation: T11.15's existing partial-install detection (unaffected by this redesign, still applicable) now also covers "partitions exist, `/etc` git has no commit yet" as a partial-install signature; `installer run` retries `apk add --root` idempotently (apk itself tolerates a resumed root install).

## Open questions
- Q11.1 Decided 2026-12-24 (ruling 1.23): DCO. Unaffected.
- Q11.2 Decided 2026-12-24 (ruling 1.23): allow skipping the network step, with a warning. Unaffected.
- Q11.4 (new, ruling 1.24): should the installer ISO carry a cached copy of the base `apk` package set (alpine-base, linux-lts,
  mkinitfs, cryptsetup, e2fsprogs, systemd-boot, secureboot-hook, `${PRODUCT_ID}-base`), so steps 2-4/7 work fully offline, or
  require network for the classic install the same way it already does for steps 5-6? Options: (a) no cache, network required for
  install (simplest, matches "network at install time" ruling 1.18's spirit, but blocks a fully offline install the old RAM-root
  image copy allowed); (b) cache the base set (measured 2026-12-24: ~1.0-1.2 GiB uncompressed before firmware trimming, 02 R02.7/
  T02.16 narrows this) on the ISO as a local apk repository the installer points at first, falling back to network for anything
  not cached. Recommendation: (a) for v1.0 (ruling 1.18 already commits to requiring network at install time; a local repo cache
  adds real ISO size, T02.16's firmware trim work should land first so the cached-set size is known before deciding); revisit once
  T02.16 has a number.
- Q11.3 Decided 2026-12-24 (ruling 1.23): project-owned VPS; moot until v1.1 since QV15 (b) defers `telemetryd` (D11.9).

## Tasks
- T11.1 Installer CLI skeleton `installer {next,step,plan,run,net-state,help,get,set}` with `--answers`. Depends: T04.12, T02.15 (plan change P1, 2026-12-24). Done-check: `installer run --answers test.toml` does a classic install onto a blank qcow2 in the VM (partition, LUKS2+ext4, `apk add --root`, D11.1) and the next boot reaches a login prompt from the disk (`test/vm`), with `findmnt /` showing the `PRODUCT_ID-root` LUKS mapping and `findmnt /boot/efi` the ESP from the generated `/etc/fstab`, across a reboot (R19); `installer plan --disk X --dry-run` prints the erase list and changes nothing (`lsblk` identical before/after). Out of scope: views. **Updated by ruling 1.24**: "installs `core-vm` ... image copy" replaced by the classic apk-based install; no more "`OS-READY` from the disk" marker assumption carried over unexamined (03/08 own what the installed system's own readiness marker is, if any).
- T11.2 Real-hardware ISO boot (USB). Depends: a `core-hw` ISO. Done-check: photo/log of `OS-READY` from a USB stick on the reference laptop and two other models; results in `docs/hardware.md`. Unaffected (the live/installer medium itself, X21.1).
- T11.3 Installer views (7 steps) and wrapper, with `vw run --until`. Depends: T07.3, T11.1. Done-check: `vw check /usr/share/PRODUCT_ID/installer/*.view` exits 0; tmux-driven test goes through all 7 steps with an answers file; a decoy disk is untouched; typing a wrong disk name refuses. Unaffected in shape; step 7's view now drives the classic-install CLI (D11.1).
- T11.4 Agent guidance profile in the installer (F1 pane). Depends: T11.3, area 6. Done-check: with a stub agent the pane runs `lsblk` but `installer run` is refused by the profile. Unaffected (runs from the live medium, X21.1).
- T11.5 Release workflow for the **ISO**: artifacts, `SHA256SUMS`, minisign signatures, Pages publish, 2 GiB limit check. Depends: area 9 key, T10.1. Done-check: a dry-run on a tag in a test org publishes the ISO release artifacts; `minisign -V` verifies `SHA256SUMS.minisig`; tampering one byte fails verification. **Narrowed by ruling 1.24/X21.5**: "manifest per channel" and "`rang update check`" dropped from the done-check (D11.5 rewrite; that check moves to T11.17).
- T11.6 Retired (ruling 1.24/X21.5): `rang update check|apply|status|rollback` against a signed manifest and A/B slots. Superseded by T11.17 (`apk`-based update) and 09 D09.14 (no `rollback` command: no slot to roll back to).
- T11.7 `usb.sh` / `rang usb write` with verification. Depends: a signed ISO, T03.10 (dispatcher skeleton). Done-check: write to a loop file and a real stick, `cmp` of the first 64 MiB, refuses a mounted disk (test with a loop device mounted); shellcheck clean. Unaffected (the ISO is still `dd`-able the same way, X21.1).
- T11.8 Repo hygiene: `CONTRIBUTING.md`, templates, DCO check, CoC, SECURITY, MAINTAINERS. Depends: org exists. Done-check: a test PR without sign-off fails the `dco` check; issue forms render in the repo.
- T11.9 First-run view and `rang first-run`. Depends: T01.5, T06.1, T07.3, T03.10 (dispatcher skeleton). Done-check: scripted run reaches the end in <= 8 screens; telemetry stays off when Enter is pressed at each screen (`rang telemetry status` prints `off`).
- T11.10 `telemetryd` and client. Moved to the v1.1 backlog (decided 2026-12-24, ruling 1.23, QV15 b; see D11.9); not in the v1.0 milestone set. Depends: T09.10 (schema file, X12). Done-check: in docker, a valid payload is stored; a payload with an extra field gets 422; `forget` removes rows; the stored DB contains no IP (grep of the SQLite dump for the test client's address returns nothing); `--dry-run` prints exactly what a real send transmits (captured and diffed).
- T11.11 Site and docs: mdBook, landing, man page generation. Depends: T11.5. Done-check: `mdbook build` exit 0 in CI; Pages publishes; `man -l` renders pages for `vw` and `Rang OS`; docs in the image < 1 MB (`du -sk`).
- T11.12 Privacy guard (from old plan R.2): a check and pre-commit hook failing on personal paths, e-mail addresses, tokens or host names in tracked files. Depends: none (R.1 done). Done-check: `scripts/privacy-check` exits 0 on the tree and exit 1 on a planted sample for each class. Out of scope: history rewriting.
- T11.13 Release procedure for a milestone tag (from old plan 5.3): README with build and boot instructions, tag, fresh-clone build. Depends: T10.10, T01.1, T01.6. Done-check: `git tag` shows the tag; a fresh clone builds with `./build.sh all` and passes `test/boot.sh`. Out of scope: signed manifests (T11.5). Unaffected (still the live/installer ISO build, 1.29).
- T11.14 Retired (ruling 1.24/X21.5): revoked-hash queueing from a per-machine update manifest. There is no such manifest for the installed system any more (09 D09.14). `rang sb revoke <hash>` itself (09 D09.4) is unaffected and still exists as a manual/triggered command; only the "detect it from `rang update check`'s manifest" automation is retired.
- T11.15 Partial-install detection in `installer plan` (R11.8, renumbered from R12). Depends: T11.1. Done-check: a QEMU disk left with only `PRODUCT_ID-esp` (no `PRODUCT_ID-root`, renamed per 04 D04.12, or with `/etc` git having no commit) from an interrupted `installer run` is detected by the next `installer plan --disk D`, which reports "partial install found" and offers wipe-and-restart explicitly, refusing to continue in the half-finished state without that confirmation; a clean disk is unaffected. Out of scope: data recovery from the partial state. **Updated partition name and detection signature per R11.8/04 D04.12/D04.14.**
- T11.20 (new 2026-12-25, finding F61) Firmware picker in the installer: detect the machine, install its `linux-firmware-<vendor>` packages (F61, X21.4). Milestone M3. Depends: T11.1, T02.16. Done-check: in QEMU with a described machine (a fixture of PCI and USB ids and of the firmware names its modules ask for), `installer plan` prints the firmware packages it picked and why, and the installed disk has exactly those packages and no `linux-firmware-none`; with an empty description the pick is empty and `installer plan` says so; a device the map does not know is reported by name and never silently dropped; for each machine set of T02.16 the pick equals the recorded set and stays under T02.16's bound; processor microcode is picked for the detected vendor. Out of scope: firmware not packaged in the pinned branch; a full hardware database; drivers (kernel modules) themselves (D02 module list).
- T11.16 `rang bug`: a prefilled GitHub issue with `rang hw report` output after user review. Added 2026-12-24 (ruling 1.23, QV15 b; see D11.9) as the v1.0 stand-in for the v1.1 `telemetryd`/T11.10. Milestone M5. Depends: T03.10 (dispatcher skeleton), T03.8 (reference-laptop report). Done-check: `rang bug` builds a GitHub issue body from the current `rang hw report` output, shows it to the user for review and edit before anything is sent, and only opens the issue (browser or `gh issue create`) after an explicit confirm; declining leaves no network call made. Out of scope: any telemetry backend (T11.10). Unaffected by 1.24-1.29.
- T11.17 (new, replaces T11.6) `rang update check|apply|status` as an `apk` wrapper against the two repositories (D11.4, 09 D09.13/D09.14). Depends: T11.5 (ISO unaffected), 09 T09.12 (project repo), T03.10 (dispatcher skeleton). Done-check: on an installed VM, `rang update check` reports a package available in a seeded project-repo branch without installing it (matches `apk upgrade --simulate`); `rang update apply` installs it and `apk info -e` confirms; pointing `/etc/apk/repositories` at a repo with a tampered index makes both commands fail with a signature error, not a silent install. Out of scope: `rollback` (retired, 09 R09.10).
- T11.18 (new) Project apk repository publishing workflow (D11.5 #2): builds and signs the repo (09 T09.12's key) for `stable` and `beta` branches on every merge to the packaging tree, publishes as static files. Depends: 09 T09.12. Done-check: CI publishes a test package to a test `beta` branch; a VM with `/etc/apk/repositories` pointed at it installs the package via `apk add`; the same VM pointed at `stable` does not see it.
- T11.19 `rang rebuild`: install a new machine from an `/etc` repository (new 2026-12-25, ruling 1.32, X22). Depends: T11.1, T05.11, T09.14. Done-check: `installer run --from <bundle or git url>` on a blank qcow2 reproduces a machine installed and changed earlier: the same `world.lock`, the same `/etc` tree except the machine-local files of X22 (hostname asked, new UUIDs, new SSH host keys), `rang diff` clean on first boot; the source repository contains no secret (checked). Out of scope: user data (rang backup), dotfiles.
- T11.21 (new 2026-12-26, finding F84) The installed system has the network of the live medium: NetworkManager with iwd, the joined Wi-Fi carried over. Depends: T03.9, T11.20. Done-check: see `plan/tasks.md`.
