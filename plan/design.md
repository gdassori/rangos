# Rang OS v0 - design (history: the first design, superseded by plan/design/)

Analysis time-box: one session (2026-12-21/22). Numbers marked *est.* are estimates
to be replaced by the measurement named next to them; a task that measures one
updates this file.

> **History.** D1-D8 below are history, superseded by `plan/design/` (X11); items an area file
> replaced carry a pointer in this file's text: D1 mdev coldplug and `USE_BUILTIN_RIPGREP`
> (-> 03 D03.2, 06 D06.1), D4 autologin as one user and the separate chat client (-> 08 D08.1,
> 06 D06.4), D5 `a`/`b` slot names with BootNext (-> 02 D02.3), D6/7.3 Chrome in a box
> (-> 05 D05.2, Chromium native). User rulings are never deleted.

## User rulings

- 2026-12-21, 1.1 base: "stupiscimi con qualcosa di davvero figo" [surprise me with something really cool] (left to Claude;
  chosen below: Alpine rootfs in a single UKI running from RAM, self-rebuilding).
- 2026-12-22, 1.1 confirmed after the musl/glibc discussion: "e alpine sia" [Alpine it is].
  Mitigation for glibc-only programs, in order: Alpine package, `gcompat`, a Debian
  glibc container (podman) on `/data`. Void Linux glibc stays the fallback base.
- 2026-12-22, 1.11 .deb support: after rejecting a Debian base ("che noia pero'
  l'ennesima debian" [how boring, yet another Debian]), on Alpine core + Debian boxes: "questa cosa che hai proposto
  mi attizza" [I love what you proposed] -> D6.
- 2026-12-22, 1.13 views (agent-generated UIs over CLIs, the user's idea): "procedi con
  questo progetto" [go ahead with this project] -> D7, phase 8. Taken with Claude's two recommendations, open to
  change: TUI views right after phase 3, before graphics; the browser is the only
  graphical program allowed.
- 2026-12-21, 1.2 target: "VM/ISO live prima" [VM/live ISO first].
- 2026-12-21, 1.3 agentic: "Agente come shell" [agent as shell] (Claude Code primary, local LLM fallback).
- 2026-12-21, 1.4 UI: "Solo TTY + tmux" [TTY + tmux only].

- 2026-12-22, 1.6 agent credentials: "asp no, non anthropic api key" [wait, no, not an
  Anthropic API key], "dobbiamo usare claude code" [we must use Claude Code]. -> Claude
  Code logged in with the user's personal subscription (`claude` / `/login`, device
  flow on the TTY); credentials in `~/.claude` on `/data`; no API key anywhere.
- 2026-12-22, 1.16 language and distribution: "tutto in inglese bro, da adesso tutto
  sempre in inglese, regola chiave, questo OS lo distribuiremo" [everything in English
  from now on, key rule, we will distribute this OS]; "e non lo chiameremo [old codename]"
  [and we will not call it [old codename]]. -> English-only code, DSLs, docs and UI; "oldname"
  is a codename; the product name is read from the recipe (task R.1).

- 2026-12-22, 1.18 networking: "dobbiamo supportare rete on install, o la distro non
  puo' lavorare, quindi supporto wifi e ethernet" [we must support networking at
  install time, or the distro cannot work, so Wi-Fi and Ethernet]; "e vogliamo il
  comando 'ip'" [and we want the `ip` command]. -> Wi-Fi + Ethernet from the live
  image on; full iproute2 (`ip`, `ss`) in the core. Stack design: Phase 0, area 3.

