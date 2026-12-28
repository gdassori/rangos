# Agent definitions

What an agent is to `rang agent`, the file one is defined by, and how to add one of your own.
The decisions are in `plan/design/06-agent.md` (D06.4, and D06.7 for the environment).

Status: `rang agent list`, `use`, `check`, `login`, `start` and `ask` work as described here.
One definition is shipped, Claude Code (`claude`); `smith`, the system's own small agent, is not
written yet. `context` does not write an instructions file for the agent. The `needs`, `oneshot`
and `cost` declarations also help decide whether a command-not-found lookup can ask the active
agent locally; there is no general routing between agents. An approval broker exists as
`rang priv`, but the definition's `perm` field does not automatically route actions through it.
The declarations do not enforce network isolation or sandboxing. A `route` other than `apk`
is printed as the command to run, not run. `rang agent ask` has no
budget and keeps no record of what a call cost. The agents run as your user with no sandbox
around them.

## Where the definitions are

An agent is one file, `<id>.agent`:

| Directory | Whose |
|---|---|
| `/usr/share/<product id>/agents.d/` | the system's: `claude.agent` |
| `~/.config/<product id>/agents.d/` | yours |

`<product id>` is `PRODUCT_ID` of the build recipe, compiled into `rang`. The shipped definition is also built into `rang`,
which uses that copy on a system where the file is missing; `rang agent list` says which one
was read.

A file of yours cannot take the id of a shipped agent. `~/.config/<product id>/agents.d/claude.agent`
is reported by `rang agent list` and `rang agent check` (`file:1: claude is a shipped agent
...`, exit status 1) and is not used: what `rang agent start` starts under the name of a
shipped agent is always what the system shipped.

Your directory is yours: every program that runs as you can write to it, an agent included.
A definition is a list of commands to run as you, so it deserves the care of a shell script
you were handed.

## The file

One statement per line. The lexical rules are those of the views (`plan/views-spec.md`):

- a line is split into words at blanks; `'...'` is literal; inside `"..."` only `\"` and `\\`
  are escapes; quotes only group words;
- a `#` at the start of a word begins a comment (`a#b` is a word);
- nothing else is ever interpreted: no `$VAR`, no `~`, no globs, no `$(...)`, no `;`, no
  redirection. No command of a definition is run through a shell: its words are the
  arguments of the program, as written.

```
agent   codex                       # the id: the file is codex.agent
title   "Codex CLI"
route   mise codex
check   codex --version
login   codex login
start   codex
message codex -- {prompt}
ask     codex exec -- {prompt}
askin   arg
context AGENTS.md
env     CODEX_HOME={home}/.codex
needs   net
caps    interactive oneshot tools
perm    own
```

| Key | Value | |
|---|---|---|
| `agent` | the id: `[a-z][a-z0-9-]*`, 32 characters at most, and the name of the file. The first statement. | required |
| `title` | one word (quote it if it has blanks), 60 characters at most. The id, when the line is missing. | |
| `route` | how `ao` installs the agent: `apk`, `deb` or `mise`, and the target (a package, a tool). | |
| `check` | a command: exit status 0 means the agent is installed and usable, and the first line it prints is shown as its version. The program is looked up as it would be run: a path as it is, a bare name in `PATH`. | required |
| `login` | a command, run on the terminal: the agent's own sign-in. | |
| `start` | a command: the interactive session. It runs in the directory `rang agent start` was called in. | with `caps interactive` |
| `message` | a command: the same session, begun with a first message, which is `{prompt}`. The launcher uses it for the line typed to the agent. | with a `start` line; must have `{prompt}` |
| `ask` | a command that answers one prompt: the answer on its standard output, exit status 0. | with `caps oneshot` |
| `askin` | how the prompt reaches `ask`: `arg`, as the word `{prompt}` (the default), or `stdin`, on its standard input. | |
| `context` | the name of the file the agent reads its instructions from (`CLAUDE.md`, `AGENTS.md`): a file name, no directory. | |
| `env` | `NAME=value`: one variable more in the agent's environment. The only key that may be repeated, once for each variable. Quote the whole word if the value has blanks: `env 'GREETING=hello there'`. | |
| `needs` | `net` or `none`: whether the agent needs the network. | required |
| `caps` | what the agent can do, one or more of: `interactive oneshot tools mcp skills offline cost model`. | required |
| `perm` | `own`: the agent asks for approvals itself; `os`: it relies on the system's alone. | required |

