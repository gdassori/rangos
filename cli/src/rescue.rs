//! `os-rescue` (T04.14): the live-USB rescue path for a locked or corrupt installed root.
//!
//! A second name of the `rang` binary (`/usr/sbin/os-rescue` -> `/usr/bin/rang`), so that
//! the rescue path is on the live medium with no second Rust executable. It is the Rust half
//! of the offer the installer wizard makes before any erase/install step, and is also usable
//! from the live shell:
//!
//!   os-rescue list                     disks holding an installed root (`<PRODUCT_ID>-root`
//!                                      with a LUKS header), and whether ours is open
//!   os-rescue offer                    the rescue offer policy: none, single <disk> <part>,
//!                                      open <disk> <part>, or ambiguous <n> (rescue is not
//!                                      offered when several are attached, never an abort)
//!   os-rescue open <disk> [mnt] [--yes] unlock <disk>'s root, run fsck.ext4 (reusing
//!                                      `rang repair`'s checks), mount read-write at mnt
//!                                      (default /mnt) and leave it open for the session
//!   os-rescue close [mnt]              unmount mnt and close our mapping, and no other;
//!                                      fails with an actionable message if either remains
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
       os-rescue offer
       os-rescue open <disk> [mountpoint] [--yes]
       os-rescue close [mountpoint]
Live-USB rescue of an installed system (T04.14). `list` prints each disk holding a
<PRODUCT_ID>-root LUKS partition as `<disk> <partition> locked|open`. `offer` prints the
rescue offer policy: none, single <disk> <part>, open <disk> <part>, or ambiguous <n>;
ambiguity only disables rescue, it never stops the installer. `open` asks for the disk's
passphrase or recovery key at cryptsetup's own prompt, checks the ext4 root with fsck.ext4
and mounts it read-write (default /mnt), leaving it open for inspection and for
`rang backup --root <mountpoint> restore ...`. `--yes` agrees to a destructive fsck repair
without asking. `close` unmounts and closes the mapping this opened; no other disk or
mapping is touched. It is state-aware and retryable: if an earlier close unmounted but
could not close the mapping, running it again closes the mapping, and every error names
only the step that is still left. Run from the live medium only.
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

/// The factual error of a failed mount: says nothing about cleanup, which is checked later.
fn mount_failure(dev: &str, mnt: &str) -> String {
    format!("mount {dev} at {mnt} failed")
}

/// Mounts `/dev/mapper/<MAPPER>` read-write at `mnt` and verifies what /proc/mounts says.
/// Reports only the failure that actually happened; cleanup is left to the checked
/// `abort` path so it never claims a mapping was closed or a mount was removed early.
fn mount(dev: &str, mnt: &str) -> Result<(), String> {
    if !Path::new(mnt).exists() {
        std::fs::create_dir_all(mnt).map_err(|e| format!("cannot create {mnt}: {e}"))?;
    }
    let status = Command::new("mount").args(["-o", "rw", dev, mnt]).stdin(Stdio::null()).status()
        .map_err(|e| format!("cannot run mount: {e}"))?;
    if !status.success() {
        return Err(mount_failure(dev, mnt));
    }
    if !is_our_source_checked(dev)? || !mounted_at(mnt, dev)? {
        return Err(format!("{mnt} was not observed as mounted from {dev}; its cleanup will be checked"));
    }
    Ok(())
}

/// Whether a mount source names our mapping; an unreadable dm name is an observation
/// failure, never a "not ours" answer.
fn is_our_source_checked(src: &str) -> Result<bool, String> {
    if src == format!("/dev/mapper/{MAPPER}") {
        return Ok(true);
    }
    let Some(dm) = src.strip_prefix("/dev/dm-") else { return Ok(false); };
    let path = Path::new("/sys/block").join(format!("dm-{dm}")).join("dm/name");
    std::fs::read_to_string(&path)
        .map(|name| name.trim() == MAPPER)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))
}

/// Indices of mounts of our mapping at `mnt`, and other mountpoints of that mapping.
fn ours_in(mounts: &[(String, String)], mnt: &str) -> Result<(Vec<usize>, Vec<String>), String> {
    let mut here = Vec::new();
    let mut others = Vec::new();
    for (i, (src, dst)) in mounts.iter().enumerate() {
        if is_our_source_checked(src)? {
            if dst == mnt {
                here.push(i);
            } else {
                others.push(dst.clone());
            }
        }
    }
    Ok((here, others))
}

