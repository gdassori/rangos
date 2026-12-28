# Architecture

Rang OS is designed around one conventional Linux installation, a small set of
system-facing commands and an optional agent. The shell remains the user's
shell: the agent is an application, not an operating-system requirement.

## From the user to the system

The following map describes the relationships, not a process tree. Each layer
can be understood independently; an agent uses the same tools a person can
inspect and invoke.

<ol class="rang-stack" aria-label="Rang OS system layers">
  <li><strong>Interaction</strong><span>Shell, launcher and task-oriented views. A person chooses a command, application or agent action.</span></li>
  <li><strong>Optional agent</strong><span>Agent definitions specify how to check, start and ask an integration. The agent is not the login shell.</span></li>
  <li><strong>Command interface</strong><span><code>rang</code> exposes system tasks; <code>ao</code> manages software; <code>vw</code> renders views and reads the command catalogue.</span></li>
  <li><strong>Installed system</strong><span>Alpine packages, the user's files and an encrypted disk. The configuration history is maintained separately from personal data.</span></li>
  <li><strong>Recovery and build</strong><span>The live medium is the installer and recovery environment. The pinned recipe supplies reproducible development images.</span></li>
</ol>

## Three tools, three responsibilities

| Tool | Role | Where to learn more |
| --- | --- | --- |
| `rang` | System-facing commands and agent selection | [Command reference](reference.md) and [agent definitions](agents.md) |
| `ao` | Software acquisition and management | [Everyday use](handbook.md) |
| `vw` | Declarative views over command-line tools, with a catalogue for discovery | [Writing views](views.md) |

Views describe how to present data and trigger commands rather than replacing
the tools themselves. A view is not a new privilege boundary. Operations still
obey the underlying system permissions and the relevant approval requirements.

## Storage and trust

The conventional installation lives on an encrypted target disk. The live
medium remains the recovery path; there is no second copy of the entire
installed system to roll back to. Read the [recovery guide](recovery.md) before
attempting a repair. Configuration history is not a substitute for a backup of
user data and secrets.

The development image is assembled from a pinned recipe, with package checks,
reproducible-build checks and an SBOM. A successful build or VM run is not
the same as a signed public release. See [versions and channels](versions.md)
and the [release runbook](release.md).

## What is not implied by this design

- The installer can offer a desktop session independently of the live-image
  variant. If the graphical session cannot start, the system falls back to a
  text session. VM test evidence does not establish GPU or peripheral support
  on a particular physical machine.
- Agent definitions do not imply that a provider is installed, authenticated
  or available offline.
- The existence of a design or policy document does not imply that every
  related feature is implemented. See [agent context](agent-context.md) and
  the [telemetry policy](telemetry.md) for their explicit implementation notes.

The book follows the source tree. Check the command help and the tests of the
commit you are using before relying on a development feature.
