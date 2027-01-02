//! `rang diff` (T05.13; ruling 1.32, X22 of plan/design/00-cross-area.md): where the running
//! system differs from its record, in three sections, and what is wrong with the record
//! itself, in a fourth:
//!
//! - `etc`: what `/etc` has that its last commit does not (`git status`), less what a
//!   package being tried changed: exactly the paths `rang apply` refuses for;
//! - `packages`: the installed packages against `/etc/apk/world.lock`, and the world file
//!   against the one the lock was made from, both without the tries: this section is empty
//!   exactly when `rang apply`, on a committed `/etc`, has nothing to do;
//! - `files`: the files of packages outside `/etc` that are not what the package installed,
//!   by `apk audit --system` (contents and absence; apk compares neither mode nor owner
//!   there);
//! - `secrets`: a secret or machine-local file (X22) that is staged in the `/etc`
//!   repository, is in its last commit or in an older one, or is there and named by no
//!   ignore rule.
//!
//! It only reads. git is told to take no optional lock, so not even its index is refreshed;
//! apk runs without the network, for an audit and, while something is being tried, for the
//! simulation `rang apply` makes too. Every reader of the world file, the lock file, apk's
//! database, the try records and the repository is `pkg`'s own.
//!
//! What could not be looked at is never passed over: it is named on stderr and in
//! `unchecked`, its section is `null` in the JSON (not an empty list), and the exit status is
//! then not 0. An ordinary user is in that position: only root may read `/etc/.git`. Nothing
//! is asked and nobody becomes root here; the last line says how root sees all of it.
//!
//! Names only: no line of a file is ever read for the output, let alone printed.
use crate::audit::EXIT_NO_VERDICT;
use crate::json::quote;
use crate::pkg::{self, Io, StatusEntry};
use crate::worldlock::{self, Pkg};
use std::collections::BTreeSet;
use std::io::{ErrorKind, Write};
use std::path::Path;
use std::process::{Command, Stdio};

/// A path of `/etc` that differs from the last commit.
#[derive(Debug, PartialEq, Eq)]
pub struct EtcChange {
    pub path: String,
    pub state: &'static str,
    pub staged: bool,
}

/// The installed packages against the lock file.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Packages {
    pub added: Vec<Pkg>,
    pub removed: Vec<Pkg>,
    /// The installed one, and the one of the lock file.
    pub changed: Vec<(Pkg, Pkg)>,
    /// Entries of the world file the lock file was not made from, and the reverse.
    pub world_added: Vec<String>,
    pub world_removed: Vec<String>,
}

impl Packages {
    pub fn is_empty(&self) -> bool {
        *self == Packages::default()
    }
}

/// A secret or machine-local file and what is wrong about it.
#[derive(Debug, PartialEq, Eq)]
pub struct Secret {
    pub path: String,
    pub kind: &'static str,
    /// `staged`, `committed`, `unignored` or `older` (in a commit before the last one).
    pub state: &'static str,
}

/// Something that was not looked at: a section, or (`paths`) some files of it.
#[derive(Debug, PartialEq, Eq)]
pub struct Unchecked {
    pub section: &'static str,
    pub paths: Vec<String>,
    pub why: String,
}

/// What was found. A section that was not looked at is `None`, never empty.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub secrets: Option<Vec<Secret>>,
    pub etc: Option<Vec<EtcChange>>,
    pub packages: Option<Packages>,
    /// Path and state (`modified`, `missing`).
    pub files: Option<Vec<(String, &'static str)>>,
    pub unchecked: Vec<Unchecked>,
}

/// The kind of secret or machine-local file the path (as the `/etc` repository names it) is,
/// by the list of X22. The one list of this program: what `rang diff` reports and what no
/// commit it makes ever holds (`pkg::build_commit`). `places` says where all of them are. The installer writes the same list as
/// `/etc/.gitignore`. `keys`: the key files `/etc/crypttab` names (`crypttab_keys`), which
/// no fixed list can name.
///
/// `shadow-` is the copy the account tools leave, `shadow+` the new file while they write it.
pub fn secret_kind(path: &str, product: &str, keys: &[String]) -> Option<&'static str> {
    let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
    let kind = match (dir, name) {
        ("", "shadow" | "shadow-" | "shadow+" | "gshadow" | "gshadow-" | "gshadow+") => "password hashes",
        ("", "machine-id") => "the identity of this machine",
        ("ssh", n) if n.starts_with("ssh_host_") && n.ends_with("_key") => "an SSH host key",
        ("dropbear", n) if n.starts_with("dropbear_") && n.ends_with("_host_key") => "an SSH host key",
        ("iwd", n) if n.ends_with(".psk") || n.ends_with(".8021x") => "a network secret",
        _ if path.starts_with("NetworkManager/system-connections/") => "a network secret",
        _ if path.starts_with("cryptsetup-keys.d/") || keys.iter().any(|k| k == path) => "a disk key",
        _ if path.strip_prefix(product).is_some_and(|rest| rest.starts_with("/secrets/")) => "a secret of this system",
        _ => return None,
    };
    Some(kind)
}

/// The key files under `/etc` that a crypttab names (its third field), as the repository
/// names them.
pub fn crypttab_keys(crypttab: &str) -> Vec<String> {
    let lines = crypttab.lines().filter(|l| !l.trim_start().starts_with('#'));
    lines.filter_map(|l| l.split_whitespace().nth(2)?.strip_prefix("/etc/")).map(str::to_string).collect()
}

/// The files, and the directories, that every path `secret_kind` knows is or is in: what
/// git is asked about when it looks through all commits, so that it need not read the rest.
fn places(product: &str, keys: &[String]) -> Vec<String> {
    let fixed = ["shadow", "shadow-", "shadow+", "gshadow", "gshadow-", "gshadow+", "machine-id", "ssh", "dropbear", "NetworkManager/system-connections", "iwd", "cryptsetup-keys.d"];
    fixed.iter().map(|p| p.to_string()).chain([format!("{product}/secrets")]).chain(keys.iter().cloned()).collect()
}

