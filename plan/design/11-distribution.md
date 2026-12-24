# 11. Distribution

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
- Hybrid ISO today: 25 MB, ESP exposed as GPT (xorriso `-isohybrid-gpt-basdat`; design.md D2/2.5),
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
- Decision. The installer is the `vw` TUI (07-views) running a fixed sequence of `.view`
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
  | 4 | user | user name, hostname, (optional) SSH public key import | `installer user` | one user (non-goal: multi-user); account password always required (03 D03.4, 08 D08.1 both assume it) |
  | 5 | agent login | Claude Code device-flow URL and code, status | `claude` `/login` via `installer agent-login` | optional ("later"); credentials land in the new `/data` (area 6); decided 2026-12-24 (ruling 1.23, QC18 b): this step (and the agent pane below) downloads the hash-pinned `agent` pack once the network is up, rather than using a live-media copy (00-cross-area X3/X20, T02.9) |
  | 6 | model offer | RAM detected, recommended model name and download size, free `/data` space | `installer model-plan` (catalogue from area 6) | default "later"; no download without a yes; requires step 1 |
  | 7 | install and done | progress `log` widget, final summary, "remove the stick and reboot" | `installer run` | copies UKI(s) and the needed firmware, creates ESP, `/data`, EFI entries, optional Secure Boot enrolment (area 4/9) |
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
- Agent pack (X3): live media carry an `agent` pack with Claude Code, mounted read-only, for the guidance pane; without network or login the installer works without the agent.
- Offline install: the media carries the UKI and all packs, so steps 2-4 and 7 need
  no network; only steps 5-6 and later updates do.
- Accessibility: keyboard-only; high-contrast theme (no colour-only signals); screen reader out of scope for v1.0.
- Rejected: a graphical installer (no GUI in `core-hw`); an ncurses installer written from scratch
  (not dogfooding views); Calamares (Qt, size, no agent); Alpine's `setup-alpine` (interactive
  prompts, no LUKS-by-default flow, no TUI widgets).
- Requirement on views: `vw run --until <path>` exits 0 when the file appears (T07.3 adds it).

### D11.2 Writing the USB stick
- The ISO is a hybrid image: `dd`-able as is (GPT + ESP, 25 MB `core-vm`; `core-hw`/`desktop` larger).
  Instructions on the site, one block per OS, each ending in the checksum and signature check:
  | Host | Tool | Command or steps |
  |---|---|---|
  | Linux | our command, or `dd` | `rang usb write <iso> /dev/sdX` (script shipped in the repo and on the site as `usb.sh`; also inside the OS); plain: `sudo dd if=<iso> of=/dev/sdX bs=4M conv=fsync status=progress` |
  | macOS | our script, or `dd` | `usb.sh <iso> /dev/diskN` (uses `diskutil unmountDisk` and `/dev/rdiskN`); or Etcher |
  | Windows | Rufus in "DD Image mode", or Etcher | https://rufus.ie/en/ , https://etcher.balena.io/ |
- `rang usb write` (POSIX shell, no root until the final write): (1) verifies the `sha256` against `SHA256SUMS` and the
  `minisign` signature of that file with the project public key embedded in the script;
  (2) lists only removable disks (`lsblk -o NAME,RM,SIZE,MODEL`; refuses a mounted system disk,
  refuses anything over 256 GB unless `--force`); (3) asks to type the device name; (4) writes
  with `dd ... conv=fsync`; (5) reads back and compares the first 64 MiB hash (full readback with
  `--verify`); (6) `sync`, eject. No network access except an optional `--download` of the latest
  stable ISO and its signature from the manifest (D11.5).
- Persistent partition on the stick: not offered (the installer copies from the stick; `/data` is on
  the laptop disk). Ventoy and multiboot sticks: not supported in v1.0 (UKI-in-ISO layout unverified).
- Why. A single dd-able image keeps instructions short; our script closes the "wrote to the wrong
  disk" and "corrupt download" failure modes. Rejected: a graphical writer of our own (a GUI per
  OS); a Windows `.exe`.
- Evidence: hybrid layout measured (design.md 2.4, 2.5); real USB boot **not verified** (task 5.2, T11.2).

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
- `rang update check|apply|status|rollback`; a timer (cron, area 3) runs `check` daily with
  jitter and only notifies (a one-line status in tmux and `rang status`); `apply` is always an
  explicit user action; the new UKI goes to the inactive slot, with boot counting and
  mark-good logic (area 2, D02.3). "Local rebuild" (D5) is separate and offline.
