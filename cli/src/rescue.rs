//! `os-rescue` (T04.14): the live-USB rescue path for a locked or corrupt installed root.
//!
//! A second name of the `rang` binary (`/usr/sbin/os-rescue` -> `/usr/bin/rang`), so that
//! the rescue path is on the live medium with no second Rust executable. It is the Rust half
//! of the offer the installer wizard makes before any erase/install step, and is also usable
//! from the live shell:
//!
//!   os-rescue list                     disks holding an installed root (`<PRODUCT_ID>-root`
//!                                      with a LUKS header), and whether ours is open
//!   os-rescue open <disk> [mnt] [--yes] unlock <disk>'s root, run fsck.ext4 (reusing
//!                                      `rang repair`'s checks), mount read-write at mnt
//!                                      (default /mnt) and leave it open for the session
//!   os-rescue close [mnt]              unmount mnt and close our mapping, and no other
//!
//! cryptsetup asks for the passphrase or recovery key itself, on the terminal; no secret
//! passes through here or on an argv. The disk is identified by its major:minor and held to
//! its `diskseq` (repair::Target), and the mapping is verified against that partition before
//! fsck, mount and close. Nothing here partitions, formats or erases anything.
use rangcli::backup::PRODUCT_ID;
use rangcli::pkg;
use rangcli::repair::{self, Target};
use std::fs::File;
use std::io::Write;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const NAME: &str = "os-rescue";
/// The mapping name is fixed so that `open` and `close` in the same live session recognise
/// each other; `repair` uses a name with the process id and is never disturbed by this.
const MAPPER: &str = "os-rescue";
const DEFAULT_MOUNT: &str = "/mnt";
const LUKS_MAGIC: &[u8; 6] = b"LUKS\xba\xbe";

const USAGE: &str = "\
usage: os-rescue list
       os-rescue open <disk> [mountpoint] [--yes]
       os-rescue close [mountpoint]
Live-USB rescue of an installed system (T04.14). `list` prints each disk holding a
<PRODUCT_ID>-root LUKS partition as `<disk> <partition> locked|open`. `open` asks for the
disk's passphrase or recovery key at cryptsetup's own prompt, checks the ext4 root with
fsck.ext4 and mounts it read-write (default /mnt), leaving it open for inspection and for
`rang backup --root <mountpoint> restore ...`. `--yes` agrees to a destructive fsck repair
without asking. `close` unmounts and closes the mapping this opened; no other disk or mapping
is touched. Run from the live medium only.
Exit status: 0 done, 1 not done, 2 usage error, 3 not root.
";

fn say(err: &mut dyn Write, text: &str) {
    let _ = writeln!(err, "os-rescue: {text}");
    let _ = err.flush();
}

/// Whether this device starts with a LUKS header.
fn is_luks(dev: &Path) -> bool {
    let mut magic = [0; 6];
    File::open(dev)
        .and_then(|f| f.read_exact_at(&mut magic, 0))
        .is_ok_and(|()| &magic == LUKS_MAGIC)
}

/// Whether our mapping holds this partition, by the names dm gives its holders.
fn held_by_ours(sys: &Path, part_no: &str) -> bool {
    let dir = sys.join("dev/block").join(part_no).join("holders");
    repair::names_in(&dir).iter().any(|h| repair::read(dir.join(h).join("dm/name")) == MAPPER)
}

/// The installed roots this live medium can see: `(disk, partition, state)`.
fn found(sys: &Path) -> Vec<(String, String, &'static str)> {
    let mut out = Vec::new();
    for disk in repair::names_in(sys.join("block")) {
        let dir = sys.join("block").join(&disk);
        for part in repair::roots_of(&dir) {
            if !is_luks(&Path::new("/dev").join(&part)) {
                continue;
            }
            let no = repair::read(dir.join(&part).join("dev"));
            let state = if !no.is_empty() && held_by_ours(sys, &no) { "open" } else { "locked" };
            out.push((format!("/dev/{disk}"), format!("/dev/{part}"), state));
        }
    }
    out
}

fn usage_error(err: &mut dyn Write, text: &str) -> u8 {
    say(err, text);
    say(err, "usage: os-rescue list | open <disk> [mountpoint] [--yes] | close [mountpoint]");
    2
}

fn not_root(err: &mut dyn Write) -> u8 {
    say(err, "only root can unlock a disk");
    3
}

fn from_disk(err: &mut dyn Write) -> u8 {
    say(err, "this system is running from its disk; start from the live medium instead");
    1
}

