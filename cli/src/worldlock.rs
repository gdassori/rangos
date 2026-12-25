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
use std::collections::BTreeSet;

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

/// The packages that have a script of their own (install, upgrade, removal, trigger), as
/// `name-version`, from the list of apk's store of package scripts (`listing`: one entry a
/// line, `bash-5.3-r0.<checksum>.post-install`). Only such a package can have written
/// something under `/etc` that it does not own file by file.
pub fn scripted(listing: &str) -> BTreeSet<String> {
    listing
        .lines()
        .filter_map(|entry| entry.trim().rsplit_once('.'))
        .filter_map(|(rest, _phase)| rest.rsplit_once('.'))
        .map(|(package, _checksum)| package.to_string())
        .filter(|package| !package.is_empty())
        .collect()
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
    fn the_packages_that_have_scripts() {
        let listing = "bash-5.3.9-r2.X1ab25d34a75da4b2922d578a9d9e0867cf7c7be0c.post-install\n\
                       bash-5.3.9-r2.X1ab25d34a75da4b2922d578a9d9e0867cf7c7be0c.pre-deinstall\n\
                       busybox-1.38.0-r9.Q1BxzC9zo4BrORZKDsIMwBQ6LHFXA=.trigger\n\
                       ca-certificates-20261020-r0.X13895bfd4da07197f89409cd5bec6db724650bc1f.post-deinstall\n\
                       not-an-entry\n\n";
        let have: Vec<String> = scripted(listing).into_iter().collect();
        assert_eq!(have, ["bash-5.3.9-r2", "busybox-1.38.0-r9", "ca-certificates-20261020-r0"]);
        assert!(scripted("").is_empty());
    }
}
