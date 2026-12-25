// SPDX-License-Identifier: Apache-2.0
//! `vw catalog`: the CLI catalogue (D07.5). The format, the ranking and the scans are in
//! `view_core::catalog`; here are the files and the processes.
//!
//! Where the catalogue lives:
//!
//! ```text
//! /usr/share/PRODUCT_ID/catalog/built.cat      the seed: written when the image is built
//! /usr/share/PRODUCT_ID/catalog/built.stamps   one line per command of the seed (below)
//! /usr/share/PRODUCT_ID/catalog/reviewed/*.cat hand-written entries, a source of the builder
//! ~/.local/share/PRODUCT_ID/catalog/built.cat  what `vw catalog build` adds on this machine
//! ~/.local/share/PRODUCT_ID/catalog/*.cat      the user's own entries
//! ```
//!
//! `build` writes one entry for every executable on the PATH that an apk package owns or
//! that came with the image. Its sources, most trusted first: a reviewed entry; the
//! description of the commands database (D05.6, tldr-pages text), which on the running
//! system is what the seed says of the command; the description of the owning package
//! in the apk database; the text `<command> --help` prints. `--help` is
//! run for apk-owned commands only, on the running system only, inside the sandbox of
//! sandbox.rs, and adds the machine-readable flags and the subcommands.
//!
//! Incremental: `built.stamps` records, per command, a hash of the path, size and
//! modification time of the file behind it. A command whose hash is unchanged is skipped:
//! nothing is read or run for it, and when no command changed nothing is written.
use crate::sandbox;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Instant;
use view_core::catalog::{self, ApkDb, Entry, Kind};

pub const USAGE: &str = "usage: vw catalog build [--root <dir>] [--out <dir>] [--path <dirs>] [--commands <dir>]... [--reviewed <dir>]\n                        [--seed <dir>] [--image] [--full] [--no-help]\n       vw catalog find [--dir <dir>]... <word>...\n       vw catalog show [--dir <dir>]... <command>\n       vw catalog sandbox";

/// The PATH of a login (`/etc/profile` of the image), for a root that is not the running one.
const LOGIN_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";
/// Entries `find` prints at most (D07.5).
const FIND_MAX: usize = 5;
const BUILT: &str = "built.cat";
const STAMPS: &str = "built.stamps";

/// The product id: `PRODUCT_ID` of recipe.conf when build.sh hands it to the compiler,
/// else `ID` of the os-release under `root`. Never a constant in this file.
pub fn product_id(root: &Path) -> Option<String> {
    if let Some(id) = option_env!("PRODUCT_ID").filter(|id| !id.is_empty()) {
        return Some(id.to_string());
    }
    let text = std::fs::read_to_string(root.join("etc/os-release")).ok()?;
    let id = text.lines().find_map(|l| l.strip_prefix("ID="))?.trim().trim_matches(['"', '\'']).to_string();
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))).then_some(id)
}

fn user_dir(id: &str) -> Option<PathBuf> {
    std::env::var_os("HOME").filter(|h| !h.is_empty()).map(|h| Path::new(&h).join(".local/share").join(id).join("catalog"))
}

fn seed_dir(root: &Path, id: &str) -> PathBuf {
    root.join("usr/share").join(id).join("catalog")
}

pub fn main(args: &[String]) -> Option<u8> {
    match args.first().map(String::as_str) {
        Some("build") => Some(build(parse_build(&args[1..])?)),
        Some(verb @ ("find" | "show")) => {
            let (mut dirs, mut words, mut flags) = (vec![], vec![], true);
            let mut it = args[1..].iter();
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--" if flags => flags = false,
                    "--dir" if flags => dirs.push(PathBuf::from(it.next()?)),
                    s if flags && s.starts_with('-') && s.len() > 1 => return None,
                    s => words.push(s.to_string()),
                }
            }
            match (verb, words.len()) {
                ("find", n) if n > 0 => Some(find(&dirs, &words)),
                ("show", 1) => Some(show(&dirs, &words[0])),
                _ => None,
            }
        }
        // Can the sandbox for `--help` be built here? Runs nothing but this program.
        Some("sandbox") if args.len() == 1 => Some(match sandbox::probe() {
            Ok(()) => {
                println!("sandbox: ok");
                0
            }
            Err(why) => {
                println!("sandbox: {why}");
                1
            }
        }),
        // Not in the usage: `sandbox::probe` runs this inside the sandbox.
        Some("sandbox-probe") if args.len() == 1 => Some(sandbox::probe_inside()),
        _ => None,
    }
}

