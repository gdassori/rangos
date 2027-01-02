# Rang OS

Rang OS (codename **Betta**) is a small, agent-first Linux distribution built on Alpine Linux.
The design (see `plan/`; being revised, see `plan/tasks.md`):

- A classic Alpine install on an encrypted disk, installed from a live ISO with networking.
  The installed system has no second copy of itself to fall back to: a damaged package list
  is repaired from the same live medium, step by step in
  [`docs/recovery.md`](docs/recovery.md) (`test/recovery.sh` runs that page on an installed
  disk).
- A Korn shell login; agents (Claude Code with your own subscription login, or `smith`, a small
  built-in agent for local models and other providers) are programs you start, not the shell.
- `ao` installs software: Alpine packages, `.deb` packages in Debian boxes, developer tools through
  mise, and, if you ask for it, a package in a sandbox that does not see your files.
- `vw` renders small views (TUI or Wayland) on top of command-line tools, so the agent can build a
  UI for a task with very few tokens.

Status: early development. Today `build.sh` produces a ~21 MB live image (UKI + ISO) that boots
in QEMU in about 2 s, with `rang`, `ao`, `vw` and the installer (see "Install" below). No agent
is installed yet. The system architecture is being re-designed (classic Alpine on disk).

## Build and run

Requirements: Docker and `/dev/kvm`. Nothing is installed on the host.

```sh
./build.sh all        # out/rangos.efi (UKI) and out/rangos.iso
./build.sh verify     # build a second time and compare: "UKI identical" and its SHA-256
test/boot.sh out/rangos.efi
./vm                  # interactive boot, exit with Ctrl-A X
```

By default the serial line of an image shows a login prompt that lets nobody in: every
account of the medium is locked, and the installer and a root shell are on the screen.
For development tests only, explicitly build with `TEST_IMAGE=1 ./build.sh all` (and use
the same flag for `verify` and any other rebuild). CI uses this mode. Never distribute
the test artifacts; run the default release build again from a clean checkout for release.
`./build.sh iso` rebuilds the UKI in the requested mode even when an earlier UKI exists.
`test/run.sh` and `test/vm` require a test image; `test/boot.sh` can boot either.

The build installs what its lock files name and nothing else: the packages of the image from
the variant's lock (`recipe.lock` for the default variant), the build tools (the compiler, the
EFI stub, `ukify`, `cpio`, `xz`, `zstd`, what they depend on, and the packages the container image came
with) from `recipe/tools.lock`. A line is a package, its version and the SHA-256 of its `.apk`;
the last line counts with or without a final newline, and a line that is not such a record
stops the build. After the install the packages of the build container, and those of the image,
must be exactly their lock's, name and version. A file is used only if it has that hash and
a signature of one of the Alpine keys pinned in `keys/alpine/` (never the build container's own
`/etc/apk/keys`; the key files are checked against `keys/alpine/SHA256SUMS` first). A lock that
names a version the mirror no longer has, or other bytes, stops the build with the name of the
package. `./build.sh lock` is the only command that writes the lock files; `test/wifi.lock`, for
the access point of a test, is one more. The downloaded packages are kept in `out/.cache/apk`.

The build is reproducible: two builds of the same commit in the same image mode give the same UKI and ISO,
byte for byte. The only time in them is `SOURCE_DATE_EPOCH`, by default the time of the commit.
`./build.sh verify` checks it: it builds a second time, from scratch, into `out/.verify/`, and
prints `UKI identical` and the SHA-256, or the first section of the UKI that differs
(`scripts/uki-diff` compares two UKIs). `./build.sh verify-root` is the short form: it makes only the
root filesystem again, with the programs already compiled, and names the files that differ.

`./build.sh all` also writes `out/rangos.cdx.json`, a CycloneDX 1.5 SBOM of the image
(`./build.sh sbom` regenerates it alone, `scripts/sbom` is the generator): every installed apk
package with its licence and the SHA-256 of its `.apk`, those the network pack of the medium is
made from, and the crates of `cli/` and `views/`.
The same inputs give the same bytes; the only timestamp is `SOURCE_DATE_EPOCH`, when the caller
sets it.
The build also writes `out/rangos.sources.txt`: where the source of each Alpine package is. The
licence texts of the crates are in the image, in `/usr/share/rangos/licenses/crates.txt`.
The SBOM describes the image as built: packages installed on a machine afterwards are not in it.

