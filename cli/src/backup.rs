//! `rang backup` (T04.5, plan/design/04-storage.md D04.11 and D04.14): encrypted, versioned
//! backups of the user's data and the machine's configuration, made by `restic`.
//!
//! What is backed up, what is left out, what a restore leaves alone and how many snapshots
//! are kept is data, not code: `data/backup.rules`, compiled in as the default and replaced
//! as a whole by `/etc/<product id>/backup.rules` when that file exists.
//!
//! Three things are not data, because no rules file may change them:
//! - `.claude/.credentials.json`, in any directory, is never backed up (D04.11: the agent's
//!   login token is tied to the machine);
//! - retention only ever touches the snapshots of this machine: without a host name
//!   (`etc/hostname`) the snapshot is taken and retention is skipped, with a message, and
//!   the exit status stays 0 (the backup itself is complete);
//! - a restore leaves the machine's own files (the `local` rules) alone unless such a file
//!   is named itself; naming a directory above it does not count. It says which it kept.
//!
//! The repository key is a file only root can read, `/etc/<product id>/secrets/backup.key`
//! (D04.14, D09.8). `restic` is given the path of that file (`RESTIC_PASSWORD_FILE`), never
//! the key: it is on no command line and in no environment variable, and this module never
//! prints it except once, when `init` has just generated it.
//!
//! `restic` itself is not part of the base system (D04.11: installed on demand); without it
//! every command but `rules` fails with exit status 1 and says how to install it.
//!
//! Exit status: 0 done; 1 the command failed (not initialised, no `restic`, `restic`
//! failed); 2 usage error; 3 not run as root.
//!
//! Argument, rule and command-line construction is pure and unit-tested here; `run_live` does the file and process work, which the end-to-end test
//! `test/backup.sh` covers on an installed system.
use std::io::Write;
use std::os::fd::AsFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The product id of the recipe (`recipe.conf`), handed over by `build.rs`.
pub const PRODUCT_ID: &str = env!("RANG_PRODUCT_ID");

/// The rules compiled in as the default.
const DEFAULT_RULES: &str = include_str!("../data/backup.rules");

/// The word in a rules file that stands for the product id.
const ID_WORD: &str = "PRODUCT_ID";

/// Never backed up, whatever the rules in effect say: restic exclude patterns without a
/// leading `/`, which match at any depth - the home directory may be anywhere.
pub const ALWAYS_EXCLUDED: [&str; 1] = [".claude/.credentials.json"];

/// `restic` exit statuses this module tells apart (restic's own documented values).
const RESTIC_INCOMPLETE: i32 = 3;
const RESTIC_NO_REPOSITORY: i32 = 10;
const RESTIC_WRONG_KEY: i32 = 12;

/// Symbols of a generated repository key: 32 of them, none easily mistaken for another.
const KEY_ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
/// Length of a generated key: 32 symbols of 5 bits each, 160 bits.
const KEY_LEN: usize = 32;

pub const USAGE: &str = "\
usage: rang backup <command> [--root <dir>] [--json]
  init <repository> [--key-file <file>]
                        create the repository, or connect to an existing one, and store
                        its key; a new key is generated and shown once unless --key-file
                        names a file holding the key of an existing repository
  run                   take a snapshot, then drop the snapshots of this machine the
                        retention rules no longer keep; without a host name (etc/hostname)
                        the snapshot is taken, retention is skipped and the command says so
  list                  list the snapshots
  restore <snapshot> [<path>...]
                        write a snapshot (\"latest\" or an id) back; with paths, only those.
                        A file that belongs to the machine (the local rules) is left as it
                        is unless it is named itself, not just a directory above it; the
                        command lists what it left
  check                 verify the repository
  rules                 print the include, exclude, local and keep rules in effect
--root <dir>  work on the system mounted at <dir> instead of the running one
--json        machine-readable result on stdout, restic's own output on stderr
Needs root and the restic package. The repository is a local directory or any location
restic understands. .claude/.credentials.json is never backed up, whatever the rules say.
A snapshot holds /etc with the key of rang vault, and the vault with every version of its
entries: whoever has the key of the repository reads all secrets.
Exit status: 0 done, 1 failed, 2 usage error, 3 not root.
";

// ---------------------------------------------------------------------------
// arguments
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq)]
pub enum Action {
    Help,
    Init { repo: String, key_file: Option<String> },
    Run,
    List,
    Restore { snapshot: String, paths: Vec<String> },
    Check,
    Rules,
}

#[derive(Debug, PartialEq)]
pub struct Parsed {
    pub action: Action,
    pub root: String,
    pub json: bool,
}

/// True for the two forms a snapshot may be named in: `latest`, or 4 to 64 hex digits.
fn snapshot_ok(s: &str) -> bool {
    s == "latest" || ((4..=64).contains(&s.len()) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

/// True for an absolute path with no `..` component.
fn plain_absolute(p: &str) -> bool {
    p.starts_with('/') && !p.split('/').any(|c| c == "..")
}

/// Parses the words after `rang backup`. Options may stand anywhere; a word starting with
/// `-` that is not a known option is an error, so a value can never be taken for a flag.
pub fn parse_args(args: &[String]) -> Result<Parsed, String> {
    let mut json = false;
    let mut root = "/".to_string();
    let mut key_file: Option<String> = None;
    let mut words: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "--help" | "-h" => return Ok(Parsed { action: Action::Help, root, json }),
            "--json" => json = true,
            "--root" | "--key-file" => {
                i += 1;
                let v = args.get(i).ok_or_else(|| format!("{a} needs a value"))?;
                if v.is_empty() || v.starts_with('-') {
                    return Err(format!("{a} needs a value"));
                }
                if a == "--root" {
                    root = v.clone();
                } else {
                    key_file = Some(v.clone());
                }
            }
            _ if a.starts_with('-') => return Err(format!("unknown option: {a}")),
            _ => words.push(a),
        }
        i += 1;
    }
    let Some((&cmd, rest)) = words.split_first() else {
        return Err("missing command".to_string());
    };
    if key_file.is_some() && cmd != "init" {
        return Err("--key-file belongs to init".to_string());
    }
    let none = |action: Action| {
        if rest.is_empty() {
            Ok(action)
        } else {
            Err(format!("{cmd}: unexpected argument: {}", rest[0]))
        }
    };
    let action = match cmd {
        "help" => none(Action::Help)?,
        "run" => none(Action::Run)?,
        "list" => none(Action::List)?,
        "check" => none(Action::Check)?,
        "rules" => none(Action::Rules)?,
        "init" => match rest {
            [] | [""] => return Err("init: missing repository".to_string()),
            [repo] => Action::Init { repo: repo.to_string(), key_file },
            [_, extra, ..] => return Err(format!("init: unexpected argument: {extra}")),
        },
        "restore" => {
            let Some((&snapshot, paths)) = rest.split_first() else {
                return Err("restore: missing snapshot (\"latest\" or an id)".to_string());
            };
            if !snapshot_ok(snapshot) {
                return Err(format!("restore: not a snapshot (\"latest\" or an id): {snapshot}"));
            }
            if let Some(p) = paths.iter().find(|p| !plain_absolute(p)) {
                return Err(format!("restore: not an absolute path: {p}"));
            }
            Action::Restore {
                snapshot: snapshot.to_string(),
                paths: paths.iter().map(|p| p.to_string()).collect(),
            }
        }
        _ => return Err(format!("unknown command: {cmd}")),
    };
    Ok(Parsed { action, root, json })
}

