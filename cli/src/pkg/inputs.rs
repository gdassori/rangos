//! What the boot image is made of, and whether that is what is installed now (F90, D02.9).
//!
//! `boot-image` asks for it while it makes an image (`ao-priv boot-inputs`), and writes the answer
//! into the image itself, in `.osrel`: it is signed with it, and can be of no other image.
//!
//! There is no list of packages here. What goes into an initramfs is what `mkinitfs` takes, by its
//! configuration, its features and the libraries of what they name; so `mkinitfs` is asked, without
//! the modules of the kernel, which takes a fraction of a second. The answer has two halves:
//! - `made_with`, before `mkinitfs` begins: the programs and the configuration that make the image,
//!   the microcode and the stub. What changes after that makes the image old, never unnoticed;
//! - `content`, of the files that went into the initramfs. The firmware is what the modules in it
//!   name: their names are kept in `FIRMWARE`, because to ask the modules takes seconds.
//!
//! Not here: what is under `/lib/modules` and the kernel, which have the hook of `kernel-hooks`
//! and the version in the image; `/etc/kernel/cmdline`, whose first lines say what to do after an
//! edit; `/etc/os-release`, which only names the image.
use super::{on_disk, Command, Path, PathBuf, Scratch, Stdio};
use crate::sha256;
use std::os::unix::fs::PermissionsExt;

const MKINITFS: &str = "/sbin/mkinitfs";
const MADE_WITH: [&str; 7] = [
    "/etc/mkinitfs",
    MKINITFS,
    "/usr/bin/efi-mkuki",
    super::boot::PROGRAM,
    "/usr/lib/systemd/boot/efi/linuxx64.efi.stub",
    "/boot/intel-ucode.img",
    "/boot/amd-ucode.img",
];
/// The firmware that the modules in the last image name, one name on a line, there or not.
const FIRMWARE: &str = "/var/lib/boot-image/firmware";

/// One line for each file below `at`, by its name below `top`: where a link goes; or what it
/// holds, and whether it is a program. `skip`: the names of what is left out.
fn files(top: &Path, at: &Path, skip: &dyn Fn(&Path) -> bool, lines: &mut String) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("cannot read {}: {e}", at.display());
    let name = at.strip_prefix(top).unwrap_or(at);
    if skip(name) {
        return Ok(());
    }
    let meta = std::fs::symlink_metadata(at).map_err(failed)?;
    if meta.is_dir() {
        let mut inside = std::fs::read_dir(at).and_then(|d| d.map(|e| e.map(|e| e.path())).collect::<Result<Vec<PathBuf>, _>>()).map_err(failed)?;
        inside.sort();
        return inside.iter().try_for_each(|f| files(top, f, skip, lines));
    }
    let is = if meta.is_symlink() {
        format!("-> {:?}", std::fs::read_link(at).map_err(failed)?)
    } else {
        format!("{} {}", sha256::hex(&std::fs::read(at).map_err(failed)?), meta.permissions().mode() & 0o100)
    };
    *lines += &format!("{name:?} {is}\n");
    Ok(())
}

pub(super) fn made_with() -> Result<String, String> {
    let mut lines = String::new();
    for path in MADE_WITH {
        match std::fs::canonicalize(on_disk(path)) {
            Ok(at) => {
                lines += &format!("{path}\n");
                files(&at, &at, &|_| false, &mut lines)?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("cannot read {path}: {e}")),
        }
    }
    Ok(sha256::hex(lines.as_bytes()))
}

/// What an initramfs holds that was unpacked at `tree`, without the modules; with the firmware of
/// `names` that is below `root`, found as `mkinitfs` finds it.
fn content(tree: &Path, root: &Path, names: &str) -> Result<String, String> {
    let kernels = |name: &Path| ["lib/modules", "lib/firmware"].iter().any(|d| name.strip_prefix("usr").unwrap_or(name).starts_with(d));
    let mut lines = format!("{names}\n");
    files(tree, tree, &kernels, &mut lines)?;
    for name in names.lines() {
        let found = ["", ".zst", ".xz"].iter().map(|end| root.join("lib/firmware").join(format!("{name}{end}"))).find(|f| f.exists());
        if let Some(file) = found {
            lines += &format!("{name} {}\n", sha256::hex(&std::fs::read(&file).map_err(|e| format!("cannot read {}: {e}", file.display()))?));
        }
    }
    Ok(sha256::hex(lines.as_bytes()))
}

/// What the initramfs holds that `mkinitfs` has just made and left at `tree`.
pub(super) fn of_image(tree: &Path) -> Result<String, String> {
    let failed = |e: std::io::Error| format!("the firmware that the modules name is not known: {e}");
    let said = Command::new("find")
        .arg(tree.join("lib/modules/"))
        .args(["-name", "*.ko*", "-exec", "modinfo", "-F", "firmware", "--", "{}", "+"])
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .map_err(failed)?;
    if !said.status.success() {
        return Err("the firmware that the modules name is not known: modinfo failed".to_string());
    }
    let said = String::from_utf8_lossy(&said.stdout);
    let names = said.lines().filter(|l| !l.is_empty()).collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>().join("\n");
    let list = on_disk(FIRMWARE);
    list.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&list, &names)).map_err(|e| format!("cannot write {FIRMWARE}: {e}"))?;
    content(tree, tree, &names)
}

