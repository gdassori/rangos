# 10. Quality

Re-designed 2026-12-24 after rulings 1.24-1.29.

## Scope
How we know the OS works: the test harness and its evolution, the matrix, CI, build caching,
reproducibility checks, release gating, fuzzing, the hardware lab, and performance budgets
as tests. Left to others: what is tested inside each area (their Done-checks), image
reproducibility mechanics (2), signing (9), installer (11), telemetry (1, 11).

## Binding inputs
- D3: QEMU + OVMF in an `alpine:3.25` container with `--device /dev/kvm`; `test/boot.sh`,
  `test/run.sh "<cmd>"`; boot marker `OS-READY`.
- Measured today: boot to `OS-READY` 1.4-1.6 s (efi and iso), 123 MB used, efi 20.6 MB,
  iso 25 MB (design.md D1/D3). `test/run.sh` boots a fresh VM per call (design.md D3). These
  numbers describe the **live medium** (X21.1), unchanged by ruling 1.24; they are not the
  installed system's boot time (new budget below, D10.8).
- Variants (D01.5): `core-hw`, `desktop`, `core-vm`; media: efi, iso, installed.
- "x86_64 laptops" (ruling): real hardware must be tested, not only VMs.
- Diary F9: killing the `vm` client leaves QEMU running (6 h incident).
- 1.24 (X21.2): the installed system is a classic Alpine disk install (ESP + LUKS2 ext4
  root, `/home` on it). Testing it now means booting the **installer's own output** from a
  virtual disk, not booting a copy of the RAM-root UKI: `test/qemu.py` as it stands today
  boots an `.efi` file as a FAT-formatted ESP or an `.iso`, with no mode for a disk image
  holding an installed, LUKS2-encrypted root (`grep -n drive test/qemu.py`, 2026-12-24: no
  `qcow2`/raw-disk boot path exists yet). This file's D10.1/D10.2/D10.8 add that mode.
- Diary F15 (ownership audit lesson, carried forward unchanged by ruling 1.24): no file
  outside `/home` is owned by a non-root user. This still matters on a classic install —
  arguably more, since `/etc`, `/var` and the apk database are now permanently on disk
  instead of being rebuilt from a trusted recipe every boot — so the audit stays a release
  gate (D10.6) and a smoke-suite check (D10.2), not just a one-off fix.

## Evidence base
- Harness size 2026-12-24: `wc -l test/*` = 10 + 21 + 2 + 139 + 8 lines (`boot.sh`, `common.sh`,
  `Dockerfile`, `qemu.py`, `run.sh`); everything goes through one Python driver (`qemu.py`).
- Spike 1 (KVM on GitHub runners): see the log in the report; summary in D10.3.
- Spike 3: `build.sh views` failed on a stale `alpine:3.25` image with `Error relocating
  librustc_driver...: symbol not found`, and passed after `apk upgrade`: CI must not trust
  a cached base image (D10.4).

## Decisions

### D10.1 Harness evolution
Today each `test/run.sh` call boots a VM (about 1.5 s plus container start). Plan in 3 steps,
each independent:
1. **Persistent VM session.** `test/vm start <image> [--disk d.qcow2]` boots once and leaves
   QEMU running under a named container (`PRODUCT_ID-test-<pid>`) with a control socket;
   `test/vm run "<cmd>"` reuses it over the serial console (framed with a random sentinel:
   `cmd; echo "SENT-<id>-$?"`), `test/vm stop` kills it. A trap on EXIT/INT/TERM runs
   `docker kill` and `--init` is passed (closes F9). `test/run.sh` keeps its current meaning
   (fresh VM) for isolation; `test/vm` is for suites that run 20+ commands.
2. **Faster run.sh.** (a) Build the harness image once and reuse it (already), (b) pass
   `-kernel`/`-initrd` direct boot for non-boot tests instead of OVMF + UKI (skips firmware,
   estimate -0.6 s; T10.2 measures), (c) `-snapshot` with a prebuilt qcow2 for installed
   tests, (d) `-nodefaults -display none`, 1 vCPU unless the test needs more.
   **New, ruling 1.24/X21.2 (this item was a forward-looking placeholder before; it is now
   load-bearing):** `test/qemu.py` gains a third boot mode, `qemu.py boot --disk <img.qcow2>`
   (today's code boots only an `.efi`-as-FAT-ESP or an `.iso`, per the Evidence base check
   above), which attaches the image as a virtio-blk disk with an OVMF ESP, boots via
   systemd-boot (X21.2) rather than a UKI, and types the test LUKS2 passphrase (a fixed,
   documented test-only value) at the `cryptsetup` prompt that `mkinitfs`'s initramfs raises
   on the serial console before `switch_root`. The qcow2 is produced once per test run by a
   full installer pass (D11.1, area 11) and reused with `-snapshot` for every later boot in
   that run, so repeated "boot the installed system" tests do not re-run the installer.
