# Getting started

This guide takes a development checkout of Rang OS to its first boot and
installation in a disposable virtual machine (VM). It assumes you have the
source repository on your build host.

Rang OS is still in development. Start in a VM with a virtual disk containing
nothing you need. A development build that boots successfully is not a tagged,
supported release. See [Versions and channels](versions.md).

## 1. Choose an image

The recipe targets x86-64 computers that boot with UEFI.

| Variant | Intended use | Kernel |
| --- | --- | --- |
| `core-vm` | First boot, VMs, and automated tests | `linux-virt` |
| `core-hw` | Hardware-oriented console system | `linux-lts` |
| `desktop` | Hardware-oriented live image with a Wayland desktop | `linux-lts` |

Choose `core-vm` for this guide. The hardware variants are tested against
virtual hardware; successful boot tests do not establish support for the
network cards, graphics, suspend behavior, or firmware of your laptop.

## 2. Build the live medium

For the repository's container-based build and VM helpers you need Docker, a
working connection to download dependencies, and access to `/dev/kvm` on the
build host. The build uses the package lock files in the repository.

Run these commands at the repository root:

```sh
TEST_IMAGE=0 ./build.sh all
```

The default variant produces its unified kernel image (UKI), bootable ISO,
and software bill of materials (SBOM) in `out/`. Their filenames use the
`PRODUCT_ID` in `recipe.conf`. The recipe's default variant determines this
directory; other variants build into `out/<variant>/`.

For example, build the desktop variant with:

```sh
VARIANT=desktop TEST_IMAGE=0 ./build.sh all
```

If a package is no longer available at the version or hash recorded in the
lock, the build stops. Do not change a lock just to bypass this failure:
lock changes are a separate, reviewed part of the build process.

To check reproducibility, repeat the build in verification mode with the same
variant and image mode:

```sh
TEST_IMAGE=0 ./build.sh verify
```

A successful run reports that the UKI is identical and gives its SHA-256.

### Development test images

Automated tests use a deliberately different image mode:

```sh
TEST_IMAGE=1 ./build.sh all
```

This mode permits passwordless serial root access for the test harness.
**Never publish or distribute these artifacts.** Do not install them as your
daily system. Build the normal image again from a clean checkout before
handing an image to anybody. The two image modes share output paths.

## 3. Boot in a virtual machine

For a quick boot smoke test of a default-variant development test image (see above):

```sh
( . ./recipe.conf; test/boot.sh "out/$PRODUCT_ID.efi" )
```

The helper runs QEMU with UEFI firmware and checks for the readiness signal.
For an interactive serial boot of the **development test image**, use:

```sh
./vm
```

Exit QEMU with Ctrl+A, then X. This helper boots the image without a separate
installation target. A successful serial boot does not mean the installer has
been run. On a normal image the serial line shows a login, but every account of the medium is locked; use the graphical console instead. Rebuild the normal image before the installation walkthrough.

To follow the graphical console wizard, create a fresh x86-64 VM in a
UEFI-capable hypervisor, attach the normal-mode ISO as the boot medium, and
attach a blank virtual disk as the installation target. Use UEFI with Secure Boot off **in this disposable VM only** for the unsigned live image; installed boot signing is separate. Enable network access for the guest (choose a virtio-net or Intel e1000 adapter for core-vm). Do not attach
host disks or disks containing data you want to retain. Use the VM's
screen and keyboard rather than its serial console for this walkthrough.

On the live medium, use the second console to inspect its image metadata:

```sh
cat /etc/os-release
```

The `VARIANT_ID`, `VERSION_ID`, and `CHANNEL` fields identify what was built.
A channel value alone does not make an untagged image a supported release.
These are live-image metadata, not installed-system metadata.

## 4. Install to the virtual disk

**Installation is destructive.** The selected disk is partitioned, encrypted,
and formatted. Verify the target by its device name and capacity, and read
the final plan before authorizing any write.

The wizard begins on the first virtual console. Before starting, it shows
the keyboard layout: type a different layout name if needed, try typing a few
characters, then press Enter to continue. This is important because later
password prompts do not echo what you type.