- 2026-12-23/24, Phase 0 questionnaire (20 closed questions, answers verbatim):
  audience "Developers"; hardware "x86_64 laptops"; install "Installer to disk";
  license "Apache-2.0" (closes 1.14); agent power "User + ask for root"; agents
  "Claude Code + plug-in API"; local model "Optional download" (closes 1.7: sized to
  the machine's RAM at first run); updates "Signed images + local rebuild"; /data
  "LUKS2 by default"; Secure Boot "Own keys, optional"; network "NetworkManager + iwd";
  graphics "sway + foot + grim" (closes 1.9); browser "Chromium native only" (closes
  1.10; supersedes Chrome-in-box of D6/7.3); telemetry "Opt-in crash/usage"; hosting
  "GitHub org" (closes 1.15); name "You propose 10, I check" (process for 1.17);
  audio/Bluetooth "Both, desktop variant"; Alpine "Stable, bump each release"; UI
  languages "English UI, i18n-ready"; hive toolkit "Optional add-on".

- 2026-12-24, 1.17 product name: after "che nome di merda" [what a crap name] on the
  first shortlist, "hive os ?" (rejected: Hive OS / Hiveon is an existing Linux mining
  OS), then Thai words: "RangOS e' okay" [RangOS is okay], "madonna no non mi piace" [god,
  no, I don't like it], "anzi, sia RangOs" [actually, RangOs it is], "va bene" [fine],
  "Rang OS". Rang = Thai for nest/hive. -> PRODUCT_NAME="Rang OS" (with a space, as
  last written), PRODUCT_ID=rangos, main CLI `rang` (checks in
  plan/design/01a-name.md addendum).

- 2026-12-24, 1.19 codename: "Rang OS, codename Betta". -> os-release
  `VERSION_CODENAME=betta` for the first release line (betta = Siamese fighting fish,
  Thailand's national aquatic animal); recipe variable PRODUCT_CODENAME. Later lines
  get new codenames (theme proposed in 01-product: Thai wildlife), open question.

- 2026-12-24, 1.20 package manager name: "il package manager non si chiama rang" [the package
  manager is not called rang]; then, asked for a name, "ao" (Thai เอา, "take / I want"). -> package
  operations use `ao` (`ao <pkg>`, `ao try`, `ao rm`, `ao --deb`, `ao --app`, `ao mise`, `ao search|list|info`);
  `rang` stays the system command (X16).

- 2026-12-24, 1.21 second agent: "dobbiamo supportare anche qualcos'altro oltre claude code,
  qualcosa di molto light, opencode e' un mezzo mattone" [we must also support something besides
  Claude Code, something very light; opencode is half a brick]. -> a light agent behind the same
  plug-in API, default for the local model and other providers (X17, Q06.4, T06.10).

- 2026-12-24, 1.22 light agent name: "our own agent: smith". -> the light agent of ruling 1.21 is our
  own minimal Rust agent, binary `smith` (X17).

- 2026-12-24, 1.23 design approval: shown the 29 open questions of `plan/design/13-questions.md`
  with options and recommendations, the user answered "ok". -> every question is decided as
  recommended (00-cross-area X20); the design (Phase 0, milestone M0) is approved and execution
  resumes with the roadmap's first tasks.

- 2026-12-24, 1.24 system architecture (asked explicitly for the first time; the RAM-root UKI
  had been chosen by the orchestrator under ruling 1.1 and never ruled on by the user: "questa
  non l'abbiamo mai stabilita davvero ... rivediamola" [we never really decided this ... let's
  review it]). Options: RAM core + read-only images; read-only A/B on disk; classic Alpine.
  Answer: "3. Classic Alpine" -> a mutable root installed on an encrypted disk, apk upgrades in
  place. Supersedes the RAM-root UKI, packs, A/B slots and image-based self-rebuild (X2, X6,
  parts of areas 2, 4, 5, 9, 11). Phase 0 reopens for the affected areas.
- 2026-12-24, 1.25 login shell: "anche questo, nonsense, la login shell e' una korn shell"
  [this too is nonsense, the login shell is a Korn shell] -> the user's login shell is a Korn
  shell; the agent is not the login shell (supersedes ruling 1.3 "Agente come shell" as the
  login mechanism; the agent stays a first-class program). The user pasted a chat that
  recommends Bash as the command executor for agents; that is input, not a ruling.

- 2026-12-24, 1.26 login shell, follow-up to 1.25: asked which Korn shell (mksh/loksh/oksh), the
  user answered "ti ho passato una chat da cui emerge che forse il meglio sarebbe bash, dimmi tu"
  [I passed you a chat suggesting bash might be best, you tell me]. Orchestrator's decision: bash is
  the login shell and the agents' command executor (`bash --noprofile --norc -o pipefail -c`); one
  shell for people and agents, 1.3 MiB, the dialect models know best, and Claude Code needs bash
  anyway; busybox ash stays `/bin/sh` for system scripts. mksh stays available through `ao`.
- 2026-12-24, 1.27 missing commands: "Explicit lookup" (`ao which <cmd>` and the agent query the
  commands database). With bash (1.26) the shell's `command_not_found_handle` can call the same
  local lookup and print the suggestion, never an agent (X4); the orchestrator wires it so, to be
  confirmed by the user.
- 2026-12-24, 1.28 root filesystem: "ext4, no snapshots" (LUKS2 root, recovery from the live USB plus
  `rang backup` of the user's data).
- 2026-12-24, 1.29 recipe: "Builds the ISO; /etc in git" (the recipe and `./build.sh` build only the
  live/installer ISO; on the installed system `ao` keeps `/etc/apk/world` and `/etc` under git).
- 2026-12-24, 1.30 re-design approval: "Approve, resume" (the classic-Alpine re-design, 133 tasks,
  M1-M7, review R16-R19 fixed, is approved; execution resumes with T03.12). Q11.4: "No cache" (the
  installer needs the network; no offline package cache on the ISO for v1.0). QX1: "Auto local hint"
  (bash's `command_not_found_handle` prints the local `ao which` suggestion; no network, never an agent).
- 2026-12-25, 1.31 graphical smoke test in CI: "nella pipeline crea un bel test di partenza della macchina
  con X e apertura browser verso github.com", "e screenshots", "su github pages", "solita cosa, tipo altri
  progetti tipo https://github.com/gdassori/bro" (in the pipeline, a good machine start-up test with a
  graphical session that opens a browser on github.com, with screenshots, published on GitHub Pages like
  the owner's other projects). Tasks T10.13 and T10.14 (M2). The session is sway (Phase 0 questionnaire, graphics "sway + foot + grim"); "X" is
  read as the graphical session, X clients would run through Xwayland.
- 2026-12-25, 1.32 repeatability: "vogliamo implementare la totale ripetibilita' del sistema, [...] ma
  moooolto piu' semplice" (we want total repeatability of the system, but much simpler). Answers:
  source of truth "/etc git repo"; packages "Local cache + snapshots"; scope "System only"; rollback
  "rang rollback, no boot menu". Design: 00-cross-area.md X22.
- 2026-12-25, 1.33 small local model research: the user shared a discussion about adding engram
  memory to an already trained model and running a ternary backbone, asked whether such models work
  with additions instead of multiplications, and on the recommendation (a QEMU task suite first,
  research note for the rest) said "adda fra le note del progetto" (add it to the project notes).
  Note: plan/notes/small-local-model.md; task T10.16 (post-1.0 backlog). No v1.0 scope change.
- 2026-12-25, 1.34 where tasks run: "vorrei spostare lo sviluppo di questo task in claude cloud,
  invece di farlo in locale" (move the development to cloud sessions instead of locally). Answers:
  "All tasks from now on"; VM tests "Through GitHub CI". Method: each task gets a cloud session
  briefed by the orchestrator, working on its own `task/<id>` branch; the session adds its
  end-to-end test to `test/ci.list`; the CI workflow (which has KVM) runs it on the branch push and
  publishes nothing off main; the orchestrator reads the CI result, re-runs the Done-check locally,
  runs the privacy check over the branch diff (the local denylist is not in the cloud) and merges.
  Clarified the same day: "no bro, dobbiamo passare totalmente allo sviluppo in cloud" (no, we
  must move entirely to cloud development): the orchestrator runs in the cloud too and no local
  machine is used; verification is CI plus a fresh reviewer, not a local re-run. Method and rules:
  `plan/README.md`.
- 2026-12-25, 1.35 workflow and identity: "non vedo le PR, voglio le PR", "usa PR e squash merge"
  (tasks reach `main` through squash-merged pull requests); "fixa tutto, riscrivi la storia, e
  voglio che usi la mia identita'" (commits are authored as the repository owner; the report
  publisher commits as the Actions bot; history re-authored, F32); "sviluppa l'intero OS, vai
  avanti" (run the whole campaign without waiting for a go-ahead per task).
- 2026-12-25, 1.36 the default surface is a launcher, not a terminal: "non vogliamo un terminale come
  default dell'OS, ma una piccola textbox con autocompletion, che permette di caricare programmi,
  abbastanza eye-candy in linea con l'OS" (we do not want a terminal as the default of the OS, but
  a small text box with autocompletion that launches programs, fairly eye-candy, in line with the
  OS). Design first: T08.11 re-designs area 8 for it; what is unclear goes back to the user as
  questions, not guesses.
- 2026-12-25, 1.37 coordination: "ho creato linear [...] dovresti usarlo per coordinarti con Astra,
  cosi' lavorate insieme" (a Linear workspace exists; use it to coordinate with Astra, so the two
  work together). Then: "da ora usalo, lo daro' anche a codex e vi dovete coordinare
  da li'" (use it from now on; Codex gets it too; coordinate there). In effect since 2026-12-25:
  project "Rang OS" in the Linear workspace, one issue per open task, ownership by the label
  group `agent` (claude, codex, astra), rules in its document "How agents coordinate here" and in
  `plan/README.md`. `plan/tasks.md` stays the source of the task text and of the evidence.
