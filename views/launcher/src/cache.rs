//! The index cache (D08.10, "Latency budget": building the index warm, "cache keyed by
//! directory mtimes under `$XDG_CACHE_HOME`"). It holds the two things that are slow to
//! read and that only root can change:
//!
//! - the names of the executables of each directory of the login `PATH` that is not the
//!   user's, kept for as long as the directory is the same one (device, inode, modification
//!   time, size);
//! - the commands database, parsed, kept for as long as each of its files is the same one.
//!
//! It deliberately holds nothing else. The cache is a file of the user, so any process of
//! the user can write it: what it holds must not decide what runs. A program's path is
//! always its directory joined with a name that has no `/`; applications (whose `Exec` is
//! an argv), views and everything under the user's home are read from their own files
//! every time. A forged cache can therefore add or hide names, and change what an
//! `install` row says it would install; it cannot make a row run something else. Whoever
//! acts on an `install` row must ask the installer by the command's name, not by the
//! package this index shows.
//!
//! Two limits, the ones of every cache keyed like this. An executable bit set or cleared
//! on a file of a system directory is seen only when that directory changes next. And a
//! file's times do not move when it is changed twice inside one tick of the clock, so what
//! was read from a file or a directory changed less than two seconds ago is used once and
//! never kept as valid.
//!
//! The file is one text file, mode 0600, replaced by renaming a complete new one. It is
//! read only if it is a regular file of this user that nobody else can write. A cache that
//! does not read back whole is ignored; a cache that cannot be written is not an error.
use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use view_core::commands::{Entry, Target};

const HEADER: &str = "launcher-cache 1";

/// A file changed less than this long ago is not trusted to stay as it was read: a second
/// change inside one tick of the file system's clock would leave its times as they are.
const SETTLE: std::time::Duration = std::time::Duration::from_secs(2);

/// What a file or a directory is, for "is it still the same one": device, inode,
/// modification time and size; `-` when it is not there. `None` while it is still
/// settling (changed within the last two seconds, or dated in the future): then nothing
/// read from it is kept as valid.
pub fn stamp(path: &Path) -> Option<String> {
    let Ok(m) = fs::metadata(path) else { return Some("-".to_string()) };
    let settled = m.modified().ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age >= SETTLE);
    settled.then(|| format!("{}:{}:{}.{}:{}", m.dev(), m.ino(), m.mtime(), m.mtime_nsec(), m.size()))
}

/// The stamp kept for something that was still settling: no real stamp is equal to it.
const UNSETTLED: &str = "unsettled";

/// The uid this process runs as.
pub(crate) fn me() -> Option<u32> {
    fs::metadata("/proc/self").ok().map(|m| m.uid())
}

/// Where the cache of this user is: `$XDG_CACHE_HOME` or `~/.cache`, then the product's
/// directory. `None` when that place is not this user's own: the cache directory, or the
/// directory it would be made in when it is not there yet, must be a directory this user
/// owns. So root running with another user's `HOME` leaves nothing there, and nothing is
/// made under a home that does not exist.
pub fn default_path(product: &str, home: Option<&Path>, xdg_cache_home: Option<&Path>) -> Option<PathBuf> {
    let base = xdg_cache_home.filter(|p| p.is_absolute()).map(Path::to_path_buf).or_else(|| home.map(|h| h.join(".cache")))?;
    let anchor = fs::metadata(&base).ok().or_else(|| fs::metadata(base.parent()?).ok())?;
    (anchor.is_dir() && Some(anchor.uid()) == me()).then(|| base.join(product).join("launcher/index"))
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out
}

fn unescape(s: &str) -> Option<String> {
    if !s.contains('\\') {
        return Some(s.to_string());
    }
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        out.push(match chars.next()? {
            '\\' => '\\',
            't' => '\t',
            'n' => '\n',
            'r' => '\r',
            _ => return None,
        });
    }
    Some(out)
}

fn entry_line(out: &mut String, e: &Entry) {
    let (a, b) = match &e.target {
        Target::Apk { package, sandbox } => (package.as_str(), if *sandbox { "box" } else { "" }),
        Target::Deb { package, repo } => (package.as_str(), repo.as_deref().unwrap_or("")),
        Target::Mise { tool, version } => (tool.as_str(), version.as_deref().unwrap_or("")),
        // The one entry without a target: its line is read back only for the name `mise`.
        Target::MiseItself => ("", ""),
        Target::Alias { command } => (command.as_str(), ""),
        Target::Note { text } => (text.as_str(), ""),
    };
    let description = e.description.as_deref().unwrap_or("");
    let _ = writeln!(out, "{}\t{}\t{}\t{}\t{}", escape(&e.name), e.target.route(), escape(a), escape(b), escape(description));
}

