//! F90 and F178: the boot image is made again when something in it changed without a new kernel. On the
//! disk of test/loader-upgrade.sh, after the parts of `loader`, one part for each start:
//!
//! - `image-follows`: microcode and cryptsetup, by ao, apply, update, rollback and an apk by hand; a
//!   package that is not in the image; no room, and the next operation; a machine whose image does
//!   not say what it was made from; another file system in the place of the ESP;
//! - `image-starts`: the machine starts with the last of these images, with Secure Boot on.
//!
//! What an image holds is read from the image, not from what was said.
use crate::loader::{ends, fill, is, other_version, rename, sh, world, CHECKED, HOOK};
use crate::machine::{root, run, Ended};
use crate::Report;

const IMAGE: &str = "/boot/efi/Alpine/linux-lts.efi";
const PRIV: &str = "/usr/libexec/os/ao-priv";
const MAKES: &str = "boot-image: making the boot image of kernel";
/// The id of the start in which the last part ran.
const BEFORE: &str = "/root/image.before";

/// The images on the ESP: their bytes and when they were written.
pub fn stamp() -> Result<String, String> {
    sh("cd /boot/efi/Alpine; stat -c '%n %Y' *; sha256sum *")
}

/// The image is signed by this machine, and holds the microcode of both vendors, as far as it is
/// installed, and then the cryptsetup that is installed.
fn holds_what_is_installed() -> Result<(), String> {
    sh(&format!(
        "t=$(mktemp -d /run/t-image.XXXXXX); trap 'rm -rf $t' EXIT; cd $t
sbverify --cert /etc/*/secrets/db.crt {IMAGE} > /dev/null
objcopy -O binary --only-section=.initrd {IMAGE} initrd
for u in /boot/intel-ucode.img /boot/amd-ucode.img; do [ ! -e $u ] || cat $u; done > ucode
size=$(stat -c %s ucode); head -c $size initrd | cmp - ucode
tail -c +$((size + 1)) initrd | gzip -dc | cpio -id usr/sbin/cryptsetup 2> /dev/null
cmp usr/sbin/cryptsetup $(command -v cryptsetup)"
    ))
    .map(drop)
}

/// It ended so, made the image once, and that one is right.
fn made_once(ran: &Ended, before: &str) -> Result<(), String> {
    ends(ran, 0, "the boot image was made again")?;
    let (times, now) = (ran.said.matches(MAKES).count(), stamp()?);
    if times != 1 || now == before {
        return Err(format!("made {times} times\n{before}\nnow:\n{now}\n{}", ran.told()));
    }
    holds_what_is_installed()
}

/// It ended so, and the images are the ones there were.
fn made_none(ran: &Ended, code: i32, words: &str, before: &str) -> Result<(), String> {
    let now = stamp()?;
    ends(ran, code, words).and_then(|()| if now == before { Ok(()) } else { Err(format!("{before}\nnow:\n{now}\n{}", ran.told())) })
}

/// The next operation has nothing to do about the image, and says nothing of it.
pub fn is_left_alone(argv: &[&str]) -> Result<(), String> {
    let before = stamp()?;
    let ran = run(argv)?;
    made_none(&ran, 0, "", &before).and_then(|()| if ran.said.contains("boot image") { Err(ran.told()) } else { Ok(()) })
}

fn installed(package: &str) -> Result<String, String> {
    let said = root(&["apk", "list", "-I", package])?;
    Ok(said.split(' ').next().unwrap_or_default().to_string())
}

fn head() -> Result<String, String> {
    Ok(root(&["git", "-C", "/etc", "rev-parse", "HEAD"])?.trim().to_string())
}

pub fn follows(report: &mut Report) -> Result<(), String> {
    let first = stamp()?;
    let ran = run(&["ao", "--yes", "amd-ucode"])?;
    is(report, "ao brings microcode, with the same kernel: one new image, signed, with the microcode in it (0)", made_once(&ran, &first));
    let ran = run(&["rang", "update", "status"])?;
    is(report, "rang update status asks for a restart", ends(&ran, 0, "restart: needed: the boot image was made again"));
    is(report, "a package that is not in the image makes none", is_left_alone(&["ao", "--yes", "figlet"]));

    let other = other_version("cryptsetup")?;
    let newest = installed("cryptsetup")?;
    world("cryptsetup", &format!("={other}"))?;
    let before = stamp()?;
    let room = fill()?;
    let ran = run(&["rang", "apply"])?;
    is(report, "another cryptsetup, and no room on the ESP: done and recorded, said with what to do, and the image is as it was (5)",
       made_none(&ran, 5, "rang apply makes the image again", &before).and_then(|()| ends(&ran, 5, "cannot write the image to /boot/efi")));
    let older = installed("cryptsetup")?;
    report.check(&format!("the package is another one now: {older}, was {newest}"), older != newest, "");
    drop(room);
    let ran = run(&["ao", "--yes", "mksh"])?;
    is(report, "with room again the next operation, of ao, makes it (0)", made_once(&ran, &before));
    is(report, "and then rang apply has nothing to do about it", is_left_alone(&["rang", "apply"]));
    let generation = head()?;

    world("cryptsetup", "")?;
    let before = stamp()?;
    let ran = run(&["rang", "update", "apply", "--yes"])?;
    is(report, "rang update apply brings the newer one: one new image, and a restart is needed (0)", made_once(&ran, &before).and_then(|()| ends(&ran, 0, "restart needed: the boot image was made again")));
    let before = stamp()?;
    let ran = run(&["rang", "rollback", &generation])?;
    is(report, "rang rollback to the other one: one new image (0)", made_once(&ran, &before));
    world("cryptsetup", "")?;
    let before = stamp()?;
    let ran = run(&["apk", "upgrade"])?;
    is(report, "an apk upgrade by hand: the hook of apk makes it, once (0)", made_once(&ran, &before));
    is(report, "and then rang apply has nothing to do about it", is_left_alone(&["rang", "apply"]));

    // An image as the installer made it before images said what they are made of; and no hook of apk.
    rename(HOOK)?;
    let program = "printf '#!/bin/sh\\n[ \"$1\" != boot-inputs ] && exec /usr/bin/ao-priv \"$@\"\\n'";
    sh(&format!("ln -s ao /usr/bin/ao-priv; rm {PRIV}; {program} > {PRIV}; chmod 755 {PRIV}; /usr/libexec/os/boot-image; ln -sf /usr/bin/ao {PRIV}; rm /usr/bin/ao-priv"))?;
    let before = stamp()?;
    let ran = run(&["ao", "--yes", "tree"])?;
    is(report, "a machine whose image does not say what it was made from: the first operation makes one that does (0)", made_once(&ran, &before));
    is(report, "and the second none", is_left_alone(&["ao", "--yes", "jq"]));

    rename(CHECKED)?;
    let before = stamp()?;
    let ran = run(&["ao", "--yes", "intel-ucode"])?;
    is(report, "other microcode, and an ESP that was not checked at this boot: the way out is to start again (5)", made_none(&ran, 5, "Start the machine again, which checks it; then rang apply makes the image", &before));
    let ran = run(&["ao", "rm", "--yes", "jq"])?;
    is(report, "the next operation is not held up by that, and says it (0)", made_none(&ran, 0, "Start the machine again", &before));
    rename([CHECKED[1], CHECKED[0]])?;

    sh("umount /boot/efi; mount -t tmpfs tmpfs /boot/efi")?;
    let (ran, by_hand) = (run(&["rang", "apply"])?, run(&["/usr/libexec/os/boot-image", "--unchecked"])?);
    let there = sh("ls -A /boot/efi")?;
    sh("umount /boot/efi; mount /boot/efi")?;
    is(report, "another file system in the place of the ESP: nothing is written there, and it is said (5)", ends(&ran, 5, "is not mounted at /boot/efi").and_then(|()| ends(&by_hand, 1, "is not mounted at /boot/efi")).and_then(|()| {
        if there.is_empty() && stamp()? == before { Ok(()) } else { Err(format!("there: {there}\n{before}\nnow:\n{}", stamp()?)) }
    }));
    let ran = run(&["rang", "apply"])?;
    is(report, "with the ESP back rang apply makes the image, with the microcode of both (0)", made_once(&ran, &before));
    sh(&format!("cat /proc/sys/kernel/random/boot_id > {BEFORE}; uname -r >> {BEFORE}; sync"))?;
    Ok(())
}

pub fn starts(report: &mut Report) -> Result<(), String> {
    let before = std::fs::read_to_string(BEFORE).map_err(|e| format!("{BEFORE}: {e}"))?;
    let now = sh("cat /proc/sys/kernel/random/boot_id; uname -r")?;
    let of = |s: &str| s.lines().map(str::to_string).collect::<Vec<_>>();
    let (was, is_now) = (of(&before), of(&now));
    report.check("the machine starts with the new image, which has the same kernel", was.len() == 2 && was[0] != is_now[0] && was[1] == is_now[1], &format!("{before}\n{now}"));
    is(report, "and it holds the microcode and the cryptsetup that are installed", holds_what_is_installed());
    let ran = run(&["rang", "update", "status"])?;
    is(report, "no restart is needed any more", ends(&ran, 0, "restart: not needed"));
    is(report, "and there is nothing to do about the image", is_left_alone(&["rang", "apply"]));
    Ok(())
}