// --- find, show --------------------------------------------------------------------------

/// The entries of the catalogue directories, the first definition of a name winning: in
/// the user's directory their own files before `built.cat`, then the seed. A file that
/// cannot be read or a line that does not parse is left out: `find` has to answer.
fn load(dirs: &[PathBuf]) -> Vec<Entry> {
    let (mut out, mut seen) = (vec![], HashSet::new());
    for dir in dirs {
        let Ok(rd) = std::fs::read_dir(dir) else { continue };
        let mut files: Vec<PathBuf> =
            rd.flatten().map(|e| e.path()).filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "cat")).collect();
        files.sort_by_key(|p| (p.file_name().is_some_and(|n| n == BUILT), p.clone()));
        for f in files {
            let Ok(src) = std::fs::read_to_string(&f) else { continue };
            for e in catalog::parse(&src).0 {
                // `NAME@PACKAGE` is a builder source, not an entry of this system.
                if e.package.is_none() && seen.insert(e.name.clone()) {
                    out.push(e);
                }
            }
        }
    }
    out
}

fn layers(dirs: &[PathBuf]) -> Vec<PathBuf> {
    if !dirs.is_empty() {
        return dirs.to_vec();
    }
    let root = Path::new("/");
    let Some(id) = product_id(root) else { return vec![] };
    user_dir(&id).into_iter().chain([seed_dir(root, &id)]).collect()
}

/// Is `name` an executable in one of the directories of this process's PATH? With no PATH
/// there is nothing to check against: yes.
fn on_path(name: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else { return true };
    std::env::split_paths(&path).any(|d| std::fs::metadata(d.join(name)).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))
}

/// `vw catalog find`: the best entries for the words, at most five, as they are stored.
/// An entry whose command is not on the PATH any more is passed over. Exit 1 if none.
fn find(dirs: &[PathBuf], words: &[String]) -> u8 {
    let entries = load(&layers(dirs));
    let mut n = 0;
    for e in catalog::find(&entries, words).into_iter().filter(|e| on_path(&e.name)).take(FIND_MAX) {
        print!("{}", e.render());
        n += 1;
    }
    (n == 0) as u8
}

fn show(dirs: &[PathBuf], name: &str) -> u8 {
    match load(&layers(dirs)).iter().find(|e| e.name == name) {
        Some(e) => {
            print!("{}", e.render());
            0
        }
        None => {
            eprintln!("vw catalog show: no entry for '{name}'");
            1
        }
    }
}

// --- build -------------------------------------------------------------------------------

pub struct Build {
    /// The system to describe; `/` is the running one.
    root: PathBuf,
    out: Option<PathBuf>,
    path: Option<String>,
    commands: Vec<PathBuf>,
    reviewed: Option<PathBuf>,
    seed: Option<PathBuf>,
    /// The root is an image being built: everything on its PATH came with it.
    image: bool,
    /// Build every entry again, whatever the stamps say.
    full: bool,
    no_help: bool,
}

fn parse_build(args: &[String]) -> Option<Build> {
    let mut b = Build { root: "/".into(), out: None, path: None, commands: vec![], reviewed: None, seed: None, image: false, full: false, no_help: false };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--root" => b.root = PathBuf::from(it.next()?),
            "--out" => b.out = Some(PathBuf::from(it.next()?)),
            "--path" => b.path = Some(it.next()?.clone()),
            "--commands" => b.commands.push(PathBuf::from(it.next()?)),
            "--reviewed" => b.reviewed = Some(PathBuf::from(it.next()?)),
            "--seed" => b.seed = Some(PathBuf::from(it.next()?)),
            "--image" => b.image = true,
            "--full" => b.full = true,
            "--no-help" => b.no_help = true,
            _ => return None,
        }
    }
    Some(b)
}