fn entry_of(line: &str) -> Option<Entry> {
    let mut f = line.split('\t');
    let (name, route, a, b, description) = (unescape(f.next()?)?, f.next()?, unescape(f.next()?)?, unescape(f.next()?)?, unescape(f.next()?)?);
    if f.next().is_some() || name.is_empty() || (a.is_empty() && (name.as_str(), route, b.as_str()) != ("mise", "mise", "")) {
        return None;
    }
    let some = |s: String| Some(s).filter(|s| !s.is_empty());
    let target = match route {
        "apk" => Target::Apk { package: a, sandbox: b == "box" },
        "deb" => Target::Deb { package: a, repo: some(b) },
        "mise" if a.is_empty() => Target::MiseItself,
        "mise" => Target::Mise { tool: a, version: some(b) },
        "alias" => Target::Alias { command: a },
        "note" => Target::Note { text: a },
        _ => return None,
    };
    Some(Entry { name, target, description: some(description), line: 0 })
}

#[derive(Debug, Default)]
pub struct Cache {
    file: Option<PathBuf>,
    /// directory -> its stamp and the names of its executables.
    dirs: HashMap<String, (String, Vec<String>)>,
    commands: Option<(String, Vec<Entry>)>,
    dirty: bool,
}

impl Cache {
    /// The cache in `file`, or an empty one. With `None` nothing is read and nothing is kept.
    pub fn open(file: Option<&Path>) -> Cache {
        let mut cache = Cache { file: file.map(Path::to_path_buf), ..Cache::default() };
        let mine = |m: &fs::Metadata| m.is_file() && Some(m.uid()) == me() && m.mode() & 0o022 == 0;
        let text = file.filter(|f| fs::symlink_metadata(f).is_ok_and(|m| mine(&m))).and_then(|f| fs::read_to_string(f).ok());
        if let Some(text) = text {
            if cache.read(&text).is_none() {
                cache.dirs.clear();
                cache.commands = None;
            }
        }
        cache
    }

    fn read(&mut self, text: &str) -> Option<()> {
        let mut lines = text.lines();
        if lines.next()? != HEADER {
            return None;
        }
        while let Some(head) = lines.next() {
            let mut f = head.split('\t');
            let (kind, count, stamp) = (f.next()?, f.next()?.parse::<usize>().ok()?, unescape(f.next()?)?);
            match kind {
                "D" => {
                    let dir = unescape(f.next()?)?;
                    let mut names = Vec::with_capacity(count.min(1 << 16));
                    for _ in 0..count {
                        let name = unescape(lines.next()?)?;
                        // A name is one path component; nothing else can become a path here.
                        if name.is_empty() || name.contains('/') || name == "." || name == ".." {
                            return None;
                        }
                        names.push(name);
                    }
                    self.dirs.insert(dir, (stamp, names));
                }
                "C" => {
                    let mut entries = Vec::with_capacity(count.min(1 << 16));
                    for _ in 0..count {
                        entries.push(entry_of(lines.next()?)?);
                    }
                    self.commands = Some((stamp, entries));
                }
                _ => return None,
            }
        }
        Some(())
    }

    /// The executables of a directory: from the cache while the directory is the same,
    /// else from `scan`, which is then kept.
    pub fn programs(&mut self, dir: &str, scan: impl FnOnce() -> Vec<String>) -> &[String] {
        let now = stamp(Path::new(dir));
        if now.is_none() || self.dirs.get(dir).map(|(kept, _)| kept) != now.as_ref() {
            self.dirs.insert(dir.to_string(), (now.unwrap_or_else(|| UNSETTLED.to_string()), scan()));
            self.dirty = true;
        }
        &self.dirs[dir].1
    }

    /// The commands database: from the cache while `stamp` (of all its files; `None` when
    /// one of them is still settling) is the same, else from `parse`, which is then kept.
    pub fn commands(&mut self, stamp: Option<String>, parse: impl FnOnce() -> Vec<Entry>) {
        if stamp.is_none() || self.commands.as_ref().map(|(kept, _)| kept) != stamp.as_ref() {
            self.commands = Some((stamp.unwrap_or_else(|| UNSETTLED.to_string()), parse()));
            self.dirty = true;
        }
    }

