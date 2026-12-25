# Decided questions (all areas, deduplicated)

All 29 decided on 2026-12-24 by ruling 1.23 (the user answered "ok" to the recommendations).
Each row keeps the question, options, the recommendation (first option unless stated), the
decision taken and what it blocked. Grouped by the milestone that needed the answer first
(milestones in `12-roadmap.md`). Closed earlier, before ruling 1.23, by other rulings: Q02.2 (X6),
Q06.2 (X4), Q06.3, Q06.4 and Q06.5 (X17, rulings 1.21-1.22: the light agent is our own, `smith`),
Q07.2 (X1). Questions raised by the consolidation itself are QR1, QN1 and QC4/QC7/QC18 (the three
conflicts of `00-conflicts.md` the orchestrator left to the user, C4/C7/C18). Questions raised by
the independent review (task 0.6, `14-review.md`) are QV9 and QV15 (00-cross-area X19). The
consequences of ruling 1.23 that change the design are recorded in `00-cross-area.md` X20.

## Needed before M1 (v0.1)

| Id | Question | Options | Recommendation | Decision | Blocks |
|---|---|---|---|---|---|
| QR1 | Is the self-rebuild loop (`rang rebuild`, A/B slots, agent rebuilds the OS) part of v0.1, or does it land in M3 as the roadmap now has it? | (a) M3, v0.1 ships the agent shell, `ao`, views and cnf; (b) pull T02.6 and T02.13 into M1 (needs the lts UKI, T02.3) | (a): A/B needs the signed loader chain, which belongs with the installer | Decided 2026-12-24 (ruling 1.23): (a) self-rebuild in M3 | T02.6, T02.13, T06.9 (M1 vs M3) |
| Q11.1 | Contribution sign-off: DCO or CLA? | DCO / CLA | DCO | Decided 2026-12-24 (ruling 1.23): DCO | T11.8 |
| Q10.2 | If free GitHub runners lack KVM, accept a self-hosted runner on a maintainer machine (nightly and release jobs only) or pay for larger runners? | self-hosted for nightly/release / paid larger runners / TCG for virt only | self-hosted, never for fork PRs | Decided 2026-12-24 (ruling 1.23): self-hosted runner, nightly/release only, never for fork PRs | T10.1, T10.4 |
| Q01.1 | Support window for security patches. | current + previous minor / current only | current + previous minor | Decided 2026-12-24 (ruling 1.23): current + previous minor | T01.4 docs, T11.8 `SECURITY.md` |

## Needed before M2 (core-hw on the reference laptop)

| Id | Question | Options | Recommendation | Decision | Blocks |
|---|---|---|---|---|---|
| Q10.1 | Reference laptop: the maintainer's current laptop or a dedicated used one? | current / dedicated used | current | Decided 2026-12-24 (ruling 1.23): the maintainer's current laptop | T03.8, T11.2, T02.10 |
| Q02.1 | Ship the `core-vm` image as a public artifact or CI-only? | public / CI-only | public | Decided 2026-12-24 (ruling 1.23): public artifact | T02.8, T11.5 |
| QC4 | One service stack (eudev, dbus, NM, elogind, greetd) in every variant (X10), or a minimal `core-vm` (mdev, udhcpc) to keep the 2.0 s boot gate (X8)? (00-conflicts C4) | (a) one stack everywhere; (b) minimal `core-vm` until T03.2 measures | (b): a minimal `core-vm`; CI faithfulness comes from the core-hw tests, not from running the full stack in the fast CI variant. Evidence: NM+eudev measured 3.1 s and a 16.9 MB initrd (0.2 W2 spike) | Decided 2026-12-24 (ruling 1.23): (b) minimal `core-vm` (mdev, udhcpc); full stack in core-hw and desktop | T03.2, T03.9 |
| Q05.2 | Default box image. | `debian:trixie` / Ubuntu LTS | `debian:trixie` (matches the popcon/Contents data) | Decided 2026-12-24 (ruling 1.23): `debian:trixie` | T05.3, T05.5 |
| Q05.1 | May a pending-change count trigger an unattended rebuild? | never / offer at shutdown / automatic | offer at shutdown, never automatic | Decided 2026-12-24 (ruling 1.23): offer at shutdown, never automatic | T05.2, T02.13 |
| Q06.1 | Password for every root approval, or silent for allowlisted rules? | password every time / password only for non-allowlisted | password only for non-allowlisted, all logged | Decided 2026-12-24 (ruling 1.23): password only for non-allowlisted, all logged | T06.2 |
| Q03.1 | NetworkManager connectivity check (captive portal). | periodic probe / probe on new SSID against a static project file / off | probe on new SSID; live image uses the periodic probe | Decided 2026-12-24 (ruling 1.23): probe on new SSID (installed); periodic probe on the live image | T03.9, T03.3 |

## Needed before M3 (installer, LUKS, A/B, signing)

