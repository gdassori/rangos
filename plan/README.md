# How this plan is run

Rang OS (codename Betta, `PRODUCT_ID=rangos`) is built as a campaign: a written plan, tasks with
re-runnable done-checks, evidence before ticks, state kept in this repository. Since ruling 1.34
(2026-12-25) the whole campaign runs in cloud development sessions; no local machine is involved.

## Where things are

| What | Where |
|---|---|
| Goal and non-goals | `plan/proposal.md` |
| The user's rulings, dated, in their words | `plan/design.md` (rulings section, 1.1 to 1.34) |
| Design per area, decisions D*, cross-area X1-X22 | `plan/design/00-index.md` and the area files |
| Tasks, status, evidence, findings diary | `plan/tasks.md` |
| Roadmap and milestones M1-M7 (M8 = post-1.0 backlog) | `plan/design/12-roadmap.md` |
| Plan consistency check | `python3 plan/check-plan.py` (must print `RESULT OK`) |
| Research notes, no scope | `plan/notes/` |
| CI and published test reports | `.github/workflows/vm.yml`, https://gdassori.github.io/rangos/ |

## Roles

- **Orchestrator session**: plans, briefs, verifies, merges, keeps `plan/tasks.md` true. It does
  not write the task code itself.
- **Worker**: one fresh worker per task, briefed by the orchestrator. Briefs are self-contained:
  goal and task id, branch, files to read, what to do and not do, the done-check as commands with
  the expected result, report format, limits.

## The loop

1. Pick a ready task from `plan/tasks.md` (all Depends done; see the roadmap's critical path).
2. Brief a worker on a new branch `task/<id>` from `main`.
3. The worker writes the code and adds its end-to-end test as one line in `test/ci.list`.
4. The worker pushes the branch; the orchestrator opens a pull request `task/<id>` -> `main`
   (title `<id>: ...`, body: what is in it, Done-check evidence, deviations, not verified). CI (`vm.yml`) builds, boots under KVM, runs the boot test, every
   line of `test/ci.list` and the graphical smoke test. Off `main` it publishes nothing.
5. The orchestrator verifies independently: reads the CI run of that branch (job summary has the
   `test/ci.list` table; the `report` artifact has run.json, screenshots, serial log), reviews the
   diff against the task's Done-check and Out of scope, and has a fresh reviewer check it when the
   change is large. A Done-check item CI cannot show is written as not verified, never ticked.
6. Squash-merge the pull request (ruling 2026-12-25: "usa PR e squash merge"; one commit per
   task on `main`, title `<id>: ... (#<n>)`), tick the task with its evidence (pull request, CI run
   id, what was seen), push. No local `--no-ff` merges any more.
7. Heartbeat: after every step (worker launched, branch pushed, CI result, merge) commit and push
   `plan/tasks.md`. Commits touching only `plan/` do not start CI.
8. Retry budget: two failed attempts on a task mean `blocked`; write what was tried, tell the user.

Defects found along the way become findings `F<n>` in the diary of `plan/tasks.md` (severity,
place, scenario, fix; triage A = the user decides, B = fix now), never silent fixes inside another
task. A change of plan is its own commit with its reason; growth of scope is a question to the user.
Reviews by a fresh reader at milestone boundaries and before anything is released.

## Rules that always hold

- **English only** in code, docs, commits and the plan. The user may write in Italian; their words
  are quoted as said, with an English gloss.
- **Public repository**: no personal names, e-mail addresses, employer names, host paths
  (`/home/<name>/`; only `/home/user` is allowed) or the project's old working name, in files or
  commit messages. `scripts/install-hooks` installs the pre-commit privacy check; run it first in
  every fresh clone; never commit with `--no-verify`. In the cloud the check runs without the owner's private
  denylist (a local-only file, by the owner's choice not stored as a CI secret): reviewers read
  every diff for personal names and the project's old working name before a merge.
- **No comparisons**: never name or compare Rang OS with other Linux distributions.
- **Product id from the recipe**: never hard-code `rangos`; read `PRODUCT_ID` from `recipe.conf` or
  `/etc/os-release`.
- **Commits** carry no tool or assistant attribution trailers and no mention of assistants. They are
  authored and committed as the repository owner (ruling 2026-12-25): a cloud session's default
  git identity is the assistant's, so first thing in every fresh clone, after the hooks, run
  `git config user.name "$(git log -1 --format=%an origin/main)"` and the same for `user.email`
  with `%ae`, and check `git log -1 --format='%an %cn'` after the first commit. Workers share
  the clone's config; a worker in a separate clone does the same.
- **Secrets** never enter the repository, an image or a report: Claude Code credentials, keys,
  tokens, passphrases (tests generate random ones and pass them by file, never on an argv).
- **Pushes**: task branches freely; `main` only for plan heartbeats (code reaches `main` through
  squash-merged pull requests).

## Current state

See the banner at the top of `plan/tasks.md` for the next action. At the hand-over to the cloud
(2026-12-25): T10.13 and T10.14 done (CI green, reports live); T11.1 (installer) in progress on
branch `task/T11.1` (commit 117beb5): `overlay/usr/sbin/installer`, `test/answers.toml`,
`test/installer.sh`, and `test/mkinstalled.sh` now calls the installer. Its last local run passed
`test/smoke-desktop.sh --rebuild`; `test/installer.sh` and `smoke-desktop.sh --no-net` were not yet
re-run. Next: rebase it on `main`, add `test/installer.sh` to `test/ci.list`, let CI run it, then
verify against the T11.1 Done-check. After T11.1 the critical path is T04.13 -> T05.2 -> T06.1.