/// What `mkinitfs` would put into one now.
fn of_system() -> Result<String, String> {
    let names = std::fs::read_to_string(on_disk(FIRMWARE)).map_err(|e| format!("cannot read {FIRMWARE}: {e}"))?;
    let tree = Scratch::new()?;
    let made = Command::new(MKINITFS).args(["-n", "-l", "-k", "-t"]).arg(&tree.0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    if !made.is_ok_and(|s| s.success()) {
        return Err("mkinitfs failed".to_string());
    }
    content(&tree.0, Path::new("/"), &names)
}

/// Whether an image that says this was made of what is installed now. What cannot be told is a
/// no: then a new one is made, which says why if that is impossible. Without `mkinitfs` no image can be made.
pub(super) fn are(recorded: Option<&str>) -> bool {
    if !on_disk(MKINITFS).exists() {
        return true;
    }
    let Some((with, of)) = recorded.and_then(|r| r.split_once(' ')) else { return false };
    made_with().is_ok_and(|now| now == with) && of_system().is_ok_and(|now| now == of)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    /// A change of one file, by its path, in a directory of this test.
    type Change = (&'static str, fn(&Path));

    fn put(at: &Path, bytes: &str) {
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, bytes).unwrap();
    }

    fn mode(at: &Path, mode: u32) {
        std::fs::set_permissions(at, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    /// Each change alone gives another answer, and the same files give the same one again.
    fn tells(dir: &Path, changes: &[Change], answer: &dyn Fn() -> String) {
        let first = answer();
        for (path, change) in changes {
            let (at, kept) = (dir.join(path), dir.with_extension("kept"));
            let _ = std::fs::rename(&at, &kept);
            if kept.is_symlink() {
                symlink(std::fs::read_link(&kept).unwrap(), &at).unwrap();
            } else if kept.exists() {
                std::fs::copy(&kept, &at).unwrap();
            }
            change(&at);
            assert_ne!(answer(), first, "{path}");
            let _ = std::fs::remove_file(&at);
            let _ = std::fs::rename(&kept, &at);
            assert_eq!(answer(), first, "{path}: as it was");
        }
    }

    #[test]
    fn a_change_of_anything_in_the_initramfs_is_seen() {
        let dir = Scratch::new().unwrap();
        let (tree, root) = (dir.0.join("tree"), dir.0.join("root"));
        put(&tree.join("usr/sbin/cryptsetup"), "1");
        mode(&tree.join("usr/sbin/cryptsetup"), 0o755);
        put(&tree.join("init"), "init");
        put(&tree.join("usr/lib/modules/1-lts/x.ko"), "of the kernel");
        symlink("usr/lib", tree.join("lib")).unwrap();
        put(&root.join("lib/firmware/a/there.bin"), "fw");
        let names = "a/new.bin\na/packed.bin\na/there.bin";
        let changes: [Change; 8] = [
            ("tree/usr/sbin/cryptsetup", |f| std::fs::write(f, "2").unwrap()),
            ("tree/usr/sbin/cryptsetup", |f| mode(f, 0o644)),
            ("tree/init", |f| std::fs::remove_file(f).unwrap()),
            ("tree/usr/lib/libnew.so", |f| put(f, "")),
            ("tree/lib", |f| { std::fs::remove_file(f).unwrap(); symlink("usr/lib64", f).unwrap() }),
            ("root/lib/firmware/a/there.bin", |f| std::fs::write(f, "other").unwrap()),
            ("root/lib/firmware/a/new.bin", |f| put(f, "")),
            ("root/lib/firmware/a/packed.bin.zst", |f| put(f, "")),
        ];
        let answer = || content(&tree, &root, names).unwrap();
        tells(&dir.0, &changes, &answer);
        let first = answer();
        put(&root.join("lib/firmware/a/wifi.bin"), "named by no module of it");
        put(&tree.join("usr/lib/modules/1-lts/x.ko"), "the hook of the kernel sees that");
        // The mask of whoever runs mkinitfs is in the modes of what it copies.
        mode(&tree.join("init"), 0o600);
        assert_eq!(answer(), first);
        assert_ne!(content(&tree, &root, "a/there.bin").unwrap(), first);
        // In the tree of an image the firmware is beside the rest.
        put(&tree.join("usr/lib/firmware/a/there.bin"), "fw");
        assert_eq!(content(&tree, &tree, names).unwrap(), first);
    }

    #[test]
    fn a_change_of_what_makes_it_is_seen() {
        let dir = Scratch::new().unwrap();
        crate::pkg::TEST_ROOT.with(|r| *r.borrow_mut() = Some(dir.0.clone()));
        assert!(are(None), "without mkinitfs no image can be made");
        for path in MADE_WITH.iter().skip(1).filter(|p| !p.contains("amd")) {
            put(&on_disk(path), path);
        }
        put(&on_disk("/etc/mkinitfs/features.d/kms.modules"), "kms");
        let changes: [Change; 5] = [
            ("boot/amd-ucode.img", |f| put(f, "new")),
            ("boot/intel-ucode.img", |f| std::fs::write(f, "new").unwrap()),
            ("boot/intel-ucode.img", |f| std::fs::remove_file(f).unwrap()),
            ("etc/mkinitfs/features.d/kms.modules", |f| std::fs::write(f, "other").unwrap()),
            ("sbin/mkinitfs", |f| std::fs::write(f, "other").unwrap()),
        ];
        tells(&dir.0, &changes, &|| made_with().unwrap());
        for old in [None, Some(""), Some("one"), Some("one two")] {
            assert!(!are(old), "{old:?}");
        }
        crate::pkg::TEST_ROOT.with(|r| *r.borrow_mut() = None);
    }
}