Every key but `env` is given once. A file that breaks a rule is not a definition: the first
thing wrong is reported as `file:line: message`, in one line.

The lines must agree with each other:

- `caps interactive` and a `start` line go together, and so do `caps oneshot` and an `ask`
  line: neither is accepted without the other;
- `caps offline` and `needs net` contradict each other;
- `{model}` in `ask` needs `caps model`;
- `askin` needs an `ask` line; with `askin stdin` the `ask` line has no `{prompt}`; with
  `askin arg` the prompt must go somewhere, as `{prompt}` in `ask` or in an `env` value.

### Placeholders

| Placeholder | Value | Allowed in |
|---|---|---|
| `{home}` | your home directory (`HOME`) | `check`, `login`, `start`, `message`, `ask`, `env` |
| `{project}` | the directory `rang agent` was called in | `start`, `message`, `ask`, `env` |
| `{prompt}` | the prompt of `rang agent ask`, the text of `rang agent start --message` | `message`, `ask`, `env` |
| `{model}` | the name given with `rang agent ask --model` | `ask` |

In a command a placeholder is a word of its own: `--message {prompt}` is accepted,
`--message={prompt}` is not. Its value becomes exactly one argument of the program, whatever
it contains: blanks, quotes, `$(...)` and newlines are text there, and nothing is split. In an
`env` value a placeholder may stand anywhere (`CODEX_HOME={home}/.codex`). The name of the
program, the first word, is never a placeholder.

`{{` and `}}` are literal braces. Anything else of the form `{name}` is an error: a
misspelt `{promt}` is not handed to the agent as text. No other line takes a placeholder.

An `env` variable made of `{prompt}` is set for `ask` and `message` only.

## Checking a definition

`rang agent check` takes files as well as ids. A name with a `/` in it, or one that ends in
`.agent`, is a file: it is read and nothing in it is run.

```
$ rang agent check ./codex.agent
./codex.agent: a definition: codex (Codex CLI)
$ rang agent check ./broken.agent
./broken.agent:3: unknown key `colour` (the keys are: agent title route check login start message ask askin context env needs caps perm)
```

The exit status is 0 if every file named is a definition, 1 otherwise. The id in the file
must be the name of the file, so check the file under the name it will have.

The smallest definition, an agent that answers a prompt by printing it:

```
agent echo-agent
check echo echo-agent 1
ask   echo {prompt}
needs none
caps  oneshot
perm  os
```

Saved as `~/.config/<product id>/agents.d/echo-agent.agent`:

```
$ rang agent check echo-agent
echo-agent: echo-agent 1
$ echo 'a  prompt; $(with) "anything" in it' | rang agent ask echo-agent
a  prompt; $(with) "anything" in it
```

## The verbs

Where a verb names no agent it means the active one: the agent chosen with `rang agent use`,
and Claude Code before any choice.

| Verb | What it does | What it writes |
|---|---|---|
| `rang agent list` | One line for each definition: `*` before the active agent, the id, the title, `caps`, `needs`, `perm`, the file. Exit status 1 if a file in either directory is not a definition; each is named on standard error. | nothing |
| `rang agent use <id>` | Makes `<id>` the active agent. | `~/.config/<product id>/agent` (the id), and `/run/os/agent.state` |
| `rang agent check [--json] [<id> \| <file>]...` | For an agent: runs its `check` command and prints one line, its version, or that it is not installed. For Claude Code the line also says whether somebody is logged in. With nothing named: every agent, and exit status 0 if the active one is installed and every file is a definition. | nothing |
| `rang agent login [<id>]` | Runs the `login` command on the terminal, then prints the line of `check`. An agent that was signed in to is the active one from then on if none was chosen yet; a choice that is there stays. | `~/.config/<product id>/agent`, if it is not there yet |
| `rang agent start [--yes] [<id>] [--message <text> \| -- <arguments>...]` | Becomes the `start` command, with the arguments after `--` added to it (a subcommand or an option of the agent too); or the `message` command, with the text as `{prompt}`. If the agent is not installed and its `route` is `apk`, `ao` installs the package first, after showing its plan and asking. For any other route the command to install it is printed. | nothing itself |
| `rang agent ask [--model <name>] [<id>]` | Hands one prompt, read from standard input, to the `ask` command and prints what that prints. Only an agent with `caps oneshot` is asked. | nothing |

