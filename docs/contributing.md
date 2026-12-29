# Contributing

Rang OS is developed in a public repository with a written design, a task
plan, reproducible builds and end-to-end tests. A contribution should explain
what it changes and show repeatable evidence of its behavior.

## Start with the plan

The repository contains:

| Path | Purpose |
| --- | --- |
| `plan/README.md` | Working agreements and task workflow |
| `plan/design/` | Design decisions and architecture |
| `plan/tasks.md` | Task definitions, dependencies, evidence and findings |
| `recipe.conf` | Product identity, version, variants and image recipe |
| `cli/` | System command implementation |
| `views/` | View grammar and renderer implementation |
| `test/` | Test harness and end-to-end tests |
| `docs/` | User-facing documentation and manual pages |

Use the design to understand the intent, then verify current behavior in code
and tests. A planned feature is not automatically an implemented feature.

Work on a task branch from the default branch. Coordinate ownership and
dependencies before changing shared files. If the work reveals an independent
defect, record the finding rather than silently expanding the task.

## Prepare a checkout

Install the project's repository hooks:

```sh
scripts/install-hooks
```

The hooks help protect the public repository against accidentally committed
private information. Keep secrets, credentials, employer or personal details,
and private host paths out of files, fixtures, commit messages and logs.

For image work on the container-based workflow, have Docker and KVM available.
See the repository's build instructions for the current prerequisites and
the distinction between normal and test images.

Check the consistency of the plan with:

```sh
python3 plan/check-plan.py
```

## Test code changes

Choose the smallest existing test that exercises the changed behavior. For
end-to-end image behavior, the test harness runs a guest with disposable
virtual disks in QEMU.

The default virtual-machine recipe can be built in test mode:

```sh
TEST_IMAGE=1 ./build.sh all
```

Such images have deliberately enabled serial test access. Never distribute
them or use them as a regular installed system.

A new end-to-end task test is registered through its own file under
`test/ci.d/`. The shared test list and its drop-ins are collected by
`test/ci-list.py`; avoid editing a shared file if a task-local one suffices.

For each change, state which commands or CI jobs were actually executed and
what their results were. Do not report a test as passed based only on reading
its source.

## Test documentation changes

Follow [Building this documentation](building-documentation.md) to install the
pinned mdBook renderer and build the book.

```sh
mdbook build
python3 scripts/check-book.py out/book --sources docs
```

The checker ensures every Markdown chapter appears in SUMMARY (except
explicit non-chapter sources), and inspects rendered local HTML targets and
fragments without fetching external resources. The documentation workflow
is complementary to the regular VM CI: some tests read documentation, so
documentation changes still run the applicable VM workflow. It is complementary to reviewing claims,
checking command examples and opening the preview; it does not test whether
an external website works.

Add new public chapters to `docs/SUMMARY.md`, keep the landing page current,
and use relative links between chapters. Include a warning before a
destructive operation. Do not copy entire test logs into the book; link to
reviewed evidence and explain the result.

## Submit for review

Open a pull request for one coherent task, with:

- the task or issue identifier and a clear explanation of the change;
- evidence of the appropriate tests and build, including what could not be
  verified;
- deviations from the task's scope and explicit remaining work, if any.

Request independent review. Correct review findings, recheck the relevant
tests, and do not merge your own unreviewed contribution. Keep the shared task
status and evidence accurate after integration.
