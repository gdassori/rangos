//! The text of `/etc/apk/world.lock` (T05.11; ruling 1.32, X22 of
//! plan/design/00-cross-area.md): the exact package set of the installed system, kept in the
//! `/etc` repository next to `/etc/apk/world` and committed with it.
//!
//! ```text
//! # world: alpine-base cryptsetup doas git htop
//! alpine-base=3.25.1-r0 Q1FY8KIsuboI9CUr7nj43mDWxGCjQ=
//! htop=3.5.3-r0 Q1...=
//! ```
//!
//! - the first line names the world file the set was resolved from, its entries sorted:
//!   a system whose world file and installed packages are both what the lock says is exactly
//!   as apk left it, which is how `rang apply` knows there is nothing to do without running
//!   anything;
//! - then one line per installed package, dependencies included (the set `apk info -v`
//!   prints): `name=version`, a blank, and the package's checksum as apk's own database of
//!   installed packages records it (the `C:` field, the value the repository index carries
//!   for that build of the package);
//! - the lines are sorted by their bytes and end in a newline: the same system always gives
//!   the same file.
//!
//! Only text is handled here; the files are read and written by `pkg`.
use std::collections::{BTreeMap, BTreeSet};

/// Where apk keeps its database of installed packages; the first that exists is read.
pub const DB_PATHS: [&str; 2] = ["/lib/apk/db/installed", "/usr/lib/apk/db/installed"];

const HEADER: &str = "# world:";

/// One installed package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pkg {
    pub name: String,
    pub version: String,
    pub checksum: String,
}

impl Pkg {
    fn line(&self) -> String {
        format!("{}={} {}", self.name, self.version, self.checksum)
    }
}

/// A lock file, read.
#[derive(Debug, PartialEq, Eq)]
pub struct WorldLock {
    /// The entries of the world file the set was resolved from, sorted.
    pub world: Vec<String>,
    /// The packages, in the order of the file.
    pub pkgs: Vec<Pkg>,
}

impl WorldLock {
    /// The lock file records exactly this world file (its entries, as `world_entries` gives
    /// them) and these packages: the system is as apk left it.
    pub fn records(&self, world: &[String], pkgs: &[Pkg]) -> bool {
        self.world == world && same_set(&self.pkgs, pkgs)
    }
}

fn name_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 256 && s.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'+' | b'-'))
}

fn version_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 256 && s.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'+' | b'-' | b'~'))
}

fn checksum_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 256 && s.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'/' | b'='))
}

/// The packages apk's database of installed packages (`db`, its text) lists. An entry
/// without a name, a version or a checksum, or with one that is not made of the characters
/// these are made of, is an error: the lock never holds a guess.
pub fn installed(db: &str) -> Result<Vec<Pkg>, String> {
    let mut pkgs = Vec::new();
    for entry in db.split("\n\n") {
        let field = |key: &str| entry.lines().find_map(|l| l.strip_prefix(key));
        let (name, version, checksum) = (field("P:"), field("V:"), field("C:"));
        if name.is_none() && version.is_none() && checksum.is_none() {
            if entry.trim().is_empty() {
                continue;
            }
            return Err("an entry without a package name".to_string());
        }
        let name = name.filter(|n| name_ok(n)).ok_or("an entry without a usable package name")?;
        let version = version.filter(|v| version_ok(v)).ok_or(format!("{name} has no usable version"))?;
        let checksum = checksum.filter(|c| checksum_ok(c)).ok_or(format!("{name} has no usable checksum"))?;
        pkgs.push(Pkg { name: name.to_string(), version: version.to_string(), checksum: checksum.to_string() });
    }
    if pkgs.is_empty() {
        return Err("no package is listed".to_string());
    }
    Ok(pkgs)
}

