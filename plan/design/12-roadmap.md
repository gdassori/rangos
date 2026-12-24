# 12. Roadmap: from design approval to v1.0

Re-designed 2026-12-24 after rulings 1.24-1.29 and cross-area decision X21 (the classic-Alpine
re-design). Owner: consolidation. Source of truth for tasks: `plan/tasks.md` (summary, Depends,
Done-check, Out of scope) and the area files (detail). Open questions: `13-questions.md`.
Conflicts: `00-conflicts.md`.

**Milestone numbering note.** `plan/tasks.md`'s own task headings still carry their original
`[M1]`-`[M6]` tags (plus `[M7]` for the v1.1 backlog); those tags exist only so
`plan/check-plan.py` can validate that a task never depends on a later one, and were left
unchanged by the re-design to avoid re-touching ~130 task headings for a cosmetic renumbering.
**This roadmap's M1-M7 are a different, current cut**, reflecting the classic-Alpine architecture;
the mapping table below says which tasks.md tasks fall in which of *this* document's milestones.
Retired tasks (`[-]` in tasks.md) are excluded from every milestone's task list and count below:
they are not scheduled work any more.

## Milestones (this re-design's cut)

| M | Name | Goal |
|---|---|---|
| M1 | The live ISO with network, plus the first real `ao`/`rang` verbs | Boots to a shell with Ethernet/Wi-Fi from the live medium (X21.1); `ao`/`rang` dispatch and the first few verbs (add, try, remove, command lookup) work against a throwaway root in the test harness |
| M2 | The installer producing a classic install in QEMU on a virtual disk | `installer run` partitions a qcow2, creates LUKS2+ext4 (D04.12), `apk add --root`s the base set, installs systemd-boot + `secureboot-hook`, seeds `/etc` as git (D04.14); the next boot reaches a login prompt from the disk |
| M3 | The reference laptop (core-hw, Wi-Fi, firmware selection) | `core-hw` boots on real hardware with Wi-Fi/Ethernet, picks `linux-firmware-<vendor>` packages by hardware detection (R02.7/X21.4), and the hardware matrix has real entries |
| M4 | The project apk repo, signing, updates, optional Secure Boot hook | The project's own signed apk repository (T09.12) publishes `stable`/`beta` branches (T11.18); `rang update` is an `apk` wrapper against it (T11.17); `secureboot-hook` re-signs the UKI on every kernel upgrade, end to end, with optional Secure Boot enrolment |
| M5 | The desktop meta package | `${PRODUCT_ID}-desktop` installs with `apk` into the root (not a pack, X21.4): sway, screenshots through the broker, the Wayland views renderer |
| M6 | Public beta | Signed ISO releases on GitHub, website, docs, `rang bug`, the release gate |
| M7 | v1.0 | The beta gate plus hardware evidence across >= 3 machines |

Dependency order between milestones is acyclic by construction: M1 (nothing to install yet) ->
M2 (needs M1's verbs and dispatcher) -> M3 (needs M2's installer to put `core-hw` on a disk) -> M4
(needs M2's installed system to have something to sign/update) -> M5 (desktop sits on top of a
working classic install, M2/M3) -> M6 (needs M4's signed releases) -> M7 (needs M6's beta soak).
M3 and M4 do not depend on each other and could run in parallel once M2 is done.

## Milestone task mapping and counts

Counts exclude retired (`[-]`) tasks and are best-effort (this mapping redistributes the old
M2/M3 task lists across the new M2/M3/M4 cut by content; a few single-task placements may move
after the independent review). "New" marks the 13 tasks added by this re-design
(`T02.14-16, T04.12-14, T08.10, T09.12-13, T10.11-12, T11.17-18`); "narrowed" marks the 2 tasks
kept with a reduced scope (`T04.11`, `T09.9`).

| New M | Count | Tasks |
|---|---|---|
| M1 | 32 | T01.1, T01.2, T01.6, T03.10, T02.1, T02.12, T04.10, T05.10, T05.2, T05.4, T05.9, T06.12, T03.11, T07.1, T05.5, T05.6, T07.2, T07.4, T10.2, T03.12, T06.1, T06.6, T06.8, T07.3, T07.5, T10.1, T10.10, T11.12, T11.13, T11.8, T01.3, T01.4 |
| M2 | 20 | T04.12 (new), T04.13 (new), T04.14 (new), T02.15 (new), T02.7, T08.1, T08.10 (new), T11.1, T11.3, T11.4, T11.15, T11.7, T04.5, T04.6, T10.4, T10.11 (new), T10.12 (new), T04.7, T04.11 (narrowed), T04.4 |
| M3 | 30 | T05.7, T06.3, T06.10, T06.11, T06.4, T06.7, T02.3, T02.8, T03.9, T03.1, T03.2, T03.3, T03.4, T03.5, T03.7, T03.8, T02.16 (new), T05.3, T05.8, T06.2, T06.5, T06.13, T08.2, T08.9, T10.3, T10.5, T10.6, T10.7, T11.2, T02.2 |
| M4 | 15 | T09.1, T09.2, T09.3, T09.4, T09.5, T09.6, T09.7, T09.9 (narrowed), T09.11, T11.5, T02.14 (new), T09.12 (new), T09.13 (new), T11.17 (new), T11.18 (new) |
| M5 | 8 (+1 retired) | T03.6, T07.6, T08.3, T05.1 \*, T07.7, T08.4, T08.5, T08.6, T08.7 |
| M6 | 8 | T01.5, T07.8, T07.9, T09.10, T10.8, T11.16, T11.11, T11.9 |
| M7 | 2 | T02.10, T10.9 |
| backlog v1.1 | 3 | T04.9, T09.8, T11.10 |

