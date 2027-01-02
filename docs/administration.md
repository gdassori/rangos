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
report is not evidence that the machine is clean. For the full read-only report,
use `doas rang diff` (or `doas rang diff --json`) as an administrator.

The `rang apply` command reconciles packages against the requested package
list. It can install and remove packages. It refuses certain inconsistent or
uncommitted states rather than guessing how to proceed. It is not a
filesystem restore or a guarantee of the exact earlier set of package
versions. Consult the matching `rang(1)` manual before using it.

## Change the time zone

The installer asks for it. Later it is two files in `/etc`, a link and a
name; the names are the files below `/usr/share/zoneinfo`:

```sh
doas ln -sf /usr/share/zoneinfo/Europe/Rome /etc/localtime
echo Europe/Rome | doas tee /etc/timezone
doas git -C /etc add localtime timezone
doas git -C /etc commit -m "time zone: Europe/Rome" localtime timezone
```

A program that already runs keeps the zone it started with: restart the
machine to change all of them.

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
restic package and administrator privileges. Install restic with `ao restic`
if necessary. Initialize or connect to a trusted backup repository before
attempting to take snapshots. Use `doas rang backup init` with the repository
address as described in the help. A new repository key is displayed only
once and is also stored on the installed disk. **Keep a secure off-device
copy of that key before taking a snapshot.** Losing the disk and that key
means losing access to its backups, even if the repository survives.
Keep the repository address and access credentials separately. No snapshot
is taken automatically; run a backup explicitly and verify its result.

| Subcommand | What it does |
| --- | --- |
| `init` | Initialize or connect to a repository |
| `rules` | Show the configured inclusion, exclusion, machine-local and retention rules |
| `run` | Take a snapshot and apply the applicable retention rules |
| `list` | List available snapshots |
| `check` | Verify the repository |
| `restore` | Write a snapshot back (all included data unless explicit paths are supplied; machine-local exceptions below) |

The command's help describes repository arguments and the restore options.
Use the read-only `rang backup rules` to review what will actually be backed
up. The other subcommands require root: for example, `doas rang backup run`
takes a snapshot, `doas rang backup list` lists them, and
`doas rang backup check` checks the repository. Read the help for
`doas rang backup restore` before using it. A bare snapshot selection
restores the entire snapshot except the applicable machine-local rules;
specify individual paths for a limited restore.

A successful snapshot is not a tested restoration. Use disposable test data
and a separate test system to verify that important files can be restored.
A restore can overwrite data, and retention can remove older snapshots.

The default machine-local rules keep the disk mapping, machine identity,
`/etc/kernel/cmdline`, the machine's Secure Boot signing material and
persistent ISO-verifier trust state on an ordinary restore, including when
a parent directory is selected. Explicitly naming a machine-local file
overrides that protection. Custom rules or non-default state locations
may differ. The Claude credentials file is always excluded; inspect other
inclusion and exclusion rules. Do not treat a backup as a general migration
of a machine's identity.

### Personal secrets and backups

The vault stores personal secrets encrypted individually. By default the
backup snapshots contain both the vault (including its history) and its
decryption key: anyone with the backup repository key can read the stored
secrets. Protect the backup accordingly. Keep a separate encrypted copy of
the vault data, and an off-device copy of its key with its own passphrase:
`rang vault init <copy>` makes a new vault key and its copy,
`rang vault export <copy>` makes another protected key copy. The key copy
alone is not the vault data. Verify recovery with disposable data; a vault
repository without the key copy and its passphrase cannot recover secrets
after a disk loss.

`rang vault wifi-save` saves selected or existing NetworkManager network
credentials into the vault; `rang vault wifi-load` restores them through
NetworkManager. Loading can replace a passphrase already saved on this
machine; the previous value is not retained by that operation. Read the
help and review genuine approval prompts before moving credentials. Do not
print or share Wi-Fi passwords.

Treat backup repository credentials, encryption keys and recovery keys as
sensitive. Never include them in screenshots, support reports, issue
attachments or agent prompts. Do not rely on configuration history to
archive credentials.

### Synchronize repositories

`rang remote` can configure separate Git repositories for `system` (the
committed /etc history), `config` (explicit home files), and `vault`.
Use `rang remote status` to inspect the configured locations and consult
`rang remote --help` before setting, pushing or pulling one. Nothing is
sent until explicitly requested. System and config are **not encrypted
at the destination**: use private repositories controlled by you, and
review their history for confidential data before sending. The automatic
secret checks cannot recognize all secrets. A system push can send committed
files ordinarily readable only by root; before such a file is sent for the
first time, the command names it and asks for approval. A system pull only
displays what the remote has; a config pull may change local files and asks
first. Only allow trusted writers to the remote. Vault secret values remain
encrypted, but the repository reveals entry names, their number and change
history, which may themselves be sensitive (for example, Wi-Fi network names).
Keep the vault repository private and protect the separate key and passphrase.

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
The recipe version and channel in the **live image**'s `/etc/os-release`
are not proof that the release pipeline signed or approved that image;
these fields are not installed-system metadata.

A development build should be traced to its reviewed source commit and
build evidence. When the project publishes signed release artifacts, use
the documented verification process and obtain its trusted public
verification key through an independently established project source.
Do not accept a checksum or a public key bundled alongside an untrusted
image as the only basis of trust.

An installed system is updated package by package, from the repositories in
`/etc/apk/repositories`:

```sh
rang update check     # what is there; needs no root and changes nothing
rang update apply     # shows the list, asks, and does it
rang update status    # the last update, and whether one was cut off or a restart is due
```

`apply` downloads and verifies every package before it replaces the first one,
and records what changed as one commit of the `/etc` repository. If it was
interrupted, `rang update apply` again finishes it. (An `ao add` or `ao rm` that
was interrupted needs nothing: the next one finishes it first, and says so.) This is not an ISO slot
upgrade: nothing goes back to the older package set by itself. `rang rollback`
does it on request, for as long as the older packages are kept on the disk
(`rang generations` shows that). It is no replacement for a backup. Nothing updates the system by itself. The ISO and
repository signing flows are distinct; see
[Releasing the ISO](release.md) and [Signed package repository](apk-repository.md).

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
for privileged operations. A genuine broker approval appears on console 12
(Ctrl+Alt+F12) and shows the three verification words of this machine.
If the words are absent or wrong, type no password and do not approve.
Check the exact requested operation and deny unexpected requests. Keep
the words recorded during installation private. An ordinary terminal
`doas` password prompt does not have this verification mechanism.

The agent definition's declared capabilities and network needs are not a
guarantee of sandboxing. See [Agent definitions](agents.md).

Finally, [Telemetry policy](telemetry.md) describes the project's opt-in
reporting design and its implementation status. That policy is distinct
from the network activity of a third-party agent or application you choose
to run.