Use Tab to move, Enter to submit, Space to flip a switch, and `?` for help.
The seven steps are:

| Step | What you do |
| --- | --- |
| Network | Establish a connection. Wired networking is the most reliable starting point. |
| Disk | Select the blank virtual disk and type its device name exactly as requested. |
| Encryption | Enter and confirm the disk passphrase. |
| User | Choose the account name, password, hostname and time zone: type a city or a country. Without one the system is on UTC. |
| Agent | Continue: configure an agent after installation. |
| Local model | Continue: local-model setup is not offered by this wizard. |
| Install | Choose whether the installed system has the desktop, read the exact plan and authorize it only if the target is correct. |

The installer refuses a mismatch between the selected disk and the typed
name. It does not modify the target disk before the final confirmation.
Passphrases and account passwords are requested without echo and are not
passed on a command line.

Before restarting, record the displayed recovery key (for recovering access to the encrypted disk) and the three approval verification words (for recognizing genuine approval requests) privately, separate from the disk. Do not put them into a screenshot, log, repository, or agent prompt. They are shown only once.

When the VM is ready to boot its installed system, detach the installer ISO
or adjust the VM's boot order. Keep the live medium for
[recovery](recovery.md).

### Inspect the plan without installing

On the live medium's screen, the second console (Ctrl+Alt+F2) provides a
shell. The installer can print the proposed layout and firmware selection
without changing the disk. For example, **only if the disposable VM's
target really is `/dev/vda`**:

```sh
installer plan --disk /dev/vda
installer help
```

The plan is read-only. Device names depend on the hypervisor and disk
controller; do not use an example path as proof of which disk is safe.

## 5. First login

Boot the installed system, unlock the encrypted disk using the installation
passphrase. If the disk was opened using only the passphrase and the installed system permits automatic login, the first session starts without another password prompt: anyone who knows the disk passphrase can enter that account. Otherwise log in with your account password. The root account of the installed system is locked.

On a system without the desktop, the launcher on the console is the first surface after login.
Use Alt+Enter to open a shell; exit the shell to return to the launcher.
With the desktop, the first login opens the graphical session, with the launcher on the screen; Mod+Space or Mod+d opens it again. When it cannot start, for example without a graphics card that can show it, the login ends in the text session, with a line that says so.

The desktop is a choice of the installer, whichever image you started from. On a system that is
online, `ao add <product id>-desktop` adds it later; the product id is `PRODUCT_ID` in `recipe.conf`.
The next login is then the graphical session.

`ao rm <product id>-desktop` takes it away. It refuses while the desktop runs: log out first, and
type it on a text console (Ctrl+Alt+F2). Read its plan before you answer: it removes every package of
the desktop, also one that you had installed by its own name before. To keep one, name the others
instead.

In both kinds of session, this prints the keys:

```sh
rang keys
```

To see the agents known to the system:

```sh
rang agent list
```

Follow [Agent definitions](agents.md) to configure and start an agent.
No agent has to be running to use the shell or launcher.

## 6. Verify the installation as a developer

The repository also contains an automated installation test for the default
variant. In a separate development checkout or after the normal artifacts
have been set aside, build a test image and run:

```sh
TEST_IMAGE=1 ./build.sh all
test/installer.sh
```

The test creates and uses its own disposable sparse disk image under
`out/test/`. It exercises the installer, including its read-only plan and
the subsequent boot of the installed system. It uses generated test secrets.
This is a repository test, not a command to install the host system.

## If something goes wrong

- Build fails: read the first failing recipe, lock, or package diagnostic.
- The VM does not boot: verify that the VM uses UEFI firmware and the correct
  image; for the repository helpers, check Docker and KVM availability.
- The wizard cannot connect: check that the VM has a connected virtual wired
  adapter and network access.
- The selected disk is absent: verify that the VM has an additional blank
  disk, distinct from the boot medium.
- The system no longer boots after an installation or package change: use
  the [recovery guide](recovery.md). Do not reinstall before considering
  whether existing data can be recovered.