\* T05.1 (Chromium launcher on the apps sysroot) is retired (X21.6); the M5 slot it held is now
simply "Chromium ships as a plain Alpine package", which needs no dedicated task of its own —
carried here as a placeholder note, not counted.

Retired, not scheduled (14): T02.4, T02.5, T02.6, T02.9, T02.11, T02.13, T04.1, T04.2, T04.3,
T04.8, T05.1, T06.9, T11.6, T11.14. Kept as historical evidence in `tasks.md`/area files (status
`[-] Retired`), exempt from `check-plan.py`'s dependency/milestone rules.

## The first 10 tasks after approval

Already done and kept (evidence in `plan/tasks.md`): T01.6, T02.1, T02.12, T03.10, T04.10, T05.4,
T07.1, T08.8 (superseded by T08.10), T10.2; T05.9 is merged with its in-VM check pending on T03.12.
The ten below are the next ones whose dependencies are all done (computed from `plan/tasks.md`).

| # | Task | Why now |
|---|---|---|
| 1 | T03.12 core-vm network (udhcpc on eth0, user-mode NIC in the harness) | F14: gates every in-VM check that needs the network, and closes T05.9's pending check |
| 2 | T11.12 Privacy guard (check and pre-commit hook) | The repository is public: catch personal data before the next push |
| 3 | T09.2 Pin Alpine keys and the lockfile in `build.sh` | Supply chain of every later build; F13 groundwork |
| 4 | T05.2 `ao`, `ao try`, `ao rm` + user layer + replay | The first real package verbs on the live medium |
| 5 | T05.5 Commands generator and `cmd check` | Feeds `ao which` and the bash command-not-found suggestion (ruling 1.27) |
| 6 | T07.2 F6 fix in `view-core` | Open finding F6 |
| 7 | T09.12 The project's own apk repository | Every Rang OS component ships as an apk from it (X21.4) |
| 8 | T04.12 `os-data-init` for the classic layout | The first step of the installed-system layout (M2) |
| 9 | T01.3 Variant switch in the recipe | Needed before the installer builds core-hw and desktop |
| 10 | T10.1 CI KVM probe | Decides whether CI can run the VM tests |

Then, pushing straight into M2: T04.12 (`os-data-init` for the classic layout), T02.15 (mkinitfs
with `cryptsetup`), T02.14 (`secureboot-hook` end to end), T11.1 (installer CLI skeleton).

## Old roadmap (pre-1.24) mapped

Kept as history; this is the milestone cut that was current through task 0.5/0.6/0.7 and the
first M1 merges, before ruling 1.24 reopened Phase 0. It no longer describes what ships.

| Old M | Name | Tasks | Superseded by |
|---|---|---|---|
| M1 | v0.1: core-vm with the agent shell | 30 | mostly unaffected; folded into this roadmap's M1 above |
| M2 | v0.2: core-hw on the reference laptop | 35 | folded into this roadmap's M3 |
| M3 | v0.3: installer, LUKS, A/B updates, signing | 32 | split into this roadmap's M2 (installer/LUKS) and M4 (signing/updates); the A/B half is retired |
| M4 | v0.4: desktop pack | 9 | folded into this roadmap's M5 |
| M5 | public beta | 8 | folded into this roadmap's M6 |
| M6 | v1.0 | 2 | folded into this roadmap's M7 |

| Old plan item | Becomes | How |
|---|---|---|
| 3.1 autologin + agent window | T08.8 (retired) -> T08.10 | `rang session` on demand, not a boot-time tmux session (ruling 1.25, X21.8) |
| 3.2 Claude Code on musl | T06.1 | `apk add --root` from Anthropic's repo, not the apps sysroot |
| 4.1 `/data` | T04.10 (live/test only) + T04.12 (installed root) | split by the re-design: one is test-harness persistence, the other the real LUKS2+ext4 root |
| 4.2 `rebuild` | T02.13 (retired) | superseded by `secureboot-hook` (T02.14), no agent-triggered rebuild any more |
| 4.2b add/try/remove | T05.2 | unaffected |
| 4.3 fallback on a broken build | T02.6 (retired) | no A/B slot to fall back to; recovery is T04.14 (live-USB rescue) |
| 4.4 agent rebuilds the OS | T06.9 (retired) | superseded by the automatic `secureboot-hook` |
| 6.1/6.2 podman, distrobox, `.deb` boxes | T05.3 | unaffected |
| 7.1 desktop variant | T02.8 + T03.6 + T08.3 | unaffected |
| 7.3 Chrome in a box | T05.1 (retired) | Chromium is a plain Alpine package now (X21.6) |

## Dependency order and how it was checked

Every task in `plan/tasks.md` has a `Depends:` line of T-ids (or `none`). `python3
plan/check-plan.py` (1) parses tasks.md and compares its ids with the area files, (2) requires
Depends, Done-check and Out of scope on each non-retired task, (3) runs Kahn's topological sort
over all Depends edges and fails on any cycle, (4) fails when a non-retired task depends on a
task of a later milestone (using tasks.md's own `[M#]` tags, not this document's), (5) skips
rules (3)/(4) for `[-]` Retired tasks, which must still exist in both tasks.md and an area file.
Result as of this consolidation: 133 tasks in tasks.md, 133 in the area files, topological order
covers all 133, `RESULT OK`.