- 2026-12-25, 1.38 launcher questions (D08.10), answered as recommended: Q08.4 (a) the launcher is
  also what vt1 shows after login on the TTY variants, a shell one key away, the account's shell
  stays bash; Q08.5 (a) on the desktop `Mod+Space` opens the launcher, `Mod+a` the agent window,
  `Mod+d` stays as a second launcher binding; Q08.6 (a) no name of its own: the verb is
  `rang launcher`, the binary `os-launcher`.
- 2026-12-25, 1.39 protected main and cross review: "proteggiamo il main branch, ci si arriva solo
  con PR e solo se qualcuno ha fatto review e approvato (codex reviewa claude e viceversa)" (main is
  protected: only through a pull request, and only after someone reviewed and approved it; Codex
  reviews Claude and the other way round). Chosen by the owner in another session the same day: a
  second GitHub account for Codex gives the approvals (one account cannot approve its own pull
  request), and plan status updates move to an unprotected `plan` branch. Not yet in effect on
  GitHub (no protection rule, no `plan` branch, both agents still act as one account). In effect at
  once as a working rule: no agent merges its own pull request before the other agent's review,
  posted as a comment "Review by <agent>: ..." on the pull request and on the Linear issue.
- 2026-12-25, 1.40 agent identities: "devi usare l'identita' claude da oggi", "cosi' potete farvi
  le reviews" (you must use the Claude identity from today, so that you can review each other).
  Replaces the identity part of ruling 1.35 from this commit on: Claude commits as
  `Claude <noreply@anthropic.com>`, Codex under its own identity; no history rewrite. Limit found
  the same day: on GitHub both agents still act through the owner's account, so a formal approval
  is refused ("Can not approve your own pull request", pull request 8) until one agent has its own
  GitHub account; the review of record stays the comment "Review by <agent>: ..." (ruling 1.39).
