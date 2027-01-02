# Recovering an installed system from the live medium

An installed Rang OS has one system on its disk. There is no second copy to fall back to
when a change to the package set goes wrong: the way back is the live medium the system was
installed from. This page covers two cases:

- the package list of the installed system, `/etc/apk/world`, names a package that cannot be
  installed, and every `apk` and `ao` command that changes packages stops with
  `ERROR: unable to select packages`: steps 1 to 9;
- the system says that the partition the machine starts from is damaged, or the machine does
  not start any more: steps 1 to 3, and then
  [The partition the machine starts from](#the-partition-the-machine-starts-from).

Both repairs are done from the live medium. There you are root, and it works also when the
installed system does not start. (Where that one starts, `doas <command>` runs a command as
root there, after the password of your account.)

What the procedure promises: your files under `/home` are not written by any step. What it
does not promise: the exact package set you had before. It gives back a package list that
`apk` accepts.

Not covered here: a disk that does not unlock. For a root filesystem that does not mount, or
that the system says is damaged, the first console of the live medium offers "unlock and
repair" when it finds an installed system: type `u` there to unlock it, check it with
`fsck.ext4` and mount it read-write at `/mnt` (the same can be done in the root shell with
`os-rescue open <disk>` and `os-rescue close`). Or type `rang repair` in the root shell of the
live medium: it lists the disks it can check and repair (`rang repair --help`).

You need the live medium and the passphrase of the disk. This page is on the live medium too, and
on the installed system: `rang repair --guide` shows it, without a network.

`test/recovery.sh` runs every command block of steps 1 to 9, as it is written here and in this
order, on an installed disk it has broken first; `test/esp-boot.sh` does the same with those of
the last part. A block added to this page without a test running it makes that test fail.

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
chroot /mnt git -C /etc diff HEAD -- apk/world
```

The first command lists what in `/etc` differs from its last commit; `git` is not on the live
medium, so the one of the installed system is used. A damaged package list shows as a line
that ends in `apk/world`:

```text
 M apk/world
```

The two columns before the name say where the change is: a letter in the second column is a
change in the file that was not staged; a letter in the first column is a staged change
(somebody ran `git add` on it); `MM` is both.

Any other line is another change in `/etc`. Those are not the business of this repair: no
step of this page touches them, staged or not, and step 7 lists them again as they are here.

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

The third command prints every difference between the package list on the disk and the one
of the last commit, staged or not: below its heading, a line that begins with `+` was added
since, a line that begins with `-` was removed.

## 6. Repair the package list

Use one of the two.

**Go back to the last commit.** `ao` commits the package list after every change it makes,
so the last commit holds the list as it was after the last `ao` command that worked:

<!-- recovery-step: repair-checkout -->
```sh
chroot /mnt git -C /etc checkout HEAD -- apk/world
```

This throws away every change to this one file since the last commit, staged or not: all the
lines the third command of step 5 printed, not only the damaged one. If you took the
snapshot of step 4, it holds the file as it was. It works whichever columns step 5 showed.

**Or remove the line by hand.** Only when step 5 showed the package list with nothing in the
first column (` M apk/world`): an edit of the file does not reach a staged change, and the
first repair is the one to use then. Delete from `/mnt/etc/apk/world` each line that `apk`
named in step 5, here the line `no-such-package`:

<!-- recovery-step: repair-edit -->
```sh
sed -i '/^no-such-package$/d' /mnt/etc/apk/world
```

This keeps every other change to the list.

Neither repair makes a commit, and neither touches anything in `/etc` but the package list.

## 7. Check again

Run the three commands of step 5 again.

`apk` must end with a line that begins with `OK:`.

After the first repair `git status` no longer lists `apk/world`, and the third command
prints nothing. After a hand edit `git status` may still list ` M apk/world`, and the third
command shows why: the list differs from the last commit in another line as well. That is
not an error: `ao` leaves such a line as it is.

Every other line that `git status` printed in step 5 is printed again, unchanged. Those
changes are still there, exactly as they were: this repair is not about them.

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

`ao` does not work while `/etc` holds a staged change (a letter in the first column in step
5), whatever file it is in, and says so: that is its own rule, with or without a damaged
package list. This page leaves such a change where it found it.

## The partition the machine starts from

The EFI system partition, `/boot/efi`, holds the boot loader and the boot images. The installed
system looks at it at every start. What a power cut usually leaves there it repairs by itself.
Other damage it only reports, because a repair can cut a boot image that works to nothing. That
is why the repair is done here, with a copy at hand.

First do steps 1, 2 and 3 of this page: the installed system is then under `/mnt`.

**Copy what can be read.**

<!-- recovery-step: esp-copy -->
```sh
esp=$(findfs "$(awk '$2 == "/boot/efi" { print $1 }' /mnt/etc/fstab)")
echo "$esp"
mkdir /mnt/root/esp
mount -t vfat -o ro "$esp" /mnt/boot/efi
cp -a /mnt/boot/efi/. /mnt/root/esp/
umount /mnt/boot/efi
sync
ls -l /mnt/root/esp/Alpine
```

The second command must print one partition, the first one of the disk of the installed system.
If `mount` fails, nothing can be copied, and this page does not help further. A file that `cp`
names with an error cannot be read any more: delete what there is of it under `/mnt/root/esp`.
If `cp` says that there is no space left, make room under `/mnt` and copy again. Do not go on
before `umount` has worked and the last command lists `linux-lts.efi`: without the copy the next
step can be the end of the only boot image.

**Repair the partition.**

<!-- recovery-step: esp-repair -->
```sh
fsck.vfat -p "$esp"
fsck.vfat -n "$esp"
```

The first command repairs without a question, and says what it does. The second one only looks: it
must print nothing but its version and one line with the number of files.

**Compare, and put back what the repair has cut.**

<!-- recovery-step: esp-compare -->
```sh
mount -t vfat "$esp" /mnt/boot/efi
diff -rq /mnt/root/esp /mnt/boot/efi
ls -lR /mnt/root/esp /mnt/boot/efi
```

`diff` names each file that is not the same in both places, and each that is in one only. Look up
its size in the two lists. If it is gone from the partition, or shorter there than in the copy,
the repair has cut it: put it back. If it has the same size, leave it as it is on the partition.
For the boot image, which is `Alpine/linux-lts.efi`:

<!-- recovery-step: esp-put-back -->
```sh
cp /mnt/root/esp/Alpine/linux-lts.efi /mnt/boot/efi/Alpine/linux-lts.efi
rm -f /mnt/boot/efi/FSCK*.REC
```

The second command removes the pieces without a name that the repair has collected. They can be as
large as a boot image, and the next step needs the room.

**Make the boot image again**, for the kernel that is installed:

<!-- recovery-step: esp-image -->
```sh
mount -t proc proc /mnt/proc
chroot /mnt /usr/libexec/os/boot-image --unchecked
umount /mnt/proc
umount /mnt/boot/efi
fsck.vfat -n "$esp"
```

Without `--unchecked` nothing is written to a partition that the installed system has not found in
order when it started. The option is right here, and only here: you have just seen `fsck.vfat -n`
find nothing. The second command must end with a line that says which kernel the image starts, and
the last one must find nothing, as before. Then do step 8.

When the machine starts from its disk again and says nothing about this partition any more, the
copy is not needed: it is `/root/esp` on the installed system, and can be removed the next time
you are here.