/// The key files the crypttab of this system names.
fn keys_here() -> Vec<String> {
    crypttab_keys(&std::fs::read_to_string("/etc/crypttab").unwrap_or_default())
}

/// `secret_kind` for this system.
fn kinds_here() -> impl Fn(&[u8]) -> Option<&'static str> {
    let (product, keys) = (pkg::product_id(), keys_here());
    move |path| secret_kind(&String::from_utf8_lossy(path), &product, &keys)
}

/// Those of `paths` that no commit may hold, tracked or not.
pub(crate) fn never_commit<'a>(paths: impl IntoIterator<Item = &'a Vec<u8>>) -> Vec<Vec<u8>> {
    let kind = kinds_here();
    paths.into_iter().filter(|path| kind(path).is_some()).cloned().collect()
}

/// The same for the paths of an older commit, whose crypttab may name other key files.
pub(crate) fn never_commit_with<'a>(paths: impl IntoIterator<Item = &'a Vec<u8>>, crypttab: &str) -> Vec<Vec<u8>> {
    let kind = kinds_here();
    let (product, keys) = (pkg::product_id(), crypttab_keys(crypttab));
    paths.into_iter().filter(|path| kind(path).is_some() || secret_kind(&String::from_utf8_lossy(path), &product, &keys).is_some()).cloned().collect()
}

/// The secrets of X22 that any commit on any branch holds, or `commit` and those before it, and
/// what each is.
pub(crate) fn ever_secret(commit: &str) -> Result<Vec<(String, &'static str)>, String> {
    let kind = kinds_here();
    let ever = pkg::ever_committed(&places(&pkg::product_id(), &keys_here()), &[commit])?;
    Ok(ever.iter().filter_map(|path| Some((String::from_utf8_lossy(path).into_owned(), kind(path)?))).collect())
}

/// The secrets among what is staged.
pub(crate) fn staged_secrets(status: &[StatusEntry]) -> Vec<Vec<u8>> {
    never_commit(status.iter().filter(|e| e.puts_in()).map(|e| &e.path))
}

/// Why nothing is committed on top of a commit that holds `paths`, which no commit may
/// hold, and what root does about it. (They are not taken out here, unasked: when
/// somebody then goes to an older commit and back, git deletes the files from the disk.)
pub(crate) fn no_commit_on_top(paths: &[Vec<u8>]) -> String {
    format!(
        "the last commit of /etc holds what no commit may hold ({}), and the next one would hold it too: as root, name it in /etc/.gitignore, take it out (doas git -C /etc rm --cached -- {}; the file stays on the disk) and commit that. {OLDER_KEEP_IT}",
        pkg::path_list(paths),
        pkg::shell_words(paths).unwrap_or("and its path".into())
    )
}

/// What the remedy does not do.
const OLDER_KEEP_IT: &str = "What was committed stays in the older commits: rang(1), SECRETS IN THE HISTORY, says what to do about that";

/// What is wrong about secrets: `status` is what differs from the last commit, `committed`
/// the paths that commit holds, `ever` those any commit held (at least the secret ones),
/// `kind` says what a path is. One entry per path, the most urgent.
pub fn secrets(status: &[StatusEntry], committed: &BTreeSet<Vec<u8>>, ever: &BTreeSet<Vec<u8>>, kind: &dyn Fn(&[u8]) -> Option<&'static str>) -> Vec<Secret> {
    let mut found: Vec<Secret> = Vec::new();
    let mut add = |path: &[u8], kind, state| {
        let path = etc_name(path);
        if !found.iter().any(|s| s.path == path) {
            found.push(Secret { path, kind, state });
        }
    };
    for e in status.iter().filter(|e| e.puts_in()) {
        if let Some(what) = kind(&e.path) {
            add(&e.path, what, "staged");
        }
    }
    for path in committed {
        if let Some(what) = kind(path) {
            add(path, what, "committed");
        }
    }
    for e in status.iter().filter(|e| e.untracked()) {
        if let Some(what) = kind(&e.path) {
            add(&e.path, what, "unignored");
        }
    }
    for path in ever {
        if let Some(what) = kind(path) {
            add(path, what, "older");
        }
    }
    found
}

/// The uncommitted paths: those `rang apply` counts (`pending`, from `pkg::pending_paths`)
/// and everything staged, which it refuses whatever it is.
pub fn etc_changes(status: &[StatusEntry], pending: &[Vec<u8>]) -> Vec<EtcChange> {
    let counts = |e: &&StatusEntry| e.staged() || pending.contains(&e.path);
    status.iter().filter(counts).map(|e| EtcChange { path: etc_name(&e.path), state: e.word(), staged: e.staged() }).collect()
}

/// The installed packages and the world entries (both without the tries) against the lock
/// file. Empty exactly when `WorldLock::records` says the lock file records them.
pub fn packages(lock: &worldlock::WorldLock, world: &[String], installed: &[Pkg]) -> Packages {
    let (added, removed, changed) = worldlock::delta(&lock.pkgs, installed);
    let of = |set: &[Pkg], names: &[String]| -> Vec<Pkg> { names.iter().filter_map(|n| set.iter().find(|p| p.name == *n).cloned()).collect() };
    let only = |a: &[String], b: &[String]| -> Vec<String> { a.iter().filter(|e| !b.contains(e)).cloned().collect() };
    Packages {
        added: of(installed, &added),
        removed: of(&lock.pkgs, &removed),
        changed: of(installed, &changed).into_iter().zip(of(&lock.pkgs, &changed)).collect(),
        world_added: only(world, &lock.world),
        world_removed: only(&lock.world, world),
    }
}