/// The partition of `<disk>` that is this product's LUKS root, by kernel number.
fn target_of(disk: &str) -> Result<Target, String> {
    let path = std::fs::canonicalize(disk).map_err(|e| format!("{disk}: {e}"))?;
    let (_, no) = repair::open_node(&path)?;
    let target = Target::find(Path::new("/sys"), &path, &no)?;
    if !is_luks(&Path::new("/dev").join(&target.part)) {
        return Err(format!("/dev/{} has no LUKS header; there is nothing to unlock there", target.part));
    }
    Ok(target)
}

/// Mounts `/dev/mapper/<MAPPER>` read-write at `mnt` and checks what /proc/mounts says.
fn mount(dev: &str, mnt: &str) -> Result<(), String> {
    if !Path::new(mnt).exists() {
        std::fs::create_dir_all(mnt).map_err(|e| format!("cannot create {mnt}: {e}"))?;
    }
    let status = Command::new("mount").args(["-o", "rw", dev, mnt]).stdin(Stdio::null()).status()
        .map_err(|e| format!("cannot run mount: {e}"))?;
    if !status.success() {
        return Err(format!("mount {dev} at {mnt} failed; the mapping is closed again"));
    }
    if !is_our_source(dev) || !mounted_at(mnt, dev) {
        let _ = Command::new("umount").arg(mnt).stdin(Stdio::null()).status();
        return Err(format!("{mnt} is not mounted from {dev}; it was unmounted again"));
    }
    Ok(())
}

fn is_our_source(src: &str) -> bool {
    if src == format!("/dev/mapper/{MAPPER}") {
        return true;
    }
    let Some(dm) = src.strip_prefix("/dev/dm-") else { return false; };
    repair::read(Path::new("/sys/block").join(format!("dm-{dm}")).join("dm/name")) == MAPPER
}

/// The mountpoints of our mapping in `/proc/mounts`.
fn mounts_of_ours() -> Vec<(String, String)> {
    std::fs::read_to_string("/proc/mounts").unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            let (src, dst) = (f.next()?, f.next()?);
            is_our_source(src).then(|| (src.to_string(), dst.to_string()))
        })
        .collect()
}

fn mounted_at(mnt: &str, dev: &str) -> bool {
    mounts_of_ours().iter().any(|(src, dst)| dst == mnt && is_our_source(src) && is_our_source(dev))
}

/// Unlock, check with fsck.ext4 and mount; keep the mapping open on success.
fn open(disk: &str, mnt: &str, yes: bool, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let target = match target_of(disk) {
        Ok(t) => t,
        Err(e) => return usage_error(err, &e),
    };
    let held: Vec<String> = target.holders().into_iter().map(|(name, _)| name).collect();
    if !held.is_empty() {
        return usage_error(err, &format!(
            "/dev/{} is already held by /dev/mapper/{}. Inspect the mounted root, or close it with: os-rescue close",
            target.part, held.join(", /dev/mapper/")
        ));
    }
    let dev = format!("/dev/mapper/{MAPPER}");
    repair::catch_signals();
    let opened = match repair::open_named(&target, MAPPER) {
        Ok(o) => o,
        Err(end) => {
            say(err, &end.1);
            return end.0;
        }
    };
    if repair::stopped() {
        drop(opened);
        say(err, "interrupted; run it again to go on");
        return 1;
    }
    let end = repair::Repair {
        disk,
        target: &target,
        name: MAPPER,
        dev: dev.clone(),
        yes,
        say: err,
    }.run();
    let (Ok(end) | Err(end)) = end;
    if end.0 != repair::CLEAN && end.0 != repair::REPAIRED {
        drop(opened);
        say(err, &end.1);
        say(err, "the disk was closed again; run `rang repair <disk>` to decide about the damage first");
        return 1;
    }
    if let Err(e) = target.check(MAPPER).and_then(|()| mount(&dev, mnt)) {
        drop(opened);
        say(err, &e);
        return 1;
    }
    opened.keep();
    let _ = writeln!(out, "os-rescue: /dev/{} opened, checked with fsck.ext4 ({}), mounted read-write at {}", target.part, end.word(), mnt);
    let _ = out.flush();
    0
}