/// The entries of a world file, sorted, without those of the packages named in `without`.
/// `name_of` gives the package name of an entry (`pkg::world_name`).
pub fn world_entries(world: &str, without: &[String], name_of: fn(&str) -> &str) -> Vec<String> {
    let set: BTreeSet<&str> = world.split_whitespace().filter(|e| !without.iter().any(|n| n == name_of(e))).collect();
    set.into_iter().map(str::to_string).collect()
}

/// The lock file for a world (its entries, as `world_entries` gives them) and a package set.
pub fn render(world: &[String], pkgs: &[Pkg]) -> String {
    let mut lines: Vec<String> = pkgs.iter().map(Pkg::line).collect();
    lines.sort_unstable();
    lines.dedup();
    let mut text = String::from(HEADER);
    for e in world {
        text.push(' ');
        text.push_str(e);
    }
    text.push('\n');
    for l in &lines {
        text.push_str(l);
        text.push('\n');
    }
    text
}

/// Reads a lock file. Anything `render` would not have written is an error that names the
/// line: a lock file is never read as far as it goes, and never taken for an empty one.
pub fn parse(text: &str) -> Result<WorldLock, String> {
    if text.is_empty() {
        return Err("it is empty".to_string());
    }
    if !text.ends_with('\n') {
        return Err("it does not end with a newline".to_string());
    }
    let mut lines = text.lines();
    let world = lines.next().and_then(|l| l.strip_prefix(HEADER)).ok_or("line 1: not the \"# world:\" line")?;
    if !world.is_empty() && !world.starts_with(' ') {
        return Err("line 1: not the \"# world:\" line".to_string());
    }
    let world: Vec<String> = world.split_whitespace().map(str::to_string).collect();
    if world.windows(2).any(|w| w[0] >= w[1]) {
        return Err("line 1: the world entries are not sorted".to_string());
    }
    let mut pkgs = Vec::new();
    let mut last = "";
    for (i, line) in lines.enumerate() {
        let n = i + 2;
        let parts = line.split_once(' ').and_then(|(nv, sum)| nv.split_once('=').map(|(name, version)| (name, version, sum)));
        let Some((name, version, checksum)) = parts else {
            return Err(format!("line {n}: not \"name=version checksum\""));
        };
        if !name_ok(name) || !version_ok(version) || !checksum_ok(checksum) {
            return Err(format!("line {n}: not \"name=version checksum\""));
        }
        if line <= last {
            return Err(format!("line {n}: the lines are not sorted"));
        }
        if pkgs.last().is_some_and(|p: &Pkg| p.name == name) {
            return Err(format!("line {n}: {name} is listed twice"));
        }
        last = line;
        pkgs.push(Pkg { name: name.to_string(), version: version.to_string(), checksum: checksum.to_string() });
    }
    if pkgs.is_empty() {
        return Err("it lists no package".to_string());
    }
    Ok(WorldLock { world, pkgs })
}

/// The same set, whatever the order: what `render` would write for both is the same.
pub fn same_set(a: &[Pkg], b: &[Pkg]) -> bool {
    let lines = |p: &[Pkg]| p.iter().map(Pkg::line).collect::<BTreeSet<String>>();
    lines(a) == lines(b)
}

/// The names of the packages apk said it would remove (the output of `apk del --simulate`):
/// its `(1/2) Purging jq (1.8.2-r0)` lines.
pub fn purged(apk_output: &str) -> BTreeSet<String> {
    apk_output
        .lines()
        .filter(|l| l.starts_with('('))
        .filter_map(|l| l.split_once(") Purging "))
        .filter_map(|(_, rest)| rest.split_whitespace().next())
        .map(str::to_string)
        .collect()
}

