# 1. Product

Re-designed 2026-12-24 after rulings 1.24-1.29.

## Scope
Why the OS exists, for whom, its principles and non-goals, its variants, how it compares with
existing systems, its license and trademark policy, release channels, and the telemetry policy.
The product name is Rang OS (X1, rulings 1.17 and 1.19; study in `01a-name.md`); code reads it from `recipe.conf` (`PRODUCT_NAME`, `PRODUCT_ID=rangos`, `PRODUCT_CODENAME=betta`). CLIs: `rang` (system), `ao` (packages, X16), `vw`/`vw-gui` (views).
Left to other areas: image layout and versioning mechanics (2), services and networking (3),
storage (4), software (5), agent layer (6), session and UI (8), signing and threat model (9),
test and release gating (10), installer, hosting, website, contributing, telemetry backend (11).

## Binding inputs
- Audience "Developers"; hardware "x86_64 laptops"; install "Installer to disk"; license
  "Apache-2.0"; updates "Signed images + local rebuild"; telemetry "Opt-in crash/usage";
  hosting "GitHub org"; Alpine "Stable, bump each release"; UI "English UI, i18n-ready"
  (design.md, Phase 0 questionnaire, 2026-12-23/24).
- 2026-12-22 1.16: "tutto in inglese bro ... questo OS lo distribuiremo" [everything in English,
  we will distribute this OS]. Everything public is English.
- D1 (Alpine, one UKI, root in RAM), D4 (agent as shell), D5 (persistence on `/data`, rebuild),
  D7 (views are a core feature), D8 (commands DSL).

## Decisions

### D01.1 Vision
- Superseded by ruling 1.24 (X21.1/X21.2): the "whole system is one signed file booted into
  RAM" claim and the "an AI agent is the shell" framing are retired. The live RAM-root UKI
  stays, but only as the installer/rescue medium (X21.1); it is not the product.
- Decision. `Rang OS` is a small Alpine Linux for developers' laptops, installed to an
  encrypted disk like a normal distro (classic `setup-disk -m sys` layout, X21.2), with an
  AI agent available as a program the user starts, not as the login shell (ruling 1.25). A
  developer installs it from a USB stick (the live/installer medium, X21.1), gets a mutable
  root that takes `apk upgrade` in place (ruling 1.24), and can start Claude Code or `smith`
  to get chores done: a tool, a service, a small UI, a system change. The OS grows with its
  user: every request that repeats becomes a readable file (a view, a command line, a recipe
  line that `ao` applies with `apk add` and commits to git, ruling 1.29).
  The uniqueness claim below (D01.6) carries an explicit evidence caveat; it is not repeated
  here as a bare fact.
- Why. Classic Alpine removes a whole class of self-inflicted complexity (A/B slots, packs,
  image rebuilds, RAM budget fights) for a one-maintainer project, while keeping what actually
  differentiates the product: small, fast, agent-aware, boring Alpine underneath. The target
  user already works in a terminal and a browser, so a TTY-first system loses them nothing.
- Rejected: a general desktop OS with an agent bolted on (the market is full, no edge);
  a server/cluster OS (Talos owns it); keeping the RAM-root image as the installed system
  (ruling 1.24 explicitly reopened and rejected this).

### D01.2 Persona
- Decision. One persona for v1.0: **the developer who lives in a terminal**, owns an x86_64
  laptop with UEFI, already pays for or can use Claude Code, and is comfortable reading a
  config file. Typical day: git, an editor, containers, language toolchains (via mise), a
  browser for docs and web apps, and an agent that does chores. They want fast boot, no
  bloat, reproducibility, and that nothing leaves the laptop unless they say so.
- Anti-personas (not designed for in v1.0): a non-technical user, an administrator of fleets,
  a gamer, a user who needs a vendor GUI suite.
- Why. The ruling is "Developers"; narrowing every trade-off to one person is what keeps the
  image small.

### D01.3 Principles
Ordered; when two collide the earlier wins.
1. **Nothing leaves the machine unless the user opts in.** Telemetry off by default, no
   hidden network calls, the agent's cloud use is the user's own subscription and visible.