/// One executable on the PATH.
struct Cmd {
    name: String,
    /// Where the PATH finds it, inside the root (`/bin/ls`).
    path: String,
    /// The file behind it, symlinks followed inside the root (`/bin/busybox`).
    real: String,
    stamp: String,
}

/// Follow the symlinks of `start` (absolute) as a process inside `root` would: an absolute
/// link target starts at `root` again. `None` for a path that does not exist or loops.
fn resolve(root: &Path, start: &str) -> Option<String> {
    let mut todo: Vec<String> = start.split('/').filter(|c| !c.is_empty()).rev().map(str::to_string).collect();
    let mut done: Vec<String> = vec![];
    let mut links = 0;
    while let Some(c) = todo.pop() {
        match c.as_str() {
            "." => continue,
            ".." => {
                done.pop();
                continue;
            }
            _ => {}
        }
        let mut here = root.to_path_buf();
        here.extend(&done);
        here.push(&c);
        let meta = std::fs::symlink_metadata(&here).ok()?;
        if meta.file_type().is_symlink() {
            links += 1;
            if links > 40 {
                return None;
            }
            let target = std::fs::read_link(&here).ok()?;
            let target = target.to_str()?;
            if target.starts_with('/') {
                done.clear();
            }
            todo.extend(target.split('/').filter(|p| !p.is_empty()).rev().map(str::to_string));
        } else {
            done.push(c);
        }
    }
    Some(format!("/{}", done.join("/")))
}

