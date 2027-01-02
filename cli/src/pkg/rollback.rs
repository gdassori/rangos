//! `rang generations` and `rang rollback` (T05.12; ruling 1.32, X22 of
//! plan/design/00-cross-area.md; the decisions are in D05.12 of 05-software.md).
//!
//! A generation is a commit of `/etc` on the way from the last one back to the installer's.
//! A rollback makes the system what one of them says - the packages of its lock file, to the
//! build, and its `/etc` - and records that as a new commit: history is only added to.
//!
//! The order, under the lock of every package operation. What a step relies on is on the disk
//! before the step begins ("synced": syncfs, which takes files and directories alike), because
//! apk itself syncs nothing: after a power cut its database may name a package whose files
//! are empty.
//! 1. nothing is changed yet: the generation is found, the system is what its own record
//!    says (`rang diff`), nothing is being tried, somebody can still log in afterwards, and
//!    every package it needs is on the disk, whole, by its checksum. Those are hard links in
//!    a directory of this program: what empties the cache meanwhile does not take them. That
//!    directory, with copies of apk's database and scripts, is synced;
//! 2. a note is left there (`Halted`) of where the system comes from and where it goes, and
//!    fsynced with its directory. It relies on 1: whoever finds it finds the packages too.
//!    From here until the end `ao` and `rang apply` refuse, and `rang rollback` goes on or
//!    goes back;
//! 3. apk installs and removes, in one transaction, without a repository: every package is
//!    asked for by its checksum. Synced; then the note says that the packages are on the
//!    disk. Without that, and after another start of the machine, a run believes nothing of
//!    apk's database about the packages in question: it installs them again;
//! 4. the files of `/etc` are written, each beside the old one, fsynced and renamed, then the
//!    lines of accounts in `shadow`. A run that goes on compares every one of them;
//! 5. the boot image is made again if what it is made of differs (`feeds_image`); the program
//!    that makes it syncs the ESP. A run that goes on makes it again whenever the
//!    generations it is between differ in that: it cannot know what the image holds. What else
//!    makes the image old, a package without the kernel, is looked at when all is done (`boot::follow`);
//! 6. the commit is built (git syncs its objects), its id goes into the note, all is synced,
//!    then the branch moves. The id in the history is the one proof that the rollback is
//!    complete: with it 1 to 5 are on the disk. No other commit ends a rollback;
//! 7. synced, then the note is removed, then the directory.
//!
//! A commit somebody makes while a rollback is not finished stands on neither generation.
//! Both ways on make the system what the generation says, as every rollback does: what that
//! commit changed is undone with it, and it stays in the history.
//!
//! What a rollback leaves as it is on the disk: every file no commit may hold
//! (`diff::secret_kind`), `/etc/.gitignore`, which is about the repository and not about the
//! system, and what somebody changed in `/etc` while it ran, which is named.
use super::*;

/// How many generations `rang generations` lists for a person who does not ask for all.
const SHOWN: usize = 20;
const UNCHANGED: &str = "nothing was changed";
const IGNORE_REL: &str = ".gitignore";

type Tree = BTreeMap<Vec<u8>, Entry>;

/// One commit of `/etc`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Gen {
    id: String,
    short: String,
    /// ISO 8601, and as a person reads it, in the time of this system.
    iso: String,
    date: String,
    subject: String,
    /// Its lock file; `None`: it has none, or one that cannot be read as one.
    lock: Option<std::rc::Rc<WorldLock>>,
}

impl Gen {
    fn named(&self) -> String {
        format!("{} ({})", self.short, shown(&self.subject))
    }
}

/// `s` made safe to print.
fn shown(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}

/// The contents of git objects, in the order asked; `None` for one that is not there.
fn blobs(names: &[String]) -> Result<Vec<Option<Vec<u8>>>, String> {
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let asked: String = names.iter().map(|n| format!("{n}\n")).collect();
    let answer = git_io(&["cat-file", "--batch"], asked.as_bytes())?;
    parse_batch(&answer, names.len()).ok_or_else(|| "git cat-file: unexpected answer".to_string())
}

/// What `git cat-file --batch` answers: for each object `<object> blob <size>`, a newline,
/// the content and a newline; or `<name> missing`.
fn parse_batch(answer: &[u8], count: usize) -> Option<Vec<Option<Vec<u8>>>> {
    let mut found = Vec::new();
    let mut at = 0;
    for _ in 0..count {
        let len = answer.get(at..)?.iter().position(|c| *c == b'\n')?;
        let header = std::str::from_utf8(&answer[at..at + len]).ok()?;
        at += len + 1;
        if header.ends_with(" missing") {
            found.push(None);
            continue;
        }
        let size: usize = header.rsplit(' ').next()?.parse().ok()?;
        found.push(Some(answer.get(at..at.checked_add(size)?)?.to_vec()));
        at += size + 1;
    }
    Some(found)
}

/// Every generation, the last one first.
fn generations() -> Result<Vec<Gen>, String> {
    generations_from("HEAD")
}

fn generations_from(commit: &str) -> Result<Vec<Gen>, String> {
    let log = git_out(&["--no-optional-locks", "log", "--first-parent", "-z", "--date=format-local:%Y-%m-%d %H:%M", "--format=%H%x1f%h%x1f%cI%x1f%cd%x1f%s", commit, "--"])?;
    let mut gens = Vec::new();
    for line in String::from_utf8_lossy(&log).split('\0').filter(|l| !l.is_empty()) {
        let mut f = line.splitn(5, '\x1f').map(str::to_string);
        let (Some(id), Some(short), Some(iso), Some(date), Some(subject)) = (f.next(), f.next(), f.next(), f.next(), f.next()) else {
            return Err("git log: unexpected answer".to_string());
        };
        gens.push(Gen { id, short, iso, date, subject, lock: None });
    }
    // The lock files: most commits after one another have the same, which is read once.
    let asked: String = gens.iter().map(|g| format!("{}:{LOCK_REL}\n", g.id)).collect();
    let answer = git_io(&["cat-file", "--batch-check=%(objectname)"], asked.as_bytes())?;
    let answer = String::from_utf8_lossy(&answer).into_owned();
    let objects: Vec<Option<&str>> = answer.lines().map(|l| Some(l).filter(|l| !l.ends_with(" missing"))).collect();
    if objects.len() != gens.len() {
        return Err("git cat-file: unexpected answer".to_string());
    }
    let distinct: Vec<String> = objects.iter().flatten().map(|o| o.to_string()).collect::<BTreeSet<_>>().into_iter().collect();
    let locks: BTreeMap<&str, Option<std::rc::Rc<WorldLock>>> = distinct
        .iter()
        .zip(blobs(&distinct)?)
        .map(|(o, text)| (o.as_str(), text.and_then(|t| worldlock::parse(&String::from_utf8_lossy(&t)).ok()).map(std::rc::Rc::new)))
        .collect();
    for (g, object) in gens.iter_mut().zip(&objects) {
        g.lock = object.and_then(|o| locks.get(o).cloned().flatten());
    }
    Ok(gens)
}

/// The generation whose id a note has.
fn generation(id: &str) -> Result<Gen, String> {
    let gone = || format!("{} names {id:.7}, which is not a commit: rang diff says what differs; delete it when the system is as it should be", work_dir().join("note").display());
    generations_from(id)?.into_iter().next().ok_or_else(gone)
}

/// The generation a person names: the start of its id, as `rang generations` prints it. No
/// other word of git's is one.
fn find<'a>(gens: &'a [Gen], word: &str) -> Result<&'a Gen, String> {
    let word = word.to_ascii_lowercase();
    let mut fits = gens.iter().filter(|g| word.len() >= 4 && g.id.starts_with(&word));
    match (fits.next(), fits.next()) {
        (Some(g), None) => Ok(g),
        (Some(_), Some(_)) => Err(format!("more than one generation begins with {word}: give more of its id")),
        _ => Err(format!("there is no generation {}: rang generations --all lists them", printable(&word))),
    }
}

/// What a generation changed: `+` came, `-` went, `~` is another version or build.
fn summary(g: &Gen, before: Option<&Gen>) -> String {
    let Some(lock) = &g.lock else { return "no package lock: not one to go back to".to_string() };
    let Some(was) = before.and_then(|b| b.lock.as_ref()) else { return format!("{} packages", lock.pkgs.len()) };
    let (added, removed, changed) = worldlock::delta(&was.pkgs, &lock.pkgs);
    let mut words: Vec<String> = Vec::new();
    for (mark, names) in [('+', added), ('-', removed), ('~', changed)] {
        words.extend(names.iter().map(|n| format!("{mark}{n}")));
    }
    match words.len() {
        0 => "no package".to_string(),
        n if n > 6 => format!("{} and {} more", words[..5].join(" "), n - 5),
        _ => words.join(" "),
    }
}

/// The packages of `lock` that are neither installed nor among `files`, those of the cache.
fn not_here<'a>(lock: &'a WorldLock, installed: &[Pkg], files: &BTreeSet<String>) -> Vec<&'a Pkg> {
    lock.pkgs.iter().filter(|p| !installed.contains(p) && !cache::file_name(p).is_some_and(|f| files.contains(&f))).collect()
}

fn text(gens: &[Gen], all: bool, installed: &[Pkg], files: &BTreeSet<String>) -> String {
    let mut s = String::new();
    let count = if all { gens.len() } else { gens.len().min(SHOWN) };
    let rows: Vec<String> = (0..count).map(|i| summary(&gens[i], gens.get(i + 1))).collect();
    let wide = rows.iter().map(|r| r.chars().count()).max().unwrap_or(0).min(36);
    for (i, (g, row)) in gens.iter().zip(&rows).enumerate() {
        let missing = g.lock.as_ref().map_or(0, |l| not_here(l, installed, files).len());
        let note = if missing > 0 { format!("  (needs the network: {} not on this disk)", packages_are(missing)) } else { String::new() };
        s += &format!("{} {}  {}  {row:<wide$}  {}{note}\n", if i == 0 { '*' } else { ' ' }, g.short, g.date, shown(&g.subject));
    }
    if count < gens.len() {
        s += &format!("  {} older ones: rang generations --all\n", gens.len() - count);
    }
    s
}

fn json(gens: &[Gen], installed: &[Pkg], files: &BTreeSet<String>) -> String {
    let rows: Vec<String> = gens
        .iter()
        .enumerate()
        .map(|(i, g)| {
            let was = gens.get(i + 1).and_then(|b| b.lock.as_ref());
            let (added, removed, changed) = match (&g.lock, was) {
                (Some(l), Some(w)) => worldlock::delta(&w.pkgs, &l.pkgs),
                _ => Default::default(),
            };
            let missing: Vec<String> = g.lock.iter().flat_map(|l| not_here(l, installed, files)).map(full_name).collect();
            format!(
                "{{\"id\":{},\"date\":{},\"subject\":{},\"packages\":{},\"added\":{},\"removed\":{},\"changed\":{},\"missing\":{}}}",
                quote(&g.id),
                quote(&g.iso),
                quote(&g.subject),
                g.lock.as_ref().map_or("null".to_string(), |l| l.pkgs.len().to_string()),
                json_names(&added),
                json_names(&removed),
                json_names(&changed),
                json_names(&missing)
            )
        })
        .collect();
    format!("{{\"ok\":true,\"verb\":\"generations\",\"generations\":[{}]}}", rows.join(","))
}

fn packages_are(n: usize) -> String {
    format!("{n} {}", if n == 1 { "package is" } else { "packages are" })
}

fn full_name(p: &Pkg) -> String {
    format!("{}-{}", p.name, p.version)
}