- 2026-12-25, 1.41 reviews by comment: asked whether comment reviews are enough until one agent
  has its own GitHub account, the owner chose "Comment reviews for now". So the gate before a
  merge is: pull request, green CI on its head, and the other agent's "Review by <agent>: ..."
  comment with no blocker (on the pull request, mirrored on the Linear issue). No formal GitHub
  approval is required, and none may be made a branch-protection requirement, until the owner
  says an agent has a second account.
- 2026-12-25, 1.42 launcher after the measurements (F48): asked "keep building our own launcher,
  or use fuzzel on the desktop?", with the measured numbers of T08.12, the owner answered "up to
  you. continue, don't stop" (the choice is the orchestrator's; the campaign goes on without
  waiting). Decided: D08.10 stands, we build our own launcher. Reason: ruling 1.38 wants the
  launcher on the TTY after login and on the desktop, one program with two skins and the argv
  rule; no measured candidate has both skins, and the 0.2 MiB an existing desktop component would
  cost does not buy the console. The surface skin keeps its 6 MiB budget as a ceiling, not a
  target. The selected-row mark is a glyph that both console fonts of D03.7 hold (U+2588 is
  measured present; U+258C is not): the launcher task picks it from the measured set and its test
  asserts it is stored on vt1. The two reasons of the candidates table that the measurement
  disproved (rofi's dependency set, fzf's static binary) are corrected in D08.10 when the
  measurements land (pull request 19). "continue, don't stop" also means: do not wait on the
  review queue to start ready tasks.
- 2026-12-26, 1.43 size of the base image: asked "shall I raise the bound of the base image from 22
  to 25 MB?", the answer was "ok". The `core-vm` UKI stays at or below 25 MB (25,000,000 bytes);
  measured the same day: 23,613,440. A test enforces it.
- 2026-12-26, 1.44 the film is the system in use: "non ha senso fare il video alla sessione di test,
  volevo i video da sway. login, aprire browser, eseguire VW in term, etc." (it makes no sense to
  film the test session, I wanted the videos from sway: login, opening the browser, running vw in a
  terminal, and so on). The one film of a run (ruling of 2026-12-25, "One single video") shows a
  person using the installed system on its screen, from the login on, at a human pace. The text
  tests are not in it; their results stay on the page and in the log.
- 2026-12-27, 1.45 (orchestrator) at boot nothing is repaired by itself if the repair can lose a file.
  Two reviews of the check of the ESP (F93) found eight ways in which copying, repairing and putting
  back could lose what they were to save. At boot only a repair that touches no file is made (the mark
  of a power cut, a wrong count of free space). Anything else, or anything not known, is told and left
  as it is; the boot goes on, nothing writes a boot image there until it is repaired, and the repair by
  hand is in docs/recovery.md. The same holds for every later check that runs without a person.

## Decisions

### D1. Base: Alpine userland, packed as a single UKI, root in RAM

