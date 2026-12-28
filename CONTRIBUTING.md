# Contributing to Rang OS

Start with [the plan](plan/README.md), then read the task in
[plan/tasks.md](plan/tasks.md) and its design area. Coordinate with the
maintainers before taking a task that someone is already working on.

## Build and check

From a clean checkout, on a machine with the build prerequisites in
[README.md](README.md):

```sh
scripts/install-hooks
python3 plan/check-plan.py
TEST_IMAGE=1 ./build.sh all
test/vm start
test/vm run 'true'
test/vm stop
```

The test image enables facilities for automated testing; never distribute it.
Run the relevant existing tests and the task's Done-check. To inspect the CI
commands without running them, use `python3 test/ci-list.py --list test/ci.list`.
To run the full suite from the checkout after building, use
`python3 test/ci-list.py test/ci.list out/test/local-ci` (with the output
directory created first). Add a new command in
`test/ci.d/<task-id>.list`, not in the shared list. For Rust and shell changes,
run the relevant formatter, lint and tests (see the plan). Keep code, comments,
docs, and commits in English. Use the product ID from the recipe, retain the
project's licensing and SPDX conventions, and do not commit personal data,
credentials, or test-machine paths.

## Pull requests

Use one task or finding per branch. Include the task ID, what changed, precise
test evidence (including the branch's push CI), and what is not verified. An
independent reviewer and green VM CI are required before integration. Read
[MAINTAINERS.md](MAINTAINERS.md) for the decision process.

Contributions are under the project's [Apache-2.0 license](LICENSE); there is
no contributor license agreement. Each contributor who is able to make the
[Developer Certificate of Origin](https://developercertificate.org/)
attestation adds their own sign-off with `git commit -s`. Read the certificate
first. Do not sign on behalf of someone else. The DCO check examines new
non-merge commits in a pull request, excluding commits already in the fetched
target branch. It requires a trailer matching each checked commit author's
identity. Integration merges still require independent review of the complete
PR diff. Use a public, project-appropriate identity (a GitHub no-reply address
is supported) rather than a personal address.

The check is separate from VM CI. It verifies trailer presence and author
identity, not the truth of the legal attestation. Do not sign on behalf of an
agent; the treatment of agent-authored contributions remains an owner decision.
Repository settings, rollout of the required status, and treatment of
outstanding branches require the maintainers; do not rewrite another contributor's commits.

Report vulnerabilities privately as described in [SECURITY.md](SECURITY.md).
Treat other contributors in accordance with the [Code of Conduct](CODE_OF_CONDUCT.md).
