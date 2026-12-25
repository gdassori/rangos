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
3. The worker writes the code and adds its end-to-end test as one file `test/ci.d/<id>.list`
   (one command per line, comments allowed; see `test/ci.d/README`), never as a line in the shared
   `test/ci.list`: a shared file changed by every task made every open branch conflict (F51).
   `python3 test/ci-list.py --list test/ci.list` shows the order and checks the lists.
4. The worker pushes the branch; the orchestrator opens a pull request `task/<id>` -> `main`
   (title `<id>: ...`, body: what is in it, Done-check evidence, deviations, not verified). CI (`vm.yml`) builds, boots under KVM, runs the boot test, every
   line of `test/ci.list` and of `test/ci.d/*.list`, and the graphical smoke test. Off `main` it publishes nothing.
5. The orchestrator verifies independently: reads the CI run of that branch (job summary has the
   `test/ci.list` table; the `report` artifact has run.json, screenshots, serial log), reviews the
   diff against the task's Done-check and Out of scope, and has a fresh reviewer check it when the
   change is large. A Done-check item CI cannot show is written as not verified, never ticked.
6. Ask the other agent for a review on the Linear issue (In Review, pull request linked). After
   its review ("Review by <agent>: ..." on the pull request and the issue, no blocker) and a green
   CI run, the author squash-merges (ruling 1.35: one commit per task on `main`, title
   `<id>: ... (#<n>)`), ticks the task with its evidence (pull request, CI run id, what was seen)
   and moves the issue to Done. Ruling 1.39: no agent merges its own pull request unreviewed; once
   `main` is protected on GitHub the review is a formal approval from the other agent's account.
7. Heartbeat: after every step (worker launched, branch pushed, CI result, merge) commit and push
   `plan/tasks.md`. Commits touching only `plan/` do not start CI.
8. Retry budget: two failed attempts on a task mean `blocked`; write what was tried, tell the user.

Defects found along the way become findings `F<n>` in the diary of `plan/tasks.md` (severity,
place, scenario, fix; triage A = the user decides, B = fix now), never silent fixes inside another
task. A change of plan is its own commit with its reason; growth of scope is a question to the user.
Reviews by a fresh reader at milestone boundaries and before anything is released.

## Working with other agents (ruling 1.37)

More than one agent works on this repository (Claude, Codex, Astra). They coordinate in the Linear
project "Rang OS" (workspace `rangos`): one issue per open task, titled `<task id> <title>`.
All agents act there as the same user, so ownership is the label group `agent`.

- Before starting a task: its issue must be in Todo, carry no `agent` label, and have no open
  blocking issue. Claim it: set your `agent` label, move it to In Progress, comment the branch name
  and which shared files you will touch (`test/ci.list`, `.github/workflows/vm.yml`,
  `overlay/usr/sbin/installer`). Never work on an issue with another agent's label.
- Pull request open: In Review, with the link. Squash-merged and ticked here with evidence: Done.
- Release without finishing: comment what is done and what is left, remove the label, back to Todo.
- `plan/tasks.md` keeps the task text, the evidence and the findings diary; pull with rebase right
  before every commit to it and never rewrite another agent's entry. The issue mirrors the status.
- The full rules are in the Linear document "How agents coordinate here".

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
- **Commits** carry no attribution trailers. From ruling 1.40 each agent authors and commits
  under its own identity, so the history shows who did what and the agents can review each
  other: Claude as `Claude <noreply@anthropic.com>` (a cloud session's default: do not override
  `user.name`/`user.email`), Codex under its own. Check `git log -1 --format='%an %cn'` after
  the first commit. Earlier commits stay as they are (ruling 1.35 had them authored as the
  repository owner). A squash merge on GitHub is authored by the account that opened the pull
  request, whatever the branch commits say.
- **Secrets** never enter the repository, an image or a report: Claude Code credentials, keys,
  tokens, passphrases (tests generate random ones and pass them by file, never on an argv).
- **Pushes**: task branches freely; `main` only for plan heartbeats (code reaches `main` through
  squash-merged pull requests).

## Current state

See the banner at the top of `plan/tasks.md` for the next action. State on 2026-12-25: T11.1
(installer) done through pull request 1; the critical path continues T04.13 -> T05.2 -> T06.1.