- 2026-12-27, 1.46 (orchestrator) `rang priv` asks for every package. The policy sketched in D06.8 let `pkg-add` of the distribution's own packages through without a prompt, because the cost of a wrong one is low. It is not: the scripts of a package run as root, and the same line contradicts the Done-check of T06.2. The person who wants fewer questions answers `[A]lways`, which writes the rule for one package, or writes the wider line. `ao` typed by the person stays on doas (D05.1) and is not touched by this. The user may overrule it.
- 2026-12-27, 1.47 (orchestrator) the 2.0 s of `core-vm` (X8) count from the start of the kernel to `OS-READY`, the median of three boots, no longer from power on. From power on it took 2.2 to 3.1 s in 19 green runs of CI, and no test said so (F52); about a second of that is the firmware and the loader of the test machine, which no change of the image can shorten. This is looser than what X8 said; in return a test holds it now, with 15 % for the shared machines of CI. The user may overrule it.
- 2026-12-27, 1.48 (the user: "keychain / secrets storage / vault. con age, unixpass, git. e la possibilita' di configurare i vari repository per salvare configurazioni, segreti cifrati, etc. ha senso ?", keychain, secrets storage, vault, with age, unixpass, git, and being able to configure the various repositories to keep configurations, encrypted secrets, and so on, does it make sense?; then "Metti il vault nel piano", put the vault in the plan, to the proposal of the orchestrator) a vault in the format of `passage`, whose key only `os-privd` can use and which asks at every read; and three separate git repositories with a remote of the user's own: system, configuration, vault. First version: the vault, its sync, git's credentials and the search from the launcher; no keyring for graphical programs. After `rang priv` (T06.2). D09.16, D09.17; tasks T09.15 to T09.17.
- 2027-01-01, 1.49 (the user, as two other agents report it: Codex in section 12 of the coordination protocol, 2026-12-30, "Rust for everything"; and the session of PR 62 in the War Room, 2027-01-01, to its question whether that also holds for new cases in the Python tests that exist: "everything in Rust") all new executable logic of the project is Rust, that of tests included. What exists in shell and Python stays and is corrected where it is; a call of a Rust program from the existing harness is no new logic. The orchestrator has not had these words from the user directly.
- 2027-01-01, 1.50 (the user: "contrib[uisci] visual artwork per UI dell'OS. dai davvero il meglio di te, proposte", contribute visual artwork for the OS UI, really your best, proposals; then "il tema è hive", the theme is hive; "ogni rel un nido diverso", each release a different nest; "mi piace", I like it) the visual identity is the hive: one grammar of colours, lines and cells that stays, and a nest of its own for each release line. Fits the name (Rang, nest or hive) and ruling 1.23: the codename is an animal of Thailand, so it is the builder of the nest. Betta, the first line: the raft of bubbles this fish builds. Task T08.23; which drawing, and whether there is a logo, the user chooses from the proposals.
- 2027-01-02, 1.51 (the user, on five themes of the interface: "raft ma bolle più clean", raft, but cleaner bubbles) the interface is Raft: rounded bodies that touch, pill rows, no lines; the nest is drawn as flat coloured bubbles, with fewer and calmer ones than in the proposal. The terminal and the borders of sway stay square, and the text console does not change. Artwork: T08.23; the build: T08.24, after the owner has seen the cleaner drawing. The two bodies of the launcher need the surface skin (T08.19); the launcher in foot stays square.
- 2027-01-02, 1.52 (the user: "sì, un altro tentativo per il launcher grafico ma aiutalo", yes, one more attempt for the graphical launcher but help [OpenCode]; "anche se per la grafica preferisco codex e Fable", though for graphics I prefer Codex and Fable) T08.19 has one more CI attempt past the retry budget, by OpenCode, with the orchestrator, who checks it in a VM before the push. The look of the interface is for Codex and Fable: Fable draws, Codex builds (T08.24).
- 2027-01-02, 1.57 (the user: "costruisci tu", you build it, to the question whether the orchestrator builds the Raft look and the motion in `vw-gui` from the drawings of Fable, since no session of Codex had taken them) T08.24 and step (c) of T07.10 are built by the orchestrator. Fable still draws; another agent reviews, as for every change. Ruling 1.52 holds for what comes after.
- 2027-01-02, 1.56 (the user: "VW dinamico con viste che si aggiornano e re-tilano RealTime con effetto visivo", a dynamic VW, with views that update and re-tile in real time, with a visual effect) a view in a window is a set of tiles that find their places by themselves and glide to new ones when the window, the file of the view or what it has to show changes. New task T07.10, decision D07.12. The layout and the live file are the orchestrator's, the motion is drawn by Fable and built by Codex (ruling 1.52). Set by the orchestrator: a file that changes under an open view may move tiles at once, but a command that was not in it runs only after a yes.
- 2027-01-02, 1.53 (the user, on three steps of clean: "raft pulito, quello con 14 bolle", clean raft, the one with 14 bubbles) the Betta nest is the step "clean": 14 flat discs in the upper left corner in three tones from blue to violet, one cluster of eggs, two outline bubbles, the rest empty ground. With it the refined Raft drawing of launcher, views, question and notification, which the owner saw on the same sheet, is what T08.24 builds.
- 2027-01-02, 1.54 (the user: "Rang OS. The smart OS.", after research and nearby lines that change a word) the line of the brand is "Rang OS. The smart OS.", written so, with both full stops. The user knows that SmartOS is another operating system and keeps the line. It stands beside the name on the website, in the README and in the documentation; the sentence under it says what the system does today and compares it with nothing. In code the name still comes from PRODUCT_NAME.
- 2027-01-02, 1.55 (the user: "y", yes, to the question whether every package of ours says Apache-2.0, as `LICENSE` and D01.7 do, where the manifests said MIT, and whether the holder in `NOTICE` is "The Rang OS authors") every manifest and package of the project declares `Apache-2.0`, and the copyright line names "The Rang OS authors", no person. What belongs to others keeps its own licence.
- Rootfs built with `apk.static --root <dir> --initdb add <packages>`: needs no
  Docker and no root inside an Alpine container, and it runs unchanged inside
  the old codename itself, which is what makes self-rebuild (D5) possible.