3. **Interactive capture for TUI tests.** Serial is a bad TUI channel. Two modes:
   (i) inside the guest run the TUI under `tmux` and drive it with `tmux send-keys` and
   `tmux capture-pane -p` through the serial shell: text assertions, no pixels; this is the
   default for views and the installer (D11.1). (ii) For graphical tests (desktop) QEMU's
   QMP socket: `screendump` for pixels and `send-key`/`input-send-event` for input; the
   assertion is a golden text from `grim` + OCR-free checks (window exists via `swaymsg -t get_tree`)
   and an optional image diff with tolerance. (The Python helper `test/tui.py` for (i) is
   gone since F155: the tests that came after it have the same in shell, in the guest.)
- Why. Fast, text-first tests are the ones that get written. Rejected: expect-only (brittle
  on full-screen apps); VNC scraping (slow, heavy).
- Reproducing: `test/vm` is also the developer's local entry (`./vm` at repo root already exists).

### D10.2 Test matrix
Axes: variant (core-hw, desktop, core-vm) x target (QEMU, reference laptop, community hardware)
x medium (efi file, iso, installed). Not every cell is meaningful; the table is the contract.
| Variant | QEMU efi | QEMU iso (live) | QEMU installed | Reference laptop iso | Reference laptop installed | Community |
|---|---|---|---|---|---|---|
| core-vm | every PR | every PR | nightly | n/a | n/a | n/a |
| core-hw | every PR (linux-lts) | nightly | nightly (install -> reboot -> tests) | each release candidate | each release candidate | per report |
| desktop | nightly (boot + sway up) | nightly | weekly | each release candidate | each release candidate | per report |
- What runs (F159, 2026-12-28): the table says when a cell is meant to run. CI runs the "every PR"
  cells, on every push (`test/matrix-test.sh`). No workflow has a schedule, so the nightly and weekly
  cells run only when somebody starts them: two of them can be (`core-hw` and `desktop` iso,
  `test/matrix run --nightly`), the others are `pending` in `test/matrix.toml`, each with its reason and
  the tests that cover a part of it on every push.
