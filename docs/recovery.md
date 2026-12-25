# Recovering an installed system from the live medium

An installed Rang OS has one system on its disk. There is no second copy to fall back to
when a change to the package set goes wrong: the way back is the live medium the system was
installed from. This page covers one case: the package list of the installed system,
`/etc/apk/world`, names a package that cannot be installed, and every `apk` and `ao` command
that changes packages stops with `ERROR: unable to select packages`.

The installed system gives its user no root shell (the one thing the account may run as root
is the root half of `ao`), so a file under `/etc` is repaired from the live medium, where you
are root.

What the procedure promises: your files under `/home` are not written by any step. What it
does not promise: the exact package set you had before. It gives back a package list that
`apk` accepts.

Not covered here: a disk that does not unlock, or a root filesystem that does not mount.

You need the live medium and the passphrase of the disk.

`test/recovery.sh` runs every command block of this page, as it is written here and in this
order, on an installed disk it has broken first. A block added to this page without the test
running it makes that test fail.

## 1. Start the machine from the live medium

Choose the live medium in the boot menu of the firmware. The commands below are typed in its
root shell.

## 2. Unlock the disk

<!-- recovery-step: unlock -->
```sh
part=$(blkid | sed -n 's/^\([^:]*\):.*TYPE="crypto_LUKS".*$/\1/p')
echo "$part"
cryptsetup open "$part" rescue
```

The second command must print one device: the encrypted partition of the installed system,
the second partition of its disk. `cryptsetup` then asks for the passphrase of the disk. If
more than one device is printed, another encrypted disk is attached: detach it and start
again.

## 3. Mount the installed system

<!-- recovery-step: mount -->
```sh
mount /dev/mapper/rescue /mnt
mount --bind /dev /mnt/dev
```

The installed system is now under `/mnt`, your files under `/mnt/home`. The second command
gives the programs of the installed system their device files: steps 5 and 6 run its `git`,
which does not start without them.

## 4. Take a backup first

If `rang backup` was set up on this machine, take a snapshot now, before anything is
changed:

<!-- recovery-step: backup -->
```sh
PATH=$PATH:/mnt/usr/bin
rang backup --root /mnt run
```

`rang backup` needs `restic`, which the live medium does not carry: the first line lets it
use the copy on the installed disk. The repository must be reachable from the live medium
under the location that `rang backup init` recorded on the installed system: for a directory
on another disk, mount that disk at the same place; for a remote repository, bring the
network up.

If `rang backup` was never set up on this machine, there is no repository to write to: go on
with the next step.

## 5. See what is wrong

<!-- recovery-step: check -->
```sh
chroot /mnt git -C /etc status --short
apk --root /mnt fix --simulate
```

The first command lists what in `/etc` differs from its last commit; `git` is not on the live
medium, so the one of the installed system is used. A damaged package list shows as:

```text
 M apk/world
```

The second command asks `apk` whether the installed packages satisfy the package list. It
changes nothing and needs no network. On a damaged list it names every line it cannot
satisfy:

```text
ERROR: unable to select packages:
  no-such-package (no such package):
    required by: world[no-such-package]
```

Lines that begin with `WARNING: opening from cache` may come before it: they only say that
no package index is stored on the disk, and this check does not need one.

## 6. Repair the package list

Use one of the two.

**Go back to the last commit.** `ao` commits the package list after every change it makes,
so the last commit holds the list as it was after the last `ao` command that worked:

<!-- recovery-step: repair-checkout -->
```sh
chroot /mnt git -C /etc checkout -- apk/world
```

**Or remove the line by hand.** Delete from `/mnt/etc/apk/world` each line that step 5
named, here the line `no-such-package`:

<!-- recovery-step: repair-edit -->
```sh
sed -i '/^no-such-package$/d' /mnt/etc/apk/world
```

Neither repair makes a commit, and neither touches a file outside `/mnt/etc/apk/world`.

## 7. Check again

Run the two commands of step 5 again. `apk` must end with a line that begins with `OK:`.
`git` prints nothing when the package list is the one of the last commit, which is always so
after the first repair. After a hand edit it may still print ` M apk/world`: the list then
differs from the last commit in another line as well. That is not an error: `ao` leaves such
a line as it is.

## 8. Unmount, lock and restart

<!-- recovery-step: close -->
```sh
umount /mnt/dev
umount /mnt
cryptsetup close rescue
```

<!-- recovery-step: reboot -->
```sh
reboot
```

Remove the live medium while the machine restarts.

## 9. On the installed system

Packages can be installed again:

<!-- recovery-step: after -->
```sh
ao htop
```