| Id | Question | Options | Recommendation | Decision | Blocks |
|---|---|---|---|---|---|
| Q04.1 | Installer modes. | whole disk only / whole disk + free space only | both | Decided 2026-12-24 (ruling 1.23): both, whole-disk and free-space | T04.2, T11.1, T11.3 |
| Q04.2 | Recovery key at install. | mandatory / optional / off | mandatory (retyped once) | Decided 2026-12-24 (ruling 1.23): mandatory, retyped once | T04.2, T11.3 |
| QC7 | USB stick: a `dd`-able ISO only for v1.0, or also encrypted persistence on the stick? (00-conflicts C7) | (a) `dd` only for v1.0, persistence later; (b) ship persistence in v1.0 (04 D04.9) | (a): `dd` only for v1.0, persistence later; T04.7 follows this answer | Decided 2026-12-24 (ruling 1.23): (a) `dd`-able ISO only for v1.0; persistence later | T04.7 |
| Q08.1 | Autologin after the LUKS unlock. | yes when `/data` is encrypted, else no / never | yes when encrypted | Decided 2026-12-24 (ruling 1.23): yes when `/data` is encrypted, else no | T08.1 |
| Q09.1 | Keep the Microsoft UEFI CA in `db` by default. | keep, flag to drop / drop / ask | keep, `--no-microsoft` flag | Decided 2026-12-24 (ruling 1.23): keep by default, `--no-microsoft` flag | T09.4, T02.7, T11.1 |
| Q09.2 | Who holds the root-key backups. | one owner, two sticks / two maintainers / hardware token | one owner with two sticks for v1.0; second maintainer and a token before public 1.0 | Decided 2026-12-24 (ruling 1.23): one owner, two sticks for v1.0 | T09.7, T11.5 |
| Q11.2 | Allow skipping the network step in the installer. | allow with a warning / require | allow with a warning | Decided 2026-12-24 (ruling 1.23): allow, with a warning | T11.1, T11.3 |
| QC18 | Should the live ISO carry the Claude Code `agent` pack (296 MiB)? (00-conflicts C18) | (a) ship it; (b) leave it out: the ISO carries `smith` (small, in the core), and the installer downloads the hash-pinned `agent` pack once the network is up | (b): keeps the ISO near its budget, and Claude Code needs the network to log in anyway; refines X3 | Decided 2026-12-24 (ruling 1.23): (b) no `agent` pack on the live ISO; installer downloads it, hash-pinned, once the network is up | T02.9, T10.8 (ISO budget) |
| QV9 | When a manifest lists revoked UKI hashes, should the system apply the UEFI `dbx` update automatically, or prompt? (independent review R9) | (a) prompt, with a status-line nudge and `rang sb revoke` behind a confirm; (b) automatic | (a): a wrong `dbx` entry can make the machine unbootable | Decided 2026-12-24 (ruling 1.23): (a) prompt, with the `key-use` broker approval | T11.14 |

## Needed before M4 (desktop pack)

| Id | Question | Options | Recommendation | Decision | Blocks |
|---|---|---|---|---|---|
| Q07.1 | If egui misses the budget on the desktop variant: ship the TUI inside foot, or hold the desktop? | TUI in foot / hold | TUI in foot | Decided 2026-12-24 (ruling 1.23): TUI in foot | T07.7 |
| Q08.2 | Portals (`xdg-desktop-portal`, `-wlr`) in desktop v1.0? | v1.0 / v1.1 | v1.0 if the delta is under 15 MB xz (T08.4), else v1.1 | Decided 2026-12-24 (ruling 1.23): v1.0 if the delta is under 15 MB xz, else v1.1 | T08.4 |
| Q08.3 | Screen reader at v1.0. | none / TTY only (espeakup) / TTY and desktop | none for v1.0, TTY only as a v1.1 milestone, said on the website | Decided 2026-12-24 (ruling 1.23): none in v1.0; TTY only (espeakup) as a v1.1 milestone | none in v1.0; website text (T11.11) |
| Q05.3 | Revisit Flatpak after v1.0? The user asked on 2026-12-24 whether Flatpak replaces the `.deb` wrapper. | no, `ao --deb` over distrobox stays / revisit on demand / adopt now | revisit on demand by issue count; Flatpak stays out of v1.0 (D05.5) | Decided 2026-12-24 (ruling 1.23): revisit on demand by issue count; Flatpak stays out of v1.0 | T05.3 scope only |

## Needed before M5 (public beta)

| Id | Question | Options | Recommendation | Decision | Blocks |
|---|---|---|---|---|---|
| Q01.2 | Release cadence. | a minor every 3 months / aligned to Alpine's two yearly releases | every 3 months | Decided 2026-12-24 (ruling 1.23): every 3 months | T01.4, T10.8 |
| Q07.3 | Gallery signatures at v1.0. | no / required | no (views are shown before use) | Decided 2026-12-24 (ruling 1.23): no signatures required | T07.8 |
| Q11.3 | Telemetry operator. | project-owned VPS / managed serverless endpoint | project-owned VPS | Decided 2026-12-24 (ruling 1.23): project-owned VPS; moot until v1.1 (QV15 defers the backend) | T11.10 |
| QV15 | Telemetry backend for v1.0: a self-hosted `telemetryd` in M5, or defer it to v1.1 with the client shipped off and a `rang bug` report that opens a prefilled issue? (independent review R15) | (a) `telemetryd` in M5; (b) defer to v1.1, `rang bug` prefilled issue in v1.0 | (b): defer to v1.1; the opt-in ruling (D01.9) is respected either way | Decided 2026-12-24 (ruling 1.23): (b) defer `telemetryd` to v1.1; ship `rang bug` in v1.0 | T11.10 |

