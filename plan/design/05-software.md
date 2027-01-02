# 5. Software

Re-designed 2026-12-24 after rulings 1.24-1.29.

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
- 1.24 (X21.2/X21.4/X21.5): classic Alpine install, mutable root, `apk upgrade` in place.
  Supersedes the RAM-root UKI as the installed system and, with it, the "pending replay at
  boot" machinery of D05.1 (an `apk add` on a mutable persistent root is simply installed,
  nothing to replay) and the `core`/`app` route split of D05.1/D05.2 (X21.6: the apps sysroot
  and the `agent` pack are obsolete; Claude Code and Chromium install into the root with apk).
- 1.26/1.27: bash is the login shell and the agents' executor; missing commands use an
  explicit lookup (`ao which <cmd>`, plus the agent on request); bash's
  `command_not_found_handle` calls the same local lookup (X4: never an agent automatically).
- 1.29 (X21.4): `./build.sh` builds only the live/installer ISO; on the installed system `ao`
  keeps `/etc/apk/world` and `/etc` under git — this replaces the old `/data/recipe` user
  layer (`user.conf`, a three-way merge at distro upgrades) with the real `/etc` itself.

## Decisions

### D05.1 One front door, four routes, no rebuild (superseded mechanism, ruling 1.24/X21.4/X21.6)

- Superseded. The whole "five routes + recipe user layer + pending-replay-at-boot +
  rebuild-to-fold-in" design existed because the running root was RAM and only a rebuilt
  image was ever persistent. Ruling 1.24 removes that premise: the installed root is a
  mutable ext4-on-LUKS2 filesystem that survives a reboot on its own. `core` installs no
  longer need a replay step, a "rebuild pending" state, or a separate recipe user layer;
  `apk add` on the real root **is** the persistent action. The `app` route (apps sysroot on
  `/data`, D05.2) is separately retired by X21.6 below. `ao try`'s old meaning ("no recipe
  edit, no commit, no replay entry, gone at reboot") also stops making sense as written,
  since a plain `apk add` now survives reboot by default; it is redefined below.

- New decision. `ao <name>`, `ao try <name>`, `ao rm <name>` stays the only user-facing
  installer. A **route** is picked per name, in this order, printed before anything happens:

  | Route | Lands in | Typical |
  |---|---|---|
  | `core` | the real root, `apk add` | htop, ripgrep, git, Claude Code, Chromium (X21.6: no size ceiling needed, this is now every native Alpine package) |
  | `deb` | default Debian box (D05.3, unchanged) | code, vendor `.deb`s |
  | `mise` | `~/.local/share/mise` (D05.4, path now under `/home`, unchanged otherwise) | node, python, go |
  | `note` | nothing | explains the right command |

  Route choice: the commands DB entry if there is one (D05.6); otherwise an exact apk
  package name is `core`. `CORE_ADD_MAX` and the `app` flag are retired: there is no RAM
  budget forcing big packages onto a second root (X21.6); Chromium (322 MiB installed) and
  Claude Code (296 MiB) are plain `core` installs like any other, paid for in disk space, not
  RAM. Flags force a route: `--core --deb --mise`, and `--sandbox` for the optional route
  (D05.2). `--app` went with T05.9 and is an unknown flag: it was to become an alias of `--core`
  for one release, but no release has had it.