// ---------------------------------------------------------------------------
// rules
// ---------------------------------------------------------------------------

#[derive(Debug, Default, PartialEq)]
pub struct Rules {
    /// Directories backed up, absolute.
    pub include: Vec<String>,
    /// restic exclude patterns, absolute.
    pub exclude: Vec<String>,
    /// Patterns a restore skips unless the path is named, absolute.
    pub machine: Vec<String>,
    /// Retention: (unit, count), e.g. ("daily", 7).
    pub keep: Vec<(String, u32)>,
}

const KEEP_UNITS: [&str; 6] = ["last", "hourly", "daily", "weekly", "monthly", "yearly"];

/// Parses a rules file (format: the header of `data/backup.rules`); `id` replaces the
/// `PRODUCT_ID` word. An error names the line.
pub fn parse_rules(text: &str, id: &str) -> Result<Rules, String> {
    let mut rules = Rules::default();
    for (n, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").replace(ID_WORD, id);
        let words: Vec<&str> = line.split_whitespace().collect();
        let at = |msg: &str| format!("line {}: {msg}", n + 1);
        match words.as_slice() {
            [] => {}
            [kind @ ("include" | "exclude" | "local"), path] => {
                if !plain_absolute(path) {
                    return Err(at("the path must be absolute, without \"..\""));
                }
                let path = path.trim_end_matches('/');
                if path.is_empty() {
                    return Err(at("the path must not be the root directory"));
                }
                match *kind {
                    "include" => {
                        if path.contains(['*', '?', '[', '\\']) {
                            return Err(at("an include is a directory, not a pattern"));
                        }
                        rules.include.push(path.to_string());
                    }
                    "exclude" => rules.exclude.push(path.to_string()),
                    _ => rules.machine.push(path.to_string()),
                }
            }
            ["keep", unit, count] => {
                if !KEEP_UNITS.contains(unit) {
                    return Err(at("keep: the unit is one of last, hourly, daily, weekly, monthly, yearly"));
                }
                let count: u32 = match count.parse() {
                    Ok(c) if c > 0 => c,
                    _ => return Err(at("keep: the count is a positive number")),
                };
                rules.keep.push((unit.to_string(), count));
            }
            _ => return Err(at("expected include|exclude|local <path>, or keep <unit> <count>")),
        }
    }
    if rules.include.is_empty() {
        return Err("no include rule".to_string());
    }
    Ok(rules)
}

/// The rules as text, in the format `parse_rules` reads; what no rules file can change
/// follows as comments.
pub fn rules_text(rules: &Rules) -> String {
    let mut s = String::new();
    for (kind, list) in [("include", &rules.include), ("exclude", &rules.exclude), ("local", &rules.machine)] {
        for p in list {
            s += &format!("{kind} {p}\n");
        }
    }
    for (unit, count) in &rules.keep {
        s += &format!("keep {unit} {count}\n");
    }
    for p in ALWAYS_EXCLUDED {
        s += &format!("# always excluded, in any directory, whatever the rules say: {p}\n");
    }
    s
}

/// `s` as a JSON string.
fn json_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o += "\\\"",
            '\\' => o += "\\\\",
            c if (c as u32) < 0x20 => o += &format!("\\u{:04x}", c as u32),
            c => o.push(c),
        }
    }
    o + "\""
}

/// The rules as one JSON object.
pub fn rules_json(rules: &Rules) -> String {
    let list = |v: &Vec<String>| v.iter().map(|p| json_str(p)).collect::<Vec<_>>().join(",");
    let keep = rules.keep.iter().map(|(u, c)| format!("{}:{c}", json_str(u))).collect::<Vec<_>>().join(",");
    let always = ALWAYS_EXCLUDED.iter().map(|p| json_str(p)).collect::<Vec<_>>().join(",");
    format!(
        "{{\"include\":[{}],\"exclude\":[{}],\"always_excluded\":[{always}],\"local\":[{}],\"keep\":{{{keep}}}}}",
        list(&rules.include),
        list(&rules.exclude),
        list(&rules.machine)
    )
}

// ---------------------------------------------------------------------------
// restic command lines
// ---------------------------------------------------------------------------

/// `restic backup` arguments. restic runs with the root of the system as its working
/// directory and is given the includes relative to it (`present`: the ones that exist, with
/// no leading `/`), so a snapshot always holds `/home/...`, `/etc/...`, whatever directory
/// the system is mounted at. Excludes are matched against the real path of a file, so they
/// carry `prefix` (empty for the running system, else the mount directory). `repo_dir` is
/// the repository itself when it is a local directory: a repository kept inside an included
/// tree must not be backed up into itself.
pub fn backup_args(
    rules: &Rules,
    prefix: &str,
    present: &[String],
    host: Option<&str>,
    tag: &str,
    repo_dir: Option<&str>,
) -> Vec<String> {
    let mut a: Vec<String> = vec!["backup".into(), "--tag".into(), tag.into()];
    if let Some(h) = host {
        a.push("--host".into());
        a.push(h.into());
    }
    for e in &rules.exclude {
        a.push("--exclude".into());
        a.push(format!("{prefix}{e}"));
    }
    for p in ALWAYS_EXCLUDED {
        a.push("--exclude".into());
        a.push(p.into());
    }
    if let Some(dir) = repo_dir {
        a.push("--exclude".into());
        a.push(dir.into());
    }
    a.push("--".into());
    a.extend(present.iter().cloned());
    a
}

/// `restic forget` arguments for the keep rules. None when there are no keep rules - and
/// when the host is not known: only this product's snapshots (the tag) of this machine (the
/// host) are ever considered, as one series, and without `--host` restic would apply the
/// rules to the snapshots of every machine that shares the repository.
pub fn forget_args(rules: &Rules, host: Option<&str>, tag: &str) -> Option<Vec<String>> {
    let host = host?;
    if rules.keep.is_empty() {
        return None;
    }
    let mut a: Vec<String> = vec!["forget".into(), "--tag".into(), tag.into(), "--group-by".into(), "host".into()];
    a.push("--host".into());
    a.push(host.into());
    for (unit, count) in &rules.keep {
        a.push(format!("--keep-{unit}"));
        a.push(count.to_string());
    }
    a.push("--prune".into());
    Some(a)
}

