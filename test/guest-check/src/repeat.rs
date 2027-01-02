//! T10.15 (ruling 1.32, X22): what the repository of `/etc` says is enough to have a machine again.
//! test/rebuild.py starts the machines, each with one small disk more, the notes, which goes from one
//! to the next; what is done in them, and every check, is here:
//!
//! - `repeat-first`, on the live medium with two blank disks: machine A on the first of them;
//! - `repeat-change`, at the start of A: what it is, three changes by `ao`, what it is then, and its
//!   repository as two bundles: the whole, and one that ends with the first generation;
//! - `repeat-back`, at a start of A without a network card: `rang rollback` to the first generation;
//! - `repeat-again`, on the medium: machine B from the whole bundle, and machine C, in the place of
//!   A, from that of the first generation;
//! - `repeat-compare <B or C>`, at the start of each: B with A as it was changed, C with A rolled back;
//! - `repeat-report <directory> <file>`, where the test was started: the table for the pages of the
//!   run, out of what the others printed.
//!
//! Compared are the packages, every file of a package outside `/etc` by its content, mode and owner,
//! and every file of `/etc`. Not compared: what a program has written elsewhere, as below `/var`, and
//! the boot image, which has the id of its own disk in it. The clauses of the Done-check start
//! "Done-check".
use crate::machine::{root, run};
use crate::rebuild::{answers, blank, differ, entries, erase, install, product, read, write, Entry, NEW, OLD};
use crate::Report;
use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

const NOTES: &str = "/tmp/notes";
const WHOLE: &str = "etc.bundle";
const FIRST: &str = "first.bundle";
/// Where apk keeps what is installed, as its versions have it.
const DB: [&str; 2] = ["/lib/apk/db/installed", "/usr/lib/apk/db/installed"];
/// A package with files alone, and one with accounts, a service and settings of its own.
const ADDED: [&str; 2] = ["jq", "nginx"];
/// One of the installer's own packages.
const TAKEN: &str = "age";

/// The disk that goes from one machine to the next, mounted until `shut`.
struct Notes;

impl Notes {
    /// By its serial number (`NOTES` of test/rebuild.py): its name is not the same everywhere.
    fn disk() -> Result<String, String> {
        let all = std::fs::read_dir("/sys/block").map_err(|e| format!("/sys/block: {e}"))?;
        let mut names = all.flatten().map(|e| e.file_name().to_string_lossy().into_owned());
        let found = names.find(|n| read(format!("/sys/block/{n}/serial")).is_ok_and(|s| s.trim() == "notes"));
        found.map(|n| format!("/dev/{n}")).ok_or("the disk of the notes is not there".into())
    }

    fn open() -> Result<Notes, String> {
        std::fs::create_dir_all(NOTES).map_err(|e| format!("{NOTES}: {e}"))?;
        root(&["mount", "-t", "ext4", &Notes::disk()?, NOTES])?;
        Ok(Notes)
    }

    fn path(&self, name: &str) -> String {
        format!("{NOTES}/{name}")
    }

    /// The machine is switched off without a word: all of it is on the disks before that.
    fn shut(self) -> Result<(), String> {
        root(&["umount", NOTES])?;
        root(&["sync"]).map(drop)
    }
}

/// The files of packages, out of apk's database, but for those of `/etc`.
fn owned(db: &str) -> Vec<String> {
    let mut dir = "";
    let mut files = Vec::new();
    for line in db.lines() {
        if let Some(d) = line.strip_prefix("F:") {
            dir = d;
        } else if let Some(f) = line.strip_prefix("R:") {
            if dir != "etc" && !dir.starts_with("etc/") {
                files.push(if dir.is_empty() { f.to_string() } else { format!("{dir}/{f}") });
            }
        }
    }
    files.sort_unstable();
    files.dedup();
    files
}

/// The sums of these files, in their order.
fn sums(paths: &[String]) -> Result<Vec<String>, String> {
    let mut all = Vec::new();
    for part in paths.chunks(400) {
        let argv: Vec<&str> = ["sha256sum", "--"].into_iter().chain(part.iter().map(String::as_str)).collect();
        // A name with a backslash in it has one before its sum.
        let said = root(&argv)?;
        let found: Vec<String> = said.lines().map(|l| l.trim_start_matches('\\').chars().take(64).collect()).collect();
        if found.len() != part.len() {
            return Err(format!("{} sums of {} files", found.len(), part.len()));
        }
        all.extend(found);
    }
    Ok(all)
}

