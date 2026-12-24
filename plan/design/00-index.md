# Complete design (Phase 0)

Started 2026-12-22 at the user's request: "la prima cosa che dobbiamo fare con questa
campagna e' una estesa progettazione, totale, a copertura completa" [the first thing
this campaign must do is an extensive, total design with complete coverage]; "vai con
la fase 0, progettazione completa" [go with phase 0, complete design].
Time-box: one working session (2026-12-22). M0 approved 2026-12-24 (ruling 1.23: all 29
`13-questions.md` questions decided as recommended). Execution continues at milestone M1.

`plan/design.md` (D1-D8 and the user rulings) and `plan/proposal.md` are the input.
Where an area file contradicts them, the area file wins, and it says so explicitly. `00-cross-area.md` (X1-X17) wins over both.

| # | Area | File | Owner |
|---|---|---|---|
| 1 | Product: vision, users, principles, non-goals, name, license, channels | 01-product.md | W4 |
| 2 | Boot and image: UEFI -> UKI -> RAM root, hardware sidecar mount, A/B + rollback, reproducible builds, recipe format, versioning | 02-boot-image.md | W1 |
| 3 | Base system: services, users/permissions, networking, time, logs, power, audio, hardware and firmware sidecar contents | 03-base-system.md | W2 |
| 4 | Storage: /data layout, encryption, backup/restore, first-run creation, installer disk layout | 04-storage.md | W1 |
| 5 | Software: add/try/remove, boxes (.deb), mise, Flatpak, commands DSL + command-not-found, external repos | 05-software.md | W3 |
| 6 | Agent layer: Claude Code (musl, login), local model + online/offline routing, OS skills/context, agent permissions and sandbox, token/cost budget, privacy | 06-agent.md | W3 |
| 7 | Views: renderers, catalogue, agent skill, evolution, security (F6) | 07-views.md | W4 |
| 8 | Session and UI: TTY + tmux, graphics, launcher, notifications, screenshots, keybindings | 08-session-ui.md | W2 |
| 9 | Security: threat model, secrets, supply chain, image signing, Secure Boot, updates | 09-security.md | W1 |
| 10 | Quality: test harness, CI with KVM, test matrix, hardware lab | 10-quality.md | W4 |
| 11 | Distribution: installer/USB writer, first run, update hosting, website, docs, contributing | 11-distribution.md | W4 |
| 12 | Roadmap: v0.1 -> v1.0 milestones; regenerated tasks.md | 12-roadmap.md | consolidation |
| 13 | Open questions of all areas, deduplicated, by urgency | 13-questions.md | consolidation |
| - | Cross-area decisions X1-X17 (binding) | 00-cross-area.md | orchestrator |
| - | Conflicts and gaps not covered by X1-X17 | 00-conflicts.md | consolidation |
| 1a | Product name study (decided: Rang OS) | 01a-name.md | W5 |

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
