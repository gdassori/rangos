# Rang OS - proposal

Rewritten 2026-12-24 for the consolidated design. Detail lives in `plan/design/` (index:
`00-index.md`); decisions that cut across areas are X1-X17 in `00-cross-area.md`.

## Goal

A small, signed, agentic Linux for developers' x86_64 laptops (codename Betta for the first
line). The agent is the shell, the whole system is one verified file booted into RAM, and
everything personal lives on one encrypted partition. Alpine userland, musl, OpenRC.

## Pillars

- **One signed image, root in RAM.** A UKI plus dm-verity packs on the ESP (kernel modules,
  firmware, desktop, boxes). Reboot returns to a known good system. A/B slots with boot
  counting roll back a bad update without anyone at the keyboard.
- **The agent is the shell.** Claude Code on the user's own subscription; a second, very light
  agent for the local model and other providers (X17). The agent runs as the user and asks
  before root through `rang priv` (a broker on a console it cannot reach); it has no doas rights.
- **Persistence is opt-in and encrypted.** `/data` is LUKS2; home, recipe, models, boxes and
  apps live there. Backups with restic.
- **Software the easy way.** `ao` installs from Alpine, a Debian box (`.deb`), the `/data`
  apps sysroot (Chromium) or mise; the recipe records it. Command-not-found never calls a cloud
  model by itself.
- **The OS rebuilds itself.** The recipe is a git repo; `rang rebuild` makes a locally signed
  image; two releases back are always bootable.
- **Views.** Agent-written UIs over CLIs as small readable files (`vw`, TUI first, then Wayland).
- **Nothing leaves the machine unless the user opts in.** Telemetry is off by default and
  enumerable; one schema file is the contract.
- **Measured, not claimed.** Size, boot time and RAM are budgets enforced as tests.

## Variants and channels

`core-vm` (linux-virt, CI and VMs), `core-hw` (linux-lts + packs, TTY), `desktop` (sway, foot,
grim, PipeWire, Bluetooth, Chromium on `/data`). Channels `stable` and `beta`; SemVer.

## Non-goals for v1.0

- ARM, RISC-V, legacy BIOS, multi-user, fleets, mobile.
- A custom kernel, an own package repository, Flatpak (revisit after v1.0).
- GUI apps beyond the browser, terminal and views; non-English UI (i18n-ready only).
- Hibernation, TPM2 unlock and a hardware root-key token (designed for v1.1).
- Screen reader support (documented for v1.1).
- Hosting models or a cloud agent service; strong isolation between boxes.