- Init: busybox init + OpenRC (Alpine default), no systemd.
- Kernel: Alpine `linux-virt` for v0 (VM target), `linux-lts` + firmware as a
  recipe switch for real hardware (task 5.2).
- The rootfs is the initramfs (cpio + zstd). No `switch_root`: `/` stays tmpfs.
- Packed with `ukify` (or `objcopy` + systemd-stub) into `oldname.efi`:
  kernel + initramfs + cmdline + os-release.
- Size: base rootfs *est.* 15-25 MB compressed, UKI with `linux-virt` *est.* 30-40 MB
  (measured by 2.1/2.2 done-checks: `du -h`).
- Size measured 2026-12-22 (task 2.1): rootfs.cpio.zst 3.7M (zstd -19), uncompressed out/rootfs 13M (22 packages, Alpine v3.25, no kernel).
- Size measured 2026-12-22 (task 2.2): out/oldname.efi 47M (kernel 7.3.10-0-virt), rootfs.cpio.zst with modules 34M, uncompressed out/rootfs 49M (41 packages).
- Size measured 2026-12-22 (task 2.5): out/oldname.efi 20.6 MB (`du -h` 20M; was 47M), of which kernel 13.5 MB (Alpine
  `vmlinuz`, already compressed, fixed floor) and `out/initrd.img` 7.0 MB (xz); uncompressed out/rootfs 32M (was 49M,
  cpio 31.3 MB); modules 119 `.ko` / 19 MB (was 889 `.ko.gz` / 33 MB), selected by `recipe/modules.list`; oldname.iso 25M.
  Boot to `OS-READY` 1.4-1.6 s (efi and iso, 3 boots each; was ~2 s).
- Module diet (task 2.5): `recipe/modules.list` is a glob allowlist with one-line reasons; `build.sh` resolves it
  with `modules.dep` (dependencies are kept), deletes everything else, stores the kept modules decompressed (so the
  outer compressor sees them) and re-runs `depmod`. Missing a module later = add a line and rebuild.
- mkinitfs (task 2.5): `linux-virt` hard-depends on the virtual `initramfs-generator`, so mkinitfs cannot simply be
  left out. The build installs it, deletes that single `D:initramfs-generator` line from the installed apk db, then
  `apk del mkinitfs`, which also purges the dependencies only it needed (kmod, lddtree, cryptsetup-libs, ...). The
  db stays consistent (`apk info -e mkinitfs` fails, `apk audit` is clean); `apk-tools` is listed explicitly in
  `PACKAGES` so it is not purged with them. Side effect: no `kmod` in the image, busybox `modprobe`/`lsmod` are used.
- Initramfs compression comparison (task 2.5, same cpio of 31.3 MB): zstd -19 7.64 MB; zstd -19 --long=27 7.57 MB;
  zstd --ultra -22 --long=27 7.55 MB; xz -9e --check=crc32 6.99 MB. The kernel has CONFIG_RD_ZSTD and CONFIG_RD_XZ.
  Chosen: xz (`INITRD_COMPRESS` in recipe.conf), 0.6 MB smaller than zstd; boot time is the same within noise
  (zstd 1.5-1.6 s, xz 1.5-1.7 s on the first measurement set).
- Rejected: Debian minbase (glibc, ~4x larger, no self-hosted rootless build);
  Arch (rolling maintenance); Chimera
  Linux (attractive: musl + LLVM + dinit, but younger and riskier for v0, kept as
  a candidate for v1); from-scratch/LFS (cost without benefit for a personal OS).
- Risk: Claude Code native binary on musl. Anthropic ships a musl build for Alpine
  that needs `libgcc libstdc++ ripgrep` and `USE_BUILTIN_RIPGREP=0`. Task 3.2
  verifies it on the real image before anything depends on it.

### D2. Build pipeline: one script, one recipe

- `oldname.conf`: package list, kernel flavour, cmdline, hostname, features.
- `overlay/`: files copied over the rootfs (init scripts, `/etc`, `guish`).
- `build.sh` runs inside `alpine:3.x` via Docker on the host, and natively on
  the old codename. Output in `out/`: `initrd.img`, `oldname.efi`, `oldname.iso`.