/// True if one path component matches one pattern component: `*` is any run of characters,
/// `?` any one. A component with another special character (`[`, `\\`, or `**`) only
/// matches itself: when in doubt a file counts as not named, and stays as it is.
fn component_matches(pattern: &str, name: &str) -> bool {
    if pattern == "**" || pattern.contains(['[', '\\']) {
        return pattern == name;
    }
    let (p, n): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    // The classic two-pointer match with one backtrack point, the last `*`.
    let (mut pi, mut ni, mut star, mut mark) = (0, 0, None, 0);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ni;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| *c == '*')
}

fn components(path: &str) -> Vec<&str> {
    path.split('/').filter(|c| !c.is_empty()).collect()
}

/// True if the first components of `path`, as many as `pattern` has, match `pattern`: the
/// path is what the pattern holds, or lies inside it.
fn names(pattern: &str, path: &str) -> bool {
    let (pat, p) = (components(pattern), components(path));
    pat.len() <= p.len() && pat.iter().zip(&p).all(|(a, b)| component_matches(a, b))
}

/// True if `path` belongs to this machine by the built-in `local` rules: what a new machine
/// has of its own too, installed from the `/etc` of another one (`rebuild`, T11.19).
pub(crate) fn stays(path: &str) -> bool {
    parse_rules(DEFAULT_RULES, PRODUCT_ID).is_ok_and(|r| r.machine.iter().any(|l| names(l, path)))
}

/// True if `path` is a directory above what `pattern` holds.
fn above(pattern: &str, path: &str) -> bool {
    let (pat, p) = (components(pattern), components(path));
    p.len() < pat.len() && pat.iter().zip(&p).all(|(a, b)| component_matches(a, b))
}

/// The `local` rules a restore of `paths` leaves alone. Without paths, all of them. With
/// paths, the ones below a named directory - unless a path names the file itself: naming
/// `/etc` is not a request to replace this machine's `/etc/fstab`, naming `/etc/fstab` is.
pub fn kept_local(rules: &Rules, paths: &[String]) -> Vec<String> {
    rules
        .machine
        .iter()
        .filter(|l| paths.is_empty() || paths.iter().any(|p| above(l, p)))
        .filter(|l| !paths.iter().any(|p| names(l, p)))
        .cloned()
        .collect()
}

/// `restic restore` arguments. Without `paths`, everything but the `local` rules. With
/// `paths`, those, minus the `local` rules `kept_local` holds back (restic takes includes
/// or excludes, not both: what is held back is an include with a `!` in front).
/// `latest` is the latest snapshot this product made (the tag), not any other in the same
/// repository.
pub fn restore_args(rules: &Rules, snapshot: &str, paths: &[String], root: &str, tag: &str) -> Vec<String> {
    let mut a: Vec<String> = vec!["restore".into(), snapshot.into(), "--target".into(), root.into()];
    if snapshot == "latest" {
        a.push("--tag".into());
        a.push(tag.into());
    }
    let kept = kept_local(rules, paths);
    if paths.is_empty() {
        for l in kept {
            a.push("--exclude".into());
            a.push(l);
        }
    } else {
        for p in paths {
            a.push("--include".into());
            a.push(p.clone());
        }
        for l in kept {
            a.push("--include".into());
            a.push(format!("!{l}"));
        }
    }
    a
}

// ---------------------------------------------------------------------------
// small pure helpers
// ---------------------------------------------------------------------------

/// The effective uid from the text of `/proc/self/status`.
pub fn euid_of(status: &str) -> Option<u32> {
    let line = status.lines().find(|l| l.starts_with("Uid:"))?;
    line.split_whitespace().nth(2)?.parse().ok()
}

/// The `repo=` value of the backup configuration file, if any.
pub fn conf_repo(text: &str) -> Option<String> {
    text.lines()
        .filter_map(|l| l.trim().strip_prefix("repo="))
        .map(|v| v.trim().to_string())
        .find(|v| !v.is_empty())
}

/// A repository key from random bytes: one symbol of the alphabet per byte (256 is a
/// multiple of 32, so every symbol is equally likely).
pub fn key_from(random: &[u8]) -> String {
    random.iter().map(|b| KEY_ALPHABET[(b & 31) as usize] as char).collect()
}

/// The repository location as it is stored: a relative local directory is made absolute
/// (restic later runs from another directory); `scheme:...` locations are left alone.
pub fn repo_location(repo: &str, cwd: &Path) -> String {
    let scheme = repo.split(':').next().unwrap_or("");
    let remote = repo.contains(':') && !scheme.is_empty() && scheme.bytes().all(|b| b.is_ascii_alphanumeric());
    if repo.starts_with('/') || remote {
        repo.to_string()
    } else {
        cwd.join(repo).to_string_lossy().into_owned()
    }
}

/// The first line of a key file, if the file holds exactly one non-empty line of printable
/// characters.
pub fn key_line(text: &str) -> Option<&str> {
    let body = text.strip_suffix('\n').unwrap_or(text);
    let body = body.strip_suffix('\r').unwrap_or(body);
    if body.is_empty() || body.chars().any(|c| c.is_control()) {
        None
    } else {
        Some(body)
    }
}

// ---------------------------------------------------------------------------
// the real thing
// ---------------------------------------------------------------------------

/// Where things are for one system root.
struct Layout {
    /// The canonical root directory, `/` for the running system.
    root: PathBuf,
    /// "" for `/`, else the root without a trailing slash: what goes before an absolute
    /// path of the system to name the same file here.
    prefix: String,
    secrets: PathBuf,
    key: PathBuf,
    state: PathBuf,
    conf: PathBuf,
    rules: PathBuf,
    cache: PathBuf,
    hostname: PathBuf,
}

impl Layout {
    fn new(root: PathBuf) -> Layout {
        let prefix = match root.to_string_lossy().trim_end_matches('/') {
            "" => String::new(),
            p => p.to_string(),
        };
        let at = |p: &str| PathBuf::from(format!("{prefix}{p}"));
        let secrets = at(&format!("/etc/{PRODUCT_ID}/secrets"));
        let state = at(&format!("/var/lib/{PRODUCT_ID}"));
        Layout {
            key: secrets.join("backup.key"),
            conf: state.join("backup.conf"),
            rules: at(&format!("/etc/{PRODUCT_ID}/backup.rules")),
            cache: at("/var/cache/restic"),
            hostname: at("/etc/hostname"),
            secrets,
            state,
            prefix,
            root,
        }
    }
}

/// A failure of this module: the message for stderr (without the `rang backup:` prefix)
/// and the exit status.
struct Fail(u8, String);

fn fail<T>(msg: impl Into<String>) -> Result<T, Fail> {
    Err(Fail(1, msg.into()))
}