/// What follows `rang generations` and `rang rollback`.
#[derive(Debug, Default, PartialEq, Eq)]
struct Args {
    all: bool,
    json: bool,
    gen: Option<String>,
}

fn parse_args(verb: &str, args: &[String]) -> Result<Args, String> {
    let mut a = Args::default();
    for arg in args {
        match arg.as_str() {
            "--json" => a.json = true,
            "--all" if verb == "generations" => a.all = true,
            _ if arg.starts_with('-') => return Err(format!("unknown flag: {}", printable(arg))),
            _ if verb == "rollback" && a.gen.is_none() => {
                if !(4..=40).contains(&arg.len()) || !arg.bytes().all(|c| c.is_ascii_hexdigit()) {
                    return Err(format!("not the id of a generation: {} (rang generations lists them)", printable(arg)));
                }
                a.gen = Some(arg.clone());
            }
            _ => return Err(format!("unexpected argument: {}", printable(arg))),
        }
    }
    if verb == "rollback" && a.gen.is_none() {
        return Err("which generation? rang generations lists them".to_string());
    }
    Ok(a)
}

/// `rang generations [--all] [--json]` and `rang rollback <generation> [--json]` as typed by
/// the user (or by root). Both run as root: only root may read the repository of `/etc`.
/// Nothing is asked: a rollback takes nothing away that another one does not bring back, but for
/// the password of an account that goes (rang(1), ROLLBACK).
pub fn run_user(verb: &'static str, args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let a = match parse_args(verb, args) {
        Ok(a) => a,
        Err(e) => {
            let _ = writeln!(err, "rang {verb}: {e}");
            return 2;
        }
    };
    let mut io = Io { out, err, json: a.json };
    if is_root() {
        return request(verb, &a, &mut io);
    }
    let mut words = vec![verb];
    if a.all {
        words.push("--all");
    }
    if a.json {
        words.push("--json");
    }
    words.extend(a.gen.as_deref());
    elevate(&format!("rang {verb}"), &words, &mut io)
}

/// The same words, from doas: checked again.
pub(super) fn run_priv(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    match parse_args(&args[0], &args[1..]) {
        Ok(a) => request(&args[0], &a, &mut Io { out, err, json: a.json }),
        Err(e) => {
            let _ = writeln!(err, "ao-priv {}: {e}", args[0]);
            2
        }
    }
}

fn request(verb: &str, a: &Args, io: &mut Io) -> u8 {
    // Reading waits too: a list made in the middle of a change would be wrong.
    let mut settled = true;
    let taken = lock_for(&format!("rang {verb}"), io).and_then(|held| match settle::settle(&format!("rang {verb}"), io) {
        // A list can be made whatever a stopped operation left of git's index.
        Err(msg) if a.gen.is_none() => {
            io.fail(&msg);
            settled = false;
            Ok(held)
        }
        // Nor is a request that was cut off anything a list waits for.
        done if a.gen.is_none() => done.map(|()| held),
        done => done.and_then(|()| request::finish(&format!("rang {verb}"), io)).map(|()| held),
    });
    let _lock = match taken {
        Ok(l) => l,
        Err(msg) => {
            io.fail(&msg);
            return 1;
        }
    };
    if !has_repo() {
        io.fail(&format!("rang {verb}: {ETC} is not a git repository on this system, so there are no generations"));
        return 1;
    }
    match &a.gen {
        None => list(a, settled, io),
        Some(word) => {
            let image = boot::before();
            let done = rollback(word, io);
            let failed = done.as_ref().is_ok_and(|d| d.boot_image == Some(false));
            // What the two generations have in `/etc` had its image already, if they differ there.
            let not_booted = match &done {
                Ok(d) if d.boot_image.is_some() => boot::look("rang rollback", &image, failed, io) | loader::renew("rang rollback", io),
                _ => boot_follows("rang rollback", &image, done.is_ok(), false, io),
            };
            match done {
                Ok(done) => {
                    if a.json {
                        let _ = writeln!(io.out, "{}", done.json(not_booted));
                    }
                    cache::keep("rang rollback", &installed_pkgs().unwrap_or_default(), io);
                    if not_booted {
                        boot::EXIT_BOOT_IMAGE
                    } else {
                        0
                    }
                }
                Err(msg) => {
                    io.fail(&format!("rang rollback: {msg}"));
                    1
                }
            }
        }
    }
}

/// `settled`: git's index is right (`settle`). If not, that was said, it is no success, and what a
/// rollback left is only looked at: its note stays until the index has followed its commit.
fn list(a: &Args, settled: bool, io: &mut Io) -> u8 {
    match generations().and_then(|gens| Ok((gens, installed_pkgs()?))) {
        Ok((gens, installed)) => {
            let files = cache::files();
            let _ = if a.json { writeln!(io.out, "{}", json(&gens, &installed, &files)) } else { write!(io.out, "{}", text(&gens, a.all, &installed, &files)) };
            // The list is right whatever that says; but nobody is to take it for all there is to say.
            match if settled { Halted::here() } else { Halted::standing() } {
                Ok(None) => u8::from(!settled),
                Ok(Some(h)) => {
                    io.fail(&format!("rang generations: {}", h.advice()));
                    u8::from(!settled)
                }
                Err(e) => {
                    io.fail(&format!("rang generations: whether a rollback was not finished is not known: {e}"));
                    1
                }
            }
        }
        Err(e) => {
            io.fail(&format!("rang generations: {e}"));
            1
        }
    }
}

// ---------------------------------------------------------------------------
// the note of a rollback under way
// ---------------------------------------------------------------------------

/// The directory of a rollback under way: its note, its packages, what apk's database and
/// its scripts were when it began. Root's alone.
fn work_dir() -> PathBuf {
    on_disk(Path::new("/var/lib").join(product_id()).join("rollback"))
}

/// A rollback that has begun to change the system and has not ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Halted {
    /// The generation it goes to, and the last one when it began.
    to: String,
    from: String,
    /// The start of the machine (`this_boot`) in which apk's database was last known to be
    /// right about the packages; it is as long as the machine runs.
    boot: String,
    /// The packages are those of one generation, and on the disk.
    synced: bool,
    /// The commit that records it, once that is built: in the history, the rollback is done.
    commit: Option<String>,
}

impl Halted {
    fn encode(&self) -> String {
        let commit = self.commit.as_ref().map_or(String::new(), |c| format!("commit {c}\n"));
        format!("to {}\nfrom {}\nboot {}\npackages {}\n{commit}", self.to, self.from, self.boot, if self.synced { "synced" } else { "changing" })
    }

    fn decode(note: &str) -> Option<Halted> {
        let mut lines = note.strip_suffix('\n')?.split('\n');
        let id = |id: &str| Some(id.to_string()).filter(|id| id.len() >= 40 && id.bytes().all(|c| c.is_ascii_hexdigit()));
        let mut next = |key: &str| lines.next()?.strip_prefix(key);
        let (to, from, boot) = (id(next("to ")?)?, id(next("from ")?)?, next("boot ")?.to_string());
        let synced = match next("packages ")? {
            "synced" => true,
            "changing" => false,
            _ => return None,
        };
        let commit = match lines.next() {
            Some(line) => Some(id(line.strip_prefix("commit ")?)?),
            None => None,
        };
        lines.next().is_none().then_some(Halted { to, from, boot, synced, commit })
    }

    /// Leaves the note, on the disk with its directory.
    fn write(&self) -> Result<(), String> {
        let dir = work_dir();
        write_atomic(&dir.join("note"), self.encode().as_bytes(), 0o600, None)?;
        std::fs::File::open(&dir).and_then(|d| d.sync_all()).map_err(|e| format!("{}: {e}", dir.display()))
    }

    /// The note of this system, as it is there. Nothing is changed.
    fn read() -> Result<Option<Halted>, String> {
        let note = work_dir().join("note");
        let text = match std::fs::read_to_string(&note) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("cannot read {}: {e}", note.display())),
        };
        let halted = Halted::decode(&text).ok_or_else(|| format!("{} is malformed: rang diff says what differs; delete it when the system is as it should be", note.display()))?;
        Ok(Some(halted))
    }

    /// The one of this system. When the commit it names is in the history, wherever, the
    /// rollback was stopped after it was done: what is left of it is ended here. Any other
    /// commit says nothing about it. The lock of the package operations is held by the caller.
    fn here() -> Result<Option<Halted>, String> {
        let Some(halted) = Halted::read()? else {
            // Stopped before it changed anything, or when all was done.
            let _ = std::fs::remove_dir_all(work_dir());
            return Ok(None);
        };
        if let Some(commit) = &halted.commit {
            if in_history(commit)? {
                // git's index has followed already: `settle`, which came first.
                retire()?;
                return Ok(None);
            }
        }
        Ok(Some(halted))
    }

    /// `here`, where nothing may be ended or tidied.
    fn standing() -> Result<Option<Halted>, String> {
        let Some(halted) = Halted::read()? else { return Ok(None) };
        let done = halted.commit.as_ref().is_some_and(|c| in_history(c).unwrap_or(false));
        Ok((!done).then_some(halted))
    }

    /// Whether apk's database can be believed about the packages this one changes.
    fn believed(&self) -> bool {
        self.synced || !self.boot.is_empty() && self.boot == this_boot()
    }

    /// What was found, and the two ways on.
    fn advice(&self) -> String {
        let (to, from) = (&self.to[..7], &self.from[..7]);
        let ways = format!("rang rollback {to} goes on, rang rollback {from} goes back");
        let found = format!("a rollback to {to} was not finished, and the system is between two generations");
        let last = git_out(&["log", "-1", "--format=%H%n%h (%s)"]).ok().and_then(|o| shown_line(&o));
        match last {
            Some((id, last)) if id != self.from => format!("{found}. The last commit of {ETC} is {last}, which is not of that rollback: {ways}; either way what that commit changed is undone too, and it stays in the history"),
            _ => format!("{found}: {ways}"),
        }
    }
}

/// The two lines `<id>` and `<what a person reads>`.
fn shown_line(out: &[u8]) -> Option<(String, String)> {
    let text = String::from_utf8_lossy(out);
    let (id, line) = text.split_once('\n')?;
    Some((id.to_string(), shown(line)))
}

/// What the kernel calls this start of the machine.
fn this_boot() -> String {
    read("/proc/sys/kernel/random/boot_id").trim().to_string()
}

fn in_history(commit: &str) -> Result<bool, String> {
    Ok(String::from_utf8_lossy(&git_out(&["rev-list", "HEAD"])?).lines().any(|id| id == commit))
}

/// Everything written so far is on the disk after this: the files and the directories, of
/// the root, of `/etc` and of the directory of this program.
fn sync() -> Result<(), String> {
    let dir = work_dir();
    let o = Command::new("sync").args(["-f", "/", ETC]).args(dir.parent()).stdin(Stdio::null()).output().map_err(|e| format!("cannot run sync: {e}"))?;
    if o.status.success() {
        return Ok(());
    }
    Err(format!("what was written cannot be brought to the disk ({})", String::from_utf8_lossy(&o.stderr).split_whitespace().collect::<Vec<_>>().join(" ")))
}

