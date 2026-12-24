# 5. Software

Worker W3, 2026-12-23. Spike logs: scratch `w3/` (commands and results are quoted inline below).

## Scope

Covers how software gets onto a running system and how a missing command is resolved:
`ao`, `ao try`, `ao rm`, the recipe user layer, the apk cache on /data, big native apps on
persistent storage (Chromium), boxes for `.deb` software, mise, Flatpak, the commands DSL
with command-not-found (D8) and its generator, external repositories and trust.

Leaves to other areas: recipe format of the base image, `rang rebuild`, A/B slots (2); the
/data layout, LUKS and backup (4); services, users, subuid/cgroups bring-up, XDG_RUNTIME_DIR,
D-Bus (3, 8); the launcher UI that lists apps (8); signing and the root-approval broker
design (9, 6); views (7).

## Binding inputs

- 1.1 "e alpine sia": Alpine core, mitigations for glibc-only programs in order: apk, `gcompat`,
  a Debian glibc container on `/data` (design.md, User rulings).
- 1.11 "questa cosa che hai proposto mi attizza" and, in the questionnaire, "voglio usare i
  .deb, in container" [I want to use .debs, in containers] -> D6: Alpine core plus Debian boxes.
- "Chromium native only" (supersedes Chrome-in-box of D6/7.3). "sway + foot + grim" desktop variant.
- "Big apps live on /data. Boxes (distrobox) handle .deb software. mise is supported."
- "Signed images + local rebuild" with A/B rollback; "Track Alpine stable".
- "User + ask for root": nothing privileged happens without the user's approval (area 6, D06.8).
- D8 (design.md): commands DSL, lookup order, nothing installed without confirmation.
- F8 (tasks.md Diary): apk database after the mkinitfs trick (spike S3 below).

## Decisions

### D05.1 One front door, five routes

- Decision. `ao <name>`, `ao try <name>`, `ao rm <name>` is the only user-facing installer. A **route** is
  picked per name, in this order, and the choice is printed before anything happens:

  | Route | Lands in | Persistent | Needs rebuild | Typical |
  |---|---|---|---|---|
  | `core` | live root (RAM) via `apk add` | after replay at boot, folded in by rebuild | yes (lazy) | htop, ripgrep, git, <40 MiB |
  | `app` | apps sysroot on /data (D05.2) | yes, immediately | no | chromium, big GUI apps |
  | `deb` | default Debian box (D05.3) | yes | no | code, vendor .debs |
  | `mise` | `~/.local/share/mise` on /data (D05.4) | yes | no | node, python, go |
  | `note` | nothing | - | - | explains the right command |

  Route choice: the commands DB entry if there is one (D05.6); otherwise exact apk package
  name -> `core` when installed size plus dependencies is under `CORE_ADD_MAX` (64 MiB,
  recipe-tunable) and free RAM allows, `app` otherwise. Flags force a route:
  `--core --app --deb --mise`.