/// The rules in effect: the machine's own file if there is one, else the default.
fn load_rules(l: &Layout) -> Result<Rules, Fail> {
    match std::fs::read_to_string(&l.rules) {
        Ok(text) => parse_rules(&text, PRODUCT_ID).or_else(|e| fail(format!("{}: {e}", l.rules.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            parse_rules(DEFAULT_RULES, PRODUCT_ID).or_else(|e| fail(format!("built-in rules: {e}")))
        }
        Err(e) => fail(format!("cannot read {}: {e}", l.rules.display())),
    }
}

/// The configured repository, or the "not initialised" failure.
fn configured_repo(l: &Layout) -> Result<String, Fail> {
    let text = match std::fs::read_to_string(&l.conf) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return fail(format!("cannot read {}: {e}", l.conf.display())),
    };
    match conf_repo(&text) {
        Some(r) => Ok(r),
        None => fail("not initialised: run `rang backup init <repository>` first"),
    }
}

/// The key file must exist, belong to root and be closed to everybody else: a key any
/// other account could read is not used.
fn check_key(l: &Layout) -> Result<(), Fail> {
    let md = match std::fs::metadata(&l.key) {
        Ok(md) => md,
        Err(_) => return fail(format!("no repository key at {}: run `rang backup init` again", l.key.display())),
    };
    if !md.is_file() || md.uid() != 0 || md.mode() & 0o077 != 0 {
        return fail(format!("{}: must be a file owned by root with mode 0600; not used", l.key.display()));
    }
    Ok(())
}

/// Stores `key` as the repository key: `secrets` 0700, the file 0600, created new.
fn write_key(l: &Layout, key: &str) -> Result<(), Fail> {
    let io = |what: &Path, e: std::io::Error| Fail(1, format!("cannot write {}: {e}", what.display()));
    if let Some(parent) = l.secrets.parent() {
        std::fs::create_dir_all(parent).map_err(|e| io(parent, e))?;
    }
    if !l.secrets.is_dir() {
        std::fs::DirBuilder::new().mode(0o700).create(&l.secrets).map_err(|e| io(&l.secrets, e))?;
    }
    std::fs::set_permissions(&l.secrets, std::fs::Permissions::from_mode(0o700)).map_err(|e| io(&l.secrets, e))?;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&l.key)
        .map_err(|e| io(&l.key, e))?;
    f.write_all(key.as_bytes()).and_then(|_| f.write_all(b"\n")).map_err(|e| io(&l.key, e))
}

/// Where restic's standard output goes.
enum Sink {
    /// To our own stdout: the user reads it.
    Show,
    /// To stderr: stdout is reserved for the `--json` result.
    Aside,
}

fn restic_command(l: &Layout, repo: &str, args: &[String]) -> Command {
    let mut c = Command::new("restic");
    c.args(args)
        .current_dir(&l.root)
        .env("RESTIC_REPOSITORY", repo)
        .env("RESTIC_PASSWORD_FILE", &l.key)
        .env("RESTIC_CACHE_DIR", &l.cache)
        // Nothing inherited may point restic at another repository or key.
        .env_remove("RESTIC_PASSWORD")
        .env_remove("RESTIC_PASSWORD_COMMAND")
        .env_remove("RESTIC_REPOSITORY_FILE")
        .env_remove("RESTIC_KEY_HINT")
        .stdin(Stdio::null());
    c
}

fn no_restic(e: std::io::Error) -> Fail {
    if e.kind() == std::io::ErrorKind::NotFound {
        Fail(1, "restic is not installed: install it with `ao restic`".to_string())
    } else {
        Fail(1, format!("cannot run restic: {e}"))
    }
}

/// Runs restic and returns its exit status.
fn restic(l: &Layout, repo: &str, args: &[String], sink: &Sink) -> Result<i32, Fail> {
    let mut c = restic_command(l, repo, args);
    if let Sink::Aside = sink {
        let fd = std::io::stderr().as_fd().try_clone_to_owned();
        c.stdout(fd.map(Stdio::from).unwrap_or_else(|_| Stdio::null()));
    }
    let status = c.status().map_err(no_restic)?;
    status.code().ok_or_else(|| Fail(1, "restic was stopped by a signal".to_string()))
}

/// Runs restic, expecting success.
fn restic_ok(l: &Layout, repo: &str, args: &[String], sink: &Sink) -> Result<(), Fail> {
    match restic(l, repo, args, sink)? {
        0 => Ok(()),
        rc => fail(format!("restic {} failed (exit status {rc})", args[0])),
    }
}

/// The host name snapshots are filed under: the one of the system being backed up, not of
/// the system this runs on (they differ when `--root` names a mounted system).
fn host_name(l: &Layout) -> Option<String> {
    let text = std::fs::read_to_string(&l.hostname).ok()?;
    let name = text.lines().next()?.trim();
    (!name.is_empty() && !name.starts_with('-')).then(|| name.to_string())
}

fn new_key() -> Result<String, Fail> {
    use std::io::Read;
    let mut bytes = [0u8; KEY_LEN];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .map_err(|e| Fail(1, format!("cannot read /dev/urandom: {e}")))?;
    Ok(key_from(&bytes))
}

fn init(l: &Layout, repo: &str, key_file: Option<&str>, json: bool, out: &mut dyn Write) -> Result<(), Fail> {
    if let Ok(text) = std::fs::read_to_string(&l.conf) {
        if let Some(r) = conf_repo(&text) {
            return fail(format!(
                "already initialised for the repository {r}; remove {} to use another one",
                l.conf.display()
            ));
        }
    }
    let cwd = std::env::current_dir().map_err(|e| Fail(1, format!("no current directory: {e}")))?;
    let repo = repo_location(repo, &cwd);

    // The key: the one given, the one already stored, or a new one - in that order.
    let have_key = l.key.exists();
    let mut generated: Option<String> = None;
    if let Some(src) = key_file {
        let text = std::fs::read_to_string(src).map_err(|e| Fail(1, format!("cannot read the key file {src}: {e}")))?;
        let Some(given) = key_line(&text) else {
            return fail(format!("the key file {src} must hold the key on one line"));
        };
        if have_key {
            check_key(l)?;
            let stored = std::fs::read_to_string(&l.key).unwrap_or_default();
            if key_line(&stored) != Some(given) {
                return fail(format!("another key is already stored at {}", l.key.display()));
            }
        } else {
            write_key(l, given)?;
        }
    } else if have_key {
        check_key(l)?;
    } else {
        let key = new_key()?;
        write_key(l, &key)?;
        generated = Some(key);
    }
    let wrote_key = !have_key;
    // A key written by this call and of no use after a failure is taken away again, so that
    // a second attempt starts from the same place.
    let undo_key = |f: Fail| {
        if wrote_key {
            let _ = std::fs::remove_file(&l.key);
        }
        f
    };

    // Does the repository exist, and does the key open it?
    let probe = restic_command(l, &repo, &["cat".to_string(), "config".to_string()])
        .output()
        .map_err(no_restic)
        .map_err(undo_key)?;
    let sink = if json { Sink::Aside } else { Sink::Show };
    let created = match probe.status.code() {
        Some(0) => false,
        Some(RESTIC_NO_REPOSITORY) => {
            restic_ok(l, &repo, &["init".to_string()], &sink).map_err(undo_key)?;
            true
        }
        Some(RESTIC_WRONG_KEY) => {
            let msg = if generated.is_some() {
                format!("a repository already exists at {repo}: give its key with --key-file <file>")
            } else {
                format!("the key does not open the repository at {repo}")
            };
            return Err(undo_key(Fail(1, msg)));
        }
        _ => {
            let detail = String::from_utf8_lossy(&probe.stderr);
            return Err(undo_key(Fail(1, format!("cannot open the repository at {repo}: {}", detail.trim()))));
        }
    };

    let io = |what: &Path, e: std::io::Error| Fail(1, format!("cannot write {}: {e}", what.display()));
    std::fs::create_dir_all(&l.state).map_err(|e| io(&l.state, e))?;
    let _ = std::fs::remove_file(&l.conf);
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&l.conf)
        .map_err(|e| io(&l.conf, e))?;
    f.write_all(format!("# Written by `rang backup init`.\nrepo={repo}\n").as_bytes())
        .map_err(|e| io(&l.conf, e))?;

    if json {
        let key = generated.as_ref().map(|k| format!(",\"key\":{}", json_str(k))).unwrap_or_default();
        let _ = writeln!(out, "{{\"ok\":true,\"verb\":\"init\",\"repository\":{},\"created\":{created}{key}}}", json_str(&repo));
    } else {
        let what = if created { "created" } else { "connected to" };
        let _ = writeln!(out, "rang backup: {what} the repository {repo}");
        let _ = writeln!(out, "rang backup: its key is stored in {}", l.key.display());
        if let Some(k) = &generated {
            let _ = writeln!(out, "rang backup: the key, shown this once - keep a copy away from this machine,");
            let _ = writeln!(out, "rang backup: without it the backup cannot be restored on another one:");
            let _ = writeln!(out, "{k}");
        }
    }
    Ok(())
}