2. **CLIs are the truth.** Every capability is a command first; UIs (views, D7) are thin
   files over commands; there is no state outside files and commands.
3. Superseded by ruling 1.24/1.28 (X21.2): "One file is the OS" (a signed UKI plus dm-verity
   packs with A/B rollback) is retired for the installed system. New: **The disk is the OS,
   `/etc` is in git.** Root is ext4 on LUKS2, mutable, upgraded in place with `apk upgrade`;
   there is no A/B slot and no rollback index (ruling 1.28). `ao` keeps `/etc/apk/world` and
   `/etc` under git (ruling 1.29) so every change is readable and revertible by `git revert`,
   and recovery is the live USB plus `rang backup` of user data (ruling 1.28), not a second
   image slot.
4. Superseded by ruling 1.24 (X21.2): "Root lives in RAM, state lives on `/data`" is retired.
   New: **Root and `/home` live on one encrypted disk.** The live medium (X21.1) still runs
   root in RAM, but only as the installer/rescue system; the installed product boots an
   ordinary ext4-on-LUKS2 root with `/home` on the same volume.
5. **The agent runs as the user and asks before root** (ruling "User + ask for root", X21.7:
   the agent never gets `doas`; root goes only through `rang priv` / `os-privd`).
6. **It grows with its user.** Repeated requests are promoted to saved, readable, versioned
   files; unused ones are archived, never deleted silently.
7. **Local-first for cheap work.** Lookups, command-not-found, view checks and similar run
   without a model (D8, D7), then with the local model, then with the cloud agent.
8. **Small is a feature.** Size and boot time are budgets enforced as tests (area 10),
   not goals; on the installed system this is mostly `apk`'s own frugality, not a RAM budget.
9. **Boring where it counts.** Alpine packages, standard tools (`ip`, NetworkManager,
   OpenRC, bash, ext4), upstream Claude Code; we write glue, not forks.
- Evidence: each principle maps to a decision in another area (see Interfaces); the numbers
  in 8 are the measurements quoted in D01.1.

### D01.4 Non-goals for v1.0
| Not in v1.0 | Reason |
|---|---|
| ARM/Apple Silicon, RISC-V | ruling: x86_64 laptops; test cost |
| Legacy BIOS boot | UKI + UEFI is the premise |
| Multi-user, fleets, remote management | one developer, one laptop |
| A distro-scale package repository or a custom kernel | reuse Alpine; ship only a few own `apk`s from our repo if unavoidable (area 5) |
| GUI applications other than the browser, terminal, and views | principle 2; Flatpak/boxes exist but are not curated |
| Resizing or managing other operating systems' partitions | installer uses a whole disk or free space (area 4) |
| UI languages other than English | ruling: English UI, i18n-ready (all strings through one catalogue so a translation can be added) |
| Hosting models or a cloud agent service | the user brings their own subscription; the local model is a download |
| Strong isolation between boxes | boxes are a convenience, not a security boundary (D6) |
| Mobile, tablets, touch-first UI | persona |
| LTS promises beyond two releases | project size |

### D01.5 Variants
Partly superseded by ruling 1.24 (X21.1/X21.2): "installed system" is no longer a copy of the
RAM-root UKI; it is a classic Alpine disk install. The three variant names and their meaning
for the **live/installer medium** are unchanged (`core-vm`, `core-hw`, `desktop`,
00-conflicts C1); what changes is what happens after install.
| Variant | For | Kernel | Contents beyond `core-hw` |
|---|---|---|---|
| `core-hw` | laptops, no graphics session | `linux-lts` + firmware (area 2/3) | tmux, agent, `ip`, NetworkManager + iwd, views TUI |
| `desktop` | laptops with a Wayland session | same | sway, foot, grim/slurp, greetd, PipeWire, Bluetooth, Chromium, `vw` GUI renderer |
| `core-vm` | VMs, CI, demos | `linux-virt` | the `core-hw` userland; the current ~20.6 MB artifact |
- Media (X21.1, X21.2): each variant still ships as a UKI (`.efi`) and a hybrid live ISO,
  bootable into a RAM root, for installing or rescuing a machine; `./build.sh` builds only
  this live/installer ISO (ruling 1.29). The **installed system** is no longer a UKI copy:
  it is an Alpine "sys" install (`setup-disk -m sys`-like) with an ESP (systemd-boot) and one
  LUKS2 partition holding the ext4 root and `/home` (X21.2); `desktop` there means the
  `${PRODUCT_ID}-desktop` meta package installed with `apk`, not a mounted pack (X21.4). The
  "hardware pack"/dm-verity mechanism (old X2) is retired with it; firmware is selected by the
  installer from `linux-firmware-<vendor>` packages (X21.4).
