# Rang OS

Rang OS (codename **Betta**) is a small, agent-first Linux distribution built on Alpine Linux.
The design (see `plan/`; being revised, see `plan/tasks.md`):

- A classic Alpine install on an encrypted disk, installed from a live ISO with networking.
- A Korn shell login; agents (Claude Code with your own subscription login, or `smith`, a small
  built-in agent for local models and other providers) are programs you start, not the shell.
- `ao` installs software: Alpine packages, big apps in an apps sysroot on `/data`, `.deb` packages
  in Debian boxes, and developer tools through mise.
- `vw` renders small views (TUI or Wayland) on top of command-line tools, so the agent can build a
  UI for a task with very few tokens.

Status: early development. Today `build.sh` produces a ~21 MB live image (UKI + ISO) that boots
in QEMU in about 2 s, with `rang`, `ao` and `vw`. No installer, no network in the VM image and no
agent installed yet. The system architecture is being re-designed (classic Alpine on disk).

## Build and run

Requirements: Docker and `/dev/kvm`. Nothing is installed on the host.

```sh
./build.sh all        # out/rangos.efi (UKI) and out/rangos.iso
test/boot.sh out/rangos.efi
./vm                  # interactive boot, exit with Ctrl-A X
```

Alpine packages are installed only with the signing keys pinned in `keys/alpine/` (never the
build container's own `/etc/apk/keys`), checked against `keys/alpine/SHA256SUMS` before anything
is fetched. The exact package set is pinned in `recipe.lock`; `./build.sh rootfs` fails if the
resolved set drifts from it (name, version or sha256). `./build.sh lock` is the only normal way to
update the lockfile; `LOCK_UPDATE=1 ./build.sh rootfs` regenerates it in place instead of failing.

## Commands database

`tools/gen-commands/run.sh` generates the commands database into `commands/generated/`: one line
per command (`htop apk htop "..."`) that says how to get a command that is missing, in the DSL
checked by `vw cmd check`. It reads five public inputs, pinned by checksum in
`commands/SOURCES.lock`; hand-written entries live in `tools/gen-commands/overrides.cmd`.
Credits: the command descriptions come from [tldr-pages](https://github.com/tldr-pages/tldr)
(CC BY 4.0); `commands/ATTRIBUTION` lists every input and its terms.

## Plan

The design and the task list live in [`plan/`](plan/): start with
[`plan/proposal.md`](plan/proposal.md), [`plan/design/00-index.md`](plan/design/00-index.md) and
[`plan/tasks.md`](plan/tasks.md).

## CI and test reports

Every push and pull request runs `.github/workflows/vm.yml`: it builds the image, boots it
under QEMU/KVM, runs the serial smoke commands and the graphical desktop smoke test
(`test/smoke-desktop.sh`, sway + a browser against `https://github.com`, three
screenshots), and every test listed in `test/ci.list`. Runs on `main` publish their report
to GitHub Pages:

https://gdassori.github.io/rangos/

The site has the latest run, one page per run and the build history. A run shows its
result, the table of `test/ci.list` (pass/fail, duration and the number of `ok`/`FAIL`
checks of each test), a showcase captured in the booted image by `test/showcase.sh` (`vw`
on the example views as terminal screens, the help of `rang`, `ao` and `installer`, and an
installer plan for a blank disk), the desktop screenshots, the timings and the sizes of
the built artifacts. The history lists every published run, newest first, with the trend
of the timings and sizes across runs.

A run on any other branch only dry-runs the publish step: it generates and checks the
pages (`site/check.py`; a broken site fails the job) and keeps them as the `site-preview`
artifact of the workflow run, but never writes to the published site. The generator lives
in [`site/`](site/), keeps at most the latest 50 runs, and writes pages that load nothing
from any other site. Of a run's report only `run.json`, the screenshots it lists and the
showcase captures are published; console logs and anything else in the report are not
(`site/test.py` checks this without a VM).

## Privacy guard

This is a public repository. `scripts/privacy-check` scans tracked files for e-mail addresses,
personal home paths, tokens/secrets and internal host names, and fails on a hit; run
`scripts/install-hooks` once to wire it into `pre-commit` and `commit-msg`. See the header of
`scripts/privacy-check` for the classes, the allowlists and how to add a narrow, documented
exception (`privacy-check: allow` on the line) or a local-only denylist entry.

## License

Apache-2.0, see [LICENSE](LICENSE).