/// What differs between two package sets, by name: the names only `after` has, the names
/// only `before` has, and the names both have in another version or build.
pub fn delta(before: &[Pkg], after: &[Pkg]) -> (Vec<String>, Vec<String>, Vec<String>) {
    let find = |set: &[Pkg], name: &str| set.iter().find(|p| p.name == name).cloned();
    let mut added: Vec<String> = after.iter().filter(|p| find(before, &p.name).is_none()).map(|p| p.name.clone()).collect();
    let mut removed: Vec<String> = before.iter().filter(|p| find(after, &p.name).is_none()).map(|p| p.name.clone()).collect();
    let mut changed: Vec<String> = after.iter().filter(|p| find(before, &p.name).is_some_and(|b| b != **p)).map(|p| p.name.clone()).collect();
    added.sort_unstable();
    removed.sort_unstable();
    changed.sort_unstable();
    (added, removed, changed)
}

/// What packages own under `/etc`, by apk's database, as the `/etc` repository names it:
/// files (`terminfo/x/xterm`) and directories (`terminfo/x`; `/etc` itself is not one of
/// them: every package that has anything there lists it).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Owned {
    pub files: BTreeSet<String>,
    pub dirs: BTreeSet<String>,
}

/// What the packages `names` own under `/etc`, by apk's database of installed packages
/// (`db`). In that database an entry lists its directories (`F:etc/terminfo/x`) and, after
/// each, the files in it (`R:xterm`).
pub fn etc_owned(db: &str, names: &BTreeSet<&str>) -> Owned {
    let mut owned = Owned::default();
    for entry in db.split("\n\n") {
        let name = entry.lines().find_map(|l| l.strip_prefix("P:")).unwrap_or("");
        if !names.contains(name) {
            continue;
        }
        // The directory the following R: lines are in, when it is /etc or below it.
        let mut dir: Option<&str> = None;
        for line in entry.lines() {
            if let Some(d) = line.strip_prefix("F:") {
                dir = match d.strip_prefix("etc") {
                    Some("") => Some(""),
                    Some(rest) => rest.strip_prefix('/'),
                    None => None,
                };
                if let Some(sub) = dir.filter(|sub| !sub.is_empty()) {
                    owned.dirs.insert(sub.to_string());
                }
            } else if let (Some(file), Some(d)) = (line.strip_prefix("R:"), dir) {
                owned.files.insert(if d.is_empty() { file.to_string() } else { format!("{d}/{file}") });
            }
        }
    }
    owned
}

/// Every file the packages `names` own, by apk's database of installed packages (`db`),
/// as paths below `/` without the leading slash (`bin/bash`, `etc/bash/bashrc`).
pub fn owned_paths(db: &str, names: &BTreeSet<&str>) -> BTreeSet<String> {
    let mut files = BTreeSet::new();
    for entry in db.split("\n\n") {
        let name = entry.lines().find_map(|l| l.strip_prefix("P:")).unwrap_or("");
        if !names.contains(name) {
            continue;
        }
        let mut dir = "";
        for line in entry.lines() {
            if let Some(d) = line.strip_prefix("F:") {
                dir = d;
            } else if let Some(file) = line.strip_prefix("R:") {
                files.insert(if dir.is_empty() { file.to_string() } else { format!("{dir}/{file}") });
            }
        }
    }
    files
}

/// The packages that hold no file, by apk's database (`db`; the installed size, `I:`): apk
/// installs one from the index alone and downloads nothing.
pub fn empty_pkgs(db: &str) -> BTreeSet<String> {
    let field = |entry: &str, key: &str| entry.lines().find_map(|l| l.strip_prefix(key)).map(str::to_string);
    db.split("\n\n").filter(|e| field(e, "I:").is_none_or(|size| size == "0")).filter_map(|e| field(e, "P:")).collect()
}

/// The packages apk could not install whole, by its database (`db`): marked there (`f:`)
/// with files (`f`) or their attributes (`x`) that could not be written. A script that
/// failed (`s`) is not among them: the package is there.
pub fn broken_pkgs(db: &str) -> BTreeSet<String> {
    let field = |entry: &str, key: &str| entry.lines().find_map(|l| l.strip_prefix(key)).map(str::to_string);
    db.split("\n\n").filter(|e| field(e, "f:").is_some_and(|marks| marks.contains(['f', 'x']))).filter_map(|e| field(e, "P:")).collect()
}