- Add-ons, not variants: the hive toolkit (ruling), a local model, boxes, mise.
- Why. `desktop` stays a superset of `core-hw` so the test matrix (area 10) is 3 live variants
  plus one installed-system axis, not a cross product of images. Rejected: one image with
  everything (still true, now for size and clarity rather than a RAM budget); per-vendor
  images (maintenance); keeping the installed system as a RAM-root UKI (ruling 1.24).

### D01.6 Competitive landscape
Sources read or fetched 2026-12-24. "Take" = what we adopt; "Differ" = what we do otherwise.
| Project | Take | Differ | Source |
|---|---|---|---|
| Alpine Linux | the userland, `apk`, musl, OpenRC, size and security stance; we track its stable branch; installed as a classic `apk`-on-disk system much like Alpine's own installer (ruling 1.24) | an agent layer (`ao`/`rang`/views) on top, `/etc` kept under git (ruling 1.29), and a RAM-root UKI live/rescue medium (X21.1) | https://alpinelinux.org/about/ |
| Fedora Silverblue / Bluefin | image-based, atomic, rollback, containers for apps (Bluefin targets developers) | superseded by ruling 1.24: we are a classic mutable Alpine install, no atomic rollback; boxes via distrobox on /home like their toolbox model | https://docs.fedoraproject.org/en-US/fedora-silverblue/ , https://projectbluefin.io/ |
| ChromeOS + Crostini | locked-down core plus a Linux container for developers | the container is optional (boxes), the core is already a developer system, no vendor account | https://chromeos.dev/en/linux |
| Qubes OS | clear threat model, honest isolation language | no VM-per-app; we say boxes are not a boundary (D6); smaller hardware needs | https://www.qubes-os.org/intro/ |
| Omarchy | opinionated Linux for developers, shipped agent CLIs, fast "install and go" | Alpine/small instead of Arch/Hyprland; agent is the shell, with permission and offline stories | https://omarchy.org/ |
| Talos Linux | immutable, API-managed, no shell, minimal; image + A/B upgrades | a shell and agent are the point; single machine, not Kubernetes | https://www.talos.dev/ |
| Red Hat "agentic OS" prototype (fedora-bootc) | proves the idea: hardened image as foundation for agents | a research prototype for running agents on servers; ours is a product for a developer's own laptop | https://www.redhat.com/en/blog/building-hardened-image-based-foundation-ai-agents |
| Rivet agentOS | agent sandbox as a first-class runtime, Apache-2.0 | an npm library/sandbox, not a bootable OS | https://github.com/rivet-dev/agentos |
- Superseded by ruling 1.24/1.25 (X21.1/X21.2): the original uniqueness claim ("a RAM-root
  signed single-file OS, an agent as the login shell") no longer describes the product; the
  installed system is a classic mutable Alpine disk install (D01.1), the agent is a program
  (D01.1, ruling 1.25), and the RAM-root UKI survives only as the installer/rescue medium.
- Decision. Updated conclusion: no active project combines a small, agent-aware Alpine
  install with an on-device generated UI layer (views, D7) and a disposable live/rescue
  medium built from the same recipe. Not verified: that no such project exists beyond what
  the searches returned (2 queries; see the spike log) — this was already true of the old
  claim and remains true of the new one.
- This uniqueness label is not verified (2 queries only, above) and R01.1 recommends leading
  with measurable facts instead. Carry this caveat wherever the claim is reused externally
  (marketing copy, the website D11.6): never state D01.1's uniqueness sentence without it.

### D01.7 License, NOTICE and trademark
- Code: Apache-2.0 (ruling). Repository root has `LICENSE`, `NOTICE` and `THIRD_PARTY.md`.
- `NOTICE` lists our copyright line and required attributions: tldr-pages data (CC BY 4.0,
  D8), the mise registry (MIT), and that Alpine packages are redistributed under their own licenses.
- `THIRD_PARTY.md` lists, with license and source, every package in an image or in the network
  pack, the parts of the build tools that end up in an image, the crates linked into our programs
  and what the repository copies. `scripts/third-party` writes it from the lock files and the
  package index; `test/third-party.sh` fails in CI when it is out of date. It has no versions, so
  a new version alone does not make it out of date. A license the data does not give is `unknown`
  there.
- On the medium: the license texts of the firmware, in the image under
  `/usr/share/licenses/linux-firmware` and in the network pack under `licences/` (D02.4), held by
  `test/firmware-licences.sh`; `commands/ATTRIBUTION` with both its license notices. The SBOM of a
  variant names the license of every package, those of the network pack included.
- The crates (F183): `/usr/share/PRODUCT_ID/licenses/crates.txt`, on the medium and, copied by the
  installer, on the disk, has the license texts of the crates linked into our programs of that
  variant, with their copyright notices. The build takes them from the sources of the locked
  versions that it has just compiled (`scripts/licences.rs`), a text that several crates have once.
  Eleven crates, all of the desktop variant, publish no text: the file names them, with the license
  they declare and where they are from, under a heading of their own. A new crate without one stops
  the build until somebody has looked at it. Plain text: the root filesystem is compressed already.
- `sources.txt` (F183): the image contains GPL software (Linux, busybox). The build writes
  `PRODUCT_ID.sources.txt` next to the ISO and a release publishes it, one per variant: for each
  Alpine package of the image and of the network pack, and for those of the build tools that
  leave a part of themselves in an image, the version, the license field, and Alpine's recipe at the aports commit
  the package says it was built from. That recipe names the upstream archives. We keep no copy of
  the source: it is where Alpine and the authors have it.
- The build stops when a package of an image, of the network pack or of these build tools has no
  license field (F183). `test/licences.sh` checks all three in CI, in every variant.
- Not there: the license texts of the Alpine packages other than the firmware, and those of the Rust
  standard library, musl and libgcc: their packages in the build container have none (`crates.txt`
  says so).
- Every source file is to start with an SPDX line (`SPDX-License-Identifier: Apache-2.0`), and a
  CI check (area 10) to fail a file without it; neither is there yet (T01.1). Contributions: DCO (D11.8).
- Trademark: the name and logo are not covered by Apache-2.0 section 6. A `TRADEMARK.md`
  allows factual use ("runs on Rang OS", "Rang OS-compatible"), forbids implying endorsement and
  forbids shipping modified images under the name without saying so. The name is registered
  only after the 5 checks in 01a pass; until then no claim is made. Claude Code, Chromium and
  other third-party names are the property of their owners and are named only to describe
  interoperability.
- Rejected: AGPL/GPL for our code (hurts plug-in authors and enterprises, ruling picked
  Apache-2.0); a CLA (see D11.8).
- Evidence: Apache-2.0 text, https://www.apache.org/licenses/LICENSE-2.0 (section 4d
  NOTICE, section 6 trademarks).

