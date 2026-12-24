# 12. Roadmap: from design approval to v1.0

Owner: consolidation (task 0.5). Source of truth for tasks: `plan/tasks.md` (summary, Depends,
Done-check, Out of scope) and the area files (detail). Questions that gate a milestone: `13-questions.md`.
Conflicts the roadmap had to assume an answer for (C2, C3, C15): `00-conflicts.md`.

## Milestones

| M | Name | Tasks | Gate |
|---|---|---|---|
| M0 | Design approved (done, approved 2026-12-24, ruling 1.23) | 0.6, 0.7 | independent review done (every B closed), user rules on `13-questions.md`: done, all 29 decided 2026-12-24 (ruling 1.23) |
| M1 | v0.1: core-vm with the agent shell | 30 | see below |
| M2 | v0.2: core-hw on the reference laptop | 35 | see below |
| M3 | v0.3: installer, LUKS, A/B updates, signing | 32 | see below |
| M4 | v0.4: desktop pack | 9 | see below |
| M5 | public beta | 8 | see below |
| M6 | v1.0 | 2 | see below |
| - | Post-1.0 backlog (v1.1) | 3 | see below |

Total: 119 area tasks in 7 milestones (M0-M6) plus a v1.1 backlog. Ordering inside a milestone is topological.
(T11.10 `telemetryd` moved from M5 to the v1.1 backlog and T11.16 `rang bug` added to M5, decided 2026-12-24,
ruling 1.23, QV15 b.)
(Independent review, task 0.6: T03.11, T04.11, T06.13, T08.9, T11.14 and T11.15 added 2026-12-24, 6 tasks; see `14-review.md`.)

M0 is not a T-task milestone: 0.6 (independent review of the whole design) and 0.7 (publish the design,
user answers) from `plan/tasks.md`. Exit: the review file is committed, each B finding is closed, the
four M1 questions (QR1, Q11.1, Q10.2, Q01.1) are answered.

Re-sequencing note (QR1): A/B slots and `rang rebuild` (T02.6, T02.13) moved from the old v0.1 to M3, because
slot logic needs the lts UKI and the signed loader chain. v0.1 therefore ships software install by `ao` with
boot-time replay, not self-rebuild. Decided 2026-12-24 (ruling 1.23, QR1 a): confirmed.

## M1 - v0.1: core-vm with the agent shell

Goal: A VM image that boots in <= 2.0 s, where the user lands in an agent window, can install software with `ao`, resolve a missing command without a cloud call, and generate TUI views. The repository goes public (ruling 1.15: public at v0.1).

Exit criteria (measurable):
- `./build.sh all` exits 0 and `test/boot.sh` reaches `OS-READY` with median boot <= 2.0 s on KVM (5 boots); UKI <= 22 MB.
- `test/run.sh 'tmux ls'` shows the agent session; `claude -p "say OK"` prints `OK` with a login on `/data`.
- `ao htop` then reboot keeps htop (replay); `ao try jq` leaves no recipe commit; missing `htop` is proposed with 0 agent calls (log).
- `vw check` rejects the F6 samples; `vw run` passes the tmux e2e; the F9 trap leaves no container.
- Privacy check, SPDX check and DCO check pass in CI; independent review T10.10 closed.
- `smith` size and prompt-token numbers are not required here (M2).

Tasks (31, in dependency order): T01.1, T01.2, T01.6, T03.10, T02.1, T02.12, T04.10, T05.10, T05.2, T05.4, T05.9, T06.12, T03.11, T07.1, T05.5, T05.6, T07.2, T07.4, T08.8, T10.2, T03.12, T06.1, T06.6, T06.8, T07.3, T07.5, T10.1, T10.10, T11.12, T11.13, T11.8

## M2 - v0.2: core-hw on the reference laptop

Goal: The `core-hw` image (linux-lts, packs, NetworkManager + iwd, eudev, elogind) boots from a USB stick on the reference laptop, with Wi-Fi and Ethernet, and the local model and `smith` run offline.

Exit criteria (measurable):
- `test/boot.sh out/<id>-hw.efi` reaches `OS-READY` in < 5 s with NVMe and virtio disks; verity corruption of one pack byte is reported and the boot continues.
- Reference laptop: Wi-Fi and Ethernet `connected`, firmware list < 15 MB (T03.8), results in `docs/hardware.md`.
- `ss -lntu` shows no listener; boot time per variant recorded and the core-hw/desktop budgets set (X8).
- `rang priv` prompts on VT 12 and the agent cannot answer (T06.2); injection tests pass (T06.5).
- `smith` binary < 5 MiB and <= 1.5k prompt tokens per turn, one end-to-end task offline.
- Reproducibility job green: two builds, same SHA-256 (T10.3).