/// Unmount `mnt` and close our mapping, and nothing else.
fn close(mnt: &str, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let mnt = std::fs::canonicalize(mnt).unwrap_or_else(|_| PathBuf::from(mnt));
    let mnt = mnt.to_string_lossy().into_owned();
    let ours = mounts_of_ours();
    let here: Vec<&(String, String)> = ours.iter().filter(|(_, dst)| dst == &mnt).collect();
    if here.is_empty() {
        return usage_error(err, &format!("{mnt} is not mounted from /dev/mapper/{MAPPER}"));
    }
    if here.len() != 1 {
        return usage_error(err, &format!("{mnt} is mounted more than once from /dev/mapper/{MAPPER}"));
    }
    let others: Vec<String> = ours.iter().filter(|(_, dst)| dst != &mnt).map(|(_, dst)| dst.clone()).collect();
    if !others.is_empty() {
        return usage_error(err, &format!(
            "/dev/mapper/{MAPPER} is also mounted at {}; unmount those first", others.join(", ")
        ));
    }
    let status = Command::new("umount").arg(&mnt).stdin(Stdio::null()).status()
        .map_err(|e| format!("cannot run umount: {e}"));
    match status {
        Ok(s) if s.success() => {}
        Ok(_) => return usage_error(err, &format!("umount {mnt} failed; the mapping was left open")),
        Err(e) => return usage_error(err, &e),
    }
    // Close only a mapping that holds this product's LUKS root.
    let mapping = found(Path::new("/sys")).into_iter().find(|(d, p, state)| {
        *state == "open" && target_of(d).is_ok_and(|t| format!("/dev/{}", t.part) == *p)
    });
    if mapping.is_some() {
        repair::close_mapping(MAPPER);
    }
    let _ = writeln!(out, "os-rescue: {mnt} unmounted and /dev/mapper/{MAPPER} closed");
    let _ = out.flush();
    0
}

fn split(args: &[String]) -> (Vec<String>, bool) {
    let mut words = Vec::new();
    let mut yes = false;
    for a in args {
        match a.as_str() {
            "--yes" | "-y" => yes = true,
            _ => words.push(a.clone()),
        }
    }
    (words, yes)
}

pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let (words, yes) = split(args);
    match words.first().map(|s| s.as_str()) {
        Some("--help") | Some("-h") | None => {
            let _ = write!(out, "{USAGE}");
            0
        }
        Some("list") => {
            if words.len() != 1 {
                return usage_error(err, "list: takes no argument");
            }
            for (disk, part, state) in found(Path::new("/sys")) {
                let _ = writeln!(out, "{disk} {part} {state}");
            }
            0
        }
        Some("open") => {
            if words.len() < 2 || words.len() > 3 {
                return usage_error(err, "open: usage: os-rescue open <disk> [mountpoint] [--yes]");
            }
            if repair::runs_from_disk(&repair::read("/proc/mounts")) {
                return from_disk(err);
            }
            if !pkg::is_root() {
                return not_root(err);
            }
            open(&words[1], words.get(2).map(|s| s.as_str()).unwrap_or(DEFAULT_MOUNT), yes, out, err)
        }
        Some("close") => {
            if words.len() > 2 {
                return usage_error(err, "close: usage: os-rescue close [mountpoint]");
            }
            if !pkg::is_root() {
                return not_root(err);
            }
            close(words.get(1).map(|s| s.as_str()).unwrap_or(DEFAULT_MOUNT), out, err)
        }
        Some(other) => usage_error(err, &format!("unknown command: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_lists_every_command_and_exit_status() {
        for word in ["list", "open", "close", "--yes", "0 done", "1 not done", "2 usage error", "3 not root"] {
            assert!(USAGE.contains(word), "{word}");
        }
        assert_eq!((NAME, MAPPER, DEFAULT_MOUNT), ("os-rescue", "os-rescue", "/mnt"));
    }

    #[test]
    fn flags_are_separated_from_words_and_yes_is_sticky() {
        let a = ["open".to_string(), "/dev/vda".to_string(), "--yes".to_string()];
        assert_eq!(split(&a), (vec!["open".to_string(), "/dev/vda".to_string()], true));
        let b = ["--yes".to_string(), "close".to_string(), "/mnt".to_string()];
        assert_eq!(split(&b), (vec!["close".to_string(), "/mnt".to_string()], true));
        let c = ["list".to_string()];
        assert_eq!(split(&c), (vec!["list".to_string()], false));
    }

    /// The LUKS magic is at byte 0 of a partition; a file of that size is enough to tell.
    #[test]
    fn luks_magic_is_exact() {
        let p = std::env::temp_dir().join(format!("os-rescue-magic-{}", std::process::id()));
        File::create(&p).unwrap().write_all(&[0u8; 4096]).unwrap();
        assert!(!is_luks(&p));
        let f = std::fs::OpenOptions::new().write(true).open(&p).unwrap();
        f.write_at(LUKS_MAGIC, 0).unwrap();
        assert!(is_luks(&p));
        let _ = std::fs::remove_file(&p);
    }
}
