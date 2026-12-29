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
//! Incremental. `built.stamps` is written with `built.cat` and vouches for it:
//!
//! ```text
//! #! stamps 2 <digest of the bytes of built.cat>
//! name<TAB>file<TAB>inputs[<TAB>why it has no entry]
//! ```
//!
//! `file` is a hash of the path, size and modification time of the file behind the
//! command. `inputs` is a hash of what its entry is made from apart from `--help`: the
//! version of this builder, the owning package and its version, the reviewed entry, the
//! description. An entry is unchanged, and nothing is run for it, when all three hold: the
//! file has the recorded hash, the inputs read today have the recorded hash, and the
//! entry is in the `built.cat` whose digest the first line gives. A directory whose
//! `built.cat` is not the one its stamps were written for (removed, cut short, edited, or
//! stamps of an older format) is not used at all: nothing of the output is kept, every
//! command the seed does not hold is built again, and of a seed nothing is taken; one
//! line says so. What `--help` printed depends on the file
//! alone, so the file hash covers it; a command that got no help-derived lines because no
//! program could be run then (the seed, always) gets them from `--full` only.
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
        Some("--help") if args.len() == 1 => {
            println!("{USAGE}");
            Some(0)
        }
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

/// FNV-1a, 64 bits: a change detector, not a checksum against tampering.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ *b as u64).wrapping_mul(0x0000_0100_0000_01b3))
}

/// The hash of one line of `built.stamps`: 64 bits folded to 32.
fn short(text: &str) -> String {
    let h = fnv(text.as_bytes());
    format!("{:08x}", (h >> 32) as u32 ^ h as u32)
}

