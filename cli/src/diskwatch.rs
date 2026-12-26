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
//!
//! The cache can change while it is emptied. So the walk holds on to directories, not to
//! paths: each one is opened from the handle of the one above it, what is checked is the
//! directory that was opened, and its entries are listed and deleted through that handle.
//! The way from a handle to a name in it is `/proc/self/fd/<n>/<name>`, which the kernel
//! resolves from the open directory, as `openat` and `unlinkat` do. This keeps the walk free
//! of a new dependency and of `unsafe`: std can list a directory by a path only. Without
//! /proc nothing can be opened that way, and the caches are left as they are.
use crate::{pkg, sub};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::Write;
use std::os::fd::AsRawFd;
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

/// `O_DIRECTORY | O_NOFOLLOW` of open(2): these two have other values on other machines.
#[cfg(target_arch = "x86_64")]
const DIRECTORY_ITSELF: i32 = 0o200000 | 0o400000;

/// How many levels below the cache are open at once. A directory deeper than that is moved
/// up into the cache itself and emptied from there, so that neither the open files nor the
/// stack of this program depend on how deep a cache is.
const LEVELS: u32 = 32;

/// The name `name` in the open directory `dir`, wherever that directory is by now.
fn at(dir: &File, name: &OsStr) -> PathBuf {
    Path::new("/proc/self/fd").join(dir.as_raw_fd().to_string()).join(name)
}

/// The directory `name` of `dir`, opened. `None`: there is none, it is a link, or what was
/// opened is on another file system than `/` (emptying it would free nothing).
fn open_in(dir: &File, name: &OsStr, root_dev: u64) -> Option<File> {
    let sub = std::fs::OpenOptions::new().read(true).custom_flags(DIRECTORY_ITSELF).open(at(dir, name)).ok()?;
    (sub.metadata().ok()?.dev() == root_dev).then_some(sub)
}

/// Empties the directory `names` lead to from `base`, one name after the other, and leaves
/// the directory itself. Returns the KiB that came free; `None` if there is no such
/// directory (`open_in`).
fn purge(base: &Path, names: &[&str], root_dev: u64) -> Option<u64> {
    let mut dir = File::open(base).ok()?;
    if dir.metadata().ok()?.dev() != root_dev {
        return None;
    }
    for name in names {
        moment(Moment::Checked, name.as_ref());
        dir = open_in(&dir, name.as_ref(), root_dev)?;
        moment(Moment::Opened, name.as_ref());
    }
    let mut walk = Walk { top: &dir, root_dev, blocks: 0, moved: 0 };
    loop {
        let before = walk.moved;
        walk.empty(&dir, LEVELS);
        // What was moved up is emptied by the next round.
        if walk.moved == before {
            return Some(walk.blocks / 2);
        }
    }
}

struct Walk<'a> {
    /// The cache.
    top: &'a File,
    root_dev: u64,
    /// The 512-byte blocks that came free.
    blocks: u64,
    /// The directories moved up into the cache.
    moved: u64,
}

impl Walk<'_> {
    /// Deletes what is in `dir`: a link itself, never what it leads to. What cannot be
    /// deleted stays, and the rest goes on. `levels`: how many more may be opened below.
    fn empty(&mut self, dir: &File, levels: u32) {
        let names: Vec<OsString> = std::fs::read_dir(at(dir, OsStr::new(""))).into_iter().flatten().flatten().map(|e| e.file_name()).collect();
        for name in names {
            let path = at(dir, &name);
            let Ok(m) = std::fs::symlink_metadata(&path) else { continue };
            if !m.is_dir() {
                moment(Moment::Delete, &name);
                // A name in the open directory: this cannot reach anything outside it.
                if std::fs::remove_file(&path).is_ok() && m.nlink() == 1 {
                    self.blocks += m.blocks();
                }
                continue;
            }
            moment(Moment::Checked, &name);
            let Some(sub) = open_in(dir, &name, self.root_dev) else { continue };
            moment(Moment::Opened, &name);
            if levels == 0 {
                let up = format!(".{NAME}.{}.{}", std::process::id(), self.moved);
                self.moved += u64::from(std::fs::rename(&path, at(self.top, up.as_ref())).is_ok());
                continue;
            }
            self.empty(&sub, levels - 1);
            moment(Moment::Delete, &name);
            // Whatever has this name by now, only an empty directory can go here.
            if std::fs::remove_dir(&path).is_ok() {
                self.blocks += m.blocks();
            }
        }
    }
}