- `add <name>` (persistent, no longer a two-step "install then fold in at rebuild"):
  1. Resolve name and route, `apk add --simulate` (or the route's dry run). Show size and
     route. A non-interactive caller must pass `--yes`; an agent caller is gated by the
     broker (D06.8), never by `--yes` alone.
  2. `core`: `apk add` (root, through `rang priv`, D06.8), then commit `/etc/apk/world` and
     `/etc` in the git repo described in D05.1a (ruling 1.29), message `add: htop`.
  3. `deb|mise`: install, write the manifest line (`~/.config/PRODUCT_ID/software.conf`
     `DEB += code`, superseded path, was `/data/recipe/user.conf`), commit to the same `/etc`
     git repo (the manifest file lives under `/etc` too, so one repo covers both).
  4. On any failure, `apk del`/uninstall and `git revert` the commit: the record never lists
     something that is not installed.
- `try <name>` (ruling: redefined, not retired — reason below). Same install as `add`
  (`apk add`/box/mise), but recorded in `/run/PRODUCT_ID/try.list` instead of committed to
  git. At the next `logout` (the session's own exit hook, area 8) or reboot, `os-try-gc`
  reads that list and removes anything still on it that was never promoted: `apk del` for
  `core`, the box/mise equivalent otherwise. `try --promote <name>` (or using the package
  before logout and answering "keep it?" on the status line) moves it into `add`'s commit
  path instead. Why redefine rather than retire: the old "try" earned its keep by letting the
  user sample a tool without consequence; on a RAM root that was nearly free (nothing
  persisted anyway), but on a persistent root an uncommitted `apk add` would otherwise be a
  silent, permanent change the next `apk upgrade` carries forward forever. A logout-scoped
  removal keeps the same "no consequence" promise with less code than the old replay list,
  since there is no second, lazy "fold in" state to reconcile.
- `remove <name>`: reverse. `core`: `apk del`, guarded by the same **protected list** as
  before (busybox, openrc, apk-tools, the agent, the boot tools; refused with a reason), then
  commit. `deb|mise`: delete from the box/mise and the manifest, commit. No rebuild step: the
  change is already live and already persistent.
- apk cache: `/var/cache/apk/` (superseded path, was `/data/cache/apk/`), Alpine's own
  default location on a classic install; `rang gc` still prunes versions not referenced by
  the installed world or the pending `try` set; size cap `APK_CACHE_MAX` (default 2 GiB)
  stays as a policy, enforced by a cron/OpenRC job rather than at rebuild time (there is no
  rebuild event to hook it to any more).
- Why. One verb for the user and the agent (the agent uses the same CLI, D06.5) still holds;
  what disappears is the two-phase "install now, make it real at rebuild" dance, which was
  only needed to work around a RAM root. `/etc` under git (D05.1a) is now the single source
  of truth, not a separate recipe layer.
- Rejected: keeping the replay/rebuild machinery for consistency with the old live-medium
  code path (the live medium keeps its own build-time recipe, D05.1a, unaffected, but the
  installed system has no reason to carry parallel machinery for something that already
  works with a direct `apk add`); auto-committing without `git`-tracking removals (loses the
  audit trail ruling 1.29 asks for).
- Evidence: Alpine's package model behaviour (`apk add`, `--simulate`, cache dirs) is
  unchanged from spike S3 below. `os-try-gc` and the logout hook are new, unverified code:
  T05.2 covers them.

### D05.1a `/etc` under git: the recipe's replacement on the installed system (ruling 1.29)
- Decision. On the installed system, `/etc` itself is a git repository (`git init` by the
  installer at first boot, `.gitignore` for volatile files: `/etc/machine-id`,
  `/etc/mtab`, `/etc/resolv.conf`, `/etc/hostname` is tracked, log and cache directories
  under `/etc` if any are excluded). `/etc/apk/world` (Alpine's own list of explicitly
  installed packages) is tracked like any other file: a `core` add/remove is "apk changed
  `/etc/apk/world`, `ao` committed it." `ao`, `ao rm` and `rang priv`'s package verbs are the
  only things that commit; a stray manual edit is visible as an uncommitted diff
  (`rang doctor` flags it) rather than silently lost, which is softer than the old
  recipe's "recipe never lists something not installed" invariant but matches how every
  other classic Alpine admin already treats `/etc`.
- Corrected 2026-12-26 (T05.13): X22 of `00-cross-area.md` wins over this section. No commit holds `shadow`, `gshadow` (nor their copies), SSH host keys, NetworkManager/iwd secrets, `machine-id` or LUKS key files; where the rules below name `shadow` or `machine-id`, they no longer apply.
- What `rang rebuild` (T11.19) must bring, as the repository has none of it: from `rang backup` or made anew: `shadow`, `gshadow` (a password asked, a locked line for every other account of `passwd`), SSH host keys, network secrets, LUKS key files; made anew only: `machine-id`.
- Done 2026-12-28 (T11.19, 11 D11.10): the password of the account is asked, every other account is locked, the rest is made anew or left to `rang backup`. There is no `gshadow` on a system that has none. A repository with such a file in any commit is refused, by name.
- What `rang rollback` (T05.12) must bring: it leaves all of these as they are on disk, and adds to or takes from `shadow` the lines of the accounts that the older `passwd` has or lacks.
- Decided 2026-12-26 (T05.13), for T05.12 and T11.19: a generation can hold such a file all the same (an older installer, a commit by hand). Neither `rang rollback` nor `rang rebuild` takes such a generation without saying so, naming the paths, and a rollback never deletes or replaces a file of that list on the disk. `ao` and `rang apply` make no commit on top of one (`build_commit` in `cli/src/pkg.rs`).
- What the commit of a package change holds, and what it leaves and reports (decided
  2026-12-25 by the orchestrator, from the review of pull request 28; T05.11, implemented
  for `rang apply` in `cli/src/etcown.rs`; `ao add`, `ao rm` and `ao try` follow the same
  rule since F72, 2027-01-02). The commit holds `/etc/apk/world`,
  `/etc/apk/world.lock` and the paths of `/etc` that became dirty while apk ran and that
  something other than "it changed meanwhile" establishes as the change of the packages
  the transaction installed, removed or replaced:
  - by apk's file list: a file one of those packages owns under `/etc` (and the
    `.apk-new` apk writes next to one);
  - by content, compared with the last commit, for the files package scripts edit:
    `shells` when only whole lines were added or removed and each is the path of a file
    of those packages; `passwd`, `group` and `shadow` when only whole lines were added or
    removed and the account or group of each is a word of the scripts of those packages
    (never root's user id, never a line with a usable password); in `group`, a line that
    stays may gain or lose members that are such words (`adduser greetd video` does that:
    "never a line that stays" would leave `group` uncommitted after every install of
    greetd); the backups the account tools leave (`passwd-`, `group-`, `shadow-`) go with
    their file, when they hold a state the same rule accounts for;
  - a symbolic link, in a directory of such a package that has a script, that leads,
    through at most three more links, to a file of those packages (the certificate
    store); a link a removal script deleted is judged by its target in the last commit;
  - a file that came or went, whole, and that a script of those packages names with its
    full path (nginx makes `/etc/nginx/http.d/default.conf` that way; F72). A file that was
    there before and still is, is not counted by its name alone;
  - a table in the code of files a package script is known to write, each counted only
    when its package is in the transaction: the certificate bundle (ca-certificates), the
    one for Java (java-cacerts) and the link `/etc/postgresql` (postgresql-common).

  Everything else that changed is not established. It is not committed, it stays exactly
  as it is on disk and in the index, and one line names it (`left uncommitted, cannot
  tell whose change: ...`; paths only, never a line of an account file; `uncommitted` in
  `--json`). The package change itself is recorded and the exit status is 0: there is no
  status for "done, with something left". The next `rang apply` refuses, names the paths
  and says how root settles them (commit, or take back). Every path of the commit is read
  once; what was read is what the rules judge and what the commit holds (handed to git as
  content, never read by git from `/etc`). A file changed after that read keeps the
  change: the path then differs from the commit, not staged, and is named in the same
  line. `ao add` and `ao rm` commit through the same mechanism.

  The branch and the repository's index move to the commit in one critical section that
  git itself respects. The program takes the repository's index lock the way git does
  (`index.lock` in the git directory, created exclusively); while it holds it, every git
  command that stages or commits stops with git's own message about that file, and
  commands that only read (`git status`) go on. A lock somebody else holds is waited for,
  one second; if it stays, nothing is recorded, the line names the lock file, and the
  packages are put back. Inside the lock, in this order: the index is copied (with its
  modification time, by which git tells what it must compare by content); on the copy,
  every path of the commit whose entry is still the last commit's takes the new commit's
  entry, or loses it; an entry that is neither was staged by somebody since the
  transaction looked: it is left exactly as it is and the path is remembered; the
  prepared copy is written into the lock file; `git update-ref HEAD <new> <old>` moves
  the branch, only if its last commit is still the one the new commit was built on; the
  lock file is renamed over the index, which updates the index and releases the lock at
  once. If the branch does not move (somebody else committed meanwhile), the lock file is
  removed and the index was never touched: nothing is recorded, nothing is put on top of
  their commit, and the packages are put back. A path left staged is named (`left
  uncommitted, staged by somebody while this ran and left staged: ...`, and in
  `uncommitted`): what they staged is still the index entry, their file is not touched,
  and the commit holds the path as it was read. A staged entry that stands where the
  commit has a file and a directory of one name stops the record (git would drop the
  entry to make room). Nothing slow runs inside the lock: three git commands, on the
  index copy and the branch. A process killed inside leaves `index.lock` behind; if it
  dies in the one rename between the branch and the index, the branch is also one commit
  ahead of the index, which `git -C /etc reset` settles. With the file left behind,
  `git status` still answers, a git command that stages or commits stops with git's
  message about the file, and the next `ao` or `rang apply` names the file and how root
  removes it before it changes anything. The copy is read and written
  by git itself, so the format of the index is git's business: a split index, index
  version 4 and the untracked cache are covered by a test, and the installer turns none
  of them on.

  Known limits: a file of a package of the transaction that somebody edits while apk
  writes it is committed with it (the file
  list establishes it, its content is not checked), and so is a hand-made account whose
  name is a word of one of those scripts.
- `ao add`, `ao rm` and `ao try` refuse while a name of the last commit is missing from the
  world file on the disk and the request does not name it (F58): apk would remove that
  package with the request, and the commit would still list it. `rang apply --commit`
  records such an edit. A name that was added by hand is no reason to refuse: it is
  installed, and stays out of the commit.
- A request that is stopped half-way (F55, `cli/src/pkg/request.rs`). Before its first
  change, `ao add`, `ao rm` and `ao try` write a note, `request.begun` in the state
  directory of the system, synced: what they are to do, the last commit, what was dirty, the
  world and lock files, the links of the desktop's services, what a vendor's install adds to,
  apk's database and its scripts. It goes when the change is recorded or taken back, after a
  sync. The next operation that takes the lock and changes something finds it, waits for an
  apk that is still at work (apk's own lock, ten minutes at most), and forgets it if a commit
  made since has the change. Otherwise it finishes the request: what apk has in its world file
  and its database is installed, for the rest the same `apk add` or `apk del` runs again, and
  the commit is the one the request would have made. An install that cannot be finished is
  taken back as a failed one is; a try is never started again. Since nobody knows how long ago
  it was stopped, the rule of T05.11 decides what goes into that commit, a file somebody has
  changed since is named and not touched, and neither is a service link or the repositories
  file if it is not as the request left it. The cleanup of tries at the start of the machine
  and a list of generations leave the note alone. Checked with a real apk, killed in a script
  of a package, around the commit, and at thirty moments of an install: `test/request-cut.sh`.
- This replaces, for the installed system only, D02.7's `recipe.conf`/`recipe.lock`/
  `overlay/` and the `/data/recipe` user layer of the old D05.1: **the recipe and
  `./build.sh` now build only the live/installer ISO** (ruling 1.29); they do not describe
  the running installed system at all. `recipe.conf` still exists as the thing that builds
  the live medium and seeds the installer's package choices (area 2/11's business); it is
  no longer three-way-merged against a running system because there is no running system
  built from it after install.
- Why. Git-tracked `/etc` is the smallest mechanism that gives the same two things the old
  recipe gave: a diffable history of every system change, and a path back (`git revert`,
  `git log -- /etc/apk/world`) without inventing a parallel file format or a merge step.
- Rejected: keeping a separate `/data/recipe` manifest alongside the real `/etc` (two sources
  of truth that can drift).

### D05.12 Generations, `rang rollback` and the packages it needs (T05.12, 2026-12-26)

- A generation is a commit of `/etc` on the first-parent line of its history; it is named by
  its id only. A rollback makes a new commit, `rollback: to <id> (<subject>)`: history is only
  added to, so another rollback takes it back, and nothing is asked.
- It runs under the lock of `ao` and `rang apply`. Before anything is changed it refuses: on
  what `rang diff` reports (secrets in older commits aside) or could not look at; while a
  package is being tried; for a generation without a lock file, or lacking a protected package;
  for one without `passwd`, `group`, `inittab`, `fstab` or `kernel/cmdline` that the last commit has;
  when nobody could log in as root or as a member of wheel afterwards; when a package is missing.
- A generation without `passwd` (a commit by hand can be one) is refused, not taken with the file
  of the disk in its place: the result would not be what the generation says, and its own commit
  would leave the file out, so that the system differs from its record at once. `shadow` and
  `gshadow` are in no generation and are never deleted. Other files of `/etc` may come and go.
- Packages: each is checked by signature and checksum first, then hard-linked into
  `/var/lib/PRODUCT_ID/rollback`. What is not kept is asked of the repositories; what is still
  missing is named. apk then runs once, without a repository, each package asked for by checksum.
- From then until the commit a note stands in that directory: `ao` and `rang apply` refuse, the
  same `rang rollback` goes on, one to the generation it came from goes back.
- The note ends only by the rollback's own commit: its id is written there before the branch
  moves, and looked for in the whole history. Any other commit made meanwhile stands on
  neither generation, so both ways undo what it changed, like any rollback, on top of it; it
  is named, and stays in the history. Going "back" to it was rejected: it may hold half a change.
- Power cut: apk syncs nothing, so its database may name packages whose files are empty. The
  order of what is synced is in the head of `cli/src/pkg/rollback.rs`. After another start of
  the machine, and until the packages were synced, all in question are installed again. A
  file of `/etc` in which the two generations differ is put right even if it holds something
  else; what it held is kept in git's store and named. git's objects are synced (`core.fsync`).
- The boot image is made again when any file that feeds it differs between the generations a
  resumed run is between, not only when this run changed one; `boot-image` syncs the modules first.
- git's locks on the branch, left by a move that was stopped (`cli/src/pkg/branch.rs`): ours
  only if the same file as a second name (`.git/*.ao`) we gave it while our git, told to
  prepare the move, held it; no name is given up before the git that inherited our flock has
  ended. Then the next run removes it. Anything else stays and is named, with what to type:
  also ours, if the power went in the instant before it had its name. Rejected: content (an
  empty lock says nothing), what runs, and the time of the lock against that of the start (the
  clock may be wrong). The rule is that of the index lock (F94).
- Shown: `test/rollback-cut.sh` cuts an ext4 off at many points (its shutdown ioctl), and
  `test/rollback.sh` a VM, once. Not shown: a disk that loses what it reported as written; a cut
  while musl or busybox is replaced, after which the machine may not start.
- An operation stopped while it records its change (F94; `cli/src/pkg/settle.rs`): the next
  `ao`, `rang apply`, `rang update apply`, `rang rollback`, `rang generations`, `os-try-gc` or
  `ao-priv etc-commit` ends it first; the question of `rang priv` only names it. A lock
  on git's index is ours only if it is the same file as `/etc/.git/index.ao`, which we make
  first and link it to; every other one is left alone and named. If the commit was ready (a
  note says which branch, from which to which), branch and index move to it, with what somebody
  had staged; if not, only our lock goes. If ours was removed by hand meanwhile, or the branch
  went elsewhere, or HEAD names another one now, even at the same commit, nothing is touched and
  the message says what to type; `rang generations` still shows its list then, ends with 1 and
  leaves the note of a rollback. Our lock is looked at once more right before it becomes the
  index, also in an operation that was not stopped. `rang diff` repairs nothing. What HEAD names is compared once
  more when git has its lock on HEAD, so it holds up to the move.
- A program we start may outlive us when we are killed. So a file that one writes (the index a
  commit is built in, the copy of git's index, the indexes of apk) has a name with the process id
  and something random, never used again; a late one writes what nobody reads, and the next
  operation removes it. Only the git that moves the branch is waited for, by its flock.
- `/etc`: every path of the generation is written, but for the files of X22, `.gitignore` and
  what somebody else changed meanwhile (named). In `shadow` and `gshadow` whole lines come
  (locked, and named) or go. git keeps no modes: a file on the disk keeps its own, one that
  returns gets its package's, one of no package becomes 0600 and is named.
- Cache: `/var/cache/apk`, apk's own, linked from `/etc/apk/cache`; filled from the install on.
  After each operation only the packages of the installed system and of the last N=3 package
  sets stay. N counts sets that differ: a commit that edits a file pushes nothing out. Bound
  2 GiB (`APK_CACHE_MAX`), a set that does not fit is dropped whole, and that is said. This
  replaces the pruning by `rang gc` and by a job in D05.1.
- `rang update apply` (T11.17) downloads into a directory of its own, which it removes. It hands
  the packages over to that cache before the first change, so that they are there after an
  update that was cut off too, and tidies it at the end like every other operation. Each
  file gets its name there only when it is whole and on the disk.
- After an update that was cut off, `ao`, `rang apply`, `etc-commit` and `rang rollback` refuse
  as long as something of it is not recorded, and name `rang update apply`: a commit made then
  would pair the new packages with the old `/etc`, and a rollback to it would put that on the
  disk. They wait for an apk that is still at work first (`rang rollback` always: an `ao` may
  have been killed too). When nothing is open they end the note and go on, without a network
  too. `rang rollback` wants the system to be what its last commit says, as ever. For the
  others only what the update may have done counts (`update::unrecorded`): not the paths of
  `/etc` and the packages that differed when it began, which the note has, nor the world file,
  nor a file of a package it was not about. A path changed in `/etc` after the cut does
  count: nothing tells whose it is. The question of `rang priv` before `etc-commit` looks
  only, without waiting.
- The watcher of a full disk (T04.6) may empty that directory. Nothing refills it unasked:
  `rang generations` marks what needs the network, `rang rollback` names the packages.
- Finding F90 (b): apk ends with 0 when the boot image could not be made. `ao`, `rang apply` and
  `rang rollback` compare the kernel in the image with the installed one afterwards; exit status
  5 means "done and recorded, but the machine still starts with the image it had". The next
  operation makes the image again (F90 (a), D02.9). `boot-image` leaves a mark when it fails, so that this holds too when
  the kernel is the same and only files of `/etc` in the image changed. A mark that is new, or
  was written again, since the operation began is its own failure: 5, for `rang update apply` too.
  One that was there before, while nothing may be written to the ESP, is said, and the status stays
  what it is otherwise: that `ao` has made nothing worse. A rollback or an update that goes on
  after a cut makes the image again too.
- A partition that was not found in order at this boot (F93, status 3 of `boot-image`): the
  same. The change is finished and recorded, the image stays, and the last line has the reason
  and the way out. Rejected: refusing beforehand, which would stop a stopped rollback from
  ending, and somebody from going back just when the machine is in trouble.
- Rejected: a boot entry per generation (X22); undoing a half-done rollback automatically (the
  cause, such as a full disk, would stop that too); refilling an emptied cache in the background.
- Room for it: `installer run` asks apk for both sizes, and refuses a disk too small for the
  packages, their files and the boot image (made in `/tmp` of the target) before touching it:
  some 1270 MiB at least without firmware, some 2 GiB with that of a described machine. How the
  rest is reckoned stands at `disk_room` in the installer. Rejected: one fixed smallest size,
  wrong with the next package. A disk that may not be erased at all (the boot medium, one in
  use) is refused with that reason first: `os-data-init --check` answers that alone.

### D05.2 Apps sysroot: retired as the big-app route, repurposed as an optional sandbox (X21.6, X21.9 T05.9)

- Superseded by ruling 1.24/X21.6: "the apps sysroot and the `agent` pack are obsolete.
  Claude Code installs into the root with apk from Anthropic's apk repo; Chromium comes from
  Alpine's repo into the root." The reason the sysroot existed — big native apps must not
  burn RAM or outlive a RAM-root core update — is gone on a persistent root: Chromium and
  Claude Code are `core` route installs (D05.1), updated by the same `apk upgrade` as
  everything else, on the same Alpine branch, with no second apk database to keep in sync
  (R05.3, closed by this change rather than mitigated).
- Decision on T05.9/T05.1 (X21.9, my call, with reason): **repurpose**, do not delete, the
  bwrap-wrapper half of this work (`os-app`, the mount-namespace launcher) as an **opt-in
  sandbox for untrusted or experimental software**, not the default path for any named app.
  `ao --sandbox <pkg>` bootstraps a disposable second apk root under
  `~/.local/share/PRODUCT_ID/sandboxes/<name>` (superseded path, was `/data/apps/sysroot`)
  on first use and runs the program through the same `bwrap` wrapper as before (binds,
  namespace, GPU access unchanged from the old D05.2 evidence). Reason to keep it: the bwrap
  mechanism is real, tested-enough infrastructure (see the Chromium/headless evidence below)
  that is independently useful for running something the user does not want in the shared
  root's package database at all (a one-off binary, a build of unknown provenance) — deleting
  it would throw away working isolation code for no size or RAM benefit, since the old
  reason to use it (RAM budget) is gone but the isolation benefit (packaging/filesystem
  boundary, not a security one, same honest limit as before) is not.
  `direct` launch mode (D05.2's `direct` vs `ns` distinction) is retired with the sysroot:
  there is no second root to launch "directly" out of any more; a `core` install already
  runs in the real root's own namespace by definition.
- Original evidence (unchanged facts, now read as "general bwrap feasibility" rather than
  "the Chromium route"): `apk add -s chromium` 228 packages / 883 MiB; a sysroot with
  `alpine-baselayout busybox chromium font-dejavu` 239 packages / 894 MiB; `bwrap --bind ...
  /usr/bin/chromium --version` ran unmodified in the namespace; headless `--dump-dom` crashed
  identically with and without `--no-sandbox`, in bwrap and in a plain chroot (not a bwrap
  bug; still undiagnosed, carried to T05.9's new Done-check below since the sandbox route
  still needs it if anyone uses `--sandbox chromium`).
- Rejected: deleting the sandbox mechanism outright (loses isolation for a case the project
  will plausibly need: `ao --deb` already proves users want to try unvetted software; a
  native-binary equivalent of that is a reasonable ask); keeping it as the only route for
  "big" apps by package-size heuristic (X21.6 explicitly closes that: size is no longer the
  deciding factor, trust/provenance is, and only the user can judge that per package).

- **As built (T05.9, 2026-12-28; `cli/src/sandbox.rs`, `test/sandbox.sh`).** This is what counts
  where the points above say something else: of the old code nothing is left. `ao --app`,
  `/usr/bin/os-app` and `/data/apps/sysroot` are gone; the launcher handed over the display, the
  GPU, D-Bus and `/data` with the home in it, which is the opposite of what the route is for now.
  `/etc/os/apps-sysroot.conf` keeps its name and stays: the installer and `rang audit` read the
  mirror from it.
  - **What a person types.** `ao --sandbox [--net] <package>` installs it and is also the update,
    `ao --sandbox --rm <package>` removes it, `ao --sandbox --run [--net] <package> [command]`
    starts something in there (a shell without a command). One package, one sandbox. Only the
    account itself: root is refused, `doas` is never asked for, and `/etc`, its history and the
    system's package database do not change. Nothing comes here by itself: only an entry of the
    commands table marked `@box` names the route (D05.6), and no shipped entry is.
  - **Places**, below `~/.local/share/PRODUCT_ID`: `sandboxes/<package>` the root,
    `sandboxes/<package>.home` the home its programs see, `sandboxes/.work` what a request is
    making or removing, `export/bin/<command>` a script per command.
  - **apk as an ordinary user.** apk 3 has `apk add --usermode`: it does not change owners and
    makes a user namespace itself for the scripts of the packages (as "root" of that namespace,
    in a chroot). It needs no subordinate ids and no `unshare` of ours. Two consequences: every
    file belongs to the account, and a few scripts say that a `chown` failed (`etc/shadow`), which
    means nothing here.
  - **Signatures.** `--keys-dir /etc/apk/keys` and `--repositories-file
    /etc/apk/repositories`: the system's, by absolute path, so that a root can neither bring a key
    nor add a repository. `--allow-untrusted` is nowhere. A repository of an unknown key ends the
    request, and so does a package that is not the one of the signed index (both tested).
  - **Scripts of packages.** A chroot does not hold a process that is root in its namespace, so
    apk itself runs in bwrap. First, outside, `apk cache download` fetches the packages and checks
    them, and runs none of their code; then `apk add --no-network` installs them where there is no
    network, no home and no `/run`, and only `.work/cell` can be written to. apk is the system's
    and the root is new each time, so nothing a package left can meet apk outside.
    The scripts can write to all of `.work/cell`, so a name in it says nothing afterwards: one
    can move the new root away and leave a link to `/` there (`test/sandbox.sh` has a package
    that does it). So `ao` first moves the root to `.work/root`, where no script reaches, even one
    that still runs, and takes it only if it is the directory it made (same device and
    inode); then the places bwrap mounts on must be directories in it, not links. Of what the
    scripts wrote, only the list of files is used outside, and of that only plain names in the
    directories for commands. A link in the place of a root or of a home is not run, updated or
    removed.
  - **What a program sees.** Its own root, read-only; its home, as `/home/user`, account `user`;
    an empty `/tmp`, `/var/tmp` and `/run`; a `/dev` of its own; its own processes; of the environment
    the terminal, the language and the time zone. Not: the real home, `/run/os/priv.sock` and the
    other sockets of `/run`, D-Bus, a display, sound, the GPU. It cannot make a namespace of its
    own (`--disable-userns`) and ends with the `ao` that started it (`--die-with-parent`). A
    file is given to it as input, not by name, which is a price: `jq . < file` works, `jq . file`
    does not. Rejected for that: binding the current directory, which is the home in most
    terminals.
  - **Network: no, until asked for.** `--net` at the install is written into the scripts;
    `--run --net` is for one start. It is all of the network or none: with it a program reaches
    the services of this machine on localhost and its abstract sockets too, and `ao` says so.
  - **The terminal.** Typing into it (`TIOCSTI`) is off for the whole system (D03.4,
    `dev.tty.legacy_tiocsti=0`), so a program keeps the session it was started in and with it job
    control. Where that switch is not 0, `ao` gives `--new-session`. What a program prints is not
    filtered.
  - **Its name.** The scripts are in `export/bin`, the directory `ao --deb` has for its own
    (D05.3) and the last one of the `PATH`, and not in `~/.local/bin`, which is the person's and
    comes earlier: a command of a sandbox never takes the place of one the system or the person
    has. `ao` says when another one comes first, and how to start the one in the sandbox. A file
    of the name which is not from this sandbox stays and is named (`ao --deb` does the same the
    other way round).
  - **Update and interruption.** A root is never changed in place. Each request makes a new one in
    `.work` and exchanges it for the old one when it is whole; the home stays, and the network is
    decided again. A request that fails leaves the sandbox as it was. For one that is killed the
    order is this, under one lock:
    1. the new root is made in `.work/root`: until here nothing of the sandbox has changed;
    2. `sandboxes/.unfinished` is written, in one piece: the package, the network, the inode of
       the new root and its commands;
    3. the old root goes to `.work/old`, and the new one to its place;
    4. the scripts of the commands are written, `.unfinished` is removed, `.work` is emptied.

    Every request, `--run` and one for another package included, first looks for `.unfinished`
    and ends what it names before anything of `.work` is wiped. If the root in place is the new
    one, by its inode, it goes on from there: its commands are written again, with its network.
    If not, the old root goes back, and the scripts are still those of that one. A removal is
    written down too, before it takes anything away, and is only ever ended: its root does not
    come back. `ao` says which it was. `--run` takes the lock only if there is something to end.
    If the old root cannot be put back, every request says where it is and touches nothing.
    Rejected: an exchange of the two in one step (`renameat2`), which needs a crate or unsafe
    code and leaves the commands to be put right all the same. The unit tests kill each request
    before each of its changes.
    `apk upgrade` and `rang apply` know nothing of sandboxes: who has one updates it. Programs
    that run should be ended first.
  - **What it is good for, as `ao` and ao(1) say it.** It protects the files and the session from a
    program that is curious or goes wrong. It does not protect from one that attacks the kernel,
    which it shares, and sets no limit to memory, processor or disk. A program with a window does
    not start: Chromium and the GPU stay out of scope (R05.2). Backups leave sandboxes out.
  - **Cost.** `bubblewrap` is in the base set of the installer (66 KiB). The sandbox of jq is 3 MiB
    (`du -sm`, 7 packages with the shell and the directories every root has); making it takes the
    package lists and about 1 MiB of packages from the mirror each time, since nothing is kept.

### D05.2a (history) Big native apps: an apps sysroot on /data, run in a mount namespace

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

### D05.3 Boxes for .deb software: podman, rootless, storage under `/home` (path superseded, X21.2)

- Path note (superseded, ruling 1.24/X21.2): every `/data/boxes/...` path below moves to
  `~/.local/share/PRODUCT_ID/boxes/...` (or wherever area 4 lands the per-user data tree on
  the single LUKS2 root, since `/data` as a separate partition is retired) — same layout,
  same reasoning, different mount point, because storage is now simply part of `/home`. This
  file keeps the old `/data/boxes` spelling below for the parts unchanged since 2026-12-23;
  do not read it as a surviving `/data` partition.
- Decision. distrobox + podman stay **core** route packages (X21.6 retires the old `boxes`
  dm-verity pack: on a mutable installed root they are plain `apk add` into the root, not a
  mounted pack; profile `dev`, on by default, omitted in the `min` profile remains a recipe
  concept for what the installer offers, not a pack boundary). Containers, images and
  volumes live on `/data/boxes` (owner user, inside the LUKS2 volume; path superseded as
  noted above). The default box is `debian:trixie` named `deb`, created on first `ao --deb`.
  Why a core install and not a sandboxed sysroot: rootless podman needs
  `newuidmap`/`newgidmap` (setuid helpers), user namespaces with a subuid range, and cgroup
  access; none of this works from inside a bwrap sysroot (one-line id map, D05.2). The cost
  is small enough to simply be part of the root:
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
- Rejected: podman inside a bwrap sandbox route instead of core (breaks setuid helpers, see
  Why); Docker (root daemon); fuse-overlayfs by default (slower, an extra moving part);
  LXC/systemd-nspawn (no systemd).
- Evidence: package sizes and counts from `apk info -s` and `apk add -s` in alpine:3.25 (above).
  The real rootless `podman run` is in "As built" below.
- **As built (T05.3, 2026-12-27; `cli/src/boxes.rs`, `install_boxes` in the installer, `test/boxes.sh`).** Where it differs
  from the text above, this is what counts.
  - *In the base set, for everybody.* Measured with `apk add -s` against the installer's set: 225.9 MiB in 131 packages without
    podman and distrobox, 299.9 MiB in 167 with them: **+74 MiB, +36 packages, 29 MB of download**. The first box takes about
    850 MiB, so podman on demand would save a tenth of what the route costs, and would make the first `ao --deb` a change of
    the system that needs root. Who has a small disk removes them (`ao rm podman distrobox`), and `ao --deb` then says how to
    get them back. The boot images do not hold podman: only the installed system has it.
  - *No setting of podman is ours.* Its defaults are what was asked for: overlay without fuse-overlayfs on ext4, images and
    containers in `~/.local/share/containers`. No `storage.conf`, no `fuse` module, no `cgroup_no_v1=all` (OpenRC mounts cgroups
    v2 alone by default, and elogind starts that service). `/` stays a private mount: podman warns about it once after a start,
    and all it means is that a disk mounted later is not seen in a box that already runs. The installer writes `/etc/subuid` and `/etc/subgid` for the account
    it makes, has `tun` loaded at boot (pasta), adds the directory of exported commands to the end of the PATH
    (`/etc/profile.d/zz-boxes.sh`: the files there are read in the order of their names, and mise's adds to the end too), and marks the
    account as lingering (`/var/lib/elogind/linger/<user>`): `/run/user/<id>` is there from boot on and stays after a logout.
    Without that a logout deleted podman's record of what runs while the box went on running, and the next command started a
    second copy of it on the same files (seen, 2026-12-27). A box ends with the machine, or with `podman stop`. `newuidmap`
    comes from `shadow-subids`, with file capabilities, not setuid.
  - *A web address is refused*: "download the file first". A URL would need checks of its own (redirects, size, a page instead of
    a file), and a file that is on the disk can be looked at before it is installed.
  - *A package is what the person named*, a file is known by its first bytes, and a name is a plain Debian package name: what
    `apt-get` reads as an option, a version or a removal (`foo-`) is refused.
  - *Exports* are the files the named packages have in `/usr/bin`, `/bin`, `/usr/games` and `/usr/local/bin` (`dpkg-query -L`),
    not a difference before and after, which would export the commands of every dependency. Each gets a small script of ours in
    `~/.local/share/PRODUCT_ID/export/bin`, not one of `distrobox-export`: that one offers to make another box when ours is
    missing. The directory is ours alone and last on the PATH, so no command of the system is replaced, and a reset deletes only
    files that carry our mark. `.desktop` files are not exported yet (out of scope of T05.3).
  - *The list* is `~/.config/PRODUCT_ID/deb.list`, one package per line, not a line in the recipe: nothing under `/etc` changes and
    nothing runs as root for a box, which is the account's own. It is in the backup; images, boxes and exports are not
    (D04.11). A copy of each installed `.deb` file is in `~/.local/share/PRODUCT_ID/boxes/deb-files`, for the reset.
  - *What a box sees of the home: all of it, read and write, at its own path.* That is what distrobox is for (an editor from a
    `.deb` has to open the person's files), and hiding parts would be a sandbox that is easy to leave: a promise we could not
    keep. Instead the box has a HOME of its own, `~/.local/share/PRODUCT_ID/boxes/deb-home`, so that settings do not mix, and
    `ao --deb` says before it makes the box that this is no protection. Software that is not trusted does not belong in it.
    Root in the box is the account outside: it cannot read `/etc/shadow`.
  - *`rang box reset deb`* says what goes (the container with everything changed in it by hand), what comes back and what stays,
    and asks. It fetches the image first and keeps the old box under another name until the new one has its packages and its
    commands are exported. Everything that can fail comes before the old one is removed, and a failure puts back the box and
    the scripts. The commit point is one file replaced in one step, `~/.local/share/PRODUCT_ID/boxes/deb.state`: the id of the
    complete box, and its commands. The new box is synced to the disk before it, and it is before the old box goes, so a power
    cut counts as any other end. After an interruption, at whatever step, it says what to do: with the old id in it the
    reset is undone, with the new id it is finished, and a box whose id it does not have is half made and goes. The next request
    says which, and does it after the yes, not before. It deletes no file of the home, the box's own home included.
    When the file is replaced and only the sync after it fails, that is no failed change: the new box and its commands stay,
    the message says that they are not known to be safely on the disk, and no box goes in that request. Each request writes the
    file again and syncs it before it does anything else, so no box is removed on a state that a power cut could take back.
  - *Which box is ours, a label says* (`PRODUCT_ID.box=deb`, from its creation on), never its name. A container somebody made
    with the name `deb` or `deb.before-reset` is not touched, with `--yes` neither: the request is refused, with the command to
    rename it. So is a request when a file of the person has the name of an exported command.
  - *A box that does not answer is not an empty one*: when `dpkg-query` fails, the request fails and no script is removed. A
    package of the list that is not in the box (its file was missing at a reset) is known from the list of all packages.
  - A reset needs the network and is refused without. Only the box `deb` can be reset: of others nobody recorded the content.
    `rang box list` shows them; there is no `--box` or `--image` yet, `distrobox create` does that.
  - *Every start of the box has a pipe of its own* (F125). `distrobox enter` on a box that does not run waits for "set up" on a
    named pipe in its cache directory, called after the box. Of two that start one box at once each takes lines of the other's,
    until one waits for ever: seen with two exported commands at once after a stop (7 rounds of 10), and with the `distrobox
    enter` a killed reset leaves behind (1 of 12). So the exported script starts a stopped box with a call of its own, and that
    call, like the one of `ao`, gets a new, empty `XDG_CACHE_HOME`; the command after it finds the box running and has the
    person's. Not a lock: it would go with the killed request, while the `distrobox enter` that request started goes on
    reading; and handed down to that program it would stay held by the box, for as long as the box runs.
  - *What stands still is given up after 10 minutes*, not what is slow (F125): podman waits without an end for a server that is
    there and says nothing. For the image that is the bytes podman reads, for the set-up of the box the bytes in it; less
    than 64 KiB in 10 minutes counts as nothing. A request says before the download and before the set-up what it waits for.
    3 hours stay as the limit for all of a step.
  - *1.5 GiB have to be free* before a box is made (the block on new boxes that D04.10 left to this task). Nothing here runs
    `podman system prune`.
  - *Packages of a vendor's repository* (`@microsoft` in the table of commands) need that repository in the box first: the
    lookup of a missing command names the two steps, `rang repo add` and `ao --deb` (T05.8, D05.7), and offers no single line,
    which would fail for who has not done the first.

### D05.4 mise: a binary and its data on `/home`, a small runtime in the core (path superseded)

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
- As built (T05.7), where the lines above were silent or still describe the `/data` layout:
  - The installed system has no `/data` and no bind mount (D04.14): `~/.local/share/mise`,
    `~/.cache/mise` and `~/.config/mise` are plain directories of the home on the one root
    filesystem, at mise's own defaults.
  - `ao mise` installs one release, named in `cli/src/mise.rs` (`VERSION`), from that
    release's `mise-v<version>-linux-<arch>-musl.tar.gz` on github.com (member
    `mise/bin/mise`). "Checksum-verified against the release manifest" is: the archive must
    have the SHA-256 the release's own `SHASUMS256.txt` lists for it, and the program in it
    must start and report that version; only then is it moved to `~/.local/bin/mise`. Both
    files come over TLS from the same host: this catches a damaged or swapped download, not
    a release replaced at its source. A SHA-256 kept in this repository (as `keys/` does
    for a vendor's key) would; it is not there yet.
  - Nothing runs as root and `/etc` does not change: mise is no package, so there is no
    line in `/etc/apk/world` and no commit. The manifest of D05.1 step 3 is not built for
    this route: what the account chose is in `~/.config/mise/config.toml`, mise's own file.
    `ao mise <tool>...` installs mise if needed and runs `mise use -g <tool>...`.
  - Route word or package name (decided in one place, `mise::word`): `mise` as the first
    word of a request that is not a flag is the route, whatever flags stand before it
    (`ao --yes mise` is `ao mise --yes`). Where a package name is expected (`ao add mise`,
    `ao try mise`, `ao htop mise`) it is refused, exit 2, nothing installed. The package of
    that name is reached only with the route for packages named: `ao --core mise`
    (`ao try --core mise` to try it). The lookup for a missing command (D05.6) prints
    these lines, and `ao mise <tool>` for a command of a toolchain, and starts neither.
    For the word `mise` itself it prints `ao mise` (F75).
  - The profile is `/etc/profile.d/mise.sh`, written by the installer into the install
    commit; the login shell is `/bin/sh`, which reads it. Beside `MISE_ALL_COMPILE=false` it
    sets the same for each of the four languages mise can also build from source (F75):
    `MISE_NODE_COMPILE`, `MISE_PYTHON_COMPILE`, `MISE_RUBY_COMPILE`, `MISE_ERLANG_COMPILE`.
    In mise 2026.12.18 the setting of a language wins over the general one (`settings.toml`,
    `all_compile`: "a tool's own setting takes precedence"; `src/config/settings.rs`:
    `compile.or_else(|| all_compile.then_some(true))`), so a general `false` neither stops a
    language's `true` nor forbids the compile mise falls back to when a prebuilt archive is
    missing. A language's own `false` does: the install fails with a message. ruby and
    erlang have no prebuilt archive for musl today, so they fail; a person who wants one
    compiled calls mise with that language's setting at `true`. "Never compile" covers these
    four: what is built from source by its nature (`cargo:` crates, `go:` modules, a
    plug-in's own build script) has no such setting. It sets `MISE_NODE_NPM_SHIM=false` while bash is not installed: mise
    replaces a new node's npm with a bash script, and `mise use -g node@22` fails on a
    system without bash (exit 127 from that script; reproduced in a container).
  - `ao mise <tool>` does not count on the profile, which a service, the launcher or an agent
    has not read: it sets the same ones on the mise it starts, the last under the same
    condition, over whatever its caller has, and an environment variable wins over mise's
    config files. A person who wants a compile calls mise. A unit
    test runs the installer's profile and compares the two.
  - `~/.local/bin` and `~/.local/share/mise/shims` go to the end of the PATH, after the
    system's directories: a file in the home never takes the place of a system command.
  - `libstdc++` and `libgcc` are in the installer's base set (2 978 024 bytes of files),
    not in the live image. The installed root did not grow by them: both were installed
    before, as dependencies of `binutils` (which `efi-mkuki` needs); the base set of 13
    names installs the same 66 packages as the one of 11. Naming them records the need.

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
| `apk` | package, optional `@box` | `ao <pkg>` (route per D05.1; `@box` = `--sandbox`, superseded meaning, was `--app`, D05.2) |
| `deb` | package, optional `@REPO` | `ao --deb <pkg>`; `@REPO` must be declared |
| `mise` | `tool[@version]` | `ao mise <tool>` |
| `mise` | none; only for `NAME` = `mise` (F75) | `ao mise`: the route itself, which installs the program mise |
| `alias` | existing command | "did you mean `fd`?" and run it if the user agrees |
| `note` | text | print the text, install nothing |

Corrected 2026-12-26, T05.6 (review of pull request 40): the third column is the line the
lookup prints only where that line does what it says. `ao <pkg>` is printed as
`ao add -- <pkg>` for a package whose name `ao` reads as a verb, a route or a flag (`which`,
`add`): the names come from `ao`'s own table. The package named `mise` is printed as
`ao --core mise` (T05.7: `ao add mise` is refused, D05.4), and the answers of the question
run `ao` with `--core` too. An `@box` entry gets the line of its
route, `ao --sandbox <pkg>`, since T05.9, but no question: the keys of the question are `ao add`
and `ao try`. A `deb` entry of
a vendor's repository has no line, and says the two steps instead (D05.7). A `mise` entry has its line, `ao mise <tool>`, since T05.7;
whether a route is built is read from `ao`'s table, and the lookup starts no route. `--json` has `install` (the same line) or
`no_install` (the reason). Added 2026-12-26, T08.16: with `install` come `install_argv` and,
for a package of the system, `try_argv`: the command as a list of words, `/usr/bin/ao` first
(`["/usr/bin/ao","add","--","htop"]`), for a program that runs it without a shell. The line,
the question on the terminal and the two lists are made from the entry's one hint, and a test
compares them for every entry of the database. The lookup reads the `PATH` as the shell does (an empty element
is the current directory, a relative one is relative to it), and one test says what a
command is for the exact lookup and for the typo scan: a file with an execute bit, or a
link to one.
Added 2026-12-26, F75: the line `mise mise ["description"]`, a `mise` entry with no target. It
means the route itself, and its line is `ao mise`; any other name without a target is an
error, since the route installs one program. It is in the hand-written `overrides.cmd`, so the
generator writes no `apk` line for `mise`, the package D05.4 rejects. `--json` has no
`target` for it. An entry `NAME apk mise` still means the package: `ao --core mise`.
Rules: `NAME` is `[A-Za-z0-9._+-]+`; a name is defined once per file (later file wins, D05.6 order
below); `deb` lines naming an undeclared `@REPO` are errors; `check` exits non-zero on error
and prints one line per error (`file:line: message`). The checker is part of the views crate
(`vw check` sibling, subcommand `cmd check`, area 7 owns the crate; we add the grammar).
Descriptions are one line, at most 80 characters.

**Layers** (later overrides earlier; paths superseded, ruling 1.24/X21.2: `/data/commands` was
a separate git repo on the `/data` partition, now simply `/etc/PRODUCT_ID/commands` under the
same `/etc` git repo as everything else, D05.1a):
1. `/usr/share/PRODUCT_ID/commands/*.cmd`: generated, in the image, ~1000 lines (~80 KB, estimate).
2. `/etc/PRODUCT_ID/commands/*.cmd`: user entries, under the `/etc` git repo (D05.1a).
3. `/etc/PRODUCT_ID/commands/learned.cmd`: appended when the user accepts a long-tail answer.

Corrected 2026-12-25, T05.6: layers 2 and 3 as built. The lookup runs as the person, never
as root, so what the person adds and what is learned are in the person's home, where area 4
(D04.14) already has them: `~/.local/share/PRODUCT_ID/commands/*.cmd`, with `learned.cmd`
in it, which wins over every other file. `/etc/PRODUCT_ID/commands/*.cmd` is read too, as
the system's own layer between the shipped one and the person's; nothing writes there. The
shipped layer is about 2 800 lines (199 KB), not 1 000. `alpine.idx` is read when it is in
the shipped directory; it is not shipped (F45). `typo.idx` is not a file: the names are
those of the layers and of the `PATH`, read at each lookup.
Plus two non-DSL data files in the image: `alpine.idx` (`cmd<TAB>package` for the whole Alpine
`main` + `community` `cmd:` index, ~9 000 lines, ~250 KB, estimate) and `typo.idx` (names for the
distance match = PATH + all DSL names).

**Lookup at a miss, named `ao which` per ruling 1.27** (renamed from the earlier working name
`rang cnf`; `rang cnf` stays as a deprecated alias for one release since it was already used
elsewhere in this plan). The bash hook (below) calls `ao which <name>`; budget is per step,
total target under 50 ms for everything before the agent:
1. Already installed in another route? (box exports, mise shims, `try.list`): print
   "installed, not on PATH here" and stop. (`/data/apps/export/bin` is retired with the apps
   sysroot, D05.2.)
2. Exact name in the DSL layers (3 -> 2 -> 1). Hit: show the line's route, description,
   `Install with: ao <name>`, ask `[y/N]`.
3. Exact name in `alpine.idx` (offline) or `apk search -e cmd:<name>` when an index is cached:
   hit -> route `apk`.
4. Typo match, Damerau-Levenshtein <= 2 against `typo.idx`: "did you mean `htop`?".
5. Answer cache `/etc/PRODUCT_ID/cnf-cache.tsv` (superseded path, was `/data/cache/cnf.tsv`;
   excluded from the `/etc` git repo's tracked set since it is a cache, not configuration)
   (name -> accepted line or "none", with a date).
   Corrected 2026-12-25, T05.6: the cache is `~/.cache/PRODUCT_ID/cnf.tsv`, the path area 4
   (D04.14) and the backup rules have; a file under `/etc` could not be written by the lookup.
6. The local model, if installed (`routing.cnf=local`, the default, X4): one question, about 100 tokens in and one line out. The answer is
   accepted only if it **parses as one DSL line with an allowed route**, the package exists
   (`apk search`, Debian Contents, mise registry), and the user confirms. Accepted -> appended
   to `learned.cmd`; so the next miss of the same name costs 0 tokens.
7. Then it stops and offers "ask the agent" as an explicit action (`rang agent ask`). `ao which` **never** calls Claude automatically (X4: a Claude call costs ~12k tokens; ruling 1.27 restates this explicitly for the Korn-shell/bash follow-up).
   Corrected 2026-12-25, T05.6: steps 6 and 7 as built on the plug-in API (D06.4). There is
   no `routing.cnf` setting yet (T06.4): "the local model" is the active agent, when its
   definition says `needs none` and `caps oneshot` without `cost` and its `ask` line names no
   model; any other agent is step 7. The answer is taken for the routes that can be checked
   on the machine without the network: `apk` (a package the database knows), `alias` (a
   command that is installed or in the database) and `note`; `deb` and `mise` are refused
   until their indexes are there. The question is asked only where a person is at the
   terminal.
Nothing installs without a keypress; the agent never acts on a miss by itself. Proposals offer `[t] ao try` or `[a] ao` (X16).

**Shell hook (ruling 1.26/1.27).** Claude Code requires `bash` or `zsh` for its Bash tool
(docs, setup page, "Alpine Linux and musl-based distributions"); busybox ash and the Korn
shells considered and rejected at ruling 1.25/1.26 have no `command_not_found_handle`.
Decision, confirmed rather than superseded by the rulings: **bash is in the core and is the
interactive login shell** (ruling 1.26, area 8 D08.1/D08.2 build the session on it).
`/etc/bash/bashrc.d/cnf.sh` defines
`command_not_found_handle() { ao which "$@"; return 127; }` (ruling 1.27: "bash's
`command_not_found_handle` calls the same local lookup and prints the suggestion, never an
agent"). busybox `sh` stays `/bin/sh` for system scripts.

Corrected 2026-12-25, T05.6, three sentences of the paragraph above, from what the image
holds:
- busybox ash does have the hook: the busybox the recipe pins (1.38.0-r13) is built with it
  (the string `command_not_found_handle` is in the binary, and a function of that name is
  called with the name of the missing command; test/cnf.sh types into it). It hands the
  function the name only, not the arguments, and the status of the command is 127 whatever
  the function returns.
- bash is not in the core today, and the account's login shell is `/bin/sh`, busybox ash,
  on the live medium and on the installed system (F71; since T08.1, 2026-12-26, the
  installer adds bash and makes it the shell of the account, and `ao rm` protects it; the
  live medium is as it was). So the function is defined where
  that shell reads it, `/etc/profile.d/cnf.sh`, which `/etc/profile` sources in every
  login shell, bash's included.
- the bash package does not read `/etc/bash/bashrc.d/`: its `/etc/bash/bashrc` sources
  `/etc/bash/*.sh`, in every interactive bash. The file for an interactive bash that is no
  login shell is therefore `/etc/bash/cnf.sh`, which sources the one above.
The function is `ao which -- "$1"` and `return 127`; in a shell that is not interactive the
lookup's standard input is `/dev/null`, so that it asks nothing.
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
- As built (T05.8), where the lines above were silent, or speak of the `/data` layout and of the recipe:
  - *Form.* `rang repo add <name> <url> <suite> [<component>...] --key <file|https-url> [--arch <arch>]`, the words of the
    `deb` line a vendor publishes; `rang repo add <name> --key ...` for another key; `rang repo rm <name>`; `rang repo list`.
    The words end up in a file apt reads, so each is one word of letters, digits and a few signs: no blank, no line end, no
    bracket, no `$`. The address is http or https (what apt fetches is checked by signature either way) and has no account in it.
  - *Where.* What was approved is the account's, as the box is: `~/.config/PRODUCT_ID/deb-repos/<name>.repo` (address, suite,
    components, approved fingerprints) and `<name>.gpg`, beside `deb.list`, in the backup of the home. Nothing runs as root,
    `/etc` does not change, and there is no `@REPO` line: the table of commands says where a package is, not what a person
    trusts. In the box each repository is a `.sources` file with `Signed-By` and a copy of the key under `/etc/apt/keyrings`;
    all are written together when one changes, and into every new box before its packages. A box is not made for a repository.
  - *The fingerprint is ours*: `cli/src/pgp.rs` reads the key file and calculates it, because the system has no OpenPGP
    program and the question comes before there is a box. What is stored is the bytes it read, without the text around them,
    so no other program finds a key there that was not shown. All keys of a file are shown. Refused: secret keys, keys
    of another version than 4, anything that is not wholly public keys, more than 256 KiB. A name in a key is what the key says
    of itself, and the text says to compare the fingerprint with the vendor's. A key from an address: https only, and a
    redirect to http is refused.
  - *Who approves.* The answer at the terminal. There is no `--yes`: agents and scripts put it behind every command, and here
    it would approve a key nobody read. Without a terminal only `--fingerprint <fingerprint>` does, once for each key of
    the file; another one is refused. That stops an accident. It does not stop a program of the account that means to: it can
    copy the fingerprint that was shown, answer on a terminal it opened itself, or write the two files, or the box, directly.
  - *Not through the broker* (this replaces "through the broker when called by an agent" above). The question on console 12 is
    the only one a program of the account cannot answer by itself, but it protects what only root can do. The repository, the
    key and the box belong to the account, and any of its programs can write them without asking anybody; and what a
    package does in the box, as the account, that program can do already. A question there would be asked of the honest caller
    only, would look like a protection, and would have a person type the password for something that needs no root. The verb
    `repo-trust` of the broker stays for a key of the system itself (apk), which is not built.
  - *A changed key* makes `apt update` in the box fail, with exit status 100, until a key was approved again, in both cases:
    - The vendor signs with another key. By itself apt only warns, and ends with 0, when it has older lists: the box gets
      `APT::Update::Error-Mode "any"` with its first repository. A repository that cannot be reached is then an error as well;
      `ao --deb` goes on with the lists it has, as before. After apt's own message, which names the missing key, a hook of ours
      in the box says what to do. The new key is shown beside the approved one. A key the repository does not work with
      is not kept: everything is put back. So an old key or record that is there and cannot be read stops the request first.
    - The key file in the home is not the approved one any more. The box has its own copy, so apt never uses the other file; a
      hook compares the two before an update and fails, and `ao --deb` and `rang box reset` refuse. `rang repo add` and
      `rang repo rm` of another repository do not: they name the one that is not in order, the box keeps what it has of it, and
      updates go on failing. So several of them (a backup restored by half) can be mended or removed one after the other. This shows
      a mistake or a careless program; who changes the record and the box too is not seen.
  - *`rang repo add` that is killed* half way leaves the record in the home, and perhaps not in the box. The hook compares
    the record as well as the key, so an update in the box fails while it has an older address or key, and names the repository.
    A new one that never got to the box is not named by anything: `ao --deb` just does not find its packages. Neither is
    mended by itself: the person gives the same `rang repo add` again, or resets the box.
  - *`rang repo rm`* removes no package. It names what the box has installed from the repository, says that it gets no updates any
    more, and that `rang box reset deb` will fail while `deb.list` names a package only that repository has (the old box stays).
  - *The log* is `~/.local/state/PRODUCT_ID/software.log`, mode 0600: one JSON line for each `repo-add`, `repo-key` (another key for one that
    was there) and `repo-rm`, with the time, the address and the fingerprints; nothing for a request that was refused. Not `/var/log/software.log`:
    that directory is root's, and no root is involved. Nothing else writes such a log: for packages of the system the commits of `/etc` are the record.
  - *Not done*: T1 of the table. The table of commands has the address and the SHA-256 of Microsoft's key file, but not where
    that file is, so `rang repo add microsoft` alone cannot work yet.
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

- Area 2 (superseded by ruling 1.29): area 2's recipe/`build.sh` now builds only the
  live/installer ISO (X21.4); it no longer reads a "user layer" from a running installed
  system, since there is none to fold back in. Still shared: the stub package for F8
  (D05.1a's install path is unaffected by it), and cmdline `cgroup_no_v1=all` which area 2
  carries on the installer-built system's own cmdline generation (X21.3). `CORE_ADD_MAX` and
  `pkg-replay` are retired with D05.1.
- Area 3: subuid/subgid range at user creation, `cgroups` OpenRC service, bash in the core as
  the login shell (ruling 1.26), `libstdc++`/`libgcc`, `bwrap`, podman package set per profile.
- Area 4 (superseded paths; this area no longer adds `apps/sysroot`/`apps/export` under a
  separate `/data`, D05.2): paths now under the single root/`/home` volume (X21.2) —
  `/etc/PRODUCT_ID/commands`, `/etc/apk/cache` (-> `/var/cache/apk`), `~/.local/share/PRODUCT_ID/sandboxes`
  (optional, D05.2), `~/.local/share/PRODUCT_ID/boxes`, `~/.local/share/mise`, `~/.local/bin`,
  `/var/log/software.log`; quotas; backup includes `/etc` (the git repo, D05.1a) and excludes caches.
- Area 6: the agent calls `ao`, `ao try`, `ao rm`, `ao which`, `rang repo` (never `apk` directly); privileged steps go
  through `rang priv` (D06.8); the `ao which` long-tail step uses the agent plug-in `ask` verb (D06.4).
- Area 7: `cmd check` subcommand shares the lexer crate; descriptions seed the CLI catalogue.
- Area 8: login shell bash (ruling 1.26); launcher lists box exports and sandbox app exports; notifications.
- Area 9: signing of Anthropic's and the project's own apk repos that carry T0/T1 fingerprints; log format; the broker.
- Area 10: tests in Tasks; the installed-system QEMU test (10 D10.2) now exercises `ao`/`ao which` on a disk image, not a RAM root.

## Risks

- R05.1 apk install of an 880 MiB closure (Chromium + Claude Code, now both `core` route) is slow on small SSDs or first run on Wi-Fi. Likelihood high, impact medium. Mitigation: progress output, resumable cache in `/var/cache/apk`, size shown before confirming.
- R05.2 Chromium's sandbox or GPU path fails inside bwrap, relevant only to the optional `--sandbox` route now (D05.2; spike did not reach a page load for that case). Likelihood medium, impact medium (lower than before: Chromium itself is a direct `core` install, not sandboxed by default). Not a risk while the route gives no display and no GPU (T05.9, D05.2): a program with a window does not start in there.
- R05.3 Superseded/closed by ruling 1.24/X21.6: the old risk was two musl versions (core vs sysroot) drifting; with Chromium and Claude Code both as `core` installs there is one apk database and one musl, so this risk is retired. The optional `--sandbox` route (D05.2) can still drift from the core by design (that is its point), tracked as the honest limit already stated there, not a risk to mitigate.
- R05.4 Superseded/closed by ruling 1.24: "replay at boot fails offline" cannot happen any more, there is no replay step (D05.1). The equivalent new risk is R05.4a below.
- R05.4a (new) `ao try`'s logout-time removal (`os-try-gc`, D05.1) fails to run (crash, power loss) and a tried package silently becomes permanent. Likelihood low, impact low (same outcome as the user running `ao add` by mistake; discoverable via `rang doctor` diffing `/etc/apk/world` against the git history). Mitigation: `os-try-gc` also runs at next boot for anything still in `try.list`, not only at logout.
- R05.5 F8 resurfaces on kernel upgrade (mkinitfs returns) — now specifically about the **live/installer medium's** mkinitfs trick (X21.9 note: the installed system's own `mkinitfs` is a normal, intended dependency per X21.2, so F8 does not apply there at all). Likelihood high if left as is on the live medium, impact medium (bloat, trigger errors). Mitigation: the stub package (S3 conclusion), T05.4, scoped to the live/installer build.
- R05.6 A bad generated DSL entry installs the wrong thing. Likelihood low, impact medium. Mitigation: confirmation always, `cmd check`, coverage floor, review of every generator diff.
- R05.7 Debian boxes contain unvetted software with network access and `/home` access. Likelihood medium, impact medium. Mitigation: documented as convenience boundary; box home is `~/.local/share/PRODUCT_ID/boxes/<name>-home` (superseded path, was `/data/boxes/<name>-home`), not the real home, unless `--share-home`.
- R05.8 tldr CC BY 4.0 attribution forgotten. Likelihood low, impact low (legal). Mitigation: ATTRIBUTION file is a CI check.

## Open questions

- Q05.1 Decided 2026-12-24 (ruling 1.23): offer at shutdown, never automatic.
- Q05.2 Decided 2026-12-24 (ruling 1.23): `debian:trixie`, matches the popcon/Contents data we generate from.
- Q05.3 Decided 2026-12-24 (ruling 1.23): revisit on demand, by issue count, not by us now.

## Tasks

- T05.1 Retired (ruling 1.24/X21.6): "Chromium launcher on the apps sysroot". Chromium is now
  a plain `core` install (D05.1); its launcher work is folded into T05.2's done-check below
  and T06.1 (Claude Code, area 6), neither of which needs the apps sysroot any more.
  Depends: none. Done-check: n/a. Out of scope: n/a.
- T05.2 `ao`, `ao try`, `ao rm`, `ao which` on the installed root (rewritten for ruling 1.24/1.27: no user layer, no replay, `/etc` is the git repo).
  Depends: T04.13 (`/etc` git seeded at install), T03.10 (dispatcher skeleton) (plan change P1, 2026-12-24).
  Done-check: in QEMU on an installed disk image: `ao htop` -> `apk info -e htop` succeeds and
  `git -C /etc log --oneline -- apk/world | head -1` shows `add: htop`; reboot; `htop --version`
  still works with no replay step; `ao try jq` leaves no `/etc` commit, and after a simulated
  logout (`rc-service os-try-gc start` or the session's own hook) `apk info -e jq` fails; `ao rm
  htop` commits and `htop` is gone; `ao chromium` installs the 322 MiB package directly with no
  sysroot bootstrap step and `chromium --version` prints.
  Out of scope: the optional `--sandbox` route (D05.2, T05.9), the agent paths.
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
- T05.6 `ao which` and the bash hook (renamed from "`rang cnf` and the bash hook", ruling 1.26/1.27).
  Depends: T05.5, D06.4 `ask` verb (can be stubbed), T03.10 (dispatcher skeleton).
  Done-check: in QEMU, typing `htop` in an image without it prints the install line and prompts;
  `fdfind` suggests `fd`; a typo `htpo` suggests `htop`; `xyzzy` with no agent prints one stderr
  line; time of steps 1-5 under 50 ms (`time ao which htop`); `learned.cmd` gains a line after an
  accepted agent answer; `command_not_found_handle` in bash calls `ao which` (not an agent).
  Out of scope: UI.
- T05.7 mise on the installed root.
  Depends: T05.2, bash profile, `libstdc++`, T03.10 (dispatcher skeleton).
  Done-check: `ao mise`, then `mise use -g node@22` and `node --version` print versions with
  `MISE_ALL_COMPILE=false`; mise data is under `~/.local/share/mise` on the installed root
  (superseded: was a bind to `/data/apps`); nothing larger than 3 MiB was added to the core.
  Out of scope: other languages.
- T05.8 External repository management.
  Depends: T05.3, T03.10 (dispatcher skeleton).
  Done-check: `rang repo add vscode ... --key key.asc` shows the fingerprint and needs confirmation; the
  repo works inside box `deb` only; a changed key makes `apt update` in the box fail until re-approved;
  `~/.local/state/PRODUCT_ID/software.log` (was `/var/log/software.log`, D05.7 "As built") has one line per action.
  Out of scope: apk third-party repositories.
- T05.9 Optional `--sandbox` bwrap route (rewritten for ruling 1.24/X21.6/X21.9: repurposed
  from "Apps sysroot bootstrap and `direct` launch mode without Chromium", which existed to
  let Claude Code, T06.1, install without waiting for sway; that dependency no longer exists
  since Claude Code is now a plain `core` install, D05.1/D05.2).
  Depends: none (bwrap is a core package).
  Done-check: in QEMU, `ao --sandbox jq` bootstraps `~/.local/share/PRODUCT_ID/sandboxes/jq`
  (`apk --root ... info -e jq` succeeds) and runs it through `bwrap`; `du -sm` of the
  bootstrap recorded. Out of scope: Chromium and GPU inside the sandbox (that case is
  optional and unverified, R05.2), the launcher UI (8), any default app routing (nothing
  defaults to `--sandbox`, D05.1).
- T05.10 Collision check of the `ao` command (X16). Depends: none. Done-check: `apk search -e cmd:ao` in alpine:3.25 prints nothing (true on 2026-12-24); `zgrep -E '(^|/)s?bin/ao[[:space:]]' Contents-amd64.gz` for Debian trixie prints nothing, or the match is recorded in 01a-name.md with the resolution. Out of scope: trademark.
- T05.11 `/etc/apk/world.lock` and `rang apply` (new 2026-12-25, ruling 1.32, X22). Depends: T05.2. Done-check: on an installed disk: after `ao htop`, `/etc/apk/world.lock` lists every installed package (`apk info -v` set, dependencies included) as `name=version` with checksums, in the same `/etc` commit as `world`; editing `/etc/apk/world` by hand then `rang apply` installs/removes to match and rewrites the lock; a second `rang apply` changes nothing (no new commit, no apk operation); `rang apply` refuses with exit 1 when `/etc` has uncommitted changes, unless `--commit`. Out of scope: rollback, rebuild, snapshots.
- T05.12 Generations: `rang generations`, `rang rollback <gen>`, package cache of the last N (new 2026-12-25, ruling 1.32, X22). Depends: T05.11. Done-check: on an installed disk: three `ao` changes give three generations in `rang generations` (commit, date, summary of the package delta); `rang rollback <first>` with the NIC off restores the first package set exactly (`apk info -v` equals that generation's lock) and creates a new generation (history is never rewritten); the cache holds the packages of the last N=3 generations and `apk cache` stays within them after a fourth change; a rollback to a generation older than N without network fails with a message naming the missing packages. Out of scope: boot entries per generation (X22: none), user data.
- T05.13 `rang diff`: drift of the system versus `/etc` and the lock (new 2026-12-25, ruling 1.32, X22). Depends: T05.11. Done-check: on an installed disk: a clean system prints nothing and exits 0; each of (a) an uncommitted `/etc` edit, (b) a package added with plain `apk add` bypassing `ao`, (c) a modified file under `/usr` is reported in its own section and the exit code is 1; a secret file (`/etc/shadow`, an SSH host key) staged by mistake is reported as an error; the `/etc/.gitignore` of X22 is in place. Out of scope: fixing drift automatically.