/// Takes a snapshot and applies the retention. Returns what became of the retention:
/// "applied", "none" (no keep rule) or "skipped" (no host name).
fn run_backup(l: &Layout, sink: &Sink, err: &mut dyn Write) -> Result<&'static str, Fail> {
    let repo = configured_repo(l)?;
    check_key(l)?;
    let rules = load_rules(l)?;
    if l.prefix.contains(['*', '?', '[', '\\']) {
        return fail("--root: a directory with *, ?, [ or \\ in its name cannot be used");
    }
    let mut present = Vec::new();
    for inc in &rules.include {
        if Path::new(&format!("{}{inc}", l.prefix)).exists() {
            present.push(inc.trim_start_matches('/').to_string());
        } else {
            let _ = writeln!(err, "rang backup: {inc} does not exist, skipped");
        }
    }
    if present.is_empty() {
        return fail("nothing to back up: none of the included directories exists");
    }
    let host = host_name(l);
    let repo_dir = repo.starts_with('/').then_some(repo.as_str());
    let args = backup_args(&rules, &l.prefix, &present, host.as_deref(), PRODUCT_ID, repo_dir);
    match restic(l, &repo, &args, sink)? {
        0 => {}
        RESTIC_INCOMPLETE => return fail("the snapshot is incomplete: restic could not read some files (see above)"),
        rc => return fail(format!("restic backup failed (exit status {rc})")),
    }
    if rules.keep.is_empty() {
        return Ok("none");
    }
    match forget_args(&rules, host.as_deref(), PRODUCT_ID) {
        Some(args) => {
            restic_ok(l, &repo, &args, sink)?;
            Ok("applied")
        }
        None => {
            let _ = writeln!(
                err,
                "rang backup: the snapshot is taken, but retention is not applied: {} does not name this \
                 machine, and without a host name the keep rules would reach the snapshots of every machine \
                 in the repository",
                l.hostname.display()
            );
            Ok("skipped")
        }
    }
}

fn live(p: &Parsed, out: &mut dyn Write, err: &mut dyn Write) -> Result<(), Fail> {
    let root = std::fs::canonicalize(&p.root)
        .ok()
        .filter(|r| r.is_dir())
        .ok_or_else(|| Fail(2, format!("--root: not a directory: {}", p.root)))?;
    let l = Layout::new(root);
    let json = p.json;
    if let Action::Rules = p.action {
        let rules = load_rules(&l)?;
        let text = if json { rules_json(&rules) + "\n" } else { rules_text(&rules) };
        let _ = write!(out, "{text}");
        return Ok(());
    }
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    if euid_of(&status) != Some(0) {
        return Err(Fail(
            3,
            "must run as root: the backup holds /etc and the repository key is readable by root only".to_string(),
        ));
    }
    let sink = if json { Sink::Aside } else { Sink::Show };
    // `more`: what the JSON result says beyond "ok" and the verb.
    let (verb, more) = match &p.action {
        Action::Init { repo, key_file } => return init(&l, repo, key_file.as_deref(), json, out),
        Action::Run => {
            let retention = run_backup(&l, &sink, err)?;
            ("run", format!(",\"retention\":\"{retention}\""))
        }
        Action::List => {
            let repo = configured_repo(&l)?;
            check_key(&l)?;
            let mut args = vec!["snapshots".to_string()];
            if json {
                args.push("--json".to_string());
            }
            // restic's own JSON is the result here, so it goes to stdout either way.
            return restic_ok(&l, &repo, &args, &Sink::Show);
        }
        Action::Restore { snapshot, paths } => {
            let repo = configured_repo(&l)?;
            check_key(&l)?;
            let rules = load_rules(&l)?;
            let target = l.root.to_string_lossy().into_owned();
            restic_ok(&l, &repo, &restore_args(&rules, snapshot, paths, &target, PRODUCT_ID), &sink)?;
            let kept = kept_local(&rules, paths);
            if !json && !kept.is_empty() {
                let _ = writeln!(
                    out,
                    "rang backup: left as they are, they belong to this machine (name one to restore it): {}",
                    kept.join(" ")
                );
            }
            let kept = kept.iter().map(|k| json_str(k)).collect::<Vec<_>>().join(",");
            ("restore", format!(",\"kept\":[{kept}]"))
        }
        Action::Check => {
            let repo = configured_repo(&l)?;
            check_key(&l)?;
            restic_ok(&l, &repo, &["check".to_string()], &sink)?;
            ("check", String::new())
        }
        Action::Help | Action::Rules => unreachable!("handled before"),
    };
    if json {
        let _ = writeln!(out, "{{\"ok\":true,\"verb\":\"{verb}\"{more}}}");
    }
    Ok(())
}