/// A line for each file of a package: what it is, then its path.
fn package_files() -> Result<String, String> {
    let db = DB.iter().find(|p| Path::new(p).exists()).ok_or("no database of apk")?;
    let (mut lines, mut real, mut about) = (Vec::new(), Vec::new(), Vec::new());
    for name in owned(&read(db)?) {
        let path = format!("/{name}");
        match std::fs::symlink_metadata(&path) {
            Err(_) => lines.push(format!("missing {path}")),
            Ok(m) if m.is_symlink() => lines.push(format!("link:{} {path}", std::fs::read_link(&path).map_err(|e| format!("{path}: {e}"))?.display())),
            Ok(m) => {
                about.push(format!("{:o}:{}:{}", m.mode() & 0o7777, m.uid(), m.gid()));
                real.push(path);
            }
        }
    }
    lines.extend(sums(&real)?.iter().zip(&about).zip(&real).map(|((sum, about), path)| format!("{sum}:{about} {path}")));
    lines.sort_unstable();
    Ok(lines.join("\n") + "\n")
}

/// What a machine is, as it goes on the disk of the notes.
#[derive(PartialEq, Debug)]
struct Facts {
    packages: BTreeSet<String>,
    /// What each file of a package is, by its path.
    files: BTreeMap<String, String>,
}

impl Facts {
    fn of(packages: &str, files: &str) -> Facts {
        Facts { packages: packages.lines().map(String::from).collect(), files: files.lines().filter_map(|l| l.split_once(" /")).map(|(what, path)| (format!("/{path}"), what.to_string())).collect() }
    }

    fn from(notes: &Notes, who: &str) -> Result<Facts, String> {
        Ok(Facts::of(&read(notes.path(&format!("{who}.packages")))?, &read(notes.path(&format!("{who}.files")))?))
    }
}

/// At most so many of them, for a check that failed.
fn some(all: impl IntoIterator<Item = String>) -> String {
    let all: Vec<String> = all.into_iter().collect();
    let more = if all.len() > 30 { format!("\nand {} more", all.len() - 30) } else { String::new() };
    all[..all.len().min(30)].join("\n") + &more
}

/// What is not the same of two lists of packages.
fn other_packages(a: &Facts, b: &Facts) -> Vec<String> {
    a.packages.symmetric_difference(&b.packages).cloned().collect()
}

/// The files of packages that are not the same, with what they are on each side.
fn other_files(a: &Facts, b: &Facts) -> Vec<String> {
    let paths: BTreeSet<&String> = a.files.keys().chain(b.files.keys()).collect();
    let on = |f: &Facts, p: &String| f.files.get(p).cloned().unwrap_or_else(|| "not there".into());
    paths.into_iter().filter(|p| a.files.get(*p) != b.files.get(*p)).map(|p| format!("{p}: {} | {}", on(a, p), on(b, p))).collect()
}

/// Notes what this machine is. It has to be what its own record says, which is a check.
fn note(report: &mut Report, notes: &Notes, who: &str, what: &str) -> Result<Facts, String> {
    let audit = run(&["apk", "--no-network", "audit", "--system"])?;
    report.check(&format!("Done-check: apk audit is clean on {what}"), audit.code == Some(0) && audit.said.trim().is_empty(), &audit.told());
    let diff = run(&["rang", "diff"])?;
    report.check(&format!("Done-check: rang diff is clean on {what}"), diff.code == Some(0) && diff.said.is_empty(), &diff.told());
    let mut packages: Vec<String> = root(&["apk", "--no-network", "info", "-v"])?.lines().map(String::from).collect();
    packages.sort_unstable();
    let (packages, files) = (packages.join("\n") + "\n", package_files()?);
    write(notes.path(&format!("{who}.packages")), &packages)?;
    write(notes.path(&format!("{who}.files")), &files)?;
    root(&["cp", "-a", "/etc", &notes.path(&format!("{who}.etc"))])?;
    let facts = Facts::of(&packages, &files);
    let gone = facts.files.values().filter(|w| *w == "missing").count();
    // So that two empty lists are not taken for two machines that are the same.
    report.check(&format!("{what} has its packages and all their files"), facts.packages.len() > 100 && facts.files.len() > 2000 && gone == 0, &format!("{} packages, {} files, {gone} missing", facts.packages.len(), facts.files.len()));
    Ok(facts)
}