- The client verifies, in this order: manifest signature, manifest freshness (`expires`), version
  is higher than the running one (no downgrade except `rollback`), file `sha256` and size.
  Details of keys and revocation are area 9; this file defines the manifest.

### D11.5 Update hosting: GitHub Releases + signed manifest
- Release artifacts per version, uploaded by the release workflow:
  `<id>-<variant>-<version>.efi`, `.iso`, pack images `<pack>-<id8>.sqfs` (area 2, X2), `SHA256SUMS`,
  `SHA256SUMS.minisig`, `sbom.json`, `sources.txt`, and the reproducibility report (D10.4).
  GitHub Releases limits an asset to 2 GiB (estimate from memory; T11.5 verifies): our files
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

## Interfaces
- Area 1: telemetry fields and retention (D01.9), channels (D01.8), license files (D01.7).
- Area 2: media layout (ESP, UKI, hwpack), A/B slot write used by `installer run` and `update apply`.
- Area 3: networking CLI the network step drives (`nmcli`, `ip`), firmware selection for the install.
- Area 4: disk plan, LUKS creation, `/data` first-run creation; `installer plan` output is theirs.
- Area 6: Claude login flow, installer-guide agent profile, model catalogue and RAM sizing.
- Area 7: `vw run --until`, toggle/form widgets, TUI behaviour; installer views are shipped files.
- Area 8: tty1 autologin into `installer` on the live image; tmux integration.
- Area 9: minisign (or chosen tool) keys, manifest verification, Secure Boot enrolment in the installer.
- Area 10: unattended install in tests, release gate consumes manifest build, hardware report template.

## Risks
- R11.1 Installer erases the wrong disk. Likelihood low, impact very high. Mitigation: hide the live media, typed disk name, argv shown, tests with decoy disks (T11.3).
- R11.2 Hybrid ISO fails on real firmware. Likelihood medium, impact high. Mitigation: T11.2 on the reference laptop and 2 others before beta; documented Rufus DD mode.
- R11.3 Wi-Fi fails at install on some chipsets (firmware missing in the live pack). Likelihood medium, impact high. Mitigation: live media carries the full firmware pack (area 3); tethering via USB Ethernet documented.
- R11.4 GitHub limits or outage block updates. Likelihood low, impact medium. Mitigation: mirror in manifest, no hard dependency to boot.
- R11.5 Manifest signing key loss or leak. Likelihood low, impact very high. Mitigation: area 9 (two keys, rotation, revocation list).
- R11.6 Contributors expect a CLA/foundation. Likelihood low, impact low. Mitigation: ADR explaining DCO.
- R11.7 A password lands on an argv (`ps`). Likelihood medium, impact medium. Mitigation: helper CLIs read secrets from stdin; lint rule in `vw lint --policy` for known secret-taking commands.

## Open questions
- Q11.1 Decided 2026-12-24 (ruling 1.23): DCO.
- Q11.2 Decided 2026-12-24 (ruling 1.23): allow skipping the network step, with a warning.
- Q11.3 Decided 2026-12-24 (ruling 1.23): project-owned VPS; moot until v1.1 since QV15 (b) defers `telemetryd` (D11.9).