/// FNV-1a, 64 bits folded to 32: a change detector, not a checksum of the content.
fn stamp(real: &str, size: u64, mtime: i64) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in format!("{}\n{real}\n{size}\n{mtime}", catalog::FORMAT).bytes() {
        h = (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{:08x}", (h >> 32) as u32 ^ h as u32)
}

/// The commands of the PATH inside `root`, by name, the first directory winning as in a
/// shell; and the names that cannot carry an entry.
fn path_commands(root: &Path, path: &str) -> (Vec<Cmd>, Vec<String>) {
    let (mut cmds, mut unusable, mut seen) = (BTreeMap::new(), vec![], HashSet::new());
    // Many names are links to one file (busybox): a link target is followed once, and the
    // size and time of a file are read once.
    let mut targets: HashMap<String, Option<String>> = HashMap::new();
    let mut files: HashMap<String, Option<(u64, i64)>> = HashMap::new();
    let executable = |m: &std::fs::Metadata| (m.is_file() && m.permissions().mode() & 0o111 != 0).then(|| (m.size(), m.mtime()));
    for dir in path.split(':').filter(|d| d.starts_with('/')) {
        let Some(real_dir) = resolve(root, dir) else { continue };
        let real_dir = real_dir.trim_end_matches('/');
        let on_disk = root.join(real_dir.trim_start_matches('/'));
        let Ok(rd) = std::fs::read_dir(&on_disk) else { continue };
        for e in rd.flatten() {
            let (Ok(name), Ok(kind)) = (e.file_name().into_string(), e.file_type()) else { continue };
            if seen.contains(&name) {
                continue;
            }
            let path = format!("{real_dir}/{name}");
            let (real, file) = if kind.is_symlink() {
                let Some(target) = std::fs::read_link(on_disk.join(&name)).ok().and_then(|t| t.into_os_string().into_string().ok()) else {
                    continue;
                };
                let target = if target.starts_with('/') { target } else { format!("{real_dir}/{target}") };
                let Some(real) = targets.entry(target).or_insert_with_key(|t| resolve(root, t)).clone() else { continue };
                let file = *files
                    .entry(real.clone())
                    .or_insert_with(|| std::fs::metadata(root.join(real.trim_start_matches('/'))).ok().and_then(|m| executable(&m)));
                (real, file)
            } else {
                (path.clone(), e.metadata().ok().and_then(|m| executable(&m)))
            };
            let Some((size, mtime)) = file else { continue };
            seen.insert(name.clone());
            if catalog::is_name(&name) {
                let stamp = stamp(&real, size, mtime);
                cmds.insert(name.clone(), Cmd { name, path, real, stamp });
            } else {
                unusable.push(name);
            }
        }
    }
    unusable.sort();
    (cmds.into_values().collect(), unusable)
}

/// One line of `built.stamps`: `name<TAB>stamp`, and for a command without an entry a
/// third field with the reason (`not-owned`, `no-description`).
#[derive(Clone, PartialEq)]
struct Stamp {
    stamp: String,
    without: Option<String>,
}

fn read_stamps(dir: &Path) -> HashMap<String, Stamp> {
    let text = std::fs::read_to_string(dir.join(STAMPS)).unwrap_or_default();
    text.lines()
        .filter_map(|l| {
            let mut f = l.split('\t');
            let (name, stamp) = (f.next()?, f.next()?);
            Some((name.to_string(), Stamp { stamp: stamp.to_string(), without: f.next().map(str::to_string) }))
        })
        .collect()
}

fn read_entries(dir: &Path) -> HashMap<String, Entry> {
    let text = std::fs::read_to_string(dir.join(BUILT)).unwrap_or_default();
    catalog::parse(&text).0.into_iter().map(|e| (e.name.clone(), e)).collect()
}

/// The `*.cat` (or `*.cmd`) files of a directory in name order, or the file itself.
fn files_of(path: &Path, ext: &str) -> Vec<PathBuf> {
    if !path.is_dir() {
        return vec![path.to_path_buf()];
    }
    let mut v: Vec<PathBuf> = std::fs::read_dir(path)
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_file() && p.extension().is_some_and(|e| e == ext)).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// What an entry is made from. Read on first use: a build with nothing to do reads none.
struct Sources<'a> {
    b: &'a Build,
    reviewed_dir: Option<PathBuf>,
    commands_dirs: Vec<PathBuf>,
    seed_dir: Option<PathBuf>,
    /// The summaries of the seed, by command: the descriptions the image was built with.
    seed_summaries: Option<HashMap<String, String>>,
    reviewed: Option<HashMap<(String, Option<String>), Entry>>,
    descriptions: Option<HashMap<String, String>>,
    apk: Option<ApkDb>,
    /// `None` until the first program is to be run; then whether the sandbox holds.
    sandbox: Option<Result<(), String>>,
    help_run: usize,
    help_silent: usize,
    help_timeout: usize,
    problems: Vec<String>,
}

