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
//! shown. Everything is downloaded before the first package is touched (`--cache-predownload`).
use super::*;
use crate::{agent::json_string, cnf, sha256};
use std::os::unix::fs::DirBuilderExt;

/// No list could be made: an index was not fetched, or did not verify. Never "up to date".
const EXIT_NO_VERDICT: u8 = 4;
/// Done and recorded, but there is no boot image of the kernel that was installed.
const EXIT_BOOT_IMAGE: u8 = 5;
const KERNEL: &str = "/usr/share/kernel/lts/kernel.release";
const IMAGE: &str = "/boot/efi/Alpine/linux-lts.efi";
/// The most that apk may say, and the longest a look may take for one of its two steps.
const MOST: usize = 1 << 20;
const LONGEST: Duration = Duration::from_secs(300);

pub const HELP: &str = "\
usage: rang update check [--json]           what an update would do; changes nothing
       rang update apply [--yes] [--json]   the same list, a question, and the update
       rang update status [--json]          the last update, and whether a restart is due
Exit status of check: 0 up to date; 1 there is something to do; 2 usage error;
4 not known: an index could not be fetched, or its signature is not good.
Exit status of apply: 0 done, or nothing to do; 1 failed or not confirmed; 2 usage error,
or nobody to ask; 3 denied; 4 as above, nothing was changed; 5 done, without a new boot image.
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
in /etc/apk/keys, which apk verifies. There is no way back to the versions before.
.PP
\\fBcheck\\fR downloads the index of every repository anew, into a directory of its own that is
removed at the end, and prints what would be upgraded, installed, downgraded, repaired
(what apk could not write the last time) and removed. It needs
no root and changes nothing on the system. Each repository is listed with the date its index was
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
than was shown. All packages are downloaded before the first is replaced. What changed is one commit
in the /etc repository (\\(lqupdate: 3 upgraded\\(rq), with /etc/apk/world.lock; an edit of somebody
in /etc is left out of it and stays. An edit of /etc/apk/world that is not committed is refused:
that is for \\fBrang apply\\fR.
.PP
If apk stops in the middle, the message says what was done and what was not; what was done is
recorded, and \\fBapply\\fR again does the rest. After a power cut or a kill, \\fBstatus\\fR says
that an update was cut off; \\fBapply\\fR again finishes and records it. When a new boot image was
made, for a new kernel mostly, \\fBapply\\fR and \\fBstatus\\fR say that a restart is needed; if the
new image could not be made, the exit status is 5.
.PP
Exit status of \\fBcheck\\fR: 0 up to date; 1 there is something to do; 2 usage error; 4 not known.
Of \\fBapply\\fR: 0 done, or nothing to do; 1 failed or not confirmed; 2 usage error, or nobody to
ask; 3 denied; 4 not known, nothing was changed; 5 done and recorded, without a new boot image. Of
\\fBstatus\\fR: 0; 2 usage error.
";

/// One thing apk would do: `upgrade`, `install`, `downgrade`, `reinstall` or `remove`; or
/// `repair`: apk could not write all of a package before, and there is no newer one (`broken`).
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

    /// apk's line for a step: `(2/4) Upgrading jq (1.8.1-r0 -> 1.8.2-r0)`.
    fn parse(line: &str) -> Option<Step> {
        let (verb, rest) = line.split_once(") ")?.1.split_once(' ')?;
        let (name, versions) = rest.split_once(" (")?;
        let versions = versions.strip_suffix(')')?;
        let (from, to) = versions.split_once(" -> ").unwrap_or((versions, versions));
        let (what, from, to) = match verb {
            "Upgrading" => ("upgrade", from, to),
            "Downgrading" => ("downgrade", from, to),
            "Installing" => ("install", "", to),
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

/// What an update would do now, and the indexes that this rests on.
#[derive(Debug)]
struct Look {
    steps: Vec<Step>,
    repositories: Vec<Repository>,
}

impl Look {
    /// Stands for the list that was shown to somebody.
    fn digest(&self) -> String {
        sha256::hex(self.steps.iter().map(|s| format!("{} {} {}\n", s.what, s.name, s.versions())).collect::<String>().as_bytes())
    }

    fn print(&self, io: &mut Io) {
        for r in &self.repositories {
            io.say(&match &r.dated {
                Some((date, secs)) => format!("{}: index of {date} UTC, {}", clean(&r.url), age(*secs, now())),
                None => format!("{}: index of an unknown date", clean(&r.url)),
            });
        }
        for what in ["upgrade", "install", "reinstall", "repair", "downgrade", "remove"] {
            let of: Vec<&Step> = self.steps.iter().filter(|s| s.what == what).collect();
            if !of.is_empty() {
                io.say(&format!("{what} ({}):", of.len()));
                of.iter().for_each(|s| io.say(&format!("  {} {}", s.name, s.versions())));
            }
        }
    }

    fn json(&self) -> String {
        let repositories: Vec<String> = self.repositories.iter().map(|r| format!("{{\"url\":{},\"index\":{}}}", json_string(&r.url), r.dated.as_ref().map_or("null".into(), |d| format!("\"{}Z\"", d.0.replace(' ', "T"))))).collect();
        let steps: Vec<String> = self.steps.iter().map(|s| format!("{{\"do\":\"{}\",\"package\":\"{}\",\"from\":\"{}\",\"to\":\"{}\"}}", s.what, s.name, s.from, s.to)).collect();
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

/// Asks apk what an upgrade would do, with indexes that are fetched now into `dir`, an
/// empty directory. Changes nothing outside of it.
fn look(dir: &Path) -> Result<Look, String> {
    let said = dir.join("said");
    let apk = |args: &[&str], more: &[&Path]| -> Result<(bool, String, String), String> {
        let file = std::fs::File::create(&said).map_err(|e| format!("cannot write {}: {e}", said.display()))?;
        let mut c = Command::new("apk");
        c.args(args).args(more).stderr(file);
        let (ok, out) = sub::capture(&mut c, MOST, LONGEST).ok_or_else(|| format!("apk could not be run, or was not done after {} seconds", LONGEST.as_secs()))?;
        if out.len() > MOST {
            return Err("apk says more than can be read".into());
        }
        Ok((ok, String::from_utf8_lossy(&out).into_owned(), String::from_utf8_lossy(&std::fs::read(&said).unwrap_or_default()).into_owned()))
    };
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
    let (ok, out, err) = apk(&["update", "--root"], &[&root, Path::new("--cache-dir"), &cache])?;
    if !ok || index_unreachable(&err) {
        return Err(no_index(&err));
    }
    let urls: Vec<&str> = out.lines().filter_map(|l| Some(l.strip_suffix(']')?.rsplit_once(" [")?.1)).collect();
    if urls.is_empty() {
        return Err(format!("no repository is named in {}", vendor::REPOSITORIES));
    }
    // From the same files, whatever the repositories have by now.
    let (ok, out, err) = apk(&["upgrade", "--simulate", "--preupgrade=no", "--cache-max-age", "100000", "--cache-dir"], &[&cache])?;
    let db = installed_db()?;
    let broken = broken(&db);
    // `1 error; 50 MiB in 46 packages` and nothing else: that is what is broken already.
    if !ok && (broken.is_empty() || !err.is_empty() || !out.lines().last().is_some_and(|l| l.contains(" error"))) {
        return Err(no_index(&err));
    }
    let mut steps = steps(&out)?;
    for p in pkgs_of(&db)?.into_iter().filter(|p| broken.contains(&p.name)) {
        if !steps.iter().any(|s| s.name == p.name) {
            steps.push(Step { what: "repair", name: p.name, from: p.version.clone(), to: p.version });
        }
    }
    Ok(Look { steps, repositories: urls.iter().map(|u| Repository { url: u.to_string(), dated: dated(&cache, u) }).collect() })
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

fn state(name: &str) -> PathBuf {
    Path::new("/var/lib").join(product_id()).join(name)
}

/// There from before apk changes a package until the change is recorded. It holds the paths of
/// `/etc` that had changes before that, each ended by a NUL.
fn begun() -> PathBuf {
    state("update.begun")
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
    (!of.is_empty() && of == this_boot()).then(|| "the boot image was made again since the machine was started".to_string())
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
    let cut = begun().exists();
    if cut {
        io.say(&format!("{who}: the last update was cut off{}", if apply { ": this one finishes and records it" } else { "; rang update apply finishes it" }));
    }
    if look.steps.is_empty() {
        io.say(&format!("{who}: up to date: the repositories have nothing newer for this system"));
    }
    if apply && (cut || !look.steps.is_empty()) {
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
    if !look.steps.is_empty() {
        io.say(&format!("{who}: {} package(s) to change; nothing was changed: rang update apply does it", look.steps.len()));
    }
    if io.json {
        let _ = writeln!(io.out, "{{\"ok\":true,\"verb\":\"update {}\",{},\"cut_off\":{cut}}}", if apply { "apply" } else { "check" }, look.json());
    }
    u8::from(!apply && !look.steps.is_empty())
}

/// `status`: what is known without the network and without root.
fn status(io: &mut Io) -> u8 {
    let (last, cut, restart) = (read(done()), begun().exists(), restart());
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
    let status = match lock(io) {
        Ok(_lock) => update(digest, io),
        Err(e) => Err((1, e)),
    };
    status.unwrap_or_else(|(status, e)| {
        io.fail(&format!("rang update apply: {}", e.trim_start_matches("ao: ")));
        status
    })
}

/// The update, under the lock. `digest`: that of the list somebody said yes to.
fn update(digest: &str, io: &mut Io) -> Result<u8, (u8, String)> {
    const UNCHANGED: &str = "nothing was changed";
    let unchanged = |e: String| (1, format!("{e}; {UNCHANGED}"));
    if !has_repo() {
        return Err(unchanged(format!("{ETC} is not a git repository on this system, so an update could not be recorded")));
    }
    let mut b = before_commit().map_err(|e| (1, e))?;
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
    if look.digest() != digest {
        return Err(unchanged("what the repositories have is not what was shown any more: look again".into()));
    }
    // An update that was cut off left files in /etc as well: they are looked at as this one's.
    let marker = begun();
    let _ = marker.parent().map(std::fs::create_dir_all);
    let resumed = match std::fs::read(&marker) {
        Ok(paths) => {
            b.dirty = nul_paths(&paths);
            true
        }
        Err(_) => write_atomic(&marker, &b.dirty.iter().flat_map(|p| [p, &b"\0"[..]].concat()).collect::<Vec<u8>>(), 0o600, None).map(|()| false).map_err(unchanged)?,
    };
    let (kernel, image) = (read(KERNEL), image());
    let db = installed_db().map_err(unchanged)?;
    let extras = tried_extras(&records_of(&records, None), &b.world, &b.head);
    let mut was = pkgs_of(&db).map_err(unchanged)?;
    if let (true, Some((_, lock))) = (resumed, &b.lock) {
        // What the one that was cut off began with is what the last commit recorded.
        let tried = try_only(&extras).map_err(unchanged)?;
        was.retain(|p| tried.contains(&p.name));
        was.extend(lock.pkgs.iter().cloned());
    }
    let taken = Taken { texts: head_texts().map_err(unchanged)?, scripts: script_store(), db, pkgs: was.clone() };
    let cache = dir.0.join("cache");
    let cache = cache.to_string_lossy();
    let args = |applet| ["--no-progress", "--cache-dir", &cache, "--cache-max-age", "100000", "--cache-packages", "--cache-predownload", applet];
    let repair: Vec<String> = look.steps.iter().filter(|s| s.what == "repair").map(|s| s.name.clone()).collect();
    if !repair.is_empty() {
        apk(io, &args("fix"), &repair);
    }
    // Its status says as well whether that worked.
    let ok = look.steps.is_empty() || apk(io, &args("upgrade"), &[]);
    drop(dir);

    let now_there = installed_pkgs().map_err(|e| (1, format!("the update ran, and what it did is not known: {e}")))?;
    if !ok && worldlock::same_set(&was, &now_there) && image == self::image() {
        // As it was before, unless something in /etc says otherwise.
        let _ = dirty_paths().is_ok_and(|now| now == b.dirty) && std::fs::remove_file(&marker).is_ok();
        return Err(unchanged("apk could not download or replace the packages (its own messages are above)".into()));
    }
    let broken = installed_db().map(|db| broken(&db)).unwrap_or_default();
    let left: Vec<String> = look.steps.iter().filter(|s| !s.is_done(&now_there) || broken.contains(&s.name)).map(|s| s.name.clone()).collect();
    let counted = |n: (usize, usize, usize)| {
        let parts: Vec<String> = [(n.2, "upgraded"), (n.0, "installed"), (n.1, "removed")].iter().filter(|p| p.0 > 0).map(|(n, what)| format!("{n} {what}")).collect();
        let stopped = if left.is_empty() { String::new() } else { format!(", {} not done", left.len()) };
        format!("update: {}{stopped}", if parts.is_empty() { "no package changed".into() } else { parts.join(", ") })
    };
    let recorded = match record_transaction(&b, &taken, &was, &extras, &|_, n| counted(n)) {
        Ok(recorded) => recorded,
        Err(e) => {
            let also: Vec<String> = [e.why].into_iter().chain(e.left).chain(unrecord(&b)).collect();
            return Err((1, format!("the packages were changed, but that could not be recorded in {ETC}: {}. When the cause is gone, rang update apply records it", also.join("; "))));
        }
    };
    let (kernel_new, image_new) = (read(KERNEL) != kernel, self::image() != image);
    let said = recorded.message.trim_start_matches("update: ").to_string();
    // A restart that an update before this one asked for is still due.
    let last = format!("{}\n{said}\n{}\n", now(), if image_new || restart().is_some() { this_boot() } else { String::new() });
    // The marker goes last: until then this is an update that was cut off.
    let kept = write_atomic(&done(), last.as_bytes(), 0o644, None).and_then(|()| std::fs::remove_file(&marker).map_err(|e| format!("{}: {e}", marker.display())));
    if let Err(e) = kept {
        io.fail(&format!("rang update apply: note: rang update status will not be right: {e}"));
    }
    io.say(&format!("rang update apply: {said}; {}", recorded.sha.as_ref().map_or(format!("nothing to record in {ETC}"), |sha| format!("recorded in {ETC} as {sha}"))));
    say_left("rang update apply", &recorded.sorted, io);
    say_staged("rang update apply", &recorded.staged, io);
    let restart = restart();
    if let Some(why) = &restart {
        io.say(&format!("rang update apply: restart needed: {why}"));
    }
    if !ok {
        let what = if left.is_empty() { "apk reports an error".into() } else { format!("apk could not do all of it; not done: {}", count_and_names(&left)) };
        return Err((1, format!("{what} (its own messages are above). What was done is recorded; when the cause is gone, rang update apply does the rest")));
    }
    // What the one that was cut off did about the image is not known.
    let no_image = !image_new && (kernel_new || resumed && other_kernel().is_some());
    if no_image {
        io.fail(&format!("rang update apply: no boot image was made of the new kernel {}: the machine may still start the one before. As root, /usr/libexec/os/boot-image makes it, or says why it cannot", read(KERNEL).trim()));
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
    Ok(if no_image { EXIT_BOOT_IMAGE } else { 0 })
}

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
    fn a_package_apk_could_not_write_is_found() {
        assert_eq!(broken("P:a\nV:1\nF:usr\n\nP:b\nV:1.1-r0\nf:f\nF:usr\n\nP:c\nf:s\n\n"), BTreeSet::from(["b".into(), "c".into()]));
        assert_eq!(broken(""), BTreeSet::new());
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
        let of = |s: &str| Look { steps: steps(s).unwrap(), repositories: Vec::new() }.digest();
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