/// The note goes, on the disk, when all it stands for is there; then the rest of the
/// directory, which means nothing without it.
fn retire() -> Result<(), String> {
    sync()?;
    let dir = work_dir();
    let gone = std::fs::remove_file(dir.join("note")).and_then(|()| std::fs::File::open(&dir)?.sync_all());
    gone.map_err(|e| format!("cannot remove {}: {e}", dir.join("note").display()))?;
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

/// Refuses while a rollback is not finished: for every operation that changes packages.
pub(super) fn unfinished() -> Result<(), String> {
    match Halted::here()? {
        Some(h) => Err(h.advice()),
        None => Ok(()),
    }
}

/// `unfinished`, for who only asks and does not hold the lock: a rollback may be at work right
/// now, so nothing is ended or tidied here.
pub(super) fn under_way() -> Result<(), String> {
    Halted::standing()?.map_or(Ok(()), |h| Err(h.advice()))
}

/// A new, empty directory for a rollback.
fn new_work_dir() -> Result<PathBuf, String> {
    use std::os::unix::fs::DirBuilderExt;
    let dir = work_dir();
    let made = (|| {
        if dir.exists() {
            std::fs::remove_dir_all(&dir)?;
        }
        std::fs::create_dir_all(dir.parent().unwrap_or(Path::new("/")))?;
        std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
        std::fs::create_dir(dir.join("packages"))
    })();
    made.map_err(|e: std::io::Error| format!("cannot make {}: {e}", dir.display()))?;
    Ok(dir)
}

/// Where apk's database, or its store of scripts next to it, is.
fn apk_db(name: &str) -> Option<PathBuf> {
    worldlock::DB_PATHS.iter().map(|p| on_disk(p).with_file_name(name)).find(|p| p.exists())
}

// ---------------------------------------------------------------------------
// before anything is changed
// ---------------------------------------------------------------------------

/// The files of a commit: path to mode and object.
fn tree(commit: &str) -> Result<Tree, String> {
    git_out(&["ls-tree", "-r", "-z", commit]).map(|o| tree_entries(&o))
}

/// What the entries `asked` of a commit hold, by path.
fn contents(asked: &Tree) -> Result<BTreeMap<Vec<u8>, Held>, String> {
    let objects: Vec<String> = asked.values().map(|(_, oid)| oid.clone()).collect();
    let mut held = BTreeMap::new();
    for ((path, (mode, _)), bytes) in asked.iter().zip(blobs(&objects)?) {
        let bytes = bytes.ok_or_else(|| format!("the repository of {ETC} lacks the content of {}", path_list(std::slice::from_ref(path))))?;
        held.insert(path.clone(), if mode == "120000" { Held::Link(bytes) } else { Held::File { exec: mode == "100755", bytes } });
    }
    Ok(held)
}

fn content_of(tree: &Tree, path: &str) -> Result<Option<String>, String> {
    let Some((_, oid)) = tree.get(path.as_bytes()) else { return Ok(None) };
    Ok(blobs(std::slice::from_ref(oid))?.remove(0).map(|b| String::from_utf8_lossy(&b).into_owned()))
}

/// Whether a path is one a rollback writes: a plain file or a link, which is neither
/// `apk/world` nor its lock file (these come last, from the generation), nor the ignore
/// rules, nor in `secret`.
fn rolled(path: &[u8], entry: Option<&Entry>, secret: &[Vec<u8>]) -> bool {
    let special = [WORLD_REL, LOCK_REL, IGNORE_REL].iter().any(|p| p.as_bytes() == path);
    let kind = entry.is_none_or(|(mode, _)| matches!(mode.as_str(), "100644" | "100755" | "120000"));
    !special && kind && !secret.iter().any(|s| s == path)
}

/// The files of `/etc` that every installed system has and that nothing makes again: without them
/// nobody can log in (`passwd`, `group`), or the machine does not start as it should, now or with
/// its next boot image. (The password hashes are in no generation, and are never taken away.)
const VITAL: [&str; 5] = ["passwd", "group", "inittab", "fstab", "kernel/cmdline"];

/// Those of `VITAL` that going to `theirs` would delete: one of `here` has it, the last commit or
/// a generation an interrupted rollback is between, and `theirs` does not.
fn would_lose(here: &[&Tree], theirs: &Tree) -> Vec<String> {
    let has = |tree: &Tree, path: &str| tree.contains_key(path.as_bytes());
    VITAL.iter().filter(|p| !has(theirs, p) && here.iter().any(|t| has(t, p))).map(|p| format!("{ETC}/{p}")).collect()
}

/// Account names of a passwd-like file, in its order.
fn account_names(file: &str) -> Vec<&str> {
    file.lines().filter_map(|l| l.split_once(':')).map(|(n, _)| n).filter(|n| !n.is_empty()).collect()
}

/// `shadow` (or `gshadow`) for the accounts of `accounts`, the passwd (or group) file: the
/// lines there are stay as they are, those of accounts it lacks go, and an account without a
/// line gets `line`, one that locks it. With the names that came and those that went.
fn shadow_for(accounts: &str, shadow: &str, line: &dyn Fn(&str) -> String) -> (String, Vec<String>, Vec<String>) {
    let names = account_names(accounts);
    let has = account_names(shadow);
    let gone: Vec<String> = has.iter().filter(|n| !names.contains(n)).map(|n| n.to_string()).collect();
    let come: Vec<String> = names.iter().filter(|n| !has.contains(n)).map(|n| n.to_string()).collect();
    if gone.is_empty() && come.is_empty() {
        return (shadow.to_string(), come, gone);
    }
    let mut text: String = shadow.lines().filter(|l| !l.split_once(':').is_some_and(|(n, _)| gone.iter().any(|g| g == n))).map(|l| format!("{l}\n")).collect();
    text.extend(come.iter().map(|n| line(n)));
    (text, come, gone)
}

fn locked_line(name: &str) -> String {
    let days = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86400);
    format!("{name}:!:{days}:0:99999:7:::\n")
}

fn has_shell(line: &str) -> bool {
    !matches!(line.rsplit(':').next().map(str::trim), None | Some("" | "/sbin/nologin" | "/usr/sbin/nologin" | "/bin/false" | "/usr/bin/false"))
}

/// Whether anybody can log in and become root: root, or a member of wheel, with a shell and
/// a password (`shadow`) that is not a locked one.
fn somebody_logs_in(passwd: &str, group: &str, shadow: &str) -> bool {
    let wheel: Vec<&str> = group.lines().find(|l| l.starts_with("wheel:")).and_then(|l| l.rsplit(':').next()).map(|m| m.split(',').map(str::trim).collect()).unwrap_or_default();
    passwd.lines().filter(|l| has_shell(l)).filter_map(|l| l.split(':').next()).filter(|n| *n == "root" || wheel.contains(n)).any(|n| {
        let line = shadow.lines().find(|l| l.split(':').next() == Some(n));
        line.and_then(|l| l.split(':').nth(1)).is_some_and(|hash| !hash.starts_with(['!', '*']))
    })
}

/// Makes sure that every package of `needed` is on the disk, in `dir/packages`, whole and by
/// its checksum; what is not in the cache is asked of the repositories. Then the packages of
/// `back`, those the way back would need, as far as they are there. Nothing of the system is
/// changed. Which files had to be downloaded is returned.
fn gather(gen: &Gen, needed: &[&Pkg], back: &[&Pkg], tree: &Tree, dir: &Path, io: &mut Io) -> Result<Vec<String>, String> {
    let packages = dir.join("packages");
    let link = |p: &Pkg| {
        let Some(name) = cache::file_name(p) else { return };
        let (from, to) = (Path::new(cache::DIR).join(&name), packages.join(&name));
        if !to.exists() && std::fs::hard_link(&from, &to).is_err() {
            let _ = std::fs::copy(&from, &to);
        }
    };
    needed.iter().chain(back).for_each(|p| link(p));
    let keys = keys_for(tree, dir)?;
    let lacks = |good: &[&Pkg]| needed.iter().filter(|p| !good.contains(p)).copied().collect::<Vec<&Pkg>>();
    let missing = lacks(&cache::verified(needed, &packages, keys.as_deref())?);
    if missing.is_empty() {
        return Ok(Vec::new());
    }
    io.say(&format!("rang rollback: of {}, {} not on this disk any more: asking the repositories", gen.short, packages_are(missing.len())));
    for p in &missing {
        if let Some(name) = cache::file_name(p) {
            let _ = std::fs::remove_file(packages.join(name));
        }
    }
    // The repositories of that generation, and the keys of both.
    let mut more: Vec<String> = Vec::new();
    if let Some(repositories) = content_of(tree, "apk/repositories")? {
        let file = dir.join("repositories");
        std::fs::write(&file, repositories).map_err(|e| format!("cannot write {}: {e}", file.display()))?;
        more.extend(["--repositories-file".to_string(), file.display().to_string()]);
    }
    if let Some(keys) = &keys {
        more.extend(["--keys-dir".to_string(), keys.display().to_string()]);
    }
    let more: Vec<&str> = more.iter().map(String::as_str).collect();
    let offline = !cache::refresh(&more);
    if cache::fetch(&more, &missing, &packages).is_err() {
        // apk fetches all or none: one after the other, to tell which there are.
        for p in missing.iter().filter(|_| !offline && missing.len() > 1) {
            let _ = cache::fetch(&more, &[p], &packages);
        }
    }
    let still = lacks(&cache::verified(needed, &packages, keys.as_deref())?);
    if still.is_empty() {
        return Ok(missing.iter().filter_map(|p| cache::file_name(p)).collect());
    }
    let names: Vec<String> = still.iter().map(|p| full_name(p)).collect();
    let why = if offline { "and the repositories cannot be reached to download them: connect to the network and run this again" } else { "and the repositories do not offer these builds any more" };
    Err(format!("{} needs packages that are not kept on this disk any more ({}), {why}; {UNCHANGED}", gen.named(), names.join(" ")))
}

/// The keys to check the packages of a generation with, when it has one the system lacks
/// now: a directory with both. A package of a repository added by then was checked with it.
fn keys_for(tree: &Tree, dir: &Path) -> Result<Option<PathBuf>, String> {
    let theirs: Tree = tree.iter().filter(|(p, (mode, _))| p.starts_with(b"apk/keys/") && mode != "120000" && !etc_file(p).exists()).map(|(p, e)| (p.clone(), e.clone())).collect();
    if theirs.is_empty() {
        return Ok(None);
    }
    let keys = dir.join("keys");
    let made = (|| -> Result<(), std::io::Error> {
        std::fs::create_dir_all(&keys)?;
        for entry in std::fs::read_dir(crate::vendor::KEYS_DIR)? {
            let entry = entry?;
            if entry.path().is_file() {
                std::fs::copy(entry.path(), keys.join(entry.file_name()))?;
            }
        }
        Ok(())
    })();
    made.map_err(|e| format!("cannot prepare the keys in {}: {e}", keys.display()))?;
    for (path, held) in contents(&theirs)? {
        if let (Some(name), Held::File { bytes, .. }) = (etc_file(&path).file_name(), held) {
            std::fs::write(keys.join(name), bytes).map_err(|e| format!("cannot write {}: {e}", keys.display()))?;
        }
    }
    Ok(Some(keys))
}

/// The keys `keys_for` prepared in `dir`, if it had to.
fn keys_in(dir: &Path) -> Option<PathBuf> {
    Some(dir.join("keys")).filter(|k| k.is_dir())
}

// ---------------------------------------------------------------------------
// the files of /etc
// ---------------------------------------------------------------------------

/// The first directory on the way to `rel` (below `root`) that is a link: what is written
/// through it would not be in `/etc`.
fn through_a_link(root: &Path, rel: &Path) -> bool {
    let mut at = root.to_path_buf();
    let parents: Vec<_> = rel.parent().map(|p| p.components().collect()).unwrap_or_default();
    parents.iter().any(|c| {
        at.push(c);
        at.is_symlink()
    })
}

