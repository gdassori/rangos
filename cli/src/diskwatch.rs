//! The disk-full watcher, `os-diskwatch` (T04.6, plan/design/04-storage.md D04.10): the
//! second name of the `rang` binary, which cron starts as root on the installed system, at
//! every boot and every five minutes.
//!
//! It asks `df` how full the root file system is, and then
//! - below 90 %: takes the notice away, if there is one;
//! - from 90 %: writes the notice, `/run/os/disk.notice`, which a login shell shows;
//! - from 95 %: empties the caches of apk and mise first, `/var/cache/apk` and
//!   `~/.cache/mise` of every account, and nothing else, ever;
//! - from 98 %: the notice says that programs are about to fail.
//!
//! The cache of an account belongs to that account, and what is in it may be anything: a
//! link to a directory of the system, or to the person's own projects. So it is emptied by
//! a child process that has the rights of the account and no others (`purge`), which can
//! delete nothing that the account could not delete itself; and that child does not go
//! through a link, neither on the way to the cache nor in it, nor onto another file system.
use crate::{pkg, sub};
use std::io::Write;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// The name this runs under: a link to `/usr/bin/rang` in `/usr/libexec/os`.
pub const NAME: &str = "os-diskwatch";
/// What a login shell shows (`/etc/profile.d/diskwatch.sh`). On a RAM file system: it can
/// be written when the disk is full, and it does not outlive a restart.
const NOTICE: &str = "/run/os/disk.notice";
/// apk holds a flock on this file for as long as it changes anything. It makes the file
/// when it first needs it: a fresh installation has none.
const APK_LOCK: &str = "/lib/apk/db/lock";

const WARN: u64 = 90;
const PURGE: u64 = 95;
const LAST: u64 = 98;

/// The uids of people's accounts; `nobody` is above them.
const PEOPLE: std::ops::Range<u32> = 1000..65000;

/// How long emptying one account's cache may take. A file system an account has mounted
/// there itself can keep whoever looks at it waiting for ever.
const PURGE_TIME: Duration = Duration::from_secs(60);

/// What `df` says, so that the person finds the same number there: the percentage is of what
/// an account can use, without the blocks kept back for root (1 %, D04.10).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Usage {
    percent: u64,
    avail_kib: u64,
}

/// The last line of `df -P`, read from its end: a device name says nothing here.
fn parse_df(text: &str) -> Option<Usage> {
    let mut words = text.lines().last()?.split_whitespace().rev();
    let _mounted_on = words.next()?;
    let percent = words.next()?.strip_suffix('%')?.parse().ok()?;
    let avail_kib = words.next()?.parse().ok()?;
    Some(Usage { percent, avail_kib })
}

fn usage() -> Option<Usage> {
    let (ok, text) = sub::capture(Command::new("df").args(["-P", "/"]).env("LC_ALL", "C"), 4096, Duration::from_secs(20))?;
    parse_df(std::str::from_utf8(&text).ok()?).filter(|_| ok)
}

/// `1.4 GiB`, `480 MiB`.
fn size(kib: u64) -> String {
    match kib {
        0..=1023 => format!("{kib} KiB"),
        1024..=1048575 => format!("{} MiB", kib / 1024),
        _ => format!("{}.{} GiB", kib / 1048576, kib % 1048576 * 10 / 1048576),
    }
}

/// The text of the notice. `emptied`: the caches emptied just now.
fn notice(now: Usage, emptied: &[&str]) -> String {
    let mut s = format!("The disk is {} % full: {} left.\n", now.percent, size(now.avail_kib));
    if now.percent >= LAST {
        s += "Programs are about to fail when they save a file: free some space now.\n";
    }
    if !emptied.is_empty() {
        s += &format!("The download cache of {} was emptied to make room; nothing else was deleted.\n", emptied.join(" and of "));
    }
    s += "What takes the space in your home: du -xh -d 1 ~ | sort -h\n";
    s
}

/// Empties the directory `names` lead to from `base`, one name after the other, and leaves
/// the directory itself. Returns the KiB that came free; `None` if there is no such
/// directory: one of the names is not there, is a link, or is on another file system than
/// `/` (emptying it would free nothing).
fn purge(base: &Path, names: &[&str], root_dev: u64) -> Option<u64> {
    let mut dir = base.to_path_buf();
    if std::fs::metadata(&dir).ok()?.dev() != root_dev {
        return None;
    }
    for name in names {
        dir.push(name);
        let m = std::fs::symlink_metadata(&dir).ok()?;
        if !m.is_dir() || m.dev() != root_dev {
            return None;
        }
    }
    let mut blocks = 0;
    empty(&dir, root_dev, &mut blocks);
    Some(blocks / 2)
}

/// Deletes what is in `dir`: a link itself, never what it leads to. What cannot be deleted
/// stays, and the rest goes on. `blocks`: the 512-byte blocks that came free.
fn empty(dir: &Path, dev: u64, blocks: &mut u64) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let Ok(m) = std::fs::symlink_metadata(&path) else { continue };
        if m.dev() != dev {
            continue;
        }
        let gone = if m.is_dir() {
            empty(&path, dev, blocks);
            std::fs::remove_dir(&path)
        } else {
            std::fs::remove_file(&path)
        };
        if gone.is_ok() && (m.is_dir() || m.nlink() == 1) {
            *blocks += m.blocks();
        }
    }
}