/// What `apk audit --system` printed, outside `/etc` (git answers for that): the files that
/// differ, those that could not be read, and the lines that are not understood. `seen` says
/// whether a file apk did not find was really looked for: apk calls a file missing when it
/// is in a directory it may not list.
pub fn audited(out: &str, seen: &dyn Fn(&str) -> bool) -> (Vec<(String, &'static str)>, Vec<String>, Vec<String>) {
    let (mut files, mut unread, mut odd) = (Vec::new(), Vec::new(), Vec::new());
    for line in out.lines().filter(|l| !l.is_empty()) {
        let Some((mark, path)) = line.split_once(' ') else {
            odd.push(line.to_string());
            continue;
        };
        if path == "etc" || path.starts_with("etc/") {
            continue;
        }
        let path = format!("/{path}");
        match mark {
            "U" => files.push((path, "modified")),
            "X" if seen(&path) => files.push((path, "missing")),
            "X" | "e" => unread.push(path),
            _ => odd.push(line.to_string()),
        }
    }
    (files, unread, odd)
}

/// Whether this process can tell that `path` is missing: nothing on the way to it, and not
/// its directory, is closed to it.
fn can_see(path: &str) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Path::new(path).parent().is_some_and(|dir| std::fs::read_dir(dir).is_ok()),
        Err(e) => e.kind() != ErrorKind::PermissionDenied,
    }
}

/// A path of the `/etc` repository as the system names it.
fn etc_name(path: &[u8]) -> String {
    format!("/etc/{}", String::from_utf8_lossy(path))
}

impl Report {
    /// 1: something differs, whatever else could not be looked at; 4: nothing was found but
    /// not everything was looked at; 0: all of it was, and nothing differs.
    pub fn status(&self) -> u8 {
        if self.differs() {
            1
        } else if self.complete() {
            0
        } else {
            EXIT_NO_VERDICT
        }
    }

    fn differs(&self) -> bool {
        self.secrets.as_ref().is_some_and(|s| !s.is_empty())
            || self.etc.as_ref().is_some_and(|e| !e.is_empty())
            || self.packages.as_ref().is_some_and(|p| !p.is_empty())
            || self.files.as_ref().is_some_and(|f| !f.is_empty())
    }

    /// Everything was looked at. A missing section counts, reason given or not.
    fn complete(&self) -> bool {
        self.unchecked.is_empty() && self.secrets.is_some() && self.etc.is_some() && self.packages.is_some() && self.files.is_some()
    }

    /// One line on what differs, or on what could not be looked at; `None` when nothing does.
    fn drift(&self) -> Option<String> {
        let few = |mut names: Vec<String>| {
            let more = names.len().saturating_sub(3);
            names.truncate(3);
            shown(&format!("{}{}", names.join(", "), if more > 0 { format!(" and {more} more") } else { String::new() }))
        };
        let mut parts = Vec::new();
        let mut part = |what: &str, names: Vec<String>| {
            if !names.is_empty() {
                parts.push(format!("{what}: {}", few(names)));
            }
        };
        part("secrets in the repository", self.secrets.iter().flatten().map(|s| s.path.clone()).collect());
        part("not committed", self.etc.iter().flatten().map(|e| e.path.clone()).collect());
        if let Some(p) = &self.packages {
            let names = |mark: &str, set: &[Pkg]| set.iter().map(|p| format!("{mark}{}", p.name)).collect::<Vec<_>>();
            let changed: Vec<Pkg> = p.changed.iter().map(|(is, _)| is.clone()).collect();
            part("packages", [names("+", &p.added), names("-", &p.removed), names("~", &changed)].concat());
            part("/etc/apk/world", p.world_added.iter().map(|e| format!("+{e}")).chain(p.world_removed.iter().map(|e| format!("-{e}"))).collect());
        }
        part("files", self.files.iter().flatten().map(|(path, state)| format!("{path} ({state})")).collect());
        if !parts.is_empty() {
            return Some(format!("the system is not what its last commit says ({}): rang diff says more; settle that first", parts.join("; ")));
        }
        let unchecked: Vec<String> = self.unchecked.iter().map(|u| format!("{}: {}", u.section, u.why)).collect();
        (!self.complete()).then(|| format!("cannot tell whether the system is what its last commit says ({})", shown(&unchecked.join("; "))))
    }

    /// What is left of it for `drift_since`.
    fn since(mut self, as_before: bool, older: &dyn Fn(&str) -> bool) -> Report {
        self.secrets = Some(Vec::new());
        self.unchecked.retain(|u| u.section != "secrets" && !(as_before && u.section == "packages"));
        if as_before {
            self.packages = Some(Packages::default());
        }
        if let Some(p) = &mut self.packages {
            (p.world_added, p.world_removed) = (Vec::new(), Vec::new());
        }
        self.etc.iter_mut().for_each(|etc| etc.retain(|e| !older(&e.path)));
        self.files.iter_mut().for_each(|files| files.retain(|(path, _)| !older(path)));
        self
    }

    fn not_checked(&mut self, section: &'static str, why: impl Into<String>) {
        self.unchecked.push(Unchecked { section, paths: Vec::new(), why: why.into() });
    }

    /// The report for a person: a section with nothing in it is not printed, and a system
    /// where nothing differs prints nothing.
    pub fn text(&self) -> String {
        let mut s = String::new();
        let section = |s: &mut String, title: &str, rows: Vec<(&str, String)>| {
            if !rows.is_empty() {
                *s += title;
                s.push('\n');
                for (word, rest) in rows {
                    *s += &format!("  {word:<9} {}\n", shown(&rest));
                }
            }
        };
        let rows = self.secrets.iter().flatten().map(|x| {
            let path = pkg::shell_words(&[&x.path]).unwrap_or("and its path".into());
            let advice = match x.state {
                "staged" => &*format!("unstage it (doas git -C /etc restore --staged -- {path}), do not commit it"),
                "committed" => &*format!("ao and rang apply refuse until it is out: take the file out of the repository (doas git -C /etc rm --cached -- {path}; it stays on the disk) and commit that"),
                "older" => "an older commit of /etc still holds it",
                _ => "the next git add would take it: name it in /etc/.gitignore, do not commit it",
            };
            (x.state, format!("{} ({}): {advice}", x.path, x.kind))
        });
        section(&mut s, "error: secrets, which do not belong in the /etc repository:", rows.collect());
        if self.secrets.iter().flatten().any(|x| matches!(x.state, "committed" | "older")) {
            s += &format!("  {OLDER_KEEP_IT}.\n");
        }
        let rows = self.etc.iter().flatten().map(|e| (e.state, format!("{}{}", e.path, if e.staged { " (staged)" } else { "" })));
        section(&mut s, "etc: not committed (git -C /etc status):", rows.collect());
        if let Some(p) = &self.packages {
            let mut rows: Vec<(&str, String)> = p.added.iter().map(|x| ("added", format!("{} {}", x.name, x.version))).collect();
            rows.extend(p.removed.iter().map(|x| ("removed", format!("{} {}", x.name, x.version))));
            rows.extend(p.changed.iter().map(|(is, was)| {
                let was = if is.version == was.version { "the lock has another build of it".to_string() } else { format!("the lock has {}", was.version) };
                ("changed", format!("{} {} ({was})", is.name, is.version))
            }));
            let world: Vec<String> = p.world_added.iter().map(|e| format!("+{e}")).chain(p.world_removed.iter().map(|e| format!("-{e}"))).collect();
            if !world.is_empty() {
                rows.push(("world", format!("{} (/etc/apk/world, against the one the lock was made from)", world.join(" "))));
            }
            section(&mut s, "packages: installed, against /etc/apk/world.lock:", rows);
        }
        let rows = self.files.iter().flatten().map(|(path, state)| (*state, path.clone()));
        section(&mut s, "files: outside /etc, against their packages (rang apply does not put them back):", rows.collect());
        s
    }

