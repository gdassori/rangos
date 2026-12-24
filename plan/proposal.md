# Rang OS - proposal

Rewritten 2026-12-24 for the classic-Alpine re-design (rulings 1.24-1.29, cross-area decision
X21). Supersedes the RAM-root/A/B version of this file (2026-12-24, earlier the same day). Detail
lives in `plan/design/` (index: `00-index.md`); decisions that cut across areas are X1-X21 in
`00-cross-area.md`.

## Goal

A small, signed, agentic Linux for developers' x86_64 laptops (codename Betta for the first
line), installed like a normal distro: a mutable Alpine root on one encrypted partition, with an
AI agent available as a program the user starts, not as the login shell. Alpine userland, musl,
OpenRC; bash is the login shell and the agents' command executor (busybox `sh` stays `/bin/sh`
for system scripts).

## Pillars

- **A classic, mutable Alpine install.** One ext4 root on LUKS2 (no snapshots), `apk upgrade` in
  place against Alpine's stable branch plus the project's own signed apk repository. No RAM root,
  no A/B slots, no image-based self-rebuild on the installed system. Recovery is the live USB plus
  `rang backup` of user data, not a rollback slot.
- **The agent is a program, not the shell.** Claude Code on the user's own subscription, installed
  with `apk` from Anthropic's own repository straight into the root; a second, very light agent
  (`smith`) for the local model and other providers (X17). The agent runs as the user and asks
  before root through `rang priv` (a broker on a console it cannot reach); it has no doas rights.
  `rang session` starts an on-demand tmux layout; there is no boot-time agent session.
- **Persistence is the root itself.** `/home` lives on the same encrypted ext4 root as everything
  else; there is no separate `/data` partition. Backups with restic (`rang backup`).
- **Software the easy way.** `ao` installs from Alpine, a Debian box (`.deb`), an optional `bwrap`
  sandbox for untrusted apps, or mise; `/etc` (including `/etc/apk/world`) is a git repository `ao`
  keeps current. An explicit lookup (`ao which <cmd>`) resolves a missing command; bash's
  `command_not_found_handle` calls the same local lookup and prints the suggestion, never an agent.
- **The kernel rebuilds and signs itself.** An apk trigger (`secureboot-hook`) rebuilds and signs
  the UKI on every kernel upgrade; Secure Boot with the project's own keys is optional.
- **Views.** Agent-written UIs over CLIs as small readable files (`vw`, TUI first, then Wayland).
- **Nothing leaves the machine unless the user opts in.** Telemetry is off by default and
  enumerable; one schema file is the contract.
- **Measured, not claimed.** Size, boot time and RAM are budgets enforced as tests.

## Variants and channels

The **live/installer medium** keeps today's RAM-root UKI (installer and rescue system only,
X21.1): `core-vm` (linux-virt, CI and VMs), `core-hw` (linux-lts, TTY), `desktop` (sway, foot,
grim, PipeWire, Bluetooth). The **installed system** is a classic Alpine "sys" install (X21.2),
with `${PRODUCT_ID}-base` and, if chosen, `${PRODUCT_ID}-desktop` as plain apk meta packages, not
pack variants. Channels `stable` and `beta` are branches of the project's own apk repository, not
image tags; SemVer for the project's own packages and for the live/installer ISO.

## Non-goals for v1.0

- A RAM-root installed system, A/B slots, image-based self-rebuild, or a build-serial rollback
  index on the installed system (ruling 1.24/1.28 explicitly reopened and rejected these).
- ARM, RISC-V, legacy BIOS, multi-user, fleets, mobile.
- A custom kernel, Flatpak (revisit after v1.0).
- GUI apps beyond the browser, terminal and views; non-English UI (i18n-ready only).
- Hibernation, TPM2 unlock and a hardware root-key token (designed for v1.1).
- Screen reader support (documented for v1.1).
- Hosting models or a cloud agent service; strong isolation between boxes.
