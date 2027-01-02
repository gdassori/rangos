# Everyday use

This handbook describes the console, desktop launcher, software installation
routes, and agent workflow of Rang OS. The desktop launcher is on the desktop
live image; on an installed system its availability depends on the desktop
session being installed. The system is useful
with or without an agent; you decide when an agent is started and what it is
asked.

For installation and release status, see [Versions and channels](versions.md).

## The launcher

On the console, the launcher is the first screen after login. On the desktop,
it lies over the windows and is opened or hidden with Mod+Space or Mod+d (Mod is the
Super key). The same launcher can be started from a shell:

```sh
rang launcher
```

Type a program name or part of its name. Matching rows can represent installed
commands, graphical applications, saved views, system actions, or commands
that could be installed. The last line explains what the selection will run.

| Key | In the launcher |
| --- | --- |
| Up / Down | Select a row |
| Tab | Complete the name; press again to move through results |
| Enter | Run the selected row |
| Alt+Enter | In an empty box, open a login shell |
| Esc | Clear the text; in an empty box, hide the desktop launcher or leave the terminal launcher |
| Ctrl+V | On the desktop, paste the clipboard; a pasted text runs nothing |
| F1 | Show the current key reference |

A text program runs in the foreground of the console. The launcher returns
when it ends; short runs and failures leave their output on screen until you
press a key. On the desktop, text programs open in a terminal window and
graphical applications open their own windows.

From an installed system, read the current bindings rather than memorizing
a list that may change:

```sh
rang keys
```

### Inspect a selection without running it

The launcher can explain what it would run:

```sh
rang launcher query --json "htop"
rang launcher --plain --dry-run
```

The first command prints matching rows, including their actions and arguments.
The second opens a simple line prompt that says what would run but runs
nothing. Exit the prompt with Ctrl+D.

For a missing command, Enter on its install row does not install anything.
The launcher offers an installation or temporary trial if the route supports
it. Read the plan shown by `ao` before accepting it.

For shell expressions, the launcher can explicitly offer to run the line in a
shell. Ordinary program rows, by contrast, pass arguments to the named
program. Always read the row and the preview of what Enter will do.

## A shell and an agent side by side

The shell is the account's login shell, not an agent. From the console
launcher, open an empty box and press Alt+Enter; use `exit` to return.

To work in a reusable terminal session with an agent and a shell:

```sh
rang session
```

This starts or attaches to a tmux session with two windows: `agent` and
`sh`. The agent window starts the selected agent and becomes a shell if
that agent exits or cannot start. The shell window is always available.

- Ctrl+Space then d detaches; the session keeps running.
- Run `rang session` again to attach.
- Alt+Space opens the launcher inside the session. A selected program gets a
  new window.

If a tmux server or personal configuration already exists, its options and
your overrides may change these key bindings.

## Install software with ao

The `ao` command is the front door for software installation. It takes
different routes depending on what you request. Read the route and plan before
confirming a change.

### System packages

The current dispatcher lists `ao search`, `ao info` and `ao list`, but these
verbs are placeholders in this development tree. Use the native, read-only
package queries to inspect packages instead:

```sh
apk search htop
apk info htop
apk info
```

Install a package permanently, or try it for the session:

```sh
ao add htop
ao try htop
```

These examples illustrate alternatives, not steps that you need to run in
order. `ao htop` is shorthand for `ao add htop`. Permanent additions and
removals are recorded in the system package set and configuration history.
A temporary trial is not recorded in the permanent set; cleanup removes it
when this session ends or at the next boot. To keep a package that is being tried:

```sh
ao try --promote htop
```

To remove a package you no longer need, read and confirm the removal plan:

```sh
ao rm htop
```

Do not use the non-interactive confirmation option simply to avoid reading
a plan. When an operation cannot be completed, read its diagnostic rather
than repeatedly trying the same request.

### Find a command

If you type a command that is not installed, the shell can suggest the
corresponding package or toolchain. To look it up explicitly:

```sh
ao which htop
ao which --json htop
```

The first form may offer to install or try a package interactively. The JSON
form reports the lookup without asking an agent or installing software.

### Development tools

The `mise` route installs toolchains in your account rather than editing the
system package set. For example, to install Node.js 22:

```sh
ao mise node@22
```

The first such request can install mise itself. Subsequent toolchains depend
on their availability for this system. The default configuration prefers
prebuilt toolchains; a tool without a suitable binary may fail.

### Software in boxes

The `--deb` route installs compatible software inside a rootless Podman /
Distrobox container for your account, not into the system's package set. It
can accept a local .deb file or a package name from the box's repository.
For example, after obtaining and checking a trusted local package, use:

```sh
ao --deb ./example.deb
```

Here `example.deb` is a placeholder for your actual file. The box is created
on the first request and needs network access and additional disk space.

Inspect the boxes:

```sh
rang box list
```

A box is an arrangement for software compatibility, **not a security
sandbox**. Software in it runs as your user account and can access that
account's files. Install only software you trust. Box services and kernel
modules are not a supported route.

## Configure an agent

An agent definition describes how Rang OS checks, starts, and communicates
with an agent. A definition is not necessarily an installed agent.

```sh
rang agent list
rang agent check
```

The distribution ships a definition for Claude Code. Start it by name:

```sh
rang agent start claude
```

When it is not installed, Rang OS offers to install the required packages.
Read the plan; use the provider's own login flow with your own subscription.
Do not paste account credentials or authorization codes into the launcher
or another agent's prompt.

You can select a defined agent for subsequent use:

```sh
rang agent use claude
```

For a custom definition or more detail on the sign-in and invocation options,
read [Agent definitions](agents.md).

### Ask from the launcher

Type a question and select the `Ask <agent>` row, then press Enter. Without
a chosen agent, the row says "Set up an agent". Beginning
the line with `?` brings the agent row to the front. Nothing is sent while
you are typing. A definition that cannot safely accept an initial message
is refused rather than started with a misinterpreted argument.

The agent runs with your account's permissions. Treat its output as a
proposal, especially before changing the system, sending data elsewhere, or
performing a privileged action. The genuine approval question appears on
console 12 (Ctrl+Alt+F12) and shows the machine's three verification words.
If the words are missing or wrong, type no password and do not approve.
Read the operation, deny unexpected requests, and never disclose those words
or other secrets to an agent. An ordinary terminal doas prompt has no such
verification mechanism.

## Views and command discovery

Rang OS uses small task-oriented views drawn by `vw`, on the desktop by
`vw-gui`. The launcher lists them; Enter on a view opens it. Five come with
the system: `disk`, `processes`, `services`, `syslog` and `wifi`. A view of
your own with the same name is opened in place of one of these.

To discover useful commands before writing a view, first build your user
catalogue (an installed system does not ship a ready-made catalogue):

```sh
vw catalog build
vw catalog find "list processes"
```

The search can find tools such as `ps` and `top`. The catalogue returns command
summaries, output options and examples where available. It is a starting point for reading the actual command help, not
proof that a particular operation is supported or safe.

## Troubleshooting everyday tasks

| Symptom | First check |
| --- | --- |
| Command not found | `ao which <command>` |
| Agent fails to start | `rang agent check` and the selected agent's own message |
| Unsure which row runs | `rang launcher query --json "<text>"` |
| Launcher key differs from the guide | `rang keys` and your personal configuration |
| Boxed software does not start | `rang box list` and the program's diagnostic |
| System does not boot or package list cannot be repaired | [Recovery](recovery.md) |

The command manuals included with the corresponding version are the reference
for exact flags and behavior. Some verbs are still being developed: do not
interpret a placeholder or empty JSON response as proof that an action ran.