    pub fn json(&self) -> String {
        fn list<T>(items: &[T], one: impl Fn(&T) -> String) -> String {
            format!("[{}]", items.iter().map(one).collect::<Vec<_>>().join(","))
        }
        let or_null = |s: Option<String>| s.unwrap_or_else(|| "null".to_string());
        let pkg = |p: &Pkg| format!("{{\"name\":{},\"version\":{}}}", quote(&p.name), quote(&p.version));
        let strings = |v: &[String]| list(v, |s| quote(s));
        let secrets = self.secrets.as_ref().map(|v| list(v, |s| format!("{{\"path\":{},\"kind\":{},\"state\":{}}}", quote(&s.path), quote(s.kind), quote(s.state))));
        let etc = self.etc.as_ref().map(|v| list(v, |e| format!("{{\"path\":{},\"state\":{},\"staged\":{}}}", quote(&e.path), quote(e.state), e.staged)));
        let packages = self.packages.as_ref().map(|p| {
            format!(
                "{{\"added\":{},\"removed\":{},\"changed\":{},\"world_added\":{},\"world_removed\":{}}}",
                list(&p.added, pkg),
                list(&p.removed, pkg),
                list(&p.changed, |(is, was)| format!("{{\"name\":{},\"version\":{},\"lock\":{}}}", quote(&is.name), quote(&is.version), quote(&was.version))),
                strings(&p.world_added),
                strings(&p.world_removed)
            )
        });
        let files = self.files.as_ref().map(|v| list(v, |(path, state)| format!("{{\"path\":{},\"state\":{}}}", quote(path), quote(state))));
        let unchecked = list(&self.unchecked, |u| format!("{{\"section\":{},\"paths\":{},\"why\":{}}}", quote(u.section), strings(&u.paths), quote(&u.why)));
        format!(
            "{{\"verb\":\"diff\",\"clean\":{},\"complete\":{},\"secrets\":{},\"etc\":{},\"packages\":{},\"files\":{},\"unchecked\":{unchecked}}}",
            self.status() == 0,
            self.complete(),
            or_null(secrets),
            or_null(etc),
            or_null(packages),
            or_null(files)
        )
    }
}

/// `s` made safe to print: a control character in a file name does not reach the terminal.
fn shown(s: &str) -> String {
    s.chars().flat_map(|c| if c.is_control() { c.escape_default().collect::<Vec<_>>() } else { vec![c] }).collect()
}

/// Looks at `/etc` and its repository, and at the packages.
fn look_at_the_record(r: &mut Report) {
    let status = if !pkg::has_repo() {
        Err("it is not a git repository on this system, so there is no record to compare with".to_string())
    } else if std::fs::read_dir("/etc/.git").is_err_and(|e| e.kind() == ErrorKind::PermissionDenied) {
        Err("only root may read its repository, /etc/.git".to_string())
    } else {
        pkg::status_entries()
    };
    let head = if status.is_ok() { Some(pkg::head_world()) } else { None };
    let records = pkg::try_records();
    let world = pkg::read_world();

    match &status {
        Ok(status) => {
            let (records, world) = (records.as_deref().unwrap_or_default(), world.as_deref().unwrap_or_default());
            // Without the last commit's world file nothing can be put down to a try.
            let pending = match &head {
                Some(Ok(head)) => pkg::pending_now(status, records, world, head),
                _ => status.iter().map(|e| e.path.clone()).collect(),
            };
            r.etc = Some(etc_changes(status, &pending));
            let ever = || pkg::ever_committed(&places(&pkg::product_id(), &keys_here()), &[]);
            match pkg::head_paths().and_then(|committed| ever().map(|ever| (committed, ever))) {
                Ok((committed, ever)) => r.secrets = Some(secrets(status, &committed, &ever, &kinds_here())),
                Err(e) => r.not_checked("secrets", e),
            }
        }
        Err(why) => {
            r.not_checked("etc", why.as_str());
            r.not_checked("secrets", why.as_str());
        }
    }

    let packages = (|| -> Result<Packages, String> {
        let world = world?;
        let (_, lock) = pkg::read_lock()?.ok_or("there is no /etc/apk/world.lock to compare with (rang apply writes it)")?;
        // The names only being tried are told by the last commit's world file, as `rang
        // apply` tells them; who cannot read that commit goes by the lock file's.
        let committed = match head {
            Some(head) => head?,
            None => lock.world.join("\n"),
        };
        let extras = pkg::tried_extras(&pkg::records_of(&records?, None), &world, &committed);
        let entries = worldlock::world_entries(&world, &extras, pkg::world_name);
        Ok(packages(&lock, &entries, &pkg::locked_pkgs(&extras)?))
    })();
    match packages {
        Ok(p) => r.packages = Some(p),
        Err(why) => r.not_checked("packages", why),
    }
}

