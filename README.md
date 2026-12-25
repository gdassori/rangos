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
in QEMU in about 2 s, with `rang`, `ao`, `vw` and the installer (see "Install" below). No agent
is installed yet. The system architecture is being re-designed (classic Alpine on disk).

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

`./build.sh all` also writes `out/rangos.cdx.json`, a CycloneDX 1.5 SBOM of the image
(`./build.sh sbom` regenerates it alone, `scripts/sbom` is the generator): every installed apk
package with its licence and the SHA-256 of its `.apk`, and the crates of `cli/` and `views/`.
The same inputs give the same bytes; the only timestamp is `SOURCE_DATE_EPOCH`, when it is set.
It describes the image as built: packages installed on a machine afterwards are not in it.

The recipe builds one of three variants of the live image, chosen by `VARIANT` (`recipe.conf`
lists them in `VARIANTS` and says what each one changes: kernel, packages, services, lockfile):

| Variant | For | Kernel |
|---|---|---|
| `core-vm` (the recipe's default) | VMs and CI | `linux-virt` |
| `core-hw` | laptops, no graphics session | `linux-lts` |
| `desktop` | laptops with a Wayland session: `core-hw` plus the session packages | `linux-lts` |

```sh
VARIANT=core-hw ./build.sh efi    # out/core-hw/rangos.efi
VARIANT=core-hw ./build.sh lock   # recipe/core-hw.lock
VARIANT=core-hw ./build.sh sbom   # out/core-hw/rangos.cdx.json
```

The recipe's own variant builds into `out/`, any other into `out/<variant>/`. `./build.sh check`
rejects a value that is not in `VARIANTS`, and every build command runs the same checks on the
recipe before it builds. The image says which variant it is in `VARIANT_ID` of
`/etc/os-release`. The tests run in `core-vm`; they build `core-hw` and `desktop` and boot each
once, no more: those two carry no firmware and no hardware module set yet.

The recipe also carries the version and the channel of the release it builds
(`PRODUCT_VERSION`: `X.Y.Z`, or `X.Y.0-beta.N` for a beta; `CHANNEL`: `stable` or `beta`), and
the image says them in `VERSION`, `VERSION_ID` and `CHANNEL` of `/etc/os-release`.
[`docs/versions.md`](docs/versions.md) has the scheme, what the build refuses, and the dates of
the pinned Alpine branch.

## Install

The live image is the installer. Its first console starts the wizard
(`/usr/libexec/os/installer-wizard`), which waits for Enter before it does anything; the second
console (Ctrl-Alt-F2) is a root shell. The wizard is seven views, shown one after the other by
`vw run`, in `/usr/share/<product id>/installer`:

| Step | View | What it asks |
|---|---|---|
| 1 | `network.view` | nothing if Ethernet is up; the install needs the network |
| 2 | `disk.view` | the disk: select it, then type its name. The medium the system runs from is not listed |
| 3 | `luks.view` | the disk passphrase |
| 4 | `user.view` | the one account: name, password, hostname |
| 5 | `agent.view` | nothing yet: the agent is set up on the installed system (`rang agent start`) |
| 6 | `model.view` | nothing yet: no local model is offered |
| 7 | `install.view` | a confirmation that shows the exact command, then the install runs |

The views hold no logic: each line of them calls `installer` (`/usr/sbin/installer`), which
checks every answer and refuses what is wrong, with the reason on the screen. Nothing on any
disk changes before the confirmation of step 7. The disk is chosen by typing its own name
while its row is selected; any other name is refused, and the install checks the pair again.
The disk is always encrypted (LUKS2). The passphrase and the account password are asked on a
plain screen between two views, twice, without echo: they are never on a command line. The
recovery key the install makes is shown once, in the last view, and kept nowhere else. The
answers live in `/run/installer`, in memory: a restart forgets them.

Without the wizard, from the shell of the live image:

```sh
installer plan --disk /dev/vda              # what would be erased and created; changes nothing
installer run --answers answers.toml        # a scripted install (test/answers.toml is an example)
installer help                              # every verb, the answers file, the steps
/usr/libexec/os/installer-wizard answers.toml   # the wizard, with the account taken from a file
```

The wizard takes the account, the hostname and the two secret files from an answers file,
never the disk. The Wi-Fi part of step 1 needs `nmcli`, which the image does not carry yet:
today the install needs a wired network.

## Plan

The design and the task list live in [`plan/`](plan/): start with
[`plan/proposal.md`](plan/proposal.md), [`plan/design/00-index.md`](plan/design/00-index.md) and
[`plan/tasks.md`](plan/tasks.md).

## CI and test reports

Every push and pull request runs `.github/workflows/vm.yml`: it builds the image, boots it
under QEMU/KVM, runs the serial smoke commands and the graphical desktop smoke test
(`test/smoke-desktop.sh`, sway + a browser against `https://github.com`, three
screenshots), and every test listed in `test/ci.list` and its drop-ins `test/ci.d/*.list`
(a new test adds a file there, one per task). Runs on `main` publish their report to
GitHub Pages:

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
