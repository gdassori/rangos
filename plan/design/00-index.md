# Complete design (Phase 0)

Started 2026-12-22 at the user's request: "la prima cosa che dobbiamo fare con questa
campagna e' una estesa progettazione, totale, a copertura completa" [the first thing
this campaign must do is an extensive, total design with complete coverage]; "vai con
la fase 0, progettazione completa" [go with phase 0, complete design].
Time-box: one working session (2026-12-22). M0 approved 2026-12-24 (ruling 1.23: all 29
`13-questions.md` questions decided as recommended). Execution reached milestone M1, then **Phase 0
reopened 2026-12-24 (rulings 1.24-1.29): classic Alpine install, bash login shell, explicit command
lookup, ext4 on LUKS2, the recipe builds only the live/installer ISO.** Areas 1-11 re-designed
against cross-area decision X21 (`00-cross-area.md`); the re-design is consolidated into this index,
`tasks.md`, `12-roadmap.md`, `13-questions.md` and `00-conflicts.md` as of 2026-12-24, and awaits the
independent review and the user's approval before execution resumes.

`plan/design.md` (D1-D8 and the user rulings) and `plan/proposal.md` are the input.
Where an area file contradicts them, the area file wins, and it says so explicitly. `00-cross-area.md` (X1-X17) wins over both.

| # | Area | File | Owner | Re-design status (2026-12-24) |
|---|---|---|---|---|
| 1 | Product: vision, users, principles, non-goals, name, license, channels | 01-product.md | W4 | re-designed |
| 2 | Boot and image: UEFI -> UKI, the live/installer medium's RAM root (A/B, packs, rollback) plus the installed system's own boot chain (one signed UKI, no RAM root, `secureboot-hook`), recipe format, versioning | 02-boot-image.md | W1 | re-designed |
| 3 | Base system: services, users/permissions, networking, time, logs, power, audio, hardware and firmware; bash as the login shell | 03-base-system.md | W2 | re-designed |
| 4 | Storage: the installed system's LUKS2+ext4 root (no separate `/data`), the live medium's own `/data` test disk, backup/restore, installer disk layout | 04-storage.md | W1 | re-designed |
| 5 | Software: add/try/remove on the installed `/etc` git repo, boxes (.deb), mise, commands DSL + explicit command lookup, external repos, the optional `bwrap` sandbox | 05-software.md | W3 | re-designed |
| 6 | Agent layer: Claude Code (plain `apk` install, login), local model + online/offline routing, OS skills/context, agent permissions and sandbox, token/cost budget, privacy | 06-agent.md | W3 | re-designed |
| 7 | Views: renderers, catalogue, agent skill, evolution, security (F6) | 07-views.md | W4 | not re-designed; mechanical `/data` path fix only (00-conflicts C29) |
| 8 | Session and UI: bash TTY login + `rang session` (on-demand tmux) or greetd+sway, graphics, launcher, notifications, screenshots, keybindings | 08-session-ui.md | W2 | re-designed |
| 9 | Security: threat model, secrets, supply chain, image signing, Secure Boot (`secureboot-hook`), the project's own apk repository, updates | 09-security.md | W1 | re-designed |
| 10 | Quality: test harness (incl. `--disk` installed-system boot mode), CI with KVM, test matrix, hardware lab, recovery test | 10-quality.md | W4 | re-designed |
| 11 | Distribution: installer (classic Alpine install)/USB writer, first run, apk update hosting, website, docs, contributing | 11-distribution.md | W4 | re-designed |
| 12 | Roadmap: the new M1-M7 milestone cut; regenerated tasks.md | 12-roadmap.md | consolidation | re-designed |
| 13 | Open questions of all areas, deduplicated, by urgency | 13-questions.md | consolidation |
| - | Cross-area decisions X1-X17 (binding) | 00-cross-area.md | orchestrator |
| - | Conflicts and gaps not covered by X1-X17 | 00-conflicts.md | consolidation |
| 1a | Product name study (decided: Rang OS) | 01a-name.md | W5 |
| 15 | Independent review at the exit of M1 and M2 (T10.10, 2026-12-28) | 15-review-m1-m2.md | fresh reader |

## Template for every area file

```
# <N>. <Area>
## Scope            what this area covers, and what it leaves to other areas (by number)
## Binding inputs   user rulings and existing decisions that constrain it (quote + ref)
## Decisions        D<NN>.<k> <title>
                    - Decision.  - Why.  - Rejected alternatives (one line each, why).
                    - Evidence: a measured number with the command that produced it, a
                      spike result, or a source URL. Otherwise write "estimate" and add
                      the spike as a task.
## Interfaces       what this area provides to or needs from other areas (by D-id)
## Risks            R<NN>.<k>: likelihood, impact, mitigation
## Open questions   Q<NN>.<k>: a closed question for the user, options, recommendation
## Tasks            T<NN>.<k> title. Depends / Done-check (commands + expected result) /
                    Out of scope. One repository, one branch, one brief each.
```

Rules: English only. Never hard-code the product name (prose says Rang OS, `PRODUCT_ID` in
code; CLIs: `rang` system, `ao` packages, `vw` views). Every claim is either backed by evidence or marked "estimate". No personal data.