Tasks (35, in dependency order): T01.3, T01.4, T05.7, T06.3, T06.10, T06.11, T06.4, T06.7, T09.2, T02.2, T02.3, T02.4, T02.5, T02.8, T03.9, T03.1, T03.2, T03.3, T03.4, T03.5, T03.7, T04.4, T05.3, T05.8, T06.2, T06.5, T06.13, T08.2, T10.3, T10.5, T10.6, T10.7, T11.2, T03.8, T08.9

## M3 - v0.3: installer, LUKS, A/B updates, signing

Goal: Installing to disk with LUKS2 and Secure Boot enrolment, A/B updates with signed manifests, rollback and local rebuild.

Exit criteria (measurable):
- Unattended `installer run --answers` installs `core-hw` to a blank qcow2; reboot unlocks `/data` and reaches `OS-READY`; decoy disk untouched.
- A candidate slot that panics ends on the previous slot after 3 tries; `rang rebuild` and the agent rebuild path (T06.9) work in the guest.
- Update from N-1 to N, rollback, expired and downgraded manifests refused (3 negative tests); tampering one byte fails verification.
- Secure Boot on in OVMF: signed UKI boots, unsigned rejected (T09.4); SBOM and secdb scan in CI.
- ESP budget table measured: both slots plus packs fit in 2 GiB with >= 500 MB spare (T02.9, T04.1).

Tasks (32, in dependency order): T02.6, T02.13, T02.9, T04.1, T04.2, T04.3, T04.11, T04.5, T04.6, T04.8, T06.9, T08.1, T09.1, T09.11, T09.3, T09.4, T02.7, T09.5, T09.6, T09.7, T09.9, T11.1, T10.4, T11.3, T11.4, T11.5, T02.11, T11.6, T11.14, T11.15, T11.7, T04.7

## M4 - v0.4: desktop pack

Goal: The `desktop` pack: sway session, Chromium on `/data`, screenshots through the broker, the Wayland views renderer.

Exit criteria (measurable):
- Headless QEMU reaches sway; `grim` writes a PNG; `chromium --headless` prints `<p>ok</p>` as a normal user.
- From the agent sandbox `grim` and `swaymsg` fail; `rang shot --window` prompts first.
- Five shipped views render in a sway window (screenshots committed); desktop pack size table recorded.
- `rang keys` output equals the D08.9 table; contrast >= 7:1 for all palettes.

Tasks (9, in dependency order): T03.6, T07.6, T08.3, T05.1, T07.7, T08.4, T08.5, T08.6, T08.7

## M5 - public beta

Goal: Public beta: signed releases on GitHub, website, docs, `rang bug` hardware-report tooling, release gate.
Decided 2026-12-24 (ruling 1.23, QV15 b): `telemetryd` is not an M5 deliverable; it moved to the v1.1 backlog.

Exit criteria (measurable):
- Release gate dry-run lists all 10 conditions of D10.6 and a planted failure blocks.
- Site builds and publishes; docs in the image < 1 MB.
- `rang bug` builds an issue body from `rang hw report`, shows it for review, and sends nothing without an explicit confirm.
- First-run view reaches the end in <= 8 screens with telemetry still off.
- `beta` channel manifest published and installable.

Tasks (8, in dependency order): T01.5, T07.8, T07.9, T09.10, T10.8, T11.16, T11.11, T11.9

## M6 - v1.0

Goal: v1.0: the beta gate plus hardware evidence.

Exit criteria (measurable):
- Hardware matrix table (boot, Wi-Fi, Ethernet, rollback) for the reference laptop and at least 2 other models; >= 3 hardware reports `works`.
- Beta soak >= 14 days with no open B finding; `stable` manifest published; v1.0.0 tagged and signed.
- All Q-ids open in `13-questions.md` for M1-M5 are answered.

Tasks (2, in dependency order): T02.10, T10.9

## Post-1.0 backlog (v1.1)

Goal: Designed for v1.1, not built before v1.0: TPM2 sealing with an NV counter, and the self-hosted
telemetry backend (decided 2026-12-24, ruling 1.23, QV15 b: deferred from M5).

Exit criteria (measurable):
- Design notes reviewed (T04.9, T09.8).
- `telemetryd` (T11.10) built and reviewed for v1.1.