/// Files of `/etc` that are of one machine alone, or of the moment.
fn own(product: &str) -> BTreeSet<String> {
    let mut all: BTreeSet<String> = ["fstab", "hostname", "kernel/cmdline", "shadow"].map(String::from).into();
    for role in ["PK", "KEK", "db"] {
        all.extend(["key", "crt"].map(|part| format!("{product}/secrets/{role}.{part}")));
    }
    all
}

/// The names of `/etc` that are not the same, but for the addresses of the network it was last in.
fn other_etc(a: &BTreeMap<String, Entry>, b: &BTreeMap<String, Entry>) -> BTreeSet<String> {
    let found = differ(a, b);
    found.changed.into_iter().chain(found.added).chain(found.removed).filter(|n| n != "resolv.conf").collect()
}

/// Two machines against one another, and a line of the table. `but`: what of `/etc` is another.
fn the_same(report: &mut Report, notes: &Notes, [a, b]: [&str; 2], what: &str, but: &BTreeSet<String>) -> Result<(), String> {
    let (one, two) = (Facts::from(notes, a)?, Facts::from(notes, b)?);
    let packages = other_packages(&one, &two);
    report.check(&format!("Done-check: {what}: apk info -v is the same"), packages.is_empty(), &some(packages.clone()));
    let files = other_files(&one, &two);
    report.check(&format!("Done-check: {what}: every file of a package is the same, by its content, mode and owner"), files.is_empty(), &some(files.clone()));
    let etc = |who: &str| entries(Path::new(&notes.path(&format!("{who}.etc"))));
    let (etc_a, etc_b) = (etc(a)?, etc(b)?);
    let found = other_etc(&etc_a, &etc_b);
    report.check(&format!("{what}: the same /etc, but for what is a machine's own"), !etc_a.is_empty() && found == *but, &format!("{found:?}\nexpected: {but:?}"));
    println!("TABLE: {}", row(what, [(one.packages.len(), packages.len()), (one.files.len(), files.len()), (etc_a.len(), found.difference(but).count())]));
    Ok(())
}

/// What was compared, and how many of each were and were not the same.
fn row(what: &str, counts: [(usize, usize); 3]) -> String {
    counts.iter().fold(format!("{what:<52}"), |line, (all, other)| format!("{line} {all:>6} {other:>5}"))
}

fn generations() -> Result<Vec<String>, String> {
    Ok(ids(&root(&["rang", "generations", "--json"])?))
}

/// The ids of the generations, the newest first.
fn ids(json: &str) -> Vec<String> {
    json.split("\"id\":\"").skip(1).filter_map(|r| r.split('"').next()).map(String::from).collect()
}

// --- the steps ---------------------------------------------------------------------------------------

pub fn first(account: &str, report: &mut Report) -> Result<(), String> {
    root(&["mkfs.ext4", "-q", "-F", &Notes::disk()?])?;
    let notes = Notes::open()?;
    write(notes.path("product"), &product()?)?;
    write("/tmp/a.toml", &format!("{}user = \"{account}\"\n", answers(OLD, "a")))?;
    let installed = install(&["installer", "run", "--answers", "/tmp/a.toml"])?;
    report.check("machine A is installed", installed.code == Some(0), &installed.told());
    notes.shut()
}

pub fn change(report: &mut Report) -> Result<(), String> {
    let notes = Notes::open()?;
    let before = generations()?;
    let fresh = note(report, &notes, "a-first", "A as it was installed")?;
    for argv in [&["ao", "--yes", ADDED[0]][..], &["ao", "--yes", ADDED[1]], &["ao", "rm", "--yes", TAKEN]] {
        let ended = run(argv)?;
        report.check(&format!("Done-check: {}, on A", argv.join(" ")), ended.code == Some(0), &ended.told());
    }
    let after = generations()?;
    report.check("the three changes are three generations more", before.len() + 3 == after.len() && after.ends_with(&before), &format!("{before:?}\n{after:?}"));
    let now = note(report, &notes, "a-changed", "A as it was changed")?;
    let (other, files) = (other_packages(&fresh, &now), other_files(&fresh, &now));
    let has = |f: &Facts, name: &str| f.packages.iter().any(|p| p.strip_prefix(name).is_some_and(|v| v.starts_with('-') && v[1..].starts_with(|c: char| c.is_ascii_digit())));
    report.check(
        "what is compared here sees them (so an equal list means something)",
        ADDED.iter().all(|p| !has(&fresh, p) && has(&now, p)) && has(&fresh, TAKEN) && !has(&now, TAKEN) && files.len() > other.len(),
        &some(other),
    );

    // The bundle root makes for another machine; and one of a repository that ends with the first.
    let first = after.last().ok_or("no generation")?;
    let script = format!("set -e; umask 077; cd {NOTES}; /usr/libexec/os/ao-priv etc-bundle > {WHOLE}
git clone -q --bare /etc first.git; cd first.git; b=$(git symbolic-ref HEAD); git update-ref \"$b\" \"$1\"
git bundle create -q ../{FIRST} HEAD \"$b\"; cd ..; rm -rf first.git");
    root(&["sh", "-c", &script, "sh", first])?;
    let full = |id: &str| root(&["git", "-C", "/etc", "rev-parse", id]).map(|s| s.trim().to_string());
    write(notes.path("commits"), &format!("{} {}\n", full("HEAD")?, full(first)?))?;
    notes.shut()
}

