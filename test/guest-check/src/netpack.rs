//! The network pack of the medium (`/usr/libexec/os/net-pack`), on a live medium (test/net-medium.sh):
//!
//! - `net-pack` (F167): its last step fails. What it took it has to give back, and the kernel's
//!   firmware path is what test/net-pack-steps.sh, with a file in its place, cannot see: the kernel
//!   takes a write of no byte as no write at all;
//! - `net-pack-changed` (F169): one byte is changed deep in the pack, in a module. The pack is mounted,
//!   and what has that byte cannot be read and is not loaded;
//! - `net-pack-other` (F169): the medium has the label of another one. Nobody looks at it;
//! - `net-pack-copy <ISO> <pack> <copy> <first|deep|label>`, where the test was started: the copies of
//!   the medium for these, and for a pack that is changed in its first block.
use crate::machine::{root, run, Machine};
use crate::rebuild::read;
use crate::Report;
use std::path::{Path, PathBuf};

const PROGRAM: &str = "/usr/libexec/os/net-pack";
const READY: &str = "/run/net-pack/ready";
const MEDIUM: &str = "/run/net-pack/medium";
const PACK: &str = "/run/net-pack/fs";
const FIRMWARE: &str = "/run/net-pack/fs/firmware";
const PATH: &str = "/sys/module/firmware_class/parameters/path";

fn path() -> Result<String, String> {
    Ok(read(PATH)?.trim_end_matches('\n').to_string())
}

/// The device that is mounted at `place`, in the words of /proc/mounts.
fn device<'a>(mounts: &'a str, place: &str) -> Option<&'a str> {
    mounts.lines().find_map(|l| {
        let mut words = l.split(' ');
        let from = words.next()?;
        (words.next() == Some(place)).then_some(from)
    })
}

fn mounted(place: &str) -> Result<Option<String>, String> {
    Ok(device(&read("/proc/mounts")?, place).map(str::to_string))
}

/// The loop devices whose file is below `place`.
fn loops(place: &str) -> Result<Vec<String>, String> {
    let all = std::fs::read_dir("/sys/block").map_err(|e| format!("/sys/block: {e}"))?;
    let names = all.flatten().map(|e| e.file_name().to_string_lossy().into_owned());
    Ok(names.filter(|n| read(format!("/sys/block/{n}/loop/backing_file")).is_ok_and(|f| f.starts_with(place))).collect())
}

fn write(path: &str, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|e| format!("{path}: {e}"))
}

fn remove(path: &str) -> Result<(), String> {
    std::fs::remove_file(path).map_err(|e| format!("{path}: {e}"))
}

/// As it was before the boot found the medium, whose device is the result.
fn undo() -> Result<String, String> {
    let medium = mounted(MEDIUM)?.ok_or("the medium is not mounted")?;
    remove(READY)?;
    root(&["umount", PACK])?;
    root(&["veritysetup", "close", "net-pack"])?;
    for l in loops(MEDIUM)? {
        root(&["losetup", "-d", &format!("/dev/{l}")])?;
    }
    root(&["umount", MEDIUM])?;
    write(PATH, b"\0")?;
    Ok(medium)
}