/// Makes the path `rel` below `root` what `held` says. A file that is there keeps its mode
/// and its owner, except that git's "executable" is followed. For one that is not, `known`
/// is what its package gives it. git keeps no mode, so without that nothing is known of it:
/// it is then root's alone, and `Ok(true)` says so.
fn put(root: &Path, rel: &Path, held: &Held, known: Option<(u32, u32, u32)>) -> Result<bool, String> {
    let path = root.join(rel);
    let failed = |e: std::io::Error| format!("{} could not be written ({e})", path.display());
    let there = match std::fs::symlink_metadata(&path) {
        Ok(m) => Some(m),
        Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => None,
        Err(e) => return Err(failed(e)),
    };
    let make_parent = || std::fs::create_dir_all(path.parent().unwrap_or(root)).map_err(failed);
    match held {
        Held::Gone => match there {
            Some(m) if !m.is_dir() => std::fs::remove_file(&path).map(|_| false).map_err(|e| format!("{} could not be removed ({e})", path.display())),
            _ => Ok(false),
        },
        Held::Link(target) => {
            use std::os::unix::ffi::OsStrExt;
            make_parent()?;
            let new = path.with_file_name(".rollback.ao-tmp");
            let _ = std::fs::remove_file(&new);
            std::os::unix::fs::symlink(std::ffi::OsStr::from_bytes(target), &new).and_then(|_| std::fs::rename(&new, &path)).map(|_| false).map_err(failed)
        }
        Held::File { exec, bytes } => {
            make_parent()?;
            let (mode, uid, gid, unknown) = match (there.filter(|m| m.is_file()), known) {
                (Some(m), _) => (m.mode() & 0o7777, m.uid(), m.gid(), false),
                (None, Some((mode, uid, gid))) => (mode, uid, gid, false),
                (None, None) if *exec => (0o755, 0, 0, false),
                (None, None) => (0o600, 0, 0, true),
            };
            let mode = if *exec { mode | (mode & 0o444) >> 2 | 0o100 } else { mode & !0o111 };
            write_atomic(&path, bytes, mode, is_root().then_some((uid, gid)))?;
            Ok(unknown)
        }
    }
}

/// Removes the directories above `rel` that are empty now, up to one a package owns.
fn prune(root: &Path, rel: &Path, owned: &BTreeSet<String>) {
    for dir in rel.ancestors().skip(1).filter(|d| !d.as_os_str().is_empty()) {
        if owned.contains(&*dir.to_string_lossy()) || std::fs::remove_dir(root.join(dir)).is_err() {
            return;
        }
    }
}

/// What becomes of a path that differs, or has to: written; as it should be already; or left,
/// because somebody else changed it.
#[derive(Debug, PartialEq, Eq)]
enum Fate {
    Write,
    Done,
    Left,
}

/// `now`: what the file holds. `want`: what the generation has there. `ours`: apk's change by
/// the evidence `rang apply` goes by. `untouched`: it is still what the last commit has.
/// `begun`: what the runs of an interrupted rollback may have written there.
fn fate(now: &Held, want: &Held, ours: bool, untouched: bool, begun: &[Held]) -> Fate {
    if now == want {
        Fate::Done
    } else if ours || untouched || begun.contains(now) {
        Fate::Write
    } else {
        Fate::Left
    }
}

// ---------------------------------------------------------------------------
// the rollback
// ---------------------------------------------------------------------------

/// What a rollback did.
#[derive(Debug, Default)]
struct Done {
    to: String,
    commit: Option<String>,
    installed: Vec<String>,
    removed: Vec<String>,
    changed: Vec<String>,
    /// Files of the generation that no commit may hold: not taken.
    not_taken: Vec<String>,
    uncommitted: Vec<String>,
    /// Whether the boot image could be made again; `None` when that was not asked for here.
    boot_image: Option<bool>,
}

impl Done {
    fn json(&self, not_booted: bool) -> String {
        format!(
            "{{\"ok\":true,\"verb\":\"rollback\",\"to\":{},\"commit\":{},\"installed\":{},\"removed\":{},\"changed\":{},\"not_taken\":{},\"uncommitted\":{},\"boot_image_failed\":{not_booted}}}",
            quote(&self.to),
            self.commit.as_deref().map_or("null".to_string(), quote),
            json_names(&self.installed),
            json_names(&self.removed),
            json_names(&self.changed),
            json_names(&self.not_taken),
            json_names(&self.uncommitted)
        )
    }
}

fn names(paths: &[Vec<u8>]) -> Vec<String> {
    paths.iter().map(|p| String::from_utf8_lossy(p).into_owned()).collect()
}