`rang audit` on a running system lists the installed packages that are below a version with
security fixes, according to the Alpine security database of the installed branch: the package,
its installed version, the CVE identifiers and the version that fixes them. It exits 1 when a
package is affected, 0 when none is, and 4 when there is no verdict (the database could not be
downloaded or read); `rang audit --help` and `docs/man/rang.1` have the options.
`test/secdb-scan.sh` applies the same comparison to the SBOM of every variant. In CI a package
it finds against the published database is reported in the log and the job summary and does not
fail the run; `SECDB_STRICT=1` makes it fail, which is for a release.

The recipe builds one of three variants of the live image, chosen by `VARIANT` (`recipe.conf`
lists them in `VARIANTS` and says what each one changes: kernel, packages, services, lockfile):

| Variant | For | Kernel |
|---|---|---|
| `core-vm` (the recipe's default) | VMs and CI | `linux-virt` |
| `core-hw` | laptops, no graphics session | `linux-lts` |
| `desktop` | laptops with a Wayland session: `core-hw` plus the session packages | `linux-lts` |

```sh
VARIANT=core-hw ./build.sh all    # out/core-hw/rangos.efi, .iso, .cdx.json (SBOM) and .sources.txt
VARIANT=core-hw ./build.sh efi    # out/core-hw/rangos.efi
VARIANT=core-hw ./build.sh lock   # recipe/core-hw.lock
VARIANT=core-hw ./build.sh sbom   # out/core-hw/rangos.cdx.json
```

The recipe's own variant builds into `out/`, any other into `out/<variant>/`. `./build.sh check`
rejects a value that is not in `VARIANTS`, and every build command runs the same checks on the
recipe before it builds. The image says which variant it is in `VARIANT_ID` of
`/etc/os-release`. Most tests run in `core-vm`. `core-hw` and `desktop` are built and booted in
QEMU, `core-hw` from a virtio and from an NVMe disk (`test/hw-boot.sh`). They have the drivers
for the storage, the keyboard and the console of a laptop (`recipe/modules-hw.list`) and for
its network cards. The wired ones are in the UKI (`recipe/modules-net.list`). The wireless ones
(`recipe/modules-wifi.list`) and their firmware are in a file on the ISO, the network pack, which
the running system checks against a hash in the UKI: a UKI started without the ISO has no Wi-Fi.
`test/net-medium.sh` boots `core-hw` with five network cards of QEMU; no variant was ever started
on real hardware, and no wireless card was tried.

`core-vm` has a small set of services (mdev, DHCP on `eth0`). On `core-hw` and `desktop` the
network belongs to NetworkManager, with iwd for Wi-Fi: a wired interface gets its address by
itself, `nmcli` and `nmtui` do the rest, for any local user. chronyd sets the clock, elogind
keeps the sessions, and the log is in memory (`logread`). `recipe.conf` names the services of
each variant (`SERVICES_*`); the files only those two variants have are in `overlay-hw/`.
Nothing listens on the network (`test/sockets.sh` and the list in `test/sockets-guest.sh`). A
machine whose hardware clock has lost its battery starts at the date of the build, not years
before it: https works before chronyd has set the right time (`test/clock.sh`).

An installed system has the same network, whichever variant installed it, with the same files
(`test/installed-network.sh`); its log is in `/var/log/messages`. A Wi-Fi network joined on the
live medium comes along with its passphrase, in files only root can read and which the history
of `/etc` leaves out. Joining is tested with simulated radios (`test/wifi.sh`).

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
| 2 | `disk.view` | the disk: select it, then type its name. The medium the system runs from is not listed; a disk that cannot be read well enough to tell is named, with the reason |
| 3 | `luks.view` | the disk passphrase |
| 4 | `user.view` | the one account: name, password, hostname |
| 5 | `agent.view` | nothing yet: the agent is set up on the installed system (`rang agent start`) |
| 6 | `model.view` | nothing yet: no local model is offered |
| 7 | `install.view` | with the desktop or without; a confirmation that shows the exact command, then the install runs |

The views hold no logic: each line of them calls `installer` (`/usr/sbin/installer`), which
checks every answer and refuses what is wrong, with the reason on the screen. Nothing on any
disk changes before the confirmation of step 7. The disk is chosen by typing its own name
while its row is selected; any other name is refused, and the install checks the pair again.
The disk is always encrypted (LUKS2). The passphrase and the account password are asked on a
plain screen between two views, twice, without echo: they are never on a command line. The
recovery key the install makes is shown once, in the last view, and kept nowhere else. So are the
three words that tell a true question of `rang priv` for the password from a false one. The
answers live in `/run/installer`, in memory: a restart forgets them.

One install runs at a time, from the wizard or from a shell: a second one is refused and
leaves the first as it is. A passphrase or password file that is missing, empty or could not
be typed later (a line break at the end of the passphrase, for one) is refused before the disk
is touched.

The install picks the `linux-firmware-<vendor>` packages and the processor microcode of the
machine it runs on, by the ids of its PCI and USB devices. `installer plan` (and the disk step)
lists them with the device that needs each, and names every device it has no answer for; the
install adds exactly those. If the package index cannot give them, the desktop or a package of
`packages_extra`, all together with the base system, the disk is not touched. The
map from devices to packages is derived from the kernel and firmware packages of the pinned
branch by [`scripts/firmware-map`](scripts/firmware-map).

The desktop (sway, a terminal, the launcher in a window) is a choice; if nothing is said it is not
installed. `installer plan --desktop yes` says how much it adds to the disk. On an installed system
`ao add <product id>-desktop` brings it later and `ao rm <product id>-desktop` takes it away: the
next login is then the desktop, or the text session. When the desktop does not start, on a machine
without a graphics card for one, the login ends in the text session with a line that says so.
Its configuration is in `/usr/share/<product id>`; `/etc/sway/config.d/` is for the administrator, and
a `~/.config/sway/config` of one's own is used in its place.

Without the wizard, from the shell of the live image:

```sh
installer plan --disk /dev/vda              # what would be erased and created, and the firmware; changes nothing
installer run --answers answers.toml        # a scripted install (test/answers.toml is an example)
installer run --answers answers.toml --from /mnt/etc.bundle   # the packages and the /etc of another machine
installer help                              # every verb, the answers file, the steps
/usr/libexec/os/installer-wizard answers.toml   # the wizard, with the account taken from a file
```

The wizard takes the account, the hostname and the two secret files from an answers file,
never the disk. The Wi-Fi part of step 1 needs `nmcli`, which `core-hw` and `desktop` carry, and
the driver of the wireless card, which no image carries yet: today the install needs a wired
network.

## Agents

`rang agent` lists, chooses, checks, signs in to, starts and asks coding agents. The system
ships the definition of one, Claude Code: on an installed system `rang agent start` installs
it, after asking, and starts it. Any other command-line agent is added with one small file in
`~/.config/<product id>/agents.d/`: the commands that check, start and ask it, and what it can
do. [`docs/agents.md`](docs/agents.md) describes that file and the verbs; `docs/agents/` has
example definitions for three other tools, tested for their format only.

## Commands database

`tools/gen-commands/run.sh` generates the commands database into `commands/generated/`: one line
per command (`htop apk htop "..."`) that says how to get a command that is missing, in the DSL
checked by `vw cmd check`. It reads five public inputs, pinned by checksum in
`commands/SOURCES.lock`; hand-written entries live in `tools/gen-commands/overrides.cmd`.
Credits: the command descriptions come from [tldr-pages](https://github.com/tldr-pages/tldr)
(CC BY 4.0); `commands/ATTRIBUTION` lists every input and its terms.

## Launcher

The launcher is the small text box that starts things. Its core is the crate `views/launcher`:
the rows (programs of the login `PATH`, `.desktop` applications, views, system actions, and
the commands that can be installed), their ranking for a typed line, and what a row runs: an
argv with an absolute program, never a string for a shell (the one exception is the row that
hands a line with `|`, `>`, `&&`, `;` or `$(` to the login shell of the account with `-lc`, as
one argument).

`rang launcher` in a terminal is the launcher: a box with the typed line, the rows for it and
a last line that says what Enter will run. Enter runs a program in the foreground and the box
comes back when it ends; `Tab` completes, `Esc` clears, `M-Enter` is a shell, `F1` lists the
keys. Where the terminal cannot draw a box (`TERM=dumb`, a pipe) or with `--plain` it is a
line prompt: `Tab` prints the matches as numbered lines, Enter runs the first.

The last row, `Ask <agent>`, hands the typed line to the active agent, as one argument and only
on Enter there; start the line with `?` to have that row first. With no agent chosen the row is
`Set up an agent`. Inside `rang session`, `M-Space` opens the launcher in a popup, and what is
chosen there is a new tmux window named after it.

Enter on a view opens it with `vw run`. Enter on a command that is not installed installs
nothing: the last line becomes the choice `[a] install  [t] try  Esc`; `a` or `t` runs what
`ao which --json` gives for it, and the command that was typed runs when `ao` has ended well.
On an installed system without a desktop the launcher is what the first console shows after the
login. `M-Enter` gives a shell there and `exit` comes back; the row `log out` ends the session. If
the launcher ends in any other way there is a shell in its place, and a line that says so
(`/usr/libexec/os/session-tty`). The login shell of the account is not changed.

On the desktop the launcher is a window that is there when the session starts. `Mod+Space` or
`Mod+d` hides it and brings it back (`rang launcher toggle`, also `show` and `hide`), and what is
chosen has a window of its own: a text program in a terminal, an application by itself.
`rang keys` prints the keys of the desktop and of the launcher.

Of the system actions `session`, `shell`, `agent`, `keys`, `log out`, `suspend`, `reboot` and `power off` work
today, the last three after a `y`; the others are listed, say that they are not available yet, and run nothing. Two more commands read the core, and `rang(1)` has the
details:

```sh
rang launcher                   # the box, in this terminal
rang launcher --plain --dry-run # the line prompt; say what would run, run nothing
rang launcher query --json tm   # the rows for a typed line, best first, and their argv
rang launcher bench             # index and keystroke times on 15 000 made-up rows
```

`rang launcher` starts `/usr/libexec/os/os-launcher`, built with `vw` by `./build.sh views`.
`bench` exits 1 over a budget: 30 ms to read the rows warm, 16 ms from a line to its rows.

## CLI catalogue

`vw catalog find <words>` prints the entries of at most five commands that fit the words: a
one-line summary, the flag for machine-readable output, the main subcommands, a safe sample
call. It is what an agent reads before it writes a view. The image carries one entry per
command on its PATH in `/usr/share/<PRODUCT_ID>/catalog/built.cat`, written by
`vw catalog build` when the image is built, from the hand-reviewed entries of
[`views/catalog/core.cat`](views/catalog/core.cat), the descriptions of the commands database
and the descriptions of the installed packages. On a running system `vw catalog build` adds
the commands installed since to `~/.local/share/<PRODUCT_ID>/catalog/`; there it also reads
what a command prints for `--help`, run inside a sandbox (no network, its own user namespace,
every mount read-only, two seconds), and only for commands a package owns. A second build
skips every command whose file is unchanged and whose entry would be made from the same
sources (the stamp rule is at the top of `views/vw/src/catalog.rs`).
`tools/catalog-tokens.py` counts what the entries cost in tokens. Credits: the same tldr-pages descriptions as the commands database;
the image has them in `/usr/share/<PRODUCT_ID>/catalog/ATTRIBUTION`.

## Documentation

- [`docs/getting-started.md`](docs/getting-started.md): choose an image, build, boot, and install in a disposable VM.
- [`docs/versions.md`](docs/versions.md): versions, channels and the pinned Alpine branch.
- [`docs/release.md`](docs/release.md): how a release is made, signed and checked.
- [`docs/telemetry.md`](docs/telemetry.md): the telemetry policy. Telemetry is opt-in and off
  by default, and the page lists every field it may carry and what is never collected. Nothing
  is collected or sent today: the client, the schema and the backend are not written.
- [`docs/agents.md`](docs/agents.md): the file an agent is defined by, and the verbs of
  `rang agent`.
- [`docs/man/`](docs/man/): the man pages of `rang` and `ao`.

## Plan

The design and the task list live in [`plan/`](plan/): start with
[`plan/proposal.md`](plan/proposal.md), [`plan/design/00-index.md`](plan/design/00-index.md) and
[`plan/tasks.md`](plan/tasks.md).

## CI and test reports

Every push and pull request runs `.github/workflows/vm.yml`: it builds the image, boots it
under QEMU/KVM, runs the serial smoke commands and the graphical desktop smoke test
(`test/smoke-desktop.sh`: sway, a browser against `https://github.com`, then three views
that `vw run` draws in a terminal window, a screenshot of each), and every test listed in
`test/ci.list` and its drop-ins `test/ci.d/*.list`
(a new test adds a file there, one per task). The images of all variants are built once, in
one job; the tests then run on them in ten jobs at the same time, and a last job, `test`,
joins the results. `test/ci-parts.py` divides the tests by the durations in `test/ci-seconds`
(`test/ci-parts.py plan` shows who runs what), and the run is red unless every line of the
lists ran exactly once and passed, on the images that were built. One of the tests,
`test/matrix-test.sh`, runs the pull-request tier of the test matrix. Runs on `main` publish
their report to GitHub Pages:

https://gdassori.github.io/rangos/

The site has the latest run, one page per run and the build history. The page of a run says
first whether it passed, and if not why, with links to the tests that failed. Then come its
film, the key numbers with their change against the last run before it that passed on `main`,
the pictures as thumbnails that open in full, the tests (those that failed first, the slowest
ten as a chart, the others folded by what they test, each with its duration and its number of
`ok`/`FAIL` checks), where the time of the jobs went, and the sizes of what was built. The
pictures and captures are a showcase captured in the booted image by `test/showcase.sh` (what
`vw run` draws in a terminal for a handful of views, each with the data of that machine and the
keys that were pressed: a table and its selection, a filter, a chart, a stream and a form, the
confirmation of an action; then an installer plan for a blank disk and the help of `rang`, `ao`
and `installer`), the desktop screenshots (the last ones are views in a terminal window in sway,
each with a caption). A view is captured only once its data is on the screen: one that stays
empty fails the test, and `site/check.py` refuses a site that shows an empty frame. The history
has the totals, the result of every run over time, the trend of the timings and sizes, and every
published run, newest first, which can be filtered by result.

The test matrix is `test/matrix.toml`: one cell per variant, target and medium, each with
the tier it is meant for (every pull request, nightly, weekly, each release candidate). CI runs
the pull-request tier on every push; nothing starts the other tiers by itself, and a cell that
is not written yet says so (`pending`).
`test/matrix list` shows the cells, `test/matrix run --pr` runs those of the pull-request
tier (the smoke suite, `test/smoke.sh`, on the images already built in `out/`) and prints a
table; a failing cell, or one that cannot run on the machine, makes it exit 1.

A run on any other branch only dry-runs the publish step: it generates and checks the pages
(`site/check.py`, and `ci-pages --check` of the generator for the thumbnails, the alternative
texts and the links inside a page) and keeps them as the `site-preview` artifact of the workflow run, but never
writes to the published site. There the job fails on what is wrong with the page and the files
of its own run, or with the two pages all runs share; faults of other runs are only noted,
because the branch may be older than what main publishes. On main any fault fails the job. The
generator is the small Rust program in [`site/pages/`](site/pages/) (`cargo run --release
--locked --manifest-path site/pages/Cargo.toml -- <site>`). It keeps at most the latest 50 runs,
and writes pages that load nothing from any other site. It makes the thumbnails
(`runs/<id>/thumb/`, at most 480 pixels a side, 64 KiB and 64 colours), once: later runs keep them. A
picture that is as small itself needs none. One it cannot read is shown as it is on the page of its
run and named in the log; it never stops a publish. The card of a run tells apart a run that took no
picture and one whose pictures cannot be used. Of a
run's report only `run.json`, the screenshots it lists, the showcase captures and the film of
the run are published; console logs and anything else in the report are not (`site/test.py`
checks this without a VM).

### The film of a run

After the graphical smoke test, its job boots the disk that test installed once more, in a
virtual machine with a screen, and uses it as a person would: the passphrase (the only question of the login), the desktop,
a terminal with `vw run services` and `vw run processes` (an action asks before it runs, and is
answered no) and `rang session`, the launcher, the browser and a page, the logout and the login
screen after it. Every key
and every movement of the mouse is sent to the machine from outside, and the picture of its
screen is taken from outside too, fifteen times a second (`test/film-record.sh`,
`test/film_record.py`).
`test/ci-film.py` makes one film of those pictures, H.264 in an MP4 of 1280x800: one take, at
real speed, with nothing drawn over it. The page of a run shows it on top, with its parts under
it; a part of the list moves the film to its start. The film begins with the first picture the
machine draws itself. Until it is played the page shows a picture of the session in use from it
(`film-poster.png`: the launcher, or a view in the terminal); if there is none, the first frame.

The system in the film is what the installer installs when the desktop is chosen. What an install
does not bring yet is on the test disk only (`test/film-disk-guest.sh`): the browser and the two
views. Nothing of this boot is written to the disk.

A film that got stuck is told from a good one by what is on it: the recorder types the next key
only when the text a person would wait for stands on the screen, read off its picture
(`test/film_read.py`), and `test/ci-film.py` looks for each part again in the finished film and
prints at which second it found it. If a part does not come there is no film, and the page of the
run says which part it was. The film decides nothing: it is made after the
results are collected and never fails the job.

The passphrase of the test disk is typed at a question that does not echo (the password of its
user is not typed at all), and the film does not trust that. While it is typed nothing is recorded: the film stands still on the question, and its
time goes on. The screen is looked at meanwhile, by its pixels: if the line of the question is not
seen empty after it, before and after Enter, or if anything stands there in a later picture, there
is no film. As a second look, the text of the serial line and of the console, and what can be
read on the pictures, are searched for both secrets; that finds an echo but does not prove there is
none.

A message that comes on the screen at this question cannot be told from an echo. So the
secret is typed only when the screen has been still for a while, and if something comes even then
the machine is started again and the film begins anew, three times at most. The log says in
numbers what differed, and nothing of what was on the screen.

`site/check.py` requires of a run that has a film that the file is an MP4 a browser plays, of the
recorded duration, size and checksum, within 15 MiB, with a list whose entries are in order and
inside the film. A run whose film could not be made, or is not one the checker would accept
(`site/add_run.py` asks the same function), is published without it and its page says why. Films
are kept for the latest 12 runs; the page of an older run says that its film is no longer kept
(older runs have a film of the text tests in their terminals, which is no longer made). The
encoder, pinned by version and sha256 in `test/film-requirements.txt`, is installed by
`test/film-setup.sh` into `out/`; `test/film-test.py` makes a film of a made-up recording and
checks its frames, without a VM.

## Privacy guard

This is a public repository. `scripts/privacy-check` scans tracked files for e-mail addresses,
personal home paths, tokens/secrets and internal host names, and fails on a hit; run
`scripts/install-hooks` once to wire it into `pre-commit` and `commit-msg`. See the header of
`scripts/privacy-check` for the classes, the allowlists and how to add a narrow, documented
exception (`privacy-check: allow` on the line) or a local-only denylist entry.

## License

Apache-2.0, see [LICENSE](LICENSE). See also the [name and brand-use policy](TRADEMARK.md).
What is not ours is in [THIRD_PARTY.md](THIRD_PARTY.md): after a change of the packages or the crates,
`scripts/third-party` writes it again.