pub fn back(report: &mut Report) -> Result<(), String> {
    let notes = Notes::open()?;
    let links = std::fs::read_dir("/sys/class/net").map_err(|e| format!("/sys/class/net: {e}"))?;
    let cards: Vec<String> = links.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("eth") || n.starts_with("wl")).collect();
    report.check("A has no network card at this start", cards.is_empty(), &cards.join(" "));
    let first = generations()?.pop().ok_or("no generation")?;
    let ended = run(&["rang", "rollback", &first])?;
    report.check("Done-check: rang rollback on A to its first generation, offline", ended.code == Some(0), &ended.told());
    note(report, &notes, "a-back", "A rolled back")?;
    // One machine: nothing of its own can be another, nor an account of a package that is gone be left.
    the_same(report, &notes, ["a-first", "a-back"], "A rolled back, and A as it was installed", &BTreeSet::new())?;
    notes.shut()
}

pub fn again(report: &mut Report) -> Result<(), String> {
    let notes = Notes::open()?;
    let commits = read(notes.path("commits"))?;
    let (head, first) = commits.trim().split_once(' ').ok_or("no commits in the notes")?;
    report.check("the second disk is blank", blank(NEW)?, "");
    erase(OLD)?;
    for (disk, name, bundle, commit) in [(NEW, "b", WHOLE, head), (OLD, "c", FIRST, first)] {
        let file = format!("/tmp/{name}.toml");
        write(&file, &format!("{}from = \"{}\"\nfrom_commit = \"{commit}\"\n", answers(disk, name), notes.path(bundle)))?;
        let ended = install(&["rang", "rebuild", "--answers", &file])?;
        let of = if name == "b" { "B from the repository of A" } else { "C from the first generation of A" };
        report.check(&format!("Done-check: rang rebuild makes {of}"), ended.code == Some(0) && ended.said.contains("world.lock: the same as in the repository"), &ended.told());
    }
    notes.shut()
}

pub fn compare(report: &mut Report, more: &[&str]) -> Result<(), String> {
    let (name, old, what) = match more {
        ["b"] => ("B", "a-changed", "B, and A as it was changed"),
        ["c"] => ("C", "a-back", "C, and A rolled back"),
        _ => return Err("repeat-compare <b or c>".into()),
    };
    let notes = Notes::open()?;
    note(report, &notes, name, name)?;
    let product = read(notes.path("product"))?;
    the_same(report, &notes, [old, name], what, &own(&product))?;
    notes.shut()
}

// --- the report ------------------------------------------------------------------------------------------

/// The table, out of all that was printed.
fn table(said: &str) -> Vec<&str> {
    said.lines().filter_map(|l| l.strip_prefix("TABLE: ")).collect()
}

/// A text for the pages of the run (`kind` "text", site/lib.py), put behind those that are there.
fn with_capture(index: &str, product: &str) -> Result<String, String> {
    let entry = "{\"id\": \"repeat\", \"title\": \"A machine made again from its repository\", \"command\": \"rang rebuild\", \"note\": \"Written by test/rebuild.sh repeat (T10.15): what was compared, and how many of each were not the same.\", \"kind\": \"text\", \"file\": \"repeat.txt\", \"exit_status\": 0}";
    if index.trim().is_empty() {
        return Ok(format!("{{\"format\": 2, \"product\": \"{product}\", \"captures\": [{entry}]}}\n"));
    }
    if index.contains("\"id\": \"repeat\"") {
        return Ok(index.to_string());
    }
    let at = index.find("\"captures\"").and_then(|a| index[a..].find('[').map(|b| a + b + 1)).ok_or("no list of captures in it")?;
    let comma = if index[at..].trim_start().starts_with(']') { "" } else { ", " };
    Ok(format!("{}{entry}{comma}{}", &index[..at], &index[at..]))
}

