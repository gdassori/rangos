//! The packages kept on the disk for `rang rollback` (T05.12, X22): the `.apk` files of the
//! last generations, in apk's own cache, `/var/cache/apk`.
//!
//! apk puts a package there when it installs one (`--cache-packages`, and the link
//! `/etc/apk/cache` for an apk that is run by hand). After each operation `keep` removes the
//! packages that neither the running system nor one of the last `KEEP` package sets has.
//! Only `.apk` files are ever removed; the indexes next to them are apk's.
//!
//! What was removed from there otherwise (by hand, or to make room on a full disk) is not
//! downloaded again: `rang generations` says which generations need the network, and `rang
//! rollback` names the packages.
use super::{git_out, installed_db, pkgs_of, Command, Io, Path, PathBuf, Pkg, Stdio, LOCK_REL};
use crate::worldlock;
use std::collections::BTreeSet;

pub(super) const DIR: &str = "/var/cache/apk";
/// How many package sets are kept (X22: N, 3 by default).
pub(super) const KEEP: usize = 3;
/// What the kept packages take at most (D05.1, `APK_CACHE_MAX`).
const MAX: u64 = 2 << 30;
/// The name apk gives a package in its cache, for `apk fetch`: that of `file_name`.
const NAME_SPEC: &str = "${name}-${version}.${hash:8}.apk";

/// The name of the package's file in apk's cache: `<name>-<version>.<the first four bytes
/// of its checksum, in hexadecimal>.apk`. The checksum is `Q1` or `Q2` and base64.
pub(super) fn file_name(p: &Pkg) -> Option<String> {
    let digits = p.checksum.strip_prefix("Q1").or_else(|| p.checksum.strip_prefix("Q2"))?;
    let mut bits: u64 = 0;
    for c in digits.bytes().take(6) {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | u64::from(v);
    }
    (digits.len() >= 6).then(|| format!("{}-{}.{:08x}.apk", p.name, p.version, bits >> 4))
}

/// The files to keep, and how many of `sets` they are: those of `sets[0]`, the running
/// system, and of the generations after it, newest first, for as long as all of them
/// together take no more than `max` bytes. A set that does not fit is left out whole, and
/// so is what is older: half a generation is of no use. `size`: of a file, if it is there.
fn kept(sets: &[Vec<Pkg>], size: &dyn Fn(&str) -> Option<u64>, max: u64) -> (BTreeSet<String>, usize) {
    let mut keep: BTreeSet<String> = BTreeSet::new();
    let mut total = 0;
    for (n, set) in sets.iter().enumerate() {
        let more: BTreeSet<String> = set.iter().filter_map(file_name).filter(|f| !keep.contains(f)).collect();
        total += more.iter().filter_map(|f| size(f)).sum::<u64>();
        if total > max {
            return (keep, n);
        }
        keep.extend(more);
    }
    (keep, sets.len())
}

/// The package sets of the last generations, newest first: at most `KEEP` different ones. A
/// commit that changes no package is no other set, so that edits of `/etc` do not push
/// packages out. A lock file that cannot be read as one is passed over.
fn last_sets() -> Result<Vec<Vec<Pkg>>, String> {
    let commits = git_out(&["--no-optional-locks", "log", "--first-parent", "--format=%H", "--", LOCK_REL])?;
    let mut sets: Vec<Vec<Pkg>> = Vec::new();
    for commit in String::from_utf8_lossy(&commits).lines() {
        let Ok(text) = git_out(&["show", &format!("{commit}:{LOCK_REL}")]) else { continue };
        let Ok(lock) = worldlock::parse(&String::from_utf8_lossy(&text)) else { continue };
        if !sets.iter().any(|s| worldlock::same_set(s, &lock.pkgs)) {
            sets.push(lock.pkgs);
        }
        if sets.len() == KEEP {
            break;
        }
    }
    Ok(sets)
}