### D01.8 Release channels
| Channel | Content | Cadence | Who |
|---|---|---|---|
| `stable` | tagged `vX.Y.Z`, passed the full gate (D10.9) and soaked in beta >= 14 days | minor every ~3 months (estimate), patches as needed | everyone, default |
| `beta` | tagged `vX.Y.0-beta.N`, same gate except the soak and the hardware reports | on demand, roughly every 2-4 weeks before a minor | volunteers |
- Nightly builds exist as CI artifacts (area 10) and are not a channel: no update manifest points at them.
- Versioning (X6), partly superseded by ruling 1.24/1.28 (X21.5): SemVer still applies to
  the project's own apk packages (`rang`/`ao`/`vw`/`smith`/`os-*`, X21.4) and to the
  live/installer ISO (ruling 1.29). The monotonic build serial as a **rollback index** (old
  02 D02.8) is retired: there is no A/B slot to index. Updates are `apk upgrade` against
  Alpine's pinned stable branch plus the project's own signed repo (X21.5); channels
  `stable`/`beta` are branches of the project repo, not image tags; downgrade is `apk`'s own,
  best effort, no guaranteed rollback. A minor may still bump the pinned Alpine branch
  (within 4 weeks of an Alpine stable release, "bump each release"); a patch never does: it
  ships only package fixes from the same branch. Alpine publishes a new branch about every
  6 months (estimate from https://alpinelinux.org/releases/; T01.4 re-checks).
- Channel switch: `rang channel stable|beta` rewrites the config and the next update check
  reads that manifest (D11.5). A switch from beta to stable never downgrades below the running
  version; it waits.
- Support window: current and previous minor get security patches (estimate, revisit at v1.0).
- Rejected: rolling (no gate possible); LTS (unaffordable).

### D01.9 Opt-in telemetry policy
- Decision. Telemetry is **off** until the user turns it on at first run (D11.3) or later with
  `rang telemetry on`. Two independent switches: `crash` and `usage`. There is no third, `hardware`,
  telemetry switch (00-conflicts C10): a machine's hardware never travels as telemetry, only as the
  coarse, bucketed "Machine class" fields below, and only together with `usage`. Anyone who wants to
  share actual model/vendor strings does it explicitly with `rang hw report` (T03.8), a one-shot
  command the user runs and reviews before sending; that report is never telemetry and is not gated
  by these switches.
- Collected, exhaustively (the schema file `telemetry/schema.json`, owned by area 9 (X12, D09.12), is the contract; the client
  refuses to send a field not in it, the backend rejects unknown fields):
  | Class | Fields |
  |---|---|
  | always with any switch | schema version, `Rang OS` version, channel, variant, install id (random, rotated every 30 days), week number |
  | `crash` | crash kind (kernel panic, init failure, service crash; "A/B rollback" and "boot slot" are retired, ruling 1.24/1.28: there is no slot to roll back), service name, exit code, sanitized backtrace for our Rust binaries (no paths outside `/usr`) |
  | `usage` | counters only: boots, update outcomes, rebuilds, `add`/`try` counts, views opened, views generated, agent provider kind (`claude`, `local`, `other`), boot-time bucket, RAM bucket |
  | machine class (optional with `usage`) | CPU vendor + family, RAM bucket, GPU vendor, firmware vendor class, Secure Boot on/off; coarse buckets only, 09 D09.12's table, no model strings; **not collected at all during the `beta` soak** (D01.8), and on `stable` a published aggregate shows a machine-class cohort only once it has >= 20 installs, smaller cohorts fold into "other" (D09.12, enforced by T09.10's Done-check) |