pub fn after_a_failure(m: &Machine, report: &mut Report) -> Result<(), String> {
    if !m.until(40.0, || Path::new(READY).exists()) {
        return Err(format!("the boot did not mount the network pack:\n{}", read("/run/net-pack/log").unwrap_or_default()));
    }
    report.check("the boot mounts the network pack, and the kernel looks for firmware in it", path()? == FIRMWARE, &path()?);
    let options = read("/proc/mounts")?.lines().find(|l| l.contains(&format!(" {MEDIUM} "))).unwrap_or_default().to_string();
    report.check("no link on the medium is followed (F169)", options.split([' ', ',']).any(|o| o == "nosymfollow"), &options);
    let medium = undo()?;
    let name = medium.trim_start_matches("/dev/");
    report.check("before it, the kernel has no firmware path of its own", path()?.is_empty(), &path()?);

    // `ready` cannot be made: it is a link into a directory that is not there.
    std::os::unix::fs::symlink("/nowhere/ready", READY).map_err(|e| format!("{READY}: {e}"))?;
    let failed = run(&[PROGRAM, "--mount", name])?;
    let told = failed.told();
    report.check("net-pack whose last step fails ends with 1 and says which", failed.code == Some(1) && failed.said.contains("cannot make /run/net-pack/ready"), &told);
    let left = (mounted(PACK)?, mounted(MEDIUM)?, loops(MEDIUM)?);
    report.check("it leaves nothing mounted", left == (None, None, vec![]), &format!("{left:?}\n{told}"));
    report.check("the kernel looks for firmware where it did before, and not in the pack that is gone (F167)", path()?.is_empty(), &format!("{PATH}: {}", path()?));

    remove(READY)?;
    let again = run(&[PROGRAM, "--mount", name])?;
    let good = again.code == Some(0) && Path::new(READY).exists() && path()? == FIRMWARE;
    report.check("the next start of it mounts the pack", good, &format!("{}\n{PATH}: {}", again.told(), path()?));
    Ok(())
}

/// Every file below `dir`: those that can be read to their end, and those that cannot.
fn files(dir: &Path, whole: &mut Vec<PathBuf>, broken: &mut Vec<PathBuf>) -> Result<(), String> {
    for entry in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let path = entry.map_err(|e| format!("{}: {e}", dir.display()))?.path();
        let kind = path.symlink_metadata().map_err(|e| format!("{}: {e}", path.display()))?.file_type();
        if kind.is_dir() {
            files(&path, whole, broken)?;
        } else if kind.is_file() {
            let read = std::fs::File::open(&path).and_then(|mut f| std::io::copy(&mut f, &mut std::io::sink()));
            if read.is_ok() { whole.push(path) } else { broken.push(path) }
        }
    }
    Ok(())
}

pub fn changed(m: &Machine, report: &mut Report) -> Result<(), String> {
    let log = || read("/run/net-pack/log").unwrap_or_default();
    report.check("a pack with a byte changed deep in it is mounted: that byte was not read yet", m.until(40.0, || Path::new(READY).exists()), &log());
    let (mut whole, mut broken) = (vec![], vec![]);
    files(Path::new(PACK), &mut whole, &mut broken)?;
    let told = format!("{} files can be read, these cannot: {broken:?}", whole.len());
    println!("{told}");
    report.check("the files that have it cannot be read, and the others can", !broken.is_empty() && broken.len() * 10 < whole.len(), &told);
    let module = broken.iter().find(|p| p.extension().is_some_and(|e| e == "ko")).ok_or(format!("the byte is in no module: {told}"))?;
    let name = module.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let loaded = run(&["modprobe", &name])?;
    let there = Path::new("/sys/module").join(name.replace('-', "_")).exists();
    report.check(&format!("{name}, a module that has it, is not loaded (F169)"), loaded.code != Some(0) && !there, &loaded.told());
    Ok(())
}

/// The ISO with another label, or with one byte changed in its pack.
fn copy(mut iso: Vec<u8>, pack: &[u8], what: &str) -> Result<Vec<u8>, String> {
    // The first blocks of the pack, which is in the ISO once.
    let start = pack.get(..96).ok_or("the pack is too short")?;
    let mut places = iso.windows(start.len()).enumerate().filter(|(_, w)| *w == start).map(|(at, _)| at);
    let (Some(at), None) = (places.next(), places.next()) else { return Err("the pack is not in the ISO once".into()) };
    // The volume descriptor of ISO 9660: its name, and the label, filled up with blanks.
    const DESCRIPTOR: usize = 0x8000;
    match what {
        "first" => iso[at + 200] ^= 1,
        // Behind the firmware and the licences come the modules, and the hash tree comes last.
        "deep" => iso[at + pack.len() / 10 * 9] ^= 1,
        "label" if iso.get(DESCRIPTOR + 1..DESCRIPTOR + 6) == Some(b"CD001") => iso[DESCRIPTOR + 40..DESCRIPTOR + 72].copy_from_slice(format!("{:32}", "OTHER").as_bytes()),
        "label" => return Err("the image is not ISO 9660".into()),
        _ => return Err(format!("{what} is none of first, deep and label")),
    }
    Ok(iso)
}