/// The packages in the cache, by the names of their files.
pub(super) fn files() -> BTreeSet<String> {
    let entries = std::fs::read_dir(DIR).into_iter().flatten().flatten();
    entries.filter(|e| e.file_type().is_ok_and(|t| t.is_file())).filter_map(|e| e.file_name().into_string().ok()).filter(|n| n.ends_with(".apk")).collect()
}

/// Asks the repositories which packages they have now. False when one did not answer: what
/// apk goes by then is what it knew before. `more`: as for `fetch`.
pub(super) fn refresh(more: &[&str]) -> bool {
    let o = Command::new("apk").args(["--wait", "60"]).args(more).arg("update").stdin(Stdio::null()).output();
    o.is_ok_and(|o| !super::index_unreachable(&String::from_utf8_lossy(&[o.stdout, o.stderr].concat())))
}

/// Asks apk for packages, as `name=version`, into `dir`, under the names of the cache.
/// `more`: arguments before that. `Err` is what apk said; it fetches all of them or none.
pub(super) fn fetch(more: &[&str], pkgs: &[&Pkg], dir: &Path) -> Result<(), String> {
    let o = Command::new("apk")
        .args(["--quiet", "--wait", "60"])
        .args(more)
        .args(["fetch", "--pkgname-spec", NAME_SPEC, "--output"])
        .arg(dir)
        .args(pkgs.iter().map(|p| format!("{}={}", p.name, p.version)))
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run apk: {e}"))?;
    if o.status.success() {
        return Ok(());
    }
    Err(format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

/// After an operation, under its lock: the cache holds the packages of the last generations
/// and no others. `before`: what was installed when it began. The operation is done
/// whatever happens here; what could not be kept is said, by `who`.
pub(super) fn keep(who: &str, before: &[Pkg], io: &mut Io) {
    let tidied = (|| -> Result<(), String> {
        let db = installed_db()?;
        let installed = pkgs_of(&db)?;
        // apk installs a package that holds no file from the index alone and downloads
        // nothing: such a package, when it is new, is fetched for the cache.
        let empty = worldlock::empty_pkgs(&db);
        let there = files();
        let new: Vec<&Pkg> = installed.iter().filter(|p| empty.contains(&p.name) && !before.contains(p) && file_name(p).is_some_and(|f| !there.contains(&f))).collect();
        if !new.is_empty() {
            if let Err(said) = fetch(&[], &new, Path::new(DIR)) {
                let names: Vec<&str> = new.iter().map(|p| p.name.as_str()).collect();
                io.fail(&format!("{who}: note: {} could not be kept for a later rang rollback without a network ({})", names.join(" "), super::printable(said.trim())));
            }
        }
        let mut sets = vec![installed];
        sets.extend(last_sets()?);
        let size = |f: &str| std::fs::symlink_metadata(Path::new(DIR).join(f)).ok().map(|m| m.len());
        let (keep, fit) = kept(&sets, &size, MAX);
        if fit < sets.len() {
            io.say(&format!("{who}: the packages of the last {KEEP} generations take more than {} MiB: those of the older ones are not kept, rang rollback needs the network for them (rang generations)", MAX >> 20));
        }
        for f in files().difference(&keep) {
            std::fs::remove_file(Path::new(DIR).join(f)).map_err(|e| format!("cannot remove {f}: {e}"))?;
        }
        Ok(())
    })();
    if let Err(e) = tidied {
        io.fail(&format!("{who}: note: {DIR} was not tidied: {e}"));
    }
}

/// Which of `pkgs` are, in `dir`, what their checksums say, whole and signed with a key of
/// `keys` (the system's when `None`). Nothing is concluded from a file's name: apk checks the
/// signature and the content of each, and says which package it is.
pub(super) fn verified<'a>(pkgs: &[&'a Pkg], dir: &Path, keys: Option<&Path>) -> Result<Vec<&'a Pkg>, String> {
    let mut there: Vec<(&Pkg, PathBuf)> = pkgs.iter().filter_map(|p| Some((*p, dir.join(file_name(p)?)))).filter(|(_, f)| f.is_file()).collect();
    if there.is_empty() {
        return Ok(Vec::new());
    }
    let apk = |words: &[&str]| {
        let mut c = Command::new("apk");
        if let Some(keys) = keys {
            c.arg("--keys-dir").arg(keys);
        }
        c.arg("--no-network").args(words).stdin(Stdio::null()).stderr(Stdio::null());
        c
    };
    let failed = |e: std::io::Error| format!("cannot run apk: {e}");
    let said = apk(&["verify"]).args(there.iter().map(|(_, f)| f)).output().map_err(failed)?;
    let said = String::from_utf8_lossy(&said.stdout).into_owned();
    there.retain(|(_, f)| said.lines().any(|l| l.strip_suffix(": OK") == f.to_str()));
    if there.is_empty() {
        return Ok(Vec::new());
    }
    let index = dir.join(format!("{}.tar.gz", super::one_time("index")?));
    let made = apk(&["index", "--output"]).arg(&index).args(there.iter().map(|(_, f)| f)).stdout(Stdio::null()).status().map_err(failed)?;
    let unpacked = Command::new("gzip").arg("-dc").arg(&index).stdin(Stdio::null()).stderr(Stdio::null()).output();
    let _ = std::fs::remove_file(&index);
    let text = unpacked.ok().filter(|o| made.success() && o.status.success()).and_then(|o| worldlock::tar_entries(&o.stdout).into_iter().find(|(name, _)| name == "APKINDEX"));
    let (_, text) = text.ok_or("apk could not say which packages the files are (apk index)")?;
    let are = worldlock::installed(&String::from_utf8_lossy(&text))?;
    Ok(there.into_iter().map(|(p, _)| p).filter(|p| are.contains(p)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(name: &str, checksum: &str) -> Pkg {
        Pkg { name: name.to_string(), version: "1-r0".to_string(), checksum: checksum.to_string() }
    }

    // The two are what apk 3.0.12 has written into its cache.
    #[test]
    fn a_package_has_the_name_apk_gives_it_in_its_cache() {
        let tree = Pkg { name: "tree".to_string(), version: "2.3.2-r0".to_string(), checksum: "Q1jwVtrk6Yt0pFvOxti7X4WCbL8ng=".to_string() };
        assert_eq!(file_name(&tree).as_deref(), Some("tree-2.3.2-r0.8f056dae.apk"));
        let jq = Pkg { name: "jq".to_string(), version: "1.8.2-r0".to_string(), checksum: "Q1OK5Hl8v14vKHdsN1VXPzzvzea+w=".to_string() };
        assert_eq!(file_name(&jq).as_deref(), Some("jq-1.8.2-r0.38ae4797.apk"));
        for bad in ["", "Q1", "Q1abcde", "Q1ab=def", "X1OK5Hl8v14v"] {
            assert_eq!(file_name(&p("a", bad)), None, "{bad}");
        }
    }

    #[test]
    fn the_sets_that_fit_are_kept_whole_and_newest_first() {
        let (a, b, c, d) = (p("a", "Q1AAAAAAA="), p("b", "Q1BBBBBBB="), p("c", "Q1CCCCCCC="), p("d", "Q1DDDDDDD="));
        let sets = [vec![a.clone(), b.clone()], vec![a.clone(), c.clone()], vec![d.clone(), a.clone()]];
        let names = |pkgs: &[&Pkg]| pkgs.iter().map(|p| file_name(p).unwrap()).collect::<BTreeSet<_>>();
        let size = |_: &str| Some(10);
        assert_eq!(kept(&sets, &size, 40), (names(&[&a, &b, &c, &d]), 3));
        // a is counted once; the third set is over the bound
        assert_eq!(kept(&sets, &size, 39), (names(&[&a, &b, &c]), 2));
        assert_eq!(kept(&sets, &size, 20), (names(&[&a, &b]), 1));
        assert_eq!(kept(&sets, &size, 19), (BTreeSet::new(), 0));
        // a file that is not there takes nothing
        assert_eq!(kept(&sets, &|_| None, 0).1, 3);
    }
}