- Never collected: commands, arguments, file names or paths, agent prompts or answers, URLs,
  network names, IP addresses (the backend drops the source IP and does not log it), MACs,
  serial numbers, user names, package names outside our own recipe, DMI model/vendor strings or any
  other hardware identifier precise enough to single out a machine (that is `rang hw report`'s job,
  run explicitly, never telemetry).
- Retention: 90 days for raw events (crash and usage alike, matching 09 D09.12), then only aggregates
  (counts per version/variant/week). Deletion on request by install id: `rang telemetry forget` sends a
  delete request and rotates the id.
- Opt-in UX: first run shows a short screen with the field list and a preview of a real
  payload; the default key is "No"; there is no nag and no re-prompt, except once when a
  release adds new fields (the new fields stay off until agreed). `rang telemetry show` prints
  the next payload; `status`, `on`, `off`, `forget` exist; payloads are sent weekly (usage)
  or on next boot (crash) over HTTPS, at most 8 KB each.
- Why. Developers distrust telemetry; the only credible form is opt-in, enumerable, inspectable.
  The crash signal is the one most needed to run a distro with a small team.
- Rejected: opt-out (breaks principle 1); third-party analytics SDKs (leaks, supply chain).
- Backend: D11.9.

## Interfaces
- Area 2: variants and channels define recipe switches `VARIANT`, `CHANNEL`; version scheme feeds the image name.
- Area 3/8: `desktop` content (graphics, audio, Bluetooth) is their list; this file only names it.
- Area 6: agent privacy statements must agree with D01.9 (no prompts in telemetry); provider kind is a counter.
- Area 9: signing keys, channel manifest signature (D11.5), telemetry transport trust.
- Area 10: channel gating (D10.9), SPDX check, license-field gate.
- Area 11: first-run telemetry screen (D11.3), backend (D11.9), CoC and DCO (D11.8).
- 01a-name: the name, the trademark checks, the `view` binary rename (F7).