/// The `file` field: the file behind a command, by path, size and modification time.
fn stamp(real: &str, size: u64, mtime: i64) -> String {
    short(&format!("{}\n{real}\n{size}\n{mtime}", catalog::FORMAT))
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

/// The version of the rules by which an entry is made: part of every `inputs` hash, so a
/// builder that makes entries differently rebuilds them all once.
const BUILDER: u32 = 2;
/// The first line of `built.stamps`, before the digest of `built.cat`.
const STAMPS_HEAD: &str = "#! stamps 2 ";

/// One line of `built.stamps`: `name<TAB>file<TAB>inputs`, and for a command without an
/// entry a fourth field with the reason (`not-owned`, `no-description`).
#[derive(Clone, PartialEq)]
struct Stamp {
    file: String,
    inputs: String,
    without: Option<String>,
}

impl Stamp {
    fn line(&self, name: &str) -> String {
        match &self.without {
            Some(why) => format!("{name}\t{}\t{}\t{why}\n", self.file, self.inputs),
            None => format!("{name}\t{}\t{}\n", self.file, self.inputs),
        }
    }
}

/// `built.stamps` in full, for the `built.cat` with this text.
fn stamps_text(cat: &str, lines: &str) -> String {
    format!("{STAMPS_HEAD}{:016x}\n{lines}", fnv(cat.as_bytes()))
}

/// A directory with a `built.cat` and its `built.stamps`: the output, or the seed.
#[derive(Default)]
struct Layer {
    stamps: HashMap<String, Stamp>,
    entries: HashMap<String, Entry>,
    /// The files are there and do not belong together: nothing of them is used.
    broken: bool,
}

impl Layer {
    /// Read both files and check them against each other. Stamps are used only with the
    /// `built.cat` they were written for, and only if every entry they vouch for is in it.
    fn read(dir: &Path) -> Layer {
        let (cat, stamps) = (std::fs::read(dir.join(BUILT)).ok(), std::fs::read_to_string(dir.join(STAMPS)).ok());
        if cat.is_none() && stamps.is_none() {
            return Layer::default();
        }
        Layer::parse(&cat.unwrap_or_default(), &stamps.unwrap_or_default()).unwrap_or(Layer { broken: true, ..Layer::default() })
    }

    fn parse(cat: &[u8], stamps: &str) -> Option<Layer> {
        let (head, lines) = stamps.split_once('\n')?;
        if head.strip_prefix(STAMPS_HEAD)? != format!("{:016x}", fnv(cat)) {
            return None;
        }
        let (entries, diags) = catalog::parse(std::str::from_utf8(cat).ok()?);
        if !diags.is_empty() {
            return None;
        }
        let entries: HashMap<String, Entry> = entries.into_iter().map(|e| (e.name.clone(), e)).collect();
        let mut map = HashMap::new();
        for l in lines.lines() {
            let mut f = l.split('\t');
            let (name, file, inputs) = (f.next()?, f.next()?, f.next()?);
            let s = Stamp { file: file.to_string(), inputs: inputs.to_string(), without: f.next().map(str::to_string) };
            if s.without.is_none() != entries.contains_key(name) {
                return None;
            }
            map.insert(name.to_string(), s);
        }
        (entries.keys().all(|name| map.contains_key(name))).then_some(Layer { stamps: map, entries, broken: false })
    }

    /// The record of a command if it still holds: the same file, the same inputs.
    fn holds(&self, c: &Cmd, inputs: &str) -> Option<&Stamp> {
        self.stamps.get(&c.name).filter(|s| s.file == c.stamp && s.inputs == inputs)
    }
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
    /// The seed, when its files belong together: its summaries are the descriptions the
    /// image was built with.
    seed: &'a Layer,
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
    fn seed_summary(&self, name: &str) -> Option<String> {
        self.seed.entries.get(name).map(|e| e.summary.clone())
    }

    /// What the entry of a command is made from, apart from `--help`. `ours`: it came
    /// with the image. Nothing is run for this.
    fn inputs(&mut self, c: &Cmd, ours: bool) -> Inputs {
        let apk = self.apk();
        let owner = apk.owner(&c.path).or_else(|| apk.owner(&c.real)).cloned();
        if owner.is_none() && !ours {
            // Nobody's: it gets no entry whatever the sources say of its name.
            return Inputs { owner, ours, reviewed: None, described: String::new() };
        }
        let reviewed = self.reviewed();
        let package = owner.as_ref().map(|p| p.name.clone());
        let reviewed = package.and_then(|p| reviewed.get(&(c.name.clone(), Some(p)))).or_else(|| reviewed.get(&(c.name.clone(), None))).cloned();
        // The description counts where the summary is taken from it.
        let mut described = String::new();
        if !reviewed.as_ref().is_some_and(|e| !e.summary.is_empty()) {
            described = self.description(&c.name).map(|d| catalog::clip_summary(&d)).unwrap_or_default();
            if described.is_empty() {
                described = self.seed_summary(&c.name).unwrap_or_default();
            }
            if described.is_empty() {
                described = owner.as_ref().map(|p| catalog::clip_summary(&p.description)).unwrap_or_default();
            }
        }
        Inputs { owner, ours, reviewed, described }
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

    /// The entry of one command, or why it has none.
    fn entry(&mut self, c: &Cmd, inputs: Inputs) -> Result<Entry, &'static str> {
        let Inputs { owner, ours, reviewed, described } = inputs;
        if owner.is_none() && !ours {
            return Err("not-owned");
        }
        let is_reviewed = reviewed.is_some();
        let mut e = reviewed.unwrap_or_else(|| Entry { name: c.name.clone(), ..Entry::default() });
        e.package = None;
        if e.summary.is_empty() {
            e.summary = described;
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

/// What an entry is made from, apart from what `--help` prints (which the hash of the
/// command's file covers).
struct Inputs {
    owner: Option<catalog::Package>,
    /// It came with the image: it gets an entry though no package owns it.
    ours: bool,
    reviewed: Option<Entry>,
    /// The summary where the reviewed entry gives none: of the commands database, else of
    /// the seed, else of the package.
    described: String,
}

impl Inputs {
    /// The `inputs` field of `built.stamps`.
    fn digest(&self) -> String {
        let owner = match &self.owner {
            Some(p) => format!("{} {}", p.name, p.upstream_version()),
            None => format!("- {}", self.ours),
        };
        let reviewed = match &self.reviewed {
            Some(e) => format!("{}\n{}", e.package.as_deref().unwrap_or(""), e.render()),
            None => String::new(),
        };
        short(&format!("{BUILDER}\n{owner}\n{}\n{reviewed}", self.described))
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
    // The output as it is, and the seed: each used only if its files belong together.
    let old = if b.full { Layer::default() } else { Layer::read(&out) };
    let seed_layer = seed.as_deref().map(Layer::read).unwrap_or_default();
    if old.broken {
        println!("catalog: {} does not match its stamps: nothing of it is kept", out.join(BUILT).display());
    }
    if let (true, Some(dir)) = (seed_layer.broken, &seed) {
        println!("catalog: the seed {} does not match its stamps: nothing of it is used", dir.join(BUILT).display());
    }

    let mut src = Sources {
        b: &b,
        reviewed_dir,
        commands_dirs,
        seed: &seed_layer,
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
    let (mut text, mut stamps) = (String::from(HEADER), String::new());
    // What is in the output now and still holds, and what is made in this build.
    let (mut kept, mut built) = (0, 0);
    for c in &cmds {
        // It came with the image if the image says so, or the seed knows this very file.
        let ours = b.image || seed_layer.stamps.get(&c.name).is_some_and(|s| s.file == c.stamp);
        let inputs = src.inputs(c, ours);
        let digest = inputs.digest();
        // Unchanged: recorded with the same file and the same inputs, and (Layer::read)
        // its entry is in the file the record vouches for. In the output, else in the seed.
        let result = if let Some(s) = old.holds(c, &digest) {
            kept += 1;
            match &s.without {
                Some(why) => Err(why.clone()),
                None => Ok(old.entries[&c.name].clone()),
            }
        } else if let Some(s) = seed_layer.holds(c, &digest).filter(|_| !b.full) {
            // It lives in the seed: nothing of it in the output.
            without.extend(s.without.clone().map(|why| (c.name.clone(), why)));
            continue;
        } else {
            built += 1;
            src.entry(c, inputs).map_err(str::to_string)
        };
        let mut s = Stamp { file: c.stamp.clone(), inputs: digest, without: None };
        match result {
            Ok(e) => text.push_str(&e.render()),
            Err(why) => {
                s.without = Some(why.clone());
                without.push((c.name.clone(), why));
            }
        }
        stamps.push_str(&s.line(&c.name));
    }
    // Written when something was made, or when what is there no longer stands (a record
    // of a command that is gone or has moved to the seed, files that do not match).
    let mut failed = false;
    let mut wrote = None;
    if built > 0 || kept != old.stamps.len() || old.broken {
        let done = std::fs::create_dir_all(&out)
            .and_then(|_| write_atomic(&out.join(STAMPS), &stamps_text(&text, &stamps)))
            .and_then(|_| write_atomic(&out.join(BUILT), &text));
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
        built,
        cmds.len() - built
    );
    if !without.is_empty() {
        println!("without an entry: {}", without.iter().map(|(n, why)| format!("{n} ({why})")).collect::<Vec<_>>().join(", "));
    }
    match (src.help_run, src.sandbox.as_ref().and_then(|s| s.as_ref().err())) {
        (_, Some(why)) => println!("help: no program was run: {why}"),
        (0, None) if built == 0 => {}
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
    fn stamps_are_read_only_with_the_file_they_name() {
        let cat = "#! catalog 1\nls \"List directory contents\"\n";
        let lines = "ls\t00000001\t00000002\nmystery\t00000003\t00000004\tno-description\n";
        let l = Layer::parse(cat.as_bytes(), &stamps_text(cat, lines)).expect("they belong together");
        assert_eq!((l.stamps.len(), l.entries.len(), l.stamps["mystery"].without.as_deref()), (2, 1, Some("no-description")));
        assert_eq!(l.stamps["ls"].line("ls") + &l.stamps["mystery"].line("mystery"), lines);
        // Another built.cat, however little it differs; no first line; an older format.
        assert!(Layer::parse(b"#! catalog 1\nls \"List directory content\"\n", &stamps_text(cat, lines)).is_none());
        assert!(Layer::parse(cat.as_bytes(), lines).is_none());
        assert!(Layer::parse(cat.as_bytes(), &stamps_text(cat, lines).replace("stamps 2", "stamps 1")).is_none());
        // The first line fits, the lines do not: an entry nobody vouches for, a line
        // whose entry is not there, a line with a reason next to an entry, a short line.
        for lines in ["", "ls\t1\t2\nrm\t1\t2\n", "ls\t1\t2\twhy\n", "ls\t1\n"] {
            assert!(Layer::parse(cat.as_bytes(), &stamps_text(cat, lines)).is_none(), "{lines:?}");
        }
    }

    #[test]
    fn the_inputs_hash_follows_what_the_entry_is_made_from() {
        let pkg = |v: &str| Some(catalog::Package { name: "tool".into(), version: v.into(), description: "A tool".into() });
        let base = || Inputs { owner: pkg("1.2-r0"), ours: false, reviewed: None, described: "A tool".into() };
        let d = base().digest();
        assert_eq!((d.len(), &d), (8, &base().digest()));
        // The package release is not in the entry; its version, the description and the
        // reviewed entry are.
        assert_eq!(d, Inputs { owner: pkg("1.2-r7"), ..base() }.digest());
        assert_ne!(d, Inputs { owner: pkg("1.3-r0"), ..base() }.digest());
        assert_ne!(d, Inputs { described: "The tool".into(), ..base() }.digest());
        let reviewed = |summary: &str| Some(Entry { name: "tool".into(), summary: summary.into(), ..Entry::default() });
        assert_ne!(d, Inputs { reviewed: reviewed("A tool"), ..base() }.digest());
        assert_ne!(Inputs { reviewed: reviewed("A tool"), ..base() }.digest(), Inputs { reviewed: reviewed("The tool"), ..base() }.digest());
        // Nobody's, or the image's own.
        let nobody = |ours| Inputs { owner: None, ours, reviewed: None, described: String::new() }.digest();
        assert_ne!(nobody(false), nobody(true));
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