Tasks (3, in dependency order): T04.9, T09.8, T11.10

## Dependency order and how it was checked

Every task in `plan/tasks.md` has a `Depends:` line of T-ids (or `none`). `python3 plan/check-plan.py`
(1) parses tasks.md and compares its ids with the area files, (2) requires Depends, Done-check and
Out of scope on each task, (3) runs Kahn's topological sort over all Depends edges and fails on any
cycle, (4) fails when a task depends on a task of a later milestone. Two cycles existed in the area files
(T02.2 <-> T09.2 and T04.9 <-> T09.8, C2); both are broken by the provisional edges written in tasks.md and
in the area files. The sort covers all 119 tasks.

## The first 10 tasks after approval

| # | Task | Why now |
|---|---|---|
| 1 | T02.12 Add `nls_ascii` to `recipe/modules.list` (X15, F10) | F10, X15: `nls_ascii` is boot-critical; first task of the build phase |
| 2 | T05.4 Fix F8 with the stub provider (decided, X14; first build task after ap | F8, X14: stub package replaces the hand-edited apk db; proves a kernel upgrade |
| 3 | T08.8 Agent-shell session on core-vm (from old plan 3.1) | old 3.1: tmux session and agent window on core-vm |
| 4 | T04.10 `/data` on core-vm (from old plan 4.1): a second disk labelled by the  | old 4.1: `/data` on core-vm |
| 5 | T01.6 Apply the product name in `recipe.conf` (X1): `PRODUCT_NAME="Rang OS"` | the name in `recipe.conf` (one-line switch, R.1 made it so) |
| 6 | T10.2 `test/vm` persistent session, F9 trap, direct-boot mode, `test/tui.py` | F9 trap and the persistent `test/vm` session; every later test uses it |
| 7 | T02.1 `recipe.conf` validator and `./build.sh check`, `recipe.lock` generati | recipe validator, `user.conf` keys, `recipe.lock` |
| 8 | T07.1 Split the crate into `view-core` / `vw` and rename the binary | crate split and the `vw` rename (F7, X1) |
| 9 | T05.9 Apps sysroot bootstrap and `direct` launch mode without Chromium (spli | apps sysroot bootstrap (C3): Claude Code and `smith` live there |
| 10 | T06.1 Claude Code install route and login | Claude Code from Anthropic's apk repository, login on the TTY |

Then T07.2 (F6), T05.2 (`ao` core route), T05.5/T05.6 (commands, cnf), T06.6 (context), T07.3 (TUI).

## Old plan tasks mapped

| Old | Becomes | How |
|---|---|---|
| 3.1 autologin + agent window | T08.8 | new area task (core-vm session); greetd is T08.1 |
| 3.2 Claude Code on musl | T06.1 | merged |
| 3.3 offline fallback | T06.3 + T06.10/T06.11 | merged; `smith` replaces the planned chat client |
| 4.1 `/data` | T04.10 | new area task (core-vm); LUKS tree is T04.2 |
| 4.2 `rebuild` | T02.13 | new area task; slots are T02.6 |
| 4.2b add/try/remove | T05.2 | merged; command is `ao` (X16) |
| 4.3 fallback on a broken build | T02.6 | merged (failure-injection test) |
| 4.4 agent rebuilds the OS | T06.9 | new area task |
| 4.5a commands DSL + generator | T05.5 | merged |
| 4.5b command-not-found | T05.6 | merged; no automatic Claude call (X4) |
| 5.1 independent review | T10.10 | new area task, one per milestone exit |
| 5.2 USB on real hardware | T11.2 (+ T02.10, T03.8) | merged |
| 5.3 tag v0.1, README | T11.13 | new area task |
| 6.1 podman + distrobox | T05.3 | merged; in the `boxes` pack (X2) |
| 6.2 `add --deb` | T05.3 | merged; `ao --deb` |
| 6.3 mise | T05.7 | merged |
| 7.1 desktop variant | T02.8 + T03.6 + T08.3 | merged |
| 7.2 screenshots, window control | T08.5 | merged |
| 7.3 Chrome in a box | none | superseded: Chromium native (T05.1, X11) |
| 8.2 TUI renderer | T07.3 (+ T07.2 for F6) | merged |
| 8.3 catalogue | T07.4 | merged |
| 8.4 agent skill | T07.5 | merged |
| 8.5 Wayland renderer | T07.7 | merged |
| 8.6 evolution | T07.6 | merged |
| R.2 privacy guard | T11.12 | new area task |
