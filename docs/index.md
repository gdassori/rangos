# Rang OS

Rang OS (codename Betta) is an agent-first Linux operating system built around a
small Alpine base, a conventional encrypted installation, and tools that make
the system useful to people and command-line agents alike.

The system has a Korn shell login. An agent is a program you choose and start,
not a replacement for the shell. The launcher provides a single place to find
commands, applications, and agent actions; `vw` renders task-oriented views over
command-line tools.

## Before you begin

Rang OS is in development. A successful development build is not a released
or certified operating system. The documentation follows the repository: a
development version may describe work that is not part of a tagged release.

The image recipe defines three variants:

| Variant | Intended environment |
| --- | --- |
| `core-vm` | Virtual machines and automated tests |
| `core-hw` | Laptop-oriented system without a graphical session |
| `desktop` | Live image with a Wayland session (an installed system can have it too: a choice of the installer, from any of the three) |

Start in a virtual machine. Do not assume that passing the virtual-machine
tests establishes support for a particular physical computer. Installation
erases the selected target disk; back up important data before using real
hardware.

## Find your way

- [Agent definitions](agents.md) explains the agent commands and how to define
  an additional agent.
- [Recovery](recovery.md) describes the live-medium procedure for repairing an
  installed system.
- [Versions and channels](versions.md) explains how to distinguish development
  builds from releases.
- [Telemetry policy](telemetry.md) documents the rules for reporting data and
  distinguishes policy from implemented behavior.
- [Building this documentation](building-documentation.md) explains how to
  build and contribute to the book.

The repository README describes the current build and installation workflow.
Use the chapters in the sidebar for detailed guidance. The design and task plan
describe intended behavior, not a guarantee that every feature is implemented.