fn root_dev() -> Option<u64> {
    std::fs::metadata("/").ok().map(|m| m.dev())
}

/// The cache of apk, unless apk is at work: it may be about to install from there.
fn purge_apk(root_dev: u64) -> Option<u64> {
    let lock = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).mode(0o600).open(APK_LOCK).ok()?;
    lock.try_lock().ok()?;
    purge(Path::new("/"), &["var", "cache", "apk"], root_dev)
}

/// `(uid, gid, home)` of every person's account in the text of `/etc/passwd`.
fn people(passwd: &str) -> Vec<(u32, u32, PathBuf)> {
    passwd
        .lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split(':').collect();
            let (uid, gid, home) = (f.get(2)?.parse().ok()?, f.get(3)?.parse().ok()?, *f.get(5)?);
            (PEOPLE.contains(&uid) && home.starts_with('/')).then(|| (uid, gid, home.into()))
        })
        .collect()
}

/// The cache of mise in `home`, emptied by a child with the rights of the account: this
/// program again, as `os-diskwatch purge <home>`.
fn purge_mise(uid: u32, gid: u32, home: &Path) -> Option<u64> {
    let mut c = Command::new(std::env::current_exe().ok()?);
    // Without other groups: std drops them all when root sets another uid.
    c.arg0(NAME).arg("purge").arg(home).uid(uid).gid(gid).env_clear().current_dir("/").stderr(Stdio::null());
    let (ok, kib) = sub::capture(&mut c, 32, PURGE_TIME)?;
    String::from_utf8(kib).ok()?.trim().parse().ok().filter(|_| ok)
}

/// Writes the notice in one step: a login never reads half of one.
fn write_notice(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.exists()) {
        std::fs::create_dir_all(dir)?;
        std::fs::set_permissions(dir, PermissionsExt::from_mode(0o755))?;
    }
    let new = path.with_extension(format!("new.{}", std::process::id()));
    std::fs::write(&new, text)?;
    std::fs::set_permissions(&new, PermissionsExt::from_mode(0o644))?;
    std::fs::rename(&new, path)
}

fn watch() -> Result<(), String> {
    let measure = || usage().ok_or("df does not say how full / is");
    let path = Path::new(NOTICE);
    let write = |text: String| write_notice(path, &text).map_err(|e| format!("{NOTICE}: {e}"));
    let mut now = measure()?;
    let known = path.exists();
    let (mut emptied, mut freed) = (Vec::new(), 0);
    if now.percent >= PURGE {
        // The notice first: whatever holds the rest up, a login says that the disk is full.
        if !known {
            write(notice(now, &[]))?;
        }
        let dev = root_dev().ok_or("/ cannot be looked at")?;
        if let Some(kib) = purge_apk(dev) {
            emptied.push("apk");
            freed += kib;
        }
        let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
        let mise: Vec<u64> = people(&passwd).iter().filter_map(|(uid, gid, home)| purge_mise(*uid, *gid, home)).collect();
        if !mise.is_empty() {
            emptied.push("mise");
            freed += mise.iter().sum::<u64>();
        }
        now = measure()?;
    }
    if now.percent < WARN {
        let _ = std::fs::remove_file(path);
    } else {
        write(notice(now, &emptied))?;
    }
    // One line in the system log when something has changed, not one every five minutes.
    if freed > 0 || (!known && now.percent >= WARN) {
        let mut line = format!("the disk is {} % full, {} left", now.percent, size(now.avail_kib));
        if freed > 0 {
            line += &format!("; emptied the cache of {}: {} freed", emptied.join(" and of "), size(freed));
        }
        let _ = Command::new("logger").args(["-t", NAME, "-p", "daemon.warning", &line]).stdin(Stdio::null()).status();
    }
    Ok(())
}

pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    match args {
        [] if pkg::is_root() => match watch() {
            Ok(()) => 0,
            Err(e) => {
                let _ = writeln!(err, "{NAME}: {e}");
                1
            }
        },
        [] => {
            let _ = writeln!(err, "{NAME}: only root can do this; cron runs it every five minutes");
            3
        }
        // Never as root: what makes this half safe is that it has the account's rights only.
        [word, home] if word == "purge" && !pkg::is_root() => {
            match root_dev().and_then(|dev| purge(Path::new(home), &[".cache", "mise"], dev)) {
                Some(kib) => {
                    let _ = writeln!(out, "{kib}");
                    0
                }
                None => 1,
            }
        }
        _ => {
            let _ = writeln!(err, "usage: {NAME}");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn df_is_read_from_the_end_of_its_last_line() {
        let text = "Filesystem           1024-blocks    Used Available Capacity Mounted on\n/dev/mapper/x root       1000     910        80  92% /\n";
        let u = parse_df(text).unwrap();
        assert_eq!(u, Usage { percent: 92, avail_kib: 80 });
        assert_eq!(parse_df("df: /: no\n"), None);
        assert_eq!(parse_df(""), None);
    }

    #[test]
    fn the_notice_says_what_happened_and_what_to_do() {
        let at = |percent: u64| Usage { percent, avail_kib: (100 - percent) * 10240 };
        let text = notice(at(91), &[]);
        assert_eq!(text, "The disk is 91 % full: 90 MiB left.\nWhat takes the space in your home: du -xh -d 1 ~ | sort -h\n");
        let text = notice(at(96), &["apk", "mise"]);
        assert!(text.contains("The download cache of apk and of mise was emptied to make room; nothing else was deleted.\n"), "{text}");
        assert!(!text.contains("about to fail"), "{text}");
        assert!(notice(at(98), &["apk"]).contains("about to fail"));
        assert_eq!((size(3), size(1023 * 1024), size(1572864)), ("3 KiB".into(), "1023 MiB".into(), "1.5 GiB".into()));
    }

    #[test]
    fn only_the_accounts_of_people_have_a_cache_to_empty() {
        let text = "root:x:0:0:root:/root:/bin/sh\nnobody:x:65534:65534:nobody:/:/sbin/nologin\nann:x:1000:1001::/home/ann:/bin/sh\nodd:x:1002:1002::rel:/bin/sh\nbroken:x:\n";
        assert_eq!(people(text), [(1000, 1001, PathBuf::from("/home/ann"))]);
    }

    /// A directory of its own for one test, removed at its end.
    struct Tmp(PathBuf);
    impl Tmp {
        fn new(name: &str) -> Tmp {
            let d = std::env::temp_dir().join(format!("rang-diskwatch-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Tmp(d)
        }
        fn file(&self, path: &str) -> PathBuf {
            let p = self.0.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, vec![b'x'; 9000]).unwrap();
            p
        }
        fn dev(&self) -> u64 {
            std::fs::metadata(&self.0).unwrap().dev()
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_purge_empties_the_cache_and_no_link_leads_it_out() {
        let t = Tmp::new("inside");
        let gone = [t.file(".cache/mise/a"), t.file(".cache/mise/node/b"), t.file(".cache/mise/node/deep/c")];
        let kept = [t.file(".cache/other/a"), t.file(".cache/mise.toml"), t.file("projects/p"), t.file(".local/share/mise/tool")];
        symlink(t.0.join("projects"), t.0.join(".cache/mise/dir")).unwrap();
        symlink(t.0.join("projects/p"), t.0.join(".cache/mise/node/file")).unwrap();
        symlink("/no/such/place", t.0.join(".cache/mise/dangling")).unwrap();
        let freed = purge(&t.0, &[".cache", "mise"], t.dev()).unwrap();
        assert!(freed >= 3 * 8, "{freed} KiB");
        assert!(gone.iter().all(|p| !p.exists()));
        assert!(kept.iter().all(|p| std::fs::read(p).unwrap().len() == 9000));
        assert_eq!(std::fs::read_dir(t.0.join(".cache/mise")).unwrap().count(), 0);
        // empty by now, and that is no failure
        assert_eq!(purge(&t.0, &[".cache", "mise"], t.dev()), Some(0));
    }

    #[test]
    fn a_link_in_place_of_the_cache_or_above_it_is_not_followed() {
        let t = Tmp::new("instead");
        let victim = t.file("victim/mise/a");
        std::fs::create_dir_all(t.0.join("one/.cache")).unwrap();
        symlink(t.0.join("victim/mise"), t.0.join("one/.cache/mise")).unwrap();
        std::fs::create_dir_all(t.0.join("two")).unwrap();
        symlink(t.0.join("victim"), t.0.join("two/.cache")).unwrap();
        for home in ["one", "two", "none"] {
            assert_eq!(purge(&t.0.join(home), &[".cache", "mise"], t.dev()), None, "{home}");
        }
        // another file system than the one that is full
        assert_eq!(purge(&t.0, &["victim", "mise"], t.dev() + 1), None);
        assert!(victim.exists());
        assert!(t.0.join("one/.cache/mise").is_symlink() && t.0.join("two/.cache").is_symlink());
    }

    #[test]
    fn a_file_with_another_name_elsewhere_frees_nothing_and_stays_there() {
        let t = Tmp::new("hardlink");
        let a = t.file(".cache/mise/a");
        std::fs::hard_link(&a, t.0.join("kept")).unwrap();
        assert_eq!(purge(&t.0, &[".cache", "mise"], t.dev()), Some(0));
        assert!(!a.exists() && t.0.join("kept").exists());
    }

    #[test]
    fn the_notice_is_readable_and_replaced_whole() {
        let t = Tmp::new("notice");
        let p = t.0.join("run/os/disk.notice");
        write_notice(&p, "one\n").unwrap();
        write_notice(&p, "two\n").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "two\n");
        assert_eq!(std::fs::metadata(&p).unwrap().mode() & 0o777, 0o644);
        assert_eq!(std::fs::read_dir(p.parent().unwrap()).unwrap().count(), 1);
    }
}