/// The moments of the walk at which a test changes the cache under it. Nothing happens at
/// them outside the tests.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Moment {
    /// The name was looked at, or is about to be opened.
    Checked,
    /// It is open, and on the right file system.
    Opened,
    /// It is about to be deleted.
    Delete,
}

#[cfg(not(test))]
fn moment(_: Moment, _: &OsStr) {}

#[cfg(test)]
use tests::moment;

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

    type Hook = Box<dyn FnMut(Moment, &OsStr)>;
    thread_local! {
        static HOOK: std::cell::RefCell<Option<Hook>> = const { std::cell::RefCell::new(None) };
    }

    pub(super) fn moment(m: Moment, name: &OsStr) {
        HOOK.with_borrow_mut(|h| {
            if let Some(h) = h {
                h(m, name);
            }
        })
    }

    /// One purge of `~/.cache/mise`, with `change` made the first time the walk is at that
    /// moment with that name. The change has been made when this returns.
    fn purge_while(t: &Tmp, when: Moment, name: &'static str, change: impl FnOnce() + 'static) -> Option<u64> {
        let mut change = Some(change);
        let made = std::rc::Rc::new(std::cell::Cell::new(false));
        let seen = made.clone();
        HOOK.set(Some(Box::new(move |m, n| {
            if m == when && n == name {
                if let Some(change) = change.take() {
                    change();
                    seen.set(true);
                }
            }
        })));
        let freed = purge(&t.0, &[".cache", "mise"], t.dev());
        HOOK.set(None);
        assert!(made.get(), "the walk was never at {when:?} {name}");
        freed
    }

    /// The person's own directory, with the names that are in the cache too.
    fn person_and_cache(name: &str) -> (Tmp, Vec<PathBuf>) {
        let t = Tmp::new(name);
        for f in ["a", "node/a", "node/deep/a"] {
            t.file(&format!(".cache/mise/{f}"));
        }
        let kept = ["mise/a", "mise/node/a", "mise/node/deep/a", "a", "node/a", "deep/a"].map(|f| t.file(&format!("own/{f}"))).to_vec();
        (t, kept)
    }

    /// Every directory of the walk, at every moment there is, becomes a link to a directory
    /// of the person that has the same names in it.
    #[test]
    fn a_directory_swapped_for_a_link_does_not_lead_the_walk_out() {
        // (the name at that moment, the directory that is swapped, where the link leads)
        let swaps = [
            (Moment::Checked, ".cache", ".cache", "own"),
            (Moment::Opened, ".cache", ".cache", "own"),
            (Moment::Checked, "mise", ".cache/mise", "own/mise"),
            (Moment::Opened, "mise", ".cache/mise", "own/mise"),
            (Moment::Checked, "mise", ".cache", "own"),
            (Moment::Checked, "node", ".cache/mise/node", "own/node"),
            (Moment::Opened, "node", ".cache/mise/node", "own/node"),
            (Moment::Checked, "node", ".cache/mise", "own"),
            (Moment::Opened, "deep", ".cache/mise", "own"),
            (Moment::Checked, "deep", ".cache", "own"),
            (Moment::Delete, "a", ".cache/mise", "own"),
            (Moment::Delete, "deep", ".cache/mise/node", "own/node"),
        ];
        for (i, (when, name, from, to)) in swaps.into_iter().enumerate() {
            let (t, kept) = person_and_cache(&format!("swap{i}"));
            let (from, to, aside) = (t.0.join(from), t.0.join(to), t.0.join("aside"));
            let link = from.clone();
            purge_while(&t, when, name, move || {
                std::fs::rename(&from, &aside).unwrap();
                symlink(&to, &from).unwrap();
            });
            assert!(link.is_symlink(), "swap {i}");
            for p in &kept {
                assert!(p.exists(), "swap {i}, {when:?} {name}: {} is gone", p.display());
            }
        }
    }

    /// The same, onto another file system: /dev/shm is one.
    #[test]
    fn a_directory_swapped_for_one_on_another_file_system_is_left_alone() {
        for (i, (when, name, from)) in
            [(Moment::Checked, "mise", ".cache/mise"), (Moment::Opened, "node", ".cache/mise/node"), (Moment::Delete, "a", ".cache/mise")].into_iter().enumerate()
        {
            let (t, _) = person_and_cache(&format!("otherfs{i}"));
            let other = Tmp(Path::new("/dev/shm").join(t.0.file_name().unwrap()));
            assert_ne!(std::fs::metadata("/dev/shm").unwrap().dev(), t.dev(), "/dev/shm is no other file system here");
            let kept = ["a", "node/a", "node/deep/a", "deep/a"].map(|f| other.file(f));
            let (from, aside, to) = (t.0.join(from), t.0.join("aside"), other.0.clone());
            purge_while(&t, when, name, move || {
                std::fs::rename(&from, &aside).unwrap();
                symlink(&to, &from).unwrap();
            });
            assert!(kept.iter().all(|p| p.exists()), "swap {i}, {when:?} {name}: a file on the other file system is gone");
        }
    }

    /// A directory something is mounted on is no link: what tells it is the device of the
    /// directory that was opened. /proc is mounted on one of `/`.
    #[test]
    fn a_mount_is_told_by_the_directory_that_was_opened() {
        let top = File::open("/").unwrap();
        let dev = |p: &str| std::fs::metadata(p).unwrap().dev();
        assert_ne!(dev("/"), dev("/proc"));
        assert!(open_in(&top, "proc".as_ref(), dev("/")).is_none());
        assert!(open_in(&top, "proc".as_ref(), dev("/proc")).is_some());
    }

    #[test]
    fn a_deep_cache_is_emptied_with_a_few_open_directories() {
        let t = Tmp::new("deep");
        let deep = ["d"; 300].join("/");
        t.file(&format!(".cache/mise/{deep}/a"));
        let most = std::rc::Rc::new(std::cell::Cell::new(0));
        let (seen, top) = (most.clone(), t.0.clone());
        HOOK.set(Some(Box::new(move |_, _| {
            let open = std::fs::read_dir("/proc/self/fd").unwrap().flatten().filter(|e| std::fs::read_link(e.path()).is_ok_and(|p| p.starts_with(&top)));
            seen.set(seen.get().max(open.count()));
        })));
        let freed = purge(&t.0, &[".cache", "mise"], t.dev());
        HOOK.set(None);
        assert!(freed.unwrap() >= 300 * 4, "{freed:?}");
        assert_eq!(std::fs::read_dir(t.0.join(".cache/mise")).unwrap().count(), 0);
        assert!((30..=LEVELS as usize + 3).contains(&most.get()), "{} directories were open at once", most.get());
    }

    /// Deeper than any path can be written out.
    #[test]
    fn a_cache_deeper_than_a_path_is_long_is_emptied() {
        let t = Tmp::new("long");
        t.file(".cache/mise/a");
        let name = "n".repeat(250);
        let mut dir = File::open(t.0.join(".cache/mise")).unwrap();
        for _ in 0..100 {
            std::fs::create_dir(at(&dir, name.as_ref())).unwrap();
            dir = open_in(&dir, name.as_ref(), t.dev()).unwrap();
        }
        std::fs::write(at(&dir, "a".as_ref()), "x").unwrap();
        drop(dir);
        purge(&t.0, &[".cache", "mise"], t.dev()).unwrap();
        assert_eq!(std::fs::read_dir(t.0.join(".cache/mise")).unwrap().count(), 0);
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
