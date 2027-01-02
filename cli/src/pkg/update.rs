//! `rang update check|apply|status` (T11.17; D11.4 of plan/design/11-distribution.md):
//! `apk upgrade` against the repositories of the system, and nothing of an updater's own. The
//! signatures are apk's to verify (D09.14). What is ours is not to believe apk when it ends well:
//!
//! apk keeps the last index it could verify. When the one on offer now is not there or was
//! tampered with, `apk update` says so, and the `apk upgrade` after it goes on with the old
//! index, installs what the other repositories offer and ends with status 0. So every look
//! here (`look`) starts with an empty cache of its own, where no older index can stand in
//! for a bad one: then apk has none, says so and fails. That cache also is why a look
//! needs no root, and why apply takes exactly the indexes that its list was made from.
//!
//! Two halves, as for `ao`: the caller's shows the list and asks; the root half (`ao-priv
//! update <digest>`) looks again, and goes on only when its list is the one that was
//! shown. Everything is downloaded before the first package is touched, and what follows is
//! one transaction of apk without network. `--cache-predownload` alone would not do: it leaves
//! out a package that is installed again in the same version, which is what a repair is.
use super::*;
use crate::{agent::json_string, cnf, sha256};
use std::os::unix::fs::DirBuilderExt;

/// No list could be made: an index was not fetched, or did not verify. Never "up to date".
const EXIT_NO_VERDICT: u8 = 4;
const KERNEL: &str = "/usr/share/kernel/lts/kernel.release";
const IMAGE: &str = "/boot/efi/Alpine/linux-lts.efi";
/// In which boot (by the kernel's id of it) the program that makes the image made the last one.
const IMAGE_OF: &str = "/var/lib/boot-image/boot";
/// The most that apk may say, and the longest a look may take for one of its two steps.
const MOST: usize = 1 << 20;
const LONGEST: Duration = Duration::from_secs(300);

pub const HELP: &str = "\
usage: rang update check [--json]           what an update would do; changes nothing
       rang update apply [--yes] [--json]   the same list, a question, and the update
       rang update status [--json]          the last update, and whether a restart is due
Exit status of check: 0 up to date; 1 there is something to do: packages to change, or
an update that was cut off and is to be finished (rang update apply); 2 usage error;
4 not known: an index could not be fetched, or its signature is not good.
Exit status of apply: 0 done, or nothing to do; 1 failed or not confirmed; 2 usage error,
or nobody to ask; 3 denied; 4 as above, nothing was changed; 5 done, without a new boot image
or boot loader.
";