/// Looks at the files of packages outside `/etc`.
fn look_at_the_files(r: &mut Report) {
    let root = pkg::is_root();
    let ran = Command::new("apk").args(["--no-network", "audit", "--system"]).stdin(Stdio::null()).output();
    let o = match ran {
        Ok(o) => o,
        Err(e) => return r.not_checked("files", format!("cannot run apk: {e}")),
    };
    if !o.status.success() {
        let said = String::from_utf8_lossy(&o.stderr);
        return r.not_checked("files", format!("apk audit failed: {}", said.split_whitespace().collect::<Vec<_>>().join(" ")));
    }
    let (files, unread, odd) = audited(&String::from_utf8_lossy(&o.stdout), &|path| root || can_see(path));
    r.files = Some(files);
    if !unread.is_empty() {
        let why = if root { "they cannot be read" } else { "this account may not read them" };
        r.unchecked.push(Unchecked { section: "files", paths: unread, why: why.to_string() });
    }
    if !odd.is_empty() {
        r.not_checked("files", format!("apk audit said what is not understood here: {}", odd.join("; ")));
    }
}

/// For `rang rollback`, which goes from one recorded state to another: an error, one line, when
/// the system is not what its record says, by everything `rang diff` looks at. What an older
/// commit holds is no such difference. The lock is held by the caller.
pub(crate) fn drift() -> Result<(), String> {
    let mut r = Report::default();
    look_at_the_record(&mut r);
    look_at_the_files(&mut r);
    if let Some(secrets) = &mut r.secrets {
        secrets.retain(|s| s.state != "older");
    }
    r.drift().map_or(Ok(()), Err)
}

/// The same for an update that was cut off: only what that update may have done and its commit
/// does not have. `as_before`: the installed packages are those it began with; if they are not
/// what the lock file says, that is older. `older`: whether a path that differs, as the system
/// names it, is none of its own. No update changes the world file. What is wrong about secrets is
/// for who makes the next commit.
pub(crate) fn drift_since(as_before: bool, older: &dyn Fn(&str) -> bool) -> Result<(), String> {
    let mut r = Report::default();
    look_at_the_record(&mut r);
    look_at_the_files(&mut r);
    r.since(as_before, older).drift().map_or(Ok(()), Err)
}