/// The mountpoints of our mapping in `/proc/mounts`, or why they could not be observed.
fn read_mounts() -> Result<Vec<(String, String)>, String> {
    let text = std::fs::read_to_string("/proc/mounts")
        .map_err(|e| format!("cannot read /proc/mounts: {e}"))?;
    let mut ours = Vec::new();
    for line in text.lines() {
        let mut f = line.split_whitespace();
        let (Some(src), Some(dst)) = (f.next(), f.next()) else { continue; };
        if is_our_source_checked(src)? {
            ours.push((src.to_string(), dst.to_string()));
        }
    }
    Ok(ours)
}

fn mounted_at(mnt: &str, dev: &str) -> Result<bool, String> {
    let ours = read_mounts()?;
    let (here, _) = ours_in(&ours, mnt)?;
    Ok(!here.is_empty() && is_our_source_checked(dev)?)
}

/// Whether our mapping holds this product's LUKS root, with every /sys read checked.
/// A failed or unavailable read is an observation failure, never "no mapping".
fn mapping_on_root() -> Result<bool, String> {
    let sys = Path::new("/sys");
    for dir in ["block", "dev/block"] {
        std::fs::read_dir(sys.join(dir))
            .map_err(|e| format!("cannot read {}: {e}", sys.join(dir).display()))?;
    }
    for entry in std::fs::read_dir(sys.join("block")).map_err(|e| format!("cannot read /sys/block: {e}"))? {
        let disk = entry.map_err(|e| e.to_string())?.file_name().to_string_lossy().into_owned();
        let dir = sys.join("block").join(&disk);
        for part in roots_of_checked(&dir)? {
            let dev = dir.join(&part).join("dev");
            let no = std::fs::read_to_string(&dev)
                .map_err(|e| format!("cannot read {}: {e}", dev.display()))?
                .trim().to_string();
            if !no.is_empty() && held_by_ours_checked(sys, &no)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn roots_of_checked(dir: &Path) -> Result<Vec<String>, String> {
    let want = format!("PARTNAME={PRODUCT_ID}-root");
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))? {
        let name = entry.map_err(|e| e.to_string())?.file_name().to_string_lossy().into_owned();
        let part = dir.join(&name);
        if !part.join("partition").exists() {
            continue;
        }
        let uevent = part.join("uevent");
        let text = std::fs::read_to_string(&uevent)
            .map_err(|e| format!("cannot read {}: {e}", uevent.display()))?;
        if text.lines().any(|l| l == want) {
            out.push(name);
        }
    }
    out.sort();
    Ok(out)
}

fn held_by_ours_checked(sys: &Path, part_no: &str) -> Result<bool, String> {
    let dir = sys.join("dev/block").join(part_no).join("holders");
    for entry in std::fs::read_dir(&dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path().join("dm/name");
        let name = std::fs::read_to_string(&path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        if name.trim() == MAPPER {
            return Ok(true);
        }
    }
    Ok(false)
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
    let mut opened = match repair::open_named(&target, MAPPER) {
        Ok(o) => o,
        Err(end) => {
            say(err, &end.1);
            return end.0;
        }
    };
    if repair::stopped() {
        return abort(&mut opened, mnt, "interrupted; run it again to go on", err);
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
        return abort(&mut opened, mnt, &end.1, err);
    }
    if let Err(e) = target.check(MAPPER).and_then(|()| mount(&dev, mnt)) {
        return abort(&mut opened, mnt, &e, err);
    }
    opened.keep();
    let _ = writeln!(out, "os-rescue: /dev/{} opened, checked with fsck.ext4 ({}), mounted read-write at {}", target.part, end.word(), mnt);
    let _ = out.flush();
    0
}

/// What the wizard may offer, decided entirely in Rust from the discovered roots.
#[derive(Debug, PartialEq)]
pub enum Offer {
    None,
    Single { disk: String, part: String },
    Open { disk: String, part: String },
    Ambiguous(usize),
}

/// Ambiguity disables rescue selection; it never stops the ordinary installer.
pub fn policy(items: &[(String, String, &'static str)]) -> Offer {
    match items {
        [] => Offer::None,
        [(disk, part, "open")] => Offer::Open { disk: disk.clone(), part: part.clone() },
        [(disk, part, _)] => Offer::Single { disk: disk.clone(), part: part.clone() },
        many => Offer::Ambiguous(many.len()),
    }
}

/// State-aware cleanup of our mount and mapping. Only the steps that the observed state
/// still needs are attempted, and the outcome (or the error's retry command) names only
/// steps that are actually left. Steps are injected so every transition is unit-testable:
/// busy mount, umount failure, unmounted-but-not-closed, failed close, and retry.
fn release<U, C, AM, AP>(
    mnt: &str,
    mounts: Result<Vec<(String, String)>, String>,
    mapping_found: Result<bool, String>,
    umount: U,
    close: C,
    after_mounts: AM,
    after_mapping: AP,
) -> Result<String, String>
where
    U: FnOnce(&str) -> bool,
    C: FnOnce() -> bool,
    AM: FnOnce() -> Result<Vec<(String, String)>, String>,
    AP: FnOnce() -> Result<bool, String>,
{
    let retry_close = format!("cryptsetup close {MAPPER}");
    let retry_both = format!("umount {mnt} && {retry_close}");
    let closed = format!("closed /dev/mapper/{MAPPER}");
    // An unreadable /proc/mounts or /sys is unknown, never "nothing mounted and no mapping".
    let mounts = mounts.map_err(|e| format!("cannot observe mount state ({e}); nothing was released; retry: os-rescue close {mnt}"))?;
    let mapping_found = mapping_found.map_err(|e| format!("cannot observe mapping state ({e}); nothing was released; retry: os-rescue close {mnt}"))?;
    let (here, others) = ours_in(&mounts, mnt)
        .map_err(|e| format!("cannot observe mount state ({e}); nothing was released; retry: os-rescue close {mnt}"))?;

    if here.is_empty() {
        if !others.is_empty() {
            return Err(format!("/dev/mapper/{MAPPER} is still mounted at {}; unmount those first", others.join(", ")));
        }
        // The "unmounted but not closed" state: a prior close may have unmounted and then
        // failed to close the mapping. Retrying os-rescue close must still finish the job.
        if !mapping_found {
            return Ok(format!("already released: nothing mounted at {mnt} and no /dev/mapper/{MAPPER} mapping"));
        }
        let closed_ok = close();
        let still_open = after_mapping().map_err(|e| format!("cannot confirm mapping closure ({e}); retry: {retry_close}"))?;
        return if !closed_ok || still_open {
            Err(format!("{retry_close} failed; /dev/mapper/{MAPPER} is still open. Retry: {retry_close}"))
        } else {
            Ok(format!("{closed} ({mnt} was already unmounted)"))
        };
    }
    if here.len() != 1 {
        return Err(format!("{mnt} is mounted more than once from /dev/mapper/{MAPPER}; nothing was closed"));
    }
    if !others.is_empty() {
        return Err(format!("/dev/mapper/{MAPPER} is also mounted at {}; unmount those first", others.join(", ")));
    }
    if !mapping_found {
        return Err(format!("no /dev/mapper/{MAPPER} mapping of an installed root was found; {mnt} was left alone"));
    }
    if !umount(mnt) {
        return Err(format!("umount {mnt} failed; {mnt} is still mounted and /dev/mapper/{MAPPER} is still open. Retry: {retry_both}"));
    }
    let left = after_mounts().map_err(|e| format!("cannot confirm mount removal ({e}); retry: {retry_both}"))?;
    let (left_here, left_others) = ours_in(&left, mnt)
        .map_err(|e| format!("cannot confirm mount removal ({e}); retry: {retry_both}"))?;
    if !left_here.is_empty() || !left_others.is_empty() {
        return Err(format!("{mnt} (or another mount of /dev/mapper/{MAPPER}) is still in /proc/mounts. Retry: {retry_both}"));
    }
    // The mount is gone now: the retry command for what remains must not assume it is there.
    let closed_ok = close();
    let still_open = after_mapping().map_err(|e| format!("cannot confirm mapping closure ({e}); retry: {retry_close}"))?;
    if !closed_ok || still_open {
        return Err(format!("{retry_close} failed; /dev/mapper/{MAPPER} is still open. Retry: {retry_close}"));
    }
    Ok(format!("unmounted {mnt} and {closed}"))
}

/// The lines `abort` reports: the factual failure that happened, then the verified cleanup
/// outcome. Kept pure so the mount-failure wording is regression-tested without real devices.
fn failure_report(why: &str, cleanup: Result<String, String>) -> Vec<String> {
    let mut lines = vec![why.to_string()];
    lines.push(match cleanup {
        Ok(summary) => format!("cleanup: {summary}"),
        Err(why) => format!("cleanup did not finish: {why}"),
    });
    lines
}

/// Checked cleanup after a failed open, fsck or mount. Reports only what was observed;
/// never says the disk was closed unless the release helper saw the mapping go away.
fn abort(opened: &mut repair::Opened, mnt: &str, why: &str, err: &mut dyn Write) -> u8 {
    let result = release(
        mnt,
        read_mounts(),
        mapping_on_root(),
        |m| Command::new("umount").arg(m).stdin(Stdio::null()).status().is_ok_and(|s| s.success()),
        || opened.close().is_ok(),
        read_mounts,
        mapping_on_root,
    );
    opened.disarm();
    for line in failure_report(why, result) {
        say(err, &line);
    }
    1
}

/// Unmount `mnt` and close our mapping, and nothing else; only reports success when both
/// the mount and the mapping were actually observed gone (or already were).
fn close(mnt: &str, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let mnt = std::fs::canonicalize(mnt).unwrap_or_else(|_| PathBuf::from(mnt));
    let mnt = mnt.to_string_lossy().into_owned();
    let result = release(
        &mnt,
        read_mounts(),
        mapping_on_root(),
        |m| Command::new("umount").arg(m).stdin(Stdio::null()).status().is_ok_and(|s| s.success()),
        || repair::close_mapping(MAPPER).is_ok(),
        read_mounts,
        mapping_on_root,
    );
    match result {
        Ok(summary) => {
            let _ = writeln!(out, "os-rescue: {summary}");
            let _ = out.flush();
            0
        }
        Err(why) => {
            say(err, &why);
            1
        }
    }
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
        Some("offer") => {
            if words.len() != 1 {
                return usage_error(err, "offer: takes no argument");
            }
            let line = match policy(&found(Path::new("/sys"))) {
                Offer::None => "none".to_string(),
                Offer::Single { disk, part } => format!("single {disk} {part}"),
                Offer::Open { disk, part } => format!("open {disk} {part}"),
                Offer::Ambiguous(n) => format!("ambiguous {n}"),
            };
            let _ = writeln!(out, "{line}");
            let _ = out.flush();
            0
        }
        Some("open") => {
            if words.len() < 2 || words.len() > 3 {
                return usage_error(err, "open: usage: os-rescue open <disk> [mountpoint] [--yes]");
            }
            match std::fs::read_to_string("/proc/mounts") {
                Ok(mounts) if repair::runs_from_disk(&mounts) => return from_disk(err),
                Ok(_) => {}
                Err(e) => {
                    say(err, &format!("cannot read /proc/mounts: {e}; cannot tell whether this is the live medium, so nothing was opened"));
                    return 1;
                }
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
        for word in ["offer", "single <disk> <part>", "ambiguous <n>"] {
            assert!(USAGE.contains(word), "{word}");
        }
        assert_eq!((NAME, MAPPER, DEFAULT_MOUNT), ("os-rescue", "os-rescue", "/mnt"));
    }

    #[test]
    fn ambiguity_only_disables_rescue_and_never_blocks_the_installer() {
        use Offer::*;
        assert_eq!(policy(&[]), None);
        assert_eq!(
            policy(&[("/dev/vda".into(), "/dev/vda2".into(), "locked")]),
            Single { disk: "/dev/vda".into(), part: "/dev/vda2".into() }
        );
        assert_eq!(
            policy(&[("/dev/vda".into(), "/dev/vda2".into(), "open")]),
            Open { disk: "/dev/vda".into(), part: "/dev/vda2".into() }
        );
        assert_eq!(
            policy(&[
                ("/dev/vda".into(), "/dev/vda2".into(), "locked"),
                ("/dev/vdb".into(), "/dev/vdb2".into(), "locked"),
            ]),
            Ambiguous(2)
        );
        assert_eq!(
            policy(&[
                ("/dev/vda".into(), "/dev/vda2".into(), "locked"),
                ("/dev/vdb".into(), "/dev/vdb2".into(), "locked"),
                ("/dev/vdc".into(), "/dev/vdc2".into(), "open"),
            ]),
            Ambiguous(3)
        );
    }

    #[test]
    fn close_checks_every_step_and_reports_what_remains() {
        let m = |dst: &str| (format!("/dev/mapper/{MAPPER}"), dst.to_string());
        let mounts = vec![m("/mnt")];
        assert_eq!(
            release("/mnt", Ok(mounts.clone()), Ok(true), |_| true, || true, || Ok(vec![]), || Ok(false)),
            Ok("unmounted /mnt and closed /dev/mapper/os-rescue".into())
        );
        // Already released: nothing to do, and nothing is attempted.
        assert_eq!(
            release("/mnt", Ok(vec![]), Ok(false), |_| panic!("no umount"), || panic!("no close"), || Ok(vec![]), || Ok(false))
                .unwrap(),
            "already released: nothing mounted at /mnt and no /dev/mapper/os-rescue mapping"
        );
        // No matching mapping for a mount: never touch someone else's mount.
        assert!(release("/mnt", Ok(mounts.clone()), Ok(false), |_| true, || true, || Ok(vec![]), || Ok(false))
            .unwrap_err().contains("no /dev/mapper/os-rescue mapping"));
        assert!(release("/mnt", Ok(vec![m("/mnt"), m("/mnt")]), Ok(true), |_| true, || true, || Ok(vec![]), || Ok(false))
            .unwrap_err().contains("more than once"));
        assert!(release("/mnt", Ok(vec![m("/mnt"), m("/other")]), Ok(true), |_| true, || true, || Ok(vec![]), || Ok(false))
            .unwrap_err().contains("/other"));
        assert!(release("/mnt", Ok(mounts.clone()), Ok(true), |_| false, || true, || Ok(mounts.clone()), || Ok(true))
            .unwrap_err().contains("umount /mnt failed"));
        assert!(release("/mnt", Ok(mounts.clone()), Ok(true), |_| true, || true, || Ok(mounts.clone()), || Ok(true))
            .unwrap_err().contains("still in /proc/mounts"));
        // After umount succeeded, the retry must not assume the mount is still there.
        for e in [
            release("/mnt", Ok(mounts.clone()), Ok(true), |_| true, || false, || Ok(vec![]), || Ok(true)).unwrap_err(),
            release("/mnt", Ok(mounts.clone()), Ok(true), |_| true, || true, || Ok(vec![]), || Ok(true)).unwrap_err(),
        ] {
            assert!(e.contains("cryptsetup close os-rescue failed"), "{e}");
            assert!(e.contains("Retry: cryptsetup close os-rescue"), "{e}");
            assert!(!e.contains("umount /mnt &&"), "{e}");
        }
    }

    #[test]
    fn unmounted_but_not_closed_is_retryable_and_reports_only_observed_state() {
        // State 1: busy mount -> umount fails; the retry names both steps.
        let busy = release("/mnt", Ok(vec![("/dev/mapper/os-rescue".into(), "/mnt".into())]), Ok(true),
            |_| false, || true, || Ok(vec![("/dev/mapper/os-rescue".into(), "/mnt".into())]), || Ok(true)).unwrap_err();
        assert!(busy.contains("umount /mnt failed"), "{busy}");
        assert!(busy.contains("Retry: umount /mnt && cryptsetup close os-rescue"), "{busy}");

        // State 2: the mount is gone but the mapping is still open; close fails. No umount
        // is attempted, and the retry names only cryptsetup close.
        let failed_close = release("/mnt", Ok(vec![]), Ok(true),
            |_| panic!("nothing is mounted"), || false, || Ok(vec![]), || Ok(true)).unwrap_err();
        assert!(failed_close.contains("cryptsetup close os-rescue failed"), "{failed_close}");
        assert!(failed_close.contains("Retry: cryptsetup close os-rescue"), "{failed_close}");
        assert!(!failed_close.contains("umount /mnt"), "{failed_close}");

        // State 3: retrying os-rescue close in that state finishes the release.
        let done = release("/mnt", Ok(vec![]), Ok(true),
            |_| panic!("nothing is mounted"), || true, || Ok(vec![]), || Ok(false)).unwrap();
        assert_eq!(done, "closed /dev/mapper/os-rescue (/mnt was already unmounted)");
    }

    #[test]
    fn failed_open_or_repair_cleanup_is_checked_and_matches_observations() {
        // A failed open/fsck leaves no mount, only our mapping: cleanup must close it and
        // verify that it is gone before reporting it closed.
        let done = release("/mnt", Ok(vec![]), Ok(true),
            |_| panic!("nothing was mounted"), || true, || Ok(vec![]), || Ok(false)).unwrap();
        assert!(done.contains("closed /dev/mapper/os-rescue"), "{done}");
        assert!(done.contains("already unmounted"), "{done}");
        let failed = release("/mnt", Ok(vec![]), Ok(true),
            |_| panic!("nothing was mounted"), || false, || Ok(vec![]), || Ok(true)).unwrap_err();
        assert!(failed.contains("cryptsetup close os-rescue failed"), "{failed}");
        assert!(!failed.contains("closed /dev/mapper/os-rescue"), "{failed}");
    }

    #[test]
    fn mount_failure_reports_only_the_factual_error_then_checked_cleanup() {
        let why = mount_failure("/dev/mapper/os-rescue", "/mnt");
        assert_eq!(why, "mount /dev/mapper/os-rescue at /mnt failed");
        assert!(!why.contains("closed") && !why.contains("unmounted"), "{why}");

        let lines = failure_report(&why, Ok("closed /dev/mapper/os-rescue (/mnt was already unmounted)".into()));
        assert_eq!(lines[0], why);
        assert_eq!(lines[1], "cleanup: closed /dev/mapper/os-rescue (/mnt was already unmounted)");
        let lines = failure_report(&why, Err("cannot observe mount state (cannot read /proc/mounts: x); nothing was released".into()));
        assert_eq!(lines[0], why);
        assert!(lines[1].contains("cleanup did not finish"), "{}", lines[1]);
        assert!(!lines[1].contains("closed /dev/mapper/os-rescue"), "{}", lines[1]);
    }

    #[test]
    fn unsuccessful_cleanup_and_unreadable_state_never_claim_release() {
        let unobserved = "cannot read /proc/mounts: Permission denied".to_string();
        let cases = [
            release("/mnt", Err(unobserved.clone()), Ok(false), |_| panic!("no umount"), || panic!("no close"), || Ok(vec![]), || Ok(false)).unwrap_err(),
            release("/mnt", Ok(vec![]), Err("cannot read /sys/dev/block".into()), |_| panic!("no umount"), || panic!("no close"), || Ok(vec![]), || Ok(false)).unwrap_err(),
            release("/mnt", Ok(vec![("/dev/mapper/os-rescue".into(), "/mnt".into())]), Ok(true), |_| true, || true, || Err(unobserved.clone()), || Ok(false)).unwrap_err(),
            release("/mnt", Ok(vec![("/dev/mapper/os-rescue".into(), "/mnt".into())]), Ok(true), |_| true, || true, || Ok(vec![]), || Err("cannot read /sys/dev/block".into())).unwrap_err(),
        ];
        for e in cases {
            assert!(e.contains("cannot observe") || e.contains("cannot confirm"), "{e}");
            assert!(!e.contains("already released"), "{e}");
            assert!(!e.contains("unmounted /mnt and closed"), "{e}");
        }
        // A dm node whose name in /sys cannot be read is unknown, not "not ours" / empty.
        assert!(is_our_source_checked("/dev/dm-999999").is_err());
        assert!(ours_in(&[("/dev/dm-999999".into(), "/mnt".into())], "/mnt").is_err());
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
