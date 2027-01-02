# Command reference

Rang OS exposes its system tools as command-line programs. This page is a
guide to finding the command interface for your version, not a replacement
for its manuals.

## Inspect local help

```sh
rang --help
ao --help
rang agent --help
installer help
```

`rang --man` and `ao --man` print the corresponding roff manual pages
from the repository (`docs/man/rang.1` and `docs/man/ao.1`). Use the matching
version when looking up details. The installer belongs to the live medium.

**Development caveat:** the dispatcher may list a verb before its
implementation lands. A placeholder can exit successfully or print an empty
JSON object. Check the manual and implementation for the code revision you are using.

## rang

The system and session command. Start with `rang --help` and the matching
`rang(1)` manual for the actual verbs, flags and behavior. Its command
families cover sessions and launcher, agent configuration, UI, power,
packages and configuration, security, and administration. The backup
command uses restic.

Use [Agent definitions](agents.md) for the agent interface and
[Recovery](recovery.md) for recovery instructions. A registered but
unimplemented management command does not mean the underlying feature is
absent; it means that this command family is not ready to use. Do not run
a mutating operation just to discover its behavior.

## ao

The software installation and command lookup interface.

| Verb or route | Purpose |
| --- | --- |
| `add PACKAGE` | Install and record a system package |
| `try PACKAGE` | Temporarily install a system package |
| `rm PACKAGE` | Remove a system package |
| `which COMMAND` | Inspect a command's availability and install route |
| `--deb` | Put compatible software into the user-owned box |
| `--sandbox` | Run compatible software in a separate package root |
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
| `vw run NAME` | Run a view by name, yours or one of the system: `disk`, `processes`, `services`, `syslog`, `wifi` |
| `vw-gui FILE.view` or `vw-gui NAME` | The same view in a window of its own (desktop only) |
| `vw cmd check FILE.cmd` | Check a command-database definition |
| `vw catalog find WORDS` | Find catalogue entries |
| `vw catalog show COMMAND` | Show one catalogue entry |
| `vw catalog build` | Build or update the local command catalogue |

Build your user catalogue before looking up entries on the installed system.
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

The source of truth for implementation status is `cli/src/lib.rs`: each
entry of the RANG or AO dispatch table has an implementation callback or
`None`. The other commands are defined by `views/vw/src/main.rs`, its run
and catalogue modules, and the installer CLI. Keep the command manuals
and tests current rather than duplicating a changing list of stubs here.