/// Mode, owner and group of the files packages own under `/etc`, by apk's database (`db`:
/// the `a:` line after a file's, or root's own and 0644), as the repository names them.
pub fn etc_modes(db: &str) -> BTreeMap<String, (u32, u32, u32)> {
    let mut modes = BTreeMap::new();
    for entry in db.split("\n\n") {
        let mut dir: Option<&str> = None;
        let mut last = String::new();
        for line in entry.lines() {
            if let Some(d) = line.strip_prefix("F:") {
                dir = if d == "etc" { Some("") } else { d.strip_prefix("etc/") };
            } else if let (Some(file), Some(d)) = (line.strip_prefix("R:"), dir) {
                last = if d.is_empty() { file.to_string() } else { format!("{d}/{file}") };
                modes.insert(last.clone(), (0o644, 0, 0));
            } else if let (Some(acl), Some(_)) = (line.strip_prefix("a:"), dir) {
                let mut parts = acl.split(':');
                let (uid, gid, mode) = (parts.next(), parts.next(), parts.next());
                let mode = mode.and_then(|m| u32::from_str_radix(m, 8).ok());
                if let (Some(Ok(uid)), Some(Ok(gid)), Some(mode)) = (uid.map(str::parse), gid.map(str::parse), mode) {
                    modes.insert(last.clone(), (mode & 0o7777, uid, gid));
                }
            }
        }
    }
    modes
}

/// The package, as `name-version`, of an entry of apk's store of package scripts
/// (`bash-5.3-r0.<checksum>.post-install`: the scripts of install, upgrade and removal, and
/// the trigger).
pub fn script_package(entry: &str) -> Option<&str> {
    let (rest, _phase) = entry.trim().rsplit_once('.')?;
    let (package, _checksum) = rest.rsplit_once('.')?;
    Some(package).filter(|p| !p.is_empty())
}

/// The files of a tar archive (`tar`, not compressed), name and content, in its order.
/// Enough of the format for apk's store of package scripts: plain files, names in the
/// header (with its prefix field), in a long-name entry or in an extended header before
/// the file. Anything else is passed over; a damaged archive gives what came before the
/// damage.
pub fn tar_entries(tar: &[u8]) -> Vec<(String, Vec<u8>)> {
    const BLOCK: usize = 512;
    let text = |bytes: &[u8]| {
        let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
        String::from_utf8_lossy(&bytes[..end]).into_owned()
    };
    let mut entries = Vec::new();
    let mut named: Option<String> = None;
    let mut at = 0;
    while let Some(header) = tar.get(at..at + BLOCK) {
        at += BLOCK;
        if header.iter().all(|b| *b == 0) {
            continue;
        }
        let Ok(size) = usize::from_str_radix(text(&header[124..136]).trim(), 8) else { break };
        let Some(data) = at.checked_add(size).and_then(|end| tar.get(at..end)) else { break };
        at += size.div_ceil(BLOCK) * BLOCK;
        match header[156] {
            b'L' => named = Some(text(data)),
            b'x' => named = pax_path(data).or(named),
            b'g' => {}
            b'0' | 0 => {
                let name = named.take().unwrap_or_else(|| match (text(&header[345..500]), text(&header[..100])) {
                    (prefix, name) if prefix.is_empty() => name,
                    (prefix, name) => format!("{prefix}/{name}"),
                });
                entries.push((name, data.to_vec()));
            }
            _ => named = None,
        }
    }
    entries
}