/// Rolls back to the generation `word` names. An error that ends in "nothing was changed"
/// says so; any other says what state the system is in and which command goes on.
fn rollback(word: &str, io: &mut Io) -> Result<Done, String> {
    let unchanged = |e: String| format!("{e}; {UNCHANGED}");
    let gens = generations().map_err(unchanged)?;
    let last = gens.first().ok_or_else(|| unchanged(format!("{ETC} has no commit")))?;
    let halted = Halted::here().map_err(unchanged)?;
    // The two generations a stopped one is between, the way it goes on first. Whatever
    // somebody did to the history since, they are named and found by their ids.
    let mut between: Vec<Gen> = Vec::new();
    if let Some(h) = &halted {
        let mut ids = vec![&h.to, &h.from];
        ids.dedup();
        for id in ids {
            between.push(generation(id).map_err(|e| unchanged(format!("{}; {e}", h.advice())))?);
        }
    }
    let to = match (&halted, find(&between, word)) {
        (None, _) => find(&gens, word).map_err(unchanged)?,
        (Some(_), Ok(to)) => to,
        (Some(h), Err(_)) => return Err(unchanged(h.advice())),
    };
    // Whatever started it: a rollback, an update, an ao.
    apk_ended("rang rollback", io).map_err(unchanged)?;
    let mut b = look_commit().map_err(|e| e.replacen("ao: ", "", 1))?;
    let tried = records_of(&try_records().map_err(unchanged)?, None);
    if !tried.is_empty() {
        return Err(unchanged(format!("{0} is only being tried: keep it (ao try --promote {0}) or remove it (ao rm {0}) first", tried.join(" "))));
    }
    if halted.is_none() {
        update::settle(&crate::diff::drift).map_err(unchanged)?;
    }

    // What the generation is.
    let theirs = tree(&to.id).map_err(unchanged)?;
    let ours = tree(&last.id).map_err(unchanged)?;
    let lock = to.lock.clone().ok_or_else(|| unchanged(format!("{} has no usable {LOCK_REL}, so its packages are not known", to.named())))?;
    let lock_file = content_of(&theirs, LOCK_REL).map_err(unchanged)?.unwrap_or_default();
    let world = content_of(&theirs, WORLD_REL).map_err(unchanged)?.ok_or_else(|| unchanged(format!("{} has no {WORLD_REL}", to.named())))?;
    let crypttab = content_of(&theirs, "crypttab").map_err(unchanged)?.unwrap_or_default();
    let secret = crate::diff::never_commit_with(theirs.keys(), &crypttab);
    let begun = between.iter().map(|g| tree(&g.id)).collect::<Result<Vec<Tree>, String>>().map_err(unchanged)?;
    let wanted: BTreeSet<Vec<u8>> = ours.keys().chain(theirs.keys()).filter(|p| ours.get(*p) != theirs.get(*p) && rolled(p, theirs.get(*p), &secret)).cloned().collect();

    let db = installed_db().map_err(unchanged)?;
    let scripts = script_store();
    let installed = pkgs_of(&db).map_err(unchanged)?;
    let broken = worldlock::broken_pkgs(&db);
    let (here, needed): (Vec<&Pkg>, Vec<&Pkg>) = lock.pkgs.iter().partition(|p| installed.contains(p));
    // Installed, by apk's database, and to be installed again: what apk marked as damaged,
    // and, when that database cannot be believed, every package that was being changed.
    let mut again: Vec<&Pkg> = here.iter().filter(|p| broken.contains(&p.name)).copied().collect();
    let mut doubted: Vec<&Pkg> = Vec::new();
    if halted.as_ref().is_some_and(|h| !h.believed()) {
        let before = pkgs_of(&read(work_dir().join("installed"))).unwrap_or_default();
        let sets: Vec<&[Pkg]> = between.iter().filter_map(|g| g.lock.as_ref()).map(|l| l.pkgs.as_slice()).chain([before.as_slice()]).collect();
        doubted = here.iter().filter(|p| !again.contains(p) && sets.iter().any(|s| !s.contains(p))).copied().collect();
    }
    let gone: Vec<&Pkg> = installed.iter().filter(|p| !lock.pkgs.iter().any(|q| q.name == p.name)).collect();
    if let Some(p) = gone.iter().find(|p| PROTECTED.contains(&p.name.as_str()) && p.name != "claude-code") {
        return Err(unchanged(format!("{} does not have {}, which the system needs to boot, to install or to record changes", to.named(), p.name)));
    }
    if halted.is_none() && needed.is_empty() && again.is_empty() && gone.is_empty() && wanted.is_empty() && b.head == world {
        io.say(&format!("rang rollback: nothing to do: the system is what {} says", to.named()));
        return Ok(Done { to: to.id.clone(), ..Done::default() });
    }
    let vital = would_lose(&begun.iter().chain([&ours]).collect::<Vec<_>>(), &theirs);
    if !vital.is_empty() {
        return Err(unchanged(format!("{} does not have {}, without which nobody could log in or the system would not start", to.named(), vital.join(", "))));
    }
    let or_here = |path: &str| content_of(&theirs, path).map(|c| c.unwrap_or_else(|| read(etc_file(path.as_bytes()))));
    let (passwd, group) = (or_here("passwd").map_err(unchanged)?, or_here("group").map_err(unchanged)?);
    let shadow = read("/etc/shadow");
    if somebody_logs_in(&read("/etc/passwd"), &read("/etc/group"), &shadow) && !somebody_logs_in(&passwd, &group, &shadow_for(&passwd, &shadow, &locked_line).0) {
        return Err(unchanged(format!("nobody could log in and administer the system after that: no account of {} that may has a password here", to.named())));
    }

    if halted.is_none() {
        let names: Vec<String> = gone.iter().map(|p| p.name.clone()).collect();
        desktop_free(&names, Path::new("/proc")).map_err(|e| e.replacen("ao rm: ", "", 1))?;
    }

    // The packages. The ones of the way back are kept at hand too.
    let dir = if halted.is_some() { work_dir() } else { new_work_dir().map_err(unchanged)? };
    let back: Vec<&Pkg> = last.lock.iter().flat_map(|l| &l.pkgs).filter(|p| !lock.pkgs.contains(p)).collect();
    let gathered = gather(to, &[needed.as_slice(), &again].concat(), &[back.as_slice(), &doubted].concat(), &theirs, &dir, io).and_then(|mut fetched| {
        // Of the doubted ones, those that are kept are installed again; of the others only
        // one that apk finds damaged has to be got.
        let kept = cache::verified(&doubted, &dir.join("packages"), keys_in(&dir).as_deref())?;
        let damaged = if kept.len() < doubted.len() { damaged_pkgs()? } else { BTreeSet::new() };
        let get: Vec<&Pkg> = doubted.iter().filter(|p| !kept.contains(p) && damaged.contains(&full_name(p))).copied().collect();
        if !get.is_empty() {
            fetched.extend(gather(to, &get, &[], &theirs, &dir, io)?);
        }
        again.extend(kept.into_iter().chain(get));
        Ok(fetched)
    });
    let fetched = match gathered {
        Ok(f) => f,
        Err(e) if halted.is_none() => {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(e);
        }
        Err(e) => return Err(format!("{}; {}", e.strip_suffix(&format!("; {UNCHANGED}")).unwrap_or(&e), halted.as_ref().map(Halted::advice).unwrap_or_default())),
    };
    if !secret.is_empty() {
        io.say(&format!("rang rollback: {} holds what no commit may hold ({}): that is not taken, the file on this disk stays as it is, and the new generation does not have it", to.named(), names(&secret).join(", ")));
    }

    // The note. From here on the system is between two generations until the end.
    let mut note = match &halted {
        // While the database is not to be believed that has to stay known: the start of the
        // machine in the note is the old one until the packages are synced.
        Some(h) => Halted { boot: if h.believed() { this_boot() } else { h.boot.clone() }, synced: false, commit: None, ..h.clone() },
        None => Halted { to: to.id.clone(), from: last.id.clone(), boot: this_boot(), synced: false, commit: None },
    };
    let written = (|| -> Result<(), String> {
        for name in ["installed", "scripts.tar.gz"] {
            if let Some(file) = apk_db(name).filter(|_| halted.is_none()) {
                std::fs::copy(&file, dir.join(name)).map_err(|e| format!("cannot copy {}: {e}", file.display()))?;
            }
        }
        sync()?;
        note.write()
    })();
    if let Err(e) = written {
        if halted.is_none() {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(unchanged(e));
        }
        return Err(format!("{e}; {}", note.advice()));
    }
    let halfway = note.clone();
    let half = |e: &str| format!("{e}. {}. Until then ao and rang apply refuse", halfway.advice().replacen("was not finished", "is not finished", 1));

    if !needed.is_empty() || !again.is_empty() || !gone.is_empty() {
        let more = if again.is_empty() { String::new() } else { format!(", to install again because they may be damaged: {}", again.len()) };
        io.say(&format!("rang rollback: {}: packages to install: {}, to remove: {}{more}", to.named(), needed.len(), gone.len()));
        if let Err((e, ended)) = transact(&lock, &needed, &again, &gone, &dir, io) {
            let back = write_file(WORLD, if halted.is_none() { b.world.as_bytes() } else { b.head.as_bytes() });
            // apk may have refused before it touched anything. One that was killed tells nothing by
            // its database, which it writes after the files.
            if ended && halted.is_none() && back.is_ok() && installed_db().is_ok_and(|now| now == db) && retire().is_ok() {
                return Err(unchanged(e));
            }
            return Err(half(&e));
        }
    }
    write_file(WORLD, world.as_bytes()).map_err(|e| half(&e))?;
    note.synced = true;
    sync().and_then(|()| note.write()).map_err(|e| half(&e))?;

    // /etc. What changed there since the last commit is apk's, by the evidence `rang apply`
    // goes by, or somebody else's.
    let settled = (|| -> Result<(Vec<Vec<u8>>, BTreeMap<Vec<u8>, Held>), String> {
        let now_db = installed_db()?;
        let saved_db = Some(read(dir.join("installed"))).filter(|db| !db.is_empty()).unwrap_or_else(|| db.clone());
        let saved = [(saved_db.as_str(), scripts_in(&dir.join("scripts.tar.gz"))), (db.as_str(), scripts), (now_db.as_str(), script_store())];
        let sets: Vec<Vec<Pkg>> = saved.iter().map(|(db, _)| pkgs_of(db).unwrap_or_default()).collect();
        let mut touched: BTreeSet<String> = BTreeSet::new();
        for set in &sets {
            let (added, removed, changed) = worldlock::delta(set, &sets[2]);
            touched.extend(added.into_iter().chain(removed).chain(changed));
        }
        for begun in between.iter().filter_map(|g| g.lock.as_ref()) {
            let (added, removed, changed) = worldlock::delta(&sets[0], &begun.pkgs);
            touched.extend(added.into_iter().chain(removed).chain(changed));
        }
        let touched: BTreeSet<&str> = touched.iter().map(String::as_str).collect();
        let mut ev = etcown::Evidence::default();
        for ((db, scripts), pkgs) in saved.iter().zip(&sets) {
            add_evidence(&mut ev, &touched, pkgs, db, scripts);
        }
        b.dirty.clear();
        let mut changed = changed_since(&b)?;
        if halted.is_some() {
            changed.retain(|p| !half_written(p) || std::fs::remove_file(etc_file(p)).is_err());
        }
        let (sorted, _) = sort_changes(&changed, &ev, &head_texts()?, &BTreeSet::new())?;
        let mut ours = sorted.ours;
        if halted.is_some() {
            // What the account tools leave when a script of a package is stopped in them: the
            // new file they were writing, and the copy of the old one.
            ours.extend(["passwd+", "passwd-", "group+", "group-"].map(|p| p.as_bytes().to_vec()));
        }
        write_etc(&wanted, &changed, &ours, &theirs, &begun, &secret, &now_db, io)
    })();
    let (mut left, held) = settled.map_err(|e| half(&format!("the packages are those of {}, its files are not all in {ETC}: {e}", to.short)))?;
    accounts(&ours, halted.is_some(), io).map_err(|e| half(&e))?;

    // The hook of apk has made the image with the files of before, if the kernel changed; or
    // not at all, if it was stopped. An interrupted run may have made it with the files of
    // either generation, and the image does not say.
    let mut trees = begun.iter().chain([&ours]);
    let fed_differently = trees.any(|t| t.keys().chain(theirs.keys()).any(|p| feeds_image(p) && t.get(p) != theirs.get(p)));
    let stopped = halted.is_some() && boot::owed().is_some();
    let boot_image = (stopped || boot::kernel().is_some() && fed_differently).then(|| {
        io.say(&format!("rang rollback: {}: making the boot image again", if stopped { "the boot image is not the one of the installed kernel, or could not be made before" } else { "the generations differ in files of /etc that the boot image is made with" }));
        boot::make(io)
    });

    let message = format!("rollback: to {}", to.named());
    // Its id is in the note, and all the rest on the disk, before the branch moves to it.
    let mut announce = |id: &str| {
        note.commit = Some(id.to_string());
        note.write()?;
        sync()
    };
    let recorded = commit_announced(&held, &world, &lock_file, &message, &mut announce).map_err(|e| half(&format!("the system is what {} says, but that could not be recorded in {ETC}: {}", to.short, after_undo(e.why, &e.left))))?;
    let (sha, staged) = recorded.map_or((None, Vec::new()), |r| (Some(r.sha), r.staged));
    if let Ok(dirty) = dirty_paths() {
        left.extend(dirty.into_iter().filter(|p| held.contains_key(p) && !staged.contains(p)));
        left.sort();
        left.dedup();
    }
    // What was downloaded for this is kept like any other package.
    for name in &fetched {
        let _ = std::fs::rename(dir.join("packages").join(name), Path::new(cache::DIR).join(name));
    }
    retire().map_err(|e| match &sha {
        // The next run finds the commit, and ends it.
        Some(sha) => format!("the system is what {} says, recorded in {ETC} as {sha}, but {e}: a power cut now may undo part of it. When that is put right, run any ao command", to.named()),
        None => half(&e),
    })?;

    let (added, removed, changed) = worldlock::delta(&installed, &lock.pkgs);
    let mut did = Vec::new();
    for (what, names) in [("installed", &added), ("removed", &removed), ("replaced by another version", &changed)] {
        if !names.is_empty() {
            did.push(format!("{what} {}", count_and_names(names)));
        }
    }
    let did = if did.is_empty() { "no package changed".to_string() } else { did.join(", ") };
    match &sha {
        Some(sha) => io.say(&format!("rang rollback: {did}; recorded in {ETC} as {sha} {message}")),
        None => io.say(&format!("rang rollback: {did}; the system is what {} says, and there is nothing to record", to.named())),
    }
    if !left.is_empty() {
        io.say(&format!("rang rollback: left as they are, changed by somebody else while this ran: {}: as root, commit them or take them back (git -C {ETC} status)", path_list(&left)));
    }
    say_staged("rang rollback", &staged, io);
    if lock.world != worldlock::world_entries(&world, &[], world_name) {
        io.say(&format!("rang rollback: that generation's {WORLD} was not applied yet when it was made: rang apply does that"));
    }
    io.say("rang rollback: what is running goes on as it was started: restart the machine to run all of this generation");
    left.extend(staged);
    Ok(Done { to: to.id.clone(), commit: sha, installed: added, removed, changed, not_taken: names(&secret), uncommitted: names(&left), boot_image })
}

/// The one transaction of apk: exactly the packages of `lock`, each asked for by its
/// checksum, and none of `gone`. It sees no repository, only what is installed and the files
/// in `dir`. The world file is left with those requests in it. Those of `again` are
/// installed already, and get a transaction of their own after it (`reinstall`). With an error:
/// whether apk came to its own end, so that its database tells what it did.
fn transact(lock: &WorldLock, needed: &[&Pkg], again: &[&Pkg], gone: &[&Pkg], dir: &Path, io: &mut Io) -> Result<(), (String, bool)> {
    let mut world: String = lock.pkgs.iter().map(|p| format!("{}><{}\n", p.name, p.checksum)).collect();
    world.extend(gone.iter().map(|p| format!("!{}\n", p.name)));
    write_file(WORLD, world.as_bytes()).map_err(|e| (e, true))?;
    let files: Vec<String> = needed.iter().filter_map(|p| cache::file_name(p)).map(|f| dir.join("packages").join(f).display().to_string()).collect();
    let keys = keys_in(dir).map(|k| k.display().to_string());
    let mut args = vec!["--no-network", "--repositories-file", "/dev/null", "--no-progress"];
    if let Some(keys) = &keys {
        args.extend(["--keys-dir", keys.as_str()]);
    }
    args.push("add");
    let status = apk_status(io, &args, &files);
    let mut ended_well = status == Some(0);
    if !again.is_empty() {
        // apk reports a failure for as long as one is marked as damaged.
        reinstall(again, dir, io).map_err(|e| (e, false))?;
        ended_well = true;
    }
    let db = installed_db().map_err(|e| (e, false))?;
    let there = worldlock::same_set(&pkgs_of(&db).map_err(|e| (e, false))?, &lock.pkgs) && worldlock::broken_pkgs(&db).is_empty();
    match (there, ended_well) {
        (true, true) => Ok(()),
        (true, false) => {
            io.say("rang rollback: every package is in place, but apk reports a failure (its own messages are above)");
            Ok(())
        }
        (false, _) if status.is_none() => Err(("apk was stopped in the middle".to_string(), false)),
        (false, _) => Err(("apk did not install and remove all of the packages (its own messages are above)".to_string(), true)),
    }
}

/// Installs packages again that apk takes for installed: `apk add` does nothing about them,
/// not even about one it marked as damaged, and `apk fix` takes the files only from a
/// repository. So one is made of them here. It is not signed: the files were checked, each
/// by its signature and checksum, and are in a directory of root's alone.
fn reinstall(again: &[&Pkg], dir: &Path, io: &mut Io) -> Result<(), String> {
    let repository = dir.join(one_time("again")?);
    let failed = |e: std::io::Error| format!("cannot prepare {}: {e}", repository.display());
    std::fs::create_dir(&repository).map_err(failed)?;
    let mut files = Vec::new();
    for p in again {
        let file = repository.join(format!("{}.apk", full_name(p)));
        std::fs::hard_link(dir.join("packages").join(cache::file_name(p).unwrap_or_default()), &file).map_err(failed)?;
        files.push(file.display().to_string());
    }
    let index = repository.join("index.adb").display().to_string();
    if !apk(io, &["mkndx", "--quiet", "--allow-untrusted", "--output", &index], &files) {
        return Err(format!("apk could not make an index of {}", repository.display()));
    }
    let names: Vec<String> = again.iter().map(|p| p.name.clone()).collect();
    if !apk(io, &["--no-network", "--repositories-file", "/dev/null", "--allow-untrusted", "--repository", &index, "--no-progress", "fix", "--reinstall"], &names) {
        return Err("apk did not install all of the packages again that may be damaged (its own messages are above)".to_string());
    }
    Ok(())
}