impl Sources<'_> {
    fn reviewed(&mut self) -> &HashMap<(String, Option<String>), Entry> {
        if self.reviewed.is_none() {
            let mut map = HashMap::new();
            for f in self.reviewed_dir.iter().flat_map(|d| files_of(d, "cat")) {
                match std::fs::read_to_string(&f) {
                    Ok(src) => {
                        let (entries, diags) = catalog::parse(&src);
                        self.problems.extend(diags.iter().map(|d| format!("{}:{}: {}", f.display(), d.line, d.msg)));
                        for e in entries {
                            map.entry((e.name.clone(), e.package.clone())).or_insert(e);
                        }
                    }
                    Err(e) => self.problems.push(format!("{}: cannot read: {e}", f.display())),
                }
            }
            self.reviewed = Some(map);
        }
        self.reviewed.as_ref().expect("just set")
    }

    fn description(&mut self, name: &str) -> Option<String> {
        if self.descriptions.is_none() {
            let mut map = HashMap::new();
            for f in self.commands_dirs.iter().flat_map(|d| files_of(d, "cmd")) {
                match std::fs::read_to_string(&f) {
                    Ok(src) => {
                        for (name, text) in catalog::descriptions(&src) {
                            map.entry(name).or_insert(text);
                        }
                    }
                    Err(e) => self.problems.push(format!("{}: cannot read: {e}", f.display())),
                }
            }
            self.descriptions = Some(map);
        }
        self.descriptions.as_ref().expect("just set").get(name).cloned()
    }

    /// What the seed says the command is. The image is built with the commands database
    /// at hand and does not carry it: on the running system the seed is where its
    /// descriptions are, and they hold for a command whose file has changed since.
    fn seed_summary(&mut self, name: &str) -> Option<String> {
        if self.seed_summaries.is_none() {
            let entries = self.seed_dir.as_deref().map(read_entries).unwrap_or_default();
            self.seed_summaries = Some(entries.into_iter().map(|(name, e)| (name, e.summary)).collect());
        }
        self.seed_summaries.as_ref().expect("just set").get(name).cloned()
    }

    fn apk(&mut self) -> &ApkDb {
        if self.apk.is_none() {
            let text = std::fs::read_to_string(self.b.root.join("lib/apk/db/installed")).unwrap_or_default();
            self.apk = Some(ApkDb::parse(&text));
        }
        self.apk.as_ref().expect("just set")
    }

    /// Why no program can be run in this build, known before any is tried.
    fn help_never(&self) -> Option<&'static str> {
        if self.b.no_help {
            Some("--no-help")
        } else if self.b.root != Path::new("/") {
            Some("the programs of another root are not run")
        } else {
            None
        }
    }

    /// Why no program is run, if none is. The sandbox is checked once, when the first
    /// program is about to be run.
    fn help_off(&mut self) -> Option<String> {
        if let Some(why) = self.help_never() {
            return Some(why.to_string());
        }
        self.sandbox.get_or_insert_with(sandbox::probe).clone().err()
    }

    /// The text `<path> --help` prints, from inside the sandbox; empty if there is none.
    fn help(&mut self, path: &str) -> String {
        if self.help_off().is_some() {
            return String::new();
        }
        self.help_run += 1;
        match sandbox::help(Path::new(path)) {
            sandbox::Outcome::Ended { stdout, stderr } => {
                // Usage goes to stdout or to stderr, depending on the program.
                let text = if stdout.iter().any(|b| !b.is_ascii_whitespace()) { stdout } else { stderr };
                if !text.iter().any(|b| !b.is_ascii_whitespace()) {
                    self.help_silent += 1;
                }
                String::from_utf8_lossy(&text).into_owned()
            }
            sandbox::Outcome::TimedOut => {
                self.help_timeout += 1;
                String::new()
            }
            sandbox::Outcome::NotRun(_) => {
                self.help_silent += 1;
                String::new()
            }
        }
    }

    /// The entry of one command, or why it has none. `ours`: it came with the image.
    fn entry(&mut self, c: &Cmd, ours: bool) -> Result<Entry, &'static str> {
        let apk = self.apk();
        let owner = apk.owner(&c.path).or_else(|| apk.owner(&c.real)).cloned();
        if owner.is_none() && !ours {
            return Err("not-owned");
        }
        let package = owner.as_ref().map(|p| p.name.clone());
        let reviewed = self.reviewed();
        let found = package.clone().and_then(|p| reviewed.get(&(c.name.clone(), Some(p)))).or_else(|| reviewed.get(&(c.name.clone(), None))).cloned();
        let is_reviewed = found.is_some();
        let mut e = found.unwrap_or_else(|| Entry { name: c.name.clone(), ..Entry::default() });
        e.package = None;
        if e.summary.is_empty() {
            e.summary = self.description(&c.name).map(|d| catalog::clip_summary(&d)).unwrap_or_default();
        }
        if e.summary.is_empty() {
            e.summary = self.seed_summary(&c.name).unwrap_or_default();
        }
        if e.summary.is_empty() {
            e.summary = owner.as_ref().map(|p| catalog::clip_summary(&p.description)).unwrap_or_default();
        }
        if let Some(p) = &owner {
            if e.version.is_none() {
                e.version = Some(p.upstream_version().to_string()).filter(|v| catalog::is_version(v));
            }
            // A reviewed entry is complete as written: nothing is run for it.
            if !is_reviewed {
                let help = catalog::scan_help(&c.name, &self.help(&c.path));
                if e.summary.is_empty() {
                    e.summary = help.summary;
                }
                for l in help.machine {
                    e.push(l.kind, l.words);
                }
                e.push(Kind::Sub, help.subs);
            }
        }
        if e.summary.is_empty() {
            return Err("no-description");
        }
        Ok(e)
    }
}

fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

const HEADER: &str = "#! catalog 1\n\
# Written by `vw catalog build`: the next build replaces this file. A summary taken from\n\
# the commands database is tldr-pages text (CC BY 4.0), cut to 12 words: see the file\n\
# ATTRIBUTION of the image's catalogue.\n";

/// `vw catalog build`. Exit 0 done (or nothing to do), 1 a file could not be read or
/// written, 2 the directories could not be worked out.
fn build(b: Build) -> u8 {
    let started = Instant::now();
    let live = b.root == Path::new("/");
    let id = product_id(&b.root);
    let Some(out) = b.out.clone().or_else(|| id.as_deref().filter(|_| live).and_then(user_dir)) else {
        eprintln!("vw catalog build: no output directory: give --out <dir>");
        return 2;
    };
    // The seed, the reviewed entries and the commands database of the described system,
    // unless they are named.
    let seed = b.seed.clone().or_else(|| id.as_deref().map(|id| seed_dir(&b.root, id))).filter(|s| *s != out);
    // Where they would be by default, they are read if they are there: the image has no
    // commands database of its own, for one.
    let reviewed_dir = b.reviewed.clone().or_else(|| id.as_deref().map(|id| seed_dir(&b.root, id).join("reviewed")).filter(|d| d.exists()));
    let commands_dirs = if b.commands.is_empty() {
        id.iter().map(|id| b.root.join("usr/share").join(id).join("commands")).filter(|d| d.exists()).collect()
    } else {
        b.commands.clone()
    };
    let path = b.path.clone().unwrap_or_else(|| match std::env::var("PATH") {
        Ok(p) if live && !p.is_empty() => p,
        _ => LOGIN_PATH.to_string(),
    });

    let (cmds, unusable) = path_commands(&b.root, &path);
    let old = if b.full { HashMap::new() } else { read_stamps(&out) };
    let seed_stamps = seed.as_deref().map(read_stamps).unwrap_or_default();

    // What is unchanged: recorded with the same stamp in the output, else in the seed.
    let kept = |c: &Cmd| old.get(&c.name).filter(|s| s.stamp == c.stamp);
    let in_seed = |c: &Cmd| if b.full { None } else { seed_stamps.get(&c.name).filter(|s| s.stamp == c.stamp) };
    let todo: Vec<&Cmd> = cmds.iter().filter(|c| kept(c).is_none() && in_seed(c).is_none()).collect();
    let kept_count = cmds.iter().filter(|c| kept(c).is_some()).count();
    let stale = old.len() - kept_count;

    let mut src = Sources {
        b: &b,
        reviewed_dir,
        commands_dirs,
        seed_dir: seed.clone(),
        seed_summaries: None,
        reviewed: None,
        descriptions: None,
        apk: None,
        sandbox: None,
        help_run: 0,
        help_silent: 0,
        help_timeout: 0,
        problems: vec![],
    };
    let mut without: Vec<(String, String)> = unusable.iter().map(|n| (n.clone(), "name-not-usable".to_string())).collect();
    let mut failed = false;
    let mut wrote = None;
    if todo.is_empty() && stale == 0 {
        without.extend(cmds.iter().filter_map(|c| Some((c.name.clone(), kept(c).or_else(|| in_seed(c))?.without.clone()?))));
    } else {
        let mut old_entries = read_entries(&out);
        let (mut text, mut stamps) = (String::from(HEADER), String::new());
        for c in &cmds {
            let unchanged = kept(c);
            if unchanged.is_none() {
                if let Some(s) = in_seed(c) {
                    // It lives in the seed: nothing of it in the output.
                    without.extend(s.without.clone().map(|w| (c.name.clone(), w)));
                    continue;
                }
            }
            let result = match unchanged {
                Some(s) => match (&s.without, old_entries.remove(&c.name)) {
                    (Some(why), _) => Err(why.clone()),
                    (None, Some(e)) => Ok(e),
                    // Recorded, but its entry is gone from the file: build it again.
                    (None, None) => src.entry(c, b.image).map_err(str::to_string),
                },
                None => {
                    let ours = b.image || seed_stamps.get(&c.name).is_some_and(|s| s.stamp == c.stamp && s.without.is_none());
                    src.entry(c, ours).map_err(str::to_string)
                }
            };
            match result {
                Ok(e) => {
                    text.push_str(&e.render());
                    stamps.push_str(&format!("{}\t{}\n", c.name, c.stamp));
                }
                Err(why) => {
                    stamps.push_str(&format!("{}\t{}\t{why}\n", c.name, c.stamp));
                    without.push((c.name.clone(), why));
                }
            }
        }
        let done = std::fs::create_dir_all(&out)
            .and_then(|_| write_atomic(&out.join(BUILT), &text))
            .and_then(|_| write_atomic(&out.join(STAMPS), &stamps));
        match done {
            Ok(()) => wrote = Some(text.len()),
            Err(e) => {
                eprintln!("vw catalog build: cannot write in {}: {e}", out.display());
                failed = true;
            }
        }
    }

    without.sort();
    let total = cmds.len() + unusable.len();
    let with = total - without.len();
    let percent = if total == 0 { 100.0 } else { with as f64 * 100.0 / total as f64 };
    println!(
        "catalog: {total} commands on the PATH, {with} with an entry ({percent:.1}%), {} without; {} built, {} unchanged",
        without.len(),
        todo.len(),
        cmds.len() - todo.len()
    );
    if !without.is_empty() {
        println!("without an entry: {}", without.iter().map(|(n, why)| format!("{n} ({why})")).collect::<Vec<_>>().join(", "));
    }
    match (src.help_run, src.sandbox.as_ref().and_then(|s| s.as_ref().err())) {
        (_, Some(why)) => println!("help: no program was run: {why}"),
        (0, None) if todo.is_empty() => {}
        (0, None) => println!("help: no program was run: {}", src.help_never().unwrap_or("no command needed it")),
        (n, None) => println!("help: {n} programs run with --help in the sandbox, {} printed nothing, {} timed out", src.help_silent, src.help_timeout),
    }
    for p in &src.problems {
        eprintln!("vw catalog build: {p}");
        failed = true;
    }
    match wrote {
        Some(bytes) => println!("wrote {} ({bytes} bytes) and {STAMPS} in {} ms", out.join(BUILT).display(), started.elapsed().as_millis()),
        None if !failed => println!("nothing to write, {} ms", started.elapsed().as_millis()),
        None => {}
    }
    failed as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stamp_changes_with_the_file() {
        let s = stamp("/bin/busybox", 800_000, 1_700_000_000);
        assert_eq!(s.len(), 8);
        assert_eq!(s, stamp("/bin/busybox", 800_000, 1_700_000_000));
        assert_ne!(s, stamp("/bin/busybox", 800_001, 1_700_000_000));
        assert_ne!(s, stamp("/bin/busybox", 800_000, 1_700_000_001));
        assert_ne!(s, stamp("/usr/bin/busybox", 800_000, 1_700_000_000));
    }

    #[test]
    fn build_arguments() {
        let args = |s: &str| s.split(' ').map(str::to_string).collect::<Vec<_>>();
        let b = parse_build(&args("--root /r --out /o --image --commands /c1 --commands /c2 --full")).unwrap();
        assert_eq!((b.root, b.out, b.image, b.full, b.no_help, b.commands.len()), ("/r".into(), Some("/o".into()), true, true, false, 2));
        assert!(parse_build(&args("--bogus")).is_none());
        assert!(parse_build(&args("--out")).is_none());
        assert!(parse_build(&args("extra")).is_none());
    }
}