pub const MAN: &str = "\
.SH UPDATE
.B rang update check
[\\-\\-json]
.br
.B rang update apply
[\\-\\-yes] [\\-\\-json]
.br
.B rang update status
[\\-\\-json]
.PP
Brings the installed packages to the versions that the repositories in /etc/apk/repositories have
now: \\fBapk upgrade\\fR, with a list first. The indexes and the packages have to be signed by a key
in /etc/apk/keys, which apk verifies. \\fBrang rollback\\fR goes back to the
versions before, as long as their packages are kept (see ROLLBACK).
.PP
\\fBcheck\\fR downloads the index of every repository anew, into a directory of its own that is
removed at the end, and prints what would be upgraded, installed, downgraded, repaired
(what apk could not write the last time) and removed. What it calls stuck needs a repair too, but no
repository has its version. It needs no root and changes nothing on the system. Each repository is listed with the date its index was
made, which is signed with it: a mirror that hands out an old index passes every check of a
signature, and this date is where it shows. A repository where little happens has an old index too.
.PP
If the index of any repository cannot be fetched, or is not signed by a key of this system, there is
no list and nothing is installed from the others either: the message says \\(lqsignature error\\(rq
or that the index could not be had, and the exit status is 4. \\fBapk upgrade\\fR by itself goes on
in that case, with the last index that was good, and reports success.
.PP
\\fBapply\\fR prints the same list, asks, and does it as root, through doas; without a terminal it
has to be told \\-\\-yes. The root half makes the list again and does nothing if it is another one
than was shown. All packages, those for a repair too, are downloaded and verified before the first
is replaced; if one is missing, nothing is changed. What changed is one commit
in the /etc repository (\\(lqupdate: 3 upgraded\\(rq), with /etc/apk/world.lock; an edit of somebody
in /etc is left out of it and stays. An edit of /etc/apk/world that is not committed is refused:
that is for \\fBrang apply\\fR.
.PP
If apk stops in the middle, the message says what was done and what was not; what was done is
recorded, and \\fBapply\\fR again does the rest; the exit status is 1 as long as something is left.
After a power cut or a kill, \\fBstatus\\fR says that an update was cut off; \\fBapply\\fR again
finishes and records it, by a note made before the first change. If that note cannot be read, nothing is
changed. Until then \\fBao\\fR, \\fBrang apply\\fR, \\fBrang rollback\\fR and a commit by
\\fBrang priv\\fR refuse if anything the update may have changed is not recorded; like \\fBapply\\fR they wait for its
apk if that is still at work. A change somebody made in /etc after the cut counts too: commit it or take it back. If
the update had changed nothing they go on, without a network too, and it no longer counts as cut off.
If the note is damaged, the changes in /etc that cannot be accounted for are named and not
committed, and the exit status is 1; it is 1 as well if the end cannot be written down. When a new boot image was
made, for a new kernel or because something else in it changed (APPLY), \\fBapply\\fR and \\fBstatus\\fR say that a restart is needed; if the
new image could not be made, or the boot loader not be renewed after a change of its package,
the exit status is 5.
.PP
Exit status of \\fBcheck\\fR: 0 up to date; 1 there is something to do, which an
update that was cut off is too; 2 usage error; 4 not known.
Of \\fBapply\\fR: 0 done, or nothing to do; 1 failed or not confirmed; 2 usage error, or nobody to
ask; 3 denied; 4 not known, nothing was changed; 5 done and recorded, without a new boot image or
boot loader. Of
\\fBstatus\\fR: 0; 1 whether an update was cut off is not known; 2 usage error.
";

/// One thing apk would do: `upgrade`, `install`, `downgrade`, `reinstall` or `remove`; or
/// `repair`: apk could not write all of a package before, and there is no newer one (`broken`);
/// or `stuck`: such a one, of a version that no repository has.
#[derive(Debug, Clone, PartialEq)]
struct Step {
    what: &'static str,
    name: String,
    /// The version there is, and the one there will be; empty where there is none.
    from: String,
    to: String,
}

impl Step {
    fn versions(&self) -> String {
        match (self.from.as_str(), self.to.as_str()) {
            (from, "") => from.into(),
            ("", to) => to.into(),
            (from, to) if from == to => to.into(),
            (from, to) => format!("{from} -> {to}"),
        }
    }

    /// What has to be downloaded for it: `jq=1.8.2-r0`.
    fn package(&self) -> Option<String> {
        (!self.to.is_empty() && self.what != "stuck").then(|| format!("{}={}", self.name, self.to))
    }

    /// apk's line for a step: `(2/4) Upgrading jq (1.8.1-r0 -> 1.8.2-r0)`.
    fn parse(line: &str) -> Option<Step> {
        let line = line.split_once(") ")?.1;
        let (skipped, line) = line.strip_prefix("[APK unavailable, skipped] ").map_or((false, line), |l| (true, l));
        let (verb, rest) = line.split_once(' ')?;
        let (name, versions) = rest.split_once(" (")?;
        let versions = versions.strip_suffix(')')?;
        let (from, to) = versions.split_once(" -> ").unwrap_or((versions, versions));
        let (what, from, to) = match verb {
            "Upgrading" => ("upgrade", from, to),
            "Downgrading" => ("downgrade", from, to),
            "Installing" => ("install", "", to),
            "Reinstalling" if skipped => ("stuck", from, to),
            "Reinstalling" | "Replacing" => ("reinstall", from, to),
            "Purging" => ("remove", from, ""),
            _ => return None,
        };
        // `jq@edge`: a package of a tagged repository.
        let name = name.split('@').next()?;
        let version = |v: &str| v.bytes().all(|b| b.is_ascii_alphanumeric() || b"._~+-".contains(&b));
        (valid_name(name) && version(from) && version(to)).then(|| Step { what, name: name.into(), from: from.into(), to: to.into() })
    }

    /// Whether `pkgs` is what this step was to lead to.
    fn is_done(&self, pkgs: &[Pkg]) -> bool {
        pkgs.iter().find(|p| p.name == self.name).map_or("", |p| &p.version) == self.to
    }
}

/// The steps apk printed. A step that is not understood is an error: nobody would be shown it.
fn steps(said: &str) -> Result<Vec<Step>, String> {
    said.lines().filter(|l| l.starts_with('(')).map(|l| Step::parse(l).ok_or_else(|| format!("apk said something that is not understood: {}", clean(l)))).collect()
}

/// The packages of apk's database `db` that apk could not write all of, or whose script failed.
/// They have the new version all the same, and as long as there is one, apk ends with an error.
fn broken(db: &str) -> BTreeSet<String> {
    db.split("\n\n").filter(|p| p.lines().any(|l| l.starts_with("f:"))).filter_map(|p| p.lines().find_map(|l| l.strip_prefix("P:"))).map(str::to_string).collect()
}

/// A repository, and when its index was made: `2026-12-27 11:24`, and in seconds.
#[derive(Debug, PartialEq)]
struct Repository {
    url: String,
    dated: Option<(String, u64)>,
}

/// The steps, and the one command of apk that takes them all.
#[derive(Debug, PartialEq)]
struct Plan {
    steps: Vec<Step>,
    command: Vec<String>,
}

/// What an update would do now, and the indexes that this rests on.
#[derive(Debug)]
struct Look {
    plan: Plan,
    repositories: Vec<Repository>,
}

impl Look {
    /// Stands for the list that was shown to somebody.
    fn digest(&self) -> String {
        sha256::hex(self.plan.steps.iter().map(|s| format!("{} {} {}\n", s.what, s.name, s.versions())).collect::<String>().as_bytes())
    }

    fn print(&self, io: &mut Io) {
        for r in &self.repositories {
            io.say(&match &r.dated {
                Some((date, secs)) => format!("{}: index of {date} UTC, {}", clean(&r.url), age(*secs, now())),
                None => format!("{}: index of an unknown date", clean(&r.url)),
            });
        }
        for what in ["upgrade", "install", "reinstall", "repair", "stuck", "downgrade", "remove"] {
            let of: Vec<&Step> = self.plan.steps.iter().filter(|s| s.what == what).collect();
            if !of.is_empty() {
                io.say(&format!("{what} ({}):", of.len()));
                of.iter().for_each(|s| io.say(&format!("  {} {}", s.name, s.versions())));
            }
        }
    }

    fn json(&self) -> String {
        let repositories: Vec<String> = self.repositories.iter().map(|r| format!("{{\"url\":{},\"index\":{}}}", json_string(&r.url), r.dated.as_ref().map_or("null".into(), |d| format!("\"{}Z\"", d.0.replace(' ', "T"))))).collect();
        let steps: Vec<String> = self.plan.steps.iter().map(|s| format!("{{\"do\":\"{}\",\"package\":\"{}\",\"from\":\"{}\",\"to\":\"{}\"}}", s.what, s.name, s.from, s.to)).collect();
        format!("\"repositories\":[{}],\"steps\":[{}]", repositories.join(","), steps.join(","))
    }
}

/// Text from outside, for a terminal: one line of printable ASCII.
fn clean(s: &str) -> String {
    s.chars().flat_map(|c| if matches!(c, ' '..='~') { vec![c] } else { c.escape_default().collect() }).collect()
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn age(of: u64, now: u64) -> String {
    let (hours, count) = (now.saturating_sub(of) / 3600, |n: u64, what: &str| format!("{n} {what}{} old", if n == 1 { "" } else { "s" }));
    match hours {
        _ if of > now + 3600 => "later than the clock of this machine".into(),
        0 => "less than an hour old".into(),
        1..=47 => count(hours, "hour"),
        _ => count(hours / 24, "day"),
    }
}

/// Seconds since 1970 of `2026-12-27` and `11:24` or `11:24:12`, UTC.
fn seconds(date: &str, time: &str) -> Option<u64> {
    let numbers = |s: &str, by: char| s.split(by).map(|n| n.parse().ok()).collect::<Option<Vec<u64>>>();
    let (day, clock) = (numbers(date, '-')?, numbers(time, ':')?);
    let ([y, m, d], [hour, minute, ..]) = (&day[..], &clock[..]) else { return None };
    let (y, m, d) = (*y, *m, *d);
    if !(1970..10_000).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // The year from March on, so that the day that is there only at times is its last.
    let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + d - 1 - 719_468;
    Some(days * 86400 + hour * 3600 + minute * 60)
}

/// When the index of `url` in the cache `cache` was made. The name that apk gives it there is
/// the start of a SHA-1. The date is in the signed part of the file: the last member of that
/// name, since what comes first is the signature, and could hold anything.
fn dated(cache: &Path, url: &str) -> Option<(String, u64)> {
    let second = Duration::from_secs(60);
    let file = format!("{url}/{}/APKINDEX.tar.gz", read("/etc/apk/arch").trim());
    let (true, sum) = sub::capture_fed(&mut Command::new("sha1sum"), Some(file.into_bytes()), 100, second)? else { return None };
    let index = cache.join(format!("APKINDEX.{}.tar.gz", String::from_utf8(sum).ok()?.get(..8)?));
    let (true, list) = sub::capture(Command::new("tar").env("TZ", "UTC0").arg("-tvzf").arg(index).stderr(Stdio::null()), MOST, second)? else { return None };
    let list = String::from_utf8_lossy(&list).into_owned();
    let words: Vec<&str> = list.lines().map(|l| l.split_whitespace().collect::<Vec<_>>()).rfind(|w| w.len() == 6 && w[5] == "APKINDEX")?;
    Some((format!("{} {}", words[3], words[4].get(..5)?), seconds(words[3], words[4])?))
}

/// Runs apk for an answer: whether it ended well, what it said, and its errors. `said`: a file for these.
fn ask(said: &Path, args: &[&str], more: &[&Path]) -> Result<(bool, String, String), String> {
    let file = std::fs::File::create(said).map_err(|e| format!("cannot write {}: {e}", said.display()))?;
    let mut c = Command::new("apk");
    c.args(args).args(more).stderr(file);
    let (ok, out) = sub::capture(&mut c, MOST, LONGEST).ok_or_else(|| format!("apk could not be run, or was not done after {} seconds", LONGEST.as_secs()))?;
    if out.len() > MOST {
        return Err("apk says more than can be read".into());
    }
    Ok((ok, String::from_utf8_lossy(&out).into_owned(), String::from_utf8_lossy(&std::fs::read(said).unwrap_or_default()).into_owned()))
}

/// What apk would do with the indexes in `dir`, whatever the repositories have by now.
/// Without `network` it has only the packages that are in `dir` too.
fn plan(dir: &Path, network: bool) -> Result<Plan, String> {
    let db = installed_db()?;
    let broken = broken(&db);
    let simulate = |command: &[String]| -> Result<Vec<Step>, String> {
        let mut args = vec!["--cache-max-age", "100000", "--simulate"];
        args.extend((!network).then_some("--no-network"));
        args.extend(command.iter().map(String::as_str));
        let (ok, out, err) = ask(&dir.join("said"), &args, &[Path::new("--cache-dir"), &dir.join("cache")])?;
        // `1 error; 50 MiB in 46 packages` and nothing else: that is what is broken already.
        if !ok && (broken.is_empty() || !err.is_empty() || !out.lines().last().is_some_and(|l| l.contains(" error"))) {
            return Err(no_index(&err));
        }
        steps(&out)
    };
    let mut command = vec!["upgrade".to_string(), "--preupgrade=no".into()];
    let mut steps = simulate(&command)?;
    // `apk upgrade` leaves alone what is broken and has no newer version. `apk fix` takes both, and
    // orders them as they need each other.
    let mut fix = broken.clone();
    fix.extend(steps.iter().filter(|s| !s.from.is_empty()).map(|s| s.name.clone()));
    fix.retain(|name| !steps.iter().any(|s| s.name == *name && s.to.is_empty()));
    if broken.iter().any(|name| fix.contains(name)) {
        command = ["fix", "--upgrade", "--reinstall"].map(str::to_string).into_iter().chain(fix).collect();
        steps = simulate(&command)?;
        steps.iter_mut().filter(|s| s.what == "reinstall" && broken.contains(&s.name)).for_each(|s| s.what = "repair");
    }
    Ok(Plan { steps, command })
}

/// Asks apk what an upgrade would do, with indexes that are fetched now into `dir`, an
/// empty directory. Changes nothing outside of it.
fn look(dir: &Path) -> Result<Look, String> {
    // `apk update` wants a database it can lock: an empty one, in a root that has nothing
    // but the way to the repositories and the keys of the system.
    let (root, cache) = (dir.join("root"), dir.join("cache"));
    let made = || -> std::io::Result<()> {
        std::fs::create_dir_all(root.join("lib/apk/db"))?;
        std::fs::create_dir(root.join("etc"))?;
        std::fs::create_dir(&cache)?;
        std::fs::write(root.join("lib/apk/db/installed"), "")?;
        std::os::unix::fs::symlink("/lib/apk/repositories.d", root.join("lib/apk/repositories.d"))?;
        std::os::unix::fs::symlink("/etc/apk", root.join("etc/apk"))
    };
    made().map_err(|e| format!("cannot prepare {}: {e}", dir.display()))?;
    let (ok, out, err) = ask(&dir.join("said"), &["update", "--root"], &[&root, Path::new("--cache-dir"), &cache])?;
    if !ok || index_unreachable(&err) {
        return Err(no_index(&err));
    }
    let urls: Vec<&str> = out.lines().filter_map(|l| Some(l.strip_suffix(']')?.rsplit_once(" [")?.1)).collect();
    if urls.is_empty() {
        return Err(format!("no repository is named in {}", vendor::REPOSITORIES));
    }
    let repositories = urls.iter().map(|u| Repository { url: u.to_string(), dated: dated(&cache, u) }).collect();
    Ok(Look { plan: plan(dir, true)?, repositories })
}

/// What apk said when it had no index it could use, or could not resolve the upgrade.
fn no_index(err: &str) -> String {
    let warned: Vec<String> = err.lines().filter_map(|l| l.strip_prefix("WARNING: ")).map(clean).take(8).collect();
    let why = if warned.is_empty() { err.lines().map(|l| clean(l.trim_start_matches("ERROR: ").trim())).take(8).collect::<Vec<_>>().join(" ") } else { warned.join("; ") };
    match warned.is_empty() {
        _ if why.contains(" signature") => format!("signature error: an index is not signed by a key this system trusts: {why}"),
        false => format!("an index could not be had: {why}"),
        true => format!("apk could not say what an update would do: {}", if why.is_empty() { "it gave no reason" } else { &why }),
    }
}

// --- what is kept between two runs -----------------------------------------------------------

pub(super) fn state(name: &str) -> PathBuf {
    on_disk(Path::new("/var/lib").join(product_id()).join(name))
}

/// There from before apk changes a package until the change is recorded (`Begun`).
pub(super) fn begun() -> PathBuf {
    state("update.begun")
}

/// Whether an update was cut off.
fn cut_off() -> Result<bool, String> {
    begun().try_exists().map_err(|e| format!("whether an update was cut off is not known: {}: {e}", begun().display()))
}

/// How things were before the first change of an update, as `begun` keeps it: what it takes to
/// tell afterwards which changes in `/etc` are the update's (`transaction_paths`), once apk's
/// database no longer has the packages that were replaced or removed.
#[derive(Debug, Default, PartialEq)]
struct Begun {
    /// The paths of `/etc` that had changes already.
    dirty: BTreeSet<Vec<u8>>,
    /// Apk's database, cut down: every package with its version, and the files of those only
    /// that the update is about.
    db: String,
    /// The scripts of these.
    scripts: Vec<(String, String)>,
    /// Not made from what there was before, but after a cut with a note that was of no use.
    late: bool,
}

/// The lines of the packages in apk's database `db` that begin with one of `keys`.
fn excerpt(db: &str, keys: &[&str]) -> Vec<String> {
    db.split("\n\n").map(|p| p.lines().filter(|l| keys.iter().any(|k| l.starts_with(k))).map(|l| format!("{l}\n")).collect::<String>()).filter(|p| !p.is_empty()).collect()
}

impl Begun {
    fn new(dirty: BTreeSet<Vec<u8>>, db: &str) -> Begun {
        Begun { dirty, db: excerpt(db, &["C:", "P:", "V:", "f:"]).join("\n"), ..Begun::default() }
    }

    /// Adds the files and scripts of the packages `names` from the database `db` and the store
    /// `scripts`, where these still have the version there was before.
    fn add(&mut self, db: &str, scripts: &[(String, String)], names: &BTreeSet<&str>) {
        let field = |p: &str, key: &str| p.lines().find_map(|l| l.strip_prefix(key)).unwrap_or_default().to_string();
        let is = excerpt(db, &["C:", "P:", "V:", "f:", "F:", "R:"]);
        let mut packages = excerpt(&self.db, &[""]);
        for p in &mut packages {
            let same = |other: &&String| ["P:", "V:", "C:"].iter().all(|key| field(p, key) == field(other, key));
            if names.contains(field(p, "P:").as_str()) && !p.lines().any(|l| l.starts_with("F:")) {
                let now = is.iter().find(same);
                // It is another one by now, and nobody wrote down what this one had.
                self.late |= now.is_none();
                if let Some(now) = now {
                    let package = format!("{}-{}", field(p, "P:"), field(p, "V:"));
                    let new: Vec<_> = scripts.iter().filter(|s| worldlock::script_package(&s.0) == Some(&package) && !self.scripts.contains(s)).cloned().collect();
                    self.scripts.extend(new);
                    *p = now.clone();
                }
            }
        }
        self.db = packages.join("\n");
    }

    /// Whether `pkgs` are the packages there were.
    fn had(&self, pkgs: &[Pkg]) -> bool {
        pkgs_of(&self.db).is_ok_and(|was| worldlock::same_set(&was, pkgs))
    }

    /// Whether a difference at `path`, which has one now, was there before, or is none the update
    /// makes: of `/etc`, the paths that had changes; elsewhere, what is no file of a package it
    /// replaces or removes. Of the packages it is about, and only of these, the files are known.
    fn older(&self, path: &str) -> bool {
        match path.strip_prefix("/etc/") {
            Some(path) => self.dirty.contains(path.as_bytes()),
            None => {
                let every: BTreeSet<&str> = self.db.lines().filter_map(|l| l.strip_prefix("P:")).collect();
                !self.late && !worldlock::owned_paths(&self.db, &every).contains(path.trim_start_matches('/'))
            }
        }
    }

    fn encode(&self) -> Vec<u8> {
        let dirty = self.dirty.iter().flat_map(|p| [p, &b"\0"[..]].concat()).collect();
        let mut parts = vec![(if self.late { "late" } else { "before" }, Vec::new()), ("dirty", dirty), ("db", self.db.clone().into_bytes())];
        parts.extend(self.scripts.iter().map(|(entry, text)| ("script", format!("{entry}\0{text}").into_bytes())));
        joined(&parts)
    }

    fn decode(note: &[u8]) -> Option<Begun> {
        let mut b = Begun::default();
        for (name, bytes) in parted(note)? {
            let text = || String::from_utf8(bytes.to_vec()).ok();
            match name {
                "before" => {}
                "late" => b.late = true,
                "dirty" => b.dirty = nul_paths(bytes),
                "db" => b.db = text()?,
                "script" => b.scripts.push(text()?.split_once('\0').map(|(entry, script)| (entry.into(), script.into()))?),
                _ => return None,
            }
        }
        pkgs_of(&b.db).is_ok().then_some(b)
    }
}

/// The parts of a note, each after its name and its length; `end` says that all of it is there.
pub(super) fn joined(parts: &[(&str, Vec<u8>)]) -> Vec<u8> {
    parts.iter().chain([&("end", Vec::new())]).flat_map(|(name, bytes)| [format!("{name} {}\n", bytes.len()).as_bytes(), bytes, b"\n"].concat()).collect()
}

/// The parts of a note that `joined` made; `None` if any of it is missing, or there is more.
pub(super) fn parted(mut rest: &[u8]) -> Option<Vec<(&str, &[u8])>> {
    let mut parts = Vec::new();
    loop {
        let line = rest.split(|c| *c == b'\n').next()?;
        let (name, len) = std::str::from_utf8(line).ok()?.split_once(' ')?;
        let from = line.len() + 1;
        let to = from.checked_add(len.parse().ok()?)?;
        let bytes = rest.get(from..to)?;
        rest = rest.get(to..)?.strip_prefix(b"\n")?;
        if name == "end" {
            return rest.is_empty().then_some(parts);
        }
        parts.push((name, bytes));
    }
}

/// `write_atomic`, and on the disk when it returns: the file, its name in its directory, and
/// the name of the directory, which may be new.
pub(super) fn write_durable(path: &Path, content: &[u8], mode: u32) -> Result<(), String> {
    let _ = path.parent().map(std::fs::create_dir_all);
    write_atomic(path, content, mode, None)?;
    path.ancestors().skip(1).take(2).try_for_each(sync_dir)
}

pub(super) fn sync_dir(dir: &Path) -> Result<(), String> {
    std::fs::File::open(dir).and_then(|d| d.sync_all()).map_err(|e| format!("{} could not be written to the disk ({e})", dir.display()))
}

/// The end of an update: `last` is kept for `status`, and `begun` goes, unless the next apply still
/// needs it. It goes last, and only when all that was done is on the disk: until then
/// this is an update that was cut off.
fn end(last: &str, finished: bool) -> Result<(), String> {
    write_durable(&done(), last.as_bytes(), 0o644)?;
    if !finished {
        return Ok(());
    }
    if !Command::new("sync").status().is_ok_and(|s| s.success()) {
        return Err("sync failed".into());
    }
    forget()
}

/// The way on, where another operation finds something of an update that was cut off.
pub(super) const FINISH: &str = "An update was cut off: rang update apply finishes and records it";

/// Before another operation, under the lock and when no apk is at work: `drift` says what stands
/// in its way. If nothing does, an update that was cut off had changed nothing, or all of it is
/// recorded, and its note goes: what it began with would be wrong about the system after this.
pub(super) fn settle(drift: &dyn Fn() -> Result<(), String>) -> Result<(), String> {
    let cut = cut_off()?;
    drift().map_err(|e| if cut { format!("{e}. {FINISH}") } else { e })?;
    if cut { forget() } else { Ok(()) }
}

/// Refuses while something of an update that was cut off is not recorded: for every operation
/// that changes packages or makes a commit, but for the update that finishes it. An update that
/// was cut off before it changed anything is in nobody's way, without a network either.
pub(super) fn unfinished(who: &str, io: &mut Io) -> Result<(), String> {
    if !cut_off()? {
        return Ok(());
    }
    rollback::apk_ended(who, io)?;
    settle(&unrecorded)
}

/// `unfinished`, for who only asks and does not hold the lock: an update may be at work right now,
/// so nothing is waited for or tidied here.
pub(super) fn under_way() -> Result<(), String> {
    if !cut_off()? {
        return Ok(());
    }
    unrecorded().map_err(|e| format!("{e}. An update is at work, or was cut off: then rang update apply finishes and records it"))
}

/// What the update that was cut off may have done and no commit has, as an error.
fn unrecorded() -> Result<(), String> {
    let begin = std::fs::read(begun()).ok().and_then(|kept| Begun::decode(&kept));
    let as_before = begin.as_ref().is_some_and(|b| installed_pkgs().is_ok_and(|now| b.had(&now)));
    crate::diff::drift_since(as_before, &|path| path == WORLD || begin.as_ref().is_some_and(|b| b.older(path)))
}

/// The note of an update that was cut off goes.
fn forget() -> Result<(), String> {
    let marker = begun();
    std::fs::remove_file(&marker).map_err(|e| format!("{} could not be removed ({e})", marker.display()))?;
    marker.parent().map_or(Ok(()), sync_dir)
}

/// The last update: when it was, what it did, and which boot (by the kernel's id of it)
/// has to end for all of it to be used, if one has.
fn done() -> PathBuf {
    state("update.done")
}

fn this_boot() -> String {
    read("/proc/sys/kernel/random/boot_id").trim().to_string()
}

/// The kernel that is installed and the one that runs, if they are not the same.
fn other_kernel() -> Option<(String, String)> {
    let (installed, running) = (read(KERNEL).trim().to_string(), read("/proc/sys/kernel/osrelease").trim().to_string());
    (!installed.is_empty() && installed != running).then_some((installed, running))
}

/// Why the machine has to be started again, if it has.
fn restart() -> Option<String> {
    if let Some((installed, running)) = other_kernel() {
        return Some(format!("kernel {installed} is installed, {running} is running"));
    }
    let of = read(done()).lines().nth(2).unwrap_or_default().to_string();
    let image = read(IMAGE_OF);
    (!of.is_empty() && of == this_boot() || image.trim() == this_boot()).then(|| "the boot image was made again since the machine was started".to_string())
}

// --- the caller's half -----------------------------------------------------------------------

/// `rang update ...` as typed by the user, or by root.
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let word = args.first().map_or("", String::as_str);
    if word == "--help" {
        let _ = write!(out, "{HELP}");
        return 0;
    }
    let (mut json, mut yes) = (false, false);
    for a in args.iter().skip(1) {
        match a.as_str() {
            "--json" => json = true,
            "--yes" | "-y" if word == "apply" => yes = true,
            _ => {
                let _ = writeln!(err, "rang update: unexpected: {}", printable(a));
                return 2;
            }
        }
    }
    let mut io = Io { out, err, json };
    match word {
        "status" => status(&mut io),
        "check" | "apply" => list(word == "apply", yes, &mut io),
        _ => {
            let _ = write!(io.err, "{HELP}");
            2
        }
    }
}

/// `check`, and what `apply` does before it is root's turn.
fn list(apply: bool, yes: bool, io: &mut Io) -> u8 {
    let who = if apply { "rang update apply" } else { "rang update check" };
    let look = match Scratch::new().map_err(|e| e.trim_start_matches("ao: ").to_string()).and_then(|dir| look(&dir.0)) {
        Ok(look) => look,
        Err(e) => {
            io.fail(&format!("{who}: {e}; whether there are updates is not known, and nothing was changed"));
            return EXIT_NO_VERDICT;
        }
    };
    look.print(io);
    let cut = match cut_off() {
        Ok(cut) => cut,
        Err(e) => {
            io.fail(&format!("{who}: {e}; nothing was changed"));
            return if apply { 1 } else { EXIT_NO_VERDICT };
        }
    };
    if cut {
        io.say(&format!("{who}: the last update was cut off{}", if apply { ": this one finishes and records it" } else { "; rang update apply finishes it" }));
    }
    if look.plan.steps.is_empty() {
        io.say(&format!("{who}: {}the repositories have nothing newer for this system", if cut { "" } else { "up to date: " }));
    }
    if apply && (cut || !look.plan.steps.is_empty()) {
        if let Err(status) = io.confirm_as(who, yes) {
            return status;
        }
        let digest = look.digest();
        if is_root() {
            return run_root(&[digest], io);
        }
        let words = [Some("update"), io.json.then_some("--json"), Some(&digest)];
        return elevate(who, &words.into_iter().flatten().collect::<Vec<_>>(), io);
    }
    if !look.plan.steps.is_empty() {
        io.say(&format!("{who}: {} package(s) to change; nothing was changed: rang update apply does it", look.plan.steps.len()));
    }
    if io.json {
        let _ = writeln!(io.out, "{{\"ok\":true,\"verb\":\"update {}\",{},\"cut_off\":{cut}}}", if apply { "apply" } else { "check" }, look.json());
    }
    u8::from(!apply && (cut || !look.plan.steps.is_empty()))
}

/// `status`: what is known without the network and without root.
fn status(io: &mut Io) -> u8 {
    let cut = match cut_off() {
        Ok(cut) => cut,
        Err(e) => {
            io.fail(&format!("rang update status: {e}"));
            return 1;
        }
    };
    let (last, restart) = (read(done()), restart());
    let mut last = last.lines();
    let last = last.next().and_then(|t| t.parse::<u64>().ok()).map(|t| (format!("{} {:02}:{:02}", cnf::date(t), t / 3600 % 24, t / 60 % 60), clean(last.next().unwrap_or_default())));
    if io.json {
        let text = |t: Option<String>| t.map_or("null".to_string(), |t| json_string(&t));
        let last = last.map_or("null".into(), |(at, what)| format!("{{\"at\":\"{}Z\",\"did\":{}}}", at.replace(' ', "T"), json_string(&what)));
        let _ = writeln!(io.out, "{{\"ok\":true,\"verb\":\"update status\",\"last\":{last},\"cut_off\":{cut},\"restart\":{}}}", text(restart));
        return 0;
    }
    io.say(&match last {
        Some((at, what)) => format!("last update: {at} UTC: {what}"),
        None => "last update: none by rang update".into(),
    });
    if cut {
        io.say("an update was cut off before its end was recorded: rang update apply finishes it");
    }
    io.say(&restart.map_or("restart: not needed".into(), |why| format!("restart: needed: {why}")));
    0
}

// --- the root half ---------------------------------------------------------------------------

/// `ao-priv update [--json] <digest>`: root only (`run_priv`).
pub(super) fn run_priv(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let json = args.first().is_some_and(|a| a == "--json");
    run_root(&args[usize::from(json)..], &mut Io { out, err, json })
}

fn run_root(args: &[String], io: &mut Io) -> u8 {
    let [digest] = args else {
        io.fail("usage: ao-priv update [--json] <digest of the list that was shown>; use rang update apply");
        return 2;
    };
    let status = match lock_settled("rang update apply", io) {
        Ok(_lock) => update(digest, io),
        Err(e) => Err((1, e)),
    };
    status.unwrap_or_else(|(status, e)| {
        io.fail(&format!("rang update apply: {}", e.trim_start_matches("rang update apply: ").trim_start_matches("ao: ")));
        status
    })
}

/// The update, under the lock. `digest`: that of the list somebody said yes to.
pub(super) fn update(digest: &str, io: &mut Io) -> Result<u8, (u8, String)> {
    const UNCHANGED: &str = "nothing was changed";
    let unchanged = |e: String| (1, format!("{e}; {UNCHANGED}"));
    if !has_repo() {
        return Err(unchanged(format!("{ETC} is not a git repository on this system, so an update could not be recorded")));
    }
    // Not `before_commit`: an update that was cut off is what this one finishes.
    rollback::unfinished().map_err(unchanged)?;
    // The apk of that one may be at work still: it installs from the directory that is made anew
    // here, and neither its database nor /etc is what it will be.
    rollback::apk_ended("rang update apply", io).map_err(unchanged)?;
    let mut b = look_commit().map_err(|e| (1, e))?;
    let records = try_records().map_err(unchanged)?;
    if pending_now(&status_entries().map_err(unchanged)?, &records, &b.world, &b.head).iter().any(|p| p == WORLD_REL.as_bytes()) {
        return Err(unchanged(format!("{WORLD} has changes that are not committed, and apk would carry them out too: rang apply --commit does that, or take them back (git -C {ETC} restore {WORLD_REL})")));
    }
    let dir = Path::new("/var/cache").join(product_id()).join("update");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = dir.parent().map(std::fs::create_dir_all);
    std::fs::DirBuilder::new().mode(0o700).create(&dir).map_err(|e| unchanged(format!("cannot create {}: {e}", dir.display())))?;
    let dir = Scratch(dir);
    let look = look(&dir.0).map_err(|e| (EXIT_NO_VERDICT, format!("{e}; {UNCHANGED}")))?;
    // The apk that was waited for may have done all of the list: then there is only to record it.
    let only_to_record = look.plan.steps.is_empty() && cut_off().map_err(unchanged)?;
    if look.digest() != digest && !only_to_record {
        return Err(unchanged("what the repositories have is not what was shown any more: look again".into()));
    }
    let kept = match std::fs::read(begun()) {
        Ok(kept) => Some(kept),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(unchanged(format!("an update was cut off, and what it began with cannot be read ({}: {e})", begun().display()))),
    };
    if !look.plan.steps.is_empty() {
        // `fetch` verifies what it gets, and takes a package by its name and version, from every
        // repository that has it (`apk cache download` would want a choice between the providers of what
        // it depends on). The names are those that apk gives the files of its cache.
        let packages: Vec<String> = look.plan.steps.iter().filter_map(Step::package).collect();
        let cache = dir.0.join("cache");
        let cache = cache.to_string_lossy();
        let args = ["--cache-dir", &cache, "--cache-max-age", "100000", "fetch", "--all-matches", "--pkgname-spec", "${name}-${version}.${hash:8}.apk", "--output", &cache];
        // Asked again without network, apk leaves out what it has not got.
        let all_here = (packages.is_empty() || apk(io, &args, &packages)) && plan(&dir.0, false).map_err(unchanged)? == look.plan;
        if !all_here {
            return Err(unchanged("not every package could be downloaded and verified (apk's own messages are above)".into()));
        }
        // Before the first change: an update that is cut off leaves them for `rang rollback` too.
        hand_over(&dir.0.join("cache"), Path::new(cache::DIR), &|from, to| std::fs::hard_link(from, to), io);
    }
    let (image, boot) = (image(), boot::before());
    let services = DesktopServices::snapshot(&product_id()).map_err(unchanged)?;
    let wanted_before = wanted_desktop_services(&product_id()).map_err(unchanged)?;
    let db = installed_db().map_err(unchanged)?;
    let extras = tried_extras(&records_of(&records, None), &b.world, &b.head);
    let resumed = kept.is_some();
    let mut begin = match (kept.and_then(|kept| Begun::decode(&kept)), &b.lock) {
        // An update that was cut off left files in /etc as well: they are looked at as this one's.
        (Some(begin), _) => begin,
        (None, Some((_, lock))) if resumed => {
            // The last commit still has the packages the one that was cut off began with, but not their files.
            let tried = try_only(&extras).map_err(unchanged)?;
            let was: Vec<Pkg> = pkgs_of(&db).map_err(unchanged)?.into_iter().filter(|p| tried.contains(&p.name)).chain(lock.pkgs.iter().cloned()).collect();
            let was: Vec<String> = was.iter().map(|p| format!("C:{}\nP:{}\nV:{}\n", p.checksum, p.name, p.version)).collect();
            Begun { db: was.join("\n"), late: true, ..Begun::default() }
        }
        _ => Begun { late: resumed, ..Begun::new(if resumed { BTreeSet::new() } else { b.dirty.clone() }, &db) },
    };
    begin.add(&db, &script_store(), &look.plan.steps.iter().map(|s| s.name.as_str()).collect());
    b.dirty = begin.dirty.clone();
    let was = pkgs_of(&begin.db).map_err(unchanged)?;
    // What a package that was broken gets now is the update's too, though its version stays.
    let was_broken = broken(&begin.db);
    let replaced = was.iter().cloned().map(|p| Pkg { checksum: if was_broken.contains(&p.name) { String::new() } else { p.checksum }, ..p }).collect();
    let taken = Taken { texts: head_texts().map_err(unchanged)?, scripts: begin.scripts.clone(), db: begin.db.clone(), pkgs: replaced };
    write_durable(&begun(), &begin.encode(), 0o600).map_err(unchanged)?;

    let ok = look.plan.steps.is_empty() || {
        let cache = dir.0.join("cache");
        let args = ["--no-progress", "--no-network", "--cache-dir", &cache.to_string_lossy(), "--cache-max-age", "100000"];
        let status = apk_status(io, &args, &look.plan.command);
        status.ok_or((1, "apk was stopped in the middle, and what it did is not known; rang update apply finishes and records it".into()))? == 0
    };
    drop(dir);

    let unknown = |e| (1, format!("the update ran, and what it did is not known: {e}; rang update apply finishes and records it"));
    let db = installed_db().map_err(unknown)?;
    let (now_there, broken) = (pkgs_of(&db).map_err(unknown)?, broken(&db));
    let mut left: BTreeSet<String> = look.plan.steps.iter().filter(|s| !s.is_done(&now_there)).map(|s| s.name.clone()).collect();
    left.extend(broken.iter().cloned());
    let left: Vec<String> = left.into_iter().collect();
    let repaired = was.iter().filter(|p| was_broken.contains(&p.name) && !broken.contains(&p.name) && now_there.contains(p)).count();
    let counted = |n: (usize, usize, usize)| {
        let parts: Vec<String> = [(n.2, "upgraded"), (repaired, "repaired"), (n.0, "installed"), (n.1, "removed")].iter().filter(|p| p.0 > 0).map(|(n, what)| format!("{n} {what}")).collect();
        let stopped = if left.is_empty() { String::new() } else { format!(", {} not done", left.len()) };
        format!("update: {}{stopped}", if parts.is_empty() { "no package changed".into() } else { parts.join(", ") })
    };
    let recorded = match record_transaction(&b, &taken, &was, &extras, &|_, n| counted(n), Some((&services, &wanted_before))) {
        Ok(recorded) => recorded,
        Err(e) => {
            let also: Vec<String> = [e.why].into_iter().chain(e.left).chain(unrecord(&b)).collect();
            return Err((1, format!("the packages were changed, but that could not be recorded in {ETC}: {}. When the cause is gone, rang update apply records it", also.join("; "))));
        }
    };
    cache::keep("rang update apply", &was, io);
    // What is left to do may be of the image too: it is made when nothing is.
    let no_image = if ok && left.is_empty() {
        boot::follow("rang update apply", &boot, false, io)
    } else {
        boot::look("rang update apply", &boot, resumed && boot::owed().is_some(), io)
    };
    let image_new = self::image() != image;
    let said = recorded.message.trim_start_matches("update: ").to_string();
    // A restart that an update before this one asked for is still due.
    let last = format!("{}\n{said}\n{}\n", now(), if image_new || restart().is_some() { this_boot() } else { String::new() });
    // Changes that apk made and did not get to write down are for the next apply to account for.
    let finished = ok || recorded.uncommitted().is_empty();
    let kept = end(&last, finished);
    io.say(&format!("rang update apply: {said}; {}", recorded.sha.as_ref().map_or(format!("nothing to record in {ETC}"), |sha| format!("recorded in {ETC} as {sha}"))));
    for m in &recorded.services {
        io.say(&format!("rang update apply: {m}"));
    }
    say_left("rang update apply", &recorded.sorted, io);
    say_staged("rang update apply", &recorded.staged, io);
    let restart = restart();
    if let Some(why) = &restart {
        io.say(&format!("rang update apply: restart needed: {why}"));
    }
    let no_image = loader::renew("rang update apply", io) | no_image;
    let mut problems = Vec::new();
    if !ok || !left.is_empty() {
        let what = if left.is_empty() { "apk reports an error".into() } else { format!("apk could not do all of it; not done: {}", count_and_names(&left)) };
        problems.push(format!("{what} (its own messages are above). What was done is recorded; when the cause is gone, rang update apply does the rest"));
    }
    if begin.late && !recorded.uncommitted().is_empty() {
        problems.push(format!("the record is incomplete: what was there before the update that was cut off is not known, so these may be its changes, and are not committed: {}", path_list(&recorded.uncommitted().into_iter().map(String::into_bytes).collect::<Vec<_>>())));
    }
    if let Err(e) = kept {
        problems.push(format!("the end of the update could not be written down, so rang update status is not right: {e}. When the cause is gone, rang update apply does that"));
    }
    if !problems.is_empty() {
        return Err((1, problems.join("; ")));
    }
    if io.json {
        let (installed, removed, upgraded) = &recorded.delta;
        let _ = writeln!(
            io.out,
            "{{\"ok\":true,\"verb\":\"update apply\",\"upgraded\":{},\"installed\":{},\"removed\":{},\"commit\":{},\"uncommitted\":{},\"restart\":{},\"boot_image\":{}}}",
            json_names(upgraded),
            json_names(installed),
            json_names(removed),
            recorded.sha.as_ref().map_or("null".into(), |s| format!("\"{s}\"")),
            json_names(&recorded.uncommitted()),
            restart.map_or("null".into(), |r| json_string(&r)),
            !no_image
        );
    }
    Ok(if no_image { boot::EXIT_BOOT_IMAGE } else { 0 })
}

/// The packages in `from`, which apk has verified, go to those that are kept for `rang rollback`
/// (`cache`), in `to`. Each gets its name there whole and on the disk, over one that has it
/// already: that may be what a copy left that was cut off. `link` is `hard_link`; where it
/// cannot, on another file system, it is a copy. What could not be kept is said; it is no
/// reason to stop.
fn hand_over(from: &Path, to: &Path, link: &dyn Fn(&Path, &Path) -> std::io::Result<()>, io: &mut Io) {
    let in_dir = |dir: &Path| std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
    let ends = |p: &Path, end: &str| p.file_name().is_some_and(|n| n.to_string_lossy().ends_with(end));
    for left in in_dir(to).iter().filter(|p| ends(p, HALF)) {
        let _ = std::fs::remove_file(left);
    }
    let mut failed = Vec::new();
    for package in in_dir(from).iter().filter(|p| ends(p, ".apk")) {
        let Some(name) = package.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
        let half = to.join(format!(".{name}{HALF}"));
        let kept = link(package, &half)
            .or_else(|_| std::fs::copy(package, &half).map(|_| ()))
            .and_then(|()| std::fs::File::open(&half)?.sync_all())
            .and_then(|()| std::fs::rename(&half, to.join(&name)));
        // Also when it went well: a name for the same file is not renamed over another one of it.
        let _ = std::fs::remove_file(&half);
        failed.extend(kept.err().map(|e| format!("{name}: {e}")));
    }
    failed.extend(sync_dir(to).err());
    if !failed.is_empty() {
        io.fail(&format!("rang update apply: note: not kept for a later rang rollback without a network: {}", failed.join("; ")));
    }
}

/// The end of the name of a package that `hand_over` has not finished.
const HALF: &str = ".ao-tmp";

/// What tells one boot image from another: made anew, it has another time.
fn image() -> Option<(std::time::SystemTime, u64)> {
    let m = std::fs::metadata(IMAGE).ok()?;
    Some((m.modified().ok()?, m.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "(1/4) Upgrading m-base (1.0-r0 -> 1.1-r0)\n(2/4) Installing p-new@edge (1.0-r0)\n(3/4) Downgrading lib.c+ (2_beta1-r0 -> 1~2-r0)\n(4/4) Purging p-old (1.0-r0)\nOK: 50.4 MiB in 46 packages\n";

    #[test]
    fn the_steps_of_apk_are_read_and_one_that_is_not_understood_is_an_error() {
        let got = steps(LIST).unwrap();
        let short: Vec<String> = got.iter().map(|s| format!("{} {} {}", s.what, s.name, s.versions())).collect();
        assert_eq!(short, ["upgrade m-base 1.0-r0 -> 1.1-r0", "install p-new 1.0-r0", "downgrade lib.c+ 2_beta1-r0 -> 1~2-r0", "remove p-old 1.0-r0"]);
        assert_eq!(steps("OK: 50.4 MiB in 46 packages\n"), Ok(Vec::new()));
        for bad in ["(1/1) Eating jq (1-r0)", "(1/1) Installing jq", "(1/1) Installing j\x1b[2Jq (1-r0)", "(1/1) Installing jq (1-r0\x1b[2J)", "(1/1) Installing -q (1)", "("] {
            let e = steps(bad).unwrap_err();
            assert!(e.contains("not understood") && !e.contains('\x1b'), "{e}");
        }
    }

    #[test]
    fn packages_are_handed_over_whole_by_link_and_by_copy() {
        let dir = std::env::temp_dir().join(format!("rang-hand-over-{}", std::process::id()));
        let refused = |_: &Path, _: &Path| Err(std::io::Error::from(std::io::ErrorKind::CrossesDevices));
        let linked = |from: &Path, to: &Path| std::fs::hard_link(from, to);
        let ways: [&dyn Fn(&Path, &Path) -> std::io::Result<()>; 2] = [&linked, &refused];
        for way in ways {
            let _ = std::fs::remove_dir_all(&dir);
            let (from, to) = (dir.join("from"), dir.join("to"));
            for (file, text) in [("from/a-1.0a.apk", "all of a"), ("from/b-1.0b.apk", "all of b"), ("from/APKINDEX.gz", "index"), ("to/a-1.0a.apk", "all"), ("to/.b-1.0b.apk.ao-tmp", "al"), ("to/.d-1.0d.apk.ao-tmp", "of a package that is not handed over again"), ("to/c-1.0c.apk", "c")] {
                std::fs::create_dir_all(dir.join(file).parent().unwrap()).unwrap();
                std::fs::write(dir.join(file), text).unwrap();
            }
            let (mut out, mut err) = (Vec::new(), Vec::new());
            // Twice: an update that goes on hands over what is there already.
            for _ in 0..2 {
                hand_over(&from, &to, way, &mut Io { out: &mut out, err: &mut err, json: false });
                let mut there: Vec<(String, String)> = std::fs::read_dir(&to).unwrap().flatten().map(|e| (e.file_name().into_string().unwrap(), std::fs::read_to_string(e.path()).unwrap())).collect();
                there.sort();
                assert_eq!(there, [("a-1.0a.apk", "all of a"), ("b-1.0b.apk", "all of b"), ("c-1.0c.apk", "c")].map(|(n, t)| (n.to_string(), t.to_string())));
            }
            assert!(out.is_empty() && err.is_empty(), "{}", String::from_utf8_lossy(&err));
            std::fs::remove_dir_all(&to).unwrap();
            hand_over(&from, &to, way, &mut Io { out: &mut out, err: &mut err, json: false });
            assert!(String::from_utf8_lossy(&err).contains("a-1.0a.apk: "), "{}", String::from_utf8_lossy(&err));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_package_apk_could_not_write_is_found() {
        assert_eq!(broken("P:a\nV:1\nF:usr\n\nP:b\nV:1.1-r0\nf:f\nF:usr\n\nP:c\nf:s\n\n"), BTreeSet::from(["b".into(), "c".into()]));
        assert_eq!(broken(""), BTreeSet::new());
    }

    #[test]
    fn what_is_downloaded_for_a_step() {
        let of = |l: &str| steps(l).unwrap().iter().map(|s| (s.what, s.package().unwrap_or_default())).collect::<Vec<_>>();
        assert_eq!(of("(1/3) Upgrading a (1-r0 -> 2-r0)\n(2/3) Installing b@edge (1-r0)\n(3/3) Purging c (1-r0)\n"), [("upgrade", "a=2-r0".into()), ("install", "b=1-r0".into()), ("remove", String::new())]);
        assert_eq!(of("(1/2) Reinstalling a (1-r0)\n(2/2) [APK unavailable, skipped] Reinstalling b (1-r0)\n"), [("reinstall", "a=1-r0".into()), ("stuck", String::new())]);
    }

    const DB: &str = "C:Q1a=\nP:a\nV:1-r0\nT:text\nF:etc\nR:a.conf\na:0:0:644\nF:usr/bin\nR:a\n\nC:Q1b=\nP:b\nV:1-r0\nF:etc/b\nR:b.conf\nf:f\n\nC:Q1c=\nP:c\nV:1-r0\nF:etc\nR:c.conf\n\n";

    #[test]
    fn what_an_update_began_with_is_kept_whole_or_not_taken() {
        let scripts = [("a-1-r0.Q1a=.post-deinstall".to_string(), "#!/bin/sh\ndeluser a\n".to_string()), ("c-1-r0.Q1c=.trigger".into(), "c".into())];
        let mut b = Begun::new(BTreeSet::from([b"motd".to_vec(), b"with\nline".to_vec()]), DB);
        b.add(DB, &scripts, &BTreeSet::from(["a", "b", "not-there"]));
        assert_eq!(pkgs_of(&b.db), pkgs_of(DB));
        assert_eq!(broken(&b.db), BTreeSet::from(["b".into()]));
        assert_eq!(worldlock::owned_paths(&b.db, &BTreeSet::from(["a", "b", "c"])), ["etc/a.conf", "usr/bin/a", "etc/b/b.conf"].map(String::from).into());
        assert!(!b.db.contains("text") && b.scripts == scripts[..1] && !b.late);
        let bytes = b.encode();
        assert_eq!(Begun::decode(&bytes).as_ref(), Some(&b));
        for end in 0..bytes.len() {
            assert_eq!(Begun::decode(&bytes[..end]), None, "{end}");
        }
        assert_eq!(Begun::decode(&[&bytes[..], b"x"].concat()), None);
        assert_eq!(Begun::decode(b"motd\0"), None);
    }

    #[test]
    fn after_a_cut_the_files_of_before_stay_and_new_packages_are_added() {
        let mut b = Begun::new(BTreeSet::new(), DB);
        b.add(DB, &[], &BTreeSet::from(["a"]));
        // The cut one replaced a and removed b, which it had not noted; c is as it was.
        let now = "C:Q1x=\nP:a\nV:2-r0\nF:etc\nR:new.conf\n\nC:Q1c=\nP:c\nV:1-r0\nF:etc\nR:c.conf\n\n";
        b.add(now, &[], &BTreeSet::from(["a", "c"]));
        assert_eq!(worldlock::owned_paths(&b.db, &BTreeSet::from(["a", "b", "c"])), ["etc/a.conf", "etc/c.conf", "usr/bin/a"].map(String::from).into());
        assert_eq!(pkgs_of(&b.db), pkgs_of(DB));
        assert!(!b.late);
        b.add(now, &[], &BTreeSet::from(["b"]));
        assert!(b.late, "nobody knows what b had");
    }

    #[test]
    fn what_another_operation_makes_of_an_update_that_was_cut_off() {
        let dir = std::env::temp_dir().join(format!("rang-cut-off-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        TEST_ROOT.with(|r| *r.borrow_mut() = Some(dir.clone()));
        let differs = || Err("it differs".to_string());
        // No update was cut off: `rang rollback` asks all the same, the others do not even look.
        assert_eq!((settle(&|| Ok(())), settle(&differs)), (Ok(()), differs()));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!((unfinished("who", &mut Io { out: &mut out, err: &mut err, json: false }), under_way()), (Ok(()), Ok(())));
        std::fs::create_dir_all(begun().parent().unwrap()).unwrap();
        std::fs::write(begun(), "x").unwrap();
        // Something of it is open: the note stays, and the way on is named. Otherwise it goes.
        assert_eq!(settle(&differs), Err(format!("it differs. {FINISH}")));
        assert!(FINISH.contains("rang update apply") && begun().exists());
        assert_eq!(settle(&|| Ok(())), Ok(()));
        assert!(!begun().exists());
        // A note that cannot be taken away is not passed over: the next one would go by it.
        std::fs::create_dir(begun()).unwrap();
        assert!(settle(&|| Ok(())).is_err_and(|e| e.contains("could not be removed")));
        TEST_ROOT.with(|r| *r.borrow_mut() = None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn what_was_there_before_an_update_is_not_its_own() {
        let db = "C:Q1a=\nP:a\nV:1-r0\nF:etc\nR:a.conf\nF:usr/bin\nR:a\n\nC:Q1b=\nP:b\nV:1-r0\nF:usr/bin\nR:b\n\n";
        let mut begin = Begun::new([b"motd".to_vec()].into(), db);
        begin.add(db, &[], &["a"].into());
        assert!(begin.had(&pkgs_of(db).unwrap()));
        assert!(!begin.had(&pkgs_of(&db.replace("1-r0", "2-r0")).unwrap()) && !begin.had(&[]));
        // `a` is what the update is about; `b` it leaves alone.
        assert!(begin.older("/etc/motd") && begin.older("/usr/bin/b"));
        assert!(!begin.older("/etc/a.conf") && !begin.older("/etc/group") && !begin.older("/usr/bin/a"));
        // Nobody wrote down all that there was.
        begin.late = true;
        assert!(!begin.older("/usr/bin/b"));
    }

    #[test]
    fn a_step_is_done_when_the_database_says_so() {
        let pkgs = |l: &[(&str, &str)]| l.iter().map(|(n, v)| Pkg { name: n.to_string(), version: v.to_string(), checksum: "x".into() }).collect::<Vec<_>>();
        let done = |on: &[Pkg]| steps(LIST).unwrap().iter().map(|s| s.is_done(on)).collect::<Vec<_>>();
        assert_eq!(done(&pkgs(&[("m-base", "1.0-r0"), ("lib.c+", "2_beta1-r0"), ("p-old", "1.0-r0")])), [false; 4]);
        assert_eq!(done(&pkgs(&[("m-base", "1.1-r0"), ("p-new", "1.0-r0"), ("lib.c+", "1~2-r0")])), [true; 4]);
    }

    #[test]
    fn the_digest_is_of_the_list_and_of_all_of_it() {
        let of = |s: &str| Look { plan: Plan { steps: steps(s).unwrap(), command: Vec::new() }, repositories: Vec::new() }.digest();
        assert_eq!(of(LIST), of(&LIST.replace("50.4 MiB", "50.5 MiB")));
        assert_ne!(of(LIST), of(&LIST.replace("1.1-r0", "1.1-r1")));
        assert_ne!(of(LIST), of(&LIST.replace("Purging", "Installing")));
        assert_ne!(of(LIST), of(""));
    }

    #[test]
    fn why_there_is_no_list_is_said_in_one_clean_line() {
        let e = no_index("WARNING: updating and opening http://h/main/x86_64/APKINDEX.tar.gz: BAD signature\nWARNING: opening http://h/p: HTTP 404: Not Found\x1b[2J\n");
        assert!(e.starts_with("signature error: ") && e.contains("http://h/main") && e.contains("404: Not Found\\u{1b}[2J"), "{e}");
        assert!(no_index("WARNING: opening http://h/p: Connection refused\nERROR: Not continuing\n").starts_with("an index could not be had: opening http://h/p: Connection refused"));
        assert!(no_index("ERROR: Refusing to use untrusted repository indexes: UNTRUSTED signature\n").starts_with("signature error: "));
        assert!(no_index("ERROR: unable to select packages:\n  jq (no such package):\n    required by: world[jq]\n").ends_with(": unable to select packages: jq (no such package): required by: world[jq]"));
        assert_eq!(no_index(""), "apk could not say what an update would do: it gave no reason");
    }

    #[test]
    fn dates_and_ages() {
        assert_eq!(seconds("1970-01-01", "00:00"), Some(0));
        assert_eq!(seconds("2000-02-29", "00:01:59"), Some(951_782_460));
        assert_eq!(seconds("2026-12-27", "11:24:12"), Some(1_798_370_640));
        for (d, t) in [("2026-13-01", "00:00"), ("2026-12", "00:00"), ("2026-12-01", "00"), ("x", "00:00"), ("1969-01-01", "00:00")] {
            assert_eq!(seconds(d, t), None, "{d} {t}");
        }
        let at = 1_000_000_000;
        for (later, want) in [(0, "less than an hour old"), (3600, "1 hour old"), (47 * 3600, "47 hours old"), (48 * 3600, "2 days old"), (900 * 3600, "37 days old")] {
            assert_eq!(age(at, at + later), want);
        }
        assert_eq!(age(at + 7200, at), "later than the clock of this machine");
    }

    #[test]
    fn a_word_that_is_none_is_a_usage_error() {
        for args in [&[][..], &["now"], &["check", "--yes"], &["apply", "jq"], &["status", "-y"]] {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            assert_eq!(run(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>(), &mut out, &mut err), 2, "{args:?}");
            assert!(out.is_empty() && !err.is_empty());
        }
    }
}