/// The packages with a file outside `/etc` that is not what apk installed, or is gone.
fn damaged_pkgs() -> Result<BTreeSet<String>, String> {
    let o = Command::new("apk").args(["audit", "--system", "--packages"]).stdin(Stdio::null()).output().map_err(|e| format!("cannot run apk: {e}"))?;
    if !o.status.success() {
        return Err(format!("apk audit: {}", String::from_utf8_lossy(&o.stderr).split_whitespace().collect::<Vec<_>>().join(" ")));
    }
    Ok(String::from_utf8_lossy(&o.stdout).lines().map(|l| l.trim().to_string()).collect())
}

/// Waits for an apk that is still at work, as that of a run that was killed is: it works on
/// alone, and what its database says before it has ended is not what the system will be. apk
/// holds a lock of its own. `who` says so, when there is something to wait for.
pub(super) fn apk_ended(who: &str, io: &mut Io) -> Result<(), String> {
    apk_ended_in(APK_WAIT, who, io)
}

const APK_WAIT: Duration = Duration::from_secs(600);

fn apk_ended_in(wait: Duration, who: &str, io: &mut Io) -> Result<(), String> {
    let Some(lock) = apk_db("lock") else { return Ok(()) };
    match Lock::take(&lock, wait, &mut || io.say(&format!("{who}: an apk is still at work, maybe that of an interrupted run: waiting for it, {} minutes at most", APK_WAIT.as_secs() / 60))) {
        Ok(_) => Ok(()),
        Err(LockError::Busy) => Err("an apk is still at work: run this again when it has ended".to_string()),
        Err(LockError::Failed(e)) => Err(format!("cannot take the lock of apk: {e}")),
    }
}

/// Whether a path is a file this program or apk writes beside another one before it takes
/// that one's name: left there, it is of a run that was stopped.
pub(super) fn half_written(path: &[u8]) -> bool {
    let path = String::from_utf8_lossy(path);
    let name = path.rsplit('/').next().unwrap_or(&path);
    let of_apk = name.strip_prefix(".apk.").is_some_and(|id| id.len() >= 40 && id.bytes().all(|c| c.is_ascii_hexdigit()));
    of_apk || name.starts_with('.') && name.ends_with(".ao-tmp") || [WORLD_REL, LOCK_REL].iter().any(|p| path.strip_suffix(".new") == Some(p))
}

/// The files of `/etc` that end up in the boot image, or say how it is made: the kernel
/// command line, the hooks, and what mkinitfs copies with the features it has here.
fn feeds_image(path: &[u8]) -> bool {
    let dirs = ["kernel/", "kernel-hooks.d/", "keymap/", "mkinitfs/", "modprobe.d/"];
    path == b"mdadm.conf" || dirs.iter().any(|d| path.starts_with(d.as_bytes()))
}

/// Writes what the generation (`theirs`) has in `/etc`: the paths `wanted`, in which it
/// differs from the last commit, and those `changed` since that commit. Returns what was
/// left as it is, and what the commit gets.
///
/// `begun` is not empty when this run goes on after another: the trees of the generations it
/// is between. A path in which they differ is what the rollback is about, and gets what
/// `theirs` has even when it holds something else: a file can have been half made when the
/// machine stopped. It can be an edit by hand as well, so what it held is put into git's
/// store, and that is said.
#[allow(clippy::too_many_arguments)]
fn write_etc(wanted: &BTreeSet<Vec<u8>>, changed: &BTreeSet<Vec<u8>>, ours: &BTreeSet<Vec<u8>>, theirs: &Tree, begun: &[Tree], secret: &[Vec<u8>], db: &str, io: &mut Io) -> Result<(Vec<Vec<u8>>, BTreeMap<Vec<u8>, Held>), String> {
    let paths: BTreeSet<Vec<u8>> = wanted.union(changed).filter(|p| rolled(p, theirs.get(*p), secret)).cloned().collect();
    let of = |tree: &Tree| contents(&tree.iter().filter(|(p, _)| paths.contains(*p)).map(|(p, e)| (p.clone(), e.clone())).collect());
    let new = of(theirs)?;
    let old = begun.iter().map(of).collect::<Result<Vec<_>, String>>()?;
    let modes = worldlock::etc_modes(db);
    let every: BTreeSet<&str> = db.lines().filter_map(|l| l.strip_prefix("P:")).collect();
    let owned = worldlock::etc_owned(db, &every).dirs;
    let (mut left, mut closed, mut replaced) = (Vec::new(), Vec::new(), Vec::new());
    let disputed = |p: &Vec<u8>| begun.iter().any(|t| t.get(p) != begun[0].get(p));
    let want = |p: &Vec<u8>| new.get(p).cloned().unwrap_or(Held::Gone);
    // What goes comes first, so that a file may stand where a directory was and the reverse.
    let (go, come): (Vec<_>, Vec<_>) = paths.iter().partition(|p| !new.contains_key(*p));
    for path in go.into_iter().chain(come) {
        let file = etc_file(path);
        let rel = file.strip_prefix(ETC).unwrap_or(&file);
        let interrupted: Vec<Held> = old.iter().map(|o| o.get(path).cloned().unwrap_or(Held::Gone)).collect();
        let now = hold(&file)?;
        let mut fate = fate(&now, &want(path), ours.contains(path), !changed.contains(path), &interrupted);
        if fate == Fate::Left && disputed(path) && !through_a_link(Path::new(ETC), rel) {
            if let Held::File { bytes, .. } | Held::Link(bytes) = &now {
                if !bytes.is_empty() {
                    let object = git_io(&["hash-object", "-w", "--stdin"], bytes)?;
                    replaced.push(format!("{} (git -C {ETC} cat-file -p {:.12})", path_list(std::slice::from_ref(path)), String::from_utf8_lossy(&object)));
                }
            }
            fate = Fate::Write;
        }
        match fate {
            Fate::Done => {}
            Fate::Write if !through_a_link(Path::new(ETC), rel) => {
                if put(Path::new(ETC), rel, &want(path), std::str::from_utf8(path).ok().and_then(|p| modes.get(p)).copied())? {
                    closed.push(path.clone());
                }
                if want(path) == Held::Gone {
                    prune(Path::new(ETC), rel, &owned);
                }
            }
            _ => left.push(path.clone()),
        }
    }
    if !replaced.is_empty() {
        io.say(&format!("rang rollback: held neither what the one generation has nor what the other has, half made when the rollback was stopped or changed by hand since, and replaced; what each held is kept: {}", replaced.join(", ")));
    }
    if !closed.is_empty() {
        io.say(&format!("rang rollback: made readable for root only, because the history of {ETC} does not say who may read them: {} (chmod changes that)", names(&closed).join(", ")));
    }
    Ok((left, wanted.iter().map(|p| (p.clone(), want(p))).collect()))
}

