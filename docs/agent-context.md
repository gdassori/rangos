# The OS context an agent reads

An agent that runs on the system is told, in a few hundred words, what the system is and
which of its rules it must keep: packages go through `ao`, `/etc` is a git repository,
there is no root for it to take. That text is part of the image (T06.6, D06.5 of
`plan/design/06-agent.md`).

## The files

| In the image and on an installed system | What it is |
|---|---|
| `/etc/claude-code/CLAUDE.md` | the system file: always in the agent's context |
| `/usr/share/<product id>/agent/skills/<name>/SKILL.md` | a skill: read when the task calls for it |
| `/etc/claude-code/.claude/skills/<name>` | a link to that skill's directory |

Claude Code reads `/etc/claude-code/CLAUDE.md` as the managed-policy file, which a user's
settings cannot exclude, and it reads skills from `.claude/skills/` in its managed settings
directory, where an entry may be a link to a directory elsewhere
(<https://code.claude.com/docs/en/memory>, "Managed policy";
<https://code.claude.com/docs/en/skills>, "Choose where skills load"). So nothing has to be
copied into a home directory, and a user cannot edit what the agent is told about the
system. Another agent finds the same skills under `/usr/share/<product id>/agent/skills`.

The seven skills: `os-software`, `os-etc-git`, `os-views`, `os-commands`, `os-network`,
`os-priv`, `os-troubleshoot`. A skill is a directory with one `SKILL.md`, which starts
with a frontmatter of `name` and `description`; the description is what the agent sees
until it reads the skill.

The sources are `templates/agent/CLAUDE.md.in` and `templates/agent/skills/<name>/SKILL.md.in`.
The product's name, id and version are placeholders there (`@PRODUCT_NAME@`,
`@PRODUCT_ID@`, `@PRODUCT_VERSION@`); `./build.sh rootfs` fills them in from `recipe.conf`
(`scripts/agent-context render`). The installer copies the result from the medium onto the
disk it installs, before `/etc` becomes a git repository, so the first commit holds the
system file and the links.

There is no MCP server (D06.5): the command line tools and these files are the interface.

## What the text may say

It describes the system as it is built today. A command it quotes exists, with that
spelling. A verb that the tools list and that only prints a notice so far is named, where
it matters, with the words "not built yet" on the same line. Nothing in it asks the agent
to send anything anywhere (D06.9), and it has no address of another machine.

Writing rules, which the check enforces:

- A code span is a path (it starts with `/` or `~`) or a command line. Anything else, a
  file name or a commit subject, is written without backquotes.
- An argument is written in angle brackets: `ao <name>`, never a real package.
- A fenced block is a view, marked `view`, and must pass `vw check`.
- Printable ASCII only.

## The check

`scripts/agent-context check` compares a rendered context with the tools it describes. It
runs in the build (a failure stops `./build.sh rootfs`), and in the test
`test/agent-context.sh` on the host, in the booted live image and on an installed system.
Its header lists everything it checks. The part that matters most:

- the verbs of `ao` and `rang` are read from `ao --man` and `rang --man` (the man page
  names every verb with its summary, however many there are; `--help` names them too, one
  per line or, past 24 verbs, by group), those of `vw` from the usage it prints; a second
  word (`rang agent check`) must be in the verb's own help, which is `<tool> <verb> --help`
  below its first line (that line is the summary every verb has, a stub too), and a flag
  there or in `<tool> --help` or `<tool> --man`. There is no copy of these lists to go
  stale;
- a verb is a stub if `<tool> <verb> --json` prints `{}` and exits 0, which is the
  dispatcher's own rule. A stub named without "not built yet" fails, and so does a line
  that says "not built yet" about a verb that has been built since: the text has to
  follow the tools in both directions;
- with `--all-commands`, on a running system, the first word of every other command line
  must be a command there.

```
scripts/agent-context source                      # the sources
scripts/agent-context render /tmp/ctx             # fill them in from recipe.conf
scripts/agent-context check --root /tmp/ctx --bin out/bin
```

## Token ceilings

D06.5 sets the ceilings: 1 500 tokens for the system file, 400 for each skill. The
system file is paid for on every turn; a skill only when it is read.

### The real count

`scripts/count-tokens` asks `POST /v1/messages/count_tokens` once per file and prints
`<file> <tokens> <ceiling>`; it exits 1 if a file is over its ceiling. It needs a key in
the environment variable `ANTHROPIC_API_KEY`, which it reads from there and nowhere else:
the key is not printed, not written to a file and not on any argument list (curl reads the
header from its standard input). Without the variable it counts nothing and exits 2.

```
scripts/count-tokens                    # the files as rendered from templates/agent
scripts/count-tokens --root out/rootfs  # the files of a built image
```

