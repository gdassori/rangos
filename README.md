# Rang OS

Rang OS (codename **Betta**) is a small, agent-first Linux distribution built on Alpine Linux.
The design (see `plan/`):

- The whole system is one UKI that runs from RAM (signed, with A/B updates, from milestone M3);
  your data lives on `/data` (LUKS2-encrypted on installed systems).
- The OS rebuilds itself from a recipe (`recipe.conf`): change the recipe, rebuild, reboot.
- The login shell is an agent session: Claude Code with your own subscription login, or `smith`,
  a small built-in agent for local models and other providers.
- `ao` installs software: Alpine packages, big apps in an apps sysroot on `/data`, `.deb` packages
  in Debian boxes, and developer tools through mise.
- `vw` renders small views (TUI or Wayland) on top of command-line tools, so the agent can build a
  UI for a task with very few tokens.

Status: early development (milestone M1). Today it builds a ~21 MB UKI that boots in QEMU in
about 2 s, with `rang`, `ao`, `vw`, a tmux agent session and an optional `/data` disk. No installer,
no network in the VM image and no agent installed yet.

## Build and run

Requirements: Docker and `/dev/kvm`. Nothing is installed on the host.

```sh
./build.sh all        # out/rangos.efi (UKI) and out/rangos.iso
test/boot.sh out/rangos.efi
./vm                  # interactive boot, exit with Ctrl-A X
```

## Plan

The design and the task list live in [`plan/`](plan/): start with
[`plan/proposal.md`](plan/proposal.md), [`plan/design/00-index.md`](plan/design/00-index.md) and
[`plan/tasks.md`](plan/tasks.md).

## License

Apache-2.0, see [LICENSE](LICENSE).