/// The lines of accounts in `shadow`, and in `gshadow` where there is one, after `/etc/passwd`
/// (or `/etc/group`) got other names than `ours`, the last commit, has: nothing else of these files is touched, and nothing of them is
/// ever printed but the names.
///
/// `resumed`: this run goes on after another. Then the files are gone through whatever the
/// names are, and what the account tools were writing when they were stopped is removed.
fn accounts(ours: &Tree, resumed: bool, io: &mut Io) -> Result<(), String> {
    for half in ["/etc/shadow+", "/etc/gshadow+"].iter().filter(|_| resumed) {
        match std::fs::remove_file(half) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("cannot remove {half}: {e}")),
            _ => {}
        }
    }
    let passwd = read("/etc/passwd");
    let group_line = |name: &str| format!("{name}:!::\n");
    let files: [(&str, &str, String, &dyn Fn(&str) -> String); 2] = [("/etc/shadow", "passwd", passwd.clone(), &locked_line), ("/etc/gshadow", "group", read("/etc/group"), &group_line)];
    for (file, names, accounts, line) in files {
        let before = content_of(ours, names)?.unwrap_or_default();
        if accounts.is_empty() || (!resumed && account_names(&before) == account_names(&accounts)) {
            continue;
        }
        let Kept::File { bytes, mode, uid, gid } = keep(Path::new(file))? else { continue };
        let was = String::from_utf8(bytes).map_err(|_| format!("{file} is not text"))?;
        let (now, come, gone) = shadow_for(&accounts, &was, line);
        if now != was {
            write_atomic(Path::new(file), now.as_bytes(), mode, Some((uid, gid)))?;
        }
        if file == "/etc/shadow" {
            let people: Vec<&String> = come.iter().filter(|n| passwd.lines().any(|l| l.split(':').next() == Some(n) && has_shell(l))).collect();
            for name in people {
                io.say(&format!("rang rollback: the account {name} is back without a password: as root, passwd {name} gives it one"));
            }
            if !gone.is_empty() {
                io.say(&format!("rang rollback: accounts this generation does not have, removed with their passwords: {} (their files are where they were)", gone.join(" ")));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(name: &str, version: &str) -> Pkg {
        Pkg { name: name.to_string(), version: version.to_string(), checksum: "Q1jwVtrk6Yt0pFvOxti7X4WCbL8ng=".to_string() }
    }
    fn gen(id: &str, subject: &str, pkgs: Option<&[Pkg]>) -> Gen {
        Gen {
            id: format!("{id:0<40}"),
            short: id[..7].to_string(),
            iso: "2026-12-26T10:00:00Z".to_string(),
            date: "2026-12-26 10:00".to_string(),
            subject: subject.to_string(),
            lock: pkgs.map(|p| std::rc::Rc::new(WorldLock { world: Vec::new(), pkgs: p.to_vec() })),
        }
    }
    fn words(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    // An empty directory of a test, removed at its end; also the /etc of its thread.
    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Dir {
            let dir = std::env::temp_dir().join(format!("rollback-test-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Dir(dir)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            TEST_REPO.with(|r| *r.borrow_mut() = None);
            TEST_ROOT.with(|r| *r.borrow_mut() = None);
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_words_of_the_two_verbs() {
        assert_eq!(parse_args("generations", &words(&["--json", "--all"])), Ok(Args { all: true, json: true, gen: None }));
        assert_eq!(parse_args("rollback", &words(&["12abCD", "--json"])), Ok(Args { all: false, json: true, gen: Some("12abCD".to_string()) }));
        for bad in [&[][..], &["abc"], &["HEAD~1"], &["main"], &["abcd", "abce"], &["--all", "abcd"], &["-x", "abcd"], &["abcd\n"]] {
            assert!(parse_args("rollback", &words(bad)).is_err(), "{bad:?}");
        }
        assert!(parse_args("generations", &words(&["abcd"])).is_err());
    }

    #[test]
    fn a_generation_is_named_by_the_start_of_its_id() {
        let gens = [gen("aaaa1110", "b", None), gen("aaaa2220", "a", None)];
        assert_eq!(find(&gens, "AAAA1").unwrap().subject, "b");
        assert_eq!(find(&gens, &gens[1].id).unwrap().subject, "a");
        assert!(find(&gens, "aaaa").unwrap_err().contains("more than one"));
        assert!(find(&gens, "aaa").is_err());
        assert!(find(&gens, "bbbb").unwrap_err().contains("there is no generation bbbb"));
    }

    #[test]
    fn the_list_says_what_each_changed_and_what_is_not_here() {
        let (a, b, c) = (p("a", "1-r0"), p("b", "1-r0"), p("b", "2-r0"));
        let gens = [gen("dddddddd", "by \u{1b}hand", None), gen("cccccccc", "up", Some(&[a.clone(), c.clone()])), gen("bbbbbbbb", "edit", Some(&[a.clone(), b.clone()])), gen("aaaaaaaa", "install", Some(&[a.clone(), b.clone()]))];
        let list = text(&gens, false, &[a.clone(), c.clone()], &BTreeSet::new());
        let lines: Vec<&str> = list.lines().collect();
        assert!(lines[0].starts_with("* ddddddd  2026-12-26 10:00  no package lock: not one to go back to") && lines[0].ends_with("  by hand"), "{list}");
        assert!(lines[1].starts_with("  ccccccc  2026-12-26 10:00  ~b ") && lines[1].ends_with("  up"), "{list}");
        assert!(lines[2].contains("  no package ") && lines[2].ends_with("  edit  (needs the network: 1 package is not on this disk)"), "{list}");
        assert!(lines[3].contains("  2 packages "), "{list}");
        let kept: BTreeSet<String> = cache::file_name(&b).into_iter().collect();
        assert!(!text(&gens, false, &[a.clone(), c.clone()], &kept).contains("needs the network"));
        let json = json(&gens[1..3], &[a, c], &BTreeSet::new());
        assert!(json.contains(r#""packages":2,"added":[],"removed":[],"changed":["b"],"missing":[]}"#) && json.contains(r#""missing":["b-1-r0"]}"#), "{json}");
        let many: Vec<Gen> = (0..25).map(|i| gen(&format!("{i:08}"), "x", None)).collect();
        assert!(text(&many, false, &[], &BTreeSet::new()).ends_with("  5 older ones: rang generations --all\n"));
        assert_eq!(text(&many, true, &[], &BTreeSet::new()).lines().count(), 25);
    }

    #[test]
    fn a_long_delta_is_cut() {
        let many: Vec<Pkg> = (0..9).map(|i| p(&format!("n{i}"), "1")).collect();
        assert_eq!(summary(&gen("aaaaaaaa", "", Some(&many)), Some(&gen("bbbbbbbb", "", Some(&[])))), "+n0 +n1 +n2 +n3 +n4 and 4 more");
    }

    #[test]
    fn the_answers_of_git_cat_file() {
        let answer = b"aa blob 3\na\nb\nbb missing\ncc blob 0\n\n";
        assert_eq!(parse_batch(answer, 3), Some(vec![Some(b"a\nb".to_vec()), None, Some(Vec::new())]));
        assert_eq!(parse_batch(b"aa blob 30\nab\n", 1), None);
        assert_eq!(parse_batch(answer, 4), None);
    }

    #[test]
    fn the_note_of_a_rollback_under_way() {
        let h = Halted { to: "a".repeat(40), from: "b".repeat(40), boot: "x-1".to_string(), synced: false, commit: None };
        let done = Halted { synced: true, commit: Some("c".repeat(40)), ..h.clone() };
        for h in [&h, &done] {
            assert_eq!(Halted::decode(&h.encode()).as_ref(), Some(h));
        }
        let note = done.encode();
        for bad in ["", "to aaaa\nfrom bbbb\n", &note[..60], &note[..note.len() - 1], &note[..note.len() - 9], &format!("{note}x\n"), &note.replace("synced", "?")] {
            assert_eq!(Halted::decode(bad), None, "{bad}");
        }
        // the database is believed while the machine runs on, or when all of it was synced
        assert!(!h.believed() && done.believed() && Halted { boot: this_boot(), ..h }.believed());
    }

    /// A scratch directory in the place of `/`, with a repository in the place of `/etc`, and the
    /// id of its one commit; `None` without git.
    fn scratch(name: &str) -> Option<(Dir, String)> {
        let dir = Dir::new(name);
        let etc = dir.0.join("etc");
        std::fs::create_dir_all(&etc).unwrap();
        TEST_ROOT.with(|r| *r.borrow_mut() = Some(dir.0.clone()));
        TEST_REPO.with(|r| *r.borrow_mut() = Some(etc.clone()));
        if git_out(&["init", "-q", "-b", "main"]).is_err() {
            let _ = writeln!(std::io::stderr(), "rollback test: SKIPPED, no git to make a scratch repository with");
            return None;
        }
        std::fs::write(etc.join("motd"), "x\n").unwrap();
        git_out(&["add", "-A"]).unwrap();
        git_out(&["-c", "user.name=test", "-c", "user.email=test.invalid", "commit", "-q", "-m", "install"]).unwrap();
        Some((dir, id_of("HEAD")))
    }

    fn id_of(word: &str) -> String {
        String::from_utf8(git_out(&["rev-parse", word]).unwrap()).unwrap().trim().to_string()
    }

    #[test]
    fn who_only_asks_is_told_of_a_rollback_under_way() {
        let Some((_dir, head)) = scratch("under-way") else { return };
        assert_eq!(under_way(), Ok(()));
        std::fs::create_dir_all(work_dir()).unwrap();
        let h = Halted { to: "a".repeat(40), from: head.clone(), boot: String::new(), synced: false, commit: None };
        h.write().unwrap();
        assert_eq!(under_way(), Err(h.advice()));
        Halted { commit: Some("c".repeat(40)), ..h.clone() }.write().unwrap();
        assert_eq!(under_way(), Err(h.advice()), "its commit is not in the history");
        // That one is done, and only looked at: what is left of it stays for who holds the lock.
        Halted { commit: Some(head), ..h }.write().unwrap();
        assert_eq!(under_way(), Ok(()));
        assert!(work_dir().join("note").exists());
        std::fs::write(work_dir().join("note"), "?").unwrap();
        assert!(under_way().is_err_and(|e| e.contains("malformed")));
    }

    #[test]
    fn a_list_beside_a_note_that_cannot_be_read_is_no_success() {
        let Some((dir, head)) = scratch("list") else { return };
        std::fs::create_dir_all(dir.0.join("lib/apk/db")).unwrap();
        std::fs::write(dir.0.join("lib/apk/db/installed"), "C:Q1a=\nP:a\nV:1-r0\n\n").unwrap();
        let listed = || {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let status = list(&Args::default(), true, &mut Io { out: &mut out, err: &mut err, json: false });
            (status, String::from_utf8(out).unwrap().contains(&head[..7]), String::from_utf8(err).unwrap())
        };
        assert_eq!(listed(), (0, true, String::new()));
        std::fs::create_dir_all(work_dir()).unwrap();
        std::fs::write(work_dir().join("note"), "?").unwrap();
        let (status, there, said) = listed();
        assert!((status, there) == (1, true) && said.contains("is malformed"), "{said}");
    }

    // A rollback was killed when its commit was made and git's index had not followed, and the
    // lock there is another git's: the list says so, and the note of the rollback stays.
    #[test]
    fn a_list_while_gits_index_is_not_right_ends_nothing_and_is_no_success() {
        let Some((dir, head)) = scratch("unsettled") else { return };
        std::fs::create_dir_all(dir.0.join("lib/apk/db")).unwrap();
        std::fs::write(dir.0.join("lib/apk/db/installed"), "C:Q1a=\nP:a\nV:1-r0\n\n").unwrap();
        let listed = |settled: bool| {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let status = list(&Args::default(), settled, &mut Io { out: &mut out, err: &mut err, json: false });
            (status, String::from_utf8(out).unwrap().contains(&head[..7]), String::from_utf8(err).unwrap())
        };
        assert_eq!(listed(false), (1, true, String::new()));
        std::fs::create_dir_all(work_dir()).unwrap();
        let h = Halted { to: "a".repeat(40), from: "b".repeat(40), boot: String::new(), synced: true, commit: None };
        h.write().unwrap();
        assert_eq!(listed(false), (1, true, format!("rang generations: {}\n", h.advice())));
        Halted { commit: Some(head.clone()), ..h }.write().unwrap();
        assert_eq!(listed(false), (1, true, String::new()));
        assert!(work_dir().join("note").exists());
    }

    #[test]
    fn a_note_that_names_no_commit_is_an_error() {
        let Some((_dir, head)) = scratch("no-commit") else { return };
        assert_eq!(generation(&head).map(|g| g.id), Ok(head));
        for object in ["HEAD:motd", "HEAD^{tree}"] {
            let id = id_of(object);
            let e = generation(&id).map(|g| g.id).unwrap_err();
            assert!(e.contains(&format!("names {}, which is not a commit", &id[..7])), "{e}");
        }
        assert!(generation(&"c".repeat(40)).is_err());
    }

    #[test]
    fn an_apk_that_is_still_at_work_is_waited_for() {
        let dir = Dir::new("apk-ended");
        TEST_ROOT.with(|r| *r.borrow_mut() = Some(dir.0.clone()));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut io = Io { out: &mut out, err: &mut err, json: false };
        // No apk ever ran; then none runs now: nothing is said.
        assert_eq!(apk_ended("who", &mut io), Ok(()));
        let db = dir.0.join("lib/apk/db");
        std::fs::create_dir_all(&db).unwrap();
        std::fs::write(db.join("lock"), "").unwrap();
        assert_eq!(apk_ended("who", &mut io), Ok(()));
        assert!(io.out.write(b"-").is_ok());
        let apk = std::fs::File::open(db.join("lock")).unwrap();
        apk.lock().unwrap();
        assert!(apk_ended_in(Duration::ZERO, "who", &mut io).is_err_and(|e| e.contains("still at work")));
        let ended = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(300));
                ended.store(true, std::sync::atomic::Ordering::SeqCst);
                apk.unlock().unwrap();
            });
            assert_eq!(apk_ended("who", &mut io), Ok(()));
            assert!(ended.load(std::sync::atomic::Ordering::SeqCst), "it did not wait");
        });
        let said = String::from_utf8(out).unwrap();
        assert!(said.starts_with("-who: an apk is still at work") && said.lines().count() == 2, "{said}");
    }

    #[test]
    fn who_changes_packages_or_commits_looks_for_an_update_that_was_cut_off_and_its_apk() {
        let Some((dir, head)) = scratch("cut-off") else { return };
        let db = dir.0.join("lib/apk/db");
        std::fs::create_dir_all(&db).unwrap();
        for (file, text) in [("installed", "C:Q1a=\nP:a\nV:1-r0\n\n"), ("lock", "")] {
            std::fs::write(db.join(file), text).unwrap();
        }
        std::fs::create_dir_all(update::begun().parent().unwrap()).unwrap();
        std::fs::write(update::begun(), "?").unwrap();
        std::fs::write(dir.0.join("etc/motd"), "of the update\n").unwrap();
        // None of them gets further than a few looks: there is no world file here.
        type Asked<'a> = &'a dyn Fn(&mut Io) -> Result<(), String>;
        let ao: Asked = &|io| before("ao", io).map(drop);
        let back: Asked = &|io| rollback(&head, io).map(drop);
        let again: Asked = &|io| update::update("", io).map(drop).map_err(|(_, e)| e);
        for (who, asked) in [("ao", ao), ("rang rollback", back), ("rang update apply", again)] {
            let apk = std::fs::File::open(db.join("lock")).unwrap();
            apk.lock().unwrap();
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let refused = std::thread::scope(|s| {
                s.spawn(|| {
                    std::thread::sleep(Duration::from_millis(300));
                    apk.unlock().unwrap();
                });
                asked(&mut Io { out: &mut out, err: &mut err, json: false }).unwrap_err()
            });
            let said = String::from_utf8(out).unwrap();
            assert!(said.contains(&format!("{who}: an apk is still at work")), "{said}{refused}");
            if who == "ao" {
                assert!(refused.contains("/etc/motd") && refused.contains(update::FINISH) && refused.contains(UNCHANGED), "{refused}");
            }
            assert!(update::begun().exists(), "{who}");
        }
        assert!(update::under_way().is_err_and(|e| e.contains("/etc/motd") && e.contains("rang update apply finishes")));
    }

    #[test]
    fn what_a_stopped_run_leaves_beside_its_files() {
        for p in [".shadow.ao-tmp", "a/.b.ao-tmp", "apk/world.new", "apk/world.lock.new", "conf.d/.apk.3f7ad9a6c5c99aa3840d9c328db94b7ffc0251207ab2b5e9"] {
            assert!(half_written(p.as_bytes()), "{p}");
        }
        for p in ["shadow", "a.ao-tmp", ".apk.conf", ".apk.3f7a", "world.new", "x.new", "a.apk-new"] {
            assert!(!half_written(p.as_bytes()), "{p}");
        }
    }

    #[test]
    fn what_the_boot_image_is_made_of() {
        for p in ["kernel/cmdline", "mkinitfs/mkinitfs.conf", "mkinitfs/features.d/x.files", "modprobe.d/a.conf", "kernel-hooks.d/50-boot-image.hook", "keymap/x", "mdadm.conf"] {
            assert!(feeds_image(p.as_bytes()), "{p}");
        }
        for p in ["kernel", "motd", "conf.d/mkinitfs/", "mdadm.conf.d"] {
            assert!(!feeds_image(p.as_bytes()), "{p}");
        }
    }

    #[test]
    fn only_its_own_commit_ends_a_rollback() {
        let dir = Dir::new("own-commit");
        let etc = dir.0.join("etc");
        std::fs::create_dir_all(&etc).unwrap();
        TEST_REPO.with(|r| *r.borrow_mut() = Some(etc.clone()));
        if git_out(&["init", "-q", "-b", "main"]).is_err() {
            let _ = writeln!(std::io::stderr(), "rollback test: SKIPPED, no git to make a scratch repository with");
            return;
        }
        git_out(&["config", "user.name", "test"]).unwrap();
        git_out(&["config", "user.email", "test.invalid"]).unwrap();
        let commit = |message: &str| {
            git_out(&["commit", "-q", "--allow-empty", "-m", message]).unwrap();
            String::from_utf8(git_out(&["rev-parse", "HEAD"]).unwrap()).unwrap().trim().to_string()
        };
        let from = commit("install");
        let h = Halted { to: "a".repeat(40), from: from.clone(), boot: String::new(), synced: false, commit: None };
        assert_eq!(h.advice(), format!("a rollback to aaaaaaa was not finished, and the system is between two generations: rang rollback aaaaaaa goes on, rang rollback {} goes back", &from[..7]));
        // one that only looks like it, by its subject and its parent
        let other = commit("rollback: to aaaaaaa (x)");
        assert!(h.advice().contains(&format!("The last commit of /etc is {} (rollback: to aaaaaaa (x)), which is not of that rollback: rang rollback aaaaaaa goes on", &other[..7])), "{}", h.advice());
        commit("on top");
        assert_eq!((in_history(&other), in_history(&"c".repeat(40))), (Ok(true), Ok(false)));
    }

    #[test]
    fn shadow_gets_and_loses_whole_lines_only() {
        let shadow = "root:*:1:0:::::\nkim:$6$x$y:2:0:99999:7:::\nold:$6$a$b:3::::::\n";
        let line = |n: &str| format!("{n}:!:9::::::\n");
        let passwd = "root:x:0:0::/root:/bin/sh\nkim:x:1000:1000::/home/kim:/bin/sh\nnew:x:1001:1001::/home/new:/bin/sh\n";
        let (text, come, gone) = shadow_for(passwd, shadow, &line);
        assert_eq!(text, "root:*:1:0:::::\nkim:$6$x$y:2:0:99999:7:::\nnew:!:9::::::\n");
        assert_eq!((come, gone), (words(&["new"]), words(&["old"])));
        // the same accounts: the same bytes, whatever they are
        assert_eq!(shadow_for("a:x\n", "a:*:1", &line).0, "a:*:1");
    }

    #[test]
    fn somebody_can_log_in_and_administer() {
        let passwd = "root:x:0:0::/root:/bin/sh\nkim:x:1000:1000::/home/kim:/bin/sh\n";
        let shadow = "root:!:1::::::\nkim:$6$x$y:1::::::\n";
        assert!(somebody_logs_in(passwd, "wheel:x:10:root,kim\n", shadow));
        assert!(!somebody_logs_in(passwd, "wheel:x:10:root\n", shadow));
        assert!(!somebody_logs_in("root:x:0:0::/root:/bin/sh\n", "wheel:x:10:root,kim\n", shadow));
        assert!(!somebody_logs_in(passwd, "wheel:x:10:kim\n", "root:!:1::::::\nkim:!:1::::::\n"));
        assert!(!somebody_logs_in(&passwd.replace("kim:/bin/sh", "kim:/sbin/nologin"), "wheel:x:10:kim\n", shadow));
        assert!(somebody_logs_in(passwd, "", "root:$6$x$y:1::::::\n"));
    }

    #[test]
    fn a_generation_without_what_login_and_start_need_is_found() {
        let tree = |paths: &[&str]| -> Tree { paths.iter().map(|p| (p.as_bytes().to_vec(), ("100644".to_string(), "0".to_string()))).collect() };
        let all = tree(&[&VITAL[..], &["motd"]].concat());
        assert!(would_lose(&[&all], &all).is_empty());
        for gone in VITAL {
            let mut theirs = all.clone();
            theirs.remove(gone.as_bytes());
            assert_eq!(would_lose(&[&all], &theirs), [format!("/etc/{gone}")]);
            // between two generations it is enough that one of them has it
            assert_eq!(would_lose(&[&theirs, &all], &theirs), [format!("/etc/{gone}")]);
            // what no commit has stays on the disk, whatever the generation says
            assert!(would_lose(&[&theirs], &theirs).is_empty());
        }
        assert!(would_lose(&[&all], &tree(&VITAL)).is_empty());
    }

    #[test]
    fn what_a_rollback_never_writes() {
        let file = ("100644".to_string(), "0".to_string());
        let secret = [b"shadow".to_vec()];
        assert!(rolled(b"motd", Some(&file), &secret) && rolled(b"motd", None, &secret));
        for path in ["shadow", ".gitignore", WORLD_REL, LOCK_REL] {
            assert!(!rolled(path.as_bytes(), Some(&file), &secret) && !rolled(path.as_bytes(), None, &secret), "{path}");
        }
        assert!(!rolled(b"sub", Some(&("160000".to_string(), "0".to_string())), &secret));
    }

    #[test]
    fn a_file_somebody_else_changed_is_left() {
        let f = |t: &str| Held::File { exec: false, bytes: t.as_bytes().to_vec() };
        let (old, new, other) = (f("old"), f("new"), f("other"));
        assert_eq!(fate(&new, &new, false, false, &[]), Fate::Done);
        assert_eq!(fate(&old, &new, false, true, &[]), Fate::Write);
        assert_eq!(fate(&other, &new, true, false, &[]), Fate::Write);
        assert_eq!(fate(&other, &new, false, false, &[]), Fate::Left);
        // what a stopped rollback had written is not somebody else's
        assert_eq!(fate(&other, &old, false, false, &[new.clone(), other.clone()]), Fate::Write);
        assert_eq!(fate(&other, &old, false, false, &[new, old.clone()]), Fate::Left);
    }

    #[test]
    fn files_are_put_with_the_mode_they_had_or_none_but_root() {
        let dir = Dir::new("put");
        let root = &dir.0;
        let mode = |n: &str| std::fs::metadata(root.join(n)).unwrap().mode() & 0o7777;
        let file = |t: &str, exec| Held::File { exec, bytes: t.as_bytes().to_vec() };
        let me = std::fs::metadata(root).unwrap();
        // new: root's alone, and that is said; a package's: as it gives it; a program: usable
        assert_eq!(put(root, Path::new("a/b/new"), &file("x", false), None), Ok(true));
        assert_eq!(mode("a/b/new"), 0o600);
        assert_eq!(put(root, Path::new("known"), &file("x", false), Some((0o640, me.uid(), me.gid()))), Ok(false));
        assert_eq!(mode("known"), 0o640);
        assert_eq!(put(root, Path::new("run"), &file("x", true), None), Ok(false));
        assert_eq!(mode("run"), 0o755);
        // one that is there keeps its mode, but for the bit git keeps
        assert_eq!(put(root, Path::new("known"), &file("y", true), Some((0o600, 0, 0))), Ok(false));
        assert_eq!((mode("known"), std::fs::read_to_string(root.join("known")).unwrap()), (0o750, "y".to_string()));
        // a link in the place of a file, and a file in the place of a link, which is not followed
        assert_eq!(put(root, Path::new("known"), &Held::Link(b"run".to_vec()), None), Ok(false));
        assert_eq!(std::fs::read_link(root.join("known")).unwrap(), Path::new("run"));
        assert_eq!(put(root, Path::new("known"), &file("z", false), None), Ok(true));
        assert_eq!(std::fs::read_to_string(root.join("run")).unwrap(), "x");
        // gone, with the directories that are empty then, up to one of a package
        assert_eq!(put(root, Path::new("a/b/new"), &Held::Gone, None), Ok(false));
        prune(root, Path::new("a/b/new"), &["a".to_string()].into());
        assert!(root.join("a").is_dir() && !root.join("a/b").exists());
        assert_eq!(put(root, Path::new("a"), &Held::Gone, None), Ok(false));
        assert!(root.join("a").is_dir(), "a directory is not what a commit holds");
        std::os::unix::fs::symlink("a", root.join("way")).unwrap();
        assert!(through_a_link(root, Path::new("way/x")) && !through_a_link(root, Path::new("a/x")) && !through_a_link(root, Path::new("way")));
    }

    #[test]
    fn the_generations_of_a_repository() {
        let dir = Dir::new("generations");
        let etc = dir.0.join("etc");
        std::fs::create_dir_all(etc.join("apk")).unwrap();
        TEST_REPO.with(|r| *r.borrow_mut() = Some(etc.clone()));
        if git_out(&["init", "-q", "-b", "main"]).is_err() {
            let _ = writeln!(std::io::stderr(), "rollback test: SKIPPED, no git to make a scratch repository with");
            return;
        }
        git_out(&["config", "user.name", "test"]).unwrap();
        git_out(&["config", "user.email", "test.invalid"]).unwrap();
        let commit = |lock: Option<&str>, message: &str| {
            if let Some(lock) = lock {
                std::fs::write(etc.join(LOCK_REL), lock).unwrap();
            }
            git_out(&["add", "-A"]).unwrap();
            git_out(&["commit", "-q", "--allow-empty", "-m", message]).unwrap();
        };
        let a = "# world: a\na=1-r0 Q1jwVtrk6Yt0pFvOxti7X4WCbL8ng=\n";
        commit(None, "before the lock");
        commit(Some(a), "install");
        commit(None, "an edit");
        commit(Some("not a lock\n"), "damaged");
        let gens = generations().unwrap();
        assert_eq!(gens.iter().map(|g| (g.subject.as_str(), g.lock.as_ref().map(|l| l.pkgs.len()))).collect::<Vec<_>>(), [("damaged", None), ("an edit", Some(1)), ("install", Some(1)), ("before the lock", None)]);
        let theirs = tree(&gens[2].id).unwrap();
        assert_eq!(content_of(&theirs, LOCK_REL).unwrap().as_deref(), Some(a));
        assert_eq!(content_of(&theirs, "passwd").unwrap(), None);
        assert_eq!(contents(&theirs).unwrap().get(LOCK_REL.as_bytes()), Some(&Held::File { exec: false, bytes: a.as_bytes().to_vec() }));
    }
}