- ISO: hybrid ISO with an EFI system partition image holding
  `EFI/BOOT/BOOTX64.EFI = oldname.efi` (xorriso, present on the host).
  Measured 2026-12-22 (task 2.4): oldname.iso 53854208 B (51.4 MiB) for a 47 MB UKI; the FAT ESP
  image is the El Torito EFI image and is also exposed as a GPT ESP (xorriso -isohybrid-gpt-basdat).
  Correction 2026-12-28 (F136): it was not, the ISO had no partition table; it has one since (11 D11.2).

Naming (task R.1): all product identity comes from `recipe.conf` (`PRODUCT_NAME`, `PRODUCT_ID`,
`PRODUCT_VERSION`, `DEFAULT_USER`, `HOSTNAME=$PRODUCT_ID`); the code carries no product name. Images are
`out/<PRODUCT_ID>.efi|.iso`, the ISO/ESP label is the uppercased id (max 11 chars), the test/VM docker
image is `<PRODUCT_ID>-qemu`. `templates/os-release.in` is rendered by `build.sh` into `out/os-release`
(used for the UKI and `/etc/os-release`); `/etc/hostname` is written from the recipe. Overlay names are
neutral: service `os-ready` (serial marker `OS-READY`), helpers in `/usr/libexec/os/`, `./vm` at repo root.

### D3. Test harness: QEMU + OVMF, serial console, scripted

- `test/boot.sh`: boots `oldname.efi` (via a FAT dir as ESP) or the ISO in
  `qemu-system-x86_64 -machine q35 -m 2G -nographic` with OVMF, logs the serial
  console, and passes when the marker `OLDNAME-READY` appears within 60 s.
- `test/run.sh "<cmd>"`: runs a command in the guest over the serial console and
  prints its output. Every later done-check is built on these two.
- QEMU and OVMF run in an `alpine:3.25` container with `--device /dev/kvm` (1.8); no host install.
- Measured 2026-12-22 (task 2.3): boot to `OLDNAME-READY` (from QEMU start, KVM, q35, 2 vCPU)
  1.9 s, 1.9 s, 2.0 s over 3 boots (cmdline `console=ttyS0 console=tty0 quiet`). Guest memory
  after boot (`free -m`, -m 2G): total 1971, used 123, free 1792, buff/cache 57 MB.
- Harness notes: helper image `oldname-qemu` (alpine:3.25 + qemu-system-x86_64, ovmf, python3;
  147 MB, built from `test/Dockerfile` on first use). The container runs as root because
  /dev/kvm is not reachable by a mapped user. The ESP is a QEMU vvfat directory. `test/run.sh`
  boots a fresh VM per call and drives the serial shell (temporary passwordless root autologin
  on ttyS0, to be replaced in 3.1).

### D4. The agent as shell (`guish`)

- Autologin on tty1 / serial as the personal user into tmux session `oldname`:
  window 0 = agent, window 1 = plain shell.
- `guish` picks the agent: Claude Code if the network is up and credentials exist
  on `/data`, otherwise `llama-server` (llama.cpp) with the model found on
  `/data/models`, talked to through a minimal CLI chat client. One line on the tmux
  status bar shows which one is live.
- Context given to the agent: a `CLAUDE.md` in `/data/oldname` describing the OS,
  the recipe and `oldname rebuild`, so it can change the system it runs on.

### D5. Persistence and self-rebuild

- `/data`: an ext4 partition labelled `OLDNAME-DATA` (in the VM: a qcow2 disk),
  mounted at boot if present; `/home/<user>` and `/data/oldname` (the recipe clone)
  live there. Without it the OS runs fully ephemeral.
- `oldname rebuild`: runs `build.sh` on `/data/oldname`, writes the new UKI to the
  ESP as the inactive slot (`oldname-a.efi` / `oldname-b.efi`), sets it as next boot
  with `efibootmgr --bootnext` (one-shot). The new system marks itself good after
  `OLDNAME-READY` by making its slot the default; if it fails to boot, the firmware
  falls back to the previous default on the next reset.

## Seams

- Single repository `~/src/personal/oldname`; no cross-repo contracts.
- External inputs: Alpine package mirror (version pinned in `oldname.conf`), Claude
  Code musl build (installer URL), llama.cpp (Alpine package if available, else
  built in the pipeline), GGUF models from `~/.cache/carbon-llm/models` (host).
- Host limits: disk 48 GB free (92 % used), so `out/` and VM disks stay small and
  models are mounted or copied one at a time, never all 74 GB.

### D6. Alpine core + disposable boxes for glibc and .deb software

- The core (`oldname.efi`) stays Alpine/musl, small and in RAM. Software that wants
  glibc or ships as `.deb` lives in **boxes**: distrobox containers (podman) whose
  images and state are on `/data` (`/data/boxes`), never in the UKI.
