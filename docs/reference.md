# Command reference

Rang OS exposes its system tools as command-line programs. This page is an
index to the implemented command families in the development tree, not a
replacement for the manuals that belong to the version you are running.

## Inspect local help

```sh
rang --help
ao --help
rang agent --help
installer help
```

`rang` and `ao` also expose `--man`, which prints a roff manual generated
by their dispatcher. The repository maintains fuller manual pages under
`docs/man/` (`rang.1` and `ao.1`). Use the matching version when looking up
details. The installer belongs to the live medium.

**Development caveat:** the dispatcher may list a verb before its
implementation lands. A placeholder can exit successfully or print an empty
JSON object. Treat the explicit implementation status below as a snapshot and
check the dispatcher for the code revision you are using.

## rang

The system and session command. The following families have implementations
in the dispatch table at the time of writing; this does not establish that
every conceivable subcommand or device is supported.

| Verb | Purpose |
| --- | --- |
| `agent` | Discover, select, configure and start agents |
| `launcher` | Open or inspect the launcher |
| `session` | Open or attach to the terminal session |
| `keys` | Show desktop and launcher bindings |
| `theme`, `ui` | Theme and UI configuration |
| `power`, `brightness` | Power and supported brightness controls |
| `apply`, `diff` | Reconcile or inspect the recorded package/configuration state |
| `repo`, `box` | Manage compatible boxed software |
| `cnf` | Command-not-found lookup (also `ao which`) |
| `audit` | Compare installed package versions with known security fixes |
| `backup` | Back up and restore, according to the configured backend |
| `vault` | Manage personal encrypted secrets |
| `repair` | Inspect or repair an installed disk from the live medium |
| `priv` | Request a privileged operation through the approval broker |

Use [Agent definitions](agents.md) for the agent interface and
[Recovery](recovery.md) for recovery instructions. Do not run a mutating
operation just to discover its behavior.

The following registered `rang` families have no implementation callback in
this development snapshot: `status`, `doctor`, `hw`, `usb`, `channel`,
`update`, `rebuild`, `sb`, `net`, `clip`, `win`, and `bug`.

A stub for a management command does not imply that the corresponding
underlying system feature is absent; it means that this command family is
not ready to use.

## ao

The software installation and command lookup interface.

| Verb or route | Purpose |
| --- | --- |
| `add PACKAGE` | Install and record a system package |
| `try PACKAGE` | Temporarily install a system package |
| `rm PACKAGE` | Remove a system package |
| `which COMMAND` | Inspect a command's availability and install route |
| `--deb` | Put compatible software into the user-owned box |
| `--app` | Route apps-sysroot software through its dedicated implementation |
| `mise` | Install mise or a development toolchain |

A bare package name is shorthand for `add`. Read and approve the proposed
operation before installing or removing software. Different routes have
different state, dependencies and permission requirements.

The listed `search`, `list`, and `info` verbs are placeholders in this
development snapshot. For read-only native package inspection, use the
corresponding apk commands described by `apk --help`.

## vw

The view checker, renderer, command-database checker, and CLI catalogue.

| Syntax | Purpose |
| --- | --- |
| `vw check FILE.view` | Parse and check a view; does not execute its sources |
| `vw run FILE.view` | Check and run the view in a terminal |
| `vw run --once FILE.view` | Execute sources once and print a snapshot |
| `vw run NAME` | Run a saved or shipped view by name |
| `vw cmd check FILE.cmd` | Check a command-database definition |
| `vw catalog find WORDS` | Find catalogue entries |
| `vw catalog show COMMAND` | Show one catalogue entry |
| `vw catalog build` | Build or update the local command catalogue |

See [Writing views](views.md) for a tutorial and runtime caveats. A view
source is a command: running one executes its sources even if it has no action
buttons. Checking a file is different from running it.

## installer

The live medium's guided installer uses the same CLI as scripted installs.

| Syntax | Purpose |
| --- | --- |
| `installer help` | List the verbs and options |
| `installer plan --disk DEVICE` | Read-only plan |
| `installer run --answers FILE` | Scripted installation using a reviewed answers file |

**The run verb can erase the selected disk.** Use the guided installer and a
disposable virtual disk when first exploring the system. The example device
and password-file paths in repository tests are test fixtures, not defaults
to reuse on a real machine.

## Maintaining this reference

The implementation status for this page was checked against
`cli/src/lib.rs`, where each entry of the RANG or AO dispatch table has an
implementation callback or `None`. The sources of truth for the other
commands are `views/vw/src/main.rs`, its run and catalogue modules, and the
installer CLI. When a verb lands, update this index in the same review in
which its manual and tests are checked; do not infer implementation status
from its presence in a help listing.