/// The `path` record of a tar extended header (records are `<length> <key>=<value>\n`).
fn pax_path(mut records: &[u8]) -> Option<String> {
    while !records.is_empty() {
        let space = records.iter().position(|b| *b == b' ')?;
        let len: usize = std::str::from_utf8(&records[..space]).ok()?.parse().ok()?;
        let record = records.get(space + 1..len)?;
        if let Some(value) = record.strip_prefix(b"path=") {
            return Some(String::from_utf8_lossy(value.strip_suffix(b"\n").unwrap_or(value)).into_owned());
        }
        records = &records[len..];
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const DB: &str = "C:Q1fxg/t+GqwBxHOPY6LeAUU2u7fNI=\nP:alpine-baselayout\nV:3.8.0-r0\nA:x86_64\nD:alpine-baselayout-data=3.8.0-r0 /bin/sh\nF:etc\nR:motd\nZ:Q1SLkS9hBidUbPwwrw+XR0Whv3ww8=\n\n\
                      C:Q1g+VjkMb0zFtt7b4/WzaSolH3rdo=\nP:alpine-baselayout-data\nV:3.8.0-r0\nA:x86_64\n\n\
                      C:Q1QrYzUfRUItYqThejjfw5MsQtCQM=\nP:apk-tools\nV:3.0.12-r0\nA:x86_64\n\n";

    fn pkg(name: &str, version: &str, checksum: &str) -> Pkg {
        Pkg { name: name.to_string(), version: version.to_string(), checksum: checksum.to_string() }
    }

    fn name_of(e: &str) -> &str {
        e.split(['=', '<', '>', '~', '@']).next().unwrap_or(e)
    }

    fn strings(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_database_gives_name_version_and_checksum() {
        let got = installed(DB).unwrap();
        assert_eq!(
            got,
            [
                pkg("alpine-baselayout", "3.8.0-r0", "Q1fxg/t+GqwBxHOPY6LeAUU2u7fNI="),
                pkg("alpine-baselayout-data", "3.8.0-r0", "Q1g+VjkMb0zFtt7b4/WzaSolH3rdo="),
                pkg("apk-tools", "3.0.12-r0", "Q1QrYzUfRUItYqThejjfw5MsQtCQM="),
            ]
        );
    }

    #[test]
    fn a_database_that_cannot_be_trusted_is_an_error() {
        assert!(installed("").is_err());
        assert!(installed("\n\n").is_err());
        assert!(installed("P:htop\nV:3.5.3-r0\n\n").unwrap_err().contains("htop has no usable checksum"));
        assert!(installed("C:Q1abc=\nP:htop\n\n").unwrap_err().contains("htop has no usable version"));
        assert!(installed("C:Q1abc=\nV:1\n\n").is_err());
        assert!(installed("C:Q1abc=\nP:a b\nV:1\n\n").is_err());
        assert!(installed("C:Q1 abc=\nP:htop\nV:1\n\n").is_err());
        assert!(installed("X:what\n\n").is_err());
    }

    #[test]
    fn the_lock_is_sorted_and_reads_back() {
        let pkgs = installed(DB).unwrap();
        let world = world_entries("apk-tools\nalpine-baselayout\n", &[], name_of);
        let text = render(&world, &pkgs);
        assert_eq!(
            text,
            "# world: alpine-baselayout apk-tools\n\
             alpine-baselayout-data=3.8.0-r0 Q1g+VjkMb0zFtt7b4/WzaSolH3rdo=\n\
             alpine-baselayout=3.8.0-r0 Q1fxg/t+GqwBxHOPY6LeAUU2u7fNI=\n\
             apk-tools=3.0.12-r0 Q1QrYzUfRUItYqThejjfw5MsQtCQM=\n"
        );
        let mut sorted: Vec<&str> = text.lines().skip(1).collect();
        sorted.sort_unstable();
        assert_eq!(sorted, text.lines().skip(1).collect::<Vec<_>>());
        let lock = parse(&text).unwrap();
        assert_eq!(lock.world, ["alpine-baselayout", "apk-tools"]);
        assert!(same_set(&lock.pkgs, &pkgs));
        // the same set in another order gives the same file
        let mut reversed = pkgs.clone();
        reversed.reverse();
        assert_eq!(render(&world, &reversed), text);
        assert_eq!(render(&lock.world, &lock.pkgs), text);
    }

    #[test]
    fn world_entries_are_sorted_and_leave_the_tries_out() {
        assert_eq!(world_entries("jq\nhtop>3\n\nalpine-base\nhtop>3\n", &[], name_of), ["alpine-base", "htop>3", "jq"]);
        assert_eq!(world_entries("jq\nhtop>3\nalpine-base\n", &strings(&["jq", "htop"]), name_of), ["alpine-base"]);
        assert!(world_entries("", &[], name_of).is_empty());
    }

    #[test]
    fn a_malformed_lock_is_an_error_and_never_an_empty_one() {
        let good = "# world: htop\nhtop=3.5.3-r0 Q1abc=\nlsof=4.99.7-r0 Q1def=\n";
        assert!(parse(good).is_ok());
        for (bad, why) in [
            ("", "it is empty"),
            ("\n", "line 1"),
            ("# world: htop\n", "no package"),
            ("htop=3.5.3-r0 Q1abc=\n", "line 1"),
            ("# world:htop\nhtop=3.5.3-r0 Q1abc=\n", "line 1"),
            ("# world: jq htop\nhtop=3.5.3-r0 Q1abc=\n", "not sorted"),
            ("# world: htop\nhtop=3.5.3-r0 Q1abc=", "newline"),
            ("# world: htop\nhtop=3.5.3-r0\n", "line 2"),
            ("# world: htop\nhtop 3.5.3-r0 Q1abc=\n", "line 2"),
            ("# world: htop\nhtop=3.5.3-r0 Q1abc= extra\n", "line 2"),
            ("# world: htop\nhtop=3.5.3-r0  Q1abc=\n", "line 2"),
            ("# world: htop\nhtop=3.5.3-r0 Q1abc=\n\n", "line 3"),
            ("# world: htop\nlsof=4.99.7-r0 Q1def=\nhtop=3.5.3-r0 Q1abc=\n", "line 3: the lines are not sorted"),
            ("# world: htop\nhtop=3.5.3-r0 Q1abc=\nhtop=3.5.3-r0 Q1abc=\n", "line 3"),
            ("# world: htop\nhtop=3.5.3-r0 Q1abc=\nhtop=3.5.4-r0 Q1abd=\n", "listed twice"),
            ("# world: htop\nhtop=3.5.3-r0 Q1abc=\n# a comment\n", "line 3"),
            ("# world: htop\nht;op=3.5.3-r0 Q1abc=\n", "line 2"),
        ] {
            let e = parse(bad).unwrap_err();
            assert!(e.contains(why), "{bad:?}: {e}");
            assert!(!e.contains('\n'), "{e:?}");
        }
        // a world file with nothing in it is still a world
        assert!(parse("# world:\nhtop=3.5.3-r0 Q1abc=\n").unwrap().world.is_empty());
    }

    #[test]
    fn purged_names_come_from_apks_own_lines() {
        let out = "(1/2) Purging jq (1.8.2-r0)\n(2/2) Purging oniguruma (6.9.10-r0)\nOK: 9261 KiB in 20 packages\n";
        assert_eq!(purged(out).into_iter().collect::<Vec<_>>(), ["jq", "oniguruma"]);
        assert!(purged("OK: 9261 KiB in 20 packages\n").is_empty());
        assert!(purged("(1/1) Installing tree (2.3.2-r0)\n").is_empty());
    }

    #[test]
    fn delta_names_what_came_went_and_changed() {
        let before = [pkg("a", "1", "Q1a="), pkg("b", "1", "Q1b="), pkg("c", "1", "Q1c=")];
        let after = [pkg("a", "1", "Q1a="), pkg("c", "2", "Q1d="), pkg("d", "1", "Q1e=")];
        assert_eq!(delta(&before, &after), (strings(&["d"]), strings(&["b"]), strings(&["c"])));
        assert_eq!(delta(&before, &before), (vec![], vec![], vec![]));
        assert!(same_set(&before, &before) && !same_set(&before, &after));
    }

    #[test]
    fn what_named_packages_own_under_etc() {
        let db = "C:Q1aaaa=\nP:bash\nV:5.3-r0\nF:bin\nR:bash\nF:etc\nF:etc/bash\nR:bashrc\nZ:Q1x=\nF:etc/profile.d\nR:00-bashrc.sh\nF:usr/etcetera\nR:not-etc\nF:etcetera\nR:neither\n\n\
                  C:Q1bbbb=\nP:alpine-baselayout\nV:3.8.0-r0\nF:etc\nR:motd\nR:shells\nF:etc/apk\nM:0:0:755\nR:arch\n\n\
                  C:Q1cccc=\nP:ca-certificates\nV:1-r0\nF:etc\nR:ca-certificates.conf\nF:etc/ssl\nF:etc/ssl/certs\nF:usr/bin\nR:update-ca-certificates\n\n\
                  C:Q1dddd=\nP:tree\nV:2.2-r0\nF:usr/bin\nR:tree\n\n";
        let of = |names: &[&str]| etc_owned(db, &names.iter().copied().collect());
        let list = |set: &BTreeSet<String>| set.iter().cloned().collect::<Vec<_>>();
        assert_eq!(list(&of(&["bash"]).files), ["bash/bashrc", "profile.d/00-bashrc.sh"]);
        assert_eq!(list(&of(&["bash"]).dirs), ["bash", "profile.d"]);
        assert_eq!(list(&of(&["alpine-baselayout"]).files), ["apk/arch", "motd", "shells"]);
        // /etc itself is nobody's directory; a directory with no file of the package is one
        assert_eq!(list(&of(&["alpine-baselayout"]).dirs), ["apk"]);
        assert_eq!(list(&of(&["ca-certificates"]).files), ["ca-certificates.conf"]);
        assert_eq!(list(&of(&["ca-certificates"]).dirs), ["ssl", "ssl/certs"]);
        assert_eq!(list(&of(&["bash", "tree"]).files), ["bash/bashrc", "profile.d/00-bashrc.sh"]);
        assert_eq!(of(&["tree"]), Owned::default());
        assert_eq!(of(&["no-such-package"]), Owned::default());
        assert_eq!(of(&[]), Owned::default());
    }

    #[test]
    fn every_path_named_packages_own() {
        let db = "P:bash\nV:5.3\nF:bin\nR:bash\nF:etc\nF:etc/bash\nR:bashrc\nF:etc/profile.d\nR:00-bashrc.sh\n\nP:other\nF:etc\nR:motd\nF:usr/bin\nR:other\n";
        let own: Vec<String> = owned_paths(db, &["bash"].into_iter().collect()).into_iter().collect();
        assert_eq!(own, ["bin/bash", "etc/bash/bashrc", "etc/profile.d/00-bashrc.sh"]);
        assert!(owned_paths(db, &BTreeSet::new()).is_empty());
    }

    #[test]
    fn the_package_of_a_script() {
        assert_eq!(script_package("bash-5.3.9-r2.X1ab25d34a75da4b2922d578a9d9e0867cf7c7be0c.post-install"), Some("bash-5.3.9-r2"));
        assert_eq!(script_package("busybox-1.38.0-r9.Q1BxzC9zo4BrORZKDsIMwBQ6LHFXA=.trigger\n"), Some("busybox-1.38.0-r9"));
        assert_eq!(script_package("not-an-entry"), None);
        assert_eq!(script_package(".x.y"), None);
        assert_eq!(script_package(""), None);
    }

    // One header block of a tar archive, and the data blocks after it.
    fn tar_file(name: &str, kind: u8, data: &[u8]) -> Vec<u8> {
        let mut block = vec![0u8; 512];
        block[..name.len()].copy_from_slice(name.as_bytes());
        block[124..135].copy_from_slice(format!("{:011o}", data.len()).as_bytes());
        block[156] = kind;
        block.extend_from_slice(data);
        block.resize(512 + data.len().div_ceil(512) * 512, 0);
        block
    }

    #[test]
    fn the_files_of_a_tar_archive() {
        let long = format!("{}.post-install", "p".repeat(120));
        let mut tar = tar_file("bash-5.3-r0.X1ab.post-install", b'0', b"#!/bin/sh\nadd-shell '/bin/bash'\n");
        tar.extend(tar_file("a-directory/", b'5', b""));
        tar.extend(tar_file("empty-1-r0.X1cd.trigger", 0, b""));
        tar.extend(tar_file("././@LongLink", b'L', format!("{long}\0").as_bytes()));
        tar.extend(tar_file("cut-short", b'0', b"long"));
        let record = "path=pax-1-r0.X1ef.pre-install\n";
        tar.extend(tar_file("PaxHeader", b'x', format!("{} {record}", record.len() + 3).as_bytes()));
        tar.extend(tar_file("ignored-name", b'0', &[b'x'; 600]));
        tar.extend(vec![0u8; 1024]);
        let entries = tar_entries(&tar);
        let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["bash-5.3-r0.X1ab.post-install", "empty-1-r0.X1cd.trigger", long.as_str(), "pax-1-r0.X1ef.pre-install"]);
        assert_eq!(entries[0].1, b"#!/bin/sh\nadd-shell '/bin/bash'\n");
        assert_eq!((entries[1].1.len(), entries[2].1.as_slice(), entries[3].1.len()), (0, b"long".as_slice(), 600));
        // the prefix field of the header is the directory of the name
        let mut split = tar_file("name", b'0', b"x");
        split[345..351].copy_from_slice(b"prefix");
        assert_eq!(tar_entries(&split)[0].0, "prefix/name");
        // a damaged archive: what came before the damage, and no panic
        let mut cut = tar_file("whole", b'0', b"1");
        cut.extend(&tar_file("cut", b'0', &[b'y'; 600])[..700]);
        assert_eq!(tar_entries(&cut).len(), 1);
        let mut bad = tar_file("whole", b'0', b"1");
        bad.extend(vec![b'z'; 512]);
        assert_eq!(tar_entries(&bad).len(), 1);
        assert!(tar_entries(b"").is_empty() && tar_entries(&[0u8; 100]).is_empty());
    }

    #[test]
    fn what_the_database_says_of_a_package_and_its_files() {
        let db = "C:Q1a=\nP:alpine-base\nV:1\nI:0\n\nC:Q1b=\nP:doas\nV:1\nI:90112\nF:etc\nM:0:0:755\nR:doas.conf\na:0:42:640\nZ:Q1x=\nR:motd\nZ:Q1y=\nF:usr/bin\nR:doas\na:0:0:4755\nf:f\n\nC:Q1c=\nP:s\nV:1\nI:4\nF:etc/s\nR:s.sh\na:0:0:755\nf:s\n\n";
        assert_eq!(empty_pkgs(db), BTreeSet::from(["alpine-base".to_string()]));
        assert_eq!(broken_pkgs(db), BTreeSet::from(["doas".to_string()]));
        let modes = etc_modes(db);
        let got: Vec<(&str, u32, u32, u32)> = modes.iter().map(|(p, m)| (p.as_str(), m.0, m.1, m.2)).collect();
        assert_eq!(got, [("doas.conf", 0o640, 0, 42), ("motd", 0o644, 0, 0), ("s/s.sh", 0o755, 0, 0)]);
    }
}