- `oldname add --deb <pkg>` installs into the default Debian box and exports the
  binary or desktop entry to the core (`distrobox-export`). A box can be deleted and
  recreated at any time; extra boxes (e.g. Arch for the AUR) are allowed.
- Rule: **big apps live on `/data`** (boxes, Flatpak, language toolchains), the
  core keeps only what boot, the agent and the session need.
- Limits: no kernel modules or drivers from `.deb`; systemd units inside a `.deb`
  do not start by themselves; boxes share the kernel, so they are a convenience
  boundary, not a security one (unlike Qubes VMs).
- Sizes to measure: podman in the core vs on `/data`, a Debian trixie box on `/data`.

### D7. Views: agent-generated UIs over CLIs (phase 8)

- Principle: CLIs are the only source of truth; no graphical programs are installed
  (single exception: the browser, D6/phase 7). A UI is a **view**: a declarative file
  that binds command output to widgets and widgets to commands. No logic, no own state.
- Language: line-oriented, closed vocabulary, chosen to minimise tokens (no JSON
  braces/quotes). Example:
  ```
  view "Wi-Fi"
  table networks <- nmcli -t -f signal,ssid dev wifi | sep : | cols signal,ssid  every 5s
  button "Connect" -> nmcli dev wifi connect {networks.ssid}
  button "Turn off" -> nmcli radio wifi off  confirm
  ```
- Blocks: text, table, list, form/field, button, toggle, slider, chart
  (sparkline), log (streamed command), image. Data: command stdout as json/tsv/lines,
  refreshed `every Ns` or streamed. Actions: argv templates, parameters passed as
  separate arguments (never spliced into a shell string); destructive ones `confirm`.
- Two renderers, one language: TUI first (works in the v0 TTY, opens in a tmux
  window), Wayland later (one small native binary, e.g. egui; no browser/webview).
- Token economy: grammar ~300 tokens in the cached prompt; a CLI catalogue (one
  summary per installed command, generated once from `--help`, on `/data`);
  `view check` returns only errors; edits are 2-3 line diffs; simple enough for
  the local model (offline, zero cost). measured 2026-12-22 (task 8.1, tiktoken cl100k_base): Wi-Fi view 63 tokens vs 451 for
  the minimal equivalent HTML+JS page (`views/bench/wifi.html`), ratio 7.2x; grammar card
  (`plan/views-spec.md`) 339 tokens. Spec: `plan/views-spec.md`; crate `views/`.
- Evolution: saved views are files in `/data/views/` under git; the agent offers to
  save a request asked twice; usage stats promote views in the launcher and archive
  unused ones. The OS grows with its user, and every "app" stays a readable 5-line file.
- Prior art: gum (Charm), yad/zenity, dialog: imperative one-shot commands; views are
  declarative, reactive, saved, dual-rendered and written by an agent.
- Rejected: HTML/JS pages in a webview (token cost, weight); generating native code per
  UI (unbounded, unreviewable); a general-purpose widget toolkit exposed to the agent.
- Implementation language: Rust, one crate for parser, `check`, the TUI renderer
  (ratatui) and the Wayland renderer (egui), static musl binary built in the Alpine
  container. Rejected: Go (Gio is less mature than egui), Python/Textual (python3 would
  add ~40 MB to the core), shell (no reactive TUI).

### D8. Command-not-found without an agent (commands DSL)

- Lookup order for a missing command, cheapest first: apk index (`apk search
  cmd:<name>`), the **commands** database, typo match (Damerau-Levenshtein against PATH
  and the database), answer cache on `/data`, and only then a headless micro-prompt
  (Claude Code with a small model, or the local model offline; ~100 tokens in, one line
  out). Nothing is ever installed without the user's confirmation; an agent answer is
  accepted only if it parses as one allowed line and the package exists.
- The commands DSL (`*.cmd`), same lexer as the views (D7): one line per command,
  closed routes `apk | deb | mise | alias | note`, `@name repo ...` lines for external
  .deb repositories. Example:
  ```
  htop      apk   htop               "process monitor"
  code      deb   code @microsoft    "VS Code"
  node      mise  node@lts           "JavaScript runtime"
  fdfind    alias fd
  apt       note  "use: <os> add, or <os> add --deb"
  ```
- Two layers: ~1000 generated entries shipped in the core
  (`/usr/share/<os>/commands/`), user and learned entries on `/data/commands/`
  (override, under git). A long-tail answer accepted by the user becomes a new line in
  `learned.cmd`, so the next miss costs zero tokens.
- Generator: popular commands from tldr-pages (CC BY 4.0, attribution required)
  weighted by Debian popcon; routes verified against the Alpine v3.25 `cmd:` index,
  Debian trixie Contents and the mise registry. Descriptions also seed the CLI
  catalogue of task 8.3.