/// `rang diff [--json]`, and `ao-priv diff [--json]` as root. Exit status: 0 nothing differs,
/// 1 something does, 2 usage error, 4 nothing was found but not everything was looked at.
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let mut json = false;
    for a in args {
        match a.as_str() {
            "--json" => json = true,
            _ => {
                let what = if a.starts_with('-') { "unknown flag" } else { "unexpected argument" };
                let _ = writeln!(err, "rang diff: {what}: {}", shown(a));
                return 2;
            }
        }
    }
    let mut r = Report::default();
    // Root waits for a package operation that is running, so that a half-made change is not
    // reported as drift; the lock file is not created for that.
    let lock = if pkg::is_root() && pkg::lock_path().exists() { pkg::lock(&mut Io { out: &mut *out, err: &mut *err, json }).map(Some) } else { Ok(None) };
    match &lock {
        Ok(_) => {
            look_at_the_record(&mut r);
            look_at_the_files(&mut r);
        }
        Err(why) => {
            for section in ["secrets", "etc", "packages", "files"] {
                r.not_checked(section, why.strip_prefix("ao: ").unwrap_or(why));
            }
        }
    }
    drop(lock);
    let _ = if json { writeln!(out, "{}", r.json()) } else { write!(out, "{}", r.text()) };
    for u in &r.unchecked {
        let what = match u.paths.len() {
            0 => u.section.to_string(),
            n => format!("{}: {}{}", u.section, u.paths[..n.min(3)].join(", "), if n > 3 { format!(" and {} more", n - 3) } else { String::new() }),
        };
        let _ = writeln!(err, "rang diff: not looked at: {}", shown(&format!("{what}: {}", u.why)));
    }
    if !r.complete() && !pkg::is_root() && Path::new(pkg::HELPER).exists() {
        let _ = writeln!(err, "rang diff: root sees all of it: doas {} diff{}", pkg::HELPER, if json { " --json" } else { "" });
    }
    r.status()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json;

    fn entry(codes: &str, path: &str) -> StatusEntry {
        let b = codes.as_bytes();
        StatusEntry { index: b[0], tree: b[1], path: path.as_bytes().to_vec() }
    }
    fn p(name: &str, version: &str, checksum: &str) -> Pkg {
        Pkg { name: name.to_string(), version: version.to_string(), checksum: checksum.to_string() }
    }
    fn strings(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }
    fn kind(path: &[u8]) -> Option<&'static str> {
        secret_kind(std::str::from_utf8(path).unwrap(), "prod", &[])
    }
    #[test]
    fn of_an_update_that_was_cut_off_only_its_own_counts() {
        let etc = |path: &str| EtcChange { path: path.to_string(), state: "modified", staged: false };
        let found = || Report {
            secrets: None,
            etc: Some(vec![etc("/etc/motd"), etc("/etc/new")]),
            packages: Some(Packages { added: vec![p("a", "1", "Q1")], world_added: strings(&["a"]), ..Packages::default() }),
            files: Some(vec![("/usr/bin/x".into(), "modified"), ("/usr/bin/y".into(), "missing")]),
            unchecked: vec![Unchecked { section: "secrets", paths: vec![], why: "x".into() }],
        };
        let older = |path: &str| ["/etc/motd", "/usr/bin/x"].contains(&path);
        let said = found().since(false, &older).drift().unwrap();
        assert!(said.contains("not committed: /etc/new; packages: +a; files: /usr/bin/y (missing))"), "{said}");
        let said = found().since(true, &older).drift().unwrap();
        assert!(said.contains("(not committed: /etc/new; files: /usr/bin/y (missing))"), "{said}");
        assert_eq!(found().since(true, &|_| true).drift(), None);
        // What could not be looked at is not taken for nothing, but for what does not matter here.
        let blind = |section| Report { unchecked: vec![Unchecked { section, paths: vec![], why: "x".into() }], ..clean() };
        assert!(blind("files").since(true, &|_| true).drift().is_some() && blind("packages").since(false, &|_| true).drift().is_some());
        assert_eq!(blind("packages").since(true, &|_| true).drift(), None);
    }

    fn clean() -> Report {
        Report { secrets: Some(vec![]), etc: Some(vec![]), packages: Some(Packages::default()), files: Some(vec![]), unchecked: vec![] }
    }

    #[test]
    fn one_line_says_what_stands_in_the_way_of_a_rollback() {
        let p = |n: &str| Pkg { name: n.to_string(), version: "1".to_string(), checksum: "Q1".to_string() };
        let looked = || Report { secrets: Some(Vec::new()), etc: Some(Vec::new()), packages: Some(Packages::default()), files: Some(Vec::new()), ..Report::default() };
        assert_eq!(looked().drift(), None);
        let mut r = looked();
        r.packages = Some(Packages { added: vec![p("a")], removed: vec![p("b"), p("c"), p("d")], ..Packages::default() });
        r.files = Some(vec![("/usr/bin/x".to_string(), "modified")]);
        assert_eq!(r.drift().unwrap(), "the system is not what its last commit says (packages: +a, -b, -c and 1 more; files: /usr/bin/x (modified)): rang diff says more; settle that first");
        // what was not looked at is not taken for clean
        let mut r = looked();
        r.files = None;
        r.not_checked("files", "no apk");
        assert_eq!(r.drift().unwrap(), "cannot tell whether the system is what its last commit says (files: no apk)");
    }

    /// The entries of the `/etc/.gitignore` that the installer writes.
    fn ignored_by(installer: &str) -> Vec<String> {
        let (_, text) = installer.split_once("<<GITIGNORE\n").unwrap();
        let (text, _) = text.split_once("\nGITIGNORE\n").unwrap();
        text.lines().filter(|l| !l.is_empty() && !l.starts_with('#')).map(|l| l.replace("$PRODUCT_ID", "prod")).collect()
    }

    /// The forms in use there: a whole path from the top, a directory, and one `*` in the last part.
    fn ignores(entry: &str, path: &str) -> bool {
        let entry = entry.strip_prefix('/').unwrap();
        match entry.split_once('*') {
            _ if entry.ends_with('/') => path.starts_with(entry),
            Some((before, after)) => path.strip_prefix(before).and_then(|rest| rest.strip_suffix(after)).is_some_and(|part| !part.contains('/')),
            None => path == entry,
        }
    }

    /// X22 is written twice, here and by the installer (F86): a secret in one list alone is in the
    /// history of a new system, or is never reported.
    #[test]
    fn the_installer_ignores_what_is_a_secret_here_and_nothing_else_without_a_word() {
        let entries = ignored_by(include_str!("../../overlay/usr/sbin/installer"));
        // No secrets: what the machine writes by itself, and the public half beside a key.
        let others = ["/resolv.conf", "/adjtime", "/ssh/ssh_host_*_key.pub"];
        for o in others {
            assert!(entries.iter().any(|e| e == o), "{o}");
        }
        for e in entries.iter().filter(|e| !others.contains(&e.as_str())) {
            let path = e[1..].replace('*', "some") + if e.ends_with('/') { "some" } else { "" };
            assert!(ignores(e, &path) && kind(path.as_bytes()).is_some(), "{e} is no secret here");
        }
        // One of each rule of `secret_kind`.
        let secrets = [
            "shadow", "shadow-", "shadow+", "gshadow", "gshadow-", "gshadow+", "machine-id", "ssh/ssh_host_rsa_key",
            "dropbear/dropbear_rsa_host_key", "iwd/home.psk", "iwd/work.8021x", "NetworkManager/system-connections/home.nmconnection",
            "cryptsetup-keys.d/home.key", "prod/secrets/db.key",
        ];
        for path in secrets {
            assert!(kind(path.as_bytes()).is_some() && entries.iter().any(|e| ignores(e, path)), "{path} is not in the installer's list");
        }
        // And none is left out of them: every place has one.
        for place in places("prod", &[]) {
            assert!(secrets.iter().any(|s| *s == place || s.starts_with(&format!("{place}/"))), "{place}");
        }
    }

    #[test]
    fn what_is_a_secret() {
        let keys = crypttab_keys("# home /dev/x /etc/commented\nhome /dev/sda3 /etc/keys/home.bin luks\nswap /dev/sda4 /dev/urandom swap\nroot /dev/sda2 none\nshort\n");
        assert_eq!(keys, ["keys/home.bin"]);
        let kind = |path: &str| secret_kind(path, "prod", &keys);
        for path in ["shadow", "shadow-", "shadow+", "gshadow", "gshadow-", "gshadow+"] {
            assert_eq!(kind(path), Some("password hashes"), "{path}");
        }
        assert_eq!(kind("machine-id"), Some("the identity of this machine"));
        for path in ["ssh/ssh_host_ed25519_key", "ssh/ssh_host_rsa_key", "dropbear/dropbear_ed25519_host_key"] {
            assert_eq!(kind(path), Some("an SSH host key"), "{path}");
        }
        for path in ["NetworkManager/system-connections/home.nmconnection", "iwd/cafe.psk", "iwd/work.8021x"] {
            assert_eq!(kind(path), Some("a network secret"), "{path}");
        }
        for path in ["cryptsetup-keys.d/home.key", "keys/home.bin"] {
            assert_eq!(kind(path), Some("a disk key"), "{path}");
        }
        for path in ["prod/secrets/db.key", "prod/secrets/vault.key", "prod/secrets/vault.key.new"] {
            assert_eq!(kind(path), Some("a secret of this system"));
        }
        for path in ["passwd", "passwd-", "shadow.apk-new", "ssh/ssh_host_rsa_key.pub", "ssh/sshd_config", "ssh/ssh_config", "x/shadow", "prod/secrets.conf", "product/secrets/x", "iwd/main.conf", "keys/other", "NetworkManager/conf.d/10.conf", "motd"] {
            assert_eq!(kind(path), None, "{path}");
        }
        // git is asked about the places only: every secret is one of them, or in one
        let places = places("prod", &keys);
        for path in [
            "shadow", "shadow-", "shadow+", "gshadow", "gshadow-", "gshadow+", "machine-id", "ssh/ssh_host_rsa_key", "dropbear/dropbear_rsa_host_key",
            "NetworkManager/system-connections/a.nmconnection", "iwd/a.psk", "cryptsetup-keys.d/a.key", "keys/home.bin", "prod/secrets/db.key",
        ] {
            assert!(kind(path).is_some() && places.iter().any(|p| path == p || path.starts_with(&format!("{p}/"))), "{path}");
        }
    }

    #[test]
    fn a_secret_is_reported_once() {
        let committed: BTreeSet<Vec<u8>> = ["shadow", "machine-id", "motd", "ssh/ssh_host_rsa_key", "ssh/ssh_host_ecdsa_key"].iter().map(|p| p.as_bytes().to_vec()).collect();
        // as the installer leaves it; shadow is ignored then, and no path of the status
        let installed: BTreeSet<Vec<u8>> = [b".gitignore".to_vec(), b"passwd".to_vec()].into();
        assert_eq!(secrets(&[entry(" M", "passwd"), entry("??", "new")], &installed, &installed, &kind), []);
        let found = secrets(
            &[entry("M ", "shadow"), entry("A ", "ssh/ssh_host_ed25519_key"), entry("AD", "iwd/a.psk"), entry("??", "iwd/b.psk"), entry("M ", "ssh/ssh_host_rsa_key"), entry("D ", "ssh/ssh_host_ecdsa_key"), entry("A ", "motd2")],
            &committed,
            // any commit: the ones above and two that are out of the last commit
            &["shadow", "motd", "gshadow", "iwd/b.psk"].iter().map(|p| p.as_bytes().to_vec()).collect(),
            &kind,
        );
        let got: Vec<(&str, &str)> = found.iter().map(|s| (s.path.as_str(), s.state)).collect();
        assert_eq!(
            got,
            [
                ("/etc/shadow", "staged"),
                ("/etc/ssh/ssh_host_ed25519_key", "staged"),
                ("/etc/iwd/a.psk", "staged"),
                ("/etc/ssh/ssh_host_rsa_key", "staged"),
                // taking it out is no error, that the last commit has it still is
                ("/etc/machine-id", "committed"),
                ("/etc/ssh/ssh_host_ecdsa_key", "committed"),
                ("/etc/iwd/b.psk", "unignored"),
                ("/etc/gshadow", "older"),
            ]
        );
    }

    #[test]
    fn etc_shows_what_apply_counts_and_everything_staged() {
        let status = [entry(" M", "apk/world"), entry(" M", "motd"), entry("??", "new"), entry(" D", "gone"), entry("M ", "tried.conf"), entry("A ", "in")];
        let pending = vec![b"motd".to_vec(), b"new".to_vec(), b"gone".to_vec(), b"in".to_vec()];
        let got: Vec<(String, &str, bool)> = etc_changes(&status, &pending).into_iter().map(|e| (e.path, e.state, e.staged)).collect();
        let want = [("/etc/motd", "modified", false), ("/etc/new", "new", false), ("/etc/gone", "deleted", false), ("/etc/tried.conf", "modified", true), ("/etc/in", "new", true)];
        assert_eq!(got, want.map(|(p, s, x)| (p.to_string(), s, x)));
    }

    // The same drift, asked both ways: what this section shows, and what `rang apply` goes
    // by to say that there is nothing to do.
    #[test]
    fn packages_are_empty_exactly_when_apply_has_nothing_to_do() {
        let lock = worldlock::WorldLock { world: strings(&["busybox", "htop"]), pkgs: vec![p("busybox", "1-r0", "Q1a="), p("htop", "3-r0", "Q1b="), p("ncurses", "6-r0", "Q1c=")] };
        let same = lock.pkgs.clone();
        let mut more = same.clone();
        more.push(p("tree", "2-r0", "Q1d="));
        let less = same[..2].to_vec();
        let mut upgraded = same.clone();
        upgraded[1] = p("htop", "4-r0", "Q1e=");
        let mut rebuilt = same.clone();
        rebuilt[1] = p("htop", "3-r0", "Q1f=");
        let mut reordered = same.clone();
        reordered.reverse();
        for (world, installed, clean) in [
            (&["busybox", "htop"][..], &same, true),
            (&["busybox", "htop"], &reordered, true),
            (&["busybox", "htop"], &more, false),
            (&["busybox", "htop"], &less, false),
            (&["busybox", "htop"], &upgraded, false),
            (&["busybox", "htop"], &rebuilt, false),
            (&["busybox", "htop", "tree"], &same, false),
            (&["busybox"], &same, false),
            (&["busybox", "htop", "tree"], &more, false),
        ] {
            let world = strings(world);
            assert_eq!(lock.records(&world, installed), clean, "{world:?} {installed:?}");
            assert_eq!(packages(&lock, &world, installed).is_empty(), clean, "{world:?} {installed:?}");
        }
        let d = packages(&lock, &strings(&["busybox", "tree"]), &[p("busybox", "2-r0", "Q1x="), p("htop", "3-r0", "Q1f="), p("tree", "2-r0", "Q1d=")]);
        assert_eq!(d.added, [p("tree", "2-r0", "Q1d=")]);
        assert_eq!(d.removed, [p("ncurses", "6-r0", "Q1c=")]);
        assert_eq!((d.world_added.clone(), d.world_removed.clone()), (strings(&["tree"]), strings(&["htop"])));
        let text = Report { packages: Some(d), ..clean() }.text();
        assert_eq!(
            text,
            "packages: installed, against /etc/apk/world.lock:\n\
             \x20 added     tree 2-r0\n\
             \x20 removed   ncurses 6-r0\n\
             \x20 changed   busybox 2-r0 (the lock has 1-r0)\n\
             \x20 changed   htop 3-r0 (the lock has another build of it)\n\
             \x20 world     +tree -htop (/etc/apk/world, against the one the lock was made from)\n"
        );
    }

    #[test]
    fn what_apk_audit_says() {
        // apk 3.0.12's own lines, those of an ordinary user among them
        let out = "U usr/bin/git\ne bin/bbsuid\nX usr/bin/lddtree\nX usr/share/closed/passwd\nX etc/motd\nU etc/hosts\nU usr/share/a b\n";
        let (files, unread, odd) = audited(out, &|path| !path.contains("closed"));
        let want = [("/usr/bin/git", "modified"), ("/usr/bin/lddtree", "missing"), ("/usr/share/a b", "modified")];
        assert_eq!(files, want.map(|(p, s)| (p.to_string(), s)));
        assert_eq!(unread, ["/bin/bbsuid", "/usr/share/closed/passwd"]);
        assert!(odd.is_empty());
        assert_eq!(audited("", &|_| true), (vec![], vec![], vec![]));
        // a mark this program does not know is never read as "nothing"
        assert_eq!(audited("Z usr/bin/git\nwhat\n", &|_| true).2, ["Z usr/bin/git", "what"]);
    }

    #[test]
    fn a_file_that_is_missing_and_one_that_cannot_be_seen() {
        assert!(can_see("/no-such-directory/file"));
        assert!(can_see("/etc/no-such-file"));
        assert!(can_see("/etc/passwd"));
    }

    #[test]
    fn a_clean_system_prints_nothing_and_what_was_not_looked_at_is_not_clean() {
        assert_eq!((clean().status(), clean().text().as_str()), (0, ""));
        assert_eq!(
            clean().json(),
            "{\"verb\":\"diff\",\"clean\":true,\"complete\":true,\"secrets\":[],\"etc\":[],\
             \"packages\":{\"added\":[],\"removed\":[],\"changed\":[],\"world_added\":[],\"world_removed\":[]},\"files\":[],\"unchecked\":[]}"
        );
        // Each section by itself, not looked at: no drift is not what is said.
        for i in 0..4 {
            let mut r = clean();
            match i {
                0 => r.secrets = None,
                1 => r.etc = None,
                2 => r.packages = None,
                _ => r.files = None,
            }
            assert_eq!(r.status(), 4);
            let v = json::parse(&r.json()).unwrap();
            assert_eq!((v.get("clean"), v.get("complete")), (Some(&json::Value::Bool(false)), Some(&json::Value::Bool(false))));
            assert_eq!(v.get(["secrets", "etc", "packages", "files"][i]), Some(&json::Value::Null));
        }
        // Some files that could not be read; and drift found next to them is still drift.
        let mut r = clean();
        r.unchecked.push(Unchecked { section: "files", paths: strings(&["/bin/bbsuid"]), why: "this account may not read them".to_string() });
        assert_eq!(r.status(), 4);
        r.files = Some(vec![("/usr/bin/git".to_string(), "modified")]);
        assert_eq!(r.status(), 1);
        assert_eq!(Report::default().status(), 4);
    }

    #[test]
    fn each_kind_has_its_section_and_its_json() {
        let r = Report {
            secrets: Some(vec![Secret { path: "/etc/shadow".to_string(), kind: "password hashes", state: "staged" }]),
            etc: Some(vec![
                EtcChange { path: "/etc/motd".to_string(), state: "modified", staged: false },
                EtcChange { path: "/etc/a\u{1b}[2J\"b".to_string(), state: "new", staged: true },
            ]),
            packages: Some(Packages { added: vec![p("tree", "2-r0", "Q1d=")], world_added: strings(&["tree"]), ..Packages::default() }),
            files: Some(vec![("/usr/bin/git".to_string(), "modified")]),
            unchecked: vec![],
        };
        assert_eq!(r.status(), 1);
        assert_eq!(
            r.text(),
            "error: secrets, which do not belong in the /etc repository:\n\
             \x20 staged    /etc/shadow (password hashes): unstage it (doas git -C /etc restore --staged -- /etc/shadow), do not commit it\n\
             etc: not committed (git -C /etc status):\n\
             \x20 modified  /etc/motd\n\
             \x20 new       /etc/a\\u{1b}[2J\"b (staged)\n\
             packages: installed, against /etc/apk/world.lock:\n\
             \x20 added     tree 2-r0\n\
             \x20 world     +tree (/etc/apk/world, against the one the lock was made from)\n\
             files: outside /etc, against their packages (rang apply does not put them back):\n\
             \x20 modified  /usr/bin/git\n"
        );
        let v = json::parse(&r.json()).unwrap();
        let first = |key: &str| v.get(key).and_then(|s| s.as_arr()).and_then(|a| a.first()).cloned().unwrap();
        assert_eq!(first("secrets").get("state").and_then(|s| s.as_str()), Some("staged"));
        assert_eq!(first("files").get("path").and_then(|s| s.as_str()), Some("/usr/bin/git"));
        assert_eq!(v.get("etc").and_then(|e| e.as_arr()).unwrap()[1].get("path").and_then(|s| s.as_str()), Some("/etc/a\u{1b}[2J\"b"));
        assert_eq!(v.get("packages").and_then(|x| x.get("added")).and_then(|a| a.as_arr()).unwrap()[0].get("name").and_then(|s| s.as_str()), Some("tree"));
    }

    // `rang diff` stops at its own argument check (exit 2) before it looks at the system.
    #[test]
    fn arguments_help_and_man_page() {
        for (args, said) in [(&["--bogus"][..], "unknown flag: --bogus"), (&["--json", "/etc"], "unexpected argument: /etc"), (&["--commit"], "unknown flag: --commit")] {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            assert_eq!(run(&strings(args), &mut out, &mut err), 2);
            assert!(out.is_empty());
            assert_eq!(String::from_utf8(err).unwrap(), format!("rang diff: {said}\n"));
        }
        assert!(crate::help_text(&crate::RANG).split_whitespace().any(|w| w == "diff"));
        let man = crate::man_page(&crate::RANG);
        assert!(man.contains(".B diff\n") && man.contains(".SH DIFF\n") && man.contains("\\fBrang diff\\fR: 0 nothing differs"));
    }
}