## Risks
- R01.1 The market narrative ("agent OS") is crowded in 2026. Likelihood medium, impact medium. Mitigation: lead with measurable facts (size, boot, rollback, offline), not the label.
- R01.2 Claude Code is closed-source and its terms or login flow may change. Likelihood medium, impact high. Mitigation: plug-in API (area 6), local model fallback, no hard dependency in boot.
- R01.3 A single maintainer cannot support hardware breadth. Likelihood high, impact high. Mitigation: reference laptop, community hardware reports (D10.7), explicit supported-list.
- R01.4 Trademark conflict found late. Likelihood medium, impact medium. Mitigation: 01a checks before the first public tag; the name lives only in `recipe.conf`.
- R01.5 Telemetry backlash even if opt-in. Likelihood low, impact medium. Mitigation: schema in repo, `telemetry show`, self-hostable backend.

## Open questions
- Q01.1 Decided 2026-12-24 (ruling 1.23): current + previous minor.
- Q01.2 Decided 2026-12-24 (ruling 1.23): a minor every 3 months.

## Tasks
- T01.1 `LICENSE`, `NOTICE`, `THIRD_PARTY.md`, SPDX header check. Depends: R.1. Done-check: `scripts/spdx-check` exits 0 on the tree and exit 1 on a planted file without header; `NOTICE` mentions tldr-pages CC BY 4.0. Out of scope: trademark filing.
- T01.2 `TRADEMARK.md` and brand-use policy. Depends: 01a decision. Done-check: file exists, README links it, no product claim before the checks of 01a pass. Out of scope: legal registration.
- T01.3 Variant switch in the recipe (`VARIANT=core-hw|desktop|core-vm`). Depends: area 2 recipe format. Done-check: `VARIANT=core-vm ./build.sh efi` gives the current artifact within 5% of 20.6 MB; the other two build. Out of scope: desktop contents.
- T01.4 Channel and version scheme in `recipe.conf` and docs. Depends: T01.3. Done-check: `./build.sh efi` embeds `VERSION` and `CHANNEL` in os-release; doc lists Alpine release dates fetched from alpinelinux.org. Out of scope: manifest signing.
- T01.5 Telemetry policy page (`docs/telemetry.md`) stating D01.9 and pointing at the schema file (X12: the schema itself is written by T09.10). Depends: T01.4. Done-check: `docs/telemetry.md` lists every field class of D01.9 and `grep -c 'telemetry/schema.json' docs/telemetry.md` is >= 1. Out of scope: schema, client and backend (T09.10, T11.10).
- T01.6 Apply the product name in `recipe.conf` (X1): `PRODUCT_NAME="Rang OS"`, `PRODUCT_ID=rangos`, `PRODUCT_CODENAME=betta`, CLIs `rang`, `ao`, `vw`; render `VERSION_CODENAME` in os-release. Depends: R.1 (done). Done-check: `./build.sh all` exits 0; `test/run.sh 'grep -E "^(NAME|ID|VERSION_CODENAME)=" /etc/os-release'` prints `NAME="Rang OS"`, `ID=rangos`, `VERSION_CODENAME=betta`; the old codename returns no hit outside `plan/` (`git grep -ni` for it). Out of scope: logo, domain, trademark filing.
