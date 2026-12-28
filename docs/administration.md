# Administration and recovery

Rang OS keeps an ordinary installed system on an encrypted disk. It records
its system package choices and configuration history so changes can be
inspected. It does not make every change reversible, and the history is not
a backup of the installed system or the user's files.

This chapter distinguishes information gathering from commands that change
state. Verify your version of Rang OS, keep independent backups, and read
the exact plan before accepting an operation.

## Understand the installed state

The installation maintains a package request list at `/etc/apk/world` and
an exact installed-package record at `/etc/apk/world.lock`. Permanent
package operations via `ao` record their changes in the local configuration
history. Temporary package trials are not part of the permanent set.

Use the inspection command before investigating drift:

```sh
rang diff
rang diff --json
```

The command changes nothing. It can report configuration changes, package
differences, package-owned file changes and signs of secrets in the
configuration history. It reports paths and metadata, not file contents.

A non-root invocation cannot inspect all parts of the system. In JSON,
an unchecked section is null rather than an empty result. An incomplete
report is not evidence that the machine is clean.

The `rang apply` command reconciles packages against the requested package
list. It can install and remove packages. It refuses certain inconsistent or
uncommitted states rather than guessing how to proceed. It is not a
filesystem restore or a guarantee of the exact earlier set of package
versions. Consult the matching `rang(1)` manual before using it.

## Back up independently

An encrypted disk protects data at rest; it does not protect you from losing
the disk, deleting files, or corrupting the installed system.

Keep:

- an independent backup of user data and important configuration;
- an off-device copy of the disk recovery key;
- the original live medium or the corresponding trusted image;
- the credentials required to access your backup repository, stored
  separately and securely.

Rang OS has a `rang backup` command backed by restic. It requires the
restic package and administrator privileges. Initialize or connect to a
trusted backup repository before attempting to take snapshots.

| Subcommand | What it does |
| --- | --- |
| `init` | Initialize or connect to a repository |
| `rules` | Show the configured inclusion, exclusion, machine-local and retention rules |
| `run` | Take a snapshot and apply the applicable retention rules |
| `list` | List available snapshots |
| `check` | Verify the repository |
| `restore` | Write selected data from a snapshot back to a system |

The command's help describes repository arguments and the restore options.
From an authorized administrative session, use `rang backup rules` to
review what will actually be backed up before creating a snapshot.

A successful snapshot is not a tested restoration. Use disposable test data
and a separate test system to verify that important files can be restored.
A restore can overwrite data, and retention can remove older snapshots.

Some machine-specific configuration, such as the disk mapping and machine
identity, is deliberately left local during an ordinary restore. Agent
credentials may be excluded. Inspect the rules and do not assume that the
backup will migrate every part of the system.

### Personal secrets and backups

The vault stores personal secrets encrypted individually. Encryption is
not a reason to publish the vault and its key together. If a backup contains
the vault and its decryption key, anyone with access to that backup and its
repository key may be able to open the secrets.

Treat backup repository credentials, encryption keys and recovery keys as
sensitive. Never include them in screenshots, support reports, issue
attachments or agent prompts. Do not rely on configuration history to
archive credentials.

## Inspect pending security fixes

```sh
rang audit
rang audit --json
```

The audit compares installed apk package versions against the security
database for their Alpine branch. It reports versions for which fixes are
known; it does not automatically apply them. The default database is
downloaded over HTTPS.

| Exit status | Meaning |
| --- | --- |
| 0 | No affected package identified in the available database |
| 1 | At least one affected package identified |
| 2 | Invalid usage |
| 4 | No verdict: the package list, branch or database cannot be verified |

A clean result is not a comprehensive assessment of security. The database
covers known fixed vulnerabilities, not unknown weaknesses or all vulnerable
software. An unavailable or mismatched database is not a clean result.

## Versions, channels and updates

Read [Versions and channels](versions.md) before selecting an image.
A recipe version and channel in `/etc/os-release` are not proof that the
release pipeline signed or approved that image.

A development build should be traced to its reviewed source commit and
build evidence. When the project publishes signed release artifacts, use
the documented verification process and obtain its trusted public
verification key through an independently established project source.
Do not accept a checksum or a public key bundled alongside an untrusted
image as the only basis of trust.

The channel and update command families are still placeholders in the
development dispatcher reviewed for this guide. Do not rely on
`rang update` to perform an upgrade or rollback until a released version
documents and implements that workflow.

## Recover a damaged installation

If the installed machine no longer boots, or a broken package list prevents
package operations, start with the dedicated [Recovery guide](recovery.md).
It is backed by repository tests and describes which files its procedure
does and does not modify.

Before repairing:

1. Stop unnecessary changes to the affected disk.
2. Identify the disk that actually holds the installation.
3. Have the recovery key, live medium and available backups ready.
4. Choose the procedure for the actual failure, not the most drastic option.

For filesystem damage, boot the live medium and open its second console.
`rang repair` with no disk argument lists recognized installations; it
does not choose a target. A repair with a disk argument can alter the
filesystem and may discard damaged data. Do not run it against a
mounted/in-use filesystem or a disk you have not positively identified.

If the disk itself fails, or cannot be unlocked, the documented package and
boot recovery steps are not a substitute for recovering data or restoring
a backup. Preserve the original medium where possible.

## Agent permissions and privacy

Agents run with the account's permissions. Starting an agent, choosing a
provider or using a compatible software box does not itself establish an
isolation boundary.

Rang OS implements an approval broker, `rang priv`, for explicit requests
for privileged operations. Check the trusted, native approval prompt and
the exact requested operation; deny an unexpected request. Keep the
verification words displayed during installation private. Do not approve a
request based on an imitation of the prompt in an ordinary terminal or UI.

The agent definition's declared capabilities and network needs are not a
guarantee of sandboxing. See [Agent definitions](agents.md).

Finally, [Telemetry policy](telemetry.md) describes the project's opt-in
reporting design and its implementation status. That policy is distinct
from the network activity of a third-party agent or application you choose
to run.