- "Every PR" cells must finish in 10 minutes total (budget, D10.3). Installed means the full
  installer run (D11.1) against a blank qcow2 with OVMF (D10.1's new `--disk` boot mode), then
  reboot and the same smoke tests, with and without LUKS2 and with and without Secure Boot
  (OVMF keys enrolled by the test). "Reboot" on the installed cells now means a real
  `switch_root` boot from the LUKS2-unlocked ext4 root (X21.2), not a fresh RAM-root boot of
  the same UKI (ruling 1.24 removed that distinction: there is only one boot path once
  installed).
- Smoke suite (all cells, superseded items marked): reaches `OS-READY`; network up from the
  live image (Ethernet via QEMU user net; Wi-Fi via `mac80211_hwsim` in the guest and
  `hostapd` in a second container; estimate, T10.5); `ip addr`, `ip route` work; `rang
  session` starts the tmux layout on demand (superseded: "tmux session exists" assumed a
  boot-time session, area 8 X21.8/X21.9); `rang status`; update dry-run (`apk upgrade
  --simulate` on the installed cells, superseded: was an A/B rollback dry-run); on the
  **installed** cells only, `ao htop` then `apk del htop` as a smoke check that package
  changes persist across the reboot in the same cell (replacing the retired "A/B rollback
  after a deliberately broken UKI" check, which has no equivalent now, ruling 1.24/1.28: a
  broken `apk upgrade` is recovered from the live USB plus `rang backup`, tested by T10.11
  below, not by a rollback smoke check); `vw check` on shipped views; on the installed cells,
  the ownership audit of Diary F15 (`find / -xdev ! -uid 0 ! -path '/home/*'`, empty result; since
  F158 also what others may write and the set-user-ID programs, against `test/ownership.allow`).
- Matrix changes need a PR to this file's table (the table is also `test/matrix.toml`).
- Rejected: full cross product on every PR (cost); testing only `core-vm`.

### D10.3 CI on GitHub Actions with KVM
- Hosting is a GitHub org (ruling), so CI is GitHub Actions.
- **Does a GitHub-hosted Linux runner expose `/dev/kvm` in 2026?** Evidence found:
  GitHub's changelog of 2024-04-02 states that "2-vCPU GitHub-hosted Linux runners will be able to
  make use of hardware acceleration for Android testing" (before: only 4+ vCPU runners) and that
  users must add the runner user to the KVM group, with a udev step writing `/etc/udev/rules.d/99-kvm4all.rules`
  (mode 0666), reloading and triggering udev.
  Source: https://github.blog/changelog/2024-04-02-github-actions-hardware-accelerated-android-virtualization-now-available/
  (read 2026-12-24 via the redirect `blog.github.com`). Runner hardware reference:
  https://docs.github.com/actions/reference/github-hosted-runners-reference.
  **Not verified:** that the standard free `ubuntu-latest` image still exposes `/dev/kvm` in
  December 2026 for public repositories; the changelog does not say, and no search result
  confirmed it. T10.1 is the first CI task: a one-step workflow that runs `ls -l /dev/kvm` and
  `qemu-system-x86_64 -accel kvm -version`. Fallbacks, in order: (1) larger runners
  (paid, KVM documented), (2) a self-hosted runner on the reference laptop or a small server
  (the host has KVM; only unprivileged Docker with `--device /dev/kvm`), (3) TCG (no KVM)
  for the `core-vm` PR cells only: boot becomes about 10-20 s (estimate, T10.1 measures) and the
  60 s boot timeout is raised for TCG.
- Workflow shape: job `build` (cached, D10.4) uploads `out/*.efi|.iso` as artifacts; matrix job
  `test` (variant x medium) downloads, enables KVM (udev step), runs `test/vm` suites inside the
  `PRODUCT_ID-qemu` container (published to `ghcr.io/<org>/` and pinned by digest);
  a final job aggregates JUnit-style results. Required status checks = the "every PR" cells.
- As built (T10.18, 2026-12-27): the job `build` builds all variants at the same time, boots the
  image once and hands out/ on as one archive (an artifact keeps no modes, owners or times), its
  SHA-256 as a job output; ten jobs `part` unpack it, compare every file with the list made
  before packing and run the tests; the job `test` joins their results and gives the verdict.
  The parts come from the durations in `test/ci-seconds`, longest first (`test/ci-parts.py`).
  What a test leaves for the report goes to out/ci and is joined there: no test reads what
  another one left. The part of the graphical smoke test records the film (F80), because the
  disk and its passphrase leave no machine; the job `test` makes it.
- Budget: PR pipeline <= 10 minutes wall (estimate), nightly <= 60 minutes (there is no nightly run yet, D10.2). T10.18 asks for
  less than 25 minutes from the start of the first job to the end of the last test. With 82
  minutes of tests (the lists, the smoke test and the film) in ten parts it was 21.0 minutes in
  run 52137985131 (2026-12-27, no job waited for a runner): the build 9:50, the longest part
  11:09. On a slow day about 25 (estimate). The floor is 15 to 20, whatever the number of parts: the
  build (9 to 13), what a part needs before its first test (1 to 2 and a half) and the longest
  test (smoke test and film 5, `test/greetd.sh` 4 and a half). Not more parts than ten: twenty
  jobs run at once for the repository, which is the parts of two runs; with more branches in CI
  at the same time a run waits for its turn, and no number of parts changes that.
- Rejected: self-hosted only (security of PR code on a personal machine); running the matrix
  in Docker without KVM (too slow for installed tests).

### D10.4 Build caching and reproducibility
- Caches (GitHub `actions/cache`, keyed by hash): (1) the `alpine:3.25` base image and `apk`
  index/packages (`ALPINE_BRANCH` + `PACKAGES` + date of the index), (2) cargo registry and
  `target/` per `Cargo.lock`, (3) the kernel+modules selection (`modules.list`). **The base
  image and the rust toolchain are refreshed with `apk upgrade` inside the build** (spike 3: a
  stale cached image broke `cargo`), and the cache key includes the apk index date so a mirror
  update invalidates it.
- Pinning: `recipe.lock` (exact `name-version-release` of every apk, produced by
  `build.sh lock`) is committed per release; release builds install exactly those versions
  from the mirror's archive (fallback: our mirror, D11.5) so a rebuild next year gets the same bytes.
- Reproducibility check (as built: `test/reproducible.sh`, in every run of CI; planned as a job
  `repro`, per release candidate and nightly on `main`): build the image
  twice in two fresh containers with the same `SOURCE_DATE_EPOCH` (the commit time),
  `TZ=UTC`, sorted cpio (`LC_ALL=C`, `--reproducible`), fixed mtimes, and compare `sha256`
  of `out/*.efi`. Pass = identical. Failure prints `diffoscope`'s first 200 lines as an artifact.
  What can differ and must be pinned (estimate; area 2 owns the fixes): cpio inode numbers and
  mtimes, xz threading (`-T0` output is deterministic for the same chunking, to verify),
  `ukify` section timestamps, `depmod` ordering, apk db `installed` timestamps, ISO volume dates.
- Evidence: not yet measured. T10.3 does the first double build and records the result.
- Rejected: reproducibility as "best effort" with no check (it rots).

### D10.5 Fuzzing the parsers
- Tool: `cargo-fuzz` (libFuzzer) in `views/fuzz/`. Run on nightly Rust; this is the one place
  the build uses nightly, in CI only, not in release builds.
- Targets: `parse_view` (bytes -> `parse` + `check`; invariant: never panics, errors have a
  valid `line:col` within the input), `parse_commands` (the `.cmd` lexer/DSL of D8), `parse_catalog`,
  `expand` (a parsed view and arbitrary value strings: invariant: number of argv elements equals
  number of words; F6 rule refuses or the element equals the literal prefix + value),
  `sanitize` (output: no control byte survives), `smith_tool_call` (06 D06.4a/D06.4: bytes ->
  `smith`'s tool-call parser; invariant: never panics on malformed input from either wire format).
- Corpus seeds: `views/examples/*.view`, `views/examples/broken/`, the shipped views. Corpus and
  crashes are kept in a separate repo or the `fuzz/corpus` directory (size cap 20 MB).
- CI: 60 s per target on every PR touching `views/`, 15 minutes per target nightly. A crash
  fails the build and the input is added as a regression test under `views/tests/`.
- Why. These parsers read agent- and user-written text and external data: the highest-risk code we write.
- Rejected: property tests only (shallower); AFL (more setup).

### D10.6 Release gating
A release candidate becomes a release only if all hold (job `release-gate`, a required check
on the `release/*` branch):
1. All "every PR", nightly and release-candidate cells of D10.2 green on the commit being tagged;
2. reproducibility job (D10.4) identical;
3. performance budgets (D10.8) within limits;
4. fuzz targets ran >= 15 minutes each on this commit with no crash;
5. `cargo audit` and `cargo deny` clean for our crates; apk package vulnerabilities from
   Alpine's security DB reviewed (list attached to the release notes; high severity blocks);
6. licence gate (D01.7) and SPDX check pass;
7. signed manifest builds and verifies with the public key (area 9, D11.5);
8. upgrade test, superseded check (ruling 1.24/1.28: there is no A/B slot to roll back):
   an N-1 stable system installed in a VM runs `apk upgrade` against the candidate's project
   repo and boots cleanly afterward (`apk audit` clean, smoke suite green); a **recovery**
   test (new, T10.11) replaces the old rollback test: boot the live USB against the same
   disk, run `rang backup` against a deliberately corrupted `/etc/apk/world` entry, and
   confirm the documented recovery path (live USB + `rang backup` of user data, ruling 1.28)
   gets a usable system back — there is no guarantee of returning to the exact previous
   package set, only of not losing `/home`;
9. for a minor release: >= 3 hardware reports "works" for the candidate (D10.7); beta soak >= 14 days (D01.8);
10. human sign-off by a maintainer in the release PR.
- Rejected: automatic release on green (no human for rollback decisions).

### D10.7 Hardware lab
- **Reference laptop**: one named model (chosen at roadmap time: recommended an Intel-based
  business laptop with Intel Wi-Fi, because it is the commonest developer machine; Q10.1), bought
  or already owned by the maintainer, kept on the latest release candidate, running the
  `core-hw` and `desktop` iso and installed tests by hand-driven script (`test/hw/run.sh` over SSH
  after install; serial/SSH only, no automation of power cycling in v1.0). Smoke list includes:
  Wi-Fi join, Ethernet via dock, suspend/resume, battery readout, audio, Bluetooth, brightness
  keys, external display, LUKS unlock, Secure Boot with enrolled keys.
- **Community reports**: a GitHub issue form `hardware-report.yml` (D11.8) and a CLI
  `rang hardware report` that prints a markdown block (DMI model, CPU, GPU, Wi-Fi/audio chips,
  kernel, `dmesg` firmware errors, a checklist of the smoke list) to paste; it never sends anything
  by itself (telemetry `hardware` class is separate and opt-in, D01.9).
- **Supported list**: `docs/hardware.md` generated from reports labelled `verified` by a maintainer:
  model, variant, version, what works/what does not, link. A model is "supported" when it has >= 2
  independent working reports on the current minor.
- Rejected: a CI farm of laptops (cost, upkeep); QEMU PCI passthrough as proof (does not test firmware paths).

### D10.8 Performance budgets as tests
Budgets are checked by `test/perf.sh` (also nightly trend). Each is an assertion with a
tolerance; a regression above tolerance fails CI; limits are in `test/budgets.toml` and change by PR.
| Metric | Budget (v1.0) | Today (measured) | How measured |
|---|---|---|---|
| `core-vm` UKI size (live medium, X21.1, unaffected by ruling 1.24) | <= 25 MB (ruling 1.43; was 22) | 23,964,672 bytes (2026-12-28, run 52215681503) | `test/perf.sh`, every run of CI, without a tolerance |
| `core-hw` UKI size (live medium) | <= 30 MB (estimate; area 2 confirms) | 44,249,600 bytes, over the estimate (2027-01-01, T02.17; on 2026-12-28 the wired drivers were 1.7 MB of it) | `stat` |
| pack sizes (`mod`, `fw-*`, `desktop`, `boxes`) | superseded by ruling 1.24/X21.4: packs are retired for the **installed** system; if area 2 still packs the **live medium**'s firmware set, the budget is theirs to re-set, not inherited from the old 180 MB hardware-pack estimate | the network pack of T02.17 (D02.4), the only one: 64,995,328 bytes; the others are not built | `stat` |
| live ISO `core-vm` / `core-hw` | <= 30 MB / <= 230 MB (estimate) | 28,688,384 bytes (2026-12-28, run 52215681503) / 114,688,000 bytes (2027-01-01, T02.17); 32,768 more with the partition table (F136) | `test/perf.sh`, every run of CI (core-vm) |
| start of the kernel to `OS-READY`, KVM, core-vm (live medium) | <= 2.0 s, median of 3: a gate since T03.2 (X8, ruling 1.47; not the older 2.0 s from power on, which is not met) | 1.37 s (one run, 52129815725); from power on 2.2 to 3.1 s (19 runs before it) | `test/boot-times.sh` and `test/perf.sh`, every run of CI |
| the same, core-hw and desktop | <= 1.7 s and <= 2.6 s, median of 3: gates since 2026-12-28, by the rule below | 1.23 to 1.52 s, middle 1.36, and 1.78 to 2.25 s, middle 2.01 (five runs, below) | `test/boot-times.sh`, every run of CI |
| start of the kernel to the login, **installed system**, KVM, disk + LUKS2, the passphrase typed at once (ruling 1.24/X21.2) | <= 6.5 s to the login prompt, one boot: a gate since 2026-12-28, by the rule below | 4.8 to 5.4 s, middle 5.2 (five runs, below); 4.8 to 5.5 s in 31 starts of one run before (52129815725), middle 5.1, the console of the first screen no later than the login prompt of the serial line; about 3.2 s of them after the passphrase | the line `DISKBOOT: since the kernel's start` of the first start in `test/installed-network.sh`, which requires and judges it. The other tests that start a disk print it too, but `test/installer.sh` and `test/backup.sh` do work of their own as the last service (15 and 36 s) |
| RAM used after boot (`free -m`, 2 GB guest) | <= 150 MB core-vm, <= 220 MB core-hw (estimate; live medium only, budget tied to the RAM root, X21.1) | 75 MiB core-vm (2026-12-28, run 52215681503) | `test/perf.sh`, every run of CI (core-vm) |
| disk used after install, before any `ao add` (new, ruling 1.24) | estimate, no gate until first measured | not measured | `test/run.sh 'df -h /'` on the installed image |
| `vw run --once` shipped view | <= 100 ms | 11.5 ms (2026-12-28, run 52215681503) | `test/perf.sh`, every run of CI |
| `ao which` lookup (renamed from "command-not-found lookup", ruling 1.27) | <= 5 ms (area 5 D05.6) | 0.75 ms (2026-12-28, run 52215681503) | `test/perf.sh`, every run of CI |
| agent-less view `check` | <= 20 ms/file | 0.14 ms/file (2026-12-28, run 52215681503) | `test/perf.sh`, every run of CI |
- Boot times (T03.2). They count from the start of the kernel, by the guest's own clock: the
  time before it is the firmware's. The time from power on is recorded next to it.
  The rule for a variant that has no number: from the medians of five green runs on `main` the
  middle one, times 1.25, rounded up to 0.1 s. In the 19 runs the slowest machine of CI took 1.23
  and 1.26 times the middle one from the start of the kernel to the first line of OpenRC (core-hw,
  desktop), and 1.5 times the fastest, so one run alone cannot give the number. With the
  tolerance of 15 % a good image then stays green on a machine slower than any seen.
  The first five green runs that measured, seconds from the start of the kernel:

  | run on `main` | core-hw | desktop | installed system, login prompt |
  |---|---|---|---|
  | 52198130648 | 1.37 | 2.05 | 4.8 |
  | 52212470094 | 1.52 | 2.25 | 5.2 |
  | 52213967499 | 1.23 | 1.79 | 5.4 |
  | 52219122760 | 1.36 | 2.01 | 5.3 |
  | 52220650542 | 1.28 | 1.78 | 4.8 |
  | the middle one | 1.36 | 2.01 | 5.2 |
  | times 1.25, rounded up: the budget | 1.7 | 2.6 | 6.5 |
  | red from, with the tolerance | 1.96 | 3.00 | 7.5 |

  Two changes were on their way when these were set. T09.13 (pull request 108) adds kernel
  parameters to the installed system (`init_on_alloc=1`, `slab_nomerge`, `page_alloc.shuffle=1`,
  `randomize_kstack_offset=on`), some of which cost time: its number is looked at again after
  that. T02.17 adds drivers and firmware to core-hw and desktop; its own run (52213784509)
  measured 1.37 and 1.93 s, within these.
- The live medium: median of 3 boots. The others, once `test/perf.sh` exists: median of 5 boots; the first boot after image change is discarded; the number and the commit are
  appended to `perf/history.tsv` (a graph in the docs site, D11.6). Tolerance: +5% on sizes,
  +15% on timings (noise on shared runners).
- Why. The size and speed claims are the product's difference (D01.1); they are enforced like features.

## Interfaces
- Area 2: reproducibility fixes; the `build.sh lock` and a deterministic-cpio switch; sizes of
  the live medium's own pack mechanism, if any (superseded: "sizes of the hardware pack" as a
  property of the installed system, which has none, ruling 1.24/X21.4).
- Area 3: services listed by the smoke suite; Wi-Fi emulation need (`mac80211_hwsim`) in the test kernel.
- Area 4/9: Secure Boot/LUKS test fixtures (OVMF keys, test passphrase).
- Area 6: tests for agent behaviour mock the agent with a scripted stub (no cloud calls in CI);
  live Claude tests are a manual, key-less, optional job (the login is a subscription).
- Area 7: `TestBackend`, tmux e2e, fuzz targets, `vw lint`.
- Area 11: installer test (D11.1), manifest verification, hardware-report template, `docs/hardware.md`.
- Area 1: `perf/history.tsv` feeds the project's public claims.

## Risks
- R10.1 No KVM on free GitHub runners. Likelihood medium, impact high. Mitigation: T10.1 first; fallbacks listed in D10.3.
- R10.2 Wi-Fi cannot be tested in CI. Likelihood medium, impact medium. Mitigation: `mac80211_hwsim` + hostapd, else hardware-only with a release-gate checklist.
- R10.3 Reproducible build is hard (timestamps, xz, ukify). Likelihood high, impact medium. Mitigation: gate is advisory until T10.3 reports; list of causes owned by area 2.
- R10.4 Flaky VM tests erode trust. Likelihood medium, impact medium. Mitigation: sentinel-framed commands, bounded waits with logs, retry once and report flakiness counts.
- R10.5 One maintainer owns the reference laptop. Likelihood high, impact medium. Mitigation: community reports and a simple `hw/run.sh`.
- R10.6 Nightly fuzz needs nightly Rust. Likelihood low, impact low. Mitigation: CI-only job.
- R10.7 (new, ruling 1.24/X21.2) Automating the LUKS2 passphrase prompt on the serial console
  (D10.1's `--disk` boot mode) is brittle: a prompt-detection regex that misses a banner
  change silently hangs the boot. Likelihood medium, impact medium (blocks every installed-cell
  test, not just one). Mitigation: bounded wait with the same sentinel-framing discipline as
  R10.4, a fixed test-only passphrase documented once, and a negative-control test that a
  wrong passphrase is detected as a failure, not a hang.
- R10.8 (new, ruling 1.24/1.28) The recovery test (T10.11) is the only test standing in for
  the retired A/B rollback guarantee; a gap in it ships a release with no verified way back
  for a broken `apk upgrade`. Likelihood medium, impact high. Mitigation: T10.11 is a release
  gate (D10.6 item 8), not just a nightly check; its Done-check is specific about what must
  survive (`/home`), not vague.

## Open questions
- Q10.1 Decided 2026-12-24 (ruling 1.23): the maintainer's current laptop.
- Q10.2 Decided 2026-12-24 (ruling 1.23): self-hosted runner on a maintainer machine, restricted to the nightly and release jobs, never PRs from forks.

## Tasks
- T10.1 CI KVM probe. Depends: GitHub org exists. Done-check: workflow output shows `crw-rw-rw- ... /dev/kvm` after the udev step and `qemu-system-x86_64 -accel kvm` booting `out/<id>.efi` to `OS-READY`; if absent, record it here and the TCG boot time. Out of scope: the full matrix.
- T10.2 `test/vm` persistent session, F9 trap, direct-boot mode, `--disk` installed-system boot mode (new, D10.1, ruling 1.24/X21.2), `test/tui.py`. Depends: -. Done-check: 20 sequential `test/vm run 'echo $i'` complete in < 10 s total; after `kill -9` of the client no container named `PRODUCT_ID-test-*` remains within 5 s (`docker ps`); `test/tui.py` drives a `vw` view in the VM and asserts one refresh; `qemu.py boot --disk out/installed.qcow2` types the test LUKS2 passphrase at the `cryptsetup` prompt and reaches `OS-READY` from a real `switch_root`. Out of scope: QMP pixels.
- T10.3 Reproducibility job. Depends: area 2 build. Done-check: two builds in fresh containers, `sha256sum out/<id>.efi` equal, or a diffoscope artifact attached and causes listed in the area-2 file. Out of scope: signed manifests.
- T10.4 Matrix runner and `test/matrix.toml`, smoke suite. Depends: T10.1, T10.2, T11.1 (installer, for the installed cells). Done-check: `test/matrix run --pr` runs the "every PR" cells and prints a table; failing one cell exits 1.
- T10.5 Wi-Fi emulation test (`mac80211_hwsim` + `hostapd`) and Ethernet. Depends: T10.2, area 3 stack. Done-check: in the live VM `nmcli dev wifi connect` to the hostapd SSID succeeds and `ip -br addr` shows an address; or a recorded reason it cannot run in CI.
- T10.6 Fuzz targets (D10.5). Depends: T07.1, T05.5, T06.11. Done-check: `cargo +nightly fuzz run parse_view -- -max_total_time=60` exits 0 with no crash for each of the 6 targets (including `smith_tool_call`); a planted `unwrap()` on bad input is found within 60 s (negative control).
- T10.7 `test/perf.sh`, `budgets.toml`, history. Depends: T10.2. Done-check: `test/perf.sh` prints the table of D10.8 for `core-vm` and fails with exit 1 when `budgets.toml` is lowered below the measurement.
- T10.8 Release gate job (D10.6) and `docs/release.md`. Depends: T10.3-T10.7, T11.5. Done-check: a dry-run on a release branch lists all 10 conditions with pass/fail; a planted failure in any one blocks.
- T10.9 Hardware report tooling: issue form, `rang hardware report`, `docs/hardware.md` generator. Depends: T11.8, T03.10 (dispatcher skeleton). Done-check: the command prints a markdown block with DMI model, kernel, firmware errors and no MAC addresses or serials (`grep -E '([0-9a-f]{2}:){5}'` empty); the generator turns two sample issues into a table.
- T10.10 Independent review at each milestone exit (from old plan 5.1): a fresh reader checks the tree against `plan/tasks.md`; findings triaged A/B in the Diary. Depends: none (scheduled at each milestone exit). Done-check: the review file is committed and every B finding is closed or carried with an owner. Out of scope: fixing A findings.
- T10.11 Recovery test (new, ruling 1.24/1.28; replaces the retired A/B rollback test, D10.6 item 8). Depends: T10.2's `--disk` boot mode, area 11 installer test. Done-check: on an installed qcow2, corrupt `/etc/apk/world` (plant a reference to a package that is not installed) so `apk audit`/`apk upgrade` fails; boot the live USB image against the same disk, run the documented recovery steps (mount, fix `/etc/apk/world` by hand or via `git -C /etc checkout`, `rang backup` verifies `/home` is still intact throughout); reboot the disk and confirm `apk audit` is clean and `/home` content (a planted test file) is unchanged. Out of scope: automatic/unattended recovery.
- T10.12 Ownership audit as a release gate (Diary F15, carried forward unchanged by ruling 1.24, now checked on the installed system instead of only the live image). Depends: T10.2's `--disk` boot mode. Done-check: on a freshly installed qcow2, `test/run.sh 'find / -xdev \! -uid 0 \! -path "/home/*"'` (superseded scope note: `-xdev` now also needs to stay within the single root+`/home` filesystem of X21.2, not cross into `/proc`/`/sys`) prints nothing; a planted file owned by the login user outside `/home` makes the check fail (negative control), proving the assertion is live, not vacuous. Out of scope: boxes/sandboxes' own internal ownership (area 5's convenience boundary, not this gate's concern).
- T10.13 Graphical boot smoke test: installed disk -> sway -> Chromium on https://github.com, with screenshots (new 2026-12-25, user request: "un bel test di partenza della macchina con X e apertura browser verso github.com, e screenshots"). Depends: T02.15, T03.12. Done-check: `test/smoke-desktop.sh` builds an installed disk (the T02.15 helper plus `sway`, `seatd`, `foot`, `grim`, `chromium`, fonts), boots it in QEMU with `virtio-gpu` and a NIC, unlocks LUKS, starts sway as the user, opens Chromium on `https://github.com` and passes when (a) Chromium's DevTools endpoint (`--remote-debugging-port`, `/json`) lists a page whose URL is on `github.com` and whose title contains `GitHub`, and (b) `grim` screenshots are written at three moments (sway desktop, browser opened, page loaded), each a PNG of the expected size whose pixels are not all one colour; it writes `out/report/run.json` (commit, timings boot->LUKS prompt->root->sway->page loaded, sizes, pass/fail per step) next to the PNGs; a run with the network off fails at step (a) with a clear message (negative control). Out of scope: the full `rangos-desktop` meta package (T08.3/M5), real GPUs, X11 sessions (sway is the session, Phase 0 questionnaire; X clients would go through Xwayland), the CI wiring (T10.14).
- T10.14 CI pipeline with the VM tests and the graphical smoke test, results and screenshots published on GitHub Pages (new 2026-12-25, user request: "su github pages, solita cosa, tipo altri progetti"). Depends: T10.13. Done-check: `.github/workflows/vm.yml` (actions pinned by commit SHA, least-privilege `permissions`) runs on push and pull request: KVM probe (folds in T10.1: a runner without `/dev/kvm` is reported, not silently slow), `./build.sh check` and `all`, the boot tests and `test/smoke-desktop.sh`; it uploads `out/report/` as an artifact; a `publish` job adds the run (run.json + screenshots) to the `gh-pages` branch with a generator kept in the repo (`site/`: index = latest run with its screenshots and timings, history page of the runs, one page per run), checks the generated site (links, images present), and pushes only on `main` (dry run elsewhere); after a push it requests a Pages build (a push with `GITHUB_TOKEN` does not start one) and polls until the live site shows the new run id. Done when a run on `main` is visible at the repository's GitHub Pages URL with its screenshots, and a pull-request run publishes nothing. Out of scope: release artifacts and signing (T11.5), the website and docs (M6), self-hosted runners.
- T10.15 Repeatability test: machine A changed, machine B rebuilt from it, compared (new 2026-12-25, ruling 1.32, X22). Depends: T11.19, T05.12, T05.13. Done-check: in CI and locally: install A, apply three `ao` changes, `rang rebuild` B from A's `/etc`; the package file hashes of A and B are equal (`apk audit` clean on both, `apk info -v` equal), `rang diff` clean on B; then `rang rollback` on A to its first generation offline and compare with a fresh install of that generation; the report goes into the T10.14 run pages. Out of scope: hardware differences.
- T10.16 Rang OS task suite: about 1,000 operations run in QEMU and checked automatically (new 2026-12-25, ruling 1.33, post-1.0). Depends: T10.14, T06.1. Done-check: `test/tasks/` holds task files (goal, setup, a check command whose exit status is the verdict); a runner boots a fresh VM per batch, hands each goal to `smith` with a chosen backend, runs the check and writes a per-task pass/fail table plus totals and tokens used into the T10.14 run pages; a planted always-failing task shows as failed; two runs with the same backend and seed give the same verdicts on deterministic tasks. Out of scope: training any model, engram memory, ternary backbones (research note `plan/notes/small-local-model.md`).
- T10.17 CI report v2: build history, per-test results, showcase of `vw` and the CLIs (new 2026-12-25, user request: "migliora la CI, mostrami lo storico delle build, mostrami vw, etc."). Depends: T10.14. Done-check and Out of scope: `plan/tasks.md`.
- T10.18 (new 2026-12-26, finding F83) The test job in parallel parts that share one build, under 25 minutes. Depends: T10.14, T10.17. Done-check: see `plan/tasks.md`.
- T10.19 (new 2027-01-02, owner request) CI pages v3: sections, thumbnails, charts and readability, made by a Rust program (`site/pages`). Depends: T10.17, T10.18. Done-check: see `plan/tasks.md`.