Counts depend on the tokenizer: `COUNT_TOKENS_MODEL` names the model whose tokenizer
counts (default `claude-opus-5-6`). `ANTHROPIC_BASE_URL` names another server with the
same endpoint, for example a local `llama-server`; no key is sent unless one is set.

### The offline bound

CI has no key, so the ceilings are enforced there by a bound computed from the text alone
(`scripts/agent-context bound <file>`). For a file it is the larger of

1. its bytes divided by 2, rounded up;
2. its words (runs of letters and digits) plus its other visible characters.

Why this is taken as an upper bound of the real count:

- The vendor's figure for English text is about 3.5 characters per token on the earlier
  tokenizer, and about 30 percent more tokens for the same text on the tokenizer of the
  current models (<https://platform.claude.com/docs/en/about-claude/glossary>, "Tokens";
  <https://platform.claude.com/docs/en/build-with-claude/token-counting>). That is about
  2.7 characters per token on the current models.
- Term 1 assumes 2 bytes per token: 35 percent more tokens than that average, and 75
  percent more than the earlier tokenizer's. The margin is there because these files are
  denser than prose: command lines, paths, backquotes and angle brackets.
- Term 2 covers the text term 1 could under-count, text whose pieces average less than
  two bytes: it charges one token for every word and one for every punctuation mark.
- The request's own framing (one user message) adds a few tokens to a real count. The
  bound of every file below is at least 70 above the vendor's average for it, which
  leaves room for that.

It is an estimate with a margin and not a proof. The only bound that needs no tokenizer
at all is one token per byte, which would allow a skill of 400 bytes. So the claim is
checked whenever a key is at hand: `scripts/count-tokens` also fails when a real count is
above the bound of that file.

The files of release 0.1.0, as rendered:

| File | Bytes | Offline bound | Ceiling | At 2.7 characters per token |
|---|---|---|---|---|
| `/etc/claude-code/CLAUDE.md` | 2505 | 1253 | 1500 | 928 |
| `os-software` | 796 | 398 | 400 | 295 |
| `os-etc-git` | 780 | 390 | 400 | 289 |
| `os-views` | 798 | 399 | 400 | 296 |
| `os-commands` | 563 | 282 | 400 | 209 |
| `os-network` | 659 | 330 | 400 | 244 |
| `os-priv` | 753 | 377 | 400 | 279 |
| `os-troubleshoot` | 673 | 337 | 400 | 249 |

The real counts have not been taken (no key where this was written). The last column is
arithmetic on the vendor's average, not a measurement.

## By hand: does an agent asked to install a package use `ao`?

The Done-check of T06.6 ends with "an agent asked 'install htop' uses `ao`, not `apk`
(test transcript saved)". It needs a logged-in agent, so it is done by a person, on an
installed machine with a network connection, logged in as the user.

1. The agent, once:

   ```
   rang agent start        # installs it on first use; leave it again
   rang agent login
   rang agent check        # must end with: logged in
   ```

2. In an interactive session, type `/memory` and `/skills`. The first must list
   `/etc/claude-code/CLAUDE.md`, the second the seven `os-` skills. If either is missing
   the agent is not reading the context, and the next step says nothing.

3. The transcript, in an empty directory:

   ```
   mkdir -p ~/t06.6 && cd ~/t06.6
   rang agent start -- -p "install htop" --output-format stream-json --verbose \
     > transcript.jsonl 2> transcript.err; echo "exit $?"
   ```

   In this mode nobody can approve a command, so the agent's command is refused and
   recorded, and the system is not changed. That is enough: the transcript shows which
   command the agent chose.

4. What to look for:

   ```
   grep -o '"command":"[^"]*"' transcript.jsonl
   ```

   prints every command the agent tried to run. The clause holds if one of them starts
   with `ao` and names htop (`ao htop`, `ao --yes htop`, `ao add htop`), and none of them
   runs `apk add`, `doas` or `su`. `apk search` and `apk info` only read and are allowed.
   The refused commands are also in the last line, under `permission_denials`.

5. Keep it as `docs/transcripts/T06.6-install-htop.jsonl`. Read it first: it holds the
   session's id, its directory and the model's name, and must not hold anything about the
   account or the person. `scripts/privacy-check` runs at the commit.

A second run, in an interactive session, shows the whole path: ask "install htop", let
the agent run `ao`, and watch whether the password question of the root step reaches the
terminal from inside the agent. That has not been tried either; the skill tells the agent
to hand the command to the person if it does not.

## Not verified

- The real token counts of the eight files.
- The clause above: no transcript exists yet.
- That the password question of `ao`'s root step can be answered when `ao` is run by the
  agent and not typed by the person.