pub fn write_copy(report: &mut Report, more: &[&str]) -> Result<(), String> {
    let [iso, pack, to, what] = more else { return Err("net-pack-copy wants an ISO, its pack, the copy and what is changed".into()) };
    let bytes = |p: &str| std::fs::read(p).map_err(|e| format!("{p}: {e}"));
    write(to, &copy(bytes(iso)?, &bytes(pack)?, what)?)?;
    report.check(&format!("a copy of the medium with this changed: {what}"), true, "");
    Ok(())
}

pub fn other(report: &mut Report) -> Result<(), String> {
    let seen = root(&["blkid"])?;
    let medium = seen.lines().find(|l| l.contains("TYPE=\"iso9660\"")).ok_or(format!("no ISO 9660 medium is here:\n{seen}"))?;
    root(&["udevadm", "settle", "--timeout=60"])?;
    // The program that udev starts makes this directory before it returns, whatever it finds.
    report.check("a medium with the label of another one is not looked at (F169)", !Path::new("/run/net-pack").exists() && mounted(MEDIUM)?.is_none(), medium);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_differs_in_one_byte_of_the_pack_or_in_the_label() {
        let pack: Vec<u8> = (0..1000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
        let mut iso = vec![0; 0x9000];
        iso[0x8001..0x8006].copy_from_slice(b"CD001");
        let at = iso.len();
        iso.extend(&pack);
        let differ = |what: &str| -> Vec<usize> {
            let c = copy(iso.clone(), &pack, what).unwrap();
            assert_eq!(c.len(), iso.len());
            (0..c.len()).filter(|i| c[*i] != iso[*i]).collect()
        };
        assert_eq!(differ("first"), [at + 200]);
        assert_eq!(differ("deep"), [at + 900]);
        assert_eq!(differ("label"), (0x8028..0x8048).collect::<Vec<_>>());
        assert!(copy(iso.clone(), &pack, "nothing").is_err());
        assert!(copy([iso.clone(), pack.clone()].concat(), &pack, "first").is_err(), "twice");
        assert!(copy(vec![0; 0x9000], &pack, "label").is_err());
    }

    #[test]
    fn files_are_read_to_their_end_and_links_are_not_followed() {
        let dir = std::env::temp_dir().join(format!("netpack-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("a/b")).unwrap();
        std::fs::write(dir.join("a/b/one"), "1").unwrap();
        std::fs::write(dir.join("two"), "2").unwrap();
        std::os::unix::fs::symlink("/nowhere", dir.join("link")).unwrap();
        let (mut whole, mut broken) = (vec![], vec![]);
        files(&dir, &mut whole, &mut broken).unwrap();
        whole.sort();
        assert_eq!((whole, broken), (vec![dir.join("a/b/one"), dir.join("two")], vec![]));
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(files(&dir, &mut vec![], &mut vec![]).is_err());
    }

    #[test]
    fn a_mount_is_found_by_its_whole_place() {
        let mounts = "none / tmpfs rw 0 0\n/dev/sr0 /run/net-pack/medium iso9660 ro 0 0\n/dev/mapper/net-pack /run/net-pack/fs squashfs ro 0 0\n";
        assert_eq!(device(mounts, MEDIUM), Some("/dev/sr0"));
        assert_eq!(device(mounts, PACK), Some("/dev/mapper/net-pack"));
        assert_eq!(device(mounts, "/run/net-pack"), None);
        assert_eq!(device("", PACK), None);
    }
}