- `add <name>` (persistent):
  1. Resolve name and route, `apk add --simulate` (or the route's dry run). Show size, RAM cost
     and route. A non-interactive caller must pass `--yes`; an agent caller is gated by the
     broker (D06.8), never by `--yes` alone.
  2. `core`: write the line into the **user layer** of the recipe (below), commit, then install
     live with `apk add` (root, through `rang priv`, D06.8), then add the package to the
     **pending replay list** and show "N pending, rebuild to fold in" on the status line. The
     broker (06 T06.2) is an M2 task; T05.2 (M1) ships before it, so M1 uses a test-mode stub for
     root (`os.test=1` grants the call directly, no VT prompt) and T05.2 is re-run against the
     real broker once T06.2 lands (00-conflicts C15).
  3. `app|deb|mise`: install, write the manifest line (`/data/recipe/user.conf`
     `APP += chromium`), commit. No root needed except the first-time sysroot bootstrap.
  4. On any failure after the recipe edit, `git revert` the commit: the recipe never lists
     something that is not installed.
- `try <name>`: same install, no recipe edit, no commit, no replay entry. Recorded in
  `/run/PRODUCT_ID/try.list` and gone at reboot (for `app|deb|mise` routes the files stay on /data;
  `rang gc` removes unreferenced ones, and `try --promote` turns a try into an add).
- `remove <name>`: reverse. `core`: delete from the user layer, or when the package is in the
  base recipe, add it to `PACKAGES_DEL` (guarded by a **protected list**: busybox, openrc,
  apk-tools, the agent, the boot tools; removal refused with a reason). Then `apk del`,
  commit, mark rebuild pending. `app|deb|mise`: delete from the sysroot/box/mise and the
  manifest, commit.
- Recipe user layer. `/data/recipe/` is the git repo of area 2 (D02.7: `recipe.conf`,
  `recipe.lock`, `overlay/`). `ao` and `ao rm` never edit `recipe.conf` (it is seeded from the image
  and replaced by a three-way merge at distro upgrades); they edit one extra file in the same repo,
  `/data/recipe/user.conf`, same `KEY="a b c"` syntax, which `build.sh` sources **after**
  `recipe.conf`. Request to area 2: add `user.conf` to the closed key set, with the keys
  `PACKAGES_ADD`, `PACKAGES_DEL`, `APPS`, `DEBS`, `MISE`, `REPOS`; `build.sh lock` refreshes
  `recipe.lock` at rebuild. User commands are not in the recipe: they live in `/data/commands`
  (area 4, own git repo). Rebuild (area 2) = `recipe.conf` + `user.conf` + `overlay/`. One commit
  per action, message `add: htop`, `remove: nano`, `try --promote: jq`; author is the local user.
- **Replay at boot.** The root is in RAM, so a live `apk add` is lost at reboot. Until the
  user rebuilds, an OpenRC service `pkg-replay` (after `/data` is mounted, before login) runs
  `apk add --no-network` of the pending list from the apk cache on /data. Typical cost: a few
  seconds, no network. After a rebuild the new image already contains the packages, the
  pending list is cleared, and the replay is a no-op. A package missing from the cache is
  reported, not fetched silently.
- Rebuild trigger. `ao` and `ao rm` for the core route never rebuilds by itself (a rebuild takes minutes and
  writes the ESP, a privileged action). It marks "rebuild pending" and the launcher/status
  line shows it. `rang rebuild` is explicit, or offered at shutdown ("N changes pending, rebuild
  now?"). Estimate: the unattended-rebuild policy is Q05.1.
- apk cache. `/data/cache/apk/` is the apk cache for both the live root (`/etc/apk/cache`
  symlink) and rebuilds, and the sysroot of D05.2. Rules: `apk cache sync` after each core
  add keeps exactly the world of the pending set; `rang gc` prunes versions not referenced by the
  running slot, the pending set or the previous slot; size cap `APK_CACHE_MAX` (default 2 GiB).
- Live-install guard. The RAM root is the budget: refuse a `core` add that leaves less than
  25 % of RAM free, and print the `app` route as the alternative.
- Why. One verb for the user and the agent (the agent uses the same CLI, D06.5), recipe stays
  the single source of truth (D1, D5), reboot never silently loses an install.
- Rejected: auto-rebuild on every add (minutes of CPU, ESP write without consent); live install
  only, no recipe (loses the self-describing system); separate install commands per backend
  (the user should not need to know).
- Evidence: Alpine's package model supports `--root`, `--no-network` and explicit cache dirs
  (spike S3: `apk --root R add|fix|upgrade` ran against a trimmed database). Replay timing is an
  estimate: T05.2 measures it.

### D05.2 Big native apps: an apps sysroot on /data, run in a mount namespace

- Decision. Big native apps (Chromium first; later anything with a large dependency closure)
  are installed by `apk --root /data/apps/sysroot` into a **second apk root with its own database and
  world file**, same repositories and same Alpine branch as the core. They are started through a
  wrapper `os-app <name>` that runs the program inside a private mount namespace with
  `bwrap`: `/data/apps/sysroot` is `/`, and the host pieces are bound in (`/dev`, `/proc`, `/sys` ro,
  `/run/user/$UID` for Wayland, PipeWire and the D-Bus session socket, `/home/$USER`, `/data`
  for downloads, `/tmp` as tmpfs, `/etc/resolv.conf`, `/etc/localtime`, `/etc/ssl` is the
  sysroot's own). A launcher entry (`.desktop`) and a `/usr/local/bin/<cmd>` stub that
  `exec`s the wrapper are generated into `/data/apps/export/` and linked into the core path.
  bwrap is in the core (66 KiB, 2 packages).
- Why. The sysroot is a **complete, self-consistent Alpine userland** (own musl, own
  libraries), so it never has to match the core's library versions: the core can be replaced by
  an update, an A/B rollback or a rebuild without breaking what is on /data. The only shared
  contract is the kernel ABI and the sockets we bind. Updates of the sysroot are `apk --root
  /data/apps upgrade`, with the branch bumped together with the core each release.
- Evidence (all in alpine:3.25, 2026-12-23):
  - `apk add -s chromium`: **228 packages**; installed into an empty root: **883 MiB** (chromium
    alone 322 MiB, `du -sm /r` = 883, `/r/usr/lib/chromium` = 325). A sysroot with
    `alpine-baselayout busybox chromium font-dejavu`: 239 packages, **894 MiB** (`du -sm`).
  - `bwrap --bind /data/apps/sysroot / --dev /dev --bind /proc /proc --tmpfs /tmp --unshare-pid
    /usr/bin/chromium --version` printed `Chromium 159.0.8154.58 Alpine Linux`: a program of a
    persistent sysroot runs unmodified in the namespace, as an unprivileged user, with
    seccomp-unconfined Docker (user namespaces allowed).
  - Not verified: headless page load. `chromium --headless=new --dump-dom` died with SIGTRAP
    (rc 133, crashpad "--database is required") **identically with and without `--no-sandbox`**,
    in the same container also in a plain chroot, so the failure is not caused by bwrap or by
    the sandbox flag; it was not diagnosed (container environment suspected). T05.1 repeats it in
    the real QEMU image with a GPU-less virtio display and decides the Chromium flags. The
    open point that matters: Chromium's own user-namespace sandbox nested inside bwrap. bwrap
    applies **no seccomp filter** by default, so nested user namespaces stay allowed
    (this is the difference to Flatpak, which needs zypak for the same reason).
- Compared:

  | Option | RAM cost | Survives core update/rollback | apk db consistent | Verdict |
  |---|---|---|---|---|
  | (a) apps sysroot + bwrap | 0 (disk only: 894 MiB on /data) | yes (own libs) | yes (own db) | **chosen** |
  | (b) overlayfs upper on /data over the RAM root | 0 | no: upper has files built against the old lower (musl, gtk, mesa); a new core silently breaks them | no: `lib/apk/db` is in the lower, divergent copies | rejected |
  | (c) bake into the desktop image | ~883 MiB of tmpfs + the compressed initrd copy in RAM, always | n/a | n/a | rejected: on a 4 GiB laptop it burns a quarter of RAM for an app that is closed most of the time |
  | (d) squashfs "app bundles" built by us | 0 | yes | n/a | rejected for v1.0: needs our own build and hosting pipeline per app; (a) reuses Alpine's. Revisit if apk installs on /data prove slow (T05.1) |
  | chroot as root instead of bwrap | 0 | yes | yes | rejected: needs a setuid helper or root for every launch; bwrap is user-level |

- Two launch modes, recorded per app in `/data/apps/export/<name>.app`: `ns` (default, the bwrap
  wrapper above) and `direct` (exec of the sysroot binary in the core's namespace). `direct` is for
  self-contained executables that need the real core and home, such as Claude Code (296 MiB,
  only `libc.musl` needed, area 6 D06.1); `llama-server` (88 MiB closure, own libraries) is `ns`.
- Limits (documented, not hidden):
  - Programs needing setuid helpers or a user-namespace id map (podman, newuidmap) do **not**
    belong in the sysroot; they stay in the core (D05.3).
  - GPU: `/dev/dri` is bound; Mesa and the DRI drivers of the sysroot must match the kernel's
    DRM, which they do (same Alpine branch). Estimated; T05.1 checks on hardware in the lab (10).
  - The sysroot is not a security boundary against the user's own account (it can see /home
    and /data by design); it is a packaging boundary. Network is shared.
  - First-time bootstrap (`apk --root /data/apps/sysroot --initdb add alpine-baselayout busybox ...`)
    costs one download; `ao chromium` does it on first use and says so.
- Rejected: Flatpak for Chromium (decided in D05.5), the `core` route for anything over
  `CORE_ADD_MAX`.

### D05.3 Boxes for .deb software: podman in the `boxes` pack, rootless, storage on /data

- Decision. distrobox + podman are in the **`boxes` pack** (X2: a dm-verity squashfs on the ESP, mounted read-only from disk, not copied into RAM; profile `dev`, on by
  default; omitted in the `min` profile), not in the RAM root and not on /data. Containers, images and volumes live on
  /data (`/data/boxes`, owner user, inside the LUKS volume). The default box is
  `debian:trixie` named `deb`, created on first `ao --deb`.
  Why a verified pack and not /data: rootless podman needs `newuidmap`/`newgidmap` (setuid helpers), user
  namespaces with a subuid range, and cgroup access; none of this works from inside a bwrap
  sysroot (one-line id map). The cost is small enough:
  `apk add -s podman distrobox` = **58 packages**; podman itself is **54 MiB** installed
  (distrobox 390 KiB, crun 568 KiB, netavark 5.1 MiB, aardvark-dns 1.3 MiB, passt 697 KiB).
  Total increment on a busybox base: **+94 MiB** (spike S5), roughly 30 MiB xz-compressed
  in the initrd (estimate, T05.3 measures it).
- Host prerequisites (the user's research, checked against Alpine's `podman` dependencies,
  which are `conmon oci-runtime passt cmd:newgidmap cmd:newuidmap container-libs netavark
  aardvark-dns catatonit`):
  - cgroups v2 only: OpenRC service `cgroups` plus kernel cmdline `cgroup_no_v1=all` (area 2/3
    own the cmdline; this area requires it).
  - `/etc/subuid` and `/etc/subgid` get a 65536-wide range at user creation (area 3); package
    providing `newuidmap`/`newgidmap` is `shadow-uidmap` (`apk search -e cmd:newuidmap` result
    in S5).
  - `storage.conf`: `driver = "overlay"`, `graphroot = "/data/boxes/storage"`,
    `runroot = "/run/user/$UID/containers"`. Native overlay works rootless on ext4 inside LUKS
    (kernel >= 5.11), so **no fuse-overlayfs**. Estimate; T05.3 measures an image pull and a
    `podman run` in QEMU.
  - Kernel modules: `overlay`, `tun` (already in `recipe/modules.list`), `fuse` only if a box
    mounts FUSE filesystems; add `fuse` to the list and keep it as a one-line reason.
  - `XDG_RUNTIME_DIR`, D-Bus and portals: area 8 provides them, this area only consumes them.
- `ao --deb <pkg|./file.deb|url>` (the user's UX idea, adopted):
  1. If the box `deb` does not exist, create it (`distrobox create --name deb --image
     debian:trixie --home /data/boxes/deb-home --yes`) and say how long it takes.
  2. Inside: `apt-get update` once a day at most, `apt-get install -y ./file.deb` or `<pkg>`.
  3. Diff the package's file list before/after: new `/usr/share/applications/*.desktop`
     entries -> `distrobox-export --app`; new executables in `/usr/bin` -> `distrobox-export
     --bin /usr/bin/<x> --export-path /data/apps/export/bin`.
  4. Notify the user (area 8: notification, or a line on the TTY): "code installed in box deb,
     run `code`". In the desktop variant a file association for `.deb` runs the same action.
  5. Commit `DEB += code` to the user layer.
  The box is disposable: `rang box reset deb` recreates it and replays the `DEB` list.
  Extra boxes (`--box arch`, `--image archlinux`) are allowed and listed by `rang box list`.
- Prior art: Vanilla OS `apx` is the same idea (a package-manager front end over distrobox,
  https://github.com/Vanilla-OS/apx). We differ in the recipe: boxes are described in the
  user layer, so a reinstall rebuilds them.
- Limits (carried over from D6): no kernel modules or drivers from `.deb`; systemd units inside
  do not start; boxes share the kernel, a convenience boundary, not a security one.
- Rejected: podman on /data (breaks setuid helpers, see Why); Docker (root daemon);
  fuse-overlayfs by default (slower, an extra moving part); LXC/systemd-nspawn (no systemd).
- Evidence: package sizes and counts from `apk info -s` and `apk add -s` in alpine:3.25 (above).
  Not verified: a real rootless `podman run` (needs the QEMU image, T05.3).

### D05.4 mise: a binary and its data on /data, a small runtime in the core

- Decision. mise is the supported way to get language toolchains (node, python, go, rust,
  java...). Layout:
  - Binary: the upstream **musl release binary**, checksum-verified against the release
    manifest, installed to `~/.local/bin/mise` (home is on /data) by `ao mise` (route `mise`). Not the
    Alpine `mise` package: it is **117 MiB** installed; the core must not carry it.
  - Data: mise defaults land on /data through area 4's bind mounts: `~/.local/share/mise`
    (= `/data/apps`, D04.7), `~/.cache/mise` (= `/data/cache/mise`), config in `~/.config/mise`
    (home is on /data). No custom `MISE_*` path variables are needed.
  - `MISE_ALL_COMPILE=false` in the profile: fetch prebuilt binaries, never compile a toolchain
    on the laptop (measured by the orchestrator: python 3.13 and go 1.25 work this way).
  - Core runtime: `libstdc++` + `libgcc` (2.7 MiB + 169 KiB, `apk info -s`), because
    prebuilt node (22) needs `libstdc++` (orchestrator measurement). `gcompat` (87 KiB) is
    included only in the `dev` profile, for glibc-linked prebuilts.
  - Shims: `~/.local/share/mise/shims` is on PATH, so tools work in non-interactive shells and for the
    agent.
- Why. Developers is the audience; version managers are what they bring. Persistence on /data
  survives rebuilds; the core stays at +2.9 MiB.
- Rejected: Alpine `mise` package (117 MiB core cost); asdf (slower, shell); nvm/pyenv per language
  (many tools, no single `ao node` story).
- Evidence: sizes from `apk info -s` (spike S5); the node/python/go behaviour is the
  orchestrator's 2026-12-22 measurement. Registry file format verified: each tool is one TOML
  at https://raw.githubusercontent.com/jdx/mise/main/registry/<tool>.toml, e.g. `ripgrep.toml`
  has `aliases = ["rg"]`, `bins = ["rg"]`, `description = ...` (curl, 2026-12-23).

### D05.5 Flatpak: dropped from v1.0

- Decision. No Flatpak support in v1.0: not in the core, not in the default recipe, no
  integration in `add`. `apk add flatpak` stays technically possible and is documented as
  unsupported.
- Why. The reason to have it was Chrome-in-Flatpak; the ruling made Chromium native (D05.2). The
  remaining value (a store of GUI apps) is already covered by the apps sysroot (Alpine's GUI
  apps) and boxes (`.deb`). Cost: `apk add -s flatpak` = **121 packages** (ostree, polkit-style
  helpers, xdg-desktop-portal dependency chain, D-Bus services) for an OpenRC system with no
  systemd user session; Flatpak's sandbox also needs a seccomp filter that blocks the nested user
  namespaces Chromium wants, so it would lose against bwrap here.
- Rejected: optional route (a second bubblewrap-based runtime to document, test and secure
  without a user asking for it); revisit in Q05.3 if users ask.
- Evidence: package count `apk add -s flatpak` in alpine:3.25 (above).

### D05.6 The commands DSL and command-not-found

Extends D8 of design.md. Files end in `.cmd`; the lexer is the views lexer
(`plan/views-spec.md`, "Lexical rules"): words, `'..'` literal, `".."` with `\"` `\\`, `#`
comments, no shell, UTF-8, one statement per line.

**Grammar** (goes into the agent prompt next to the views card):
```
NAME ROUTE TARGET... ["description"]            # a command
@REPO deb  URL SUITE COMPONENT... key=sha256:HEX  # an external .deb repository
@REPO apk  URL key=sha256:HEX                     # an external apk repository (rare)
```
| Route | Target | Meaning when `NAME` is missing |
|---|---|---|
| `apk` | package, optional `@box` | `ao <pkg>` (route per D05.1; `@box` = `--app`) |
| `deb` | package, optional `@REPO` | `ao --deb <pkg>`; `@REPO` must be declared |
| `mise` | `tool[@version]` | `ao mise <tool>` |
| `alias` | existing command | "did you mean `fd`?" and run it if the user agrees |
| `note` | text | print the text, install nothing |
Rules: `NAME` is `[A-Za-z0-9._+-]+`; a name is defined once per file (later file wins, D05.6 order
below); `deb` lines naming an undeclared `@REPO` are errors; `check` exits non-zero on error
and prints one line per error (`file:line: message`). The checker is part of the views crate
(`vw check` sibling, subcommand `cmd check`, area 7 owns the crate; we add the grammar).
Descriptions are one line, at most 80 characters.

**Layers** (later overrides earlier):
1. `/usr/share/PRODUCT_ID/commands/*.cmd`: generated, in the image, ~1000 lines (~80 KB, estimate).
2. `/data/commands/*.cmd`: user entries, under git.
3. `/data/commands/learned.cmd`: appended when the user accepts a long-tail answer.
Plus two non-DSL data files in the image: `alpine.idx` (`cmd<TAB>package` for the whole Alpine
`main` + `community` `cmd:` index, ~9 000 lines, ~250 KB, estimate) and `typo.idx` (names for the
distance match = PATH + all DSL names).

**Lookup at a miss** (the shell hook calls `rang cnf <name>`; budget is per step, total target
under 50 ms for everything before the agent):
1. Already installed in another route? (`/data/apps/export/bin`, box exports, mise shims,
   `try.list`): print "installed, not on PATH here" and stop.
2. Exact name in the DSL layers (3 -> 2 -> 1). Hit: show the line's route, description,
   `Install with: ao <name>`, ask `[y/N]`.
3. Exact name in `alpine.idx` (offline) or `apk search -e cmd:<name>` when an index is cached:
   hit -> route `apk`.
4. Typo match, Damerau-Levenshtein <= 2 against `typo.idx`: "did you mean `htop`?".
5. Answer cache `/data/cache/cnf.tsv` (name -> accepted line or "none", with a date).
6. The local model, if installed (`routing.cnf=local`, the default, X4): one question, about 100 tokens in and one line out. The answer is
   accepted only if it **parses as one DSL line with an allowed route**, the package exists
   (`apk search`, Debian Contents, mise registry), and the user confirms. Accepted -> appended
   to `learned.cmd`; so the next miss of the same name costs 0 tokens.
7. Then it stops and offers "ask the agent" as an explicit action (`rang agent ask`). cnf **never** calls Claude automatically (X4: a Claude call costs ~12k tokens).
Nothing installs without a keypress; the agent never acts on a miss by itself. Proposals offer `[t] ao try` or `[a] ao` (X16).

**Shell hook.** Claude Code requires `bash` or `zsh` for its Bash tool (docs, setup page,
"Alpine Linux and musl-based distributions"); busybox ash has no
`command_not_found_handle`. Decision: **bash is in the core and is the interactive login shell**
(area 8 sets the login shell; interface below). `/etc/bash/bashrc.d/cnf.sh` defines
`command_not_found_handle() { rang cnf "$@"; return 127; }`. busybox `sh` stays `/bin/sh`.
The handler prints and prompts only when stdin is a TTY; otherwise it prints one line to stderr
(so scripts and the agent get a clean, parseable message: `Rang OS: command not found: x (try:
ao x)`).

**Generator pipeline** (`tools/gen-commands/`, runs in the build container, output committed
under `commands/generated/` plus `SOURCES.lock` with the sha256 of every input; re-run at each
Alpine branch bump and in the weekly CI, review the diff):

| Input | URL (verified reachable 2026-12-23, HTTP 200) | Used for | License / terms |
|---|---|---|---|
| tldr-pages | https://github.com/tldr-pages/tldr/releases/latest/download/tldr.zip (22.7 MB; `pages/common`, `pages/linux`) | candidate names + one-line descriptions | CC BY 4.0: ship `commands/ATTRIBUTION` and a credits line in the docs |
| Debian popcon | https://popcon.debian.org/by_inst (23 MB; columns `rank name inst vote old recent no-files`) | popularity weight per Debian package | public statistics |
| Debian Contents | https://deb.debian.org/debian/dists/trixie/main/Contents-amd64.gz (12.7 MB; lines `usr/bin/htop  utils/htop`) | executable -> Debian package (`usr/bin/fdfind -> utils/fd-find`) | facts |
| Alpine index | https://dl-cdn.alpinelinux.org/alpine/v3.25/{main,community}/x86_64/APKINDEX.tar.gz (`p:cmd:rg=16.0.0-r0` provides lines; 4 915 `cmd:` entries in community alone) | executable -> Alpine package, and `alpine.idx` | facts |
| mise registry | https://raw.githubusercontent.com/jdx/mise/main/registry/<tool>.toml (listing via the GitHub tree API) | `mise` route, `aliases`, `bins`, `description` | MIT |

Steps: (1) tldr names = candidates (about 5 000 common+linux pages). (2) Map each name to
Debian packages through Contents (`usr/bin|usr/sbin|bin|sbin/<name>`), score = max popcon `inst`
of the owning packages; keep the top 1 000 by score, plus every name that is both a tldr
page and an Alpine `cmd:` provider (cheap routes). (3) Route in priority: Alpine `cmd:`
provider -> `apk`; else mise registry `bins`/name -> `mise`; else Debian Contents hit with
popcon rank in the top 5 000 -> `deb` (never for anything Alpine provides); else `note` or
dropped. (4) Descriptions: tldr first line, shortened to 80 characters, mise `description`
if tldr has none. (5) Hand-written `overrides.cmd` (known aliases `fdfind -> fd`, `batcat -> bat`,
`apt/apt-get/dpkg/yum/dnf/pacman -> note`, `docker -> note: use podman`) wins over generated
lines. (6) `cmd check` on the result, then a coverage report (counts per route; a CI floor of
900 entries).
The same descriptions seed the CLI catalogue of area 7 (task 8.3).

Rejected: the Debian `command-not-found` data (apt-file, tied to Debian names, 30+ MB); a
local SQLite database (a new dependency for a lookup that a sorted text file serves in
microseconds); asking the agent first (cost and latency on every typo).
Evidence: URLs and formats probed with `curl` on 2026-12-23 (status 200; Contents lines for
`usr/bin/htop`, `usr/bin/fdfind`, `usr/bin/rg`; community APKINDEX 4 915 `cmd:` provides; the
popcon header). Entry count and file sizes are estimates until T05.5 runs the generator.

### D05.7 External repositories and trust

- Decision. Three trust levels, enforced by tooling and shown to the user:

  | Level | What | Who signs | Where it can install |
  |---|---|---|---|
  | T0 | Alpine `main` + `community` for the pinned stable branch | Alpine release keys, shipped in the image (`alpine-keys`); the image itself is signed (area 9) | core, apps sysroot |
  | T1 | Curated `@REPO` lines shipped in the generated DSL (a short list: for example Microsoft's VS Code repository, the GitHub CLI repository) | fingerprint pinned in the line (`key=sha256:`) and in the signed image | boxes only |
  | T2 | A repository the user adds | the user, after seeing the fingerprint | boxes only; apk repositories need an explicit `--allow-core-repo` |

- Rules:
  - Alpine `testing` and `edge` are never enabled (Q: not offered). One `repositories` file,
    generated from the recipe (`ALPINE_BRANCH`), same for the core and the sysroot.
  - `rang repo add <name> <url> --key <file|url>` prints key fingerprint, repository host and
    what it can install, asks for confirmation (through the broker when called by an agent,
    D06.8), writes a `@REPO` line into the user layer and the key into a **per-repository**
    keyring (`/data/recipe/keys/<name>.gpg`, mounted into the box as `signed-by=`; never into a global
    apt trust store, never `apt-key`).
  - Third-party apk repositories would add keys to the **core's** trust and run install scripts
    as root: off by default; allowed only for the apps sysroot or core with the explicit flag and an
    audit-log entry. Estimate: nobody needs it in v1.0.
  - A key change on an existing repository is an error until the user re-approves.
  - Everything an add did (repo, key hash, package, version, route) is appended to
    `/data/logs/software.log` (area 4 owns the path, area 9 the format).
- Why. The distro's own trust root stays small (Alpine's keys + our image key); everything else
  is confined to boxes where a malicious package cannot touch the core.
- Rejected: global apt keys; trusting by URL only; allowing the agent to add a repository without
  approval.
- Evidence: Claude Code's own apk repository is a T2 example and its key matches the documented
  hash (`sha256sum claude-code.rsa.pub` = `395759c1...168b6`, spike S1; docs:
  https://code.claude.com/docs/en/setup#install-with-linux-package-managers).

## Spikes

**S3 (F8, apk database after the mkinitfs trick).** alpine:3.25 container, `apk --root /r --initdb
add alpine-baselayout busybox apk-tools alpine-keys linux-virt` (linux-virt 7.3.11-r0, mkinitfs
installed as dependency; its trigger created `/boot/initramfs-virt`), then
`sed -i '/^D:initramfs-generator$/d' /r/lib/apk/db/installed` (exactly build.sh line 126) and
`apk --root /r --no-cache del mkinitfs` (purged 14 packages' worth, `OK: 57.9 MiB in 14 packages`):
- `apk info -e mkinitfs` -> gone. `apk audit` only listed the files I had created and config
  files, nothing about missing packages.
- `apk add htop`, `apk fix`, `apk upgrade`, `apk add linux-virt` (already newest): all `OK`, exit 0,
  mkinitfs **did not come back** (`apk info -e mkinitfs` empty after each).
- Not proven: a **kernel upgrade**. When a newer `linux-virt` appears in the index, apk reads that
  package's own `D:initramfs-generator` from the index, not from the edited installed database,
  so it will want to install mkinitfs again (and pull cryptsetup-libs, kmod, lddtree back). My
  attempt to simulate it (editing the installed `V:` to an older version) did not trigger an
  upgrade (`apk version -l '<'` printed no candidates because the throwaway root had no index
  loaded); the simulation is inconclusive, so this stays an open risk, R05.5, with T05.4.
- Decided (X14): the empty local stub package `PRODUCT_ID-initramfs-stub` (named `rangos-initramfs-stub`) replaces the hand edit of the `D:` line; T05.4 proves a kernel upgrade.
- Conclusion: F8 is **partly closed**: add/fix/upgrade of unrelated packages is safe. The clean fix
  that does not rely on editing the database by hand: build a tiny local apk `PRODUCT_ID-initramfs-stub`
  with `provides=initramfs-generator` (an empty package, built with `abuild` in the build container,
  shipped in a repository inside the image at `/usr/share/PRODUCT_ID/repo/` and listed in
  `/etc/apk/repositories`). `build.sh` installs the stub first, then `linux-*`; apk is satisfied
  by the stub, mkinitfs is never installed, the database stays 100 % apk-consistent, and
  upgrades at any later time resolve to the stub too. Area 2 (W1) owns build.sh; this is the
  recommendation and task T05.4 verifies it including a real kernel version bump.

**S5 (sizes).** Measured with `apk --root` increments on a busybox base in alpine:3.25. Filled in
the table below from `w3/s5.log`.

| Package set | Installed increment on a busybox base (`du -sk` of `apk --root`) |
|---|---|
| bash | +2 MiB |
| shadow-uidmap | +1 MiB |
| podman + distrobox + shadow-uidmap (58 packages) | **+94 MiB** |
| mise (Alpine package) | +124 MiB |
| bubblewrap | +0 MiB (66 KiB) |
| sway + foot + grim (86 packages) | +300 MiB |
| libstdc++ + libgcc | +2 MiB |

`apk search -e cmd:newuidmap cmd:newgidmap` returned `shadow-subids-4.20.5-r0`, so the provider is
`shadow-subids` (the dependency of podman); `shadow-uidmap` also exists and adds 1 MiB.

## Interfaces

- Area 2: user layer is read by rebuild (`user.conf`, `overlay/`, `commands/`); stub package for
  F8; `pkg-replay` service ordering after the /data mount; `CORE_ADD_MAX`; cmdline
  `cgroup_no_v1=all`. Area 2 decides the base recipe format; this area only adds the user layer.
- Area 3: subuid/subgid range at user creation, `cgroups` OpenRC service, bash in the core,
  `libstdc++`/`libgcc`, `bwrap`, podman package set per profile.
- Area 4 (D04.7 tree; this area adds `apps/sysroot`, `apps/export` under `apps/`, and
  `recipe/keys/`): paths `/data/recipe/`, `/data/cache/apk`, `/data/apps`, `/data/apps/export`,
  `/data/boxes`, `~/.local/share/mise`, `~/.local/bin`, `/data/logs/software.log`; quotas; backup includes
  the recipe repo and excludes caches.
- Area 6: the agent calls `ao`, `ao try`, `ao rm`, `rang repo` (never `apk` directly); privileged steps go
  through `rang priv` (D06.8); the cnf micro-prompt uses the agent plug-in `ask` verb (D06.4).
- Area 7: `cmd check` subcommand shares the lexer crate; descriptions seed the CLI catalogue.
- Area 8: login shell bash; launcher lists `/data/apps/export/*.desktop` and box exports; notifications.
- Area 9: signing of the image that carries T1 fingerprints; log format; the broker.
- Area 10: tests in Tasks.

## Risks

- R05.1 apk install of an 880 MiB closure on /data is slow on small SSDs or first run on Wi-Fi. Likelihood high, impact medium. Mitigation: progress output, resumable cache in `/data/cache/apk`, size shown before confirming.
- R05.2 Chromium's sandbox or GPU path fails inside bwrap (spike did not reach a page load). Likelihood medium, impact high. Mitigation: T05.1 first; fallbacks in order: extra bwrap binds, `--disable-setuid-sandbox`, last resort a documented `--no-sandbox` for the desktop variant only with a visible note.
- R05.3 The sysroot and the core drift (two musl versions). Likelihood low, impact low (isolated by design). Mitigation: one branch pin in the recipe, bumped together; `rang doctor` prints both.
- R05.4 Replay at boot fails offline because the cache was pruned. Likelihood low, impact medium. Mitigation: `gc` never prunes the pending set; failure is reported on the status line, not fatal.
- R05.5 F8 resurfaces on kernel upgrade (mkinitfs returns). Likelihood high if left as is, impact medium (bloat, trigger errors). Mitigation: the stub package (S3 conclusion), T05.4.
- R05.6 A bad generated DSL entry installs the wrong thing. Likelihood low, impact medium. Mitigation: confirmation always, `cmd check`, coverage floor, review of every generator diff.
- R05.7 Debian boxes contain unvetted software with network access and `/home` access. Likelihood medium, impact medium. Mitigation: documented as convenience boundary; box home is `/data/boxes/<name>-home`, not the real home, unless `--share-home`.
- R05.8 tldr CC BY 4.0 attribution forgotten. Likelihood low, impact low (legal). Mitigation: ATTRIBUTION file is a CI check.

## Open questions

- Q05.1 Decided 2026-12-24 (ruling 1.23): offer at shutdown, never automatic.
- Q05.2 Decided 2026-12-24 (ruling 1.23): `debian:trixie`, matches the popcon/Contents data we generate from.
- Q05.3 Decided 2026-12-24 (ruling 1.23): revisit on demand, by issue count, not by us now.

## Tasks

- T05.1 Chromium launcher on the apps sysroot.
  Depends: T05.9, T08.3 (desktop boots with sway), bwrap in the core, T03.10 (dispatcher skeleton).
  Done-check: in QEMU, `ao chromium` bootstraps `/data/apps/sysroot`, `chromium --version` prints, and
  `os-app chromium --headless=new --dump-dom 'data:text/html,<p>ok</p>'` prints `<p>ok</p>` as a
  normal user with the Chromium sandbox enabled; `du -sm /data/apps/sysroot` is recorded; rebooting and
  swapping to the other slot keeps Chromium working (`rang rollback` then run again).
  Out of scope: GPU acceleration tuning, other apps, the launcher UI (8).
- T05.2 `ao`, `ao try`, `ao rm` + user layer + replay.
  Depends: T05.1 not needed; area 2 recipe loader, area 4 /data mount, T03.10 (dispatcher skeleton).
  Done-check: in QEMU with /data: `ao htop` -> `git -C /data/recipe log --oneline | head -1`
  shows `add: htop`; `htop --version` works; reboot; `htop --version` still works (replay) and
  `time` of the replay service is recorded (target under 10 s); `ao try jq` leaves no commit and
  jq is gone after reboot; `ao rm htop` commits and `htop` is gone; `ao --core <pkg over 64 MiB>`
  refuses with the `app` suggestion.
  Out of scope: rebuild itself (2), the agent paths.
- T05.3 Boxes: podman rootless, distrobox, `ao --deb`.
  Depends: area 3 subuid/cgroups, kernel modules overlay/tun, T03.10 (dispatcher skeleton).
  Done-check: in QEMU as the normal user: `podman run --rm docker.io/library/alpine echo ok` prints ok
  with the overlay driver (`podman info | grep graphDriverName` = `overlay`); `ao --deb ./test.deb`
  creates box `deb` on first use, installs it, and the exported binary runs from the core PATH;
  `rang box reset deb` recreates it; sizes of the podman set in the core recorded in this file.
  Out of scope: desktop file association, GUI .deb apps (needs sway).
- T05.4 Fix F8 with the stub provider (decided, X14; first build task after approval).
  Depends: none.
  Done-check: build with the stub; `apk info -e mkinitfs` fails; in a throwaway root with an
  older `linux-virt` installed from the Alpine archive, `apk upgrade` to the current one does **not**
  install mkinitfs and `apk audit` is clean; `./build.sh` output UKI boots to the marker.
  Out of scope: the other build.sh changes.
- T05.5 Commands generator and `cmd check`.
  Depends: area 7 crate for the shared lexer.
  Done-check: `tools/gen-commands/run.sh` produces `commands/generated/*.cmd` with at least 900 lines;
  `cmd check commands/generated` exits 0; `htop` -> `apk htop`, `fdfind` -> `alias fd`, `code` -> `deb
  code @microsoft`, `node` -> `mise node@lts` in the output; `SOURCES.lock` has five sha256 lines;
  `commands/ATTRIBUTION` exists; the run is reproducible on the same inputs (two runs, identical `sha256sum`).
  Out of scope: the agent micro-prompt.
- T05.6 `rang cnf` and the bash hook.
  Depends: T05.5, D06.4 `ask` verb (can be stubbed), T03.10 (dispatcher skeleton).
  Done-check: in QEMU, typing `htop` in an image without it prints the install line and prompts;
  `fdfind` suggests `fd`; a typo `htpo` suggests `htop`; `xyzzy` with no agent prints one stderr
  line; time of steps 1-5 under 50 ms (`time rang cnf htop`); `learned.cmd` gains a line after an
  accepted agent answer.
  Out of scope: UI.
- T05.7 mise on /data.
  Depends: T05.2, bash profile, `libstdc++`, T03.10 (dispatcher skeleton).
  Done-check: `ao mise`, then `mise use -g node@22` and `node --version` print versions with
  `MISE_ALL_COMPILE=false`; `mise data is under `/data/apps` (the `~/.local/share/mise` bind); nothing larger than 3 MiB was added to
  the core.
  Out of scope: other languages.
- T05.8 External repository management.
  Depends: T05.3, T03.10 (dispatcher skeleton).
  Done-check: `rang repo add vscode ... --key key.asc` shows the fingerprint and needs confirmation; the
  repo works inside box `deb` only; a changed key makes `apt update` in the box fail until re-approved;
  `/data/logs/software.log` has one line per action.
  Out of scope: apk third-party repositories.
- T05.9 Apps sysroot bootstrap and `direct` launch mode without Chromium (split from T05.1 so that Claude Code, T06.1, does not wait for sway). Depends: T04.10. Done-check: in QEMU `ao --app jq` bootstraps `/data/apps/sysroot` (`apk --root /data/apps/sysroot info -e jq` succeeds), `os-app jq --version` prints a version in `ns` mode and a `direct` export of a test binary runs in the core namespace; `du -sm` of the bootstrap recorded. Out of scope: Chromium and GPU (T05.1), the launcher UI (8).
- T05.10 Collision check of the `ao` command (X16). Depends: none. Done-check: `apk search -e cmd:ao` in alpine:3.25 prints nothing (true on 2026-12-24); `zgrep -E '(^|/)s?bin/ao[[:space:]]' Contents-amd64.gz` for Debian trixie prints nothing, or the match is recorded in 01a-name.md with the resolution. Out of scope: trademark.