pub fn report(report: &mut Report, more: &[&str]) -> Result<(), String> {
    let &[dir, log, product] = more else { return Err("repeat-report <directory> <file> <name of the product>".into()) };
    let said = read(log)?;
    let rows = table(&said);
    report.check("the table has its three lines", rows.len() == 3, &rows.join("\n"));
    let head = format!("{:<52} {:>12} {:>12} {:>12}\n{:<52} {}", "compared", "packages", "their files", "of /etc", "", ["all other"; 3].map(|h| format!("{h:>12}")).join(" "));
    std::fs::create_dir_all(dir).map_err(|e| format!("{dir}: {e}"))?;
    write(format!("{dir}/repeat.txt"), &format!("{head}\n{}\n", rows.join("\n")))?;
    let index = format!("{dir}/index.json");
    let before = if Path::new(&index).exists() { read(&index)? } else { String::new() };
    write(&index, &with_capture(&before, product)?)?;
    report.check("Done-check: the table is in the report of the run", true, "");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_files_of_packages_without_those_of_etc() {
        let db = "P:a\nF:\nR:top\nF:etc\nR:a.conf\nF:etc/a\nR:b\nF:usr/bin\nM:0:0:755\nR:b\nZ:Q1x=\nR:a\n\nP:c\nF:etcetera\nR:x\nF:usr/bin\nR:a\n";
        assert_eq!(owned(db), ["etcetera/x", "top", "usr/bin/a", "usr/bin/b"]);
    }

    #[test]
    fn two_machines_differ_by_a_package_or_by_what_a_file_is() {
        let a = Facts::of("x-1-r0\ny-1-r0\n", "aa:755:0:0 /usr/bin/x\nlink:a b /usr/bin/with a name\nmissing /m\n");
        assert_eq!(a.files["/usr/bin/with a name"], "link:a b");
        assert!(other_packages(&a, &a).is_empty() && other_files(&a, &a).is_empty());
        let b = Facts::of("x-1-r1\ny-1-r0\n", "aa:700:0:0 /usr/bin/x\nlink:a b /usr/bin/with a name\nbb:644:0:0 /n\nmissing /m\n");
        assert_eq!(other_packages(&a, &b), ["x-1-r0", "x-1-r1"]);
        assert_eq!(other_files(&a, &b), ["/n: not there | bb:644:0:0", "/usr/bin/x: aa:755:0:0 | aa:700:0:0"]);
    }

    #[test]
    fn a_long_list_is_cut() {
        assert_eq!(some(["a".to_string(), "b".to_string()]), "a\nb");
        assert!(some((0..40).map(|n| n.to_string())).ends_with("\n29\nand 10 more"));
    }

    #[test]
    fn the_ids_of_the_generations() {
        assert_eq!(ids("{\"ok\":true,\"generations\":[{\"id\":\"ab\",\"date\":\"x\"},{\"id\":\"cd\"}]}"), ["ab", "cd"]);
        assert!(ids("{\"generations\":[]}").is_empty());
    }

    #[test]
    fn the_report_keeps_what_others_have_put_there() {
        let first = with_capture("", "X").unwrap();
        assert!(first.starts_with("{\"format\": 2, \"product\": \"X\", \"captures\": [{\"id\": \"repeat\"") && first.ends_with("]}\n"));
        assert_eq!(with_capture(&first, "X").unwrap(), first);
        let more = with_capture("{\"captures\": [\n {\"id\": \"a\"}]}", "X").unwrap();
        assert!(more.contains("\"exit_status\": 0}, \n {\"id\": \"a\"}]}"), "{more}");
        assert!(with_capture("{\"captures\": [ ]}", "X").unwrap().contains("\"exit_status\": 0} ]}"));
        assert!(with_capture("{}", "X").is_err());
    }

    #[test]
    fn the_table_is_found_among_the_checks() {
        let line = row("B, and A", [(300, 0), (20000, 1), (400, 0)]);
        let said = format!("ok   - a\nTABLE: {line}\nTABLES\n");
        assert_eq!(table(&said), [line.as_str()]);
        assert_eq!(line.split_whitespace().skip(3).collect::<Vec<_>>(), ["300", "0", "20000", "1", "400", "0"]);
    }
}