/// Entry point for `rang backup`, called from the dispatcher with the words after it.
pub fn run_live(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let parsed = match parse_args(args) {
        Ok(p) => p,
        Err(e) => {
            let _ = writeln!(err, "rang backup: {e}");
            let _ = writeln!(err, "usage: rang backup init|run|list|restore|check|rules ... (rang backup --help)");
            return 2;
        }
    };
    if let Action::Help = parsed.action {
        let _ = write!(out, "{USAGE}");
        return 0;
    }
    match live(&parsed, out, err) {
        Ok(()) => 0,
        Err(Fail(code, msg)) => {
            // Our own lines first, then restic's: nothing of ours may be left in a buffer.
            let _ = out.flush();
            let _ = writeln!(err, "rang backup: {msg}");
            code
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn default_rules() -> Rules {
        parse_rules(DEFAULT_RULES, "pid").expect("the built-in rules parse")
    }

    #[test]
    fn default_rules_hold_the_design_table() {
        let r = default_rules();
        assert_eq!(r.include, ["/home", "/etc", "/var/lib/pid"]);
        // D04.11: the agent's login token never travels in a backup - not a rule, so that
        // no rules file can drop it.
        assert_eq!(ALWAYS_EXCLUDED, [".claude/.credentials.json"]);
        assert!(!DEFAULT_RULES.lines().any(|l| l.starts_with("exclude") && l.contains("credentials")));
        // D04.14, every "exclude" row.
        for e in [
            "/home/*/.local/share/containers",
            "/home/*/.local/share/pid/boxes",
            "/home/*/.local/share/pid/sandboxes",
            "/home/*/.local/share/pid/export",
            "/home/*/.local/share/mise",
            "/home/*/.local/share/flatpak",
            "/var/lib/pid/models",
            "/var/cache/apk",
            "/home/*/.cache/mise",
            "/home/*/.cache/pid/cnf.tsv",
            "/var/log",
            "/var/lib/pid/.first-run",
            "/var/lib/pid/rollback",
            "/var/lib/pid/update.begun",
        ] {
            assert!(r.exclude.contains(&e.to_string()), "missing exclude {e}");
        }
        assert_eq!(r.exclude.len(), 14, "an exclude was added: name it in this test too");
        assert!(r.machine.contains(&"/etc/fstab".to_string()));
        assert!(r.machine.contains(&"/etc/ssh/ssh_host_*".to_string()));
        // What this machine needs to start (F143): the disk its boot images open, their keys.
        for role in ["PK", "KEK", "db"] {
            for part in ["key", "crt"] {
                assert!(r.machine.contains(&format!("/etc/pid/secrets/{role}.{part}")), "missing local {role}.{part}");
            }
        }
        assert!(r.machine.contains(&"/etc/kernel/cmdline".to_string()));
        // D04.11: --keep-daily 7 --keep-weekly 4 --keep-monthly 6.
        assert_eq!(
            r.keep,
            [("daily".to_string(), 7), ("weekly".to_string(), 4), ("monthly".to_string(), 6)]
        );
    }

    #[test]
    fn default_rules_never_name_the_product() {
        assert!(!DEFAULT_RULES.contains(PRODUCT_ID), "data/backup.rules must say PRODUCT_ID");
        assert!(!rules_text(&default_rules()).contains(ID_WORD));
    }

    #[test]
    fn rules_text_round_trips() {
        let r = default_rules();
        assert_eq!(parse_rules(&rules_text(&r), "pid").unwrap(), r);
    }

    #[test]
    fn rules_errors_name_the_line() {
        for (text, want) in [
            ("include /home\nexclude relative/path\n", "line 2"),
            ("include /var/../etc\n", "line 1"),
            ("include /home/*\n", "line 1"),
            ("include /\n", "line 1"),
            ("include /home\nkeep daily 0\n", "line 2"),
            ("include /home\nkeep fortnightly 2\n", "line 2"),
            ("include /home\nfrobnicate /x\n", "line 2"),
            ("include /home /etc\n", "line 1"),
            ("exclude /var/log\n", "no include"),
        ] {
            let e = parse_rules(text, "pid").unwrap_err();
            assert!(e.contains(want), "{text:?}: {e}");
        }
    }

    #[test]
    fn rules_comments_and_blank_lines() {
        let r = parse_rules("# c\n\n  include /home/ # trailing\nkeep last 3\n", "pid").unwrap();
        assert_eq!(r.include, ["/home"]);
        assert_eq!(r.keep, [("last".to_string(), 3)]);
    }

    #[test]
    fn rules_json_is_one_object() {
        let r = parse_rules("include /home\nexclude /home/*/x\nlocal /etc/fstab\nkeep daily 7\n", "pid").unwrap();
        assert_eq!(
            rules_json(&r),
            "{\"include\":[\"/home\"],\"exclude\":[\"/home/*/x\"],\"always_excluded\":[\".claude/.credentials.json\"],\
             \"local\":[\"/etc/fstab\"],\"keep\":{\"daily\":7}}"
        );
    }

    #[test]
    fn parses_every_command() {
        let p = parse_args(&args(&["run"])).unwrap();
        assert_eq!(p, Parsed { action: Action::Run, root: "/".into(), json: false });
        assert_eq!(parse_args(&args(&["list", "--json"])).unwrap().action, Action::List);
        assert!(parse_args(&args(&["--json", "list"])).unwrap().json);
        assert_eq!(parse_args(&args(&["check"])).unwrap().action, Action::Check);
        assert_eq!(parse_args(&args(&["rules"])).unwrap().action, Action::Rules);
        assert_eq!(parse_args(&args(&["--help"])).unwrap().action, Action::Help);
        assert_eq!(parse_args(&args(&["help"])).unwrap().action, Action::Help);
        let p = parse_args(&args(&["init", "/srv/repo", "--key-file", "/root/k", "--root", "/mnt"])).unwrap();
        assert_eq!(p.action, Action::Init { repo: "/srv/repo".into(), key_file: Some("/root/k".into()) });
        assert_eq!(p.root, "/mnt");
        let p = parse_args(&args(&["restore", "latest", "/home/user", "/etc/fstab"])).unwrap();
        assert_eq!(
            p.action,
            Action::Restore { snapshot: "latest".into(), paths: vec!["/home/user".into(), "/etc/fstab".into()] }
        );
        assert_eq!(
            parse_args(&args(&["restore", "0a1b2c3d"])).unwrap().action,
            Action::Restore { snapshot: "0a1b2c3d".into(), paths: vec![] }
        );
    }

    #[test]
    fn usage_errors() {
        for bad in [
            &[][..],
            &["frobnicate"],
            &["run", "extra"],
            &["run", "--bogus"],
            &["init"],
            &["init", "a", "b"],
            &["init", "/r", "--key-file"],
            &["init", "/r", "--key-file", "--json"],
            &["run", "--key-file", "/k"],
            &["run", "--root"],
            &["restore"],
            &["restore", "--target"],
            &["restore", "HEAD"],
            &["restore", "latest", "relative/path"],
            &["restore", "latest", "/var/../etc"],
        ] {
            assert!(parse_args(&args(bad)).is_err(), "{bad:?} must be a usage error");
        }
    }

    #[test]
    fn usage_errors_exit_2() {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(run_live(&args(&["frobnicate"]), &mut out, &mut err), 2);
        assert!(out.is_empty());
        assert!(String::from_utf8(err).unwrap().contains("unknown command: frobnicate"));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(run_live(&args(&["run", "--root", "/no/such/directory"]), &mut out, &mut err), 2);
    }

    #[test]
    fn help_documents_commands_and_exit_status() {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(run_live(&args(&["--help"]), &mut out, &mut err), 0);
        let text = String::from_utf8(out).unwrap();
        for word in ["init", "run", "list", "restore", "check", "rules", "--key-file", "--root", "--json"] {
            assert!(text.contains(word), "help lacks {word}");
        }
        assert!(text.contains("Exit status: 0 done, 1 failed, 2 usage error, 3 not root."));
        assert_eq!(text, USAGE);
    }

    #[test]
    fn rules_command_needs_neither_root_nor_restic() {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let dir = std::env::temp_dir();
        let code = run_live(&args(&["rules", "--root", dir.to_str().unwrap()]), &mut out, &mut err);
        assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains(&format!("include /var/lib/{PRODUCT_ID}\n")));
        assert!(text.contains("# always excluded, in any directory, whatever the rules say: .claude/.credentials.json\n"));
    }

    #[test]
    fn backup_command_line() {
        let r = parse_rules("include /home\ninclude /etc\nexclude /home/*/.cache/mise\nexclude /var/log\n", "pid").unwrap();
        let present = vec!["home".to_string(), "etc".to_string()];
        assert_eq!(
            backup_args(&r, "", &present, Some("box"), "pid", None),
            args(&[
                "backup", "--tag", "pid", "--host", "box", "--exclude", "/home/*/.cache/mise", "--exclude", "/var/log",
                "--exclude", ".claude/.credentials.json", "--", "home", "etc"
            ])
        );
        // Another root: the excludes follow the files, the includes stay relative. A local
        // repository is excluded as the directory it is, whatever the root.
        assert_eq!(
            backup_args(&r, "/mnt", &present[..1], None, "pid", Some("/home/user/repo")),
            args(&[
                "backup", "--tag", "pid", "--exclude", "/mnt/home/*/.cache/mise", "--exclude", "/mnt/var/log", "--exclude",
                ".claude/.credentials.json", "--exclude", "/home/user/repo", "--", "home"
            ])
        );
    }

    #[test]
    fn forget_command_line_is_the_design_retention() {
        let a = forget_args(&default_rules(), Some("box"), "pid").unwrap();
        assert_eq!(
            a,
            args(&[
                "forget", "--tag", "pid", "--group-by", "host", "--host", "box", "--keep-daily", "7", "--keep-weekly", "4",
                "--keep-monthly", "6", "--prune"
            ])
        );
        let none = parse_rules("include /home\n", "pid").unwrap();
        assert_eq!(forget_args(&none, None, "pid"), None);
    }

    // --- review round (pull request 12) ---

    #[test]
    fn forget_never_runs_without_a_host() {
        // Without a host restic would apply the keep rules to every machine's snapshots in
        // a shared repository: no command line at all, then.
        assert_eq!(forget_args(&default_rules(), None, "pid"), None);
    }

    #[test]
    fn credentials_exclusion_cannot_be_overridden() {
        // A machine's own rules file with nothing but an include.
        let r = parse_rules("include /home\n", "pid").unwrap();
        for prefix in ["", "/mnt"] {
            let a = backup_args(&r, prefix, &["home".to_string()], Some("box"), "pid", None);
            assert!(
                a.windows(2).any(|w| w == ["--exclude", ".claude/.credentials.json"]),
                "no credentials exclude in {a:?}"
            );
        }
    }

    #[test]
    fn init_with_an_empty_repository_is_a_usage_error() {
        assert!(parse_args(&args(&["init", ""])).is_err());
        assert!(parse_args(&args(&["init", "", "--json"])).is_err());
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(run_live(&args(&["init", ""]), &mut out, &mut err), 2);
    }

    #[test]
    fn restore_of_a_named_parent_keeps_machine_files() {
        let r = parse_rules("include /etc\nlocal /etc/fstab\nlocal /etc/ssh/ssh_host_*\n", "pid").unwrap();
        // /etc is named, the machine's own files below it are not: they stay.
        assert_eq!(
            restore_args(&r, "0a1b2c3d", &["/etc".to_string()], "/", "pid"),
            args(&[
                "restore", "0a1b2c3d", "--target", "/", "--include", "/etc", "--include", "!/etc/fstab", "--include",
                "!/etc/ssh/ssh_host_*"
            ])
        );
        // Named itself, next to its parent: restored; the other one still stays.
        assert_eq!(
            restore_args(&r, "0a1b2c3d", &["/etc".to_string(), "/etc/fstab".to_string()], "/", "pid"),
            args(&[
                "restore", "0a1b2c3d", "--target", "/", "--include", "/etc", "--include", "/etc/fstab", "--include",
                "!/etc/ssh/ssh_host_*"
            ])
        );
        // A file the pattern matches is named: that pattern no longer holds anything back.
        assert_eq!(
            restore_args(&r, "0a1b2c3d", &["/etc/ssh".to_string(), "/etc/ssh/ssh_host_rsa_key".to_string()], "/", "pid"),
            args(&["restore", "0a1b2c3d", "--target", "/", "--include", "/etc/ssh", "--include", "/etc/ssh/ssh_host_rsa_key"])
        );
    }

    #[test]
    fn kept_local_says_what_a_restore_leaves_alone() {
        let r = default_rules();
        let start = [
            "/etc/kernel/cmdline",
            "/etc/pid/secrets/PK.key",
            "/etc/pid/secrets/PK.crt",
            "/etc/pid/secrets/KEK.key",
            "/etc/pid/secrets/KEK.crt",
            "/etc/pid/secrets/db.key",
            "/etc/pid/secrets/db.crt",
        ];
        let all = [&["/etc/fstab", "/etc/crypttab"][..], &start, &["/etc/machine-id", "/etc/ssh/ssh_host_*"]].concat();
        let k = |paths: &[&str]| kept_local(&r, &args(paths));
        let verify = ["/var/lib/pid/os-verify/rollback-floor", "/var/lib/pid/os-verify/trust-epoch"];
        let state = [&verify[..], &["/var/lib/pid/priv/words", "/var/lib/pid/priv/log.head"]].concat();
        // As a set: the file has them in the order that reads best.
        let sorted = |mut v: Vec<String>| {
            v.sort();
            v
        };
        assert_eq!(sorted(k(&[])), sorted(args(&[&all[..], &state].concat())));
        assert_eq!(k(&["/var/lib/pid"]), state);
        assert_eq!(k(&["/var/lib/pid/os-verify"]), verify);
        assert_eq!(k(&["/etc"]), all);
        assert_eq!(k(&["/etc/"]), all);
        assert_eq!(k(&["/etc/ssh"]), ["/etc/ssh/ssh_host_*"]);
        assert_eq!(k(&["/etc", "/etc/fstab"]), all[1..]);
        assert_eq!(k(&["/etc/pid", "/etc/pid/secrets/db.key"]), [&start[1..5], &start[6..]].concat());
        assert_eq!(k(&["/etc", "/etc/ssh/ssh_host_ed25519_key.pub"]), all[..all.len() - 1]);
        // A name the pattern does not match is not "named itself".
        assert_eq!(k(&["/etc/ssh", "/etc/ssh/sshd_config"]), ["/etc/ssh/ssh_host_*"]);
        assert!(k(&["/home/user"]).is_empty());
        assert!(k(&["/etc/fstab"]).is_empty());
        assert!(k(&["/etc/hostname"]).is_empty());
    }

    #[test]
    fn component_patterns() {
        for (pattern, name, want) in [
            ("ssh_host_*", "ssh_host_rsa_key", true),
            ("ssh_host_*", "ssh_host_", true),
            ("ssh_host_*", "sshd_config", false),
            ("*", "anything", true),
            ("a*b*c", "aXbYc", true),
            ("a*b*c", "aXbY", false),
            ("fsta?", "fstab", true),
            ("fsta?", "fsta", false),
            ("fstab", "fstab", true),
            ("fstab", "fstab.bak", false),
            ("[fx]stab", "fstab", false),
            ("**", "etc", false),
        ] {
            assert_eq!(component_matches(pattern, name), want, "{pattern} against {name}");
        }
        // A wildcard in a directory component: the home of any user.
        assert!(above("/home/*/keep", "/home/user"));
        assert!(names("/home/*/keep", "/home/user/keep/inside"));
        assert!(!names("/home/*/keep", "/home/user"));
    }

    #[test]
    fn restore_command_line() {
        let r = parse_rules("include /etc\nlocal /etc/fstab\nlocal /etc/ssh/ssh_host_*\n", "pid").unwrap();
        assert_eq!(
            restore_args(&r, "latest", &[], "/", "pid"),
            args(&[
                "restore", "latest", "--target", "/", "--tag", "pid", "--exclude", "/etc/fstab", "--exclude",
                "/etc/ssh/ssh_host_*"
            ])
        );
        // A machine's own file, named itself: restored, and nothing else is in play.
        assert_eq!(
            restore_args(&r, "0a1b2c3d", &["/etc/fstab".to_string()], "/mnt", "pid"),
            args(&["restore", "0a1b2c3d", "--target", "/mnt", "--include", "/etc/fstab"])
        );
        // A path with no such file below it: plain includes.
        assert_eq!(
            restore_args(&r, "0a1b2c3d", &["/home/user".to_string()], "/", "pid"),
            args(&["restore", "0a1b2c3d", "--target", "/", "--include", "/home/user"])
        );
    }

    #[test]
    fn no_command_line_ever_carries_a_key() {
        // The key reaches restic as a file name in its environment only.
        let l = Layout::new(PathBuf::from("/"));
        let c = restic_command(&l, "/srv/repo", &args(&["snapshots"]));
        let envs: Vec<(String, Option<String>)> = c
            .get_envs()
            .map(|(k, v)| (k.to_string_lossy().into_owned(), v.map(|v| v.to_string_lossy().into_owned())))
            .collect();
        let key_path = format!("/etc/{PRODUCT_ID}/secrets/backup.key");
        assert!(envs.contains(&("RESTIC_PASSWORD_FILE".to_string(), Some(key_path))));
        assert!(envs.contains(&("RESTIC_PASSWORD".to_string(), None)), "an inherited RESTIC_PASSWORD is dropped");
        assert!(envs.contains(&("RESTIC_PASSWORD_COMMAND".to_string(), None)));
        assert_eq!(c.get_args().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>(), ["snapshots"]);
    }

    #[test]
    fn layout_follows_the_root() {
        let l = Layout::new(PathBuf::from("/"));
        assert_eq!(l.prefix, "");
        assert_eq!(l.key, PathBuf::from(format!("/etc/{PRODUCT_ID}/secrets/backup.key")));
        assert_eq!(l.conf, PathBuf::from(format!("/var/lib/{PRODUCT_ID}/backup.conf")));
        let l = Layout::new(PathBuf::from("/mnt"));
        assert_eq!(l.prefix, "/mnt");
        assert_eq!(l.key, PathBuf::from(format!("/mnt/etc/{PRODUCT_ID}/secrets/backup.key")));
        assert_eq!(l.rules, PathBuf::from(format!("/mnt/etc/{PRODUCT_ID}/backup.rules")));
        assert_eq!(l.cache, PathBuf::from("/mnt/var/cache/restic"));
    }

    #[test]
    fn euid_is_the_second_number() {
        assert_eq!(euid_of("Name:\tx\nUid:\t1000\t0\t0\t0\nGid:\t1000\t1000\n"), Some(0));
        assert_eq!(euid_of("Uid:\t1000\t1000\t1000\t1000\n"), Some(1000));
        assert_eq!(euid_of("Name:\tx\n"), None);
    }

    #[test]
    fn conf_repo_reads_the_repo_line() {
        assert_eq!(conf_repo("# c\nrepo=/srv/repo\n"), Some("/srv/repo".to_string()));
        assert_eq!(conf_repo("repo=sftp:host:/backups\n"), Some("sftp:host:/backups".to_string()));
        assert_eq!(conf_repo("repo=\n"), None);
        assert_eq!(conf_repo(""), None);
    }

    #[test]
    fn generated_key_uses_the_whole_alphabet_evenly() {
        let all: Vec<u8> = (0..=255).collect();
        let key = key_from(&all);
        assert_eq!(key.len(), 256);
        for sym in KEY_ALPHABET {
            assert_eq!(key.bytes().filter(|b| b == sym).count(), 8);
        }
        assert_eq!(key_from(&[0u8; KEY_LEN]).len(), 32);
        for look_alike in *b"IO01" {
            assert!(!KEY_ALPHABET.contains(&look_alike));
        }
    }

    #[test]
    fn repo_location_makes_local_paths_absolute() {
        let cwd = Path::new("/media/disk");
        assert_eq!(repo_location("/srv/repo", cwd), "/srv/repo");
        assert_eq!(repo_location("backups", cwd), "/media/disk/backups");
        assert_eq!(repo_location("sftp:host:/backups", cwd), "sftp:host:/backups");
        assert_eq!(repo_location("s3:https://example.invalid/bucket", cwd), "s3:https://example.invalid/bucket");
        assert_eq!(repo_location("./a:b", cwd), "/media/disk/./a:b");
    }

    #[test]
    fn key_line_wants_exactly_one_line() {
        assert_eq!(key_line("secret\n"), Some("secret"));
        assert_eq!(key_line("secret"), Some("secret"));
        assert_eq!(key_line("secret\r\n"), Some("secret"));
        assert_eq!(key_line(""), None);
        assert_eq!(key_line("\n"), None);
        assert_eq!(key_line("two\nlines\n"), None);
    }

    #[test]
    fn json_strings_are_escaped() {
        assert_eq!(json_str("a\"b\\c\n"), "\"a\\\"b\\\\c\\u000a\"");
    }
}