    /// The commands database as last read or parsed; the cache is done with.
    pub fn into_database(self) -> Vec<Entry> {
        self.commands.map_or(vec![], |(_, entries)| entries)
    }

    /// Write the cache back if anything in it was read anew. Best effort.
    pub fn save(&mut self) {
        let (true, Some(file)) = (self.dirty, self.file.as_deref()) else { return };
        self.dirty = false;
        let mut text = format!("{HEADER}\n");
        let mut dirs: Vec<_> = self.dirs.iter().collect();
        dirs.sort();
        for (dir, (stamp, names)) in dirs {
            let _ = writeln!(text, "D\t{}\t{}\t{}", names.len(), escape(stamp), escape(dir));
            for n in names {
                text.push_str(&escape(n));
                text.push('\n');
            }
        }
        if let Some((stamp, entries)) = &self.commands {
            let _ = writeln!(text, "C\t{}\t{}", entries.len(), escape(stamp));
            for e in entries {
                entry_line(&mut text, e);
            }
        }
        let Some(dir) = file.parent() else { return };
        if fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).is_err() {
            return;
        }
        let tmp = dir.join(format!("index.{}.tmp", std::process::id()));
        let _ = fs::remove_file(&tmp);
        let written = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)
            .and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes()))
            .and_then(|()| fs::rename(&tmp, file));
        if written.is_err() {
            let _ = fs::remove_file(&tmp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_round_trip() {
        for s in ["", "plain", "a\tb\nc\rd\\e", "\\t", "tab\\", "x; touch pwn"] {
            assert_eq!(unescape(&escape(s)).as_deref(), Some(s), "{s:?}");
            assert!(!escape(s).contains(['\t', '\n', '\r']));
        }
        assert_eq!(unescape("a\\qb"), None);
        assert_eq!(unescape("a\\"), None);
    }

    #[test]
    fn entries_round_trip() {
        let all = [
            Entry { name: "htop".into(), target: Target::Apk { package: "htop".into(), sandbox: false }, description: Some("process\tmonitor".into()), line: 0 },
            Entry { name: "chromium".into(), target: Target::Apk { package: "chromium".into(), sandbox: true }, description: None, line: 0 },
            Entry { name: "code".into(), target: Target::Deb { package: "code".into(), repo: Some("vendor".into()) }, description: None, line: 0 },
            Entry { name: "rg".into(), target: Target::Deb { package: "ripgrep".into(), repo: None }, description: None, line: 0 },
            Entry { name: "node".into(), target: Target::Mise { tool: "node".into(), version: Some("lts".into()) }, description: None, line: 0 },
            Entry { name: "x".into(), target: Target::Mise { tool: "aqua:owner/tool".into(), version: None }, description: None, line: 0 },
            Entry { name: "mise".into(), target: Target::MiseItself, description: Some("toolchains".into()), line: 0 },
            Entry { name: "fdfind".into(), target: Target::Alias { command: "fd".into() }, description: None, line: 0 },
            Entry { name: "apt".into(), target: Target::Note { text: "use: ao <name>\\n".into() }, description: None, line: 0 },
        ];
        for e in all {
            let mut line = String::new();
            entry_line(&mut line, &e);
            assert_eq!(entry_of(line.trim_end_matches('\n')), Some(e));
        }
        for bad in ["", "a\tapk", "a\trpm\tb\t\t", "a\tapk\t\t\t", "a\tmise\t\t\t", "mise\tapk\t\t\t", "mise\tmise\t\t22\t", "\tapk\tb\t\t", "a\tapk\tb\t\t\textra"] {
            assert_eq!(entry_of(bad), None, "{bad:?}");
        }
    }

    /// A directory of this test alone, removed at the end.
    struct Dir(PathBuf);
    impl Dir {
        fn new(tag: &str) -> Dir {
            let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
            let dir = std::env::temp_dir().join(format!("launcher-cache-{tag}-{}-{nanos}", std::process::id()));
            fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
            Dir(dir)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_cache_is_under_a_directory_of_this_user_or_nowhere() {
        let home = Dir::new("home");
        assert_eq!(default_path("product", Some(&home.0), None), Some(home.0.join(".cache/product/launcher/index")));
        let xdg = home.0.join("xdg");
        assert_eq!(default_path("product", Some(&home.0), Some(&xdg)), Some(xdg.join("product/launcher/index")));
        // A relative XDG_CACHE_HOME is not a place; no home and no XDG_CACHE_HOME is nowhere.
        assert_eq!(default_path("product", Some(&home.0), Some(Path::new("relative"))), Some(home.0.join(".cache/product/launcher/index")));
        assert_eq!(default_path("product", None, None), None);
        // A home that does not exist: nothing is made there, whoever asks.
        assert_eq!(default_path("product", Some(&home.0.join("no-such-home")), None), None);
        assert_eq!(default_path("product", None, Some(&home.0.join("no/such/place"))), None);
        // A cache directory that is a file: nowhere.
        fs::write(home.0.join("file"), "").unwrap();
        assert_eq!(default_path("product", None, Some(&home.0.join("file"))), None);
        // A home, or a cache directory, that is another user's: nothing is written there.
        // Whose the directory is was read from the file system, not assumed; where no such
        // directory can be had, this one check is skipped and says so.
        match somebody_elses(&home.0) {
            Some(other) => {
                assert_eq!(default_path("product", Some(&other), None), None, "home {}", other.display());
                assert_eq!(default_path("product", None, Some(&other)), None, "cache directory {}", other.display());
            }
            None => println!("skipped: no directory of another user to try (not root, and /, /usr and /proc are this user's)"),
        }
    }

    /// A directory that belongs to another user than the one running the test, by the
    /// owner the file system reports: one made under `dir` and given away, which only root
    /// can do, else a directory of the system. `None` when there is none.
    fn somebody_elses(dir: &Path) -> Option<PathBuf> {
        let me = me()?;
        let given = dir.join("given-away");
        fs::create_dir(&given).ok()?;
        let _ = std::os::unix::fs::chown(&given, Some(if me == 65534 { 65533 } else { 65534 }), None);
        let theirs = |p: &PathBuf| fs::metadata(p).is_ok_and(|m| m.is_dir() && m.uid() != me);
        [given, PathBuf::from("/"), PathBuf::from("/usr"), PathBuf::from("/proc")].into_iter().find(theirs)
    }

    #[test]
    fn a_cache_file_is_read_only_if_it_is_this_users_alone() {
        use std::os::unix::fs::PermissionsExt;
        let dir = Dir::new("file");
        let file = dir.0.join("cache/index");
        let mut cache = Cache::open(Some(&file));
        assert_eq!(cache.programs("/no-such-directory", || vec!["tmux".to_string()]), ["tmux".to_string()]);
        cache.commands(Some("stamp".to_string()), Vec::new);
        cache.save();
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::metadata(file.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        // Read back: the directory is still not there, so its names are still valid.
        let mut again = Cache::open(Some(&file));
        assert_eq!(again.programs("/no-such-directory", || panic!("read again")), ["tmux".to_string()]);
        // A file others can write, a symbolic link to a file, a directory: not read.
        fs::set_permissions(&file, fs::Permissions::from_mode(0o622)).unwrap();
        assert!(Cache::open(Some(&file)).dirs.is_empty());
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        let link = dir.0.join("link");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert!(Cache::open(Some(&link)).dirs.is_empty());
        assert!(Cache::open(Some(&dir.0)).dirs.is_empty());
        assert!(!Cache::open(Some(&file)).dirs.is_empty());
    }

    #[test]
    fn a_cache_that_is_not_whole_is_ignored() {
        let mut c = Cache::default();
        assert!(c.read("launcher-cache 1\nD\t2\tstamp\t/usr/bin\ntmux\nx; touch pwn\nC\t1\ts\nhtop\tapk\thtop\t\t\n").is_some());
        assert_eq!(c.dirs["/usr/bin"], ("stamp".to_string(), vec!["tmux".to_string(), "x; touch pwn".to_string()]));
        assert_eq!(c.commands.as_ref().unwrap().1.len(), 1);
        for bad in [
            "",
            "launcher-cache 0\n",
            "launcher-cache 1\nD\t2\tstamp\t/usr/bin\ntmux\n",
            "launcher-cache 1\nD\t1\tstamp\t/usr/bin\n../../home/user/evil\n",
            "launcher-cache 1\nD\t1\tstamp\t/usr/bin\n..\n",
            "launcher-cache 1\nX\t0\tstamp\n",
            "launcher-cache 1\nC\t1\ts\nhtop\trpm\thtop\t\t\n",
        ] {
            assert!(Cache::default().read(bad).is_none(), "{bad:?}");
        }
    }
}