## Tasks
- T11.1 Installer CLI skeleton `installer {next,step,plan,run,net-state,help,get,set}` with `--answers`. Depends: area 4 disk plan, area 2 image copy. Done-check: `installer run --answers test.toml` installs `core-vm` onto a blank qcow2 in the VM and the next boot reaches `OS-READY` from the disk (`test/vm`); `installer plan --disk X --dry-run` prints the erase list and changes nothing (`lsblk` identical before/after). Out of scope: views.
- T11.2 Real-hardware ISO boot (USB). Depends: a `core-hw` ISO. Done-check: photo/log of `OS-READY` from a USB stick on the reference laptop and two other models; results in `docs/hardware.md`.
- T11.3 Installer views (7 steps) and wrapper, with `vw run --until`. Depends: T07.3, T11.1. Done-check: `vw check /usr/share/PRODUCT_ID/installer/*.view` exits 0; tmux-driven test goes through all 7 steps with an answers file; a decoy disk is untouched; typing a wrong disk name refuses.
- T11.4 Agent guidance profile in the installer (F1 pane). Depends: T11.3, area 6. Done-check: with a stub agent the pane runs `lsblk` but `installer run` is refused by the profile.
- T11.5 Release workflow: artifacts, `SHA256SUMS`, minisign signatures, manifest per channel, Pages publish, 2 GiB limit check. Depends: area 9 key, T10.1. Done-check: a dry-run on a tag in a test org publishes manifests; `minisign -V` verifies; tampering one byte fails `rang update check` in the VM.
- T11.6 `rang update check|apply|status|rollback` client. Depends: T11.5, area 2 slots, T03.10 (dispatcher skeleton). Done-check: update from N-1 to N in the VM, rollback restores N-1, expired and downgraded manifests are refused (3 negative tests).
- T11.7 `usb.sh` / `rang usb write` with verification. Depends: a signed ISO, T03.10 (dispatcher skeleton). Done-check: write to a loop file and a real stick, `cmp` of the first 64 MiB, refuses a mounted disk (test with a loop device mounted); shellcheck clean.
- T11.8 Repo hygiene: `CONTRIBUTING.md`, templates, DCO check, CoC, SECURITY, MAINTAINERS. Depends: org exists. Done-check: a test PR without sign-off fails the `dco` check; issue forms render in the repo.
- T11.9 First-run view and `rang first-run`. Depends: T01.5, T06.1, T07.3, T03.10 (dispatcher skeleton). Done-check: scripted run reaches the end in <= 8 screens; telemetry stays off when Enter is pressed at each screen (`rang telemetry status` prints `off`).
- T11.10 `telemetryd` and client. Moved to the v1.1 backlog (decided 2026-12-24, ruling 1.23, QV15 b; see D11.9); not in the v1.0 milestone set. Depends: T09.10 (schema file, X12). Done-check: in docker, a valid payload is stored; a payload with an extra field gets 422; `forget` removes rows; the stored DB contains no IP (grep of the SQLite dump for the test client's address returns nothing); `--dry-run` prints exactly what a real send transmits (captured and diffed).
- T11.11 Site and docs: mdBook, landing, man page generation. Depends: T11.5. Done-check: `mdbook build` exit 0 in CI; Pages publishes; `man -l` renders pages for `vw` and `Rang OS`; docs in the image < 1 MB (`du -sk`).
- T11.12 Privacy guard (from old plan R.2): a check and pre-commit hook failing on personal paths, e-mail addresses, tokens or host names in tracked files. Depends: none (R.1 done). Done-check: `scripts/privacy-check` exits 0 on the tree and exit 1 on a planted sample for each class. Out of scope: history rewriting.
- T11.13 Release procedure for a milestone tag (from old plan 5.3): README with build and boot instructions, tag, fresh-clone build. Depends: T10.10, T01.1, T01.6. Done-check: `git tag` shows the tag; a fresh clone builds with `./build.sh all` and passes `test/boot.sh`. Out of scope: signed manifests (T11.5).
- T11.14 `rang update check`/`apply` detects revoked hashes and queues `rang sb revoke` for every hash in a manifest's `revoked_pe_hashes` (09 D09.4/D09.6, R9). Decided 2026-12-24 (ruling 1.23, QV9 a): prompt mode, with the broker `key-use` approval not pre-granted. Depends: T11.6, 09 T09.6. Done-check: a manifest fetched with a non-empty `revoked_pe_hashes` results in `rang update check` queuing a `dbx` append for each hash, gated by the same broker `key-use` approval as any other signing action (09 D06.8-equivalent), presented to the user for a confirm (not pre-granted); denying the approval leaves `dbx` unchanged and the check logs it. Out of scope: the broker itself (06 T06.2); UEFI `dbx` mechanics (09 D09.4).
- T11.15 Partial-install detection in `installer plan` (R12). Depends: T11.1. Done-check: a QEMU disk left with only `PRODUCT_ID-esp` (no `PRODUCT_ID-data`) from an interrupted `installer run` is detected by the next `installer plan --disk D`, which reports "partial install found" and offers wipe-and-restart explicitly, refusing to continue in the half-finished state without that confirmation; a clean disk is unaffected. Out of scope: data recovery from the partial state.
- T11.16 `rang bug`: a prefilled GitHub issue with `rang hw report` output after user review. Added 2026-12-24 (ruling 1.23, QV15 b; see D11.9) as the v1.0 stand-in for the v1.1 `telemetryd`/T11.10. Milestone M5. Depends: T03.10 (dispatcher skeleton), T03.8 (reference-laptop report). Done-check: `rang bug` builds a GitHub issue body from the current `rang hw report` output, shows it to the user for review and edit before anything is sent, and only opens the issue (browser or `gh issue create`) after an explicit confirm; declining leaves no network call made. Out of scope: any telemetry backend (T11.10).