`/run/os/agent.state` holds one word, which the status line shows after `agent:`. `rang agent
use` writes the id there if the agent is installed and its `check` runs, and `off` if not. The
file says `off` after every boot, until the next `rang agent use`: the live system and an
installed system each have a service, `os-agent-state`, that writes it at boot, as a file of
the user account in a directory that is root's. `rang agent use` never creates it: where it
is not there (the service was removed, or `rang` runs somewhere else), there is nothing to
update, and the command says so.

### The prompt

`rang agent ask` reads the prompt from its standard input, to the end. One newline at the
end is not part of the prompt; everything else is. An empty prompt, one longer than 64 KiB
and one with a NUL byte are refused.

With `askin arg` the prompt is the word `{prompt}` of the `ask` command. A prompt that
starts with `-` would be read by most programs as an option, so it is refused unless the
`ask` line has the word `--` somewhere before `{prompt}`:

```
ask echo {prompt}       # "-n" is refused
ask tool -- {prompt}    # "-n" is the prompt
```

With `askin stdin` the agent reads on its standard input exactly what `rang agent ask` read.

The agent has 300 seconds to answer, and the answer may be 1 MiB long. Exit status: 0 with
the answer; 1 if the agent is not installed, exits with another status than 0 (what it
printed is then not passed on), takes too long or answers at greater length; 2 if the
request is refused, in which case nothing was run.

The shipped definition asks Claude Code with `-p {prompt} --output-format json --model {model}
--max-turns 1`: `rang agent ask --model <name> claude` prints the JSON object Claude Code
prints, as it is.

### The first message

`rang agent start --message <text>` begins a session with that text: one argument, whatever is
in it. Many agents take it where they also take a subcommand, so that `update` could be either.
The `message` line has to make it a message:

```
message tool -- {prompt}          # where `--` ends the options and the subcommands
message tool " {prompt}"          # the text after one blank, where it does not
message tool --begin-with {prompt}
```

`" {prompt}"` is the one exception to the rule that a placeholder is a word of its own: no
program has a subcommand or an option whose name begins with a blank. The shipped definition of
Claude Code has it, because `claude -- update` updates Claude Code. Try the name of a harmless
subcommand before you trust a line. As for `ask`, a text that starts with `-` is refused where
neither `--` nor the blank is before `{prompt}`.

A definition without a `message` line is still a definition: its agent is started, and asked,
as before. `--message` is refused for it (exit status 2, nothing is run): after the words of
`start` the text could be anything. A session of Claude Code takes a message that starts with
`/`, such as `/help`, as one of the session's own commands, as if it had been typed there.

### The environment

Every command of a definition runs as you, with your environment less five variables:
`WAYLAND_DISPLAY`, `SWAYSOCK`, `DBUS_SESSION_BUS_ADDRESS`, `SSH_AUTH_SOCK` and
`ANTHROPIC_API_KEY`. An agent started from the session cannot reach the compositor, the
session bus or the SSH agent through them, and no API key is handed to it that way. An `env`
line cannot set one of the five.

## Examples

`docs/agents/` has definitions for three tools the system does not ship: `codex.agent`,
`gemini.agent` and `aider.agent`. They are examples of the format, and the tests check only
that: each must be a definition to `rang agent check`. Their commands were written after
each tool's own documentation and were not run by this project. Copy one to your directory,
check it, and adjust it to the version of the tool you have.