## Not tied to a milestone

| Id | Question | Options | Recommendation | Decision | Blocks |
|---|---|---|---|---|---|
| QN1 | Codename theme for later release lines (ruling 1.19 gave Betta, a Thai animal; 01 proposes Thai wildlife). | Thai wildlife / Thai words in general / letters A-Z of fish / none, decide per release | Thai wildlife, one name per minor line | Decided 2026-12-24 (ruling 1.23): Thai wildlife, one name per minor line | nothing before the second line (post-1.0) |

## Open after the re-design (2026-12-24, rulings 1.24-1.29)

Genuinely open questions left by the classic-Alpine re-design's area files, not yet decided by
the user. Each has options and a recommendation, same convention as above.

| Id | Question | Options | Recommendation | Blocks |
|---|---|---|---|---|
| Q11.4 (decided 2026-12-24, ruling 1.30: no cache) | Should the installer ISO carry a cached copy of the base `apk` package set (`alpine-base`, `linux-lts`, `mkinitfs`, `cryptsetup`, `e2fsprogs`, `systemd-boot`, `secureboot-hook`, `${PRODUCT_ID}-base`), so the classic install works fully offline, or require network the same way the install already does for agent/desktop steps? | (a) no cache, network required for install (simplest; matches ruling 1.18's "network at install time"; blocks a fully offline install); (b) cache the base set (measured 2026-12-24: ~1.0-1.2 GiB uncompressed before firmware trimming, T02.16) on the ISO as a local apk repository the installer tries first, falling back to network | (a) for v1.0: ruling 1.18 already commits to network at install time, and a local-repo cache adds real ISO size; revisit once T02.16 has a firmware-trimmed number | T11.1, T02.16 |
| QX1 (decided 2026-12-24, ruling 1.30: automatic local hint) | Does bash's `command_not_found_handle` print the local `ao which` suggestion automatically (an earlier orchestrator proposal under ruling 1.27), or must the user always type the lookup explicitly? | (a) automatic print on a missing command, purely local, no network, no agent; (b) explicit lookup only (`ao which <cmd>`), nothing on a plain miss | (a): keep the automatic print, but local-only, and never an agent. This is what ruling 1.27 already settled ("bash's `command_not_found_handle` calls the same local lookup and prints the suggestion, never an agent", X4) — recorded here mainly to close the loop on the orchestrator's original open framing of the question | T05.6 |

## Open after ruling 1.36 (2026-12-25, the launcher as the default surface)

Raised by T08.11 (`08-session-ui.md` D08.10). Not decided by the user yet. Decided without a question, because
an earlier ruling already settles them: free text goes to the agent only on an explicit Enter (X4); nothing
installs without a keypress (ruling 1.27, D05.6); if the native desktop skin misses its budget the text skin in
a foot window ships (Q07.1's answer, applied by analogy); bash stays the account's login shell (ruling 1.26).

| Id | Question | Options | Recommendation | Blocks |
|---|---|---|---|---|
| Q08.4 | On the TTY variants (`core-hw`, `core-vm`), is the launcher also what vt1 shows after login, in place of the bare `bash -l` prompt of X21.8/D08.1? | (a) yes: greetd starts `session-tty`, which runs the launcher and falls back to `bash -l` if it fails; a shell is one key away (`M-Enter`); the account's shell in `/etc/passwd` stays bash, so ssh and the serial console are unchanged; (b) no: the TTY variants keep the bare bash prompt, the launcher is the desktop's default surface only and is `rang launcher` elsewhere | (a): ruling 1.36 says "default dell'OS" (default of the OS), not of the desktop, and two of the three variants have no desktop | T08.15 (retired if (b)) **Decided 2026-12-25 (ruling 1.38): (a).** |
| Q08.5 | Which key opens the launcher on the desktop? The approved table (D08.9) has launcher `Mod+d`, agent window `Mod+Space`; on the TTY it is the other way round (`M-Space` launcher, `M-a` agent). | (a) `Mod+Space` launcher, `Mod+a` agent window, `Mod+d` kept as a second launcher binding: the same letters on both variants, and the most reachable key goes to the default surface; (b) keep the table as approved | (a) | the binding in T08.18 only **Decided 2026-12-25 (ruling 1.38): (a).** |
| Q08.6 | Does the launcher get a name of its own? | (a) no: the verb is `rang launcher`, the binary `os-launcher`; (b) a short name chosen by the user, in the line of `ao` and `smith`, used after a collision check like T05.10 | (a) until the user gives a name; a later rename touches one binary and one verb | nothing **Decided 2026-12-25 (ruling 1.38): (a).** |

